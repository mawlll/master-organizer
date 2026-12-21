// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Windows: i dispositivi da Configuration Manager, la firma dal catalogo dei driver, la velocita'
//! delle porte USB chiesta agli hub. Tutto in lettura e senza permessi.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Class_PropertyW, CM_Get_DevNode_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS, SP_INF_SIGNER_INFO_V2_W, SetupGetInfDriverStoreLocationW,
    SetupVerifyInfFileW,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_Class, DEVPKEY_Device_ClassGuid, DEVPKEY_Device_Driver, DEVPKEY_Device_DriverDate, DEVPKEY_Device_DriverInfPath,
    DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_Manufacturer,
    DEVPKEY_Device_ProblemCode, DEVPKEY_DeviceClass_Name, DEVPKEY_NAME,
};
use windows_sys::Win32::Foundation::{DEVPROPKEY, GetLastError};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::core::GUID;

use super::{Controller, Dispositivo, Firma, Pcie, Usb, VelocitaUsb};
use crate::lingua::t;
use crate::{Errore, Esito, processo};

/// Le proprieta' PCI (`pciprop.h`), che le intestazioni pronte non hanno.
const fn pci(pid: u32) -> DEVPROPKEY {
    DEVPROPKEY { fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62), pid }
}
const BASE: DEVPROPKEY = pci(3);
const SOTTO: DEVPROPKEY = pci(4);
const VELOCITA: DEVPROPKEY = pci(9);
const LINEE: DEVPROPKEY = pci(10);
const VELOCITA_MASSIMA: DEVPROPKEY = pci(11);
const LINEE_MASSIME: DEVPROPKEY = pci(12);

const HUB_USB: GUID = GUID::from_u128(0xf18a0e88_c30c_11d0_8815_00a0c906bed8);

