// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi degli altri negozi, da quello che scrivono sul computer: file JSON (Epic, Battle.net, Heroic),
//! due righe di YAML (Riot), registro di Windows (GOG, Ubisoft, EA, Rockstar, Battle.net), cartelle Xbox.
//! Solo lettura. Un file rotto si segnala e si va avanti con gli altri.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::registro::{Ramo, Registro, testo};
use super::{Comando, Gioco, Negozio, Stato, Trovati, pulito, steam::nome_solo};
use crate::ambiente::{self, Sistema};

/// Piu' grande di cosi' non e' uno di questi file.
const TETTO: u64 = 32 * 1024 * 1024;

fn leggi(file: &Path) -> Option<String> {
    std::fs::metadata(file).ok().filter(|m| m.is_file() && m.len() <= TETTO)?;
    let byte = std::fs::read(file).ok()?;
    Some(String::from_utf8_lossy(&byte).trim_start_matches('\u{feff}').to_string())
}

/// Il JSON di un file. Se manca: `None` e basta; se c'e' ma non si capisce, finisce fra i non letti.
fn json(file: &Path, non_letti: &mut Vec<PathBuf>) -> Option<Value> {
    if !file.is_file() {
        return None;
    }
    let v = leggi(file).and_then(|s| serde_json::from_str(&s).ok());
    if v.is_none() {
        non_letti.push(file.to_path_buf());
    }
    v
}

fn di<'a>(v: &'a Value, chiave: &str) -> &'a str {
    v.get(chiave).and_then(Value::as_str).unwrap_or("").trim()
}

fn vero(v: &Value, chiave: &str) -> bool {
    v.get(chiave).and_then(Value::as_bool).unwrap_or(false)
}

fn elenco<'a>(v: &'a Value, chiave: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    v.get(chiave).and_then(Value::as_array).into_iter().flatten()
}

/// Il primo testo non vuoto.
fn primo<'a>(testi: &[&'a str]) -> &'a str {
    testi.iter().copied().find(|s| !s.is_empty()).unwrap_or("")
}

fn nome_cartella(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// I percorsi dentro una cartella, in ordine.
fn dentro(cartella: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(cartella).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

/// Lo stato che dice il negozio, se la cartella c'e'.
fn stato(cartella: &Path, detto: Stato) -> Stato {
    if detto == Stato::InScarico || cartella.is_dir() { detto } else { Stato::Manca }
}

/// Un codice che si puo' mettere in un indirizzo cosi' com'e'.
fn codice(s: &str) -> Option<&str> {
    (!s.is_empty() && s.len() <= 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))).then_some(s)
}

fn dati_comuni() -> Option<PathBuf> {
    ambiente::variabile_piena("ProgramData").map(PathBuf::from)
}

pub(super) fn trova(reg: &dyn Registro, out: &mut Trovati) {
    epic(out);
    heroic(out);
    if ambiente::windows() {
        gog(reg, out);
        ubisoft(reg, out);
        riot(reg, out);
        xbox(reg, out);
        installati(reg, out);
    }
}

// --- Epic ----------------------------------------------------------------------------------------

