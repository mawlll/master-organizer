// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Dati e copertine da fonti libere senza chiave: MusicBrainz + Cover Art Archive (musica),
//! Open Library (libri e audiolibri), AniList (manga). Escono solo titolo e autore cercati.
//! Mai sovrascritti i file gia' presenti; ComicInfo.xml dentro un .cbz crea un archivio nuovo e
//! l'originale va nel Cestino.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::base::{Errore, Esito, nome, nome_provvisorio, radice, suffisso_minuscolo};
use crate::documenti::xml::{attributo_xml, testo_xml};
use crate::lingua::{t, tf};
use crate::raccolte::{Elemento, IMMAGINI, comicinfo as leggi_comicinfo, ha_copertina};
use crate::rete::{self, ErroreRete, Richiesta, Rimandi};
use crate::sicuro::{cestino, metti_senza_sovrascrivere, rinomina_esclusiva};

#[cfg(test)]
mod prove;

/// Chiesto da MusicBrainz: nessun dato personale.
pub const AGENTE: &str = "Organizer/0.3 (https://master-organizer.multiutility.space)";
pub const HOST_OK: &[&str] =
    &["musicbrainz.org", "coverartarchive.org", "archive.org", "openlibrary.org", "graphql.anilist.co", "anilist.co"];
pub const TETTO: usize = 25 * 1024 * 1024;

/// https verso uno degli host previsti (o un loro sottodominio).
pub fn consentito(url: &str) -> bool {
    let Some(h) = rete::nome_host(url) else { return false };
    rete::schema(url) == Some("https") && HOST_OK.iter().any(|x| h == *x || h.ends_with(&format!(".{x}")))
}

/// L'ultima richiesta a ogni host: MusicBrainz vuole al massimo una richiesta al secondo.
static ULTIMA: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Scarica da una fonte consentita (GET, o POST JSON con `corpo`). Errori gia' da mostrare.
pub fn scarica(url: &str, corpo: Option<&Value>) -> Esito<Vec<u8>> {
    if !consentito(url) {
        return Err(Errore::valore(t("indirizzo non consentito")));
    }
    let host = rete::nome_host(url).unwrap_or_default();
    let pausa = Duration::from_millis(if host == "musicbrainz.org" { 1100 } else { 400 });
    let prima = ULTIMA.lock().map(|u| u.get(&host).copied()).unwrap_or(None);
    if let Some(attesa) = prima.and_then(|p| (p + pausa).checked_duration_since(Instant::now())) {
        std::thread::sleep(attesa);
    }
    let filtro: rete::Filtro = Arc::new(|nuovo: &str| {
        let nuovo = nuovo.replacen("http://", "https://", 1);
        consentito(&nuovo).then_some(nuovo)
    });
    let mut r = match corpo {
        Some(c) => Richiesta::post(url, serde_json::to_vec(c).map_err(|e| Errore::valore(e.to_string()))?)
            .intestazione("User-Agent", AGENTE)
            .intestazione("Accept", "application/json, image/*")
            .intestazione("Content-Type", "application/json"),
        None => {
            Richiesta::get(url).intestazione("User-Agent", AGENTE).intestazione("Accept", "application/json, image/*")
        }
    };
    r = r.tetto(TETTO).rimandi(Rimandi::Filtrati(filtro));
    let esito = rete::scarica(&r);
    if let Ok(mut u) = ULTIMA.lock() {
        u.insert(host.clone(), Instant::now());
    }
    esito.map_err(|e| match e {
        ErroreRete::Http(codice) => Errore::valore(tf("{0} ha risposto {1}", &[&host, &codice])),
        ErroreRete::TroppoGrande => Errore::valore(t("risposta troppo grande")),
        ErroreRete::IndirizzoNonValido => Errore::valore(t("indirizzo non consentito")),
        ErroreRete::SenzaRete | ErroreRete::NonRaggiungibile | ErroreRete::Fermato | ErroreRete::Scrittura => {
            Errore::valore(tf("{0} non raggiungibile", &[&host]))
        }
    })
}

