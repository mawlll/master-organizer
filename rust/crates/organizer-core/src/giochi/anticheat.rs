// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quale anti-cheat ha un gioco: dai file nella sua cartella (le regole di SteamDB
//! FileDetectionRuleSets, MIT) e da un elenco di giochi (AreWeAntiCheatYet, MIT, in `anticheat.tsv`; quello di oggi
//! si scarica con [`aggiorna`], quando lo si chiede).
//! Se non si trova niente puo' esserci lo stesso: non si dice mai che un gioco non ne ha.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::base::{Errore, Esito};
use crate::rete::{self, Richiesta};
use crate::{ambiente, condiviso, t};

/// Quanto si scende nella cartella di un gioco, e quante voci si guardano al massimo: questi file stanno
/// in cima, e una cartella puo' averne centomila.
const LIVELLI: usize = 5;
const VOCI: usize = 40_000;

/// Il nome dell'anti-cheat a cui appartiene un file (o una cartella) con questo nome.
pub(super) fn da_nome(nome: &str, cartella: bool) -> Option<&'static str> {
    let n = nome.to_lowercase();
    if cartella {
        return Some(match n.as_str() {
            "easyanticheat" => "Easy Anti-Cheat",
            "battleye" => "BattlEye",
            "anticheatexpert" | "aceantibotclient" => "Anti-Cheat Expert (ACE)",
            "gameguard" => "nProtect GameGuard",
            "xigncode" => "XIGNCODE3",
            "punkbuster" => "PunkBuster",
            "fredaikisanticheat" => "Fredaikis Anti-Cheat",
            n if n.starts_with("easyanticheat") => "Easy Anti-Cheat",
            n if generico(n) => "Anti-cheat",
            _ => return None,
        });
    }
    Some(match n.as_str() {
        "easyanticheat_setup.exe" | "easyanticheat_eos_setup.exe" | "easyanticheat.dll" | "easyanticheat_x64.dll" | "eac_server64.dll"
        | "start_protected_game.exe" => "Easy Anti-Cheat",
        "beservice.exe" | "beservice_x64.exe" | "beclient.dll" | "beclient_x64.dll" => "BattlEye",
        "eaanticheat.installer.exe" | "eaanticheat.gameservicelauncher.exe" => "EA AntiCheat",
        "randgrid.sys" => "RICOCHET",
        "gameguard.des" => "nProtect GameGuard",
        "pnkbstra.exe" | "pbsvc.exe" | "pbsv.dll" => "PunkBuster",
        "equ8_conf.json" => "EQU8",
        "anybrainsdk.dll" => "AnyBrain",
        "blackcall.aes" | "blackcall64.aes" | "blackcat64.sys" => "Nexon Game Security",
        "neacsafe64.sys" | "neacsafe64_ex.sys" => "NetEase Anti-Cheat Expert",
        "nep2.dll" => "NetEase Yidun",
        "tp3helper.exe" => "TenProtect",
        "hoyokprotect.sys" | "mhyprot2.sys" | "mhyprot3.sys" => "HoYoProtect",
        n if n.starts_with("easyanticheat") => "Easy Anti-Cheat",
        n if n.starts_with("eaanticheat") => "EA AntiCheat",
        n if n.ends_with(".xem") => "XIGNCODE3",
        n if generico(n) && [".exe", ".dll", ".sys", ".msi"].iter().any(|e| n.ends_with(e)) => "Anti-cheat",
        _ => return None,
    })
}

/// Non si sa quale, ma lo dice lui.
fn generico(nome: &str) -> bool {
    ["anticheat", "anti-cheat", "anti_cheat"].iter().any(|p| nome.contains(p))
}

/// Cosa c'e' nella cartella del gioco. `fermato` si guarda a ogni cartella.
fn nella_cartella(cartella: &Path, fermato: &dyn Fn() -> bool) -> Vec<&'static str> {
    let mut trovati = Vec::new();
    let mut viste = 0;
    let mut giro = vec![cartella.to_path_buf()];
    // a livelli: i primi sono quelli che contano, il tetto taglia i piu' profondi
    for _ in 0..LIVELLI {
        let mut sotto = Vec::new();
        for d in giro {
            if fermato() {
                return trovati;
            }
            for v in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                viste += 1;
                if viste > VOCI {
                    return trovati;
                }
                // il tipo della voce, non quello a cui punta: un collegamento non si segue
                let Ok(tipo) = v.file_type() else { continue };
                let nome = v.file_name().to_string_lossy().into_owned();
                if let Some(a) = da_nome(&nome, tipo.is_dir())
                    && !trovati.contains(&a)
                {
                    trovati.push(a);
                }
                if tipo.is_dir() {
                    sotto.push(v.path());
                }
            }
        }
        giro = sotto;
    }
    trovati
}

