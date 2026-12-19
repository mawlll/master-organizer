// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Deezer dall'API pubblica `api.deezer.com`, senza login: brani, album e artisti preferiti e
//! playlist di un profilo PUBBLICO, dato il suo indirizzo o il suo numero.
//!
//! Sta fra i servizi «non ufficiali» perche' Deezer non fa piu' creare app con login (niente
//! accesso ai dati privati): si legge solo quello che il profilo mostra a tutti. Nessuna
//! password, nessun cookie, nessun token: di un profilo privato non esce niente.
//! Limite del servizio: 50 richieste ogni 5 secondi (errore 4): si aspetta e si riprova.

use std::collections::HashSet;
use std::time::Duration;

use serde_json::Value;

use super::{Account, EsitoCopia, Servizio};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{Richiesta, Rimandi};
use crate::spotify::copia::fai_csv;

pub const API: &str = "https://api.deezer.com";
const LIMITE: usize = 100;
/// Pagine al massimo per elenco (100 voci l'una).
const PAGINE: usize = 500;
const PLAYLIST_MASSIME: usize = 1_000;
const TETTO: usize = 4 * 1024 * 1024;

const COL_BRANI: [&str; 7] = ["Titolo", "Artista", "Album", "Durata", "Aggiunto", "Indirizzo", "Id"];
const COL_ALBUM: [&str; 7] = ["Titolo", "Artista", "Brani", "Uscita", "Aggiunto", "Indirizzo", "Id"];
const COL_ARTISTI: [&str; 4] = ["Nome", "Aggiunto", "Indirizzo", "Id"];
const COL_PLAYLIST: [&str; 6] = ["Nome", "Brani", "Pubblica", "Propria", "File", "Id"];

/// Il numero del profilo da quello che scrive l'utente: il numero, oppure l'indirizzo
/// `https://www.deezer.com/it/profile/123` (anche con altro dopo).
pub fn numero_profilo(testo: &str) -> Esito<String> {
    let s = testo.trim();
    let numero = match s.find("/profile/") {
        Some(i) => s[i + "/profile/".len()..].chars().take_while(char::is_ascii_digit).collect::<String>(),
        None => s.to_string(),
    };
    if numero.is_empty() || numero.len() > 20 || !numero.chars().all(|c| c.is_ascii_digit()) {
        return Err(Errore::valore(t("Profilo Deezer non valido: incolla l'indirizzo del profilo, per esempio https://www.deezer.com/it/profile/123456")));
    }
    Ok(numero)
}

/// Una chiamata: Deezer risponde 200 anche per gli errori, con `error` dentro.
fn chiedi(percorso: &str, ferma: &Ferma) -> Esito<Value> {
    for _ in 0..6 {
        let r = Richiesta::get(&format!("{API}{percorso}")).intestazione("Accept", "application/json").tetto(TETTO).rimandi(Rimandi::Nessuno);
        let v = match super::chiama(&r, "Deezer", ferma)? {
            (200, v) => v,
            (c, _) => return Err(Errore::valore(tf("Deezer ha risposto {0}.", &[&c]))),
        };
        match v.pointer("/error/code").and_then(Value::as_i64) {
            None => return Ok(v),
            // troppe richieste: la finestra e' di 5 secondi
            Some(4) => super::dormi(Duration::from_secs(5)),
            Some(800) => return Err(Errore::valore(t("Deezer non trova questo profilo: controlla l'indirizzo."))),
            Some(c) => return Err(Errore::valore(tf("Deezer ha risposto con l'errore {0}.", &[&c]))),
        }
    }
    Err(Errore::valore(t("Deezer chiede di rallentare: riprova fra qualche minuto.")))
}

/// Tutte le pagine di un elenco.
fn tutte(percorso: &str, ferma: &Ferma) -> Esito<Vec<Value>> {
    let mut voci = Vec::new();
    for pagina in 0..PAGINE {
        let v = chiedi(&format!("{percorso}?index={}&limit={LIMITE}", pagina * LIMITE), ferma)?;
        let elenco = v.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = elenco.len();
        voci.extend(elenco);
        // una pagina corta non e' la fine: lo dice solo `next` che manca (o una pagina vuota)
        if n == 0 || v.get("next").is_none() {
            break;
        }
    }
    Ok(voci)
}

