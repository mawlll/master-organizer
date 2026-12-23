// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Osserva (`SchedaOsserva`): guarda una cartella e smista i file nuovi appena sono fermi.
//! I file già presenti all'avvio non si toccano. Due modi: propone e aspetta l'ok, oppure
//! sposta da solo (si annulla dal Registro). Il controllo gira anche a sezione nascosta.
//! Si possono osservare piu' cartelle insieme, ognuna con le sue scelte.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::analisi;
use organizer_core::osserva::{self, Stato};
use organizer_core::sposta::{self, Esiti, Mossa, Uguali};
use serde_json::{Map, Value, json};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use super::uguali;
use crate::campi::{Campi, lista_est};
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

/// Le scelte del menu «Come» e la regola del nucleo per ognuna.
pub const REGOLE: [(&str, &str); 4] = [
    ("per estensione", "estensione"),
    ("dalla A alla Z", "az"),
    ("tutti in una cartella", "raccogli"),
    ("per data di scatto", "data"),
];
pub const MODI: [&str; 2] = ["avvisami e aspetto il mio ok", "sposta da solo (si annulla dal Registro)"];

/// Cosa fare, quando sposta da solo, di un file identico a uno gia' a destinazione.
pub const DOPPIONI: [&str; 3] =
    [segna("affianca"), segna("sostituisci (la vecchia va nel Cestino)"), segna("lascia dov'è")];

/// Le opzioni con cui la sorveglianza e' stata accesa.
#[derive(Clone)]
struct Cfg {
    cartella: PathBuf,
    destinazione: PathBuf,
    regola: &'static str,
    est: Vec<String>,
    ogni: f64,
    stabile: f64,
    auto: bool,
    uguali: Uguali,
}

/// Ogni quanto si riguarda se e' tornata una cartella che non si vede.
const RIPROVA: Duration = Duration::from_secs(60);

/// Come va la sonda di una cartella che non si vede.
const SONDA_IN_CORSO: u8 = 0;
const SONDA_NO: u8 = 1;
const SONDA_SI: u8 = 2;

/// Un file arrivato e non ancora spostato.
#[derive(Clone, PartialEq)]
struct Fermo {
    file: PathBuf,
    /// Su che disco sta (vuoto = non si sa).
    disco: String,
    /// La prima volta che si e' visto (secondi).
    visto: f64,
}

/// Quel che si ricorda del disco `disco` vale adesso che se ne vede uno che si chiama `ora`?
fn e_il_suo(disco: &str, ora: &str) -> bool {
    disco.is_empty() || disco == ora
}

/// Una cartella sorvegliata.
struct Attiva {
    cfg: Cfg,
    /// I campi com'erano all'avvio: servono a riaccenderla.
    valori: Map<String, Value>,
    visti: Stato,
    prossimo: Instant,
    /// Adesso non si legge: disco staccato, rete caduta, o un disco di rete che da amministratore non
    /// c'e'. Resta accesa e si riprova ogni tanto.
    manca: bool,
    /// Mai letta da quando e' accesa: alla prima lettura riuscita i file che ci sono sono «già presenti».
    da_leggere: bool,
    /// I file che aspettavano l'ok e adesso non si vedono, col loro disco: finche' al suo posto c'e' altro,
    /// aspettano.
    attesa: Vec<(String, Mossa)>,
    /// Arrivati ma non ancora spostati (staccato il disco dove si smista, errori, il gruppo dopo): aspettano
    /// dove sono, anche se si riavvia o se il loro disco se ne va.
    fermi: Vec<Fermo>,
    sonda: Option<Arc<AtomicU8>>,
}

/// Com'e' andato un giro che ha spostato.
struct Fatto {
    r: Esiti,
    /// restano dove sono, e non si ripropongono finche' non cambiano
    lasciati: Vec<PathBuf>,
    verso: String,
    fermi: Vec<Fermo>,
}

/// Lo stesso percorso, guardando solo com'e' scritto.
fn stesso_testo(a: &Path, b: &Path) -> bool {
    let pezzi = |p: &Path| -> Vec<String> {
        let pezzo = |c: std::path::Component| c.as_os_str().to_string_lossy().into_owned();
        p.components().map(|c| if cfg!(windows) { pezzo(c).to_lowercase() } else { pezzo(c) }).collect()
    };
    pezzi(a) == pezzi(b)
}

impl Attiva {
    /// Due percorsi portano alla stessa cartella? Di una che non si vede si guarda solo il testo:
    /// chiederlo al disco, a rete spenta, terrebbe ferma la finestra.
    fn stessa(&self, a: &Path, b: &Path) -> bool {
        if self.manca { stesso_testo(a, b) } else { sposta::stessa_cartella(a, b) }
    }

