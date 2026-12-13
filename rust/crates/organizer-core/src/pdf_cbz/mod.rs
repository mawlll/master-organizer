// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! PDF (compressione con Ghostscript) e fumetti (una cartella di immagini diventa un .cbz).
//!
//! - [`comprimi_uno`]: il risultato si tiene SOLO se piu' piccolo, leggibile e con le stesse
//!   pagine. Modo [`Modo::Affianca`] = «x_compressed.pdf» accanto; [`Modo::Sostituisci`] =
//!   originale nel Cestino, compresso al suo posto.
//! - [`crea_cbz`]: ogni sottocartella diventa «<nome>.cbz»; la cartella va nel Cestino solo se
//!   chiesto e solo dopo aver verificato l'archivio (e se nel frattempo non e' cambiata).

pub mod strumenti;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::archivi::{data_zip, errore_zip, zip_buono};
use crate::base::{
    Errore, Esito, naturale, nome, nome_provvisorio, ordina_percorsi, radice, suffisso_minuscolo, testo,
};
use crate::lingua::{t, tf};
use crate::processo::{self, Opzioni};
use crate::sicuro::{cammina, cestino, collegamento, metti_senza_sovrascrivere, nome_libero, tutti};

pub mod sopra;

#[cfg(test)]
mod prove;

/// Le qualita' di Ghostscript: (etichetta, valore di -dPDFSETTINGS).
pub const QUALITA: &[(&str, &str)] = &[
    ("schermo (72 dpi)", "screen"),
    ("ebook (150 dpi)", "ebook"),
    ("stampa (300 dpi)", "printer"),
    ("prestampa", "prepress"),
];

/// Tempo massimo di Ghostscript su un file.
pub const ATTESA: Duration = Duration::from_secs(900);

/// Che fare del PDF compresso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// «x_compressed.pdf» accanto all'originale
    Affianca,
    /// originale nel Cestino, compresso al suo posto
    Sostituisci,
}

/// L'esito da mostrare; `avviso` = in evidenza (il `class Avviso(str)` di Python: e' il tipo a
/// dirlo, non le parole, perche' il testo e' tradotto).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Messaggio {
    pub testo: String,
    pub avviso: bool,
}

impl Messaggio {
    fn normale(testo: String) -> Self {
        Messaggio { testo, avviso: false }
    }

    fn avviso(testo: String) -> Self {
        Messaggio { testo, avviso: true }
    }
}

impl fmt::Display for Messaggio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.testo)
    }
}

/// Il comando per installare Ghostscript nel modo del sistema in uso (winget, Homebrew, apt, pacman).
pub fn come_installare_ghostscript() -> String {
    processo::comando_installa("ArtifexSoftware.GhostScript", "ghostscript", "ghostscript", "ghostscript", "ghostscript")
}

/// Ghostscript: nel PATH, poi nelle cartelle di sistema (Homebrew...) e su Windows in quelle dove lo
/// mette il suo installatore. Il comando per installarlo e' `come_installare_ghostscript`.
pub fn trova_ghostscript() -> Option<PathBuf> {
    for nome in ["gswin64c", "gswin32c", "gs"] {
        if let Some(p) = processo::trova_o_sistema(nome) {
            return Some(p);
        }
    }
    if cfg!(windows) { cerca_installato(Path::new("C:\\")) } else { None }
}

/// `C:\Program Files*\gs\gs*\bin\gswin*c.exe`, la versione piu' alta (ordine naturale: Python
/// metteva gs9 sopra gs10).
fn cerca_installato(disco: &Path) -> Option<PathBuf> {
    let figli = |c: &Path, inizio: &str| -> Vec<PathBuf> {
        fs::read_dir(c)
            .map(|voci| {
                voci.flatten().map(|v| v.path()).filter(|p| nome(p).to_lowercase().starts_with(inizio)).collect()
            })
            .unwrap_or_default()
    };
    let mut trovati: Vec<PathBuf> = Vec::new();
    for programmi in figli(disco, "program files") {
        for gs in figli(&programmi.join("gs"), "gs") {
            trovati.extend(
                figli(&gs.join("bin"), "gswin")
                    .into_iter()
                    .filter(|p| nome(p).to_lowercase().ends_with("c.exe") && p.is_file()),
            );
        }
    }
    trovati.sort_by_cached_key(|p| std::cmp::Reverse(naturale(&testo(p)))); // gs10 dopo gs9
    trovati.into_iter().next()
}

/// I PDF da comprimere (non quelli gia' compressi da noi), in ordine.
pub fn piano_pdf(cartella: &Path, sottocartelle: bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = tutti(cartella, sottocartelle, None)
        .filter(|p| suffisso_minuscolo(p) == ".pdf" && p.is_file() && !radice(p).to_lowercase().contains("_compressed"))
        // solo cloud: Ghostscript lo leggerebbe tutto (lo scaricherebbe): fuori dal piano, contato
        .filter(|p| !crate::nuvola::da_saltare(p))
        .collect();
    ordina_percorsi(&mut v);
    v
}

