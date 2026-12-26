// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! organizer-relay: il punto d'incontro fra il telefono e il PC per il Remoto di Organizer.
//!
//! Si ospita da se' (un server, una VM, un Raspberry Pi con una porta raggiungibile). Unisce un
//! collegamento del PC con uno del telefono e passa i byte: il contenuto e' cifrato da capo a capo
//! fra i due, il relay non lo legge. Non scrive registri e non salva niente.
//!
//! Uso: `organizer-relay [--ascolta 0.0.0.0:47475] [--solo numero-del-pc]... [--gb-al-giorno 100]`

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use organizer_core::base::Ferma;
use organizer_core::remoto::relay::{self, Regole};

const PREDEFINITO: &str = "0.0.0.0:47475";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut dove = PREDEFINITO.to_string();
    let mut regole = Regole::default();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ascolta" => match args.next() {
                Some(v) => dove = v,
                None => return uso(),
            },
            // un numero sbagliato non si salta: il relay resterebbe aperto a tutti, o chiuso a chi doveva entrare
            "--solo" => match args.next().as_deref().and_then(relay::numero_scritto) {
                Some(n) => regole.solo.push(n),
                None => return uso(),
            },
            "--gb-al-giorno" => match args.next().and_then(|x| x.parse::<u32>().ok()) {
                Some(gb) => regole.al_giorno = u64::from(gb) << 30,
                None => return uso(),
            },
            "--versione" | "--version" => {
                println!("organizer-relay {}", organizer_core::VERSIONE);
                return ExitCode::SUCCESS;
            }
            _ => return uso(),
        }
    }
    let Ok(indirizzo) = dove.parse::<SocketAddr>() else { return uso() };
    match relay::avvia_relay_con(indirizzo, regole, Ferma::nuovo()) {
        Ok(a) => println!("organizer-relay {} in ascolto su {a}", organizer_core::VERSIONE),
        Err(e) => {
            eprintln!("organizer-relay: non riesco ad ascoltare su {indirizzo}: {e}");
            return ExitCode::FAILURE;
        }
    }
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn uso() -> ExitCode {
    eprintln!("uso: organizer-relay [--ascolta indirizzo:porta] [--solo numero-del-pc]... [--gb-al-giorno N]");
    eprintln!("predefiniti: {PREDEFINITO}, tutti i PC, 100 GB al giorno per PC (0 = senza limite)");
    ExitCode::from(2)
}
