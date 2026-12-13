// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rinomina in blocco: regole applicate in ordine fisso, anteprima, esecuzione a due fasi con
//! registro per annullare.
//!
//! Ordine delle regole: modello -> trova/sostituisci -> pulizia -> maiuscole ->
//! prefisso/suffisso -> numerazione -> estensione.
//!
//! Campi del modello: {nome} {ext} {cartella} {n} {data:%Y-%m-%d} (data di scatto EXIF,
//! altrimenti data di modifica) {mdata:%Y-%m-%d} (data di modifica) {artista} {titolo} {album}
//! {traccia} {anno} (tag audio) {autore} {titolo} (epub e pdf).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use chrono::NaiveDateTime;
use image::{ImageDecoder, ImageReader};
use lofty::file::TaggedFileExt;
use lofty::tag::{ItemKey, Tag};
use regex::{NoExpand, Regex, RegexBuilder};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::base::{Avanzamento, Errore, Esito, Ferma, Pezzo, naturale, nome, radice, suffisso, suffisso_minuscolo};
use crate::lingua::{t, tf};
use crate::sicuro::{data_modifica, problema_nome, scrivi_registro, sposta_a_due_fasi, tutti};

#[cfg(test)]
pub(crate) mod prove;

fn regex(testo: &str) -> Option<Regex> {
    Regex::new(testo).ok()
}

/// Un campo del modello: `{nome}` o `{nome:formato}`.
pub static CAMPO: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\{(\w+)(?::([^{}]*))?\}"));
static PAROLA: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"[^\W_]+"));
static SPAZI: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\s+"));

pub const ESTENSIONI_FOTO: &[&str] = &[".jpg", ".jpeg", ".tif", ".tiff", ".heic", ".png", ".webp"];
pub const ESTENSIONI_AUDIO: &[&str] = &[".mp3", ".flac", ".m4a", ".m4b", ".ogg", ".opus", ".wma", ".aac", ".wav"];

/// Le regole, con i valori come in impostazioni e riga di comando.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regole {
    pub modello: String,
    pub trova: String,
    pub sostituisci: String,
    pub regex: bool,
    /// true = distingue maiuscole nella ricerca
    pub maiuscole_trova: bool,
    pub togli_accenti: bool,
    /// spazi doppi e ai bordi
    pub spazi_puliti: bool,
    /// "" | "a_spazi" | "a_trattini_bassi"
    pub trattini_bassi: String,
    /// caratteri da togliere, es. "#[]"
    pub togli_caratteri: String,
    /// "" | "minuscole" | "maiuscole" | "iniziali" | "frase"
    pub caso: String,
    pub prefisso: String,
    pub suffisso: String,
    /// "" | "prefisso" | "suffisso"
    pub numera: String,
    pub numera_da: i64,
    pub numera_passo: i64,
    pub numera_cifre: usize,
    pub numera_separatore: String,
    pub numera_per_cartella: bool,
    /// "" = invariata, "minuscola", o nuova (".txt")
    pub estensione: String,
}

impl Default for Regole {
    fn default() -> Self {
        Regole {
            modello: "{nome}".into(),
            trova: String::new(),
            sostituisci: String::new(),
            regex: false,
            maiuscole_trova: false,
            togli_accenti: false,
            spazi_puliti: false,
            trattini_bassi: String::new(),
            togli_caratteri: String::new(),
            caso: String::new(),
            prefisso: String::new(),
            suffisso: String::new(),
            numera: String::new(),
            numera_da: 1,
            numera_passo: 1,
            numera_cifre: 3,
            numera_separatore: " ".into(),
            numera_per_cartella: false,
            estensione: String::new(),
        }
    }
}

/// Una riga dell'anteprima.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    pub vecchio: PathBuf,
    pub nuovo: String,
    pub problema: Option<String>,
    pub attivo: bool,
}

impl Voce {
    pub fn nuova(vecchio: PathBuf, nuovo: impl Into<String>) -> Self {
        Voce { vecchio, nuovo: nuovo.into(), problema: None, attivo: true }
    }

    /// Il nome cambia davvero.
    pub fn cambia(&self) -> bool {
        self.nuovo != nome(&self.vecchio)
    }
}

