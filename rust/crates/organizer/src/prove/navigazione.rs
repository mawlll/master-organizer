// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del menu laterale: voci in giro, mouse e frecce.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::*;
use crate::tema::CHIARO;

fn menu() -> Navigazione {
    let voce = |chiave, testo: &str, icona| Voce { chiave, testo: testo.to_string(), icona };
    Navigazione::new(
        "Organizer",
        vec![
            ("Uno".to_string(), vec![voce(3, "Alfa", "ren"), voce(1, "Beta", "dup")]),
            ("Due".to_string(), vec![voce(7, "Gamma", "set")]),
        ],
    )
}

#[test]
fn vicina_in_giro() {
    let m = menu();
    assert_eq!(m.chiavi(), [3, 1, 7]);
    assert_eq!(m.vicina(3, 1), Some(1));
    assert_eq!(m.vicina(7, 1), Some(3));
    assert_eq!(m.vicina(3, -1), Some(7));
    assert_eq!(m.vicina(99, 1), None);
    assert_eq!(Navigazione::new("x", vec![]).vicina(0, 1), None);
}

#[test]
fn mouse_e_frecce() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(260.0, 300.0))
        .with_context_setup(crate::caratteri::installa)
        .build_ui_state(
            |ui, (m, scelte): &mut (Navigazione, Vec<usize>)| {
                if let Some(c) = m.disegna(ui, &CHIARO) {
                    scelte.push(c);
                }
            },
            (menu(), Vec::new()),
        );
    h.get_by_label("Beta").click();
    h.run();
    assert_eq!(h.state().0.corrente, Some(1));
    // il fuoco passa con le frecce, in giro; Invio sceglie
    h.get_by_label("Gamma").focus();
    h.run();
    h.key_press(egui::Key::ArrowDown);
    h.run();
    assert!(h.get_by_label("Alfa").is_focused());
    h.key_press(egui::Key::ArrowUp);
    h.run();
    assert!(h.get_by_label("Gamma").is_focused());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().1, [1, 7]);
    assert_eq!(h.state().0.corrente, Some(7));
    // intestazioni in maiuscolo
    h.get_by_label("UNO");
    h.get_by_label("DUE");
}

#[test]
fn gruppo_chiuso_nasconde_le_voci_e_le_frecce_le_saltano() {
    let mut m = menu();
    m.alterna(0);
    assert_eq!(m.visibili(), [7]);
    // chiuso ma con la voce scelta dentro: quella resta
    m.corrente = Some(1);
    assert_eq!(m.visibili(), [1, 7]);
    assert_eq!(m.vicina(7, 1), Some(1));
    // le chiavi restano tutte (ricerca, Home)
    assert_eq!(m.chiavi(), [3, 1, 7]);
    m.alterna(0);
    assert_eq!(m.visibili(), [3, 1, 7]);
    // gruppo che non c'e': niente
    m.alterna(9);
    assert!(m.chiusi.is_empty());
}

#[test]
fn gruppi_chiusi_salvati_e_riletti() {
    let mut m = menu();
    m.alterna(1);
    assert_eq!(m.chiusi_in_testo(), "1");
    let mut altro = menu();
    altro.metti_chiusi(&m.chiusi_in_testo());
    assert_eq!(altro.chiusi, m.chiusi);
    // testo rovinato o gruppi che non ci sono piu': ignorati
    altro.metti_chiusi("x, 0 ,7,,-1");
    assert_eq!(altro.chiusi.iter().copied().collect::<Vec<_>>(), [0]);
    altro.metti_chiusi("");
    assert!(altro.chiusi.is_empty());
}

#[test]
fn clic_sull_intestazione_chiude_e_riapre() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(260.0, 300.0))
        .with_context_setup(crate::caratteri::installa)
        .build_ui_state(
            |ui, m: &mut Navigazione| {
                m.disegna(ui, &CHIARO);
            },
            menu(),
        );
    h.get_by_label("UNO").click();
    h.run();
    assert!(h.state().chiusi.contains(&0));
    assert!(h.query_by_label("Alfa").is_none());
    assert!(h.query_by_label("Beta").is_none());
    h.get_by_label("Gamma");
    // da tastiera: fuoco sull'intestazione e Invio la riapre
    h.get_by_label("UNO").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.state().chiusi.is_empty());
    h.get_by_label("Alfa");
}
