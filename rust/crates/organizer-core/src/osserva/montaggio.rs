// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il disco su cui sta una cartella, detto col posto in cui e' montato e un'impronta di cosa c'e' montato
//! (`/mnt/nas|1f3a…`). Su Linux e Mac una cartella di montaggio resta anche a disco staccato: vuota, ma si
//! legge senza errori. In un contenitore il posto e' lo stesso anche se sotto c'e' un'altra cosa. Su Windows
//! un disco che manca da' errore, e qui non c'e' niente da sapere.
//!
//! Due chiavette infilate una dopo l'altra nello stesso posto danno la stessa impronta: i file della
//! seconda sono arrivi, come su Windows con la stessa lettera (le schede della fotocamera).

use std::path::{Path, PathBuf};

/// Il disco di partenza: tutto quello che non sta su un disco montato a parte.
#[cfg(any(test, unix))]
const BASE: &str = "/";

/// Cos'e' successo al disco di una cartella fra una lettura e l'altra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cambio {
    /// niente, o non si sa
    Nessuno,
    /// il disco non c'e' piu': si vede la cartella che sta sotto
    Via,
    /// adesso c'e' un disco che prima non c'era: i suoi file non sono arrivi
    Altro,
}

pub fn cambio(prima: &str, ora: &str) -> Cambio {
    if prima.is_empty() || ora.is_empty() || prima == ora {
        return Cambio::Nessuno;
    }
    let (prima, ora) = (Path::new(posto(prima)), Path::new(posto(ora)));
    if prima != ora && prima.starts_with(ora) { Cambio::Via } else { Cambio::Altro }
}

/// Per i collaudi: cosa risponde [`montaggio`].
pub type MontaggioFinto = std::sync::Arc<dyn Fn(&Path) -> String + Send + Sync>;

/// Dove e' montato, senza l'impronta.
pub fn posto(disco: &str) -> &str {
    disco.rsplit_once('|').map_or(disco, |(p, _)| p)
}

/// Su questo sistema si sa dove sono montati i dischi?
pub fn si_sa() -> bool {
    cfg!(unix) || crate::innesto!("osserva.montaggio", MontaggioFinto).is_some()
}

/// Il disco di `cartella`; vuoto = non si sa.
pub fn montaggio(cartella: &Path) -> String {
    if let Some(finto) = crate::innesto!("osserva.montaggio", MontaggioFinto) {
        return finto(cartella);
    }
    vero(cartella).map(|(p, cosa)| format!("{}|{:x}", p.to_string_lossy(), impronta(&cosa))).unwrap_or_default()
}

/// FNV-1a: deve restare la stessa da una versione all'altra. Il nome del disco (`utente@nas`) non si scrive.
fn impronta(cosa: &[u8]) -> u64 {
    cosa.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// Un disco del computer cambia nome da un'accensione all'altra (`/dev/sdb1`): conta solo che e' uno di loro.
#[cfg(any(test, unix))]
fn sorgente(tipo: &[u8], da: &[u8]) -> Vec<u8> {
    if da.starts_with(b"/dev/") { b"disco".to_vec() } else { [tipo, b" ", da].concat() }
}

#[cfg(windows)]
fn vero(_cartella: &Path) -> Option<(PathBuf, Vec<u8>)> {
    None
}

#[cfg(target_os = "macos")]
fn vero(cartella: &Path) -> Option<(PathBuf, Vec<u8>)> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let vera = std::fs::canonicalize(cartella).ok()?;
    let c = std::ffi::CString::new(vera.as_os_str().as_bytes()).ok()?;
    // SAFETY: statfs scrive solo nella struttura che gli passiamo, e chiude il nome con uno zero
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let byte = |c: &[libc::c_char]| -> Vec<u8> { c.iter().take_while(|b| **b != 0).map(|b| b.to_ne_bytes()[0]).collect() };
    let dove = PathBuf::from(std::ffi::OsString::from_vec(byte(&s.f_mntonname)));
    // il disco del Mac e' montato in un posto che nei percorsi non si vede (/System/Volumes/Data)
    let dove = if vera.starts_with(&dove) { dove } else { PathBuf::from(BASE) };
    Some((dove, sorgente(&byte(&s.f_fstypename), &byte(&s.f_mntfromname))))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn vero(cartella: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let vera = std::fs::canonicalize(cartella).ok()?;
    Some(dall_elenco(&std::fs::read("/proc/self/mountinfo").ok()?, &vera))
}

/// Il montaggio piu' vicino a `vera` nell'elenco del sistema (`/proc/self/mountinfo`), l'ultimo se ce n'e'
/// piu' d'uno nello stesso posto: dove, e cosa (la cartella di quel disco che si vede li', il tipo, da dove
/// viene). Chi sta in un `chroot` puo' non trovare la sua riga: e' la base.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn dall_elenco(elenco: &[u8], vera: &Path) -> (PathBuf, Vec<u8>) {
    let montaggi = elenco.split(|b| *b == b'\n').filter_map(|riga| {
        let campi: Vec<&[u8]> = riga.split(|b| *b == b' ').collect();
        let dove = percorso(campi.get(4)?);
        let fine = campi.iter().position(|c| *c == b"-")?;
        let cosa = sorgente(campi.get(fine + 1)?, campi.get(fine + 2)?);
        vera.starts_with(&dove).then(|| (dove, [campi[3], b" ", &cosa[..]].concat()))
    });
    montaggi.max_by_key(|(p, _)| p.components().count()).unwrap_or_else(|| (PathBuf::from(BASE), Vec::new()))
}

