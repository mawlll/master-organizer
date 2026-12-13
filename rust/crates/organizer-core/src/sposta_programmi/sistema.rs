// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le chiamate a Windows di «Sposta programmi»: dischi, giunzioni, permessi, collegamenti fisici.

use std::io;
use std::path::Path;

#[cfg(windows)]
fn largo(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Disco fisso del computer con NTFS (le giunzioni non vanno su rete, chiavette, FAT).
#[cfg(windows)]
pub fn disco_adatto(lettera: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
    let radice: Vec<u16> = format!("{}:\\\0", lettera as char).encode_utf16().collect();
    // SAFETY: `radice` e' UTF-16 terminata da zero.
    if unsafe { GetDriveTypeW(radice.as_ptr()) } != 3 {
        return false;
    }
    let mut nome = [0u16; 32];
    // SAFETY: `radice` e' valida; `nome` ha la lunghezza dichiarata; gli altri puntatori sono nulli.
    let ok = unsafe {
        GetVolumeInformationW(
            radice.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            nome.as_mut_ptr(),
            nome.len() as u32,
        )
    };
    let fine = nome.iter().position(|c| *c == 0).unwrap_or(0);
    ok != 0 && String::from_utf16_lossy(nome.get(..fine).unwrap_or_default()) == "NTFS"
}

#[cfg(not(windows))]
pub fn disco_adatto(_lettera: u8) -> bool {
    false
}

/// (libero, totale) in byte del disco che contiene la cartella `p`.
#[cfg(windows)]
pub fn spazio(p: &Path) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let l = largo(p);
    let (mut libero, mut totale) = (0u64, 0u64);
    // SAFETY: percorso UTF-16 terminato da zero, i due numeri scrivibili, l'ultimo puntatore nullo.
    let ok = unsafe { GetDiskFreeSpaceExW(l.as_ptr(), &mut libero, &mut totale, std::ptr::null_mut()) };
    (ok != 0).then_some((libero, totale))
}

#[cfg(not(windows))]
pub fn spazio(_p: &Path) -> Option<(u64, u64)> {
    None
}

/// Il criterio di Windows «non spostare i file nel Cestino» (cancellerebbe per sempre).
#[cfg(windows)]
pub fn cestino_vietato() -> bool {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const RAMO: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|r| {
        let v = RegKey::predef(r).open_subkey(RAMO).and_then(|k| k.get_value::<u32, _>("NoRecycleFiles"));
        v.is_ok_and(|v| v != 0)
    })
}

#[cfg(not(windows))]
pub fn cestino_vietato() -> bool {
    false
}

/// Il file ha piu' nomi (collegamento fisico): copiandolo diventerebbero file diversi.
#[cfg(windows)]
pub fn piu_nomi(p: &Path) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let f = std::fs::File::open(p)?;
    // SAFETY: struttura di soli numeri, lo zero e' un valore valido.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: handle aperto e struttura scrivibile.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(i.nNumberOfLinks > 1)
}

#[cfg(unix)]
pub fn piu_nomi(p: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::metadata(p)?.nlink() > 1)
}

/// I permessi (DACL) di un file, con il descrittore da liberare.
#[cfg(windows)]
struct Permessi {
    descrittore: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
    acl: *mut windows_sys::Win32::Security::ACL,
}

#[cfg(windows)]
impl Permessi {
    fn di(p: &Path) -> io::Result<Self> {
        use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
        let nome = largo(p);
        let mut x = Permessi { descrittore: std::ptr::null_mut(), acl: std::ptr::null_mut() };
        // SAFETY: nome terminato da zero; si chiede solo la DACL, i puntatori non voluti sono nulli.
        let r = unsafe {
            GetNamedSecurityInfoW(
                nome.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut x.acl,
                std::ptr::null_mut(),
                &mut x.descrittore,
            )
        };
        if r != 0 || x.acl.is_null() {
            return Err(io::Error::other(format!("permessi illeggibili ({r})")));
        }
        Ok(x)
    }

    /// Le intestazioni delle voci della DACL.
    fn voci(&self) -> Vec<*mut windows_sys::Win32::Security::ACE_HEADER> {
        use windows_sys::Win32::Security::GetAce;
        // SAFETY: `acl` e' la DACL dentro `descrittore`, vivo quanto `self`.
        let quante = unsafe { (*self.acl).AceCount };
        (0..u32::from(quante))
            .filter_map(|i| {
                let mut a = std::ptr::null_mut();
                // SAFETY: indice minore di AceCount, `a` scrivibile.
                (unsafe { GetAce(self.acl, i, &mut a) } != 0).then_some(a.cast())
            })
            .collect()
    }
}

