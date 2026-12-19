// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il punto UNICO da cui Organizer esce in rete (in Python ognuno usava `urllib.request`:
//! `versione.py`, `online.py`, `tmdb.py`). Qui stanno le regole comuni:
//!
//! - solo `http://` e `https://`;
//! - con `ORGANIZER_SENZA_RETE` (collaudi, compilazione) nessuna richiesta parte:
//!   [`ErroreRete::SenzaRete`], un errore pulito;
//! - tempo massimo come il `timeout=` di urllib: vale per la connessione e per OGNI lettura o
//!   scrittura, non per il totale (un file grande su una linea lenta arriva lo stesso);
//! - la risposta si legge a flusso fino al tetto: oltre il tetto [`ErroreRete::TroppoGrande`]
//!   e niente resta in memoria oltre `tetto + 1` byte (Python: `r.read(TETTO + 1)`);
//! - rimandi (redirect) scelti da chi chiama: nessuno (`versione`), tutti (`tmdb`, come
//!   `urlopen`) o filtrati da una funzione (`online`, il suo `_Redirezioni`), con le regole di
//!   urllib (al massimo 10; un POST rimandato con 301/302/303 diventa GET senza corpo, con 307/308
//!   si ferma);
//! - un codice HTTP che non e' 2xx = [`ErroreRete::Http`] col codice (`urllib.error.HTTPError`).
//!
//! Uso tipico (il `scarica` di `tmdb.py`):
//!
//! ```ignore
//! use organizer_core::rete::{self, ErroreRete, Richiesta};
//! let url = format!("{API}{percorso}?{}", rete::codifica_query(&[("query", "Dune"), ("language", "it-IT")]));
//! let r = Richiesta::get(&url).intestazione("Accept", "application/json").intestazione("User-Agent", "Organizer");
//! match rete::scarica(&r) {      // 30 s, 25 MB, rimandi seguiti: i valori di partenza
//!     Ok(dati) => ...,
//!     Err(ErroreRete::Http(401)) => ... "chiave TMDB non valida",
//!     Err(ErroreRete::TroppoGrande) => ... "risposta troppo grande",
//!     Err(_) => ... "TMDB non raggiungibile: controlla la connessione",
//! }
//! ```
//!
//! `online.py` (POST JSON a AniList, rimandi solo verso gli host ammessi e sempre in https):
//!
//! ```ignore
//! let filtro: rete::Filtro = Arc::new(|nuovo: &str| {
//!     let nuovo = nuovo.replacen("http://", "https://", 1);
//!     consentito(&nuovo).then_some(nuovo)
//! });
//! let r = Richiesta::post(url, corpo_json).intestazione("Content-Type", "application/json")
//!     .rimandi(Rimandi::Filtrati(filtro));
//! ```
//!
//! Collaudi: il punto d'innesto `"rete.scarica"` ([`ScaricaFinto`]) e' il `mock.patch` di
//! `urllib.request.urlopen`: riceve la richiesta com'e' e risponde al posto della rete. Si
//! controlla PRIMA del divieto di rete (i collaudi girano tutti senza rete), e il tetto vale anche
//! per la sua risposta.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use crate::ambiente;

/// Il tempo massimo di partenza (`timeout=30` di `online.py` e `tmdb.py`).
pub const TEMPO_MASSIMO: Duration = Duration::from_secs(30);
/// Il tetto di partenza della risposta (`TETTO = 25 * 1024 * 1024` di `online.py` e `tmdb.py`).
pub const TETTO: usize = 25 * 1024 * 1024;
/// Rimandi seguiti al massimo (`HTTPRedirectHandler.max_redirections` di urllib).
pub const RIMANDI_MAX: usize = 10;

/// Decide un rimando: riceve l'indirizzo nuovo (gia' assoluto, http o https) e restituisce quello
/// da seguire (anche cambiato, es. http diventato https) oppure `None` = non seguirlo, e allora
/// la richiesta finisce con [`ErroreRete::Http`] e il codice del rimando (come urllib quando
/// `redirect_request` restituisce `None`).
pub type Filtro = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// La funzione finta dei collaudi (`p.innesta("rete.scarica", finto)`).
pub type ScaricaFinto = Arc<dyn Fn(&Richiesta) -> Result<Vec<u8>, ErroreRete> + Send + Sync>;