fn testo(v: &Value, p: &str) -> String {
    match v.pointer(p) {
        Some(Value::String(s)) => crate::esporta::cella(&s.chars().filter(|c| !c.is_control()).collect::<String>()),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// `time_add` (secondi unix) come data; vuoto se manca.
fn quando(v: &Value) -> String {
    v.get("time_add").and_then(Value::as_i64).filter(|n| *n > 0).map(crate::spotify::data).unwrap_or_default()
}

/// Un indirizzo di deezer.com cosi' com'e'; qualunque altra cosa non si scrive nel CSV.
fn indirizzo(v: &Value) -> String {
    let u = testo(v, "/link");
    if u.starts_with("https://www.deezer.com/") { u } else { String::new() }
}

fn riga_brano(v: &Value) -> Vec<String> {
    vec![testo(v, "/title"), testo(v, "/artist/name"), testo(v, "/album/title"), testo(v, "/duration"), quando(v), indirizzo(v), testo(v, "/id")]
}

/// Collega un profilo pubblico: nessun login, si ricorda solo il numero e il nome.
pub fn collega(profilo: &str, ferma: &Ferma) -> Esito<Account> {
    let numero = numero_profilo(profilo)?;
    let u = chiedi(&format!("/user/{numero}"), ferma)?;
    let nome: String = testo(&u, "/name").chars().take(80).collect();
    if u.get("id").is_none() {
        return Err(Errore::valore(t("Deezer non trova questo profilo: controlla l'indirizzo.")));
    }
    let a = Account {
        id: format!("deezer|{numero}"),
        servizio: Servizio::Deezer,
        nome: if nome.trim().is_empty() { numero.clone() } else { nome },
        indirizzo: format!("https://www.deezer.com/profile/{numero}"),
        utente: numero,
        ultima_ok: 0,
        errore: String::new(),
    };
    super::metti_account(a.clone())?;
    Ok(a)
}

/// Una parte della copia: file, pezzo dell'indirizzo, colonne, come si fa una riga.
pub(crate) type Parte = (&'static str, &'static str, &'static [&'static str], fn(&Value) -> Vec<String>);

/// Copia quello che il profilo mostra a tutti.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoCopia> {
    let a = super::account_di(id, Servizio::Deezer)?;
    super::con_esito(&a, || {
        let numero = numero_profilo(&a.utente)?;
        let mut file: Vec<(String, Vec<u8>)> = Vec::new();
        let mut esito = EsitoCopia::default();
        let parti: [Parte; 3] = [
            ("deezer_brani.csv", "tracks", &COL_BRANI, riga_brano),
            ("deezer_album.csv", "albums", &COL_ALBUM, |v| {
                vec![testo(v, "/title"), testo(v, "/artist/name"), testo(v, "/nb_tracks"), testo(v, "/release_date"), quando(v), indirizzo(v), testo(v, "/id")]
            }),
            ("deezer_artisti.csv", "artists", &COL_ARTISTI, |v| vec![testo(v, "/name"), quando(v), indirizzo(v), testo(v, "/id")]),
        ];
        for (nome, cosa, colonne, riga) in parti {
            avanza(nome);
            match tutte(&format!("/user/{numero}/{cosa}"), ferma) {
                Ok(voci) => {
                    let righe: Vec<Vec<String>> = voci.iter().map(riga).collect();
                    esito.parti.push((nome.to_string(), righe.len()));
                    file.push((nome.to_string(), fai_csv(colonne, &righe)));
                }
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                // profilo privato o parte nascosta: le altre si copiano lo stesso
                Err(_) => esito.saltate.push(cosa.to_string()),
            }
        }
        avanza("playlist");
        let playlist = match tutte(&format!("/user/{numero}/playlists"), ferma) {
            Ok(v) => v,
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(_) => {
                esito.saltate.push("playlists".to_string());
                Vec::new()
            }
        };
        let (mut usati, mut righe_pl) = (HashSet::new(), Vec::new());
        for p in playlist.iter().take(PLAYLIST_MASSIME) {
            let pid = testo(p, "/id");
            if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let nome = testo(p, "/title");
            avanza(&nome);
            let brani = match tutte(&format!("/playlist/{pid}/tracks"), ferma) {
                Ok(v) => v,
                Err(Errore::Annullato) => return Err(Errore::Annullato),
                Err(_) => {
                    esito.saltate.push(nome.clone());
                    continue;
                }
            };
            let f = super::nome_playlist(&nome, &mut usati);
            let righe: Vec<Vec<String>> = brani.iter().map(riga_brano).collect();
            let propria = testo(p, "/creator/id") == numero;
            righe_pl.push(vec![nome, righe.len().to_string(), testo(p, "/public"), propria.to_string(), f.clone(), pid]);
            file.push((f, fai_csv(&COL_BRANI, &righe)));
        }
        esito.parti.push(("deezer_playlist.csv".to_string(), righe_pl.len()));
        file.push(("deezer_playlist.csv".to_string(), fai_csv(&COL_PLAYLIST, &righe_pl)));
        esito.zip = super::salva_copia(&super::cartella_account(&a)?, &file)?;
        Ok(esito)
    })
}
