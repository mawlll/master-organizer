// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Dota 2, dai file installati: oggetti (`items.txt`), schede del negozio (`shops.txt`), nomi e icone dal VPK; build da
//! `itembuilds/` (quelle di Valve), dalle guide dell'account e del Workshop. Quale guida ha scelto il giocatore per ogni
//! eroe sta in `userdata/<account>/570/remote/cfg/herobuilds.cfg`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use crate::giochi::{registro, steam, vdf};
use crate::remoto::protocollo::{BuildEroe, CategoriaNegozio, FaseBuild, OggettoBuild, OggettoNegozio, PaginaNegozio, PassoAbilita};

use super::{leggi_file, nome_interno, pulito};

#[path = "negozio_vpk.rs"]
pub(super) mod vpk;

const APP: &str = "570";
const GUIDA: u64 = 512 * 1024;
const SCELTE: u64 = 1024 * 1024;

/// (id della scheda, numero del nome `DOTA_Shop_Category_N`, scheda grande). Nell'ordine del negozio.
const SCHEDE: [(&str, u8, &str); 11] = [
    ("consumables", 0, "Basics"),
    ("attributes", 1, "Basics"),
    ("weapons_armor", 2, "Basics"),
    ("misc", 3, "Basics"),
    ("secretshop", 12, "Basics"),
    ("basics", 4, "Upgrades"),
    ("support", 5, "Upgrades"),
    ("magics", 6, "Upgrades"),
    ("defense", 8, "Upgrades"),
    ("weapons", 7, "Upgrades"),
    ("artifacts", 9, "Upgrades"),
];

/// La lingua del telefono come la chiama Dota. Da un elenco chiuso: finisce in un percorso.
fn lingua_di(l: &str) -> &'static str {
    let l = l.to_ascii_lowercase().replace('_', "-");
    if l.starts_with("zh-tw") || l.starts_with("zh-hk") || l.starts_with("zh-hant") {
        return "tchinese";
    }
    if l.starts_with("pt-br") {
        return "brazilian";
    }
    if l.starts_with("es-") && !l.starts_with("es-es") {
        return "latam";
    }
    match l.split('-').next().unwrap_or_default() {
        "it" => "italian",
        "de" => "german",
        "fr" => "french",
        "es" => "spanish",
        "pt" => "portuguese",
        "ru" => "russian",
        "pl" => "polish",
        "nl" => "dutch",
        "sv" => "swedish",
        "da" => "danish",
        "fi" => "finnish",
        "nb" | "no" => "norwegian",
        "cs" => "czech",
        "hu" => "hungarian",
        "ro" => "romanian",
        "bg" => "bulgarian",
        "el" => "greek",
        "uk" => "ukrainian",
        "tr" => "turkish",
        "th" => "thai",
        "vi" => "vietnamese",
        "ko" => "koreana",
        "ja" => "japanese",
        "zh" => "schinese",
        _ => "english",
    }
}

/// Dove sta Dota: `.../dota 2 beta/game/dota`, nella libreria di Steam che ce l'ha.
fn cartella(librerie: &[PathBuf]) -> Option<PathBuf> {
    librerie.iter().find_map(|l| {
        let m = vdf::leggi(&l.join("steamapps").join(format!("appmanifest_{APP}.acf")))?;
        let dir = steam::nome_solo(m.di("AppState")?.testo("installdir"))?.to_string();
        Some(l.join("steamapps").join("common").join(dir).join("game").join("dota")).filter(|d| d.join("pak01_dir.vpk").is_file())
    })
}

/// Cambia quando il gioco si aggiorna.
type Segno = (PathBuf, u64, Option<SystemTime>);

fn segno(dota: &Path) -> Option<Segno> {
    let p = dota.join("pak01_dir.vpk");
    let m = std::fs::metadata(&p).ok()?;
    Some((p, m.len(), m.modified().ok()))
}

struct Archivio {
    segno: Segno,
    vpk: vpk::Vpk,
}

static ARCHIVIO: Mutex<Option<Arc<Archivio>>> = Mutex::new(None);

