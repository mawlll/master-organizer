// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pezzi comuni a tutti i moduli: errori, «ferma», avanzamento, percorsi come in `pathlib`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Gli errori del nucleo. Corrispondenza con le eccezioni Python:
/// `OSError` (e figli) = `Io`, `ValueError` = `Valore`, `RuntimeError` = `Esecuzione`.
/// I messaggi di `Valore` ed `Esecuzione` sono gia' tradotti: si mostrano cosi' come sono.
#[derive(Debug, thiserror::Error)]
pub enum Errore {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Valore(String),
    #[error("{0}")]
    Esecuzione(String),
    /// Adesso no, piu' tardi forse si': chi lavora da solo riprova.
    #[error("{0}")]
    PerOra(String),
    /// Lavoro fermato da chi usa il programma.
    #[error("annullato")]
    Annullato,
}

impl Errore {
    pub fn valore(messaggio: impl Into<String>) -> Self {
        Errore::Valore(messaggio.into())
    }

    pub fn esecuzione(messaggio: impl Into<String>) -> Self {
        Errore::Esecuzione(messaggio.into())
    }

    /// Il tipo dell'errore di sistema (`FileNotFoundError` = `NotFound`, `FileExistsError` =
    /// `AlreadyExists`, `PermissionError` = `PermissionDenied`), se e' un errore di sistema.
    pub fn tipo_io(&self) -> Option<std::io::ErrorKind> {
        match self {
            Errore::Io(e) => Some(e.kind()),
            _ => None,
        }
    }
}

pub type Esito<T> = Result<T, Errore>;

/// Aggiunge il percorso al messaggio di un errore di sistema (come fa `OSError` in Python).
pub fn con_percorso(e: std::io::Error, p: &Path) -> std::io::Error {
    std::io::Error::new(e.kind(), format!("{e}: {}", p.display()))
}

/// Il `threading.Event` con cui chi usa il programma ferma un lavoro lungo (`annulla_evento`).
/// Si clona: tutte le copie vedono lo stesso stato.
#[derive(Clone, Debug, Default)]
pub struct Ferma(Arc<AtomicBool>);

impl Ferma {
    pub fn nuovo() -> Self {
        Self::default()
    }