#[cfg(windows)]
impl Drop for Permessi {
    fn drop(&mut self) {
        // SAFETY: descrittore allocato da GetNamedSecurityInfoW, liberato una volta sola.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.descrittore) };
    }
}

/// 0x10 = INHERITED_ACE
#[cfg(windows)]
const EREDITATO: u8 = 0x10;

/// Il file ha permessi messi apposta (non ereditati dalla cartella): spostandolo si perderebbero.
#[cfg(windows)]
pub fn permessi_propri(p: &Path) -> io::Result<bool> {
    let x = Permessi::di(p)?;
    // SAFETY: le intestazioni puntano dentro la DACL, viva quanto `x`.
    Ok(x.voci().into_iter().any(|a| unsafe { (*a).AceFlags } & EREDITATO == 0))
}

#[cfg(not(windows))]
pub fn permessi_propri(_p: &Path) -> io::Result<bool> {
    Ok(false)
}

/// Da' alla cartella `a` i permessi che ha `da`, chiusi a quelli ereditati dal disco nuovo (la
/// radice di un disco dati lascia scrivere a tutti gli utenti).
#[cfg(windows)]
pub fn stessi_permessi(da: &Path, a: &Path) -> io::Result<()> {
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION};
    let x = Permessi::di(da)?;
    for voce in x.voci() {
        // SAFETY: intestazione dentro la nostra copia della DACL: si toglie il segno «ereditato».
        unsafe { (*voce).AceFlags &= !EREDITATO };
    }
    let nome = largo(a);
    // SAFETY: nome terminato da zero, DACL valida finche' vive `x`, il resto nullo.
    let r = unsafe {
        SetNamedSecurityInfoW(
            nome.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            x.acl,
            std::ptr::null(),
        )
    };
    if r == 0 { Ok(()) } else { Err(io::Error::other(format!("permessi non impostati ({r})"))) }
}

#[cfg(not(windows))]
pub fn stessi_permessi(_da: &Path, _a: &Path) -> io::Result<()> {
    Ok(())
}

/// Crea in `nuovo` (che non deve esistere) una giunzione verso `bersaglio`.
#[cfg(windows)]
pub fn giunzione(nuovo: &Path, bersaglio: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const PUNTO_DI_MONTAGGIO: u32 = 0xA000_0003;
    // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT: si apre la cartella stessa
    const APRI_CARTELLA: u32 = 0x0200_0000 | 0x0020_0000;

    let stampa: Vec<u16> = bersaglio.as_os_str().encode_wide().collect();
    let nt: Vec<u16> = r"\??\".encode_utf16().chain(stampa.iter().copied()).collect();
    let (lnt, lst) = (nt.len() * 2, stampa.len() * 2);
    // intestazione (8 byte) + quattro numeri (8) + i due nomi con lo zero
    let dati = 8 + lnt + 2 + lst + 2;
    if dati + 8 > 16 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "percorso troppo lungo"));
    }
    let mut b: Vec<u8> = Vec::with_capacity(dati + 8);
    b.extend(PUNTO_DI_MONTAGGIO.to_le_bytes());
    let parole = |b: &mut Vec<u8>, n: usize| b.extend((n as u16).to_le_bytes());
    parole(&mut b, dati);
    parole(&mut b, 0);
    parole(&mut b, 0);
    parole(&mut b, lnt);
    parole(&mut b, lnt + 2);
    parole(&mut b, lst);
    for nome in [&nt, &stampa] {
        b.extend(nome.iter().flat_map(|c| c.to_le_bytes()));
        b.extend([0, 0]);
    }

    std::fs::create_dir(nuovo)?;
    let esito = (|| {
        let f = std::fs::OpenOptions::new().write(true).custom_flags(APRI_CARTELLA).open(nuovo)?;
        let mut resi = 0u32;
        // SAFETY: l'handle e' della cartella aperta in scrittura; `b` e' lungo quanto dichiarato.
        let ok = unsafe {
            DeviceIoControl(
                f.as_raw_handle(),
                FSCTL_SET_REPARSE_POINT,
                b.as_ptr().cast(),
                b.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut resi,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    })();
    if esito.is_err() {
        let _ = std::fs::remove_dir(nuovo);
    }
    esito
}

#[cfg(unix)]
pub fn giunzione(nuovo: &Path, bersaglio: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(bersaglio, nuovo)
}
