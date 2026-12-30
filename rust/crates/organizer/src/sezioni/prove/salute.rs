// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Salute dei dischi», con la finestra vera e il sistema finto.

use std::path::PathBuf;
use std::sync::Arc;

use organizer_core::processo::TrovaFinto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn un_disco_in_pericolo_si_dice_subito() {
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|n: &str| Some(PathBuf::from(format!("/usr/sbin/{n}")))) as TrovaFinto);
    let buono = Disco { nome: "Buono".into(), tipo: "SSD".into(), byte: 1 << 30, sano: Some(true), gradi: Some(35), usura: Some(3), ore: Some(100), errori: Some(0), segnali: Vec::new() };
    let rotto = Disco { nome: "Rotto".into(), sano: Some(false), ..buono.clone() };
    p.innesta("smart.leggi", vec![buono, rotto]);
    let mut h = banco::apri("Salute");
    premi(&mut h, &t("Controllo veloce"));
    aspetta(&mut h);
    let s = banco::sezione::<Salute>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert_eq!((s.tab.righe[0].tag, s.tab.righe[1].tag), (Tag::Tieni, Tag::Problema));
    assert_eq!(s.tab.righe[0].valori[4], "35 °C");
    let testo = banco::messaggio(&mut h).unwrap();
    assert!(testo.contains("Rotto") && !testo.contains("Buono"));
}

#[test]
fn un_disco_sano_per_smart_con_errori_del_sistema_e_in_errore() {
    use organizer_core::smart::eventi::{Genere, Segnale};
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|n: &str| Some(PathBuf::from(format!("/usr/sbin/{n}")))) as TrovaFinto);
    p.innesta("smart.eventi", None::<String>);
    p.innesta("smart.nucleo", None::<String>);
    let rotto = Disco {
        nome: "Esterno".into(),
        byte: 1 << 30,
        sano: Some(true),
        errori: Some(0),
        segnali: vec![Segnale { genere: Genere::Paginazione, volte: 3507 }],
        ..Disco::default()
    };
    p.innesta("smart.leggi", vec![rotto]);
    let mut h = banco::apri("Salute");
    premi(&mut h, &t("Controllo veloce"));
    aspetta(&mut h);
    let s = banco::sezione::<Salute>(&mut h);
    assert_eq!(s.tab.righe[0].tag, Tag::Problema);
    assert_eq!(s.tab.righe[0].valori[3], t("IN ERRORE"));
    assert!(s.tab.righe[0].valori[8].contains("3507"));
    assert!(s.senza_registro);
    let testo = banco::messaggio(&mut h).unwrap();
    assert!(testo.contains("Esterno") && testo.contains("chkdsk"), "{testo}");
}
