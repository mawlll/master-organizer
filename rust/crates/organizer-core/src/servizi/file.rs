// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File scaricati a mano dall'utente: niente account, niente rete.
//!
//! Riconosce (dal nome e dall'intestazione, anche dentro uno zip o una cartella):
//! - Netflix «Scarica tutto» di un profilo (`Title,Date`) e il pacchetto dei dati personali
//!   (`CONTENT_INTERACTION/ViewingActivity.csv`);
//! - Spotify, pacchetto dei dati (`StreamingHistory_*.json`) e cronologia estesa
//!   (`Streaming_History_Audio_*.json`);
//! - Google Takeout di YouTube (`watch-history.json`, `subscriptions.csv`, playlist in CSV).
//!
//! Li unisce in CSV fissi dentro la cartella scelta: un file importato due volte non raddoppia
//! le righe, e un pacchetto nuovo aggiunge solo le righe nuove. Non copia mai IP, user agent,
//! nomi utente interni o paese di collegamento.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::spotify::copia::fai_csv;
use crate::spotify::importa::leggi_csv;

/// Il file piu' grande che si legge (la cronologia estesa di Spotify sta sui 15 MB a file).
const TETTO_FILE: u64 = 128 * 1024 * 1024;
/// File guardati al massimo in una cartella o in uno zip (un Takeout intero ne ha migliaia).
const TETTO_VOCI: usize = 20_000;
/// Profondita' massima delle sottocartelle.
const PROFONDITA: usize = 8;

/// Un CSV di uscita: nome, colonne, colonna della data (per l'ordine).
struct Uscita {
    nome: &'static str,
    colonne: &'static [&'static str],
    data: Option<usize>,
}

const NETFLIX: Uscita = Uscita {
    nome: "netflix.csv",
    colonne: &["Profilo", "Data", "Titolo", "Serie", "Stagione", "Episodio", "Durata", "Dispositivo"],
    data: Some(1),
};
const SPOTIFY: Uscita = Uscita {
    nome: "spotify_ascolti.csv",
    colonne: &[
        "Data", "Brano", "Artista", "Album", "Podcast", "Episodio", "URI", "Durata (ms)", "Inizio", "Fine", "Casuale", "Saltato",
        "Offline",
    ],
    data: Some(0),
};
const YT_CRONOLOGIA: Uscita = Uscita {
    nome: "youtube_cronologia.csv",
    colonne: &["Data", "Titolo", "Indirizzo", "Canale", "Servizio"],
    data: Some(0),
};
const YT_ISCRIZIONI: Uscita =
    Uscita { nome: "youtube_iscrizioni.csv", colonne: &["Canale", "Indirizzo", "Id canale"], data: None };
const YT_PLAYLIST: Uscita =
    Uscita { nome: "youtube_playlist.csv", colonne: &["Playlist", "Video", "Aggiunto"], data: Some(2) };

const USCITE: [&Uscita; 5] = [&NETFLIX, &SPOTIFY, &YT_CRONOLOGIA, &YT_ISCRIZIONI, &YT_PLAYLIST];

/// Che file e'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fonte {
    /// «Scarica tutto» di un profilo: il nome del profilo, se il file e' stato rinominato
    NetflixProfilo(String),
    NetflixPacchetto,
    SpotifyEsteso,
    SpotifyBase,
    YoutubeCronologia,
    YoutubeIscrizioni,
    /// il nome della playlist (dal nome del file)
    YoutubePlaylist(String),
}

/// Un CSV aggiornato.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Parte {
    pub file: String,
    pub nuove: usize,
    pub totale: usize,
}

/// Com'e' andata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EsitoFile {
    pub cartella: PathBuf,
    pub parti: Vec<Parte>,
    /// file letti e riconosciuti (nome dentro lo zip o la cartella)
    pub letti: Vec<String>,
    /// file troppo grandi o rovinati
    pub saltati: Vec<String>,
}

