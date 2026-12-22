// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le chiamate a Spotify: token (`accounts.spotify.com/api/token`) e API (`api.spotify.com/v1/`).
//!
//! - Solo quei due indirizzi, nessun rimando seguito, risposte con un tetto.
//! - 401 = un rinnovo del token e una ripetizione; 429 = attesa `Retry-After` fino a 60 s (oltre
//!   si rimanda la copia); 5xx e rete = 3 ritentativi; 400 sul rinnovo = accesso scaduto.
//! - Il token di rinnovo ruotato da Spotify si salva prima di qualsiasi altra richiesta.
//! - Gli errori non contengono mai token: solo il percorso chiamato e il messaggio di Spotify.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use super::{ACCOUNTS, API, chiavi};
use crate::base::{Errore, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{self, Completa, ErroreRete, Richiesta, Rimandi};

/// Risposte piu' grandi di cosi' non ne manda (una pagina di 50 voci e' qualche centinaio di KB).
const TETTO: usize = 8 * 1024 * 1024;
const TEMPO: Duration = Duration::from_secs(30);
/// Oltre questa attesa chiesta da Spotify si rimanda la copia invece di aspettare.
pub const ATTESA_MASSIMA: u64 = 60;

/// Le attese finte dei collaudi (`p.innesta("spotify.dormi", ...)`): niente sonno vero.
pub type DormiFinto = Arc<dyn Fn(Duration) + Send + Sync>;

fn dormi(d: Duration) {
    if let Some(finto) = crate::innesto!("spotify.dormi", DormiFinto) {
        return finto(d);
    }
    std::thread::sleep(d);
}

/// Perche' una chiamata non e' andata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problema {
    /// Accesso scaduto o revocato: serve un login nuovo.
    Scaduto,
    /// Spotify chiede di aspettare piu' di [`ATTESA_MASSIMA`] secondi.
    Lento(u64),
    /// 403 o 404: questa parte non si puo' leggere (le altre si).
    Negato(u16),
    /// Fermato da chi usa il programma.
    Fermato,
    /// Tutto il resto, gia' col testo per chi usa il programma.
    Altro(String),
}

impl Problema {
    pub fn in_errore(self) -> Errore {
        match self {
            Problema::Scaduto => Errore::valore(t("Accesso a Spotify scaduto o revocato: collega di nuovo il profilo.")),
            Problema::Lento(s) => Errore::valore(tf("Spotify chiede di rallentare: riprova fra {0} minuti.", &[&s.div_ceil(60)])),
            Problema::Negato(c) => Errore::valore(tf("Spotify non permette di leggere questa parte ({0}).", &[&c])),
            Problema::Fermato => Errore::Annullato,
            Problema::Altro(testo) => Errore::valore(testo),
        }
    }
}

/// Il messaggio d'errore di Spotify nel corpo, ripulito e corto (mai l'intero corpo).
fn messaggio(corpo: &[u8]) -> String {
    let v: Value = serde_json::from_slice(corpo).unwrap_or(Value::Null);
    let testo = match v.get("error") {
        Some(Value::Object(o)) => o.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        Some(Value::String(s)) => {
            let d = v.get("error_description").and_then(Value::as_str).unwrap_or_default();
            if d.is_empty() { s.clone() } else { format!("{s}: {d}") }
        }
        _ => String::new(),
    };
    testo.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// Il percorso chiamato, senza query (per i messaggi).
fn dove(url: &str) -> String {
    let senza = url.split('?').next().unwrap_or_default();
    senza.strip_prefix("https://").unwrap_or(senza).chars().take(100).collect()
}

/// Una richiesta con i ritentativi. `Ok` = 2xx col suo JSON; il resto in [`Problema`], tranne il
/// 401 che arriva come `Err(Problema::Altro("401"))` a [`Sessione::get`] per il rinnovo.
fn chiama(r: &Richiesta, ferma: &Ferma) -> Result<(u16, Value), Problema> {
    let mut lenti = 0u32;
    let mut guasti = 0u32;
    loop {
        if ferma.richiesto() {
            return Err(Problema::Fermato);
        }
        match rete::scarica_completa(r) {
            Ok(Completa { codice, corpo, .. }) if (200..300).contains(&codice) => {
                let v = if corpo.is_empty() { Value::Null } else { serde_json::from_slice(&corpo).unwrap_or(Value::Null) };
                return Ok((codice, v));
            }
            Ok(Completa { codice: 429, riprova_dopo, .. }) => {
                let attesa = riprova_dopo.unwrap_or(5);
                lenti += 1;
                if attesa > ATTESA_MASSIMA || lenti > 3 {
                    return Err(Problema::Lento(attesa.max(ATTESA_MASSIMA)));
                }
                dormi(Duration::from_secs(attesa.saturating_add(1)));
            }
            Ok(Completa { codice, .. }) if codice >= 500 && guasti < 3 => {
                guasti += 1;
                dormi(Duration::from_secs(3));
            }
            Ok(Completa { codice, corpo, .. }) => return Ok((codice, Value::String(messaggio(&corpo)))),
            Err(ErroreRete::SenzaRete) => return Err(Problema::Altro(t("Rete spenta: Spotify non raggiungibile."))),
            Err(ErroreRete::TroppoGrande) => {
                return Err(Problema::Altro(tf("Risposta di Spotify troppo grande su {0}.", &[&dove(&r.url)])));
            }
            Err(_) if guasti < 3 => {
                guasti += 1;
                dormi(Duration::from_secs(2u64.pow(guasti)));
            }
            Err(_) => return Err(Problema::Altro(tf("Spotify non raggiungibile ({0}): controlla la connessione.", &[&dove(&r.url)]))),
        }
    }
}

/// Un POST al server dei token (form urlencoded).
pub(crate) fn token(campi: &[(&str, &str)], ferma: &Ferma) -> Result<Value, Problema> {
    let corpo = rete::codifica_query(campi).into_bytes();
    let r = Richiesta::post(&format!("{ACCOUNTS}/api/token"), corpo)
        .intestazione("Content-Type", "application/x-www-form-urlencoded")
        .intestazione("Accept", "application/json")
        .tempo(TEMPO)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno);
    match chiama(&r, ferma)? {
        (c, v) if (200..300).contains(&c) => Ok(v),
        (400 | 401, _) => Err(Problema::Scaduto),
        (c, v) => Err(Problema::Altro(tf(
            "Spotify ha rifiutato l'accesso ({0}): {1}",
            &[&c, &v.as_str().unwrap_or_default()],
        ))),
    }
}

