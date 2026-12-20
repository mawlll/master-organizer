// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La copia di un profilo, come `copia()` del prototipo (`C:\_docker\exportify\copie\app.py`).
//!
//! - Escono `<destinazione>/<profilo>/ultimo/*.csv` e `storico/AAAA-MM-GG_HHMMSS.zip`. Lo zip si
//!   scrive in un provvisorio e prende il nome vero a copia finita.
//! - CSV come Exportify (intestazioni inglesi, tutte le celle fra virgolette): li leggono gli
//!   strumenti che importano playlist.
//! - Playlist con `snapshot_id` uguale alla copia prima = ripresa dallo zip precedente, niente
//!   richieste. Playlist negata (403/404) = si tiene l'ultima versione buona e si segnala.
//!   Le parti in piu' (podcast, episodi, audiolibri, artisti seguiti, piu' ascoltati, recenti)
//!   negate da Spotify si saltano e si segnalano. Ogni altro errore = copia annullata: mai
//!   una copia monca.
//! - Un CSV aperto in un altro programma non fa fallire la copia: lo zip c'e' gia'.
//! - Gli zip piu' vecchi dei giorni scelti vanno nel Cestino, mai l'ultimo.
//! - Un blocco per profilo: finestra e giro pianificato insieme ruoterebbero lo stesso token.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::Value;

use super::api::{Problema, Sessione};
use super::{Archivio, Profilo, Salvata};
use crate::backup::Blocco;
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};

pub const COL_BRANI: [&str; 19] = [
    "Track URI",
    "Track Name",
    "Artist URI(s)",
    "Artist Name(s)",
    "Album URI",
    "Album Name",
    "Album Artist URI(s)",
    "Album Artist Name(s)",
    "Album Release Date",
    "Album Image URL",
    "Disc Number",
    "Track Number",
    "Track Duration (ms)",
    "Track Preview URL",
    "Explicit",
    "Popularity",
    "ISRC",
    "Added By",
    "Added At",
];
const COL_ALBUM: [&str; 12] = [
    "Album URI",
    "Album Name",
    "Album Artist URI(s)",
    "Album Artist Name(s)",
    "Album Type",
    "Album Release Date",
    "Total Tracks",
    "Label",
    "UPC",
    "Popularity",
    "Album Image URL",
    "Added At",
];
/// «Own» = la playlist e' del profilo copiato (l'import la ricrea; quelle di altri si seguono).
const COL_ELENCO: [&str; 9] = ["File", "Name", "URI", "Owner", "Description", "Public", "Collaborative", "Tracks", "Own"];
const COL_SHOW: [&str; 7] = ["Show URI", "Show Name", "Publisher", "Description", "Total Episodes", "Image URL", "Added At"];
const COL_EPISODI: [&str; 7] =
    ["Episode URI", "Episode Name", "Show URI", "Show Name", "Release Date", "Duration (ms)", "Added At"];
const COL_LIBRI: [&str; 8] =
    ["Audiobook URI", "Audiobook Name", "Author(s)", "Narrator(s)", "Publisher", "Total Chapters", "Image URL", "Added At"];
const COL_ARTISTI: [&str; 5] = ["Artist URI", "Artist Name", "Genres", "Followers", "Popularity"];

/// I file fissi (le playlist non possono prendere questi nomi).
const FISSI: [&str; 15] = [
    "_elenco_playlist.csv",
    "liked.csv",
    "saved_albums.csv",
    "saved_shows.csv",
    "saved_episodes.csv",
    "saved_audiobooks.csv",
    "followed_artists.csv",
    "top_tracks_short_term.csv",
    "top_tracks_medium_term.csv",
    "top_tracks_long_term.csv",
    "top_artists_short_term.csv",
    "top_artists_medium_term.csv",
    "top_artists_long_term.csv",
    "recently_played.csv",
    "_info.txt",
];

/// Una cella: testo, numero, vero/falso (in minuscolo come Python) o vuota.
fn cella(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(altro) => altro.to_string(),
    }
}

