// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Clic automatici e macro di mouse e tastiera. Tutto parte solo a mano e si ferma con F8 da
//! qualunque finestra. La registrazione guarda mouse e tastiera solo mentre e' in corso, e quello
//! che registra resta su questo computer.

mod mani;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{ambiente, condiviso};
use crate::base::{Esito, Ferma};

pub use mani::Mani;

/// Il tasto che ferma tutto. Sul Mac F8 da solo e' «riproduci/pausa»: li' vale Esc.
pub const TASTO_FERMA: &str = if cfg!(target_os = "macos") { "Esc" } else { "F8" };
/// I tasti funzione che avviano senza venire sulla finestra, se lo si accende.
pub const RAPIDO_AUTOCLICK: u8 = 6;
pub const RAPIDO_MACRO: u8 = 7;
/// Il piu' grande file di una macro che si importa.
pub const MASSIMO_FILE: u64 = 2 * 1024 * 1024;
/// Ogni quanto si guardano mouse e tastiera registrando.
const PASSO: Duration = Duration::from_millis(8);
/// Oltre, la registrazione si ferma da sola.
pub const MASSIMO_PASSI: usize = 20_000;
const MASSIMO_TEMPO: Duration = Duration::from_secs(600);
/// I posti tenuti da parte registrando: un giro intero e, in fondo, i tasti da lasciare.
const RISERVA: usize = 600;
/// L'attesa piu' lunga di un passo.
const ATTESA_MASSIMA: u32 = 600_000;

/// Un passo di una macro. I tasti sono i codici del sistema su cui e' stata registrata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passo {
    Aspetta(u32),
    Muovi(i32, i32),
    /// 0 sinistro, 1 centrale, 2 destro; giu' o su
    Bottone(u8, bool),
    Tasto(u16, bool),
}

impl Passo {
    fn a_json(self) -> Value {
        match self {
            Passo::Aspetta(ms) => json!(["aspetta", ms]),
            Passo::Muovi(x, y) => json!(["muovi", x, y]),
            Passo::Bottone(n, giu) => json!(["bottone", n, giu]),
            Passo::Tasto(c, giu) => json!(["tasto", c, giu]),
        }
    }

