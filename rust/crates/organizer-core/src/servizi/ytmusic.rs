// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! YouTube Music coi cookie del browser: brani piaciuti, playlist, album, artisti, iscrizioni
//! e cronologia della raccolta. Sta fra i servizi «non ufficiali»: e' l'API interna del sito
//! `music.youtube.com`, non un'API offerta da Google. Puo' cambiare da un giorno all'altro.
//!
//! I cookie valgono quanto la password dell'account Google. Per questo:
//! - si salvano solo cifrati, fra le chiavi (come i token), e mai nel file degli account;
//! - viaggiano solo verso `https://music.youtube.com/youtubei/v1/`, senza seguire rimandi;
//! - non entrano mai in un messaggio d'errore, in un log o in un CSV;
//! - le richieste sono solo di lettura (`browse`, `account/account_menu`).

use std::collections::HashSet;

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use zeroize::Zeroizing;

use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi, quote_plus};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://music.youtube.com/youtubei/v1";
const ORIGINE: &str = "https://music.youtube.com";
const NAVIGATORE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const TETTO: usize = 16 * 1024 * 1024;
/// Cookie piu' lunghi di cosi' non sono cookie di un browser.
const COOKIE_MASSIMI: usize = 16 * 1024;
/// Pagine al massimo per elenco (un centinaio di voci l'una).
const PAGINE: usize = 300;
const PLAYLIST_MASSIME: usize = 500;
/// Quanto si scende al massimo dentro una risposta.
const FONDO: usize = 48;

const COL_BRANI: [&str; 6] = ["Titolo", "Artista", "Album", "Durata", "Indirizzo", "Id"];
const COL_VOCI: [&str; 3] = ["Nome", "Dettagli", "Id"];
const COL_PLAYLIST: [&str; 5] = ["Nome", "Brani", "Dettagli", "File", "Id"];

/// I cookie da quello che incolla l'utente: il valore dell'intestazione `Cookie`, anche con
/// «Cookie:» davanti o dentro tutte le intestazioni copiate dal browser (una per riga, oppure
/// nome e valore su due righe come fa Chrome).
pub fn pulisci_cookie(testo: &str) -> Esito<Zeroizing<String>> {
    let male = || Errore::valore(t("Cookie di YouTube Music non validi: copia il valore dell'intestazione «Cookie» di una richiesta a music.youtube.com, come dice il tutorial."));
    let righe: Vec<&str> = testo.lines().map(str::trim).filter(|r| !r.is_empty()).collect();
    let mut scelto: Option<&str> = None;
    for (i, r) in righe.iter().enumerate() {
        let minuscola = r.to_ascii_lowercase();
        if minuscola == "cookie" || minuscola == "cookie:" {
            scelto = righe.get(i + 1).copied();
            break;
        }
        if minuscola.starts_with("cookie:") {
            scelto = Some(r["cookie:".len()..].trim());
            break;
        }
    }
    let valore = match scelto {
        Some(v) => v,
        None if righe.len() == 1 => righe[0],
        None => return Err(male()),
    };
    // una casella a riga singola cambia gli a-capo in spazi: «cookie <valore>»
    let valore = match valore.get(..7) {
        Some(p) if p.eq_ignore_ascii_case("cookie ") => valore[7..].trim(),
        _ => valore,
    };
    let ok = !valore.is_empty() && valore.len() <= COOKIE_MASSIMI && valore.bytes().all(|b| (0x20..0x7f).contains(&b)) && forma_di_cookie(valore);
    if !ok || sapisid(valore).is_none() {
        return Err(male());
    }
    Ok(Zeroizing::new(valore.to_string()))
}

/// Solo coppie `nome=valore` separate da `;`, coi nomi senza spazi ne' due punti: cosi' un
/// blocco intero di intestazioni incollato per sbaglio non passa per cookie.
fn forma_di_cookie(valore: &str) -> bool {
    valore.split(';').map(str::trim).filter(|c| !c.is_empty()).all(|c| {
        c.split_once('=').is_some_and(|(nome, _)| !nome.is_empty() && !nome.bytes().any(|b| b == b' ' || b == b':'))
    })
}

