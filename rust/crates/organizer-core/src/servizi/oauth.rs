// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Login nel browser dell'utente (OAuth con PKCE e ritorno su 127.0.0.1, come Spotify) e chiamate
//! con rinnovo del token, per i servizi con API ufficiale (Tidal, YouTube; Trakt ha il suo login a
//! codice ma usa la stessa sessione).
//!
//! - Il Client ID e' quello dell'app dell'utente; un eventuale «client secret» (YouTube desktop,
//!   Trakt) sta cifrato fra le chiavi, mai in chiaro nelle impostazioni.
//! - Il token di rinnovo sta cifrato; quello d'accesso vive solo in memoria.

use std::net::TcpListener;
use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use super::{Servizio, chiama};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{self, Richiesta, Rimandi};
use crate::spotify::accesso::{aspetta_codice, casuale, sfida};

const TEMPO: Duration = Duration::from_secs(30);
const TETTO: usize = 16 * 1024 * 1024;

/// Come si entra in un servizio.
#[derive(Debug, Clone, Copy)]
pub struct Fornitore {
    pub servizio: Servizio,
    /// il nome dell'app dell'utente: per chi legge e per Client ID e secret salvati. La posta ne ha
    /// due (Gmail e Outlook), gli altri servizi quello del servizio
    pub app: &'static str,
    pub autorizza: &'static str,
    pub token: &'static str,
    pub permessi: &'static str,
    /// campi in piu' nella richiesta di consenso (es. `access_type=offline` di Google)
    pub extra: &'static [(&'static str, &'static str)],
    /// il servizio vuole anche il client secret (app desktop di Google, Trakt)
    pub con_segreto: bool,
    /// il server dei token vuole JSON invece del modulo urlencoded (Trakt)
    pub corpo_json: bool,
    /// il nome di questo computer nell'indirizzo di ritorno: `127.0.0.1`, o `localhost` per chi lo
    /// vuole cosi' (Microsoft; allora senza la barra finale). L'ascolto e' sempre su 127.0.0.1
    pub ritorno: &'static str,
}

/// Il nome del client secret fra le chiavi cifrate.
fn chiave_segreto(app: &str) -> String {
    format!("servizi|segreto|{}", app.to_lowercase())
}

/// Salva (o toglie, se vuoto) il client secret di un'app.
pub fn metti_segreto(app: &str, segreto: &str) -> Esito<()> {
    let segreto = segreto.trim();
    if segreto.is_empty() {
        return crate::spotify::chiavi::togli(&chiave_segreto(app));
    }
    if segreto.len() > 200 || segreto.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Errore::valore(t("Client secret non valido.")));
    }
    crate::spotify::chiavi::salva(&chiave_segreto(app), segreto)
}

/// Il client secret salvato, se c'e'.
pub fn segreto(app: &str) -> Option<Zeroizing<String>> {
    crate::spotify::chiavi::leggi(&chiave_segreto(app)).ok()
}

/// Il Client ID di un'app dalle impostazioni (vuoto = da impostare).
pub fn client_id(app: &str) -> Esito<String> {
    let id = super::carica()?.client.get(app).cloned().unwrap_or_default();
    if id.is_empty() {
        return Err(Errore::valore(tf("Manca il Client ID della tua app {0}: impostalo prima.", &[&app])));
    }
    Ok(id)
}

/// Salva il Client ID di un'app (lettere, cifre, `-_.`; vuoto = toglie). `true` = il secret salvato
/// era di un altro Client ID ed e' stato tolto: va rimesso.
pub fn metti_client_id(app: &str, id: &str) -> Esito<bool> {
    let id = id.trim();
    if id.len() > 200 || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(Errore::valore(t("Client ID non valido.")));
    }
    let prima = super::modifica(|i| {
        Ok(if id.is_empty() { i.client.remove(app) } else { i.client.insert(app.to_string(), id.to_string()) })
    })?;
    // un'altra app: il secret di quella vecchia farebbe solo rifiutare la nuova
    let tolto = prima.is_some_and(|p| p != id) && segreto(app).is_some();
    if tolto {
        metti_segreto(app, "")?;
    }
    Ok(tolto)
}

/// I token ricevuti.
pub struct Token {
    pub accesso: Zeroizing<String>,
    /// vuoto se il servizio non ne ha dato uno nuovo (si tiene quello di prima)
    pub rinnovo: Zeroizing<String>,
}

/// Perche' un token non e' arrivato.
pub(crate) enum NoToken {
    /// rete caduta o server occupato: fra poco puo' andare
    Passeggero(Errore),
    /// rifiutato, o fermato da chi usa il programma: riprovare non serve
    Definitivo(Errore),
}

impl From<NoToken> for Errore {
    fn from(n: NoToken) -> Self {
        match n {
            NoToken::Passeggero(e) | NoToken::Definitivo(e) => e,
        }
    }
}