fn archivio(dota: &Path) -> Option<Arc<Archivio>> {
    let segno = segno(dota)?;
    // il lucchetto resta preso mentre si legge: due telefoni insieme non fanno il lavoro due volte
    let mut tenuto = ARCHIVIO.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(a) = tenuto.as_ref().filter(|a| a.segno == segno) {
        return Some(a.clone());
    }
    let serve = |n: &str| {
        n == "scripts/shops.txt"
            || n == "scripts/npc/items.txt"
            || n.starts_with("resource/localization/abilities_")
            || n.starts_with("resource/localization/dota_")
            || (n.starts_with("panorama/images/items/") && n.ends_with("_png.vtex_c"))
    };
    let vpk = vpk::Vpk::apri(&segno.0, &serve)?;
    let a = Arc::new(Archivio { segno, vpk });
    *tenuto = Some(a.clone());
    Some(a)
}

struct Dati {
    segno: Segno,
    lingua: &'static str,
    versione: String,
    categorie: Vec<CategoriaNegozio>,
    negozio: Vec<OggettoNegozio>,
    /// tutti gli oggetti, anche quelli fuori dal negozio e le ricette
    oggetti: HashMap<String, OggettoBuild>,
    /// nomi delle abilita' e delle fasi, per chiave in minuscolo
    frasi: HashMap<String, String>,
}

static DATI: Mutex<Option<Arc<Dati>>> = Mutex::new(None);

fn testo_vpk(a: &Archivio, nome: &str) -> Option<vdf::Valore> {
    Some(vdf::analizza(&String::from_utf8_lossy(&a.vpk.leggi(nome)?)))
}

/// Le frasi che servono, in inglese e poi nella lingua chiesta sopra.
fn frasi(a: &Archivio, lingua: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for l in ["english", lingua] {
        for file in ["abilities", "dota"] {
            let Some(v) = testo_vpk(a, &format!("resource/localization/{file}_{l}.txt")) else { continue };
            for (k, x) in v.di("lang").and_then(|v| v.di("Tokens")).map(vdf::Valore::voci).unwrap_or_default() {
                let k = k.to_ascii_lowercase();
                if let vdf::Valore::Testo(t) = x
                    && t.len() <= 200
                    && (k.starts_with("dota_tooltip_ability_") || k.starts_with("dota_item_build_") || k.starts_with("dota_shop_category_"))
                {
                    let t = pulito(t, 80);
                    if !t.is_empty() {
                        out.insert(k, t);
                    }
                }
            }
        }
        if lingua == "english" {
            break;
        }
    }
    out
}

