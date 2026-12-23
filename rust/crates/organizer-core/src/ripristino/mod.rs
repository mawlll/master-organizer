// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Ripristino dal Cestino di quello che Organizer ci ha mandato (registro «cestino»).
//! Si rimette il file DOVE ERA, mai sopra un file che c'e' gia'. Windows: legge i metadati del
//! Cestino ($I = percorso originale, $R = il file) e rimette $R a posto. Linux: Cestino XDG
//! (info/*.trashinfo). macOS: il posto annotato quando il file e' andato nel Cestino del Finder,
//! altrimenti ~/.Trash/<nome>. Prova (ORGANIZER_CESTINO_PROVA): la cartella di prova.
//!
//! La logica e' tutta sui percorsi e si collauda su ogni sistema: il ramo si sceglie con
//! `ambiente::sistema()`, la casa con `ambiente::casa()`.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::ambiente;
use crate::base::testo;
use crate::lingua::tf;
use crate::sicuro::{assoluto, come_pathlib, occupato, rimessi, rinomina_esclusiva, sposta_file};

/// (file nel Cestino, file di metadati del Cestino se c'e').
pub type Trovato = (PathBuf, Option<PathBuf>);

/// `_trova` finto dei collaudi: (originale, byte, dove, ora del cestino).
pub type TrovaFinta = Arc<dyn Fn(&Path, i64, &str, Option<f64>) -> io::Result<Option<Trovato>> + Send + Sync>;

/// Un candidato: (ora di modifica dei metadati, file nel Cestino, metadati).
type Candidato = (f64, PathBuf, Option<PathBuf>);

/// `os.path.normcase(os.path.abspath(p))`: per confrontare due percorsi.
pub fn minuscolo(p: &Path) -> String {
    let a = testo(&assoluto(p));
    if ambiente::windows() { a.replace('/', "\\").to_lowercase() } else { a }
}

/// L'«unita'» di un percorso Windows (`C:` o `\\server\share`), "" se non c'e'.
pub fn unita(p: &str) -> String {
    let b = p.as_bytes();
    if b.len() >= 2 && b.get(1) == Some(&b':') && b.first().is_some_and(u8::is_ascii_alphabetic) {
        return p.get(..2).unwrap_or("").to_string();
    }
    let s = p.replace('/', "\\");
    if let Some(resto) = s.strip_prefix("\\\\") {
        let pezzi: Vec<&str> = resto.splitn(3, '\\').collect();
        if let [server, cartella, ..] = pezzi.as_slice()
            && !server.is_empty()
            && !cartella.is_empty()
        {
            return format!("\\\\{server}\\{cartella}");
        }
    }
    String::new()
}

fn mtime(p: &Path) -> io::Result<f64> {
    let m = fs::metadata(p)?.modified()?;
    Ok(match m.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    })
}

/// Il percorso originale scritto in un file `$I` del Cestino di Windows (versione 1 o 2), con la
/// dimensione; None se il file e' rotto.
pub fn leggi_dollaro_i(b: &[u8]) -> Option<(String, i64)> {
    let numero = |da: usize| -> Option<i64> { Some(i64::from_le_bytes(b.get(da..da + 8)?.try_into().ok()?)) };
    let ver = numero(0)?;
    let dim = numero(8)?;
    let byte_nome: &[u8] = if ver == 2 {
        let k = i32::from_le_bytes(b.get(24..28)?.try_into().ok()?);
        let k = usize::try_from(k).ok()?;
        let fine = 28usize.saturating_add(k.saturating_mul(2)).min(b.len());
        b.get(28..fine)?
    } else {
        let fine = (24 + 520).min(b.len());
        b.get(24.min(fine)..fine)?
    };
    let (coppie, resto) = byte_nome.as_chunks::<2>();
    if !resto.is_empty() {
        return None; // UnicodeDecodeError di Python
    }
    let unita16: Vec<u16> = coppie.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let nome = String::from_utf16(&unita16).ok()?;
    Some((nome.split('\0').next().unwrap_or("").to_string(), dim))
}

