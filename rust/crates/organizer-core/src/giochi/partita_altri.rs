// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rocket League e StarCraft II, tutti e due solo su questo computer e letti quando il telefono chiede.
//! Rocket League: la «Stats API» di Psyonix, spenta finche' `PacketSendRate` e' 0; accesa manda oggetti JSON su TCP.
//! StarCraft II: il «Client API» di Blizzard, sempre acceso su 127.0.0.1:6119.
//! I nomi dei giocatori ci sono in tutte e due le risposte e non si prendono. Fatti sulla documentazione (quella di
//! Rocket League letta da copie di terzi), mai visti da una partita vera.

use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Partita, num, testo, vero, voce};
use crate::condiviso;

const PORTA_RL: u16 = 49123;
const SC2: &str = "http://127.0.0.1:6119/game";
const TEMPO: Duration = Duration::from_millis(1500);
const CORPO: usize = 512 * 1024;
/// Quanti messaggi al secondo: al telefono ne basta uno ogni tanto.
const RITMO: u32 = 2;

// --- Rocket League -----------------------------------------------------------------------------

pub fn rocket() -> Option<Partita> {
    let porta = crate::innesto!("giochi.rocket", u16).unwrap_or(PORTA_RL);
    let a = SocketAddr::from((Ipv4Addr::LOCALHOST, porta));
    let mut s = TcpStream::connect_timeout(&a, Duration::from_millis(500)).ok()?;
    let fine = Instant::now() + TEMPO;
    let mut letti = Vec::new();
    let mut pezzo = [0u8; 16 * 1024];
    while letti.len() < CORPO {
        let resta = fine.checked_duration_since(Instant::now()).filter(|x| !x.is_zero())?;
        s.set_read_timeout(Some(resta)).ok()?;
        let n = s.read(&mut pezzo).ok().filter(|n| *n > 0)?;
        letti.extend_from_slice(pezzo.get(..n)?);
        if let Some(p) = stato(&letti) {
            return Some(p);
        }
    }
    None
}

/// Il primo «UpdateState» intero fra gli oggetti arrivati uno dietro l'altro.
fn stato(letti: &[u8]) -> Option<Partita> {
    for v in serde_json::Deserializer::from_slice(letti).into_iter::<Value>() {
        let v = v.ok()?;
        if testo(&v, "/Event") != "UpdateState" {
            continue;
        }
        // «Data» puo' arrivare come oggetto o come testo con dentro l'oggetto
        let dati = match v.get("Data")? {
            Value::String(t) => serde_json::from_str(t).ok()?,
            x => x.clone(),
        };
        return Some(rl(&dati));
    }
    None
}

fn rl(v: &Value) -> Partita {
    let giocatori = v.pointer("/Players").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    // chi guarda la telecamera: giocando e' chi gioca
    // nei replay dei gol la telecamera guarda un altro
    let mira = (vero(v, "/Game/bHasTarget") && !vero(v, "/Game/bReplay")).then(|| num(v, "/Game/Target/Shortcut")).flatten();
    let mio = mira.and_then(|x| giocatori.iter().find(|g| num(g, "/Shortcut") == Some(x)));
    let mia = mio.and_then(|g| num(g, "/TeamNum"));
    let gol = |n: i64| {
        let squadre = v.pointer("/Game/Teams").and_then(Value::as_array)?;
        num(squadre.iter().find(|s| num(s, "/TeamNum") == Some(n))?, "/Score")
    };
    let suo = |campo: &str| mio.and_then(|g| num(g, campo));
    Partita {
        gioco: "rocketleague".into(),
        fase: if vero(v, "/Game/bHasWinner") { "finita" } else { "in_corso" }.into(),
        orologio: num(v, "/Game/TimeSeconds"),
        punti: mia.and_then(|m| Some([gol(m)?, gol(1 - m)?])),
        voci: [
            voce("gol", suo("/Goals")),
            voce("assist", suo("/Assists")),
            voce("parate", suo("/Saves")),
            voce("tiri", suo("/Shots")),
            voce("punteggio", suo("/Score")),
        ]
        .into_iter()
        .flatten()
        .collect(),
        ..Partita::default()
    }
}

/// I file che il gioco puo' leggere. Vince `TAStatsAPI.ini` (nei Documenti o nel gioco); `DefaultStatsAPI.ini` e' il
/// ripiego. Si toccano tutti quelli che ci sono.
fn file_ini(gioco: &Path) -> Vec<PathBuf> {
    let dentro = gioco.join("TAGame").join("Config");
    let mut f = vec![dentro.join("DefaultStatsAPI.ini"), dentro.join("TAStatsAPI.ini")];
    let casa = crate::ambiente::casa();
    for d in ["Documents", "OneDrive/Documents", "OneDrive/Documenti"] {
        f.push(casa.join(d).join("My Games/Rocket League/TAGame/Config/TAStatsAPI.ini"));
    }
    f.retain(|x| x.is_file());
    f
}

/// I file in cui lo zero l'abbiamo cambiato noi: solo quelli si rimettono.
fn nostri_file() -> PathBuf {
    crate::ambiente::cartella_dati().join("partita_rocket.json")
}