/// Il valore di `__Secure-3PAPISID` (o `SAPISID`): serve per firmare le richieste.
fn sapisid(cookie: &str) -> Option<&str> {
    let cerca = |nome: &str| {
        cookie.split(';').map(str::trim).find_map(|c| c.strip_prefix(nome).and_then(|r| r.strip_prefix('='))).filter(|v| !v.is_empty() && v.len() <= 200)
    };
    cerca("__Secure-3PAPISID").or_else(|| cerca("SAPISID"))
}

/// L'intestazione `Authorization` che il sito calcola dai cookie: `SAPISIDHASH <ora>_<sha1>`.
pub fn autorizzazione(cookie: &str, ora: i64) -> Esito<String> {
    let s = sapisid(cookie).ok_or_else(|| Errore::valore(t("Accesso mancante: collega di nuovo l'account.")))?;
    let impronta = Sha1::digest(format!("{ora} {s} {ORIGINE}").as_bytes());
    let esa: String = impronta.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("SAPISIDHASH {ora}_{esa}"))
}

/// Come continua un elenco: il sito ha due modi, vecchio (nell'indirizzo) e nuovo (nel corpo).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seguito {
    Indirizzo(String),
    Corpo(String),
}

/// Un gettone di continuazione e' fatto solo di questi caratteri: altro non si rimanda al sito.
fn gettone(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    (!s.is_empty() && s.len() <= 4096 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'%' | b'='))).then(|| s.to_string())
}

/// Una chiamata di sola lettura al sito, firmata coi cookie.
fn chiedi(cookie: &str, punto: &str, mut corpo: Value, seguito: Option<&Seguito>, ferma: &Ferma) -> Esito<Value> {
    let mut url = format!("{API}/{punto}?prettyPrint=false");
    match seguito {
        Some(Seguito::Indirizzo(g)) => {
            let g = quote_plus(g);
            url.push_str(&format!("&ctoken={g}&continuation={g}&type=next"));
        }
        Some(Seguito::Corpo(g)) => corpo["continuation"] = json!(g),
        None => {}
    }
    let versione = format!("1.{}.01.00", chrono::Utc::now().format("%Y%m%d"));
    corpo["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": versione, "hl": "en"}, "user": {}});
    let r = Richiesta::post(&url, corpo.to_string().into_bytes())
        .intestazione("Content-Type", "application/json")
        .intestazione("Accept", "application/json")
        .intestazione("User-Agent", NAVIGATORE)
        .intestazione("Origin", ORIGINE)
        .intestazione("X-Origin", ORIGINE)
        .intestazione("X-Goog-AuthUser", "0")
        .intestazione("Authorization", &autorizzazione(cookie, crate::spotify::adesso())?)
        .intestazione("Cookie", cookie)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno);
    match super::chiama(&r, "YouTube Music", ferma)? {
        (200, v) => Ok(v),
        (401 | 403, _) => Err(scaduti()),
        (c, _) => Err(Errore::valore(tf("YouTube Music ha risposto {0}.", &[&c]))),
    }
}

fn scaduti() -> Errore {
    Errore::valore(t("YouTube Music non accetta piu' questi cookie (scaduti, o sei uscito dall'account nel browser): collega di nuovo l'account."))
}

