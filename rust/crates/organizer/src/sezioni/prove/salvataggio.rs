// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Salva da un disco», con la finestra vera, file finti e dischi finti.

use std::path::Path;
use std::sync::Arc;

use organizer_core::prova::Prova;
use organizer_core::salvataggio::{DischiFinti, Guasto};
use organizer_core::spazio::disco::Unita;

use super::*;
use crate::banco::{self, aspetta, premi};

/// L'origine sul disco 0, tutto il resto sul disco 1.
fn dischi_finti(p: &Prova) {
    p.innesta("salvataggio.dischi", Arc::new(|x: &Path| {
        let origine = x.components().any(|c| c.as_os_str() == "origine");
        Some(vec![if origine { "0" } else { "1" }.to_string()])
    }) as DischiFinti);
}

#[test]
fn analizza_propone_il_disco_con_posto_e_copia() {
    let p = Prova::nuova();
    dischi_finti(&p);
    p.file("origine/bene.txt", "bene");
    p.file("origine/male.txt", "male");
    let altro = p.t.join("altro");
    std::fs::create_dir_all(&altro).unwrap();
    p.innesta("spazio.unita", vec![
        Unita { percorso: altro.clone(), totale: 1 << 40, libero: 1 << 39 },
        Unita { percorso: p.t.join("pieno"), totale: 1 << 40, libero: 1 },
        Unita { percorso: p.d.join("origine"), totale: 1 << 40, libero: 1 << 39 },
    ]);
    p.innesta("salvataggio.guasto", Arc::new(|op: &str, f: &Path, _: u64| {
        (op == "leggi" && f.ends_with("male.txt")).then(|| std::io::Error::from_raw_os_error(23))
    }) as Guasto);
    let mut h = banco::apri("Salvataggio");
    let origine = p.d.join("origine");
    banco::usa::<Salvataggio, _>(&mut h, |s, _| s.aggiungi(origine.clone()));
    premi(&mut h, &t("Analizza"));
    aspetta(&mut h);
    let s = banco::sezione::<Salvataggio>(&mut h);
    // né quello pieno né quello dell'origine
    assert_eq!(s.proposte.iter().map(|x| x.percorso.clone()).collect::<Vec<_>>(), std::slice::from_ref(&altro));
    let proposta = tf("Unità con spazio: {0} (liberi {1})", &[&altro.display(), &misura((1u64 << 39) as f64)]);
    premi(&mut h, &proposta);
    let dest = altro.join(t("Salvataggio"));
    assert_eq!(banco::sezione::<Salvataggio>(&mut h).campi.testo("destinazione"), dest.display().to_string());
    premi(&mut h, &t("Copia"));
    aspetta(&mut h);
    assert!(!dest.exists(), "senza il Sì non si scrive niente");
    banco::si(&mut h);
    aspetta(&mut h);
    let r = banco::sezione::<Salvataggio>(&mut h).rapporto.clone().unwrap();
    assert_eq!((r.copiati, r.falliti.len(), r.arresto), (1, 1, None));
    assert_eq!(std::fs::read_to_string(dest.join("origine/bene.txt")).unwrap(), "bene");
    assert!(!dest.join("origine/male.txt").exists());
    assert_eq!(banco::sezione::<Salvataggio>(&mut h).tab.len(), 1);
    assert!(banco::messaggio(&mut h).unwrap().contains(&r.file.display().to_string()));
}

#[test]
fn senza_analisi_o_sullo_stesso_disco_non_copia() {
    let p = Prova::nuova();
    p.file("origine/a.txt", "a");
    p.innesta("spazio.unita", Vec::<Unita>::new());
    p.innesta("salvataggio.dischi", Arc::new(|_: &Path| Some(vec!["0".to_string()])) as DischiFinti);
    let mut h = banco::apri("Salvataggio");
    premi(&mut h, &t("Copia"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Prima premi «Analizza»."));
    banco::ok(&mut h);
    let (origine, dest) = (p.d.join("origine"), p.t.join("dest"));
    banco::usa::<Salvataggio, _>(&mut h, |s, _| {
        s.aggiungi(origine.clone());
        s.campi.metti_testo("destinazione", &dest.display().to_string());
    });
    premi(&mut h, &t("Analizza"));
    aspetta(&mut h);
    assert!(banco::sezione::<Salvataggio>(&mut h).proposte.is_empty());
    premi(&mut h, &t("Copia"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("La destinazione è sullo stesso disco fisico dell'origine: serve un altro disco.")));
    assert!(!dest.exists());
}
