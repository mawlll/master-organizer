// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! mkvmerge di MKVToolNix (mkvtoolnix.download, licenza GPL): per «MKV senza ricodificare»,
//! se c'e', al posto di ffmpeg. Conosce il Matroska meglio di ffmpeg: tiene capitoli, lingue,
//! tracce predefinite, sottotitoli e caratteri, e ricostruisce i tempi dei vecchi AVI.
//! Si installa con winget, Homebrew, apt o pacman; quello del sistema si usa e basta.

use std::io;
use std::path::{Path, PathBuf};

use crate::base::Ferma;
use crate::{ambiente, pacchetti_linux, processo, t, tf};

pub const FONTE_URL: &str = "https://mkvtoolnix.download/";
pub const ID_WINGET: &str = "MoritzBunkus.MKVToolNix";

/// Dove sta mkvmerge, se c'e': nel PATH, nella cartella d'installazione di Windows o accanto a brew.
pub fn trova() -> Option<PathBuf> {
    if let Some(p) = processo::trova("mkvmerge") {
        return Some(p);
    }
    if crate::innesto!("processo.trova", processo::TrovaFinto).is_some() {
        // nei collaudi solo quello finto
        return None;
    }
    if ambiente::windows() {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(dir) = ambiente::variabile(var) {
                let p = PathBuf::from(dir).join("MKVToolNix").join("mkvmerge.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let brew = pacchetti_linux::brew()?;
    let p = Path::new(&brew).parent()?.join("mkvmerge");
    p.is_file().then_some(p)
}

/// Il comando che installa MKVToolNix su questo sistema; None = non so come.
pub fn comando_installa() -> Option<Vec<String>> {
    if ambiente::windows() {
        return Some(
            [
                "winget",
                "install",
                "-e",
                "--id",
                ID_WINGET,
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--disable-interactivity",
            ]
            .map(String::from)
            .to_vec(),
        );
    }
    let fam = if ambiente::mac() { "brew" } else { pacchetti_linux::famiglia(None)? };
    pacchetti_linux::comando(fam, &["mkvtoolnix"], None).ok()
}

/// Installa MKVToolNix (puo' chiedere la password o il permesso di amministratore).
pub fn installa(ferma: &Ferma) -> Result<(), String> {
    let comando = comando_installa().ok_or_else(|| t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew"))?;
    let u = processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |_| {}).map_err(|e| {
        if e.kind() == io::ErrorKind::Interrupted { t("fermato dall'utente") } else { e.to_string() }
    })?;
    if u.riuscito() || trova().is_some() {
        Ok(())
    } else {
        Err(crate::esterni::motivo(&u.err, &comando))
    }
}

/// Il comando che copia `entrata` in `uscita` (MKV) senza ricodificare.
pub fn comando(mkvmerge: &Path, entrata: &Path, uscita: &Path) -> Vec<String> {
    [
        mkvmerge.display().to_string(),
        "--gui-mode".to_string(),
        // i nomi dei file nei messaggi in UTF-8, non nella codifica del sistema
        "--output-charset".to_string(),
        "UTF-8".to_string(),
        "-o".to_string(),
        uscita.display().to_string(),
        entrata.display().to_string(),
    ]
    .to_vec()
}

/// `#GUI#progress 45%` -> 0.45.
pub fn parte_da_riga(riga: &str) -> Option<f64> {
    let n: f64 = riga.trim().strip_prefix("#GUI#progress ")?.trim_end_matches('%').trim().parse().ok()?;
    (0.0..=100.0).contains(&n).then_some(n / 100.0)
}

/// Copia con mkvmerge. Codice 0 = bene, 1 = bene con avvisi, 2 = errore.
pub fn copia(mkvmerge: &Path, entrata: &Path, uscita: &Path, ferma: &Ferma, parte: &dyn Fn(f64)) -> Result<(), String> {
    let mut errore = String::new();
    let esito = processo::esegui_a_righe(&comando(mkvmerge, entrata, uscita), &|| ferma.richiesto(), &mut |riga| {
        if let Some(x) = parte_da_riga(riga) {
            parte(x);
        } else if let Some(e) = riga.trim().strip_prefix("#GUI#error ") {
            errore = e.chars().filter(|c| !c.is_control()).take(300).collect();
        }
    });
    match esito {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(t("fermato dall'utente")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(t("mkvmerge non trovato")),
        Err(e) => Err(e.to_string()),
        Ok(u) if matches!(u.codice, Some(0 | 1)) => Ok(()),
        Ok(_) => Err(if errore.is_empty() { t("mkvmerge non è riuscito") } else { tf("mkvmerge: {0}", &[&errore]) }),
    }
}
