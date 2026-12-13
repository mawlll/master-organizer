// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Confronto, con la finestra vera.

use std::fs;

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn prepara(p: &Prova) -> banco::Finestra {
    p.file("A/uguale.txt", "stesso");
    p.file("B/uguale.txt", "stesso");
    p.file("A/sub/nuovo.txt", "nuovo");
    p.file("A/cambiato.txt", "versione di A");
    p.file("B/cambiato.txt", "B vecchia");
    p.file("B/extra.txt", "solo in B");
    let mut h = banco::apri("Confronto");
    let s = banco::sezione::<Confronto>(&mut h);
    s.campi.metti_testo("cartella", &p.d.join("A").display().to_string());
    s.campi.metti_testo("cartella2", &p.d.join("B").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    h
}

fn indice(s: &Confronto, stato: &str) -> usize {
    s.tab.righe.iter().position(|r| r.valori[0] == t(stato)).unwrap()
}

#[test]
fn confronta_e_copia_gli_spuntati() {
    let p = Prova::nuova();
    let mut h = prepara(&p);
    let s = banco::sezione::<Confronto>(&mut h);
    assert_eq!(s.tab.len(), 3);
    assert_eq!(s.tab.spuntati(), 0); // niente spuntato da solo
    assert!(banco::stato(&mut h).contains("1 uguali"), "{}", banco::stato(&mut h));
    let s = banco::sezione::<Confronto>(&mut h);
    let a = indice(s, "solo in A");
    let b = indice(s, "solo in B");
    s.tab.inverti(a);
    s.tab.inverti(b);
    premi(&mut h, &t("Copia gli spuntati nell'altra cartella"));
    assert!(banco::messaggio(&mut h).unwrap().contains('2'));
    banco::si(&mut h);
    aspetta(&mut h); // copia
    aspetta(&mut h); // confronto rifatto
    assert!(p.d.join("B/sub/nuovo.txt").exists());
    assert!(p.d.join("A/extra.txt").exists());
    assert_eq!(fs::read_to_string(p.d.join("B/cambiato.txt")).unwrap(), "B vecchia"); // mai sovrascritto
    assert_eq!(banco::sezione::<Confronto>(&mut h).tab.len(), 1); // resta solo il diverso
}

#[test]
fn specchio_degli_spuntati() {
    let p = Prova::nuova();
    let mut h = prepara(&p);
    let s = banco::sezione::<Confronto>(&mut h);
    s.tab.tutti(true);
    premi(&mut h, &t("Specchio: rendi B uguale ad A (spuntati)"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains(&t("\n\nA non viene toccata.").trim().to_string()), "{domanda}");
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    assert!(p.d.join("B/sub/nuovo.txt").exists());
    assert_eq!(fs::read_to_string(p.d.join("B/cambiato.txt")).unwrap(), "versione di A");
    assert!(!p.d.join("B/extra.txt").exists());
    assert!(p.d.join("A/cambiato.txt").exists()); // A non si tocca
    assert!(banco::sezione::<Confronto>(&mut h).tab.is_empty());
}

#[test]
fn opzioni_cambiate_non_si_esegue() {
    let p = Prova::nuova();
    let mut h = prepara(&p);
    let s = banco::sezione::<Confronto>(&mut h);
    s.tab.tutti(true);
    s.campi.metti_spunta("a_fondo", true);
    premi(&mut h, &t("Copia gli spuntati nell'altra cartella"));
    assert!(banco::messaggio(&mut h).unwrap().contains("rifalla"));
    assert!(!p.d.join("B/sub/nuovo.txt").exists());
}
