// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Organizer, il nucleo: le stesse funzioni dei moduli Python di `strumenti/core`, con le stesse
//! regole (anteprima prima di tutto, cancellare = Cestino, mai sovrascrivere, tutto annullabile
//! dal Registro, collegamenti mai seguiti, nomi «storti» mai toccati).
//!
//! Un modulo = un feature di Cargo con lo stesso nome (vedi Cargo.toml); `tutto` li accende tutti.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod admin;
pub mod ambiente;
pub mod base;
pub mod lingua;
pub mod nuvola;
pub mod processo;
pub mod scorciatoie;
pub mod clic;
pub mod condiviso;
pub mod notifica;
pub mod energia;
pub mod suono;
#[cfg(any(test, feature = "prova"))]
pub mod prova;

pub use base::{Avanzamento, Errore, Esito, Ferma};
pub use lingua::{t, tf, tn};

/// La versione del programma («0.13.0»).
pub const VERSIONE: &str = env!("CARGO_PKG_VERSION");

/// Gli indirizzi per le donazioni (owner 13/12/2026): (moneta, rete, indirizzo). Stanno solo qui:
/// li mostrano le Impostazioni e la pagina del sito. Ogni indirizzo ha le sue cifre di controllo
/// verificate: cambiarne uno vuol dire riverificarlo, un invio sbagliato non torna indietro.
pub const DONAZIONI: [(&str, &str, &str); 6] = [
    ("BTC", "Bitcoin", "bc1qrkxfcjq8a52cx2r67dqn78h7aqplkck7d97h7u"),
    ("LTC", "Litecoin", "LXk8d59ZbTCGkxjxQUcgxXduWCDfMtv2oV"),
    ("SOL", "Solana", "3SsDFep7oLtXsypTPuxeQbFPdPFpnscNXZPKM68A9zyD"),
    ("TON", "TON", "UQCGWGg4dIupzmgc-L8TSFRryUdmZQu0jsAHN1lok8e0zmtO"),
    ("ETH", "Ethereum (ERC-20)", "0xf9EA73b8CA7A83f0EF9c158A91eF87658427cAb4"),
    ("USDT", "Ethereum (ERC-20)", "0xf9EA73b8CA7A83f0EF9c158A91eF87658427cAb4"),
];

// --- fondamenta ---
#[cfg(feature = "esporta")]
pub mod esporta;
#[cfg(feature = "impostazioni")]
pub mod impostazioni;
#[cfg(feature = "rete")]
pub mod rete;
#[cfg(feature = "rete")]
pub mod segnala;
#[cfg(feature = "sicuro")]
pub mod ripristino;
#[cfg(feature = "sicuro")]
pub mod sicuro;
#[cfg(feature = "versione")]
pub mod versione;

// --- programmi installati e aggiornamenti ---
#[cfg(feature = "aggiorna")]
pub mod aggiorna;
#[cfg(feature = "menu_esplora")]
pub mod menu_esplora;
#[cfg(feature = "pacchetti_linux")]
pub mod pacchetti_linux;
#[cfg(feature = "esterni")]
pub mod esterni;

// --- strumenti per i file ---
#[cfg(feature = "analisi")]
pub mod analisi;
#[cfg(feature = "archivi")]
pub mod archivi;
#[cfg(feature = "confronto")]
pub mod confronto;
#[cfg(feature = "copertina")]
pub mod copertina;
#[cfg(feature = "documenti")]
pub mod documenti;
#[cfg(feature = "salvataggio")]
pub mod salvataggio;
#[cfg(feature = "duplicati")]
pub mod duplicati;
#[cfg(feature = "duplicati")]
pub mod ebook;
#[cfg(feature = "duplicati")]
pub mod foto;
#[cfg(feature = "x_immagini")]
pub mod exif;
#[cfg(feature = "immagini")]
pub mod immagini;
#[cfg(feature = "impronte")]
pub mod impronte;
#[cfg(feature = "integrita")]
pub mod integrita;
#[cfg(feature = "media")]
pub mod media;
#[cfg(feature = "nomi")]
pub mod nomi;
#[cfg(feature = "online")]
pub mod online;
#[cfg(feature = "osserva")]
pub mod osserva;
#[cfg(feature = "pdf_cbz")]
pub mod pdf_cbz;
#[cfg(feature = "pulizia")]
pub mod pulizia;
#[cfg(feature = "raccolte")]
pub mod raccolte;
#[cfg(feature = "rinomina")]
pub mod rinomina;
#[cfg(feature = "spazio")]
pub mod spazio;
#[cfg(feature = "sposta")]
pub mod sposta;
#[cfg(feature = "tag")]
pub mod tag;
#[cfg(feature = "tmdb")]
pub mod tmdb;

// --- riga di comando e lavori pianificati ---
#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "pianifica")]
pub mod pianifica;
#[cfg(feature = "avvio_sistema")]
pub mod avvio_sistema;

// --- video: ffmpeg gestito e convertitore ---
#[cfg(feature = "ffmpeg")]
pub mod ffmpeg;
#[cfg(feature = "video")]
pub mod video;

// --- 0.16.0: il computer e i nuovi strumenti per i file ---
#[cfg(feature = "avvio_programmi")]
pub mod avvio_programmi;
#[cfg(feature = "bloccati")]
pub mod bloccati;
#[cfg(feature = "browser")]
pub mod browser;
#[cfg(feature = "sincronizza")]
pub mod sincronizza;
#[cfg(feature = "backup")]
pub mod backup;
#[cfg(feature = "spotify")]
pub mod spotify;
#[cfg(feature = "servizi")]
pub mod servizi;
#[cfg(feature = "filigrana")]
pub mod filigrana;
#[cfg(feature = "musica")]
pub mod musica;
#[cfg(feature = "ocr")]
pub mod ocr;
#[cfg(feature = "protetta")]
pub mod protetta;
#[cfg(feature = "rapporto")]
pub mod rapporto;
#[cfg(any(feature = "remoto", feature = "relay"))]
pub mod remoto;
#[cfg(feature = "rete_pc")]
pub mod rete_pc;
#[cfg(feature = "scadenze")]
pub mod scadenze;
#[cfg(feature = "scheda_pc")]
pub mod scheda_pc;
#[cfg(feature = "sensori")]
pub mod sensori;
#[cfg(feature = "dispositivi")]
pub mod dispositivi;
#[cfg(feature = "recupero")]
pub mod recupero;
#[cfg(feature = "smart")]
pub mod smart;
#[cfg(feature = "temporanei")]
pub mod temporanei;
#[cfg(feature = "trasloco")]
pub mod trasloco;
#[cfg(feature = "sposta_programmi")]
pub mod sposta_programmi;
#[cfg(feature = "giochi")]
pub mod giochi;
#[cfg(feature = "scatti")]
pub mod scatti;
