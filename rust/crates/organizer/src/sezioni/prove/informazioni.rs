// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della scheda Informazioni.

use std::sync::{Arc, Mutex};

use egui_kittest::kittest::Queryable;
use organizer_core::prova::Prova;
use organizer_core::{scorciatoie, t};

use crate::banco;

#[test]
fn informazioni_con_collegamenti_licenze_e_donazioni() {
    let _p = Prova::nuova();
    let h = banco::apri("Informazioni");
    h.get_by_label(&t("Sito del programma"));
    h.get_by_label(&t("Codice sorgente su GitHub"));
    h.get_by_label(&t("Programmi di terzi e licenze"));
    for (_, _, indirizzo) in organizer_core::DONAZIONI {
        // lo stesso indirizzo puo' servire due monete
        assert!(h.query_all_by_label(indirizzo).next().is_some(), "{indirizzo}");
    }
}

#[test]
fn un_clic_attiva_la_scorciatoia_e_copia_il_comando() {
    let p = Prova::nuova();
    let premute = Arc::new(Mutex::new(Vec::new()));
    let finto: scorciatoie::AttivaFinto = {
        let premute = Arc::clone(&premute);
        Arc::new(move |s| {
            premute.lock().unwrap().push(s.tasti);
            Ok(())
        })
    };
    p.innesta("scorciatoie.attiva", finto);
    let mut h = banco::apri("Informazioni");
    let sistema = organizer_core::ambiente::sistema();
    let prima = scorciatoie::elenco(sistema)[0];
    banco::premi(&mut h, prima.tasti);
    banco::aspetta(&mut h);
    assert_eq!(*premute.lock().unwrap(), [prima.tasti]);
    let comando = scorciatoie::comandi(sistema)[0].0;
    banco::premi(&mut h, comando);
    assert!(banco::stato(&mut h).contains(comando));
    banco::premi(&mut h, if organizer_core::ambiente::mac() { "Cmd+K" } else { "Ctrl+K" });
    banco::aspetta(&mut h);
    assert!(h.state().app.as_ref().unwrap().ricerca.is_some());
}