/// Cosa fare con i rimandi (301, 302, 303, 307, 308).
#[derive(Clone, Default)]
pub enum Rimandi {
    /// Nessuno: il file sta li' o non c'e' (`versione.py`, il suo `_Niente`).
    Nessuno,
    /// Tutti, verso http o https (`urllib.request.urlopen` di `tmdb.py`).
    #[default]
    Tutti,
    /// Solo quelli che la funzione accetta (`online.py`, il suo `_Redirezioni`).
    Filtrati(Filtro),
}

impl fmt::Debug for Rimandi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rimandi::Nessuno => f.write_str("Nessuno"),
            Rimandi::Tutti => f.write_str("Tutti"),
            Rimandi::Filtrati(_) => f.write_str("Filtrati"),
        }
    }
}

/// Una richiesta: GET (senza corpo) o POST (con corpo).
#[derive(Clone, Debug)]
pub struct Richiesta {
    pub url: String,
    /// Intestazioni in ordine (`User-Agent`, `Accept`, `Authorization`, `Content-Type`...).
    pub intestazioni: Vec<(String, String)>,
    /// `Some` = POST con questo corpo (`data=` di `urllib.request.Request`).
    pub corpo: Option<Vec<u8>>,
    /// Il `timeout=` di urllib: connessione e ogni singola lettura o scrittura.
    pub tempo_massimo: Duration,
    /// Byte massimi della risposta (gia' decodificata); oltre = [`ErroreRete::TroppoGrande`].
    pub tetto: usize,
    pub rimandi: Rimandi,
    /// `Some("PUT")` o `Some("DELETE")`; `None` = GET o POST secondo il corpo. Con un metodo
    /// esplicito i rimandi non si seguono mai (un PUT rimandato non deve cambiare in GET).
    pub metodo: Option<&'static str>,
}

impl Richiesta {
    /// GET con i valori di partenza: nessuna intestazione, 30 s, 25 MB, rimandi seguiti.
    pub fn get(url: &str) -> Self {
        Richiesta {
            url: url.to_string(),
            intestazioni: Vec::new(),
            corpo: None,
            tempo_massimo: TEMPO_MASSIMO,
            tetto: TETTO,
            rimandi: Rimandi::Tutti,
            metodo: None,
        }
    }

    /// POST con questo corpo e gli stessi valori di partenza di [`get`](Self::get).
    pub fn post(url: &str, corpo: Vec<u8>) -> Self {
        Richiesta { corpo: Some(corpo), ..Richiesta::get(url) }
    }

    /// PUT con questo corpo (vuoto = nessun corpo), senza rimandi.
    pub fn put(url: &str, corpo: Vec<u8>) -> Self {
        Richiesta { corpo: Some(corpo), metodo: Some("PUT"), rimandi: Rimandi::Nessuno, ..Richiesta::get(url) }
    }

    /// DELETE senza corpo (i valori nella query), senza rimandi.
    pub fn delete(url: &str) -> Self {
        Richiesta { metodo: Some("DELETE"), rimandi: Rimandi::Nessuno, ..Richiesta::get(url) }
    }

    /// Aggiunge un'intestazione.
    pub fn intestazione(mut self, nome: &str, valore: &str) -> Self {
        self.intestazioni.push((nome.to_string(), valore.to_string()));
        self
    }

    pub fn tempo(mut self, tempo_massimo: Duration) -> Self {
        self.tempo_massimo = tempo_massimo;
        self
    }

    pub fn tetto(mut self, byte: usize) -> Self {
        self.tetto = byte;
        self
    }

    pub fn rimandi(mut self, rimandi: Rimandi) -> Self {
        self.rimandi = rimandi;
        self
    }

    /// Il valore di un'intestazione (nome senza maiuscole/minuscole), se c'e'.
    pub fn valore(&self, nome: &str) -> Option<&str> {
        self.intestazioni.iter().find(|(n, _)| n.eq_ignore_ascii_case(nome)).map(|(_, v)| v.as_str())
    }
}

/// Perche' una richiesta non e' andata. I testi per chi usa il programma li sceglie chi chiama
/// (ognuno ha i suoi, come in Python): il `Display` qui e' solo per i registri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroreRete {
    /// `ORGANIZER_SENZA_RETE`: nessuna richiesta e' partita.
    SenzaRete,
    /// Indirizzo che non e' http/https o che non si capisce (`ValueError` di urllib).
    IndirizzoNonValido,
    /// Il server ha risposto con questo codice (non 2xx, o un rimando non seguito).
    Http(u16),
    /// Nome non trovato, connessione rifiutata, tempo scaduto, TLS, connessione caduta
    /// (`URLError`, `TimeoutError`, `OSError`).
    NonRaggiungibile,
    /// La risposta supera il tetto.
    TroppoGrande,
    /// [`scarica_su`]: fermato da chi usa il programma.
    Fermato,
    /// [`scarica_su`]: il file su disco non si e' potuto scrivere (disco pieno, permessi).
    Scrittura,
}

