// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le chiavi fisse (Curve25519) di un lato del canale: il PC ne ha una sua, ogni telefono la sua.
//! La privata non esce mai dal file e non si stampa, ne' si scrive nei registri.

use std::fs;

use serde::{Deserialize, Serialize};

use crate::base::{Errore, Esito};

use super::{da_esadecimale, in_esadecimale, scrivi_intero};

/// Il protocollo di Noise: IK (chi chiama conosce la chiave di chi risponde), Curve25519,
/// ChaCha20-Poly1305, BLAKE2s.
pub const PARAMETRI: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

#[derive(Clone)]
pub struct Chiavi {
    privata: Vec<u8>,
    pub pubblica: Vec<u8>,
}

impl std::fmt::Debug for Chiavi {
    /// Mai la privata: nemmeno per sbaglio in un messaggio d'errore.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chiavi").field("pubblica", &in_esadecimale(&self.pubblica)).finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct Salvata {
    privata: String,
    pubblica: String,
}

impl Chiavi {
    /// Una coppia nuova.
    pub fn nuove() -> Esito<Self> {
        let parametri = PARAMETRI.parse().map_err(|_| Errore::esecuzione("parametri Noise"))?;
        let coppia = snow::Builder::new(parametri)
            .generate_keypair()
            .map_err(|e| Errore::esecuzione(format!("chiavi: {e}")))?;
        Ok(Chiavi { privata: coppia.private, pubblica: coppia.public })
    }

    /// Da una privata gia' nota (collaudi e telefono). La pubblica si ricava.
    pub fn da_privata(privata: &[u8]) -> Esito<Self> {
        if privata.len() != 32 {
            return Err(Errore::valore("chiave privata: servono 32 byte"));
        }
        // Curve25519: la pubblica e' la privata per il punto base
        let mut b = [0u8; 32];
        b.copy_from_slice(privata);
        let pubblica = x25519_base(&b);
        Ok(Chiavi { privata: privata.to_vec(), pubblica })
    }

    pub(crate) fn privata(&self) -> &[u8] {
        &self.privata
    }

    /// La chiave pubblica in esadecimale (e' quella che si mette nel QR).
    pub fn pubblica_esadecimale(&self) -> String {
        in_esadecimale(&self.pubblica)
    }

    /// Quella del PC: la legge dal file, o la crea se non c'e'.
    pub fn del_servizio() -> Esito<Self> {
        let file = super::cartella()?.join("chiave.json");
        match fs::read(&file) {
            Ok(byte) => {
                let s: Salvata = serde_json::from_slice(&byte).map_err(|_| Errore::esecuzione("chiave.json rotto"))?;
                let privata = da_esadecimale(&s.privata).ok_or_else(|| Errore::esecuzione("chiave.json rotto"))?;
                let c = Chiavi::da_privata(&privata)?;
                if in_esadecimale(&c.pubblica) != s.pubblica {
                    return Err(Errore::esecuzione("chiave.json: la pubblica non corrisponde"));
                }
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let c = Chiavi::nuove()?;
                let s = Salvata { privata: in_esadecimale(&c.privata), pubblica: c.pubblica_esadecimale() };
                scrivi_intero(&file, &serde_json::to_vec(&s).map_err(|e| Errore::esecuzione(e.to_string()))?)?;
                Ok(c)
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// Curve25519 sul punto base (RFC 7748), per ricavare la pubblica da una privata.
fn x25519_base(privata: &[u8; 32]) -> Vec<u8> {
    use snow::params::DHChoice;
    // snow non espone la moltiplicazione: si usa il suo risolutore predefinito
    use snow::resolvers::{CryptoResolver, DefaultResolver};
    let r = DefaultResolver;
    match r.resolve_dh(&DHChoice::Curve25519) {
        Some(mut dh) => {
            dh.set(privata);
            dh.pubkey().to_vec()
        }
        None => Vec::new(),
    }
}
