// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! League of Legends: solo il catalogo, dal Data Dragon ufficiale di Riot (senza chiave). Si scarica quando il telefono
//! lo chiede e resta in `negozio_lol/` nella cartella dei dati; la versione si ricontrolla al massimo una volta al
//! giorno, e senza rete vale la copia. Niente client di Riot (LCU). Qui anche l'elenco dei campioni; le build sono i
//! file di `negozio_lol_build.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use crate::remoto::protocollo::{CategoriaNegozio, OggettoNegozio, PaginaNegozio};
use crate::rete::{self, ErroreRete, Richiesta, Rimandi};
use crate::{ambiente, condiviso};

use super::{leggi_file, pulito};

const SITO: &str = "https://ddragon.leagueoflegends.com";
/// Il testo che Riot chiede a chi usa i suoi dati (developer.riotgames.com/policies/general).
pub(super) const AVVISO: &str = "Organizer isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.";
const CATALOGO: usize = 6 * 1024 * 1024;
const ICONA: usize = 200 * 1024;
const CAMPIONI: usize = 2 * 1024 * 1024;
/// Un'immagine piu' grande di cosi' non sta in un messaggio (in base64): si rimpicciolisce.
pub(super) const IN_UN_MESSAGGIO: usize = 42_000;
const GIORNO: Duration = Duration::from_secs(24 * 3600);
/// Dopo un aggiornamento fallito, avendo una copia, per un po' non si ritenta: ogni richiesta aspetterebbe la rete.
const RIPROVA: Duration = Duration::from_secs(5 * 60);

/// Le sezioni del negozio e le etichette di Riot che ci stanno dentro (`tree` di item.json).
const SEZIONI: [(&str, &[&str]); 6] = [
    ("start", &["LANE", "JUNGLE"]),
    ("tools", &["GOLDPER", "CONSUMABLE", "VISION"]),
    ("defense", &["HEALTH", "SPELLBLOCK", "ARMOR", "HEALTHREGEN"]),
    ("attack", &["ATTACKSPEED", "CRITICALSTRIKE", "DAMAGE", "LIFESTEAL"]),
    ("magic", &["MANA", "SPELLDAMAGE", "COOLDOWNREDUCTION", "MANAREGEN"]),
    ("movement", &["BOOTS", "NONBOOTSMOVEMENT"]),
];

/// Due telefoni insieme non scaricano la stessa cosa due volte.
static UNO: Mutex<()> = Mutex::new(());

/// La lingua del telefono come la chiama Data Dragon. Da un elenco chiuso: finisce in un indirizzo e in un nome di file.
fn lingua_di(l: &str) -> &'static str {
    let l = l.to_ascii_lowercase().replace('_', "-");
    if l.starts_with("zh-tw") || l.starts_with("zh-hk") || l.starts_with("zh-hant") {
        return "zh_TW";
    }
    if l.starts_with("es-") && !l.starts_with("es-es") {
        return "es_MX";
    }
    match l.split('-').next().unwrap_or_default() {
        "it" => "it_IT",
        "de" => "de_DE",
        "fr" => "fr_FR",
        "es" => "es_ES",
        "pt" => "pt_BR",
        "ru" => "ru_RU",
        "pl" => "pl_PL",
        "cs" => "cs_CZ",
        "el" => "el_GR",
        "ro" => "ro_RO",
        "hu" => "hu_HU",
        "tr" => "tr_TR",
        "th" => "th_TH",
        "vi" => "vi_VN",
        "id" => "id_ID",
        "ar" => "ar_AE",
        "ja" => "ja_JP",
        "ko" => "ko_KR",
        "zh" => "zh_CN",
        _ => "en_US",
    }
}

fn cartella() -> PathBuf {
    ambiente::cartella_dati().join("negozio_lol")
}

fn scarica(indirizzo: &str, tetto: usize) -> Result<Vec<u8>, ErroreRete> {
    let r = Richiesta::get(indirizzo).tempo(Duration::from_secs(10)).tetto(tetto).rimandi(Rimandi::Nessuno);
    rete::scarica(&r)
}

/// «16.24.1»: entra in percorsi e indirizzi, quindi solo cifre e punti.
fn versione_buona(v: &str) -> bool {
    v.len() <= 20 && v.split('.').count() >= 2 && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn salva(p: &std::path::Path, dati: &[u8]) {
    let Some(c) = p.parent() else { return };
    let parziale = p.with_extension("parziale");
    if std::fs::create_dir_all(c).is_ok() && std::fs::write(&parziale, dati).is_ok() {
        let _ = std::fs::rename(&parziale, p);
    }
}

/// Il file c'e' ed e' stato scritto da meno di `quanto`.
fn recente(f: &std::path::Path, quanto: Duration) -> bool {
    std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e < quanto)
}

