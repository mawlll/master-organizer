// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scadenze: regole come «i file di Download piu' vecchi di 90 giorni vanno nel Cestino».
//!
//! Le regole si salvano; ogni giro mostra prima cosa e' scaduto. Di suo non cancella niente: il
//! giro automatico (una volta al giorno, a programma aperto) parte solo per le regole in cui
//! l'utente l'ha acceso, usa il Cestino e finisce nel Registro, quindi si annulla.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::base::{Avanzamento, Errore, Esito, Ferma, suffisso_minuscolo};
use crate::lingua::{t, tf};
use crate::spazio::disco::{dentro_sistema, intoccabile};
use crate::{impostazioni, pulizia, sicuro};

const CHIAVE: &str = "scadenze";
const CHIAVE_GIRO: &str = "scadenze_ultimo_giro";
/// Sotto un giorno una regola cancellerebbe quello che si sta usando.
pub const GIORNI: std::ops::RangeInclusive<u32> = 1..=3650;
/// Un giro automatico che trova piu' file di cosi' non parte: meglio che guardi una persona.
pub const TROPPI: usize = 500;

/// Una regola.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Regola {
    pub cartella: PathBuf,
    pub giorni: u32,
    /// «.zip» e simili, minuscole; vuoto = tutti i file
    #[serde(default)]
    pub estensioni: Vec<String>,
    #[serde(default)]
    pub sottocartelle: bool,
    /// il giro automatico puo' eseguirla
    #[serde(default)]
    pub da_sola: bool,
}

impl Regola {
    /// Controlla la regola prima di salvarla o usarla.
    pub fn controlla(&self) -> Esito<()> {
        if !GIORNI.contains(&self.giorni) {
            return Err(Errore::valore(t("Giorni: un numero fra 1 e 3650.")));
        }
        if !self.cartella.is_absolute() || intoccabile(&self.cartella) || dentro_sistema(&self.cartella) {
            return Err(Errore::valore(tf(
                "questa cartella non si può usare: {0}. Scegline una più precisa, per esempio Download.",
                &[&self.cartella.display()],
            )));
        }
        Ok(())
    }
}

/// «zip», «*.ZIP» e «.zip» sono la stessa estensione: «.zip».
pub fn estensioni_pulite(v: &[String]) -> Vec<String> {
    v.iter()
        .map(|e| e.trim().trim_start_matches(['*', '.']).to_lowercase())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .collect()
}

pub fn carica() -> Vec<Regola> {
    let v = impostazioni::leggi().get(CHIAVE).cloned().unwrap_or(Value::Null);
    let voci = v.as_array().cloned().unwrap_or_default();
    // una voce rovinata non deve portarsi via le altre
    voci.into_iter()
        .filter_map(|x| serde_json::from_value(x).ok())
        .map(|r: Regola| Regola { estensioni: estensioni_pulite(&r.estensioni), ..r })
        .filter(|r| r.controlla().is_ok())
        .collect()
}

pub fn salva(regole: &[Regola]) -> Esito<()> {
    impostazioni::metti(CHIAVE, json!(regole))
}

/// Un file scaduto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scaduto {
    pub file: PathBuf,
    pub byte: u64,
    pub giorni: u64,
}

/// Da quanti giorni il file sta li' senza che nessuno lo tocchi: conta la data piu' recente fra
/// modifica, creazione e arrivo nella cartella (un file appena scaricato o appena spostato qui porta
/// spesso la data di chi l'ha fatto).
fn eta(p: &Path, adesso: SystemTime) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok().filter(std::fs::Metadata::is_file)?;
    let modifica = m.modified().ok()?;
    let quando = m.created().map_or(modifica, |c| c.max(modifica));
    let quando = sicuro::cambiato(p, &m).map_or(quando, |c| c.max(quando));
    let giorni = adesso.duration_since(quando).map_or(0, |d| d.as_secs() / 86_400);
    Some((giorni, m.len()))
}

/// I file scaduti di una regola, i piu' vecchi prima. Nascosti e solo cloud restano fuori.
pub fn scaduti(r: &Regola, ferma: &Ferma) -> Esito<Vec<Scaduto>> {
    r.controlla()?;
    if !r.cartella.is_dir() {
        return Err(Errore::valore(tf("non c'è: {0}", &[&r.cartella.display()])));
    }
    let adesso = SystemTime::now();
    let mut out: Vec<Scaduto> = sicuro::tutti(&r.cartella, r.sottocartelle, None)
        .take_while(|_| !ferma.richiesto())
        .filter(|p| r.estensioni.is_empty() || r.estensioni.contains(&suffisso_minuscolo(p)))
        .filter(|p| !nascosto(p, &r.cartella) && !crate::nuvola::da_saltare(p))
        .filter_map(|p| {
            let (giorni, byte) = eta(&p, adesso)?;
            (giorni >= u64::from(r.giorni)).then_some(Scaduto { file: p, byte, giorni })
        })
        .collect();
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    out.sort_by(|a, b| b.giorni.cmp(&a.giorni).then_with(|| a.file.cmp(&b.file)));
    Ok(out)
}

