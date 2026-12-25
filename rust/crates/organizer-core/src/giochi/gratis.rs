// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi che adesso si riscattano gratis, con l'indirizzo della pagina dove farlo. Le fonti sono quattro,
//! tutte pubbliche e senza account: la promozione settimanale di Epic Games, gli sconti del 100% di Steam,
//! la pagina di IndieGala e l'elenco di GamerPower (che tiene anche GOG, itch.io, console e telefoni).
//!
//! Qui si legge e basta: riscattare lo fa chi usa il programma, sul sito del negozio, col suo account.
//! Quello che arriva da fuori non e' fidato: i testi si ripuliscono e un indirizzo si tiene solo se e' del
//! sito da cui dice di venire.

use std::collections::HashMap;
use std::sync::{LazyLock, mpsc};
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDateTime};
use regex::Regex;
use serde_json::{Value, json};

use crate::base::{Errore, Esito, Ferma};
use crate::rete::{self, Richiesta};
use crate::{t, tf};

/// Il sito dell'elenco piu' lungo: chiede solo di essere citato con un collegamento.
pub const GAMERPOWER: &str = "https://www.gamerpower.com/";
/// I giochi compresi in Amazon Prime: la pagina non si legge senza un browser, si puo' solo aprire.
pub const PRIME: &str = "https://gaming.amazon.com/home";

const EPIC: &str = "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions";
const EPIC_NEGOZIO: &str = "https://store.epicgames.com/";
const STEAM_RICERCA: &str = "https://store.steampowered.com/search/results/";
const STEAM_VOCI: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const INDIEGALA: &str = "https://freebies.indiegala.com/";
const ELENCO: &str = "https://www.gamerpower.com/api/giveaways";

const TEMPO: Duration = Duration::from_secs(20);
/// Quanto si aspetta in tutto: chi non ha risposto fin qui si dice che manca.
const IN_TUTTO: Duration = Duration::from_secs(40);
const TETTO: usize = 8 * 1024 * 1024;
/// Le offerte di una fonte: oltre non e' un elenco, e' un errore.
const TANTE: usize = 500;
/// Le scadenze di GamerPower non dicono il fuso: una si dice passata solo quando lo e' dappertutto.
const FUSI: i64 = 12 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tipo {
    /// un gioco intero, che resta
    Gioco,
    /// un'aggiunta: serve il gioco a cui appartiene
    Contenuto,
    /// una prova, una beta, un accesso a tempo
    Prova,
    /// un programma, una colonna sonora
    Altro,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offerta {
    pub nome: String,
    /// il negozio o le piattaforme
    pub dove: String,
    /// chi lo ha detto
    pub fonte: &'static str,
    pub tipo: Tipo,
    /// quanto costava, come lo scrive la fonte; vuoto se non si sa
    pub valore: String,
    /// non ancora: comincia allora
    pub dal: Option<i64>,
    pub fino: Option<i64>,
    /// `false` = della scadenza si sa il giorno, non l'ora
    pub ora_certa: bool,
    /// la pagina dove riscattarlo
    pub link: String,
    /// come si fa, se la fonte lo dice (in inglese)
    pub come: String,
}

impl Offerta {
    /// Quando comincia, se a quest'ora non e' ancora cominciata.
    pub fn comincia(&self, adesso: i64) -> Option<i64> {
        self.dal.filter(|d| *d > adesso)
    }

    pub fn scaduta(&self, adesso: i64) -> bool {
        self.fino.is_some_and(|f| adesso > f + if self.ora_certa { 0 } else { FUSI })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Raccolta {
    pub offerte: Vec<Offerta>,
    /// le fonti che non hanno risposto, o con una risposta che non si capisce
    pub mute: Vec<&'static str>,
}

/// Niente caratteri di controllo ne' di direzione del testo (gli a capo solo se `righe`), e non troppo lungo.
pub(super) fn pulito(s: &str, massimo: usize, righe: bool) -> String {
    let buono = |c: &char| {
        (righe && *c == '\n')
            || (!c.is_control()
                && !matches!(*c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'))
    };
    s.chars().filter(buono).take(massimo).collect::<String>().trim().to_string()
}

fn da_html(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&#039;", "'").replace("&amp;", "&")
}

/// L'indirizzo, se comincia davvero col sito `base` e ha solo i caratteri di un indirizzo.
pub(super) fn del_sito(url: &str, base: &str) -> Option<String> {
    let ok = url.len() < 400 && url.starts_with(base) && url.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~:/?=&%+".contains(&b)) && !url.contains("..");
    ok.then(|| url.to_string())
}

/// Un nome fatto per stare in fondo a un indirizzo («fortune-seller-218103»).
pub(super) fn nome_da_indirizzo(s: &str) -> Option<&str> {
    let s = s.strip_suffix("/home").unwrap_or(s);
    (!s.is_empty() && s.len() < 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(s)
}

fn scarica(url: &str, valori: &[(&str, &str)]) -> Esito<Vec<u8>> {
    let intero = if valori.is_empty() { url.to_string() } else { format!("{url}?{}", rete::codifica_query(valori)) };
    let r = Richiesta::get(&intero).intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE)).tempo(TEMPO).tetto(TETTO);
    rete::scarica(&r).map_err(|e| Errore::valore(e.to_string()))
}

fn non_si_capisce() -> Errore {
    Errore::valore(t("La risposta del sito non si capisce."))
}

fn leggi_json(url: &str, valori: &[(&str, &str)]) -> Esito<Value> {
    serde_json::from_slice(&scarica(url, valori)?).map_err(|_| non_si_capisce())
}

fn testo<'a>(v: &'a Value, punta: &str) -> &'a str {
    v.pointer(punta).and_then(Value::as_str).unwrap_or_default()
}

fn elenco<'a>(v: &'a Value, punta: &str) -> &'a [Value] {
    v.pointer(punta).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// Il Paese impostato nel computer, due lettere: le promozioni cambiano da un Paese all'altro.
fn paese() -> String {
    let due = |s: &str| (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic())).then(|| s.to_ascii_uppercase());
    di_sistema().as_deref().and_then(due).unwrap_or_else(|| "US".into())
}

