// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Organizer, il programma: la finestra (egui/eframe) e l'avvio (finestra o riga di comando).
//!
//! - `avvio`: analisi degli argomenti, console su Windows, scelta della grafica con ripieghi.
//! - `app`: la finestra principale; `scheda`: il trait delle sezioni e i servizi della finestra;
//!   `sezioni`: l'elenco delle sezioni. Guida per scriverne una: SEZIONI.md.
//! - `tema`, `caratteri`, `icone`, `pulsanti`, `navigazione`: l'aspetto, come la versione Python.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod app;
pub mod avvio;
pub mod campi;
pub mod caratteri;
pub mod diario;
pub mod esterni_ui;
pub mod guide;
pub mod icone;
pub mod navigazione;
pub mod pulsanti;
pub mod ripresa;
pub mod scheda;
pub mod schermata;
pub mod segnalazione;
pub mod terzi;
pub mod sezioni;
pub mod tabella;
pub mod tema;
pub mod tutorial;
pub mod vassoio;
pub mod targhetta;
pub mod widget;

#[cfg(test)]
#[path = "prove/banco.rs"]
pub(crate) mod banco;

pub use app::App;
pub use scheda::{Avanza, Finestra, Scheda};