/// Raccoglie le voci degli elenchi veri della pagina (scaffali e griglie) e come continuano.
/// I caroselli («playlist simili», consigli) non sono della raccolta: non ci si entra.
fn raccogli(v: &Value, voci: &mut Vec<Value>, seguito: &mut Option<Seguito>, fondo: usize) {
    if fondo == 0 {
        return;
    }
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match k.as_str() {
                    "musicCarouselShelfRenderer" | "musicCarouselShelfContinuation" => {}
                    "musicPlaylistShelfRenderer" | "musicShelfRenderer" | "gridRenderer" | "musicPlaylistShelfContinuation" | "musicShelfContinuation" | "gridContinuation" => {
                        elenco(x.get("contents").or_else(|| x.get("items")), voci, seguito);
                        if let Some(g) = gettone(x.pointer("/continuations/0/nextContinuationData/continuation")) {
                            *seguito = Some(Seguito::Indirizzo(g));
                        }
                    }
                    "appendContinuationItemsAction" => elenco(x.get("continuationItems"), voci, seguito),
                    _ => raccogli(x, voci, seguito, fondo - 1),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| raccogli(x, voci, seguito, fondo - 1)),
        _ => {}
    }
}

fn elenco(v: Option<&Value>, voci: &mut Vec<Value>, seguito: &mut Option<Seguito>) {
    for x in v.and_then(Value::as_array).into_iter().flatten() {
        if let Some(c) = x.get("continuationItemRenderer") {
            if let Some(g) = gettone(c.pointer("/continuationEndpoint/continuationCommand/token")) {
                *seguito = Some(Seguito::Corpo(g));
            }
        } else if let Some(r) = x.get("musicResponsiveListItemRenderer").or_else(|| x.get("musicTwoRowItemRenderer")) {
            voci.push(r.clone());
        }
    }
}

/// C'e' questa chiave da qualche parte nella risposta?
fn contiene(v: &Value, chiave: &str, fondo: usize) -> bool {
    match v {
        _ if fondo == 0 => false,
        Value::Object(m) => m.iter().any(|(k, x)| k == chiave || contiene(x, chiave, fondo - 1)),
        Value::Array(a) => a.iter().any(|x| contiene(x, chiave, fondo - 1)),
        _ => false,
    }
}

/// Tutte le voci di una pagina della raccolta o di una playlist, pagina dopo pagina.
fn tutte(cookie: &str, pagina: &str, ferma: &Ferma) -> Esito<Vec<Value>> {
    let mut voci = Vec::new();
    let mut seguito: Option<Seguito> = None;
    let mut visti: HashSet<String> = HashSet::new();
    for giro in 0..PAGINE {
        let corpo = if seguito.is_some() { json!({}) } else { json!({"browseId": pagina}) };
        let v = chiedi(cookie, "browse", corpo, seguito.as_ref(), ferma)?;
        let prima = voci.len();
        seguito = None;
        raccogli(&v, &mut voci, &mut seguito, FONDO);
        // senza accesso il sito risponde 200 con l'invito a entrare al posto della raccolta
        if giro == 0 && voci.is_empty() && contiene(&v, "signInEndpoint", FONDO) {
            return Err(scaduti());
        }
        // un gettone gia' visto o una pagina vuota: finito (mai un giro senza fine)
        let nuovo = match &seguito {
            Some(Seguito::Indirizzo(g) | Seguito::Corpo(g)) => visti.insert(g.clone()),
            None => false,
        };
        if !nuovo || voci.len() == prima {
            break;
        }
    }
    Ok(voci)
}

/// Testo pulito per una cella: niente caratteri di controllo, niente formule.
fn cella(s: &str) -> String {
    crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>())
}

/// Il testo di un campo fatto di pezzi (`runs`) o semplice (`simpleText`).
fn pezzi(v: Option<&Value>) -> String {
    let Some(v) = v else { return String::new() };
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.to_string();
    }
    v.get("runs").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r.get("text").and_then(Value::as_str)).collect()
}

