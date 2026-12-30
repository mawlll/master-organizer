// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Su quale disco fisico sta un percorso. Si fanno solo domande al volume, senza leggere niente.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Nei collaudi: i dischi finti di un percorso.
pub type DischiFinti = Arc<dyn Fn(&Path) -> Option<Vec<String>> + Send + Sync>;

/// Il percorso vero: la parte che esiste risolta (giunzioni, «subst», «..»), il resto aggiunto.
pub(super) fn vero(p: &Path) -> PathBuf {
    let mut base = crate::sicuro::assoluto(p);
    let mut resto = Vec::new();
    let mut vero = loop {
        if let Ok(c) = std::fs::canonicalize(&base) {
            break c;
        }
        match (base.parent(), base.file_name()) {
            (Some(su), Some(n)) => {
                resto.push(n.to_os_string());
                base = su.to_path_buf();
            }
            _ => return crate::sicuro::assoluto(p),
        }
    };
    vero.extend(resto.iter().rev());
    let s = vero.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        PathBuf::from(r)
    } else {
        vero
    }
}

/// I dischi fisici sotto questo percorso (più d'uno per un volume esteso su più dischi);
/// `None` = non si riesce a saperlo (rete, volumi strani).
pub fn dischi_di(p: &Path) -> Option<Vec<String>> {
    if let Some(finti) = crate::innesto!("salvataggio.dischi", DischiFinti) {
        return finti(p);
    }
    di_sistema(&vero(p))
}

#[cfg(windows)]
fn di_sistema(p: &Path) -> Option<Vec<String>> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    // IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS
    const ESTENSIONI: u32 = 0x0056_0000;
    let mut q = p.to_path_buf();
    while !q.exists() {
        if !q.pop() {
            return None;
        }
    }
    let radice = crate::sicuro::sistema::radice_volume(&q)?;
    let volume = crate::sicuro::sistema::nome_volume(&radice)?;
    // accesso 0: niente lettura né scrittura
    let f = OpenOptions::new().access_mode(0).share_mode(7).open(volume.trim_end_matches('\\')).ok()?;
    // {numero di pezzi, riempimento, pezzi da 24 byte che cominciano col numero del disco}
    let mut uscita = [0u64; 1 + 3 * 32];
    let mut scritti = 0u32;
    // SAFETY: handle valido; `uscita` è lunga quanto si dichiara e allineata a 8; chiamata sincrona.
    let ok = unsafe {
        DeviceIoControl(
            f.as_raw_handle(),
            ESTENSIONI,
            std::ptr::null(),
            0,
            uscita.as_mut_ptr().cast(),
            size_of_val(&uscita) as u32,
            &mut scritti,
            std::ptr::null_mut(),
        )
    };
    let quanti = (uscita[0] & 0xffff_ffff) as usize;
    if ok == 0 || quanti == 0 || quanti > 32 {
        return None;
    }
    let mut dischi: Vec<String> = (0..quanti).map(|i| (uscita[1 + 3 * i] & 0xffff_ffff).to_string()).collect();
    dischi.sort();
    dischi.dedup();
    Some(dischi)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn di_sistema(p: &Path) -> Option<Vec<String>> {
    use std::os::unix::fs::MetadataExt;
    let mut q = p.to_path_buf();
    while !q.exists() {
        if !q.pop() {
            return None;
        }
    }
    let dev = std::fs::metadata(&q).ok()?.dev();
    // la stessa divisione di major() e minor() del sistema
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    let mut blocco = std::fs::canonicalize(format!("/sys/dev/block/{major}:{minor}")).ok()?;
    if blocco.join("partition").exists() {
        blocco.pop();
    }
    // cifrati, LVM, RAID: i dischi veri stanno sotto `slaves`, non li si segue: non si sa
    if std::fs::read_dir(blocco.join("slaves")).is_ok_and(|mut s| s.next().is_some()) {
        return None;
    }
    Some(vec![blocco.file_name()?.to_string_lossy().into_owned()])
}

/// Mac: non ancora fatto (i volumi APFS stanno su dischi «sintetici» con un numero loro). Non
/// sapendo, la destinazione si rifiuta: meglio che scrivere sul disco da salvare.
#[cfg(target_os = "macos")]
fn di_sistema(_p: &Path) -> Option<Vec<String>> {
    None
}

#[cfg(not(any(windows, unix)))]
fn di_sistema(_p: &Path) -> Option<Vec<String>> {
    None
}
