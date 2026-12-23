// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di Spotify con uno Spotify finto (`rete.completa`): login, token, copia, errori.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::api::DormiFinto;
use super::*;
use crate::base::Ferma;
use crate::prova::Prova;
use crate::rete::{Completa, CompletaFinta, Richiesta};

/// Come si comporta lo Spotify finto.
#[derive(Default)]
struct Finto {
    /// il rinnovo da' un token di rinnovo nuovo
    ruota: bool,
    /// accesso revocato: il rinnovo risponde 400
    revocato: bool,
    /// lo snapshot delle playlist (cambiarlo = playlist cambiate)
    snap: String,
    /// la playlist p1 risponde 403
    nega_p1: bool,
    /// podcast, episodi, audiolibri, seguiti, piu' ascoltati e recenti rispondono 403
    nega_extra: bool,
    /// 429 con un'attesa di 3600 s sugli album
    lento: bool,
    /// quanti 500 dare ancora sui brani preferiti
    guasti: u32,
    /// la forma vecchia (`tracks`/`track`) invece di quella del 2026 (`items`/`item`)
    vecchia: bool,
    /// gli indirizzi chiamati (senza query)
    chiamate: Vec<String>,
    /// le scritture: (metodo, percorso con la query, corpo)
    scritture: Vec<(String, String, String)>,
}

fn r(codice: u16, v: Value) -> Result<Completa, crate::rete::ErroreRete> {
    Ok(Completa { codice, riprova_dopo: None, corpo: v.to_string().into_bytes() })
}

fn brano(n: u32) -> Value {
    json!({"uri": format!("spotify:track:t{n}"), "name": format!("Brano, {n}"), "type": "track",
           "artists": [{"uri": "spotify:artist:a1", "name": "Uno, Due"}],
           "album": {"uri": "spotify:album:b1", "name": "Album", "release_date": "2020",
                     "artists": [{"uri": "spotify:artist:a1", "name": "Uno"}], "images": [{"url": "https://i/x.jpg"}]},
           "disc_number": 1, "track_number": n, "duration_ms": 1000, "explicit": false, "popularity": 5,
           "external_ids": {"isrc": "IT0001"}})
}

fn rispondi(f: &mut Finto, q: &Richiesta) -> Result<Completa, crate::rete::ErroreRete> {
    let url = q.url.clone();
    let percorso = url.split('?').next().unwrap_or_default().to_string();
    f.chiamate.push(percorso.clone());
    if percorso == format!("{ACCOUNTS}/api/token") {
        let corpo = String::from_utf8(q.corpo.clone().unwrap_or_default()).unwrap();
        if corpo.contains("grant_type=authorization_code") {
            assert!(corpo.contains("code_verifier=") && corpo.contains("code=CODICE"), "{corpo}");
            return r(200, json!({"access_token": "AT-0", "refresh_token": "RT-segreto-0"}));
        }
        if f.revocato {
            return r(400, json!({"error": "invalid_grant", "error_description": "Refresh token revoked"}));
        }
        let mut v = json!({"access_token": "AT-segreto-1"});
        if f.ruota {
            v["refresh_token"] = json!("RT-segreto-ruotato");
        }
        return r(200, v);
    }
    let auth = q.valore("Authorization").unwrap_or_default().to_string();
    assert!(auth.starts_with("Bearer AT-"), "{auth}");
    let metodo = q.metodo.unwrap_or(if q.corpo.is_some() { "POST" } else { "GET" });
    if metodo != "GET" {
        let dopo = url.strip_prefix(API).unwrap_or(&url).to_string();
        let corpo = String::from_utf8(q.corpo.clone().unwrap_or_default()).unwrap();
        f.scritture.push((metodo.to_string(), dopo.clone(), corpo));
        if dopo == "me/playlists" {
            return r(201, json!({"id": format!("nuova{}", f.scritture.len())}));
        }
        return r(200, Value::Null);
    }
    let pagina = |voci: Vec<Value>| json!({"items": voci, "total": voci.len()});
    let (chiave_voce, chiave_pl) = if f.vecchia { ("track", "tracks") } else { ("item", "items") };
    let p = percorso.strip_prefix(API).unwrap_or(&percorso).to_string();
    let extra = ["me/shows", "me/episodes", "me/audiobooks", "me/following", "me/player/recently-played"];
    if f.nega_extra && (extra.contains(&p.as_str()) || p.starts_with("me/top/")) {
        return r(403, json!({"error": {"status": 403, "message": "Forbidden"}}));
    }
    match p.as_str() {
        "me" => r(200, json!({"id": "utente:1", "display_name": "Prova Uno"})),
        "me/playlists" => {
            let pl = |id: &str, nome: &str| {
                json!({"id": id, "name": nome, "uri": format!("spotify:playlist:{id}"), "snapshot_id": f.snap,
                       "owner": {"display_name": "Prova", "id": "utente:1"}, "description": "d", "public": true, "collaborative": false,
                       chiave_pl: {"href": format!("{API}playlists/{id}/{chiave_pl}"), "total": 2}})
            };
            r(200, pagina(vec![pl("p1", "Rock/Pop"), pl("p2", "con"), pl("p3", "rock pop")]))
        }
        "playlists/p1/items" | "playlists/p1/tracks" if f.nega_p1 => r(403, json!({"error": {"message": "no"}})),
        x if x.starts_with("playlists/") => {
            r(200, pagina(vec![json!({"added_at": "2026-01-01", chiave_voce: brano(1)}), json!({chiave_voce: null})]))
        }
        "me/tracks" => {
            if f.guasti > 0 {
                f.guasti -= 1;
                return r(502, json!({}));
            }
            r(200, pagina(vec![json!({"added_at": "2026-02-02", "track": brano(2)})]))
        }
        "me/albums" if f.lento => Ok(Completa { codice: 429, riprova_dopo: Some(3600), corpo: Vec::new() }),
        "me/albums" => r(200, pagina(vec![json!({"added_at": "x", "album": {"uri": "spotify:album:b1", "name": "A"}})])),
        "me/shows" => r(200, pagina(vec![json!({"added_at": "x", "show": {"uri": "spotify:show:s1", "name": "Pod"}})])),
        "me/episodes" => r(200, pagina(vec![json!({"added_at": "x", "episode": {"uri": "spotify:episode:e1", "name": "E"}})])),
        "me/audiobooks" => {
            r(200, pagina(vec![json!({"added_at": "x", "audiobook": {"uri": "spotify:audiobook:l1", "name": "L",
                                                                       "authors": [{"name": "Autore"}]}})]))
        }
        "me/following" => r(200, json!({"artists": {"items": [{"uri": "spotify:artist:a1", "name": "Uno", "genres": ["rock"],
                                                                 "followers": {"total": 7}}], "cursors": {"after": null}}})),
        "me/top/tracks" => r(200, json!({"items": [brano(3)]})),
        "me/top/artists" => r(200, json!({"items": [{"uri": "spotify:artist:a2", "name": "Due"}]})),
        "me/player/recently-played" => r(200, json!({"items": [{"track": brano(4), "played_at": "2026-12-19T10:00:00Z"}]})),
        _ => r(404, json!({"error": {"message": "sconosciuto"}})),
    }
}

