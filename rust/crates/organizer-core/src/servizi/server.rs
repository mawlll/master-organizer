// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Server media di casa: Jellyfin ed Emby (stessa famiglia di API).
//!
//! - Login con nome utente e password una volta sola (`/Users/AuthenticateByName`): la password
//!   non si salva mai, si tiene solo il token, cifrato come quelli di Spotify.
//! - Header `Authorization: MediaBrowser …, Token="…"`: l'unico accettato da Jellyfin 12 (che
//!   rifiuta `X-Emby-Token`) e accettato anche da Emby.
//! - Copia: visti e preferiti dell'utente (film, episodi, serie, musica) in `visti.csv`.
//! - L'indirizzo e' quello del server dell'utente (anche in rete di casa): solo http/https,
//!   niente credenziali nell'indirizzo, nessun rimando seguito.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{Account, Servizio, chiama};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi};

const TEMPO: Duration = Duration::from_secs(30);
const TETTO: usize = 32 * 1024 * 1024;
/// Voci lette per pagina e in tutto (oltre, la libreria e' fuori misura per una copia).
const PAGINA: usize = 500;
const MASSIMO: usize = 200_000;
const TIPI: &str = "Movie,Episode,Series,Audio,MusicAlbum,MusicVideo";

/// Le colonne di `visti.csv`.
pub const COLONNE: [&str; 14] = [
    "Tipo", "Titolo", "Serie", "Stagione", "Episodio", "Anno", "Visto", "Volte", "Ultima visione", "Preferito", "IMDb", "TMDb", "TVDb",
    "Id",
];

/// L'indirizzo ripulito: `http(s)://host[:porta][/percorso]`, senza `/` finale. Niente credenziali,
/// query o frammenti.
pub fn indirizzo_valido(testo: &str) -> Esito<String> {
    let s = testo.trim().trim_end_matches('/');
    let male = || Errore::valore(t("Indirizzo del server non valido: scrivi per esempio http://192.168.1.10:8096"));
    let resto = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://")).ok_or_else(male)?;
    let host = resto.split('/').next().unwrap_or_default();
    if host.is_empty()
        || host.contains('@')
        || s.contains(['?', '#', ' ', '\\', '"'])
        || s.chars().any(char::is_control)
        || s.len() > 300
    {
        return Err(male());
    }
    Ok(s.to_string())
}

/// L'identita' di Organizer verso il server (senza token, o col token).
fn identita(token: Option<&str>) -> String {
    let dispositivo = crate::spotify::impronta(&crate::ambiente::cartella_dati().display().to_string());
    let base = format!(
        "MediaBrowser Client=\"Master Organizer\", Device=\"Organizer\", DeviceId=\"{dispositivo}\", Version=\"{}\"",
        env!("CARGO_PKG_VERSION")
    );
    match token {
        Some(tk) => format!("{base}, Token=\"{tk}\""),
        None => base,
    }
}

fn richiesta(r: Richiesta, token: Option<&str>) -> Richiesta {
    r.intestazione("Authorization", &identita(token))
        .intestazione("Accept", "application/json")
        .tempo(TEMPO)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno)
}

/// Che server e' (Jellyfin o Emby), come si chiama e a quale indirizzo risponde davvero.
/// Un indirizzo `http://` che non risponde (o rimanda altrove, come i server dietro un proxy
/// che porta tutto su https) si riprova da solo in `https://` sullo stesso host e percorso;
/// mai il contrario (da https a http no). Se nemmeno https risponde, resta l'errore di http.
pub fn riconosci(indirizzo: &str, ferma: &Ferma) -> Esito<(Servizio, String, String)> {
    let indirizzo = indirizzo_valido(indirizzo)?;
    let errore = match riconosci_qui(&indirizzo, ferma) {
        Ok((s, n)) => return Ok((s, n, indirizzo)),
        Err(Errore::Annullato) => return Err(Errore::Annullato),
        Err(e) => e,
    };
    let Some(resto) = indirizzo.strip_prefix("http://") else { return Err(errore) };
    let sicuro = format!("https://{resto}");
    match riconosci_qui(&sicuro, ferma) {
        Ok((s, n)) => Ok((s, n, sicuro)),
        Err(Errore::Annullato) => Err(Errore::Annullato),
        Err(_) => Err(errore),
    }
}

