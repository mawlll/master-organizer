// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Operazioni sicure sui file: cestino (mai cancellazione definitiva), nomi liberi (mai
//! sovrascrivere), registro delle mosse per poterle annullare.
//!
//! Regole che tutto il resto del programma deve seguire (vedi PORTING.md):
//! - spostare o rinominare un file di chi usa il programma SOLO con [`rinomina_esclusiva`],
//!   [`metti_senza_sovrascrivere`], [`sposta_file`], [`sposta_a_due_fasi`]: in Rust
//!   `std::fs::rename` e `std::fs::copy` SOSTITUISCONO una destinazione che esiste;
//! - cancellare = [`cestino`], mai `fs::remove_file` su un file di chi usa il programma.

mod cestino;
mod registro;
pub mod rimessi;
pub(crate) mod sistema;

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::base::{con_nome, radice, suffisso, testo};
use crate::lingua::{t, tf};

pub use crate::ambiente::cartella_dati;
pub(crate) use cestino::peso;
#[cfg(all(windows, feature = "giochi"))]
pub(crate) use sistema::largo;
#[cfg(target_os = "android")]
pub(crate) use cestino::cestino_android;
pub use cestino::{
    GiroCestino, PostoCestino, cestino, ci_sta_nel_cestino, giro_cestino, posto_cestino, scrivi_registro_cestino,
    senza_cestino, troppo_lungo_per_il_cestino,
};
pub use registro::{
    RipristinoIncompleto, annulla_cestino, annulla_registro, elenco_registri, ripristino_incompleto, scrivi_registro,
    sposta_a_due_fasi,
};
#[cfg(feature = "tag")]
pub(crate) use registro::{adesso, riscrivi, scrivi_nuovo};
#[cfg(unix)]
pub(crate) use sistema::uid;

/// Quando il file e' arrivato dov'e' o e' cambiato l'ultima volta, nome e cartella compresi: uno
/// spostamento non tocca le date di modifica e creazione, questa si'.
pub fn cambiato(p: &Path, m: &fs::Metadata) -> Option<std::time::SystemTime> {
    if crate::innesto!("sicuro.senza_cambiato", bool) == Some(true) {
        return None;
    }
    sistema::cambiato(p, m)
}

// --- pezzi finti dei collaudi (il `mock.patch` di Python) ----------------------------------------

/// `rinomina_esclusiva` finta: `Some(errore)` la fa fallire, `None` lascia fare quella vera.
pub type RinominaFinta = Arc<dyn Fn(&Path, &Path) -> Option<io::Error> + Send + Sync>;
/// `shutil.copy2` finto (copia di `da` nel temporaneo).
pub type CopiaFinta = Arc<dyn Fn(&Path, &Path) -> io::Result<()> + Send + Sync>;
/// `os.unlink` finto: `Some(errore)` lo fa fallire, `None` lascia fare quello vero.
pub type CancellaFinta = Arc<dyn Fn(&Path) -> Option<io::Error> + Send + Sync>;
/// Osservatore: chiamato al posto di `os.fsync` (`sicuro.fsync`) o prima di ogni `chmod` (`sicuro.chmod`).
pub type Osserva = Arc<dyn Fn(&Path) + Send + Sync>;

/// File che il sistema crea da solo in ogni cartella: mai doppioni, mai differenze fra cartelle.
pub const DI_SISTEMA: [&str; 4] = [".ds_store", "thumbs.db", "desktop.ini", ".localized"];

/// True per i file di servizio di Finder ed Esplora risorse (.DS_Store, ._nome sui dischi
/// non Apple, Thumbs.db, desktop.ini): non sono dati dell'utente.
pub fn di_sistema(nome: &str) -> bool {
    DI_SISTEMA.contains(&nome.to_lowercase().as_str()) || nome.starts_with("._")
}

/// I caratteri che Windows non ammette nei nomi (piu' quelli di controllo, da 0 a 31).
pub const CARATTERI_VIETATI: &str = "<>:\"/\\|?*";

