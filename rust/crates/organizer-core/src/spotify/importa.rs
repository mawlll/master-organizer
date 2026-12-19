// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Import di una copia (cartella `ultimo` o uno zip dello storico) su un profilo collegato, anche
//! un account che ha gia' i suoi preferiti. Piano: `PIANO_SPOTIFY.md`, «Import su un altro account».
//!
//! - I permessi di scrittura si chiedono solo qui, con un login apposta sul profilo di
//!   destinazione; quel token resta in memoria per l'import e non si salva mai.
//! - [`Modo::Mantieni`]: si aggiunge solo quello che manca. [`Modo::Sostituisci`]: prima una
//!   copia del profilo di destinazione (se fallisce, niente import), poi si toglie dalla
//!   libreria quello che non c'e' nella copia e si smette di seguire le playlist che non ci sono
//!   (le proprie si recuperano per 90 giorni dalla pagina dell'account Spotify).
//! - Ascolti recenti e piu' ascoltati non si importano ne' si cancellano: nessuna API lo permette.
//! - Si scrive solo dopo [`applica`]: [`prepara`] legge e fa l'anteprima.
//! - Gli URI letti dalla copia si controllano uno per uno (una copia modificata non deve poter
//!   mettere altro nelle richieste); i file locali (`spotify:local:`) si saltano.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::api::{Problema, Sessione};
use super::{accesso, carica};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};

/// I permessi del login dell'import: lettura (per sapere cosa c'e' gia') e scrittura.
pub const PERMESSI_SCRITTURA: &str = "playlist-read-private playlist-read-collaborative playlist-modify-private \
                                      playlist-modify-public user-library-read user-library-modify user-follow-read \
                                      user-follow-modify";
/// URI per richiesta sulla libreria.
const GRUPPO_LIBRERIA: usize = 40;
/// Brani per richiesta su una playlist.
const GRUPPO_PLAYLIST: usize = 100;
/// Byte massimi di un file letto dalla copia.
const TETTO_FILE: u64 = 64 * 1024 * 1024;

/// Cosa fare di quello che il profilo di destinazione ha gia'.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modo {
    /// tiene tutto e aggiunge solo quello che manca
    #[default]
    Mantieni,
    /// la libreria diventa uguale alla copia (prima si copia il profilo di destinazione)
    Sostituisci,
}

/// Una playlist della copia.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaylistCopia {
    pub nome: String,
    pub descrizione: String,
    pub uri: String,
    /// era del profilo copiato: si ricrea; altrimenti (di altri) si torna a seguirla
    pub propria: bool,
    pub brani: Vec<String>,
}

/// Quello che c'e' nella copia (URI controllati, dal piu' vecchio al piu' recente).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copia {
    pub libreria: BTreeMap<&'static str, Vec<String>>,
    pub playlist: Vec<PlaylistCopia>,
}

/// Le parti della libreria: (nome nel riassunto, file della copia, colonna, elenco su Spotify, chiave).
const PARTI: [(&str, &str, &str, &str, &str); 6] = [
    ("brani", "liked.csv", "Track URI", "me/tracks", "track"),
    ("album", "saved_albums.csv", "Album URI", "me/albums", "album"),
    ("podcast", "saved_shows.csv", "Show URI", "me/shows", "show"),
    ("episodi", "saved_episodes.csv", "Episode URI", "me/episodes", "episode"),
    ("audiolibri", "saved_audiobooks.csv", "Audiobook URI", "me/audiobooks", "audiobook"),
    ("artisti", "followed_artists.csv", "Artist URI", "", "artist"),
];

