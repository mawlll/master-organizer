// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salva i file da un disco che cede: copia da un'unità o da cartelle verso un ALTRO disco.
//!
//! - L'origine è SOLO LETTURA: si elenca e si apre in lettura, condividendo tutto. Niente file,
//!   registri, attributi o date scritti sull'origine.
//! - La destinazione non sta sullo stesso disco fisico dell'origine né dentro l'origine; se non si
//!   riesce a saperlo si rifiuta. Lo spazio si controlla prima e a ogni file.
//! - Ogni operazione sull'origine gira in un filo a parte con un tempo massimo: una lettura appesa
//!   si abbandona, il file si annota e si va avanti. Se l'origine sparisce o smette di rispondere
//!   ci si ferma; rilanciando, i file già copiati (dimensione e data) si saltano.
//! - Un file a metà ha la coda [`PARZIALE`] e prende il nome vero solo da intero. Un file diverso
//!   già presente non si sovrascrive: la copia va accanto, con un nome libero.
//! - Collegamenti e giunzioni non si seguono.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use crate::base::{Avanzamento, Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro;
use crate::smart::eventi;

mod dischi;
#[cfg(test)]
mod prove;

pub use dischi::{DischiFinti, dischi_di};

/// La coda di un file copiato a metà.
pub const PARZIALE: &str = ".organizer-parziale";
/// Spazio che resta comunque libero sulla destinazione.
pub const MARGINE: u64 = 64 * 1024 * 1024;
/// Tempo massimo di una singola operazione sull'origine.
pub const ATTESA: Duration = Duration::from_secs(30);
const PEZZO: usize = 1024 * 1024;
const BLOCCO: usize = 64 * 1024;
const TENTATIVI: usize = 2;
/// Operazioni appese una dopo l'altra, senza niente di riuscito in mezzo: il disco non risponde più.
const APPESI_MASSIMI: usize = 5;

/// Nei collaudi: guasti finti dell'origine. Riceve l'operazione («radice», «elenca», «apri»,
/// «leggi»), il percorso e la posizione; può rispondere con un errore o restare appeso.
pub type Guasto = Arc<dyn Fn(&str, &Path, u64) -> Option<io::Error> + Send + Sync>;

#[derive(Debug, Clone, Default)]
pub struct Opzioni {
    /// cartelle da copiare per prime (percorsi interi, o relativi a un'origine)
    pub priorita: Vec<String>,
    /// anche «$RECYCLE.BIN» e «System Volume Information»
    pub anche_sistema: bool,
    /// secondo giro, a blocchi, sui file non letti
    pub secondo_giro: bool,
    /// nel secondo giro i blocchi illeggibili diventano zeri (il file è segnato incompleto)
    pub zeri: bool,
    /// tempo massimo di una lettura; zero = [`ATTESA`]
    pub attesa: Duration,
}

/// Un file da salvare.
#[derive(Debug, Clone)]
pub struct Voce {
    pub origine: PathBuf,
    /// dove va, sotto la destinazione
    pub rel: PathBuf,
    /// quale origine
    pub radice: usize,
    pub byte: u64,
    pub modificato: Option<SystemTime>,
    creato: Option<SystemTime>,
    priorita: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problema {
    pub percorso: String,
    pub motivo: String,
}

fn problema(p: &Path, motivo: impl Into<String>) -> Problema {
    Problema { percorso: p.display().to_string(), motivo: motivo.into() }
}

/// Perché il lavoro si è fermato prima della fine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arresto {
    Utente,
    /// l'origine non c'è più
    Sparito,
    /// l'origine non risponde
    Appeso,
    /// la destinazione è piena o non accetta più file
    Destinazione,
    /// il disco di origine si dichiara non pronto o guasto: non si insiste
    NonPronto,
}

impl Arresto {
    pub fn testo(self) -> String {
        match self {
            Arresto::Utente => t("fermato dall'utente"),
            Arresto::Sparito => t("Il disco di origine non c'è più: ricollegalo e riprendi."),
            Arresto::Appeso => t("Il disco di origine non risponde più: spegnilo e riprova più tardi."),
            Arresto::Destinazione => t("La destinazione è piena o non accetta più file."),
            Arresto::NonPronto => t("Il disco di origine non è pronto o si è guastato: non insisto. Non scriverci, niente chkdsk. Se fa rumori meccanici ripetitivi spegnilo."),
        }
    }
}

/// Quello che c'è da salvare.
#[derive(Debug, Clone, Default)]
pub struct Elenco {
    pub origini: Vec<PathBuf>,
    /// già in ordine di copia: prima le cartelle prioritarie, poi i file piccoli
    pub file: Vec<Voce>,
    /// (percorso relativo, data) delle cartelle
    cartelle: Vec<(PathBuf, Option<SystemTime>)>,
    pub byte: u64,
    /// collegamenti, file solo cloud, cartelle di sistema
    pub saltati: Vec<Problema>,
    /// cartelle non lette
    pub illeggibili: Vec<Problema>,
    pub arresto: Option<Arresto>,
}

#[derive(Debug, Clone, Default)]
pub struct Rapporto {
    pub copiati: usize,
    pub byte: u64,
    /// già in destinazione (stessa dimensione e data)
    pub gia: usize,
    /// copiati con pezzi a zero
    pub incompleti: Vec<String>,
    pub saltati: Vec<Problema>,
    pub falliti: Vec<Problema>,
    /// file nemmeno tentati perché ci si è fermati
    pub rimasti: usize,
    pub arresto: Option<Arresto>,
    /// il rapporto scritto nella destinazione
    pub file: PathBuf,
}

