// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Windows: quello che i dischi dicono anche senza il permesso di amministratore. La temperatura
//! per quasi tutti; per gli SSD NVMe anche ore di accensione, usura ed errori (il loro registro di
//! salute). Il disco si apre senza diritti di lettura ne' di scrittura: si fanno solo domande.

/// Quello che un disco fisico ha risposto. `numero` e' quello di `\\.\PhysicalDriveN`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fisico {
    pub numero: u32,
    pub nome: String,
    pub gradi: Option<i64>,
    pub usura: Option<i64>,
    pub ore: Option<u64>,
    pub errori: Option<u64>,
}

#[cfg(any(windows, test))]
fn parola(dati: &[u8], da: usize) -> Option<u16> {
    Some(u16::from_le_bytes(dati.get(da..da + 2)?.try_into().ok()?))
}

#[cfg(windows)]
fn numero(dati: &[u8], da: usize) -> Option<u32> {
    Some(u32::from_le_bytes(dati.get(da..da + 4)?.try_into().ok()?))
}

#[cfg(any(windows, test))]
fn lungo(dati: &[u8], da: usize) -> Option<u64> {
    Some(u64::from_le_bytes(dati.get(da..da + 8)?.try_into().ok()?))
}

#[cfg(any(windows, test))]
/// Una temperatura credibile; fuori da qui il disco sta dicendo un numero a caso.
fn credibile(gradi: i64) -> Option<i64> {
    (1..=120).contains(&gradi).then_some(gradi)
}

