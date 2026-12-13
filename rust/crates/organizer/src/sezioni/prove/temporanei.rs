// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Temporanei e cache», con la finestra vera e il sistema finto.

use std::time::Duration;

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn misura_e_pulisce_solo_gli_spuntati() {
    let p = Prova::nuova();
    let a = p.file("a/x.tmp", "12345");
    let b = p.file("b/y.tmp", "123");
    let posto = |nome: &str, c: &str, consigliato| Posto {
        nome: nome.into(),
        effetto: "niente".into(),
        cartelle: vec![p.d.join(c)],
        eta: Duration::ZERO,
        consigliato,
        byte: 0,
        file: 0,
    };
    p.innesta("temporanei.posti", vec![posto("Primo", "a", true), posto("Secondo", "b", false)]);
    let mut h = banco::apri("Temporanei");
    premi(&mut h, &t("Guarda quanto occupano"));
    aspetta(&mut h);
    let s = banco::sezione::<Temporanei>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert_eq!(s.tab.righe.iter().map(|r| r.attivo).collect::<Vec<_>>(), [true, false]);
    premi(&mut h, &t("Pulisci gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains("Primo"));
    assert!(a.exists()); // prima del si' niente
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!a.exists() && b.exists());
}
