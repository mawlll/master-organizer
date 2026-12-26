// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File fra telefono e PC, sullo stesso canale cifrato del Remoto. Solo dentro le cartelle condivise.
//!
//! - Elenco di una cartella (senza seguire i collegamenti).
//! - Scarica (PC verso telefono): i byte a pezzi, poi l'impronta SHA-256 del file intero. Si puo'
//!   riprendere da dove si era rimasti.
//! - Carica (telefono verso PC): il nome si controlla (niente separatori, `..`, nomi riservati di
//!   Windows, caratteri invisibili), lo spazio libero pure; i byte vanno in un file «parziale» che
//!   diventa il file vero solo se l'impronta torna, e mai sopra un file che c'e' gia'. Un trasferimento
//!   interrotto riprende dal parziale. Sul PC Windows il file ricevuto e' segnato «scaricato da
//!   internet», cosi' Windows avvisa prima di aprire un programma. Niente si apre da solo.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::lingua::tf;
use crate::sicuro::{nome_libero, problema_nome};

use super::canale::{DATI, Flusso, MASSIMO_PEZZO};
use super::comandi::{PESO_RISPOSTA, dentro_le_radici, quante, rispondi};
use super::in_esadecimale;
use super::protocollo::{PAGINA, Risposta, VoceElenco};

/// Il file piu' grande che si accetta dal telefono.
pub const MASSIMO_CARICA: u64 = 64 * 1024 * 1024 * 1024;
/// Quanto deve restare libero sul disco del PC dopo una ricezione.
pub const MARGINE: u64 = 1024 * 1024 * 1024;
const PARZIALE: &str = ".organizer-parziale";
/// Un parziale fermo da cosi' tanto non verra' piu' ripreso: si toglie.
const PARZIALE_VECCHIO: Duration = Duration::from_secs(7 * 24 * 3600);
/// Ogni quanti pezzi si ricontrolla che il telefono sia ancora abilitato.
const PEZZI_FRA_CONTROLLI: u64 = 64;
/// Byte promessi ai caricamenti in corso: lo spazio libero si conta al netto di quelli.
static PRENOTATI: AtomicU64 = AtomicU64::new(0);

/// Una prenotazione di spazio, restituita quando il caricamento finisce (bene o male).
struct Prenotazione(u64);

impl Drop for Prenotazione {
    fn drop(&mut self) {
        PRENOTATI.fetch_sub(self.0, Ordering::SeqCst);
    }
}

fn revocato() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "telefono revocato")
}

/// Toglie i parziali abbandonati di una cartella (il telefono non li vede, quindi non li toglierebbe).
fn togli_parziali_vecchi(c: &Path) {
    let Ok(it) = fs::read_dir(c) else { return };
    for v in it.flatten() {
        let nome = v.file_name();
        if !nome.to_string_lossy().ends_with(PARZIALE) {
            continue;
        }
        let Ok(m) = fs::symlink_metadata(v.path()) else { continue };
        let vecchio = m.modified().ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d > PARZIALE_VECCHIO);
        if m.is_file() && vecchio {
            let _ = fs::remove_file(v.path());
        }
    }
}

/// Ogni quanto si ripassa la cartella di un backup in cerca di parziali abbandonati.
const RIPASSO: Duration = Duration::from_secs(24 * 3600);

/// Nel backup del telefono i parziali stanno in tutto l'albero: si ripassa al massimo una volta al
/// giorno per cartella, da parte, senza seguire i collegamenti.
pub(super) fn ripassa_parziali(base: &Path) {
    static FATTI: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());
    fn giu(c: &Path, profondita: usize) {
        togli_parziali_vecchi(c);
        let Ok(it) = fs::read_dir(c) else { return };
        for v in it.flatten() {
            if profondita < 40 && v.file_type().is_ok_and(|t| t.is_dir()) {
                giu(&v.path(), profondita + 1);
            }
        }
    }
    let mut fatti = FATTI.lock().unwrap_or_else(|e| e.into_inner());
    if fatti.get(base).is_some_and(|q| q.elapsed() < RIPASSO) {
        return;
    }
    fatti.insert(base.to_path_buf(), Instant::now());
    let base = base.to_path_buf();
    std::thread::spawn(move || giu(&base, 0));
}