fn costruisci(a: &Archivio, dota: &Path, lingua: &'static str) -> Option<Dati> {
    let negozi = testo_vpk(a, "scripts/shops.txt")?;
    let negozi = negozi.di("dota_shops")?;
    let oggetti_txt = testo_vpk(a, "scripts/npc/items.txt")?;
    let tutti: HashMap<String, &vdf::Valore> = oggetti_txt
        .di("DOTAAbilities")?
        .voci()
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .filter(|(k, _)| k.starts_with("item_") && nome_interno(k))
        .collect();
    let frasi = frasi(a, lingua);
    let nome_di = |id: &str| {
        frasi.get(&format!("dota_tooltip_ability_{id}")).cloned().unwrap_or_else(|| id.trim_start_matches("item_").replace('_', " "))
    };
    let costo_di = |v: &vdf::Valore| v.testo("ItemCost").trim().parse::<u32>().unwrap_or(0);
    // di cosa e' fatto: lo dice la ricetta (la prima delle sue varianti)
    let mut componenti: HashMap<String, Vec<String>> = HashMap::new();
    let mut oggetti: HashMap<String, OggettoBuild> = HashMap::with_capacity(tutti.len());
    for (id, v) in &tutti {
        let ricetta = v.testo("ItemRecipe").trim() == "1";
        let risultato = v.testo("ItemResult").to_ascii_lowercase();
        let nome = if ricetta && tutti.contains_key(&risultato) { nome_di(&risultato) } else { nome_di(id) };
        if ricetta
            && let Some((_, vdf::Valore::Testo(pezzi))) = v.di("ItemRequirements").and_then(|r| r.voci().first())
        {
            // il «*» in coda segna un pezzo che si puo' rivendere: non e' parte del nome
            let pezzi = pezzi.split(';').map(|p| p.trim().trim_end_matches('*').to_ascii_lowercase()).filter(|p| tutti.contains_key(p)).take(16).collect();
            componenti.insert(risultato, pezzi);
        }
        oggetti.insert(id.clone(), OggettoBuild { id: id.clone(), nome, costo: costo_di(v), ricetta });
    }
    let mut negozio: Vec<OggettoNegozio> = Vec::new();
    let mut dove: HashMap<String, usize> = HashMap::new();
    let mut categorie = Vec::new();
    for (scheda, numero, grande) in SCHEDE {
        let mut dentro = false;
        for (k, v) in negozi.di(scheda).map(vdf::Valore::voci).unwrap_or_default() {
            let vdf::Valore::Testo(id) = v else { continue };
            let id = id.to_ascii_lowercase();
            let Some(o) = oggetti.get(&id).filter(|_| k.eq_ignore_ascii_case("item")) else { continue };
            if tutti.get(&id).is_some_and(|v| v.testo("ItemPurchasable").trim() == "0") || negozio.len() >= 1000 {
                continue;
            }
            let i = *dove.entry(id.clone()).or_insert_with(|| {
                negozio.push(OggettoNegozio {
                    id: id.clone(),
                    nome: o.nome.clone(),
                    costo: o.costo,
                    componenti: componenti.get(&id).cloned().unwrap_or_default(),
                    categorie: Vec::new(),
                    ..OggettoNegozio::default()
                });
                negozio.len() - 1
            });
            if let Some(o) = negozio.get_mut(i)
                && !o.categorie.iter().any(|c| c == scheda)
            {
                o.categorie.push(scheda.into());
                dentro = true;
            }
        }
        if dentro {
            categorie.push(CategoriaNegozio {
                id: scheda.into(),
                nome: frasi.get(&format!("dota_shop_category_{numero}")).cloned().unwrap_or_else(|| scheda.replace('_', " ")),
                gruppo: frasi.get(&format!("dota_shop_category_{}", grande.to_ascii_lowercase())).cloned().unwrap_or_else(|| grande.into()),
            });
        }
    }
    if negozio.is_empty() {
        return None;
    }
    // `steam.inf`: ClientVersion=7052; se manca vale il peso dell'archivio
    let versione = leggi_file(&dota.join("steam.inf"), 64 * 1024)
        .and_then(|b| String::from_utf8_lossy(&b).lines().find_map(|r| r.trim().strip_prefix("ClientVersion=").map(|v| pulito(v, 20))))
        .unwrap_or_else(|| a.segno.1.to_string());
    Some(Dati { segno: a.segno.clone(), lingua, versione, categorie, negozio, oggetti, frasi })
}

fn dati(dota: &Path, lingua: &str) -> Option<Arc<Dati>> {
    let lingua = lingua_di(lingua);
    let a = archivio(dota)?;
    let mut tenuto = DATI.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(d) = tenuto.as_ref().filter(|d| d.segno == a.segno && d.lingua == lingua) {
        return Some(d.clone());
    }
    let d = Arc::new(costruisci(&a, dota, lingua)?);
    *tenuto = Some(d.clone());
    Some(d)
}

fn trovata() -> Option<PathBuf> {
    cartella(&steam::cartelle(&*registro::registro()).1)
}

pub(super) fn catalogo(lingua: &str, da: u32) -> Option<PaginaNegozio> {
    let d = dati(&trovata()?, lingua)?;
    Some(super::pagina(d.versione.clone(), d.categorie.clone(), &d.negozio, da))
}

pub(super) fn icone() -> super::Icone {
    let a = trovata().and_then(|d| archivio(&d));
    Box::new(move |id| png(&a.as_ref()?.vpk, id))
}

/// L'icona di un oggetto come PNG.
pub(super) fn png(v: &vpk::Vpk, id: &str) -> Option<Vec<u8>> {
    let corto = id.strip_prefix("item_")?;
    // le ricette hanno tutte la stessa immagine
    let corto = if corto.starts_with("recipe_") { "recipe" } else { corto };
    let (largo, alto, rgba) = vpk::immagine(&v.leggi(&format!("panorama/images/items/{corto}_png.vtex_c"))?)?;
    let mut out = std::io::Cursor::new(Vec::new());
    let immagine = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(largo, alto, rgba)?);
    // senza trasparenza pesa un quarto in meno
    let immagine = if immagine.to_rgba8().pixels().all(|p| p.0[3] == 255) { image::DynamicImage::ImageRgb8(immagine.to_rgb8()) } else { immagine };
    immagine.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

