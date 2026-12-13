// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Filigrana», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn mette_il_logo_su_tutte() {
    let p = Prova::nuova();
    let logo = p.t.join("logo.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])).save(&logo).unwrap();
    for n in ["a.png", "b.png"] {
        image::RgbImage::new(60, 40).save(p.d.join(n)).unwrap();
    }
    let mut h = banco::apri("Filigrana");
    let s = banco::sezione::<Filigrana>(&mut h);
    s.campi.metti_testo("cartella", &p.d.display().to_string());
    s.campi.metti_indice("segno", 1);
    premi(&mut h, &t("Elenca i file"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Filigrana>(&mut h).tab.len(), 2);
    premi(&mut h, &t("Esegui sugli spuntati"));
    assert!(banco::messaggio(&mut h).is_some()); // manca il logo
    banco::ok(&mut h);
    banco::sezione::<Filigrana>(&mut h).campi.metti_testo("logo", &logo.display().to_string());
    premi(&mut h, &t("Esegui sugli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::stato(&mut h), tf("Filigrana messa su {0} file.", &[&2]));
    assert!(filigrana::cartella_risultati(&p.d).join("b.png").is_file());
}

#[test]
fn il_colore_si_ricorda_e_il_carattere_di_riserva_c_e() {
    let _p = Prova::nuova();
    let s = Filigrana { colore: [1, 2, 255], ..Filigrana::default() };
    let mut altra = Filigrana::default();
    altra.metti_valori(&s.valori(false), false);
    assert_eq!(altra.colore, [1, 2, 255]);
    let mut storto = Map::new();
    storto.insert("colore".into(), Value::String("è!zz".into()));
    altra.metti_valori(&storto, false);
    assert_eq!(altra.colore, [1, 2, 255]);
    assert!(riserva().len() > 1000);
    assert!(altra.scelte().is_err()); // testo vuoto
}