/// Un URI di Spotify accettabile: tipo noto e id alfanumerico.
pub(crate) fn uri_buono(u: &str) -> bool {
    let mut pezzi = u.split(':');
    let (Some("spotify"), Some(tipo), Some(id), None) = (pezzi.next(), pezzi.next(), pezzi.next(), pezzi.next()) else {
        return false;
    };
    matches!(tipo, "track" | "episode" | "album" | "show" | "audiobook" | "artist" | "playlist")
        && (1..=40).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Un CSV con le virgolette (QUOTE_ALL di Exportify, `""` dentro le celle, a capo nelle celle).
pub(crate) fn leggi_csv(dati: &[u8]) -> Vec<Vec<String>> {
    let testo = String::from_utf8_lossy(dati);
    let testo = testo.strip_prefix('\u{feff}').unwrap_or(&testo);
    let (mut righe, mut riga, mut cella, mut dentro) = (Vec::new(), Vec::new(), String::new(), false);
    let mut c = testo.chars().peekable();
    while let Some(x) = c.next() {
        match (dentro, x) {
            (true, '"') if c.peek() == Some(&'"') => {
                cella.push('"');
                c.next();
            }
            (true, '"') => dentro = false,
            (true, x) => cella.push(x),
            (false, '"') => dentro = true,
            (false, ',') => riga.push(std::mem::take(&mut cella)),
            (false, '\r') => {}
            (false, '\n') => {
                riga.push(std::mem::take(&mut cella));
                righe.push(std::mem::take(&mut riga));
            }
            (false, x) => cella.push(x),
        }
    }
    if !cella.is_empty() || !riga.is_empty() {
        riga.push(cella);
        righe.push(riga);
    }
    righe
}

/// Le righe di un CSV come mappe intestazione -> valore.
fn righe_di(dati: &[u8]) -> Vec<BTreeMap<String, String>> {
    let mut r = leggi_csv(dati).into_iter();
    let Some(intestazioni) = r.next() else { return Vec::new() };
    r.map(|riga| intestazioni.iter().cloned().zip(riga).collect()).collect()
}

/// Gli URI buoni di una colonna, senza doppioni, nell'ordine del file.
fn uri_colonna(dati: &[u8], colonna: &str) -> Vec<String> {
    let mut visti = HashSet::new();
    righe_di(dati)
        .into_iter()
        .filter_map(|r| r.get(colonna).cloned())
        .filter(|u| uri_buono(u) && visti.insert(u.clone()))
        .collect()
}

/// I file di una copia: una cartella (`ultimo`) o uno zip dello storico.
fn file_della_copia(da: &Path) -> Esito<BTreeMap<String, Vec<u8>>> {
    let mut file = BTreeMap::new();
    let buono = |n: &str| n.ends_with(".csv") && !n.contains(['/', '\\']);
    if da.is_dir() {
        for v in std::fs::read_dir(da)?.flatten() {
            let nome = v.file_name().to_string_lossy().into_owned();
            if buono(&nome) && v.file_type().is_ok_and(|t| t.is_file()) {
                let mut dati = Vec::new();
                std::fs::File::open(v.path())?.take(TETTO_FILE).read_to_end(&mut dati)?;
                file.insert(nome, dati);
            }
        }
    } else {
        let mut z = zip::ZipArchive::new(std::fs::File::open(da)?)
            .map_err(|_| Errore::valore(t("Non e' una copia di Spotify: scegli la cartella «ultimo» o uno zip dello storico.")))?;
        for i in 0..z.len() {
            let Ok(f) = z.by_index(i) else { continue };
            let Ok(nome) = f.name().map(|n| n.to_string()) else { continue };
            if buono(&nome) && f.is_file() {
                let mut dati = Vec::new();
                f.take(TETTO_FILE).read_to_end(&mut dati)?;
                file.insert(nome, dati);
            }
        }
    }
    if !file.contains_key("_elenco_playlist.csv") && !file.contains_key("liked.csv") {
        return Err(Errore::valore(t("Non e' una copia di Spotify: scegli la cartella «ultimo» o uno zip dello storico.")));
    }
    Ok(file)
}

/// Legge una copia (nessuna rete).
pub fn leggi_copia(da: &Path) -> Esito<Copia> {
    let file = file_della_copia(da)?;
    let mut copia = Copia::default();
    for (parte, nome, colonna, _, _) in PARTI {
        if let Some(d) = file.get(nome) {
            let mut v = uri_colonna(d, colonna);
            v.reverse(); // nella copia i piu' recenti vengono prima: si rimettono dal piu' vecchio
            copia.libreria.insert(parte, v);
        }
    }
    for r in file.get("_elenco_playlist.csv").map(|d| righe_di(d)).unwrap_or_default() {
        let campo = |k: &str| r.get(k).cloned().unwrap_or_default();
        let (nome_file, uri) = (campo("File"), campo("URI"));
        let brani = file.get(&nome_file).map(|d| uri_colonna(d, "Track URI")).unwrap_or_default();
        // copie di prima della colonna «Own»: propria se ne abbiamo il contenuto e non e' collaborativa
        let propria = match r.get("Own") {
            Some(v) => v == "true",
            None => !nome_file.is_empty() && campo("Collaborative") != "true",
        };
        let nome: String = campo("Name").chars().filter(|c| !c.is_control()).take(100).collect();
        if nome.trim().is_empty() && !uri_buono(&uri) {
            continue;
        }
        let descrizione = campo("Description").chars().filter(|c| !c.is_control()).take(300).collect();
        copia.playlist.push(PlaylistCopia { nome, descrizione, uri: if uri_buono(&uri) { uri } else { String::new() }, propria, brani });
    }
    Ok(copia)
}

/// Una playlist del profilo di destinazione.
#[derive(Debug, Clone)]
struct Sua {
    id: String,
    uri: String,
    nome: String,
    propria: bool,
}

/// Quello che l'import fara'.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Piano {
    /// per parte della libreria: URI da aggiungere
    pub aggiungi: BTreeMap<String, Vec<String>>,
    /// per parte della libreria: URI da togliere (solo Sostituisci)
    pub togli: BTreeMap<String, Vec<String>>,
    /// playlist da creare: (nome, descrizione, brani)
    pub nuove: Vec<(String, String, Vec<String>)>,
    /// playlist che ci sono gia' (stesso nome): (id, nome, brani mancanti)
    pub completa: Vec<(String, String, Vec<String>)>,
    /// playlist di altri da tornare a seguire
    pub segui: Vec<String>,
    /// playlist da non seguire piu' (solo Sostituisci): (uri, nome)
    pub smetti: Vec<(String, String)>,
}