/// La parte finale di un nome (dentro uno zip si usa sempre «/»).
fn base(nome: &str) -> &str {
    nome.rsplit(['/', '\\']).next().unwrap_or(nome)
}

fn stelo(nome: &str) -> String {
    let b = base(nome);
    b.rsplit_once('.').map_or(b, |(s, _)| s).to_string()
}

fn senza_bom(dati: &[u8]) -> String {
    let testo = String::from_utf8_lossy(dati);
    testo.strip_prefix('\u{feff}').unwrap_or(&testo).to_string()
}

/// Riconosce un file dal nome e dal contenuto.
pub fn riconosci(nome: &str, dati: &[u8]) -> Option<Fonte> {
    let b = base(nome).to_lowercase();
    if b.ends_with(".json") {
        if b.starts_with("streaming_history_audio") {
            return Some(Fonte::SpotifyEsteso);
        }
        if b.starts_with("streaminghistory") {
            return Some(Fonte::SpotifyBase);
        }
        if b.starts_with("watch-history") {
            return Some(Fonte::YoutubeCronologia);
        }
        return None;
    }
    if !b.ends_with(".csv") {
        return None;
    }
    let testo = senza_bom(&dati[..dati.len().min(64 * 1024)]);
    let prima = testo.lines().next().unwrap_or("").trim().to_lowercase().replace('"', "");
    if prima == "title,date" {
        let s = stelo(nome);
        let profilo = if s.eq_ignore_ascii_case("NetflixViewingHistory") { String::new() } else { s };
        return Some(Fonte::NetflixProfilo(profilo));
    }
    if prima.contains("profile name") && prima.contains("start time") && prima.contains("title") {
        return Some(Fonte::NetflixPacchetto);
    }
    if prima.starts_with("channel id") {
        return Some(Fonte::YoutubeIscrizioni);
    }
    // le playlist di Takeout: l'intestazione dei video puo' arrivare dopo qualche riga di dati
    if testo.lines().take(10).any(|r| r.trim().to_lowercase().replace('"', "").starts_with("video id")) {
        return Some(Fonte::YoutubePlaylist(stelo(nome)));
    }
    None
}

/// Una cella pulita: niente a capo o caratteri di controllo, e niente formule nei fogli di calcolo.
fn pulita(v: &str) -> String {
    let s: String = v.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    crate::esporta::cella(s.trim())
}