/// L'ultima versione: quella scritta se ha meno di un giorno, o se quella nuova non si riesce ad avere. Una nuova
/// prende il posto della copia solo quando il suo catalogo (in inglese) e' scaricato: prima la copia non si tocca.
fn versione() -> Option<String> {
    let f = cartella().join("versione.txt");
    let tenuta = std::fs::read_to_string(&f).ok().map(|v| v.trim().to_string()).filter(|v| versione_buona(v));
    let tentato = cartella().join("tentativo");
    if tenuta.is_some() && (recente(&f, GIORNO) || recente(&tentato, RIPROVA)) {
        return tenuta;
    }
    let nuova = scarica(&format!("{SITO}/api/versions.json"), 512 * 1024)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
        .and_then(|v| v.into_iter().find(|v| versione_buona(v)))
        .filter(|v| tenuta.as_ref().is_none_or(|t| t == v) || letti(v, "en_US").is_some());
    match nuova {
        Some(v) => {
            let _ = condiviso::scrivi(&f, &v).or_else(|_| std::fs::create_dir_all(cartella()).and_then(|()| condiviso::scrivi(&f, &v)));
            // le copie delle versioni passate sono solo nostre: si buttano
            for c in std::fs::read_dir(cartella()).into_iter().flatten().flatten() {
                let n = c.file_name().to_string_lossy().into_owned();
                if n != v && versione_buona(&n) {
                    let _ = std::fs::remove_dir_all(c.path());
                }
            }
            Some(v)
        }
        None => {
            if tenuta.is_some() {
                salva(&tentato, b"");
            }
            tenuta
        }
    }
}

fn oggetti(json: &[u8]) -> Option<Vec<OggettoNegozio>> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let si = |x: &Value, dove: &str| x.pointer(dove).and_then(Value::as_bool);
    let testi = |x: &Value, dove: &str| x.get(dove).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    let mut tutti: Vec<(u32, OggettoNegozio)> = v
        .get("data")?
        .as_object()?
        .iter()
        .filter_map(|(id, x)| {
            // sopra le cinque cifre sono le copie dei modi di gioco speciali
            let n = id.parse::<u32>().ok().filter(|n| *n < 100_000)?;
            let buono = si(x, "/maps/11") == Some(true)
                && si(x, "/gold/purchasable") == Some(true)
                && si(x, "/inStore") != Some(false)
                && si(x, "/hideFromAll") != Some(true)
                && x.get("requiredChampion").is_none()
                && x.get("requiredAlly").is_none();
            let nome = pulito(x.get("name")?.as_str()?, 80);
            if !buono || nome.is_empty() {
                return None;
            }
            let etichette: Vec<String> = testi(x, "tags").iter().map(|t| t.to_ascii_uppercase()).collect();
            let mut categorie: Vec<String> =
                SEZIONI.iter().filter(|(_, e)| e.iter().any(|e| etichette.iter().any(|x| x == e))).map(|(s, _)| (*s).to_string()).collect();
            if categorie.is_empty() {
                categorie.push("other".into());
            }
            let costo = x.pointer("/gold/total").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
            Some((n, OggettoNegozio { id: id.clone(), nome, costo, componenti: testi(x, "from"), categorie, ..OggettoNegozio::default() }))
        })
        .collect();
    tutti.sort_by_key(|x| x.0);
    // lo stesso nome due volte: vale il numero piu' basso
    let mut visti: HashMap<String, ()> = HashMap::new();
    tutti.retain(|x| visti.insert(x.1.nome.clone(), ()).is_none());
    let presenti: std::collections::HashSet<String> = tutti.iter().map(|x| x.1.id.clone()).collect();
    let mut out: Vec<OggettoNegozio> = tutti.into_iter().map(|x| x.1).take(1000).collect();
    for o in &mut out {
        o.componenti.retain(|c| presenti.contains(c));
        o.componenti.truncate(16);
    }
    out.sort_by_key(|o| o.costo);
    (!out.is_empty()).then_some(out)
}

fn letti(versione: &str, lingua: &str) -> Option<Vec<OggettoNegozio>> {
    let f = cartella().join(versione).join(format!("item_{lingua}.json"));
    if let Some(o) = leggi_file(&f, CATALOGO as u64).and_then(|b| oggetti(&b)) {
        return Some(o);
    }
    let b = scarica(&format!("{SITO}/cdn/{versione}/data/{lingua}/item.json"), CATALOGO).ok()?;
    let o = oggetti(&b)?;
    salva(&f, &b);
    Some(o)
}