/// La data di modifica; errore se il disco ne dà una impossibile.
pub fn data_file(p: &Path) -> Esito<NaiveDateTime> {
    data_modifica(p)
        .ok_or_else(|| Errore::valore(tf("{0}: data del file impossibile, rinominalo senza {{data}}", &[&nome(p)])))
}

fn estensioni_insieme<S: AsRef<str>>(estensioni: &[S]) -> HashSet<String> {
    estensioni
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect()
}

/// I file da rinominare, in ordine: "nome" (naturale), "data" o "dimensione", cartella per cartella.
pub fn elenca<S: AsRef<str>>(cartella: &Path, sottocartelle: bool, estensioni: &[S], ordine: &str) -> Vec<PathBuf> {
    let est = estensioni_insieme(estensioni);
    let files: Vec<PathBuf> = tutti(cartella, sottocartelle, None)
        .filter(|p| p.is_file() && !nome(p).starts_with(".orgtmp_"))
        .filter(|p| est.is_empty() || est.contains(&suffisso_minuscolo(p)))
        .collect();
    let sopra = |p: &Path| p.parent().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    type Chiave = (String, u128, Vec<Pezzo>);
    let mut chiavi: Vec<(Chiave, PathBuf)> = files
        .into_iter()
        .map(|p| {
            let md = fs::metadata(&p).ok();
            let mezzo = match ordine {
                "data" => md
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos()),
                "dimensione" => md.map_or(0, |m| u128::from(m.len())),
                _ => 0,
            };
            ((sopra(&p), mezzo, naturale(&nome(&p))), p)
        })
        .collect();
    chiavi.sort_by(|a, b| a.0.cmp(&b.0));
    chiavi.into_iter().map(|(_, p)| p).collect()
}

// --- metadati ------------------------------------------------------------------------------

/// Un valore per il modello: testo o data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Valore {
    Testo(String),
    Data(NaiveDateTime),
}

/// Data di scatto dall'EXIF (foto JPG, TIFF, PNG, WebP); `None` se non c'è o non si legge.
pub fn data_scatto(p: &Path) -> Option<NaiveDateTime> {
    crate::nuvola::permetti_lettura(p).ok()?; // solo cloud: leggerla la scarica
    let dati = fs::read(p).ok()?;
    let mut dec = ImageReader::new(Cursor::new(&dati[..])).with_guessed_format().ok()?.into_decoder().ok()?;
    let grezzo = dec.exif_metadata().ok().flatten()?;
    let testo = crate::exif::leggi(&grezzo)?.data_scatto()?;
    let testo: String = testo.trim().chars().take(19).collect();
    NaiveDateTime::parse_from_str(&testo, "%Y:%m:%d %H:%M:%S").ok()
}

fn tag_audio(p: &Path) -> HashMap<String, Valore> {
    let mut out = HashMap::new();
    if crate::nuvola::da_saltare(p) {
        return out; // solo cloud: leggerlo lo scarica
    }
    let Ok(f) = lofty::read_from_path(p) else { return out };
    let Some(tag): Option<&Tag> = f.primary_tag().or_else(|| f.first_tag()) else { return out };
    let g = |k: ItemKey| tag.get_string(k).unwrap_or("").to_string();
    let artista = Some(g(ItemKey::TrackArtist)).filter(|s| !s.is_empty()).unwrap_or_else(|| g(ItemKey::AlbumArtist));
    let traccia = g(ItemKey::TrackNumber).split('/').next().unwrap_or("").to_string();
    let data = Some(g(ItemKey::RecordingDate)).filter(|s| !s.is_empty()).unwrap_or_else(|| g(ItemKey::Year));
    for (k, v) in [
        ("artista", artista),
        ("titolo", g(ItemKey::TrackTitle)),
        ("album", g(ItemKey::AlbumTitle)),
        ("traccia", traccia),
        ("anno", data.chars().take(4).collect()),
    ] {
        out.insert(k.to_string(), Valore::Testo(v));
    }
    out
}