// --- l'origine: tutto in un filo a parte, con un tempo massimo -------------------------------------

type Lavoro = Box<dyn FnOnce() + Send>;

enum Guaio {
    Errore(io::Error),
    Appeso,
    Fermato,
}

struct Operaio {
    filo: Option<(mpsc::Sender<Lavoro>, std::thread::JoinHandle<()>)>,
    attesa: Duration,
    ferma: Ferma,
    guasto: Option<Guasto>,
    appesi: usize,
    /// (origine, nome di adesso del suo disco)
    bersagli: Vec<(PathBuf, String)>,
}

impl Operaio {
    fn nuovo(attesa: Duration, ferma: Option<&Ferma>) -> Self {
        Operaio {
            filo: None,
            attesa: if attesa.is_zero() { ATTESA } else { attesa },
            ferma: ferma.cloned().unwrap_or_default(),
            guasto: crate::innesto!("salvataggio.guasto", Guasto),
            appesi: 0,
            bersagli: Vec::new(),
        }
    }

    fn esegui<T: Send + 'static>(
        &mut self,
        op: &'static str,
        percorso: &Path,
        posizione: u64,
        lavoro: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<T, Guaio> {
        if self.filo.is_none() {
            let (manda, ricevi) = mpsc::channel::<Lavoro>();
            let filo = std::thread::Builder::new()
                .name("organizer: lettura".into())
                .spawn(move || ricevi.into_iter().for_each(|l| l()))
                .map_err(Guaio::Errore)?;
            self.filo = Some((manda, filo));
        }
        let (manda, ricevi) = mpsc::channel();
        let (guasto, p) = (self.guasto.clone(), percorso.to_path_buf());
        let compito: Lavoro = Box::new(move || {
            let esito = match guasto.and_then(|g| g(op, &p, posizione)) {
                Some(e) => Err(e),
                None => lavoro(),
            };
            let _ = manda.send(esito);
        });
        if let Some((coda, _)) = &self.filo
            && coda.send(compito).is_err()
        {
            self.filo = None;
            return Err(Guaio::Errore(io::Error::other("thread")));
        }
        let via = Instant::now();
        loop {
            match ricevi.recv_timeout(Duration::from_millis(20)) {
                Ok(esito) => {
                    // un elenco o un attributo possono venire dalla memoria: non provano che il disco legge
                    if esito.is_ok() && op == "leggi" {
                        self.appesi = 0;
                    }
                    return esito.map_err(Guaio::Errore);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.filo = None;
                    return Err(Guaio::Errore(io::Error::other("panic")));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if self.ferma.richiesto() && via.elapsed() > Duration::from_millis(500) {
                self.abbandona();
                return Err(Guaio::Fermato);
            }
            if via.elapsed() >= self.attesa {
                self.abbandona();
                self.appesi += 1;
                return Err(Guaio::Appeso);
            }
        }
    }

    /// Lascia il filo alla sua lettura (chiedendo a Windows di annullarla).
    fn abbandona(&mut self) {
        if let Some((coda, filo)) = self.filo.take() {
            drop(coda);
            #[cfg(windows)]
            {
                use std::os::windows::io::AsRawHandle;
                // SAFETY: la maniglia del filo è valida finché `filo` vive; annullare una
                // lettura sincrona che non c'è non fa niente.
                unsafe {
                    windows_sys::Win32::System::IO::CancelSynchronousIo(filo.as_raw_handle());
                }
            }
            drop(filo);
        }
    }

    /// L'origine c'è ancora?
    /// L'errore dice che il disco sta male? Si ricorda per la sezione Salute; «non pronto» = smettere.
    fn guaio_del_disco(&self, radice: &Path, e: &io::Error) -> Option<Arresto> {
        let genere = eventi::classe(e)?;
        if let Some((_, dove)) = self.bersagli.iter().find(|(o, _)| o == radice) {
            eventi::annota(dove, genere);
        }
        (genere == eventi::Genere::NonPronto).then_some(Arresto::NonPronto)
    }

    /// Il nome di adesso dei dischi delle origini, chiesto prima che qualcosa si rompa.
    fn segna_bersagli(&mut self, origini: &[PathBuf]) {
        let tutte = origini.to_vec();
        self.bersagli = con_scadenza(ATTESA, move || {
            tutte.into_iter().filter_map(|o| eventi::bersaglio_di(&dischi::vero(&o)).map(|d| (o, d))).collect()
        })
        .unwrap_or_default();
    }

    fn radice_viva(&mut self, radice: &Path) -> Option<Arresto> {
        let p = largo(radice);
        match self.esegui("radice", radice, 0, move || {
            let mut voci = fs::read_dir(&p)?;
            voci.next().transpose().map(|_| ())
        }) {
            Ok(()) => None,
            Err(Guaio::Appeso) => Some(Arresto::Appeso),
            Err(Guaio::Fermato) => Some(Arresto::Utente),
            Err(Guaio::Errore(e)) => Some(self.guaio_del_disco(radice, &e).unwrap_or(Arresto::Sparito)),
        }
    }

    /// Dopo un errore o un'attesa: c'è motivo di fermare tutto?
    fn da_fermare(&mut self, radice: &Path) -> Option<Arresto> {
        if self.ferma.richiesto() {
            return Some(Arresto::Utente);
        }
        if self.appesi >= APPESI_MASSIMI {
            return Some(Arresto::Appeso);
        }
        self.radice_viva(radice)
    }
}

/// `\\?\`: percorsi lunghi e nomi con punti o spazi in fondo restano quelli che sono. Un percorso
/// già intero non si ritocca (sistemarlo toglierebbe il punto in fondo): `..` va tolto prima.
fn largo(p: &Path) -> PathBuf {
    if !cfg!(windows) {
        return p.to_path_buf();
    }
    let a = if p.is_absolute() { p.to_path_buf() } else { sicuro::assoluto(p) };
    let s = a.to_string_lossy();
    if s.starts_with(r"\\?\") {
        a
    } else if let Some(unc) = s.replace('/', "\\").strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{unc}"))
    } else if s.len() >= 2 && s.as_bytes()[1] == b':' {
        let s = s.replace('/', "\\");
        // «F:» da solo vorrebbe dire «la cartella corrente di F»
        let barra = if s.len() == 2 { "\\" } else { "" };
        PathBuf::from(format!(r"\\?\{s}{barra}"))
    } else {
        a
    }
}

fn apri_lettura(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // lettura, scrittura, cancellazione: non si blocca nessuno; FILE_FLAG_SEQUENTIAL_SCAN
        o.share_mode(7).custom_flags(0x0800_0000);
    }
    o.open(p)
}

