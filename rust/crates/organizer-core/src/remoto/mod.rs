// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Remoto: il telefono usa il motore di Organizer sul PC.
//!
//! Il PC non apre porte su internet: ascolta solo sulla rete di casa e su Tailscale, oppure si
//! collega in uscita a un relay scelto dall'utente. Qualunque sia la strada, il canale e' lo stesso:
//! Noise IK (chiavi Curve25519 fisse, scambiate col QR) da capo a capo. Chi sta in mezzo, relay
//! compreso, vede solo byte cifrati.
//!
//! - [`chiavi`]: la chiave del PC e quella del telefono.
//! - [`condivisione`]: file fra telefono e PC (elenco, scarica, carica, con ripresa).
//! - [`dispositivi`]: i telefoni abilitati (si possono revocare uno per uno).
//! - `giochi`: i giochi del PC, da comprimere o disinstallare.
//! - [`invito`]: il codice monouso del QR.
//! - [`canale`]: il canale cifrato sopra un flusso qualunque.
//! - [`cliente`]: il lato del telefono (trovare il PC per una strada e stringere la mano).
//! - [`comandi`]: cosa fa il PC a ogni comando e quali cartelle il telefono puo' vedere.
//! - [`lavori`]: i lavori lunghi (Disco, Duplicati) che girano sul PC mentre il telefono aspetta.
//! - [`protocollo`]: i comandi ammessi (lista chiusa) e le risposte.
//! - [`relay`]: il punto d'incontro su internet (ospitato da chi lo vuole) e i suoi due lati.
//! - [`strade`]: rete di casa, Tailscale, relay, e su quali indirizzi ascoltare.
//! - [`server`]: l'ascolto sul PC, i limiti e il giro dei comandi.
//! - [`telefono`]: il backup del telefono sul PC (piano, percorsi, avanzamento).

#[cfg(feature = "remoto")]
pub mod canale;
#[cfg(feature = "remoto")]
pub mod chiavi;
#[cfg(feature = "remoto")]
pub mod cliente;
#[cfg(feature = "remoto")]
pub mod comandi;
#[cfg(feature = "remoto")]
pub mod condivisione;
#[cfg(feature = "remoto")]
pub mod dispositivi;
#[cfg(all(feature = "remoto", feature = "giochi"))]
pub mod giochi;
#[cfg(feature = "remoto")]
pub mod invito;
#[cfg(feature = "remoto")]
pub mod lavori;
#[cfg(feature = "remoto")]
pub mod protocollo;
pub mod relay;
#[cfg(feature = "remoto")]
pub mod server;
#[cfg(feature = "remoto")]
pub mod strade;
#[cfg(feature = "remoto")]
pub mod telefono;
#[cfg(feature = "remoto")]
pub mod telefono_invio;

#[cfg(all(test, feature = "remoto"))]
mod prove;
#[cfg(all(test, feature = "remoto"))]
mod prove_attesa;

#[cfg(feature = "remoto")]
use std::fs;
#[cfg(feature = "remoto")]
use std::io::{self, Write};
#[cfg(feature = "remoto")]
use std::path::{Path, PathBuf};

#[cfg(feature = "remoto")]
use crate::ambiente;

#[cfg(feature = "remoto")]
/// La cartella dei dati del Remoto (chiave, dispositivi). Solo per chi la apre: su Unix 0700.
pub fn cartella() -> io::Result<PathBuf> {
    let c = ambiente::cartella_dati().join("remoto");
    fs::create_dir_all(&c)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&c, fs::Permissions::from_mode(0o700))?;
    }
    Ok(c)
}

#[cfg(feature = "remoto")]
/// Scrive un file con un file provvisorio e la rinomina: o c'e' tutto o c'e' il vecchio.
/// Su Unix il file e' leggibile solo da chi lo possiede.
pub(crate) fn scrivi_intero(file: &Path, dati: &[u8]) -> io::Result<()> {
    let tmp = file.with_extension("provvisorio");
    {
        let mut f = fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(dati)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, file)
}

/// Esadecimale minuscolo.
pub fn in_esadecimale(byte: &[u8]) -> String {
    use std::fmt::Write as _;
    byte.iter().fold(String::with_capacity(byte.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Dall'esadecimale; `None` se non e' esadecimale o ha lunghezza dispari.
pub fn da_esadecimale(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| s.get(i..i + 2).and_then(|d| u8::from_str_radix(d, 16).ok()))
        .collect()
}

#[cfg(feature = "remoto")]
/// Confronto in tempo costante (i codici e le chiavi non si confrontano con `==`).
pub(crate) fn uguali(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(feature = "remoto")]
/// Byte casuali dal sistema.
pub(crate) fn casuali(n: usize) -> io::Result<Vec<u8>> {
    use ring::rand::SecureRandom;
    let mut v = vec![0u8; n];
    ring::rand::SystemRandom::new().fill(&mut v).map_err(|_| io::Error::other("generatore casuale non disponibile"))?;
    Ok(v)
}

/// Prende un posto se ce n'e' ancora (meno di `massimo`): controllo e aumento in un colpo solo.
pub(crate) fn prendi_posto(contatore: &std::sync::atomic::AtomicUsize, massimo: usize) -> bool {
    use std::sync::atomic::Ordering;
    let mut n = contatore.load(Ordering::SeqCst);
    loop {
        if n >= massimo {
            return false;
        }
        match contatore.compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(attuale) => n = attuale,
        }
    }
}