#[cfg(any(windows, test))]
/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`: il primo sensore.
fn analizza_temperatura(dati: &[u8]) -> Option<i64> {
    if parola(dati, 12)? == 0 {
        return None;
    }
    credibile(i64::from(parola(dati, 26)?.cast_signed()))
}

#[cfg(any(windows, test))]
/// Il registro di salute NVMe (pagina 2), dopo l'intestazione della risposta.
fn analizza_nvme(registro: &[u8], d: &mut Fisico) {
    if let Some(kelvin) = parola(registro, 1) {
        d.gradi = d.gradi.or_else(|| credibile(i64::from(kelvin) - 273));
    }
    d.usura = registro.get(5).map(|n| i64::from(*n)).or(d.usura);
    d.ore = lungo(registro, 128).filter(|n| *n > 0).or(d.ore);
    d.errori = lungo(registro, 160).or(d.errori);
}

#[cfg(windows)]
mod sistema {
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY};

    /// Il numero del disco fisico su cui sta quella lettera.
    pub fn disco_di(lettera: char) -> Option<u32> {
        // accesso 0: si chiede solo dove sta, senza leggere niente e senza permessi
        let volume = OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\{lettera}:")).ok()?;
        let mut uscita = [0u32; 3];
        let mut scritti = 0u32;
        // SAFETY: handle valido per tutta la chiamata; `uscita` e' lunga quanto si dichiara (tre numeri)
        // e `scritti` e' scrivibile; chiamata sincrona.
        let ok = unsafe {
            DeviceIoControl(
                volume.as_raw_handle(),
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null(),
                0,
                uscita.as_mut_ptr().cast(),
                size_of_val(&uscita) as u32,
                &mut scritti,
                std::ptr::null_mut(),
            )
        };
        // 7 = FILE_DEVICE_DISK: un lettore ottico ha una numerazione sua, che riparte da 0
        (ok != 0 && uscita[0] == 7).then_some(uscita[1])
    }

    pub fn apri(numero: u32) -> Option<File> {
        // accesso 0: niente lettura ne' scrittura, non servono permessi
        OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\PhysicalDrive{numero}")).ok()
    }

    pub fn domanda(disco: &File, ingresso: &[u8], spazio: usize) -> Option<Vec<u8>> {
        let mut uscita = vec![0u8; spazio];
        let mut scritti = 0u32;
        // SAFETY: handle valido per tutta la chiamata; i due blocchi hanno la lunghezza dichiarata e
        // `scritti` e' scrivibile; la chiamata e' sincrona (nessuna OVERLAPPED).
        let ok = unsafe {
            DeviceIoControl(
                disco.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                ingresso.as_ptr().cast(),
                u32::try_from(ingresso.len()).ok()?,
                uscita.as_mut_ptr().cast(),
                u32::try_from(uscita.len()).ok()?,
                &mut scritti,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        uscita.truncate(scritti as usize);
        Some(uscita)
    }
}

/// `STORAGE_PROPERTY_QUERY`: quale cosa si chiede, domanda normale.
#[cfg(windows)]
fn richiesta(cosa: u32) -> [u8; 12] {
    let mut r = [0u8; 12];
    r[..4].copy_from_slice(&cosa.to_le_bytes());
    r
}

/// Il nome scritto nel disco (`STORAGE_DEVICE_DESCRIPTOR`).
#[cfg(windows)]
fn nome(dati: &[u8]) -> String {
    let testo = |da: usize| -> String {
        let Some(inizio) = numero(dati, da).filter(|n| *n > 0).map(|n| n as usize) else { return String::new() };
        let resto = dati.get(inizio..).unwrap_or_default();
        let fine = resto.iter().position(|b| *b == 0).unwrap_or(resto.len());
        String::from_utf8_lossy(resto.get(..fine).unwrap_or_default()).trim().to_string()
    };
    format!("{} {}", testo(12), testo(16)).trim().to_string()
}

/// Il disco numero `n`; `None` se non c'e'.
#[cfg(windows)]
pub fn leggi(n: u32) -> Option<Fisico> {
    use windows_sys::Win32::System::Ioctl::{
        NVMeDataTypeLogPage, ProtocolTypeNvme, StorageDeviceProperty, StorageDeviceProtocolSpecificProperty,
        StorageDeviceTemperatureProperty,
    };
    if let Some(finto) = crate::innesto!("smart.fisici", Vec<Fisico>) {
        return finto.into_iter().find(|d| d.numero == n);
    }
    let disco = sistema::apri(n)?;
    let chi = sistema::domanda(&disco, &richiesta(StorageDeviceProperty.cast_unsigned()), 1024)?;
    let mut d = Fisico { numero: n, nome: nome(&chi), ..Fisico::default() };
    d.gradi = sistema::domanda(&disco, &richiesta(StorageDeviceTemperatureProperty.cast_unsigned()), 512)
        .and_then(|r| analizza_temperatura(&r));
    // la domanda seguita da STORAGE_PROTOCOL_SPECIFIC_DATA: NVMe, pagina di registro 2, 512 byte
    let mut salute = [0u8; 48];
    for (posto, valore) in [
        (0, StorageDeviceProtocolSpecificProperty.cast_unsigned()),
        (8, ProtocolTypeNvme.cast_unsigned()),
        (12, NVMeDataTypeLogPage.cast_unsigned()),
        (16, 2),
        (24, 40),
        (28, 512),
    ] {
        salute[posto..posto + 4].copy_from_slice(&u32::to_le_bytes(valore));
    }
    if let Some(r) = sistema::domanda(&disco, &salute, 8 + 40 + 512) {
        // la risposta: 8 byte di testa, poi i 40 della struttura che dicono dove stanno i dati
        let da = numero(&r, 24).map_or(0, |n| n as usize);
        if let Some(registro) = r.get(8 + da..).filter(|x| da >= 40 && x.len() >= 176) {
            analizza_nvme(registro, &mut d);
        }
    }
    Some(d)
}

#[cfg(not(windows))]
pub fn leggi(_n: u32) -> Option<Fisico> {
    None
}

/// Tutti i dischi fisici che rispondono.
/// (lettera, numero del disco fisico) di ogni volume che lo dice.
#[cfg(windows)]
pub fn lettere() -> Vec<(char, u32)> {
    // SAFETY: nessun argomento
    let maschera = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8).filter(|i| maschera & (1 << i) != 0).filter_map(|i| {
        let l = char::from(b'A' + i);
        Some((l, sistema::disco_di(l)?))
    }).collect()
}

pub fn dischi() -> Vec<Fisico> {
    (0..32).filter_map(leggi).collect()
}

#[cfg(test)]
mod prove {
    use super::*;

    /// Sul computer vero: `cargo test -p organizer-core --lib ioctl -- --ignored --nocapture`.
    #[test]
    #[ignore = "legge i dischi veri"]
    fn dischi_veri() {
        println!("{:#?}", dischi());
    }

    #[test]
    fn temperatura_e_registro_nvme() {
        let mut t = [0u8; 40];
        t[12] = 1;
        t[26] = 41;
        assert_eq!(analizza_temperatura(&t), Some(41));
        t[12] = 0;
        assert_eq!(analizza_temperatura(&t), None);
        assert_eq!(analizza_temperatura(&[0; 4]), None);

        let mut r = [0u8; 512];
        r[1..3].copy_from_slice(&313u16.to_le_bytes());
        r[5] = 7;
        r[128..136].copy_from_slice(&1234u64.to_le_bytes());
        let mut d = Fisico::default();
        analizza_nvme(&r, &mut d);
        assert_eq!((d.gradi, d.usura, d.ore, d.errori), (Some(40), Some(7), Some(1234), Some(0)));
    }
}
