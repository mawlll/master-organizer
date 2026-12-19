// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Tidal senza creare un'app da sviluppatore: login con un codice (come su una TV) e lettura
//! dei preferiti e delle playlist dall'API interna `api.tidal.com/v1`. Sta fra i servizi «non
//! ufficiali»: usa l'identita' di un'app di Tidal, non una data da Tidal a questo programma.
//! Tidal la puo' chiudere quando vuole. La strada ufficiale e' `tidal.rs` («Servizi con API»).
//!
//! - Si chiede il solo permesso di lettura (`r_usr`); le richieste sono solo GET.
//! - Il token di rinnovo si salva cifrato fra le chiavi; mai password, mai l'email dell'account.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::Value;
use zeroize::Zeroizing;

use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi, codifica_query};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://api.tidal.com/v1";
pub const ACCESSO: &str = "https://auth.tidal.com/v1/oauth2";
/// L'identita' dell'app con cui ci si presenta a Tidal: la stessa, pubblica da anni, della
/// libreria libera python-tidal (tidalapi). Non e' un segreto di chi usa il programma.
const APP: &str = "fX2JxdmntZWK0ixT";
const APP_FIRMA: &str = "1Nn9AfDAjxrgJFJbKNWLeAyKGVGmINuXPPLHVXAvxAg=";
const PERMESSI: &str = "r_usr";
const LIMITE: usize = 100;
const PAGINE: usize = 500;
const PLAYLIST_MASSIME: usize = 1_000;
const TETTO: usize = 8 * 1024 * 1024;

const COL_BRANI: [&str; 8] = ["Titolo", "Artista", "Album", "Durata", "Aggiunto", "ISRC", "Indirizzo", "Id"];
const COL_ALBUM: [&str; 7] = ["Titolo", "Artista", "Brani", "Uscita", "Aggiunto", "Indirizzo", "Id"];
const COL_ARTISTI: [&str; 4] = ["Nome", "Aggiunto", "Indirizzo", "Id"];
const COL_PLAYLIST: [&str; 5] = ["Nome", "Brani", "Propria", "File", "Id"];

fn posta(punto: &str, campi: &[(&str, &str)], ferma: &Ferma) -> Esito<(u16, Value)> {
    let r = Richiesta::post(&format!("{ACCESSO}/{punto}"), codifica_query(campi).into_bytes())
        .intestazione("Content-Type", "application/x-www-form-urlencoded")
        .intestazione("Accept", "application/json")
        .tempo(Duration::from_secs(30))
        .rimandi(Rimandi::Nessuno);
    super::chiama(&r, "Tidal", ferma)
}

fn leggi(accesso: &str, percorso: &str, ferma: &Ferma) -> Esito<Value> {
    let r = Richiesta::get(&format!("{API}{percorso}"))
        .intestazione("Authorization", &format!("Bearer {accesso}"))
        .intestazione("Accept", "application/json")
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno);
    match super::chiama(&r, "Tidal", ferma)? {
        (200, v) => Ok(v),
        (401 | 403, _) => Err(Errore::valore(t("Tidal non accetta piu' questo accesso: collega di nuovo l'account."))),
        (c, _) => Err(Errore::valore(tf("Tidal ha risposto {0}.", &[&c]))),
    }
}

fn preso(v: &Value, k: &str) -> Zeroizing<String> {
    Zeroizing::new(v.get(k).and_then(Value::as_str).unwrap_or_default().to_string())
}

/// Chi e' l'utente del token: numero e paese (il paese serve a ogni lettura).
fn sessione(accesso: &str, ferma: &Ferma) -> Esito<(String, String)> {
    let v = leggi(accesso, "/sessions", ferma)?;
    let numero = v.get("userId").and_then(Value::as_u64).map(|n| n.to_string()).unwrap_or_default();
    let paese: String = v.get("countryCode").and_then(Value::as_str).unwrap_or("").chars().filter(char::is_ascii_alphabetic).take(2).collect();
    if numero.is_empty() || paese.len() != 2 {
        return Err(Errore::valore(t("Risposta di Tidal inattesa.")));
    }
    Ok((numero, paese.to_ascii_uppercase()))
}

