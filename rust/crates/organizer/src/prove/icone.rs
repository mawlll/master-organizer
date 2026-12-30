// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi delle icone: stessa tabella di interfaccia.py, disegno senza arresti.

use std::path::PathBuf;

use super::*;

fn numeri(testo: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut attuale = String::new();
    for c in testo.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || (c == '.' && !attuale.is_empty()) {
            attuale.push(c);
        } else if !attuale.is_empty() {
            out.push(attuale.parse::<f32>().unwrap());
            attuale.clear();
        }
    }
    out
}

fn di_rust(forme: &[Forma]) -> (String, Vec<f32>) {
    let mut tipi = String::new();
    let mut n = Vec::new();
    for f in forme {
        match *f {
            Forma::Linea(p) => {
                tipi.push('l');
                for &(x, y) in p {
                    n.extend([x, y]);
                }
            }
            Forma::Rettangolo(a, b, c, d, r) => {
                tipi.push('r');
                n.extend([a, b, c, d, r]);
            }
            Forma::Cerchio(x, y, r) => {
                tipi.push('c');
                n.extend([x, y, r]);
            }
        }
    }
    (tipi, n)
}

#[test]
fn stessa_tabella_di_interfaccia_py() {
    let py = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../strumenti/interfaccia.py");
    let Ok(testo) = std::fs::read_to_string(&py) else {
        return; // sorgente Python assente: niente da confrontare
    };
    let testo = testo.replace("\r\n", "\n"); // copia di lavoro con fine riga di Windows
    let inizio = testo.find("ICONE = {").unwrap();
    let fine = inizio + testo[inizio..].find("\n}\n").unwrap();
    let blocco = &testo[inizio + "ICONE = {".len()..fine];
    // le voci di Python, nell'ordine: "nome": [...]
    let mut voci: Vec<(String, String)> = Vec::new();
    for pezzo in blocco.split("\n    \"").skip(1) {
        let (nome, resto) = pezzo.split_once("\":").unwrap();
        voci.push((nome.to_string(), resto.to_string()));
    }
    // dopo quelle di Python vengono solo le icone delle sezioni nuove di Rust
    let solo_rust: Vec<&str> = ICONE.iter().skip(voci.len()).map(|(n, _)| *n).collect();
    assert_eq!(solo_rust, ["upd", "vid", "aud", "hom", "chp", "dsk", "key", "rep", "hrg", "ocr", "wat", "mus", "pcs", "net", "hrt", "brm", "pwr", "lck", "box", "inf", "web", "syn", "bak", "ond", "scr", "spi", "bus", "nuv", "tel", "qua", "wdg", "rec", "spp", "agg", "mac", "gio", "fre", "fsr", "prz", "sct", "sal"], "numero di icone diverso");
    for ((nome_py, corpo), (nome, forme)) in voci.iter().zip(ICONE) {
        assert_eq!(nome_py, nome);
        let tipi_py: String = corpo.match_indices("(\"").map(|(i, _)| corpo[i + 2..i + 3].to_string()).collect();
        let (tipi, n) = di_rust(forme);
        assert_eq!(tipi_py, tipi, "{nome}: forme diverse");
        assert_eq!(numeri(corpo), n, "{nome}: numeri diversi");
    }
}

#[test]
fn ogni_sezione_ha_la_sua_icona() {
    let mut viste = std::collections::HashMap::new();
    for (titolo, icona) in crate::app::GRUPPI_MENU.iter().flat_map(|(_, voci)| voci.iter()) {
        assert!(!forme(icona).is_empty(), "{titolo}: l'icona {icona} non esiste");
        if let Some(altra) = viste.insert(icona, titolo) {
            panic!("{titolo} e {altra} hanno la stessa icona");
        }
    }
}

#[test]
fn ogni_icona_si_disegna() {
    let ctx = egui::Context::default();
    let mut uscita = ctx.run_ui(egui::RawInput::default(), |ui| {
        for (nome, _) in ICONE {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            disegna(ui.painter(), rect, nome, Color32::WHITE);
        }
        // nome sconosciuto, quadrato vuoto: niente
        disegna(ui.painter(), Rect::from_min_size(Pos2::ZERO, egui::vec2(0.0, 10.0)), "ren", Color32::WHITE);
        disegna(ui.painter(), Rect::from_min_size(Pos2::ZERO, egui::vec2(18.0, 18.0)), "manca", Color32::WHITE);
    });
    uscita.textures_delta.clear(); // nessun disegnatore: i caratteri caricati si buttano
    assert!(forme("manca").is_empty());
    assert_eq!(forme("clk").len(), 2);
    assert!((spessore(24.0) - 1.7).abs() < 1e-6);
    assert_eq!(spessore(4.0), 1.0);
}
