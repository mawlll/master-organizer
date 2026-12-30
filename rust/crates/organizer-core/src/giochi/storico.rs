// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le partite salvate su questo PC (League e Dota 2): un file per partita in `partite/` nella cartella dei dati, con
//! tutto il riepilogo. Dentro non ci sono nomi di giocatori. Niente esce dal PC se non verso il telefono abbinato.
//! Si tengono al massimo [`QUANTE`] partite e per [`GIORNI`] giorni.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::ambiente;
use crate::remoto::protocollo::{Riepilogo, VoceStorico};

pub const QUANTE: usize = 500;
pub const GIORNI: u64 = 90;
/// Quante voci stanno in una risposta al telefono.
pub const IN_ELENCO: usize = 200;
const TETTO: u64 = 256 * 1024;

pub fn cartella() -> PathBuf {
    ambiente::cartella_dati().join("partite")
}

/// «lol-1767111111111»: entra in un nome di file, quindi solo questa forma.
fn nome_buono(id: &str) -> bool {
    id.split_once('-').is_some_and(|(g, n)| matches!(g, "lol" | "dota2") && !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn adesso() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Scrive (o riscrive) la partita di quel riepilogo. Un guasto del disco non ferma niente.
pub fn salva(r: &Riepilogo) {
    let nome = format!("{}-{}", r.partita.gioco, r.id);
    if !nome_buono(&nome) {
        return;
    }
    let c = cartella();
    let f = c.join(format!("{nome}.json"));
    let Ok(byte) = serde_json::to_vec(r) else { return };
    if std::fs::read(&f).is_ok_and(|prima| prima == byte) {
        return;
    }
    let parziale = c.join(format!("{nome}.parziale"));
    let nuovo = !f.exists();
    if std::fs::create_dir_all(&c).is_ok() && std::fs::write(&parziale, byte).is_ok() && std::fs::rename(&parziale, &f).is_ok() && nuovo {
        pota();
    }
}

/// I nomi salvati, dal piu' recente (il numero e' l'ora d'inizio in millesimi).
fn nomi() -> Vec<(u64, String)> {
    let mut v: Vec<(u64, String)> = std::fs::read_dir(cartella())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|x| {
            let n = x.file_name().to_string_lossy().strip_suffix(".json")?.to_string();
            let quando = n.split_once('-')?.1.parse().ok()?;
            nome_buono(&n).then_some((quando, n))
        })
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}

/// Toglie le partite oltre il numero o l'eta' massima: solo i file scritti da qui.
fn pota() {
    let limite = adesso().saturating_sub(Duration::from_secs(GIORNI * 24 * 3600).as_secs()) * 1000;
    for (i, (quando, n)) in nomi().into_iter().enumerate() {
        if i >= QUANTE || quando < limite {
            let _ = std::fs::remove_file(cartella().join(format!("{n}.json")));
        }
    }
}

/// Una partita salvata.
pub fn leggi(nome: &str) -> Option<Riepilogo> {
    if !nome_buono(nome) {
        return None;
    }
    let f = cartella().join(format!("{nome}.json"));
    std::fs::metadata(&f).ok().filter(|m| m.is_file() && m.len() <= TETTO)?;
    serde_json::from_slice(&std::fs::read(f).ok()?).ok()
}

/// Toglie una partita salvata.
pub fn elimina(nome: &str) {
    if nome_buono(nome) {
        let _ = std::fs::remove_file(cartella().join(format!("{nome}.json")));
    }
}

/// I siti dove cercare una partita di Dota 2: (nome, indirizzo). Si aprono solo se lo chiede l'utente.
pub fn siti_dota(id: &str) -> Option<[(&'static str, String); 2]> {
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| [("Dotabuff", format!("https://www.dotabuff.com/matches/{id}")), ("OpenDota", format!("https://www.opendota.com/matches/{id}"))])
}

/// L'elenco, dal piu' recente.
pub fn elenco() -> Vec<VoceStorico> {
    nomi()
        .into_iter()
        .take(IN_ELENCO)
        .filter_map(|(quando, nome)| {
            let r = leggi(&nome)?;
            Some(VoceStorico {
                id: nome,
                gioco: r.partita.gioco.clone(),
                quando: (quando / 1000) as i64,
                personaggio: r.partita.personaggio.clone().unwrap_or_default(),
                esito: r.esito.clone(),
                durata: r.partita.orologio,
                kda: r.partita.kda,
                id_partita: r.partita.id_partita.clone().or_else(|| r.tabella.as_ref().and_then(|t| t.partita).map(|n| n.to_string())),
            })
        })
        .collect()
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;
    use crate::remoto::protocollo::Partita;

    fn r(id: u64) -> Riepilogo {
        let partita = Partita { gioco: "lol".into(), personaggio: Some("Zed".into()), ..Partita::default() };
        Riepilogo { id, esito: "vinta".into(), finale: true, partita: Box::new(partita), tabella: None }
    }

    #[test]
    fn si_salva_si_rilegge_e_si_pota() {
        let _p = Prova::nuova();
        let ora = adesso() * 1000;
        salva(&r(ora));
        salva(&r(ora - 1000));
        // una di quattro mesi fa se ne va
        salva(&r(ora - 120 * 24 * 3600 * 1000));
        let v = elenco();
        assert_eq!(v.iter().map(|x| x.id.clone()).collect::<Vec<_>>(), [format!("lol-{ora}"), format!("lol-{}", ora - 1000)]);
        assert_eq!((v[0].personaggio.as_str(), v[0].esito.as_str()), ("Zed", "vinta"));
        assert_eq!(leggi(&v[0].id), Some(r(ora)));
        assert!(leggi("../lol-1").is_none() && leggi("lol-../1").is_none());
        elimina(&v[1].id);
        assert_eq!(elenco().len(), 1);
        assert!(siti_dota("12/../x").is_none() && siti_dota("7").is_some());
    }
}
