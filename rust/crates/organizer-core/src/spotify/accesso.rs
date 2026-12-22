// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il login di un profilo: PKCE S256 nel browser di chi usa il programma.
//!
//! - La password si scrive solo su accounts.spotify.com: il programma non ne vede mai una.
//! - Ascolto su `127.0.0.1` con una porta libera (Spotify accetta per il loopback la stessa URI
//!   registrata con un'altra porta: provato il 19/12/2026), aperto solo durante il login e
//!   chiuso subito dopo. Si accetta solo una GET su `/` con `Host` giusto; righe con un tetto.
//! - `state` casuale e monouso, verificatore PKCE casuale: un ritorno che non e' il nostro si
//!   ignora. Il login si puo' sempre fermare.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::api::{self, Problema};
use super::{ACCOUNTS, API, PERMESSI};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::rete;

/// Quanto si aspetta il login nel browser.
pub const ATTESA: Duration = Duration::from_secs(15 * 60);
/// Byte massimi della richiesta che torna dal browser.
const TETTO_RIGA: usize = 8 * 1024;

/// base64url senza `=` (RFC 7636).
pub(crate) fn base64url(dati: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(dati.len().div_ceil(3) * 4);
    for pezzo in dati.chunks(3) {
        let b = [pezzo[0], pezzo.get(1).copied().unwrap_or(0), pezzo.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let quanti = pezzo.len() + 1;
        for i in 0..quanti {
            let k = usize::try_from((n >> (18 - 6 * i)) & 63).unwrap_or(0);
            out.push(char::from(A[k]));
        }
    }
    out
}

pub(crate) fn casuale(byte: usize) -> Esito<String> {
    let mut v = Zeroizing::new(vec![0u8; byte]);
    getrandom::fill(&mut v).map_err(|_| Errore::esecuzione(t("Numeri casuali non disponibili.")))?;
    Ok(base64url(&v))
}

/// La sfida PKCE di un verificatore.
pub fn sfida(verifica: &str) -> String {
    base64url(&Sha256::digest(verifica.as_bytes()))
}

/// Un login in attesa: l'indirizzo da aprire nel browser e l'ascolto locale.
pub struct Login {
    /// l'indirizzo di Spotify da aprire nel browser
    pub url: String,
    ascolto: TcpListener,
    porta: u16,
    stato: Zeroizing<String>,
    verifica: Zeroizing<String>,
    client_id: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").field("porta", &self.porta).finish_non_exhaustive()
    }
}

/// Cosa da' un login riuscito.
pub struct Collegato {
    pub id: String,
    pub nome: String,
    pub rinnovo: Zeroizing<String>,
    /// il token d'accesso del login (un'ora): l'import lo usa e non salva niente
    pub accesso: Zeroizing<String>,
}

impl std::fmt::Debug for Collegato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Collegato").field("id", &self.id).field("nome", &self.nome).finish_non_exhaustive()
    }
}

/// Prepara un login: porta libera, `state` e verificatore nuovi. `altro_profilo` = mostra sempre
/// la scelta dell'account su Spotify (per collegare un secondo profilo dallo stesso browser).
pub fn prepara(client_id: &str, altro_profilo: bool) -> Esito<Login> {
    prepara_con(client_id, altro_profilo, PERMESSI)
}

/// Come [`prepara`] con i permessi dati (l'import chiede anche quelli di scrittura, solo per sé).
pub fn prepara_con(client_id: &str, altro_profilo: bool, permessi: &str) -> Esito<Login> {
    let ascolto = TcpListener::bind(("127.0.0.1", 0))?;
    let porta = ascolto.local_addr()?.port();
    ascolto.set_nonblocking(true)?;
    let stato = Zeroizing::new(casuale(24)?);
    let verifica = Zeroizing::new(casuale(64)?);
    let ritorno = format!("http://127.0.0.1:{porta}/");
    let sfida = sfida(&verifica);
    let mut campi = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("scope", permessi),
        ("code_challenge_method", "S256"),
        ("code_challenge", sfida.as_str()),
        ("redirect_uri", ritorno.as_str()),
        ("state", stato.as_str()),
    ];
    if altro_profilo {
        campi.push(("show_dialog", "true"));
    }
    let url = format!("{ACCOUNTS}/authorize?{}", rete::codifica_query(&campi));
    Ok(Login { url, ascolto, porta, stato, verifica, client_id: client_id.to_string() })
}

