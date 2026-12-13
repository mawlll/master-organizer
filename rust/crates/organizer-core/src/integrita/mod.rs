// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Controllo integrità: trova file troncati o rotti (PDF, EPUB, CBZ/ZIP, MOBI/AZW, immagini).
//! `controlla(p)` ritorna None se il file sembra a posto, altrimenti il motivo nella lingua
//! dell'interfaccia. Controllo veloce (default): intestazione e coda del file, indice
//! dell'archivio. Controllo a fondo: legge tutto il file (CRC dell'archivio, immagine
//! decodificata), molto più lento.
//! Un file che non si sa controllare (formato sconosciuto, PDF cifrato, file bloccato) NON è mai
//! «rotto»: mai al Cestino un file sano che oggi non si apre.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::bytes::Regex;

use crate::base::{Avanzamento, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro::tutti;

#[cfg(test)]
pub(crate) mod prove;

pub const PDF: &[&str] = &[".pdf"];
pub const ZIP: &[&str] = &[".zip", ".cbz", ".epub"];
pub const PALM: &[&str] = &[".mobi", ".azw", ".azw3"];
pub const IMMAGINI: &[&str] = &[".jpg", ".jpeg", ".png", ".gif", ".bmp"];
const IMG_ZIP: &[&str] =
    &[".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".tif", ".tiff", ".avif", ".jxl", ".jp2", ".heic"];

/// Tutte le estensioni che sappiamo controllare.
pub fn estensioni() -> impl Iterator<Item = &'static str> {
    PDF.iter().chain(ZIP).chain(PALM).chain(IMMAGINI).copied()
}

/// Estensione minuscola col punto, come `Path.suffix.lower()` («.tar.gz» dà «.gz»).
fn est(p: &Path) -> String {
    match p.file_name().and_then(|n| n.to_str()) {
        Some(n) => match n.rfind('.') {
            Some(i) if i > 0 => n[i..].to_lowercase(),
            _ => String::new(),
        },
        None => String::new(),
    }
}

/// Apre in lettura; nei collaudi si può simulare un file bloccato (`integrita.apertura`).
fn apri(p: &Path) -> io::Result<File> {
    if let Some(tipo) = crate::innesto!("integrita.apertura", io::ErrorKind) {
        return Err(io::Error::from(tipo));
    }
    // solo cloud: aprirlo lo scarica. Come un file bloccato: non si sa controllare, quindi NON e' rotto
    crate::nuvola::permetti_lettura(p)?;
    File::open(p)
}

fn coda(p: &Path, n: u64) -> io::Result<Vec<u8>> {
    let mut f = apri(p)?;
    let fine = f.seek(SeekFrom::End(0))?;
    f.seek(SeekFrom::Start(fine.saturating_sub(n)))?;
    let mut v = Vec::new();
    f.read_to_end(&mut v)?;
    Ok(v)
}

fn testa(p: &Path, n: u64) -> io::Result<Vec<u8>> {
    let mut v = Vec::new();
    apri(p)?.take(n).read_to_end(&mut v)?;
    Ok(v)
}

fn contiene(dove: &[u8], cosa: &[u8]) -> bool {
    !cosa.is_empty() && dove.windows(cosa.len()).any(|w| w == cosa)
}

static STARTXREF: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"startxref\s+(\d+)").ok());
static OGGETTO: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^\d+\s+\d+\s+obj").ok());

