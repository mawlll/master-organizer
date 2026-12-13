// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Spazio, con la finestra vera.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn misura_entra_sale_e_cestina() {
    let p = Prova::nuova();
    p.file("a/1.bin", &"x".repeat(1000));
    p.file("a/s/2.bin", &"x".repeat(500));
    p.file("b/3.bin", &"x".repeat(100));
    let mut h = banco::apri("Spazio");
    banco::sezione::<Spazio>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Spazio>(&mut h);
    assert_eq!(s.risultato.as_ref().unwrap().voci[0].0, "a");
    assert_eq!(s.tab.spuntati(), 0); // i file grandi nascono senza spunta
    // dentro «a» (come il doppio clic sul riquadro)
    banco::usa::<Spazio, _>(&mut h, |s, f| s.entra("a", f));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Spazio>(&mut h).campi.testo("cartella"), p.d.join("a").display().to_string());
    premi(&mut h, &t("Cartella superiore"));
    aspetta(&mut h);
    let s = banco::sezione::<Spazio>(&mut h);
    assert_eq!(s.campi.testo("cartella"), p.d.display().to_string());
    // il file piu' grande spuntato va al Cestino
    let i = s.tab.righe.iter().position(|r| r.ogg.as_ref().is_some_and(|x| x.ends_with("1.bin"))).unwrap();
    s.tab.inverti(i);
    premi(&mut h, &t("Cestina i file spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    assert!(!p.d.join("a/1.bin").exists());
    assert!(p.d.join("a/s/2.bin").exists());
}