fn testo_di(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => pulita(s),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// «2024-03-25T21:05:09.123Z» o «2024-03-25 21:05» in «2024-03-25 21:05:09».
pub(crate) fn data_iso(s: &str) -> String {
    let s = s.trim().replace('T', " ");
    let s = s.trim_end_matches('Z');
    let s = s.split('.').next().unwrap_or(s);
    let (giorno, ora) = s.split_once(' ').unwrap_or((s, ""));
    if ora.is_empty() {
        return giorno.to_string();
    }
    let mut pezzi: Vec<String> = ora.split(':').map(|p| format!("{:0>2}", p.trim())).collect();
    while pezzi.len() < 3 {
        pezzi.push("00".into());
    }
    format!("{giorno} {}", pezzi.join(":"))
}

/// «Serie: Season 1: Episodio» in (serie, stagione, episodio); i film restano interi.
pub(crate) fn titolo_netflix(titolo: &str) -> (String, String, String) {
    let pezzi: Vec<&str> = titolo.split(": ").collect();
    if pezzi.len() >= 3 {
        (pulita(pezzi[0]), pulita(pezzi[1]), pulita(&pezzi[2..].join(": ")))
    } else {
        (String::new(), String::new(), String::new())
    }
}

/// Le date del «Scarica tutto» di Netflix seguono la regione dell'account: giorno o mese
/// prima, anno a 2 o 4 cifre. L'ordine si decide per file intero: un primo numero oltre 12 =
/// giorno prima, un secondo oltre 12 = mese prima, se no giorno prima (l'uso europeo).
pub(crate) fn date_netflix(date: &[String]) -> Vec<String> {
    let parti = |d: &str| -> Option<(u32, u32, u32, bool)> {
        let n: Vec<&str> = d.trim().split(['/', '.', '-']).collect();
        let [a, b, c] = n.as_slice() else { return None };
        let (a, b, c): (u32, u32, u32) = (a.parse().ok()?, b.parse().ok()?, c.parse().ok()?);
        Some((a, b, c, n[0].len() == 4))
    };
    let mut giorno_prima = None;
    for d in date {
        if let Some((a, b, _, false)) = parti(d) {
            if a > 12 {
                giorno_prima = Some(true);
                break;
            }
            if b > 12 {
                giorno_prima = Some(false);
                break;
            }
        }
    }
    let giorno_prima = giorno_prima.unwrap_or(true);
    date.iter()
        .map(|d| match parti(d) {
            Some((a, b, c, true)) => format!("{a:04}-{b:02}-{c:02}"),
            Some((a, b, c, false)) => {
                let anno = if c < 100 { 2000 + c } else { c };
                let (g, m) = if giorno_prima { (a, b) } else { (b, a) };
                if (1..=12).contains(&m) && (1..=31).contains(&g) { format!("{anno:04}-{m:02}-{g:02}") } else { pulita(d) }
            }
            None => pulita(d),
        })
        .collect()
}

fn mappa(intestazione: &[String]) -> impl Fn(&[String], &str) -> String + '_ {
    move |riga: &[String], chiave: &str| {
        intestazione
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(chiave))
            .and_then(|i| riga.get(i))
            .map(|v| pulita(v))
            .unwrap_or_default()
    }
}

fn netflix_profilo(profilo: &str, dati: &[u8]) -> Vec<Vec<String>> {
    let righe: Vec<Vec<String>> = leggi_csv(dati).into_iter().skip(1).filter(|r| r.len() >= 2).collect();
    let date = date_netflix(&righe.iter().map(|r| r[1].clone()).collect::<Vec<_>>());
    righe
        .iter()
        .zip(date)
        .filter(|(r, _)| !r[0].trim().is_empty())
        .map(|(r, data)| {
            let (serie, stagione, episodio) = titolo_netflix(&r[0]);
            vec![pulita(profilo), data, pulita(&r[0]), serie, stagione, episodio, String::new(), String::new()]
        })
        .collect()
}

fn netflix_pacchetto(dati: &[u8]) -> Vec<Vec<String>> {
    let mut righe = leggi_csv(dati).into_iter();
    let Some(intestazione) = righe.next() else { return Vec::new() };
    let campo = mappa(&intestazione);
    righe
        .filter(|r| campo(r, "Supplemental Video Type").is_empty() && !campo(r, "Title").is_empty())
        .map(|r| {
            let titolo = campo(&r, "Title");
            let (serie, stagione, episodio) = titolo_netflix(&titolo);
            vec![
                campo(&r, "Profile Name"),
                data_iso(&campo(&r, "Start Time")),
                titolo,
                serie,
                stagione,
                episodio,
                campo(&r, "Duration"),
                campo(&r, "Device Type"),
            ]
        })
        .collect()
}

fn elenco_json(dati: &[u8]) -> Vec<Value> {
    match serde_json::from_slice::<Value>(dati) {
        Ok(Value::Array(v)) => v,
        _ => Vec::new(),
    }
}