/// Un percorso dell'elenco: spazi e a-capo ci stanno scritti in ottale (`\040`).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn percorso(grezzo: &[u8]) -> PathBuf {
    let mut out = Vec::with_capacity(grezzo.len());
    let mut resto = grezzo;
    while let Some((&b, dopo)) = resto.split_first() {
        let ottale = (b == b'\\').then(|| dopo.get(..3)).flatten();
        match ottale.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 8).ok()) {
            Some(vero) => {
                out.push(vero);
                resto = dopo.get(3..).unwrap_or_default();
            }
            None => {
                out.push(b);
                resto = dopo;
            }
        }
    }
    #[cfg(unix)]
    {
        PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(out))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn dall_elenco_del_sistema() {
        let elenco = br"22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
35 22 0:31 / /mnt/nas rw shared:9 - cifs //nas/foto rw
36 35 0:32 / /mnt/nas/dentro rw - nfs4 nas:/b rw
37 22 8:17 / /media/tizio/Disco\040mio rw - vfat /dev/sdb1 rw
riga rotta
";
        for (cartella, dove, cosa) in [
            ("/home/tizio/Scaricati", "/", "/ disco"),
            ("/mnt/nas", "/mnt/nas", "/ cifs //nas/foto"),
            ("/mnt/nas/arrivi", "/mnt/nas", "/ cifs //nas/foto"),
            ("/mnt/nas2", "/", "/ disco"),
            ("/mnt/nas/dentro/x", "/mnt/nas/dentro", "/ nfs4 nas:/b"),
            ("/media/tizio/Disco mio/DCIM", "/media/tizio/Disco mio", "/ disco"),
        ] {
            let (d, c) = dall_elenco(elenco, Path::new(cartella));
            assert_eq!((d, String::from_utf8(c).unwrap()), (PathBuf::from(dove), cosa.to_string()), "{cartella}");
        }
        assert_eq!(dall_elenco(b"", Path::new("/x")), (PathBuf::from("/"), Vec::new()));
        assert_eq!(percorso(br"/a\1"), PathBuf::from(r"/a\1"));
        // in un contenitore: la cartella del NAS, e quella vuota del computer quando il NAS non c'e' ancora
        let col_nas = b"9 1 0:50 /arrivi /dati rw - cifs //nas/foto rw";
        let senza = b"9 1 8:2 /mnt/nas/arrivi /dati rw - ext4 /dev/sda2 rw";
        assert_ne!(dall_elenco(col_nas, Path::new("/dati")), dall_elenco(senza, Path::new("/dati")));
    }

    #[test]
    fn quello_vero_di_questo_computer() {
        let _p = crate::prova::Prova::nuova(); // nessun altro collaudo ne mette uno finto intanto
        let qui = montaggio(&std::env::temp_dir());
        assert_eq!(qui.is_empty(), cfg!(windows), "{qui:?}");
        assert_eq!(montaggio(Path::new("/non/esiste/di/certo")), "");
        assert_eq!(posto("/mnt/a|b|1f"), "/mnt/a|b");
    }
}