#[cfg(all(windows, not(any(test, feature = "prova"))))]
fn di_sistema() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultGeoName;
    let mut nome = [0u16; 16];
    // SAFETY: `nome` e' valido per 16 posti, la lunghezza passata
    let scritti = unsafe { GetUserDefaultGeoName(nome.as_mut_ptr(), 16) };
    let lunghezza = usize::try_from(scritti).ok()?.checked_sub(1)?; // conta anche lo zero finale
    Some(String::from_utf16_lossy(nome.get(..lunghezza)?))
}

/// Fuori da Windows lo dice la lingua dell'ambiente: «it_IT.UTF-8».
#[cfg(not(all(windows, not(any(test, feature = "prova")))))]
fn di_sistema() -> Option<String> {
    use crate::{ambiente, processo};
    if ambiente::mac() {
        // un'app aperta dal Finder non ha LANG: vale il Paese scelto nelle impostazioni del Mac
        let comando = ["defaults", "read", "-g", "AppleLocale"];
        if let Ok(u) = processo::esegui(&comando, Some(Duration::from_secs(5)))
            && let Some(p) = da_apple(&u.out)
        {
            return Some(p);
        }
    }
    let lingua = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| ambiente::variabile(v).filter(|v| !v.is_empty()))?;
    Some(lingua.split('.').next()?.split_once('_')?.1.to_string())
}

/// «it_IT», «zh-Hans_CN», «en_GB@rg=itzzzz» (lingua inglese, ma in Italia): le due lettere del Paese.
#[cfg(not(all(windows, not(any(test, feature = "prova")))))]
fn da_apple(testo: &str) -> Option<String> {
    let testo = testo.trim();
    let paese = match testo.split_once("rg=") {
        Some((_, r)) => r.get(..2)?,
        None => testo.split('@').next()?.rsplit_once('_')?.1,
    };
    (paese.len() == 2 && paese.bytes().all(|b| b.is_ascii_alphabetic())).then(|| paese.to_string())
}

