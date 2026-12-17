// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Browser: i profili installati e quanto pesano le loro parti, la pulizia della sola cache, i
//! segnalibri esportati in HTML e l'elenco delle estensioni.
//!
//! Regole strette, perche' un cookie rubato vale come una password:
//! - dei profili si guardano solo nomi, percorsi e dimensioni (`symlink_metadata`): cookie,
//!   password, cronologia, sessioni e Local Storage non si aprono mai, si pesano e basta;
//! - i soli file letti sono `Local State` e `profiles.ini` (per il nome visibile del profilo),
//!   `Bookmarks` (i segnalibri, solo quando li si esporta), i `manifest.json`, i `messages.json`
//!   delle loro lingue e `extensions.json` (nome e versione delle estensioni); per la copia
//!   cifrata anche `Preferences`, e di questo solo le chiavi della lista bianca di [`copia`].
//!   Di `Preferences` e `prefs.js` per il resto si guarda solo se ci sono (il segno di un
//!   profilo), senza aprirli;
//! - la pulizia toglie solo i file dentro le cartelle di cache di una lista bianca, controllando
//!   che stiano davvero dentro il profilo e senza mai seguire collegamenti. Non passano dal
//!   Cestino (come i temporanei): la cache si rifa' da sola e il Cestino si riempirebbe di giga.
//!   Su Linux e Mac un file aperto non impedisce di toglierlo: i profili di un browser aperto si
//!   saltano del tutto.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ambiente::{self, variabile_piena};
use crate::base::{Avanzamento, Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro::{collegamento, nome_libero};
use crate::spazio::disco::{dentro_sistema, intoccabile};

pub mod copia;
pub use copia::{apri_copia, apri_copia_con, copia_cifrata, copia_cifrata_con};

#[cfg(test)]
mod prove;

/// Le cartelle di cache dei browser come Chrome, dentro ogni profilo. Lista bianca: solo queste.
/// `Service Worker/CacheStorage` no: e' la Cache API dei siti, cioe' i dati offline delle app web.
pub const CACHE_CHROMIUM: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "Service Worker/ScriptCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GrShaderCache",
    "ShaderCache",
];

/// Le cartelle di cache di Firefox, dentro il profilo e nella sua cartella delle cache.
pub const CACHE_FIREFOX: &[&str] = &["cache2", "startupCache"];

// le parti che si pesano soltanto (mai aperte)
const COOKIE_CHROMIUM: &[&str] = &[
    "Cookies",
    "Cookies-journal",
    "Network/Cookies",
    "Network/Cookies-journal",
    "Sessions",
    "Session Storage",
    "Current Session",
    "Current Tabs",
    "Last Session",
    "Last Tabs",
];
const CRONOLOGIA_CHROMIUM: &[&str] =
    &["History", "History-journal", "Visited Links", "Top Sites", "Top Sites-journal", "Shortcuts", "Shortcuts-journal"];
const ESTENSIONI_CHROMIUM: &[&str] = &["Extensions"];
const SEGNALIBRI_CHROMIUM: &[&str] = &["Bookmarks", "Bookmarks.bak"];
const COOKIE_FIREFOX: &[&str] =
    &["cookies.sqlite", "cookies.sqlite-wal", "cookies.sqlite-shm", "sessionstore.jsonlz4", "sessionstore-backups"];
// places.sqlite tiene insieme cronologia e segnalibri: si conta con la cronologia
const CRONOLOGIA_FIREFOX: &[&str] = &["places.sqlite", "places.sqlite-wal", "favicons.sqlite", "favicons.sqlite-wal"];
const ESTENSIONI_FIREFOX: &[&str] = &["extensions", "extensions.json"];
const SEGNALIBRI_FIREFOX: &[&str] = &["bookmarkbackups"];

/// Oltre questa misura un file da leggere (nome del profilo, segnalibri, manifest) non e' quello
/// che dice di essere: si lascia stare.
const TETTO_LETTURA: u64 = 32 * 1024 * 1024;

/// Oltre questa profondita' i pesi e la pulizia non scendono: una cache vera non ci arriva mai,
/// e una pila senza fondo farebbe cadere il programma.
const PROFONDITA_MASSIMA: usize = 64;

/// I segnalibri si leggono fino a questo livello di cartelle; quelli piu' in fondo si contano e
/// si dicono, non si salvano. Sotto i circa 60 livelli che il lettore JSON regge (128 livelli di
/// JSON, due per cartella), cosi' il conto arriva davvero.
pub const LIVELLI_SEGNALIBRI: usize = 32;

/// Per riconoscere dal contenuto un profilo dentro una cartella da copiare (backup, sincronizza)
/// si scende al massimo di tanti livelli e si guardano al massimo tante cartelle, le piu' in alto
/// per prime: un profilo piu' in fondo di cosi' lo trova solo l'elenco dei posti noti.
const LIVELLI_CERCA_PROFILI: usize = 8;
const CARTELLE_CERCA_PROFILI: usize = 5000;

/// Dove sta un browser: la cartella dei profili (`dati`) e, se a parte, quella della loro cache.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Radice {
    /// il nome a video: «Chrome», «Firefox (snap)»
    pub browser: String,
    /// il tipo: chrome, edge, brave, opera, opera_gx, vivaldi, chromium, firefox (processi,
    /// programma da lanciare, pagina delle impostazioni)
    pub tipo: String,
    /// unica fra le radici: entra nell'id dei profili («firefox-snap»)
    pub chiave: String,
    pub dati: PathBuf,
    /// la cartella delle cache a parte (Linux, Mac; Firefox e Opera anche su Windows)
    pub cache: Option<PathBuf>,
    /// `dati` e' gia' il profilo (Opera)
    pub singolo: bool,
    /// installato con flatpak: l'id dell'app per lanciarlo
    pub flatpak: Option<String>,
}

impl Radice {
    pub fn firefox(&self) -> bool {
        self.tipo == "firefox"
    }
}

/// Un profilo di un browser e quanto pesano le sue parti (byte).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Profilo {
    /// «chiave/cartella»: si usa per sceglierlo (anche dalla riga di comando)
    pub id: String,
    pub browser: String,
    pub tipo: String,
    /// il nome che gli ha dato l'utente, o quello della cartella
    pub nome: String,
    pub percorso: PathBuf,
    /// la sua cartella nelle cache a parte, se c'e'
    pub percorso_cache: Option<PathBuf>,
    pub cache: u64,
    pub file_cache: usize,
    pub cookie: u64,
    pub cronologia: u64,
    pub estensioni: u64,
    pub segnalibri: u64,
    pub in_esecuzione: bool,
}

impl Profilo {
    pub fn firefox(&self) -> bool {
        self.tipo == "firefox"
    }

    /// La cartella del profilo dentro la sua radice (`Default`, `Profiles/abc.default`): vuota
    /// per i browser col profilo unico.
    fn cartella(&self) -> &str {
        self.id.split_once('/').map_or("", |(_, c)| c)
    }
}

// --- dove stanno i browser ---------------------------------------------------------------------

fn radice(browser: &str, tipo: &str, chiave: &str, dati: PathBuf, cache: Option<PathBuf>) -> Radice {
    Radice { browser: browser.into(), tipo: tipo.into(), chiave: chiave.into(), dati, cache, ..Radice::default() }
}

