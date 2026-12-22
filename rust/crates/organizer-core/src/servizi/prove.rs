// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del gruppo Export: file scaricati con esempi nei formati veri (Netflix, Spotify,
//! Google Takeout), anche dentro uno zip.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::file::per_prove::{data_iso, date_netflix, titolo_netflix};
use super::file::{Fonte, importa, riconosci};
use crate::base::Ferma;
use crate::prova::Prova;
use crate::rete::{Completa, CompletaFinta, Richiesta};
use crate::spotify::importa::leggi_csv;

const NETFLIX_PROFILO: &str = "Title,Date\n\"Stranger Things: Season 2: Chapter Three (Episode 3)\",25/3/24\n\"La casa di carta: Parte 1: Episodio 1\",3/4/24\nRoma,1/2/2023\n";
const NETFLIX_USA: &str = "Title,Date\n\"Dark: Season 1: Secrets\",3/25/24\nOkja,1/2/24\n";
const NETFLIX_PACCHETTO: &str = "Profile Name,Start Time,Duration,Attributes,Title,Supplemental Video Type,Device Type,Bookmark,Latest Bookmark,Country\nAnna,2024-03-25 3:27:48,0:45:12,,\"Dark: Season 1: Secrets (Episode 1)\",,Samsung TV,0:45:12,0:45:12,IT (Italy)\nAnna,2024-03-25 3:20:00,0:00:30,,Dark: Trailer,TRAILER,Samsung TV,0:00:30,0:00:30,IT (Italy)\nLuca,2024-03-24 21:00:00,1:50:00,,=SOMMA(A1),,Chrome PC,1:50:00,1:50:00,IT (Italy)\n";
const SPOTIFY_ESTESO: &str = r#"[
 {"ts":"2024-01-02T10:00:00Z","username":"segreto","platform":"windows","ms_played":201000,"conn_country":"IT","ip_addr":"203.0.113.9","user_agent_decrypted":"ua","master_metadata_track_name":"Cowboys from Hell","master_metadata_album_artist_name":"Pantera","master_metadata_album_album_name":"Cowboys from Hell","spotify_track_uri":"spotify:track:2SgbR6ttzoNlCRGQOKjrop","episode_name":null,"episode_show_name":null,"spotify_episode_uri":null,"reason_start":"clickrow","reason_end":"trackdone","shuffle":false,"skipped":false,"offline":false,"incognito_mode":false},
 {"ts":"2024-01-02T11:00:00Z","ms_played":1000,"ip_addr":"203.0.113.9","master_metadata_track_name":null,"episode_name":null},
 {"ts":"2024-01-03T08:00:00Z","ms_played":600000,"ip_addr":"203.0.113.9","master_metadata_track_name":null,"episode_name":"Puntata 12","episode_show_name":"Un podcast","spotify_episode_uri":"spotify:episode:abc","reason_start":"fwdbtn","reason_end":"endplay","shuffle":false,"skipped":null,"offline":false}
]"#;
const SPOTIFY_BASE: &str = r#"[{"endTime":"2023-12-31 23:59","artistName":"Pantera","trackName":"Walk","msPlayed":315000}]"#;
const YT_CRONOLOGIA: &str = r#"[
 {"header":"YouTube","title":"Hai guardato Video uno","titleUrl":"https://www.youtube.com/watch?v=aaaaaaaaaaa","subtitles":[{"name":"Canale A","url":"https://www.youtube.com/channel/UC1"}],"time":"2024-05-01T20:00:00.123Z","products":["YouTube"],"activityControls":["YouTube watch history"]},
 {"header":"YouTube Music","title":"Watched Brano","titleUrl":"https://music.youtube.com/watch?v=bbbbbbbbbbb","time":"2024-05-02T08:00:00Z"},
 {"header":"YouTube","title":"Watched Annuncio","titleUrl":"https://www.youtube.com/watch?v=ccccccccccc","time":"2024-05-02T09:00:00Z","details":[{"name":"From Google Ads"}]},
 {"header":"YouTube","title":"Watched a video that has been removed","time":"2024-05-02T10:00:00Z"}
]"#;
const YT_ISCRIZIONI: &str = "Channel Id,Channel Url,Channel Title\nUC1,http://www.youtube.com/channel/UC1,Canale A\n";
const YT_PLAYLIST_NUOVA: &str = "Video ID,Playlist Video Creation Timestamp\ndQw4w9WgXcQ,2025-01-01T00:00:00Z\n";
const YT_PLAYLIST_VECCHIA: &str = "Playlist Id,Channel Id,Time Created\nPL1,UC1,2020-01-01\n\nVideo Id,Time Added\nxyz_-123456,2020-02-02 10:00:00 UTC\n";

fn righe(f: &Path) -> Vec<Vec<String>> {
    leggi_csv(&std::fs::read(f).unwrap())
}