/// Windows: cerca nel `$Recycle.Bin` del disco del file.
pub fn windows(orig: &Path, byte: i64, quando: Option<f64>) -> io::Result<Option<Trovato>> {
    let sep = std::path::MAIN_SEPARATOR;
    let radice = PathBuf::from(format!("{}{sep}", unita(&testo(orig)))).join("$Recycle.Bin");
    windows_in(&radice, orig, byte, quando)
}

/// Come [`windows`], con il `$Recycle.Bin` dato (collaudi).
pub fn windows_in(radice: &Path, orig: &Path, byte: i64, quando: Option<f64>) -> io::Result<Option<Trovato>> {
    let Ok(lettura) = fs::read_dir(radice) else {
        return Ok(None);
    };
    let sid: Vec<PathBuf> = lettura.flatten().map(|v| v.path()).filter(|d| d.is_dir()).collect();
    let cercato = minuscolo(orig);
    let mut cand: Vec<Candidato> = Vec::new();
    for d in sid {
        let Ok(lettura) = fs::read_dir(&d) else {
            continue; // Cestino di un altro utente: niente permesso
        };
        let nomi: Vec<String> = lettura
            .flatten()
            .map(|v| v.file_name().to_string_lossy().into_owned())
            .filter(|n| n.to_uppercase().starts_with("$I"))
            .collect();
        for n in nomi {
            let fi = d.join(&n);
            let Ok(b) = fs::read(&fi) else { continue };
            let Some((nome, dim)) = leggi_dollaro_i(&b) else { continue };
            if minuscolo(Path::new(&nome)) != cercato {
                continue;
            }
            let fr = d.join(format!("$R{}", n.get(2..).unwrap_or("")));
            if !occupato(&fr) {
                continue;
            }
            if byte >= 0 && !fr.is_dir() && dim != byte {
                continue;
            }
            cand.push((mtime(&fi)?, fr, Some(fi)));
        }
    }
    Ok(piu_vicina(&cand, quando))
}

/// Toglie le «%xx» di un percorso XDG (`urllib.parse.unquote`, errori sostituiti).
pub fn togli_percento(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b.get(i).copied().unwrap_or(0);
        if c == b'%'
            && let Some(h) = b.get(i + 1..i + 3)
            && let Ok(h) = std::str::from_utf8(h)
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(c);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Le righe come `str.splitlines()` di Python.
fn righe(s: &str) -> impl Iterator<Item = &str> {
    s.split(['\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}'])
}

/// `os.path.ismount`.
fn punto_di_montaggio(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(m) = fs::symlink_metadata(p) else { return false };
        if m.file_type().is_symlink() {
            return false;
        }
        let Ok(sopra) = fs::symlink_metadata(p.join("..")) else { return false };
        m.dev() != sopra.dev() || m.ino() == sopra.ino()
    }
    #[cfg(not(unix))]
    {
        p.parent().is_none()
    }
}