/// Tutti i posti dove un browser puo' tenere i profili su questo sistema (anche quelli che non ci
/// sono). Nei collaudi quelli finti di `browser.radici`.
fn tutte_le_radici() -> Vec<Radice> {
    if let Some(finte) = crate::innesto!("browser.radici", Vec<Radice>) {
        return finte;
    }
    let casa = ambiente::casa();
    let mut v = Vec::new();
    if ambiente::windows() {
        let locale = variabile_piena("LOCALAPPDATA").map_or_else(|| casa.join("AppData/Local"), PathBuf::from);
        let roaming = variabile_piena("APPDATA").map_or_else(|| casa.join("AppData/Roaming"), PathBuf::from);
        for (b, tipo, c) in [
            ("Chrome", "chrome", "Google/Chrome/User Data"),
            ("Edge", "edge", "Microsoft/Edge/User Data"),
            ("Brave", "brave", "BraveSoftware/Brave-Browser/User Data"),
            ("Vivaldi", "vivaldi", "Vivaldi/User Data"),
            ("Chromium", "chromium", "Chromium/User Data"),
        ] {
            v.push(radice(b, tipo, tipo, locale.join(c), None));
        }
        for (b, tipo, c) in [("Opera", "opera", "Opera Software/Opera Stable"), ("Opera GX", "opera_gx", "Opera Software/Opera GX Stable")] {
            v.push(Radice { singolo: true, ..radice(b, tipo, tipo, roaming.join(c), Some(locale.join(c))) });
        }
        v.push(radice("Firefox", "firefox", "firefox", roaming.join("Mozilla/Firefox"), Some(locale.join("Mozilla/Firefox"))));
    } else if ambiente::mac() {
        let sup = casa.join("Library/Application Support");
        let cache = casa.join("Library/Caches");
        for (b, tipo, c) in [
            ("Chrome", "chrome", "Google/Chrome"),
            ("Edge", "edge", "Microsoft Edge"),
            ("Brave", "brave", "BraveSoftware/Brave-Browser"),
            ("Vivaldi", "vivaldi", "Vivaldi"),
            ("Chromium", "chromium", "Chromium"),
        ] {
            v.push(radice(b, tipo, tipo, sup.join(c), Some(cache.join(c))));
        }
        for (b, tipo, c) in [("Opera", "opera", "com.operasoftware.Opera"), ("Opera GX", "opera_gx", "com.operasoftware.OperaGX")] {
            v.push(Radice { singolo: true, ..radice(b, tipo, tipo, sup.join(c), Some(cache.join(c))) });
        }
        v.push(radice("Firefox", "firefox", "firefox", sup.join("Firefox"), Some(cache.join("Firefox"))));
    } else {
        let config = variabile_piena("XDG_CONFIG_HOME").map_or_else(|| casa.join(".config"), PathBuf::from);
        let cache = variabile_piena("XDG_CACHE_HOME").map_or_else(|| casa.join(".cache"), PathBuf::from);
        let app = casa.join(".var/app");
        for (b, tipo, c, flatpak) in [
            ("Chrome", "chrome", "google-chrome", "com.google.Chrome"),
            ("Edge", "edge", "microsoft-edge", "com.microsoft.Edge"),
            ("Brave", "brave", "BraveSoftware/Brave-Browser", "com.brave.Browser"),
            ("Vivaldi", "vivaldi", "vivaldi", "com.vivaldi.Vivaldi"),
            ("Chromium", "chromium", "chromium", "org.chromium.Chromium"),
        ] {
            v.push(radice(b, tipo, tipo, config.join(c), Some(cache.join(c))));
            let f = app.join(flatpak);
            v.push(Radice {
                flatpak: Some(flatpak.into()),
                ..radice(&format!("{b} (flatpak)"), tipo, &format!("{tipo}-flatpak"), f.join("config").join(c), Some(f.join("cache").join(c)))
            });
        }
        let snap = casa.join("snap/chromium/common");
        v.push(radice("Chromium (snap)", "chromium", "chromium-snap", snap.join("chromium"), Some(snap.join(".cache/chromium"))));
        v.push(Radice { singolo: true, ..radice("Opera", "opera", "opera", config.join("opera"), Some(cache.join("opera"))) });
        v.push(radice("Firefox", "firefox", "firefox", casa.join(".mozilla/firefox"), Some(cache.join("mozilla/firefox"))));
        let snap = casa.join("snap/firefox/common");
        v.push(radice("Firefox (snap)", "firefox", "firefox-snap", snap.join(".mozilla/firefox"), Some(snap.join(".cache/mozilla/firefox"))));
        let f = app.join("org.mozilla.firefox");
        v.push(Radice {
            flatpak: Some("org.mozilla.firefox".into()),
            ..radice("Firefox (flatpak)", "firefox", "firefox-flatpak", f.join(".mozilla/firefox"), Some(f.join("cache/mozilla/firefox")))
        });
    }
    v
}

/// Le radici che ci sono davvero: cartelle vere, non collegamenti.
pub fn radici() -> Vec<Radice> {
    tutte_le_radici().into_iter().filter(|r| cartella_vera(&r.dati)).collect()
}