fn zip(p: &Prova, nome: &str, file: &[(&str, &str)]) -> PathBuf {
    let dove = p.t.join(nome);
    let mut z = zip::ZipWriter::new(std::fs::File::create(&dove).unwrap());
    for (n, testo) in file {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(testo.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    dove
}

#[test]
fn riconosce_i_file_dal_nome_e_dall_intestazione() {
    let b = |s: &str| s.as_bytes().to_vec();
    assert_eq!(riconosci("NetflixViewingHistory.csv", &b(NETFLIX_PROFILO)), Some(Fonte::NetflixProfilo(String::new())));
    assert_eq!(riconosci("anna.csv", &b(NETFLIX_PROFILO)), Some(Fonte::NetflixProfilo("anna".into())));
    assert_eq!(riconosci("x/CONTENT_INTERACTION/ViewingActivity.csv", &b(NETFLIX_PACCHETTO)), Some(Fonte::NetflixPacchetto));
    assert_eq!(riconosci("Spotify/Streaming_History_Audio_2024_1.json", b"[]"), Some(Fonte::SpotifyEsteso));
    assert_eq!(riconosci("StreamingHistory_music_0.json", b"[]"), Some(Fonte::SpotifyBase));
    assert_eq!(riconosci("Streaming_History_Video_2024.json", b"[]"), None);
    assert_eq!(riconosci("Takeout/YouTube e YouTube Music/cronologia/watch-history.json", b"[]"), Some(Fonte::YoutubeCronologia));
    assert_eq!(riconosci("subscriptions.csv", &b(YT_ISCRIZIONI)), Some(Fonte::YoutubeIscrizioni));
    assert_eq!(riconosci("Musica-videos.csv", &b(YT_PLAYLIST_NUOVA)), Some(Fonte::YoutubePlaylist("Musica-videos".into())));
    assert_eq!(riconosci("Watch later.csv", &b(YT_PLAYLIST_VECCHIA)), Some(Fonte::YoutubePlaylist("Watch later".into())));
    assert_eq!(riconosci("altro.csv", b"a,b\n1,2\n"), None);
    assert_eq!(riconosci("foto.jpg", b"x"), None);
}

#[test]
fn date_e_titoli_di_netflix() {
    let v = |d: &[&str]| date_netflix(&d.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    // un giorno oltre 12 decide per tutto il file
    assert_eq!(v(&["25/3/24", "3/4/24"]), ["2024-03-25", "2024-04-03"]);
    assert_eq!(v(&["3/25/24", "1/2/24"]), ["2024-03-25", "2024-01-02"]);
    // niente che decida: giorno prima (uso europeo)
    assert_eq!(v(&["1/2/2023"]), ["2023-02-01"]);
    assert_eq!(v(&["2024-03-25", "25.03.24"]), ["2024-03-25", "2024-03-25"]);
    assert_eq!(v(&["boh"]), ["boh"]);
    assert_eq!(data_iso("2024-03-25 3:27:48"), "2024-03-25 03:27:48");
    assert_eq!(data_iso("2024-05-01T20:00:00.123Z"), "2024-05-01 20:00:00");
    assert_eq!(data_iso("2023-12-31 23:59"), "2023-12-31 23:59:00");
    assert_eq!(titolo_netflix("Dark: Season 1: Secrets: Part 2"), ("Dark".into(), "Season 1".into(), "Secrets: Part 2".into()));
    assert_eq!(titolo_netflix("Star Wars: Episode IV"), (String::new(), String::new(), String::new()));
}

#[test]
fn netflix_profili_e_pacchetto_uniti_senza_doppioni() {
    let p = Prova::nuova();
    let verso = p.t.join("uscita");
    let anna = p.file("anna.csv", NETFLIX_PROFILO);
    let e = importa(std::slice::from_ref(&anna), &verso, &Ferma::nuovo()).unwrap();
    assert_eq!(e.parti.len(), 1);
    assert_eq!((e.parti[0].nuove, e.parti[0].totale), (3, 3));
    let r = righe(&verso.join("netflix.csv"));
    assert_eq!(r[0], ["Profilo", "Data", "Titolo", "Serie", "Stagione", "Episodio", "Durata", "Dispositivo"]);
    // le piu' recenti prima
    assert_eq!(r[1][1], "2024-04-03");
    assert_eq!(r[1][3..6], ["La casa di carta", "Parte 1", "Episodio 1"]);
    assert_eq!(r[1][0], "anna");
    // stesso file di nuovo: niente di nuovo, file non riscritto
    let prima = std::fs::metadata(verso.join("netflix.csv")).unwrap().modified().unwrap();
    let e = importa(&[anna], &verso, &Ferma::nuovo()).unwrap();
    assert_eq!((e.parti[0].nuove, e.parti[0].totale), (0, 3));
    assert_eq!(std::fs::metadata(verso.join("netflix.csv")).unwrap().modified().unwrap(), prima);
    // il pacchetto dentro uno zip: niente trailer, formula disinnescata, durata e dispositivo
    let z = zip(&p, "netflix-report.zip", &[("CONTENT_INTERACTION/ViewingActivity.csv", NETFLIX_PACCHETTO), ("ACCOUNT/AccountDetails.csv", "Email\nx@y\n")]);
    let e = importa(&[z], &verso, &Ferma::nuovo()).unwrap();
    assert_eq!(e.letti, ["netflix-report.zip/CONTENT_INTERACTION/ViewingActivity.csv"]);
    assert_eq!((e.parti[0].nuove, e.parti[0].totale), (2, 5));
    let r = righe(&verso.join("netflix.csv"));
    let dark = r.iter().find(|x| x[0] == "Anna").unwrap();
    assert_eq!(dark[1..], ["2024-03-25 03:27:48", "Dark: Season 1: Secrets (Episode 1)", "Dark", "Season 1", "Secrets (Episode 1)", "0:45:12", "Samsung TV"]);
    assert!(r.iter().any(|x| x[2] == "'=SOMMA(A1)"));
    assert!(!r.iter().any(|x| x[2].contains("Trailer")));
    // il paese non si copia
    assert!(!std::fs::read_to_string(verso.join("netflix.csv")).unwrap().contains("Italy"));
}

#[test]
fn netflix_con_date_all_americana() {
    let p = Prova::nuova();
    let verso = p.t.join("uscita");
    importa(&[p.file("NetflixViewingHistory.csv", NETFLIX_USA)], &verso, &Ferma::nuovo()).unwrap();
    let r = righe(&verso.join("netflix.csv"));
    assert_eq!((r[1][1].as_str(), r[2][1].as_str()), ("2024-03-25", "2024-01-02"));
    assert_eq!(r[1][0], "");
}

#[test]
fn spotify_senza_ip_ne_utente_e_senza_righe_vuote() {
    let p = Prova::nuova();
    let verso = p.t.join("uscita");
    let cartella = p.t.join("my_spotify_data/Spotify Extended Streaming History");
    std::fs::create_dir_all(&cartella).unwrap();
    std::fs::write(cartella.join("Streaming_History_Audio_2024_0.json"), SPOTIFY_ESTESO).unwrap();
    std::fs::write(cartella.join("StreamingHistory_music_0.json"), SPOTIFY_BASE).unwrap();
    std::fs::write(cartella.join("ReadMeFirst.pdf"), "x").unwrap();
    let e = importa(&[p.t.join("my_spotify_data")], &verso, &Ferma::nuovo()).unwrap();
    assert_eq!(e.letti.len(), 2);
    assert_eq!((e.parti[0].file.as_str(), e.parti[0].nuove), ("spotify_ascolti.csv", 3));
    let testo = std::fs::read_to_string(verso.join("spotify_ascolti.csv")).unwrap();
    for vietato in ["203.0.113.9", "segreto", "\"ua\"", "windows", "\"IT\""] {
        assert!(!testo.contains(vietato), "{vietato} nel CSV");
    }
    let r = righe(&verso.join("spotify_ascolti.csv"));
    assert_eq!(r[1][..7], ["2024-01-03 08:00:00", "", "", "", "Un podcast", "Puntata 12", "spotify:episode:abc"]);
    assert_eq!(r[2][..8], ["2024-01-02 10:00:00", "Cowboys from Hell", "Pantera", "Cowboys from Hell", "", "", "spotify:track:2SgbR6ttzoNlCRGQOKjrop", "201000"]);
    assert_eq!(r[3][..3], ["2023-12-31 23:59:00", "Walk", "Pantera"]);
}

#[test]
fn takeout_di_youtube() {
    let p = Prova::nuova();
    let verso = p.t.join("uscita");
    let z = zip(
        &p,
        "takeout-20260101.zip",
        &[
            ("Takeout/YouTube e YouTube Music/cronologia/watch-history.json", YT_CRONOLOGIA),
            ("Takeout/YouTube e YouTube Music/iscrizioni/subscriptions.csv", YT_ISCRIZIONI),
            ("Takeout/YouTube e YouTube Music/playlist/Musica-videos.csv", YT_PLAYLIST_NUOVA),
            ("Takeout/YouTube e YouTube Music/playlist/Watch later.csv", YT_PLAYLIST_VECCHIA),
        ],
    );
    let e = importa(&[z], &verso, &Ferma::nuovo()).unwrap();
    assert_eq!(e.letti.len(), 4);
    let r = righe(&verso.join("youtube_cronologia.csv"));
    assert_eq!(r.len(), 3, "{r:?}"); // niente annuncio, niente video rimosso
    assert_eq!(r[1], ["2024-05-02 08:00:00", "Brano", "https://music.youtube.com/watch?v=bbbbbbbbbbb", "", "YouTube Music"]);
    assert_eq!(r[2][..4], ["2024-05-01 20:00:00", "Video uno", "https://www.youtube.com/watch?v=aaaaaaaaaaa", "Canale A"]);
    assert_eq!(righe(&verso.join("youtube_iscrizioni.csv"))[1], ["Canale A", "http://www.youtube.com/channel/UC1", "UC1"]);
    let pl = righe(&verso.join("youtube_playlist.csv"));
    assert_eq!(pl[1], ["Musica-videos", "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "2025-01-01 00:00:00"]);
    assert_eq!(pl[2][..2], ["Watch later", "https://www.youtube.com/watch?v=xyz_-123456"]);
}

#[test]
fn niente_di_riconosciuto_e_csv_con_altre_colonne() {
    let p = Prova::nuova();
    let verso = p.t.join("uscita");
    let altro = p.file("altro.csv", "a,b\n1,2\n");
    assert!(importa(&[altro], &verso, &Ferma::nuovo()).is_err());
    assert!(!verso.exists());
    // un netflix.csv dell'utente con altre colonne non si sovrascrive
    std::fs::create_dir_all(&verso).unwrap();
    std::fs::write(verso.join("netflix.csv"), "mie,colonne\n1,2\n").unwrap();
    assert!(importa(&[p.file("NetflixViewingHistory.csv", NETFLIX_USA)], &verso, &Ferma::nuovo()).is_err());
    assert_eq!(std::fs::read_to_string(verso.join("netflix.csv")).unwrap(), "mie,colonne\n1,2\n");
}

#[test]
fn fermato_a_meta() {
    let p = Prova::nuova();
    let f = Ferma::nuovo();
    f.ferma();
    let z = zip(&p, "a.zip", &[("NetflixViewingHistory.csv", NETFLIX_USA)]);
    assert!(matches!(importa(&[z], &p.t.join("u"), &f), Err(crate::base::Errore::Annullato)));
}

// --- Jellyfin / Emby con un server finto ----------------------------------------------------

fn risposta(codice: u16, v: Value) -> Result<Completa, crate::rete::ErroreRete> {
    Ok(Completa { codice, riprova_dopo: None, corpo: v.to_string().into_bytes() })
}

fn voce(id: &str, tipo: &str, nome: &str, visto: bool, quando: &str, preferito: bool) -> Value {
    json!({"Id": id, "Type": tipo, "Name": nome, "ProductionYear": 2020, "ProviderIds": {"Imdb": "tt1"},
        "UserData": {"Played": visto, "PlayCount": u32::from(visto), "IsFavorite": preferito, "LastPlayedDate": quando}})
}

/// Un Jellyfin finto: password «giusta», token «tok123», 3 visti su due pagine, 1 preferito.
fn server_finto(p: &Prova, chiamate: Arc<Mutex<Vec<String>>>, revocato: Arc<Mutex<bool>>) {
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let auth = r.valore("Authorization").unwrap_or_default().to_string();
        chiamate.lock().unwrap().push(format!("{} {}", r.url, auth.contains("Token=")));
        let url = r.url.as_str();
        if url.ends_with("/System/Info/Public") {
            return risposta(200, json!({"Id": "s1", "ProductName": "Jellyfin Server", "ServerName": "casa"}));
        }
        if url.ends_with("/Users/AuthenticateByName") {
            let corpo: Value = serde_json::from_slice(r.corpo.as_deref().unwrap_or_default()).unwrap();
            assert!(!auth.contains("Token="));
            return if corpo["Pw"] == "giusta" && corpo["Username"] == "anna" {
                risposta(200, json!({"AccessToken": "tok123", "User": {"Id": "u1", "Name": "Anna"}}))
            } else {
                risposta(401, json!({}))
            };
        }
        if *revocato.lock().unwrap() || !auth.contains("Token=\"tok123\"") {
            return risposta(401, json!({}));
        }
        if url.contains("/Users/u1/Items?") && url.contains("Filters=IsPlayed") {
            let pagina = if url.contains("StartIndex=0&") {
                vec![voce("a", "Movie", "Film", true, "2026-01-02T10:00:00.0000000Z", false), voce("b", "Episode", "Ep 1", true, "2026-01-03T10:00:00.0000000Z", true)]
            } else {
                vec![voce("c", "Movie", "=Vecchio", true, "2025-05-05T10:00:00Z", false)]
            };
            return risposta(200, json!({"Items": pagina, "TotalRecordCount": 3}));
        }
        if url.contains("/Users/u1/Items?") && url.contains("Filters=IsFavorite") {
            return risposta(200, json!({"Items": [voce("b", "Episode", "Ep 1", true, "2026-01-03T10:00:00Z", true), voce("d", "Series", "Serie", false, "", true)], "TotalRecordCount": 2}));
        }
        risposta(404, json!({}))
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", dormi);
}

#[test]
fn indirizzi_del_server() {
    use super::server::indirizzo_valido;
    assert_eq!(indirizzo_valido(" http://192.168.1.10:8096/ ").unwrap(), "http://192.168.1.10:8096");
    assert_eq!(indirizzo_valido("https://media.casa/jellyfin").unwrap(), "https://media.casa/jellyfin");
    for male in ["ftp://x", "192.168.1.10:8096", "http://u:p@x", "http://x/?a=1", "http://x/#a", "http://", "http://x y"] {
        assert!(indirizzo_valido(male).is_err(), "{male}");
    }
}

/// Un server dietro un proxy che da http rimanda tutto a https (308, rimando non seguito):
/// si collega da solo in https, una sola richiesta in http, la password mai in http.
#[test]
fn server_http_che_rimanda_a_https_si_collega_in_https() {
    let p = Prova::nuova();
    let chiamate = Arc::new(Mutex::new(Vec::<String>::new()));
    let c2 = chiamate.clone();
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let url = r.url.as_str();
        c2.lock().unwrap().push(url.to_string());
        if url.starts_with("http://") {
            return Err(crate::rete::ErroreRete::Http(308));
        }
        if url.ends_with("/System/Info/Public") {
            return risposta(200, json!({"Id": "s1", "ProductName": "Emby Server", "ServerName": "casa"}));
        }
        if url.ends_with("/Users/AuthenticateByName") {
            return risposta(200, json!({"AccessToken": "tok123", "User": {"Id": "u1", "Name": "Anna"}}));
        }
        risposta(404, json!({}))
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| panic!("un rimando non si ritenta"));
    p.innesta("servizi.dormi", dormi);
    let f = Ferma::nuovo();
    let (s, nome, dove) = super::server::riconosci("http://media.casa", &f).unwrap();
    assert_eq!((s, nome.as_str(), dove.as_str()), (super::Servizio::Emby, "casa", "https://media.casa"));
    let a = super::server::collega("http://media.casa/", "anna", "giusta", &f).unwrap();
    assert_eq!(a.indirizzo, "https://media.casa");
    let c = chiamate.lock().unwrap();
    assert!(!c.iter().any(|u| u.starts_with("http://") && u.contains("Authenticate")), "{c:?}");
    // https non si riprova mai in http
    drop(c);
    chiamate.lock().unwrap().clear();
    let finta: CompletaFinta = Arc::new(|_| Err(crate::rete::ErroreRete::Http(308)));
    p.innesta("rete.completa", finta);
    assert!(super::server::riconosci("https://media.casa", &f).is_err());
}

#[test]
fn server_collega_copia_e_scollega() {
    let p = Prova::nuova();
    let (chiamate, revocato) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(false)));
    server_finto(&p, chiamate.clone(), revocato.clone());
    let copie = p.t.join("copie");
    super::modifica(|i| {
        i.destinazione = copie.display().to_string();
        Ok(())
    })
    .unwrap();
    let f = Ferma::nuovo();
    assert!(super::server::collega("http://casa:8096", "anna", "sbagliata", &f).is_err());
    let a = super::server::collega("http://casa:8096/", "anna", "giusta", &f).unwrap();
    assert_eq!((a.servizio, a.nome.as_str(), a.indirizzo.as_str(), a.utente.as_str()), (super::Servizio::Jellyfin, "Anna", "http://casa:8096", "u1"));
    // ricollegare lo stesso utente non duplica l'account
    super::server::collega("http://casa:8096", "anna", "giusta", &f).unwrap();
    assert_eq!(super::carica().unwrap().account.len(), 1);
    // ne' la password ne' il token stanno nelle impostazioni
    let imp = std::fs::read_to_string(super::cartella().join("servizi.json")).unwrap();
    assert!(!imp.contains("giusta") && !imp.contains("tok123"), "{imp}");
    let e = super::server::copia(&crate::spotify::impronta(&a.id), &f, &|_| {}).unwrap();
    assert_eq!((e.visti, e.preferiti), (3, 2));
    let r = righe(&e.cartella.join("ultimo/visti.csv"));
    assert_eq!(r[0], super::server::COLONNE);
    assert_eq!(r.len(), 5, "{r:?}"); // 4 voci: «b» vista e preferita una volta sola
    assert_eq!(r[1][..10], ["Episode", "Ep 1", "", "", "", "2020", "true", "1", "2026-01-03 10:00:00", "true"]);
    assert!(r.iter().any(|x| x[1] == "'=Vecchio"));
    assert!(e.zip.is_file());
    assert!(chiamate.lock().unwrap().iter().any(|c| c.contains("StartIndex=2&")));
    assert!(super::carica().unwrap().account[0].ultima_ok > 0);
    // accesso tolto sul server: errore chiaro, ricordato nell'account
    *revocato.lock().unwrap() = true;
    let err = super::server::copia(&a.id, &f, &|_| {}).unwrap_err().to_string();
    assert!(err.contains("collega di nuovo"), "{err}");
    assert!(super::carica().unwrap().account[0].errore.contains("collega di nuovo"));
    assert!(super::scollega(&a.id).unwrap());
    assert!(super::carica().unwrap().account.is_empty());
    assert!(super::token(&a.id).is_err());
    // le copie restano
    assert!(e.zip.is_file());
}

// --- servizi con login (Tidal, YouTube, Trakt, Plex) con servizi finti ----------------------

pub(super) type Gestore = Box<dyn Fn(&Richiesta) -> Option<(u16, Value)> + Send + Sync>;

/// Un servizio finto: il primo gestore che risponde vince; il resto 404. Registra le chiamate.
pub(super) fn finti(p: &Prova, gestori: Vec<Gestore>) -> Arc<Mutex<Vec<String>>> {
    let chiamate = Arc::new(Mutex::new(Vec::new()));
    let c2 = chiamate.clone();
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let corpo = String::from_utf8_lossy(r.corpo.as_deref().unwrap_or_default()).to_string();
        c2.lock().unwrap().push(format!("{} {} {corpo}", r.url, r.valore("Authorization").unwrap_or_default()));
        for g in &gestori {
            if let Some((c, v)) = g(r) {
                return risposta(c, v);
            }
        }
        risposta(404, json!({}))
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", dormi);
    chiamate
}

pub(super) fn su(prefisso: &'static str, f: impl Fn(&Richiesta) -> (u16, Value) + Send + Sync + 'static) -> Gestore {
    Box::new(move |r: &Richiesta| r.url.starts_with(prefisso).then(|| f(r)))
}

/// Il browser finto: legge `redirect_uri` e `state` dal consenso e torna col codice «cod1».
pub(super) fn browser_finto(url: &str) -> crate::base::Esito<()> {
    let query = url.split_once('?').map(|x| x.1).unwrap_or_default();
    let campo = |k: &str| {
        query.split('&').find_map(|c| c.strip_prefix(&format!("{k}="))).map(crate::spotify::accesso::decodifica).unwrap_or_default()
    };
    let (ritorno, stato) = (campo("redirect_uri"), campo("state"));
    let porta = ritorno.trim_end_matches('/').rsplit(':').next().unwrap().to_string();
    let host = ritorno.trim_start_matches("http://").trim_end_matches('/');
    let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{porta}")).unwrap();
    write!(s, "GET /?code=cod1&state={stato} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    std::mem::forget(s); // resta aperta finche' Organizer risponde
    Ok(())
}

fn prepara_copie(p: &Prova) {
    let copie = p.t.join("copie").display().to_string();
    super::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
}

#[test]
fn tidal_login_cursore_e_playlist() {
    let p = Prova::nuova();
    prepara_copie(&p);
    let traccia = |id: &str, titolo: &str| {
        json!({"id": id, "type": "tracks", "attributes": {"title": titolo, "isrc": "IT1", "duration": "PT3M5S"},
            "relationships": {"artists": {"data": [{"id": "ar1", "type": "artists"}]}, "albums": {"data": [{"id": "al1", "type": "albums"}]}}})
    };
    let incl = move || json!([traccia("t1", "Uno"), traccia("t2", "Due"), {"id": "ar1", "type": "artists", "attributes": {"name": "Artista"}}, {"id": "al1", "type": "albums", "attributes": {"title": "Disco"}}]);
    let (i2, i3) = (incl, incl);
    let chiamate = finti(
        &p,
        vec![
            su("https://auth.tidal.com/v1/oauth2/token", |r| {
                let c = String::from_utf8_lossy(r.corpo.as_deref().unwrap()).to_string();
                if c.contains("grant_type=authorization_code") {
                    assert!(c.contains("code_verifier=") && !c.contains("client_secret"));
                    (200, json!({"access_token": "acc1", "refresh_token": "rin1"}))
                } else {
                    assert!(c.contains("refresh_token=rin1"), "{c}");
                    (200, json!({"access_token": "acc2", "refresh_token": "rin2"}))
                }
            }),
            su("https://openapi.tidal.com/v2/users/me", |_| (200, json!({"data": {"id": "77", "attributes": {"username": "anna"}}}))),
            su("https://openapi.tidal.com/v2/userCollectionTracks/me", move |r| {
                if r.url.contains("cursor") {
                    (200, json!({"data": [{"id": "t2", "type": "tracks", "meta": {"addedAt": "2026-01-01"}}], "included": i2()}))
                } else {
                    (200, json!({"data": [{"id": "t1", "type": "tracks", "meta": {"addedAt": "2026-02-01"}}], "included": i2(), "links": {"next": "/userCollectionTracks/me/relationships/items?page%5Bcursor%5D=abc"}}))
                }
            }),
            su("https://openapi.tidal.com/v2/userCollectionAlbums/me", |_| (200, json!({"data": []}))),
            su("https://openapi.tidal.com/v2/userCollectionArtists/me", |_| (200, json!({"data": [], "links": {"next": "https://altro.example/x"}}))),
            su("https://openapi.tidal.com/v2/playlists?", |_| (200, json!({"data": [{"id": "pl-1", "type": "playlists", "attributes": {"name": "Mia", "description": "d"}}]}))),
            su("https://openapi.tidal.com/v2/userCollectionPlaylists/me", |_| {
                (200, json!({"data": [{"id": "pl-1", "type": "playlists"}, {"id": "pl-2", "type": "playlists"}], "included": [{"id": "pl-2", "type": "playlists", "attributes": {"name": "Salvata"}}]}))
            }),
            su("https://openapi.tidal.com/v2/playlists/pl-1/", move |_| (200, json!({"data": [{"id": "t1", "type": "tracks"}, {"id": "t2", "type": "tracks"}], "included": i3()}))),
            su("https://openapi.tidal.com/v2/playlists/pl-2/", |_| (403, json!({}))),
        ],
    );
    let f = Ferma::nuovo();
    assert!(super::tidal::collega(&f, &browser_finto).is_err()); // manca il Client ID
    super::oauth::metti_client_id("Tidal", "cid-tidal").unwrap();
    let a = super::tidal::collega(&f, &browser_finto).unwrap();
    assert_eq!((a.nome.as_str(), a.utente.as_str()), ("anna", "77"));
    let e = super::tidal::copia(&a.id, &f, &|_| {}).unwrap();
    // il rinnovo nuovo e' stato salvato al posto del vecchio
    assert_eq!(super::token(&a.id).unwrap().as_str(), "rin2");
    assert_eq!(e.saltate, ["Salvata"]);
    assert!(e.parti.contains(&("tidal_brani.csv".to_string(), 2)));
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    let brani = righe(&cartella.join("tidal_brani.csv"));
    assert_eq!(brani[1], ["Uno", "", "Artista", "Disco", "IT1", "3:05", "2026-02-01", "t1"]);
    assert_eq!(righe(&cartella.join("playlist/mia.csv")).len(), 3);
    assert_eq!(righe(&cartella.join("tidal_playlist.csv"))[1][..5], ["Mia", "d", "2", "true", "playlist/mia.csv"]);
    let c = chiamate.lock().unwrap();
    assert!(!c.iter().any(|x| x.contains("altro.example")), "seguito un indirizzo fuori da Tidal");
    assert!(c.iter().any(|x| x.contains("page%5Bcursor%5D=abc")));
    assert_eq!(super::tidal::durata("PT1H2M3S"), "1:02:03");
}

/// Mentre il servizio cambia il token, l'account si scollega o si ricollega: il token in ritardo non
/// torna sul disco e non copre quello nuovo.
#[test]
fn token_cambiato_mentre_si_scollega() {
    let p = Prova::nuova();
    prepara_copie(&p);
    let fare: Arc<Mutex<&str>> = Arc::new(Mutex::new(""));
    let cosa = fare.clone();
    finti(
        &p,
        vec![
            su("https://auth.tidal.com/v1/oauth2/token", move |_| {
                let id = super::carica().unwrap().account.first().map(|a| a.id.clone()).unwrap_or_default();
                match *cosa.lock().unwrap() {
                    "scollega" => assert!(super::scollega(&id).unwrap()),
                    "ricollega" => crate::spotify::chiavi::salva(&super::chiave(&id), "di-un-altro-login").unwrap(),
                    _ => return (200, json!({"access_token": "acc", "refresh_token": "rin1"})),
                }
                (200, json!({"access_token": "acc", "refresh_token": "in-ritardo"}))
            }),
            su("https://openapi.tidal.com/v2/users/me", |_| (200, json!({"data": {"id": "77", "type": "users", "attributes": {"username": "anna"}}}))),
            su("https://openapi.tidal.com/", |_| (200, json!({"data": []}))),
        ],
    );
    let f = Ferma::nuovo();
    super::oauth::metti_client_id("Tidal", "cid-tidal").unwrap();
    let a = super::tidal::collega(&f, &browser_finto).unwrap();
    *fare.lock().unwrap() = "ricollega";
    super::tidal::copia(&a.id, &f, &|_| {}).unwrap();
    assert_eq!(super::token(&a.id).unwrap().as_str(), "di-un-altro-login");
    *fare.lock().unwrap() = "scollega";
    let e = super::tidal::copia(&a.id, &f, &|_| {}).unwrap_err().to_string();
    assert!(e.contains("collega di nuovo"), "{e}");
    assert!(!crate::spotify::chiavi::presente(&super::chiave(&a.id)));
}

#[test]
fn youtube_mi_piace_iscrizioni_e_playlist() {
    let p = Prova::nuova();
    prepara_copie(&p);
    let video = |id: &str| json!({"snippet": {"title": format!("V {id}"), "videoOwnerChannelTitle": "Ch", "publishedAt": "2026-01-01T00:00:00Z"}, "contentDetails": {"videoId": id}});
    let chiamate = finti(
        &p,
        vec![
            su("https://oauth2.googleapis.com/token", |r| {
                let c = String::from_utf8_lossy(r.corpo.as_deref().unwrap()).to_string();
                assert!(c.contains("client_secret=sec-yt"), "{c}");
                (200, json!({"access_token": "acc", "refresh_token": "rin"}))
            }),
            su("https://www.googleapis.com/youtube/v3/channels?part=snippet", |_| (200, json!({"items": [{"id": "UCx", "snippet": {"title": "Il mio canale"}}]}))),
            su("https://www.googleapis.com/youtube/v3/channels?part=contentDetails", |_| {
                (200, json!({"items": [{"contentDetails": {"relatedPlaylists": {"likes": "LL"}}}]}))
            }),
            su("https://www.googleapis.com/youtube/v3/playlistItems?part=snippet,contentDetails&playlistId=LL", move |r| {
                if r.url.contains("pageToken=P2") {
                    (200, json!({"items": [video("bbbbbbbbbbb")]}))
                } else {
                    (200, json!({"items": [video("aaaaaaaaaaa"), {"contentDetails": {"videoId": "male/id"}}], "nextPageToken": "P2"}))
                }
            }),
            su("https://www.googleapis.com/youtube/v3/subscriptions", |_| (200, json!({"items": [{"snippet": {"title": "Canale A", "resourceId": {"channelId": "UC1"}}}]}))),
            su("https://www.googleapis.com/youtube/v3/playlists", |_| (200, json!({"items": [{"id": "PL1", "snippet": {"title": "Musica"}, "status": {"privacyStatus": "private"}}]}))),
            su("https://www.googleapis.com/youtube/v3/playlistItems?part=snippet,contentDetails&playlistId=PL1", move |_| (200, json!({"items": [video("ccccccccccc")]}))),
        ],
    );
    let f = Ferma::nuovo();
    super::oauth::metti_client_id("YouTube", "123-abc.apps.googleusercontent.com").unwrap();
    assert!(super::youtube::collega(&f, &browser_finto).is_err()); // manca il client secret
    super::oauth::metti_segreto("YouTube", "sec-yt").unwrap();
    let a = super::youtube::collega(&f, &browser_finto).unwrap();
    assert_eq!((a.nome.as_str(), a.utente.as_str()), ("Il mio canale", "UCx"));
    // il segreto non sta nelle impostazioni
    assert!(!std::fs::read_to_string(super::cartella().join("servizi.json")).unwrap().contains("sec-yt"));
    let e = super::youtube::copia(&a.id, &f, &|_| {}).unwrap();
    assert!(e.saltate.is_empty(), "{:?}", e.saltate);
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    let mi = righe(&cartella.join("youtube_mi_piace.csv"));
    assert_eq!(mi.len(), 3, "{mi:?}"); // l'id strano e' saltato
    assert_eq!(mi[1][2], "https://www.youtube.com/watch?v=aaaaaaaaaaa");
    assert_eq!(righe(&cartella.join("youtube_iscrizioni.csv"))[1], ["Canale A", "https://www.youtube.com/channel/UC1", "UC1"]);
    assert_eq!(righe(&cartella.join("youtube_playlist.csv"))[1][..4], ["Musica", "", "1", "private"]);
    assert!(chiamate.lock().unwrap().iter().any(|x| x.contains("prompt=") || x.contains("pageToken=P2")));
}

#[test]
fn trakt_codice_pagine_e_voti() {
    let p = Prova::nuova();
    prepara_copie(&p);
    let tentativi = Arc::new(Mutex::new(0));
    let t2 = tentativi.clone();
    let film = |i: usize| json!({"type": "movie", "watched_at": format!("2026-01-{:02}T10:00:00Z", i % 28 + 1), "movie": {"title": format!("Film {i}"), "year": 2000, "ids": {"trakt": i, "imdb": "tt9"}}});
    let chiamate = finti(
        &p,
        vec![
            su("https://auth.trakt.tv/oauth/device/code", |r| {
                assert_eq!(r.valore("Content-Type"), Some("application/json"));
                (200, json!({"device_code": "dev", "user_code": "ABCD1234", "verification_url": "https://trakt.tv/activate", "expires_in": 600, "interval": 5}))
            }),
            su("https://auth.trakt.tv/oauth/device/token", move |r| {
                // app nuova (PKCE): solo il Client ID, mai un client secret
                let c: Value = serde_json::from_slice(r.corpo.as_deref().unwrap()).unwrap();
                assert_eq!((c["code"].as_str(), c["client_id"].as_str(), c.get("client_secret")), (Some("dev"), Some("cid-tr"), None));
                let mut n = t2.lock().unwrap();
                *n += 1;
                if *n < 3 { (400, json!({})) } else { (200, json!({"access_token": "acc", "refresh_token": "rin"})) }
            }),
            su("https://auth.trakt.tv/oauth/token", |r| {
                let c: Value = serde_json::from_slice(r.corpo.as_deref().unwrap()).unwrap();
                assert_eq!((c["grant_type"].as_str(), c["refresh_token"].as_str(), c.get("client_secret")), (Some("refresh_token"), Some("rin"), None));
                (200, json!({"access_token": "acc2", "refresh_token": "rin2"}))
            }),
            su("https://api.trakt.tv/users/settings", |_| (200, json!({"user": {"username": "Anna", "ids": {"slug": "anna"}}}))),
            su("https://api.trakt.tv/sync/history/movies", move |r| {
                assert_eq!(r.valore("trakt-api-key"), Some("cid-tr"));
                if r.url.contains("page=1&") { (200, Value::Array((0..100).map(film).collect())) } else { (200, Value::Array((100..130).map(film).collect())) }
            }),
            su("https://api.trakt.tv/sync/history/episodes", |_| {
                (200, json!([{"type": "episode", "watched_at": "2026-03-01T00:00:00Z", "episode": {"season": 1, "number": 2, "title": "Ep", "ids": {"tvdb": 5}}, "show": {"title": "Serie", "year": 2020}}]))
            }),
            // la collezione non e' a pagine: torna sempre uguale
            su("https://api.trakt.tv/sync/collection/movies", move |_| (200, Value::Array((0..100).map(film).collect()))),
            su("https://api.trakt.tv/sync/ratings/movies", |_| (200, json!([{"type": "movie", "rated_at": "2026-01-05T00:00:00Z", "rating": 8, "movie": {"title": "Bello", "year": 1999, "ids": {"imdb": "tt1", "tmdb": 2, "trakt": 3}}}]))),
            su("https://api.trakt.tv/sync/", |_| (200, json!([]))),
            su("https://api.trakt.tv/users/me/lists?", |_| (200, json!([{"name": "Da vedere", "ids": {"trakt": 42}}]))),
            su("https://api.trakt.tv/users/me/lists/42/items", |_| (200, json!([{"type": "movie", "listed_at": "2026-01-01", "movie": {"title": "X", "ids": {}}}]))),
        ],
    );
    let f = Ferma::nuovo();
    super::oauth::metti_client_id("Trakt", "cid-tr").unwrap();
    let mostrato = Arc::new(Mutex::new(String::new()));
    let m2 = mostrato.clone();
    let a = super::trakt::collega(&f, &move |url: &str, codice: &str| {
        *m2.lock().unwrap() = format!("{url} {codice}");
        Ok(())
    })
    .unwrap();
    assert_eq!(*mostrato.lock().unwrap(), "https://trakt.tv/activate ABCD1234");
    assert_eq!((a.nome.as_str(), a.utente.as_str()), ("Anna", "anna"));
    let e = super::trakt::copia(&a.id, &f, &|_| {}).unwrap();
    assert!(e.parti.contains(&("trakt_cronologia.csv".to_string(), 131)), "{:?}", e.parti);
    assert!(e.parti.contains(&("trakt_collezione.csv".to_string(), 100)), "{:?}", e.parti);
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    assert_eq!(righe(&cartella.join("trakt_cronologia.csv"))[1][..7], ["2026-03-01T00:00:00Z", "episode", "Ep", "2020", "Serie", "1", "2"]);
    assert_eq!(righe(&cartella.join("trakt_voti.csv"))[1][2..], ["Bello", "1999", "", "", "", "8", "tt1", "2", "3"]);
    assert_eq!(righe(&cartella.join("liste/da_vedere.csv")).len(), 2);
    assert_eq!(super::token(&a.id).unwrap().as_str(), "rin2");
    assert!(chiamate.lock().unwrap().iter().filter(|x| x.contains("sync/collection/movies")).count() == 2);
}

#[test]
fn plex_pin_solo_server_propri_e_solo_la_propria_cronologia() {
    let p = Prova::nuova();
    prepara_copie(&p);
    let attese = Arc::new(Mutex::new(0));
    let a2 = attese.clone();
    let chiamate = finti(
        &p,
        vec![
            su("https://plex.tv/api/v2/pins?strong=true", |r| {
                assert_eq!(r.valore("X-Plex-Product"), Some("Master Organizer"));
                (201, json!({"id": 9, "code": "abc123"}))
            }),
            su("https://plex.tv/api/v2/pins/9", move |_| {
                let mut n = a2.lock().unwrap();
                *n += 1;
                if *n < 2 { (200, json!({"authToken": null})) } else { (200, json!({"authToken": "tok-plex"})) }
            }),
            su("https://plex.tv/api/v2/user", |r| {
                assert_eq!(r.valore("X-Plex-Token"), Some("tok-plex"));
                (200, json!({"id": 555, "username": "anna"}))
            }),
            su("https://clients.plex.tv/api/v2/resources", |_| {
                (200, json!([
                    {"name": "Casa", "provides": "server", "owned": true, "accessToken": "tok-srv",
                     "connections": [{"uri": "https://remoto.plex.direct:32400", "local": false}, {"uri": "http://192.168.1.5:32400", "local": true}, {"uri": "https://relay", "relay": true}]},
                    {"name": "Amico", "provides": "server", "owned": false, "accessToken": "x", "connections": [{"uri": "http://amico:32400"}]},
                    {"name": "Telefono", "provides": "client,player", "owned": true}
                ]))
            }),
            // la connessione di casa non risponde: si passa a quella remota
            su("http://192.168.1.5:32400/", |_| (500, json!({}))),
            su("https://remoto.plex.direct:32400/status/sessions/history/all", |r| {
                assert_eq!(r.valore("X-Plex-Token"), Some("tok-srv"));
                assert!(r.url.contains("accountID=1"));
                (200, json!({"MediaContainer": {"Metadata": [
                    {"type": "episode", "title": "Ep 1", "grandparentTitle": "Serie", "parentIndex": 1, "index": 1, "viewedAt": 1767225600, "accountID": 1},
                    {"type": "movie", "title": "Di un altro", "viewedAt": 1767225600, "accountID": 7}
                ]}}))
            }),
        ],
    );
    let f = Ferma::nuovo();
    let aperto = Arc::new(Mutex::new(String::new()));
    let ap2 = aperto.clone();
    let a = super::plex::collega(&f, &move |u: &str| {
        *ap2.lock().unwrap() = u.to_string();
        Ok(())
    })
    .unwrap();
    assert!(aperto.lock().unwrap().starts_with("https://app.plex.tv/auth#?clientID="));
    assert!(aperto.lock().unwrap().contains("code=abc123"));
    assert_eq!((a.nome.as_str(), a.utente.as_str()), ("anna", "555"));
    let e = super::plex::copia(&a.id, &f, &|_| {}).unwrap();
    let r = righe(&super::cartella_account(&a).unwrap().join("ultimo/plex_visti.csv"));
    assert_eq!(r.len(), 2, "{r:?}");
    assert_eq!(r[1], ["2026-01-01 00:00:00", "episode", "Ep 1", "Serie", "1", "1", "Casa"]);
    assert!(e.saltate.is_empty());
    assert!(!chiamate.lock().unwrap().iter().any(|x| x.contains("amico")), "letto un server non proprio");
}

/// Deezer pubblico: indirizzo del profilo, pagine, limite di richieste, parte nascosta saltata,
/// nessuna chiave salvata.
#[test]
fn deezer_profilo_pubblico_senza_login() {
    use super::deezer::{collega, copia, numero_profilo};
    assert_eq!(numero_profilo(" https://www.deezer.com/it/profile/123456/playlists ").unwrap(), "123456");
    assert_eq!(numero_profilo("42").unwrap(), "42");
    for male in ["", "abc", "https://www.deezer.com/it/profile/", "12 34", "https://evil.test/?x=1"] {
        assert!(numero_profilo(male).is_err(), "{male}");
    }
    let p = Prova::nuova();
    let lenta = Arc::new(Mutex::new(true));
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let url = r.url.as_str();
        assert!(url.starts_with("https://api.deezer.com/"), "{url}");
        assert!(r.valore("Authorization").is_none() && r.valore("Cookie").is_none());
        let brano = |n: usize| json!({"id": n, "title": format!("Brano {n}"), "duration": 200, "time_add": 1_700_000_000, "link": format!("https://www.deezer.com/track/{n}"), "artist": {"name": "=Artista"}, "album": {"title": "Album"}});
        if url.ends_with("/user/99") {
            return risposta(200, json!({"error": {"code": 800}}));
        }
        if url.ends_with("/user/42") {
            return risposta(200, json!({"id": 42, "name": "Anna"}));
        }
        if url.contains("/user/42/tracks?index=0&") {
            // la prima volta Deezer chiede di rallentare
            if std::mem::replace(&mut *lenta.lock().unwrap(), false) {
                return risposta(200, json!({"error": {"code": 4}}));
            }
            return risposta(200, json!({"data": (0..100).map(brano).collect::<Vec<_>>(), "next": "x"}));
        }
        if url.contains("/user/42/tracks?index=100&") {
            return risposta(200, json!({"data": [brano(100)]}));
        }
        if url.contains("/user/42/albums?") {
            return risposta(200, json!({"error": {"code": 200}})); // nascosti
        }
        if url.contains("/user/42/artists?") {
            return risposta(200, json!({"data": [{"id": 7, "name": "Uno", "link": "javascript:alert(1)"}]}));
        }
        if url.contains("/user/42/playlists?") {
            return risposta(200, json!({"data": [{"id": 5, "title": "Mia", "public": true, "creator": {"id": 42}}, {"id": "x;y", "title": "Strana"}]}));
        }
        if url.contains("/playlist/5/tracks?") {
            return risposta(200, json!({"data": [brano(1), brano(2)]}));
        }
        risposta(404, json!({}))
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", dormi);
    let copie = p.t.join("copie");
    super::modifica(|i| {
        i.destinazione = copie.display().to_string();
        Ok(())
    })
    .unwrap();
    let f = Ferma::nuovo();
    assert!(collega("https://www.deezer.com/it/profile/99", &f).unwrap_err().to_string().contains("non trova"));
    let a = collega("https://www.deezer.com/it/profile/42", &f).unwrap();
    assert_eq!((a.servizio, a.nome.as_str(), a.id.as_str()), (super::Servizio::Deezer, "Anna", "deezer|42"));
    assert!(a.servizio.non_ufficiale() && !super::Servizio::Tidal.non_ufficiale());
    assert!(super::token(&a.id).is_err(), "nessuna chiave: non c'e' login");
    let e = copia(&a.id, &f, &|_| {}).unwrap();
    assert_eq!(e.parti, [("deezer_brani.csv".to_string(), 101), ("deezer_artisti.csv".to_string(), 1), ("deezer_playlist.csv".to_string(), 1)]);
    assert_eq!(e.saltate, ["albums"]);
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    let brani = righe(&cartella.join("deezer_brani.csv"));
    assert_eq!(brani.len(), 102);
    assert_eq!(brani[1][1], "'=Artista", "niente formule nel CSV");
    let artisti = righe(&cartella.join("deezer_artisti.csv"));
    assert_eq!(artisti[1][2], "", "solo indirizzi di deezer.com");
    assert_eq!(righe(&cartella.join("playlist/Mia.csv")).len(), 3);
    assert!(super::scollega(&a.id).unwrap());
}

/// Una riga di brano com'e' fatta davvero nelle risposte di YouTube Music.
fn riga_ytm(titolo: &str, artista: &str, video: &str) -> Value {
    json!({"musicResponsiveListItemRenderer": {
        "flexColumns": [
            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": titolo, "navigationEndpoint": {"watchEndpoint": {"videoId": video}}}]}}},
            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                {"text": artista, "navigationEndpoint": {"browseEndpoint": {"browseId": "UC6GBKGYX6b3guHlqHLx6IzQ"}}},
                {"text": " & "},
                {"text": "Altro", "navigationEndpoint": {"browseEndpoint": {"browseId": "UCaltro"}}}]}}},
            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Disco", "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_abc"}}}]}}}],
        "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {"text": {"runs": [{"text": "3:22"}]}}}],
        "playlistItemData": {"videoId": video}}})
}

