// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)

use std::collections::HashMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::*;
use crate::ambiente::Sistema;
use crate::prova::Prova;
use crate::rete::{Richiesta, ScaricaFinto};

const FINTO: &[u8] = b"programma finto";

fn rete(p: &Prova) {
    let finto: ScaricaFinto = Arc::new(|_: &Richiesta| Ok(FINTO.to_vec()));
    p.innesta("rete.scarica", finto);
}

#[test]
fn si_scarica_la_versione_ufficiale_e_si_riconosce() {
    let p = Prova::nuova();
    rete(&p);
    p.sistema(Sistema::Linux);
    let impronta: String = Sha256::digest(FINTO).iter().map(|b| format!("{b:02x}")).collect();
    let finte: HashMap<&'static str, String> = [(LINUX.url, impronta)].into();
    p.innesta("giochi.impronte", finte);
    assert_eq!(installato(), None);
    let f = ottieni(&Ferma::nuovo(), &|_, _| {}).unwrap();
    assert_eq!(fs::read(&f).unwrap(), FINTO);
    assert_eq!(installato(), Some(f));
    // su Windows si guarda dove lo mette il suo installatore
    p.sistema(Sistema::Windows);
    let locale = p.d.join("locale");
    p.ambiente("LOCALAPPDATA", Some(&locale.display().to_string()));
    assert_eq!(installato(), None);
    p.file("locale/SCSKiller.App/current/SCSKiller.exe", "MZ");
    assert!(installato().is_some());
}

#[test]
fn con_un_altra_impronta_non_resta_niente() {
    let p = Prova::nuova();
    rete(&p); // l'impronta e' quella vera: il file finto non va bene
    p.sistema(Sistema::Linux);
    assert!(ottieni(&Ferma::nuovo(), &|_, _| {}).is_err());
    assert_eq!(installato(), None);
    assert!(!cartella().exists());
}
