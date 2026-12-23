// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il registro di Windows per i giochi: dove i negozi scrivono cosa hanno installato, e le poche
//! impostazioni dell'utente che si possono cambiare. Nei collaudi e' sempre finto (innesto
//! `giochi.registro`, vuoto se non c'e'): quello vero non si tocca mai.

use std::io;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ramo {
    /// HKEY_CURRENT_USER: l'unico in cui si scrive
    Utente,
    /// HKEY_LOCAL_MACHINE, sola lettura
    Macchina,
    /// HKEY_CLASSES_ROOT, sola lettura
    Classi,
}

/// Un valore dei due tipi che servono (`REG_DWORD` e `REG_SZ`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dato {
    Numero(u32),
    Testo(String),
}

pub trait Registro: Send + Sync {
    /// I nomi delle sottochiavi; vuoto se la chiave non c'e'.
    fn sotto(&self, ramo: Ramo, chiave: &str) -> Vec<String>;
    /// `Ok(None)` = il valore non c'e'; un errore = c'e' ma non si legge, o e' di un altro tipo.
    fn leggi(&self, ramo: Ramo, chiave: &str, nome: &str) -> io::Result<Option<Dato>>;
    /// Scrive (o con `None` toglie) un valore dell'utente.
    fn scrivi(&self, chiave: &str, nome: &str, dato: Option<&Dato>) -> io::Result<()>;
}

pub fn registro() -> Arc<dyn Registro> {
    #[cfg(any(test, feature = "prova"))]
    {
        crate::innesto!("giochi.registro", Arc<dyn Registro>).unwrap_or_else(|| Arc::new(Finto::default()))
    }
    #[cfg(not(any(test, feature = "prova")))]
    {
        Arc::new(Vero)
    }
}

/// Il testo di un valore, senza spazi ai lati; `None` se manca o e' vuoto.
pub fn testo(r: &dyn Registro, ramo: Ramo, chiave: &str, nome: &str) -> Option<String> {
    match r.leggi(ramo, chiave, nome) {
        Ok(Some(Dato::Testo(s))) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        _ => None,
    }
}

/// Il registro di questo computer.
pub struct Vero;

#[cfg(windows)]
impl Vero {
    fn radice(ramo: Ramo) -> winreg::RegKey {
        winreg::RegKey::predef(match ramo {
            Ramo::Utente => winreg::enums::HKEY_CURRENT_USER,
            Ramo::Macchina => winreg::enums::HKEY_LOCAL_MACHINE,
            Ramo::Classi => winreg::enums::HKEY_CLASSES_ROOT,
        })
    }
}

#[cfg(windows)]
impl Registro for Vero {
    fn sotto(&self, ramo: Ramo, chiave: &str) -> Vec<String> {
        Self::radice(ramo).open_subkey(chiave).map(|k| k.enum_keys().flatten().collect()).unwrap_or_default()
    }

    fn leggi(&self, ramo: Ramo, chiave: &str, nome: &str) -> io::Result<Option<Dato>> {
        use winreg::enums::RegType;
        let letto = Self::radice(ramo).open_subkey(chiave).and_then(|k| {
            Ok(match k.get_raw_value(nome)?.vtype {
                RegType::REG_DWORD => Dato::Numero(k.get_value(nome)?),
                RegType::REG_SZ | RegType::REG_EXPAND_SZ => Dato::Testo(k.get_value(nome)?),
                _ => return Err(io::Error::from(io::ErrorKind::InvalidData)),
            })
        });
        match letto {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            altro => altro.map(Some),
        }
    }

    fn scrivi(&self, chiave: &str, nome: &str, dato: Option<&Dato>) -> io::Result<()> {
        let (k, _) = Self::radice(Ramo::Utente).create_subkey(chiave)?;
        match dato {
            Some(Dato::Numero(n)) => k.set_value(nome, n),
            Some(Dato::Testo(s)) => k.set_value(nome, s),
            None => match k.delete_value(nome) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                altro => altro,
            },
        }
    }
}

#[cfg(not(windows))]
impl Registro for Vero {
    fn sotto(&self, _ramo: Ramo, _chiave: &str) -> Vec<String> {
        Vec::new()
    }

    fn leggi(&self, _ramo: Ramo, _chiave: &str, _nome: &str) -> io::Result<Option<Dato>> {
        Ok(None)
    }

    fn scrivi(&self, _chiave: &str, _nome: &str, _dato: Option<&Dato>) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[cfg(any(test, feature = "prova"))]
pub use finto::Finto;

#[cfg(any(test, feature = "prova"))]
mod finto {
    use std::collections::BTreeMap;
    use std::io;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::{Dato, Ramo, Registro};

    type Voci = BTreeMap<(Ramo, String, String), Dato>;

    /// Un registro in memoria: maiuscole e minuscole uguali nelle chiavi, come quello vero.
    #[derive(Default)]
    pub struct Finto {
        voci: Mutex<Voci>,
        /// la scrittura del valore con questo nome non riesce
        rifiuta: Mutex<String>,
    }

    impl Finto {
        fn voci(&self) -> MutexGuard<'_, Voci> {
            self.voci.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub fn metti(&self, ramo: Ramo, chiave: &str, nome: &str, dato: Dato) {
            self.voci().insert((ramo, chiave.to_string(), nome.to_string()), dato);
        }

        pub fn testi(&self, ramo: Ramo, chiave: &str, coppie: &[(&str, &str)]) {
            for (n, v) in coppie {
                self.metti(ramo, chiave, n, Dato::Testo((*v).to_string()));
            }
        }

        pub fn rifiuta(&self, nome: &str) {
            *self.rifiuta.lock().unwrap_or_else(PoisonError::into_inner) = nome.to_string();
        }

        /// Tutto quello che c'e' nel ramo dell'utente: (chiave, nome, valore).
        pub fn utente(&self) -> Vec<(String, String, Dato)> {
            let v = self.voci();
            v.iter().filter(|((r, ..), _)| *r == Ramo::Utente).map(|((_, k, n), d)| (k.clone(), n.clone(), d.clone())).collect()
        }
    }

    impl Registro for Finto {
        fn sotto(&self, ramo: Ramo, chiave: &str) -> Vec<String> {
            let prefisso = format!("{}\\", chiave.to_lowercase());
            let mut out: Vec<String> = Vec::new();
            for (r, k, _) in self.voci().keys() {
                if *r == ramo && k.to_lowercase().starts_with(&prefisso) {
                    let nome = k[prefisso.len()..].split('\\').next().unwrap_or_default().to_string();
                    if !out.contains(&nome) {
                        out.push(nome);
                    }
                }
            }
            out
        }

        fn leggi(&self, ramo: Ramo, chiave: &str, nome: &str) -> io::Result<Option<Dato>> {
            let v = self.voci();
            let mut trovati = v.iter().filter(|((r, k, n), _)| *r == ramo && k.eq_ignore_ascii_case(chiave) && n.eq_ignore_ascii_case(nome));
            Ok(trovati.next().map(|(_, d)| d.clone()))
        }

        fn scrivi(&self, chiave: &str, nome: &str, dato: Option<&Dato>) -> io::Result<()> {
            if *self.rifiuta.lock().unwrap_or_else(PoisonError::into_inner) == nome {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            let mut v = self.voci();
            v.retain(|(r, k, n), _| !(*r == Ramo::Utente && k.eq_ignore_ascii_case(chiave) && n.eq_ignore_ascii_case(nome)));
            if let Some(d) = dato {
                v.insert((Ramo::Utente, chiave.to_string(), nome.to_string()), d.clone());
            }
            Ok(())
        }
    }
}