    fn da_json(v: &Value) -> Option<Passo> {
        let intero = |i: usize| v.get(i).and_then(Value::as_i64);
        let giu = || v.get(2).and_then(Value::as_bool);
        Some(match v.get(0)?.as_str()? {
            "aspetta" => Passo::Aspetta(u32::try_from(intero(1)?).ok()?.min(ATTESA_MASSIMA)),
            "muovi" => Passo::Muovi(i32::try_from(intero(1)?).ok()?, i32::try_from(intero(2)?).ok()?),
            "bottone" => Passo::Bottone(u8::try_from(intero(1)?).ok().filter(|n| *n < 3)?, giu()?),
            "tasto" => Passo::Tasto(u16::try_from(intero(1)?).ok()?, giu()?),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    pub nome: String,
    /// i codici dei tasti valgono solo sul sistema su cui e' stata registrata
    pub sistema: String,
    pub passi: Vec<Passo>,
}

/// Il nome del sistema scritto nelle macro.
pub fn questo_sistema() -> &'static str {
    match ambiente::sistema() {
        ambiente::Sistema::Windows => "windows",
        ambiente::Sistema::Mac => "mac",
        ambiente::Sistema::Linux => "linux",
    }
}

impl Macro {
    fn a_json(&self) -> Value {
        json!({ "nome": self.nome, "sistema": self.sistema, "passi": self.passi.iter().map(|p| p.a_json()).collect::<Vec<_>>() })
    }

    fn da_json(v: &Value) -> Option<Macro> {
        Some(Macro {
            nome: v["nome"].as_str()?.chars().filter(|c| !c.is_control()).take(60).collect(),
            sistema: v["sistema"].as_str()?.chars().take(16).collect(),
            passi: v["passi"].as_array()?.iter().filter_map(Passo::da_json).take(MASSIMO_PASSI).collect(),
        })
    }

    /// Il testo di un file da passare a un altro computer.
    pub fn a_testo(&self) -> String {
        self.a_json().to_string()
    }

    /// La macro di un file; `None` se non lo e' o non fa niente.
    pub fn da_testo(testo: &str) -> Option<Macro> {
        let m = Macro::da_json(&serde_json::from_str(testo).ok()?)?;
        (!m.nome.trim().is_empty() && !m.passi.is_empty()).then_some(m)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Autoclick {
    /// millisecondi fra un clic e l'altro
    pub ogni: u32,
    pub bottone: u8,
    pub doppio: bool,
    /// sempre in questo punto; senza, dove sta il puntatore
    pub fisso: bool,
    pub punto: (i32, i32),
    /// 0 = finche' non lo si ferma
    pub quanti: u32,
}

pub const OGNI_MINIMO: u32 = 10;
pub const OGNI_MASSIMO: u32 = 3_600_000;

impl Default for Autoclick {
    fn default() -> Self {
        Autoclick { ogni: 1000, bottone: 0, doppio: false, fisso: false, punto: (0, 0), quanti: 0 }
    }
}

/// Tutto quello che si salva.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Archivio {
    pub autoclick: Autoclick,
    /// F6 avvia l'autoclick e F7 la macro scelta, da qualunque finestra
    pub rapidi: bool,
    pub macro_: Vec<Macro>,
    /// il nome della macro scelta: dopo un riavvio F7 deve far partire la stessa
    pub scelta: String,
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("macro.json")
}

impl Archivio {
    /// Quello salvato. Un file che c'e' ma non si legge e' un errore: riscriverlo perderebbe le macro.
    pub fn leggi() -> Esito<Archivio> {
        let testo = match std::fs::read_to_string(file()) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Archivio::default()),
            Err(e) => return Err(e.into()),
        };
        let v: Value = serde_json::from_str(&testo).map_err(|e| crate::base::Errore::valore(format!("macro.json: {e}")))?;
        let a = &v["autoclick"];
        let d = Autoclick::default();
        let numero = |k: &str| a[k].as_u64().and_then(|n| u32::try_from(n).ok());
        let coordinata = |i: usize| a["punto"][i].as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
        let autoclick = Autoclick {
            ogni: numero("ogni").unwrap_or(d.ogni).clamp(OGNI_MINIMO, OGNI_MASSIMO),
            bottone: numero("bottone").filter(|n| *n < 3).unwrap_or(0) as u8,
            doppio: a["doppio"].as_bool().unwrap_or(false),
            fisso: a["fisso"].as_bool().unwrap_or(false),
            punto: (coordinata(0), coordinata(1)),
            quanti: numero("quanti").unwrap_or(0),
        };
        let macro_ = v["macro"].as_array().into_iter().flatten().filter_map(Macro::da_json);
        Ok(Archivio { autoclick, rapidi: v["rapidi"].as_bool().unwrap_or(false), macro_: macro_.collect(), scelta: v["scelta"].as_str().unwrap_or_default().to_string() })
    }

    /// Scrive l'archivio cosi' com'e'.
    pub fn salva(&self) -> Esito<()> {
        condiviso::sotto_lucchetto(&file(), || self.scrivi())?
    }

    /// Salva solo quello che e' cambiato rispetto a `prima` (com'era all'ultima lettura), sopra a
    /// quello che nel frattempo puo' aver salvato un'altra finestra; torna l'archivio di adesso.
    pub fn unisci(&self, prima: &Archivio) -> Esito<Archivio> {
        condiviso::sotto_lucchetto(&file(), || {
            let disco = Archivio::leggi()?;
            let mut mio = self.clone();
            for i in 0..mio.macro_.len() {
                let m = &mio.macro_[i];
                let era = prima.macro_.iter().find(|x| x.nome == m.nome);
                let sul_disco = disco.macro_.iter().find(|x| x.nome == m.nome);
                // cambiata qui e anche in un'altra finestra (o lo stesso nome dato a due): si tengono tutte e due
                if era != Some(m) && sul_disco.is_some_and(|d| d != m && Some(d) != era) {
                    let insieme = Archivio { macro_: disco.macro_.iter().chain(&mio.macro_).cloned().collect(), ..Archivio::default() };
                    mio.macro_[i].nome = insieme.nome_libero(&mio.macro_[i].nome);
                }
            }
            let fuso = Archivio {
                autoclick: if mio.autoclick == prima.autoclick { disco.autoclick } else { mio.autoclick },
                rapidi: if mio.rapidi == prima.rapidi { disco.rapidi } else { mio.rapidi },
                macro_: condiviso::fondi(&disco.macro_, &prima.macro_, &mio.macro_, |m| m.nome.clone()),
                scelta: if mio.scelta == prima.scelta { disco.scelta } else { mio.scelta },
            };
            fuso.scrivi()?;
            Ok(fuso)
        })?
    }

    fn scrivi(&self) -> Esito<()> {
        let a = &self.autoclick;
        let v = json!({
            "autoclick": {
                "ogni": a.ogni, "bottone": a.bottone, "doppio": a.doppio, "fisso": a.fisso,
                "punto": [a.punto.0, a.punto.1], "quanti": a.quanti,
            },
            "rapidi": self.rapidi,
            "scelta": self.scelta,
            "macro": self.macro_.iter().map(Macro::a_json).collect::<Vec<_>>(),
        });
        // dentro puo' esserci tutto quello che si e' scritto registrando: lo legge solo chi lo possiede
        condiviso::scrivi(&file(), &v.to_string())?;
        Ok(())
    }

    /// Un nome libero: quello chiesto, o con un numero in fondo.
    pub fn nome_libero(&self, voluto: &str) -> String {
        let voluto = voluto.trim();
        let preso = |n: &str| self.macro_.iter().any(|m| m.nome == n);
        if !preso(voluto) {
            return voluto.to_string();
        }
        (2..).map(|i| format!("{voluto} ({i})")).find(|n| !preso(n)).unwrap_or_default()
    }
}

/// Le mani finte dei collaudi.
pub type ApriFinto = Arc<dyn Fn() -> Box<dyn Mani> + Send + Sync>;

/// Mouse e tastiera di questo computer, o perche' non si possono usare.
pub fn apri() -> Result<Box<dyn Mani>, String> {
    if let Some(finto) = crate::innesto!("clic.mani", ApriFinto) {
        return Ok(finto());
    }
    mani::apri()
}

/// Lascia quello che si e' premuto, comunque finisca.
struct Presa<'a> {
    mani: &'a mut dyn Mani,
    bottoni: [bool; 3],
    tasti: Vec<u16>,
}

