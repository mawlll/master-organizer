// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! SCSKiller: un programma a parte (GPL-3.0-or-later) che compila gli shader dei giochi prima di giocare. Qui si
//! scarica la versione ufficiale con l'impronta fissata e la si apre: il suo codice non e' dentro Organizer.
//! La versione fissa vale per la prima installazione: poi SCSKiller si aggiorna da solo.

use std::fs;
use std::path::PathBuf;

use super::upscaler::{Fonte, Impronta, scarica};
use crate::ambiente;
use crate::base::{Esito, Ferma};

pub const PAGINA: &str = "https://github.com/BlueHeisenberg/SCSKiller";

const WINDOWS: Fonte = Fonte {
    url: "https://github.com/BlueHeisenberg/SCSKiller/releases/download/v1.4.11/SCSKiller-Setup.exe",
    byte: 126_209_702,
    impronta: Impronta::Sha256("5e72092288e6b6b9283a394561603eef603efa0f1ac62703a1287166aa8ba375"),
};
const LINUX: Fonte = Fonte {
    url: "https://github.com/BlueHeisenberg/SCSKiller/releases/download/v1.4.11/SCSKiller-x86_64.AppImage",
    byte: 66_619_896,
    impronta: Impronta::Sha256("9744aecdd223c16adf46af84ea1d79a033364ba190dfcf13d5ef865cabc5fb41"),
};

/// Sul Mac non c'e'; su Windows e Linux solo per processori a 64 bit di Intel e AMD.
pub fn disponibile() -> bool {
    !ambiente::mac() && cfg!(target_arch = "x86_64")
}

fn fonte() -> &'static Fonte {
    if ambiente::windows() { &WINDOWS } else { &LINUX }
}

/// Quanto si scarica, in MB.
pub fn peso() -> usize {
    fonte().byte >> 20
}

fn cartella() -> PathBuf {
    ambiente::cartella_dati().join("SCSKiller")
}

/// Il programma, se c'e' gia'. Su Windows dove lo mette il suo installatore (per utente).
pub fn installato() -> Option<PathBuf> {
    let p = if ambiente::windows() {
        PathBuf::from(ambiente::variabile_piena("LOCALAPPDATA")?).join("SCSKiller.App").join("current").join("SCSKiller.exe")
    } else {
        cartella().join("SCSKiller.AppImage")
    };
    p.is_file().then_some(p)
}

/// Scarica e controlla l'impronta. Torna il file da aprire: l'installatore su Windows, il programma su Linux.
pub fn ottieni(ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<PathBuf> {
    let dati = scarica(fonte(), ferma, av)?;
    let d = cartella();
    fs::create_dir_all(&d)?;
    let finale = d.join(if ambiente::windows() { "SCSKiller-Setup.exe" } else { "SCSKiller.AppImage" });
    // a meta' non deve restare un file col nome buono
    let parte = d.join("scaricamento.tmp");
    fs::write(&parte, dati)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&parte, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&parte, &finale)?;
    Ok(finale)
}

#[cfg(test)]
#[path = "scskiller_prove.rs"]
mod prove;