/// I numeri dell'anteprima.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Riassunto {
    pub aggiungi: BTreeMap<String, usize>,
    pub togli: BTreeMap<String, usize>,
    pub playlist_nuove: usize,
    pub brani_in_playlist: usize,
    pub playlist_completate: usize,
    pub playlist_seguite: usize,
    pub playlist_non_piu_seguite: Vec<String>,
}

impl Piano {
    pub fn riassunto(&self) -> Riassunto {
        let conta = |m: &BTreeMap<String, Vec<String>>| m.iter().map(|(k, v)| (k.clone(), v.len())).collect();
        Riassunto {
            aggiungi: conta(&self.aggiungi),
            togli: conta(&self.togli),
            playlist_nuove: self.nuove.len(),
            brani_in_playlist: self.nuove.iter().map(|x| x.2.len()).sum::<usize>()
                + self.completa.iter().map(|x| x.2.len()).sum::<usize>(),
            playlist_completate: self.completa.iter().filter(|x| !x.2.is_empty()).count(),
            playlist_seguite: self.segui.len(),
            playlist_non_piu_seguite: self.smetti.iter().map(|x| x.1.clone()).collect(),
        }
    }

    /// Niente da fare?
    pub fn vuoto(&self) -> bool {
        self.aggiungi.values().all(Vec::is_empty)
            && self.togli.values().all(Vec::is_empty)
            && self.nuove.is_empty()
            && self.completa.iter().all(|x| x.2.is_empty())
            && self.segui.is_empty()
            && self.smetti.is_empty()
    }
}

/// Un import pronto: login fatto, destinazione letta, piano calcolato, niente scritto.
pub struct Preparato {
    sessione: Sessione,
    pub nome: String,
    pub modo: Modo,
    pub piano: Piano,
}

impl std::fmt::Debug for Preparato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preparato").field("nome", &self.nome).field("modo", &self.modo).finish_non_exhaustive()
    }
}

/// Gli URI di un elenco di Spotify: `chiave.uri` (libreria) o `uri` (artisti).
fn uri_elenco(voci: &[Value], chiave: &str) -> HashSet<String> {
    voci.iter()
        .filter_map(|v| {
            let dentro = [chiave, "item", "track"].into_iter().find_map(|k| v.get(k).filter(|x| x.is_object()));
            dentro.unwrap_or(v).get("uri").and_then(Value::as_str)
        })
        .map(str::to_string)
        .collect()
}