fn epic(paese: &str) -> Esito<Vec<Offerta>> {
    let v = leggi_json(EPIC, &[("locale", "en-US"), ("country", paese), ("allowCountries", paese)])?;
    let voci = v.pointer("/data/Catalog/searchStore/elements").and_then(Value::as_array).ok_or_else(non_si_capisce)?;
    let quando = |p: &Value, k: &str| DateTime::parse_from_rfc3339(testo(p, k)).ok().map(|d| d.timestamp());
    let mut out = Vec::new();
    for g in voci {
        let periodi = ["/promotions/promotionalOffers", "/promotions/upcomingPromotionalOffers"];
        let gratis = periodi
            .iter()
            .flat_map(|k| elenco(g, k))
            .flat_map(|o| elenco(o, "/promotionalOffers"))
            // 0 vuol dire «si paga lo zero per cento»
            .filter(|p| p.pointer("/discountSetting/discountPercentage").and_then(Value::as_i64) == Some(0))
            .filter_map(|p| Some((quando(p, "/startDate")?, quando(p, "/endDate")?)));
        let pagina = [testo(g, "/catalogNs/mappings/0/pageSlug"), testo(g, "/offerMappings/0/pageSlug"), testo(g, "/productSlug")];
        let gruppo = if testo(g, "/offerType") == "BUNDLE" { "bundles" } else { "p" };
        let tipo = if matches!(testo(g, "/offerType"), "ADD_ON" | "DLC" | "CONSUMABLE") { Tipo::Contenuto } else { Tipo::Gioco };
        // senza una pagina sua: quella coi giochi gratis della settimana
        let link = pagina.into_iter().find_map(nome_da_indirizzo).map_or_else(|| format!("{EPIC_NEGOZIO}free-games"), |s| format!("{EPIC_NEGOZIO}{gruppo}/{s}"));
        for (dal, fino) in gratis {
            out.push(Offerta {
                nome: pulito(testo(g, "/title"), 200, false),
                dove: "Epic Games Store".into(),
                fonte: "Epic Games",
                tipo,
                valore: String::new(),
                dal: Some(dal),
                fino: Some(fino),
                ora_certa: true,
                link: link.clone(),
                come: String::new(),
            });
        }
    }
    Ok(out)
}

static NUMERI_STEAM: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"data-ds-appid="(\d{1,10})""#).ok());

fn steam(paese: &str, ferma: &Ferma) -> Esito<Vec<Offerta>> {
    let cerca = [("query", ""), ("start", "0"), ("count", "50"), ("maxprice", "free"), ("specials", "1"), ("infinite", "1"), ("cc", paese)];
    let v = leggi_json(STEAM_RICERCA, &cerca)?;
    let html = v.get("results_html").and_then(Value::as_str).ok_or_else(non_si_capisce)?;
    let numeri: Vec<Value> = NUMERI_STEAM.iter().flat_map(|r| r.captures_iter(html)).filter_map(|c| c[1].parse::<u64>().ok()).take(100).map(|n| json!({ "appid": n })).collect();
    if numeri.is_empty() {
        return Ok(Vec::new());
    }
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    // la ricerca mescola gli sconti: chi e' gratis per davvero, e fino a quando, lo dice la scheda
    let chiede = json!({ "ids": numeri, "context": { "language": "english", "country_code": paese }, "data_request": {} }).to_string();
    let v = leggi_json(STEAM_VOCI, &[("input_json", &chiede)])?;
    let voci = v.pointer("/response/store_items").and_then(Value::as_array).ok_or_else(non_si_capisce)?;
    let mut out = Vec::new();
    for g in voci {
        let compra = g.get("best_purchase_option").unwrap_or(&Value::Null);
        let Some(id) = g.get("appid").and_then(Value::as_u64) else { continue };
        if compra.get("is_free_to_keep").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        out.push(Offerta {
            nome: pulito(testo(g, "/name"), 200, false),
            dove: "Steam".into(),
            fonte: "Steam",
            // 6 e' un programma, 11 una colonna sonora: non serve un gioco per usarli
            tipo: match g.get("type").and_then(Value::as_u64) {
                Some(0) => Tipo::Gioco,
                Some(4) => Tipo::Contenuto,
                _ => Tipo::Altro,
            },
            valore: pulito(testo(compra, "/formatted_original_price"), 30, false),
            dal: None,
            fino: compra.get("free_to_keep_ends").and_then(Value::as_i64).filter(|s| *s > 0),
            ora_certa: true,
            link: format!("https://store.steampowered.com/app/{id}/"),
            come: String::new(),
        });
    }
    Ok(out)
}

static SCHEDE_INDIEGALA: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="fit-click" href="(https://freebies\.indiegala\.com/[A-Za-z0-9_-]{1,200})/?".{0,1500}?product-title">([^<]{1,300})<"#).ok()
});

fn indiegala() -> Esito<Vec<Offerta>> {
    let html = String::from_utf8_lossy(&scarica(INDIEGALA, &[])?).into_owned();
    let out: Vec<Offerta> = SCHEDE_INDIEGALA
        .iter()
        .flat_map(|r| r.captures_iter(&html))
        .map(|c| Offerta {
            nome: pulito(&da_html(&c[2]), 200, false),
            dove: "IndieGala".into(),
            fonte: "IndieGala",
            tipo: Tipo::Gioco,
            valore: String::new(),
            dal: None,
            fino: None,
            ora_certa: true,
            link: c[1].to_string(),
            come: String::new(),
        })
        .collect();
    // la pagina ha sempre qualcosa: niente vuol dire che e' cambiata, non che non regala piu'
    if out.is_empty() { Err(non_si_capisce()) } else { Ok(out) }
}

