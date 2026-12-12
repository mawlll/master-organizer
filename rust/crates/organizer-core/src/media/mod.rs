// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Film e serie (funzioni da gestore di raccolte): riconosce titolo/anno/episodio dal nome,
//! riordina nella struttura di Emby/Jellyfin/Plex/Kodi, controlla cosa manca. Stesse regole del
//! resto: anteprima, mai sovrascrivere, spostamenti annullabili. La parte online (TMDB, .nfo,
//! locandine) è in `tmdb`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::base::{Avanzamento, Errore, Esito, Ferma, confronta_percorsi, nome, ordina_percorsi, radice, suffisso};
use crate::lingua::{t, tf};
use crate::sicuro::{self, NOMI_RISERVATI, carattere_vietato, tutti};

mod tecnico;
pub use tecnico::{Tecniche, info_tecniche, lingua_breve};

#[cfg(test)]
mod prove;

pub const VIDEO: &[&str] = &[".mkv", ".mp4", ".avi", ".m4v", ".mov", ".wmv", ".mpg", ".mpeg", ".ts", ".m2ts", ".webm"];
pub const SOTTOTITOLI: &[&str] = &[".srt", ".ass", ".ssa", ".sub", ".idx", ".vtt"];
const IMMAGINI: &[&str] = &[".jpg", ".jpeg", ".png"];

const PAROLE_RUMORE: &str = r"2160p|1080p|1080i|720p|576p|480p|4k|uhd|bluray|blu-ray|bdrip|brrip|web-?dl|webrip|hdtv|dvdrip|dvd|hdr10|hdr|x26[45]|h26[45]|hevc|xvid|divx|aac|ac3|dts|ddp?5|ita|eng|multi|sub|remux|repack|proper|extended|unrated";

fn regex(testo: &str) -> Option<Regex> {
    Regex::new(testo).ok()
}

static SCARTI: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"(?i)\b(?:sample|trailer)\b"));
static EPISODIO: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"(?i)\bs(\d{1,2})[ ._-]*e(\d{1,3})(?:[ ._-]*e(\d{1,3}))?\b|\b(\d{1,2})x(\d{2,3})\b"));
static CIFRE: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\d+"));
static RUMORE: LazyLock<Option<Regex>> = LazyLock::new(|| regex(&format!(r"(?i)\b({PAROLE_RUMORE})\b")));
static RUMORE_INIZIO: LazyLock<Option<Regex>> = LazyLock::new(|| regex(&format!(r"(?i)^\b({PAROLE_RUMORE})\b")));
/// Cartella di una stagione («Season 1», «Stagione 02», «S3», «Specials»).
pub static CARTELLA_STAGIONE: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"(?i)^(?:season|stagione|serie|s)[ ._-]*\d{1,2}$|^specials?$|^speciali$"));
static PARENTESI: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\[[^\]]*\]|\{[^}]*\}"));
static PUNTI: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"[._]+"));
static SPAZI: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\s+"));
static ANNO_IN_CODA: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"[ (\[]((?:19|20)\d\d)[)\]]?$"));

/// True se il nome della cartella è quello di una stagione.
pub fn cartella_stagione(nome_cartella: &str) -> bool {
    CARTELLA_STAGIONE.as_ref().is_some_and(|r| r.is_match(nome_cartella))
}

fn togli_ai_lati<'a>(s: &'a str, quali: &str) -> &'a str {
    s.trim_matches(|c| quali.contains(c))
}

fn sostituisci(r: &LazyLock<Option<Regex>>, s: &str, con: &str) -> String {
    match r.as_ref() {
        Some(r) => r.replace_all(s, con).into_owned(),
        None => s.to_string(),
    }
}

/// Film o serie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tipo {
    Film,
    Serie,
}

impl Tipo {
    pub fn nome(self) -> &'static str {
        match self {
            Tipo::Film => "film",
            Tipo::Serie => "serie",
        }
    }
}

/// Quello che si capisce di un video dal nome (e dal .nfo accanto).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub file: PathBuf,
    pub tipo: Tipo,
    pub titolo: String,
    pub anno: String,
    pub stagione: u32,
    pub episodio: u32,
    pub episodio2: u32,
    pub titolo_episodio: String,
}

