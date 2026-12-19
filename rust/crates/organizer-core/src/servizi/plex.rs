// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Plex: cronologia di visione dei server dell'utente, sola lettura.
//!
//! Login col PIN di plex.tv (nessuna password in Organizer): si apre app.plex.tv nel browser,
//! l'utente accetta, Organizer riceve il token. I server si trovano con plex.tv (`resources`);
//! la cronologia si legge solo dai server di cui l'utente e' proprietario, e solo la sua
//! (account 1): mai la cronologia degli altri utenti del server. Da provare sul vero.

use std::time::{Duration, Instant};

use serde_json::Value;
use zeroize::Zeroizing;

use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi};
use crate::spotify::copia::fai_csv;

pub const PLEX_TV: &str = "https://plex.tv";
pub const RISORSE: &str = "https://clients.plex.tv/api/v2/resources?includeHttps=1";
const PRODOTTO: &str = "Master Organizer";
const PAGINA: usize = 500;
const MASSIMO: usize = 200_000;

const COL_VISTI: [&str; 7] = ["Data", "Tipo", "Titolo", "Serie", "Stagione", "Episodio", "Server"];

/// L'identita' di Organizer verso Plex (stabile per questo utente del PC).
fn cliente() -> String {
    crate::spotify::impronta(&format!("plex|{}", crate::ambiente::cartella_dati().display()))
}

fn richiesta(r: Richiesta, token: Option<&str>) -> Richiesta {
    let r = r
        .intestazione("Accept", "application/json")
        .intestazione("X-Plex-Product", PRODOTTO)
        .intestazione("X-Plex-Client-Identifier", &cliente())
        .tempo(Duration::from_secs(30))
        .rimandi(Rimandi::Nessuno);
    match token {
        Some(tk) => r.intestazione("X-Plex-Token", tk),
        None => r,
    }
}

fn aspetta(d: Duration) {
    if let Some(finto) = crate::innesto!("servizi.dormi", super::DormiFinto) {
        return finto(d);
    }
    std::thread::sleep(d);
}

/// Collega un account Plex col PIN: si apre app.plex.tv nel browser, si aspetta il consenso.
pub fn collega(ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Account> {
    let pin = match super::chiama(&richiesta(Richiesta::post(&format!("{PLEX_TV}/api/v2/pins?strong=true"), Vec::new()), None), "Plex", ferma)? {
        (200 | 201, v) => v,
        (c, _) => return Err(Errore::valore(tf("Plex ha risposto {0} chiedendo il PIN.", &[&c]))),
    };
    let id = pin.get("id").and_then(Value::as_u64).ok_or_else(|| Errore::valore(t("Risposta di Plex inattesa.")))?;
    let codice = pin.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
    if codice.is_empty() || !codice.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Errore::valore(t("Risposta di Plex inattesa.")));
    }
    let query = crate::rete::codifica_query(&[("clientID", &cliente()), ("code", &codice), ("context[device][product]", PRODOTTO)]);
    apri(&format!("https://app.plex.tv/auth#?{query}"))?;
    let inizio = Instant::now();
    let token = loop {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if inizio.elapsed() > crate::spotify::accesso::ATTESA {
            return Err(Errore::valore(t("Login non completato in tempo: riprova.")));
        }
        aspetta(Duration::from_secs(2));
        match super::chiama(&richiesta(Richiesta::get(&format!("{PLEX_TV}/api/v2/pins/{id}")), None), "Plex", ferma)? {
            (200, v) => {
                if let Some(tk) = v.get("authToken").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    break Zeroizing::new(tk.to_string());
                }
            }
            (404, _) => return Err(Errore::valore(t("PIN di Plex scaduto: riprova."))),
            (c, _) => return Err(Errore::valore(tf("Plex ha risposto {0}.", &[&c]))),
        }
    };
    let me = match super::chiama(&richiesta(Richiesta::get(&format!("{PLEX_TV}/api/v2/user")), Some(&token)), "Plex", ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("Plex ha risposto {0} chiedendo chi e' l'utente.", &[&c]))),
    };
    let uid = me.get("id").map(|v| v.to_string()).unwrap_or_default();
    let nome = me.get("username").or_else(|| me.get("title")).and_then(Value::as_str).unwrap_or_default();
    super::nuovo_account(Servizio::Plex, &uid, nome, &token)
}

