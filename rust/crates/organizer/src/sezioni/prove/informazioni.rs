// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della scheda Informazioni.

use egui_kittest::kittest::Queryable;
use organizer_core::prova::Prova;
use organizer_core::t;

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