impl Info {
    fn film(file: &Path, titolo: String, anno: &str) -> Info {
        Info {
            file: file.to_path_buf(),
            tipo: Tipo::Film,
            titolo,
            anno: anno.to_string(),
            stagione: 0,
            episodio: 0,
            episodio2: 0,
            titolo_episodio: String::new(),
        }
    }
}

pub fn pulisci_titolo(s: &str) -> String {
    let mut s = sostituisci(&PARENTESI, s, " ");
    s = sostituisci(&PUNTI, &s, " ");
    if let Some(m) = RUMORE.as_ref().and_then(|r| r.find(&s))
        && !s[..m.start()].trim().is_empty()
    {
        s.truncate(m.start());
    }
    togli_ai_lati(&sostituisci(&SPAZI, &s, " "), " -([").to_string()
}

/// Nome di file/cartella valido anche per titoli presi da internet: niente separatori, niente
/// «..», niente nomi riservati.
pub fn nome_sicuro(s: &str) -> String {
    let s = s.replace(':', " -").replace(['/', '\\'], "-");
    let s: String = s.chars().filter(|&c| !carattere_vietato(c)).collect();
    let s = sostituisci(&SPAZI, &s, " ");
    let s: String = togli_ai_lati(&s, " .").chars().take(150).collect();
    let s = togli_ai_lati(&s, " .").to_string();
    if s.is_empty() {
        return t("Senza titolo");
    }
    // «CON.txt» è riservato quanto «CON»: il «_» va dopo la prima parte, non in fondo
    let prima = s.split('.').next().unwrap_or("");
    if NOMI_RISERVATI.contains(&prima.to_uppercase().as_str()) { format!("{prima}_{}", &s[prima.len()..]) } else { s }
}

fn numero(s: Option<regex::Match<'_>>) -> u32 {
    s.and_then(|m| m.as_str().parse().ok()).unwrap_or(0)
}

