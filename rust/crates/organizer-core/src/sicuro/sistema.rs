// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le chiamate vere al sistema operativo di `sicuro`: rinominare senza sostituire, il numero del
//! disco, il Cestino. Tutto il resto del modulo e' logica che si collauda su ogni sistema.
//!
//! Attenzione: in Rust `std::fs::rename` SOSTITUISCE la destinazione anche su Windows (usa
//! `MOVEFILE_REPLACE_EXISTING`), al contrario di `os.rename` di Python. Qui si chiama il sistema
//! in modo che una destinazione esistente faccia fallire la mossa.

use std::io;
use std::path::Path;

// --- Windows -----------------------------------------------------------------------------------

/// Il percorso in UTF-16 con lo zero finale, assoluto; oltre i 247 caratteri col prefisso `\\?\`
/// (come fa la libreria di Rust), cosi' anche i percorsi lunghi si possono rinominare.
#[cfg(windows)]
pub(crate) fn largo(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let assoluto = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut s: Vec<u16> = assoluto.as_os_str().encode_wide().collect();
    let gia_lungo = s.starts_with(&[92, 92, 63, 92]); // \\?\
    if s.len() >= 248 && !gia_lungo {
        let prefisso: Vec<u16> = if s.starts_with(&[92, 92]) {
            // \\server\share -> \\?\UNC\server\share
            s.drain(..2);
            r"\\?\UNC\".encode_utf16().collect()
        } else {
            r"\\?\".encode_utf16().collect()
        };
        s.splice(0..0, prefisso);
    }
    s.push(0);
    s
}

/// Un testo in UTF-16 con lo zero finale.
#[cfg(windows)]
pub(crate) fn largo_testo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Il testo fino al primo zero di un buffer UTF-16.
#[cfg(windows)]
pub(crate) fn da_largo(buf: &[u16]) -> String {
    let fine = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(buf.get(..fine).unwrap_or(&[]))
}

/// Rinomina che fallisce se `a` esiste: `MoveFileExW` SENZA `MOVEFILE_REPLACE_EXISTING` e senza
/// `MOVEFILE_COPY_ALLOWED` (= `os.rename` di Python: fra dischi diversi fallisce con
/// `ERROR_NOT_SAME_DEVICE`, cioe' `ErrorKind::CrossesDevices`).
#[cfg(windows)]
pub(crate) fn rinomina_senza_sostituire(da: &Path, a: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let da_w = largo(da);
    let a_w = largo(a);
    // SAFETY: due stringhe UTF-16 terminate da zero che vivono per tutta la chiamata.
    let ok = unsafe { MoveFileExW(da_w.as_ptr(), a_w.as_ptr(), 0) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Il numero di serie del volume (`st_dev` di Python su Windows). `segui` = segue i collegamenti.
#[cfg(windows)]
pub(crate) fn numero_disco(p: &Path, segui: bool) -> io::Result<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    let mut flag = FILE_FLAG_BACKUP_SEMANTICS; // anche le cartelle
    if !segui {
        flag |= FILE_FLAG_OPEN_REPARSE_POINT;
    }
    // accesso 0: solo gli attributi, si apre anche un file in uso
    let f = std::fs::OpenOptions::new().access_mode(0).custom_flags(flag).open(p)?;
    // SAFETY: struttura di soli numeri, lo zero e' un valore valido.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: handle aperto qui sopra e valido finche' vive `f`; `info` e' nostra.
    let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(info.dwVolumeSerialNumber))
}

/// La radice del volume (`GetVolumePathNameW`), o None se Windows non la sa dire.
#[cfg(windows)]
pub(crate) fn radice_volume(p: &Path) -> Option<Vec<u16>> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;
    let percorso = largo(p);
    let mut radice = vec![0u16; 32768];
    let n = u32::try_from(radice.len()).unwrap_or(32768);
    // SAFETY: `percorso` terminato da zero; `radice` lunga `n` caratteri.
    let ok = unsafe { GetVolumePathNameW(percorso.as_ptr(), radice.as_mut_ptr(), n) };
    if ok == 0 {
        return None;
    }
    let fine = radice.iter().position(|&c| c == 0).unwrap_or(radice.len());
    radice.truncate(fine);
    radice.push(0);
    Some(radice)
}

/// Il tipo di disco (`GetDriveTypeW`: 3 = disco fisso).
#[cfg(windows)]
pub(crate) fn tipo_disco(radice: &[u16]) -> u32 {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    // SAFETY: `radice` e' terminata da zero (viene da radice_volume).
    unsafe { GetDriveTypeW(radice.as_ptr()) }
}