    /// Chiede di fermarsi (`set()`).
    pub fn ferma(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// True se e' stato chiesto di fermarsi (`is_set()`).
    pub fn richiesto(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Torna allo stato iniziale (`clear()`).
    pub fn azzera(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// `avanzamento(fatti, totale)`: chiamata durante un lavoro lungo; `None` = nessuno ascolta.
pub type Avanzamento<'a> = Option<&'a (dyn Fn(usize, usize) + Sync)>;

/// `avanzamento(fatti, totale, unità)`: unità vuota = elementi contati, «MB» = megabyte letti.
pub type AvanzamentoMb<'a> = Option<&'a (dyn Fn(usize, usize, &str) + Sync)>;

// --- percorsi come in pathlib -------------------------------------------------------------------

/// `str(percorso)`. Un nome che non e' Unicode valido perde i caratteri rotti: quei file sono
/// «storti» e non vanno toccati (vedi `sicuro::nome_storto`).
pub fn testo(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `p.name`: l'ultimo pezzo del percorso ("" se non c'e').
pub fn nome(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `p.stem`: il nome senza l'ultima estensione.
pub fn radice(p: &Path) -> String {
    p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `p.suffix`: l'ultima estensione CON il punto (".pdf"); "" se non c'e' (".bashrc" non ne ha).
pub fn suffisso(p: &Path) -> String {
    p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default()
}

/// `p.suffix.lower()`.
pub fn suffisso_minuscolo(p: &Path) -> String {
    suffisso(p).to_lowercase()
}

/// `p.with_name(nome)`.
pub fn con_nome(p: &Path, nome: &str) -> PathBuf {
    p.with_file_name(nome)
}

/// `p.with_suffix(suffisso)`: `suffisso` con il punto (".jpg") oppure "" per toglierlo.
pub fn con_suffisso(p: &Path, suffisso: &str) -> PathBuf {
    p.with_extension(suffisso.strip_prefix('.').unwrap_or(suffisso))
}

/// L'ordine di `sorted()` sui percorsi di `pathlib`: pezzo per pezzo, e su Windows senza
/// distinguere maiuscole e minuscole (`str.lower()`), come fa Python.
pub fn confronta_percorsi(a: &Path, b: &Path) -> std::cmp::Ordering {
    let pezzi = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| {
                let s = c.as_os_str().to_string_lossy();
                if cfg!(windows) { s.to_lowercase() } else { s.into_owned() }
            })
            .collect()
    };
    pezzi(a).cmp(&pezzi(b))
}

/// `sorted(percorsi)` di Python (vedi [`confronta_percorsi`]); ordine stabile.
pub fn ordina_percorsi(percorsi: &mut [PathBuf]) {
    percorsi.sort_by(|a, b| confronta_percorsi(a, b));
}

/// Nome provvisorio «.orgtmp_<10 cifre esadecimali><coda>» dentro `cartella`, diverso a ogni
/// chiamata (come `uuid4().hex[:10]` di Python). Chi lo usa lo crea in modo esclusivo.
pub fn nome_provvisorio(cartella: &Path, coda: &str) -> PathBuf {
    use std::sync::atomic::AtomicU64;
    use std::time::{SystemTime, UNIX_EPOCH};
    static CONTA: AtomicU64 = AtomicU64::new(0);
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mescola = ns
        ^ (u64::from(std::process::id()) << 24)
        ^ CONTA.fetch_add(1, Ordering::SeqCst).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    cartella.join(format!(".orgtmp_{:010x}{coda}", mescola & 0xff_ffff_ffff))
}

/// Un pezzo dell'ordine naturale: testo in minuscolo o numero (cifre senza zeri davanti).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pezzo {
    Testo(String),
    Numero(usize, String),
}

impl PartialOrd for Pezzo {
    fn partial_cmp(&self, altro: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(altro))
    }
}

impl Ord for Pezzo {
    fn cmp(&self, altro: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering as O;
        match (self, altro) {
            (Pezzo::Numero(la, a), Pezzo::Numero(lb, b)) => la.cmp(lb).then_with(|| a.cmp(b)),
            (Pezzo::Testo(a), Pezzo::Testo(b)) => a.cmp(b),
            (Pezzo::Numero(..), Pezzo::Testo(_)) => O::Less,
            (Pezzo::Testo(_), Pezzo::Numero(..)) => O::Greater,
        }
    }
}

/// «file 2» prima di «file 10» (come `re.split(r"(\d+)")` di Python).
pub fn naturale(s: &str) -> Vec<Pezzo> {
    static CIFRE: std::sync::LazyLock<Option<regex::Regex>> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\d+").ok());
    let mut out = Vec::new();
    let mut ultimo = 0;
    if let Some(r) = CIFRE.as_ref() {
        for m in r.find_iter(s) {
            out.push(Pezzo::Testo(s[ultimo..m.start()].to_lowercase()));
            let cifre = m.as_str().trim_start_matches('0');
            out.push(Pezzo::Numero(cifre.chars().count(), cifre.to_string()));
            ultimo = m.end();
        }
    }
    out.push(Pezzo::Testo(s[ultimo..].to_lowercase()));
    out
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn percorsi_come_pathlib() {
        let p = Path::new("cartella").join("Foto.Estate.JPG");
        assert_eq!(nome(&p), "Foto.Estate.JPG");
        assert_eq!(radice(&p), "Foto.Estate");
        assert_eq!(suffisso(&p), ".JPG");
        assert_eq!(suffisso_minuscolo(&p), ".jpg");
        assert_eq!(suffisso(Path::new(".bashrc")), "");
        assert_eq!(radice(Path::new(".bashrc")), ".bashrc");
        assert_eq!(suffisso(Path::new("senza")), "");
        assert_eq!(nome(&con_nome(&p, "b.txt")), "b.txt");
        assert_eq!(nome(&con_suffisso(&p, ".png")), "Foto.Estate.png");
        assert_eq!(nome(&con_suffisso(&p, "")), "Foto.Estate");
        assert_eq!(nome(&con_suffisso(Path::new("senza"), ".x")), "senza.x");
    }

    #[test]
    fn ferma_condiviso_fra_le_copie() {
        let f = Ferma::nuovo();
        let copia = f.clone();
        assert!(!copia.richiesto());
        f.ferma();
        assert!(copia.richiesto());
        copia.azzera();
        assert!(!f.richiesto());
    }

    #[test]
    fn errori_con_tipo() {
        let e: Errore = std::io::Error::from(std::io::ErrorKind::NotFound).into();
        assert_eq!(e.tipo_io(), Some(std::io::ErrorKind::NotFound));
        assert_eq!(Errore::valore("no").to_string(), "no");
        assert_eq!(Errore::valore("no").tipo_io(), None);
    }

    #[test]
    fn nomi_provvisori_diversi() {
        let a = nome_provvisorio(Path::new("c"), ".zip");
        let b = nome_provvisorio(Path::new("c"), ".zip");
        assert_ne!(a, b);
        let n = nome(&a);
        assert!(n.starts_with(".orgtmp_") && n.ends_with(".zip") && n.len() == ".orgtmp_".len() + 10 + 4, "{n}");
    }
}
