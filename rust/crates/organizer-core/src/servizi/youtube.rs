// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! YouTube con la YouTube Data API v3 ufficiale, sola lettura (`youtube.readonly`).
//!
//! Login PKCE nel browser con l'app desktop dell'utente (Google Cloud): Client ID e client secret
//! del client «desktop» (Google lo chiama secret ma per le app desktop non e' segreto; si tiene
//! comunque cifrato). Copia: playlist del canale coi video, «Mi piace» (LL), iscrizioni. Ogni
//! chiamata costa 1 unita' sulle 10.000 al giorno. Cronologia e «Guarda piu' tardi» non escono
//! dall'API: solo dal Google Takeout (sezione file scaricati).

use std::collections::HashSet;

use serde_json::Value;

use super::oauth::{Fornitore, Sessione};
use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://www.googleapis.com/youtube/v3";

pub const FORNITORE: Fornitore = Fornitore {
    servizio: Servizio::Youtube,
    app: "YouTube",
    autorizza: "https://accounts.google.com/o/oauth2/v2/auth",
    token: "https://oauth2.googleapis.com/token",
    permessi: "https://www.googleapis.com/auth/youtube.readonly",
    extra: &[("access_type", "offline"), ("prompt", "consent select_account")],
    con_segreto: true,
    corpo_json: false,
    ritorno: "127.0.0.1",
};

/// Pagine al massimo per elenco (50 voci a pagina).
const PAGINE: usize = 400;

const COL_VIDEO: [&str; 6] = ["Titolo", "Canale", "Indirizzo", "Aggiunto", "Pubblicato", "Id video"];
const COL_PLAYLIST: [&str; 6] = ["Nome", "Descrizione", "Video", "Privacy", "File", "Id"];
const COL_ISCRIZIONI: [&str; 3] = ["Canale", "Indirizzo", "Id canale"];