pub(super) fn catalogo(lingua: &str, da: u32) -> Option<PaginaNegozio> {
    let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
    let v = versione()?;
    let lingua = lingua_di(lingua);
    let oggetti = letti(&v, lingua).or_else(|| (lingua != "en_US").then(|| letti(&v, "en_US")).flatten())?;
    let categorie = SEZIONI
        .iter()
        .map(|(s, _)| *s)
        .chain(["other"])
        .filter(|s| oggetti.iter().any(|o| o.categorie.iter().any(|c| c == s)))
        .map(|s| CategoriaNegozio { id: s.into(), ..CategoriaNegozio::default() })
        .collect();
    let mut p = super::pagina(v, categorie, &oggetti, da);
    p.avviso = AVVISO.into();
    Some(p)
}

/// Da un numero di oggetto a nome e prezzo, **tutti** gli oggetti del file (anche quelli solo di ARAM, che nel
/// negozio della Landa non ci sono).
pub(super) fn nomi_oggetti(lingua: &str) -> Option<HashMap<u32, (String, u32)>> {
    let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
    let v = versione()?;
    // `letti` lo scarica, se la copia non c'e'
    let lingua = [lingua_di(lingua), "en_US"].into_iter().find(|l| letti(&v, l).is_some())?;
    let f = cartella().join(&v).join(format!("item_{lingua}.json"));
    let j: Value = serde_json::from_slice(&leggi_file(&f, CATALOGO as u64)?).ok()?;
    let voci = j.get("data")?.as_object()?.iter().filter_map(|(id, x)| {
        let n = id.parse::<u32>().ok()?;
        let nome = pulito(x.get("name")?.as_str()?, 80);
        let costo = x.pointer("/gold/total").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
        (!nome.is_empty()).then_some((n, (nome, costo)))
    });
    Some(voci.collect())
}

/// Un campione di Data Dragon: numero, nome interno (quello dell'immagine) e nome.
struct Campione {
    numero: u32,
    interno: String,
    nome: String,
}

fn campioni_di(json: &[u8]) -> Option<Vec<Campione>> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let out: Vec<Campione> = v
        .get("data")?
        .as_object()?
        .values()
        .filter_map(|x| {
            let numero = x.get("key")?.as_str()?.parse::<u32>().ok().filter(|n| *n < 100_000)?;
            // entra nell'indirizzo dell'immagine: solo lettere e cifre
            let interno = x.get("id")?.as_str()?;
            let buono = !interno.is_empty() && interno.len() <= 40 && interno.bytes().all(|b| b.is_ascii_alphanumeric());
            let nome = pulito(x.get("name")?.as_str()?, 60);
            (buono && !nome.is_empty()).then(|| Campione { numero, interno: interno.to_string(), nome })
        })
        .take(1000)
        .collect();
    (!out.is_empty()).then_some(out)
}

fn campioni_letti(versione: &str, lingua: &str) -> Option<Vec<Campione>> {
    let f = cartella().join(versione).join(format!("champion_{lingua}.json"));
    if let Some(c) = leggi_file(&f, CAMPIONI as u64).and_then(|b| campioni_di(&b)) {
        return Some(c);
    }
    let b = scarica(&format!("{SITO}/cdn/{versione}/data/{lingua}/champion.json"), CAMPIONI).ok()?;
    let c = campioni_di(&b)?;
    salva(&f, &b);
    Some(c)
}

/// Numero del campione e nome interno: serve a riconoscere le cartelle di League.
pub(super) fn interni() -> Vec<(u32, String)> {
    let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
    let campioni = versione().and_then(|v| campioni_letti(&v, "en_US")).unwrap_or_default();
    campioni.into_iter().map(|c| (c.numero, c.interno)).collect()
}

