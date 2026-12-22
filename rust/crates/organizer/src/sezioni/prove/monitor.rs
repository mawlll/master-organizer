// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Monitor hardware» e del widget, con sensori finti.

use organizer_core::sensori::{Caldo, Gpu, Volume};

use super::*;
use crate::banco::{self, aspetta, premi};

fn finta() -> Lettura {
    Lettura {
        cpu_nome: "Processore di prova".into(),
        cpu: 42.0,
        nuclei: vec![10.0, 90.0],
        ram_usata: 8 << 30,
        ram_totale: 16 << 30,
        gpu: vec![Gpu { nome: "Scheda di prova".into(), uso: Some(12.0), gradi: Some(50.0), ..Gpu::default() }],
        volumi: vec![Volume { nome: "C:\\".into(), totale: 100 << 30, libero: 40 << 30, lettura: 1, scrittura: 2 }],
        dischi: vec![Caldo { nome: "Disco di prova".into(), gradi: 33, ..Default::default() }],
        giu: 1000.0,
        su: 10.0,
        acceso: 3600,
        ..Lettura::default()
    }
}

#[test]
fn parte_solo_col_pulsante_e_mostra_le_misure() {
    let p = Prova::nuova();
    p.innesta("sensori.lettura", finta());
    let mut h = banco::apri("Monitor");
    assert!(banco::sezione::<Monitor>(&mut h).letture.ultima.is_none());
    premi(&mut h, &t("Avvia monitor"));
    aspetta(&mut h);
    for _ in 0..50 {
        if banco::sezione::<Monitor>(&mut h).letture.ultima.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        h.run_ok();
    }
    assert_eq!(banco::sezione::<Monitor>(&mut h).letture.ultima, Some(finta()));
}

#[test]
fn le_scelte_del_widget_si_salvano_senza_perdere_la_posizione() {
    let _p = Prova::nuova();
    assert_eq!(Scelte::leggi(), Scelte::default());
    let s = Scelte { gpu: false, sopra: false, ..Scelte::default() };
    s.salva().unwrap();
    assert_eq!(Scelte::leggi(), s);
    assert!(!widget::aperto(None));
}

use organizer_core::prova::Prova;