fn largo(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Testi uno dopo l'altro, ognuno chiuso da uno zero.
fn testi(v: &[u16]) -> Vec<String> {
    v.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Una lista chiesta in due tempi: quanto e' lunga, poi il contenuto (puo' crescere nel mezzo).
fn lista(quanto: impl Fn(&mut u32) -> u32, prendi: impl Fn(&mut [u16]) -> u32) -> Option<Vec<String>> {
    for _ in 0..4 {
        let mut n = 0u32;
        if quanto(&mut n) != CR_SUCCESS {
            return None;
        }
        let mut b = vec![0u16; n as usize + 1024];
        if prendi(&mut b) == CR_SUCCESS {
            return Some(testi(&b));
        }
    }
    None
}

/// Una proprieta' di un dispositivo, come byte.
fn proprieta(nodo: u32, chiave: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut b = vec![0u8; 512];
    loop {
        let (mut tipo, mut n) = (0u32, b.len() as u32);
        // SAFETY: `b` ha la lunghezza dichiarata in `n`; le altre uscite sono variabili nostre
        let esito = unsafe { CM_Get_DevNode_PropertyW(nodo, chiave, &mut tipo, b.as_mut_ptr(), &mut n, 0) };
        if esito == CR_SUCCESS {
            b.truncate(n as usize);
            return Some(b);
        }
        // troppo piccolo: dice lui quanto serve
        if n as usize <= b.len() || n > 1 << 20 {
            return None;
        }
        b.resize(n as usize, 0);
    }
}

fn parole(b: &[u8]) -> Vec<u16> {
    b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect()
}

fn testo(nodo: u32, chiave: &DEVPROPKEY) -> String {
    proprieta(nodo, chiave).and_then(|b| testi(&parole(&b)).into_iter().next()).unwrap_or_default().trim().to_string()
}

fn numero(nodo: u32, chiave: &DEVPROPKEY) -> Option<u32> {
    Some(u32::from_le_bytes(proprieta(nodo, chiave)?.try_into().ok()?))
}

/// Da «centinaia di nanosecondi dal 1601» a AAAA-MM-GG. Windows mette apposta 2006-06-21 ai suoi
/// driver, perche' quelli dei produttori vincano sempre: come data non vuol dire niente.
fn data(b: &[u8]) -> Option<String> {
    let s = i64::try_from(u64::from_le_bytes(b.try_into().ok()?) / 10_000_000).ok()? - 11_644_473_600;
    let d = chrono::DateTime::from_timestamp(s, 0)?.format("%Y-%m-%d").to_string();
    (d != "2006-06-21").then_some(d)
}

/// Il nome di una classe nella lingua di Windows («Controller di archiviazione»).
fn nome_classe(nodo: u32) -> Option<String> {
    let b: [u8; 16] = proprieta(nodo, &DEVPKEY_Device_ClassGuid)?.try_into().ok()?;
    let [a0, a1, a2, a3, b0, b1, c0, c1, resto @ ..] = b;
    let guid = GUID {
        data1: u32::from_le_bytes([a0, a1, a2, a3]),
        data2: u16::from_le_bytes([b0, b1]),
        data3: u16::from_le_bytes([c0, c1]),
        data4: resto,
    };
    let mut v = [0u8; 512];
    let (mut tipo, mut n) = (0u32, v.len() as u32);
    // SAFETY: `v` ha la lunghezza dichiarata in `n`; guid e chiave vivono per tutta la chiamata
    let esito = unsafe { CM_Get_Class_PropertyW(&guid, &DEVPKEY_DeviceClass_Name, &mut tipo, v.as_mut_ptr(), &mut n, 0) };
    if esito != CR_SUCCESS {
        return None;
    }
    testi(&parole(v.get(..n as usize)?)).into_iter().next()
}

fn cartella_inf() -> PathBuf {
    processo::cartella_di_sistema().parent().map(|w| w.join("INF")).unwrap_or_default()
}

/// Chi ha firmato il pacchetto di questo `.inf`. Si guarda il catalogo firmato, non un nome scritto.
fn firma(inf: &Path) -> Firma {
    // firma buona, ma chi la mette non e' fra quelli scelti per installare senza domande
    const EDITORE_FIDATO: u32 = 0xE000_0241;
    const EDITORE_NON_SCELTO: u32 = 0xE000_0242;
    if !inf.is_file() {
        return Firma::NonSiSa;
    }
    let mut i = SP_INF_SIGNER_INFO_V2_W { cbSize: size_of::<SP_INF_SIGNER_INFO_V2_W>() as u32, ..Default::default() };
    let percorso = largo(&inf.to_string_lossy());
    // SAFETY: percorso chiuso da zero; `i` dichiara la propria misura
    let ok = unsafe { SetupVerifyInfFileW(percorso.as_ptr(), null(), &mut i) } != 0;
    // SAFETY: nessun argomento; letto subito dopo la chiamata
    if !ok && !matches!(unsafe { GetLastError() }, EDITORE_NON_SCELTO | EDITORE_FIDATO) {
        return Firma::NonValida;
    }
    Firma::Valida(testi(&i.DigitalSigner).into_iter().next().unwrap_or_default())
}

/// Una domanda a un hub: gli stessi byte fanno da domanda e da risposta.
fn chiedi(hub: &File, codice: u32, b: &mut [u8]) -> bool {
    let n = b.len() as u32;
    let p = b.as_mut_ptr();
    let mut scritti = 0u32;
    // SAFETY: apertura valida; il blocco, di `n` byte, fa da ingresso e da uscita (METHOD_BUFFERED lo
    // permette); la chiamata e' sincrona
    unsafe { DeviceIoControl(hub.as_raw_handle(), codice, p.cast(), n, p.cast(), n, &mut scritti, std::ptr::null_mut()) != 0 }
}

fn metti(b: &mut [u8], da: usize, n: u32) {
    if let Some(x) = b.get_mut(da..da + 4) {
        x.copy_from_slice(&n.to_le_bytes());
    }
}

/// La velocita' di ogni dispositivo USB, per chiave del suo driver. Solo gli hub la sanno.
fn velocita_usb() -> HashMap<String, Usb> {
    const NODO: u32 = 0x22_0408;
    const CONNESSIONE: u32 = 0x22_0448;
    const CONNESSIONE_V2: u32 = 0x22_045C;
    const CHIAVE: u32 = 0x22_0420;
    let hub = lista(
        // SAFETY: l'uscita e' una variabile nostra; la classe vive per tutta la chiamata
        |n| unsafe { CM_Get_Device_Interface_List_SizeW(n, &HUB_USB, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) },
        // SAFETY: il blocco ha la lunghezza dichiarata
        |b| unsafe { CM_Get_Device_Interface_ListW(&HUB_USB, null(), b.as_mut_ptr(), b.len() as u32, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) },
    );
    let mut m = HashMap::new();
    for p in hub.unwrap_or_default() {
        // accesso 0: si fanno domande all'hub, non si parla coi dispositivi
        let Ok(h) = OpenOptions::new().access_mode(0).share_mode(7).open(&p) else { continue };
        let mut b = [0u8; 256];
        if !chiedi(&h, NODO, &mut b) {
            continue;
        }
        for porta in 1..=u32::from(b[6]) {
            // USB_NODE_CONNECTION_INFORMATION_EX: porta 0, velocita' 23, e' un hub 24, stato 31 (1 = collegato)
            let mut c = [0u8; 1024];
            metti(&mut c, 0, porta);
            if !chiedi(&h, CONNESSIONE, &mut c) || c[31] != 1 {
                continue;
            }
            // ..._EX_V2: porta, misura, protocolli che interessano (4 = USB 3), risposte
            let mut v2 = [0u8; 16];
            metti(&mut v2, 0, porta);
            metti(&mut v2, 4, 16);
            metti(&mut v2, 8, 4);
            let segni = if chiedi(&h, CONNESSIONE_V2, &mut v2) { v2[12] } else { 0 };
            let ora = match c[23] {
                0 => VelocitaUsb::Bassa,
                1 => VelocitaUsb::Piena,
                _ if segni & 4 != 0 => VelocitaUsb::SuperPiu,
                v if segni & 1 != 0 || v == 3 => VelocitaUsb::Super,
                _ => VelocitaUsb::Alta,
            };
            // ..._DRIVERKEY_NAME: porta, misura, nome
            let mut k = [0u8; 1024];
            metti(&mut k, 0, porta);
            if chiedi(&h, CHIAVE, &mut k)
                && let Some(chiave) = testi(&parole(k.get(8..).unwrap_or_default())).into_iter().next()
            {
                // un hub USB 3 sono due hub in uno: la meta' USB 2 va a USB 2 per forza
                let puo_di_piu = segni & 2 != 0 && ora < VelocitaUsb::Super && c[24] == 0;
                m.insert(chiave.to_lowercase(), Usb { ora, puo_di_piu });
            }
        }
    }
    m
}

pub fn elenco() -> Esito<Vec<Dispositivo>> {
    let no = || Errore::esecuzione(t("Windows non dà l'elenco dei dispositivi"));
    let ids = lista(
        // SAFETY: l'uscita e' una variabile nostra; nessun filtro di testo
        |n| unsafe { CM_Get_Device_ID_List_SizeW(n, null(), CM_GETIDLIST_FILTER_PRESENT) },
        // SAFETY: il blocco ha la lunghezza dichiarata
        |b| unsafe { CM_Get_Device_ID_ListW(null(), b.as_mut_ptr(), b.len() as u32, CM_GETIDLIST_FILTER_PRESENT) },
    )
    .ok_or_else(no)?;
    let usb = velocita_usb();
    let cartella = cartella_inf();
    let mut firme: HashMap<String, Firma> = HashMap::new();
    let mut v = Vec::with_capacity(ids.len());
    // la radice dell'albero non e' un pezzo
    for id in ids.into_iter().filter(|id| !id.starts_with("HTREE\\")) {
        let nome_largo = largo(&id);
        let mut nodo = 0u32;
        // SAFETY: nome chiuso da zero, uscita nostra
        if unsafe { CM_Locate_DevNodeW(&mut nodo, nome_largo.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            continue; // staccato nel frattempo
        }
        let inf = testo(nodo, &DEVPKEY_Device_DriverInfPath);
        let firma = if inf.is_empty() || inf.contains(['\\', '/']) {
            Firma::NonSiSa
        } else {
            firme.entry(inf.to_lowercase()).or_insert_with(|| firma(&cartella.join(&inf))).clone()
        };
        let due = |a: &DEVPROPKEY, b: &DEVPROPKEY| Some((numero(nodo, a)?, numero(nodo, b)?)).filter(|(g, l)| *g > 0 && *l > 0);
        v.push(Dispositivo {
            nome: Some(testo(nodo, &DEVPKEY_NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
            classe: nome_classe(nodo).unwrap_or_else(|| testo(nodo, &DEVPKEY_Device_Class)),
            produttore: testo(nodo, &DEVPKEY_Device_Manufacturer),
            fornitore: testo(nodo, &DEVPKEY_Device_DriverProvider),
            versione: testo(nodo, &DEVPKEY_Device_DriverVersion),
            data: proprieta(nodo, &DEVPKEY_Device_DriverDate).and_then(|b| data(&b)).unwrap_or_default(),
            firma,
            inf,
            problema: numero(nodo, &DEVPKEY_Device_ProblemCode).unwrap_or(0),
            hardware: proprieta(nodo, &DEVPKEY_Device_HardwareIds).map(|b| testi(&parole(&b))).unwrap_or_default(),
            controller: numero(nodo, &BASE).zip(numero(nodo, &SOTTO)).and_then(|(b, s)| Controller::da_classe(b, s)),
            pcie: due(&VELOCITA, &LINEE).zip(due(&VELOCITA_MASSIMA, &LINEE_MASSIME)).map(|(ora, massimo)| Pcie { ora, massimo }),
            usb: usb.get(&testo(nodo, &DEVPKEY_Device_Driver).to_lowercase()).copied(),
            id,
        });
    }
    Ok(v)
}

/// Le cartelle dei driver aggiunti a Windows (`oem*.inf`) nel suo archivio.
pub fn pacchetti() -> Esito<Vec<PathBuf>> {
    let mut v = Vec::new();
    for f in std::fs::read_dir(cartella_inf())?.flatten() {
        let nome = f.file_name().to_string_lossy().to_lowercase();
        if !(nome.starts_with("oem") && nome.ends_with(".inf")) {
            continue;
        }
        let percorso = largo(&f.path().to_string_lossy());
        let mut b = vec![0u16; 1024];
        let mut n = 0u32;
        // SAFETY: percorso chiuso da zero; il blocco ha la lunghezza dichiarata
        let ok = unsafe { SetupGetInfDriverStoreLocationW(percorso.as_ptr(), null(), null(), b.as_mut_ptr(), b.len() as u32, &mut n) };
        if ok != 0
            && let Some(dove) = testi(&b).into_iter().next().map(PathBuf::from)
            && let Some(cartella) = dove.parent().filter(|c| c.is_dir())
        {
            v.push(cartella.to_path_buf());
        }
    }
    v.sort();
    v.dedup();
    Ok(v)
}

/// Aggiornamenti facoltativi di Windows Update, nelle Impostazioni.
pub fn apri_impostazioni() -> io::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let (verbo, dove) = (largo("open"), largo("ms-settings:windowsupdate-optionalupdates"));
    // SAFETY: testi chiusi da zero, il resto e' facoltativo
    let esito = unsafe { ShellExecuteW(std::ptr::null_mut(), verbo.as_ptr(), dove.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    if esito as isize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