    /// E' tornata? Lo guarda un filo a parte: una rete spenta puo' tenere ferma la finestra per molti secondi.
    fn tornata(&mut self) -> bool {
        match self.sonda.as_ref().map(|s| s.load(Ordering::SeqCst)) {
            None => {
                let (sonda, cartella) = (Arc::new(AtomicU8::new(SONDA_IN_CORSO)), self.cfg.cartella.clone());
                let s = sonda.clone();
                let filo = std::thread::Builder::new().name("organizer: cartella osservata".into()).spawn(move || {
                    let c_e = std::fs::read_dir(&cartella).is_ok();
                    s.store(if c_e { SONDA_SI } else { SONDA_NO }, Ordering::SeqCst);
                });
                self.sonda = filo.is_ok().then_some(sonda);
                false
            }
            Some(SONDA_IN_CORSO) => false,
            Some(esito) => {
                self.sonda = None;
                if esito != SONDA_SI {
                    self.prossimo = Instant::now() + RIPROVA;
                }
                esito == SONDA_SI
            }
        }
    }
}

/// Quello che si ricordava di una cartella accesa: il suo disco e quello dove smista, e i file che lo aspettavano.
#[derive(Default)]
struct DiPrima {
    /// di quella osservata e di dove si smista
    dischi: [String; 2],
    fermi: Vec<Fermo>,
}

pub struct Osserva {
    pub campi: Campi,
    pub tab: Tabella<Mossa>,
    pub attiva: bool,
    pub stato_testo: String,
    /// Per i collaudi: l'ora (in secondi) da usare nei controlli al posto di quella vera.
    pub adesso: Option<f64>,
    attive: Vec<Attiva>,

    /// Riaccesa da sola all'avvio del computer: la domanda «sposto senza chiedere?» l'utente
    /// l'aveva gia' avuta quando l'ha accesa. Intanto il ricordo non si riscrive: sarebbe a meta'.
    senza_domanda: bool,
    /// Della cartella che si sta riaccendendo: il suo disco e quello dove smista, l'ultima volta, e i
    /// file che aspettavano quest'ultimo.
    di_prima: DiPrima,
}

impl Default for Osserva {
    fn default() -> Self {
        let regole: Vec<&str> = REGOLE.iter().map(|r| r.0).collect();
        Osserva {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("destinazione", "")
                .con_scelta("regola", &regole)
                .con_testo("est", "")
                .con_scelta("modo", &MODI)
                .con_scelta("uguali", &DOPPIONI)
                .con_testo("ogni", "10")
                .con_testo("stabile", "10"),
            tab: Tabella::new(&["file", "verso", "dimensione"], &[360.0, 360.0, 100.0]),
            attiva: false,
            stato_testo: t("Spenta. All'avvio ti chiedo cosa fare dei file già presenti."),
            adesso: None,
            attive: Vec::new(),
            senza_domanda: false,
            di_prima: Default::default(),
        }
    }
}

/// Il file dove si ricorda che la sorveglianza e' accesa (e con quali campi): all'avvio del
/// computer il programma riparte da qui. Mai nei collaudi senza una cartella dati di prova.
fn file_acceso() -> Option<PathBuf> {
    let vero = !cfg!(test) || organizer_core::ambiente::variabile_piena("ORGANIZER_DATI").is_some();
    vero.then(|| organizer_core::ambiente::cartella_dati().join("autostart_watch.json"))
}

/// I fermi del disco che si vede adesso non sono «già presenti».
fn riprendi(fermi: &[Fermo], visti: &mut Stato) {
    let disco = visti.disco.clone();
    visti.riprendi(fermi.iter().filter(|x| e_il_suo(&x.disco, &disco)).map(|x| (x.file.as_path(), x.visto)));
}

/// Questi non sono «già presenti»: sono arrivati, o si e' chiesto di smistarli.
fn arrivati(file: &[PathBuf], visti: &mut Stato) {
    for p in file {
        if let Some(v) = visti.file.get_mut(&p.display().to_string()) {
            v.gia = false;
        }
    }
}