fn spotify_esteso(dati: &[u8]) -> Vec<Vec<String>> {
    elenco_json(dati)
        .iter()
        .filter_map(|v| {
            let (brano, episodio) = (testo_di(v, "master_metadata_track_name"), testo_di(v, "episode_name"));
            let libro = testo_di(v, "audiobook_title");
            if brano.is_empty() && episodio.is_empty() && libro.is_empty() {
                return None; // righe senza metadati (Spotify ne ha migliaia in certi pacchetti)
            }
            let uri = [testo_di(v, "spotify_track_uri"), testo_di(v, "spotify_episode_uri"), testo_di(v, "audiobook_uri")]
                .into_iter()
                .find(|u| !u.is_empty())
                .unwrap_or_default();
            let podcast = if libro.is_empty() { testo_di(v, "episode_show_name") } else { libro };
            let episodio = if episodio.is_empty() { testo_di(v, "audiobook_chapter_title") } else { episodio };
            Some(vec![
                data_iso(&testo_di(v, "ts")),
                brano,
                testo_di(v, "master_metadata_album_artist_name"),
                testo_di(v, "master_metadata_album_album_name"),
                podcast,
                episodio,
                uri,
                testo_di(v, "ms_played"),
                testo_di(v, "reason_start"),
                testo_di(v, "reason_end"),
                testo_di(v, "shuffle"),
                testo_di(v, "skipped"),
                testo_di(v, "offline"),
            ])
        })
        .collect()
}

fn spotify_base(dati: &[u8]) -> Vec<Vec<String>> {
    elenco_json(dati)
        .iter()
        .filter_map(|v| {
            let (brano, episodio) = (testo_di(v, "trackName"), testo_di(v, "episodeName"));
            if brano.is_empty() && episodio.is_empty() {
                return None;
            }
            let vuota = String::new;
            Some(vec![
                data_iso(&testo_di(v, "endTime")),
                brano,
                testo_di(v, "artistName"),
                vuota(),
                testo_di(v, "podcastName"),
                episodio,
                vuota(),
                testo_di(v, "msPlayed"),
                vuota(),
                vuota(),
                vuota(),
                vuota(),
                vuota(),
            ])
        })
        .collect()
}

/// I prefissi del titolo nella cronologia (dipendono dalla lingua dell'account Google).
const PREFISSI_YT: [&str; 6] = ["Watched ", "Hai guardato ", "Ha guardato ", "Visto ", "Vu ", "Has visto "];

fn youtube_cronologia(dati: &[u8]) -> Vec<Vec<String>> {
    elenco_json(dati)
        .iter()
        .filter_map(|v| {
            let pubblicita = v.get("details").and_then(Value::as_array).is_some_and(|d| {
                d.iter().any(|x| x.get("name").and_then(Value::as_str).is_some_and(|n| n.contains("Ads")))
            });
            let indirizzo = testo_di(v, "titleUrl");
            if pubblicita || indirizzo.is_empty() {
                return None; // annunci e video rimossi (senza indirizzo)
            }
            let mut titolo = testo_di(v, "title");
            if let Some(p) = PREFISSI_YT.iter().find(|p| titolo.starts_with(**p)) {
                titolo = titolo[p.len()..].to_string();
            }
            let canale = v
                .get("subtitles")
                .and_then(Value::as_array)
                .and_then(|s| s.first())
                .map(|s| testo_di(s, "name"))
                .unwrap_or_default();
            Some(vec![data_iso(&testo_di(v, "time")), titolo, indirizzo, canale, testo_di(v, "header")])
        })
        .collect()
}

fn youtube_iscrizioni(dati: &[u8]) -> Vec<Vec<String>> {
    let mut righe = leggi_csv(dati).into_iter();
    let Some(intestazione) = righe.next() else { return Vec::new() };
    let campo = mappa(&intestazione);
    righe
        .map(|r| vec![campo(&r, "Channel Title"), campo(&r, "Channel Url"), campo(&r, "Channel Id")])
        .filter(|r| !r[2].is_empty())
        .collect()
}