/// Il nome del volume (`\\?\Volume{guid}\`) di una radice, o None (dischi «subst» e simili).
#[cfg(windows)]
pub(crate) fn nome_volume(radice: &[u16]) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    let mut volume = [0u16; 80];
    // SAFETY: `radice` terminata da zero; `volume` lunga 80 caratteri.
    let ok = unsafe { GetVolumeNameForVolumeMountPointW(radice.as_ptr(), volume.as_mut_ptr(), 80) };
    if ok == 0 { None } else { Some(da_largo(&volume)) }
}

/// Le impostazioni del Cestino di quel volume, in sola lettura (`NukeOnDelete`, `MaxCapacity`);
/// None se la chiave non c'e' (mai cambiate: Cestino acceso).
#[cfg(windows)]
pub(crate) fn valori_bitbucket(guid: &str) -> Option<std::collections::HashMap<String, u64>> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let base = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\";
    let chiave = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(format!("{base}{guid}"), KEY_READ).ok()?;
    let mut valori = std::collections::HashMap::new();
    for nome in ["NukeOnDelete", "MaxCapacity"] {
        if let Ok(v) = chiave.get_raw_value(nome) {
            let b: &[u8] = &v.bytes;
            let numero = match b.len() {
                4 => b.try_into().ok().map(|x: [u8; 4]| u64::from(u32::from_le_bytes(x))),
                8 => b.try_into().ok().map(u64::from_le_bytes),
                _ => None,
            };
            if let Some(n) = numero {
                valori.insert(nome.to_string(), n);
            }
        }
    }
    Some(valori)
}

/// La grandezza del volume di questa radice e quanto occupa adesso il suo Cestino
/// (`GetDiskFreeSpaceExW`, `SHQueryRecycleBinW`), solo lettura; None se Windows non lo sa dire.
#[cfg(windows)]
pub(crate) fn volume_e_cestino(radice: &[u16]) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let (mut a_me, mut totale, mut liberi) = (0u64, 0u64, 0u64);
    // SAFETY: `radice` e' terminata da zero; i tre numeri sono nostri.
    let ok = unsafe { GetDiskFreeSpaceExW(radice.as_ptr(), &mut a_me, &mut totale, &mut liberi) };
    if ok == 0 || totale == 0 {
        return None;
    }
    // SAFETY: struttura di soli numeri, tutti zeri e' un valore valido.
    let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    info.cbSize = u32::try_from(size_of::<SHQUERYRBINFO>()).unwrap_or(24);
    // SAFETY: `radice` terminata da zero; `info` e' nostra e dichiara la sua grandezza.
    let r = unsafe { SHQueryRecycleBinW(radice.as_ptr(), &mut info) };
    if r != 0 {
        return None;
    }
    Some((totale, u64::try_from(info.i64Size).unwrap_or(0)))
}

/// Il nome corto (8.3) di un percorso lungo, o None.
#[cfg(windows)]
pub(crate) fn nome_corto(lungo: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let l = largo_testo(lungo);
    let mut corto = vec![0u16; 32768];
    let n = u32::try_from(corto.len()).unwrap_or(32768);
    // SAFETY: `l` terminata da zero; `corto` lunga `n` caratteri.
    let r = unsafe { GetShortPathNameW(l.as_ptr(), corto.as_mut_ptr(), n) };
    if r == 0 || r >= n { None } else { Some(da_largo(&corto)) }
}

/// Manda al Cestino di Windows con `SHFileOperationW` (stessi flag della versione Python):
/// ALLOWUNDO|NOCONFIRMATION|SILENT|NOERRORUI|WANTNUKEWARNING. L'ultimo fa chiedere a Windows se
/// il file finirebbe cancellato per sempre (Cestino spento, file troppo grande): toglierlo
/// vorrebbe dire cancellare in silenzio. I giri senza nessuno davanti (Specchio, aggiornamenti)
/// controllano prima che tutto ci stia (`cestino::ci_sta_nel_cestino`), cosi' la domanda non
/// arriva mai.
#[cfg(windows)]
pub(crate) fn sh_cestino(percorso: &str) -> Result<(), i32> {
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    // doppio zero finale: e' un elenco di percorsi
    let da: Vec<u16> = percorso.encode_utf16().chain([0, 0]).collect();
    let flag = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING;
    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: da.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: u16::try_from(flag).unwrap_or(0x4454), // 0x40|0x10|0x04|0x400|0x4000
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    // SAFETY: `op` e' completa e `da` (doppio zero finale) vive per tutta la chiamata.
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted != 0 { Err(r) } else { Ok(()) }
}

// --- Linux e macOS ----------------------------------------------------------------------------