/// Una cartella vera (non un collegamento, non un file).
fn cartella_vera(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

fn file_vero(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

/// Legge un file piccolo (mai un collegamento, mai oltre `tetto` byte).
fn leggi_piccolo(p: &Path, tetto: u64) -> Option<Vec<u8>> {
    let m = fs::symlink_metadata(p).ok()?;
    if !m.is_file() || m.len() > tetto {
        return None;
    }
    let mut dati = Vec::new();
    fs::File::open(p).ok()?.take(tetto).read_to_end(&mut dati).ok()?;
    Some(dati)
}

fn leggi_json(p: &Path, tetto: u64) -> Option<Value> {
    let dati = leggi_piccolo(p, tetto)?;
    // alcuni file di Windows cominciano col BOM
    let dati = dati.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&dati);
    serde_json::from_slice(dati).ok()
}

/// Un testo scritto da altri (nome del profilo, di un'estensione, di un segnalibro): niente
/// caratteri di controllo ne' di direzione del testo, e non troppo lungo.
fn pulito(s: &str, massimo: usize) -> String {
    s.chars().filter(carattere_buono).take(massimo).collect::<String>().trim().to_string()
}

fn carattere_buono(c: &char) -> bool {
    !c.is_control() && !matches!(*c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Un nome di cartella che puo' entrare nell'id di un profilo: senza caratteri di controllo ne'
/// di direzione del testo (un id si scrive a video e si ribatte sulla riga di comando).
fn nome_buono(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| carattere_buono(&c))
}

/// Una cartella relativa che resta dentro la radice (niente `..`, niente percorsi assoluti).
fn relativa_buona(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// I nomi dati dall'utente ai profili dei browser come Chrome (`Local State`): solo quelli.
fn nomi_chromium(dati: &Path) -> Vec<(String, String)> {
    let Some(v) = leggi_json(&dati.join("Local State"), TETTO_LETTURA) else { return Vec::new() };
    let Some(info) = v.pointer("/profile/info_cache").and_then(Value::as_object) else { return Vec::new() };
    info.iter().filter_map(|(k, x)| Some((k.clone(), pulito(x.get("name")?.as_str()?, 100)))).collect()
}

/// `profiles.ini` di Firefox: (nome, cartella, relativa) per ogni profilo.
fn profili_ini(dati: &Path) -> Vec<(String, String, bool)> {
    let Some(testo) = leggi_piccolo(&dati.join("profiles.ini"), 1024 * 1024) else { return Vec::new() };
    let testo = String::from_utf8_lossy(&testo);
    let mut v = Vec::new();
    let mut attuale: Option<(String, String, bool)> = None;
    let mut chiudi = |a: &mut Option<(String, String, bool)>| {
        if let Some(p) = a.take().filter(|p| !p.1.is_empty()) {
            v.push(p);
        }
    };
    for riga in testo.lines().map(str::trim) {
        if riga.starts_with('[') {
            chiudi(&mut attuale);
            let sezione = riga.trim_matches(['[', ']']).to_lowercase();
            if sezione.starts_with("profile") {
                attuale = Some((String::new(), String::new(), true));
            }
        } else if let (Some(a), Some((k, valore))) = (attuale.as_mut(), riga.split_once('=')) {
            match k.trim() {
                "Name" => a.0 = pulito(valore, 100),
                "Path" => a.1 = valore.trim().to_string(),
                "IsRelative" => a.2 = valore.trim() != "0",
                _ => {}
            }
        }
    }
    chiudi(&mut attuale);
    v
}

/// I profili (senza pesi) di una radice.
fn profili_di(r: &Radice) -> Vec<Profilo> {
    let base = |rel: &str, nome: String, percorso: PathBuf, cache: Option<PathBuf>| Profilo {
        id: if rel.is_empty() { r.chiave.clone() } else { format!("{}/{rel}", r.chiave) },
        browser: r.browser.clone(),
        tipo: r.tipo.clone(),
        nome,
        percorso,
        percorso_cache: cache.filter(|c| cartella_vera(c)),
        ..Profilo::default()
    };
    let mut v = Vec::new();
    if r.singolo {
        v.push(base("", pulito(&crate::base::nome(&r.dati), 100), r.dati.clone(), r.cache.clone()));
    } else if r.firefox() {
        let mut visti = HashSet::new();
        for (nome, cartella, relativa) in profili_ini(&r.dati) {
            let rel = cartella.replace('\\', "/");
            let (percorso, cache, rel) = if relativa {
                if !relativa_buona(&rel) {
                    continue;
                }
                (r.dati.join(&rel), r.cache.as_ref().map(|c| c.join(&rel)), rel)
            } else {
                let p = PathBuf::from(&cartella);
                // un percorso assoluto scritto in profiles.ini vale solo se e' davvero un profilo
                if !p.is_absolute() || !file_vero(&p.join("prefs.js")) {
                    continue;
                }
                let n = crate::base::nome(&p);
                (p, None, n)
            };
            if !nome_buono(&rel) || !cartella_vera(&percorso) || !visti.insert(rel.clone()) {
                continue;
            }
            let nome = if nome.is_empty() { pulito(&crate::base::nome(&percorso), 100) } else { nome };
            v.push(base(&rel, nome, percorso, cache));
        }
        if v.is_empty() {
            // senza profiles.ini: le cartelle con dentro prefs.js
            for sotto in ["", "Profiles"] {
                for p in cartelle_ordinate(&r.dati.join(sotto)) {
                    let n = crate::base::nome(&p);
                    if !nome_buono(&n) || !file_vero(&p.join("prefs.js")) {
                        continue;
                    }
                    let rel = if sotto.is_empty() { n.clone() } else { format!("{sotto}/{n}") };
                    let cache = r.cache.as_ref().map(|c| c.join(&rel));
                    v.push(base(&rel, n, p, cache));
                }
            }
        }
    } else {
        let nomi = nomi_chromium(&r.dati);
        for p in cartelle_ordinate(&r.dati) {
            let n = crate::base::nome(&p);
            if !nome_buono(&n) || matches!(n.as_str(), "System Profile" | "Guest Profile") || !file_vero(&p.join("Preferences")) {
                continue;
            }
            let nome = nomi.iter().find(|(k, x)| *k == n && !x.is_empty()).map_or_else(|| n.clone(), |(_, x)| x.clone());
            let cache = r.cache.as_ref().map(|c| c.join(&n));
            v.push(base(&n, nome, p, cache));
        }
    }
    v
}

/// Le sottocartelle vere (non collegamenti), in ordine di nome.
fn cartelle_ordinate(c: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(c).into_iter().flatten().flatten().map(|x| x.path()).filter(|p| cartella_vera(p)).collect();
    v.sort();
    v
}

/// Tutti i profili, senza pesi.
fn profili_grezzi() -> Vec<(Radice, Profilo)> {
    radici().into_iter().flat_map(|r| profili_di(&r).into_iter().map(move |p| (r.clone(), p))).collect()
}

// --- pesi --------------------------------------------------------------------------------------

/// Quanto pesa un file o una cartella (collegamenti esclusi, mai seguiti): (byte, file).
/// Le cartelle oltre [`PROFONDITA_MASSIMA`] livelli non si guardano.
fn peso(p: &Path, ferma: &Ferma) -> (u64, usize) {
    peso_giu(p, ferma, 0)
}

fn peso_giu(p: &Path, ferma: &Ferma, livello: usize) -> (u64, usize) {
    let Ok(m) = fs::symlink_metadata(p) else { return (0, 0) };
    if m.file_type().is_symlink() {
        return (0, 0);
    }
    if m.is_file() {
        return (m.len(), 1);
    }
    let (mut byte, mut file) = (0u64, 0usize);
    if m.is_dir() && livello < PROFONDITA_MASSIMA {
        for v in fs::read_dir(p).into_iter().flatten().flatten() {
            if ferma.richiesto() {
                break;
            }
            let (b, f) = peso_giu(&v.path(), ferma, livello + 1);
            byte = byte.saturating_add(b);
            file += f;
        }
    }
    (byte, file)
}

fn peso_di(base: &Path, nomi: &[&str], ferma: &Ferma) -> u64 {
    nomi.iter().map(|n| peso(&base.join(n), ferma).0).fold(0, u64::saturating_add)
}

/// Le cartelle di cache di un profilo che si possono pulire. Ognuna e' un nome della lista bianca, e' una cartella vera, nessun pezzo del percorso fra la
/// base e lei e' un collegamento, e il percorso reale sta dentro quello reale della base.
pub fn cartelle_cache(p: &Profilo) -> Vec<PathBuf> {
    let nomi = if p.firefox() { CACHE_FIREFOX } else { CACHE_CHROMIUM };
    let mut v: Vec<PathBuf> = Vec::new();
    for base in std::iter::once(&p.percorso).chain(p.percorso_cache.as_ref()) {
        if !cartella_vera(base) {
            continue;
        }
        let Ok(reale) = fs::canonicalize(base) else { continue };
        for n in nomi {
            let c = base.join(n);
            if cache_buona(base, &reale, &c) && !v.contains(&c) {
                v.push(c);
            }
        }
    }
    v
}

fn cache_buona(base: &Path, base_reale: &Path, c: &Path) -> bool {
    if !cartella_vera(c) || intoccabile(c) || dentro_sistema(c) {
        return false;
    }
    // nessun pezzo intermedio («Service Worker») e' un collegamento
    let mut su = c.parent();
    while let Some(x) = su {
        if x == base {
            break;
        }
        if collegamento(x) {
            return false;
        }
        su = x.parent();
    }
    fs::canonicalize(c).is_ok_and(|r| r.starts_with(base_reale) && r != base_reale)
}

/// Qualcuno sta usando questi browser? I processi: (nome minuscolo, percorso minuscolo).
fn processi() -> Vec<(String, String)> {
    if let Some(finti) = crate::innesto!("browser.processi", Vec<(String, String)>) {
        return finti;
    }
    let Ok(mut s) = sysinfo::System::new() else { return Vec::new() };
    s.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    s.processes()
        .values()
        .map(|p| {
            let nome = p.name().to_string_lossy().to_lowercase();
            let exe = p.exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            (nome, exe)
        })
        .collect()
}

/// Il processo e' del browser di questo tipo?
fn gira(tipo: &str, nome: &str, exe: &str) -> bool {
    let nome = nome.trim_end_matches(".exe");
    match tipo {
        "chrome" => {
            matches!(nome, "google chrome" | "google-chrome" | "google-chrome-stable") || (nome == "chrome" && !exe.contains("chromium"))
        }
        "edge" => matches!(nome, "msedge" | "microsoft edge" | "microsoft-edge" | "microsoft-edge-stable"),
        "brave" => matches!(nome, "brave" | "brave browser" | "brave-browser"),
        "opera" => nome == "opera" && !exe.contains("opera gx") && !exe.contains("operagx"),
        "opera_gx" => nome == "opera" && (exe.contains("opera gx") || exe.contains("operagx")),
        "vivaldi" => matches!(nome, "vivaldi" | "vivaldi-bin"),
        "chromium" => matches!(nome, "chromium" | "chromium-browser") || (nome == "chrome" && exe.contains("chromium")),
        "firefox" => matches!(nome, "firefox" | "firefox-bin" | "firefox-esr"),
        _ => false,
    }
}

/// I profili dei browser installati, con quanto pesa ogni parte e se il browser e' aperto.
pub fn rileva(ferma: &Ferma, avanzamento: Avanzamento) -> Esito<Vec<Profilo>> {
    let grezzi = profili_grezzi();
    let aperti = processi();
    let quanti = grezzi.len();
    let mut v = Vec::with_capacity(quanti);
    for (i, (_, mut p)) in grezzi.into_iter().enumerate() {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        let ff = p.firefox();
        for c in cartelle_cache(&p) {
            let (b, f) = peso(&c, ferma);
            p.cache = p.cache.saturating_add(b);
            p.file_cache += f;
        }
        let d = p.percorso.clone();
        p.cookie = peso_di(&d, if ff { COOKIE_FIREFOX } else { COOKIE_CHROMIUM }, ferma);
        p.cronologia = peso_di(&d, if ff { CRONOLOGIA_FIREFOX } else { CRONOLOGIA_CHROMIUM }, ferma);
        p.estensioni = peso_di(&d, if ff { ESTENSIONI_FIREFOX } else { ESTENSIONI_CHROMIUM }, ferma);
        p.segnalibri = peso_di(&d, if ff { SEGNALIBRI_FIREFOX } else { SEGNALIBRI_CHROMIUM }, ferma);
        p.in_esecuzione = aperti.iter().any(|(n, e)| gira(&p.tipo, n, e));
        v.push(p);
        if let Some(a) = avanzamento {
            a(i + 1, quanti);
        }
    }
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    Ok(v)
}

// --- pulizia della cache -----------------------------------------------------------------------

/// Com'e' andata la pulizia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Pulito {
    pub byte: u64,
    pub file: usize,
    /// in uso (browser aperto) o senza permesso: restano
    pub saltati: usize,
    /// profili saltati del tutto perche' il loro browser e' aperto (solo Linux e Mac, dove un
    /// file aperto si puo' togliere lo stesso)
    pub aperti: usize,
}

/// Su questo sistema un profilo di un browser aperto si salta? Su Windows no: i file in uso li
/// protegge il sistema (non si tolgono e si contano). Su Linux e Mac un file aperto si toglie lo
/// stesso, sotto i piedi del browser.
pub fn salta_gli_aperti() -> bool {
    !ambiente::windows()
}

/// Il testo per i browser aperti prima di pulire: su Windows i file in uso restano, su Linux e
/// Mac il profilo si salta tutto.
pub fn avviso_aperti() -> String {
    if salta_gli_aperti() {
        t("Alcuni browser sono aperti: su questo sistema i loro profili si saltano. Chiudili e riprova per pulirli.")
    } else {
        t("Alcuni browser sono aperti: chiudili per liberare di più (i file in uso restano).")
    }
}

/// Il testo alla fine della pulizia.
pub fn esito_pulizia(r: &Pulito) -> String {
    let mut s = tf(
        "Liberati {0}: {1} file tolti, {2} non tolti (in uso o senza permesso).",
        &[&crate::analisi::misura(r.byte as f64), &r.file, &r.saltati],
    );
    if r.aperti > 0 {
        s.push(' ');
        s.push_str(&tf("{0} profili saltati perché il loro browser è aperto.", &[&r.aperti]));
    }
    s
}

/// Toglie i file di cache dei profili scelti (per id). I profili e le loro cartelle si rileggono
/// da capo: di `scelti` conta solo l'id. I file in uso restano e si contano; su Linux e Mac i
/// profili dei browser aperti (ricontrollati qui) si saltano e si contano.
pub fn pulisci_cache(scelti: &[String], ferma: &Ferma, avanzamento: Avanzamento) -> Pulito {
    let mut r = Pulito::default();
    let profili: Vec<Profilo> = profili_grezzi().into_iter().map(|(_, p)| p).filter(|p| scelti.contains(&p.id)).collect();
    let aperti = if salta_gli_aperti() { processi() } else { Vec::new() };
    let quanti = profili.len();
    for (i, p) in profili.iter().enumerate() {
        if aperti.iter().any(|(n, e)| gira(&p.tipo, n, e)) {
            r.aperti += 1;
        } else {
            for c in cartelle_cache(p) {
                let Ok(reale) = fs::canonicalize(&c) else { continue };
                let disco = disco_di(&reale);
                svuota(&c, &reale, disco, ferma, &mut r, 0);
            }
        }
        if let Some(a) = avanzamento {
            a(i + 1, quanti);
        }
    }
    r
}

/// Il disco (`st_dev`) di una cartella: sotto non si scende in un disco montato diverso.
#[cfg(unix)]
fn disco_di(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(p).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn disco_di(_: &Path) -> Option<u64> {
    None
}

/// Toglie i file dentro `c` (sottocartelle comprese, collegamenti mai seguiti ne' tolti) e le
/// sottocartelle rimaste vuote; `c` stessa resta. Ogni file si toglie solo se sta davvero dentro
/// `reale` (la cartella di cache vera). Non scende oltre [`PROFONDITA_MASSIMA`] livelli ne' in
/// un disco diverso da `disco`.
fn svuota(c: &Path, reale: &Path, disco: Option<u64>, ferma: &Ferma, r: &mut Pulito, livello: usize) {
    for v in fs::read_dir(c).into_iter().flatten().flatten() {
        if ferma.richiesto() {
            return;
        }
        let p = v.path();
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            if livello + 1 >= PROFONDITA_MASSIMA || (disco.is_some() && disco_di(&p) != disco) {
                continue;
            }
            svuota(&p, reale, disco, ferma, r, livello + 1);
            let _ = fs::remove_dir(&p); // riesce solo se e' vuota
        } else if m.is_file() {
            match togli_file(&p, reale) {
                Ok(true) => {
                    r.byte = r.byte.saturating_add(m.len());
                    r.file += 1;
                }
                Ok(false) | Err(_) => r.saltati += 1,
            }
        }
    }
}

/// Toglie un file di cache, solo se sta davvero dentro `reale`. Su Windows il file si apre una
/// volta sola senza seguire i punti di rianalisi, si ricontrolla sulla maniglia aperta (non e' un
/// collegamento, il suo percorso finale sta dentro `reale`) e si toglie dalla stessa maniglia:
/// chi cambiasse la cartella in mezzo non puo' far togliere un file di fuori. `Ok(false)` = fuori
/// o collegamento, lasciato.
#[cfg(windows)]
fn togli_file(p: &Path, reale: &Path) -> io::Result<bool> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_DISPOSITION_INFO,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FileAttributeTagInfo, FileDispositionInfo,
        GetFileInformationByHandleEx, GetFinalPathNameByHandleW, SetFileInformationByHandle,
    };
    let f = fs::OpenOptions::new().access_mode(DELETE | FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p)?;
    let h = f.as_raw_handle();
    // SAFETY: struttura di soli numeri, lo zero e' un valore valido.
    let mut tag: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    let lungo = u32::try_from(std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>()).unwrap_or(0);
    // SAFETY: maniglia aperta qui sopra e valida finche' vive `f`; `tag` e' nostra e lunga `lungo`.
    if unsafe { GetFileInformationByHandleEx(h, FileAttributeTagInfo, (&raw mut tag).cast(), lungo) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if tag.FileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return Ok(false);
    }
    let mut buf = vec![0u16; 32768];
    let n = u32::try_from(buf.len()).unwrap_or(32768);
    // SAFETY: maniglia valida; `buf` lungo `n` caratteri.
    let scritti = unsafe { GetFinalPathNameByHandleW(h, buf.as_mut_ptr(), n, FILE_NAME_NORMALIZED) };
    if scritti == 0 || scritti >= n {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(scritti as usize);
    let finale = PathBuf::from(std::ffi::OsString::from_wide(&buf));
    if !finale.starts_with(reale) || finale == reale {
        return Ok(false);
    }
    let via = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let lungo = u32::try_from(std::mem::size_of::<FILE_DISPOSITION_INFO>()).unwrap_or(0);
    // SAFETY: maniglia aperta con DELETE; `via` vive per tutta la chiamata ed e' lunga `lungo`.
    if unsafe { SetFileInformationByHandle(h, FileDispositionInfo, (&raw const via).cast(), lungo) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // il file sparisce alla chiusura della maniglia
    drop(f);
    Ok(true)
}

/// Fuori da Windows: la cartella reale del file deve stare dentro `reale`. Resta un attimo fra il
/// controllo e la rimozione in cui un programma ostile, gia' in esecuzione con i permessi
/// dell'utente, potrebbe scambiare la cartella con un collegamento (lo chiuderebbero
/// `openat`/`unlinkat` relativi alla cartella aperta con `O_NOFOLLOW`: non ancora fatto).
#[cfg(not(windows))]
fn togli_file(p: &Path, reale: &Path) -> io::Result<bool> {
    let dentro = p.parent().and_then(|x| fs::canonicalize(x).ok()).is_some_and(|x| x.starts_with(reale));
    if !dentro {
        return Ok(false);
    }
    fs::remove_file(p).map(|()| true)
}

// --- un profilo per id -------------------------------------------------------------------------

fn trova(id: &str) -> Esito<(Radice, Profilo)> {
    profili_grezzi()
        .into_iter()
        .find(|(_, p)| p.id == id)
        .ok_or_else(|| Errore::valore(tf("Nessun profilo di browser con questo nome: {0}", &[&id])))
}

// --- estensioni --------------------------------------------------------------------------------

/// Un'estensione installata (sola lettura).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Estensione {
    pub id: String,
    pub nome: String,
    pub versione: String,
}

/// Le estensioni di un profilo, per nome.
pub fn estensioni(id_profilo: &str) -> Esito<Vec<Estensione>> {
    let (_, p) = trova(id_profilo)?;
    let mut v = if p.firefox() { estensioni_firefox(&p.percorso) } else { estensioni_chromium(&p.percorso) };
    v.sort_by_key(|e| (e.nome.to_lowercase(), e.id.clone()));
    Ok(v)
}

fn estensioni_chromium(profilo: &Path) -> Vec<Estensione> {
    let mut v = Vec::new();
    for c in cartelle_ordinate(&profilo.join("Extensions")) {
        let id = crate::base::nome(&c);
        if id == "Temp" || !nome_buono(&id) {
            continue;
        }
        // l'ultima versione che ha un manifest, coi numeri confrontati come numeri («10.0» dopo «9.0»)
        let Some(cartella) = cartelle_ordinate(&c)
            .into_iter()
            .filter(|x| file_vero(&x.join("manifest.json")))
            .max_by(|a, b| pezzi_versione(&crate::base::nome(a)).cmp(&pezzi_versione(&crate::base::nome(b))).then_with(|| a.cmp(b)))
        else {
            continue;
        };
        let Some(m) = leggi_json(&cartella.join("manifest.json"), 4 * 1024 * 1024) else { continue };
        let nome = m.get("name").and_then(Value::as_str).unwrap_or_default();
        let nome = messaggio(&cartella, &m, nome).unwrap_or_else(|| nome.to_string());
        let nome = if nome.trim().is_empty() || nome.starts_with("__MSG_") { id.clone() } else { pulito(&nome, 200) };
        let versione = pulito(m.get("version").and_then(Value::as_str).unwrap_or_default(), 50);
        v.push(Estensione { id: pulito(&id, 200), nome, versione });
    }
    v
}

/// I numeri di una cartella di versione («1.10.2_0» = 1, 10, 2, 0); un pezzo che non e' un
/// numero vale 0.
fn pezzi_versione(s: &str) -> Vec<u64> {
    s.split(['.', '_']).map(|x| x.parse::<u64>().unwrap_or(0)).collect()
}

/// `__MSG_nome__`: il testo della lingua predefinita dell'estensione (`_locales/<lingua>`).
fn messaggio(cartella: &Path, manifest: &Value, nome: &str) -> Option<String> {
    let chiave = nome.strip_prefix("__MSG_")?.strip_suffix("__")?.to_lowercase();
    let lingua = manifest.get("default_locale").and_then(Value::as_str)?;
    if !relativa_buona(lingua) || lingua.contains(['/', '\\']) {
        return None;
    }
    let testi = leggi_json(&cartella.join("_locales").join(lingua).join("messages.json"), 4 * 1024 * 1024)?;
    let (_, voce) = testi.as_object()?.iter().find(|(k, _)| k.to_lowercase() == chiave)?;
    voce.get("message").and_then(Value::as_str).map(String::from)
}

fn estensioni_firefox(profilo: &Path) -> Vec<Estensione> {
    let Some(v) = leggi_json(&profilo.join("extensions.json"), TETTO_LETTURA) else { return Vec::new() };
    let Some(tutte) = v.get("addons").and_then(Value::as_array) else { return Vec::new() };
    tutte
        .iter()
        .filter(|a| a.get("type").and_then(Value::as_str) == Some("extension"))
        // quelle di Firefox stesso («app-builtin», «app-system-...») non le ha messe l'utente
        .filter(|a| {
            let dove = a.get("location").and_then(Value::as_str).unwrap_or_default();
            dove != "app-builtin" && !dove.starts_with("app-system")
        })
        .filter_map(|a| {
            let id = a.get("id")?.as_str().filter(|x| nome_buono(x))?;
            let id = pulito(id, 200);
            let nome = a.pointer("/defaultLocale/name").and_then(Value::as_str).map(|n| pulito(n, 200)).filter(|n| !n.is_empty());
            let versione = pulito(a.get("version").and_then(Value::as_str).unwrap_or_default(), 50);
            Some(Estensione { nome: nome.unwrap_or_else(|| id.clone()), id, versione })
        })
        .collect()
}

// --- segnalibri --------------------------------------------------------------------------------

/// Un segnalibro o una cartella di segnalibri.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Segnalibro {
    Cartella { titolo: String, figli: Vec<Segnalibro> },
    Link { titolo: String, url: String },
}