fn nome(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Un numero di secondi scritto a mano (`float()` di Python, ma solo numeri finiti).
fn secondi(testo: &str) -> Option<f64> {
    testo.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

impl Osserva {
    /// Scrive (o toglie) il ricordo «accesa»: i campi di ogni cartella e i file in lista.
    /// Un errore qui non ferma niente: al peggio non riparte.
    fn ricorda_accesa(&self) {
        let Some(file) = file_acceso().filter(|_| !self.senza_domanda) else { return };
        if self.attive.is_empty() && self.tab.is_empty() {
            let _ = std::fs::remove_file(&file);
            return;
        }
        let voce = |a: &Attiva| {
            let fermi: Vec<Value> = a.fermi.iter().map(|x| json!([x.file.display().to_string(), x.disco, x.visto])).collect();
            json!({ "campi": a.valori, "disco": a.visti.disco, "verso": a.visti.verso, "fermi": fermi })
        };
        let voci: Vec<Value> = self.attive.iter().map(voce).collect();
        // le righe che si vedono stanno sul disco di adesso, le altre sul loro
        let di_adesso = |m: &Mossa| {
            let sua = self.attive.iter().find(|a| m.0.parent() == Some(&a.cfg.cartella));
            sua.map_or("", |a| a.visti.disco.as_str())
        };
        let in_lista = self.tab.righe.iter().map(|r| (di_adesso(&r.ogg), &r.ogg));
        let lista: Vec<[String; 3]> = in_lista
            .chain(self.attive.iter().flat_map(|a| a.attesa.iter().map(|(disco, m)| (disco.as_str(), m))))
            .map(|(disco, (da, a))| [da.display().to_string(), a.display().to_string(), disco.to_string()])
            .collect();
        if let Ok(testo) = serde_json::to_string(&json!({ "osservazioni": voci, "lista": lista })) {
            let _ = organizer_core::condiviso::scrivi(&file, &testo);
        }
    }

    /// I file di una cartella che sono in lista ad aspettare l'ok.
    fn in_attesa(&self, cartella: &Path) -> Vec<PathBuf> {
        self.tab
            .righe
            .iter()
            .map(|r| r.ogg.0.clone())
            .filter(|p| p.parent().is_some_and(|c| sposta::stessa_cartella(c, cartella)))
            .collect()
    }

    /// Al posto del disco `disco` adesso si vede altro: le righe di quella cartella lo aspettano fuori dalla lista.
    /// Anche quelle che sembrano esserci ancora: e' un altro file con lo stesso nome.
    fn da_parte(&mut self, i: usize, disco: &str) {
        let Some(a) = self.attive.get_mut(i).filter(|_| !disco.is_empty()) else { return };
        let sua = |m: &Mossa| m.0.parent() == Some(&a.cfg.cartella);
        a.attesa.extend(self.tab.righe.iter().map(|r| &r.ogg).filter(|m| sua(m)).map(|m| (disco.to_string(), m.clone())));
        self.tab.togli(sua);
    }

    /// All'avvio del computer: riaccende le sorveglianze che erano accese, con gli stessi campi. Una
    /// cartella che adesso non si vede si riaccende lo stesso, e aspetta che torni.
    pub fn riaccendi(&mut self, f: &mut Finestra) {
        let Some(file) = file_acceso() else { return };
        let Ok(testo) = std::fs::read_to_string(&file) else { return };
        let Ok(Value::Object(dati)) = serde_json::from_str::<Value>(&testo) else { return };
        // fino alla 0.16 il file erano i campi di una cartella sola
        let di_prima = |v: &Value| {
            let di = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let fermo = |x: &Value| {
                Some(Fermo { file: PathBuf::from(x[0].as_str()?), disco: x[1].as_str()?.to_string(), visto: x[2].as_f64()? })
            };
            let fermi = v.get("fermi").and_then(Value::as_array).into_iter().flatten();
            DiPrima { dischi: ["disco", "verso"].map(di), fermi: fermi.filter_map(fermo).collect() }
        };
        let voci: Vec<(Map<String, Value>, DiPrima)> = match dati.get("osservazioni").and_then(Value::as_array) {
            Some(elenco) => elenco
                .iter()
                .filter_map(|v| Some((v.get("campi")?.as_object().cloned()?, di_prima(v))))
                .collect(),
            None => vec![(dati.clone(), Default::default())],
        };
        let riga = |r: &Value| {
            let mossa = (PathBuf::from(r[0].as_str()?), PathBuf::from(r[1].as_str()?));
            Some((r[2].as_str().unwrap_or_default().to_string(), mossa))
        };
        let lista = dati.get("lista").and_then(Value::as_array).into_iter().flatten();
        let mut lista: Vec<(String, Mossa)> = lista.filter_map(riga).collect();
        self.senza_domanda = true;
        for (campi, di_prima) in voci {
            self.campi.metti_valori(&campi, false);
            if self.gia_accesa().is_none() {
                self.di_prima = di_prima;
                self.alterna(f);
            }
        }
        self.di_prima = Default::default();
        // le righe aspettano la lettura della loro cartella; quelle delle cartelle spente tornano in lista subito
        let mut mancano = Vec::new();
        for i in 0..self.attive.len() {
            let Some(a) = self.attive.get_mut(i) else { continue };
            let madri: HashSet<PathBuf> = lista.iter().filter_map(|(_, m)| Some(m.0.parent()?.to_path_buf())).collect();
            let sue: Vec<PathBuf> = madri.into_iter().filter(|c| a.stessa(c, &a.cfg.cartella)).collect();
            for (disco, (da, verso)) in lista.extract_if(.., |(_, m)| m.0.parent().is_some_and(|c| sue.iter().any(|s| s == c))) {
                let da = da.file_name().map_or(da.clone(), |n| a.cfg.cartella.join(n)); // scritta com'e' adesso
                a.attesa.push((disco, (da, verso)));
            }
            if a.da_leggere {
                mancano.push(a.cfg.cartella.display().to_string());
            } else {
                self.prima_lettura(i);
            }
        }
        for (_, mossa) in lista {
            self.aggiungi(mossa);
        }
        self.senza_domanda = false;
        if !self.attive.is_empty() {
            self.ricorda_accesa();
        }
        if !mancano.is_empty() {
            f.stato(tf("{0} non raggiungibile", &[&mancano.join(", ")]));
        } else if !self.tab.is_empty() {
            f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
        }
    }

    /// Quello che si sa di ogni cartella: lo passa alla copia nuova quella che le lascia il posto. Una mai
    /// letta non c'e'.
    pub fn visti(&self) -> BTreeMap<String, Stato> {
        let letta = self.attive.iter().filter(|a| !a.da_leggere);
        letta.map(|a| (a.cfg.cartella.display().to_string(), a.visti.clone())).collect()
    }

    /// Appena riaccesa dalla copia nuova: si va avanti da quello che sapeva l'altra. Chi aspettava ancora, o
    /// e' arrivato mentre non guardava nessuno, conta come nuovo. Le cartelle che non sono in elenco restano
    /// come si sono riaccese.
    pub fn continua_da(&mut self, visti: &BTreeMap<String, Stato>) {
        for i in 0..self.attive.len() {
            let Some(a) = self.attive.get_mut(i) else { continue };
            let Some(v) = visti.get(&a.cfg.cartella.display().to_string()) else { continue };
            let di_ora = std::mem::replace(&mut a.visti, v.clone()).disco;
            if !std::mem::take(&mut a.da_leggere) && di_ora != v.disco {
                self.da_parte(i, &di_ora); // l'altra vedeva un altro disco: queste righe non sono sue
            }
        }
    }

    /// La sorveglianza della cartella scritta nel campo, se c'e'. Col campo vuoto e una sola
    /// accesa, quella.
    fn gia_accesa(&self) -> Option<usize> {
        let testo = self.campi.testo("cartella");
        let testo = testo.trim().trim_matches('"');
        if testo.is_empty() {
            return (self.attive.len() == 1).then_some(0);
        }
        self.attive.iter().position(|a| a.stessa(&a.cfg.cartella, Path::new(testo)))
    }

    /// «Avvia / Ferma»: vale per la cartella scritta nel campo.
    pub fn alterna(&mut self, f: &mut Finestra) {
        if let Some(i) = self.gia_accesa() {
            self.ferma(i, f);
            return;
        }
        let Some(cfg) = self.leggi_campi(f) else { return };
        if cfg.auto && !self.senza_domanda {
            f.chiedi::<Osserva>(
                &t("Osserva"),
                t("Ogni file nuovo e fermo verrà spostato senza chiedere.\nSi può annullare dal Registro. Avviare?"),
                move |s, f| s.accendi(cfg, f),
            );
        } else {
            self.accendi(cfg, f);
        }
    }

    /// Spegne una sorveglianza. I file in attesa restano in lista.
    fn ferma(&mut self, i: usize, f: &mut Finestra) {
        self.attive.remove(i);
        self.attiva = !self.attive.is_empty();
        self.stato_testo = match self.attive.len() {
            0 => t("Spenta."),
            1 => t("Accesa: guardo la cartella."),
            n => tf("Accesa: guardo {0} cartelle.", &[&n]),
        };
        self.ricorda_accesa();
        f.stato(self.stato_testo.clone());
    }

    /// Le scelte dei campi, gia' controllate; `None` con il messaggio di cosa manca.
    fn leggi_campi(&mut self, f: &mut Finestra) -> Option<Cfg> {
        let scritta = self.campi.testo("cartella");
        let scritta = scritta.trim().trim_matches('"');
        let c = if self.senza_domanda && !scritta.is_empty() {
            PathBuf::from(scritta) // riaccesa: se adesso non si vede, aspetta che torni
        } else {
            self.campi.cartella_valida("cartella", f, "cartella da osservare")?
        };
        let dest = self.campi.testo("destinazione");
        if dest.trim().is_empty() {
            f.attenzione("Master Organizer", t("Scegli la cartella da osservare e dove smistare."));
            return None;
        }
        let (Some(ogni), Some(stabile)) = (secondi(&self.campi.testo("ogni")), secondi(&self.campi.testo("stabile")))
        else {
            f.attenzione("Master Organizer", t("I tempi sono numeri di secondi."));
            return None;
        };
        let cfg = Cfg {
            cartella: c,
            destinazione: PathBuf::from(dest.trim().trim_matches('"')),
            regola: REGOLE.get(self.campi.indice("regola")).map_or("estensione", |r| r.1),
            est: lista_est(&self.campi.testo("est")),
            ogni: ogni.max(2.0),
            stabile: stabile.max(0.0),
            auto: self.campi.indice("modo") == 1,
            uguali: match self.campi.indice("uguali") {
                1 => Uguali::Sostituisci,
                2 => Uguali::Lascia,
                _ => Uguali::Affianca,
            },
        };
        if cfg.auto && self.in_tondo(&cfg) {
            let testo = t("Così i file girerebbero in tondo fra le cartelle osservate: scegli un'altra destinazione.");
            f.attenzione("Master Organizer", testo);
            return None;
        }
        Some(cfg)
    }

    fn accendi(&mut self, cfg: Cfg, f: &mut Finestra) {
        let DiPrima { dischi, fermi } = std::mem::take(&mut self.di_prima);
        let mut visti = Stato::coi_dischi(dischi);
        if !self.senza_domanda {
            let _ = osserva::si_arriva_a(&mut visti.verso, &cfg.destinazione); // si ricorda su che disco sta
        }
        // i file che ci sono adesso sono «già presenti»: non si propongono mai...
        let manca = osserva::leggi(&cfg.cartella, &mut visti, self.adesso, cfg.stabile, true, &cfg.est[..]).is_none();
        let cartella = cfg.cartella.clone();
        // ...tranne quelli che stavano gia' aspettando l'ok: restano, con le scelte di adesso
        if !manca {
            let attesa: Vec<PathBuf> = self.in_attesa(&cartella).into_iter().filter(|p| p.is_file()).collect();
            self.tab.togli(|m| m.0.parent().is_some_and(|c| sposta::stessa_cartella(c, &cartella)));
            self.aspettavano(&attesa, &mut visti, &cfg);
            riprendi(&fermi, &mut visti);
        }
        let gia = visti.gia_presenti();
        let (cartella, sposta_da_solo) = (cfg.cartella.clone(), cfg.auto);
        let prossimo = Instant::now() + Duration::from_secs_f64(cfg.ogni);
        self.attive.push(Attiva {
            cfg,
            valori: self.campi.valori(false),
            visti,
            prossimo,
            manca,
            da_leggere: manca,
            attesa: Vec::new(),
            fermi,
            sonda: None,
        });
        self.attiva = true;
        self.ricorda_accesa();
        self.stato_testo = match self.attive.len() {
            1 => t("Accesa: guardo la cartella."),
            n => tf("Accesa: guardo {0} cartelle.", &[&n]),
        };
        // il messaggio in basso non resta quello di prima
        match self.tab.len() {
            0 => f.stato(self.stato_testo.clone()),
            n => f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&n])),
        }
        f.ctx().request_repaint();
        // riaccesa all'avvio del programma (senza domande): i presenti restano dove sono
        if !gia.is_empty() && !self.senza_domanda {
            let domanda = if sposta_da_solo {
                tf("Ci sono già {0} file in questa cartella. Sposto anche loro?", &[&gia.len()])
            } else {
                tf("Ci sono già {0} file in questa cartella. Li metto in lista?", &[&gia.len()])
            };
            f.chiedi::<Osserva>(&t("Osserva"), domanda, move |s, f| s.prendi_presenti(&cartella, &gia, f));
        }
    }

    /// I file che aspettavano gia' l'ok non sono «già presenti»: tornano in lista.
    fn aspettavano(&mut self, file: &[PathBuf], visti: &mut Stato, cfg: &Cfg) {
        arrivati(file, visti);
        self.in_lista(file, cfg);
    }

    /// La prima lettura riuscita di una cartella che all'accensione non si vedeva, o il ritorno del suo disco.
    fn prima_lettura(&mut self, i: usize) {
        let Some(a) = self.attive.get_mut(i) else { return };
        a.da_leggere = false;
        let mut visti = std::mem::take(&mut a.visti);
        // solo quelle del disco che si vede: un file con quel nome su un altro disco e' un altro file
        let sue: Vec<(String, Mossa)> = a.attesa.extract_if(.., |(disco, _)| e_il_suo(disco, &visti.disco)).collect();
        let (presenti, assenti): (Vec<_>, Vec<_>) = sue.into_iter().partition(|(_, m)| m.0.is_file());
        // appena letto e gia' non si vede piu': il disco se n'e' andato adesso
        let letto = |p: &Path| visti.file.get(&p.display().to_string()).is_some_and(|v| v.manca.is_none());
        a.attesa.extend(assenti.into_iter().filter(|(_, m)| letto(&m.0)));
        let attesa: Vec<PathBuf> = presenti.into_iter().map(|(_, m)| m.0).collect();
        let cfg = a.cfg.clone();
        self.aspettavano(&attesa, &mut visti, &cfg);
        if let Some(a) = self.attive.get_mut(i) {
            riprendi(&a.fermi, &mut visti);
            a.visti = visti;
        }
        self.ricorda_accesa();
    }

    /// «Sì» alla domanda dell'accensione: i file gia' presenti contano come nuovi.
    fn prendi_presenti(&mut self, cartella: &Path, file: &[PathBuf], f: &mut Finestra) {
        let Some(a) = self.attive.iter_mut().find(|a| sposta::stessa_cartella(&a.cfg.cartella, cartella)) else {
            return;
        };
        arrivati(file, &mut a.visti);
        // chi sposta da solo li prende al prossimo giro; gli altri li vedono subito in lista
        if !a.cfg.auto {
            let cfg = a.cfg.clone();
            self.in_lista(file, &cfg);
            self.ricorda_accesa();
            f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
        }
        f.ctx().request_repaint();
    }

    /// Mette in lista (ad aspettare l'ok) i file che non ci sono gia'.
    fn in_lista(&mut self, file: &[PathBuf], cfg: &Cfg) {
        if file.iter().all(|p| self.tab.righe.iter().any(|r| r.ogg.0 == *p)) {
            return; // il piano guarda la destinazione: a rete spenta terrebbe ferma la finestra a ogni giro
        }
        let Ok(mosse) = osserva::piano(file, cfg.regola, &cfg.destinazione) else { return };
        for mossa in mosse {
            self.aggiungi(mossa);
        }
    }

    /// Una riga in lista, se non c'e' gia'. `false` = il file non si legge.
    fn aggiungi(&mut self, (da, a): Mossa) -> bool {
        if self.tab.righe.iter().any(|r| r.ogg.0 == da) {
            return true;
        }
        let Ok(md) = da.metadata() else { return false };
        let valori = vec![nome(&da), a.display().to_string(), analisi::misura(md.len() as f64)];
        self.tab.aggiungi((da, a), valori, Come::default());
        true
    }

    /// Con `nuova` accesa i file girerebbero in tondo fra le cartelle che spostano da sole?
    fn in_tondo(&self, nuova: &Cfg) -> bool {
        let dentro = |a: &Attiva, cartella: &Path, di: &Path| cartella.ancestors().any(|c| a.stessa(c, di));
        let mut da_vedere = vec![nuova.destinazione.clone()];
        let mut visti = vec![false; self.attive.len()];
        while let Some(destinazione) = da_vedere.pop() {
            for (i, a) in self.attive.iter().enumerate() {
                if visti[i] || !a.cfg.auto || !dentro(a, &a.cfg.cartella, &destinazione) {
                    continue;
                }
                visti[i] = true;
                if dentro(a, &nuova.cartella, &a.cfg.destinazione) {
                    return true;
                }
                da_vedere.push(a.cfg.destinazione.clone());
            }
        }
        false
    }

    /// Un controllo di tutte le cartelle (`_tick` di Python).
    pub fn giro(&mut self, f: &mut Finestra) {
        for i in 0..self.attive.len() {
            self.giro_di(i, f);
        }
    }

    /// Un controllo di una cartella. Mai un errore che ferma la finestra: diventa il testo
    /// accanto ai tempi.
    fn giro_di(&mut self, i: usize, f: &mut Finestra) {
        if f.occupato() {
            return;
        }
        let adesso = self.adesso;
        let Some(a) = self.attive.get_mut(i) else { return };
        if a.manca && !a.tornata() {
            return;
        }
        let cfg = a.cfg.clone();
        let disco = a.visti.disco.clone();
        let letti = osserva::leggi(&cfg.cartella, &mut a.visti, adesso, cfg.stabile, a.da_leggere, &cfg.est[..]);
        a.manca = letti.is_none();
        let Some(pronti) = letti else {
            a.prossimo = Instant::now() + RIPROVA;
            return;
        };
        let cambiato = a.visti.disco != disco;
        if a.visti.messi_da_parte > 0 {
            f.stato(tf("{0} file c'erano già e restano dove sono: per smistarli usa Sposta.", &[&a.visti.messi_da_parte]));
        }
        if cambiato {
            self.da_parte(i, &disco);
        }
        let Some(a) = self.attive.get_mut(i) else { return };
        let suo = |disco: &str| e_il_suo(disco, &a.visti.disco);
        if a.da_leggere || a.attesa.iter().any(|(d, _)| suo(d)) || (cambiato && a.fermi.iter().any(|x| suo(&x.disco))) {
            self.prima_lettura(i);
        } else {
            // spostati, cancellati o rimessi da altri: non aspettano piu' (col loro disco al suo posto, se no non si sa)
            let quanti = a.fermi.len();
            let ancora = |p: &Path| a.visti.file.get(&p.display().to_string()).is_some_and(|v| !v.gia);
            a.fermi.retain(|x| !suo(&x.disco) || ancora(&x.file));
            if cambiato || a.fermi.len() != quanti {
                self.ricorda_accesa(); // al prossimo avvio si sa se manca
            }
        }
        // spostato o cancellato da altri: via dalla lista. Solo in questa cartella, appena letta: le
        // altre potrebbero non vedersi, e le guarda il loro giro
        let altre: Vec<PathBuf> = self.attive.iter().map(|a| a.cfg.cartella.clone()).filter(|c| *c != cfg.cartella).collect();
        let prima = self.tab.len();
        self.tab.togli(|m| !altre.iter().any(|c| m.0.parent() == Some(c)) && !m.0.exists());
        if self.tab.len() != prima {
            self.ricorda_accesa();
            f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
        }
        if pronti.is_empty() {
            return;
        }
        // al mio ok: quelli gia' in lista non tolgono il posto agli altri
        let in_lista: HashSet<&Path> = if cfg.auto { HashSet::new() } else { self.tab.righe.iter().map(|r| r.ogg.0.as_path()).collect() };
        let primi: Vec<PathBuf> = pronti.iter().filter(|p| !in_lista.contains(p.as_path())).take(50).cloned().collect();
        if !cfg.auto {
            let prima = self.tab.len();
            self.in_lista(&primi, &cfg);
            // chi non ha un posto non si richiede a ogni giro, finche' non cambia
            let in_lista: HashSet<&Path> = self.tab.righe.iter().map(|r| r.ogg.0.as_path()).collect();
            let fuori = primi.iter().filter(|p| !in_lista.contains(p.as_path()) && osserva::senza_posto(p, cfg.regola, &cfg.destinazione));
            let fuori: Vec<String> = fuori.map(|p| p.display().to_string()).collect();
            if let Some(a) = self.attive.get_mut(i) {
                fuori.iter().for_each(|k| _ = a.visti.file.get_mut(k).map(|v| v.lasciato = true));
            }
            if self.tab.len() != prima {
                self.ricorda_accesa();
                f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
            }
            return;
        }
        let (scelta, cartella) = (cfg.uguali, cfg.cartella.clone());
        let Some(a) = self.attive.get_mut(i) else { return };
        let (mut verso, disco, mut fermi) = (a.visti.verso.clone(), a.visti.disco.clone(), a.fermi.clone());
        // tutti quelli arrivati e non ancora spostati: anche quelli del gruppo dopo, se ci si ferma prima
        let gia: HashSet<&Path> = a.fermi.iter().filter(|x| e_il_suo(&x.disco, &disco)).map(|x| x.file.as_path()).collect(); // possono essere migliaia
        fermi.extend(pronti.iter().filter(|p| !gia.contains(p.as_path())).map(|p| {
            let visto = a.visti.file.get(&p.display().to_string()).map_or(0.0, |v| v.visto);
            Fermo { file: p.clone(), disco: disco.clone(), visto }
        }));
        // scritti prima di cominciare: se il computer si spegne a meta', al riavvio non sono «già presenti»
        if a.fermi != fermi {
            a.fermi = fermi.clone();
            self.ricorda_accesa();
        }
        f.in_fondo::<Osserva, Result<Fatto, (String, Vec<Fermo>)>>(
            &t("Sposta (cartella osservata)"),
            true,
            move |ferma, av| {
                let arrivo = osserva::disco_c_e(&cfg.destinazione).and_then(|()| osserva::si_arriva_a(&mut verso, &cfg.destinazione));
                if let Err(perche) = arrivo {
                    return Ok(Err((perche, fermi)));
                }
                let mosse = osserva::piano(&primi, cfg.regola, &cfg.destinazione)?;
                // chi non ha un posto (data illeggibile) resta dov'e', senza richiederlo a ogni giro. Chi adesso non
                // si legge proprio (disco staccato, rete caduta) no: si riprova
                let senza_posto = |p: &PathBuf| !mosse.iter().any(|m| m.0 == *p) && osserva::senza_posto(p, cfg.regola, &cfg.destinazione);
                let mut lasciati: Vec<PathBuf> = primi.iter().filter(|p| senza_posto(p)).cloned().collect();
                let g = av.come_fn();
                let doppi = if scelta == Uguali::Affianca { Vec::new() } else { sposta::identici(&mosse, Some(ferma)) };
                if scelta == Uguali::Lascia {
                    lasciati.extend(doppi.iter().filter_map(|&i| mosse.get(i).map(|m| m.0.clone())));
                }
                let (mosse, sostituire) = sposta::con_uguali(mosse, &doppi, scelta);
                let r = sposta::esegui_sostituendo(&mosse, &sostituire, false, None, Some(ferma), Some(&g));
                // si dimentica solo chi e' andato davvero: uno che non si vede piu' puo' essere su un disco appena tolto
                fermi.retain(|x| !e_il_suo(&x.disco, &disco) || (!lasciati.contains(&x.file) && !r.andati.contains(&x.file)));
                Ok(Ok(Fatto { r, lasciati, verso, fermi }))
            },
            move |s, esito, f| {
                let a = s.attive.iter_mut().find(|a| a.cfg.cartella == cartella);
                let Fatto { r, lasciati, verso, fermi } = match esito {
                    Ok(fatto) => fatto,
                    Err((perche, fermi)) => {
                        // staccato il disco dove si smista: i file aspettano dove sono
                        if let Some(a) = a {
                            a.prossimo = Instant::now() + RIPROVA;
                            a.fermi = fermi;
                        }
                        s.ricorda_accesa();
                        f.stato(perche);
                        return;
                    }
                };
                if let Some(a) = a {
                    // quelli lasciati dove sono non si ripropongono, finche' non cambiano
                    for p in &lasciati {
                        if let Some(v) = a.visti.file.get_mut(&p.display().to_string()) {
                            v.lasciato = true;
                        }
                    }
                    if a.visti.verso != verso || a.fermi != fermi {
                        (a.visti.verso, a.fermi) = (verso, fermi);
                        s.ricorda_accesa();
                    }
                }
                let mut stato = tf("Osserva: spostati {0}.", &[&r.fatti]);
                if !r.errori.is_empty() {
                    stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                }
                f.stato(stato);
            },
        );
    }

    /// «Sposta gli spuntati».
    pub fn esegui(&mut self, f: &mut Finestra) {
        // la lista si riempie da sola: vale con le opzioni di adesso
        self.tab.metti_firma(self.campi.firma());
        let firma = self.campi.firma();
        let mosse: Vec<Mossa> = self.tab.scelti(f, &firma).into_iter().filter(|m| m.0.exists()).cloned().collect();
        if mosse.is_empty() {
            return;
        }
        // staccato il disco dove si smista: le righe aspettano
        for a in &mut self.attive {
            let sua = |m: &Mossa| m.0.parent() == Some(&a.cfg.cartella) && m.1.starts_with(&a.cfg.destinazione);
            if mosse.iter().any(sua)
                && let Err(perche) = osserva::si_arriva_a(&mut a.visti.verso, &a.cfg.destinazione)
            {
                f.attenzione(&t("Osserva"), format!("{perche}\n\n{}", t("Le righe restano in lista: quando è a posto premi di nuovo «Sposta gli spuntati».")));
                return;
            }
        }
        // le righe sono nate in momenti diversi: due non devono avere lo stesso posto
        let mosse = sposta::piano(mosse);
        uguali::esegui::<Osserva>(
            f,
            &t("Sposta"),
            mosse,
            false,
            None,
            move |s, r, f| {
                let mut stato = tf("Spostati {0}.", &[&r.fatti]);
                if !r.errori.is_empty() {
                    stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                }
                f.stato(stato);
                if !r.errori.is_empty() {
                    let primi: Vec<&str> = r.errori.iter().take(20).map(String::as_str).collect();
                    f.attenzione(&t("Osserva"), primi.join("\n"));
                }
                s.tab.togli(|m| r.andati.contains(&m.0)); // gli altri aspettano ancora
                s.ricorda_accesa();
            },
        );
    }
}

