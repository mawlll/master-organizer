// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Driver e controller», con la finestra vera e il sistema finto.

use std::path::Path;
use std::sync::{Arc, Mutex};

use organizer_core::dispositivi::Controller;
#[cfg(windows)]
use organizer_core::dispositivi::NuoviFinti;
use organizer_core::processo::ApriFinto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn pezzo(nome: &str, hardware: &str) -> Dispositivo {
    Dispositivo { nome: nome.into(), hardware: vec![hardware.into()], ..Dispositivo::default() }
}

#[test]
fn si_legge_si_filtra_e_si_aprono_solo_pagine_ufficiali() {
    let p = Prova::nuova();
    let aperti = Arc::new(Mutex::new(Vec::<String>::new()));
    let visti = Arc::clone(&aperti);
    p.innesta(
        "processo.apri",
        Arc::new(move |x: &Path| {
            visti.lock().unwrap().push(x.to_string_lossy().into_owned());
            Ok(())
        }) as ApriFinto,
    );
    let nvme = Dispositivo { controller: Some(Controller::Nvme), ..pezzo("Disco", "PCI\\VEN_144D&DEV_A808") };
    let rete = pezzo("Rete", "PCI\\VEN_10EC&DEV_8168");
    p.innesta("dispositivi.elenco", vec![rete, nvme, Dispositivo { problema: 28, ..pezzo("Muto", "PCI\\VEN_FFFF&DEV_1") }]);
    p.innesta("dispositivi.computer", (String::new(), String::new()));
    let mut h = banco::apri("Dispositivi");
    premi(&mut h, &t("Leggi i dispositivi"));
    aspetta(&mut h);
    let s = banco::sezione::<Dispositivi>(&mut h);
    let nomi = |s: &Dispositivi| s.tab.righe.iter().map(|r| r.valori[0].clone()).collect::<Vec<_>>();
    assert_eq!(nomi(s), ["Muto", "Disco", "Rete"]);
    assert_eq!((s.tab.righe[0].tag, s.tab.righe[1].tag), (Tag::Problema, Tag::Nessuno));

    // senza una riga scelta non si apre niente
    premi(&mut h, &t("Pagina ufficiale"));
    assert!(banco::messaggio(&mut h).is_some());
    premi(&mut h, "OK");
    for (riga, pulsante) in [(2, "Pagina ufficiale"), (2, "Catalogo di Microsoft"), (0, "Pagina ufficiale")] {
        banco::sezione::<Dispositivi>(&mut h).tab.seleziona(riga);
        premi(&mut h, &t(pulsante));
    }
    let visti = aperti.lock().unwrap().clone();
    assert_eq!(visti.len(), 2, "{visti:?}");
    assert!(visti[0].starts_with("https://www.realtek.com/") && visti[1].starts_with("https://www.catalog.update.microsoft.com/"));
}

#[cfg(windows)]
#[test]
fn driver_nuovi_accanto_al_dispositivo() {
    let p = Prova::nuova();
    p.innesta("dispositivi.elenco", vec![pezzo("Rete", "PCI\\VEN_10EC&DEV_8168")]);
    let finto: NuoviFinti =
        Arc::new(|| Ok(r#"[{"titolo":"Realtek Net","data":"2026-10-01","hardware":"pci\\ven_10ec&dev_8168"}]"#.to_string()));
    p.innesta("dispositivi.nuovi", finto);
    let mut h = banco::apri("Dispositivi");
    premi(&mut h, &t("Leggi i dispositivi"));
    aspetta(&mut h);
    premi(&mut h, &t("Cerca driver nuovi"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("Realtek Net"));
    assert!(banco::sezione::<Dispositivi>(&mut h).tab.righe[0].valori[2].contains("2026-10-01"));
}
