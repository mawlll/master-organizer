// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Nomi problematici, con la finestra vera.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn trova_rinomina_e_cestina_i_vuoti() {
    let p = Prova::nuova();
    // «a.» finisce con un punto: si crea solo con la forma lunga
    // (la cartella in forma lunga, poi il nome: «assoluto» toglierebbe il punto come abspath)
    let sep = std::path::MAIN_SEPARATOR;
    std::fs::write(format!("{}{sep}a.", nomi::lungo(&p.d.display().to_string())), "x").unwrap();
    p.file("vuoto.txt", "");
    p.file("buono.txt", "ok");
    let mut h = banco::apri("Nomi");
    banco::sezione::<Nomi>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Nomi>(&mut h);
    assert_eq!(s.tab.len(), 2);
    let punto = s.tab.righe.iter().find(|r| r.valori[0] == "a.").unwrap();
    assert_eq!(punto.valori[2], "a");
    assert!(punto.attivo);
    let vuoto = s.tab.righe.iter().find(|r| r.valori[0] == "vuoto.txt").unwrap();
    assert_eq!(vuoto.valori[2], t("nel Cestino"));
    assert!(!vuoto.attivo && !vuoto.bloccato); // si puo' spuntare, ma non lo e'
    assert_eq!(banco::stato(&mut h), tf("{0} trovati.", &[&2]));
    let s = banco::sezione::<Nomi>(&mut h);
    let i = s.tab.righe.iter().position(|r| r.valori[0] == "vuoto.txt").unwrap();
    s.tab.inverti(i);
    premi(&mut h, &t("Sistema gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(p.d.join("a").is_file());
    assert!(!p.d.join("vuoto.txt").exists());
    assert!(p.d.join("buono.txt").exists());
    assert_eq!(banco::stato(&mut h), t("Nessun nome problematico."));
}
