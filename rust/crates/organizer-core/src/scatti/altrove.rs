// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Fuori da Windows Stuttometer non c'e': niente parte.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn apri_bloccato(exe: &Path) -> io::Result<File> {
    File::open(exe)
}

pub fn indirizzo(_f: &File, exe: &Path) -> io::Result<PathBuf> {
    Ok(exe.to_path_buf())
}

/// I programmi con una finestra aperta: serve solo su Windows.
pub fn programmi_aperti() -> Vec<(String, String)> {
    Vec::new()
}

pub struct Processo;

impl Processo {
    pub fn avvia(_comando: Command) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn finito(&mut self) -> Option<bool> {
        Some(true)
    }

    pub fn errori(&self) -> String {
        String::new()
    }

    pub fn chiedi_fine(&self) {}

    pub fn uccidi(&mut self) {}
}