impl fmt::Display for ErroreRete {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErroreRete::SenzaRete => f.write_str("rete spenta (ORGANIZER_SENZA_RETE)"),
            ErroreRete::IndirizzoNonValido => f.write_str("indirizzo non valido"),
            ErroreRete::Http(codice) => write!(f, "HTTP {codice}"),
            ErroreRete::NonRaggiungibile => f.write_str("non raggiungibile"),
            ErroreRete::TroppoGrande => f.write_str("risposta troppo grande"),
            ErroreRete::Fermato => f.write_str("fermato"),
            ErroreRete::Scrittura => f.write_str("file non scrivibile"),
        }
    }
}

impl std::error::Error for ErroreRete {}

/// Una risposta intera, anche quando il codice non e' 2xx ([`scarica_completa`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completa {
    pub codice: u16,
    /// `Retry-After` in secondi, se il server l'ha messo come numero
    pub riprova_dopo: Option<u64>,
    /// il corpo (al massimo `richiesta.tetto` byte), anche quello di un errore
    pub corpo: Vec<u8>,
}

/// La funzione finta dei collaudi per [`scarica_completa`] (`p.innesta("rete.completa", finto)`).
pub type CompletaFinta = Arc<dyn Fn(&Richiesta) -> Result<Completa, ErroreRete> + Send + Sync>;

/// Come [`scarica`], ma un codice HTTP che non e' 2xx non e' un errore: arriva col suo corpo e il
/// suo `Retry-After` (le API che spiegano l'errore nel corpo, come Spotify). Gli errori restano
/// solo per la rete, i rimandi rifiutati ([`ErroreRete::Http`] col codice del rimando) e il tetto.
pub fn scarica_completa(richiesta: &Richiesta) -> Result<Completa, ErroreRete> {
    if let Some(finto) = crate::innesto!("rete.completa", CompletaFinta) {
        let c = finto(richiesta)?;
        return if c.corpo.len() > richiesta.tetto { Err(ErroreRete::TroppoGrande) } else { Ok(c) };
    }
    if ambiente::senza_rete() {
        return Err(ErroreRete::SenzaRete);
    }
    if schema(&richiesta.url).is_none() {
        return Err(ErroreRete::IndirizzoNonValido);
    }
    let risposta = risposta_con(richiesta, true)?;
    let codice = risposta.status().as_u16();
    let riprova_dopo = risposta
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let tetto = u64::try_from(richiesta.tetto).unwrap_or(u64::MAX).saturating_add(1);
    let mut corpo = Vec::new();
    risposta.into_body().into_reader().take(tetto).read_to_end(&mut corpo).map_err(|_| ErroreRete::NonRaggiungibile)?;
    if corpo.len() > richiesta.tetto {
        return Err(ErroreRete::TroppoGrande);
    }
    Ok(Completa { codice, riprova_dopo, corpo })
}

/// Scarica `richiesta.url` e restituisce i byte della risposta (al massimo `richiesta.tetto`).
pub fn scarica(richiesta: &Richiesta) -> Result<Vec<u8>, ErroreRete> {
    if let Some(finto) = crate::innesto!("rete.scarica", ScaricaFinto) {
        let dati = finto(richiesta)?;
        return if dati.len() > richiesta.tetto { Err(ErroreRete::TroppoGrande) } else { Ok(dati) };
    }
    if ambiente::senza_rete() {
        return Err(ErroreRete::SenzaRete);
    }
    if schema(&richiesta.url).is_none() {
        return Err(ErroreRete::IndirizzoNonValido);
    }
    scarica_davvero(richiesta)
}

/// `http` o `https` (in minuscolo) se l'indirizzo comincia cosi', altrimenti `None`.
pub fn schema(url: &str) -> Option<&'static str> {
    let (prima, _) = url.split_once("://")?;
    if prima.eq_ignore_ascii_case("https") {
        Some("https")
    } else if prima.eq_ignore_ascii_case("http") {
        Some("http")
    } else {
        None
    }
}