impl Segnalibro {
    /// Quanti link ci sono qui dentro.
    pub fn link(&self) -> usize {
        match self {
            Segnalibro::Link { .. } => 1,
            Segnalibro::Cartella { figli, .. } => figli.iter().map(Segnalibro::link).sum(),
        }
    }
}

/// I segnalibri di un profilo (solo i browser come Chrome: per Firefox servirebbe leggere il suo
/// database, che qui non si apre).
pub fn segnalibri(id_profilo: &str) -> Esito<Vec<Segnalibro>> {
    segnalibri_contati(id_profilo).map(|(v, _)| v)
}

/// Come [`segnalibri`], e in piu' quanti segnalibri stanno oltre [`LIVELLI_SEGNALIBRI`] livelli
/// di cartelle e restano fuori (da dire a chi esporta).
pub fn segnalibri_contati(id_profilo: &str) -> Esito<(Vec<Segnalibro>, usize)> {
    let (_, p) = trova(id_profilo)?;
    if p.firefox() {
        return Err(Errore::valore(t(
            "I segnalibri di Firefox non si leggono da qui: in Firefox usa Segnalibri, Gestisci segnalibri, Importa e salva, Esporta in HTML.",
        )));
    }
    let file = p.percorso.join("Bookmarks");
    if !file_vero(&file) {
        return Err(Errore::valore(t("Questo profilo non ha segnalibri da esportare.")));
    }
    // il lettore JSON si ferma a 128 livelli: un file oltre (circa 60 cartelle una dentro l'altra) non si legge
    let v = leggi_json(&file, TETTO_LETTURA).ok_or_else(|| {
        Errore::valore(t("Il file dei segnalibri di questo profilo non si legge: è rovinato, troppo grande o ha cartelle annidate troppo in fondo."))
    })?;
    let mut out = Vec::new();
    let mut persi = 0usize;
    for (chiave, titolo) in
        [("bookmark_bar", t("Barra dei preferiti")), ("other", t("Altri preferiti")), ("synced", t("Preferiti sul cellulare"))]
    {
        if let Some(n) = v.pointer(&format!("/roots/{chiave}")) {
            let figli =
                n.get("children").and_then(Value::as_array).map(|f| f.iter().filter_map(|x| nodo(x, 0, &mut persi)).collect()).unwrap_or_default();
            let c = Segnalibro::Cartella { titolo, figli };
            if c.link() > 0 {
                out.push(c);
            }
        }
    }
    Ok((out, persi))
}