/// File nascosti o del sistema, e quelli dentro una cartella nascosta (`.git`, `.venv`): mai.
fn nascosto(p: &Path, base: &Path) -> bool {
    if matches!(crate::base::nome(p).to_lowercase().as_str(), "desktop.ini" | "thumbs.db") {
        return true;
    }
    let dentro = p.strip_prefix(base).unwrap_or(p);
    let punto = dentro.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    punto || p.ancestors().take(dentro.components().count()).any(segnato_nascosto)
}

/// L'attributo «nascosto» o «di sistema» di Windows.
#[cfg(windows)]
fn segnato_nascosto(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & 0x6 != 0)
}

#[cfg(not(windows))]
fn segnato_nascosto(_: &Path) -> bool {
    false
}

/// Manda i file nel Cestino (un registro solo, annullabile). Ogni file si ricontrolla: se nel
/// frattempo e' stato toccato, resta.
pub fn esegui(scaduti: &[Scaduto], ferma: Option<&Ferma>, avanzamento: Avanzamento) -> (usize, Vec<String>) {
    let adesso = SystemTime::now();
    let ancora: Vec<PathBuf> = scaduti
        .iter()
        .filter(|s| eta(&s.file, adesso).is_some_and(|(g, b)| g >= s.giorni && b == s.byte))
        .map(|s| s.file.clone())
        .collect();
    pulizia::al_cestino(&ancora, ferma, avanzamento, Some(&tf("scadenze: {0} file", &[&ancora.len()])))
}

/// E' ora del giro automatico? Una volta al giorno, e solo se una regola lo vuole.
pub fn da_fare() -> bool {
    let ultimo = impostazioni::leggi().get(CHIAVE_GIRO).and_then(Value::as_u64).unwrap_or(0);
    let adesso = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs();
    (adesso >= ultimo.saturating_add(86_400) || adesso < ultimo) && carica().iter().any(|r| r.da_sola)
}

/// Il blocco del giro: `None` = lo sta gia' facendo un'altra copia. Si libera chiudendo il file.
fn blocco() -> Esito<Option<std::fs::File>> {
    let cartella = crate::ambiente::cartella_dati();
    std::fs::create_dir_all(&cartella)?;
    let f = std::fs::File::options().create(true).truncate(false).write(true).open(cartella.join("expiry.lock"))?;
    Ok(f.try_lock().is_ok().then_some(f))
}