/// `a%20b+c` = `a b c` (query di un indirizzo).
pub(crate) fn decodifica(testo: &str) -> String {
    let b = testo.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' => {
                match b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(x) => {
                        out.push(x);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            x => out.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Cosa contiene la richiesta arrivata dal browser.
#[derive(Debug, PartialEq, Eq)]
enum Ritorno {
    /// Non e' il ritorno di Spotify (altro percorso, altro host, metodo, `state` diverso).
    Estraneo,
    Annullato,
    Codice(String),
}

/// Legge la prima riga e l'`Host` della richiesta e decide.
fn leggi_ritorno(testo: &str, porta: u16, stato: &str) -> Ritorno {
    let mut righe = testo.split("\r\n");
    let prima = righe.next().unwrap_or_default();
    let mut pezzi = prima.split(' ');
    let (metodo, bersaglio) = (pezzi.next().unwrap_or_default(), pezzi.next().unwrap_or_default());
    let host = righe
        .filter_map(|r| r.split_once(':'))
        .find(|(n, _)| n.trim().eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default();
    if metodo != "GET" || ![format!("127.0.0.1:{porta}"), format!("localhost:{porta}")].contains(&host) {
        return Ritorno::Estraneo;
    }
    let (percorso, query) = bersaglio.split_once('?').unwrap_or((bersaglio, ""));
    if percorso != "/" {
        return Ritorno::Estraneo;
    }
    let mut codice = None;
    let mut errore = false;
    let mut suo_stato = None;
    for coppia in query.split('&') {
        let (k, v) = coppia.split_once('=').unwrap_or((coppia, ""));
        match k {
            "code" => codice = Some(decodifica(v)),
            "error" => errore = true,
            "state" => suo_stato = Some(decodifica(v)),
            _ => {}
        }
    }
    // confronto senza scorciatoie: la durata non dice quanti caratteri tornano
    let giusto = suo_stato.is_some_and(|s| {
        s.len() == stato.len() && s.bytes().zip(stato.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
    });
    if !giusto {
        return Ritorno::Estraneo;
    }
    match (codice, errore) {
        (_, true) => Ritorno::Annullato,
        (Some(c), false) if !c.is_empty() && c.len() < 4096 => Ritorno::Codice(c),
        _ => Ritorno::Estraneo,
    }
}

fn rispondi(c: &mut TcpStream, codice: u16, testo: &str) {
    let corpo = format!(
        "<!doctype html><html><head><meta charset=utf-8><title>Organizer</title></head>\
         <body style=\"font:16px system-ui,sans-serif;margin:48px\"><p>{}</p></body></html>",
        testo.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    );
    let stato = if codice == 200 { "200 OK" } else { "404 Not Found" };
    let _ = write!(
        c,
        "HTTP/1.1 {stato}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{corpo}",
        corpo.len()
    );
    let _ = c.flush();
}

/// La richiesta di una connessione, fino alla riga vuota (con un tetto e un tempo massimo).
fn leggi_richiesta(c: &mut TcpStream) -> Option<String> {
    c.set_nonblocking(false).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut dati = Vec::new();
    let mut pezzo = [0u8; 1024];
    while dati.len() < TETTO_RIGA {
        let n = c.read(&mut pezzo).ok()?;
        if n == 0 {
            break;
        }
        dati.extend_from_slice(pezzo.get(..n)?);
        if dati.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(dati).ok()
}

/// Aspetta sull'ascolto locale il ritorno dal browser (al massimo `entro`) e da' il codice; il
/// `state` deve tornare uguale. Anche per i login degli altri servizi (Tidal, YouTube).
pub(crate) fn aspetta_codice(ascolto: &TcpListener, porta: u16, stato: &str, ferma: &Ferma, entro: Duration) -> Esito<Zeroizing<String>> {
    let inizio = Instant::now();
    loop {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if inizio.elapsed() > entro {
            return Err(Errore::valore(t("Login non completato in tempo: riprova.")));
        }
        match ascolto.accept() {
            Ok((mut c, _)) => {
                let Some(testo) = leggi_richiesta(&mut c) else { continue };
                match leggi_ritorno(&testo, porta, stato) {
                    Ritorno::Codice(codice) => {
                        rispondi(&mut c, 200, &t("Profilo collegato: puoi chiudere questa scheda e tornare a Organizer."));
                        return Ok(Zeroizing::new(codice));
                    }
                    Ritorno::Annullato => {
                        rispondi(&mut c, 200, &t("Login annullato: puoi chiudere questa scheda."));
                        return Err(Errore::valore(t("Login annullato.")));
                    }
                    Ritorno::Estraneo => rispondi(&mut c, 404, "404"),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(150)),
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
}

impl Login {
    /// L'indirizzo di ritorno di questo login.
    pub fn ritorno(&self) -> String {
        format!("http://127.0.0.1:{}/", self.porta)
    }

    /// Aspetta il ritorno dal browser (al massimo `entro`), poi scambia il codice col token e
    /// legge chi e' l'utente. L'ascolto si chiude comunque all'uscita.
    pub fn aspetta(self, ferma: &Ferma, entro: Duration) -> Esito<Collegato> {
        let codice = aspetta_codice(&self.ascolto, self.porta, &self.stato, ferma, entro)?;
        drop(self.ascolto);
        let ritorno = format!("http://127.0.0.1:{}/", self.porta);
        let v = api::token(
            &[
                ("grant_type", "authorization_code"),
                ("code", codice.as_str()),
                ("redirect_uri", &ritorno),
                ("client_id", &self.client_id),
                ("code_verifier", self.verifica.as_str()),
            ],
            ferma,
        )
        .map_err(|p| match p {
            Problema::Scaduto => Errore::valore(t("Spotify ha rifiutato il login: controlla il Client ID e l'indirizzo di ritorno.")),
            altro => altro.in_errore(),
        })?;
        let accesso = Zeroizing::new(v.get("access_token").and_then(Value::as_str).unwrap_or_default().to_string());
        let rinnovo = Zeroizing::new(v.get("refresh_token").and_then(Value::as_str).unwrap_or_default().to_string());
        if accesso.is_empty() || rinnovo.is_empty() {
            return Err(Errore::valore(t("Spotify non ha dato il token d'accesso.")));
        }
        let me = match api::get_con(&format!("{API}me"), &accesso, ferma) {
            Ok((c, v)) if (200..300).contains(&c) => v,
            Ok((403, _)) => {
                return Err(Errore::valore(t(
                    "Spotify non permette questo account all'app: aggiungilo fra gli utenti dell'app (al massimo 5) o usa un account Premium.",
                )));
            }
            Ok((c, _)) => return Err(Problema::Altro(format!("Spotify {c}")).in_errore()),
            Err(p) => return Err(p.in_errore()),
        };
        let id = me.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        if id.is_empty() {
            return Err(Errore::valore(t("Spotify non ha detto chi e' l'utente.")));
        }
        let nome = me.get("display_name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(&id);
        let nome: String = nome.chars().filter(|c| !c.is_control()).take(80).collect();
        Ok(Collegato { id, nome, rinnovo, accesso })
    }
}

#[cfg(test)]
pub(crate) mod per_prove {
    pub(crate) use super::{base64url, decodifica};

    /// Il controllo del ritorno, per i collaudi.
    pub fn ritorno(testo: &str, porta: u16, stato: &str) -> Option<Result<String, ()>> {
        match super::leggi_ritorno(testo, porta, stato) {
            super::Ritorno::Estraneo => None,
            super::Ritorno::Annullato => Some(Err(())),
            super::Ritorno::Codice(c) => Some(Ok(c)),
        }
    }
}