fn nodo(v: &Value, profondita: usize, persi: &mut usize) -> Option<Segnalibro> {
    if profondita > LIVELLI_SEGNALIBRI {
        *persi += link_dentro(v);
        return None;
    }
    let titolo = pulito(v.get("name").and_then(Value::as_str).unwrap_or_default(), 1000);
    match v.get("type").and_then(Value::as_str)? {
        "url" => {
            let url = pulito(v.get("url")?.as_str()?, 8192);
            Some(Segnalibro::Link { titolo, url })
        }
        "folder" => {
            let figli = v
                .get("children")
                .and_then(Value::as_array)
                .map(|f| f.iter().filter_map(|x| nodo(x, profondita + 1, persi)).collect())
                .unwrap_or_default();
            Some(Segnalibro::Cartella { titolo, figli })
        }
        _ => None,
    }
}

/// Quanti segnalibri (`"type": "url"`) ci sono in un pezzo dei `Bookmarks`, con una pila invece
/// della ricorsione.
fn link_dentro(v: &Value) -> usize {
    let mut pila = vec![v];
    let mut n = 0usize;
    while let Some(x) = pila.pop() {
        match x.get("type").and_then(Value::as_str) {
            Some("url") => n += 1,
            Some("folder") => pila.extend(x.get("children").and_then(Value::as_array).into_iter().flatten()),
            _ => {}
        }
    }
    n
}