struct Metadati {
    nome: std::ffi::OsString,
    cartella: bool,
    collegamento: bool,
    cloud: bool,
    byte: u64,
    modificato: Option<SystemTime>,
    creato: Option<SystemTime>,
}

/// Le voci di una cartella; il secondo valore è l'errore che ha tagliato l'elenco.
fn elenca(p: &Path) -> io::Result<(Vec<Metadati>, Option<io::Error>)> {
    let mut out = Vec::new();
    for voce in fs::read_dir(p)? {
        let voce = match voce {
            Ok(v) => v,
            Err(e) => return Ok((out, Some(e))),
        };
        match voce.metadata() {
            Ok(m) => out.push(Metadati {
                nome: voce.file_name(),
                cartella: m.is_dir(),
                collegamento: m.file_type().is_symlink(),
                cloud: crate::nuvola::solo_cloud(&m),
                byte: m.len(),
                modificato: m.modified().ok(),
                creato: m.created().ok(),
            }),
            Err(e) => return Ok((out, Some(e))),
        }
    }
    Ok((out, None))
}

// --- elenco -----------------------------------------------------------------------------------------

/// I pezzi di un percorso senza unità né radice, e il nome dell'unità.
fn pezzi(p: &Path) -> (String, PathBuf) {
    let mut unita = String::new();
    let mut resto = PathBuf::new();
    for c in sicuro::assoluto(p).components() {
        match c {
            Component::Prefix(x) => {
                unita = x
                    .as_os_str()
                    .to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .trim_matches(['\\', ':'])
                    .replace(['\\', ':', '?'], "_");
            }
            Component::Normal(n) => resto.push(n),
            _ => {}
        }
    }
    (unita, resto)
}

/// Dove va ogni origine sotto la destinazione: l'unità intera direttamente, una cartella con il suo
/// nome. Se due origini si confonderebbero, il percorso intero con la lettera. La lettera compare
/// solo allora: così la ripresa funziona anche se il disco torna con un'altra lettera.
fn etichette(origini: &[PathBuf]) -> Vec<PathBuf> {
    let pezzi: Vec<(String, PathBuf)> = origini.iter().map(|o| pezzi(o)).collect();
    let nomi: Vec<PathBuf> = pezzi.iter().map(|(_, r)| r.file_name().map(PathBuf::from).unwrap_or_default()).collect();
    let confuse = nomi.len() > 1
        && nomi.iter().enumerate().any(|(i, a)| {
            a.as_os_str().is_empty() || nomi.iter().enumerate().any(|(j, b)| i != j && chiave(a) == chiave(b))
        });
    if confuse {
        pezzi.into_iter().map(|(u, r)| Path::new(&u).join(r)).collect()
    } else {
        nomi
    }
}