/// Quello di Valve: lo dice anche la scheda del gioco su Steam.
pub const VAC: &str = "VAC";

/// Lavora con un driver di sistema (il «Kernel Level Anti-Cheat» delle pagine di Steam). Letto li' il 23/12/2026 per
/// i primi cinque; gli altri lo sono per come sono fatti, e molti dei loro file `.sys` si riconoscono qui sopra.
pub fn con_driver(nome: &str) -> bool {
    [
        "BattlEye", "Easy Anti-Cheat", "EA AntiCheat", "RICOCHET", "Anti-Cheat Expert (ACE)", "Vanguard", "nProtect GameGuard", "XIGNCODE3",
        "HoYoProtect", "NetEase Anti-Cheat Expert", "Nexon Game Security",
    ]
    .contains(&nome)
}

/// Per numero di Steam (chiave del nome e anti-cheat: due giochi possono avere lo stesso numero) e per nome.
type Elenco = (HashMap<u32, Vec<(String, String)>>, HashMap<String, String>);

/// Righe sbagliate dell'elenco: 480490 e' il Prey del 2017, che si gioca da soli; PunkBuster era in quello del 2006, che
/// si riconosce dai suoi file.
const SBAGLIATE: [&str; 1] = ["480490"];

/// Il nome senza maiuscole, spazi, segni e marchi: «Tom Clancy's The Division® 2» = «tomclancysthedivision2».
pub(super) fn chiave(nome: &str) -> String {
    nome.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Quello che c'e' nel programma.
fn elenco() -> &'static Elenco {
    static ELENCO: OnceLock<Elenco> = OnceLock::new();
    ELENCO.get_or_init(|| da_righe(include_str!("anticheat.tsv")))
}

fn da_righe(testo: &str) -> Elenco {
    let (mut per_id, mut per_nome) = (HashMap::new(), HashMap::new());
    for riga in testo.lines().filter(|r| !r.starts_with('#')) {
        let mut pezzi = riga.split('\t');
        let (Some(id), Some(nome), Some(quali)) = (pezzi.next(), pezzi.next(), pezzi.next()) else { continue };
        if SBAGLIATE.contains(&id) {
            continue;
        }
        if let Ok(id) = id.parse::<u32>() {
            per_id.entry(id).or_insert_with(Vec::new).push((chiave(nome), quali.to_string()));
        }
        per_nome.entry(chiave(nome)).or_insert_with(|| quali.to_string());
    }
    (per_id, per_nome)
}

fn cerca(elenco: &Elenco, nome: &str, steam: Option<u32>) -> Option<String> {
    let k = chiave(nome);
    if let Some(righe) = steam.and_then(|id| elenco.0.get(&id)) {
        let sua = righe.iter().find(|(n, _)| *n == k).map(|(_, quali)| quali.clone());
        // con un altro nome non si sa quale sia: valgono tutte
        return Some(sua.unwrap_or_else(|| righe.iter().map(|(_, quali)| quali.as_str()).collect::<Vec<_>>().join("|")));
    }
    elenco.1.get(&k).cloned()
}

/// Di quando e' l'elenco che sta nel programma: la data della sua prima riga.
fn del_programma() -> Option<SystemTime> {
    let (_, data) = include_str!("anticheat.tsv").lines().next()?.rsplit_once("Letto il ")?;
    let giorno = chrono::NaiveDate::parse_from_str(data.trim().trim_end_matches('.'), "%d/%m/%Y").ok()?;
    Some(giorno.and_hms_opt(0, 0, 0)?.and_utc().into())
}

const ONLINE: &str = "https://raw.githubusercontent.com/AreWeAntiCheatYet/AreWeAntiCheatYet/master/games.json";
/// Oggi sono piu' di mille: con molti meno e' un'altra cosa, o un file a meta'.
const ALMENO: usize = 300;

/// Quello di oggi, scritto come `anticheat.tsv`.
fn scaricato() -> PathBuf {
    ambiente::cartella_dati().join("anticheat.tsv")
}

