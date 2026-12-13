// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sospendere o spegnere il computer a lavoro finito, col programma del sistema. Niente
//! chiusura forzata: un programma con modifiche non salvate puo' ancora fermare lo spegnimento.

use std::io;
use std::time::Duration;

use crate::ambiente::{self, Sistema};
use crate::processo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Azione {
    Sospendi,
    Spegni,
}

/// Il comando per `azione` su `sistema`.
pub fn comando(sistema: Sistema, azione: Azione) -> Vec<&'static str> {
    match (sistema, azione) {
        (Sistema::Windows, Azione::Spegni) => vec!["shutdown", "/s", "/t", "0"],
        (Sistema::Windows, Azione::Sospendi) => vec!["rundll32.exe", "powrprof.dll,SetSuspendState", "0,1,0"],
        (Sistema::Mac, Azione::Spegni) => vec!["osascript", "-e", "tell application \"System Events\" to shut down"],
        (Sistema::Mac, Azione::Sospendi) => vec!["pmset", "sleepnow"],
        (_, Azione::Spegni) => vec!["systemctl", "poweroff"],
        (_, Azione::Sospendi) => vec!["systemctl", "suspend"],
    }
}

/// Esegue `azione`. Errore se il comando non parte o dice di no.
pub fn esegui(azione: Azione) -> io::Result<()> {
    let u = processo::esegui(&comando(ambiente::sistema(), azione), Some(Duration::from_secs(30)))?;
    if u.riuscito() { Ok(()) } else { Err(io::Error::other(u.err.trim().to_string())) }
}