/// I metadati che servono al modello. Errore solo se serve la data e il disco ne dà una impossibile.
pub fn metadati(p: &Path, servono: &HashSet<String>) -> Esito<HashMap<String, Valore>> {
    let est = suffisso_minuscolo(p);
    let serve = |k: &[&str]| k.iter().any(|x| servono.contains(*x));
    let mut out = HashMap::new();
    if serve(&["artista", "titolo", "album", "traccia", "anno"]) && ESTENSIONI_AUDIO.contains(&est.as_str()) {
        out.extend(tag_audio(p));
    }
    if serve(&["titolo", "autore"])
        && (est == ".epub" || est == ".pdf")
        && let Ok(m) = crate::documenti::leggi(p)
    {
        for (k, campo) in [("titolo", "title"), ("autore", "artist")] {
            if let Some(v) = m.get(campo).map(|v| v.trim()).filter(|v| !v.is_empty()) {
                out.insert(k.to_string(), Valore::Testo(v.to_string()));
            }
        }
    }
    if servono.contains("data") {
        let scatto = if ESTENSIONI_FOTO.contains(&est.as_str()) { data_scatto(p) } else { None };
        let d = match scatto {
            Some(d) => d,
            None => data_file(p)?,
        };
        out.insert("data".into(), Valore::Data(d));
    }
    if servono.contains("mdata") {
        out.insert("mdata".into(), Valore::Data(data_file(p)?));
    }
    Ok(out)
}

// --- regole --------------------------------------------------------------------------------

/// `str.zfill`: zeri davanti fino a `larghezza` (il segno resta davanti).
fn zfill(s: &str, larghezza: usize) -> String {
    let (segno, cifre) = match s.strip_prefix(['-', '+']) {
        Some(resto) => (&s[..1], resto),
        None => ("", s),
    };
    let manca = larghezza.saturating_sub(s.chars().count());
    format!("{segno}{}{cifre}", "0".repeat(manca))
}

fn data_formattata(d: &NaiveDateTime, formato: Option<&str>) -> String {
    let mut s = String::new();
    // un formato sbagliato non fa cadere niente: si usa quello predefinito
    if write!(s, "{}", d.format(formato.filter(|f| !f.is_empty()).unwrap_or("%Y-%m-%d"))).is_err() {
        s.clear();
        let _ = write!(s, "{}", d.format("%Y-%m-%d"));
    }
    s
}

fn riempi(modello: &str, p: &Path, n_testo: &str, meta: &HashMap<String, Valore>) -> (String, Vec<String>) {
    let mut mancanti = Vec::new();
    let Some(campo) = CAMPO.as_ref() else { return (modello.to_string(), mancanti) };
    let testo = campo
        .replace_all(modello, |m: &regex::Captures| {
            let k = m.get(1).map_or("", |x| x.as_str());
            let fmt = m.get(2).map(|x| x.as_str());
            match k {
                "nome" => radice(p),
                "ext" => suffisso(p).trim_start_matches('.').to_string(),
                "cartella" => p.parent().map(nome).unwrap_or_default(),
                "n" => n_testo.to_string(),
                _ => match meta.get(k) {
                    None => {
                        mancanti.push(k.to_string());
                        String::new()
                    }
                    Some(Valore::Testo(v)) if v.is_empty() => {
                        mancanti.push(k.to_string());
                        String::new()
                    }
                    Some(Valore::Data(d)) => data_formattata(d, fmt),
                    Some(Valore::Testo(v)) => {
                        let cifre = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
                        match fmt {
                            Some(f) if k == "traccia" && cifre(f) && cifre(v) => zfill(v, f.parse::<usize>().unwrap_or(0).min(20)),
                            _ => v.replace(['/', '\\'], "-").replace(':', " -"),
                        }
                    }
                },
            }
        })
        .into_owned();
    (testo, mancanti)
}