/// Un POST al server dei token (form urlencoded): risposta JSON o errore leggibile.
fn chiedi_token(f: &Fornitore, campi: &[(&str, &str)], ferma: &Ferma) -> Result<Token, NoToken> {
    let (corpo, tipo) = if f.corpo_json {
        let m: serde_json::Map<String, Value> = campi.iter().map(|(k, v)| ((*k).to_string(), Value::String((*v).to_string()))).collect();
        (Zeroizing::new(Value::Object(m).to_string()), "application/json")
    } else {
        (Zeroizing::new(rete::codifica_query(campi)), "application/x-www-form-urlencoded")
    };
    let r = Richiesta::post(f.token, corpo.as_bytes().to_vec())
        .intestazione("Content-Type", tipo)
        .intestazione("Accept", "application/json")
        .tempo(TEMPO)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno);
    let risposta = chiama(&r, f.app, ferma).map_err(|e| if matches!(e, Errore::Annullato) { NoToken::Definitivo(e) } else { NoToken::Passeggero(e) })?;
    match risposta {
        (200, v) => {
            let preso = |k: &str| Zeroizing::new(v.get(k).and_then(Value::as_str).unwrap_or_default().to_string());
            let (accesso, rinnovo) = (preso("access_token"), preso("refresh_token"));
            if accesso.is_empty() {
                return Err(NoToken::Definitivo(Errore::valore(tf("{0} non ha dato il token d'accesso.", &[&f.app]))));
            }
            Ok(Token { accesso, rinnovo })
        }
        (400 | 401, v) => {
            // la colpa e' dell'app (Client ID o secret sbagliati), non dell'accesso: ricollegare non basta
            let app = matches!(v.get("error").and_then(Value::as_str), Some("invalid_client" | "unauthorized_client" | "invalid_request" | "deleted_client"));
            let testo = if app {
                tf("{0} non accetta la tua app: controlla Client ID e Client secret in «Imposta app…», poi collega di nuovo l'account.", &[&f.app])
            } else {
                tf("{0} ha rifiutato l'accesso: collega di nuovo l'account.", &[&f.app])
            };
            Err(NoToken::Definitivo(Errore::valore(format!("{testo}{}", motivo(&v)))))
        }
        (c, _) => {
            let e = Errore::valore(tf("{0} ha risposto {1} alla richiesta del token.", &[&f.app, &c]));
            Err(if c == 429 || c >= 500 { NoToken::Passeggero(e) } else { NoToken::Definitivo(e) })
        }
    }
}

/// Il codice del rifiuto (`invalid_grant`, `AADSTS70008`), mai il resto del testo: serve a capire
/// se e' scaduto l'accesso o se e' sbagliata l'app.
fn motivo(v: &Value) -> String {
    let preso = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
    let codice = preso("error");
    if codice.is_empty() || codice.len() > 40 || !codice.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return String::new();
    }
    let suo: String = match preso("error_description").split_once("AADSTS") {
        Some((_, n)) => n.chars().take_while(char::is_ascii_digit).take(10).collect(),
        None => String::new(),
    };
    if suo.is_empty() { format!(" ({codice})") } else { format!(" ({codice}, AADSTS{suo})") }
}

/// L'app registrata da chi usa il programma: un token di rinnovo vale solo con quella che l'ha avuto.
#[derive(Clone)]
pub struct App {
    pub id: String,
    pub segreto: Option<Zeroizing<String>>,
}

impl App {
    /// Quella delle impostazioni, per i collegamenti nuovi.
    pub fn attuale(app: &str) -> Esito<App> {
        // il secret si manda se c'e' (obbligatorio per chi lo chiede, facoltativo per Trakt: app vecchie)
        Ok(App { id: client_id(app)?, segreto: segreto(app) })
    }
}

/// Un token d'accesso nuovo da quello di rinnovo.
pub(crate) fn rinnova(f: &Fornitore, app: &App, rinnovo: &str, ferma: &Ferma) -> Result<Token, NoToken> {
    let mut campi = vec![("grant_type", "refresh_token"), ("refresh_token", rinnovo), ("client_id", app.id.as_str())];
    if let Some(s) = &app.segreto {
        campi.push(("client_secret", s.as_str()));
    }
    chiedi_token(f, &campi, ferma)
}