/// Calcola il piano (separato da [`prepara`] per i collaudi).
fn calcola(
    s: &mut Sessione,
    io: &str,
    copia: &Copia,
    modo: Modo,
    ferma: &Ferma,
    avanza: &dyn Fn(&str),
) -> Result<Piano, Problema> {
    let mut piano = Piano::default();
    for (parte, _, _, elenco, chiave) in PARTI {
        let Some(voglio) = copia.libreria.get(parte) else { continue };
        avanza(&tf("cosa c'e' gia': {0}", &[&t(parte)]));
        let voci = if elenco.is_empty() {
            s.tutti_cursore("me/following?type=artist&limit=50", "artists", ferma)?
        } else {
            s.tutti(elenco, 50, ferma)?
        };
        let ha = uri_elenco(&voci, chiave);
        piano.aggiungi.insert(parte.to_string(), voglio.iter().filter(|u| !ha.contains(*u)).cloned().collect());
        if modo == Modo::Sostituisci {
            let tengo: HashSet<&String> = voglio.iter().collect();
            let mut via: Vec<String> = ha.into_iter().filter(|u| !tengo.contains(u) && uri_buono(u)).collect();
            via.sort();
            piano.togli.insert(parte.to_string(), via);
        }
    }
    avanza(&t("elenco delle playlist"));
    let sue: Vec<Sua> = s
        .tutti("me/playlists", 50, ferma)?
        .iter()
        .map(|p| Sua {
            id: p.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
            uri: p.get("uri").and_then(Value::as_str).unwrap_or_default().to_string(),
            nome: p.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
            propria: p.get("owner").and_then(|o| o.get("id")).and_then(Value::as_str) == Some(io),
        })
        // l'id finisce nel percorso delle richieste: solo lettere e cifre
        .filter(|x| !x.id.is_empty() && x.id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .collect();
    let mut usate: HashSet<String> = HashSet::new();
    for pc in &copia.playlist {
        if !pc.propria {
            if !pc.uri.is_empty() && !sue.iter().any(|x| x.uri == pc.uri) {
                piano.segui.push(pc.uri.clone());
            }
            usate.insert(pc.uri.clone());
            continue;
        }
        // una playlist propria con lo stesso nome c'e' gia': si completa con i brani che mancano
        let gemella = sue.iter().find(|x| x.propria && x.nome == pc.nome && !usate.contains(&x.uri));
        match gemella {
            Some(g) => {
                usate.insert(g.uri.clone());
                avanza(&tf("playlist «{0}»", &[&g.nome]));
                let ha = uri_elenco(&s.tutti(&format!("playlists/{}/items", g.id), 50, ferma)?, "item");
                let mancano = pc.brani.iter().filter(|u| !ha.contains(*u)).cloned().collect();
                piano.completa.push((g.id.clone(), g.nome.clone(), mancano));
            }
            None => piano.nuove.push((pc.nome.clone(), pc.descrizione.clone(), pc.brani.clone())),
        }
    }
    if modo == Modo::Sostituisci {
        for x in sue.iter().filter(|x| !usate.contains(&x.uri) && uri_buono(&x.uri)) {
            piano.smetti.push((x.uri.clone(), x.nome.clone()));
        }
    }
    Ok(piano)
}

/// Prepara l'import: (con «Sostituisci») copia del profilo di destinazione, login di scrittura
/// nel browser (`apri`), lettura di quello che ha gia', piano. Non scrive niente su Spotify.
pub fn prepara(
    da: &Path,
    verso: &str,
    modo: Modo,
    ferma: &Ferma,
    apri: &dyn Fn(&str) -> Esito<()>,
    avanza: &dyn Fn(&str),
) -> Esito<Preparato> {
    let copia = leggi_copia(da)?;
    let a = carica()?;
    let p = a.profilo(verso).cloned().ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))?;
    if modo == Modo::Sostituisci {
        // prima la copia di quello che c'e': se non riesce non si cancella niente
        avanza(&t("copia del profilo di destinazione"));
        super::copia::esegui(&p.id, ferma, avanza)
            .map_err(|e| Errore::valore(tf("Copia del profilo di destinazione non riuscita: niente import. {0}", &[&e])))?;
    }
    let login = accesso::prepara_con(a.client_id_di(&p), true, PERMESSI_SCRITTURA)?;
    apri(&login.url)?;
    let c = login.aspetta(ferma, accesso::ATTESA)?;
    if c.id != p.id {
        return Err(Errore::valore(t("Su Spotify hai scelto un altro account: rifai il login con quello del profilo.")));
    }
    // il token di rinnovo con i permessi di scrittura non si tiene: si butta qui
    drop(c.rinnovo);
    let mut s = Sessione::di_passaggio(&p.id, c.accesso);
    let piano = calcola(&mut s, &p.id, &copia, modo, ferma, avanza).map_err(Problema::in_errore)?;
    Ok(Preparato { sessione: s, nome: p.nome, modo, piano })
}