fn json_di(url: &str, corpo: Option<&Value>) -> Esito<Value> {
    let dati = scarica(url, corpo)?;
    serde_json::from_slice(&dati)
        .map_err(|_| Errore::valore(tf("{0} ha risposto {1}", &[&rete::nome_host(url).unwrap_or_default(), &"JSON?"])))
}

fn regex(testo: &str) -> Option<Regex> {
    Regex::new(testo).ok()
}

static A_CAPO: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"<br\s*/?>"));
static TAG_HTML: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"<[^>]+>"));
static MBID: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\A[0-9a-f-]{36}\z"));
static OPERA: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"\A/works/OL\d+W\z"));

fn senza_html(s: &str) -> String {
    let s = A_CAPO.as_ref().map_or_else(|| s.to_string(), |r| r.replace_all(s, "\n").into_owned());
    TAG_HTML.as_ref().map_or(s.clone(), |r| r.replace_all(&s, "").into_owned()).trim().to_string()
}

/// La copertina proposta da una fonte.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Immagine {
    #[default]
    Nessuna,
    /// Open Library: numero della copertina
    Id(i64),
    /// AniList: indirizzo
    Url(String),
}

/// Un risultato della ricerca.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidato {
    pub id: String,
    pub titolo: String,
    pub autore: String,
    pub anno: String,
    /// MusicBrainz: Album, Single, EP...
    pub genere: String,
    pub generi: Vec<String>,
    pub trama: String,
    pub copertina: Immagine,
}

