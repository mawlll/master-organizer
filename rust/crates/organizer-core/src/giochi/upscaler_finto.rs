// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Per i collaudi: programmi di Windows finti e i file di OptiScaler gia' scaricati, finti anche loro.

use super::{FSR_DLL, INI, LIBERI, UNITY_FILE, conserva};

/// Le righe che contano di `OptiScaler.ini`.
pub const IMPOSTAZIONI: &str = "; prova\r\n[Upscalers]\r\nDx11Upscaler=auto\r\nDx12Upscaler=auto\r\n[FSR]\r\nFsrAgilitySDKUpgrade=auto\r\n[Plugins]\r\nPath=auto\r\nLoadAsiPlugins=auto\r\n[Hotfix]\r\n; Dx12Upscaler=auto\r\nCheckForUpdate=auto\r\n";

/// Un programma per Windows: `macchina` 0x8664 = 64 bit, 0x14c = 32. `anno`: la versione scritta dentro.
pub fn programma(macchina: u16, anno: u16) -> Vec<u8> {
    let mut b = vec![0u8; 0x400];
    b[..2].copy_from_slice(b"MZ");
    b[0x3c] = 0x80;
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    b[0x84..0x86].copy_from_slice(&macchina.to_le_bytes());
    b[0x86] = 2; // due sezioni, dopo un'intestazione di 0xF0 byte
    b[0x94] = 0xF0;
    b[0x188..0x18D].copy_from_slice(b".text");
    b[0x1B0..0x1B5].copy_from_slice(b".rsrc");
    b[0x1C0..0x1C4].copy_from_slice(&0x100u32.to_le_bytes());
    b[0x1C4..0x1C8].copy_from_slice(&0x300u32.to_le_bytes());
    b[0x320..0x324].copy_from_slice(&0xFEEF_04BD_u32.to_le_bytes());
    b[0x328..0x32C].copy_from_slice(&(u32::from(anno) << 16 | 3).to_le_bytes());
    b
}

pub fn a_64_bit() -> Vec<u8> {
    programma(0x8664, 1)
}

/// I file, come se fossero gia' stati scaricati.
pub fn scaricati() {
    let di = |n: &str| (n.to_string(), if n == INI { IMPOSTAZIONI.into() } else { format!("finto {n}").into_bytes() });
    let tutti: Vec<_> = LIBERI.iter().chain(&[FSR_DLL]).chain(&UNITY_FILE).map(|n| di(n)).collect();
    let fatto = conserva(&tutti);
    assert!(fatto.is_ok(), "file finti non scritti: {fatto:?}");
}

/// L'archivio di ANR, finto, gia' nel deposito. Ritorna le impronte da innestare in `giochi.impronte`.
pub fn anr_scaricato() -> std::collections::HashMap<&'static str, String> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for n in ["game/_nvngx.dll", "game/anr/anr.ini", "game/anr/kernels/pack.nrx"] {
        let scritto = z.start_file(n, zip::write::SimpleFileOptions::default()).map_err(std::io::Error::other).and_then(|()| z.write_all(format!("finto {n}").as_bytes()));
        assert!(scritto.is_ok(), "archivio finto: {scritto:?}");
    }
    let dati = z.finish().map(std::io::Cursor::into_inner);
    assert!(dati.is_ok(), "archivio finto: {dati:?}");
    super::anr::nel_deposito(&dati.unwrap_or_default())
}
