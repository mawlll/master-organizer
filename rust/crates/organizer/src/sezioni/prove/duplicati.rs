// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Duplicati, con la finestra vera.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn png(p: &Prova, nome: &str, lato: u32) {
    let img = image::RgbImage::from_fn(lato, lato, |x, y| {
        let (u, v) = (x * 64 / lato, y * 64 / lato);
        image::Rgb([(u * 4) as u8, (v * 4) as u8, if (u / 8 + v / 8) % 2 == 0 { 30 } else { 220 }])
    });
    img.save(p.d.join(nome)).unwrap();
}

#[test]
fn contenuto_tieni_il_selezionato_e_cestina() {
    let p = Prova::nuova();
    p.file("a/uno.txt", "stesso contenuto");
    p.file("b/due.txt", "stesso contenuto");
    p.file("c/altro.txt", "diverso");
    let mut h = banco::apri("Duplicati");
    banco::sezione::<Duplicati>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Duplicati>(&mut h);
    assert_eq!(s.gruppi.len(), 1);
    assert_eq!(s.tab.len(), 2);
    let primo = &s.tab.righe[0];
    assert_eq!((primo.tag, primo.bloccato, primo.attivo), (Tag::Tieni, true, false));
    assert_eq!(primo.valori[3], t("da tenere"));
    assert!(s.tab.righe[1].attivo);
    let tenuto = s.gruppi[0].tieni.clone();
    assert!(banco::stato(&mut h).starts_with(&tf("{0} gruppi, {1} doppioni", &[&1, &1])));
    // nessuna riga scelta: lo dice
    premi(&mut h, &t("Tieni il selezionato"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    // tiene l'altro: l'elenco si rifa' e resta valido per «Cestina»
    let s = banco::sezione::<Duplicati>(&mut h);
    s.tab.seleziona(1);
    premi(&mut h, &t("Tieni il selezionato"));
    let s = banco::sezione::<Duplicati>(&mut h);
    let nuovo = s.gruppi[0].tieni.clone();
    assert_ne!(nuovo, tenuto);
    assert_eq!(s.tab.righe[0].ogg.1, nuovo);
    premi(&mut h, &t("Cestina gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(nuovo.exists());
    assert!(!tenuto.exists());
    assert!(p.d.join("c/altro.txt").exists());
    assert!(banco::sezione::<Duplicati>(&mut h).gruppi.is_empty()); // ricerca rifatta
}

#[test]
fn seconda_cartella_obbligatoria_e_soglia_numero() {
    let p = Prova::nuova();
    let mut h = banco::apri("Duplicati");
    let s = banco::sezione::<Duplicati>(&mut h);
    s.campi.metti_testo("cartella", &p.d.display().to_string());
    s.campi.metti_indice("modo", 4);
    premi(&mut h, &t("Avvia ricerca"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("seconda cartella")));
    banco::ok(&mut h);
    let s = banco::sezione::<Duplicati>(&mut h);
    s.campi.metti_indice("modo", 5);
    s.campi.metti_testo("soglia", "molto");
    premi(&mut h, &t("Avvia ricerca"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("La somiglianza è un numero da 0 a 12."));
}

#[test]
fn foto_simili_affiancate() {
    let p = Prova::nuova();
    png(&p, "grande.png", 128);
    png(&p, "piccola.png", 64);
    let mut h = banco::apri("Duplicati");
    let s = banco::sezione::<Duplicati>(&mut h);
    s.campi.metti_testo("cartella", &p.d.display().to_string());
    s.campi.metti_indice("modo", 5);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Duplicati>(&mut h);
    assert_eq!(s.gruppi.len(), 1);
    assert!(s.gruppi[0].tieni.ends_with("grande.png")); // si tiene la piu' grande
    assert!(s.tab.righe[0].valori[3].starts_with(&t("da tenere, ")));
    s.tab.seleziona(1);
    premi(&mut h, &t("Vedi le foto del gruppo"));
    aspetta(&mut h);
    let s = banco::sezione::<Duplicati>(&mut h);
    let a = s.affiancate.as_ref().unwrap();
    assert_eq!(a.foto.len(), 2);
    assert_eq!(a.foto[0].pixel.as_ref().map(|x| (x.0, x.1)), Some((128, 128)));
    assert!(a.foto[0].testo.starts_with(&t("DA TENERE\n")));
    assert_eq!(a.altre, 0);
}
