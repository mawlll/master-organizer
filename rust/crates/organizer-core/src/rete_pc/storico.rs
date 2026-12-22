// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le prove di velocita' passate: quando, quanto e con quale servizio. Restano su questo computer;
//! l'indirizzo, il gestore della linea e il server non si salvano.

use serde_json::{Value, json};

use crate::base::{Errore, Esito};
use crate::{ambiente, condiviso};

use super::velocita::Prova;

/// Quante prove si tengono.
pub const MASSIMO: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Voce {
    /// secondi dal 1970
    pub quando: i64,
    pub ritardo: Option<f64>,
    /// byte al secondo
    pub giu: f64,
    pub su: f64,
    pub servizio: String,
}

fn file() -> std::path::PathBuf {
    ambiente::cartella_dati().join("velocita.json")
}

/// Dalla piu' vecchia. Un file che non c'e' e' uno storico vuoto.
pub fn leggi() -> Esito<Vec<Voce>> {
    let testo = match std::fs::read_to_string(file()) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let v: Value = serde_json::from_str(&testo).map_err(|e| Errore::valore(format!("velocita.json: {e}")))?;
    let banda = |x: &Value| x.as_f64().filter(|n| n.is_finite() && *n >= 0.0);
    let voci = v.as_array().into_iter().flatten().filter_map(|x| {
        Some(Voce {
            quando: x["quando"].as_i64()?,
            ritardo: banda(&x["ritardo"]),
            giu: banda(&x["giu"])?,
            su: banda(&x["su"])?,
            servizio: x["servizio"].as_str().unwrap_or_default().chars().take(20).collect(),
        })
    });
    Ok(voci.collect())
}

/// Aggiunge una prova e torna lo storico di adesso.
pub fn aggiungi(p: &Prova, quando: i64, servizio: &str) -> Esito<Vec<Voce>> {
    condiviso::sotto_lucchetto(&file(), || {
        // un file rovinato si rifa': perdere lo storico e' meglio che non salvare piu'
        let mut v = leggi().unwrap_or_default();
        v.push(Voce { quando, ritardo: p.ritardo, giu: p.giu, su: p.su, servizio: servizio.to_string() });
        let via = v.len().saturating_sub(MASSIMO);
        v.drain(..via);
        let testo: Vec<Value> = v
            .iter()
            .map(|x| json!({ "quando": x.quando, "ritardo": x.ritardo, "giu": x.giu, "su": x.su, "servizio": x.servizio }))
            .collect();
        condiviso::scrivi(&file(), &Value::from(testo).to_string())?;
        Ok(v)
    })?
}

pub fn cancella() -> Esito<()> {
    match std::fs::remove_file(file()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova as Banco;

    #[test]
    fn si_tengono_le_ultime_e_senza_indirizzi() {
        let _p = Banco::nuova();
        assert_eq!(leggi().unwrap(), []);
        let p = Prova { ritardo: Some(9.0), giu: 1000.0, su: 500.0, ip: "192.0.2.3".into(), paese: "Gestore".into(), ..Prova::default() };
        for i in 0..MASSIMO as i64 + 3 {
            aggiungi(&p, i, "Ookla").unwrap();
        }
        let v = leggi().unwrap();
        assert_eq!((v.len(), v[0].quando, v[0].giu, v[0].servizio.as_str()), (MASSIMO, 3, 1000.0, "Ookla"));
        let scritto = std::fs::read_to_string(file()).unwrap();
        assert!(!scritto.contains("192.0.2.3") && !scritto.contains("Gestore"));
        cancella().unwrap();
        cancella().unwrap();
        assert_eq!(leggi().unwrap(), []);
    }
}
