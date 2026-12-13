// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Libreria musicale», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

/// Un MP3 minimo: qualche frame muto MPEG1 layer III a 128 kbit/s.
fn mp3(p: &Prova, rel: &str) -> PathBuf {
    let mut frame = vec![0u8; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    p.file_byte(rel, &frame.repeat(12))
}

#[test]
fn completa_dai_nomi_e_poi_riordina() {
    let p = Prova::nuova();
    let f = mp3(&p, "Mina - Attila (1979)/01 - Anima nera.mp3");
    let mut h = banco::apri("Musica");
    let s = banco::sezione::<Musica>(&mut h);
    s.campi.metti_testo("cartella", &p.d.display().to_string());
    s.campi.metti_spunta("rete", false);
    premi(&mut h, &t("Controlla i brani"));
    aspetta(&mut h);
    let s = banco::sezione::<Musica>(&mut h);
    assert_eq!(s.tab.len(), 1);
    assert!(s.tab.righe[0].valori[2].contains("Anima nera"), "{:?}", s.tab.righe[0].valori);
    premi(&mut h, &t("Completa gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::stato(&mut h), tf("{0} brani completati.", &[&1]));
    let letti = tag::leggi(&f).unwrap();
    assert_eq!((letti["artist"].as_str(), letti["album"].as_str()), ("Mina", "Attila"));
    premi(&mut h, &t("Riordina per artista e album..."));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("Mina"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!f.exists());
    let nuovo = organizer_core::raccolte::elenco(&p.d, "musica", true);
    assert!(nuovo.len() == 1 && nuovo[0].starts_with(p.d.join("Mina")), "{nuovo:?}");
}