fn caso(s: &str, caso: &str) -> String {
    match caso {
        "minuscole" => s.to_lowercase(),
        "maiuscole" => s.to_uppercase(),
        "iniziali" => match PAROLA.as_ref() {
            Some(r) => r
                .replace_all(s, |m: &regex::Captures| {
                    let parola = m.get(0).map_or("", |x| x.as_str());
                    let mut c = parola.chars();
                    c.next()
                        .map(|p| p.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
                        .unwrap_or_default()
                })
                .into_owned(),
            None => s.to_string(),
        },
        "frase" => {
            let s = s.to_lowercase();
            let mut c = s.chars();
            c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
        _ => s.to_string(),
    }
}

fn numero(r: &Regole, i: usize) -> String {
    let n = r.numera_da.saturating_add((i as i64).saturating_mul(r.numera_passo));
    zfill(&n.to_string(), r.numera_cifre.max(1))
}

/// La sostituzione scritta come in Python (`\1`, `\g<1>`, `\g<nome>`, `\\`) nella forma del
/// crate regex (`${1}`, `${nome}`, `$$`).
fn sostituzione_python(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '$' => out.push_str("$$"),
            '\\' => match c.next() {
                Some(d) if d.is_ascii_digit() => {
                    let mut n = d.to_string();
                    if let Some(e) = c.peek().copied().filter(char::is_ascii_digit) {
                        n.push(e);
                        c.next();
                    }
                    out.push_str(&format!("${{{n}}}"));
                }
                Some('g') => {
                    if c.next() != Some('<') {
                        return Err("bad escape \\g".into());
                    }
                    let nome: String = c.by_ref().take_while(|ch| *ch != '>').collect();
                    if nome.is_empty() {
                        return Err("missing group name".into());
                    }
                    out.push_str(&format!("${{{nome}}}"));
                }
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(altro) if altro.is_ascii_alphabetic() => return Err(format!("bad escape \\{altro}")),
                Some(altro) => {
                    out.push('\\');
                    out.push(altro);
                }
                None => out.push('\\'),
            },
            altro => out.push(altro),
        }
    }
    Ok(out)
}

/// (nuovo nome, problema). `i` = posizione per la numerazione (da 0).
pub fn nuovo_nome(p: &Path, r: &Regole, i: usize, meta: &HashMap<String, Valore>) -> (String, Option<String>) {
    let n_testo = numero(r, i);
    let modello = if r.modello.is_empty() { "{nome}" } else { r.modello.as_str() };
    let (mut stem, mancanti) = riempi(modello, p, &n_testo, meta);
    if !r.trova.is_empty() {
        if r.regex {
            let espressione = RegexBuilder::new(&r.trova).case_insensitive(!r.maiuscole_trova).build();
            match (espressione, sostituzione_python(&r.sostituisci)) {
                (Ok(e), Ok(s)) => stem = e.replace_all(&stem, s.as_str()).into_owned(),
                (Err(e), _) => return (nome(p), Some(tf("regex non valida: {0}", &[&e]))),
                (_, Err(e)) => return (nome(p), Some(tf("regex non valida: {0}", &[&e]))),
            }
        } else if r.maiuscole_trova {
            stem = stem.replace(&r.trova, &r.sostituisci);
        } else if let Ok(e) = RegexBuilder::new(&regex::escape(&r.trova)).case_insensitive(true).build() {
            stem = e.replace_all(&stem, NoExpand(&r.sostituisci)).into_owned();
        }
    }
    if r.togli_accenti {
        stem = stem.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    }
    if !r.togli_caratteri.is_empty() {
        stem = stem.chars().filter(|c| !r.togli_caratteri.contains(*c)).collect();
    }
    match r.trattini_bassi.as_str() {
        "a_spazi" => stem = stem.replace('_', " "),
        "a_trattini_bassi" => stem = stem.replace(' ', "_"),
        _ => {}
    }
    if r.spazi_puliti
        && let Some(s) = SPAZI.as_ref()
    {
        stem = s.replace_all(&stem, " ").trim().to_string();
    }
    stem = caso(&stem, &r.caso);
    stem = format!("{}{stem}{}", r.prefisso, r.suffisso);
    match r.numera.as_str() {
        "prefisso" => stem = format!("{n_testo}{}{stem}", r.numera_separatore),
        "suffisso" => stem = format!("{stem}{}{n_testo}", r.numera_separatore),
        _ => {}
    }
    let mut est = suffisso(p);
    if r.estensione == "minuscola" {
        est = est.to_lowercase();
    } else if !r.estensione.is_empty() {
        est = if r.estensione.starts_with('.') { r.estensione.clone() } else { format!(".{}", r.estensione) };
        if est == "." {
            est.clear();
        }
    }
    let nuovo = stem + &est;
    if !mancanti.is_empty() {
        let unici: BTreeSet<String> = mancanti.into_iter().collect();
        return (nuovo, Some(format!("manca: {}", unici.into_iter().collect::<Vec<_>>().join(", "))));
    }
    let problema = if nuovo != nome(p) { problema_nome(&nuovo) } else { None };
    (nuovo, problema)
}