/// Il testo per l'HTML: `& < > " '` diventano entita'.
pub fn html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// I segnalibri nel formato HTML di Netscape, quello che ogni browser sa importare.
pub fn html_netscape(radici: &[Segnalibro]) -> String {
    fn giu(out: &mut String, v: &[Segnalibro], rientro: usize) {
        let spazi = "    ".repeat(rientro);
        for s in v {
            match s {
                Segnalibro::Link { titolo, url } => {
                    out.push_str(&format!("{spazi}<DT><A HREF=\"{}\">{}</A>\n", html(url), html(titolo)));
                }
                Segnalibro::Cartella { titolo, figli } => {
                    out.push_str(&format!("{spazi}<DT><H3>{}</H3>\n{spazi}<DL><p>\n", html(titolo)));
                    giu(out, figli, rientro + 1);
                    out.push_str(&format!("{spazi}</DL><p>\n"));
                }
            }
        }
    }
    let mut out = String::from(concat!(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n",
        "<!-- This is an automatically generated file.\n",
        "     It will be read and overwritten.\n",
        "     DO NOT EDIT! -->\n",
        "<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n",
        "<TITLE>Bookmarks</TITLE>\n",
        "<H1>Bookmarks</H1>\n",
        "<DL><p>\n",
    ));
    giu(&mut out, radici, 1);
    out.push_str("</DL><p>\n");
    out
}

/// Un nome di file sicuro su ogni sistema.
fn nome_file(s: &str) -> String {
    let n: String = pulito(s, 80).chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c }).collect();
    let n = n.trim_matches([' ', '.']).to_string();
    if n.is_empty() { "segnalibri".into() } else { n }
}