/// I parziali che qualcuno sta scrivendo adesso: due ricezioni non toccano lo stesso file.
static IN_ARRIVO: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

struct Occupato(String);

impl Drop for Occupato {
    fn drop(&mut self) {
        IN_ARRIVO.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Aspetta un attimo: dopo una caduta chi riceveva se ne accorge subito dopo la riconnessione.
fn occupa(p: &Path) -> Option<Occupato> {
    let chiave = p.to_string_lossy().to_lowercase();
    // a tempo e non a giri: su una macchina lenta 40 sonni da 50 ms durano molto piu' di 2 secondi,
    // e chi aspetta la risposta intanto rinuncia
    let inizio = std::time::Instant::now();
    loop {
        if IN_ARRIVO.lock().unwrap_or_else(|e| e.into_inner()).insert(chiave.clone()) {
            return Some(Occupato(chiave));
        }
        if inizio.elapsed() >= Duration::from_secs(2) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Peso e impronta annunciati dal telefono: se non vanno, la risposta da dargli.
pub(super) fn annuncio_sbagliato(byte: u64, sha256: &str) -> Option<Risposta> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(Risposta::errore("impronta_non_valida", "impronta non valida"));
    }
    (byte > MASSIMO_CARICA).then(|| Risposta::errore("troppo_grande", "file troppo grande"))
}

fn fuori() -> Risposta {
    Risposta::errore("fuori_dalle_radici", "questa cartella non è condivisa con il telefono")
}

fn secondi(m: &fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// I caratteri che rendono un nome ingannevole (direzione del testo, larghezza zero).
fn invisibile(c: char) -> bool {
    matches!(c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2066..=0x2069 | 0x061c | 0xfeff | 0x7f..=0x9f)
}

/// Il nome di un file che arriva dal telefono, se si puo' usare cosi' com'e'.
pub fn nome_accettabile(nome: &str) -> Option<String> {
    let n = nome.trim();
    if n.is_empty()
        || n.starts_with('.')
        || n.contains(['/', '\\'])
        || n.chars().any(invisibile)
        || n.ends_with(PARZIALE)
        || problema_nome(n).is_some()
    {
        return None;
    }
    Some(n.to_string())
}

/// Elenco di una cartella condivisa, a pagine.
pub fn elenca(f: &mut dyn Flusso, cartella: &str, da: u32) -> io::Result<()> {
    let Some(c) = dentro_le_radici(cartella).filter(|p| p.is_dir()) else { return rispondi(f, &fuori()) };
    let mut voci: Vec<VoceElenco> = match fs::read_dir(&c) {
        Ok(it) => it
            .flatten()
            .filter_map(|v| {
                let m = fs::symlink_metadata(v.path()).ok()?;
                if m.file_type().is_symlink() {
                    return None;
                }
                let nome = v.file_name().to_string_lossy().into_owned();
                if nome.ends_with(PARZIALE) {
                    return None;
                }
                Some(VoceElenco { nome, cartella: m.is_dir(), byte: if m.is_dir() { 0 } else { m.len() }, modificato: secondi(&m) })
            })
            .collect(),
        Err(e) => return rispondi(f, &Risposta::errore("illeggibile", &e.to_string())),
    };
    voci.sort_by(|a, b| b.cartella.cmp(&a.cartella).then_with(|| a.nome.to_lowercase().cmp(&b.nome.to_lowercase())));
    let totale = u32::try_from(voci.len()).unwrap_or(u32::MAX);
    let mut voci: Vec<VoceElenco> = voci.into_iter().skip(da as usize).take(PAGINA as usize).collect();
    let cartella = c.to_string_lossy().into_owned();
    let base = serde_json::to_vec(&Risposta::Elenco { cartella: cartella.clone(), totale, da, voci: Vec::new() })
        .map_or(PESO_RISPOSTA, |v| v.len());
    voci.truncate(quante(base, &voci));
    rispondi(f, &Risposta::Elenco { cartella, totale, da, voci })
}

/// Manda un file al telefono, da `da_byte` in poi. Prima `Invio`, poi i pezzi, poi `FineInvio` con
/// l'impronta del file intero (anche della parte gia' arrivata prima).
pub fn scarica(f: &mut dyn Flusso, percorso: &str, da_byte: u64, ancora: &dyn Fn() -> bool) -> io::Result<()> {
    // prima il controllo sul testo (dentro_le_radici), poi si tocca il disco
    let Some(p) = dentro_le_radici(percorso) else { return rispondi(f, &fuori()) };
    let collegamento = fs::symlink_metadata(percorso).is_ok_and(|m| m.file_type().is_symlink());
    if collegamento || !p.is_file() {
        return rispondi(f, &fuori());
    }
    let mut file = match File::open(&p) {
        Ok(x) => x,
        Err(e) => return rispondi(f, &Risposta::errore("illeggibile", &e.to_string())),
    };
    let m = file.metadata()?;
    let byte = m.len();
    if da_byte > byte {
        return rispondi(f, &Risposta::errore("ripresa_non_valida", "il file è più corto di quanto già ricevuto"));
    }
    rispondi(f, &Risposta::Invio { byte, da_byte, modificato: secondi(&m) })?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; MASSIMO_PEZZO];
    // la parte gia' ricevuta si legge solo per l'impronta
    let mut letti = 0u64;
    while letti < da_byte {
        let quanti = usize::try_from((da_byte - letti).min(MASSIMO_PEZZO as u64)).unwrap_or(MASSIMO_PEZZO);
        let n = file.read(buf.get_mut(..quanti).unwrap_or_default())?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or_default());
        letti += n as u64;
    }
    let mut mandati = da_byte;
    let mut pezzi = 0u64;
    while mandati < byte {
        pezzi += 1;
        if pezzi.is_multiple_of(PEZZI_FRA_CONTROLLI) && !ancora() {
            return Err(revocato());
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        // il file e' cresciuto nel frattempo: si manda solo quanto annunciato
        let n = n.min(usize::try_from(byte - mandati).unwrap_or(n));
        let pezzo = buf.get(..n).unwrap_or_default();
        h.update(pezzo);
        f.invia(DATI, pezzo)?;
        mandati += n as u64;
    }
    if mandati != byte {
        return rispondi(f, &Risposta::errore("file_cambiato", "il file è cambiato durante l'invio"));
    }
    rispondi(f, &Risposta::FineInvio { sha256: in_esadecimale(&h.finalize()) })
}

/// Un file del backup del telefono: la sua cartella sul PC e la data da dargli.
pub(super) struct Copia<'a> {
    pub base: &'a Path,
    pub modificato: u64,
}

/// Sotto questo peso rimandare un file costa meno che cercarne uno uguale altrove.
const GEMELLO_MINIMO: u64 = 64 * 1024;
/// Quanto si puo' leggere sul PC in cerca di un gemello: oltre, il file si fa mandare.
const GEMELLO_TEMPO: Duration = Duration::from_secs(100);
/// Ogni quanto si richiede se il telefono e' ancora abilitato (sono due file da rileggere).
const GEMELLO_CONTROLLO: Duration = Duration::from_millis(500);
/// Ogni quanto si rilegge l'elenco dei file gia' salvati (quelli che arrivano si aggiungono da soli).
const INDICE_DURA: Duration = Duration::from_secs(3600);

/// I file gia' salvati di un telefono, per peso. Serve solo a trovare i candidati: decide l'impronta.
struct Indice {
    letto: Instant,
    per_peso: BTreeMap<u64, Vec<PathBuf>>,
}

type IndiceDi = Arc<Mutex<Option<Indice>>>;

/// Uno per telefono (la chiave e' la sua cartella): due telefoni insieme non si aspettano.
fn indice_di(base: &Path) -> IndiceDi {
    static INDICI: Mutex<BTreeMap<PathBuf, IndiceDi>> = Mutex::new(BTreeMap::new());
    INDICI.lock().unwrap_or_else(|e| e.into_inner()).entry(base.to_path_buf()).or_default().clone()
}

/// Le impronte gia' cercate senza trovarle. Il telefono aspetta la risposta pochi secondi e riprova una
/// volta sola: se si rileggesse tutto anche allora, un file grande non arriverebbe mai.
static SENZA_GEMELLO: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn gemelli(base: &Path, byte: u64, intanto: &mut dyn FnMut() -> io::Result<()>) -> Vec<PathBuf> {
    fn giu(
        c: &Path,
        profondita: usize,
        per_peso: &mut BTreeMap<u64, Vec<PathBuf>>,
        intanto: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        let Ok(it) = fs::read_dir(c) else { return Ok(()) };
        for v in it.flatten() {
            intanto()?;
            // senza seguire i collegamenti
            let Ok(m) = v.metadata() else { continue };
            if m.is_dir() && profondita < 40 {
                giu(&v.path(), profondita + 1, per_peso, intanto)?;
            } else if m.is_file() && m.len() >= GEMELLO_MINIMO && !v.file_name().to_string_lossy().ends_with(PARZIALE) {
                per_peso.entry(m.len()).or_default().push(v.path());
            }
        }
        Ok(())
    }
    let indice = indice_di(base);
    let mut i = indice.lock().unwrap_or_else(|e| e.into_inner());
    if i.as_ref().is_none_or(|x| x.letto.elapsed() > INDICE_DURA) {
        let mut per_peso = BTreeMap::new();
        match giu(base, 0, &mut per_peso, intanto) {
            // un disco troppo lento: ci si accontenta di quello che si e' visto
            Err(e) if e.kind() != io::ErrorKind::TimedOut => return Vec::new(),
            _ => *i = Some(Indice { letto: Instant::now(), per_peso }),
        }
    }
    i.as_ref().and_then(|x| x.per_peso.get(&byte)).cloned().unwrap_or_default()
}

/// Un file appena salvato entra nell'elenco: il suo doppione, piu' avanti nello stesso giro, non si manda.
fn annota(base: &Path, byte: u64, p: &Path) {
    let indice = indice_di(base);
    let mut i = indice.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = i.as_mut().filter(|_| byte >= GEMELLO_MINIMO) {
        x.per_peso.entry(byte).or_default().push(p.to_path_buf());
    }
}

/// Copia `da` in `a` e restituisce l'impronta di quello che ha scritto davvero.
fn copia_con_impronta(da: &Path, a: &Path, intanto: &mut dyn FnMut() -> io::Result<()>) -> io::Result<String> {
    let mut file = File::open(da)?;
    let mut out = OpenOptions::new().create_new(true).write(true).open(a)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let pezzo = buf.get(..n).unwrap_or_default();
        h.update(pezzo);
        out.write_all(pezzo)?;
        intanto()?;
    }
    out.sync_all()?;
    Ok(in_esadecimale(&h.finalize()))
}