/// Pagine del PDF; `None` se non si legge (rotto, cifrato).
pub fn pagine(p: &Path) -> Option<usize> {
    crate::nuvola::permetti_lettura(p).ok()?; // solo cloud: leggerlo lo scarica
    let opzioni = lopdf::LoadOptions { strict: false, ..Default::default() };
    let doc = lopdf::Document::load_with_options(p, opzioni).ok()?;
    if doc.is_encrypted() {
        return None;
    }
    Some(doc.get_pages().len())
}

fn quante(n: Option<usize>) -> String {
    n.map_or_else(|| "?".to_string(), |n| n.to_string())
}

/// Comprime un PDF. Ritorna (esito, peso prima, peso dopo). Il compresso si tiene solo se piu'
/// piccolo, leggibile e con lo stesso numero di pagine. Errore se `p` non e' un PDF o se
/// Ghostscript non parte.
pub fn comprimi_uno(gs: &Path, p: &Path, qualita: &str, modo: Modo, attesa: Duration) -> Esito<(Messaggio, u64, u64)> {
    if !p.is_file() || suffisso_minuscolo(p) != ".pdf" {
        return Err(Errore::valore(tf("non è un PDF: {0}", &[&p.display()])));
    }
    crate::nuvola::permetti_lettura(p)?; // solo cloud: Ghostscript lo leggerebbe tutto
    let prima = fs::metadata(p)?.len();
    let tmp = nome_provvisorio(p.parent().unwrap_or(Path::new("")), ".pdf");
    let esito = comprimi_in(gs, p, &tmp, qualita, modo, attesa, prima);
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = fs::remove_file(&tmp); // solo il nostro file temporaneo
    }
    esito
}

fn comprimi_in(
    gs: &Path,
    p: &Path,
    tmp: &Path,
    qualita: &str,
    modo: Modo,
    attesa: Duration,
    prima: u64,
) -> Esito<(Messaggio, u64, u64)> {
    let comando: Vec<String> = vec![
        testo(gs),
        "-sDEVICE=pdfwrite".into(),
        "-dCompatibilityLevel=1.5".into(),
        format!("-dPDFSETTINGS=/{qualita}"),
        "-dNOPAUSE".into(),
        "-dQUIET".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        // per Ghostscript «%» nel nome del file d'uscita e' un segnaposto: va raddoppiato
        format!("-sOutputFile={}", testo(tmp).replace('%', "%%")),
        testo(p),
    ];
    let uscita = match processo::esegui_con(&comando, &Opzioni { attesa: Some(attesa), ..Opzioni::default() }) {
        Ok(u) => u,
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            return Ok((Messaggio::normale(t("troppo lento, saltato")), prima, 0));
        }
        Err(e) => return Err(e.into()),
    };
    if !uscita.riuscito() {
        let err: String = uscita.err.chars().take(120).collect();
        return Ok((Messaggio::avviso(tf("errore Ghostscript: {0}", &[&err.trim()])), prima, 0));
    }
    let dopo = fs::metadata(tmp).map(|m| m.len()).unwrap_or(0);
    if dopo == 0 || dopo >= prima {
        return Ok((Messaggio::normale(t("non conviene (resta l'originale)")), prima, dopo));
    }
    let (n_dopo, n_prima) = (pagine(tmp), pagine(p));
    if n_dopo.is_none_or(|n| n == 0) || (n_prima.is_some() && n_dopo != n_prima) {
        let testo =
            tf("risultato non valido ({0} pagine su {1}): resta l'originale", &[&quante(n_dopo), &quante(n_prima)]);
        return Ok((Messaggio::normale(testo), prima, 0));
    }
    match modo {
        Modo::Sostituisci => {
            cestino(p, false)?; // il nuovo file prende il suo posto
            metti_senza_sovrascrivere(tmp, p)?;
        }
        Modo::Affianca => {
            let accanto = p.with_file_name(format!("{}_compressed.pdf", radice(p)));
            metti_senza_sovrascrivere(tmp, &accanto)?;
        }
    }
    Ok((Messaggio::normale(t("compresso")), prima, dopo))
}

// --- CBZ ----------------------------------------------------------------------------------------

/// Le sottocartelle (non collegamenti) che hanno almeno un file, in ordine.
pub fn piano_cbz(cartella: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(cartella)
        .map(|voci| {
            voci.flatten()
                .map(|v| v.path())
                .filter(|d| d.is_dir() && !collegamento(d) && tutti(d, true, None).any(|f| f.is_file()))
                .collect()
        })
        .unwrap_or_default();
    ordina_percorsi(&mut v);
    v
}

