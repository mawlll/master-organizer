// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Analisi, con la finestra vera.

use organizer_core::prova::Prova;

use egui_kittest::kittest::Queryable as _;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn analizza_ed_esporta() {
    let p = Prova::nuova();
    p.file("a.txt", "1234");
    p.file("sotto/b.pdf", "12");
    let mut h = banco::apri("Analisi");
    // cartella vuota: avviso, nessun lavoro
    premi(&mut h, &t("Avvia ricerca"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("cartella")));
    banco::ok(&mut h);
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Analisi>(&mut h);
    let prime: Vec<&str> = s.tab.righe.iter().map(|r| r.valori[0].as_str()).collect();
    assert!(prime.contains(&".txt") && prime.contains(&".pdf"), "{prime:?}");
    let divisore = t("--- file più grandi ---");
    assert!(prime.contains(&divisore.as_str()));
    assert_eq!(s.tab.spuntati(), 0); // tutto bloccato: niente da eseguire
    assert!(banco::stato(&mut h).starts_with("2 file"));
    let csv = p.t.join("analisi.csv");
    p.innesta("finestra.salva_file", Some(csv.clone()));
    // due «Esporta CSV» come in Python: quello della barra (l'analisi intera) e quello sotto l'elenco
    let scritta = t("Esporta CSV");
    let primo = h.get_all_by_role_and_label(egui::Role::Button, &scritta).next().unwrap();
    primo.click();
    h.run_ok();
    let testo = std::fs::read_to_string(&csv).unwrap();
    assert!(testo.contains(".txt"), "{testo}");
}