static CODA: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:giveaway|key|dlc)\s*$").ok());
static FRA_PARENTESI: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\s*\(([^()]{1,40})\)\s*$").ok());

/// «Rulebound (itch.io) Giveaway»: il nome, e quello che c'era fra parentesi.
fn senza_coda(titolo: &str) -> (String, Option<String>) {
    let mut nome = titolo.trim().to_string();
    while let Some(da) = CODA.as_ref().and_then(|r| r.find(&nome)).map(|m| m.start()) {
        nome.truncate(da);
    }
    let fuori = FRA_PARENTESI.as_ref().and_then(|r| r.captures(&nome)).map(|c| (c.get(0).map_or(0, |m| m.start()), c[1].to_string()));
    match fuori {
        Some((da, dove)) if da > 0 => (nome[..da].to_string(), Some(dove)),
        _ => (nome, None),
    }
}

fn gamerpower() -> Esito<Vec<Offerta>> {
    let v = leggi_json(ELENCO, &[])?;
    // nessuna offerta: non un elenco, ma un oggetto che lo dice
    let Some(voci) = v.as_array() else { return if v.is_object() { Ok(Vec::new()) } else { Err(non_si_capisce()) } };
    let giorno = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok().map(|d| d.and_utc().timestamp());
    let mut out = Vec::new();
    for g in voci {
        if !matches!(testo(g, "/status"), "" | "Active") {
            continue;
        }
        let Some(link) = del_sito(testo(g, "/open_giveaway_url"), GAMERPOWER) else { continue };
        let (nome, parentesi) = senza_coda(&pulito(testo(g, "/title"), 200, false));
        let tipo = match testo(g, "/type") {
            "Game" => Tipo::Gioco,
            "DLC" | "Loot" => Tipo::Contenuto,
            "Early Access" | "Beta" => Tipo::Prova,
            // il sito ci mette anche la propria estensione del browser
            _ => continue,
        };
        if nome.starts_with("GamerPower") {
            continue; // la sua app
        }
        let piattaforme: Vec<&str> = testo(g, "/platforms").split(',').map(str::trim).filter(|p| !matches!(*p, "" | "PC" | "DRM-Free")).collect();
        let dove = if piattaforme.is_empty() { parentesi.unwrap_or_else(|| "PC".into()) } else { piattaforme.join(", ") };
        out.push(Offerta {
            nome,
            dove: pulito(&dove, 80, false),
            fonte: "GamerPower",
            tipo,
            valore: pulito(testo(g, "/worth"), 30, false).replace("N/A", ""),
            dal: None,
            fino: giorno(testo(g, "/end_date")),
            ora_certa: false,
            link,
            come: pulito(testo(g, "/instructions"), 1500, true),
        });
    }
    Ok(out)
}