/// Le righe dell'anteprima, coi conflitti segnati. Errore se serve una data impossibile.
pub fn anteprima(files: &[PathBuf], r: &Regole, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Vec<Voce>> {
    let servono: HashSet<String> = CAMPO
        .as_ref()
        .map(|c| c.captures_iter(&r.modello).filter_map(|m| m.get(1).map(|x| x.as_str().to_string())).collect())
        .unwrap_or_default();
    let fissi = ["nome", "ext", "cartella", "n"];
    let leggi_meta = servono.iter().any(|k| !fissi.contains(&k.as_str()));
    let mut voci = Vec::new();
    let mut contatori: HashMap<String, usize> = HashMap::new();
    for (k, p) in files.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let chiave = if r.numera_per_cartella {
            p.parent().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default()
        } else {
            String::new()
        };
        let conta = contatori.entry(chiave).or_insert(0);
        let i = *conta;
        *conta += 1;
        let meta = if leggi_meta { metadati(p, &servono)? } else { HashMap::new() };
        let (nuovo, problema) = nuovo_nome(p, r, i, &meta);
        voci.push(Voce { vecchio: p.clone(), nuovo, problema, attivo: true });
        if let Some(av) = avanzamento {
            av(k + 1, files.len());
        }
    }
    segna_conflitti(&mut voci);
    Ok(voci)
}

/// Due file con lo stesso nome finale, o nome finale già preso da un file che non cambia:
/// conflitto (Windows non distingue maiuscole).
pub fn segna_conflitti(voci: &mut [Voce]) {
    let minuscolo = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut finali: HashMap<String, usize> = HashMap::new();
    for i in 0..voci.len() {
        if voci[i].problema.is_some() || !voci[i].cambia() {
            continue;
        }
        let chiave = minuscolo(&crate::base::con_nome(&voci[i].vecchio, &voci[i].nuovo));
        if let Some(&j) = finali.get(&chiave) {
            voci[i].problema = Some(t("stesso nome di un altro file"));
            if voci[j].problema.is_none() {
                voci[j].problema = Some(t("stesso nome di un altro file"));
            }
            continue;
        }
        finali.insert(chiave, i);
    }
    // chi resta fermo non libera il suo nome: si ricontrolla finche' l'elenco non cambia piu'
    loop {
        let liberati: HashSet<String> =
            voci.iter().filter(|v| v.cambia() && v.problema.is_none()).map(|v| minuscolo(&v.vecchio)).collect();
        let mut cambiate = false;
        for v in voci.iter_mut().filter(|v| v.cambia() && v.problema.is_none()) {
            let dest = crate::base::con_nome(&v.vecchio, &v.nuovo);
            let chiave = minuscolo(&dest);
            if dest.exists() && !liberati.contains(&chiave) && chiave != minuscolo(&v.vecchio) {
                v.problema = Some(t("esiste già un file con questo nome"));
                cambiate = true;
            }
        }
        if !cambiate {
            break;
        }
    }
    for v in voci.iter_mut() {
        v.attivo = v.cambia() && v.problema.is_none();
    }
}

/// Rinomina le voci attive (a due fasi: scambi e sole maiuscole funzionano) e scrive il
/// registro per annullare. Ritorna (quante, registro).
pub fn esegui(voci: &[Voce], ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<(usize, Option<PathBuf>)> {
    let mosse: Vec<(PathBuf, PathBuf)> = voci
        .iter()
        .filter(|v| v.attivo && v.cambia() && v.problema.is_none())
        .map(|v| (v.vecchio.clone(), crate::base::con_nome(&v.vecchio, &v.nuovo)))
        .collect();
    let Some((primo, _)) = mosse.first() else { return Ok((0, None)) };
    let cartella = primo.parent().map(|c| c.display().to_string()).unwrap_or_default();
    let fatte = sposta_a_due_fasi(&mosse, ferma, avanzamento)?;
    let reg = scrivi_registro("rinomina", &fatte, &tf("{0} file in {1}", &[&fatte.len(), &cartella])).map_err(|e| {
        // i file sono gia' rinominati: dirlo
        Errore::valore(tf("spostati, ma registro non scritto (annullamento non disponibile): {0}", &[&e]))
    })?;
    Ok((fatte.len(), reg))
}