/// True se `c` sta in `CARATTERI_VIETATI` di Python (compresi i caratteri di controllo).
pub fn carattere_vietato(c: char) -> bool {
    CARATTERI_VIETATI.contains(c) || u32::from(c) < 32
}

/// Windows: il file arriva «da fuori» (Mark of the Web), come un file scaricato dal browser.
pub fn segna_da_fuori(p: &Path) {
    #[cfg(windows)]
    {
        let mut flusso = p.as_os_str().to_owned();
        flusso.push(":Zone.Identifier");
        let _ = std::fs::write(std::path::PathBuf::from(flusso), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = p;
}

/// I nomi che Windows riserva ai dispositivi.
pub const NOMI_RISERVATI: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

// --- nomi ------------------------------------------------------------------------

/// None se il nome va bene su Windows, altrimenti il motivo.
pub fn problema_nome(nome: &str) -> Option<String> {
    if nome.is_empty() || nome == "." || nome == ".." {
        return Some(t("nome vuoto"));
    }
    if nome.chars().any(carattere_vietato) {
        return Some(t("carattere non ammesso"));
    }
    if nome.ends_with([' ', '.']) {
        return Some(t("finisce con spazio o punto"));
    }
    let primo = nome.split('.').next().unwrap_or("").to_uppercase();
    if NOMI_RISERVATI.contains(&primo.trim_end()) {
        return Some(t("nome riservato di Windows"));
    }
    if nome.chars().count() > 240 {
        return Some(t("nome troppo lungo"));
    }
    None
}

// --- camminare nelle cartelle senza uscirne --------------------------------------------

/// Nomi trovati (e saltati) che Windows non sa toccare: chi mostra il risultato li annuncia
/// ([`annuncia_storti`]) e svuota.
pub static NOMI_STORTI: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn storti() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    NOMI_STORTI.lock().unwrap_or_else(|e| e.into_inner())
}

/// Annota un nome saltato perche' storto (`NOMI_STORTI.add`).
pub fn segna_storto(percorso: &Path) {
    storti().insert(testo(percorso));
}

/// Quanti nomi storti sono stati annotati (senza azzerare).
pub fn quanti_storti() -> usize {
    storti().len()
}

/// Svuota l'elenco dei nomi storti (`NOMI_STORTI.clear()`).
pub fn azzera_storti() {
    storti().clear();
}

/// Su Windows un nome che finisce con punto o spazio (creato da Linux, WSL, rete) e' un altro
/// file per scandir ma lo STESSO di quello senza punto per ogni altra funzione: cestinare
/// `a.` mandava al Cestino `a`. Questi nomi non entrano mai nei piani.
pub fn nome_storto(nome: &str) -> bool {
    crate::ambiente::windows() && nome.ends_with([' ', '.'])
}

/// Come nome_storto, ma guarda anche le cartelle sopra: Windows toglie il punto finale da
/// OGNI pezzo del percorso, quindi `dir.\x.txt` diventerebbe `dir\x.txt`, un altro file.
pub fn percorso_storto(p: &Path) -> bool {
    testo(p).replace('/', "\\").split('\\').any(|x| !matches!(x, "" | "." | "..") && nome_storto(x))
}

/// Testo per l'utente sui nomi saltati dall'ultimo lavoro (vuoto se nessuno), e azzera.
pub fn annuncia_storti() -> String {
    let n = {
        let mut s = storti();
        let n = s.len();
        s.clear();
        n
    };
    match n {
        0 => String::new(),
        1 => t("1 nome con punto o spazio in fondo saltato: Windows non lo gestisce. \
                Si sistema dalla sezione «Nomi problematici»."),
        _ => tf(
            "{0} nomi con punto o spazio in fondo saltati: Windows non li gestisce. \
             Si sistemano dalla sezione «Nomi problematici».",
            &[&n],
        ),
    }
}

/// True per collegamenti simbolici e giunzioni NTFS: portano altrove (fuori dalla cartella
/// scelta, o dentro se stessa all'infinito) e lo stesso file sembrerebbe un suo doppione.
/// I file di OneDrive "solo online" hanno anche loro un reparse point ma non sono collegamenti.
///
/// In Rust `is_symlink()` su Windows vale per ogni reparse point «surrogato di nome»: collegamenti
/// simbolici, giunzioni (`IO_REPARSE_TAG_MOUNT_POINT`) e i collegamenti di WSL; mai per OneDrive.
pub fn collegamento(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Come `rglob("*")` (o `iterdir`) ma senza mai entrare in collegamenti e giunzioni, che non
/// vengono nemmeno restituiti. Cartelle illeggibili: annotate in `errori` se dato.
/// Le voci di ogni cartella escono in ordine di nome; le sottocartelle si visitano a pila
/// (l'ultima trovata per prima), come in Python.
pub fn tutti<'a>(radice: &Path, sottocartelle: bool, errori: Option<&'a mut Vec<String>>) -> Tutti<'a> {
    Tutti { pila: vec![radice.to_path_buf()], pronti: Vec::new(), sottocartelle, errori, intera: radice == Path::new("/") }
}