/// Veloce: legge solo testa e coda. L'indirizzo scritto dopo «startxref» deve portare a una
/// tabella «xref» o a un oggetto: un PDF troncato ha la coda mancante o l'indirizzo nel vuoto.
fn pdf_indice(p: &Path, dimensione: u64) -> io::Result<Option<String>> {
    let c = coda(p, 2048)?;
    if !contiene(&c, b"%%EOF") {
        return Ok(Some(t("troncato (manca la fine del PDF)")));
    }
    let (Some(sx), Some(ogg)) = (STARTXREF.as_ref(), OGGETTO.as_ref()) else {
        return Ok(None);
    };
    let Some(ultimo) = sx.captures_iter(&c).last() else {
        return Ok(Some(t("indice del PDF mancante (startxref)")));
    };
    // un numero enorme non entra in u64: è comunque oltre la fine del file
    let off = ultimo
        .get(1)
        .and_then(|m| std::str::from_utf8(m.as_bytes()).ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(u64::MAX);
    if off >= dimensione {
        return Ok(Some(t("indice del PDF oltre la fine del file")));
    }
    let mut f = apri(p)?;
    f.seek(SeekFrom::Start(off))?;
    let mut punto = Vec::new();
    f.take(40).read_to_end(&mut punto)?;
    let inizio = punto.iter().position(|b| !b.is_ascii_whitespace() && *b != 0).unwrap_or(punto.len());
    let punto = &punto[inizio..];
    if !(punto.starts_with(b"xref") || ogg.is_match(punto)) {
        return Ok(Some(t("indice del PDF rovinato")));
    }
    Ok(None)
}

/// Nome breve dell'errore, come `type(e).__name__` in Python.
fn nome_errore<E: std::fmt::Debug>(e: &E) -> String {
    let s = format!("{e:?}");
    let fine = s.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(s.len());
    if fine == 0 { "Error".to_string() } else { s[..fine].to_string() }
}

fn pdf(p: &Path, a_fondo: bool) -> io::Result<Option<String>> {
    if !contiene(&testa(p, 1024)?, b"%PDF-") {
        return Ok(Some(t("non è un PDF (manca l'intestazione)")));
    }
    let dimensione = apri(p)?.metadata()?.len();
    let motivo = pdf_indice(p, dimensione)?;
    if motivo.is_none() && !a_fondo {
        return Ok(None);
    }
    // la lettura completa solo a fondo, o per confermare un sospetto: molti PDF veri hanno dati
    // dopo l'ultimo %%EOF e si aprono senza problemi, non sono rotti
    if let Some(conta) = crate::innesto!("integrita.pdf_letto", std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        conta.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    let mut dati = Vec::new();
    apri(p)?.read_to_end(&mut dati)?;
    let opzioni = lopdf::LoadOptions { strict: false, ..Default::default() };
    let doc = match lopdf::Document::load_mem_with_options(&dati, opzioni) {
        Ok(d) => d,
        Err(lopdf::Error::Decryption(_)) => return Ok(None), // cifrato: non si sa, non è rotto
        Err(lopdf::Error::IO(e)) => return Err(e),
        Err(e) => return Ok(Some(motivo.unwrap_or_else(|| tf("PDF illeggibile: {0}", &[&nome_errore(&e)])))),
    };
    if doc.is_encrypted() {
        return Ok(None);
    }
    if doc.get_pages().is_empty() {
        return Ok(Some(motivo.unwrap_or_else(|| t("PDF senza pagine"))));
    }
    // aperto solo ricostruendo l'indice da zero: l'indice scritto nel file è davvero rovinato
    if motivo.is_some() && doc.xref_recovery == Some(lopdf::xref::XrefRecovery::Reconstructed) {
        return Ok(motivo);
    }
    Ok(None)
}

fn zip(p: &Path, a_fondo: bool) -> io::Result<Option<String>> {
    use zip::result::ZipError;
    let e = est(p);
    let errore = |err: ZipError| -> io::Result<Option<String>> {
        match err {
            // un rar o un 7z col nome da zip e' sano: solo l'estensione e' sbagliata
            ZipError::InvalidArchive(_) | ZipError::FileNotFound if altro_formato(p)? => Ok(None),
            ZipError::InvalidArchive(_) | ZipError::FileNotFound => Ok(Some(t("archivio rovinato o troncato"))),
            // cifrato, o compressione che non conosciamo: non si sa
            ZipError::UnsupportedArchive(_)
            | ZipError::InvalidPassword
            | ZipError::CompressionMethodNotSupported(_) => Ok(None),
            ZipError::Io(io) => Err(io),
            altro => Ok(Some(tf("archivio illeggibile: {0}", &[&nome_errore(&altro)]))),
        }
    };
    let mut z = match zip::ZipArchive::new(BufReader::new(apri(p)?)) {
        Ok(z) => z,
        // un archivio troncato fa fallire la lettura dell'indice con un errore di lettura
        Err(ZipError::Io(io)) if io.kind() == io::ErrorKind::UnexpectedEof => {
            return Ok(Some(t("archivio rovinato o troncato")));
        }
        Err(err) => return errore(err),
    };
    let nomi: Vec<String> = z.file_names().filter_map(Result::ok).map(|n| n.to_string()).collect();
    if nomi.is_empty() && (e == ".epub" || e == ".cbz") {
        return Ok(Some(t("archivio vuoto")));
    }
    if e == ".epub" {
        if !nomi.iter().any(|n| n == "META-INF/container.xml") {
            return Ok(Some(t("EPUB senza META-INF/container.xml")));
        }
        if nomi.iter().any(|n| n == "mimetype") {
            let mut testo = Vec::new();
            match z.by_name("mimetype") {
                Ok(f) => {
                    if let Err(err) = f.take(4096).read_to_end(&mut testo) {
                        return leggi_errore(err, "mimetype");
                    }
                }
                Err(err) => return errore(err),
            }
            if !testo.trim_ascii().starts_with(b"application/epub") {
                return Ok(Some(t("EPUB con mimetype sbagliato")));
            }
        }
    }
    if e == ".cbz" && !nomi.iter().any(|n| IMG_ZIP.iter().any(|x| n.to_lowercase().ends_with(x))) {
        return Ok(Some(t("fumetto senza immagini")));
    }
    if a_fondo {
        for i in 0..z.len() {
            let mut f = match z.by_index(i) {
                Ok(f) => f,
                Err(err) => return errore(err),
            };
            if f.is_dir() {
                continue;
            }
            let nome = f.name().map(|n| n.to_string()).unwrap_or_default();
            if let Err(err) = io::copy(&mut f, &mut io::sink()) {
                return leggi_errore(err, &nome);
            }
        }
    }
    Ok(None)
}

/// Errore nel leggere i dati di una voce: CRC sbagliato = dati rovinati; il resto = illeggibile.
fn leggi_errore(err: io::Error, nome: &str) -> io::Result<Option<String>> {
    if err.to_string().contains("Invalid checksum") {
        return Ok(Some(tf("dati rovinati in «{0}»", &[&nome])));
    }
    match err.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput => {
            Ok(Some(tf("archivio illeggibile: {0}", &[&format!("{:?}", err.kind())])))
        }
        io::ErrorKind::Unsupported => Ok(None),
        _ => Err(err),
    }
}

/// PalmDB (MOBI, AZW, AZW3): intestazione e tabella dei record dentro il file.
fn palm(p: &Path) -> io::Result<Option<String>> {
    let dimensione = apri(p)?.metadata()?.len();
    let tt = testa(p, 78)?;
    if tt.starts_with(b"TPZ") || tt.starts_with(b"CONT") {
        return Ok(None); // Topaz / KFX: contenitori diversi, non controllabili
    }
    if tt.len() < 78 {
        return Ok(Some(t("troppo corto per essere un libro")));
    }
    if &tt[60..68] != b"BOOKMOBI" && &tt[60..68] != b"TEXtREAd" {
        return Ok(Some(t("non è un libro MOBI/AZW (intestazione sconosciuta)")));
    }
    let n = u16::from_be_bytes([tt[76], tt[77]]) as usize;
    if n == 0 {
        return Ok(Some(t("nessun record")));
    }
    let mut f = apri(p)?;
    f.seek(SeekFrom::Start(78))?;
    let mut tab = Vec::with_capacity(8 * n);
    f.take(8 * n as u64).read_to_end(&mut tab)?;
    if tab.len() < 8 * n {
        return Ok(Some(t("troncato (tabella dei record incompleta)")));
    }
    let prima = (78 + 8 * n) as u64;
    let mut ultimo: u64 = 0;
    for i in 0..n {
        let off = u64::from(u32::from_be_bytes([tab[i * 8], tab[i * 8 + 1], tab[i * 8 + 2], tab[i * 8 + 3]]));
        if off >= dimensione {
            let (a, b) = ((i + 1).to_string(), n.to_string());
            return Ok(Some(tf("troncato (il record {0} di {1} è oltre la fine del file)", &[&a, &b])));
        }
        if off < prima || off < ultimo {
            return Ok(Some(t("tabella dei record incoerente")));
        }
        ultimo = off;
    }
    Ok(None)
}

/// L'inizio del file e' quello di un formato che qui non si controlla (HEIC/AVIF, JPEG XL,
/// JPEG 2000, rar, 7z, gzip, PDF): un file cosi' con l'estensione sbagliata non e' «rotto».
fn altro_formato(p: &Path) -> io::Result<bool> {
    let mut b = [0u8; 12];
    let n = apri(p)?.take(12).read(&mut b)?;
    let b = &b[..n];
    let inizi: [&[u8]; 9] = [
        b"\xff\x0a",                         // JPEG XL nudo
        b"\x00\x00\x00\x0cJXL ",             // JPEG XL in contenitore
        b"\x00\x00\x00\x0cjP  ",             // JPEG 2000
        b"\xff\x4f\xff\x51",                 // flusso JPEG 2000
        b"Rar!",
        b"7z\xbc\xaf\x27\x1c",
        b"\x1f\x8b",
        b"%PDF",
        b"\xfd7zXZ",
    ];
    Ok(inizi.iter().any(|i| b.starts_with(i)) || b.get(4..8) == Some(b"ftyp"))
}

fn immagine(p: &Path, a_fondo: bool) -> io::Result<Option<String>> {
    use image::ImageError;
    let e = est(p);
    let c = coda(p, 64)?;
    let sospetto =
        ((e == ".jpg" || e == ".jpeg") && !contiene(&c, b"\xff\xd9")) || (e == ".png" && !contiene(&c, b"IEND"));
    let motivo = |err: ImageError| -> io::Result<Option<String>> {
        match err {
            // immagine enorme o formato che non sappiamo leggere: non si sa, non è rotta
            ImageError::Limits(_) | ImageError::Unsupported(_) => Ok(None),
            ImageError::IoError(io) if io.kind() != io::ErrorKind::UnexpectedEof => Err(io),
            altro if sospetto => {
                let _ = altro;
                Ok(Some(t("troncata (manca la fine)")))
            }
            altro => Ok(Some(tf("immagine illeggibile: {0}", &[&nome_errore(&altro)]))),
        }
    };
    let apri_lettore = || -> io::Result<image::ImageReader<BufReader<File>>> {
        image::ImageReader::new(BufReader::new(apri(p)?)).with_guessed_format()
    };
    let lettore = apri_lettore()?;
    let e_jpeg = lettore.format() == Some(image::ImageFormat::Jpeg);
    if lettore.format().is_none() {
        if altro_formato(p)? {
            // HEIC, JPEG XL, JPEG 2000 col nome da .jpg: sano, solo l'estensione e' sbagliata
            return Ok(None);
        }
        if sospetto {
            return Ok(Some(t("troncata (manca la fine)")));
        }
        return Ok(Some(tf("immagine illeggibile: {0}", &[&"UnidentifiedImageError"])));
    }
    if let Err(err) = lettore.into_dimensions() {
        return motivo(err);
    }
    if sospetto && e_jpeg && jpeg_senza_fine(p)? {
        // il decodificatore JPEG riempie di grigio i dati mancanti invece di fallire: la fine
        // (FFD9) deve esserci dopo l'inizio dei dati (FFDA), anche se dopo seguono altri byte
        return Ok(Some(t("troncata (manca la fine)")));
    }
    if a_fondo || sospetto {
        // fine mancante: molte foto vere hanno dati dopo (motion photo, riempimento).
        // Rotta solo se non si decodifica davvero
        if let Err(err) = apri_lettore()?.decode() {
            return motivo(err);
        }
    }
    Ok(None)
}

/// true se il JPEG non ha la fine (FFD9) dopo l'inizio dei dati compressi (FFDA).
fn jpeg_senza_fine(p: &Path) -> io::Result<bool> {
    let mut dati = Vec::new();
    apri(p)?.read_to_end(&mut dati)?;
    let Some(sos) = dati.windows(2).position(|w| w == b"\xff\xda") else {
        return Ok(true);
    };
    Ok(!contiene(&dati[sos..], b"\xff\xd9"))
}

/// None se il file sembra a posto (o non si sa controllare), altrimenti il motivo.
pub fn controlla(p: &Path, a_fondo: bool) -> Option<String> {
    let e = est(p);
    let esito = (|| -> io::Result<Option<String>> {
        if apri(p)?.metadata()?.len() == 0 {
            return Ok(Some(t("file vuoto")));
        }
        if PDF.contains(&e.as_str()) {
            return pdf(p, a_fondo);
        }
        if ZIP.contains(&e.as_str()) {
            return zip(p, a_fondo);
        }
        if PALM.contains(&e.as_str()) {
            return palm(p);
        }
        if IMMAGINI.contains(&e.as_str()) {
            return immagine(p, a_fondo);
        }
        Ok(None)
    })();
    // bloccato da un altro programma, permessi, file di OneDrive non scaricato: non si sa
    // controllare, quindi NON è rotto
    esito.unwrap_or(None)
}

/// Funzione finta per i collaudi di chi usa `illeggibile`.
pub type IlleggibileFinto = std::sync::Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// true se il file oggi non si apre (bloccato da un altro programma, permessi, sparito).
/// `controlla` in quel caso risponde None, cioè «non rotto»: giusto per non cestinare un file
/// sano, sbagliato per sceglierlo come copia buona da tenere. Chi sceglie chiede prima qui.
pub fn illeggibile(p: &Path) -> bool {
    if let Some(finto) = crate::innesto!("integrita.illeggibile", IlleggibileFinto) {
        return finto(p);
    }
    let mut b = [0u8; 1];
    match apri(p) {
        Ok(mut f) => f.read(&mut b).is_err(),
        Err(_) => true,
    }
}

/// [(file, motivo)] dei soli file rotti, ordinati per percorso senza maiuscole. `estensioni`
/// restringe, non allarga: solo i formati che sappiamo controllare.
pub fn controlla_tutti<S: AsRef<str>>(
    cartella: &Path,
    sottocartelle: bool,
    estensioni_scelte: &[S],
    a_fondo: bool,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Vec<(PathBuf, String)> {
    let scelte: Vec<String> = estensioni_scelte
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect();
    let ok: Vec<&str> = estensioni().filter(|x| scelte.is_empty() || scelte.iter().any(|s| s == x)).collect();
    let lista: Vec<PathBuf> =
        tutti(cartella, sottocartelle, None).filter(|p| p.is_file() && ok.contains(&est(p).as_str())).collect();
    let mut rotti = Vec::new();
    for (i, p) in lista.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        if let Some(m) = controlla(p, a_fondo) {
            rotti.push((p.clone(), m));
        }
        if let Some(a) = avanzamento {
            a(i + 1, lista.len());
        }
    }
    rotti.sort_by_key(|(p, _)| p.to_string_lossy().to_lowercase());
    rotti
}
