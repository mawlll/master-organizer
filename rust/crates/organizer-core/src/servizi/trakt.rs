// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Trakt con l'API ufficiale, sola lettura: cronologia di film ed episodi, voti, watchlist,
//! collezione e liste personali.
//!
//! Login a codice (device flow): Organizer mostra un codice, l'utente lo scrive su trakt.tv/activate.
//! Serve l'app dell'utente (developer.trakt.tv > My Apps): basta il Client ID. Dal 02/10/2026 le app
//! nuove non hanno client secret (PKCE, trakt/trakt-api PR #974): se ne esiste uno (app vecchie) si
//! manda, cifrato su questo PC, altrimenti no. Login e token su auth.trakt.tv, i dati su api.trakt.tv.
//! Token d'accesso di 24 ore, rinnovo a ogni copia. Paginazione `page`/`limit`: si legge finche'
//! una pagina arriva corta. Da provare sul vero: serve un account Trakt.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::oauth::{Fornitore, Sessione};
use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://api.trakt.tv";
/// Login, codici e token (documentazione ufficiale dopo la PR #974).
pub const ACCESSO: &str = "https://auth.trakt.tv";

pub const FORNITORE: Fornitore = Fornitore {
    servizio: Servizio::Trakt,
    app: "Trakt",
    autorizza: "https://auth.trakt.tv/oauth/authorize",
    token: "https://auth.trakt.tv/oauth/token",
    permessi: "",
    extra: &[],
    con_segreto: false,
    corpo_json: true,
    ritorno: "127.0.0.1",
};

const LIMITE: usize = 100;
const PAGINE: usize = 2_000;

const COL_VISTI: [&str; 11] = ["Data", "Tipo", "Titolo", "Anno", "Serie", "Stagione", "Episodio", "IMDb", "TMDb", "TVDb", "Trakt"];
const COL_VOTI: [&str; 11] = ["Data", "Tipo", "Titolo", "Anno", "Serie", "Stagione", "Episodio", "Voto", "IMDb", "TMDb", "Trakt"];
const COL_LISTE: [&str; 5] = ["Nome", "Descrizione", "Voci", "File", "Id"];

fn intestazioni(cid: &str) -> Vec<(String, String)> {
    vec![("trakt-api-version".into(), "2".into()), ("trakt-api-key".into(), cid.to_string())]
}

fn posta(url: &str, corpo: &Value, ferma: &Ferma) -> Esito<(u16, Value)> {
    let r = Richiesta::post(url, corpo.to_string().into_bytes())
        .intestazione("Content-Type", "application/json")
        .intestazione("Accept", "application/json")
        .tempo(Duration::from_secs(30))
        .rimandi(Rimandi::Nessuno);
    super::chiama(&r, "Trakt", ferma)
}

/// Le attese finte dei collaudi passano da `servizi.dormi`.
fn aspetta(d: Duration) {
    if let Some(finto) = crate::innesto!("servizi.dormi", super::DormiFinto) {
        return finto(d);
    }
    std::thread::sleep(d);
}