/// Quando si e' scaricato.
pub(super) fn quando() -> Option<SystemTime> {
    std::fs::metadata(scaricato()).ok()?.modified().ok()
}

/// L'elenco scaricato, se c'e' e non e' piu' vecchio di quello del programma. Si rilegge solo quando il file cambia: serve per ogni gioco.
fn di_oggi() -> Option<Arc<Elenco>> {
    type Letto = (PathBuf, SystemTime, u64, Arc<Elenco>);
    static LETTO: Mutex<Option<Letto>> = Mutex::new(None);
    let f = scaricato();
    let m = std::fs::metadata(&f).ok()?;
    let (quando, byte) = (m.modified().ok()?, m.len());
    if del_programma().is_some_and(|x| quando < x) {
        return None;
    }
    let mut letto = LETTO.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((x, q, b, e)) = &*letto
        && (x, *q, *b) == (&f, quando, byte)
    {
        return Some(e.clone());
    }
    let e = Arc::new(da_righe(&std::fs::read_to_string(&f).ok()?));
    *letto = Some((f, quando, byte, e.clone()));
    Some(e)
}

/// Il nome che usiamo qui. `None`: e' di un sito di tornei, non del gioco.
fn nostro(nome: &str) -> Option<String> {
    let n = nome.trim();
    Some(match n.to_lowercase().as_str() {
        "" | "faceit" | "esea" | "esl wire" | "esportal" | "emac lab" => return None,
        "anti-cheat expert" => "Anti-Cheat Expert (ACE)".into(),
        "crackproof" => "CrackProof".into(),
        "ea anticheat" => "EA AntiCheat".into(),
        "mihoyo protect" => "HoYoProtect".into(),
        "punkbuster" => "PunkBuster".into(),
        "ricochet" => "RICOCHET".into(),
        "uncheater" => "UNCHEATER".into(),
        "valve anti-cheat" => VAC.into(),
        "unknown (custom)" | "custom (unknown)" => "?".into(),
        _ => super::gratis::pulito(n, 60, false).replace('|', "/"),
    })
}

/// Una riga di `anticheat.tsv`; `None` = di questo gioco non si sa niente.
fn riga(v: &Value) -> Option<String> {
    let nome = super::gratis::pulito(v.get("name")?.as_str()?, 200, false);
    let quali: Vec<String> = v.get("anticheats")?.as_array()?.iter().filter_map(Value::as_str).filter_map(nostro).take(6).collect();
    let id = v.pointer("/storeIds/steam").and_then(Value::as_str).filter(|x| x.parse::<u32>().is_ok()).unwrap_or_default();
    (!nome.is_empty() && !quali.is_empty()).then(|| format!("{id}\t{nome}\t{}", quali.join("|")))
}

/// Scarica l'elenco di oggi: da adesso vale prima di quello del programma.
pub fn aggiorna() -> Esito<()> {
    let r = Richiesta::get(ONLINE)
        .intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(30))
        .tetto(8 << 20);
    let dati = rete::scarica(&r).map_err(|e| Errore::valore(e.to_string()))?;
    let righe: Vec<String> = serde_json::from_slice::<Vec<Value>>(&dati).unwrap_or_default().iter().filter_map(riga).collect();
    if righe.len() < ALMENO {
        return Err(Errore::valore(t("La risposta del sito non si capisce.")));
    }
    std::fs::create_dir_all(ambiente::cartella_dati())?;
    Ok(condiviso::scrivi(&scaricato(), &righe.join("\n"))?)
}

/// Il nome di un anti-cheat del gioco stesso, che nell'elenco non ha un nome.
pub const PROPRIO: &str = crate::lingua::segna("anti-cheat del gioco");