/// Lo stesso nome scritto da due fonti: solo lettere e cifre, tutto minuscolo.
pub(super) fn chiave(nome: &str) -> String {
    nome.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Mette insieme le fonti, in ordine: di un'offerta detta da due resta la prima (quella del negozio), con in
/// piu' quello che sapeva solo l'altra. E' la stessa offerta se nome, tipo e negozio sono gli stessi, e se
/// quella che si vede non deve ancora cominciare mentre l'altra c'e' gia'. Prima quelle che scadono presto,
/// poi quelle senza scadenza, in fondo quelle che devono ancora cominciare.
fn insieme(fonti: Vec<Vec<Offerta>>, adesso: i64) -> Vec<Offerta> {
    let mut posti: HashMap<(String, Tipo), Vec<usize>> = HashMap::new();
    let mut out: Vec<Offerta> = Vec::new();
    for fonte in fonti {
        for o in fonte.into_iter().take(TANTE) {
            if o.nome.is_empty() || o.scaduta(adesso) {
                continue;
            }
            let dal = o.comincia(adesso);
            let uguali = posti.entry((chiave(&o.nome), o.tipo)).or_default();
            let dove = o.dove.to_lowercase();
            // «PC»: chi la dice non sa di che negozio e'
            let stessa = |p: &Offerta| (dove == "pc" || dove.contains(&p.dove.to_lowercase())) && (p.dal.is_none() || dal.is_some());
            let trovata = uguali.iter().copied().find(|i| out.get(*i).is_some_and(stessa));
            let Some(prima) = trovata.and_then(|i| out.get_mut(i)) else {
                uguali.push(out.len());
                out.push(Offerta { dal, ..o });
                continue;
            };
            if prima.valore.is_empty() {
                prima.valore = o.valore;
            }
            if prima.come.is_empty() {
                prima.come = o.come;
            }
            if prima.fino.is_none() {
                (prima.fino, prima.ora_certa) = (o.fino, o.ora_certa);
            }
        }
    }
    out.sort_by_key(|o| (o.dal.is_some(), o.dal, o.fino.unwrap_or(i64::MAX)));
    out
}

/// In quest'ordine: di un'offerta detta da due resta la prima.
pub(super) const FONTI: [&str; 4] = ["Epic Games", "Steam", "IndieGala", "GamerPower"];

/// Chiede alle quattro fonti insieme. E' un errore solo se non risponde nessuna.
pub fn cerca(ferma: &Ferma) -> Esito<Raccolta> {
    cerca_entro(ferma, IN_TUTTO)
}

/// I fili non si aspettano per forza: «Ferma» vale subito, e un sito che non finisce mai non tiene occupato
/// il programma. Quello che resta indietro finisce da solo coi suoi tempi, e la sua risposta si butta.
fn cerca_entro(ferma: &Ferma, in_tutto: Duration) -> Esito<Raccolta> {
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let paese = paese();
    let (manda, ricevi) = mpsc::channel();
    for (i, nome) in FONTI.into_iter().enumerate() {
        let (manda, paese, ferma) = (manda.clone(), paese.clone(), ferma.clone());
        let lavoro = move || {
            let r = match i {
                0 => epic(&paese),
                1 => steam(&paese, &ferma),
                2 => indiegala(),
                _ => gamerpower(),
            };
            let _ = manda.send((i, r));
        };
        std::thread::Builder::new().name(format!("organizer: {nome}")).spawn(lavoro)?;
    }
    drop(manda); // cosi' il canale si chiude quando hanno finito tutti
    let mut risposte: [Option<Esito<Vec<Offerta>>>; 4] = [const { None }; 4];
    let inizio = Instant::now();
    while inizio.elapsed() < in_tutto {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        match ricevi.recv_timeout(Duration::from_millis(100)) {
            Ok((i, r)) => {
                if let Some(posto) = risposte.get_mut(i) {
                    *posto = Some(r);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let (mut fonti, mut mute, mut errore) = (Vec::new(), Vec::new(), None);
    for (nome, r) in FONTI.into_iter().zip(risposte) {
        match r.unwrap_or_else(|| Err(Errore::valore(t("Non ha risposto in tempo.")))) {
            Ok(v) => fonti.push(v),
            Err(e) => {
                mute.push(nome);
                errore.get_or_insert(e);
            }
        }
    }
    if let (true, Some(e)) = (fonti.is_empty(), errore) {
        return Err(Errore::valore(tf("Nessuno dei siti ha risposto: controlla la connessione e riprova. ({0})", &[&e])));
    }
    Ok(Raccolta { offerte: insieme(fonti, chrono::Utc::now().timestamp()), mute })
}

#[cfg(test)]
mod prove {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::prova::Prova;
    use crate::rete::{ErroreRete, ScaricaFinto};

    fn data(s: i64) -> String {
        DateTime::from_timestamp(s, 0).unwrap().format("%Y-%m-%dT%H:%M:%S.000Z").to_string()
    }

    fn giorno(s: i64) -> String {
        DateTime::from_timestamp(s, 0).unwrap().format("%Y-%m-%d %H:%M:%S").to_string()
    }

    /// Le risposte come le danno i siti (forma copiata il 23/12/2026); `None` = il sito non risponde.
    fn siti(p: &Prova, risponde: fn(&str) -> bool) -> Arc<Mutex<Vec<String>>> {
        // su un Mac vero il Paese si chiede al sistema, con un programma
        p.sistema(crate::ambiente::Sistema::Linux);
        let ora = chrono::Utc::now().timestamp();
        let promo = |da: i64, a: i64, sconto: i64| {
            json!([{ "promotionalOffers": [{ "startDate": data(da), "endDate": data(a), "discountSetting": { "discountType": "PERCENTAGE", "discountPercentage": sconto } }] }])
        };
        let epic = json!({ "data": { "Catalog": { "searchStore": { "elements": [
            { "title": "Venditore", "offerType": "OTHERS", "productSlug": "venditore-1/home", "catalogNs": { "mappings": [] }, "offerMappings": [],
              "promotions": { "promotionalOffers": promo(ora - 100, ora + 9000, 0), "upcomingPromotionalOffers": [] } },
            { "title": "Misterioso", "productSlug": "[]", "catalogNs": { "mappings": null },
              "promotions": { "promotionalOffers": [], "upcomingPromotionalOffers": promo(ora + 9000, ora + 90_000, 0) } },
            { "title": "Solo scontato", "productSlug": "scontato", "promotions": { "promotionalOffers": promo(ora - 100, ora + 9000, 25) } },
            { "title": "Finito", "productSlug": "finito", "promotions": { "promotionalOffers": promo(ora - 900, ora - 100, 0) } },
            { "title": "Senza niente", "promotions": null },
            { "title": "Cappello", "offerType": "ADD_ON", "productSlug": "cappello", "promotions": { "promotionalOffers": promo(ora - 100, ora + 8000, 0) } },
        ] } } } });
        let ricerca = json!({ "success": 1, "results_html": "<a href=\"x\" data-ds-appid=\"10\" ></a><a data-ds-appid=\"11,12\"></a><a data-ds-appid=\"13\">" });
        let voci = json!({ "response": { "store_items": [
            { "appid": 10, "name": "Aggiunta\u{202e}", "type": 4, "best_purchase_option": { "is_free_to_keep": true, "free_to_keep_ends": ora + 5000, "formatted_original_price": "6,99\u{20ac}" } },
            { "appid": 13, "name": "In saldo", "type": 0, "best_purchase_option": { "discount_pct": 80 } },
            { "appid": 14, "name": "Colonna sonora", "type": 11, "best_purchase_option": { "is_free_to_keep": true, "free_to_keep_ends": ora + 6000 } },
        ] } });
        let indie = r#"<div class="products-col"><a class="fit-click" href="https://freebies.indiegala.com/botte" title="Go to"></a><figure><img src="x"/></figure><div class="left product-title">Tom &amp; Botte</div></div>
            <a class="fit-click" href="https://altrove.example/botte"></a><div class="left product-title">Intruso</div>"#;
        let voce = |titolo: &str, tipo: &str, piattaforme: &str, fine: &str, link: &str| {
            json!({ "title": titolo, "type": tipo, "platforms": piattaforme, "end_date": fine, "open_giveaway_url": link, "worth": "N/A", "status": "Active", "instructions": "1. Apri.\r\n2. Premi." })
        };
        let buono = "https://www.gamerpower.com/open/x";
        let gp = json!([
            voce("Rulebound (itch.io) Giveaway", "Game", "PC, Itch.io", &giorno(ora + 90_000), buono),
            voce("VENDITORE (Epic Games) Giveaway", "Game", "PC, Epic Games Store", "N/A", buono),
            voce("Zuffa (Stove) Key Giveaway", "Game", "PC, DRM-Free", "N/A", buono),
            voce("Provino Playtest (Steam) Key Giveaway", "Early Access", "PC, Steam", "N/A", buono),
            voce("Passato Giveaway", "Game", "PC, Steam", &giorno(ora - 2 * FUSI), buono),
            voce("Forse passato Giveaway", "Game", "PC, Steam", &giorno(ora - 3600), buono),
            // non e' lo stesso di Epic, che deve ancora cominciare
            voce("Misterioso (Epic Games) Giveaway", "Game", "PC, Epic Games Store", "N/A", buono),
            voce("Misterioso (Steam) Giveaway", "Game", "PC, Steam", "N/A", buono),
            voce("Misterioso (Steam) DLC Giveaway", "DLC", "PC, Steam", "N/A", buono),
            voce("Tom & Botte (IndieGala) Giveaway", "Game", "PC, DRM-Free", &giorno(ora + 80_000), buono),
            voce("Giveaway Alerts Chrome Extension", "Other", "PC", "N/A", buono),
            voce("GamerPower Mobile App", "Early Access", "Android", "N/A", buono),
            voce("Tom & Botte (PC) Giveaway", "Game", "PC, DRM-Free", "N/A", buono),
            voce("Trappola Giveaway", "Game", "PC, Steam", "N/A", "https://www.gamerpower.com.example/open/x"),
            voce("Altra trappola Giveaway", "Game", "PC, Steam", "N/A", "javascript:alert(1)"),
        ]);
        let chiesti = Arc::new(Mutex::new(Vec::new()));
        let l = chiesti.clone();
        let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
            l.lock().unwrap().push(r.url.clone());
            if !risponde(&r.url) {
                return Err(ErroreRete::NonRaggiungibile);
            }
            Ok(match r.url.split('?').next().unwrap() {
                EPIC => epic.to_string(),
                STEAM_RICERCA => ricerca.to_string(),
                STEAM_VOCI => voci.to_string(),
                INDIEGALA => indie.to_string(),
                ELENCO => gp.to_string(),
                altro => panic!("indirizzo inatteso: {altro}"),
            }
            .into_bytes())
        });
        p.innesta("rete.scarica", finto);
        chiesti
    }

    #[test]
    fn le_quattro_fonti_insieme() {
        let p = Prova::nuova();
        // sul Mac il Paese lo direbbero le impostazioni di chi collauda, non LC_ALL
        p.sistema(crate::ambiente::Sistema::Linux);
        p.ambiente("LC_ALL", Some("it_IT.UTF-8"));
        let chiesti = siti(&p, |_| true);
        let r = cerca(&Ferma::nuovo()).unwrap();
        let nomi: Vec<&str> = r.offerte.iter().map(|o| o.nome.as_str()).collect();
        let attesi = [
            "Forse passato", "Aggiunta", "Colonna sonora", "Cappello", "Venditore", "Tom & Botte", "Rulebound", "Zuffa", "Provino Playtest", "Misterioso", "Misterioso", "Misterioso", "Misterioso",
        ];
        assert_eq!(nomi, attesi);
        let misteriosi: Vec<_> = r.offerte.iter().filter(|o| o.nome == "Misterioso").map(|o| (o.dove.as_str(), o.tipo, o.dal.is_some())).collect();
        let (epic, steam) = ("Epic Games Store", "Steam");
        assert_eq!(misteriosi, [(epic, Tipo::Gioco, false), (steam, Tipo::Gioco, false), (steam, Tipo::Contenuto, false), (epic, Tipo::Gioco, true)]);
        assert!(r.mute.is_empty());
        let di = |nome: &str| r.offerte.iter().find(|o| o.nome == nome).unwrap();
        assert_eq!(di("Venditore").link, "https://store.epicgames.com/p/venditore-1");
        assert_eq!((di("Venditore").fonte, di("Venditore").dal), ("Epic Games", None), "di due fonti resta il negozio");
        assert!(di("Venditore").come.starts_with("1. Apri."), "e si tiene quello che sapeva l'altra");
        assert_eq!(r.offerte.last().unwrap().link, "https://store.epicgames.com/free-games");
        assert!(r.offerte.last().unwrap().come.is_empty(), "le istruzioni di un altro negozio non c'entrano");
        assert_eq!((di("Cappello").tipo, di("Colonna sonora").tipo), (Tipo::Contenuto, Tipo::Altro));
        assert!(di("Tom & Botte").fino.is_some() && !di("Tom & Botte").ora_certa, "la scadenza che IndieGala non dice");
        assert_eq!((di("Aggiunta").tipo, di("Aggiunta").link.as_str()), (Tipo::Contenuto, "https://store.steampowered.com/app/10/"));
        assert_eq!(di("Aggiunta").valore, "6,99\u{20ac}");
        assert_eq!(di("Tom & Botte").link, "https://freebies.indiegala.com/botte");
        assert_eq!((di("Zuffa").dove.as_str(), di("Rulebound").dove.as_str(), di("Rulebound").valore.as_str()), ("Stove", "Itch.io", ""));
        assert_eq!((di("Provino Playtest").tipo, di("Provino Playtest").come.as_str()), (Tipo::Prova, "1. Apri.\n2. Premi."));
        let chiesti = chiesti.lock().unwrap();
        assert!(chiesti.iter().any(|u| u.starts_with(EPIC) && u.contains("country=IT")), "{chiesti:?}");
        assert!(chiesti.iter().all(|u| u.starts_with("https://")));
    }

    #[test]
    fn una_fonte_muta_si_dice_e_non_ferma_le_altre() {
        let p = Prova::nuova();
        siti(&p, |u| !u.starts_with(STEAM_VOCI) && !u.starts_with(INDIEGALA));
        let r = cerca(&Ferma::nuovo()).unwrap();
        assert_eq!(r.mute, ["Steam", "IndieGala"]);
        assert!(r.offerte.iter().any(|o| o.nome == "Venditore"));
        siti(&p, |_| false);
        assert!(cerca(&Ferma::nuovo()).unwrap_err().to_string().contains("non raggiungibile"));
        let ferma = Ferma::nuovo();
        ferma.ferma();
        assert!(matches!(cerca(&ferma), Err(Errore::Annullato)));
    }

    #[test]
    fn ferma_vale_subito_e_un_sito_lento_non_tiene_fermi_gli_altri() {
        let p = Prova::nuova();
        siti(&p, |u| {
            if u.starts_with(ELENCO) {
                std::thread::sleep(Duration::from_millis(1500));
            }
            !u.starts_with(ELENCO)
        });
        let inizio = Instant::now();
        let r = cerca_entro(&Ferma::nuovo(), Duration::from_millis(600)).unwrap();
        assert_eq!(r.mute, ["GamerPower"]);
        assert!(r.offerte.iter().any(|o| o.nome == "Venditore"));
        let ferma = Ferma::nuovo();
        let f = ferma.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            f.ferma();
        });
        assert!(matches!(cerca(&ferma), Err(Errore::Annullato)));
        assert!(inizio.elapsed() < Duration::from_millis(1400), "non si aspetta il sito lento");
        std::thread::sleep(Duration::from_millis(1600)); // i fili rimasti finiscono prima del prossimo collaudo
    }

    #[test]
    fn il_paese_del_mac() {
        use crate::ambiente::Sistema;
        use crate::processo::{EseguiFinto, Uscita};
        let p = Prova::nuova();
        p.sistema(Sistema::Mac);
        for v in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            p.ambiente(v, None);
        }
        for (dice, vale) in [("it_IT\n", "IT"), ("en_GB@rg=itzzzz\n", "IT"), ("zh-Hans_CN\n", "CN"), ("it\n", "US"), ("", "US")] {
            let finto: EseguiFinto = Arc::new(move |comando, _| {
                assert_eq!(comando, ["defaults", "read", "-g", "AppleLocale"]);
                Ok(Uscita { codice: Some(0), out: dice.to_string(), err: String::new() })
            });
            p.innesta("processo.esegui", finto);
            assert_eq!(paese(), vale, "{dice:?}");
        }
    }

    #[test]
    fn risposte_strane() {
        let p = Prova::nuova();
        p.sistema(crate::ambiente::Sistema::Linux);
        for strana in ["", "[]", "{}", "null", "<html>", r#"{"data":{"Catalog":{"searchStore":{"elements":[1,null,{"title":5,"promotions":[]}]}}},"results_html":"","response":{}}"#] {
            let finto: ScaricaFinto = Arc::new(move |_| Ok(strana.as_bytes().to_vec()));
            p.innesta("rete.scarica", finto);
            if let Ok(r) = cerca(&Ferma::nuovo()) {
                assert!(r.offerte.is_empty() && r.mute.contains(&"IndieGala"), "{strana}: {r:?}");
            }
        }
    }

    #[test]
    fn i_nomi_e_gli_indirizzi() {
        assert_eq!(senza_coda("Il gioco (2) (Steam) DLC Giveaway"), ("Il gioco (2)".into(), Some("Steam".into())));
        assert_eq!(senza_coda("(Steam) Key Giveaway"), ("(Steam)".into(), None));
        assert_eq!(senza_coda("Giveaway"), ("Giveaway".into(), None));
        assert!(del_sito("https://www.gamerpower.com/open/x y", GAMERPOWER).is_none());
        assert!(del_sito("https://www.gamerpower.com/open/../../x", GAMERPOWER).is_none());
        assert_eq!(nome_da_indirizzo("a/b"), None);
        assert_eq!(nome_da_indirizzo("bello-1/home"), Some("bello-1"));
    }

    /// Dai siti veri, a mano: stampa solo i conti e i primi nomi.
    #[test]
    #[ignore = "va in rete"]
    #[allow(clippy::print_stdout)]
    fn dai_siti_veri() {
        let r = cerca(&Ferma::nuovo()).unwrap();
        for f in ["Epic Games", "Steam", "IndieGala", "GamerPower"] {
            println!("{f}: {}", r.offerte.iter().filter(|o| o.fonte == f).count());
        }
        println!("mute {:?}", r.mute);
        for o in r.offerte.iter().filter(|o| o.tipo == Tipo::Gioco) {
            println!("{} | {} | {} | dal {:?} fino {:?} | {}", o.nome, o.dove, o.valore, o.dal, o.fino, o.link);
        }
    }
}