/// Testo o numero come testo; altro (null, assente) = «».
fn testo_valore(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn testo_di(v: &Value, k: &str) -> String {
    testo_valore(v.get(k))
}

fn lista_testi(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Cerca titolo e autore dell'elemento nella fonte del suo tipo.
pub fn cerca(e: &Elemento) -> Esito<Vec<Candidato>> {
    match e.tipo.as_str() {
        "musica" => {
            let pulito = |s: &str| s.replace(['"', '\\'], " ");
            let mut q = format!("releasegroup:\"{}\"", pulito(&e.album));
            if !e.autore.is_empty() {
                q.push_str(&format!(" AND artist:\"{}\"", pulito(&e.autore)));
            }
            let url = format!(
                "https://musicbrainz.org/ws/2/release-group?{}",
                rete::codifica_query(&[("query", &q), ("fmt", "json"), ("limit", "10")])
            );
            let r = json_di(&url, None)?;
            let gruppi = r.get("release-groups").and_then(Value::as_array).cloned().unwrap_or_default();
            Ok(gruppi
                .iter()
                .filter(|g| g.get("id").and_then(Value::as_str).is_some())
                .map(|g| Candidato {
                    id: testo_di(g, "id"),
                    titolo: testo_di(g, "title"),
                    anno: testo_di(g, "first-release-date").chars().take(4).collect(),
                    autore: g
                        .get("artist-credit")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(|x| testo_di(x, "name")).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default(),
                    genere: testo_di(g, "primary-type"),
                    ..Candidato::default()
                })
                .collect())
        }
        "libri" | "audiolibri" => {
            let titolo = if e.tipo == "audiolibri" { &e.album } else { &e.titolo };
            let mut p: Vec<(&str, &str)> = vec![
                ("title", titolo),
                ("limit", "10"),
                ("fields", "key,title,author_name,first_publish_year,cover_i,subject"),
            ];
            if !e.autore.is_empty() {
                p.push(("author", &e.autore));
            }
            let r = json_di(&format!("https://openlibrary.org/search.json?{}", rete::codifica_query(&p)), None)?;
            let documenti = r.get("docs").and_then(Value::as_array).cloned().unwrap_or_default();
            Ok(documenti
                .iter()
                .filter(|d| d.get("key").and_then(Value::as_str).is_some())
                .map(|d| Candidato {
                    id: testo_di(d, "key"),
                    titolo: testo_di(d, "title"),
                    autore: lista_testi(d.get("author_name")).into_iter().take(3).collect::<Vec<_>>().join(", "),
                    anno: testo_di(d, "first_publish_year"),
                    copertina: d.get("cover_i").and_then(Value::as_i64).map_or(Immagine::Nessuna, Immagine::Id),
                    generi: lista_testi(d.get("subject")).into_iter().take(8).collect(),
                    ..Candidato::default()
                })
                .collect())
        }
        "fumetti" => {
            let q = concat!(
                "query($s:String){Page(perPage:10){media(search:$s,type:MANGA){id title{romaji english} ",
                "startDate{year} description genres volumes coverImage{extraLarge large} ",
                "staff(perPage:3){nodes{name{full}}}}}}"
            );
            let r = json_di("https://graphql.anilist.co", Some(&json!({"query": q, "variables": {"s": e.album}})))?;
            let media = r.pointer("/data/Page/media").and_then(Value::as_array).cloned().unwrap_or_default();
            Ok(media
                .iter()
                .filter(|m| m.get("id").is_some_and(|i| !i.is_null()))
                .map(|m| {
                    let titoli = m.get("title").cloned().unwrap_or(Value::Null);
                    let titolo = [testo_di(&titoli, "english"), testo_di(&titoli, "romaji")]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or_default();
                    let staff = m.pointer("/staff/nodes").and_then(Value::as_array).cloned().unwrap_or_default();
                    Candidato {
                        id: testo_di(m, "id"),
                        titolo,
                        anno: testo_valore(m.pointer("/startDate/year")),
                        autore: staff
                            .iter()
                            .filter_map(|n| n.pointer("/name/full").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(", "),
                        trama: senza_html(m.get("description").and_then(Value::as_str).unwrap_or("")),
                        generi: lista_testi(m.get("genres")),
                        copertina: m
                            .pointer("/coverImage/extraLarge")
                            .and_then(Value::as_str)
                            .map_or(Immagine::Nessuna, |u| Immagine::Url(u.to_string())),
                        ..Candidato::default()
                    }
                })
                .collect())
        }
        _ => Err(Errore::valore(t("per questo tipo non ci sono fonti online"))),
    }
}

// --- scrittura ----------------------------------------------------------------------------------

/// Un file nuovo con questi byte; se `dest` c'e' gia' (anche nel frattempo) non si tocca.
fn nuovo(dest: &Path, dati: &[u8], nuovi: &mut Vec<String>) -> Esito<()> {
    if fs::symlink_metadata(dest).is_ok() {
        return Ok(());
    }
    let tmp = nome_provvisorio(dest.parent().unwrap_or(Path::new("")), "");
    let esito = (|| -> io::Result<()> {
        let mut f = File::options().write(true).create_new(true).open(&tmp)?;
        f.write_all(dati)?;
        drop(f);
        match rinomina_esclusiva(&tmp, dest) {
            Ok(()) => {
                nuovi.push(nome(dest));
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e),
        }
    })();
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(esito?)
}

/// Una copertina scaricata (solo JPEG o PNG veri); se manca in rete non e' un errore.
fn immagine(url: &str, dest: &Path, nuovi: &mut Vec<String>) -> Esito<()> {
    if fs::symlink_metadata(dest).is_ok() {
        return Ok(());
    }
    let Ok(dati) = scarica(url, None) else { return Ok(()) };
    if dati.starts_with(b"\xff\xd8\xff") || dati.starts_with(b"\x89PNG\r\n\x1a\n") {
        nuovo(dest, &dati, nuovi)?;
    }
    Ok(())
}

/// Testo dalla rete: via i caratteri di controllo (non ammessi in XML), restano a-capo e tab.
fn pulito(v: &str) -> String {
    v.chars().filter(|&c| c == '\n' || c == '\t' || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')).collect()
}

/// Un piccolo documento XML: radice con attributi, figli (nome, testo) gia' filtrati.
fn documento_xml(
    radice: &str,
    attributi: &[(&str, &str)],
    dentro: Option<&str>,
    figli: &[(String, String)],
) -> Vec<u8> {
    let mut x = String::from("<?xml version='1.0' encoding='utf-8'?>\n");
    x.push_str(&format!("<{radice}"));
    for (k, v) in attributi {
        x.push_str(&format!(" {k}=\"{}\"", attributo_xml(v)));
    }
    x.push_str(">\n");
    let rientro = if dentro.is_some() { "    " } else { "  " };
    if let Some(d) = dentro {
        x.push_str(&format!("  <{d}>\n"));
    }
    for (k, v) in figli {
        x.push_str(&format!("{rientro}<{k}>{}</{k}>\n", testo_xml(&pulito(v))));
    }
    if let Some(d) = dentro {
        x.push_str(&format!("  </{d}>\n"));
    }
    x.push_str(&format!("</{radice}>"));
    x.into_bytes()
}

/// Il .opf (stile Calibre) del libro scelto.
pub fn opf(c: &Candidato, trama: &str) -> Vec<u8> {
    let mut figli: Vec<(String, String)> = Vec::new();
    for (k, v) in [("title", &c.titolo), ("creator", &c.autore), ("date", &c.anno), ("description", &trama.to_string())]
    {
        if !v.is_empty() {
            figli.push((format!("dc:{k}"), v.clone()));
        }
    }
    figli.extend(c.generi.iter().filter(|g| !g.is_empty()).map(|g| ("dc:subject".to_string(), g.clone())));
    documento_xml(
        "package",
        &[
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
            ("xmlns", "http://www.idpf.org/2007/opf"),
            ("version", "2.0"),
        ],
        Some("metadata"),
        &figli,
    )
}

/// Il ComicInfo.xml (formato di Komga/Kavita) del fumetto scelto.
pub fn comicinfo(c: &Candidato, e: &Elemento) -> Vec<u8> {
    let mut campi: Vec<(String, String)> = vec![
        ("Series".into(), c.titolo.clone()),
        ("Year".into(), c.anno.clone()),
        ("Writer".into(), c.autore.clone()),
        ("Summary".into(), c.trama.clone()),
        ("Genre".into(), c.generi.join(", ")),
        ("Manga".into(), "Yes".into()),
    ];
    if let Some(n) = e.numero {
        campi.insert(1, ((if e.volume { "Volume" } else { "Number" }).into(), format!("{n}")));
    }
    campi.retain(|(_, v)| !v.is_empty());
    documento_xml("ComicInfo", &[], None, &campi)
}

/// Archivio nuovo con ComicInfo.xml, verificato; l'originale va nel Cestino. `false` = non un
/// .cbz, o ce l'ha gia'.
pub fn metti_comicinfo(cbz: &Path, xml: &[u8]) -> Esito<bool> {
    if suffisso_minuscolo(cbz) != ".cbz" || !leggi_comicinfo(cbz).is_empty() {
        return Ok(false);
    }
    let rotto = || Errore::valore(tf("archivio rotto: {0}", &[&nome(cbz)]));
    let tmp = nome_provvisorio(cbz.parent().unwrap_or(Path::new("")), ".cbz");
    let esito = (|| -> Esito<()> {
        crate::nuvola::permetti_lettura(cbz)?; // solo cloud: leggerlo lo scarica
        let mut vecchio = zip::ZipArchive::new(File::open(cbz)?).map_err(|_| rotto())?;
        let mut voci = 0usize;
        {
            let f = File::options().write(true).create_new(true).open(&tmp)?;
            let mut z = zip::ZipWriter::new(BufWriter::new(f));
            for i in 0..vecchio.len() {
                let voce = vecchio.by_index_raw(i).map_err(|_| rotto())?;
                if voce.name().map_err(|_| rotto())?.to_lowercase() == "comicinfo.xml" {
                    continue;
                }
                z.raw_copy_file(voce).map_err(|_| rotto())?;
                voci += 1;
            }
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("ComicInfo.xml", o).map_err(|e| Errore::Io(io::Error::other(e.to_string())))?;
            z.write_all(xml)?;
            let mut w = z.finish().map_err(|e| Errore::Io(io::Error::other(e.to_string())))?;
            w.flush()?;
            w.get_ref().sync_all()?;
        }
        if !buono(&tmp, voci + 1) {
            return Err(Errore::Io(io::Error::other(t("archivio nuovo non verificato"))));
        }
        cestino(cbz, false)?;
        metti_senza_sovrascrivere(&tmp, cbz)?;
        Ok(())
    })();
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = fs::remove_file(&tmp);
    }
    esito.map(|()| true)
}

/// Rilegge lo zip: tutti i CRC giusti e `n` voci.
fn buono(p: &Path, n: usize) -> bool {
    let Ok(f) = File::open(p) else { return false };
    let Ok(mut z) = zip::ZipArchive::new(io::BufReader::new(f)) else { return false };
    if z.len() != n {
        return false;
    }
    (0..z.len()).all(|i| z.by_index(i).is_ok_and(|mut v| io::copy(&mut v, &mut io::sink()).is_ok()))
}

/// Scrive dati e copertina per il candidato scelto. `da_solo` = nella cartella c'e' solo questo
/// libro (allora metadata.opf/cover.jpg, altrimenti col nome del file). Ritorna i file nuovi.
pub fn scarica_dati(e: &Elemento, c: &Candidato, da_solo: bool) -> Esito<Vec<String>> {
    let mut nuovi = Vec::new();
    let cartella: PathBuf = e.file.parent().unwrap_or(Path::new("")).to_path_buf();
    match e.tipo.as_str() {
        "musica" => {
            let figli: Vec<(String, String)> =
                [("title", &c.titolo), ("artist", &c.autore), ("year", &c.anno), ("musicbrainzreleasegroupid", &c.id)]
                    .into_iter()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect();
            nuovo(&cartella.join("album.nfo"), &documento_xml("album", &[], None, &figli), &mut nuovi)?;
            if !ha_copertina(&cartella) && MBID.as_ref().is_some_and(|r| r.is_match(&c.id)) {
                let url = format!("https://coverartarchive.org/release-group/{}/front-500", c.id);
                immagine(&url, &cartella.join("cover.jpg"), &mut nuovi)?;
            }
        }
        "libri" | "audiolibri" => {
            let mut trama = String::new();
            if OPERA.as_ref().is_some_and(|r| r.is_match(&c.id)) {
                let d = json_di(&format!("https://openlibrary.org{}.json", c.id), None)?;
                trama = match d.get("description") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Object(o)) => o.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                    _ => String::new(),
                };
            }
            let base = (!da_solo).then(|| radice(&e.file));
            let nome_opf = base.as_ref().map_or_else(|| "metadata.opf".to_string(), |b| format!("{b}.opf"));
            nuovo(&cartella.join(nome_opf), &opf(c, &trama), &mut nuovi)?;
            let ha = match &base {
                Some(b) => IMMAGINI.iter().any(|x| cartella.join(format!("{b}{x}")).exists()),
                None => ha_copertina(&cartella),
            };
            if let (false, Immagine::Id(id)) = (ha, &c.copertina) {
                let dest = base.as_ref().map_or_else(|| "cover.jpg".to_string(), |b| format!("{b}.jpg"));
                immagine(&format!("https://covers.openlibrary.org/b/id/{id}-L.jpg"), &cartella.join(dest), &mut nuovi)?;
            }
        }
        "fumetti" => {
            if metti_comicinfo(&e.file, &comicinfo(c, e))? {
                nuovi.push(tf("ComicInfo.xml in {0}", &[&nome(&e.file)]));
            }
            if let (true, Immagine::Url(u)) = (da_solo, &c.copertina) {
                immagine(u, &cartella.join("cover.jpg"), &mut nuovi)?;
            }
        }
        _ => {}
    }
    Ok(nuovi)
}