fn testo(v: &Value, puntatore: &str) -> String {
    match v.pointer(puntatore) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn id_buono(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Collega un account: login nel browser, poi il canale dell'utente.
pub fn collega(ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Account> {
    let tk = super::oauth::login(&FORNITORE, ferma, apri)?;
    let r = crate::rete::Richiesta::get(&format!("{API}/channels?part=snippet&mine=true"))
        .intestazione("Authorization", &format!("Bearer {}", tk.accesso.as_str()))
        .intestazione("Accept", "application/json")
        .rimandi(crate::rete::Rimandi::Nessuno);
    let v = match super::chiama(&r, "YouTube", ferma)? {
        (200, v) => v,
        (c, _) => return Err(Errore::valore(tf("YouTube ha risposto {0} chiedendo il canale.", &[&c]))),
    };
    let canale = v.pointer("/items/0").cloned().unwrap_or(Value::Null);
    let id = testo(&canale, "/id");
    if !id_buono(&id) {
        return Err(Errore::valore(t("Questo account Google non ha un canale YouTube: creane uno (anche vuoto) e riprova.")));
    }
    super::nuovo_account(Servizio::Youtube, &id, &testo(&canale, "/snippet/title"), &tk.rinnovo)
}

/// Tutte le voci di un elenco a pagine (`nextPageToken`).
fn tutte(s: &mut Sessione, percorso: &str, ferma: &Ferma) -> Esito<Vec<Value>> {
    let mut voci = Vec::new();
    let mut pagina = String::new();
    for _ in 0..PAGINE {
        let sep = if percorso.contains('?') { '&' } else { '?' };
        let mut url = format!("{API}{percorso}{sep}maxResults=50");
        if !pagina.is_empty() {
            url.push_str(&format!("&pageToken={}", crate::rete::quote_plus(&pagina)));
        }
        let v = match s.get(&url, ferma)? {
            (200, v) => v,
            (403, _) => return Err(Errore::valore(t("YouTube nega la lettura (quota del giorno finita o permesso mancante)."))),
            (c, _) => return Err(Errore::valore(tf("YouTube ha risposto {0}.", &[&c]))),
        };
        voci.extend(v.get("items").and_then(Value::as_array).cloned().unwrap_or_default());
        match v.get("nextPageToken").and_then(Value::as_str) {
            Some(p) if !p.is_empty() && p.len() < 200 => pagina = p.to_string(),
            _ => break,
        }
    }
    Ok(voci)
}

fn righe_video(voci: &[Value]) -> Vec<Vec<String>> {
    voci.iter()
        .filter_map(|v| {
            let vid = testo(v, "/contentDetails/videoId");
            if !id_buono(&vid) {
                return None;
            }
            Some(vec![
                testo(v, "/snippet/title"),
                testo(v, "/snippet/videoOwnerChannelTitle"),
                format!("https://www.youtube.com/watch?v={vid}"),
                testo(v, "/snippet/publishedAt"),
                testo(v, "/contentDetails/videoPublishedAt"),
                vid,
            ])
        })
        .collect()
}

/// Copia un account YouTube.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::Youtube)?;
    super::con_esito(&a, || {
        let mut s = Sessione::apri(FORNITORE, &a.id, ferma)?;
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        avanza(&t("canale"));
        let canale = s.json(&format!("{API}/channels?part=contentDetails&mine=true"), ferma)?;
        let mi_piace = testo(&canale, "/items/0/contentDetails/relatedPlaylists/likes");
        if id_buono(&mi_piace) {
            avanza(&t("video piaciuti"));
            match tutte(&mut s, &format!("/playlistItems?part=snippet,contentDetails&playlistId={mi_piace}"), ferma) {
                Ok(v) => {
                    let righe = righe_video(&v);
                    esito.parti.push(("youtube_mi_piace.csv".into(), righe.len()));
                    file.push(("youtube_mi_piace.csv".into(), fai_csv(&COL_VIDEO, &righe)));
                }
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => esito.saltate.push(t("video piaciuti")),
            }
        }
        avanza(&t("iscrizioni"));
        let iscr = tutte(&mut s, "/subscriptions?part=snippet&mine=true", ferma)?;
        let righe: Vec<Vec<String>> = iscr
            .iter()
            .filter_map(|v| {
                let cid = testo(v, "/snippet/resourceId/channelId");
                id_buono(&cid).then(|| vec![testo(v, "/snippet/title"), format!("https://www.youtube.com/channel/{cid}"), cid])
            })
            .collect();
        esito.parti.push(("youtube_iscrizioni.csv".into(), righe.len()));
        file.push(("youtube_iscrizioni.csv".into(), fai_csv(&COL_ISCRIZIONI, &righe)));
        avanza(&t("playlist"));
        let elenco = tutte(&mut s, "/playlists?part=snippet,contentDetails,status&mine=true", ferma)?;
        let (mut usati, mut righe_pl) = (HashSet::new(), Vec::new());
        for p in elenco {
            let pid = testo(&p, "/id");
            if !id_buono(&pid) {
                continue;
            }
            let nome = testo(&p, "/snippet/title");
            avanza(&tf("playlist: {0}", &[&nome]));
            let video = match tutte(&mut s, &format!("/playlistItems?part=snippet,contentDetails&playlistId={pid}"), ferma) {
                Ok(v) => righe_video(&v),
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => {
                    esito.saltate.push(nome.clone());
                    continue;
                }
            };
            let f = super::nome_playlist(&nome, &mut usati);
            righe_pl.push(vec![nome, testo(&p, "/snippet/description"), video.len().to_string(), testo(&p, "/status/privacyStatus"), f.clone(), pid]);
            file.push((f, fai_csv(&COL_VIDEO, &video)));
        }
        esito.parti.push(("youtube_playlist.csv".into(), righe_pl.len()));
        file.push(("youtube_playlist.csv".into(), fai_csv(&COL_PLAYLIST, &righe_pl)));
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