/// L'iteratore di [`tutti`].
pub struct Tutti<'a> {
    pila: Vec<PathBuf>,
    /// le voci della cartella in corso, al contrario (si prendono dalla fine)
    pronti: Vec<PathBuf>,
    sottocartelle: bool,
    errori: Option<&'a mut Vec<String>>,
    /// si legge tutto `/` (vedi [`gia_dalla_radice`])
    intera: bool,
}

impl Tutti<'_> {
    fn errore(&mut self, s: String) {
        if let Some(e) = self.errori.as_deref_mut() {
            e.push(s);
        }
    }

    /// Legge una cartella: None se illeggibile (anche a meta').
    fn leggi(d: &Path) -> Option<Vec<fs::DirEntry>> {
        let mut voci = Vec::new();
        for v in fs::read_dir(d).ok()? {
            voci.push(v.ok()?);
        }
        voci.sort_by_key(|v| v.file_name());
        Some(voci)
    }
}

impl Iterator for Tutti<'_> {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        loop {
            if let Some(p) = self.pronti.pop() {
                return Some(p);
            }
            let d = self.pila.pop()?;
            let Some(voci) = Self::leggi(&d) else {
                self.errore(testo(&d));
                continue;
            };
            let mut trovati = Vec::with_capacity(voci.len());
            for v in voci {
                let p = v.path();
                if nome_storto(&v.file_name().to_string_lossy()) {
                    segna_storto(&p);
                    self.errore(testo(&p));
                    continue;
                }
                let tipo = v.file_type();
                let link = match &tipo {
                    Ok(t) => t.is_symlink(),
                    Err(_) => collegamento(&p),
                };
                if link || (self.intera && gia_dalla_radice(&p)) {
                    continue;
                }
                if self.sottocartelle && tipo.is_ok_and(|t| t.is_dir()) {
                    self.pila.push(p.clone());
                }
                trovati.push(p);
            }
            trovati.reverse();
            self.pronti = trovati;
        }
    }
}

/// Un passo di [`cammina`]: `(cartella, sottocartelle, file, collegamenti)` di `os.walk`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passo {
    pub cartella: PathBuf,
    pub cartelle: Vec<OsString>,
    pub file: Vec<OsString>,
    /// collegamenti e nomi storti: mai toccati, e la cartella che li contiene non e' vuota
    pub collegamenti: Vec<OsString>,
}

/// Il disco dei dati del Mac: dentro ci sono di nuovo `/Users`, `/Applications` e le altre.
const DATI_MAC: &str = "/System/Volumes/Data";

/// Sul Mac le cartelle di `/` come `/Users` sono le stesse di `/System/Volumes/Data/Users`, senza
/// essere collegamenti: leggendo tutto `/` si conterebbero (e si cancellerebbero) due volte.
/// Vero per la seconda strada di una cartella che si legge gia' dalla prima.
pub fn gia_dalla_radice(p: &Path) -> bool {
    cfg!(target_os = "macos") && gemella(p, Path::new(DATI_MAC), Path::new("/"))
}