fn voce_ytm(nome: &str, dettagli: &str, id: Option<&str>) -> Value {
    let mut v = json!({"title": {"runs": [{"text": nome}]}, "subtitle": {"runs": [{"text": dettagli}]}});
    if let Some(id) = id {
        v["navigationEndpoint"] = json!({"browseEndpoint": {"browseId": id}});
    }
    json!({"musicTwoRowItemRenderer": v})
}

/// YouTube Music coi cookie: cookie puliti e firmati, solo verso music.youtube.com, salvati
/// cifrati; pagine vecchie e nuove; caroselli ignorati; parte non letta saltata; cookie scaduti.
#[test]
fn ytmusic_coi_cookie_del_browser() {
    use super::ytmusic::{autorizzazione, collega, copia, pulisci_cookie};
    const COOKIE: &str = "SID=aaa; __Secure-3PAPISID=abc123; SAPISID=altro";
    assert_eq!(pulisci_cookie(&format!("  {COOKIE}\n")).unwrap().as_str(), COOKIE);
    assert_eq!(pulisci_cookie(&format!("Accept: */*\nCookie: {COOKIE}\nOrigin: x")).unwrap().as_str(), COOKIE);
    assert_eq!(pulisci_cookie(&format!("accept\n*/*\ncookie\n{COOKIE}\norigin\nx")).unwrap().as_str(), COOKIE);
    // casella a riga singola: l'a-capo diventa uno spazio
    assert_eq!(pulisci_cookie(&format!("cookie {COOKIE}")).unwrap().as_str(), COOKIE);
    for male in ["", "SID=aaa", "SAPISID=", "Accept: a\nOrigin: b", "SAPISID=a\u{e8}", "SAPISID=a\tb", "accept: */* cookie: SAPISID=a; origin: x", "SAPISID=a; senza uguale"] {
        assert!(pulisci_cookie(male).is_err(), "{male}");
    }
    assert!(pulisci_cookie(&format!("SAPISID=a; x={}", "y".repeat(17_000))).is_err());
    let errore = pulisci_cookie("SID=segretissimo").unwrap_err().to_string();
    assert!(!errore.contains("segretissimo"), "i cookie non entrano nei messaggi");
    assert_eq!(autorizzazione(COOKIE, 1_700_000_000).unwrap(), "SAPISIDHASH 1700000000_597a8411c1c01f9c14cea84b6ec377b76d93be6e");

    let p = Prova::nuova();
    let scaduti = Arc::new(Mutex::new(false));
    let scaduti2 = scaduti.clone();
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let url = r.url.as_str();
        assert!(url.starts_with("https://music.youtube.com/youtubei/v1/"), "{url}");
        assert_eq!(r.valore("Cookie"), Some(COOKIE));
        assert!(r.valore("Authorization").unwrap().starts_with("SAPISIDHASH "));
        assert_eq!(r.valore("Origin"), Some("https://music.youtube.com"));
        assert!(matches!(r.rimandi, crate::rete::Rimandi::Nessuno), "i cookie non seguono un rimando");
        let corpo: Value = serde_json::from_slice(r.corpo.as_deref().unwrap()).unwrap();
        assert_eq!(corpo["context"]["client"]["clientName"], "WEB_REMIX");
        if *scaduti2.lock().unwrap() {
            return risposta(200, json!({"contents": {"x": {"signInEndpoint": {}}}}));
        }
        if url.contains("/account/account_menu?") {
            return risposta(200, json!({"actions": [{"openPopupAction": {"popup": {"multiPageMenuRenderer": {"header": {"activeAccountHeaderRenderer": {
                "accountName": {"runs": [{"text": "Anna"}]}, "channelHandle": {"runs": [{"text": "@anna_42"}]}, "email": {"simpleText": "non.letta@example.test"}}}}}}}]}));
        }
        assert!(url.contains("/browse?"), "{url}");
        // seguiti: modo vecchio nell'indirizzo, modo nuovo nel corpo
        if url.contains("ctoken=VECCHIO&continuation=VECCHIO&type=next") {
            return risposta(200, json!({"continuationContents": {
                "musicPlaylistShelfContinuation": {"contents": [riga_ytm("Tre", "Chi", "ccccccccccc")]},
                "sectionListContinuation": {"contents": [{"musicCarouselShelfRenderer": {"contents": [voce_ytm("Playlist simile", "", Some("VLsimile"))]}}]}}}));
        }
        if corpo["continuation"] == "NUOVO" {
            return risposta(200, json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [riga_ytm("Due", "Chi", "bbbbbbbbbbb")]}}]}));
        }
        assert!(corpo.get("continuation").is_none() && !url.contains("ctoken"), "seguito sconosciuto: {url}");
        match corpo["browseId"].as_str().unwrap() {
            "VLLM" => risposta(200, json!({"contents": {"twoColumnBrowseResultsRenderer": {"secondaryContents": {"sectionListRenderer": {
                "contents": [{"musicPlaylistShelfRenderer": {
                    "contents": [riga_ytm("=Uno", "Olivia", "oIv_Y2RPQ_A"), riga_ytm("Strano", "Chi", "non valido!")],
                    "continuations": [{"nextContinuationData": {"continuation": "VECCHIO"}}]}}],
                "continuations": [{"nextContinuationData": {"continuation": "SIMILI"}}]}}}}})),
            "FEmusic_liked_albums" => risposta(200, json!({"contents": {"gridRenderer": {"items": [voce_ytm("Disco", "Album \u{2022} Olivia", Some("MPREb_abc"))]}}})),
            "FEmusic_library_corpus_track_artists" => risposta(500, json!({})),
            "FEmusic_library_corpus_artists" => risposta(200, json!({"contents": {"musicShelfRenderer": {"contents": [
                {"musicResponsiveListItemRenderer": {"flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Olivia"}]}}}],
                    "navigationEndpoint": {"browseEndpoint": {"browseId": "UC6GBKGYX6b3guHlqHLx6IzQ"}}}}]}}})),
            "FEmusic_history" => risposta(200, json!({"contents": {"sectionListRenderer": {"contents": [
                {"musicShelfRenderer": {"contents": [riga_ytm("Ieri", "Chi", "ddddddddddd")]}},
                {"musicShelfRenderer": {"contents": [riga_ytm("Oggi", "Chi", "eeeeeeeeeee")]}}]}}})),
            "FEmusic_liked_playlists" => risposta(200, json!({"contents": {"gridRenderer": {"items": [
                voce_ytm("Nuova playlist", "", None), voce_ytm("Piaciuti", "Auto", Some("VLLM")), voce_ytm("Mia", "Anna \u{2022} 2 brani", Some("VLPL1")), voce_ytm("Mia", "doppia", Some("VLPL1"))]}}})),
            "VLPL1" => risposta(200, json!({"contents": {"musicPlaylistShelfRenderer": {"contents": [
                riga_ytm("Uno", "Chi", "aaaaaaaaaaa"),
                {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "NUOVO"}}}}]}}})),
            altro => panic!("pagina non attesa: {altro}"),
        }
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", dormi);
    let copie = p.t.join("copie");
    super::modifica(|i| {
        i.destinazione = copie.display().to_string();
        Ok(())
    })
    .unwrap();
    let f = Ferma::nuovo();
    let a = collega(&format!("Cookie: {COOKIE}"), &f).unwrap();
    assert_eq!((a.servizio, a.nome.as_str(), a.id.as_str()), (super::Servizio::YtMusic, "Anna", "ytmusic|anna_42"));
    assert!(a.servizio.non_ufficiale());
    assert_eq!(super::token(&a.id).unwrap().as_str(), COOKIE, "cookie fra le chiavi cifrate");
    let salvato = std::fs::read_to_string(super::cartella().join("servizi.json")).unwrap_or_default();
    assert!(!salvato.contains("abc123") && !salvato.contains("example.test"), "niente cookie ne' email nel file degli account");
    let e = copia(&a.id, &f, &|_| {}).unwrap();
    assert_eq!(
        e.parti,
        [("ytmusic_piaciuti.csv", 3), ("ytmusic_album.csv", 1), ("ytmusic_iscrizioni.csv", 1), ("ytmusic_cronologia.csv", 2), ("ytmusic_playlist.csv", 1)].map(|(n, q)| (n.to_string(), q))
    );
    assert_eq!(e.saltate, ["ytmusic_artisti.csv"]);
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    let piaciuti = righe(&cartella.join("ytmusic_piaciuti.csv"));
    assert_eq!(piaciuti[1], ["'=Uno", "Olivia, Altro", "Disco", "3:22", "https://music.youtube.com/watch?v=oIv_Y2RPQ_A", "oIv_Y2RPQ_A"]);
    assert_eq!((piaciuti[2][4].as_str(), piaciuti[2][5].as_str()), ("", ""), "un id strano non diventa un indirizzo");
    assert_eq!(piaciuti[3][0], "Tre");
    assert_eq!(righe(&cartella.join("ytmusic_album.csv"))[1][2], "MPREb_abc");
    let playlist = righe(&cartella.join("ytmusic_playlist.csv"));
    assert_eq!((playlist.len(), playlist[1][1].as_str(), playlist[1][4].as_str()), (2, "2", "PL1"));
    assert_eq!(righe(&cartella.join("playlist/Mia.csv")).len(), 3);
    for f in std::fs::read_dir(&cartella).unwrap().flatten() {
        if f.path().is_file() {
            assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains("abc123"));
        }
    }
    // cookie scaduti: il sito risponde 200 con l'invito a entrare
    *scaduti.lock().unwrap() = true;
    let scaduto = copia(&a.id, &f, &|_| {}).unwrap_err().to_string();
    assert!(scaduto.contains("collega di nuovo") && !scaduto.contains("abc123"), "{scaduto}");
    assert!(collega(COOKIE, &f).unwrap_err().to_string().contains("collega di nuovo"));
    assert!(super::scollega(&a.id).unwrap());
    assert!(super::token(&a.id).is_err(), "scollegato: cookie tolti");
}