fn nostri() -> Vec<PathBuf> {
    std::fs::read_to_string(nostri_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn ricorda(f: &[PathBuf]) -> io::Result<()> {
    let n = nostri_file();
    if let Some(c) = n.parent() {
        std::fs::create_dir_all(c)?;
    }
    condiviso::scrivi(&n, &serde_json::to_string(f)?)
}

fn a_zero(f: &Path) -> bool {
    std::fs::read_to_string(f).is_ok_and(|t| {
        t.lines().filter_map(|r| r.split_once('=')).any(|(k, v)| {
            k.trim_start_matches('\u{feff}').trim() == "PacketSendRate" && v.trim().parse::<f32>().is_ok_and(|x| x == 0.0)
        })
    })
}

/// Cambia la riga `PacketSendRate` da `da` ad `a`. Torna il valore che c'e' dopo, e se lo ha scritto adesso.
fn riga(f: &Path, da: u32, a: u32) -> io::Result<(f32, bool)> {
    let t = std::fs::read_to_string(f)?;
    let (mut valore, mut cambiato) = (0.0, false);
    let nuovo: String = t
        .split_inclusive('\n')
        .map(|r| {
            let v = r.split_once('=').filter(|(k, _)| k.trim_start_matches('\u{feff}').trim() == "PacketSendRate").map(|(_, v)| v);
            let Some((scritto, x)) = v.and_then(|v| Some((v.trim(), v.trim().parse::<f32>().ok()?))) else { return r.to_string() };
            if x == da as f32 {
                (valore, cambiato) = (a as f32, true);
                r.replacen(scritto, &a.to_string(), 1)
            } else {
                valore = x;
                r.to_string()
            }
        })
        .collect();
    if cambiato {
        condiviso::scrivi(f, &nuovo)?;
    }
    Ok((valore, cambiato))
}

/// Accende la «Stats API» dove e' a zero. `true` = il gioco mandera'. Un file che non si scrive non ferma gli altri.
pub fn accendi_rocket(gioco: &Path) -> io::Result<bool> {
    let (mut acceso, mut guasto, mut miei) = (false, None, nostri());
    for f in file_ini(gioco) {
        // prima la nota, poi la scrittura: fermati a meta', si sa lo stesso cosa rimettere
        if !miei.contains(&f) && a_zero(&f) {
            miei.push(f.clone());
            if let Err(e) = ricorda(&miei) {
                miei.pop();
                guasto.get_or_insert(e);
                continue;
            }
        }
        match riga(&f, 0, RITMO) {
            Ok((valore, _)) => acceso |= valore > 0.0,
            Err(e) => _ = guasto.get_or_insert(e),
        }
    }
    guasto.map_or(Ok(acceso), Err)
}

/// Rimette a zero solo i file cambiati da noi; quelli che ora non si raggiungono restano in nota per la volta dopo.
pub fn spegni_rocket() -> io::Result<()> {
    let miei = nostri();
    if miei.is_empty() {
        return Ok(());
    }
    let mut guasto = None;
    let restano: Vec<PathBuf> = miei
        .into_iter()
        .filter(|f| match riga(f, RITMO, 0) {
            Ok(_) => false,
            Err(e) => {
                if f.parent().is_some_and(Path::is_dir) {
                    guasto.get_or_insert(e);
                }
                true
            }
        })
        .collect();
    ricorda(&restano)?;
    guasto.map_or(Ok(()), Err)
}

// --- StarCraft II ------------------------------------------------------------------------------

pub fn starcraft() -> Option<Partita> {
    let indirizzo = crate::innesto!("giochi.sc2", String).unwrap_or_else(|| SC2.to_string());
    let config = ureq::Agent::config_builder().max_redirects(0).proxy(None).timeout_global(Some(TEMPO)).build();
    let mut r = ureq::Agent::new_with_config(config).get(&indirizzo).call().ok()?;
    let corpo = r.body_mut().with_config().limit(CORPO as u64).read_to_vec().ok()?;
    sc2(&serde_json::from_slice(&corpo).ok()?)
}

fn sc2(v: &Value) -> Option<Partita> {
    let giocatori = v.pointer("/players")?.as_array().filter(|g| !g.is_empty())?;
    let razza = |g: &Value| match testo(g, "/race") {
        "Terr" => Some("Terran"),
        "Prot" => Some("Protoss"),
        "Zerg" => Some("Zerg"),
        "random" => Some("Random"),
        _ => None,
    };
    let razze: Vec<&str> = giocatori.iter().take(8).filter_map(razza).collect();
    let finita = giocatori.iter().any(|g| matches!(testo(g, "/result"), "Victory" | "Defeat" | "Tie"));
    Some(Partita {
        gioco: "sc2".into(),
        fase: if finita { "finita" } else { "in_corso" }.into(),
        orologio: num(v, "/displayTime"),
        personaggio: Some(razze.join(" – ")).filter(|x| !x.is_empty()),
        ..Partita::default()
    })
}