/// Prova con lo Spotify finto, un profilo collegato e la destinazione nella cartella di prova.
fn prepara(f: Finto) -> (Prova, Arc<Mutex<Finto>>) {
    let p = Prova::nuova();
    let stato = Arc::new(Mutex::new(f));
    let s = stato.clone();
    let finta: CompletaFinta = Arc::new(move |q: &Richiesta| rispondi(&mut s.lock().unwrap(), q));
    p.innesta("rete.completa", finta);
    let dormi: DormiFinto = Arc::new(|_| {});
    p.innesta("spotify.dormi", dormi);
    let dest = p.t.join("copie").to_string_lossy().into_owned();
    modifica(|a| {
        a.client_id = "0123456789abcdef0123456789abcdef".into();
        a.destinazione = dest;
        a.profili.push(Profilo { id: "utente:1".into(), nome: "Prova Uno".into(), cartella: "prova_uno".into(), accesso: adesso(), ..Profilo::default() });
        Ok(())
    })
    .unwrap();
    chiavi::salva("utente:1", "RT-segreto-0").unwrap();
    (p, stato)
}

fn copia() -> Esito<copia::EsitoCopia> {
    copia::esegui("utente:1", &Ferma::default(), &|_| {})
}

fn ultimo(p: &Prova) -> std::path::PathBuf {
    p.t.join("copie").join("prova_uno").join("ultimo")
}

fn profilo() -> Profilo {
    carica().unwrap().profilo("utente:1").cloned().unwrap()
}

#[test]
fn cadenza_predefinita_e_correzioni() {
    assert_eq!(Cadenza::default(), Cadenza::Giornaliera);
    assert_eq!(Cadenza::Settimanale { giorno: 0 }.corretta(), Cadenza::Settimanale { giorno: 1 });
    assert_eq!(Cadenza::Settimanale { giorno: 9 }.corretta(), Cadenza::Settimanale { giorno: 7 });
    assert_eq!(Cadenza::OgniGiorni { giorni: 1 }.corretta(), Cadenza::Giornaliera);
    assert_eq!(Cadenza::OgniGiorni { giorni: 99 }.corretta(), Cadenza::OgniGiorni { giorni: GIORNI_MASSIMI });
    assert_eq!(Cadenza::Settimanale { giorno: 3 }.giorni_minimi(), 7);
    let c = Cadenza::Settimanale { giorno: 5 };
    let j = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<Cadenza>(&j).unwrap(), c);
}

#[test]
fn quando_tocca_la_copia() {
    let g = 86_400;
    let ora = 100 * g;
    // ogni giorno: un giro un po' prima dell'ora di ieri vale, uno dopo poche ore no
    assert!(Cadenza::Giornaliera.tocca(ora - g + 3600, ora, 1));
    assert!(!Cadenza::Giornaliera.tocca(ora - 3 * 3600, ora, 1));
    assert!(Cadenza::Giornaliera.tocca(0, ora, 1));
    // settimanale: solo il giorno giusto, ma una settimana saltata si recupera
    let s = Cadenza::Settimanale { giorno: 3 };
    assert!(s.tocca(ora - 2 * g, ora, 3));
    assert!(!s.tocca(ora - 2 * g, ora, 4));
    assert!(s.tocca(ora - 8 * g, ora, 4));
    // ogni 3 giorni
    let o = Cadenza::OgniGiorni { giorni: 3 };
    assert!(!o.tocca(ora - 2 * g, ora, 1));
    assert!(o.tocca(ora - 3 * g, ora, 1));
}

