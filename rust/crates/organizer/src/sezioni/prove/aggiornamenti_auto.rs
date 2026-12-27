// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Aggiornamenti automatici», con la finestra vera e il sistema finto.

#[cfg(windows)]
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use organizer_core::aggiorna::coda;
use organizer_core::prova::Prova;

use super::*;
use crate::banco;
#[cfg(windows)]
use crate::banco::{aspetta, premi};

fn voce(id: &str) -> automatico::Voce {
    automatico::Voce { id: id.into(), nome: id.into() }
}

// l'uscita finta e' quella di winget: sul Mac il ramo e' brew e il collaudo non vale
#[cfg(windows)]
#[test]
fn il_pulsante_aggiorna_solo_quelli_in_lista() {
    let p = Prova::nuova();
    automatico::aggiungi(&[voce("7zip.7zip")]).unwrap();
    let visti: Arc<Mutex<Vec<String>>> = Arc::default();
    let v = visti.clone();
    let finto: coda::Finto = Arc::new(move |cmd, _| {
        v.lock().unwrap().push(cmd[3].clone());
        Ok(0)
    });
    p.innesta("aggiorna.coda", finto);
    // winget finto: due aggiornamenti disponibili, uno solo in lista
    p.innesta(
        "processo.esegui",
        Arc::new(|c: &[String], _: &organizer_core::processo::Opzioni| {
            let out = if c.get(1).map(String::as_str) == Some("upgrade") {
                "Name Id Version Available Source\n---------------------------------\n7-Zip 7zip.7zip 23.01 24.08 winget\nGit Git.Git 2.1.0 2.2.0 winget\n2 upgrades available.\n".to_string()
            } else {
                String::new()
            };
            Ok(organizer_core::processo::Uscita { codice: Some(0), out, err: String::new() })
        }) as organizer_core::processo::EseguiFinto,
    );
    let mut h = banco::apri("AggiornamentiAuto");
    assert_eq!(banco::sezione::<AggiornamentiAuto>(&mut h).imp.voci.len(), 1);
    premi(&mut h, &t("Controlla e aggiorna adesso"));
    aspetta(&mut h);
    assert_eq!(*visti.lock().unwrap(), ["7zip.7zip"], "Git.Git non e' in lista");
    assert!(banco::sezione::<AggiornamentiAuto>(&mut h).ultimo > 0);
    assert!(banco::stato(&mut h).contains("7-Zip") || banco::stato(&mut h).contains("7zip"), "{}", banco::stato(&mut h));
}

#[test]
fn senza_lista_non_e_automazione() {
    let _p = Prova::nuova();
    let mut h = banco::apri("AggiornamentiAuto");
    assert!(!banco::sezione::<AggiornamentiAuto>(&mut h).automazione_attiva());
    automatico::aggiungi(&[voce("7zip.7zip")]).unwrap();
    banco::sezione::<AggiornamentiAuto>(&mut h).rileggi();
    assert_eq!(banco::sezione::<AggiornamentiAuto>(&mut h).automazione_attiva(), cfg!(windows) || banco::sezione::<AggiornamentiAuto>(&mut h).fam.is_some());
}