/// I posti di altri programmi con profili come quelli dei browser (varianti Beta/Dev/Canary,
/// browser derivati da Chrome o Firefox, Thunderbird): non si mostrano nell'elenco, ma non si
/// copiano e non ci si scrive. Nei collaudi con radici finte solo quelli di `browser.altre`.
fn altre_cartelle() -> Vec<PathBuf> {
    if let Some(finte) = crate::innesto!("browser.altre", Vec<PathBuf>) {
        return finte;
    }
    if crate::innesto!("browser.radici", Vec<Radice>).is_some() {
        return Vec::new();
    }
    let casa = ambiente::casa();
    let mut v: Vec<PathBuf> = Vec::new();
    if ambiente::windows() {
        let locale = variabile_piena("LOCALAPPDATA").map_or_else(|| casa.join("AppData/Local"), PathBuf::from);
        let roaming = variabile_piena("APPDATA").map_or_else(|| casa.join("AppData/Roaming"), PathBuf::from);
        for c in [
            "Google/Chrome Beta/User Data",
            "Google/Chrome Dev/User Data",
            "Google/Chrome SxS/User Data",
            "Microsoft/Edge Beta/User Data",
            "Microsoft/Edge Dev/User Data",
            "Microsoft/Edge SxS/User Data",
            "Yandex/YandexBrowser/User Data",
            "BraveSoftware/Brave-Browser-Beta/User Data",
            "BraveSoftware/Brave-Browser-Nightly/User Data",
            "librewolf",
            "Waterfox",
            "Floorp",
            "Thunderbird",
            "Mozilla/Thunderbird",
        ] {
            v.push(locale.join(c));
        }
        for c in ["librewolf", "Waterfox", "Floorp", "Thunderbird", "Mozilla/Thunderbird", "Mozilla/Firefox", "Opera Software"] {
            v.push(roaming.join(c));
        }
        v.push(casa.join("Desktop/Tor Browser"));
        // Arc (dal Microsoft Store): Packages/TheBrowserCompany.Arc_<sigla>
        for p in cartelle_ordinate(&locale.join("Packages")) {
            if crate::base::nome(&p).starts_with("TheBrowserCompany.Arc") {
                v.push(p);
            }
        }
    } else if ambiente::mac() {
        let sup = casa.join("Library/Application Support");
        for c in [
            "Google/Chrome Beta",
            "Google/Chrome Dev",
            "Google/Chrome Canary",
            "Microsoft Edge Beta",
            "Microsoft Edge Dev",
            "Microsoft Edge Canary",
            "Yandex/YandexBrowser",
            "Arc",
            "librewolf",
            "Waterfox",
            "Floorp",
            "TorBrowser-Data",
            "Thunderbird",
        ] {
            v.push(sup.join(c));
        }
        v.push(casa.join("Library/Thunderbird"));
    } else {
        let config = variabile_piena("XDG_CONFIG_HOME").map_or_else(|| casa.join(".config"), PathBuf::from);
        for c in ["google-chrome-beta", "google-chrome-unstable", "microsoft-edge-beta", "microsoft-edge-dev", "yandex-browser"] {
            v.push(config.join(c));
        }
        for c in [".librewolf", ".waterfox", ".floorp", ".thunderbird", ".tor-browser", ".local/share/torbrowser"] {
            v.push(casa.join(c));
        }
        for app in [
            "io.gitlab.librewolf-community",
            "net.waterfox.waterfox",
            "one.ablaze.floorp",
            "org.torproject.torbrowser-launcher",
            "org.mozilla.Thunderbird",
            "org.mozilla.thunderbird",
        ] {
            v.push(casa.join(".var/app").join(app));
        }
    }
    v
}

/// Le cartelle dei profili e delle cache di tutti i browser che si conoscono, i profili trovati
/// (anche quelli di Firefox fuori dalla sua cartella) e gli altri posti di [`altre_cartelle`],
/// risolte (solo quelle che esistono).
fn cartelle_dei_browser() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for r in tutte_le_radici() {
        v.push(r.dati);
        v.extend(r.cache);
    }
    for (_, p) in profili_grezzi() {
        v.push(p.percorso);
        v.extend(p.percorso_cache);
    }
    v.extend(altre_cartelle());
    let mut v: Vec<PathBuf> = v.iter().filter_map(|x| fs::canonicalize(x).ok()).collect();
    v.sort();
    v.dedup();
    v
}

/// La cartella e' un profilo di un browser, a giudicare da quello che contiene? Come Chrome:
/// `Preferences` con `Cookies` (anche in `Network`) o `Login Data`; come Firefox: `prefs.js` con
/// `key4.db`, `logins.json` o `cookies.sqlite`. Si guarda solo se i file ci sono.
pub fn sembra_profilo(c: &Path) -> bool {
    let c_e = |n: &str| file_vero(&c.join(n));
    (c_e("Preferences") && (c_e("Cookies") || c_e("Network/Cookies") || c_e("Login Data")))
        || (c_e("prefs.js") && (c_e("key4.db") || c_e("logins.json") || c_e("cookies.sqlite")))
}

/// Dentro `c` (lei compresa) c'e' un profilo riconosciuto dal contenuto? Si scende al massimo di
/// [`LIVELLI_CERCA_PROFILI`] livelli e si guardano al massimo [`CARTELLE_CERCA_PROFILI`]
/// cartelle, prima le piu' in alto; mai dentro i collegamenti.
fn contiene_profilo(c: &Path) -> bool {
    let mut coda = std::collections::VecDeque::from([(c.to_path_buf(), 0usize)]);
    let mut viste = 0usize;
    while let Some((x, livello)) = coda.pop_front() {
        viste += 1;
        if viste > CARTELLE_CERCA_PROFILI {
            return false;
        }
        if sembra_profilo(&x) {
            return true;
        }
        if livello < LIVELLI_CERCA_PROFILI {
            for sotto in fs::read_dir(&x).into_iter().flatten().flatten() {
                let p = sotto.path();
                if sotto.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) && cartella_vera(&p) {
                    coda.push_back((p, livello + 1));
                }
            }
        }
    }
    false
}

/// La cartella sta dentro (o e') una cartella dei browser, un profilo (anche riconosciuto dal
/// contenuto) o una cartella del sistema? Li' non si scrive.
pub fn destinazione_vietata(cartella: &Path) -> bool {
    if dentro_sistema(cartella) || intoccabile(cartella) {
        return true;
    }
    let Ok(reale) = fs::canonicalize(cartella) else { return true };
    cartelle_dei_browser().iter().any(|v| reale.starts_with(v)) || reale.ancestors().any(sembra_profilo)
}

/// La cartella contiene i profili di un browser, o ci sta dentro? Copiarla vorrebbe dire
/// leggere cookie e password: chi copia cartelle (backup, sincronizza) la rifiuta. Oltre ai posti
/// noti si riconosce un profilo dal contenuto, sopra la cartella e dentro (fino al tetto di
/// [`contiene_profilo`]).
pub fn tocca_profili(cartella: &Path) -> bool {
    let Ok(reale) = fs::canonicalize(cartella) else { return true };
    cartelle_dei_browser().iter().any(|v| reale.starts_with(v) || v.starts_with(&reale))
        || reale.ancestors().any(sembra_profilo)
        || contiene_profilo(&reale)
}

/// Salva i segnalibri del profilo in un file HTML nuovo dentro `cartella` (mai sopra un file che
/// c'e' gia': nome libero). Restituisce il file, quanti segnalibri ci sono e quanti sono rimasti
/// fuori perche' oltre [`LIVELLI_SEGNALIBRI`] livelli di cartelle.
pub fn esporta_segnalibri(id_profilo: &str, cartella: &Path) -> Esito<(PathBuf, usize, usize)> {
    if !cartella_vera(cartella) {
        return Err(Errore::valore(tf("non è una cartella: {0}", &[&cartella.display()])));
    }
    if destinazione_vietata(cartella) {
        return Err(Errore::valore(t("Scegli una cartella fuori dai profili dei browser e dalle cartelle del sistema.")));
    }
    let (_, p) = trova(id_profilo)?;
    let (radici, persi) = segnalibri_contati(id_profilo)?;
    let quanti: usize = radici.iter().map(Segnalibro::link).sum();
    if quanti == 0 {
        return Err(Errore::valore(t("Questo profilo non ha segnalibri da esportare.")));
    }
    let testo = html_netscape(&radici);
    let nome = nome_file(&tf("Segnalibri {0} {1}", &[&p.browser, &p.nome]));
    let f = scrivi_nuovo(&cartella.join(format!("{nome}.html")), testo.as_bytes())?;
    Ok((f, quanti, persi))
}