fn testo(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Un server dell'utente: nome, token del server, indirizzi da provare (prima quelli di casa).
struct Server {
    nome: String,
    token: Zeroizing<String>,
    indirizzi: Vec<String>,
}

fn server_propri(token: &str, ferma: &Ferma) -> Esito<Vec<Server>> {
    let v = match super::chiama(&richiesta(Richiesta::get(RISORSE), Some(token)), "Plex", ferma)? {
        (200, v) => v,
        (401, _) => return Err(Errore::valore(t("Accesso a Plex scaduto o revocato: collega di nuovo l'account."))),
        (c, _) => return Err(Errore::valore(tf("Plex ha risposto {0} elencando i server.", &[&c]))),
    };
    let mut fuori = Vec::new();
    for r in v.as_array().cloned().unwrap_or_default() {
        let server = r.get("provides").and_then(Value::as_str).is_some_and(|p| p.split(',').any(|x| x == "server"));
        if !server || r.get("owned").and_then(Value::as_bool) != Some(true) {
            continue; // solo i server propri: la cronologia degli altri non si legge
        }
        let mut conn: Vec<(bool, String)> = r
            .get("connections")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|c| c.get("relay").and_then(Value::as_bool) != Some(true))
            .filter_map(|c| {
                let uri = c.get("uri").and_then(Value::as_str)?.trim_end_matches('/').to_string();
                let buono = (uri.starts_with("https://") || uri.starts_with("http://")) && !uri.contains(['@', '?', '#', ' ']);
                buono.then(|| (c.get("local").and_then(Value::as_bool) != Some(true), uri))
            })
            .collect();
        conn.sort();
        fuori.push(Server {
            nome: testo(&r, "name"),
            token: Zeroizing::new(r.get("accessToken").and_then(Value::as_str).unwrap_or(token).to_string()),
            indirizzi: conn.into_iter().map(|(_, u)| u).collect(),
        });
    }
    Ok(fuori)
}

/// La cronologia dell'utente proprietario (account 1) di un server.
fn cronologia(s: &Server, ferma: &Ferma) -> Esito<Vec<Vec<String>>> {
    let mut ultimo_errore = Errore::valore(tf("Server Plex «{0}» non raggiungibile.", &[&s.nome]));
    for base in &s.indirizzi {
        let mut righe = Vec::new();
        let esito: Esito<()> = (|| {
            loop {
                let url = format!(
                    "{base}/status/sessions/history/all?sort=viewedAt:desc&accountID=1&X-Plex-Container-Start={}&X-Plex-Container-Size={PAGINA}",
                    righe.len()
                );
                let v = match super::chiama(&richiesta(Richiesta::get(&url), Some(&s.token)), "Plex", ferma)? {
                    (200, v) => v,
                    (c, _) => return Err(Errore::valore(tf("Il server Plex ha risposto {0}.", &[&c]))),
                };
                let voci = v.pointer("/MediaContainer/Metadata").and_then(Value::as_array).cloned().unwrap_or_default();
                let n = voci.len();
                for m in voci {
                    if m.get("accountID").and_then(Value::as_u64).is_some_and(|a| a != 1) {
                        continue;
                    }
                    let quando = m
                        .get("viewedAt")
                        .and_then(Value::as_i64)
                        .and_then(|u| chrono::DateTime::from_timestamp(u, 0))
                        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
                        .unwrap_or_default();
                    righe.push(vec![quando, testo(&m, "type"), testo(&m, "title"), testo(&m, "grandparentTitle"), testo(&m, "parentIndex"), testo(&m, "index"), s.nome.clone()]);
                }
                if n < PAGINA || righe.len() >= MASSIMO {
                    return Ok(());
                }
            }
        })();
        match esito {
            Ok(()) => return Ok(righe),
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(e) => ultimo_errore = e,
        }
    }
    Err(ultimo_errore)
}

/// Copia un account Plex: la cronologia di ogni server proprio.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::Plex)?;
    super::con_esito(&a, || {
        let token = super::token(&a.id)?;
        let mut esito = EsitoCopia::default();
        let mut righe = Vec::new();
        let server = server_propri(&token, ferma)?;
        if server.is_empty() {
            return Err(Errore::valore(t("Nessun server Plex di tua proprieta' su questo account.")));
        }
        for s in &server {
            avanza(&s.nome);
            match cronologia(s, ferma) {
                Ok(r) => righe.extend(r),
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => esito.saltate.push(s.nome.clone()),
            }
        }
        righe.sort_by(|x: &Vec<String>, y| y[0].cmp(&x[0]));
        esito.parti.push(("plex_visti.csv".into(), righe.len()));
        let file = vec![("plex_visti.csv".to_string(), fai_csv(&COL_VISTI, &righe))];
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
