// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I programmi di terzi che Organizer usa (non inclusi: li trova o li installa a richiesta) e le
//! loro licenze, per la finestra Informazioni. L'elenco completo, librerie Rust comprese, sta in
//! `THIRD_PARTY.md` (stessi programmi: tenerli uguali).

/// (nome, licenza, sito)
pub const PROGRAMMI: &[(&str, &str, &str)] = &[
    ("FFmpeg", "LGPL-2.1+ / GPL-2.0+", "https://ffmpeg.org"),
    ("Ghostscript", "AGPL-3.0", "https://ghostscript.com"),
    ("7-Zip", "LGPL-2.1 + unRAR", "https://www.7-zip.org"),
    ("WinRAR / UnRAR", "proprietary", "https://www.rarlab.com"),
    ("MKVToolNix", "GPL-2.0", "https://mkvtoolnix.download"),
    ("ab-av1", "MIT", "https://github.com/alexheretic/ab-av1"),
    ("tsMuxeR", "Apache-2.0", "https://github.com/justdan96/tsMuxer"),
    ("cyanrip", "LGPL-2.1", "https://github.com/cyanreg/cyanrip"),
    ("FLAC", "BSD-3-Clause / GPL-2.0", "https://xiph.org/flac"),
    ("MediaInfo", "BSD-2-Clause", "https://mediaarea.net/MediaInfo"),
    ("Stuttometer", "GPL-3.0", "https://github.com/xdr0p/stuttometer"),
    ("OptiScaler", "GPL-3.0", "https://github.com/optiscaler/OptiScaler"),
    ("fakenvapi", "MIT", "https://github.com/optiscaler/fakenvapi"),
    ("AMD FidelityFX SDK", "MIT", "https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK"),
    ("UnityUpscalerBridge", "GPL-3.0", "https://github.com/cdozdil/UnityUpscalerBridge"),
    ("Apex Neural Rendering (ANR)", "no license", "https://github.com/apex-compute/ANR"),
    ("Speedtest CLI (Ookla)", "proprietary", "https://www.speedtest.net/apps/cli"),
];

/// Il file con l'elenco completo, nel repository.
pub const ELENCO: &str = "https://github.com/mawlll/master-organizer/blob/main/THIRD_PARTY.md";

#[cfg(test)]
mod prove {
    #[test]
    fn stessi_programmi_del_file_third_party() {
        let file = include_str!("../../../../THIRD_PARTY.md");
        for (nome, licenza, sito) in super::PROGRAMMI {
            let riga = file.lines().find(|r| r.contains(sito)).unwrap_or_else(|| panic!("{nome} manca in THIRD_PARTY.md"));
            assert!(riga.contains(nome.split(' ').next().unwrap_or(nome)), "{nome}");
            assert!(licenza.split(" / ").all(|l| riga.contains(l.trim_end_matches(" + unRAR"))), "{nome}: {licenza}");
        }
    }
}