impl Scheda for Osserva {
    fn titolo(&self) -> &'static str {
        "Osserva"
    }

    fn sezione(&self) -> &'static str {
        "Osserva"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn automazione_attiva(&self) -> bool {
        self.attiva
    }

    fn riaccendi_da_sistema(&mut self, f: &mut Finestra) {
        self.riaccendi(f);
    }

    fn tic(&mut self, f: &mut Finestra) {
        if !self.attiva {
            return;
        }
        // una cartella per passaggio: le altre scadute al prossimo
        let ora = Instant::now();
        if let Some(i) = self.attive.iter().position(|a| a.prossimo <= ora) {
            self.attive[i].prossimo = ora + Duration::from_secs_f64(self.attive[i].cfg.ogni);
            self.giro_di(i, f);
        }
        if let Some(quando) = self.attive.iter().map(|a| a.prossimo).min() {
            f.ctx().request_repaint_after(quando.saturating_duration_since(ora));
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella da osservare"));
        self.campi.cartella(ui, p, "destinazione", &t("Smista in"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Come"));
            self.campi.tendina(ui, "regola", "", 170.0);
            self.campi.campo(ui, "est", &t("solo estensioni"), 110.0);
            self.campi.tendina(ui, "modo", "", 280.0);
            if self.campi.indice("modo") == 1 {
                self.campi.tendina(ui, "uguali", &t("file identici"), 260.0);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Tempi"));
            self.campi.campo(ui, "ogni", &t("controlla ogni (s)"), 40.0);
            self.campi.campo(ui, "stabile", &t("file fermo da (s)"), 52.0);
            ui.label(RichText::new(&self.stato_testo).color(p.tenue));
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia / Ferma", "Sposta gli spuntati"], true) {
            Some(0) => self.alterna(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        let mut spegni = None;
        for (i, a) in self.attive.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if ui.add(Pulsante::new(t("Ferma"), p)).clicked() {
                    spegni = Some(i);
                }
                let modo = t(MODI[usize::from(a.cfg.auto)]);
                let mut testo = format!("{} → {} · {modo}", a.cfg.cartella.display(), a.cfg.destinazione.display());
                if a.manca {
                    testo = format!("{testo} · {}", tf("{0} non raggiungibile", &[&a.cfg.cartella.display()]));
                }
                ui.label(RichText::new(testo).color(p.tenue));
            });
        }
        if let Some(i) = spegni {
            self.ferma(i, f);
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/osserva.rs"]
mod prove;