fn chiave(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s.trim_start_matches(r"\\?\").replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s }
}

fn sotto(figlio: &str, padre: &str) -> bool {
    figlio == padre || figlio.strip_prefix(padre).is_some_and(|r| r.starts_with('/'))
}

fn di_servizio(nome: &std::ffi::OsStr) -> bool {
    let n = nome.to_string_lossy().to_lowercase();
    n == "$recycle.bin" || n == "system volume information"
}

/// Guarda cosa c'è nelle origini. Non legge il contenuto dei file.
pub fn analizza(origini: &[PathBuf], opzioni: &Opzioni, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Elenco> {
    let mut scelte: Vec<PathBuf> = origini
        .iter()
        .filter(|o| !o.as_os_str().is_empty())
        .map(|o| {
            // «F:» da solo vorrebbe dire la cartella corrente di F: qui vuol dire il disco intero
            let s = o.to_string_lossy();
            if cfg!(windows) && s.len() == 2 && s.ends_with(':') { PathBuf::from(format!("{s}\\")) } else { sicuro::assoluto(o) }
        })
        .collect();
    // una origine dentro un'altra si conta una volta sola
    let chiavi: Vec<String> = scelte.iter().map(|o| chiave(o)).collect();
    let mut i = 0;
    scelte.retain(|_| {
        let k = &chiavi[i];
        let tieni = !chiavi.iter().enumerate().any(|(j, a)| j != i && sotto(k, a) && (k != a || j < i));
        i += 1;
        tieni
    });
    if scelte.is_empty() {
        return Err(Errore::valore(t("Scegli almeno un'unità o una cartella da salvare.")));
    }
    let priorita: Vec<Vec<String>> = opzioni
        .priorita
        .iter()
        .map(|p| p.trim().trim_matches('"'))
        .filter(|p| !p.is_empty())
        .map(|p| {
            if Path::new(p).has_root() {
                vec![chiave(Path::new(p))]
            } else {
                scelte.iter().map(|o| chiave(&o.join(p))).collect()
            }
        })
        .collect();
    let posto = |k: &str| priorita.iter().position(|v| v.iter().any(|p| sotto(k, p))).unwrap_or(usize::MAX);
    let porta_a_prioritaria = |k: &str| priorita.iter().flatten().any(|p| sotto(p, k) || sotto(k, p));

    let mut operaio = Operaio::nuovo(opzioni.attesa, ferma);
    let etichette = etichette(&scelte);
    let mut elenco = Elenco { origini: scelte.clone(), ..Elenco::default() };
    // (origine, cartella, relativo): davanti quelle che portano alle prioritarie
    let mut coda: VecDeque<(usize, PathBuf, PathBuf)> = VecDeque::new();
    operaio.segna_bersagli(&scelte);
    for (i, o) in scelte.iter().enumerate() {
        if let Some(a) = operaio.radice_viva(o) {
            return Err(Errore::valore(match a {
                Arresto::Sparito => tf("Non riesco a leggere l'origine: {0}", &[&o.display()]),
                altro => altro.testo(),
            }));
        }
        coda.push_back((i, o.clone(), etichette[i].clone()));
    }
    while let Some((radice, cartella, rel)) = coda.pop_front() {
        if ferma.is_some_and(Ferma::richiesto) {
            elenco.arresto = Some(Arresto::Utente);
            break;
        }
        let p = largo(&cartella);
        let letta = operaio.esegui("elenca", &cartella, 0, move || elenca(&p));
        let (voci, errore) = match letta {
            Ok(x) => x,
            Err(Guaio::Fermato) => {
                elenco.arresto = Some(Arresto::Utente);
                break;
            }
            Err(g) => {
                let mut fermo = None;
                let motivo = match g {
                    Guaio::Errore(e) => {
                        fermo = operaio.guaio_del_disco(&scelte[radice], &e);
                        e.to_string()
                    }
                    _ => t("non risponde"),
                };
                elenco.illeggibili.push(problema(&cartella, motivo));
                if fermo.is_some() {
                    elenco.arresto = fermo;
                    break;
                }
                if let Some(a) = operaio.da_fermare(&scelte[radice]) {
                    elenco.arresto = Some(a);
                    break;
                }
                continue;
            }
        };
        if let Some(e) = errore {
            elenco.illeggibili.push(problema(&cartella, e.to_string()));
        }
        for m in voci {
            let origine = cartella.join(&m.nome);
            if m.collegamento {
                elenco.saltati.push(problema(&origine, t("collegamento: non lo seguo")));
                continue;
            }
            let k = chiave(&origine);
            if m.cartella {
                if !opzioni.anche_sistema && di_servizio(&m.nome) {
                    elenco.saltati.push(problema(&origine, t("cartella di sistema")));
                    continue;
                }
                let rel = rel.join(&m.nome);
                elenco.cartelle.push((rel.clone(), m.modificato));
                if porta_a_prioritaria(&k) {
                    coda.push_front((radice, origine, rel));
                } else {
                    coda.push_back((radice, origine, rel));
                }
            } else if m.cloud && crate::nuvola::saltare() {
                elenco.saltati.push(problema(&origine, t("solo nel cloud: non lo scarico")));
            } else {
                elenco.byte = elenco.byte.saturating_add(m.byte);
                elenco.file.push(Voce {
                    rel: rel.join(&m.nome),
                    origine,
                    radice,
                    byte: m.byte,
                    modificato: m.modificato,
                    creato: m.creato,
                    priorita: posto(&k),
                });
            }
        }
        if let Some(av) = avanzamento {
            av(elenco.file.len(), 0);
        }
    }
    elenco.file.sort_by(|a, b| (a.priorita, a.byte, &a.origine).cmp(&(b.priorita, b.byte, &b.origine)));
    Ok(elenco)
}

// --- destinazione -----------------------------------------------------------------------------------

/// La destinazione va bene? Fuori dalle origini e su un altro disco fisico. Quello che non si
/// riesce a sapere vale un no.
pub fn controlla_destinazione(origini: &[PathBuf], destinazione: &Path) -> Esito<()> {
    if destinazione.as_os_str().is_empty() || !destinazione.is_absolute() {
        return Err(Errore::valore(t("Scegli la cartella di destinazione (percorso completo).")));
    }
    let vera = dischi::vero(destinazione);
    let dest = chiave(&vera);
    let Some(suoi) = dischi_di(destinazione).filter(|d| !d.is_empty()) else {
        return Err(Errore::valore(t(
            "Non riesco a sapere su quale disco fisico sta la destinazione: scegli un disco collegato a questo computer.",
        )));
    };
    for o in origini {
        // domande al disco che cede: con un tempo massimo
        let p = o.clone();
        let Some((vero, loro)) = con_scadenza(ATTESA, move || (dischi::vero(&p), dischi_di(&p))) else {
            return Err(Errore::valore(Arresto::Appeso.testo()));
        };
        if sotto(&dest, &chiave(&vero)) {
            return Err(Errore::valore(tf("La destinazione è dentro l'origine: {0}", &[&o.display()])));
        }
        let Some(loro) = loro.filter(|d| !d.is_empty()) else {
            return Err(Errore::valore(tf("Non riesco a sapere su quale disco fisico sta l'origine: {0}", &[&o.display()])));
        };
        if loro.iter().any(|d| suoi.contains(d)) {
            return Err(Errore::valore(t(
                "La destinazione è sullo stesso disco fisico dell'origine: serve un altro disco.",
            )));
        }
    }
    Ok(())
}

/// Una domanda che potrebbe non tornare: oltre il tempo si lascia al suo filo.
fn con_scadenza<T: Send + 'static>(attesa: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (manda, ricevi) = mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let _ = manda.send(f());
        })
        .ok()?;
    ricevi.recv_timeout(attesa).ok()
}