/// Una GET con un token d'accesso, fuori da una sessione (subito dopo il login).
pub(crate) fn get_con(url: &str, accesso: &str, ferma: &Ferma) -> Result<(u16, Value), Problema> {
    if !url.starts_with(API) {
        return Err(Problema::Altro(t("Indirizzo di Spotify inatteso.")));
    }
    let r = Richiesta::get(url)
        .intestazione("Authorization", &format!("Bearer {accesso}"))
        .intestazione("Accept", "application/json")
        .tempo(TEMPO)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno);
    chiama(&r, ferma)
}

/// Le chiamate di una copia: token d'accesso in memoria, rinnovo quando scade.
pub struct Sessione {
    client_id: String,
    id: String,
    accesso: Zeroizing<String>,
    /// solo il token d'accesso di un login (import): niente rinnovo, niente file
    di_passaggio: bool,
}

impl std::fmt::Debug for Sessione {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessione").field("id", &self.id).finish_non_exhaustive()
    }
}

impl Sessione {
    /// Apre la sessione di un profilo: rinnova subito il token d'accesso.
    pub fn apri(client_id: &str, id: &str, ferma: &Ferma) -> Result<Sessione, Problema> {
        let mut s = Sessione {
            client_id: client_id.to_string(),
            id: id.to_string(),
            accesso: Zeroizing::new(String::new()),
            di_passaggio: false,
        };
        s.rinnova(ferma)?;
        Ok(s)
    }

    /// Una sessione col solo token d'accesso appena avuto (import): vale un'ora, non si rinnova
    /// e non tocca il token salvato del profilo.
    pub fn di_passaggio(id: &str, accesso: Zeroizing<String>) -> Sessione {
        Sessione { client_id: String::new(), id: id.to_string(), accesso, di_passaggio: true }
    }

    fn rinnova(&mut self, ferma: &Ferma) -> Result<(), Problema> {
        if self.di_passaggio {
            return Err(Problema::Scaduto);
        }
        let rinnovo = chiavi::leggi(&self.id).map_err(|_| Problema::Scaduto)?;
        let v = token(
            &[("grant_type", "refresh_token"), ("refresh_token", rinnovo.as_str()), ("client_id", &self.client_id)],
            ferma,
        )?;
        let nuovo = v.get("access_token").and_then(Value::as_str).filter(|s| !s.is_empty());
        let Some(nuovo) = nuovo else { return Err(Problema::Altro(t("Spotify non ha dato il token d'accesso."))) };
        self.accesso = Zeroizing::new(nuovo.to_string());
        // Spotify puo' ruotare il token di rinnovo: quello vecchio non vale piu', si salva subito
        if let Some(r) = v.get("refresh_token").and_then(Value::as_str).filter(|s| !s.is_empty())
            && r != rinnovo.as_str()
        {
            chiavi::cambia(&self.id, &rinnovo, r).map_err(|e| Problema::Altro(e.to_string()))?;
        }
        Ok(())
    }