/// Tidal non ufficiale: codice da confermare, solo permesso di lettura, token di rinnovo cifrato,
/// niente email salvata, pagine, video saltati nelle playlist, accesso scaduto.
#[test]
fn tidal_senza_app_con_il_codice() {
    use super::tidal_app::{collega, copia};
    let p = Prova::nuova();
    let giri = Arc::new(Mutex::new(0u32));
    let revocato = Arc::new(Mutex::new(false));
    let revocato2 = revocato.clone();
    let finta: CompletaFinta = Arc::new(move |r: &Richiesta| {
        let url = r.url.as_str();
        let corpo = String::from_utf8(r.corpo.clone().unwrap_or_default()).unwrap();
        assert!(matches!(r.rimandi, crate::rete::Rimandi::Nessuno));
        if url == "https://auth.tidal.com/v1/oauth2/device_authorization" {
            assert!(corpo.contains("scope=r_usr") && !corpo.contains("w_usr"), "solo lettura: {corpo}");
            return risposta(200, json!({"deviceCode": "dev-1", "userCode": "ABCDE", "verificationUri": "evil.test", "expiresIn": 300, "interval": 2}));
        }
        if url == "https://auth.tidal.com/v1/oauth2/token" {
            if corpo.contains("grant_type=refresh_token") {
                assert!(corpo.contains("refresh_token=rinnovo-1"));
                if *revocato2.lock().unwrap() {
                    return risposta(400, json!({"error": "invalid_grant"}));
                }
                return risposta(200, json!({"access_token": "acc-2"}));
            }
            assert!(corpo.contains("device_code=dev-1"));
            let mut g = giri.lock().unwrap();
            *g += 1;
            if *g == 1 {
                return risposta(400, json!({"error": "authorization_pending"}));
            }
            return risposta(200, json!({"access_token": "acc-1", "refresh_token": "rinnovo-1", "user": {"userId": 77, "username": "anna@example.test"}}));
        }
        assert!(url.starts_with("https://api.tidal.com/v1/"), "{url}");
        assert!(r.corpo.is_none(), "solo letture");
        assert!(r.valore("Authorization").unwrap().starts_with("Bearer acc-"));
        let brano = |n: u64| json!({"created": "2024-05-01T10:00:00.000+0000", "item": {"id": n, "title": format!("Brano {n}"), "duration": 200, "isrc": "IT1234567890",
            "artists": [{"name": "=Uno"}, {"name": "Due"}], "album": {"title": "Disco"}, "url": "javascript:alert(1)"}});
        if url.ends_with("/sessions") {
            return risposta(200, json!({"userId": 77, "countryCode": "it", "username": "anna@example.test"}));
        }
        assert!(url.contains("countryCode=IT"), "{url}");
        if url.contains("/users/77/favorites/tracks?") {
            if url.contains("offset=0") {
                return risposta(200, json!({"items": (0..100).map(brano).collect::<Vec<_>>(), "totalNumberOfItems": 101}));
            }
            return risposta(200, json!({"items": [brano(100)], "totalNumberOfItems": 101}));
        }
        if url.contains("/users/77/favorites/albums?") {
            return risposta(200, json!({"items": [{"created": "2024-01-02T00:00:00.000+0000", "item": {"id": 5, "title": "Disco", "numberOfTracks": 9, "releaseDate": "2020-03-04", "artists": [{"name": "Uno"}]}}], "totalNumberOfItems": 1}));
        }
        if url.contains("/users/77/favorites/artists?") {
            return risposta(404, json!({}));
        }
        if url.contains("/users/77/playlists?") {
            return risposta(200, json!({"items": [{"uuid": "11111111-2222-3333-4444-555555555555", "title": "Mia"}, {"uuid": "../x", "title": "Strana"}], "totalNumberOfItems": 2}));
        }
        if url.contains("/users/77/favorites/playlists?") {
            return risposta(200, json!({"items": [{"created": "x", "item": {"uuid": "11111111-2222-3333-4444-555555555555", "title": "Mia"}}], "totalNumberOfItems": 1}));
        }
        if url.contains("/playlists/11111111-2222-3333-4444-555555555555/items?") {
            return risposta(200, json!({"items": [{"type": "track", "item": brano(1)["item"]}, {"type": "video", "item": {"id": 9, "title": "Video"}}], "totalNumberOfItems": 2}));
        }
        risposta(404, json!({}))
    });
    p.innesta("rete.completa", finta);
    let dormi: super::DormiFinto = Arc::new(|_| {});
    p.innesta("servizi.dormi", dormi);
    let copie = p.t.join("copie");
    super::modifica(|i| {
        i.destinazione = copie.display().to_string();
        Ok(())
    })
    .unwrap();
    let f = Ferma::nuovo();
    let visto = Mutex::new(String::new());
    let a = collega(&f, &|url: &str, codice: &str| {
        *visto.lock().unwrap() = format!("{url} {codice}");
        Ok(())
    })
    .unwrap();
    assert_eq!(*visto.lock().unwrap(), "https://link.tidal.com ABCDE", "l'indirizzo non viene dalla risposta");
    assert_eq!((a.servizio, a.id.as_str(), a.nome.as_str()), (super::Servizio::TidalApp, "tidalapp|77", "Tidal 77"));
    assert!(a.servizio.non_ufficiale());
    assert_eq!(super::token(&a.id).unwrap().as_str(), "rinnovo-1");
    let salvato = std::fs::read_to_string(super::cartella().join("servizi.json")).unwrap_or_default();
    assert!(!salvato.contains("example.test") && !salvato.contains("rinnovo-1"), "niente email ne' token nel file degli account");
    let e = copia(&a.id, &f, &|_| {}).unwrap();
    assert_eq!(e.parti, [("tidalapp_brani.csv", 101), ("tidalapp_album.csv", 1), ("tidalapp_playlist.csv", 1)].map(|(n, q)| (n.to_string(), q)));
    assert_eq!(e.saltate, ["artists"]);
    let cartella = super::cartella_account(&a).unwrap().join("ultimo");
    let brani = righe(&cartella.join("tidalapp_brani.csv"));
    assert_eq!(brani[1], ["Brano 0", "'=Uno, Due", "Disco", "200", "2024-05-01", "IT1234567890", "https://tidal.com/browse/track/0", "0"]);
    assert_eq!(brani.len(), 102);
    assert_eq!(righe(&cartella.join("tidalapp_album.csv"))[1][3], "2020-03-04");
    assert_eq!(righe(&cartella.join("playlist/Mia.csv")).len(), 2, "il video non e' un brano");
    let pl = righe(&cartella.join("tidalapp_playlist.csv"));
    assert_eq!((pl.len(), pl[1][2].as_str()), (2, "true"), "la stessa playlist una volta sola, la strana saltata");
    *revocato.lock().unwrap() = true;
    assert!(copia(&a.id, &f, &|_| {}).unwrap_err().to_string().contains("collega di nuovo"));
    assert!(super::scollega(&a.id).unwrap());
}
