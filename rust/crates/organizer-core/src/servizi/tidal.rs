// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Tidal con l'API ufficiale `openapi.tidal.com/v2` (JSON:API), sola lettura.
//!
//! Login PKCE nel browser con l'app dell'utente (developer.tidal.com). Copia: brani, album,
//! artisti preferiti e playlist (proprie e salvate) coi loro brani. Paginazione solo a cursore
//! (`links.next`). Da provare sul vero: serve un account Tidal (vedi `PIANO_EXPORT.md`).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::oauth::{Fornitore, Sessione};
use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://openapi.tidal.com/v2";

pub const FORNITORE: Fornitore = Fornitore {
    servizio: Servizio::Tidal,
    app: "Tidal",
    autorizza: "https://login.tidal.com/authorize",
    token: "https://auth.tidal.com/v1/oauth2/token",
    permessi: "user.read collection.read playlists.read",
    extra: &[],
    con_segreto: false,
    corpo_json: false,
    ritorno: "127.0.0.1",
};

/// Pagine al massimo per elenco (una pagina JSON:API ha 20 voci circa).
const PAGINE: usize = 2_000;

const COL_BRANI: [&str; 8] = ["Titolo", "Versione", "Artisti", "Album", "ISRC", "Durata", "Aggiunto", "Id"];
const COL_ALBUM: [&str; 6] = ["Titolo", "Artisti", "Uscita", "Brani", "Aggiunto", "Id"];
const COL_ARTISTI: [&str; 3] = ["Nome", "Aggiunto", "Id"];
const COL_PLAYLIST: [&str; 6] = ["Nome", "Descrizione", "Brani", "Propria", "File", "Id"];

fn sessione(id: &str, ferma: &Ferma) -> Esito<Sessione> {
    let mut s = Sessione::apri(FORNITORE, id, ferma)?;
    s.accept = "application/vnd.api+json";
    Ok(s)
}

/// Collega un account: login nel browser, poi chi e' l'utente.
pub fn collega(ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Account> {
    let tk = super::oauth::login(&FORNITORE, ferma, apri)?;
    let r = crate::rete::Richiesta::get(&format!("{API}/users/me"))
        .intestazione("Authorization", &format!("Bearer {}", tk.accesso.as_str()))
        .intestazione("Accept", "application/vnd.api+json")
        .rimandi(crate::rete::Rimandi::Nessuno);
    let me = match super::chiama(&r, "Tidal", ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("Tidal ha risposto {0} chiedendo chi e' l'utente.", &[&c]))),
    };
    let d = me.get("data").cloned().unwrap_or(Value::Null);
    let id = testo(&d, "id");
    let attr = d.get("attributes").cloned().unwrap_or(Value::Null);
    let nome = [testo(&attr, "username"), testo(&attr, "firstName"), testo(&attr, "email")]
        .into_iter()
        .find(|n| !n.is_empty())
        .map(|n| n.split('@').next().unwrap_or_default().to_string())
        .unwrap_or_default();
    super::nuovo_account(Servizio::Tidal, &id, &nome, &tk.rinnovo)
}

