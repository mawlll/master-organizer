// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «File bloccati», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn dice_chi_tiene_il_file_e_non_tocca_il_sistema() {
    let p = Prova::nuova();
    let file = p.file("a.txt", "x");
    let uno = Programma { pid: 4_000_000_000, nome: "Scrittore".into(), file: vec![file.clone()], ..Programma::default() };
    p.innesta("bloccati.chi_usa", vec![uno.clone(), Programma { pid: 4, nome: "Nucleo".into(), sistema: true, ..Programma::default() }]);
    let mut h = banco::apri("Bloccati");
    premi(&mut h, &t("Chi lo usa?"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli un file o una cartella che esiste."));
    banco::ok(&mut h);
    banco::sezione::<Bloccati>(&mut h).campi.metti_testo("cosa", &file.display().to_string());
    premi(&mut h, &t("Chi lo usa?"));
    aspetta(&mut h);
    let s = banco::sezione::<Bloccati>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert!(s.tab.righe[1].bloccato && s.tab.righe[1].tag == Tag::Spento);
    s.tab.tutti(true);
    premi(&mut h, &t("Chiedi di chiudersi"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains("Scrittore") && !domanda.contains("Nucleo"), "{domanda}");
}
