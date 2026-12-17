// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! organizer-relay: il punto d'incontro fra il telefono e il PC per il Remoto di Organizer.
//!
//! Si ospita da se' (un server, una VM, un Raspberry Pi con una porta raggiungibile). Unisce un
//! collegamento del PC con uno del telefono e passa i byte: il contenuto e' cifrato da capo a capo
//! fra i due, il relay non lo legge. Non scrive registri e non salva niente.
//!
//! Uso: `organizer-relay [--ascolta 0.0.0.0:47475]`

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use organizer_core::base::Ferma;
use organizer_core::remoto::relay;

const PREDEFINITO: &str = "0.0.0.0:47475";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut dove = PREDEFINITO.to_string();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ascolta" => match args.next() {
                Some(v) => dove = v,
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
    match relay::avvia_relay(indirizzo, Ferma::nuovo()) {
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
    eprintln!("uso: organizer-relay [--ascolta indirizzo:porta]   (predefinito {PREDEFINITO})");
    ExitCode::from(2)
}