fn youtube_playlist(nome: &str, dati: &[u8]) -> Vec<Vec<String>> {
    let righe = leggi_csv(dati);
    let Some(inizio) = righe.iter().position(|r| r.first().is_some_and(|c| c.trim().eq_ignore_ascii_case("video id"))) else {
        return Vec::new();
    };
    righe[inizio + 1..]
        .iter()
        .filter_map(|r| {
            let id = r.first()?.trim();
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return None;
            }
            let quando = r.get(1).map(|d| data_iso(d)).unwrap_or_default();
            Some(vec![pulita(nome), format!("https://www.youtube.com/watch?v={id}"), quando])
        })
        .collect()
}

/// Le righe di un file riconosciuto, e il CSV di uscita.
fn righe_di(fonte: &Fonte, dati: &[u8]) -> (&'static Uscita, Vec<Vec<String>>) {
    match fonte {
        Fonte::NetflixProfilo(p) => (&NETFLIX, netflix_profilo(p, dati)),
        Fonte::NetflixPacchetto => (&NETFLIX, netflix_pacchetto(dati)),
        Fonte::SpotifyEsteso => (&SPOTIFY, spotify_esteso(dati)),
        Fonte::SpotifyBase => (&SPOTIFY, spotify_base(dati)),
        Fonte::YoutubeCronologia => (&YT_CRONOLOGIA, youtube_cronologia(dati)),
        Fonte::YoutubeIscrizioni => (&YT_ISCRIZIONI, youtube_iscrizioni(dati)),
        Fonte::YoutubePlaylist(n) => (&YT_PLAYLIST, youtube_playlist(n, dati)),
    }
}

/// Un file trovato (nome come appare all'utente) e i suoi byte, o il motivo per saltarlo.
type Trovato = (String, Result<Vec<u8>, String>);

fn interessa(nome: &str) -> bool {
    let b = base(nome).to_lowercase();
    b.ends_with(".csv") || b.ends_with(".json")
}

fn leggi_con_tetto(r: impl Read) -> Result<Vec<u8>, String> {
    let mut dati = Vec::new();
    r.take(TETTO_FILE + 1).read_to_end(&mut dati).map_err(|e| e.to_string())?;
    if dati.len() as u64 > TETTO_FILE { Err(t("troppo grande")) } else { Ok(dati) }
}

fn dallo_zip(p: &Path, trovati: &mut Vec<Trovato>, ferma: &Ferma) -> Esito<()> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(p)?)
        .map_err(|_| Errore::valore(tf("«{0}» non e' uno zip leggibile.", &[&crate::base::nome(p)])))?;
    for i in 0..z.len().min(TETTO_VOCI) {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        let Ok(f) = z.by_index(i) else { continue };
        let Ok(nome) = f.name().map(|n| n.to_string()) else { continue };
        if f.is_file() && interessa(&nome) {
            let n = format!("{}/{nome}", crate::base::nome(p));
            trovati.push((n, leggi_con_tetto(f)));
        }
    }
    Ok(())
}

fn dalla_cartella(p: &Path, livello: usize, trovati: &mut Vec<Trovato>, ferma: &Ferma) -> Esito<()> {
    if livello > PROFONDITA || trovati.len() >= TETTO_VOCI {
        return Ok(());
    }
    let mut voci: Vec<_> = std::fs::read_dir(p)?.flatten().collect();
    voci.sort_by_key(|v| v.file_name());
    for v in voci {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        let Ok(tipo) = v.file_type() else { continue };
        let percorso = v.path();
        if tipo.is_dir() {
            dalla_cartella(&percorso, livello + 1, trovati, ferma)?;
        } else if tipo.is_file() {
            let nome = v.file_name().to_string_lossy().to_lowercase();
            if nome.ends_with(".zip") {
                dallo_zip(&percorso, trovati, ferma)?;
            } else if interessa(&nome) {
                let dati = std::fs::File::open(&percorso).map_err(|e| e.to_string()).and_then(leggi_con_tetto);
                trovati.push((percorso.display().to_string(), dati));
            }
        }
        // i collegamenti si saltano: si legge solo quello che c'e' davvero nella cartella
    }
    Ok(())
}