/// Login nel browser: apre il consenso, aspetta il ritorno su 127.0.0.1 e scambia il codice.
pub fn login(f: &Fornitore, ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Token> {
    login_di(f, &App::attuale(f.app)?, "", ferma, apri)
}

/// Come [`login`], proponendo nella pagina il conto `utente` (vuoto = nessuno).
pub fn login_di(f: &Fornitore, app: &App, utente: &str, ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Token> {
    let cid = &app.id;
    let sec = &app.segreto;
    if f.con_segreto && sec.is_none() {
        return Err(Errore::valore(tf("Manca il client secret della tua app {0}.", &[&f.app])));
    }
    let ascolto = TcpListener::bind(("127.0.0.1", 0))?;
    let porta = ascolto.local_addr()?.port();
    ascolto.set_nonblocking(true)?;
    let stato = Zeroizing::new(casuale(24)?);
    let verifica = Zeroizing::new(casuale(64)?);
    let ritorno = format!("http://{}:{porta}{}", f.ritorno, if f.ritorno == "localhost" { "" } else { "/" });
    let sfida = sfida(&verifica);
    let mut campi = vec![
        ("response_type", "code"),
        ("client_id", cid.as_str()),
        ("scope", f.permessi),
        ("code_challenge_method", "S256"),
        ("code_challenge", sfida.as_str()),
        ("redirect_uri", ritorno.as_str()),
        ("state", stato.as_str()),
    ];
    campi.extend_from_slice(f.extra);
    if !utente.is_empty() {
        campi.push(("login_hint", utente));
    }
    apri(&format!("{}?{}", f.autorizza, rete::codifica_query(&campi)))?;
    let codice = aspetta_codice(&ascolto, porta, &stato, ferma, crate::spotify::accesso::ATTESA)?;
    drop(ascolto);
    let mut scambio = vec![
        ("grant_type", "authorization_code"),
        ("code", codice.as_str()),
        ("redirect_uri", ritorno.as_str()),
        ("client_id", cid.as_str()),
        ("code_verifier", verifica.as_str()),
    ];
    if let Some(s) = sec {
        scambio.push(("client_secret", s.as_str()));
    }
    Ok(chiedi_token(f, &scambio, ferma)?)
}

/// Le chiamate di una copia: token d'accesso in memoria, un rinnovo quando scade.
pub struct Sessione {
    f: Fornitore,
    id: String,
    accesso: Zeroizing<String>,
    /// intestazioni fisse in piu' (Trakt: versione e chiave dell'API)
    pub intestazioni: Vec<(String, String)>,
    pub accept: &'static str,
}

impl std::fmt::Debug for Sessione {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessione").field("id", &self.id).finish_non_exhaustive()
    }
}

impl Sessione {
    /// Apre la sessione di un account: rinnova subito il token d'accesso.
    pub fn apri(f: Fornitore, id: &str, ferma: &Ferma) -> Esito<Sessione> {
        let mut s = Sessione { f, id: id.to_string(), accesso: Zeroizing::new(String::new()), intestazioni: Vec::new(), accept: "application/json" };
        s.rinnova(ferma)?;
        Ok(s)
    }

    fn rinnova(&mut self, ferma: &Ferma) -> Esito<()> {
        let rinnovo = super::token(&self.id)?;
        let tk = rinnova(&self.f, &App::attuale(self.f.app)?, &rinnovo, ferma)?;
        if !tk.rinnovo.is_empty() && tk.rinnovo.as_str() != rinnovo.as_str() {
            // alcuni servizi danno un rinnovo nuovo a ogni giro: si salva subito
            super::cambia_token(&self.id, &rinnovo, &tk.rinnovo)?;
        }
        self.accesso = tk.accesso;
        Ok(())
    }

    /// Un GET: `Ok` = codice e JSON; un 401 rinnova il token una volta e riprova.
    pub fn get(&mut self, url: &str, ferma: &Ferma) -> Esito<(u16, Value)> {
        let mut rinnovato = false;
        loop {
            let mut r = Richiesta::get(url)
                .intestazione("Authorization", &format!("Bearer {}", self.accesso.as_str()))
                .intestazione("Accept", self.accept)
                .tempo(TEMPO)
                .tetto(TETTO)
                .rimandi(Rimandi::Nessuno);
            for (k, v) in &self.intestazioni {
                r = r.intestazione(k, v);
            }
            match chiama(&r, self.f.servizio.nome(), ferma)? {
                (401, _) if !rinnovato => {
                    rinnovato = true;
                    self.rinnova(ferma)?;
                }
                (401, _) => return Err(Errore::valore(tf("Accesso a {0} scaduto o revocato: collega di nuovo l'account.", &[&self.f.servizio.nome()]))),
                altro => return Ok(altro),
            }
        }
    }

    /// Un GET che deve andare (2xx), con un errore leggibile per il resto.
    pub fn json(&mut self, url: &str, ferma: &Ferma) -> Esito<Value> {
        match self.get(url, ferma)? {
            (c, v) if (200..300).contains(&c) => Ok(v),
            (c, _) => Err(Errore::valore(tf("{0} ha risposto {1}.", &[&self.f.servizio.nome(), &c]))),
        }
    }
}