/// Collega un account: chiede un codice, `mostra(indirizzo, codice)` lo fa vedere all'utente,
/// poi aspetta che l'utente lo confermi su Trakt (al massimo quanto dice Trakt, 10 minuti).
pub fn collega(ferma: &Ferma, mostra: &dyn Fn(&str, &str) -> Esito<()>) -> Esito<Account> {
    let cid = super::oauth::client_id("Trakt")?;
    let sec = super::oauth::segreto("Trakt");
    let v = match posta(&format!("{ACCESSO}/oauth/device/code"), &json!({ "client_id": cid }), ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("Trakt ha risposto {0}: controlla il Client ID.", &[&c]))),
    };
    let campo = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let (codice, utente, indirizzo) = (campo("device_code"), campo("user_code"), campo("verification_url"));
    if codice.is_empty() || utente.is_empty() || !indirizzo.starts_with("https://") {
        return Err(Errore::valore(t("Risposta di Trakt inattesa.")));
    }
    mostra(&indirizzo, &utente)?;
    let scade = Duration::from_secs(v.get("expires_in").and_then(Value::as_u64).unwrap_or(600).min(1800));
    let mut passo = Duration::from_secs(v.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(1, 60));
    let inizio = Instant::now();
    let tk = loop {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if inizio.elapsed() > scade {
            return Err(Errore::valore(t("Codice non confermato in tempo: riprova.")));
        }
        aspetta(passo);
        let mut corpo = json!({ "code": codice, "client_id": cid });
        if let (Some(s), Some(m)) = (&sec, corpo.as_object_mut()) {
            m.insert("client_secret".into(), Value::String(s.as_str().to_string()));
        }
        match posta(&format!("{ACCESSO}/oauth/device/token"), &corpo, ferma)? {
            (200, v) => break v,
            (400, _) => {} // l'utente non ha ancora confermato
            (429, _) => passo += Duration::from_secs(1),
            (418, _) => return Err(Errore::valore(t("Hai rifiutato l'accesso su Trakt."))),
            (404 | 409 | 410, _) => return Err(Errore::valore(t("Codice non piu' valido: riprova."))),
            (c, _) => return Err(Errore::valore(tf("Trakt ha risposto {0}.", &[&c]))),
        }
    };
    let preso = |k: &str| zeroize::Zeroizing::new(tk.get(k).and_then(Value::as_str).unwrap_or_default().to_string());
    let (accesso, rinnovo) = (preso("access_token"), preso("refresh_token"));
    let r = Richiesta::get(&format!("{API}/users/settings"))
        .intestazione("Authorization", &format!("Bearer {}", accesso.as_str()))
        .intestazione("trakt-api-version", "2")
        .intestazione("trakt-api-key", &cid)
        .rimandi(Rimandi::Nessuno);
    let me = match super::chiama(&r, "Trakt", ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("Trakt ha risposto {0} chiedendo chi e' l'utente.", &[&c]))),
    };
    let slug = me.pointer("/user/ids/slug").and_then(Value::as_str).unwrap_or_default();
    let nome = me.pointer("/user/username").and_then(Value::as_str).unwrap_or(slug);
    super::nuovo_account(Servizio::Trakt, slug, nome, &rinnovo)
}