impl Presa<'_> {
    fn fai(&mut self, p: Passo) -> Result<(), String> {
        match p {
            Passo::Aspetta(_) => {}
            Passo::Muovi(x, y) => self.mani.muovi(x, y)?,
            Passo::Bottone(n, giu) => {
                self.mani.bottone(n, giu)?;
                if let Some(b) = self.bottoni.get_mut(usize::from(n)) {
                    *b = giu;
                }
            }
            Passo::Tasto(c, giu) => {
                self.mani.tasto(c, giu)?;
                self.tasti.retain(|x| *x != c);
                if giu {
                    self.tasti.push(c);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Presa<'_> {
    fn drop(&mut self) {
        for c in std::mem::take(&mut self.tasti).into_iter().rev() {
            let _ = self.mani.tasto(c, false);
        }
        for n in 0..3u8 {
            if self.bottoni[usize::from(n)] {
                let _ = self.mani.bottone(n, false);
            }
        }
    }
}

/// Aspetta fino a quel momento; falso se nel frattempo si e' chiesto di fermarsi.
fn aspetta(mani: &mut dyn Mani, fino: Instant, ferma: &Ferma) -> bool {
    loop {
        if ferma.richiesto() || mani.premuto_ferma() {
            return false;
        }
        let manca = fino.saturating_duration_since(Instant::now());
        if manca.is_zero() {
            return true;
        }
        std::thread::sleep(manca.min(Duration::from_millis(20)));
    }
}

/// I secondi prima di cominciare, per andare sulla finestra giusta. Falso se si e' fermato.
pub fn conto(mani: &mut dyn Mani, secondi: u32, ferma: &Ferma, avviso: &dyn Fn(u32)) -> bool {
    (1..=secondi).rev().all(|s| {
        avviso(s);
        aspetta(mani, Instant::now() + Duration::from_secs(1), ferma)
    })
}

/// Clicca finche' non basta o non si ferma; quanti clic ha fatto.
pub fn autoclick(mani: &mut dyn Mani, a: &Autoclick, ferma: &Ferma, avviso: &dyn Fn(u32)) -> Result<u32, String> {
    let ogni = Duration::from_millis(u64::from(a.ogni.clamp(OGNI_MINIMO, OGNI_MASSIMO)));
    let mut presa = Presa { mani, bottoni: [false; 3], tasti: Vec::new() };
    let (mut fatti, mut prossimo, mut detto) = (0u32, Instant::now(), Instant::now());
    while (a.quanti == 0 || fatti < a.quanti) && aspetta(presa.mani, prossimo, ferma) {
        if a.fisso {
            presa.fai(Passo::Muovi(a.punto.0, a.punto.1))?;
        }
        for _ in 0..if a.doppio { 2 } else { 1 } {
            presa.fai(Passo::Bottone(a.bottone, true))?;
            presa.fai(Passo::Bottone(a.bottone, false))?;
        }
        fatti = fatti.saturating_add(1);
        if detto.elapsed() > Duration::from_millis(200) || fatti == 1 {
            detto = Instant::now();
            avviso(fatti);
        }
        // se il computer e' rimasto indietro non si recupera a raffica
        prossimo = (prossimo + ogni).max(Instant::now() + Duration::from_millis(1));
    }
    Ok(fatti)
}

/// Rifa' i passi `volte` volte (0 = finche' non si ferma), alla velocita' in percentuale; quante
/// volte li ha fatti per intero.
pub fn esegui(mani: &mut dyn Mani, passi: &[Passo], volte: u32, velocita: u32, ferma: &Ferma, avviso: &dyn Fn(u32)) -> Result<u32, String> {
    let velocita = f64::from(velocita.clamp(10, 1000)) / 100.0;
    let mut presa = Presa { mani, bottoni: [false; 3], tasti: Vec::new() };
    let mut fatte = 0u32;
    if passi.is_empty() {
        return Ok(0);
    }
    while volte == 0 || fatte < volte {
        avviso(fatte.saturating_add(1));
        let mut quando = Instant::now();
        for p in passi {
            if let Passo::Aspetta(ms) = p {
                quando += Duration::from_secs_f64(f64::from(*ms) / 1000.0 / velocita);
            }
            if !aspetta(presa.mani, quando, ferma) {
                return Ok(fatte);
            }
            presa.fai(*p)?;
        }
        fatte = fatte.saturating_add(1);
        // una macro senza attese non deve occupare tutto il processore
        if !aspetta(presa.mani, Instant::now() + Duration::from_millis(10), ferma) {
            break;
        }
    }
    Ok(fatte)
}

/// Registra finche' non si preme F8 (o si ferma dal programma, o si arriva al massimo).
/// Senza `percorso` il mouse si segna solo dove si clicca.
pub fn registra(mani: &mut dyn Mani, percorso: bool, ferma: &Ferma, avviso: &dyn Fn(usize)) -> Result<Vec<Passo>, String> {
    let mut passi: Vec<Passo> = Vec::new();
    let inizio = Instant::now();
    let mut ultimo = inizio;
    // quello che era gia' premuto quando si comincia non fa parte della macro
    let mut vecchi = mani.tasti()?;
    let mut bottoni = mani.bottoni()?;
    let mut giu: Vec<u16> = Vec::new();
    let mut tenuti = [false; 3];
    let mut punto = mani.posizione()?;
    while !mani.premuto_ferma() && !ferma.richiesto() && passi.len() < MASSIMO_PASSI - RISERVA && inizio.elapsed() < MASSIMO_TEMPO {
        let (adesso_tasti, adesso_bottoni, qui) = (mani.tasti()?, mani.bottoni()?, mani.posizione()?);
        let mut nuovi = Vec::new();
        if percorso && qui != punto {
            nuovi.push(Passo::Muovi(qui.0, qui.1));
        }
        punto = qui;
        for n in 0..3usize {
            if adesso_bottoni[n] != bottoni[n] && (adesso_bottoni[n] || tenuti[n]) {
                if !percorso {
                    nuovi.push(Passo::Muovi(qui.0, qui.1));
                }
                nuovi.push(Passo::Bottone(n as u8, adesso_bottoni[n]));
                tenuti[n] = adesso_bottoni[n];
            }
        }
        bottoni = adesso_bottoni;
        giu.retain(|c| {
            let resta = adesso_tasti.contains(c);
            if !resta {
                nuovi.push(Passo::Tasto(*c, false));
            }
            resta
        });
        for c in &adesso_tasti {
            if !vecchi.contains(c) {
                nuovi.push(Passo::Tasto(*c, true));
                giu.push(*c);
            }
        }
        vecchi = adesso_tasti;
        if !nuovi.is_empty() {
            let ora = Instant::now();
            let ms = u32::try_from((ora - ultimo).as_millis()).unwrap_or(ATTESA_MASSIMA);
            if ms > 0 {
                passi.push(Passo::Aspetta(ms));
            }
            ultimo = ora;
            passi.append(&mut nuovi);
            avviso(passi.len());
        }
        std::thread::sleep(PASSO);
    }
    if ferma.richiesto() {
        // fermata col pulsante del programma: quel clic non fa parte della macro
        if let Some(i) = passi.iter().rposition(|p| matches!(p, Passo::Bottone(0, true))) {
            let e_l_ultima_cosa = passi[i..].iter().all(|p| !matches!(p, Passo::Tasto(..)));
            if e_l_ultima_cosa {
                passi.truncate(i);
                tenuti[0] = false;
                while passi.last().is_some_and(|p| matches!(p, Passo::Aspetta(_) | Passo::Muovi(..))) {
                    passi.pop();
                }
            }
        }
    }
    // quello che resta premuto si lascia, altrimenti la macro bloccherebbe un tasto
    passi.extend(giu.into_iter().map(|c| Passo::Tasto(c, false)));
    passi.extend((0..3u8).filter(|n| tenuti[usize::from(*n)]).map(|n| Passo::Bottone(n, false)));
    Ok(passi)
}

#[cfg(test)]
mod prove;