fn epic(out: &mut Trovati) {
    let cartella = match ambiente::sistema() {
        Sistema::Windows => dati_comuni().map(|d| d.join("Epic").join("EpicGamesLauncher")),
        Sistema::Mac => Some(ambiente::casa().join("Library/Application Support/Epic/EpicGamesLauncher")),
        _ => None,
    };
    let Some(cartella) = cartella else { return };
    for f in dentro(&cartella.join("Data").join("Manifests")) {
        if f.extension().is_none_or(|x| !x.eq_ignore_ascii_case("item")) {
            continue;
        }
        let Some(v) = json(&f, &mut out.non_letti) else { continue };
        let categorie: Vec<&str> = elenco(&v, "AppCategories").filter_map(Value::as_str).collect();
        // contenuti aggiuntivi, pezzi di Unreal Engine e componenti del negozio: non sono giochi
        let aggiunta = categorie.contains(&"addons") && !categorie.contains(&"addons/launchable");
        let motore = categorie.iter().any(|c| c.starts_with("plugins") || c.starts_with("engines") || *c == "digitalextras");
        let (nome, dove, app) = (di(&v, "DisplayName"), di(&v, "InstallLocation"), di(&v, "AppName"));
        if nome.is_empty() || !Path::new(dove).is_absolute() || app.is_empty() {
            out.non_letti.push(f);
            continue;
        }
        if aggiunta || motore {
            continue;
        }
        let cartella = pulito(Path::new(dove));
        let avvia = match (codice(di(&v, "CatalogNamespace")), codice(di(&v, "CatalogItemId")), codice(app)) {
            (Some(n), Some(i), Some(a)) => Some(format!("com.epicgames.launcher://apps/{n}%3A{i}%3A{a}?action=launch&silent=true")),
            (_, _, Some(a)) => Some(format!("com.epicgames.launcher://apps/{a}?action=launch&silent=true")),
            _ => None,
        };
        out.giochi.push(Gioco {
            nome: nome.to_string(),
            negozio: Negozio::Epic,
            id: app.to_string(),
            stato: stato(&cartella, if vero(&v, "bIsIncompleteInstall") { Stato::InScarico } else { Stato::Pronto }),
            cartella,
            byte: v.get("InstallSize").and_then(Value::as_u64).filter(|n| *n > 0),
            avvia,
            togli: Some("com.epicgames.launcher://store/library".into()),
            ..Gioco::default()
        });
    }
}

// --- Heroic (Epic, GOG, Amazon e giochi aggiunti a mano, senza i loro programmi) -------------------

/// Un gioco di Heroic come sta scritto nei suoi file.
struct DiHeroic<'a> {
    id: &'a str,
    nome: &'a str,
    dove: &'a str,
    byte: Option<u64>,
    /// chi lo avvia: `legendary`, `gog`, `nile`, `sideload`
    con: &'a str,
}

impl DiHeroic<'_> {
    fn gioco(&self, tempi: &Value) -> Option<Gioco> {
        if self.id.is_empty() || !Path::new(self.dove).is_absolute() {
            return None;
        }
        let cartella = pulito(Path::new(self.dove));
        let t = tempi.get(self.id).unwrap_or(&Value::Null);
        Some(Gioco {
            nome: if self.nome.is_empty() { nome_cartella(&cartella) } else { self.nome.to_string() },
            negozio: Negozio::Heroic,
            id: self.id.to_string(),
            stato: stato(&cartella, Stato::NonSiSa),
            mista: self.con == "sideload",
            cartella,
            byte: self.byte.filter(|n| *n > 0),
            ultima: chrono::DateTime::parse_from_rfc3339(di(t, "lastPlayed")).ok().map(|d| d.timestamp()),
            minuti: t.get("totalPlayed").and_then(Value::as_f64).map(|m| m.max(0.0) as u64),
            avvia: codice(self.id).map(|id| format!("heroic://launch?appName={id}&runner={}", self.con)),
            ..Gioco::default()
        })
    }
}