// solo dove serve (Linux e macOS): su Android il ripiego non lo usa
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn c_percorso(p: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

/// Rinomina «senza sostituire» fatta dal sistema in un colpo solo (Linux `renameat2` con
/// `RENAME_NOREPLACE`, macOS `renamex_np` con `RENAME_EXCL`). None = il disco o il sistema non la
/// sanno fare: si torna al metodo di Python (controllo e rinomina).
#[cfg(target_os = "linux")]
pub(crate) fn rinomina_esclusiva_sistema(da: &Path, a: &Path) -> Option<io::Result<()>> {
    use std::ffi::{c_char, c_int, c_uint};
    // SAFETY: firma di renameat2 della libreria C (glibc >= 2.28, musl).
    unsafe extern "C" {
        fn renameat2(
            olddirfd: c_int,
            oldpath: *const c_char,
            newdirfd: c_int,
            newpath: *const c_char,
            flags: c_uint,
        ) -> c_int;
    }
    const AT_FDCWD: c_int = -100;
    const RENAME_NOREPLACE: c_uint = 1;
    let (d, n) = match (c_percorso(da), c_percorso(a)) {
        (Ok(d), Ok(n)) => (d, n),
        (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
    };
    // SAFETY: due stringhe C valide che vivono per tutta la chiamata.
    let r = unsafe { renameat2(AT_FDCWD, d.as_ptr(), AT_FDCWD, n.as_ptr(), RENAME_NOREPLACE) };
    if r == 0 {
        return Some(Ok(()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(38) | Some(22) | Some(95) => None, // ENOSYS, EINVAL, EOPNOTSUPP: non supportata qui
        _ => Some(Err(e)),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn rinomina_esclusiva_sistema(da: &Path, a: &Path) -> Option<io::Result<()>> {
    use std::ffi::{c_char, c_int, c_uint};
    // SAFETY: firma di renamex_np della libreria di sistema di macOS.
    unsafe extern "C" {
        fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
    }
    const RENAME_EXCL: c_uint = 0x0000_0004;
    let (d, n) = match (c_percorso(da), c_percorso(a)) {
        (Ok(d), Ok(n)) => (d, n),
        (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
    };
    // SAFETY: due stringhe C valide che vivono per tutta la chiamata.
    let r = unsafe { renamex_np(d.as_ptr(), n.as_ptr(), RENAME_EXCL) };
    if r == 0 {
        return Some(Ok(()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(45) | Some(22) | Some(78) => None, // ENOTSUP, EINVAL, ENOSYS
        _ => Some(Err(e)),
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn rinomina_esclusiva_sistema(_da: &Path, _a: &Path) -> Option<io::Result<()>> {
    None
}

/// Cestino del Finder (`NSFileManager trashItemAtURL:resultingItemURL:error:`). Ritorna dove e'
/// finito il file, cosi' il ripristino lo rimette a posto anche se il Finder l'ha rinominato.
#[cfg(target_os = "macos")]
pub(crate) fn cestino_mac(percorso: &Path) -> Result<Option<String>, String> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&percorso.to_string_lossy()));
    let gestore = NSFileManager::defaultManager();
    let mut dove: Option<Retained<NSURL>> = None;
    match gestore.trashItemAtURL_resultingItemURL_error(&url, Some(&mut dove)) {
        Ok(()) => Ok(dove.and_then(|u| u.path()).map(|s| s.to_string())),
        Err(e) => Err(e.code().to_string()),
    }
}

/// L'ultimo cambio del file, nome e cartella compresi (ChangeTime di NTFS).
#[cfg(windows)]
pub(super) fn cambiato(p: &Path, _: &std::fs::Metadata) -> Option<std::time::SystemTime> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FileBasicInfo, GetFileInformationByHandleEx,
    };
    // accesso 0: si leggono solo gli attributi, anche di un file aperto da altri
    let f = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p).ok()?;
    // SAFETY: struttura di soli numeri, tutti zeri e' un valore valido
    let mut i: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `f` e' aperto, `i` e' nostra ed e' grande quanto si dichiara
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle(),
            FileBasicInfo,
            (&raw mut i).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    // da centinaia di nanosecondi dal 1601 a secondi dal 1970
    let secondi = u64::try_from(i.ChangeTime).ok()?.checked_div(10_000_000)?.checked_sub(11_644_473_600)?;
    (ok != 0).then(|| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secondi))
}

/// L'ultimo cambio del file, nome e cartella compresi (ctime).
#[cfg(unix)]
pub(super) fn cambiato(_: &Path, m: &std::fs::Metadata) -> Option<std::time::SystemTime> {
    use std::os::unix::fs::MetadataExt;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::try_from(m.ctime()).ok()?))
}

/// Il numero dell'utente (`os.getuid()`).
#[cfg(unix)]
pub(crate) fn uid() -> u32 {
    // SAFETY: getuid non ha argomenti, non fallisce e non tocca memoria.
    unsafe extern "C" {
        safe fn getuid() -> u32;
    }
    getuid()
}