/// Le colonne flessibili di una riga, come campi di testo.
fn colonne(v: &Value) -> Vec<&Value> {
    v.get("flexColumns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .collect()
}

/// Un id di YouTube (video, playlist, canale, album): solo lettere, cifre, `-` e `_`.
fn id_pulito(s: &str) -> String {
    if !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { s.to_string() } else { String::new() }
}

/// Una riga di brano: titolo, artisti, album, durata, indirizzo, id del video.
fn riga_brano(v: &Value) -> Vec<String> {
    let col = colonne(v);
    let titolo = pezzi(col.first().copied());
    let (mut artisti, mut album) = (Vec::new(), String::new());
    for c in col.iter().skip(1) {
        for r in c.get("runs").and_then(Value::as_array).into_iter().flatten() {
            let meta = r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str).unwrap_or("");
            let testo = r.get("text").and_then(Value::as_str).unwrap_or("");
            if meta.starts_with("UC") {
                artisti.push(testo.to_string());
            } else if meta.starts_with("MPRE") && album.is_empty() {
                album = testo.to_string();
            }
        }
    }
    // righe senza collegamenti (brani caricati, video): la seconda colonna com'e'
    let artista = if artisti.is_empty() { pezzi(col.get(1).copied()) } else { artisti.join(", ") };
    let durata = pezzi(v.pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text"));
    let video = v
        .pointer("/playlistItemData/videoId")
        .or_else(|| col.first().and_then(|c| c.pointer("/runs/0/navigationEndpoint/watchEndpoint/videoId")))
        .and_then(Value::as_str)
        .map(id_pulito)
        .unwrap_or_default();
    let indirizzo = if video.is_empty() { String::new() } else { format!("{ORIGINE}/watch?v={video}") };
    // un id su 64 comincia con «-»: anche lui passa da `cella`, o il foglio lo legge come formula
    vec![cella(&titolo), cella(&artista), cella(&album), cella(&durata), indirizzo, cella(&video)]
}

/// Una voce di griglia o di elenco (playlist, album, artista): nome, dettagli, id.
fn riga_voce(v: &Value) -> (String, String, String) {
    let col = colonne(v);
    let (nome, dettagli) = if v.get("title").is_some() {
        (pezzi(v.get("title")), pezzi(v.get("subtitle")))
    } else {
        (pezzi(col.first().copied()), pezzi(col.get(1).copied()))
    };
    let id = v.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str).map(id_pulito).unwrap_or_default();
    (nome, dettagli, id)
}

/// Collega l'account dei cookie: chiede al sito chi e', poi salva i cookie cifrati.
pub fn collega(cookie: &str, ferma: &Ferma) -> Esito<Account> {
    let cookie = pulisci_cookie(cookie)?;
    let v = chiedi(&cookie, "account/account_menu", json!({}), None, ferma)?;
    let testata = trova(&v, "activeAccountHeaderRenderer", FONDO).ok_or_else(scaduti)?;
    let pulito = |s: String, n: usize| s.chars().filter(|c| !c.is_control()).take(n).collect::<String>();
    let nome = pulito(pezzi(testata.get("accountName")), 80);
    let canale = pulito(pezzi(testata.get("channelHandle")).trim_start_matches('@').to_string(), 120);
    let utente = if canale.is_empty() { nome.clone() } else { canale };
    if utente.trim().is_empty() {
        return Err(scaduti());
    }
    let a = Account {
        id: format!("ytmusic|{utente}"),
        servizio: Servizio::YtMusic,
        nome: if nome.trim().is_empty() { utente.clone() } else { nome },
        indirizzo: String::new(),
        utente,
        ultima_ok: 0,
        errore: String::new(),
    };
    crate::spotify::chiavi::salva(&super::chiave(&a.id), &cookie)?;
    super::metti_account(a.clone())?;
    Ok(a)
}

/// Il primo oggetto con questa chiave, dovunque sia.
fn trova<'a>(v: &'a Value, chiave: &str, fondo: usize) -> Option<&'a Value> {
    match v {
        _ if fondo == 0 => None,
        Value::Object(m) => m.get(chiave).or_else(|| m.values().find_map(|x| trova(x, chiave, fondo - 1))),
        Value::Array(a) => a.iter().find_map(|x| trova(x, chiave, fondo - 1)),
        _ => None,
    }
}