    /// Una GET sulle API (indirizzo intero o percorso dopo `/v1/`).
    pub fn get(&mut self, percorso: &str, ferma: &Ferma) -> Result<Value, Problema> {
        let url = if percorso.starts_with("https://") { percorso.to_string() } else { format!("{API}{percorso}") };
        let mut rinnovato = false;
        loop {
            match get_con(&url, &self.accesso, ferma)? {
                (c, v) if (200..300).contains(&c) => return Ok(v),
                (401, _) if !rinnovato => {
                    rinnovato = true;
                    self.rinnova(ferma)?;
                }
                (401, _) => return Err(Problema::Scaduto),
                (c @ (403 | 404), _) => return Err(Problema::Negato(c)),
                (c, v) => {
                    return Err(Problema::Altro(tf(
                        "Spotify {0} su {1}: {2}",
                        &[&c, &dove(&url), &v.as_str().unwrap_or_default()],
                    )));
                }
            }
        }
    }

    /// Una scrittura (`POST` con JSON, `PUT` con JSON, `DELETE` con la query). Stessi ritentativi
    /// e stesso rinnovo della GET.
    pub fn scrivi(&mut self, metodo: &str, percorso: &str, corpo: Option<&Value>, ferma: &Ferma) -> Result<Value, Problema> {
        let url = format!("{API}{percorso}");
        let mut rinnovato = false;
        loop {
            let dati = corpo.map(|c| c.to_string().into_bytes()).unwrap_or_default();
            let r = match metodo {
                "POST" => Richiesta::post(&url, dati),
                "PUT" => Richiesta::put(&url, dati),
                "DELETE" => Richiesta::delete(&url),
                _ => return Err(Problema::Altro(t("Indirizzo di Spotify inatteso."))),
            };
            let r = r
                .intestazione("Authorization", &format!("Bearer {}", self.accesso.as_str()))
                .intestazione("Content-Type", "application/json")
                .intestazione("Accept", "application/json")
                .tempo(TEMPO)
                .tetto(TETTO)
                .rimandi(Rimandi::Nessuno);
            match chiama(&r, ferma)? {
                (c, v) if (200..300).contains(&c) => return Ok(v),
                (401, _) if !rinnovato && !self.di_passaggio => {
                    rinnovato = true;
                    self.rinnova(ferma)?;
                }
                (401, _) => return Err(Problema::Scaduto),
                (c @ (403 | 404), _) => return Err(Problema::Negato(c)),
                (c, v) => {
                    return Err(Problema::Altro(tf(
                        "Spotify {0} su {1}: {2}",
                        &[&c, &dove(&url), &v.as_str().unwrap_or_default()],
                    )));
                }
            }
        }
    }

    /// Tutte le voci di un elenco a pagine (`offset`/`limit`, `items`, `total`).
    pub fn tutti(&mut self, percorso: &str, limite: u32, ferma: &Ferma) -> Result<Vec<Value>, Problema> {
        let base = percorso.split('?').next().unwrap_or(percorso).to_string();
        let mut voci = Vec::new();
        let mut da = 0u64;
        // tetto di pagine: un `total` sbagliato non fa girare per sempre
        for _ in 0..2000 {
            let p = self.get(&format!("{base}?offset={da}&limit={limite}"), ferma)?;
            let pagina = p.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let totale = p.get("total").and_then(Value::as_u64).unwrap_or(0);
            let vuota = pagina.is_empty();
            voci.extend(pagina);
            da += u64::from(limite);
            if vuota || da >= totale {
                break;
            }
        }
        Ok(voci)
    }

    /// Tutte le voci di un elenco a cursore (`/me/following`: `artists.items`, `artists.cursors.after`).
    pub fn tutti_cursore(&mut self, percorso: &str, chiave: &str, ferma: &Ferma) -> Result<Vec<Value>, Problema> {
        let mut voci = Vec::new();
        let mut dopo: Option<String> = None;
        for _ in 0..2000 {
            let url = match &dopo {
                Some(d) => format!("{percorso}&after={}", rete::quote_plus(d)),
                None => percorso.to_string(),
            };
            let p = self.get(&url, ferma)?;
            let parte = p.get(chiave).cloned().unwrap_or(Value::Null);
            let pagina = parte.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let vuota = pagina.is_empty();
            voci.extend(pagina);
            dopo = parte.get("cursors").and_then(|c| c.get("after")).and_then(Value::as_str).map(str::to_string);
            if vuota || dopo.is_none() {
                break;
            }
        }
        Ok(voci)
    }
}