/// L'elenco dei campioni, a pagine come il negozio: `categorie` di ciascuno sono le mappe per cui sul PC c'e' una build.
pub(super) fn campioni(lingua: &str, da: u32) -> Option<PaginaNegozio> {
    let (v, mut campioni) = {
        let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
        let v = versione()?;
        let lingua = lingua_di(lingua);
        let c = campioni_letti(&v, lingua).or_else(|| (lingua != "en_US").then(|| campioni_letti(&v, "en_US")).flatten())?;
        (v, c)
    };
    campioni.sort_by_key(|c| c.nome.to_lowercase());
    let con = super::super::negozi::cartella_lol()
        .map(|d| super::lol_build::mappe(&super::lol_build::leggi(&d, &interni())))
        .unwrap_or_default();
    let voci: Vec<OggettoNegozio> = campioni
        .into_iter()
        .map(|c| OggettoNegozio {
            id: c.numero.to_string(),
            interno: c.interno.to_ascii_lowercase(),
            nome: c.nome,
            categorie: con.get(&c.numero).into_iter().flatten().map(ToString::to_string).collect(),
            ..OggettoNegozio::default()
        })
        .collect();
    let mut p = super::pagina(v, Vec::new(), &voci, da);
    p.avviso = AVVISO.into();
    Some(p)
}

/// Le icone dei campioni, per numero.
pub(super) fn icone_campioni() -> super::Icone {
    let (v, interni) = {
        let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
        let v = versione();
        let c = v.as_deref().and_then(|v| campioni_letti(v, "en_US")).unwrap_or_default();
        (v, c.into_iter().map(|c| (c.numero.to_string(), c.interno)).collect::<HashMap<_, _>>())
    };
    scaricatore(v, "campioni", move |v, id| interni.get(id).map(|n| format!("{SITO}/cdn/{v}/img/champion/{n}.png")))
}

/// Un file di dati di una versione (in inglese: servono i nomi delle immagini), dalla copia o scaricato.
fn dati(versione: &str, coda: &str, copia: &str) -> Option<Value> {
    let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
    let f = cartella().join(versione).join(copia);
    if let Some(v) = leggi_file(&f, CAMPIONI as u64).and_then(|b| serde_json::from_slice(&b).ok()) {
        return Some(v);
    }
    let b = scarica(&format!("{SITO}/cdn/{versione}/data/en_US/{coda}"), CAMPIONI).ok()?;
    let v = serde_json::from_slice(&b).ok()?;
    salva(&f, &b);
    Some(v)
}

