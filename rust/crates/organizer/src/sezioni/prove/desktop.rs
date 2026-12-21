// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Widget».

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn se_ne_aggiungono_e_si_tolgono_chiedendo_conferma() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Widget");
    premi(&mut h, &t("Nuovo widget"));
    aspetta(&mut h);
    assert_eq!(Targhetta::tutte().iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2]);
    premi(&mut h, &t("Togli questo widget"));
    aspetta(&mut h);
    assert_eq!(Targhetta::tutte().len(), 2, "senza il sì non si toglie");
    premi(&mut h, &t("Sì"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Desktop>(&mut h).elenco, Targhetta::tutte());
    assert_eq!(Targhetta::tutte().len(), 1);
}

#[test]
fn i_cambi_si_salvano_e_il_widget_si_apre() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Widget");
    banco::sezione::<Desktop>(&mut h).elenco[0].cpu = true;
    premi(&mut h, &t("Widget sul desktop"));
    aspetta(&mut h);
    assert!(Targhetta::tutte()[0].cpu);
    assert!(banco::sezione::<Desktop>(&mut h).aperto);
}

#[test]
fn dal_tasto_destro_del_widget_si_guarda_proprio_quello() {
    let _p = Prova::nuova();
    Targhetta::salva_tutte(&[Targhetta::default(), Targhetta { id: 2, ..Targhetta::default() }]).unwrap();
    let mut h = banco::apri("Widget");
    widget::chiedi_impostazioni(2).unwrap();
    assert!(widget::impostazioni_chieste());
    h.step();
    assert_eq!(banco::sezione::<Desktop>(&mut h).scelto, 1);
    assert!(!widget::impostazioni_chieste(), "la richiesta vale una volta");
}