/// Gli anti-cheat riconosciuti, senza ripetizioni. `steam` = l'id del gioco su Steam, se si sa; `cartella` =
/// quella del gioco, `None` se dentro puo' esserci anche altro (i suoi file non direbbero niente del gioco).
pub fn di(nome: &str, steam: Option<u32>, cartella: Option<&Path>, fermato: &dyn Fn() -> bool) -> Vec<String> {
    let mut out: Vec<String> = cartella.map(|c| nella_cartella(c, fermato)).unwrap_or_default().into_iter().map(str::to_string).collect();
    let noti = di_oggi().and_then(|e| cerca(&e, nome, steam)).or_else(|| cerca(elenco(), nome, steam)).unwrap_or_default();
    for n in noti.split('|').filter(|n| !n.is_empty()) {
        let n = if n == "?" { crate::t(PROPRIO) } else { n.to_string() };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

#[cfg(test)]
mod prove {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::prova::Prova;

    fn di_tutto(nome: &str, steam: Option<u32>, cartella: &Path) -> Vec<String> {
        di(nome, steam, Some(cartella), &|| false)
    }

    #[test]
    fn dai_file_della_cartella() {
        let p = Prova::nuova();
        p.file("Uno/Binaries/Win64/BattlEye/BEService_x64.exe", "");
        p.file("Uno/EasyAntiCheat/easyanticheat_eos_setup.EXE", "");
        p.file("Due/dati/x3.xem", "");
        p.file("Tre/gioco.exe", "");
        assert_eq!(di_tutto("Uno", None, &p.d.join("Uno")), ["Easy Anti-Cheat", "BattlEye"]);
        assert_eq!(di_tutto("Due", None, &p.d.join("Due")), ["XIGNCODE3"]);
        assert!(di_tutto("Un gioco mai sentito", None, &p.d.join("Tre")).is_empty());
        assert!(di_tutto("Uno", None, &p.d.join("non c'e'")).is_empty());
        // fermato: quello che si sa gia', senza leggere oltre
        assert!(di("Uno", None, Some(&p.d.join("Uno")), &|| true).is_empty());
    }

    #[test]
    fn dall_elenco_dei_giochi() {
        let p = Prova::nuova();
        assert_eq!(di_tutto("altro nome", Some(730), &p.d), ["VAC"], "per id di Steam");
        assert_eq!(di_tutto("VALORANT™", None, &p.d), ["Vanguard"], "per nome, senza i segni");
        let (per_id, per_nome) = elenco();
        assert!(per_id.len() > 500 && per_nome.len() > 1000);
        assert!(!per_nome.contains_key(""));
        // con un id di Steam che non c'e' vale il nome
        assert_eq!(di_tutto("Valorant", Some(1), &p.d), ["Vanguard"]);
        assert!(con_driver("Vanguard") && !con_driver(VAC));
        // due giochi con lo stesso numero di Steam: vale quello con quel nome, o tutti e due
        assert_eq!(di_tutto("Predecessor", Some(961_200), &p.d), ["Easy Anti-Cheat"]);
        assert_eq!(di_tutto("Phantasy Star Online 2 New Genesis", Some(1_056_640), &p.d), ["XIGNCODE3"]);
        assert!(di_tutto("altro nome", Some(1_056_640), &p.d).len() > 1);
        // quello di oggi si gioca da soli
        assert!(di_tutto("Prey", Some(480_490), &p.d).is_empty());
    }

    /// Scaricato prima che uscisse questa versione del programma: vale quello del programma.
    #[test]
    fn un_elenco_piu_vecchio_del_programma_non_vale() {
        let _p = Prova::nuova();
        std::fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        std::fs::write(scaricato(), "730\tCounter-Strike 2\tInventato").unwrap();
        assert_eq!(di("x", Some(730), None, &|| false), ["Inventato"]);
        let vecchio = del_programma().unwrap() - Duration::from_secs(86_400);
        std::fs::File::options().write(true).open(scaricato()).unwrap().set_modified(vecchio).unwrap();
        assert_eq!(di("x", Some(730), None, &|| false), ["VAC"]);
    }

    #[test]
    fn i_nomi_dell_elenco_di_oggi() {
        let di = |x: &str| riga(&serde_json::from_str(x).unwrap());
        let gioco = |quali: &str| di(&format!(r#"{{"name":"Uno\tdue","anticheats":[{quali}],"storeIds":{{"steam":"5"}}}}"#));
        assert_eq!(gioco(r#""EA anticheat","Un|altro","#.trim_end_matches(',')).unwrap(), "5\tUnodue\tEA AntiCheat|Un/altro");
        assert_eq!(gioco(r#""Unknown (Custom)""#).unwrap(), "5\tUnodue\t?");
        assert_eq!((gioco(r#""FACEIT""#), gioco("")), (None, None));
        assert_eq!(di(r#"{"name":"Uno","anticheats":["BattlEye"],"storeIds":{"steam":"5\n6"}}"#).unwrap(), "\tUno\tBattlEye");
        assert_eq!(di(r#"{"name":"Uno"}"#), None);
    }
}
