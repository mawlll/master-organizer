// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Scheda del PC», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn si_legge_a_richiesta_e_si_salva() {
    let p = Prova::nuova();
    p.innesta("scheda_pc.leggi", vec![Gruppo { titolo: "Sistema".into(), voci: vec![("Versione".into(), "Finta 1".into())] }]);
    let file = p.d.join("scheda.txt");
    p.innesta("finestra.salva_file", Some(file.clone()));
    let mut h = banco::apri("SchedaPc");
    aspetta(&mut h);
    // aprire la sezione non legge niente
    assert!(banco::sezione::<SchedaPc>(&mut h).gruppi.is_empty());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<SchedaPc>(&mut h).gruppi.len(), 1);
    premi(&mut h, &t("Copia tutto"));
    assert_eq!(banco::stato(&mut h), t("Scheda copiata: incollala dove ti serve."));
    premi(&mut h, &t("Salva in un file..."));
    assert!(std::fs::read_to_string(file).unwrap().contains("Finta 1"));
}