fn uid() -> u32 {
    #[cfg(unix)]
    {
        crate::sicuro::uid()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Linux: Cestino XDG della casa e quello della cima del disco (`.Trash-<uid>`).
pub fn linux(orig: &Path, quando: Option<f64>) -> io::Result<Option<Trovato>> {
    let base = match ambiente::variabile_piena("XDG_DATA_HOME") {
        Some(x) => PathBuf::from(x),
        None => ambiente::casa().join(".local").join("share"),
    }
    .join("Trash");
    let mut cima = orig.to_path_buf();
    while !punto_di_montaggio(&cima) {
        match cima.parent() {
            Some(sopra) if !sopra.as_os_str().is_empty() && sopra != cima => cima = sopra.to_path_buf(),
            _ => break,
        }
    }
    let cestini = vec![(base, None), (cima.join(format!(".Trash-{}", uid())), Some(cima))];
    linux_in(&cestini, orig, quando)
}

/// Come [`linux`], con i cestini dati: (cartella del cestino, cima del disco per i percorsi relativi).
pub fn linux_in(
    cestini: &[(PathBuf, Option<PathBuf>)],
    orig: &Path,
    quando: Option<f64>,
) -> io::Result<Option<Trovato>> {
    let cercato = minuscolo(orig);
    let mut cand: Vec<Candidato> = Vec::new();
    for (c, cima) in cestini {
        let info = c.join("info");
        if !info.is_dir() {
            continue;
        }
        let Ok(lettura) = fs::read_dir(&info) else { continue };
        for v in lettura.flatten() {
            let fi = v.path();
            let nome = v.file_name().to_string_lossy().into_owned();
            let Some(radice) = nome.strip_suffix(".trashinfo") else { continue };
            let Ok(contenuto) = fs::read_to_string(&fi) else { continue };
            let riga = righe(&contenuto).find(|r| r.starts_with("Path=")).unwrap_or("");
            let mut percorso = PathBuf::from(togli_percento(riga.get(5..).unwrap_or("")));
            if let Some(cima) = cima
                && !percorso.is_absolute()
            {
                percorso = cima.join(percorso);
            }
            let fr = c.join("files").join(radice);
            if minuscolo(&percorso) == cercato && occupato(&fr) {
                cand.push((mtime(&fi)?, fr, Some(fi)));
            }
        }
    }
    Ok(piu_vicina(&cand, quando))
}

/// Il Finder non tiene metadati leggibili: vale il posto annotato al momento del cestino
/// (solo se sta davvero dentro un Cestino), poi ~/.Trash con lo stesso nome.
pub fn mac(orig: &Path, dove: &str) -> Option<Trovato> {
    if !dove.is_empty() {
        let d = PathBuf::from(dove);
        let in_cestino = d
            .ancestors()
            .skip(1)
            .any(|x| matches!(x.file_name().and_then(|n| n.to_str()), Some(".Trash" | ".Trashes")));
        if occupato(&d) && in_cestino {
            return Some((d, None));
        }
        if in_cestino {
            // il posto era annotato e non c'e' piu': un file con lo stesso nome in ~/.Trash
            // sarebbe un altro file, cestinato dopo
            return None;
        }
    }
    let d = ambiente::casa().join(".Trash").join(orig.file_name().unwrap_or_default());
    if occupato(&d) { Some((d, None)) } else { None }
}

/// Stesso percorso cestinato piu' volte: la voce messa nel Cestino piu' vicino all'ora del
/// nostro giro (registri vecchi senza ora: la piu' recente). None se non ci sono candidati.
pub fn piu_vicina<T: Clone + PartialOrd>(cand: &[(f64, T, Option<T>)], quando: Option<f64>) -> Option<(T, Option<T>)> {
    let mut migliore: Option<&(f64, T, Option<T>)> = None;
    for c in cand {
        let meglio = match (migliore, quando) {
            (None, _) => true,
            // max(cand): ora di modifica, a parita' il percorso
            (Some(m), None) => c.0 > m.0 || (c.0 == m.0 && c.1 > m.1),
            // min(cand, key=distanza): il primo piu' vicino
            (Some(m), Some(q)) => (c.0 - q).abs() < (m.0 - q).abs(),
        };
        if meglio {
            migliore = Some(c);
        }
    }
    migliore.map(|(_, fr, fi)| (fr.clone(), fi.clone()))
}

/// True se `sopra` e' una delle cartelle che contengono `p` (`Path(sopra) in p.parents`).
fn dentro(p: &Path, sopra: &Path) -> bool {
    let norm = |x: &Path| {
        let s = testo(&x.components().collect::<PathBuf>());
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    let cercato = norm(sopra);
    p.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).any(|a| norm(a) == cercato)
}

/// Nel Cestino «proprio» (collaudi e Android): il posto annotato, se c'e' ancora e sta li' dentro.
fn nel_cestino_proprio(dove: &str, cestino: &Path) -> Option<Trovato> {
    let d = PathBuf::from(dove);
    (!dove.is_empty() && occupato(&d) && dentro(&d, cestino)).then_some((d, None))
}

/// Dove sta nel Cestino il file che era in `orig`.
pub fn trova(orig: &Path, byte: i64, dove: &str, quando: Option<f64>) -> io::Result<Option<Trovato>> {
    if let Some(finta) = crate::innesto!("ripristino.trova", TrovaFinta) {
        return finta(orig, byte, dove, quando);
    }
    if let Some(prova) = ambiente::variabile_piena("ORGANIZER_CESTINO_PROVA") {
        return Ok(nel_cestino_proprio(dove, Path::new(&prova)));
    }
    // Android non ha il Cestino di Linux: vale il posto annotato, dentro la cartella dell'app
    #[cfg(target_os = "android")]
    let trovato = {
        let _ = (orig, byte, quando);
        Ok(nel_cestino_proprio(dove, &crate::sicuro::cestino_android()))
    };
    #[cfg(not(target_os = "android"))]
    let trovato = if ambiente::windows() {
        windows(orig, byte, quando)
    } else if ambiente::mac() {
        Ok(mac(orig, dove))
    } else {
        linux(orig, quando)
    };
    trovato
}

/// Una voce del registro: (percorso, byte, dove, ora del cestino). Tollerante: un registro
/// scritto a mano o rovinato non ferma il ripristino delle altre voci.
fn leggi_voce(v: &Value) -> Option<(PathBuf, i64, String, Option<f64>)> {
    let a = v.as_array()?;
    let orig = come_pathlib(a.first()?.as_str()?);
    let byte = match a.get(1) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(-1),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(-1),
        Some(Value::Bool(b)) => i64::from(*b),
        _ => -1,
    };
    let dove = a.get(3).and_then(Value::as_str).unwrap_or("").to_string();
    let quando = match a.get(4) {
        Some(Value::Number(n)) => n.as_f64(),
        _ => None,
    };
    Some((orig, byte, dove, quando))
}

/// voci = `[[percorso, byte, e_cartella, dove, ora], ...]`. Ritorna (indici delle voci rimesse,
/// problemi).
pub fn ripristina(voci: &[Value]) -> (Vec<usize>, Vec<String>) {
    let mut rimesse = Vec::new();
    let mut problemi = Vec::new();
    for (i, v) in voci.iter().enumerate() {
        let Some((orig, byte, dove, quando)) = leggi_voce(v) else {
            problemi.push(tf("non è più nel Cestino (svuotato o già rimesso): {0}", &[v]));
            continue;
        };
        let esito = (|| -> io::Result<bool> {
            if occupato(&orig) {
                problemi.push(tf("posto occupato: {0}", &[&orig.display()]));
                return Ok(false);
            }
            let Some((fr, fi)) = trova(&orig, byte, &dove, quando)? else {
                problemi.push(tf("non è più nel Cestino (svuotato o già rimesso): {0}", &[&orig.display()]));
                return Ok(false);
            };
            if let Some(sopra) = orig.parent()
                && !sopra.as_os_str().is_empty()
            {
                fs::create_dir_all(sopra)?;
            }
            if let Err(e) = rimessi::segna([(fr.as_path(), orig.as_path())]) {
                problemi.push(format!("rimessi.jsonl: {e}"));
            }
            // stesso disco: un colpo solo, mai sopra (anche Linux)
            match rinomina_esclusiva(&fr, &orig) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(e),
                Err(_) => {
                    sposta_file(&fr, &orig, false)?;
                    let _ = rimessi::segna([(orig.as_path(), orig.as_path())]); // la copia puo' essere durata molto
                }
            }
            if let Some(fi) = fi
                && !occupato(&fr)
            {
                // metadati del Cestino: la voce non c'e' piu'
                let _ = fs::remove_file(fi);
            }
            Ok(true)
        })();
        match esito {
            Ok(true) => rimesse.push(i),
            Ok(false) => {}
            Err(e) => problemi.push(format!("{}: {e}", orig.display())),
        }
    }
    (rimesse, problemi)
}

#[cfg(test)]
mod prove;
