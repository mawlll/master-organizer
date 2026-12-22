// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I telefoni abilitati. Si aggiungono solo con un invito valido e si possono revocare uno per uno.

use std::fs;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::base::{Errore, Esito};
use crate::lingua::t;

use super::{da_esadecimale, in_esadecimale, scrivi_intero, uguali};

/// Quanti telefoni al massimo: un telefono in piu' di quelli che servono e' una porta in piu'.
pub const MASSIMO: usize = 16;
const LUNGHEZZA_NOME: usize = 40;

static UNA_ALLA_VOLTA: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispositivo {
    pub nome: String,
    /// la chiave pubblica, in esadecimale
    pub chiave: String,
    /// secondi dal 1970
    pub aggiunto: u64,
    #[serde(default)]
    pub ultimo: u64,
    #[serde(default)]
    pub revocato: bool,
    /// marca e modello detti dal telefono. Il nome resta quello dell'abbinamento: da' il nome alla
    /// cartella del backup.
    #[serde(default)]
    pub modello: String,
}

impl Dispositivo {
    /// Come mostrarlo a chi usa il PC: il modello, con il nome se dice qualcosa in piu'.
    pub fn etichetta(&self) -> String {
        if self.modello.is_empty() {
            self.nome.clone()
        } else if self.modello.contains(&self.nome) {
            self.modello.clone()
        } else {
            format!("{}  ·  {}", self.nome, self.modello)
        }
    }
}

fn ora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Il nome che il telefono dice di avere: senza caratteri di controllo e di direzione, corto.
/// Lo sceglie chi scansiona il QR: si mostra a chi usa il PC, quindi non e' fidato.
pub fn nome_pulito(nome: &str) -> String {
    let p = senza_trucchi(nome, LUNGHEZZA_NOME);
    if p.is_empty() { t("Telefono") } else { p }
}

fn senza_trucchi(testo: &str, quanti: usize) -> String {
    let p: String = testo
        .chars()
        .filter(|c| {
            let n = *c as u32;
            !c.is_control() && !matches!(n, 0x200b..=0x200f | 0x2028..=0x202e | 0x2066..=0x2069 | 0x061c | 0xfeff)
        })
        .take(quanti)
        .collect();
    p.trim().to_string()
}

fn file() -> std::io::Result<std::path::PathBuf> {
    Ok(super::cartella()?.join("dispositivi.json"))
}

fn leggi() -> Esito<Vec<Dispositivo>> {
    match fs::read(file()?) {
        Ok(byte) => serde_json::from_slice(&byte).map_err(|_| Errore::esecuzione("dispositivi.json rotto")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn scrivi(v: &[Dispositivo]) -> Esito<()> {
    let byte = serde_json::to_vec_pretty(v).map_err(|e| Errore::esecuzione(e.to_string()))?;
    Ok(scrivi_intero(&file()?, &byte)?)
}

/// Tutti, anche i revocati (la scheda del PC li mostra).
pub fn elenco() -> Vec<Dispositivo> {
    let _t = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    leggi().unwrap_or_default()
}

/// Il telefono con questa chiave, se e' abilitato (non revocato).
pub fn abilitato(chiave: &[u8]) -> Option<Dispositivo> {
    let _t = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    // un file rotto = nessuno entra (si fallisce chiusi)
    let v = leggi().ok()?;
    v.into_iter().find(|d| !d.revocato && da_esadecimale(&d.chiave).is_some_and(|k| uguali(&k, chiave)))
}

/// Aggiunge un telefono (o lo riabilita, se era stato revocato: stessa chiave = stesso telefono).
pub fn aggiungi(nome: &str, chiave: &[u8]) -> Esito<Dispositivo> {
    if chiave.len() != 32 {
        return Err(Errore::valore("chiave del telefono: servono 32 byte"));
    }
    let _t = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = leggi()?;
    let hex = in_esadecimale(chiave);
    if let Some(d) = v.iter_mut().find(|d| d.chiave == hex) {
        d.revocato = false;
        d.nome = nome_pulito(nome);
        d.ultimo = ora();
        let fatto = d.clone();
        scrivi(&v)?;
        return Ok(fatto);
    }
    if v.iter().filter(|d| !d.revocato).count() >= MASSIMO {
        return Err(Errore::valore(t("Troppi telefoni abilitati: revocane uno prima.")));
    }
    let d = Dispositivo { nome: nome_pulito(nome), chiave: hex, aggiunto: ora(), ultimo: ora(), revocato: false, modello: String::new() };
    v.push(d.clone());
    scrivi(&v)?;
    Ok(d)
}

/// Revoca un telefono: da ora non entra piu'. `true` se c'era.
pub fn revoca(chiave_esadecimale: &str) -> Esito<bool> {
    let _t = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = leggi()?;
    let mut trovato = false;
    for d in v.iter_mut().filter(|d| d.chiave == chiave_esadecimale) {
        d.revocato = true;
        trovato = true;
    }
    if trovato {
        scrivi(&v)?;
    }
    Ok(trovato)
}

/// Annota l'ultima volta che il telefono si e' collegato (non e' un errore se non riesce).
pub fn visto(chiave_esadecimale: &str, modello: &str) {
    let _t = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut v) = leggi() {
        if let Some(d) = v.iter_mut().find(|d| d.chiave == chiave_esadecimale) {
            d.ultimo = ora();
            let modello = senza_trucchi(modello, 80);
            if !modello.is_empty() {
                d.modello = modello;
            }
        }
        let _ = scrivi(&v);
    }
}