fn metti_data(p: &Path, secondi: u64) {
    if let Some(data) = UNIX_EPOCH.checked_add(Duration::from_secs(secondi)) {
        // se non riesce il file resta buono, al giro dopo si riconosce di meno
        let _ = OpenOptions::new().write(true).open(p).and_then(|x| x.set_modified(data));
    }
}

/// Il file intero nel parziale prende il suo nome, mai sopra un altro.
fn concludi(parziale: &Path, c: &Path, nome: &str, copia: Option<&Copia>) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dest = nome_libero(&c.join(nome), None);
    crate::sicuro::rinomina_esclusiva(parziale, &dest)?;
    crate::sicuro::segna_da_fuori(&dest);
    // dopo la marca di Windows, che scrivendo aggiorna la data del file
    if let Some(x) = copia {
        metti_data(&dest, x.modificato);
        if let Ok(m) = fs::metadata(&dest) {
            annota(x.base, m.len(), &dest);
        }
    }
    Ok(dest)
}

/// Lo stesso contenuto e' gia' sul PC? Con lo stesso nome si aggiorna solo la data; altrove (file
/// spostato o rinominato sul telefono) si copia sul PC, senza farlo rimandare.
fn da_gemello(c: &Path, nome: &str, byte: u64, sha256: &str, copia: &Copia, ancora: &dyn Fn() -> bool) -> Option<PathBuf> {
    if SENZA_GEMELLO.lock().unwrap_or_else(|e| e.into_inner()).contains(&sha256.to_ascii_lowercase()) {
        return None;
    }
    let trovato = cerca_gemello(c, nome, byte, sha256, copia, ancora);
    if trovato.is_none() && ancora() {
        SENZA_GEMELLO.lock().unwrap_or_else(|e| e.into_inner()).insert(sha256.to_ascii_lowercase());
    }
    trovato
}