/// Il giro automatico: (file nel Cestino, righe da mostrare). Segna la data anche se trova errori.
pub fn giro_automatico(ferma: &Ferma) -> Esito<(usize, Vec<String>)> {
    // due copie del programma aperte insieme: il giro lo fa una sola
    let Some(_mio) = blocco()? else { return Ok((0, Vec::new())) };
    let adesso = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs();
    impostazioni::metti(CHIAVE_GIRO, json!(adesso))?;
    let mut fatti = 0usize;
    let mut righe = Vec::new();
    for r in carica().iter().filter(|r| r.da_sola) {
        let v = match scaduti(r, ferma) {
            Ok(v) => v,
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(e) => {
                righe.push(e.to_string());
                continue;
            }
        };
        if v.len() > TROPPI {
            righe.push(tf("{0}: {1} file scaduti, troppi per farlo da sola. Controlla e premi tu.", &[
                &r.cartella.display(),
                &v.len(),
            ]));
            continue;
        }
        let (n, errori) = esegui(&v, Some(ferma), None);
        fatti += n;
        righe.extend(errori);
    }
    Ok((fatti, righe))
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    fn regola(p: &Prova, giorni: u32) -> Regola {
        Regola { cartella: p.d.join("Download"), giorni, ..Regola::default() }
    }

    /// Su Windows si cambia anche la data di creazione; altrove la creazione non si puo' falsare.
    #[cfg(windows)]
    fn invecchia(f: &Path, giorni: u64) {
        use std::os::windows::fs::FileTimesExt;
        let quando = SystemTime::now() - Duration::from_secs(giorni * 86_400 + 60);
        let file = std::fs::OpenOptions::new().write(true).open(f).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(quando).set_created(quando)).unwrap();
    }

    #[test]
    fn un_solo_giro_alla_volta() {
        let _p = Prova::nuova();
        let mio = blocco().unwrap();
        assert!(mio.is_some() && blocco().unwrap().is_none());
        assert_eq!(giro_automatico(&Ferma::nuovo()).unwrap(), (0, Vec::new()));
        drop(mio);
        assert!(blocco().unwrap().is_some());
    }

    #[cfg(windows)]
    #[test]
    fn trova_cestina_e_lascia_i_giovani() {
        let p = Prova::nuova();
        invecchia(&p.file("Download/vecchio.zip", "a"), 100);
        // le date sono vecchie ma il file e' arrivato adesso: resta
        assert!(scaduti(&regola(&p, 90), &Ferma::nuovo()).unwrap().is_empty());
        p.innesta("sicuro.senza_cambiato", true);
        invecchia(&p.file("Download/progetto/.git/objects/ab", "x"), 400);
        let segreto = p.file("Download/nascosta/dentro.zip", "x");
        invecchia(&segreto, 400);
        assert!(std::process::Command::new("attrib").arg("+h").arg(segreto.parent().unwrap()).status().unwrap().success());
        invecchia(&p.file("Download/vecchio.pdf", "bb"), 120);
        invecchia(&p.file("Download/desktop.ini", "x"), 400);
        invecchia(&p.file("Download/sotto/dentro.zip", "x"), 400);
        p.file("Download/nuovo.zip", "c");
        let mut r = regola(&p, 90);
        let v = scaduti(&r, &Ferma::nuovo()).unwrap();
        assert_eq!(v.iter().map(|s| (crate::base::nome(&s.file), s.giorni)).collect::<Vec<_>>(), vec![
            ("vecchio.pdf".to_string(), 120),
            ("vecchio.zip".to_string(), 100)
        ]);
        assert_eq!(estensioni_pulite(&["zip".into(), "*.PDF".into(), " .Exe ".into(), ".".into()]), [".zip", ".pdf", ".exe"]);
        r.estensioni = vec![".zip".into()];
        r.sottocartelle = true;
        let v = scaduti(&r, &Ferma::nuovo()).unwrap();
        assert_eq!(v.len(), 2);
        // toccato nel frattempo: resta
        std::fs::write(p.d.join("Download/vecchio.zip"), "riscritto").unwrap();
        let (n, errori) = esegui(&v, None, None);
        assert_eq!((n, errori.len()), (1, 0));
        assert!(p.d.join("Download/vecchio.zip").is_file() && !p.d.join("Download/sotto/dentro.zip").exists());
    }

    #[cfg(windows)]
    #[test]
    fn da_sola_solo_se_accesa_e_una_volta_al_giorno() {
        let p = Prova::nuova();
        p.innesta("sicuro.senza_cambiato", true);
        invecchia(&p.file("Download/vecchio.zip", "a"), 100);
        let mut r = regola(&p, 90);
        salva(std::slice::from_ref(&r)).unwrap();
        assert!(!da_fare());
        r.da_sola = true;
        salva(std::slice::from_ref(&r)).unwrap();
        assert_eq!(carica(), vec![r]);
        assert!(da_fare());
        assert_eq!(giro_automatico(&Ferma::nuovo()).unwrap(), (1, vec![]));
        assert!(!da_fare() && !p.d.join("Download/vecchio.zip").exists());
        for i in 0..=TROPPI {
            invecchia(&p.file(&format!("Download/{i}.txt"), "a"), 100);
        }
        let (n, righe) = giro_automatico(&Ferma::nuovo()).unwrap();
        assert_eq!((n, righe.len()), (0, 1));
    }

    #[test]
    fn regole_pericolose_rifiutate() {
        let p = Prova::nuova();
        p.file("Download/nuovo.zip", "c");
        assert!(scaduti(&regola(&p, 0), &Ferma::nuovo()).is_err());
        assert!(scaduti(&regola(&p, 1), &Ferma::nuovo()).unwrap().is_empty());
        let radice = if cfg!(windows) { "C:\\" } else { "/" };
        for c in [radice, "relativa", if cfg!(windows) { "C:\\Windows\\Temp" } else { "/etc/x" }] {
            assert!(Regola { cartella: c.into(), giorni: 5, ..Regola::default() }.controlla().is_err(), "{c}");
        }
        assert!(Regola { cartella: p.d.join("manca"), giorni: 5, ..Regola::default() }.controlla().is_ok());
    }
}
