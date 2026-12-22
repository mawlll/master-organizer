// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il token di rinnovo di ogni profilo: un file in `cartella_dati()/spotify/chiavi/`.
//!
//! - Windows: cifrato con DPAPI (legato all'utente di Windows: un altro utente o un altro PC non
//!   lo legge). Linux e macOS: file leggibile solo dall'utente (0600), cartella 0700.
//! - Scrittura in un provvisorio e poi rinomina: un token a meta' non esiste.
//! - Il token non va mai in messaggi, registri o `Debug`: si tiene in `Zeroizing` e si azzera.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

use crate::base::{Errore, Esito};
use crate::lingua::t;

/// Il primo byte dice com'e' scritto il resto.
#[cfg_attr(not(windows), allow(dead_code))]
const DPAPI: u8 = b'D';
const CHIARO: u8 = b'P';

fn cartella() -> PathBuf {
    super::cartella().join("chiavi")
}

fn file(id: &str) -> PathBuf {
    cartella().join(format!("{}.bin", super::impronta(id)))
}

#[cfg(windows)]
fn dpapi(dati: &[u8], proteggi: bool) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    let lunghezza = u32::try_from(dati.len()).map_err(|_| io::Error::other("dati troppo grandi"))?;
    let dentro = CRYPT_INTEGER_BLOB { cbData: lunghezza, pbData: dati.as_ptr().cast_mut() };
    let mut fuori = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: `dentro` punta a `dati`, vivo per tutta la chiamata e solo letto; gli altri
    // puntatori sono nulli (facoltativi per l'API); `fuori` lo riempie Windows.
    let ok = unsafe {
        if proteggi {
            CryptProtectData(
                &dentro,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut fuori,
            )
        } else {
            CryptUnprotectData(
                &dentro,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut fuori,
            )
        }
    };
    if ok == 0 || fuori.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    let n = usize::try_from(fuori.cbData).unwrap_or(0);
    // SAFETY: Windows ha scritto `cbData` byte in `pbData`, che resta suo finche' non lo liberiamo.
    let letti = unsafe { std::slice::from_raw_parts(fuori.pbData, n) }.to_vec();
    // SAFETY: memoria data da CryptProtectData/CryptUnprotectData, si libera con LocalFree, una volta.
    unsafe { LocalFree(fuori.pbData.cast()) };
    Ok(letti)
}

#[cfg(windows)]
fn proteggi(token: &[u8]) -> io::Result<Vec<u8>> {
    let mut v = vec![DPAPI];
    v.extend(dpapi(token, true)?);
    Ok(v)
}

#[cfg(not(windows))]
fn proteggi(token: &[u8]) -> io::Result<Vec<u8>> {
    let mut v = vec![CHIARO];
    v.extend_from_slice(token);
    Ok(v)
}

fn apri(dati: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    match dati.split_first() {
        #[cfg(windows)]
        Some((&DPAPI, resto)) => Ok(Zeroizing::new(dpapi(resto, false)?)),
        Some((&CHIARO, resto)) => Ok(Zeroizing::new(resto.to_vec())),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "chiave in un formato sconosciuto")),
    }
}

#[cfg(unix)]
fn scrivi_privato(f: &std::path::Path, dati: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(sopra) = f.parent() {
        fs::set_permissions(sopra, fs::Permissions::from_mode(0o700))?;
    }
    let mut h = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(f)?;
    h.write_all(dati)?;
    h.sync_all()
}

#[cfg(not(unix))]
fn scrivi_privato(f: &std::path::Path, dati: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut h = fs::OpenOptions::new().write(true).create_new(true).open(f)?;
    h.write_all(dati)?;
    h.sync_all()
}

/// Chi scrive le chiavi lo fa uno alla volta: fra il controllo e la scrittura di [`cambia`] non deve
/// infilarsi chi scollega.
static SCRIVI: Mutex<()> = Mutex::new(());

/// Salva il token di rinnovo di un profilo (sostituisce quello di prima).
pub fn salva(id: &str, token: &str) -> Esito<()> {
    let _g = SCRIVI.lock().unwrap_or_else(PoisonError::into_inner);
    scrivi(id, token)
}

/// Salva il token cambiato dal servizio, solo se c'e' ancora quello di partenza (`prima`): un
/// account scollegato nel frattempo non deve ritrovarsi un accesso valido sul disco (errore), e uno
/// ricollegato tiene il suo.
pub fn cambia(id: &str, prima: &str, nuovo: &str) -> Esito<()> {
    let _g = SCRIVI.lock().unwrap_or_else(PoisonError::into_inner);
    if leggi(id)?.as_str() == prima { scrivi(id, nuovo) } else { Ok(()) }
}

fn scrivi(id: &str, token: &str) -> Esito<()> {
    fs::create_dir_all(cartella())?;
    let f = file(id);
    let dati = Zeroizing::new(proteggi(token.as_bytes())?);
    let tmp = f.with_extension(format!("{}.tmp", crate::sicuro::esadecimale(8)));
    if let Err(e) = scrivi_privato(&tmp, &dati) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    if let Err(e) = fs::rename(&tmp, &f) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Il token di rinnovo; assente o illeggibile (altro utente, altro PC) = va rifatto il login.
pub fn leggi(id: &str) -> Esito<Zeroizing<String>> {
    let rifai = || Errore::valore(t("Accesso a Spotify mancante: collega di nuovo il profilo."));
    let dati = fs::read(file(id)).map_err(|_| rifai())?;
    let chiaro = apri(&dati).map_err(|_| rifai())?;
    let testo = std::str::from_utf8(&chiaro).map_err(|_| rifai())?;
    Ok(Zeroizing::new(testo.to_string()))
}

/// Toglie il token di un profilo (scollegato). Assente = niente da fare.
pub fn togli(id: &str) -> Esito<()> {
    let _g = SCRIVI.lock().unwrap_or_else(PoisonError::into_inner);
    match fs::remove_file(file(id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// C'e' un token salvato per questo profilo?
pub fn presente(id: &str) -> bool {
    file(id).is_file()
}