/// Titolo, anno, stagione ed episodio dal nome del file.
pub fn analizza(file: &Path) -> Info {
    let nome_file = radice(file);
    let cerca = nome_file.replace('_', " "); // stessa lunghezza: le posizioni valgono anche per `nome_file`
    if let Some(c) = EPISODIO.as_ref().and_then(|r| r.captures(&cerca))
        && let Some(tutto) = c.get(0)
    {
        let (st, ep) = if c.get(1).is_some() {
            (numero(c.get(1)), numero(c.get(2)))
        } else {
            (numero(c.get(4)), numero(c.get(5)))
        };
        let mut titolo = pulisci_titolo(&nome_file[..tutto.start()]);
        if titolo.is_empty() {
            // «S01E02.mkv»: il nome della serie è nella cartella
            let mut su = file.parent().unwrap_or(Path::new(""));
            if cartella_stagione(&nome(su)) {
                su = su.parent().unwrap_or(Path::new(""));
            }
            titolo = pulisci_titolo(&nome(su));
        }
        let mut anno = String::new();
        if let Some(a) = ANNO_IN_CODA.as_ref().and_then(|r| r.captures(&titolo))
            && let (Some(intero), Some(numero_anno)) = (a.get(0), a.get(1))
        {
            anno = numero_anno.as_str().to_string();
            titolo = togli_ai_lati(&titolo[..intero.start()], " -(").to_string();
        }
        let coda = togli_ai_lati(&nome_file[tutto.end()..], " ._-");
        let titolo_episodio =
            if RUMORE_INIZIO.as_ref().is_some_and(|r| r.is_match(coda)) { String::new() } else { pulisci_titolo(coda) };
        return Info {
            file: file.to_path_buf(),
            tipo: Tipo::Serie,
            titolo,
            anno,
            stagione: st,
            episodio: ep,
            episodio2: numero(c.get(3)),
            titolo_episodio,
        };
    }
    // film: l'anno è l'ultimo numero plausibile che non sia l'inizio del titolo («1917 (2019)»)
    let anni: Vec<regex::Match<'_>> = CIFRE
        .as_ref()
        .map(|r| {
            r.find_iter(&nome_file)
                .filter(|m| {
                    let s = m.as_str();
                    m.start() > 0 && s.chars().count() == 4 && (s.starts_with("19") || s.starts_with("20"))
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(a) = anni.last() {
        return Info::film(file, pulisci_titolo(&nome_file[..a.start()]), a.as_str());
    }
    Info::film(file, pulisci_titolo(&nome_file), "")
}

/// title/year/showtitle da un .nfo già presente (nostro o di un altro gestore).
fn leggi_nfo(f: &Path) -> HashMap<&'static str, String> {
    let out = HashMap::new();
    let Ok(m) = fs::metadata(f) else { return out };
    if m.len() > 1_000_000 {
        return out;
    }
    if crate::nuvola::da_saltare(f) {
        return out; // solo cloud: leggerlo lo scarica
    }
    let Ok(byte) = fs::read(f) else { return out };
    let testo = String::from_utf8_lossy(byte.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&byte)).into_owned();
    if testo.contains("<!DOCTYPE") || testo.contains("<!ENTITY") {
        return out;
    }
    leggi_campi_xml(testo.trim()).unwrap_or_default()
}

/// Il testo dei figli diretti title/year/showtitle della radice (il primo di ciascuno); None se
/// l'XML è rovinato.
fn leggi_campi_xml(testo: &str) -> Option<HashMap<&'static str, String>> {
    const CHIAVI: [&str; 3] = ["title", "year", "showtitle"];
    let albero = crate::documenti::xml::Albero::nuovo(testo).ok()?;
    let radice_xml = albero.elementi.first()?;
    let mut out: HashMap<&'static str, String> = HashMap::new();
    for &i in &radice_xml.figli {
        let Some(e) = albero.elementi.get(i) else { continue };
        if let Some(k) = CHIAVI.iter().copied().find(|k| e.ns.is_none() && e.qname == *k) {
            out.entry(k).or_insert_with(|| e.testo_diretto.trim().to_string());
        }
    }
    Some(out)
}

/// Come `analizza`, ma i titoli scritti nel .nfo accanto al video vincono sul nome.
pub fn info_con_nfo(file: &Path) -> Info {
    let mut i = analizza(file);
    let n = leggi_nfo(&crate::base::con_suffisso(&i.file, ".nfo"));
    let campo = |k: &str| n.get(k).filter(|v| !v.is_empty()).cloned();
    match i.tipo {
        Tipo::Film => {
            if let Some(titolo) = campo("title") {
                i.titolo = titolo;
                i.anno = campo("year").unwrap_or(i.anno);
            }
        }
        Tipo::Serie => {
            i.titolo_episodio = campo("title").unwrap_or(i.titolo_episodio);
            i.titolo = campo("showtitle").unwrap_or(i.titolo);
        }
    }
    i
}

fn video_dentro(p: &Path) -> bool {
    VIDEO.contains(&suffisso(p).to_lowercase().as_str())
}

/// I video della cartella (senza «sample» e «trailer» e senza file nascosti), in ordine.
pub fn video(cartella: &Path, sottocartelle: bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = tutti(cartella, sottocartelle, None)
        .filter(|p| {
            video_dentro(p)
                && p.is_file()
                && !nome(p).starts_with('.')
                && !SCARTI.as_ref().is_some_and(|r| r.is_match(&radice(p).replace(['.', '-'], " ")))
        })
        .collect();
    ordina_percorsi(&mut v);
    v
}

/// File che seguono il video (sottotitoli, nfo, immagini): (file, parte dopo il nome).
pub fn accompagnatori(v: &Path) -> Vec<(PathBuf, String)> {
    let base = radice(v).to_lowercase();
    let lung = radice(v).chars().count();
    let su = v.parent().unwrap_or(Path::new("."));
    let vicini: Vec<PathBuf> =
        fs::read_dir(su).map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for f in &vicini {
        let n = nome(f).to_lowercase();
        if f == v || !f.is_file() || video_dentro(f) || !n.starts_with(&base) {
            continue;
        }
        let resto: String = nome(f).chars().skip(lung).collect();
        if resto.starts_with('.') || resto.starts_with('-') {
            // «Film.cd2.srt» appartiene a Film.cd2.mkv, non a Film.mkv
            let di_un_altro = vicini.iter().any(|o| {
                o != v
                    && video_dentro(o)
                    && radice(o).chars().count() > base.chars().count()
                    && n.starts_with(&radice(o).to_lowercase())
            });
            if !di_un_altro {
                out.push((f.clone(), resto));
            }
        }
    }
    out.sort_by(|a, b| confronta_percorsi(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
    out
}

// --- riordino --------------------------------------------------------------------------------

/// Uno spostamento del piano: il video, dove va, gli accompagnatori; `nota` = perché non si fa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spostamento {
    pub da: PathBuf,
    pub a: PathBuf,
    /// «film», «serie», o il tipo di raccolta («musica», «libri»...)
    pub tipo: String,
    pub extra: Vec<(PathBuf, PathBuf)>,
    pub nota: String,
}

/// Dove va il video nella struttura dei gestori di raccolte; None senza titolo.
pub fn destinazione_di(i: &Info, radice_libreria: &Path) -> Option<PathBuf> {
    let est = suffisso(&i.file).to_lowercase();
    if i.titolo.is_empty() {
        return None;
    }
    let titolo = nome_sicuro(&i.titolo);
    let anno_valido = !i.anno.is_empty() && i.anno.chars().all(|c| c.is_numeric());
    let con_anno = if anno_valido { format!("{titolo} ({})", i.anno) } else { titolo.clone() };
    if i.tipo == Tipo::Film {
        return Some(radice_libreria.join(&con_anno).join(format!("{con_anno}{est}")));
    }
    let mut sigla = format!("S{:02}E{:02}", i.stagione, i.episodio);
    if i.episodio2 != 0 {
        sigla.push_str(&format!("-E{:02}", i.episodio2));
    }
    let mut nome_ep = format!("{titolo} - {sigla}");
    if !i.titolo_episodio.is_empty() {
        nome_ep.push_str(" - ");
        nome_ep.push_str(&nome_sicuro(&i.titolo_episodio));
    }
    Some(radice_libreria.join(&con_anno).join(format!("Season {:02}", i.stagione)).join(format!("{nome_ep}{est}")))
}

fn chiave(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Il piano del riordino (solo quello che cambia).
pub fn piano_riordino(
    sorgente: &Path,
    destinazione: Option<&Path>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Vec<Spostamento> {
    let d = destinazione.unwrap_or(sorgente);
    let lista = video(sorgente, true);
    let mut piano = Vec::new();
    let mut presi: HashSet<String> = HashSet::new();
    for (n, v) in lista.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let i = info_con_nfo(v);
        let a = destinazione_di(&i, d);
        if let Some(f) = avanzamento {
            f(n + 1, lista.len());
        }
        let Some(a) = a else {
            piano.push(Spostamento {
                da: v.clone(),
                a: v.clone(),
                tipo: i.tipo.nome().to_string(),
                extra: Vec::new(),
                nota: t("titolo non riconosciuto"),
            });
            continue;
        };
        let radice_a = radice(&a);
        let extra: Vec<(PathBuf, PathBuf)> = accompagnatori(v)
            .into_iter()
            .map(|(f, resto)| (f, a.with_file_name(format!("{radice_a}{resto}"))))
            .collect();
        let mut mosse = vec![(v.clone(), a.clone())];
        mosse.extend(extra.iter().cloned());
        if mosse.iter().all(|(x, y)| x == y) {
            continue; // già a posto
        }
        let mut nota = String::new();
        for (x, y) in &mosse {
            let k = chiave(y);
            if presi.contains(&k) || (y.exists() && chiave(x) != k) {
                nota = t("destinazione già occupata");
            }
            presi.insert(k);
        }
        piano.push(Spostamento { da: v.clone(), a, tipo: i.tipo.nome().to_string(), extra, nota });
    }
    piano
}

/// Tutto o niente, con registro. Ritorna i file spostati (video + accompagnatori).
pub fn esegui_riordino(piano: &[Spostamento], ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<usize> {
    let mosse: Vec<(PathBuf, PathBuf)> = piano
        .iter()
        .filter(|s| s.nota.is_empty())
        .flat_map(|s| std::iter::once((s.da.clone(), s.a.clone())).chain(s.extra.iter().cloned()))
        .filter(|(x, y)| x != y)
        .collect();
    if mosse.is_empty() {
        return Ok(0);
    }
    if mosse.iter().any(|(da, a)| !sicuro::stesso_disco(da, a)) {
        return Err(Errore::valore(t("La destinazione deve stare sullo stesso disco dei file.")));
    }
    let fatte = sicuro::sposta_a_due_fasi(&mosse, ferma, avanzamento)?;
    sicuro::scrivi_registro("film_serie", &fatte, &tf("{0} file di film e serie riordinati", &[&fatte.len()]))
        // i file sono gia' spostati: dirlo
        .map_err(|e| Errore::valore(tf("spostati, ma registro non scritto (annullamento non disponibile): {0}", &[&e])))?;
    Ok(fatte.len())
}

// --- controllo libreria ----------------------------------------------------------------------

pub fn ha_locandina(v: &Path, quanti_video: usize) -> bool {
    let mut nomi = vec![format!("{}-poster", radice(v))];
    if quanti_video == 1 {
        nomi.extend(["poster", "folder", "cover"].map(String::from));
    }
    let su = v.parent().unwrap_or(Path::new("."));
    nomi.iter().any(|n| IMMAGINI.iter().any(|e| su.join(format!("{n}{e}")).exists()))
}

/// [(cosa, problema)]: nfo, locandina, sottotitoli mancanti, episodi saltati, doppioni.
pub fn controllo(cartella: &Path, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Vec<(String, String)> {
    let lista = video(cartella, true);
    let mut per_cartella: HashMap<PathBuf, usize> = HashMap::new();
    for v in &lista {
        *per_cartella.entry(v.parent().map(Path::to_path_buf).unwrap_or_default()).or_default() += 1;
    }
    let mut out = Vec::new();
    // doppioni in ordine di prima apparizione, come i dict di Python
    let mut uguali: Vec<(String, Vec<PathBuf>)> = Vec::new();
    let mut indice: HashMap<String, usize> = HashMap::new();
    let mut episodi: HashMap<(String, u32), HashSet<u32>> = HashMap::new();
    let mut aggiungi = |k: String, v: &Path| match indice.get(&k) {
        Some(&i) => uguali[i].1.push(v.to_path_buf()),
        None => {
            indice.insert(k.clone(), uguali.len());
            uguali.push((k, vec![v.to_path_buf()]));
        }
    };
    for (n, v) in lista.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let i = info_con_nfo(v);
        let mut manca: Vec<String> = Vec::new();
        if !crate::base::con_suffisso(v, ".nfo").exists() {
            manca.push("nfo".into());
        }
        // per gli episodi la locandina sta nella cartella della serie, non accanto al video
        let quanti = per_cartella.get(v.parent().unwrap_or(Path::new(""))).copied().unwrap_or(0);
        if i.tipo == Tipo::Film && !ha_locandina(v, quanti) {
            manca.push("locandina".into());
        }
        if !accompagnatori(v).iter().any(|(f, _)| SOTTOTITOLI.contains(&suffisso(f).to_lowercase().as_str())) {
            manca.push(t("sottotitoli esterni"));
        }
        if !manca.is_empty() {
            out.push((v.display().to_string(), format!("manca: {}", manca.join(", "))));
        }
        let titolo = i.titolo.to_lowercase();
        if i.tipo == Tipo::Film {
            if !titolo.is_empty() {
                aggiungi(format!("f\u{0}{titolo}\u{0}{}", i.anno), v);
            }
        } else {
            for e in i.episodio..=i.episodio.max(i.episodio2) {
                if !titolo.is_empty() {
                    aggiungi(format!("s\u{0}{titolo}\u{0}{}\u{0}{e}", i.stagione), v);
                }
                episodi.entry((i.titolo.clone(), i.stagione)).or_default().insert(e);
            }
        }
        if let Some(f) = avanzamento {
            f(n + 1, lista.len());
        }
    }
    let mut serie: Vec<_> = episodi.into_iter().collect();
    serie.sort_by(|a, b| a.0.cmp(&b.0));
    for ((titolo, stagione), eps) in serie {
        let massimo = eps.iter().copied().max().unwrap_or(0);
        let salti: Vec<String> = (1..=massimo).filter(|e| !eps.contains(e)).map(|e| e.to_string()).collect();
        if !salti.is_empty() && stagione != 0 {
            out.push((
                format!("{titolo}, stagione {stagione}"),
                format!("{}{}", t("episodi mancanti: "), salti.join(", ")),
            ));
        }
    }
    for (_, files) in uguali {
        if files.len() > 1 {
            let elenco: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
            out.push((elenco.join(" | "), t("stesso film o episodio due volte")));
        }
    }
    out
}

/// CSV con le celle che sembrano formule rese innocue. Ritorna il file scritto.
pub fn esporta_csv<R: AsRef<str>>(righe: &[Vec<R>], intestazione: &[&str], destinazione: &Path) -> Esito<PathBuf> {
    crate::esporta::scrivi_csv(destinazione, intestazione, righe.iter().map(|r| r.iter().map(AsRef::as_ref)))?;
    Ok(destinazione.to_path_buf())
}
