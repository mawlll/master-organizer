// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Integrità, con la finestra vera.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn trova_i_rotti_senza_spuntarli_e_li_cestina() {
    let p = Prova::nuova();
    p.file("rotto.zip", "questo non e' uno zip");
    p.file("nota.txt", "non si controlla");
    let mut h = banco::apri("Integrita");
    banco::sezione::<Integrita>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Integrita>(&mut h);
    assert_eq!(s.tab.len(), 1);
    let r = &s.tab.righe[0];
    assert!(r.ogg.ends_with("rotto.zip"));
    assert_eq!(r.tag, Tag::Problema);
    assert!(!r.attivo); // niente e' spuntato: decide l'utente
    assert_eq!(banco::stato(&mut h), tf("{0} file rotti o troncati.", &[&1]));
    // senza spunte non succede niente
    premi(&mut h, &t("Cestina gli spuntati"));
    assert!(p.d.join("rotto.zip").exists());
    banco::sezione::<Integrita>(&mut h).tab.inverti(0);
    premi(&mut h, &t("Cestina gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    assert!(!p.d.join("rotto.zip").exists());
    assert!(p.d.join("nota.txt").exists());
    assert!(banco::sezione::<Integrita>(&mut h).tab.is_empty()); // ricontrollo dopo il Cestino
}

#[test]
fn stato_cestino_come_python() {
    let _p = Prova::nuova();
    assert_eq!(stato_cestino(2, &[]), "Al Cestino: 2.");
    assert_eq!(stato_cestino(1, &["x".into()]), "Al Cestino: 1. Errori 1.");
}
