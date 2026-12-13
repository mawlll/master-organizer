// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Sposta programmi», con la finestra vera e il sistema finto.

use std::fs;

use organizer_core::ambiente::Sistema;
use organizer_core::prova::Prova;
use organizer_core::sposta_programmi::{Registrato, RegistratiFinti};

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn cerca_solo_a_richiesta_e_senza_conferma_non_sposta() {
    let p = Prova::nuova();
    let locale = p.d.join("locale");
    let cartella = locale.join("Programs").join("Acme");
    fs::create_dir_all(&cartella).unwrap();
    fs::write(cartella.join("acme.exe"), b"programma").unwrap();
    let disco = p.d.join("disco2");
    fs::create_dir_all(&disco).unwrap();
    p.ambiente("LOCALAPPDATA", locale.to_str());
    p.ambiente("APPDATA", None);
    let finti: RegistratiFinti = vec![Registrato { nome: "Acme".into(), editore: String::new(), cartella: cartella.clone() }];
    p.innesta("sposta_programmi.registrati", finti);
    p.innesta("sposta_programmi.dischi", vec![disco.display().to_string()]);
    let mut h = banco::apri("SpostaProgrammi");
    // dopo l'apertura: i caratteri restano quelli del sistema vero (sul Mac manca «☐» altrimenti)
    p.sistema(Sistema::Windows);
    aspetta(&mut h);
    assert!(banco::sezione::<SpostaProgrammi>(&mut h).tab.is_empty(), "niente ricerca all'apertura della scheda");
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<SpostaProgrammi>(&mut h);
    assert_eq!(s.tab.len(), 1);
    assert_eq!(s.disco, disco.display().to_string());
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    assert_eq!(banco::messaggio(&mut h), Some(t("Niente di spuntato.")));
    assert!(cartella.join("acme.exe").is_file());
    assert!(fs::read_dir(&disco).unwrap().next().is_none());
}