/// Un'unità proposta come destinazione.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposta {
    pub percorso: PathBuf,
    pub libero: u64,
}

/// Le unità su un altro disco fisico con posto per tutto, la più libera per prima.
pub fn proposte(origini: &[PathBuf], serve: u64) -> Vec<Proposta> {
    let mut out: Vec<Proposta> = con_scadenza(ATTESA, crate::spazio::disco::unita)
        .unwrap_or_default()
        .into_iter()
        .filter(|u| u.libero >= serve.saturating_add(MARGINE))
        .filter(|u| controlla_destinazione(origini, &u.percorso.join(t("Salvataggio"))).is_ok())
        .map(|u| Proposta { percorso: u.percorso, libero: u.libero })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.libero));
    out
}

fn stessa_data(a: Option<SystemTime>, b: Option<SystemTime>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return false };
    a.duration_since(b).or_else(|_| b.duration_since(a)).is_ok_and(|d| d <= Duration::from_secs(2))
}

enum Posto {
    Libero(PathBuf),
    Gia,
    Nessuno,
}

/// Il nome con cui salvare: quello vero, o «nome (2)» se lì c'è un file diverso.
fn posto(dest: &Path, byte: u64, data: Option<SystemTime>, segno: Option<&str>) -> Posto {
    let cartella = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    let nome = dest.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    let come = Path::new(&nome);
    let base = come.file_stem().unwrap_or(&nome).to_string_lossy().into_owned();
    let coda = come.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1..=20 {
        let cand = match (segno, n) {
            (None, 1) => dest.to_path_buf(),
            (None, _) => cartella.join(format!("{base} ({n}){coda}")),
            (Some(s), 1) => cartella.join(format!("{base} ({s}){coda}")),
            (Some(s), _) => cartella.join(format!("{base} ({s} {n}){coda}")),
        };
        match fs::symlink_metadata(&cand) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Posto::Libero(cand),
            Ok(m) if m.is_file() && m.len() == byte && stessa_data(m.modified().ok(), data) => return Posto::Gia,
            _ => {}
        }
    }
    Posto::Nessuno
}

/// Quanti byte mancano ancora nella destinazione.
pub fn da_copiare(elenco: &Elenco, destinazione: &Path) -> u64 {
    let base = largo(&sicuro::assoluto(destinazione));
    elenco
        .file
        .iter()
        .filter(|v| !matches!(posto(&base.join(&v.rel), v.byte, v.modificato, None), Posto::Gia))
        .fold(0u64, |a, v| a.saturating_add(v.byte))
}

fn spazio_libero(p: &Path) -> io::Result<u64> {
    let mut q = p.to_path_buf();
    while !q.exists() {
        if !q.pop() {
            break;
        }
    }
    crate::archivi::spazio_libero(&q)
}

// --- copia ------------------------------------------------------------------------------------------

enum Fine {
    Copiato(u64),
    /// salvato con dei pezzi a zero
    Incompleto(u64, PathBuf),
    Gia,
    /// non letto: si può ritentare
    Lettura(String),
    /// errore dalla parte della destinazione
    Scrittura(io::Error),
    Saltato(String),
    Fermo(Arresto),
}

struct Giro<'a> {
    operaio: Operaio,
    base: PathBuf,
    origini: &'a [PathBuf],
    cartelle_viste: HashSet<PathBuf>,
}