/// Il nome dell'host di un indirizzo, in minuscolo, senza utente, password e porta
/// (`urllib.parse.urlsplit(url).hostname`); `None` se non c'e'.
pub fn nome_host(url: &str) -> Option<String> {
    let (_, resto) = url.split_once("://")?;
    let fine = resto.find(['/', '?', '#']).unwrap_or(resto.len());
    let netloc = resto.get(..fine)?;
    let dopo_utente = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = if let Some(dentro) = dopo_utente.strip_prefix('[') {
        dentro.split_once(']').map_or(dentro, |(h, _)| h)
    } else {
        dopo_utente.split_once(':').map_or(dopo_utente, |(h, _)| h)
    };
    if host.is_empty() { None } else { Some(host.to_lowercase()) }
}

/// `urllib.parse.urlencode(coppie)`: `chiave=valore&...` con `quote_plus` (spazio = `+`; restano
/// com'erano solo lettere e cifre ASCII e `_.-~`; il resto in %XX dei byte UTF-8).
pub fn codifica_query(coppie: &[(&str, &str)]) -> String {
    coppie.iter().map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v))).collect::<Vec<_>>().join("&")
}

/// `urllib.parse.quote_plus(testo)`.
pub fn quote_plus(testo: &str) -> String {
    let mut out = String::with_capacity(testo.len());
    for b in testo.bytes() {
        match b {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(char::from(b)),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// --- la rete vera -----------------------------------------------------------------------------

// ring e' «deprecato» solo perche' non ha lo scambio di chiavi post-quantistico (resta X25519,
// sicuro oggi); aws-lc-rs lo avrebbe ma vuole cmake e nasm per compilare: il programma deve
// restare un solo file compilabile ovunque.
#[allow(deprecated)]
fn agente(tempo: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false) // i codici li guardiamo noi
        .max_redirects(0) // i rimandi li seguiamo noi, con le regole di urllib
        .user_agent("Organizer") // chi chiama mette il suo; mai «ureq/x.y»
        .timeout_resolve(Some(tempo))
        .timeout_connect(Some(tempo))
        .timeout_per_read(Some(tempo))
        .timeout_per_write(Some(tempo))
        .tls_config(tls)
        .build();
    ureq::Agent::new_with_config(config)
}

fn errore_ureq(e: &ureq::Error) -> ErroreRete {
    match e {
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => ErroreRete::IndirizzoNonValido,
        ureq::Error::StatusCode(c) => ErroreRete::Http(*c),
        _ => ErroreRete::NonRaggiungibile,
    }
}

const CODICI_RIMANDO: [u16; 5] = [301, 302, 303, 307, 308];

fn scarica_davvero(richiesta: &Richiesta) -> Result<Vec<u8>, ErroreRete> {
    let risposta = risposta_finale(richiesta)?;
    let tetto = u64::try_from(richiesta.tetto).unwrap_or(u64::MAX).saturating_add(1);
    let mut dati = Vec::new();
    risposta
        .into_body()
        .into_reader()
        .take(tetto)
        .read_to_end(&mut dati)
        .map_err(|_| ErroreRete::NonRaggiungibile)?;
    if dati.len() > richiesta.tetto { Err(ErroreRete::TroppoGrande) } else { Ok(dati) }
}

/// Scarica `richiesta.url` scrivendo man mano su `uscita` (file grandi: niente in memoria).
/// `avanza(fatti, totale)` a ogni pezzo: `false` = fermati ([`ErroreRete::Fermato`]). Il
/// tetto di byte vale come in [`scarica`]. Nei collaudi l'innesto `"rete.scarica"` da' i byte.
pub fn scarica_su(
    richiesta: &Richiesta,
    uscita: &mut dyn Write,
    avanza: &mut dyn FnMut(u64, Option<u64>) -> bool,
) -> Result<u64, ErroreRete> {
    let scrivi = |uscita: &mut dyn Write, pezzo: &[u8]| uscita.write_all(pezzo).map_err(|_| ErroreRete::Scrittura);
    if let Some(finto) = crate::innesto!("rete.scarica", ScaricaFinto) {
        let dati = finto(richiesta)?;
        if dati.len() > richiesta.tetto {
            return Err(ErroreRete::TroppoGrande);
        }
        let n = dati.len() as u64;
        if !avanza(0, Some(n)) {
            return Err(ErroreRete::Fermato);
        }
        scrivi(uscita, &dati)?;
        return if avanza(n, Some(n)) { Ok(n) } else { Err(ErroreRete::Fermato) };
    }
    if ambiente::senza_rete() {
        return Err(ErroreRete::SenzaRete);
    }
    if schema(&richiesta.url).is_none() {
        return Err(ErroreRete::IndirizzoNonValido);
    }
    let risposta = risposta_finale(richiesta)?;
    let totale = risposta
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let tetto = u64::try_from(richiesta.tetto).unwrap_or(u64::MAX);
    if totale.is_some_and(|t| t > tetto) {
        return Err(ErroreRete::TroppoGrande);
    }
    let mut lettore = risposta.into_body().into_reader();
    let mut pezzo = vec![0u8; 256 * 1024];
    let mut fatti: u64 = 0;
    if !avanza(0, totale) {
        return Err(ErroreRete::Fermato);
    }
    loop {
        let n = lettore.read(&mut pezzo).map_err(|_| ErroreRete::NonRaggiungibile)?;
        if n == 0 {
            break;
        }
        fatti = fatti.saturating_add(n as u64);
        if fatti > tetto {
            return Err(ErroreRete::TroppoGrande);
        }
        scrivi(uscita, pezzo.get(..n).unwrap_or_default())?;
        if !avanza(fatti, totale) {
            return Err(ErroreRete::Fermato);
        }
    }
    if totale.is_some_and(|t| t != fatti) {
        // connessione caduta a meta': mai un file corto preso per buono
        return Err(ErroreRete::NonRaggiungibile);
    }
    Ok(fatti)
}

/// Segue i rimandi e restituisce la risposta 2xx (`urlopen` di Python).
fn risposta_finale(richiesta: &Richiesta) -> Result<ureq::http::Response<ureq::Body>, ErroreRete> {
    risposta_con(richiesta, false)
}

/// La risposta dopo i rimandi; `ogni_codice` = anche quelle che non sono 2xx (non un errore).
fn risposta_con(richiesta: &Richiesta, ogni_codice: bool) -> Result<ureq::http::Response<ureq::Body>, ErroreRete> {
    let agente = agente(richiesta.tempo_massimo);
    let mut url = richiesta.url.clone();
    let mut intestazioni = richiesta.intestazioni.clone();
    let mut corpo = richiesta.corpo.clone();
    let mut rimandi = 0usize;
    loop {
        let risposta = invia(&agente, richiesta.metodo, &url, &intestazioni, corpo.as_deref())?;
        let codice = risposta.status().as_u16();
        if CODICI_RIMANDO.contains(&codice) && richiesta.metodo.is_some() {
            return Err(ErroreRete::Http(codice));
        }
        if CODICI_RIMANDO.contains(&codice) {
            let nuovo = rimando(richiesta, &url, &risposta, codice, corpo.is_some(), rimandi)?;
            rimandi = rimandi.saturating_add(1);
            if corpo.is_some() {
                // urllib: un POST rimandato con 301/302/303 diventa un GET senza corpo
                corpo = None;
                intestazioni.retain(|(n, _)| {
                    !n.eq_ignore_ascii_case("content-type") && !n.eq_ignore_ascii_case("content-length")
                });
            }
            if nome_host(&nuovo) != nome_host(&url) {
                // la chiave (TMDB) non va a un altro host (urllib la mandava: corretto qui)
                intestazioni.retain(|(n, _)| !n.eq_ignore_ascii_case("authorization"));
            }
            url = nuovo;
            continue;
        }
        if !ogni_codice && !(200..300).contains(&codice) {
            return Err(ErroreRete::Http(codice));
        }
        return Ok(risposta);
    }
}

fn invia(
    agente: &ureq::Agent,
    metodo: Option<&str>,
    url: &str,
    intestazioni: &[(String, String)],
    corpo: Option<&[u8]>,
) -> Result<ureq::http::Response<ureq::Body>, ErroreRete> {
    let esito = match (metodo, corpo) {
        (Some("PUT"), corpo) => {
            let mut r = agente.put(url);
            for (n, v) in intestazioni {
                r = r.header(n.as_str(), v.as_str());
            }
            r.send(corpo.unwrap_or_default())
        }
        (Some("DELETE"), _) => {
            let mut r = agente.delete(url);
            for (n, v) in intestazioni {
                r = r.header(n.as_str(), v.as_str());
            }
            r.call()
        }
        (Some(_), _) => return Err(ErroreRete::NonRaggiungibile),
        (None, Some(corpo)) => {
            let mut r = agente.post(url);
            for (n, v) in intestazioni {
                r = r.header(n.as_str(), v.as_str());
            }
            r.send(corpo)
        }
        (None, None) => {
            let mut r = agente.get(url);
            for (n, v) in intestazioni {
                r = r.header(n.as_str(), v.as_str());
            }
            r.call()
        }
    };
    esito.map_err(|e| errore_ureq(&e))
}

/// L'indirizzo da seguire per un rimando, con le regole di urllib (`http_error_302` e
/// `redirect_request`), o l'errore con il codice del rimando.
fn rimando(
    richiesta: &Richiesta,
    url: &str,
    risposta: &ureq::http::Response<ureq::Body>,
    codice: u16,
    post: bool,
    gia_seguiti: usize,
) -> Result<String, ErroreRete> {
    let fermo = Err(ErroreRete::Http(codice));
    if matches!(richiesta.rimandi, Rimandi::Nessuno) || gia_seguiti >= RIMANDI_MAX {
        return fermo;
    }
    if post && (codice == 307 || codice == 308) {
        return fermo; // urllib non ripete un POST da solo
    }
    let Some(dove) = risposta.headers().get("location").and_then(|v| v.to_str().ok()) else {
        return fermo;
    };
    let nuovo = cita(&unisci(url, dove));
    if schema(&nuovo).is_none() {
        return fermo; // urllib: «redirection to url with a scheme that is not HTTP(S)»
    }
    match &richiesta.rimandi {
        Rimandi::Filtrati(filtro) => match filtro(&nuovo) {
            Some(scelto) if schema(&scelto).is_some() => Ok(scelto),
            _ => fermo,
        },
        _ => Ok(nuovo),
    }
}

/// `urllib.parse.urljoin(base, rimando)` per i casi dei rimandi HTTP.
pub fn unisci(base: &str, rimando: &str) -> String {
    let rimando = rimando.trim();
    if let Some((prima, _)) = rimando.split_once(':')
        && !prima.is_empty()
        && prima.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && prima.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return rimando.to_string(); // assoluto
    }
    let Some((schema_base, resto)) = base.split_once("://") else {
        return rimando.to_string();
    };
    if let Some(senza) = rimando.strip_prefix("//") {
        return format!("{schema_base}://{senza}");
    }
    let fine_host = resto.find(['/', '?', '#']).unwrap_or(resto.len());
    let (host, coda) = resto.split_at(fine_host);
    let percorso = coda.split(['?', '#']).next().unwrap_or("");
    if rimando.is_empty() {
        return base.split('#').next().unwrap_or(base).to_string();
    }
    if rimando.starts_with('?') {
        return format!("{schema_base}://{host}{percorso}{rimando}");
    }
    if rimando.starts_with('#') {
        let senza_frammento = base.split('#').next().unwrap_or(base);
        return format!("{senza_frammento}{rimando}");
    }
    let (strada, dopo) = match rimando.find(['?', '#']) {
        Some(i) => rimando.split_at(i),
        None => (rimando, ""),
    };
    let unito = if strada.starts_with('/') {
        strada.to_string()
    } else {
        let cartella = percorso.rfind('/').map_or("/", |i| percorso.get(..=i).unwrap_or("/"));
        format!("{cartella}{strada}")
    };
    format!("{schema_base}://{host}{}{dopo}", togli_punti(&unito))
}

/// Toglie i pezzi `.` e `..` di un percorso (RFC 3986, `remove_dot_segments`).
fn togli_punti(percorso: &str) -> String {
    let mut pezzi: Vec<&str> = Vec::new();
    let finisce_in_cartella = percorso.ends_with('/') || percorso.ends_with("/.") || percorso.ends_with("/..");
    for pezzo in percorso.split('/') {
        match pezzo {
            "" | "." => {}
            ".." => {
                pezzi.pop();
            }
            altro => pezzi.push(altro),
        }
    }
    let mut out = format!("/{}", pezzi.join("/"));
    if finisce_in_cartella && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// Come urllib prima di seguire un rimando: spazi, caratteri di controllo e lettere non ASCII
/// in %XX (dei byte UTF-8); il resto resta com'e'.
fn cita(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        if c.is_ascii_graphic() {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod prove;