/// Com'e' andato l'import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EsitoImport {
    pub aggiunti: usize,
    pub tolti: usize,
    pub playlist_create: usize,
    pub brani_in_playlist: usize,
    pub playlist_seguite: usize,
    pub playlist_non_piu_seguite: usize,
    /// le richieste rifiutate da Spotify (le altre sono andate)
    pub rifiutati: Vec<String>,
}

fn libreria(
    s: &mut Sessione,
    metodo: &str,
    uris: &[String],
    ferma: &Ferma,
    fatti: &mut usize,
    rifiutati: &mut Vec<String>,
) -> Result<(), Problema> {
    for gruppo in uris.chunks(GRUPPO_LIBRERIA) {
        let q = gruppo.iter().map(|u| crate::rete::quote_plus(u)).collect::<Vec<_>>().join(",");
        match s.scrivi(metodo, &format!("me/library?uris={q}"), None, ferma) {
            Ok(_) => *fatti += gruppo.len(),
            Err(Problema::Negato(c)) => rifiutati.push(tf("{0} voci della libreria ({1})", &[&gruppo.len(), &c])),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn in_playlist(
    s: &mut Sessione,
    id: &str,
    brani: &[String],
    ferma: &Ferma,
    esito: &mut EsitoImport,
) -> Result<(), Problema> {
    for gruppo in brani.chunks(GRUPPO_PLAYLIST) {
        match s.scrivi("POST", &format!("playlists/{id}/items"), Some(&json!({ "uris": gruppo })), ferma) {
            Ok(_) => esito.brani_in_playlist += gruppo.len(),
            Err(Problema::Negato(c)) => esito.rifiutati.push(tf("{0} brani in una playlist ({1})", &[&gruppo.len(), &c])),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Scrive su Spotify quello che dice il piano. Prima toglie (Sostituisci), poi aggiunge.
pub fn applica(mut p: Preparato, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoImport> {
    let s = &mut p.sessione;
    let piano = &p.piano;
    let mut e = EsitoImport::default();
    let corpo = (|| -> Result<(), Problema> {
        for (parte, uris) in &piano.togli {
            avanza(&tf("tolgo: {0}", &[&t(parte)]));
            libreria(s, "DELETE", uris, ferma, &mut e.tolti, &mut e.rifiutati)?;
        }
        if !piano.smetti.is_empty() {
            avanza(&t("playlist da non seguire piu'"));
            let uris: Vec<String> = piano.smetti.iter().map(|x| x.0.clone()).collect();
            libreria(s, "DELETE", &uris, ferma, &mut e.playlist_non_piu_seguite, &mut e.rifiutati)?;
        }
        for (parte, uris) in &piano.aggiungi {
            avanza(&tf("aggiungo: {0}", &[&t(parte)]));
            libreria(s, "PUT", uris, ferma, &mut e.aggiunti, &mut e.rifiutati)?;
        }
        if !piano.segui.is_empty() {
            avanza(&t("playlist da seguire"));
            libreria(s, "PUT", &piano.segui, ferma, &mut e.playlist_seguite, &mut e.rifiutati)?;
        }
        for (nome, descrizione, brani) in &piano.nuove {
            avanza(&tf("playlist «{0}»", &[nome]));
            let v = s.scrivi("POST", "me/playlists", Some(&json!({"name": nome, "description": descrizione, "public": false})), ferma)?;
            let Some(id) = v.get("id").and_then(Value::as_str).filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric()) && !i.is_empty())
            else {
                e.rifiutati.push(tf("playlist «{0}»: Spotify non ha dato l'id", &[nome]));
                continue;
            };
            e.playlist_create += 1;
            in_playlist(s, id, brani, ferma, &mut e)?;
        }
        for (id, nome, brani) in &piano.completa {
            if !brani.is_empty() {
                avanza(&tf("playlist «{0}»", &[nome]));
                in_playlist(s, id, brani, ferma, &mut e)?;
            }
        }
        Ok(())
    })();
    // a meta' (rete, fermato, accesso scaduto): si dice cosa e' gia' stato fatto
    corpo.map_err(|pr| {
        let fatto = tf(
            "Fatto fin qui: {0} aggiunti, {1} tolti, {2} playlist create.",
            &[&e.aggiunti, &e.tolti, &e.playlist_create],
        );
        match pr {
            Problema::Fermato => Errore::valore(tf("Import fermato. {0}", &[&fatto])),
            altro => Errore::valore(format!("{} {fatto}", altro.in_errore())),
        }
    })?;
    Ok(e)
}