/// L'indirizzo dell'icona di un'abilita' («c_mordekaiser_q», «p» la passiva) o di un incantesimo («s_summonerheal»).
fn indirizzo_abilita(v: &str, id: &str, interni: &[String]) -> Option<String> {
    // il nome di un'immagine entra in un indirizzo: solo lettere, cifre e «_», poi «.png»
    let nome = |x: &Value| {
        let n = x.pointer("/image/full")?.as_str()?;
        let base = n.strip_suffix(".png")?;
        (base.len() <= 80 && base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then(|| n.to_string())
    };
    if let Some(numero) = id.strip_prefix("r_") {
        return indirizzo_runa(v, numero);
    }
    if let Some(quale) = id.strip_prefix("s_") {
        let j = dati(v, "summoner.json", "summoner.json")?;
        let x = j.get("data")?.as_object()?.iter().find(|x| x.0.eq_ignore_ascii_case(quale))?.1;
        return Some(format!("{SITO}/cdn/{v}/img/spell/{}", nome(x)?));
    }
    let (campione, tasto) = id.strip_prefix("c_")?.rsplit_once('_')?;
    let interno = interni.iter().find(|i| i.eq_ignore_ascii_case(campione))?;
    let posto = ["q", "w", "e", "r"].iter().position(|t| *t == tasto);
    if posto.is_none() && tasto != "p" {
        return None;
    }
    let j = dati(v, &format!("champion/{interno}.json"), &format!("champion_dati_{interno}.json"))?;
    let c = j.pointer(&format!("/data/{interno}"))?;
    match posto {
        Some(i) => Some(format!("{SITO}/cdn/{v}/img/spell/{}", nome(c.get("spells")?.get(i)?)?)),
        None => Some(format!("{SITO}/cdn/{v}/img/passive/{}", nome(c.get("passive")?)?)),
    }
}

/// Le icone di abilita' e incantesimi.
pub(super) fn icone_abilita() -> super::Icone {
    let (v, interni) = {
        let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
        let v = versione();
        let c = v.as_deref().and_then(|v| campioni_letti(v, "en_US")).unwrap_or_default();
        (v, c.into_iter().map(|c| c.interno).collect::<Vec<_>>())
    };
    scaricatore(v, "abilita", move |v, id| indirizzo_abilita(v, id, &interni))
}

pub(super) fn icone() -> super::Icone {
    let v = {
        let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
        versione()
    };
    scaricatore(v, "img", |v, id| {
        (id.len() <= 6 && id.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{SITO}/cdn/{v}/img/item/{id}.png"))
    })
}

/// L'immagine com'e' se sta in un messaggio, se no piu' piccola: un JPEG resta JPEG, un PNG (trasparenze) PNG.
pub(super) fn rimpicciolita(d: Vec<u8>) -> Option<Vec<u8>> {
    if d.len() <= IN_UN_MESSAGGIO {
        return Some(d);
    }
    let mut lettore = image::ImageReader::new(std::io::Cursor::new(&d)).with_guessed_format().ok()?;
    let mut limiti = image::Limits::default();
    (limiti.max_image_width, limiti.max_image_height) = (Some(4096), Some(4096));
    lettore.limits(limiti);
    let formato = lettore.format()?;
    let immagine = lettore.decode().ok()?;
    let largo = immagine.width().max(immagine.height());
    // «thumbnail» ingrandirebbe anche: le misure piu' grandi dell'originale si saltano
    for lato in [960u32, 720, 560, 440, 360, 280, 200, 140, 96].into_iter().filter(|l| *l < largo) {
        let piccola = immagine.thumbnail(lato, lato);
        let mut out = std::io::Cursor::new(Vec::new());
        if formato == image::ImageFormat::Jpeg {
            let codifica = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 78);
            piccola.to_rgb8().write_with_encoder(codifica).ok()?;
        } else {
            piccola.write_to(&mut out, image::ImageFormat::Png).ok()?;
        }
        if out.get_ref().len() <= IN_UN_MESSAGGIO {
            return Some(out.into_inner());
        }
    }
    None
}

/// Le immagini verticali dei campioni (quelle della schermata di caricamento), per nome interno minuscolo.
pub(super) fn ritratti() -> super::Icone {
    let (v, interni) = {
        let _uno = UNO.lock().unwrap_or_else(PoisonError::into_inner);
        let v = versione();
        let c = v.as_deref().and_then(|v| campioni_letti(v, "en_US")).unwrap_or_default();
        (v, c.into_iter().map(|c| (c.interno.to_ascii_lowercase(), c.interno)).collect::<HashMap<_, _>>())
    };
    scaricatore(v, "ritratti", move |_, id| interni.get(id).map(|n| format!("{SITO}/cdn/img/champion/loading/{n}_0.jpg")))
}

/// L'immagine di una runa sta in `runesReforged.json`: il percorso entra in un indirizzo, quindi solo questi caratteri.
fn indirizzo_runa(v: &str, numero: &str) -> Option<String> {
    let numero: u64 = numero.parse().ok()?;
    let j = dati(v, "runesReforged.json", "runesReforged.json")?;
    let icona = j
        .as_array()?
        .iter()
        .flat_map(|stile| stile.get("slots").and_then(Value::as_array).into_iter().flatten())
        .flat_map(|posto| posto.get("runes").and_then(Value::as_array).into_iter().flatten())
        .find(|r| r.get("id").and_then(Value::as_u64) == Some(numero))?
        .get("icon")?
        .as_str()?;
    let buono = icona.ends_with(".png")
        && icona.len() <= 160
        && !icona.contains("..")
        && !icona.starts_with('/')
        && icona.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b));
    buono.then(|| format!("{SITO}/cdn/img/{icona}"))
}

/// Le icone di una versione: dalla copia in `dove`, o dall'indirizzo che `indirizzo` da' per quell'`id`.
fn scaricatore(v: Option<String>, dove: &'static str, indirizzo: impl Fn(&str, &str) -> Option<String> + 'static) -> super::Icone {
    let mut rete_giu = false;
    Box::new(move |id| {
        let v = v.as_ref()?;
        let url = indirizzo(v, id)?;
        // PNG o JPEG: il telefono li riconosce dai byte, il nome del file non conta
        let png = |d: &Vec<u8>| d.starts_with(b"\x89PNG\r\n\x1a\n") || d.starts_with(b"\xff\xd8\xff");
        let f = cartella().join(v).join(dove).join(format!("{id}.png"));
        if let Some(d) = leggi_file(&f, ICONA as u64).filter(png) {
            return Some(d);
        }
        // dopo un fallimento non si aspetta il tempo scaduto per ognuna delle altre
        if rete_giu {
            return None;
        }
        let d = scarica(&url, ICONA);
        // solo la rete che non risponde ferma le altre: un'icona che manca o e' troppo grande vale per se'
        rete_giu = matches!(d, Err(ErroreRete::NonRaggiungibile | ErroreRete::SenzaRete));
        let d = rimpicciolita(d.ok().filter(png)?)?;
        salva(&f, &d);
        Some(d)
    })
}