fn heroic(out: &mut Trovati) {
    let casa = ambiente::casa();
    let radici: Vec<PathBuf> = match ambiente::sistema() {
        Sistema::Windows => ambiente::variabile_piena("APPDATA").map(|a| Path::new(&a).join("heroic")).into_iter().collect(),
        Sistema::Mac => vec![casa.join("Library/Application Support/heroic")],
        _ => vec![casa.join(".config/heroic"), casa.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")],
    };
    for r in radici.into_iter().filter(|r| r.is_dir()) {
        let tempi = json(&r.join("store").join("timestamp.json"), &mut out.non_letti).unwrap_or(Value::Null);
        let mut leggi = |rel: &str| json(&r.join(rel), &mut out.non_letti).unwrap_or(Value::Null);
        let mut giochi: Vec<Gioco> = Vec::new();
        let legendary = leggi("legendaryConfig/legendary/installed.json");
        for (id, g) in legendary.as_object().into_iter().flatten().filter(|(_, g)| !vero(g, "is_dlc")) {
            let byte = g.get("install_size").and_then(Value::as_u64);
            giochi.extend(DiHeroic { id, nome: di(g, "title"), dove: di(g, "install_path"), byte, con: "legendary" }.gioco(&tempi));
        }
        for (installati, catalogo, con) in [
            ("gog_store/installed.json", "store_cache/gog_library.json", "gog"),
            ("nile_config/nile/installed.json", "store_cache/nile_library.json", "nile"),
        ] {
            let (v, catalogo) = (leggi(installati), leggi(catalogo));
            let titoli: Vec<&Value> = elenco(&catalogo, "games").chain(elenco(&catalogo, "library")).collect();
            for g in v.get("installed").unwrap_or(&v).as_array().into_iter().flatten().filter(|g| !vero(g, "is_dlc")) {
                let id = primo(&[di(g, "appName"), di(g, "id")]);
                let nome = titoli.iter().find(|t| di(t, "app_name") == id).map(|t| di(t, "title")).unwrap_or("");
                // `install_size` qui e' un testo («12.5 GiB»): si ricalcola dalla cartella
                giochi.extend(DiHeroic { id, nome, dove: primo(&[di(g, "install_path"), di(g, "path")]), byte: None, con }.gioco(&tempi));
            }
        }
        for g in elenco(&leggi("sideload_apps/library.json"), "games") {
            let eseguibile = g.get("install").map_or("", |i| di(i, "executable"));
            let sua = Path::new(eseguibile).parent().and_then(Path::to_str).unwrap_or("");
            let dove = primo(&[di(g, "folder_name"), sua]);
            giochi.extend(DiHeroic { id: di(g, "app_name"), nome: di(g, "title"), dove, byte: None, con: "sideload" }.gioco(&tempi));
        }
        out.giochi.append(&mut giochi);
    }
}

// --- registro di Windows: GOG, Ubisoft --------------------------------------------------------------

fn gog(reg: &dyn Registro, out: &mut Trovati) {
    const BASE: &str = r"SOFTWARE\WOW6432Node\GOG.com\Games";
    for id in reg.sotto(Ramo::Macchina, BASE) {
        let k = format!(r"{BASE}\{id}");
        let di = |n: &str| testo(reg, Ramo::Macchina, &k, n);
        // `dependsOn` pieno = contenuto aggiuntivo di un altro gioco
        let (Some(nome), Some(dove), None) = (di("gameName"), di("path"), di("dependsOn")) else { continue };
        if !Path::new(&dove).is_absolute() {
            continue;
        }
        let cartella = pulito(Path::new(&dove));
        // l'indirizzo di Galaxy apre solo la pagina del gioco: a farlo partire e' il suo comando, e senza Galaxy il gioco da solo
        let galaxy = testo(reg, Ramo::Macchina, r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths", "client").and_then(|g| {
            let argomenti = format!("/launchViaAutostart /gameId={} /command=runGame /path=\"{}\"", codice(&id)?, cartella.display());
            Comando::nuovo(&Path::new(&g).join("GalaxyClient.exe"), &argomenti)
        });
        let da_solo = || {
            let programma = pulito(Path::new(&di("launchCommand").or_else(|| di("exe"))?));
            let c = Comando::nuovo(&programma, &di("launchParam").unwrap_or_default()).filter(|_| super::dentro(&programma, &cartella))?;
            Some(Comando { cartella: di("workingDir").map(PathBuf::from).filter(|d| d.is_dir()), ..c })
        };
        out.giochi.push(Gioco {
            nome,
            negozio: Negozio::Gog,
            id: id.clone(),
            stato: stato(&cartella, Stato::NonSiSa),
            avvia: codice(&id).map(|id| format!("goggalaxy://openGameView/{id}")),
            lancio: galaxy.or_else(da_solo),
            disinstallatore: Comando::nuovo(&cartella.join("unins000.exe"), ""),
            cartella,
            togli: Some(super::PROGRAMMI_DI_WINDOWS.into()),
            ..Gioco::default()
        });
    }
}

