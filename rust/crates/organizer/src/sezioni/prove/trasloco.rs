// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Trasloco PC», con la finestra vera e il sistema finto.

use std::sync::{Arc, Mutex};

use organizer_core::ambiente::Sistema;
use organizer_core::processo::{EseguiFinto, Opzioni, Uscita};
use organizer_core::prova::Prova;
use organizer_core::trasloco::Programma;

use super::*;
use crate::banco::{self, aspetta, premi};

type Visti = Arc<Mutex<Vec<Vec<String>>>>;

/// Un Mac finto con Homebrew: il gestore piu' semplice da fingere.
fn mac(p: &Prova) -> Visti {
    p.sistema(Sistema::Mac);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    let visti: Visti = Arc::default();
    let v = visti.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &Opzioni| {
            v.lock().unwrap().push(c.to_vec());
            let out = if c.iter().any(|x| x == "list") && !c.iter().any(|x| x == "--cask") { "wget 1.2\n" } else { "" };
            Ok(Uscita { codice: Some(0), out: out.into(), err: String::new() })
        }) as EseguiFinto,
    );
    visti
}

fn elenco(file: &std::path::Path, ids: &[&str]) {
    let programmi = ids.iter().map(|i| Programma { nome: (*i).into(), id: (*i).into(), versione: "1".into() }).collect();
    let mut e = trasloco::prepara("brew", &[]).0;
    e.programmi = programmi;
    trasloco::salva(&e, file).unwrap();
}

#[test]
fn apre_l_elenco_e_installa_solo_quelli_che_mancano() {
    let p = Prova::nuova();
    let file = p.d.join("mio.json");
    elenco(&file, &["wget", "vlc"]);
    p.innesta("finestra.apri_file", Some(file));
    let mut h = banco::apri("Trasloco");
    let visti = mac(&p);
    premi(&mut h, &t("Apri un elenco..."));
    aspetta(&mut h);
    assert_eq!(banco::messaggio(&mut h), None);
    let s = banco::sezione::<Trasloco>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert!(s.tab.righe.iter().any(|r| r.ogg == "wget" && r.bloccato));
    visti.lock().unwrap().clear();
    premi(&mut h, &t("Installa gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::stato(&mut h), tf("{0} programmi installati.", &[&1]));
    let visti = visti.lock().unwrap();
    let c = visti.iter().find(|c| c.iter().any(|x| x == "install")).unwrap();
    assert!(c.iter().any(|x| x == "vlc") && !c.iter().any(|x| x == "wget"), "{c:?}");
}

#[test]
fn un_elenco_storto_non_installa_niente() {
    let p = Prova::nuova();
    p.innesta("finestra.apri_file", Some(p.file("x.json", "{\"programmi\": 3}")));
    let mut h = banco::apri("Trasloco");
    let _visti = mac(&p);
    premi(&mut h, &t("Apri un elenco..."));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).is_some());
    assert!(banco::sezione::<Trasloco>(&mut h).tab.is_empty());
}

#[test]
fn avvia_ricerca_mostra_i_programmi_di_questo_computer() {
    let p = Prova::nuova();
    let mut h = banco::apri("Trasloco");
    mac(&p);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Trasloco>(&mut h);
    assert!(s.di_qui);
    assert!(s.tab.righe.iter().any(|r| r.ogg == "wget" && r.attivo));
    premi(&mut h, &t("Installa gli spuntati"));
    assert_eq!(
        banco::messaggio(&mut h),
        Some(t("Questi programmi sono già su questo computer: salva l'elenco e aprilo sul computer nuovo."))
    );
}
