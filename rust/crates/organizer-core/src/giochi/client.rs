// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Qualche negozio, se il suo programma e' chiuso, perde quello che gli si chiede: prima si apre lui, poi si chiede.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::registro::{self, Ramo};
use crate::base::{Errore, Esito, Ferma, nome};
use crate::processo;

/// Il programma di un negozio, e da cosa si capisce che e' pronto.
pub(super) struct Client {
    pub exe: PathBuf,
    /// con cosa si apre
    pub argomenti: &'static str,
    /// il suo pezzo da contare, e quanti ne servono
    pub pezzo: &'static str,
    pub quanti: usize,
    /// secondi ancora da aspettare, dopo
    pub poi: u32,
}

/// Il programma che Windows apre per questi indirizzi, se si chiama `atteso`.
pub(super) fn programma(schema: &str, atteso: &str) -> Option<PathBuf> {
    let comando = registro::testo(&*registro::registro(), Ramo::Classi, &format!(r"{schema}\shell\open\command"), "")?;
    let exe = PathBuf::from(comando.strip_prefix('"')?.split('"').next()?);
    (nome(&exe).eq_ignore_ascii_case(atteso) && exe.is_file()).then_some(exe)
}

/// Quanti programmi aperti si chiamano cosi'.
fn quanti(quale: &str) -> usize {
    super::tempo::percorsi_aperti().iter().filter(|p| nome(p).eq_ignore_ascii_case(quale)).count()
}

/// Fa `azione` col programma del negozio aperto: se e' chiuso prima lo apre e aspetta che sia pronto, anche un minuto.
pub(super) fn con(c: &Client, ferma: &Ferma, azione: impl FnOnce() -> io::Result<()>) -> Esito<()> {
    if quanti(&nome(&c.exe)) > 0 {
        return Ok(azione()?);
    }
    processo::apri_negozio(&c.exe, c.argomenti, None)?;
    let passo = crate::innesto!("giochi.client", Duration).unwrap_or(Duration::from_secs(1));
    let aspetta = || {
        std::thread::sleep(passo);
        if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(()) }
    };
    let inizio = Instant::now();
    // se i pezzi non arrivano tutti, dopo venti secondi si prova lo stesso
    while quanti(c.pezzo) < c.quanti && inizio.elapsed() < passo * if quanti(c.pezzo) > 0 { 20 } else { 90 } {
        aspetta()?;
    }
    for _ in 0..c.poi {
        aspetta()?;
    }
    Ok(azione()?)
}