/// CSV con tutte le celle fra virgolette, righe con `\n` (`csv.QUOTE_ALL` di Exportify).
pub fn fai_csv(colonne: &[&str], righe: &[Vec<String>]) -> Vec<u8> {
    let mut out = String::new();
    let mut riga = |celle: &mut dyn Iterator<Item = &str>| {
        let pezzi: Vec<String> = celle.map(|c| format!("\"{}\"", c.replace('"', "\"\""))).collect();
        out.push_str(&pezzi.join(","));
        out.push('\n');
    };
    riga(&mut colonne.iter().copied());
    for r in righe {
        riga(&mut r.iter().map(String::as_str));
    }
    out.into_bytes()
}

fn campo<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k)
}

fn testo(v: &Value, k: &str) -> String {
    cella(v.get(k))
}

fn uri_di(elenco: Option<&Value>) -> String {
    elenco.and_then(Value::as_array).map_or(String::new(), |a| {
        a.iter().map(|x| x.get("uri").and_then(Value::as_str).unwrap_or_default()).collect::<Vec<_>>().join(", ")
    })
}

/// I nomi separati da virgole; una virgola nel nome diventa `\,` (come Exportify).
fn nomi_di(elenco: Option<&Value>) -> String {
    elenco.and_then(Value::as_array).map_or(String::new(), |a| {
        a.iter()
            .map(|x| x.get("name").and_then(Value::as_str).unwrap_or_default().replace(',', "\\,"))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

fn immagine(v: &Value) -> String {
    v.get("images").and_then(Value::as_array).and_then(|a| a.first()).map(|i| testo(i, "url")).unwrap_or_default()
}

/// Il brano di una voce: `track` (API vecchia), `item` (API di febbraio 2026) o la voce stessa
/// (piu' ascoltati). `None` = brano tolto da Spotify.
fn brano(v: &Value) -> Option<&Value> {
    let b = v.get("track").or_else(|| v.get("item")).filter(|x| x.is_object());
    b.or_else(|| v.get("uri").is_some().then_some(v))
}

/// I brani di un elenco; `quando` = il campo della data della voce («added_at», «played_at»).
pub fn csv_brani(voci: &[Value], quando: &str, colonna_quando: &str) -> Vec<u8> {
    let mut righe = Vec::new();
    for v in voci {
        let Some(b) = brano(v) else { continue };
        let a = campo(b, "album").cloned().unwrap_or(Value::Null);
        righe.push(vec![
            testo(b, "uri"),
            testo(b, "name"),
            uri_di(b.get("artists")),
            nomi_di(b.get("artists")),
            testo(&a, "uri"),
            testo(&a, "name"),
            uri_di(a.get("artists")),
            nomi_di(a.get("artists")),
            testo(&a, "release_date"),
            immagine(&a),
            testo(b, "disc_number"),
            testo(b, "track_number"),
            testo(b, "duration_ms"),
            testo(b, "preview_url"),
            testo(b, "explicit"),
            testo(b, "popularity"),
            b.get("external_ids").map(|e| testo(e, "isrc")).unwrap_or_default(),
            v.get("added_by").map(|x| testo(x, "uri")).unwrap_or_default(),
            testo(v, quando),
        ]);
    }
    let mut colonne = COL_BRANI;
    colonne[18] = colonna_quando;
    fai_csv(&colonne, &righe)
}

fn csv_album(voci: &[Value]) -> Vec<u8> {
    let righe: Vec<Vec<String>> = voci
        .iter()
        .filter_map(|v| v.get("album").filter(|a| a.is_object()).map(|a| (v, a)))
        .map(|(v, a)| {
            vec![
                testo(a, "uri"),
                testo(a, "name"),
                uri_di(a.get("artists")),
                nomi_di(a.get("artists")),
                testo(a, "album_type"),
                testo(a, "release_date"),
                testo(a, "total_tracks"),
                testo(a, "label"),
                a.get("external_ids").map(|e| testo(e, "upc")).unwrap_or_default(),
                testo(a, "popularity"),
                immagine(a),
                testo(v, "added_at"),
            ]
        })
        .collect();
    fai_csv(&COL_ALBUM, &righe)
}

fn csv_show(voci: &[Value]) -> Vec<u8> {
    let righe: Vec<Vec<String>> = voci
        .iter()
        .filter_map(|v| v.get("show").filter(|a| a.is_object()).map(|s| (v, s)))
        .map(|(v, s)| {
            vec![
                testo(s, "uri"),
                testo(s, "name"),
                testo(s, "publisher"),
                testo(s, "description"),
                testo(s, "total_episodes"),
                immagine(s),
                testo(v, "added_at"),
            ]
        })
        .collect();
    fai_csv(&COL_SHOW, &righe)
}

fn csv_episodi(voci: &[Value]) -> Vec<u8> {
    let righe: Vec<Vec<String>> = voci
        .iter()
        .filter_map(|v| v.get("episode").filter(|a| a.is_object()).map(|e| (v, e)))
        .map(|(v, e)| {
            let s = e.get("show").cloned().unwrap_or(Value::Null);
            vec![
                testo(e, "uri"),
                testo(e, "name"),
                testo(&s, "uri"),
                testo(&s, "name"),
                testo(e, "release_date"),
                testo(e, "duration_ms"),
                testo(v, "added_at"),
            ]
        })
        .collect();
    fai_csv(&COL_EPISODI, &righe)
}

fn csv_libri(voci: &[Value]) -> Vec<u8> {
    let righe: Vec<Vec<String>> = voci
        .iter()
        .filter_map(|v| v.get("audiobook").filter(|a| a.is_object()).map(|l| (v, l)))
        .map(|(v, l)| {
            vec![
                testo(l, "uri"),
                testo(l, "name"),
                nomi_di(l.get("authors")),
                nomi_di(l.get("narrators")),
                testo(l, "publisher"),
                testo(l, "total_chapters"),
                immagine(l),
                testo(v, "added_at"),
            ]
        })
        .collect();
    fai_csv(&COL_LIBRI, &righe)
}

fn csv_artisti(voci: &[Value]) -> Vec<u8> {
    let righe: Vec<Vec<String>> = voci
        .iter()
        .filter(|a| a.is_object())
        .map(|a| {
            let generi = a
                .get("genres")
                .and_then(Value::as_array)
                .map(|g| g.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            vec![
                testo(a, "uri"),
                testo(a, "name"),
                generi,
                a.get("followers").map(|f| testo(f, "total")).unwrap_or_default(),
                testo(a, "popularity"),
            ]
        })
        .collect();
    fai_csv(&COL_ARTISTI, &righe)
}

/// Un nome di file sicuro su ogni sistema, unico (senza maiuscole) fra gli `usati`.
pub fn nome_file(nome: &str, usati: &mut HashSet<String>, est: &str) -> String {
    let vietato = |c: char| c.is_control() || "/\\<>:;\"|=,.?*[] ".contains(c);
    let mut base = String::new();
    let mut prima_vietata = false;
    for c in nome.chars() {
        if vietato(c) {
            if !prima_vietata {
                base.push('_');
            }
            prima_vietata = true;
        } else {
            base.extend(c.to_lowercase());
            prima_vietata = false;
        }
    }
    let mut base: String = base.chars().take(80).collect();
    if base.is_empty() {
        base.push('_');
    }
    let riservato = matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || ((base.starts_with("com") || base.starts_with("lpt"))
            && base.len() == 4
            && base.chars().last().is_some_and(|c| c.is_ascii_digit()));
    if riservato {
        base.insert(0, '_');
    }
    let mut n = format!("{base}{est}");
    let mut i = 1;
    while usati.contains(&n.to_lowercase()) {
        n = format!("{base} ({i}){est}");
        i += 1;
    }
    usati.insert(n.to_lowercase());
    n
}

/// Il nome della cartella di un profilo: nome leggibile + 6 cifre dell'impronta dell'id.
pub fn cartella_profilo(nome: &str, id: &str) -> String {
    let mut nessuno = HashSet::new();
    let base: String = nome_file(nome, &mut nessuno, "").chars().take(40).collect();
    format!("{base}_{}", super::impronta(id).get(..6).unwrap_or_default())
}

/// Il CSV di una playlist dallo zip della copia precedente.
fn dal_vecchio_zip(zip: &Path, file: &str) -> Option<Vec<u8>> {
    let mut a = zip::ZipArchive::new(fs::File::open(zip).ok()?).ok()?;
    let mut f = a.by_name(file).ok()?;
    let mut dati = Vec::new();
    f.read_to_end(&mut dati).ok()?;
    Some(dati)
}

/// Com'e' andata una copia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EsitoCopia {
    pub playlist: usize,
    pub saltate: Vec<String>,
    /// CSV di `ultimo` non aggiornati (aperti in un altro programma)
    pub bloccati: usize,
    pub zip: PathBuf,
    /// Brani scritti in tutte le playlist.
    pub brani_in_playlist: usize,
    /// (cosa, quanti) delle altre parti copiate; quelle vuote non ci sono.
    pub parti: Vec<(String, usize)>,
}

impl EsitoCopia {
    /// Tutto quello che e' stato copiato, in una riga: playlist e brani, poi le altre parti.
    pub fn riepilogo(&self) -> String {
        format!("{} {} {}", self.playlist, t("playlist"), self.dopo_playlist())
    }

    /// «(1234 tracce); brani preferiti: 800; ...»: quello che segue il numero delle playlist.
    pub fn dopo_playlist(&self) -> String {
        let mut testo = format!("({} {})", self.brani_in_playlist, t("Tracce").to_lowercase());
        for (cosa, n) in &self.parti {
            testo.push_str(&format!("; {cosa}: {n}"));
        }
        testo
    }
}

/// Le righe di dati di un CSV di `fai_csv` (tutte le celle fra virgolette: un a-capo dentro una cella non conta).
fn righe_csv(dati: &[u8]) -> usize {
    let (mut dentro, mut righe) = (false, 0usize);
    for &b in dati {
        match b {
            b'"' => dentro = !dentro,
            b'\n' if !dentro => righe += 1,
            _ => {}
        }
    }
    righe.saturating_sub(1)
}

/// Quante voci ha ognuna delle altre parti della copia (playlist e brani a parte).
fn conta_parti(file: &BTreeMap<String, Vec<u8>>) -> (usize, Vec<(String, usize)>) {
    let n = |nome: &str| file.get(nome).map_or(0, |d| righe_csv(d));
    let somma = |nomi: &[&str]| nomi.iter().map(|x| n(x)).sum::<usize>();
    let brani = file.iter().filter(|(k, _)| k.ends_with(".csv") && !FISSI.contains(&k.as_str())).map(|(_, d)| righe_csv(d)).sum();
    let parti = [
        (t("brani preferiti"), n("liked.csv")),
        (t("album salvati"), n("saved_albums.csv")),
        (t("podcast salvati"), n("saved_shows.csv")),
        (t("episodi salvati"), n("saved_episodes.csv")),
        (t("audiolibri salvati"), n("saved_audiobooks.csv")),
        (t("artisti seguiti"), n("followed_artists.csv")),
        (t("brani piu' ascoltati"), somma(&["top_tracks_short_term.csv", "top_tracks_medium_term.csv", "top_tracks_long_term.csv"])),
        (t("artisti piu' ascoltati"), somma(&["top_artists_short_term.csv", "top_artists_medium_term.csv", "top_artists_long_term.csv"])),
        (t("ascolti recenti"), n("recently_played.csv")),
    ]
    .into_iter()
    .filter(|(_, q)| *q > 0)
    .collect();
    (brani, parti)
}

/// Una parte in piu': letta, oppure negata da Spotify (si salta e si dice).
fn facoltativa(
    r: Result<Vec<Value>, Problema>,
    nome: &str,
    saltate: &mut Vec<String>,
) -> Result<Option<Vec<Value>>, Problema> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Problema::Negato(_)) => {
            if !saltate.iter().any(|x| x == nome) {
                saltate.push(nome.to_string());
            }
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// I file (nome, contenuto), le playlist da ricordare, quante playlist, le parti saltate.
type Letto = (BTreeMap<String, Vec<u8>>, BTreeMap<String, Salvata>, usize, Vec<String>);

/// Legge tutto da Spotify e prepara i file (nome, contenuto) e le playlist da ricordare.
fn leggi_tutto(
    s: &mut Sessione,
    p: &Profilo,
    vecchio_zip: Option<&Path>,
    ferma: &Ferma,
    avanza: &dyn Fn(&str),
) -> Result<Letto, Problema> {
    let mut file: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut nuove = BTreeMap::new();
    let mut saltate = Vec::new();
    let mut usati: HashSet<String> = FISSI.iter().map(|x| x.to_string()).collect();

    avanza(&t("elenco delle playlist"));
    let elenco: Vec<Value> = s.tutti("me/playlists", 50, ferma)?.into_iter().filter(Value::is_object).collect();
    avanza(&t("brani preferiti"));
    file.insert("liked.csv".into(), csv_brani(&s.tutti("me/tracks", 50, ferma)?, "added_at", "Added At"));
    avanza(&t("album salvati"));
    file.insert("saved_albums.csv".into(), csv_album(&s.tutti("me/albums", 50, ferma)?));
    avanza(&t("podcast ed episodi salvati"));
    if let Some(v) = facoltativa(s.tutti("me/shows", 50, ferma), &t("podcast salvati"), &mut saltate)? {
        file.insert("saved_shows.csv".into(), csv_show(&v));
    }
    if let Some(v) = facoltativa(s.tutti("me/episodes", 50, ferma), &t("episodi salvati"), &mut saltate)? {
        file.insert("saved_episodes.csv".into(), csv_episodi(&v));
    }
    avanza(&t("audiolibri salvati"));
    if let Some(v) = facoltativa(s.tutti("me/audiobooks", 50, ferma), &t("audiolibri salvati"), &mut saltate)? {
        file.insert("saved_audiobooks.csv".into(), csv_libri(&v));
    }
    avanza(&t("artisti seguiti"));
    let seguiti = s.tutti_cursore("me/following?type=artist&limit=50", "artists", ferma);
    if let Some(v) = facoltativa(seguiti, &t("artisti seguiti"), &mut saltate)? {
        file.insert("followed_artists.csv".into(), csv_artisti(&v));
    }
    avanza(&t("i piu' ascoltati"));
    for periodo in ["short_term", "medium_term", "long_term"] {
        let brani = s.get(&format!("me/top/tracks?time_range={periodo}&limit=50"), ferma).map(|v| elementi(&v));
        if let Some(v) = facoltativa(brani, &t("brani piu' ascoltati"), &mut saltate)? {
            file.insert(format!("top_tracks_{periodo}.csv"), csv_brani(&v, "added_at", "Added At"));
        }
        let artisti = s.get(&format!("me/top/artists?time_range={periodo}&limit=50"), ferma).map(|v| elementi(&v));
        if let Some(v) = facoltativa(artisti, &t("artisti piu' ascoltati"), &mut saltate)? {
            file.insert(format!("top_artists_{periodo}.csv"), csv_artisti(&v));
        }
    }
    avanza(&t("ascolti recenti"));
    let recenti = s.get("me/player/recently-played?limit=50", ferma).map(|v| elementi(&v));
    if let Some(v) = facoltativa(recenti, &t("ascolti recenti"), &mut saltate)? {
        file.insert("recently_played.csv".into(), csv_brani(&v, "played_at", "Played At"));
    }

    let mut righe = Vec::new();
    for (n, pl) in elenco.iter().enumerate() {
        avanza(&tf("playlist {0} di {1}", &[&(n + 1), &elenco.len()]));
        let id = testo(pl, "id");
        let nome_pl = testo(pl, "name");
        let brani = pl.get("items").or_else(|| pl.get("tracks")).cloned().unwrap_or(Value::Null);
        let nome = nome_file(&nome_pl, &mut usati, ".csv");
        let mut snap = testo(pl, "snapshot_id");
        let vecchia = p.playlist.get(&id);
        let ripresa = || vecchia.and_then(|v| vecchio_zip.and_then(|z| dal_vecchio_zip(z, &v.file)));
        let mut dati = if !snap.is_empty() && vecchia.is_some_and(|v| v.snap == snap) { ripresa() } else { None };
        if dati.is_none() {
            let href = testo(&brani, "href");
            let letta = if href.is_empty() {
                Err(Problema::Negato(403))
            } else {
                let limite = if href.contains("/tracks") { 100 } else { 50 };
                s.tutti(&href, limite, ferma).map(|v| csv_brani(&v, "added_at", "Added At"))
            };
            match letta {
                Ok(d) => dati = Some(d),
                Err(Problema::Negato(_)) => {
                    saltate.push(nome_pl.clone());
                    dati = ripresa();
                    snap = String::new();
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(d) = &dati {
            file.insert(nome.clone(), d.clone());
            nuove.insert(id, Salvata { snap, file: nome.clone() });
        }
        righe.push(vec![
            if dati.is_some() { nome } else { String::new() },
            nome_pl,
            testo(pl, "uri"),
            pl.get("owner").map(|o| testo(o, "display_name")).unwrap_or_default(),
            testo(pl, "description"),
            testo(pl, "public"),
            testo(pl, "collaborative"),
            testo(&brani, "total"),
            (pl.get("owner").and_then(|o| o.get("id")).and_then(Value::as_str) == Some(p.id.as_str())).to_string(),
        ]);
    }
    file.insert("_elenco_playlist.csv".into(), fai_csv(&COL_ELENCO, &righe));
    Ok((file, nuove, elenco.len(), saltate))
}

/// Gli `items` di una risposta (piu' ascoltati, recenti).
fn elementi(v: &Value) -> Vec<Value> {
    v.get("items").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Scrive lo zip nuovo nello storico: provvisorio, poi il nome vero (mai sopra un altro).
fn scrivi_zip(storico: &Path, file: &BTreeMap<String, Vec<u8>>) -> Esito<PathBuf> {
    let base = Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    let tmp = storico.join(format!(".in_corso_{}.tmp", crate::sicuro::esadecimale(8)));
    let scritto = (|| -> Esito<()> {
        let mut z = zip::ZipWriter::new(BufWriter::new(fs::File::create(&tmp)?));
        let opzioni = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (nome, dati) in file {
            z.start_file(nome.as_str(), opzioni).map_err(|e| Errore::esecuzione(e.to_string()))?;
            z.write_all(dati)?;
        }
        let mut w = z.finish().map_err(|e| Errore::esecuzione(e.to_string()))?;
        w.flush()?;
        Ok(())
    })();
    if let Err(e) = scritto {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let mut dest = storico.join(format!("{base}.zip"));
    let mut i = 1;
    while dest.exists() {
        dest = storico.join(format!("{base}_{i}.zip"));
        i += 1;
    }
    if let Err(e) = crate::sicuro::rinomina_esclusiva(&tmp, &dest) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(dest)
}

/// Aggiorna `ultimo` coi file nuovi; restituisce quanti non si sono potuti scrivere o togliere.
fn aggiorna_ultimo(ultimo: &Path, file: &BTreeMap<String, Vec<u8>>) -> usize {
    let mut bloccati = 0;
    for (nome, dati) in file {
        let f = ultimo.join(nome);
        if fs::read(&f).ok().as_deref() == Some(dati.as_slice()) {
            continue;
        }
        let tmp = ultimo.join(format!(".{}.tmp", crate::sicuro::esadecimale(8)));
        let ok = fs::write(&tmp, dati).and_then(|()| fs::rename(&tmp, &f));
        if ok.is_err() {
            let _ = fs::remove_file(&tmp);
            bloccati += 1;
        }
    }
    if let Ok(voci) = fs::read_dir(ultimo) {
        for v in voci.flatten() {
            let nome = v.file_name().to_string_lossy().into_owned();
            if nome.ends_with(".csv") && !file.contains_key(&nome) && fs::remove_file(v.path()).is_err() {
                bloccati += 1;
            }
        }
    }
    bloccati
}

/// Manda nel Cestino gli zip piu' vecchi di `giorni` (0 = tutti tranne l'ultimo), mai `tieni`.
fn pota(storico: &Path, tieni: &Path, giorni: u32) {
    let limite = std::time::Duration::from_secs(u64::from(giorni) * 86_400);
    let Ok(voci) = fs::read_dir(storico) else { return };
    for v in voci.flatten() {
        let p = v.path();
        if p == tieni || p.extension().and_then(|e| e.to_str()) != Some("zip") {
            continue;
        }
        let vecchio = v.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e >= limite);
        if vecchio {
            let _ = crate::sicuro::cestino(&p, true);
        }
    }
}

/// La copia di un profilo, dall'inizio alla fine: blocco, sessione, lettura, zip, `ultimo`,
/// storico, stato salvato nel profilo (anche quando fallisce).
pub fn esegui(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a: Archivio = super::carica()?;
    let Some(p) = a.profilo(id).cloned() else {
        return Err(Errore::valore(t("Profilo Spotify non trovato: forse e' stato scollegato.")));
    };
    if a.client_id_di(&p).is_empty() {
        return Err(Errore::valore(t("Manca il Client ID della tua app Spotify.")));
    }
    fs::create_dir_all(super::cartella())?;
    let Some(_blocco) = Blocco::prendi_nome(&super::cartella(), &format!("{}.lock", super::impronta(id)))? else {
        return Err(Errore::valore(t("Una copia di questo profilo e' gia' in corso.")));
    };
    let esito = copia(&a, &p, ferma, avanza);
    let ora = super::adesso();
    super::modifica(|arch| {
        let Some(q) = arch.profili.iter_mut().find(|q| q.id == id) else { return Ok(()) };
        match &esito {
            Ok((e, nuove, nome_zip)) => {
                q.playlist = nuove.clone();
                q.zip = nome_zip.clone();
                q.ultima_ok = ora;
                q.errore.clear();
                q.scaduto = false;
                q.saltate = e.saltate.clone();
                q.numero = e.playlist;
            }
            Err(Problema::Fermato) => {}
            Err(pr) => {
                q.errore = pr.clone().in_errore().to_string();
                q.scaduto = *pr == Problema::Scaduto;
            }
        }
        Ok(())
    })?;
    esito.map(|(e, _, _)| e).map_err(Problema::in_errore)
}

type Riuscita = (EsitoCopia, BTreeMap<String, Salvata>, String);

fn copia(a: &Archivio, p: &Profilo, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Result<Riuscita, Problema> {
    let io = |e: std::io::Error| Problema::Altro(tf("Cartella delle copie non scrivibile: {0}", &[&e]));
    let radice = a.cartella_copie().join(&p.cartella);
    let storico = radice.join("storico");
    let ultimo = radice.join("ultimo");
    fs::create_dir_all(&storico).map_err(io)?;
    fs::create_dir_all(&ultimo).map_err(io)?;
    avanza(&t("accesso a Spotify"));
    let mut s = Sessione::apri(a.client_id_di(p), &p.id, ferma)?;
    let vecchio = (!p.zip.is_empty()).then(|| storico.join(&p.zip)).filter(|z| z.is_file());
    let (mut file, nuove, quante, saltate) = leggi_tutto(&mut s, p, vecchio.as_deref(), ferma, avanza)?;
    if ferma.richiesto() {
        return Err(Problema::Fermato);
    }
    file.insert(
        "_info.txt".into(),
        format!(
            "{}\n{}\n",
            t("Copia fatta da Master Organizer con l'API di Spotify. Contenuti e metadati sono di Spotify e dei loro autori."),
            Local::now().format("%Y-%m-%d %H:%M:%S")
        )
        .into_bytes(),
    );
    avanza(&t("scrittura dei file"));
    let (brani_in_playlist, parti) = conta_parti(&file);
    let zip = scrivi_zip(&storico, &file).map_err(|e| Problema::Altro(e.to_string()))?;
    let bloccati = aggiorna_ultimo(&ultimo, &file);
    pota(&storico, &zip, a.giorni_storico);
    let nome_zip = zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok((EsitoCopia { playlist: quante, saltate, bloccati, zip, brani_in_playlist, parti }, nuove, nome_zip))
}