fn ubisoft(reg: &dyn Registro, out: &mut Trovati) {
    const BASE: &str = r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs";
    for id in reg.sotto(Ramo::Macchina, BASE).into_iter().filter(|i| i.bytes().all(|b| b.is_ascii_digit())) {
        let Some(dove) = testo(reg, Ramo::Macchina, &format!(r"{BASE}\{id}"), "InstallDir") else { continue };
        if !Path::new(&dove).is_absolute() {
            continue;
        }
        let cartella = pulito(Path::new(&dove));
        let nome = DISINSTALLA.iter().find_map(|(r, b)| testo(reg, *r, &format!(r"{b}\Uplay Install {id}"), "DisplayName"));
        out.giochi.push(Gioco {
            nome: nome.unwrap_or_else(|| nome_cartella(&cartella)),
            negozio: Negozio::Ubisoft,
            stato: stato(&cartella, Stato::NonSiSa),
            cartella,
            avvia: Some(format!("uplay://launch/{id}/0")),
            togli: Some(format!("uplay://uninstall/{id}")),
            id,
            ..Gioco::default()
        });
    }
}

// --- Riot -------------------------------------------------------------------------------------------

/// Il valore di `chiave: "valore"` in un file YAML piatto.
fn yaml<'a>(testo: &'a str, chiave: &str) -> &'a str {
    testo
        .lines()
        .find_map(|r| r.trim().strip_prefix(chiave)?.trim_start().strip_prefix(':'))
        .map_or("", |v| v.trim().trim_matches(['"', '\'']))
}

/// La cartella d'installazione di League of Legends, da quello che il client di Riot scrive di se'.
pub(super) fn cartella_lol() -> Option<PathBuf> {
    const NOME: &str = "league_of_legends.live";
    let f = dati_comuni()?.join("Riot Games").join("Metadata").join(NOME).join(format!("{NOME}.product_settings.yaml"));
    let t = leggi(&f)?;
    let dove = Path::new(yaml(&t, "product_install_full_path"));
    Some(pulito(dove)).filter(|c| dove.is_absolute() && c.is_dir())
}

fn riot(reg: &dyn Registro, out: &mut Trovati) {
    let Some(dati) = dati_comuni().map(|d| d.join("Riot Games").join("Metadata")) else { return };
    for p in dentro(&dati) {
        let id = nome_cartella(&p);
        // il programma di Riot stesso ha la sua cartella qui
        if id.to_lowercase().starts_with("riot_client") {
            continue;
        }
        for f in dentro(&p).into_iter().filter(|f| nome_cartella(f).ends_with(".product_settings.yaml")) {
            let Some(t) = leggi(&f) else {
                out.non_letti.push(f);
                continue;
            };
            let dove = yaml(&t, "product_install_full_path");
            if !Path::new(dove).is_absolute() {
                continue;
            }
            let cartella = pulito(Path::new(dove));
            let toglie = DISINSTALLA.iter().find_map(|(r, b)| testo(reg, *r, &format!(r"{b}\Riot Game {id}"), "UninstallString"));
            let toglie = toglie.and_then(|c| Comando::da(&c)).filter(|c| crate::base::nome(&c.programma).eq_ignore_ascii_case("RiotClientServices.exe"));
            // il programma che toglie e' lo stesso che fa partire
            let lancio = toglie.as_ref().zip(id.rsplit_once('.')).and_then(|(c, (gioco, ramo))| {
                Comando::nuovo(&c.programma, &format!("--launch-product={} --launch-patchline={}", codice(gioco)?, codice(ramo)?))
            });
            out.giochi.push(Gioco {
                nome: primo(&[yaml(&t, "shortcut_name").trim_end_matches(".lnk").trim(), id.split('.').next().unwrap_or("")]).to_string(),
                negozio: Negozio::Riot,
                id: id.clone(),
                stato: stato(&cartella, Stato::NonSiSa),
                cartella,
                lancio,
                disinstallatore: toglie,
                togli: Some(super::PROGRAMMI_DI_WINDOWS.into()),
                ..Gioco::default()
            });
        }
    }
}

// --- Xbox -------------------------------------------------------------------------------------------