/// I file da guardare in quello che l'utente ha scelto (file, cartelle, zip).
fn raccogli(da: &[PathBuf], ferma: &Ferma) -> Esito<Vec<Trovato>> {
    let mut trovati = Vec::new();
    for p in da {
        let meta = std::fs::symlink_metadata(p)?;
        if meta.is_dir() {
            dalla_cartella(p, 0, &mut trovati, ferma)?;
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            dallo_zip(p, &mut trovati, ferma)?;
        } else if meta.is_file() {
            let dati = std::fs::File::open(p).map_err(|e| e.to_string()).and_then(leggi_con_tetto);
            trovati.push((p.display().to_string(), dati));
        }
    }
    Ok(trovati)
}

/// Unisce le righe nuove a quelle gia' nel CSV: nessun doppione, le piu' recenti prima.
fn unisci(u: &Uscita, cartella: &Path, nuove: Vec<Vec<String>>) -> Esito<Parte> {
    let f = cartella.join(u.nome);
    let mut tutte: BTreeSet<Vec<String>> = BTreeSet::new();
    match std::fs::read(&f) {
        Ok(dati) => {
            let mut righe = leggi_csv(&dati).into_iter();
            if righe.next().is_some_and(|h| h != u.colonne) {
                return Err(Errore::valore(tf("«{0}» non ha le colonne attese: non lo tocco.", &[&f.display()])));
            }
            tutte.extend(righe.filter(|r| r.len() == u.colonne.len()));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let prima = tutte.len();
    tutte.extend(nuove.into_iter().filter(|r| r.len() == u.colonne.len()));
    let nuove = tutte.len() - prima;
    let mut v: Vec<Vec<String>> = tutte.into_iter().collect();
    if let Some(i) = u.data {
        v.sort_by(|a, b| b[i].cmp(&a[i]).then_with(|| a.cmp(b)));
    }
    if nuove > 0 {
        super::scrivi_atomico(&f, &fai_csv(u.colonne, &v))?;
    }
    Ok(Parte { file: u.nome.to_string(), nuove, totale: v.len() })
}

/// Legge i file scelti (file, cartelle o zip) e aggiorna i CSV in `verso`.
pub fn importa(da: &[PathBuf], verso: &Path, ferma: &Ferma) -> Esito<EsitoFile> {
    let mut esito = EsitoFile { cartella: verso.to_path_buf(), ..EsitoFile::default() };
    let mut per_uscita: Vec<Vec<Vec<String>>> = vec![Vec::new(); USCITE.len()];
    for (nome, dati) in raccogli(da, ferma)? {
        let dati = match dati {
            Ok(d) => d,
            Err(motivo) => {
                esito.saltati.push(format!("{nome}: {motivo}"));
                continue;
            }
        };
        let Some(fonte) = riconosci(&nome, &dati) else { continue };
        let (u, righe) = righe_di(&fonte, &dati);
        if let Some(i) = USCITE.iter().position(|x| x.nome == u.nome) {
            per_uscita[i].extend(righe);
        }
        esito.letti.push(nome);
    }
    if esito.letti.is_empty() {
        return Err(Errore::valore(t(
            "Nessun file riconosciuto. Servono: il CSV «Scarica tutto» di Netflix, il pacchetto dei dati di Netflix o di Spotify, o il Google Takeout di YouTube (anche dentro lo zip).",
        )));
    }
    std::fs::create_dir_all(verso)?;
    for (u, righe) in USCITE.iter().zip(per_uscita) {
        if !righe.is_empty() {
            esito.parti.push(unisci(u, verso, righe)?);
        }
    }
    Ok(esito)
}

#[cfg(test)]
pub(crate) mod per_prove {
    pub(crate) use super::{data_iso, date_netflix, titolo_netflix};
}
