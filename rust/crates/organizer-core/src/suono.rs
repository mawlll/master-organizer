// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il suono di lavoro finito: uno dei suoni del sistema operativo, nessun file nostro.

use std::sync::Arc;
#[cfg(not(windows))]
use std::time::Duration;

/// Il suono finto dei collaudi.
pub type Finto = Arc<dyn Fn() + Send + Sync>;

/// Suona in un filo a parte: la finestra non aspetta. Senza casse o senza il programma del
/// sistema non succede niente.
pub fn fine_lavoro() {
    if let Some(finto) = crate::innesto!("suono.fine_lavoro", Finto) {
        return finto();
    }
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new().name("organizer: suono".into()).spawn(suona);
}

#[cfg(windows)]
fn suona() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_FILENAME, SND_NODEFAULT, SND_SYNC};
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    // un suono vero: quello «Avviso» dello schema puo' essere stato spento
    let finestre = crate::ambiente::variabile_piena("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let file = largo(&format!("{finestre}\\Media\\tada.wav"));
    let avviso = largo("SystemAsterisk");
    // SAFETY: stringhe terminate da zero, vive fino al ritorno (SND_SYNC aspetta la fine del suono)
    unsafe {
        if PlaySoundW(file.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_SYNC | SND_NODEFAULT) == 0 {
            PlaySoundW(avviso.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_SYNC);
        }
    }
}

#[cfg(not(windows))]
fn suona() {
    let comandi: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["afplay", "/System/Library/Sounds/Glass.aiff"]]
    } else {
        &[
            &["canberra-gtk-play", "-i", "complete"],
            &["pw-play", "/usr/share/sounds/freedesktop/stereo/complete.oga"],
            &["paplay", "/usr/share/sounds/freedesktop/stereo/complete.oga"],
        ]
    };
    for c in comandi {
        if crate::processo::esegui(c, Some(Duration::from_secs(10))).is_ok_and(|u| u.riuscito()) {
            return;
        }
    }
}