impl Giro<'_> {
    /// Crea le cartelle sotto la destinazione senza mai passare da un collegamento.
    fn prepara(&mut self, rel: &Path) -> io::Result<()> {
        let Some(sopra) = rel.parent() else { return Ok(()) };
        if self.cartelle_viste.contains(sopra) {
            return Ok(());
        }
        let mut q = self.base.clone();
        for pezzo in sopra.components() {
            let Component::Normal(n) = pezzo else {
                return Err(io::Error::other(t("percorso non valido")));
            };
            q.push(n);
            if sicuro::collegamento(&q) {
                return Err(io::Error::other(tf("«{0}» è un collegamento: non ci copio dentro", &[&q.display()])));
            }
            match fs::create_dir(&q) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && q.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        self.cartelle_viste.insert(sopra.to_path_buf());
        Ok(())
    }

    /// `blocchi`: secondo giro (blocchi piccoli); `zeri`: i blocchi illeggibili diventano zeri.
    fn copia_uno(&mut self, v: &Voce, blocchi: bool, zeri: bool) -> Fine {
        let dest = self.base.join(&v.rel);
        let finale = match posto(&dest, v.byte, v.modificato, None) {
            Posto::Libero(p) => p,
            Posto::Gia => return Fine::Gia,
            Posto::Nessuno => return Fine::Saltato(t("in destinazione ci sono già file diversi con questo nome")),
        };
        if let Err(e) = self.prepara(&v.rel) {
            return Fine::Scrittura(e);
        }
        match spazio_libero(&self.base) {
            Ok(libero) if libero < v.byte.saturating_add(MARGINE) => return Fine::Fermo(Arresto::Destinazione),
            Err(e) => return Fine::Scrittura(e),
            Ok(_) => {}
        }
        let mut parziale = finale.clone().into_os_string();
        parziale.push(PARZIALE);
        let parziale = PathBuf::from(parziale);
        // un parziale rimasto è nostro, di una copia interrotta
        if fs::symlink_metadata(&parziale).is_ok_and(|m| m.is_file()) {
            let _ = sicuro::togli_nostro(&parziale);
        }
        let mut uscita = match OpenOptions::new().write(true).create_new(true).open(&parziale) {
            Ok(f) => f,
            Err(e) => return Fine::Scrittura(e),
        };
        let fine = self.travasa(v, &mut uscita, blocchi, zeri);
        let (fine, buchi) = match fine {
            Ok(x) => x,
            Err(f) => {
                drop(uscita);
                let _ = sicuro::togli_nostro(&parziale);
                return f;
            }
        };
        let mut tempi = FileTimes::new();
        if let Some(m) = v.modificato {
            tempi = tempi.set_modified(m);
        }
        #[cfg(windows)]
        if let Some(c) = v.creato {
            use std::os::windows::fs::FileTimesExt;
            tempi = tempi.set_created(c);
        }
        #[cfg(target_os = "macos")]
        if let Some(c) = v.creato {
            use std::os::macos::fs::FileTimesExt;
            tempi = tempi.set_created(c);
        }
        if let Err(e) = uscita.set_times(tempi).and_then(|()| uscita.sync_all()) {
            drop(uscita);
            let _ = sicuro::togli_nostro(&parziale);
            return Fine::Scrittura(e);
        }
        drop(uscita);
        let finale = if buchi {
            match posto(&dest, fine, v.modificato, Some(&t("incompleto"))) {
                Posto::Libero(p) => p,
                // già salvato incompleto in un giro di prima: resta quello
                Posto::Gia | Posto::Nessuno => {
                    let _ = sicuro::togli_nostro(&parziale);
                    return Fine::Lettura(t("già salvato incompleto"));
                }
            }
        } else {
            finale
        };
        match sicuro::rinomina_esclusiva(&parziale, &finale) {
            Ok(()) if buchi => Fine::Incompleto(fine, finale),
            Ok(()) => Fine::Copiato(fine),
            Err(e) => {
                let _ = sicuro::togli_nostro(&parziale);
                Fine::Scrittura(e)
            }
        }
    }

    /// Dall'origine al file parziale: (byte scritti, ci sono pezzi a zero).
    fn travasa(&mut self, v: &Voce, uscita: &mut File, blocchi: bool, zeri: bool) -> Result<(u64, bool), Fine> {
        let radice = &self.origini[v.radice];
        let pezzo = if blocchi { BLOCCO } else { PEZZO };
        let mut ingresso: Option<Arc<File>> = None;
        let mut pos = 0u64;
        let (mut letti, mut buchi) = (0u64, false);
        let mut attese = 0;
        let mut lunghezza = v.byte;
        let mut aperto = false;
        while !aperto || pos < lunghezza {
            if self.operaio.ferma.richiesto() {
                return Err(Fine::Fermo(Arresto::Utente));
            }
            let quanto = usize::try_from(lunghezza.saturating_sub(pos)).unwrap_or(pezzo).min(pezzo);
            let mut tentativo = 0;
            let dati = 'giri: loop {
                tentativo += 1;
                let guaio = 'prova: {
                    let file = match &ingresso {
                        Some(f) => f.clone(),
                        None => {
                            let p = largo(&v.origine);
                            match self.operaio.esegui("apri", &v.origine, 0, move || {
                                let f = apri_lettura(&p)?;
                                let n = f.metadata()?.len();
                                Ok((Arc::new(f), n))
                            }) {
                                Ok((f, n)) => {
                                    if !aperto {
                                        lunghezza = n;
                                        aperto = true;
                                    }
                                    ingresso = Some(f.clone());
                                    f
                                }
                                Err(g) => break 'prova g,
                            }
                        }
                    };
                    let quanto = if aperto {
                        usize::try_from(lunghezza.saturating_sub(pos)).unwrap_or(pezzo).min(pezzo)
                    } else {
                        quanto
                    };
                    match self.operaio.esegui("leggi", &v.origine, pos, move || leggi_a(&file, pos, quanto)) {
                        Ok(d) if d.len() == quanto => break 'giri Ok(d),
                        Ok(_) => break 'prova Guaio::Errore(io::Error::other(t("il file è più corto del previsto"))),
                        Err(g) => break 'prova g,
                    }
                };
                // la maniglia di una lettura andata male non si riusa
                ingresso = None;
                let motivo = match guaio {
                    Guaio::Fermato => return Err(Fine::Fermo(Arresto::Utente)),
                    Guaio::Errore(e) => {
                        if let Some(a) = self.operaio.guaio_del_disco(radice, &e) {
                            return Err(Fine::Fermo(a));
                        }
                        e.to_string()
                    }
                    Guaio::Appeso => {
                        attese += 1;
                        t("la lettura è rimasta appesa")
                    }
                };
                if let Some(a) = self.operaio.da_fermare(radice) {
                    return Err(Fine::Fermo(a));
                }
                // una lettura appesa non si ripete al primo giro, e al secondo una volta sola
                let ancora = tentativo < TENTATIVI && (attese == 0 || (blocchi && attese < 2));
                if !ancora {
                    break 'giri Err(motivo);
                }
            };
            match dati {
                Ok(d) => {
                    letti += d.len() as u64;
                    uscita.write_all(&d).map_err(Fine::Scrittura)?;
                    pos += d.len() as u64;
                }
                Err(motivo) => {
                    // senza zeri, o con il file che non si apre nemmeno, si lascia perdere
                    if !(blocchi && zeri && aperto) || attese >= 2 {
                        return Err(Fine::Lettura(motivo));
                    }
                    let salto = usize::try_from(lunghezza - pos).unwrap_or(pezzo).min(pezzo);
                    uscita.seek(SeekFrom::Current(i64::try_from(salto).unwrap_or(0))).map_err(Fine::Scrittura)?;
                    pos += salto as u64;
                    buchi = true;
                }
            }
        }
        if buchi && letti == 0 {
            return Err(Fine::Lettura(t("nessun pezzo leggibile")));
        }
        uscita.set_len(pos).map_err(Fine::Scrittura)?;
        Ok((pos, buchi))
    }
}