/// Collega con un codice: `mostra(indirizzo, codice)` lo fa vedere, poi si aspetta la conferma.
pub fn collega(ferma: &Ferma, mostra: &dyn Fn(&str, &str) -> Esito<()>) -> Esito<Account> {
    let v = match posta("device_authorization", &[("client_id", APP), ("scope", PERMESSI)], ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("Tidal ha risposto {0}: questa strada non ufficiale potrebbe essere stata chiusa.", &[&c]))),
    };
    let campo = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let (codice, utente) = (campo("deviceCode"), campo("userCode"));
    if codice.is_empty() || utente.is_empty() || utente.len() > 12 || !utente.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Errore::valore(t("Risposta di Tidal inattesa.")));
    }
    // l'indirizzo e' sempre quello di Tidal, mai uno preso dalla risposta
    mostra("https://link.tidal.com", &utente)?;
    let scade = Duration::from_secs(v.get("expiresIn").and_then(Value::as_u64).unwrap_or(300).min(900));
    let passo = Duration::from_secs(v.get("interval").and_then(Value::as_u64).unwrap_or(2).clamp(2, 30));
    let inizio = Instant::now();
    let tk = loop {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if inizio.elapsed() > scade {
            return Err(Errore::valore(t("Codice non confermato in tempo: riprova.")));
        }
        super::dormi(passo);
        let campi = [("client_id", APP), ("client_secret", APP_FIRMA), ("device_code", codice.as_str()), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("scope", PERMESSI)];
        match posta("token", &campi, ferma)? {
            (200, v) => break v,
            (400, v) if v.get("error").and_then(Value::as_str) == Some("authorization_pending") => {}
            (400, v) if v.get("error").and_then(Value::as_str) == Some("expired_token") => return Err(Errore::valore(t("Codice non piu' valido: riprova."))),
            (c, _) => return Err(Errore::valore(tf("Tidal ha risposto {0}.", &[&c]))),
        }
    };
    let (accesso, rinnovo) = (preso(&tk, "access_token"), preso(&tk, "refresh_token"));
    let (numero, _) = sessione(&accesso, ferma)?;
    if rinnovo.is_empty() {
        return Err(Errore::valore(t("Tidal non ha dato il token di rinnovo.")));
    }
    // il nome utente di Tidal e' quasi sempre l'email: non si salva, basta il numero
    let a = Account {
        id: format!("tidalapp|{numero}"),
        servizio: Servizio::TidalApp,
        nome: format!("Tidal {numero}"),
        indirizzo: String::new(),
        utente: numero,
        ultima_ok: 0,
        errore: String::new(),
    };
    crate::spotify::chiavi::salva(&super::chiave(&a.id), &rinnovo)?;
    super::metti_account(a.clone())?;
    Ok(a)
}

/// Un token d'accesso fresco dal token di rinnovo salvato.
fn rinnova(id: &str, ferma: &Ferma) -> Esito<Zeroizing<String>> {
    let rinnovo = super::token(id)?;
    let campi = [("grant_type", "refresh_token"), ("refresh_token", rinnovo.as_str()), ("client_id", APP), ("client_secret", APP_FIRMA)];
    match posta("token", &campi, ferma)? {
        (200, v) => {
            let accesso = preso(&v, "access_token");
            if accesso.is_empty() {
                return Err(Errore::valore(t("Risposta di Tidal inattesa.")));
            }
            Ok(accesso)
        }
        (400 | 401, _) => Err(Errore::valore(t("Tidal non accetta piu' questo accesso: collega di nuovo l'account."))),
        (c, _) => Err(Errore::valore(tf("Tidal ha risposto {0}.", &[&c]))),
    }
}

/// Tutte le pagine di un elenco (`items`, `totalNumberOfItems`).
fn tutte(accesso: &str, percorso: &str, paese: &str, ferma: &Ferma) -> Esito<Vec<Value>> {
    let mut voci = Vec::new();
    for pagina in 0..PAGINE {
        let sep = if percorso.contains('?') { '&' } else { '?' };
        let v = leggi(accesso, &format!("{percorso}{sep}countryCode={paese}&limit={LIMITE}&offset={}", pagina * LIMITE), ferma)?;
        let elenco = v.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = elenco.len();
        voci.extend(elenco);
        let totale = v.get("totalNumberOfItems").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        if n == 0 || voci.len() >= totale {
            break;
        }
    }
    Ok(voci)
}