/// `p`, che sta sotto `sotto`, e' proprio la cartella con lo stesso percorso sotto `radice`?
#[cfg(unix)]
fn gemella(p: &Path, sotto: &Path, radice: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(resto) = p.strip_prefix(sotto).ok().filter(|r| !r.as_os_str().is_empty()) else { return false };
    // senza seguire i collegamenti: di la' un collegamento non si legge, quindi qui la cartella serve
    let chi = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    chi(p).is_some_and(|c| chi(&radice.join(resto)) == Some(c))
}

#[cfg(not(unix))]
fn gemella(_: &Path, _: &Path, _: &Path) -> bool {
    false
}

#[cfg(all(test, unix))]
#[test]
fn la_stessa_cartella_da_due_strade() {
    let p = crate::prova::Prova::nuova();
    for c in ["dati/vera", "vera", "dati/solo_qui"] {
        fs::create_dir_all(p.d.join(c)).unwrap();
    }
    // «sotto» scritto facendo il giro: la stessa cartella raggiunta da due percorsi
    let giro = p.d.join("dati/..");
    assert!(gemella(&giro.join("vera"), &giro, &p.d));
    assert!(!gemella(&p.d.join("dati/vera"), &p.d.join("dati"), &p.d), "stesso nome, cartelle diverse");
    assert!(!gemella(&p.d.join("dati/solo_qui"), &p.d.join("dati"), &p.d));
    assert!(!gemella(&giro, &giro, &p.d), "la cartella dei dati stessa si legge");
}

/// Come `os.walk` ma senza entrare in collegamenti e giunzioni: (cartella, sottocartelle,
/// file, collegamenti). I collegamenti si contano a parte: una cartella che ne contiene
/// uno non e' vuota. Cartelle illeggibili annotate in `errori`. Ordine delle voci: quello del
/// sistema (come `os.walk`); `dal_fondo` = prima le cartelle piu' in fondo.
pub fn cammina<'a>(radice: &Path, dal_fondo: bool, errori: Option<&'a mut Vec<String>>) -> Cammina<'a> {
    let mut c = Cammina { pila: vec![radice.to_path_buf()], errori, fondo: None, intera: radice == Path::new("/") };
    if dal_fondo {
        // si prendono dalla fine: l'ultimo letto esce per primo
        let tutti: Vec<Passo> = c.by_ref().collect();
        c.fondo = Some(tutti);
    }
    c
}

/// L'iteratore di [`cammina`].
pub struct Cammina<'a> {
    pila: Vec<PathBuf>,
    errori: Option<&'a mut Vec<String>>,
    /// con `dal_fondo`: tutti i passi gia' letti (escono dall'ultimo)
    fondo: Option<Vec<Passo>>,
    /// si legge tutto `/` (vedi [`gia_dalla_radice`])
    intera: bool,
}

impl Iterator for Cammina<'_> {
    type Item = Passo;

    fn next(&mut self) -> Option<Passo> {
        if let Some(f) = self.fondo.as_mut() {
            return f.pop();
        }
        loop {
            let radice = self.pila.pop()?;
            let mut cartelle = Vec::new();
            let mut file = Vec::new();
            let mut link_c = Vec::new();
            let mut link_f = Vec::new();
            let mut storti_qui = Vec::new();
            let Ok(lettura) = fs::read_dir(&radice) else {
                if let Some(e) = self.errori.as_deref_mut() {
                    e.push(testo(&radice));
                }
                continue;
            };
            let mut rotta = false;
            for v in lettura {
                let Ok(v) = v else {
                    rotta = true;
                    break;
                };
                let nome = v.file_name();
                let p = v.path();
                let tipo = v.file_type();
                let link = match &tipo {
                    Ok(t) => t.is_symlink(),
                    Err(_) => collegamento(&p),
                };
                // os.walk segue i collegamenti per dire se sono cartelle
                let e_cartella =
                    if link { fs::metadata(&p).is_ok_and(|m| m.is_dir()) } else { tipo.is_ok_and(|t| t.is_dir()) };
                if nome_storto(&nome.to_string_lossy()) {
                    storti_qui.push((e_cartella, nome.clone()));
                }
                match (e_cartella, link || (e_cartella && self.intera && gia_dalla_radice(&p))) {
                    (true, true) => link_c.push(nome.clone()),
                    (false, true) => link_f.push(nome.clone()),
                    _ => {}
                }
                if e_cartella {
                    cartelle.push(nome);
                } else {
                    file.push(nome);
                }
            }
            if rotta {
                if let Some(e) = self.errori.as_deref_mut() {
                    e.push(testo(&radice));
                }
                continue;
            }
            // come Python: collegamenti fra le cartelle, poi fra i file, poi i nomi storti
            // (prima quelli delle cartelle, poi quelli dei file)
            for (_, n) in &storti_qui {
                segna_storto(&radice.join(n));
            }
            let mut collegamenti = link_c;
            collegamenti.extend(link_f);
            collegamenti.extend(storti_qui.iter().filter(|(c, _)| *c).map(|(_, n)| n.clone()));
            collegamenti.extend(storti_qui.into_iter().filter(|(c, _)| !*c).map(|(_, n)| n));
            cartelle.retain(|d| !collegamenti.contains(d));
            file.retain(|f| !collegamenti.contains(f));
            // le sottocartelle si visitano nell'ordine in cui sono state trovate
            for d in cartelle.iter().rev() {
                self.pila.push(radice.join(d));
            }
            return Some(Passo { cartella: radice, cartelle, file, collegamenti });
        }
    }
}