fn riconosci_qui(indirizzo: &str, ferma: &Ferma) -> Esito<(Servizio, String)> {
    let r = richiesta(Richiesta::get(&format!("{indirizzo}/System/Info/Public")), None);
    match chiama(&r, "server", ferma)? {
        (200, v) if v.get("Id").is_some() => {
            let prodotto = v.get("ProductName").and_then(Value::as_str).unwrap_or_default();
            let servizio = if prodotto.to_lowercase().contains("jellyfin") { Servizio::Jellyfin } else { Servizio::Emby };
            let nome: String = v.get("ServerName").and_then(Value::as_str).unwrap_or_default().chars().take(60).collect();
            Ok((servizio, nome))
        }
        (c, _) => Err(Errore::valore(tf("A questo indirizzo non risponde un server Jellyfin o Emby ({0}).", &[&c]))),
    }
}

fn testo(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.chars().filter(|c| !c.is_control()).collect(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Collega un utente del server. La password serve solo qui e non si salva.
pub fn collega(indirizzo: &str, utente: &str, password: &str, ferma: &Ferma) -> Esito<Account> {
    let indirizzo = indirizzo_valido(indirizzo)?;
    if utente.trim().is_empty() || utente.len() > 200 || password.len() > 1000 {
        return Err(Errore::valore(t("Scrivi nome utente e password del server.")));
    }
    // l'indirizzo che risponde davvero (http diventato https) e' quello che si salva
    let (servizio, _, indirizzo) = riconosci(&indirizzo, ferma)?;
    let corpo = Zeroizing::new(json!({ "Username": utente.trim(), "Pw": password }).to_string());
    let r = richiesta(Richiesta::post(&format!("{indirizzo}/Users/AuthenticateByName"), corpo.as_bytes().to_vec()), None)
        .intestazione("Content-Type", "application/json");
    let v = match chiama(&r, servizio.nome(), ferma)? {
        (200, v) => v,
        (401, _) => return Err(Errore::valore(t("Nome utente o password sbagliati."))),
        (c, _) => return Err(Errore::valore(tf("Il server ha rifiutato l'accesso ({0}).", &[&c]))),
    };
    let token = Zeroizing::new(testo(&v, "AccessToken"));
    let utente_v = v.get("User").cloned().unwrap_or(Value::Null);
    let uid = testo(&utente_v, "Id");
    if token.is_empty() || uid.is_empty() || !uid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(Errore::valore(t("Risposta del server inattesa: accesso non riuscito.")));
    }
    let nome: String = testo(&utente_v, "Name").chars().take(60).collect();
    let a = Account {
        id: format!("{}|{indirizzo}|{uid}", servizio.nome().to_lowercase()),
        servizio,
        nome: if nome.is_empty() { utente.trim().to_string() } else { nome },
        indirizzo,
        utente: uid,
        ultima_ok: 0,
        errore: String::new(),
    };
    crate::spotify::chiavi::salva(&super::chiave(&a.id), &token)?;
    super::metti_account(a.clone())?;
    Ok(a)
}

/// Tutte le voci con un filtro (`IsPlayed`, `IsFavorite`), a pagine.
fn voci(a: &Account, token: &str, filtro: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<Vec<Value>> {
    let mut tutte = Vec::new();
    loop {
        let url = format!(
            "{}/Users/{}/Items?Recursive=true&IncludeItemTypes={TIPI}&Filters={filtro}&Fields=ProviderIds,ProductionYear&EnableUserData=true&SortBy=DatePlayed&SortOrder=Descending&StartIndex={}&Limit={PAGINA}",
            a.indirizzo,
            a.utente,
            tutte.len()
        );
        let pagina = match chiama(&richiesta(Richiesta::get(&url), Some(token)), a.servizio.nome(), ferma)? {
            (200, v) => v,
            (401, _) => return Err(Errore::valore(t("Accesso al server scaduto o tolto: collega di nuovo l'account."))),
            (c, _) => return Err(Errore::valore(tf("Il server ha risposto {0} leggendo la libreria.", &[&c]))),
        };
        let elementi = pagina.get("Items").and_then(Value::as_array).cloned().unwrap_or_default();
        let totale = pagina.get("TotalRecordCount").and_then(Value::as_u64).unwrap_or(0) as usize;
        let n = elementi.len();
        tutte.extend(elementi);
        avanza(&tf("{0}: {1} voci", &[&filtro, &tutte.len()]));
        if n == 0 || tutte.len() >= totale || tutte.len() >= MASSIMO {
            return Ok(tutte);
        }
    }
}

/// Una voce in una riga di `visti.csv`.
fn riga(v: &Value) -> Vec<String> {
    let dati = v.get("UserData").cloned().unwrap_or(Value::Null);
    let id = v.get("ProviderIds").cloned().unwrap_or(Value::Null);
    let quando = testo(&dati, "LastPlayedDate");
    let quando = quando.get(..19).map(|q| q.replace('T', " ")).unwrap_or(quando);
    let si_no = |k: &str| if dati.get(k).and_then(Value::as_bool) == Some(true) { "true" } else { "false" }.to_string();
    let serie = if testo(v, "SeriesName").is_empty() { testo(v, "AlbumArtist") } else { testo(v, "SeriesName") };
    [
        testo(v, "Type"),
        testo(v, "Name"),
        serie,
        testo(v, "ParentIndexNumber"),
        testo(v, "IndexNumber"),
        testo(v, "ProductionYear"),
        si_no("Played"),
        testo(&dati, "PlayCount"),
        quando,
        si_no("IsFavorite"),
        testo(&id, "Imdb"),
        testo(&id, "Tmdb"),
        testo(&id, "Tvdb"),
        testo(v, "Id"),
    ]
    .into_iter()
    .map(|c| crate::esporta::cella(&c))
    .collect()
}

/// Com'e' andata una copia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EsitoServer {
    pub visti: usize,
    pub preferiti: usize,
    pub cartella: PathBuf,
    pub zip: PathBuf,
}

/// Copia visti e preferiti di un account del server.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoServer> {
    let i = super::carica()?;
    let a = i.account(id).cloned().ok_or_else(|| Errore::valore(t("Nessun account con questo id.")))?;
    if !matches!(a.servizio, Servizio::Jellyfin | Servizio::Emby) {
        return Err(Errore::valore(t("Questo account non e' un server Jellyfin o Emby.")));
    }
    let esito = (|| -> Esito<EsitoServer> {
        let token = super::token(&a.id)?;
        let visti = voci(&a, &token, "IsPlayed", ferma, avanza)?;
        let preferiti = voci(&a, &token, "IsFavorite", ferma, avanza)?;
        let (n_visti, n_pref) = (visti.len(), preferiti.len());
        // una voce sola anche se vista e preferita; le piu' recenti prima
        let mut per_id: BTreeMap<String, Value> = BTreeMap::new();
        for v in visti.into_iter().chain(preferiti) {
            per_id.entry(testo(&v, "Id")).or_insert(v);
        }
        let mut righe: Vec<Vec<String>> = per_id.values().map(riga).collect();
        righe.sort_by(|x, y| y[8].cmp(&x[8]).then_with(|| x[1].cmp(&y[1])));
        let cartella = super::cartella_account(&a)?;
        let zip = super::salva_copia(&cartella, &[("visti.csv".to_string(), crate::spotify::copia::fai_csv(&COLONNE, &righe))])?;
        Ok(EsitoServer { visti: n_visti, preferiti: n_pref, cartella, zip })
    })();
    let segno = match &esito {
        Ok(_) => Ok(()),
        Err(e) => Err(Errore::valore(e.to_string())),
    };
    super::segna_esito(&a.id, &segno)?;
    esito
}