// --- la guida scelta --------------------------------------------------------------------------------------------

/// `herobuilds.cfg`: KeyValues binario («VBKV», CRC32 del resto, poi tipo + nome + valore).
fn vbkv(d: &[u8]) -> Option<vdf::Valore> {
    let resto = d.strip_prefix(b"VBKV")?;
    let (crc, resto) = resto.split_at_checked(4)?;
    if u32::from_le_bytes(crc.try_into().ok()?) != crc32fast::hash(resto) {
        return None;
    }
    let mut r = resto;
    Some(vdf::Valore::Gruppo(gruppo_binario(&mut r, 0)?))
}

fn gruppo_binario(r: &mut &[u8], livello: u8) -> Option<Vec<(String, vdf::Valore)>> {
    fn testo(r: &mut &[u8]) -> Option<String> {
        let fine = r.iter().position(|b| *b == 0)?;
        let t = String::from_utf8_lossy(r.get(..fine)?).into_owned();
        *r = r.get(fine + 1..)?;
        Some(t)
    }
    let mut out = Vec::new();
    while let Some((&tipo, dopo)) = r.split_first() {
        *r = dopo;
        if tipo == 8 || tipo == 11 {
            break;
        }
        let nome = testo(r)?;
        let valore = match tipo {
            0 if livello < 16 => vdf::Valore::Gruppo(gruppo_binario(r, livello + 1)?),
            1 => vdf::Valore::Testo(testo(r)?),
            // numeri, colori e puntatori: qui non servono
            2..=4 | 6 => {
                *r = r.get(4..)?;
                continue;
            }
            7 | 10 => {
                *r = r.get(8..)?;
                continue;
            }
            _ => return None,
        };
        out.push((nome, valore));
    }
    Some(out)
}

/// La scelta per `eroe` nell'account usato per ultimo, e la sua cartella `remote`. Il nome dell'account non esce da qui.
fn scelta(radici: &[PathBuf], eroe: &str) -> Option<(String, PathBuf)> {
    /// l'ultima lettura buona: se il gioco lo sta riscrivendo il controllo non torna
    static BUONA: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
    let mut file: Vec<(SystemTime, PathBuf)> = Vec::new();
    for radice in radici {
        for utente in std::fs::read_dir(radice.join("userdata")).into_iter().flatten().flatten().take(64) {
            let remote = utente.path().join(APP).join("remote");
            if let Ok(t) = std::fs::metadata(remote.join("cfg").join("herobuilds.cfg")).and_then(|m| m.modified()) {
                file.push((t, remote));
            }
        }
    }
    let remote = file.into_iter().max_by_key(|x| x.0)?.1;
    let p = remote.join("cfg").join("herobuilds.cfg");
    let tutte = leggi_file(&p, SCELTE).and_then(|b| vbkv(&b));
    let mut buone = BUONA.lock().unwrap_or_else(PoisonError::into_inner);
    let chiave = p.join(eroe);
    if let Some(t) = &tutte {
        match t.di("HeroBuildConfig").and_then(|v| v.di("HeroBuilds")).map(|v| v.testo(eroe)).filter(|s| !s.is_empty() && s.len() <= 200) {
            Some(s) => buone.insert(chiave.clone(), s.to_string()),
            None => buone.remove(&chiave),
        };
    }
    buone.get(&chiave).map(|s| (s.clone(), remote))
}

fn guida(p: &Path, radice: &str) -> Option<vdf::Valore> {
    let testo = String::from_utf8_lossy(&leggi_file(p, GUIDA)?).into_owned();
    // uno dei file di Valve ha per radice il suo percorso («itembuilds/default_naga_siren.txt»)
    let v = vdf::analizza(&testo);
    v.voci().iter().find(|(k, _)| k.to_ascii_lowercase().starts_with(radice)).map(|(_, x)| x.clone())
}

