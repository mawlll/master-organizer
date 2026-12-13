// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «PDF ricercabili», con la finestra vera e il sistema finto.

use std::sync::Arc;

use organizer_core::processo::TrovaFinto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn elenca_le_foto_e_senza_tesseract_lo_dice() {
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|_: &str| None) as TrovaFinto);
    image::RgbImage::new(20, 20).save(p.d.join("ricevuta.png")).unwrap();
    p.file("rotto.pdf", "non e' un pdf");
    let mut h = banco::apri("Ocr");
    let s = banco::sezione::<Ocr>(&mut h);
    s.campi.metti_testo("cartella", &p.d.display().to_string());
    s.campi.metti_spunta("immagini", true);
    premi(&mut h, &t("Anteprima"));
    aspetta(&mut h);
    let s = banco::sezione::<Ocr>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert!(s.tab.righe.iter().any(|r| r.valori[0] == "ricevuta.png" && r.attivo));
    assert!(s.tab.righe.iter().any(|r| r.valori[0] == "rotto.pdf" && r.bloccato));
    if ocr::trova_tesseract().is_some() {
        return; // installato in una cartella di sistema: la mancanza non si puo' fingere
    }
    premi(&mut h, &t("Rendi ricercabili gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(TESSERACT.nome));
}

#[test]
fn la_lingua_parte_da_quella_del_programma() {
    let p = Prova::nuova();
    p.lingua("de");
    assert_eq!(Ocr::default().campi.scelta("lingua"), "Deutsch");
}