/// Data di modifica (ora locale), o None se il file ne ha una impossibile (archivi: anno 1601).
pub fn data_modifica(p: &Path) -> Option<chrono::NaiveDateTime> {
    // collaudi: true = «data impossibile» per ogni file (patch di data_modifica che torna None)
    if crate::innesto!("sicuro.data_impossibile", bool) == Some(true) {
        return None;
    }
    let quando = fs::metadata(p).ok()?.modified().ok()?;
    let secondi = match quando.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok()?,
        Err(e) => {
            // prima del 1970: su Windows Python non la sa leggere
            if cfg!(windows) {
                return None;
            }
            -i64::try_from(e.duration().as_secs()).ok()?
        }
    };
    let locale = chrono::DateTime::from_timestamp(secondi, 0)?.with_timezone(&chrono::Local);
    let anno = chrono::Datelike::year(&locale);
    // limiti di datetime di Python (e su Windows della funzione di sistema: anno 3000)
    let massimo = if cfg!(windows) { 3000 } else { 9999 };
    if !(1..=massimo).contains(&anno) {
        return None;
    }
    let nano = quando.duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    Some(locale.naive_local() + chrono::Duration::nanoseconds(i64::from(nano)))
}

/// True se qualcosa occupa il nome, anche un collegamento rotto (`os.path.lexists`).
pub fn occupato(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Primo nome libero: 'x.pdf', poi 'x (2).pdf', 'x (3).pdf'...
/// `occupati` = percorsi gia' promessi nello stesso piano (minuscoli).
pub fn nome_libero(dest: &Path, occupati: Option<&mut HashSet<String>>) -> PathBuf {
    let mut locale = HashSet::new();
    let occupati = occupati.unwrap_or(&mut locale);
    let (r, s) = (radice(dest), suffisso(dest));
    let mut cand = dest.to_path_buf();
    let mut n: u64 = 2;
    // lexists: anche un collegamento rotto occupa il nome (exists() lo darebbe per libero)
    while occupato(&cand) || occupati.contains(&testo(&cand).to_lowercase()) {
        cand = con_nome(dest, &format!("{r} ({n}){s}"));
        n = n.saturating_add(1);
    }
    occupati.insert(testo(&cand).to_lowercase());
    cand
}

/// `os.path.abspath`: assoluto e senza `.`/`..`, senza risolvere i collegamenti.
pub fn assoluto(p: &Path) -> PathBuf {
    let a = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if cfg!(windows) {
        return a; // GetFullPathNameW ha gia' tolto . e ..
    }
    let mut out = PathBuf::new();
    for c in a.components() {
        match c {
            Component::ParentDir => {
                let _ = out.pop();
            }
            Component::CurDir => {}
            altro => out.push(altro.as_os_str()),
        }
    }
    out
}

/// Un percorso letto da un registro come lo scriverebbe `str(Path(...))`: separatori del
/// sistema, niente doppi separatori ne' `.` in mezzo.
pub fn come_pathlib(s: &str) -> PathBuf {
    Path::new(s).components().collect()
}

/// Un nome a caso di `n` cifre esadecimali (`uuid.uuid4().hex[:n]`).
pub fn esadecimale(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    static CONTATORE: AtomicU64 = AtomicU64::new(0);
    let mut s = String::new();
    while s.len() < n {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(CONTATORE.fetch_add(1, Ordering::Relaxed));
        let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        h.write_u128(ora);
        h.write_u32(std::process::id());
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s.truncate(n);
    s
}

// --- spostamenti ----------------------------------------------------------------

/// Rinomina che non sovrascrive MAI: se `a` esiste da' un errore `AlreadyExists`.
/// Windows: `MoveFileExW` senza «sostituisci» lo rifiuta da solo. Linux/macOS: la rinomina del
/// sistema sovrascriverebbe, quindi link + unlink (il link fallisce se `a` esiste); su dischi
/// senza link (FAT/exFAT) la rinomina «esclusiva» del sistema, e dove manca anche quella
/// controllo e rinomina, come in Python.
pub fn rinomina_esclusiva(da: &Path, a: &Path) -> io::Result<()> {
    if let Some(finta) = crate::innesto!("sicuro.rinomina_esclusiva", RinominaFinta)
        && let Some(e) = finta(da, a)
    {
        return Err(e);
    }
    rinomina_esclusiva_vera(da, a)
}

#[cfg(windows)]
fn rinomina_esclusiva_vera(da: &Path, a: &Path) -> io::Result<()> {
    sistema::rinomina_senza_sostituire(da, a)
}

#[cfg(unix)]
fn rinomina_esclusiva_vera(da: &Path, a: &Path) -> io::Result<()> {
    let esiste = || io::Error::new(ErrorKind::AlreadyExists, testo(a));
    // controllo e rinomina: solo dove il sistema non sa fare di meglio
    let ripiego = || -> io::Result<()> {
        match sistema::rinomina_esclusiva_sistema(da, a) {
            Some(r) => r,
            None => {
                if occupato(a) {
                    return Err(esiste());
                }
                fs::rename(da, a)
            }
        }
    };
    if da.is_dir() {
        return ripiego();
    }
    // hard_link di Rust non segue i collegamenti (linkat senza AT_SYMLINK_FOLLOW)
    match fs::hard_link(da, a) {
        Ok(()) => fs::remove_file(da),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        Err(_) => ripiego(),
    }
}

#[cfg(not(any(windows, unix)))]
fn rinomina_esclusiva_vera(da: &Path, a: &Path) -> io::Result<()> {
    if occupato(a) {
        return Err(io::Error::new(ErrorKind::AlreadyExists, testo(a)));
    }
    fs::rename(da, a)
}

/// True se l'errore dice «dischi diversi» (`errno.EXDEV`).
pub fn tra_dischi(e: &io::Error) -> bool {
    e.kind() == ErrorKind::CrossesDevices || (cfg!(unix) && e.raw_os_error() == Some(18))
}

/// Porta un file temporaneo al primo nome libero a partire da `dest`; ritorna il nome usato.
pub fn metti_senza_sovrascrivere(tmp: &Path, dest: &Path) -> io::Result<PathBuf> {
    let mut occupati = HashSet::new();
    let mut tentativi: u32 = 0;
    loop {
        let finale = nome_libero(dest, Some(&mut occupati));
        match rinomina_esclusiva(tmp, &finale) {
            Ok(()) => return Ok(finale),
            // comparso nel frattempo: nome successivo (con un limite: mai un giro infinito)
            Err(e) if e.kind() == ErrorKind::AlreadyExists && tentativi < 100_000 => tentativi += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Un nome temporaneo libero accanto a `p` (`.orgtmp_<10 cifre><suffisso>`).
fn temporaneo_accanto(p: &Path, suffisso_di: &Path) -> PathBuf {
    loop {
        let tmp = con_nome(p, &format!(".orgtmp_{}{}", esadecimale(10), suffisso(suffisso_di)));
        if !occupato(&tmp) {
            return tmp;
        }
    }
}

/// Sposta (o copia) un file senza sovrascrivere e senza lasciare mezzi file: fra dischi
/// diversi si copia in un temporaneo accanto alla destinazione, che prende il nome vero solo
/// a copia finita; l'originale si toglie per ultimo.
pub fn sposta_file(da: &Path, a: &Path, copia: bool) -> io::Result<()> {
    if percorso_storto(da) || percorso_storto(a) {
        return Err(io::Error::other(tf(
            "nome con punto o spazio in fondo, Windows lo confonderebbe con un altro: {0}",
            &[&da.display()],
        )));
    }
    // anche un collegamento rotto occupa il posto
    if occupato(a) {
        return Err(io::Error::new(ErrorKind::AlreadyExists, tf("esiste già: {0}", &[&a.display()])));
    }
    if !copia && stesso_disco(da, a) {
        match rinomina_esclusiva(da, a) {
            Ok(()) => return Ok(()),
            Err(e) if !tra_dischi(&e) => return Err(e),
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(da).is_ok_and(|m| m.file_type().is_symlink()) {
        // si sposta il collegamento, non il bersaglio
        crea_collegamento(da, a)?;
    } else {
        let tmp = temporaneo_accanto(a, a);
        let esito = (|| -> io::Result<()> {
            copia2(da, &tmp)?;
            sul_disco(&tmp)?; // prima di togliere l'originale
            if fs::metadata(&tmp)?.len() != fs::metadata(da)?.len() {
                return Err(io::Error::other(t("copia incompleta")));
            }
            rinomina_esclusiva(&tmp, a)
        })();
        if tmp.exists()
            && let Err(e2) = togli_nostro(&tmp)
            && esito.is_ok()
        {
            return Err(e2);
        }
        esito?;
    }
    if copia {
        return Ok(());
    }
    let mut modo: Option<Permissions> = None;
    let esito = togli_sola_lettura(da).and_then(|prima| {
        modo = prima;
        rimuovi(da)
    });
    if let Err(e) = esito {
        if let Some(m) = modo {
            // non cancellato: torna in sola lettura com'era
            let _ = chmod(da, m);
        }
        let _ = togli_nostro(a); // l'originale resta: niente doppioni
        return Err(e);
    }
    Ok(())
}

/// Solo Windows rifiuta di cancellare un «sola lettura»: li' lo si toglie e si ritorna il modo
/// di prima (per rimetterlo se la cancellazione fallisce). Altrove i permessi non si toccano.
fn togli_sola_lettura(da: &Path) -> io::Result<Option<Permissions>> {
    #[cfg(windows)]
    {
        let perm = fs::symlink_metadata(da)?.permissions();
        if perm.readonly() {
            chmod(da, scrivibile(perm.clone()))?;
            return Ok(Some(perm));
        }
        Ok(None)
    }
    #[cfg(not(windows))]
    {
        let _ = da;
        Ok(None)
    }
}

/// `os.symlink(os.readlink(da), a)`: un collegamento uguale a `da` in `a`.
fn crea_collegamento(da: &Path, a: &Path) -> io::Result<()> {
    let bersaglio = fs::read_link(da)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(bersaglio, a)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        let cartella = fs::symlink_metadata(da).is_ok_and(|m| m.file_type().is_symlink_dir());
        if cartella {
            std::os::windows::fs::symlink_dir(bersaglio, a)
        } else {
            std::os::windows::fs::symlink_file(bersaglio, a)
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (bersaglio, a);
        Err(io::Error::from(ErrorKind::Unsupported))
    }
}

/// `shutil.copy2`: contenuto, date e permessi; il temporaneo non deve esistere (mai sopra).
pub(crate) fn copia2(da: &Path, tmp: &Path) -> io::Result<()> {
    if let Some(finta) = crate::innesto!("sicuro.copy2", CopiaFinta) {
        return finta(da, tmp);
    }
    let md = fs::metadata(da)?;
    let mut sorgente = File::open(da)?;
    let mut copia = OpenOptions::new().write(true).create_new(true).open(tmp)?;
    io::copy(&mut sorgente, &mut copia)?;
    let mut tempi = fs::FileTimes::new();
    if let Ok(m) = md.modified() {
        tempi = tempi.set_modified(m);
    }
    if let Ok(a) = md.accessed() {
        tempi = tempi.set_accessed(a);
    }
    copia.set_times(tempi)?;
    drop(copia);
    fs::set_permissions(tmp, md.permissions())
}

/// I permessi con la scrittura per il proprietario (`modo | S_IWRITE`).
pub(crate) fn scrivibile(perm: Permissions) -> Permissions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Permissions::from_mode(perm.mode() | 0o200)
    }
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)] // solo fuori da Unix: toglie l'attributo «sola lettura»
    {
        let mut p = perm;
        p.set_readonly(false);
        p
    }
}

/// `os.chmod` (un collaudo puo' guardare chi viene toccato).
fn chmod(p: &Path, perm: Permissions) -> io::Result<()> {
    if let Some(osserva) = crate::innesto!("sicuro.chmod", Osserva) {
        osserva(p);
    }
    fs::set_permissions(p, perm)
}

/// `os.unlink`: toglie un file o un collegamento (su Windows anche un collegamento a cartella).
fn rimuovi(p: &Path) -> io::Result<()> {
    if let Some(finta) = crate::innesto!("sicuro.unlink", CancellaFinta)
        && let Some(e) = finta(p)
    {
        return Err(e);
    }
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) => {
            if cfg!(windows) && fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink() && m.is_dir()) {
                return fs::remove_dir(p);
            }
            Err(e)
        }
    }
}