fn cerca_gemello(c: &Path, nome: &str, byte: u64, sha256: &str, copia: &Copia, ancora: &dyn Fn() -> bool) -> Option<PathBuf> {
    let tempo = crate::innesto!("gemello.tempo", Duration).unwrap_or(GEMELLO_TEMPO);
    let inizio = Instant::now();
    let mut controllato = inizio;
    let mut intanto = || {
        if inizio.elapsed() >= tempo {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if controllato.elapsed() >= GEMELLO_CONTROLLO {
            controllato = Instant::now();
            if !ancora() {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
        Ok(())
    };
    let mut scartati = Vec::new();
    for (p, _) in super::telefono::con_questo_nome(c, nome).filter(|(_, m)| m.len() == byte) {
        if impronta_con(&p, &mut intanto).is_ok_and(|i| i.eq_ignore_ascii_case(sha256)) {
            metti_data(&p, copia.modificato);
            return Some(p);
        }
        scartati.push(p);
    }
    // un invio a meta' si riprende
    if byte < GEMELLO_MINIMO || parziale_di(c, nome).exists() {
        return None;
    }
    // un altro nome: se il programma si chiude a meta' non si scambia per un invio da riprendere. Col
    // punto davanti non puo' essere quello di un altro file: `ripulisci` non ne lascia
    let parziale = parziale_di(c, &format!(".{nome}"));
    let _ = fs::remove_file(&parziale);
    let gia = PRENOTATI.fetch_add(byte, Ordering::SeqCst);
    let _prenotazione = Prenotazione(byte);
    if crate::archivi::spazio_libero(c).ok()? < byte.saturating_add(MARGINE).saturating_add(gia) {
        return None;
    }
    for p in gemelli(copia.base, byte, &mut intanto).into_iter().filter(|p| !scartati.contains(p)) {
        if copia_con_impronta(&p, &parziale, &mut intanto).is_ok_and(|i| i.eq_ignore_ascii_case(sha256))
            && let Ok(dest) = concludi(&parziale, c, nome, Some(copia))
        {
            return Some(dest);
        }
        let _ = fs::remove_file(&parziale);
        if inizio.elapsed() >= tempo {
            break;
        }
    }
    None
}

fn parziale_di(cartella: &Path, nome: &str) -> PathBuf {
    cartella.join(format!("{nome}{PARZIALE}"))
}

/// Riceve un file dal telefono. Risponde `Pronto` (da quale byte mandare), riceve i pezzi, poi
/// `Ricevuto` o un errore.
pub fn carica(f: &mut dyn Flusso, cartella: &str, nome: &str, byte: u64, sha256: &str, ancora: &dyn Fn() -> bool) -> io::Result<()> {
    let Some(c) = dentro_le_radici(cartella).filter(|p| p.is_dir()) else { return rispondi(f, &fuori()) };
    let Some(nome) = nome_accettabile(nome) else {
        return rispondi(f, &Risposta::errore("nome_non_valido", &tf("nome non valido: {0}", &[&nome])));
    };
    ricevi_in(f, &c, &nome, byte, sha256, None, ancora)
}

/// La ricezione vera, in una cartella e con un nome gia' controllati. `copia`: e' il backup del
/// telefono, che dalla data riconosce quello che ha gia'.
pub(super) fn ricevi_in(
    f: &mut dyn Flusso,
    c: &Path,
    nome: &str,
    byte: u64,
    sha256: &str,
    copia: Option<&Copia>,
    ancora: &dyn Fn() -> bool,
) -> io::Result<()> {
    if let Some(no) = annuncio_sbagliato(byte, sha256) {
        return rispondi(f, &no);
    }
    // nel backup del telefono i parziali si riprendono, e rileggere la cartella a ogni foto costa
    if copia.is_none() {
        togli_parziali_vecchi(c);
    }
    let parziale = parziale_di(c, nome);
    let Some(_occupato) = occupa(&parziale) else {
        return rispondi(f, &Risposta::errore("occupato", "questo file sta già arrivando"));
    };
    // arrivato tutto, ma il canale e' caduto prima della risposta: rimandarlo ne farebbe un doppione
    if let Some(x) = copia {
        if super::telefono::presente(c, &[nome.to_string()], byte, x.modificato) {
            return rispondi(f, &Risposta::Ricevuto { percorso: c.join(nome).to_string_lossy().into_owned() });
        }
        if let Some(p) = da_gemello(c, nome, byte, sha256, x, ancora) {
            return rispondi(f, &Risposta::Ricevuto { percorso: p.to_string_lossy().into_owned() });
        }
    }
    // un parziale vecchio piu' lungo del file annunciato non e' di questo file: si riparte
    let gia = fs::metadata(&parziale).map(|m| m.len()).unwrap_or(0);
    let da_byte = if gia <= byte { gia } else { 0 };
    let serve = byte - da_byte;
    // lo spazio si prenota: due caricamenti insieme non si contano lo stesso spazio libero
    let gia = PRENOTATI.fetch_add(serve, Ordering::SeqCst);
    let _prenotazione = Prenotazione(serve);
    match crate::archivi::spazio_libero(c) {
        Ok(libero) if libero >= serve.saturating_add(MARGINE).saturating_add(gia) => {}
        _ => return rispondi(f, &Risposta::errore("spazio", "spazio insufficiente sul PC")),
    }
    let mut out = match OpenOptions::new().create(true).write(true).truncate(false).open(&parziale) {
        Ok(x) => x,
        Err(e) => return rispondi(f, &Risposta::errore("non_scrivibile", &e.to_string())),
    };
    // un disco FAT32 non tiene file da 4 GB: si dice subito, senza far cadere il canale a meta'.
    // Solo su Windows: altrove allungare un file puo' voler dire scrivere giga di zeri
    if cfg!(windows)
        && byte > u64::from(u32::MAX)
        && let Err(e) = out.set_len(byte)
    {
        let _ = out.set_len(da_byte);
        return rispondi(f, &Risposta::errore("non_scrivibile", &e.to_string()));
    }
    out.set_len(da_byte)?;
    out.seek(SeekFrom::Start(da_byte))?;
    rispondi(f, &Risposta::Pronto { da_byte })?;
    let mut ricevuti = da_byte;
    let mut pezzi = 0u64;
    while ricevuti < byte {
        pezzi += 1;
        if pezzi.is_multiple_of(PEZZI_FRA_CONTROLLI) && !ancora() {
            return Err(revocato());
        }
        // se il canale cade il parziale resta: la prossima volta si riprende da qui
        let (tipo, dati) = f.ricevi()?;
        if tipo != DATI {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "attesi dati"));
        }
        if ricevuti + dati.len() as u64 > byte {
            drop(out);
            let _ = fs::remove_file(&parziale);
            return Err(io::Error::new(io::ErrorKind::InvalidData, "più dati di quelli annunciati"));
        }
        out.write_all(&dati)?;
        ricevuti += dati.len() as u64;
    }
    out.sync_all()?;
    drop(out);
    let impronta = impronta_file(&parziale)?;
    if !impronta.eq_ignore_ascii_case(sha256) {
        let _ = fs::remove_file(&parziale);
        return rispondi(f, &Risposta::errore("impronta_diversa", "il file arrivato non corrisponde: riprova"));
    }
    match concludi(&parziale, c, nome, copia) {
        Ok(dest) => {
            // adesso c'e': se cambia nome o data si deve ritrovare
            SENZA_GEMELLO.lock().unwrap_or_else(|e| e.into_inner()).remove(&sha256.to_ascii_lowercase());
            rispondi(f, &Risposta::Ricevuto { percorso: dest.to_string_lossy().into_owned() })
        }
        Err(e) => rispondi(f, &Risposta::errore("non_scrivibile", &e.to_string())),
    }
}

/// L'impronta SHA-256 di un file, in esadecimale.
pub fn impronta_file(p: &Path) -> io::Result<String> {
    impronta_con(p, &mut || Ok(()))
}

/// Come [`impronta_file`], chiamando `intanto` a ogni blocco letto (per tenere vivo il collegamento).
pub(super) fn impronta_con(p: &Path, intanto: &mut dyn FnMut() -> io::Result<()>) -> io::Result<String> {
    let mut file = File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or_default());
        intanto()?;
    }
    Ok(in_esadecimale(&h.finalize()))
}