fn testo(v: &Value, p: &str) -> String {
    match v.pointer(p) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Tutte le pagine di un elenco. Un elenco che non e' a pagine torna intero alla prima: si
/// riconosce perche' la seconda pagina e' uguale alla prima.
fn tutte(s: &mut Sessione, percorso: &str, ferma: &Ferma) -> Esito<Vec<Value>> {
    let mut voci: Vec<Value> = Vec::new();
    let mut prima: Option<Value> = None;
    for pagina in 1..=PAGINE {
        let sep = if percorso.contains('?') { '&' } else { '?' };
        let v = match s.get(&format!("{API}{percorso}{sep}page={pagina}&limit={LIMITE}"), ferma)? {
            (200, v) => v,
            (420, _) => return Err(Errore::valore(t("Trakt: limite dell'account raggiunto."))),
            (c, _) => return Err(Errore::valore(tf("Trakt ha risposto {0}.", &[&c]))),
        };
        let elenco = v.as_array().cloned().unwrap_or_default();
        if pagina == 2 && elenco.first() == prima.as_ref() {
            break;
        }
        if pagina == 1 {
            prima = elenco.first().cloned();
        }
        let n = elenco.len();
        voci.extend(elenco);
        if n < LIMITE {
            break;
        }
    }
    Ok(voci)
}

/// Film, serie o episodio di una voce: (tipo, titolo, anno, serie, stagione, episodio, oggetto con gli id).
fn opera(v: &Value) -> (String, String, String, String, String, String, Value) {
    let tipo = testo(v, "/type");
    match tipo.as_str() {
        "episode" => {
            let e = v.get("episode").cloned().unwrap_or(Value::Null);
            (tipo, testo(&e, "/title"), testo(v, "/show/year"), testo(v, "/show/title"), testo(&e, "/season"), testo(&e, "/number"), e)
        }
        "show" | "season" => {
            let sh = v.get("show").cloned().unwrap_or(Value::Null);
            (tipo, testo(&sh, "/title"), testo(&sh, "/year"), String::new(), testo(v, "/season/number"), String::new(), sh)
        }
        _ => {
            let m = v.get("movie").cloned().unwrap_or(Value::Null);
            (tipo, testo(&m, "/title"), testo(&m, "/year"), String::new(), String::new(), String::new(), m)
        }
    }
}

fn riga_visto(v: &Value, quando: &str) -> Vec<String> {
    let (tipo, titolo, anno, serie, stagione, episodio, o) = opera(v);
    vec![testo(v, quando), tipo, titolo, anno, serie, stagione, episodio, testo(&o, "/ids/imdb"), testo(&o, "/ids/tmdb"), testo(&o, "/ids/tvdb"), testo(&o, "/ids/trakt")]
}

/// Copia un account Trakt.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::Trakt)?;
    super::con_esito(&a, || {
        let mut s = Sessione::apri(FORNITORE, &a.id, ferma)?;
        s.intestazioni = intestazioni(&super::oauth::client_id("Trakt")?);
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        let parti: [(&str, &[&str], &str); 4] = [
            ("trakt_cronologia.csv", &["/sync/history/movies", "/sync/history/episodes"], "/watched_at"),
            ("trakt_watchlist.csv", &["/sync/watchlist/movies", "/sync/watchlist/shows"], "/listed_at"),
            ("trakt_collezione.csv", &["/sync/collection/movies", "/sync/collection/shows"], "/collected_at"),
            ("trakt_voti.csv", &["/sync/ratings/movies", "/sync/ratings/shows", "/sync/ratings/episodes"], "/rated_at"),
        ];
        for (nome, percorsi, quando) in parti {
            avanza(nome);
            let mut righe = Vec::new();
            for p in percorsi {
                match tutte(&mut s, p, ferma) {
                    Ok(v) => righe.extend(v.iter().map(|x| {
                        let mut r = riga_visto(x, quando);
                        if nome == "trakt_voti.csv" {
                            // stesse colonne dei visti, col voto al posto di TVDb
                            r[9] = testo(x, "/rating");
                            r.swap(7, 9);
                            r.swap(8, 9);
                        }
                        r
                    })),
                    Err(Errore::Annullato) => return Err(Errore::Annullato),
                    Err(_) => esito.saltate.push((*p).to_string()),
                }
            }
            righe.sort_by(|x: &Vec<String>, y| y[0].cmp(&x[0]));
            let col: &[&str] = if nome == "trakt_voti.csv" { &COL_VOTI } else { &COL_VISTI };
            esito.parti.push((nome.to_string(), righe.len()));
            file.push((nome.to_string(), fai_csv(col, &righe)));
        }
        avanza(&t("liste"));
        let liste = tutte(&mut s, "/users/me/lists", ferma)?;
        let (mut usati, mut righe_l) = (HashSet::new(), Vec::new());
        for l in liste {
            let lid = testo(&l, "/ids/trakt");
            if lid.is_empty() || !lid.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let nome = testo(&l, "/name");
            let voci = match tutte(&mut s, &format!("/users/me/lists/{lid}/items"), ferma) {
                Ok(v) => v,
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => {
                    esito.saltate.push(nome.clone());
                    continue;
                }
            };
            let righe: Vec<Vec<String>> = voci.iter().map(|x| riga_visto(x, "/listed_at")).collect();
            let f = super::nome_playlist(&nome, &mut usati).replacen("playlist/", "liste/", 1);
            righe_l.push(vec![nome, testo(&l, "/description"), righe.len().to_string(), f.clone(), lid]);
            file.push((f, fai_csv(&COL_VISTI, &righe)));
        }
        esito.parti.push(("trakt_liste.csv".into(), righe_l.len()));
        file.push(("trakt_liste.csv".into(), fai_csv(&COL_LISTE, &righe_l)));
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