/// I nomi delle cartelle dei giochi scritti in `.GamingRoot`: `RGBX`, un numero, testi UTF-16 chiusi da zero.
fn cartelle_xbox(byte: &[u8]) -> Vec<String> {
    let Some(resto) = byte.strip_prefix(b"RGBX").and_then(|r| r.get(4..)) else { return Vec::new() };
    let parole: Vec<u16> = resto.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    parole.split(|p| *p == 0).filter(|p| !p.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Un attributo del primo elemento con questo nome: di questi file (XML semplici, scritti da un programma)
/// servono tre valori.
fn attributo(xml: &str, elemento: &str, nome: &str) -> Option<String> {
    let bianco = |c: char| c.is_whitespace();
    let inizio = xml.match_indices(&format!("<{elemento}")).map(|(i, m)| i + m.len()).find(|i| xml[*i..].starts_with(bianco))?;
    let tag = &xml[inizio..inizio + xml[inizio..].find('>')?];
    let mut dopo = tag.match_indices(nome).filter(|(i, _)| tag[..*i].ends_with(bianco)).map(|(i, m)| tag[i + m.len()..].trim_start());
    let valore = dopo.find_map(|d| d.strip_prefix('='))?.trim_start();
    let virgoletta = valore.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (valore, _) = valore[1..].split_once(virgoletta)?;
    Some(valore.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

fn xbox(reg: &dyn Registro, out: &mut Trovati) {
    const PACCHETTI: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let mut registrati: Option<Vec<String>> = None;
    for u in crate::spazio::disco::unita() {
        let Ok(byte) = std::fs::read(u.percorso.join(".GamingRoot")) else { continue };
        // la cartella scelta puo' stare dentro un'altra («Giochi\Xbox»): un pezzo per volta, cosi' non porta fuori
        let nomi = cartelle_xbox(&byte);
        let buone: Vec<PathBuf> = nomi.iter().filter_map(|n| n.split(['\\', '/']).map(nome_solo).collect()).collect();
        if buone.is_empty() || buone.len() < nomi.len() {
            out.non_letti.push(u.percorso.join(".GamingRoot"));
        }
        for cartella in buone.iter().flat_map(|n| dentro(&u.percorso.join(n))) {
            let f = cartella.join("Content").join("MicrosoftGame.config");
            if !f.is_file() {
                continue;
            }
            let Some(xml) = leggi(&f) else {
                out.non_letti.push(f);
                continue;
            };
            // senza un eseguibile e' un contenuto aggiuntivo
            if !xml.contains("<ExecutableList") {
                continue;
            }
            let Some(pacchetto) = attributo(&xml, "Identity", "Name") else {
                out.non_letti.push(f);
                continue;
            };
            let nome = attributo(&xml, "ShellVisuals", "DefaultDisplayName").filter(|n| !n.is_empty() && !n.starts_with("ms-resource"));
            // `Nome_1.2.3.0_x64__editore`: per avviarlo serve `Nome_editore!programma`
            let registrati = registrati.get_or_insert_with(|| reg.sotto(Ramo::Utente, PACCHETTI));
            let suo = registrati.iter().filter_map(|n| n.split_once('_')).find(|(n, _)| n.eq_ignore_ascii_case(&pacchetto));
            let editore = suo.and_then(|(_, r)| r.rsplit_once("__")).map(|(_, e)| e);
            let programma = attributo(&xml, "Executable", "Id").unwrap_or_else(|| "Game".into());
            let famiglia = codice(&pacchetto).zip(editore.and_then(codice)).map(|(p, e)| format!("{p}_{e}"));
            let avvia = famiglia.as_ref().zip(codice(&programma)).map(|(f, a)| format!(r"shell:AppsFolder\{f}!{a}"));
            let togli = famiglia.map_or_else(|| super::PROGRAMMI_DI_WINDOWS.into(), |f| format!("{}{f}", super::PROGRAMMA_DI_WINDOWS));
            out.giochi.push(Gioco {
                nome: nome.unwrap_or_else(|| nome_cartella(&cartella)),
                negozio: Negozio::Xbox,
                id: pacchetto,
                stato: stato(&cartella, Stato::NonSiSa),
                cartella,
                avvia,
                togli: Some(togli),
                ..Gioco::default()
            });
        }
    }
}

// --- programmi installati di Windows: Battle.net, EA, Rockstar -----------------------------------------

const DISINSTALLA: [(Ramo, &str); 3] = [
    (Ramo::Macchina, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (Ramo::Macchina, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (Ramo::Utente, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
];

/// I programmi dei negozi, che si disinstallano con lo stesso comando dei giochi.
const PROGRAMMI: [&str; 5] = ["rockstar games launcher", "rockstar games social club", "battle.net", "ea app", "origin"];

/// Il pezzo dopo `prima` fino al primo spazio o virgoletta.
fn dopo<'a>(riga: &'a str, prima: &str) -> Option<&'a str> {
    let (_, resto) = riga.split_once(prima)?;
    resto.split([' ', '"']).next().filter(|s| !s.is_empty())
}

/// Di quale negozio e' il programma che si toglie con questo comando, e il suo codice.
fn di_chi(comando: &str) -> Option<(Negozio, String)> {
    let c = comando.to_lowercase();
    if c.contains("battle.net") {
        return dopo(comando, "--uid=").map(|u| (Negozio::Battlenet, u.to_string()));
    }
    if c.contains("eainstaller") && c.contains("cleanup.exe") {
        return Some((Negozio::Ea, String::new()));
    }
    if c.contains("rockstar games") {
        return dopo(comando, "-uninstall=").map(|u| (Negozio::Rockstar, u.to_string()));
    }
    None
}

/// L'indirizzo che fa partire un gioco di EA: il primo codice scritto accanto al suo disinstallatore.
fn avvia_ea(cartella: &Path) -> Option<String> {
    let xml = leggi(&cartella.join("__Installer").join("installerdata.xml"))?;
    let (_, dopo) = xml.split_once("<contentID>")?;
    codice(dopo.split('<').next()?.trim()).map(|id| format!("origin2://game/launch?offerIds={id}"))
}

/// Il programma di Rockstar sta accanto a quello che toglie i giochi, o e' lui.
fn lancio_rockstar(toglie: &Comando, cartella: &Path) -> Option<Comando> {
    Comando::nuovo(&toglie.programma.with_file_name("Launcher.exe"), &format!("-launchTitleInFolder \"{}\"", cartella.display()))
}

fn installati(reg: &dyn Registro, out: &mut Trovati) {
    let noti = dati_comuni().map(|d| d.join("Battle.net").join("Agent").join("aggregate.json"));
    let noti = noti.and_then(|f| json(&f, &mut out.non_letti)).unwrap_or(Value::Null);
    for (ramo, base) in DISINSTALLA {
        for voce in reg.sotto(ramo, base) {
            let k = format!(r"{base}\{voce}");
            let Some(comando) = testo(reg, ramo, &k, "UninstallString") else { continue };
            let Some((negozio, id)) = di_chi(&comando) else { continue };
            let (Some(nome), Some(dove)) = (testo(reg, ramo, &k, "DisplayName"), testo(reg, ramo, &k, "InstallLocation")) else { continue };
            let cartella = pulito(Path::new(&dove));
            // una voce rimasta nel registro senza la cartella non e' un gioco; il programma del negozio nemmeno
            if !cartella.is_absolute() || !cartella.is_dir() || PROGRAMMI.contains(&nome.to_lowercase().as_str()) {
                continue;
            }
            let noto = elenco(&noti, "installed").find(|n| negozio == Negozio::Battlenet && di(n, "name").eq_ignore_ascii_case(&nome));
            let pagina = noto.map(|n| di(n, "launch_uri")).filter(|u| super::indirizzo_ok(u)).map(String::from);
            // il suo elenco si legge e questo gioco non c'e', ne' per nome ne' per cartella
            let altrove = |n: &Value| !super::dentro(Path::new(di(n, "icon_path")), &cartella);
            let perso = negozio == Negozio::Battlenet && noto.is_none() && elenco(&noti, "installed").next().is_some() && elenco(&noti, "installed").all(altrove);
            let parte = match negozio {
                Negozio::Battlenet if perso => super::battlenet::avvia_perso(&id),
                Negozio::Battlenet => super::battlenet::avvia(&id),
                Negozio::Ea => avvia_ea(&cartella),
                _ => None,
            };
            let toglie = Comando::da(&comando);
            let lancio = toglie.as_ref().filter(|_| negozio == Negozio::Rockstar).and_then(|c| lancio_rockstar(c, &cartella));
            out.giochi.push(Gioco {
                nome,
                negozio,
                id,
                stato: Stato::NonSiSa,
                cartella,
                ultima: noto.and_then(|n| n.get("last_played_timestamp")).and_then(Value::as_i64).filter(|t| *t > 0).map(|t| t / 1000),
                avvia: parte.or(pagina),
                lancio,
                disinstallatore: toglie,
                togli: Some(super::PROGRAMMI_DI_WINDOWS.into()),
                ..Gioco::default()
            });
        }
    }
}

#[cfg(test)]
mod prove {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn il_file_delle_cartelle_xbox() {
        let mut b = b"RGBX\x01\0\0\0".to_vec();
        b.extend("XboxGames\0Altri giochi\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(cartelle_xbox(&b), ["XboxGames", "Altri giochi"]);
        assert!(cartelle_xbox(b"RGB").is_empty() && cartelle_xbox(b"ABCD\x01\0\0\0a\0").is_empty());
    }

    #[test]
    fn gli_attributi_del_config() {
        let x = "<Game a=\"1\">\r\n <IdentityX Name=\"no\"/><Identity Publisher='CN=1' xName=\"no\"\n  Name = \"Studio.Gioco\" /><ShellVisuals DefaultDisplayName=\"Uno &amp; due\"/></Game>";
        assert_eq!(attributo(x, "Identity", "Name").as_deref(), Some("Studio.Gioco"));
        assert_eq!(attributo(x, "ShellVisuals", "DefaultDisplayName").as_deref(), Some("Uno & due"));
        assert_eq!(attributo(x, "ShellVisuals", "Name"), None);
        assert_eq!(attributo(x, "Executable", "Id"), None);
        assert_eq!(attributo("<Identity Name=", "Identity", "Name"), None);
        assert_eq!(attributo("<Identity Name=>", "Identity", "Name"), None);
        assert_eq!(attributo("<Identity Name=\"mai chiuso>", "Identity", "Name"), None);
    }

    #[test]
    fn i_comandi_di_disinstallazione() {
        let b = "\"C:\\ProgramData\\Battle.net\\Agent\\Blizzard Uninstaller.exe\" --lang=itIT --uid=s1 --displayname=\"StarCraft\"";
        assert_eq!(di_chi(b), Some((Negozio::Battlenet, "s1".into())));
        assert_eq!(di_chi("\"C:\\Program Files\\Common Files\\EAInstaller\\X\\Cleanup.exe\" uninstall_game"), Some((Negozio::Ea, String::new())));
        let r = "\"C:\\Program Files\\Rockstar Games\\Launcher\\Launcher.exe\" -enableFullMode -uninstall=gta5";
        assert_eq!(di_chi(r), Some((Negozio::Rockstar, "gta5".into())));
        let u = "\"C:\\Program Files\\Rockstar Games\\Launcher\\uninstall.exe\" -enableFullMode -uninstall=rdr2";
        assert_eq!(di_chi(u), Some((Negozio::Rockstar, "rdr2".into())));
        assert_eq!(di_chi("MsiExec.exe /X{1}"), None);
        assert_eq!(di_chi("\"C:\\Program Files (x86)\\Battle.net\\Battle.net.exe\""), None, "senza codice non e' un gioco");
    }

    #[test]
    fn yaml_di_riot() {
        let t = "locale_data:\n    available_locales:\nproduct_install_full_path: \"C:/Riot Games/League of Legends\"\nshortcut_name: \"League of Legends.lnk\"\n";
        assert_eq!(yaml(t, "product_install_full_path"), "C:/Riot Games/League of Legends");
        assert_eq!(yaml(t, "shortcut_name"), "League of Legends.lnk");
        assert_eq!(yaml(t, "product_install_root"), "");
    }
}