fn testo(v: &Value, p: &str) -> String {
    match v.pointer(p) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Gli artisti di un brano o di un album, in una cella.
fn artisti(v: &Value) -> String {
    let nomi: Vec<&str> = v.get("artists").and_then(Value::as_array).into_iter().flatten().filter_map(|a| a.get("name").and_then(Value::as_str)).collect();
    if nomi.is_empty() {
        return testo(v, "/artist/name");
    }
    crate::esporta::cella(&nomi.join(", ").chars().filter(|c| !c.is_control()).collect::<String>())
}

/// L'indirizzo di una voce: costruito dal suo numero, mai copiato dalla risposta.
fn indirizzo(tipo: &str, v: &Value) -> String {
    match v.get("id").and_then(Value::as_u64) {
        Some(n) => format!("https://tidal.com/browse/{tipo}/{n}"),
        None => String::new(),
    }
}

/// La data com'e' scritta da Tidal (`2024-05-01T10:00:00.000+0000`): solo il giorno.
fn giorno(v: &Value, p: &str) -> String {
    let s = testo(v, p);
    let g: String = s.chars().take(10).collect();
    if g.len() == 10 && g.bytes().all(|b| b.is_ascii_digit() || b == b'-') { g } else { String::new() }
}

/// Un brano: `voce` e' la riga dell'elenco (`created`, `item`) o il brano stesso.
fn riga_brano(voce: &Value) -> Vec<String> {
    let b = voce.get("item").unwrap_or(voce);
    vec![testo(b, "/title"), artisti(b), testo(b, "/album/title"), testo(b, "/duration"), giorno(voce, "/created"), testo(b, "/isrc"), indirizzo("track", b), testo(b, "/id")]
}

/// L'id di una playlist: un UUID.
fn uuid(v: &Value) -> Option<String> {
    let s = v.get("uuid")?.as_str()?;
    (s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).then(|| s.to_string())
}

/// Copia preferiti e playlist; la parte che non si legge finisce in `saltate`.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::TidalApp)?;
    super::con_esito(&a, || {
        let accesso = rinnova(&a.id, ferma)?;
        let (numero, paese) = sessione(&accesso, ferma)?;
        if numero != a.utente {
            return Err(Errore::valore(t("Questo accesso e' di un altro account Tidal: collega di nuovo l'account.")));
        }
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        let parti: [super::deezer::Parte; 3] = [
            ("tidalapp_brani.csv", "tracks", &COL_BRANI, riga_brano),
            ("tidalapp_album.csv", "albums", &COL_ALBUM, |v| {
                let b = v.get("item").unwrap_or(v);
                vec![testo(b, "/title"), artisti(b), testo(b, "/numberOfTracks"), giorno(b, "/releaseDate"), giorno(v, "/created"), indirizzo("album", b), testo(b, "/id")]
            }),
            ("tidalapp_artisti.csv", "artists", &COL_ARTISTI, |v| {
                let b = v.get("item").unwrap_or(v);
                vec![testo(b, "/name"), giorno(v, "/created"), indirizzo("artist", b), testo(b, "/id")]
            }),
        ];
        for (nome, cosa, colonne, riga) in parti {
            avanza(nome);
            match tutte(&accesso, &format!("/users/{numero}/favorites/{cosa}?order=DATE&orderDirection=DESC"), &paese, ferma) {
                Ok(voci) => {
                    let righe: Vec<Vec<String>> = voci.iter().map(riga).collect();
                    esito.parti.push((nome.to_string(), righe.len()));
                    file.push((nome.to_string(), fai_csv(colonne, &righe)));
                }
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => esito.saltate.push(cosa.to_string()),
            }
        }
        // playlist proprie, poi quelle degli altri messe fra i preferiti
        avanza("tidalapp_playlist.csv");
        let mut playlist: Vec<(Value, bool)> = Vec::new();
        for (percorso, propria) in [(format!("/users/{numero}/playlists"), true), (format!("/users/{numero}/favorites/playlists"), false)] {
            match tutte(&accesso, &percorso, &paese, ferma) {
                Ok(v) => playlist.extend(v.into_iter().map(|p| (p.get("item").cloned().unwrap_or(p), propria))),
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => esito.saltate.push(if propria { "playlists" } else { "favorites/playlists" }.to_string()),
            }
        }
        let (mut usati, mut righe_pl, mut fatte) = (HashSet::new(), Vec::new(), HashSet::new());
        for (p, propria) in &playlist {
            let Some(pid) = uuid(p) else { continue };
            if !fatte.insert(pid.clone()) || fatte.len() > PLAYLIST_MASSIME {
                continue;
            }
            let nome = testo(p, "/title");
            avanza(&nome);
            let brani = match tutte(&accesso, &format!("/playlists/{pid}/items"), &paese, ferma) {
                Ok(v) => v,
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => {
                    esito.saltate.push(nome.clone());
                    continue;
                }
            };
            let f = super::nome_playlist(&nome, &mut usati);
            // nelle playlist ci sono anche i video: qui solo i brani
            let righe: Vec<Vec<String>> = brani.iter().filter(|b| b.get("type").and_then(Value::as_str).is_none_or(|t| t == "track")).map(riga_brano).collect();
            righe_pl.push(vec![nome, righe.len().to_string(), propria.to_string(), f.clone(), pid]);
            file.push((f, fai_csv(&COL_BRANI, &righe)));
        }
        esito.parti.push(("tidalapp_playlist.csv".to_string(), righe_pl.len()));
        file.push(("tidalapp_playlist.csv".to_string(), fai_csv(&COL_PLAYLIST, &righe_pl)));
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
