// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! `terzi`: riscrive in `THIRD_PARTY.md` la tabella delle librerie Rust compilate nel programma,
//! leggendo `cargo metadata`. La parte sopra la tabella (programmi esterni) resta com'e'.

use std::path::Path;
use std::process::Command;

/// L'intestazione della tabella: tutto quello che segue si rigenera.
const TESTA: &str = "| Crate | Version | License |\n|---|---|---|\n";

/// Il testo nuovo del file: la parte prima della tabella resta, le righe si rifanno.
pub fn aggiorna(testo: &str, metadata: &str) -> Result<String, String> {
    let testo = &testo.replace("\r\n", "\n"); // git su Windows puo' averlo estratto cosi'
    let fine = testo.find(TESTA).ok_or("intestazione della tabella non trovata in THIRD_PARTY.md")? + TESTA.len();
    let m: serde_json::Value = serde_json::from_str(metadata).map_err(|e| e.to_string())?;
    let mut righe: Vec<(String, String, String)> = m["packages"]
        .as_array()
        .ok_or("cargo metadata senza packages")?
        .iter()
        .filter(|p| !p["source"].is_null()) // solo quelle di terzi, non le nostre
        .map(|p| {
            let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
            let licenza = p["license"].as_str().unwrap_or("see crate").replace('|', "/");
            (s("name"), s("version"), licenza)
        })
        .collect();
    righe.sort_by(|a, b| (a.0.to_lowercase(), &a.1).cmp(&(b.0.to_lowercase(), &b.1)));
    let mut nuovo = testo[..fine].to_string();
    for (n, v, l) in righe {
        nuovo.push_str(&format!("| {n} | {v} | {l} |\n"));
    }
    Ok(nuovo)
}

pub fn main(radice: &Path) -> u8 {
    let cargo = organizer_core::ambiente::variabile("CARGO").unwrap_or_else(|| "cargo".into());
    let uscita = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--features", "organizer-core/tutto"])
        .current_dir(radice)
        .output();
    let file = radice.join("..").join("THIRD_PARTY.md");
    let esito = uscita
        .map_err(|e| e.to_string())
        .and_then(|u| String::from_utf8(u.stdout).map_err(|e| e.to_string()))
        .and_then(|meta| {
            let testo = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
            aggiorna(&testo, &meta)
        })
        .and_then(|nuovo| std::fs::write(&file, nuovo).map_err(|e| e.to_string()));
    match esito {
        Ok(()) => {
            println!("THIRD_PARTY.md aggiornato");
            0
        }
        Err(e) => {
            eprintln!("terzi: {e}");
            1
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn rifa_solo_la_tabella_e_salta_le_nostre() {
        let testo = format!("# T\n\nprogrammi\n\n{TESTA}| vecchia | 0 | X |\n");
        let meta = r#"{"packages":[
            {"name":"zeta","version":"1.0.0","license":"MIT","source":"registry"},
            {"name":"Alfa","version":"2.0.0","license":null,"source":"registry"},
            {"name":"organizer","version":"0.13.0","license":"GPL","source":null}]}"#;
        let nuovo = aggiorna(&testo, meta).unwrap();
        assert!(nuovo.starts_with("# T\n\nprogrammi\n"));
        assert!(!nuovo.contains("vecchia") && !nuovo.contains("organizer"));
        assert!(nuovo.ends_with("| Alfa | 2.0.0 | see crate |\n| zeta | 1.0.0 | MIT |\n"));
        assert!(aggiorna("niente", meta).is_err());
    }
}
