// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Recupera file cancellati da un disco NTFS, FAT32 o exFAT.
//!
//! - `volume`: quali dischi ci sono e come si aprono (sempre in sola lettura);
//! - `ntfs`: smonta le strutture di NTFS; `fat`: quelle di FAT32 ed exFAT;
//! - `scansione`: i file cancellati che la MFT ricorda ancora, e quanto ne resta;
//! - `profondo` e `formati`: i file che la MFT non ricorda piu', cercati dal contenuto;
//! - `estrai`: li salva su un altro disco.

use crate::lingua::{t, tf};

pub mod estrai;
pub mod fat;
mod formati;
pub mod ntfs;
pub mod peso;
pub mod profondo;
pub mod scansione;
pub mod volume;

pub use estrai::{Giudizio, Salvato, anteprima, in_breve, pulito, salva, salva_tutti};
pub use ntfs::Volume;
pub use peso::{albero, disco_intero, disco_veloce};
pub use profondo::Profondo;
pub use scansione::{Cancellato, Scelte, Stato, Trovati, cerca};
pub use volume::{Unita, apri, apri_immagine, apri_scelto, destinazione_vietata, lettera_di, unita};

impl Stato {
    /// In parole semplici.
    pub fn parola(self) -> String {
        match self {
            Stato::Intero => t("intero"),
            Stato::Incerto => t("incerto"),
            Stato::Parziale(n) => tf("circa {0}%", &[&n]),
            Stato::Svuotato => t("svuotato dall'SSD"),
            Stato::Perso => t("perso"),
        }
    }

    /// Vale la pena di provarci.
    pub fn si_puo(self) -> bool {
        !matches!(self, Stato::Svuotato | Stato::Perso)
    }
}

impl Cancellato {
    /// La cartella da mostrare: senza caratteri che ingannano, `...` se non si sa da dove comincia.
    pub fn cartella_mostrata(&self) -> String {
        let pezzi: Vec<String> = self.cartella.split('\\').filter(|x| !x.is_empty()).map(pulito).collect();
        if !self.cartella_certa && pezzi.is_empty() {
            return crate::lingua::t("cartella sconosciuta");
        }
        let inizio = if self.cartella_certa { "" } else { "...\\" };
        format!("{inizio}{}", pezzi.join("\\"))
    }

    /// Il nome o la cartella contengono `cerca` (gia' minuscolo)?
    pub fn contiene(&self, cerca: &str) -> bool {
        cerca.is_empty() || self.nome.to_lowercase().contains(cerca) || self.cartella.to_lowercase().contains(cerca)
    }
}

#[cfg(test)]
#[path = "prove/disco_finto.rs"]
pub(crate) mod disco_finto;
#[cfg(test)]
mod prove;
#[cfg(test)]
#[path = "prove/profondo.rs"]
mod prove_profondo;
#[cfg(test)]
#[path = "prove/fat.rs"]
mod prove_fat;