/// Copia la raccolta: ogni parte per conto suo, quella che non si legge finisce in `saltate`.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::YtMusic)?;
    super::con_esito(&a, || {
        let cookie = super::token(&a.id)?;
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        // i brani piaciuti sono una playlist speciale: se non si legge, i cookie non valgono piu'
        avanza("ytmusic_piaciuti.csv");
        let piaciuti: Vec<Vec<String>> = tutte(&cookie, "VLLM", ferma)?.iter().map(riga_brano).collect();
        esito.parti.push(("ytmusic_piaciuti.csv".to_string(), piaciuti.len()));
        file.push(("ytmusic_piaciuti.csv".to_string(), fai_csv(&COL_BRANI, &piaciuti)));

        let elenchi = [
            ("ytmusic_album.csv", "FEmusic_liked_albums"),
            ("ytmusic_artisti.csv", "FEmusic_library_corpus_track_artists"),
            ("ytmusic_iscrizioni.csv", "FEmusic_library_corpus_artists"),
        ];
        for (nome, pagina) in elenchi {
            avanza(nome);
            match tutte(&cookie, pagina, ferma) {
                Ok(voci) => {
                    let righe: Vec<Vec<String>> = voci.iter().map(riga_voce).filter(|(_, _, i)| !i.is_empty()).map(|(n, d, i)| vec![cella(&n), cella(&d), i]).collect();
                    esito.parti.push((nome.to_string(), righe.len()));
                    file.push((nome.to_string(), fai_csv(&COL_VOCI, &righe)));
                }
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => esito.saltate.push(nome.to_string()),
            }
        }

        avanza("ytmusic_cronologia.csv");
        match tutte(&cookie, "FEmusic_history", ferma) {
            Ok(voci) => {
                let righe: Vec<Vec<String>> = voci.iter().map(riga_brano).collect();
                esito.parti.push(("ytmusic_cronologia.csv".to_string(), righe.len()));
                file.push(("ytmusic_cronologia.csv".to_string(), fai_csv(&COL_BRANI, &righe)));
            }
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(_) => esito.saltate.push("ytmusic_cronologia.csv".to_string()),
        }

        avanza("ytmusic_playlist.csv");
        match tutte(&cookie, "FEmusic_liked_playlists", ferma) {
            Ok(voci) => {
                let (mut usati, mut righe_pl, mut fatte) = (HashSet::new(), Vec::new(), HashSet::new());
                for (nome, dettagli, pid) in voci.iter().map(riga_voce) {
                    // solo playlist vere: non il pulsante «nuova playlist», non i piaciuti (gia' copiati),
                    // non gli episodi salvati
                    if !pid.starts_with("VL") || pid == "VLLM" || pid == "VLSE" || !fatte.insert(pid.clone()) || fatte.len() > PLAYLIST_MASSIME {
                        continue;
                    }
                    let nome: String = nome.chars().filter(|c| !c.is_control()).collect();
                    avanza(&nome);
                    let brani = match tutte(&cookie, &pid, ferma) {
                        Ok(v) => v,
                        Err(Errore::Annullato) => return Err(Errore::Annullato),
                        Err(_) => {
                            esito.saltate.push(cella(&nome));
                            continue;
                        }
                    };
                    let f = super::nome_playlist(&nome, &mut usati);
                    let righe: Vec<Vec<String>> = brani.iter().map(riga_brano).collect();
                    righe_pl.push(vec![cella(&nome), righe.len().to_string(), cella(&dettagli), f.clone(), pid[2..].to_string()]);
                    file.push((f, fai_csv(&COL_BRANI, &righe)));
                }
                esito.parti.push(("ytmusic_playlist.csv".to_string(), righe_pl.len()));
                file.push(("ytmusic_playlist.csv".to_string(), fai_csv(&COL_PLAYLIST, &righe_pl)));
            }
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(_) => esito.saltate.push("ytmusic_playlist.csv".to_string()),
        }
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