fn leggi_a(f: &File, pos: u64, quanto: usize) -> io::Result<Vec<u8>> {
    let mut dati = vec![0u8; quanto];
    let mut f = f;
    f.seek(SeekFrom::Start(pos))?;
    let mut n = 0;
    while n < quanto {
        match f.read(&mut dati[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    dati.truncate(n);
    Ok(dati)
}

struct Registro(Option<File>);

impl Registro {
    fn riga(&mut self, celle: [&str; 4]) {
        let Some(f) = &mut self.0 else { return };
        let riga: Vec<String> = celle
            .iter()
            .map(|c| {
                let c = crate::esporta::cella(c).replace(['\r', '\n'], " ");
                if c.contains([';', '"']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c }
            })
            .collect();
        let _ = f.write_all(format!("{}\r\n", riga.join(";")).as_bytes());
    }
}

/// Copia quello che `analizza` ha trovato. Un file che non si legge non ferma il lavoro.
pub fn copia(
    elenco: &Elenco,
    destinazione: &Path,
    opzioni: &Opzioni,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<Rapporto> {
    controlla_destinazione(&elenco.origini, destinazione)?;
    let serve = da_copiare(elenco, destinazione);
    let libero = spazio_libero(destinazione)?;
    if serve.saturating_add(MARGINE) > libero {
        return Err(Errore::valore(tf(
            "Spazio insufficiente nella destinazione: servono {0}, liberi {1}.",
            &[&crate::analisi::misura(serve as f64), &crate::analisi::misura(libero as f64)],
        )));
    }
    fs::create_dir_all(destinazione)?;
    // ora che esiste si ricontrolla: poteva essere un nome che portava altrove
    controlla_destinazione(&elenco.origini, destinazione)?;
    let base = largo(&sicuro::assoluto(destinazione));
    let adesso = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
    let mut rapporto = Rapporto { saltati: elenco.saltati.clone(), ..Rapporto::default() };
    let mut nome = format!("{} {adesso}.csv", t("rapporto salvataggio"));
    let mut registro = None;
    for n in 2..20 {
        match OpenOptions::new().write(true).create_new(true).open(base.join(&nome)) {
            Ok(f) => {
                registro = Some(f);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => nome = format!("{} {adesso} ({n}).csv", t("rapporto salvataggio")),
            Err(e) => return Err(e.into()),
        }
    }
    rapporto.file = destinazione.join(&nome);
    let mut registro = Registro(registro);
    if let Some(f) = &mut registro.0 {
        let _ = f.write_all("\u{feff}".as_bytes());
    }
    registro.riga([&t("esito"), &t("file"), &t("byte"), &t("motivo")]);
    for p in &elenco.saltati {
        registro.riga([&t("saltato"), &p.percorso, "", &p.motivo]);
    }
    for p in &elenco.illeggibili {
        rapporto.falliti.push(p.clone());
        registro.riga([&t("non letto"), &p.percorso, "", &p.motivo]);
    }

    let mut giro =
        Giro { operaio: Operaio::nuovo(opzioni.attesa, ferma), base: base.clone(), origini: &elenco.origini, cartelle_viste: HashSet::new() };
    giro.operaio.segna_bersagli(&elenco.origini);
    let totale = elenco.file.len();
    let mut ritenta: Vec<(usize, String)> = Vec::new();
    let mut scritture_fallite = 0;
    let secondo = opzioni.secondo_giro || opzioni.zeri;
    let segna = |r: &mut Rapporto, reg: &mut Registro, v: &Voce, fine: Fine| {
        let p = v.origine.display().to_string();
        match fine {
            Fine::Copiato(n) => {
                r.copiati += 1;
                r.byte += n;
                reg.riga([&t("copiato"), &p, &n.to_string(), ""]);
            }
            Fine::Incompleto(n, dove) => {
                r.incompleti.push(p.clone());
                r.byte += n;
                reg.riga([&t("incompleto"), &p, &n.to_string(), &dove.file_name().unwrap_or_default().to_string_lossy()]);
            }
            Fine::Gia => {
                r.gia += 1;
                reg.riga([&t("già copiato"), &p, &v.byte.to_string(), ""]);
            }
            Fine::Saltato(m) => {
                reg.riga([&t("saltato"), &p, &v.byte.to_string(), &m]);
                r.saltati.push(Problema { percorso: p, motivo: m });
            }
            Fine::Lettura(m) => {
                reg.riga([&t("non riuscito"), &p, &v.byte.to_string(), &m]);
                r.falliti.push(Problema { percorso: p, motivo: m });
            }
            Fine::Scrittura(e) => {
                let m = e.to_string();
                reg.riga([&t("non riuscito"), &p, &v.byte.to_string(), &m]);
                r.falliti.push(Problema { percorso: p, motivo: m });
            }
            Fine::Fermo(_) => {}
        }
    };

    let mut fatti = 0;
    for (i, v) in elenco.file.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            rapporto.arresto = Some(Arresto::Utente);
            break;
        }
        if let Some(av) = avanzamento {
            av(i + 1, totale);
        }
        match giro.copia_uno(v, false, false) {
            Fine::Fermo(a) => {
                rapporto.arresto = Some(a);
                break;
            }
            Fine::Lettura(m) if secondo => ritenta.push((i, m)),
            Fine::Scrittura(e) => {
                scritture_fallite += 1;
                let piena = e.kind() == io::ErrorKind::StorageFull;
                segna(&mut rapporto, &mut registro, v, Fine::Scrittura(e));
                if piena || scritture_fallite >= 20 || !base.is_dir() {
                    rapporto.arresto = Some(Arresto::Destinazione);
                    fatti += 1;
                    break;
                }
            }
            fine => {
                if matches!(fine, Fine::Copiato(_)) {
                    scritture_fallite = 0;
                }
                segna(&mut rapporto, &mut registro, v, fine);
            }
        }
        fatti += 1;
    }
    rapporto.rimasti = totale - fatti;

    let quanti = ritenta.len();
    let mut ritentati = 0;
    if rapporto.arresto.is_none() {
        for (i, _) in &ritenta {
            if ferma.is_some_and(Ferma::richiesto) {
                rapporto.arresto = Some(Arresto::Utente);
                break;
            }
            if let Some(av) = avanzamento {
                av(ritentati + 1, quanti);
            }
            let v = &elenco.file[*i];
            match giro.copia_uno(v, true, opzioni.zeri) {
                Fine::Fermo(a) => {
                    rapporto.arresto = Some(a);
                    break;
                }
                fine => segna(&mut rapporto, &mut registro, v, fine),
            }
            ritentati += 1;
        }
    }
    // quelli che il secondo giro non ha fatto in tempo a ritentare restano falliti
    for (i, m) in ritenta.into_iter().skip(ritentati) {
        segna(&mut rapporto, &mut registro, &elenco.file[i], Fine::Lettura(m));
    }

    // le date delle cartelle per ultime: scriverci dentro le cambia
    for (rel, data) in elenco.cartelle.iter().rev() {
        let p = base.join(rel);
        // le cartelle vuote si ricreano solo se il lavoro è arrivato in fondo
        if rapporto.arresto.is_none() && !p.exists() {
            let _ = giro.prepara(&rel.join("_"));
        }
        if let (Some(d), true) = (data, p.is_dir() && !sicuro::collegamento(&p)) {
            data_cartella(&p, *d);
        }
    }

    registro.riga([
        &t("totale"),
        &tf(
            "Copiati {0}, già presenti {1}, incompleti {2}, saltati {3}, non riusciti {4}, non tentati {5}.",
            &[&rapporto.copiati, &rapporto.gia, &rapporto.incompleti.len(), &rapporto.saltati.len(), &rapporto.falliti.len(), &rapporto.rimasti],
        ),
        &rapporto.byte.to_string(),
        &rapporto.arresto.map(Arresto::testo).unwrap_or_default(),
    ]);
    if elenco.arresto.is_some() {
        registro.riga([&t("totale"), &t("L'analisi dell'origine non era arrivata in fondo: rifalla e copia di nuovo."), "", ""]);
    }
    Ok(rapporto)
}

fn data_cartella(p: &Path, data: SystemTime) {
    let mut o = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES + FILE_FLAG_BACKUP_SEMANTICS: aprire una cartella (di destinazione)
        o.access_mode(0x100).share_mode(7).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    o.read(true);
    if let Ok(f) = o.open(p) {
        let _ = f.set_times(FileTimes::new().set_modified(data));
    }
}