/// fsync anche di una copia in sola lettura (copy2 le ha dato il modo dell'originale).
pub fn sul_disco(p: &Path) -> io::Result<()> {
    let modo = fs::metadata(p)?.permissions();
    chmod(p, scrivibile(modo.clone()))?;
    let esito = (|| -> io::Result<()> {
        let f = OpenOptions::new().read(true).write(true).open(p)?;
        if let Some(finto) = crate::innesto!("sicuro.fsync", Osserva) {
            finto(p);
            return Ok(());
        }
        f.sync_all()
    })();
    let indietro = chmod(p, modo);
    esito?;
    indietro
}

/// Cancella una copia fatta da noi (copy2 le ha dato anche il "sola lettura").
pub fn togli_nostro(p: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
        #[cfg(unix)]
        let perm = {
            use std::os::unix::fs::PermissionsExt;
            Permissions::from_mode(0o600) // S_IWRITE | S_IREAD
        };
        #[cfg(not(unix))]
        let perm = scrivibile(fs::metadata(p)?.permissions());
        chmod(p, perm)?;
    }
    rimuovi(p)
}

/// True se `b` (anche non ancora esistente) sta sullo stesso disco di `a`: li' basta rinominare.
pub fn stesso_disco(a: &Path, b: &Path) -> bool {
    if let Some(finto) = crate::innesto!("sicuro.stesso_disco", bool) {
        return finto;
    }
    let mut su = b.to_path_buf();
    while !su.exists() {
        match su.parent() {
            Some(sopra) if !sopra.as_os_str().is_empty() => su = sopra.to_path_buf(),
            Some(_) => su = PathBuf::from("."),
            None => break,
        }
    }
    match (numero_disco(a, false), numero_disco(&su, true)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// `st_dev` (`segui` = segue i collegamenti, come `os.stat`).
pub(crate) fn numero_disco(p: &Path, segui: bool) -> io::Result<u64> {
    #[cfg(windows)]
    {
        sistema::numero_disco(p, segui)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = if segui { fs::metadata(p)? } else { fs::symlink_metadata(p)? };
        Ok(m.dev())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (p, segui);
        Err(io::Error::from(ErrorKind::Unsupported))
    }
}

#[cfg(test)]
mod prove;