fn testo(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// «PT3M5S» in «3:05».
pub fn durata(iso: &str) -> String {
    let Some(resto) = iso.strip_prefix("PT") else { return iso.to_string() };
    let (mut ore, mut minuti, mut secondi, mut n) = (0u64, 0u64, 0u64, String::new());
    for c in resto.chars() {
        match c {
            '0'..='9' => n.push(c),
            'H' => ore = std::mem::take(&mut n).parse().unwrap_or(0),
            'M' => minuti = std::mem::take(&mut n).parse().unwrap_or(0),
            'S' => secondi = std::mem::take(&mut n).split('.').next().unwrap_or("0").parse().unwrap_or(0),
            '.' => n.push(c),
            _ => return iso.to_string(),
        }
    }
    if ore > 0 { format!("{ore}:{minuti:02}:{secondi:02}") } else { format!("{minuti}:{secondi:02}") }
}

/// Un elenco JSON:API intero: le voci (`data`) e le risorse incluse (`included`) per tipo e id.
struct Elenco {
    voci: Vec<Value>,
    incluse: HashMap<(String, String), Value>,
}

fn tutto(s: &mut Sessione, percorso: &str, ferma: &Ferma) -> Esito<Elenco> {
    let mut e = Elenco { voci: Vec::new(), incluse: HashMap::new() };
    let mut url = format!("{API}{percorso}");
    for _ in 0..PAGINE {
        let v = s.json(&url, ferma)?;
        e.voci.extend(v.get("data").and_then(Value::as_array).cloned().unwrap_or_default());
        for r in v.get("included").and_then(Value::as_array).cloned().unwrap_or_default() {
            e.incluse.insert((testo(&r, "type"), testo(&r, "id")), r);
        }
        match v.pointer("/links/next").and_then(Value::as_str) {
            Some(n) if n.starts_with('/') => url = format!("{API}{n}"),
            Some(n) if n.starts_with(API) => url = n.to_string(),
            _ => break, // finito (o un indirizzo fuori da Tidal: non si segue)
        }
    }
    Ok(e)
}

impl Elenco {
    fn risorsa(&self, rif: &Value) -> Option<&Value> {
        self.incluse.get(&(testo(rif, "type"), testo(rif, "id")))
    }

    /// I nomi delle risorse collegate (`artists`, `albums`) di una risorsa.
    fn nomi(&self, r: &Value, rel: &str, campo: &str) -> String {
        let rif = r.pointer(&format!("/relationships/{rel}/data")).and_then(Value::as_array).cloned().unwrap_or_default();
        rif.iter()
            .filter_map(|x| self.risorsa(x))
            .map(|x| testo(x.get("attributes").unwrap_or(&Value::Null), campo))
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn riga_brano(e: &Elenco, voce: &Value) -> Option<Vec<String>> {
    let r = e.risorsa(voce)?;
    let a = r.get("attributes").cloned().unwrap_or(Value::Null);
    Some(vec![
        testo(&a, "title"),
        testo(&a, "version"),
        e.nomi(r, "artists", "name"),
        e.nomi(r, "albums", "title"),
        testo(&a, "isrc"),
        durata(&testo(&a, "duration")),
        testo(voce.get("meta").unwrap_or(&Value::Null), "addedAt"),
        testo(r, "id"),
    ])
}

/// Copia un account Tidal.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::Tidal)?;
    super::con_esito(&a, || {
        let mut s = sessione(&a.id, ferma)?;
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        let parte = |esito: &mut EsitoCopia, file: &mut Vec<(String, Vec<u8>)>, nome: &str, col: &[&str], righe: Vec<Vec<String>>| {
            esito.parti.push((nome.to_string(), righe.len()));
            file.push((nome.to_string(), fai_csv(col, &righe)));
        };
        avanza(&t("brani preferiti"));
        let e = tutto(&mut s, "/userCollectionTracks/me/relationships/items?include=items,items.artists,items.albums", ferma)?;
        let righe = e.voci.iter().filter_map(|v| riga_brano(&e, v)).collect();
        parte(&mut esito, &mut file, "tidal_brani.csv", &COL_BRANI, righe);
        avanza(&t("album preferiti"));
        let e = tutto(&mut s, "/userCollectionAlbums/me/relationships/items?include=items,items.artists", ferma)?;
        let righe = e
            .voci
            .iter()
            .filter_map(|v| {
                let r = e.risorsa(v)?;
                let at = r.get("attributes").cloned().unwrap_or(Value::Null);
                Some(vec![
                    testo(&at, "title"),
                    e.nomi(r, "artists", "name"),
                    testo(&at, "releaseDate"),
                    testo(&at, "numberOfItems"),
                    testo(v.get("meta").unwrap_or(&Value::Null), "addedAt"),
                    testo(r, "id"),
                ])
            })
            .collect();
        parte(&mut esito, &mut file, "tidal_album.csv", &COL_ALBUM, righe);
        avanza(&t("artisti preferiti"));
        let e = tutto(&mut s, "/userCollectionArtists/me/relationships/items?include=items", ferma)?;
        let righe = e
            .voci
            .iter()
            .filter_map(|v| {
                let r = e.risorsa(v)?;
                Some(vec![testo(r.get("attributes").unwrap_or(&Value::Null), "name"), testo(v.get("meta").unwrap_or(&Value::Null), "addedAt"), testo(r, "id")])
            })
            .collect();
        parte(&mut esito, &mut file, "tidal_artisti.csv", &COL_ARTISTI, righe);
        // playlist: proprie e salvate, una volta sola
        avanza(&t("playlist"));
        let proprie = tutto(&mut s, "/playlists?filter%5Bowners.id%5D=me", ferma)?;
        let salvate = tutto(&mut s, "/userCollectionPlaylists/me/relationships/items?include=items", ferma)?;
        let mut elenco: Vec<(Value, bool)> = proprie.voci.iter().map(|p| (p.clone(), true)).collect();
        for v in &salvate.voci {
            if let Some(r) = salvate.risorsa(v)
                && !elenco.iter().any(|(p, _)| testo(p, "id") == testo(r, "id"))
            {
                elenco.push((r.clone(), false));
            }
        }
        let mut usati = HashSet::new();
        let mut righe_pl = Vec::new();
        for (p, propria) in elenco {
            let pid = testo(&p, "id");
            if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                continue;
            }
            let at = p.get("attributes").cloned().unwrap_or(Value::Null);
            let nome = testo(&at, "name");
            avanza(&tf("playlist: {0}", &[&nome]));
            let e = match tutto(&mut s, &format!("/playlists/{pid}/relationships/items?include=items,items.artists,items.albums"), ferma) {
                Ok(e) => e,
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => {
                    esito.saltate.push(nome.clone());
                    continue;
                }
            };
            let brani: Vec<Vec<String>> = e.voci.iter().filter_map(|v| riga_brano(&e, v)).collect();
            let f = super::nome_playlist(&nome, &mut usati);
            righe_pl.push(vec![nome, testo(&at, "description"), brani.len().to_string(), propria.to_string(), f.clone(), pid]);
            file.push((f, fai_csv(&COL_BRANI, &brani)));
        }
        parte(&mut esito, &mut file, "tidal_playlist.csv", &COL_PLAYLIST, righe_pl);
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