#[test]
fn permessi_solo_di_lettura() {
    assert!(PERMESSI.split_whitespace().all(|p| p.contains("read")), "{PERMESSI}");
    assert_eq!(PERMESSI.split_whitespace().count(), 6);
}

#[test]
fn client_id_solo_32_cifre_esadecimali() {
    assert_eq!(client_id_valido(" 7E057EFEC5504F42B9BA621E35F5574A ").as_deref(), Some("7e057efec5504f42b9ba621e35f5574a"));
    assert!(client_id_valido("spak_foKe5cMikdcsA3mMDu2h9tkQGjJnsGtc").is_none());
    assert!(client_id_valido("7e057efec5504f42b9ba621e35f5574").is_none());
    let _p = Prova::nuova();
    assert!(metti_client_id("segreto").is_err());
    metti_client_id("0123456789ABCDEF0123456789abcdef").unwrap();
    assert_eq!(carica().unwrap().client_id, "0123456789abcdef0123456789abcdef");
}

#[test]
fn pkce_come_la_rfc_7636() {
    assert_eq!(accesso::sfida("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    assert_eq!(accesso::per_prove::base64url(b"f"), "Zg");
    assert_eq!(accesso::per_prove::base64url(b"fo"), "Zm8");
    assert_eq!(accesso::per_prove::base64url(b"foo"), "Zm9v");
    assert_eq!(accesso::per_prove::decodifica("a%2Fb+c%zz"), "a/b c%zz");
}

#[test]
fn il_ritorno_dal_browser_si_controlla() {
    use accesso::per_prove::ritorno;
    let ok = "GET /?code=ABC&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n";
    assert_eq!(ritorno(ok, 5000, "s1"), Some(Ok("ABC".into())));
    // state falso, assente, host diverso (DNS rebinding), percorso o metodo diversi: ignorati
    assert_eq!(ritorno(ok, 5000, "s2"), None);
    assert_eq!(ritorno("GET /?code=ABC HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n", 5000, "s1"), None);
    assert_eq!(ritorno(&ok.replace("127.0.0.1:5000", "evil.example:5000"), 5000, "s1"), None);
    assert_eq!(ritorno(&ok.replace("127.0.0.1:5000", "localhost:5000"), 5000, "s1"), Some(Ok("ABC".into())), "Microsoft torna su localhost");
    assert_eq!(ritorno(&ok.replace("127.0.0.1:5000", "localhost:5001"), 5000, "s1"), None);
    assert_eq!(ritorno(&ok.replace("GET /?", "GET /x?"), 5000, "s1"), None);
    assert_eq!(ritorno(&ok.replace("GET", "POST"), 5000, "s1"), None);
    // annullato su Spotify
    assert_eq!(ritorno("GET /?error=access_denied&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n", 5000, "s1"), Some(Err(())));
}

/// Il browser finto: chiede l'indirizzo di ritorno con lo `state` giusto (o sbagliato prima).
fn browser(url: &str, sbaglia_prima: bool) {
    let ritorno = url.split("redirect_uri=").nth(1).unwrap().split('&').next().unwrap();
    let ritorno = accesso::per_prove::decodifica(ritorno);
    let stato = url.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let hostporta = ritorno.trim_start_matches("http://").trim_end_matches('/').to_string();
    std::thread::spawn(move || {
        let chiedi = |stato: &str| {
            let mut c = TcpStream::connect(&hostporta).unwrap();
            write!(c, "GET /?code=CODICE&state={stato} HTTP/1.1\r\nHost: {hostporta}\r\n\r\n").unwrap();
            let mut risposta = String::new();
            let _ = c.read_to_string(&mut risposta);
            risposta
        };
        if sbaglia_prima {
            assert!(chiedi("falso").starts_with("HTTP/1.1 404"));
        }
        let fine = chiedi(&stato);
        assert!(fine.starts_with("HTTP/1.1 200") && fine.contains("Content-Security-Policy"), "{fine}");
    });
}

#[test]
fn collega_un_profilo_dal_browser() {
    let (_p, _f) = prepara(Finto::default());
    scollega("utente:1").unwrap();
    assert!(carica().unwrap().profili.is_empty());
    let aperti = Mutex::new(Vec::new());
    let prof = collega(&Ferma::default(), None, &|url: &str| {
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"));
        assert!(url.contains("code_challenge_method=S256") && url.contains("show_dialog=true"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
        assert!(!url.contains("client_secret"));
        aperti.lock().unwrap().push(url.to_string());
        browser(url, true);
        Ok(())
    })
    .unwrap();
    assert_eq!(aperti.lock().unwrap().len(), 1);
    assert_eq!((prof.id.as_str(), prof.nome.as_str()), ("utente:1", "Prova Uno"));
    assert!(prof.cartella.starts_with("prova_uno_"));
    assert_eq!(chiavi::leggi("utente:1").unwrap().as_str(), "RT-segreto-0");
    // un secondo login dello stesso profilo tiene la cartella
    let di_nuovo = collega(&Ferma::default(), Some("utente:1"), &|url: &str| {
        browser(url, false);
        Ok(())
    })
    .unwrap();
    assert_eq!(di_nuovo.cartella, prof.cartella);
    assert_eq!(carica().unwrap().profili.len(), 1);
}

#[test]
fn login_fermato_e_senza_client_id() {
    let _p = Prova::nuova();
    let e = collega(&Ferma::default(), None, &|_| Ok(())).unwrap_err();
    assert!(e.to_string().contains("Client ID"), "{e}");
    metti_client_id("0123456789abcdef0123456789abcdef").unwrap();
    let ferma = Ferma::default();
    ferma.ferma();
    assert!(matches!(collega(&ferma, None, &|_| Ok(())), Err(Errore::Annullato)));
}

#[test]
fn copia_completa_nuova_forma_dell_api() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    let e = copia().unwrap();
    assert_eq!(e.playlist, 3);
    assert!(e.saltate.is_empty(), "{:?}", e.saltate);
    assert!(e.zip.is_file());
    let u = ultimo(&p);
    let mut nomi: Vec<String> = std::fs::read_dir(&u).unwrap().map(|x| x.unwrap().file_name().to_string_lossy().into_owned()).collect();
    nomi.sort();
    for atteso in ["liked.csv", "saved_albums.csv", "saved_shows.csv", "saved_episodes.csv", "saved_audiobooks.csv",
                   "followed_artists.csv", "top_tracks_long_term.csv", "top_artists_short_term.csv", "recently_played.csv",
                   "_elenco_playlist.csv", "_info.txt", "rock_pop.csv", "rock_pop (1).csv", "_con.csv"] {
        assert!(nomi.iter().any(|n| n == atteso), "manca {atteso} in {nomi:?}");
    }
    // brano nullo saltato, virgole nei nomi protette, intestazioni di Exportify
    let pl = std::fs::read_to_string(u.join("rock_pop.csv")).unwrap();
    assert_eq!(pl.lines().count(), 2, "{pl}");
    assert!(pl.starts_with("\"Track URI\",\"Track Name\""));
    assert!(pl.contains("\"Brano, 1\"") && pl.contains("\"Uno\\, Due\""), "{pl}");
    let recenti = std::fs::read_to_string(u.join("recently_played.csv")).unwrap();
    assert!(recenti.contains("\"Played At\"") && recenti.contains("2026-12-19T10:00:00Z"));
    let seguiti = std::fs::read_to_string(u.join("followed_artists.csv")).unwrap();
    assert!(seguiti.contains("\"rock\"") && seguiti.contains("\"7\""));
    let q = profilo();
    assert_eq!((q.numero, q.errore.as_str(), q.scaduto), (3, "", false));
    assert!(q.ultima_ok > 0 && q.playlist.len() == 3);
    // il token non c'e' in nessun file scritto, ne' nelle impostazioni, ne' nel Debug
    let impostazioni = std::fs::read_to_string(cartella().join("spotify.json")).unwrap();
    assert!(!impostazioni.contains("RT-segreto") && !impostazioni.contains("AT-segreto"));
    for n in &nomi {
        let d = std::fs::read(u.join(n)).unwrap();
        assert!(!String::from_utf8_lossy(&d).contains("segreto"), "{n}");
    }
    // il messaggio dice tutto quello che e' stato copiato, con gli stessi numeri dei file
    let righe = |n: &str| std::fs::read_to_string(u.join(n)).unwrap().lines().count() - 1;
    let brani: usize = ["rock_pop.csv", "rock_pop (1).csv", "_con.csv"].iter().map(|n| righe(n)).sum();
    assert_eq!(e.brani_in_playlist, brani);
    let parte = |cosa: &str| e.parti.iter().find(|(c, _)| c == cosa).map(|(_, n)| *n);
    assert_eq!(parte(&crate::lingua::t("brani preferiti")), Some(righe("liked.csv")));
    assert_eq!(parte(&crate::lingua::t("artisti seguiti")), Some(righe("followed_artists.csv")));
    assert_eq!(parte(&crate::lingua::t("ascolti recenti")), Some(righe("recently_played.csv")));
    let testo = e.riepilogo();
    assert!(testo.starts_with("3 ") && testo.contains(&format!("{brani} ")), "{testo}");
    assert!(!format!("{q:?} {e:?}").contains("segreto"));
    drop(f);
}

#[test]
fn forma_vecchia_dell_api() {
    let (p, _f) = prepara(Finto { snap: "s1".into(), vecchia: true, ..Finto::default() });
    copia().unwrap();
    let pl = std::fs::read_to_string(ultimo(&p).join("rock_pop.csv")).unwrap();
    assert!(pl.contains("spotify:track:t1"), "{pl}");
}

#[test]
fn playlist_non_cambiata_non_si_riscarica() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    copia().unwrap();
    let prima = std::fs::read(ultimo(&p).join("rock_pop.csv")).unwrap();
    f.lock().unwrap().chiamate.clear();
    std::thread::sleep(Duration::from_millis(1100)); // un nome di zip diverso
    copia().unwrap();
    let chiamate = f.lock().unwrap().chiamate.clone();
    assert!(!chiamate.iter().any(|c| c.contains("/playlists/p")), "{chiamate:?}");
    assert_eq!(std::fs::read(ultimo(&p).join("rock_pop.csv")).unwrap(), prima);
    // snapshot cambiato: si riscarica
    f.lock().unwrap().snap = "s2".into();
    f.lock().unwrap().chiamate.clear();
    copia().unwrap();
    assert!(f.lock().unwrap().chiamate.iter().any(|c| c.contains("/playlists/p1/")));
}

#[test]
fn playlist_negata_tiene_l_ultima_buona() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    copia().unwrap();
    {
        let mut g = f.lock().unwrap();
        g.nega_p1 = true;
        g.snap = "s2".into();
    }
    let e = copia().unwrap();
    assert_eq!(e.saltate, vec!["Rock/Pop".to_string()]);
    assert!(ultimo(&p).join("rock_pop.csv").is_file());
    // la volta dopo si riprova (snapshot dimenticato)
    assert_eq!(profilo().playlist.get("p1").map(|s| s.snap.as_str()), Some(""));
}

#[test]
fn parti_in_piu_negate_si_saltano() {
    let (p, _f) = prepara(Finto { snap: "s1".into(), nega_extra: true, ..Finto::default() });
    let e = copia().unwrap();
    for parte in ["podcast salvati", "episodi salvati", "audiolibri salvati", "artisti seguiti", "brani piu' ascoltati",
                  "artisti piu' ascoltati", "ascolti recenti"] {
        assert!(e.saltate.iter().any(|s| s == parte), "{parte}: {:?}", e.saltate);
    }
    assert_eq!(e.saltate.len(), 7);
    assert!(ultimo(&p).join("liked.csv").is_file());
    assert!(!ultimo(&p).join("saved_shows.csv").exists());
}

#[test]
fn guasti_passeggeri_si_ritentano_quelli_lunghi_annullano() {
    let (p, f) = prepara(Finto { snap: "s1".into(), guasti: 2, ..Finto::default() });
    copia().unwrap();
    // troppi 500: nessuna copia monca, niente zip nuovo, errore nel profilo
    let zip_prima = std::fs::read_dir(p.t.join("copie/prova_uno/storico")).unwrap().count();
    f.lock().unwrap().guasti = 10;
    std::thread::sleep(Duration::from_millis(1100));
    let e = copia().unwrap_err();
    assert!(e.to_string().contains("502"), "{e}");
    assert_eq!(std::fs::read_dir(p.t.join("copie/prova_uno/storico")).unwrap().count(), zip_prima);
    assert!(!profilo().errore.is_empty());
}

#[test]
fn attesa_lunga_rimanda_la_copia() {
    let (_p, _f) = prepara(Finto { snap: "s1".into(), lento: true, ..Finto::default() });
    let e = copia().unwrap_err();
    assert!(e.to_string().contains("rallentare"), "{e}");
    assert!(profilo().errore.contains("rallentare"));
}

#[test]
fn accesso_revocato_e_token_ruotato() {
    let (_p, f) = prepara(Finto { snap: "s1".into(), ruota: true, ..Finto::default() });
    copia().unwrap();
    assert_eq!(chiavi::leggi("utente:1").unwrap().as_str(), "RT-segreto-ruotato");
    f.lock().unwrap().revocato = true;
    let e = copia().unwrap_err();
    assert!(e.to_string().contains("scaduto o revocato"), "{e}");
    let q = profilo();
    assert!(q.scaduto && q.in_scadenza(adesso()));
    assert!(!q.errore.contains("segreto"));
}

#[test]
fn due_copie_insieme_no() {
    let (_p, _f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    std::fs::create_dir_all(cartella()).unwrap();
    let preso = crate::backup::Blocco::prendi_nome(&cartella(), &format!("{}.lock", impronta("utente:1"))).unwrap();
    assert!(preso.is_some());
    let e = copia().unwrap_err();
    assert!(e.to_string().contains("gia' in corso"), "{e}");
    drop(preso);
    copia().unwrap();
}

#[test]
fn storico_potato_mai_l_ultimo() {
    let (p, _f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    modifica(|a| {
        a.giorni_storico = 0;
        Ok(())
    })
    .unwrap();
    copia().unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let e = copia().unwrap();
    let storico: Vec<_> = std::fs::read_dir(p.t.join("copie/prova_uno/storico")).unwrap().map(|x| x.unwrap().path()).collect();
    assert_eq!(storico, vec![e.zip]);
}

#[test]
fn nomi_di_file_sicuri() {
    let mut usati = std::collections::HashSet::new();
    assert_eq!(copia::nome_file("A/B: c", &mut usati, ".csv"), "a_b_c.csv");
    assert_eq!(copia::nome_file("a b c", &mut usati, ".csv"), "a_b_c (1).csv");
    assert_eq!(copia::nome_file("COM1", &mut usati, ".csv"), "_com1.csv");
    assert_eq!(copia::nome_file("...", &mut usati, ".csv"), "_.csv");
    assert_eq!(copia::nome_file("", &mut usati, ".csv"), "_ (1).csv");
    assert!(copia::nome_file(&"x".repeat(300), &mut usati, ".csv").len() <= 84);
}

#[test]
fn chiavi_cifrate_e_illeggibili_in_chiaro() {
    let _p = Prova::nuova();
    chiavi::salva("u", "token-in-chiaro-123").unwrap();
    assert_eq!(chiavi::leggi("u").unwrap().as_str(), "token-in-chiaro-123");
    let f = std::fs::read_dir(cartella().join("chiavi")).unwrap().next().unwrap().unwrap().path();
    let dati = std::fs::read(&f).unwrap();
    if cfg!(windows) {
        assert!(!String::from_utf8_lossy(&dati).contains("token-in-chiaro"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // file rovinato = login da rifare, mai un errore strano
    std::fs::write(&f, b"Xrotto").unwrap();
    assert!(chiavi::leggi("u").unwrap_err().to_string().contains("collega di nuovo"));
    chiavi::togli("u").unwrap();
    chiavi::togli("u").unwrap();
    assert!(!chiavi::presente("u"));
}

#[test]
fn impostazioni_rovinate_non_si_sovrascrivono() {
    let _p = Prova::nuova();
    std::fs::create_dir_all(cartella()).unwrap();
    std::fs::write(cartella().join("spotify.json"), "{rotto").unwrap();
    assert!(carica().is_err());
    assert!(metti_client_id("0123456789abcdef0123456789abcdef").is_err());
    assert_eq!(std::fs::read_to_string(cartella().join("spotify.json")).unwrap(), "{rotto");
}

#[test]
fn dieci_profili_su_due_app() {
    let _p = Prova::nuova();
    let (uno, due) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
    metti_client_id(uno).unwrap();
    assert!(metti_client_id_n(2, uno).is_err(), "lo stesso Client ID due volte");
    modifica(|a| {
        for i in 0..5 {
            a.profili.push(Profilo { id: format!("u{i}"), ..Profilo::default() });
        }
        Ok(())
    })
    .unwrap();
    // la prima app e' piena: senza il secondo Client ID niente sesto profilo
    assert_eq!(carica().unwrap().app_libera(), None);
    let e = collega(&Ferma::default(), None, &|_| Ok(())).unwrap_err();
    assert!(e.to_string().contains("secondo Client ID"), "{e}");
    metti_client_id_n(2, due).unwrap();
    assert_eq!(carica().unwrap().app_libera().as_deref(), Some(due));
    modifica(|a| {
        for i in 5..10 {
            a.profili.push(Profilo { id: format!("u{i}"), client_id: due.into(), ..Profilo::default() });
        }
        Ok(())
    })
    .unwrap();
    let a = carica().unwrap();
    assert_eq!((a.su_app(uno), a.su_app(due), a.app_libera()), (5, 5, None));
    assert_eq!(a.client_id_di(a.profilo("u7").unwrap()), due);
    assert_eq!(a.client_id_di(a.profilo("u1").unwrap()), uno);
    let e = collega(&Ferma::default(), None, &|_| Ok(())).unwrap_err();
    assert!(e.to_string().contains("10 profili"), "{e}");
    // un Client ID con profili collegati non si cambia ne' si toglie
    assert!(metti_client_id_n(2, "").is_err());
    assert!(metti_client_id("00000000000000000000000000000000").is_err());
    // un profilo sconosciuto non si ricollega
    assert!(collega(&Ferma::default(), Some("nessuno"), &|_| Ok(())).is_err());
}

#[test]
fn ricollegare_con_un_altro_account_si_rifiuta() {
    let (_p, _f) = prepara(Finto::default());
    modifica(|a| {
        a.profili[0].id = "altro".into();
        Ok(())
    })
    .unwrap();
    let e = collega(&Ferma::default(), Some("altro"), &|url: &str| {
        browser(url, false);
        Ok(())
    })
    .unwrap_err();
    assert!(e.to_string().contains("altro account"), "{e}");
    // il token di «utente:1» non e' stato salvato per sbaglio come nuovo profilo
    assert_eq!(carica().unwrap().profili.len(), 1);
}

/// Il sistema che non toglie l'attivita' vecchia: il profilo tiene quella, mai due copie automatiche
/// e mai una che gira senza risultare.
#[test]
fn pianificazione_che_il_sistema_non_toglie() {
    let (p, _) = prepara(Finto::default());
    p.sistema(crate::ambiente::Sistema::Windows);
    p.innesta("pianifica.avvio", vec!["organizer.exe".to_string()]);
    let rifiuta = Arc::new(Mutex::new(false));
    let r = rifiuta.clone();
    // l'attivita' rifiutata e' solo la prima creata: quella nuova si toglie
    let prima = Arc::new(Mutex::new(String::new()));
    let q = prima.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |cmd: &[String], _: &crate::processo::Opzioni| {
            let sua = !q.lock().unwrap().is_empty() && cmd.iter().any(|c| c.contains(q.lock().unwrap().as_str()));
            let riuscito = match cmd[1].as_str() {
                "/Delete" => !(sua && *r.lock().unwrap()),
                "/Query" => sua,
                _ => true,
            };
            Ok(crate::processo::Uscita { codice: Some(i32::from(!riuscito)), out: String::new(), err: "Accesso negato.".into() })
        }) as crate::processo::EseguiFinto,
    );
    let id = profilo().id;
    let job = pianifica(&id, "03:00", Cadenza::default()).unwrap();
    *prima.lock().unwrap() = job.id.clone();
    *rifiuta.lock().unwrap() = true;
    assert!(togli_pianificazione(&id).is_err());
    assert_eq!(profilo().job, job.id);
    assert!(pianifica(&id, "05:00", Cadenza::default()).is_err());
    assert_eq!(profilo().job, job.id);
    let elenco: Vec<_> = crate::pianifica::carica().into_iter().map(|j| j.id).collect();
    assert_eq!(elenco, std::slice::from_ref(&job.id), "quella nuova non resta");
    *rifiuta.lock().unwrap() = false;
    assert!(togli_pianificazione(&id).unwrap());
    assert!(profilo().job.is_empty() && crate::pianifica::carica().is_empty());

    // scollegare col sistema che rifiuta: il login va via, la pianificazione resta e lo si dice; chi
    // ricollega lo stesso account non se ne ritrova due
    let job = pianifica(&id, "03:00", Cadenza::default()).unwrap();
    *prima.lock().unwrap() = job.id.clone();
    *rifiuta.lock().unwrap() = true;
    let p1 = profilo();
    let e = scollega(&id).unwrap_err().to_string();
    assert!(e.starts_with(&t("Pianifica")), "{e}");
    assert!(carica().unwrap().profilo(&id).is_none());
    assert_eq!(crate::pianifica::carica().len(), 1);
    modifica(|a| {
        a.profili.push(Profilo { job: String::new(), ..p1 });
        Ok(())
    })
    .unwrap();
    assert!(pianifica(&id, "20:00", Cadenza::default()).is_err());
    assert_eq!(profilo().job, job.id, "risulta quella che gira davvero");
    *rifiuta.lock().unwrap() = false;
    let nuova = pianifica(&id, "20:00", Cadenza::default()).unwrap();
    let elenco: Vec<_> = crate::pianifica::carica().into_iter().map(|j| j.id).collect();
    assert_eq!(elenco, [nuova.id]);
}

#[test]
fn impronta_per_la_riga_di_comando() {
    let (_p, _f) = prepara(Finto::default());
    let imp = impronta("utente:1");
    assert_eq!(imp.len(), 24);
    assert_eq!(per_impronta(&imp).map(|p| p.id), Some("utente:1".to_string()));
    assert!(per_impronta("000000000000000000000000").is_none());
}


/// Una copia di prova da importare: brani (uno gia' presente, uno locale, uno storpiato), album,
/// artisti, podcast vuoti, tre playlist (una propria con la gemella, una nuova, una di altri).
fn copia_da_importare(p: &Prova) -> std::path::PathBuf {
    use copia::fai_csv;
    let d = p.t.join("da_importare");
    std::fs::create_dir_all(&d).unwrap();
    let righe = |v: &[&[&str]]| v.iter().map(|r| r.iter().map(|x| x.to_string()).collect()).collect::<Vec<Vec<String>>>();
    let scrivi = |n: &str, col: &[&str], v: &[&[&str]]| std::fs::write(d.join(n), fai_csv(col, &righe(v))).unwrap();
    // nella copia i piu' recenti vengono prima
    scrivi("liked.csv", &["Track URI", "Track Name"], &[&["spotify:track:t1", "Uno, \"due\""], &["spotify:track:t2", "x"],
        &["spotify:local:a:b:c:1", "locale"], &["spotify:track:t1&x=1", "storpiato"]]);
    scrivi("saved_albums.csv", &["Album URI"], &[&["spotify:album:b1"], &["spotify:album:b9"]]);
    scrivi("followed_artists.csv", &["Artist URI"], &[&["spotify:artist:a5"], &["spotify:artist:a1"]]);
    scrivi("saved_shows.csv", &["Show URI"], &[]);
    scrivi("rock.csv", &["Track URI"], &[&["spotify:track:t1"], &["spotify:track:t7"]]);
    scrivi("nuova.csv", &["Track URI"], &[&["spotify:track:t8"]]);
    scrivi("_elenco_playlist.csv", &["File", "Name", "URI", "Owner", "Description", "Public", "Collaborative", "Tracks", "Own"], &[
        &["rock.csv", "Rock/Pop", "spotify:playlist:p1", "Prova", "", "true", "false", "2", "true"],
        &["nuova.csv", "Nuova", "spotify:playlist:vecchia", "Prova", "riga\nnuova", "true", "false", "1", "true"],
        &["", "Altrui", "spotify:playlist:zz9", "Altro", "", "true", "false", "9", "false"],
    ]);
    d
}

fn importa(d: &std::path::Path, modo: importa::Modo) -> Esito<importa::Preparato> {
    importa::prepara(d, "utente:1", modo, &Ferma::default(), &|url: &str| {
        assert!(url.contains("user-library-modify") && url.contains("playlist-modify-private"), "{url}");
        browser(url, false);
        Ok(())
    }, &|_| {})
}

#[test]
fn csv_e_uri_della_copia() {
    let p = Prova::nuova();
    let d = copia_da_importare(&p);
    let c = importa::leggi_copia(&d).unwrap();
    // dal piu' vecchio, solo URI buoni, niente locali ne' storpiati
    assert_eq!(c.libreria["brani"], vec!["spotify:track:t2".to_string(), "spotify:track:t1".into()]);
    assert_eq!(c.libreria["podcast"], Vec::<String>::new());
    assert!(!c.libreria.contains_key("episodi"), "file assente = parte non toccata");
    assert_eq!(c.playlist.len(), 3);
    assert_eq!(c.playlist[1].descrizione, "riganuova", "niente a capo nella descrizione");
    assert!(c.playlist[0].propria && !c.playlist[2].propria);
    // anche da uno zip, e una cartella qualsiasi si rifiuta
    let z = p.t.join("copia.zip");
    let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
    for f in std::fs::read_dir(&d).unwrap().flatten() {
        w.start_file(f.file_name().to_string_lossy(), zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&std::fs::read(f.path()).unwrap()).unwrap();
    }
    w.finish().unwrap();
    assert_eq!(importa::leggi_copia(&z).unwrap(), c);
    assert!(importa::leggi_copia(&p.t).is_err());
}

#[test]
fn import_mantieni_aggiunge_solo_quello_che_manca() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    let d = copia_da_importare(&p);
    let prep = importa(&d, importa::Modo::Mantieni).unwrap();
    let r = prep.piano.riassunto();
    assert_eq!(r.aggiungi["brani"], 1, "{r:?}"); // t2 c'e' gia'
    assert_eq!(r.aggiungi["album"], 1);
    assert_eq!(r.aggiungi["artisti"], 1);
    assert!(r.togli.is_empty());
    assert_eq!((r.playlist_nuove, r.playlist_completate, r.playlist_seguite), (1, 1, 1));
    assert!(f.lock().unwrap().scritture.is_empty(), "l'anteprima non scrive");
    // il token di scrittura non si e' salvato al posto di quello del profilo
    assert_eq!(chiavi::leggi("utente:1").unwrap().as_str(), "RT-segreto-0");
    let e = importa::applica(prep, &Ferma::default(), &|_| {}).unwrap();
    assert_eq!((e.aggiunti, e.tolti, e.playlist_create, e.playlist_seguite), (3, 0, 1, 1));
    assert_eq!(e.brani_in_playlist, 2); // t8 nella nuova, t7 nella gemella
    let w = f.lock().unwrap().scritture.clone();
    assert!(w.iter().all(|(m, _, _)| m != "DELETE"), "{w:?}");
    let messi: Vec<&str> = w.iter().filter(|x| x.0 == "PUT").map(|x| x.1.as_str()).collect();
    assert!(messi.contains(&"me/library?uris=spotify%3Atrack%3At1"), "{messi:?}");
    assert!(messi.contains(&"me/library?uris=spotify%3Aplaylist%3Azz9"), "{messi:?}");
    assert!(!w.iter().any(|x| x.1.contains("local") || x.1.contains("x%3D1")));
    let nuova = w.iter().find(|x| x.1 == "me/playlists").unwrap();
    assert!(nuova.2.contains("\"name\":\"Nuova\"") && nuova.2.contains("\"public\":false"), "{}", nuova.2);
    assert!(w.iter().any(|x| x.1 == "playlists/p1/items" && x.2.contains("t7") && !x.2.contains("t1")), "{w:?}");
}

#[test]
fn import_sostituisci_copia_prima_e_toglie_il_resto() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    let d = copia_da_importare(&p);
    assert_eq!(profilo().ultima_ok, 0);
    let prep = importa(&d, importa::Modo::Sostituisci).unwrap();
    assert!(profilo().ultima_ok > 0, "prima la copia della destinazione");
    let r = prep.piano.riassunto();
    assert_eq!(r.togli["podcast"], 1, "{r:?}"); // s1 non e' nella copia
    assert_eq!(r.togli["brani"], 0);
    assert!(!r.togli.contains_key("episodi"), "file assente = non si tocca");
    assert_eq!(r.playlist_non_piu_seguite, vec!["con".to_string(), "rock pop".into()]);
    let e = importa::applica(prep, &Ferma::default(), &|_| {}).unwrap();
    assert_eq!((e.tolti, e.playlist_non_piu_seguite), (1, 2));
    let w = f.lock().unwrap().scritture.clone();
    let primo_put = w.iter().position(|x| x.0 == "PUT").unwrap();
    assert!(w.iter().take(primo_put).all(|x| x.0 == "DELETE"), "prima si toglie: {w:?}");
    assert!(w.iter().any(|x| x.0 == "DELETE" && x.1 == "me/library?uris=spotify%3Ashow%3As1"));
}

#[test]
fn import_sostituisci_senza_copia_non_parte() {
    let (p, f) = prepara(Finto { snap: "s1".into(), revocato: true, ..Finto::default() });
    let d = copia_da_importare(&p);
    let e = importa(&d, importa::Modo::Sostituisci).unwrap_err();
    assert!(e.to_string().contains("niente import"), "{e}");
    assert!(f.lock().unwrap().scritture.is_empty());
}

#[test]
fn import_su_un_altro_account_si_rifiuta() {
    let (p, f) = prepara(Finto { snap: "s1".into(), ..Finto::default() });
    modifica(|a| {
        a.profili[0].id = "qualcun_altro".into();
        Ok(())
    })
    .unwrap();
    let d = copia_da_importare(&p);
    let e = importa::prepara(&d, "qualcun_altro", importa::Modo::Mantieni, &Ferma::default(), &|url: &str| {
        browser(url, false);
        Ok(())
    }, &|_| {})
    .unwrap_err();
    assert!(e.to_string().contains("altro account"), "{e}");
    assert!(f.lock().unwrap().scritture.is_empty());
}