/// La guida scelta, se sta in un file: (origine, guida). Il percorso scritto in `herobuilds.cfg` non esce dalla sua cartella.
fn guida_scelta(s: &str, remote: &Path, librerie: &[PathBuf]) -> Option<(&'static str, vdf::Valore)> {
    let (tipo, cosa) = s.split_once(':')?;
    let cosa = cosa.trim();
    match tipo.trim() {
        "cloud" => {
            let file = steam::nome_solo(cosa.strip_prefix("guides/")?).filter(|f| f.ends_with(".build"))?;
            Some(("cloud", guida(&remote.join("guides").join(file), "guidedata")?))
        }
        "workshop" => {
            if cosa.is_empty() || cosa.len() > 20 || !cosa.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            librerie.iter().find_map(|l| {
                let dir = l.join("steamapps").join("workshop").join("content").join(APP).join(cosa);
                let mut file: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().take(16).map(|f| f.path()).collect();
                file.retain(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin") || e.eq_ignore_ascii_case("build")));
                file.sort();
                file.iter().rev().find_map(|f| guida(f, "guidedata")).map(|g| ("workshop", g))
            })
        }
        _ => None,
    }
}

/// Le fasi, con gli oggetti che si riconoscono: nei file di Valve ci sono nomi vecchi e maiuscole a caso.
fn fasi(g: &vdf::Valore, d: &Dati) -> Vec<FaseBuild> {
    let dove = g.di("ItemBuild").unwrap_or(g).di("Items");
    let mut rimasti = 150;
    let mut out = Vec::new();
    for (nome, v) in dove.map(vdf::Valore::voci).unwrap_or_default() {
        let nome = match nome.strip_prefix('#') {
            Some(k) => d.frasi.get(&k.to_ascii_lowercase()).cloned().unwrap_or_default(),
            None => pulito(nome, 60),
        };
        let oggetti: Vec<OggettoBuild> = v
            .voci()
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("item"))
            .filter_map(|(_, x)| match x {
                vdf::Valore::Testo(id) => d.oggetti.get(&id.to_ascii_lowercase()).cloned(),
                vdf::Valore::Gruppo(_) => None,
            })
            .take(rimasti.min(40))
            .collect();
        rimasti -= oggetti.len();
        if !oggetti.is_empty() && out.len() < 12 {
            out.push(FaseBuild { nome, oggetti });
        }
    }
    out
}

fn abilita(g: &vdf::Valore, d: &Dati) -> Vec<PassoAbilita> {
    let ordine = g.di("AbilityBuild").and_then(|v| v.di("AbilityOrder"));
    let mut out: Vec<PassoAbilita> = ordine
        .map(vdf::Valore::voci)
        .unwrap_or_default()
        .iter()
        .filter_map(|(k, v)| {
            let livello = k.parse::<u32>().ok().filter(|n| (1..=30).contains(n))?;
            let vdf::Valore::Testo(id) = v else { return None };
            let id = id.to_ascii_lowercase();
            if id.starts_with("special_bonus") {
                return Some(PassoAbilita { livello, nome: String::new(), talento: true });
            }
            let nome = d.frasi.get(&format!("dota_tooltip_ability_{id}"))?.clone();
            Some(PassoAbilita { livello, nome, talento: false })
        })
        .collect();
    out.sort_by_key(|p| p.livello);
    out.dedup_by_key(|p| p.livello);
    out
}

pub(super) fn build(eroe: &str, lingua: &str) -> Option<BuildEroe> {
    let (radici, librerie) = steam::cartelle(&*registro::registro());
    let dota = cartella(&librerie)?;
    let d = dati(&dota, lingua)?;
    let mut out = BuildEroe { stato: "dati".into(), eroe: eroe.into(), origine: "base".into(), ..BuildEroe::default() };
    let mut scelta_letta = None;
    if let Some((s, remote)) = scelta(&radici, eroe) {
        out.plus = s.starts_with("plus:");
        if s.starts_with("cloud:") || s.starts_with("workshop:") {
            scelta_letta = guida_scelta(&s, &remote, &librerie).filter(|(_, g)| !fasi(g, &d).is_empty());
            out.mancata = scelta_letta.is_none();
        }
    }
    if let Some((origine, g)) = scelta_letta {
        out.origine = origine.into();
        out.titolo = pulito(g.testo("Title"), 80);
        out.versione_gioco = pulito(g.testo("GameplayVersion"), 16);
        out.fasi = fasi(&g, &d);
        out.abilita = abilita(&g, &d);
    } else {
        let g = guida(&dota.join("itembuilds").join(format!("default_{eroe}.txt")), "itembuilds")?;
        out.fasi = fasi(&g, &d);
        out.abilita = abilita(&g, &d);
    }
    (!out.fasi.is_empty()).then_some(out)
}