/// Il testo per chi esporta quando dei segnalibri sono rimasti fuori (troppo in fondo).
pub fn avviso_persi(persi: usize) -> Option<String> {
    (persi > 0).then(|| {
        tf("{0} segnalibri stanno in cartelle annidate oltre {1} livelli e non sono stati salvati.", &[&persi, &LIVELLI_SEGNALIBRI])
    })
}

/// Scrive `dati` in un file nuovo col nome `voluto` o, se c'e' gia', col primo nome libero
/// accanto: mai sopra un file che esiste. Se la scrittura si interrompe, il file appena creato
/// (mezzo vuoto) si toglie. Su Linux e Mac il file nasce leggibile solo da chi lo crea.
pub(crate) fn scrivi_nuovo(voluto: &Path, dati: &[u8]) -> Esito<PathBuf> {
    let mut occupati = HashSet::new();
    for _ in 0..100 {
        let f = nome_libero(voluto, Some(&mut occupati));
        let mut apri = fs::OpenOptions::new();
        apri.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut apri, 0o600);
        match apri.open(&f) {
            Ok(mut file) => {
                let scritto = file.write_all(dati).and_then(|()| file.sync_all());
                if let Err(e) = scritto {
                    drop(file);
                    let _ = fs::remove_file(&f); // il file appena creato da qui, mezzo vuoto
                    return Err(crate::base::con_percorso(e, &f).into());
                }
                return Ok(f);
            }
            // qualcuno l'ha preso nel frattempo: il prossimo nome
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::base::con_percorso(e, &f).into()),
        }
    }
    Err(Errore::valore(t("Nessun nome libero per il file.")))
}

// --- la pagina «cancella dati» del browser -----------------------------------------------------

/// Il lancio finto dei collaudi: riceve il programma e gli argomenti.
pub type AvviaFinto = Arc<dyn Fn(&Path, &[String]) -> io::Result<()> + Send + Sync>;
/// Il programma finto dei collaudi: tipo del browser, percorso.
pub type ProgrammaFinto = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// La pagina delle impostazioni dove il browser stesso cancella cookie, password e cronologia.
pub fn pagina_dati(tipo: &str) -> &'static str {
    match tipo {
        "firefox" => "about:preferences#privacy",
        "edge" => "edge://settings/clearBrowserData",
        "brave" => "brave://settings/clearBrowserData",
        "opera" | "opera_gx" => "opera://settings/clearBrowserData",
        _ => "chrome://settings/clearBrowserData",
    }
}

/// Dove sta il programma del browser.
fn programma(tipo: &str) -> Option<PathBuf> {
    if let Some(finto) = crate::innesto!("browser.programma", ProgrammaFinto) {
        return finto(tipo);
    }
    if ambiente::windows() {
        let (posti, rel, nome): (&[&str], &str, &str) = match tipo {
            "chrome" => (&["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"], "Google/Chrome/Application", "chrome.exe"),
            "edge" => (&["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"], "Microsoft/Edge/Application", "msedge.exe"),
            "brave" => (&["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"], "BraveSoftware/Brave-Browser/Application", "brave.exe"),
            "vivaldi" => (&["LOCALAPPDATA", "ProgramFiles"], "Vivaldi/Application", "vivaldi.exe"),
            "chromium" => (&["LOCALAPPDATA", "ProgramFiles"], "Chromium/Application", "chrome.exe"),
            "opera" => (&["LOCALAPPDATA"], "Programs/Opera", "opera.exe"),
            "opera_gx" => (&["LOCALAPPDATA"], "Programs/Opera GX", "opera.exe"),
            "firefox" => (&["ProgramFiles", "ProgramFiles(x86)"], "Mozilla Firefox", "firefox.exe"),
            _ => return None,
        };
        return posti
            .iter()
            .filter_map(|v| Some(PathBuf::from(variabile_piena(v)?).join(rel).join(nome)))
            .find(|p| file_vero(p))
            .or_else(|| crate::processo::trova(nome).filter(|_| tipo != "chromium" && !tipo.starts_with("opera")));
    }
    if ambiente::mac() {
        let (app, bin) = match tipo {
            "chrome" => ("Google Chrome", "Google Chrome"),
            "edge" => ("Microsoft Edge", "Microsoft Edge"),
            "brave" => ("Brave Browser", "Brave Browser"),
            "vivaldi" => ("Vivaldi", "Vivaldi"),
            "chromium" => ("Chromium", "Chromium"),
            "opera" => ("Opera", "Opera"),
            "opera_gx" => ("Opera GX", "Opera"),
            "firefox" => ("Firefox", "firefox"),
            _ => return None,
        };
        let rel = format!("{app}.app/Contents/MacOS/{bin}");
        return [PathBuf::from("/Applications"), ambiente::casa().join("Applications")].iter().map(|c| c.join(&rel)).find(|p| file_vero(p));
    }
    let nomi: &[&str] = match tipo {
        "chrome" => &["google-chrome", "google-chrome-stable"],
        "edge" => &["microsoft-edge", "microsoft-edge-stable"],
        "brave" => &["brave-browser", "brave"],
        "vivaldi" => &["vivaldi", "vivaldi-stable"],
        "chromium" => &["chromium", "chromium-browser"],
        "opera" => &["opera"],
        "firefox" => &["firefox", "firefox-esr"],
        _ => return None,
    };
    nomi.iter().find_map(|n| crate::processo::trova_o_sistema(n))
}

/// Lancia il programma senza shell e senza aspettarlo.
fn avvia(programma: &Path, argomenti: &[String]) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("browser.avvia", AvviaFinto) {
        return finto(programma, argomenti);
    }
    let mut figlio = Command::new(programma).args(argomenti).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // raccolto in un filo a parte: niente processi morti appesi
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

/// Apre nel browser del profilo la sua pagina «cancella dati di navigazione»: cookie, password e
/// cronologia li cancella il browser stesso, mai questo programma.
pub fn apri_impostazioni(id_profilo: &str) -> Esito<()> {
    let (r, p) = trova(id_profilo)?;
    let mut argomenti: Vec<String> = Vec::new();
    let eseguibile = if let Some(app) = &r.flatpak {
        argomenti.extend(["run".to_string(), app.clone()]);
        crate::processo::trova_o_sistema("flatpak")
    } else {
        programma(&r.tipo)
    };
    let Some(eseguibile) = eseguibile else {
        return Err(Errore::valore(tf(
            "Non trovo il programma di {0}: apri il browser e cerca «Cancella dati di navigazione» nelle sue impostazioni.",
            &[&p.browser],
        )));
    };
    if p.firefox() {
        // senza, Firefox aprirebbe il profilo predefinito, non quello scelto
        argomenti.extend(["--profile".to_string(), p.percorso.to_string_lossy().into_owned()]);
    } else if !r.singolo && !p.cartella().is_empty() {
        argomenti.push(format!("--profile-directory={}", p.cartella()));
    }
    argomenti.push(pagina_dati(&r.tipo).to_string());
    avvia(&eseguibile, &argomenti).map_err(|e| crate::base::con_percorso(e, &eseguibile).into())
}