/// Una voce dello stato di una cartella: (percorso relativo, e' un file, byte, data in ns).
pub type VoceStato = (String, bool, u64, u128);
/// `_stato_cartella` finta nei collaudi.
pub type StatoFinto = Arc<dyn Fn(&Path) -> Vec<VoceStato> + Send + Sync>;

/// Com'e' fatta la cartella adesso: serve a vedere se cambia mentre si archivia.
fn stato_cartella(c: &Path) -> Vec<VoceStato> {
    if let Some(finto) = crate::innesto!("pdf_cbz.stato_cartella", StatoFinto) {
        return finto(c);
    }
    let mut out: Vec<VoceStato> = tutti(c, true, None)
        .filter_map(|f| {
            let m = fs::metadata(&f).ok()?;
            let ns = m
                .modified()
                .ok()
                .and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            let rel = f.strip_prefix(c).map(testo).unwrap_or_else(|_| testo(&f));
            Some((rel, m.is_file(), if m.is_file() { m.len() } else { 0 }, ns))
        })
        .collect();
    out.sort();
    out
}

fn relativo(f: &Path, c: &Path) -> String {
    f.strip_prefix(c)
        .unwrap_or(f)
        .components()
        .map(|x| x.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Chiude una cartella in «<nome>.cbz» accanto (mai sopra un file che c'e' gia'). Ritorna
/// (esito, archivio). Un elemento non letto o un collegamento dentro = niente archivio.
pub fn crea_cbz(cartella: &Path, cestina_cartella: bool) -> Esito<(Messaggio, PathBuf)> {
    let c = cartella;
    if !c.is_dir() {
        return Err(Errore::valore(tf("non è una cartella: {0}", &[&c.display()])));
    }
    let prima = stato_cartella(c);
    let su = c.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dest = nome_libero(&su.join(format!("{}.cbz", nome(c))), None);
    let mut saltati: Vec<String> = Vec::new();
    let mut files: Vec<PathBuf> = tutti(c, true, Some(&mut saltati)).filter(|f| f.is_file()).collect();
    for passo in cammina(c, false, None) {
        // collegamenti: `tutti` li scarta senza dirlo
        saltati.extend(passo.collegamenti.iter().map(|x| x.to_string_lossy().into_owned()));
    }
    // solo cloud: leggerli li scarica, e un CBZ senza di loro sarebbe a meta': come i non letti
    saltati.extend(files.iter().filter(|f| crate::nuvola::da_saltare(f)).map(|f| testo(f)));
    if !saltati.is_empty() {
        // come archivi::comprimi: mai un archivio a meta'
        return Err(Errore::Io(io::Error::other(tf(
            "{0} elementi non letti o collegamenti: archivio non completo, non creato",
            &[&saltati.len()],
        ))));
    }
    files.sort_by_cached_key(|f| relativo(f, c).to_lowercase());
    let tmp = nome_provvisorio(su, ".cbz");
    let esito = scrivi_cbz(&tmp, c, &files).and_then(|()| {
        if !zip_buono(&tmp, files.len()) {
            return Err(Errore::Io(io::Error::other(t("archivio non verificato"))));
        }
        Ok(metti_senza_sovrascrivere(&tmp, &dest)?)
    });
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = fs::remove_file(&tmp);
    }
    let dest = esito?;
    if cestina_cartella {
        if stato_cartella(c) != prima {
            // cambiata mentre si archiviava
            let testo = tf("{0} file, cartella NON al Cestino: cambiata durante l'archivio", &[&files.len()]);
            return Ok((Messaggio::avviso(testo), dest));
        }
        cestino(c, true)?;
    }
    Ok((Messaggio::normale(tf("{0} file", &[&files.len()])), dest))
}

/// Le immagini sono gia' compresse: si mettono come sono. Una data prima del 1980 entra lo stesso.
fn scrivi_cbz(tmp: &Path, c: &Path, files: &[PathBuf]) -> Esito<()> {
    let file = File::options().write(true).create_new(true).open(tmp)?;
    let mut z = zip::ZipWriter::new(BufWriter::new(file));
    let base = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for f in files {
        let mut sorgente = File::open(f)?;
        let m = sorgente.metadata()?;
        let opzioni =
            base.last_modified_time(data_zip(m.modified().ok())).large_file(m.len() >= u64::from(u32::MAX) - (1 << 20));
        z.start_file(relativo(f, c), opzioni).map_err(errore_zip)?;
        io::copy(&mut sorgente, &mut z)?;
    }
    let mut scrittore = z.finish().map_err(errore_zip)?;
    scrittore.flush()?;
    scrittore.get_ref().sync_all()?;
    Ok(())
}
