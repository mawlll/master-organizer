// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Cartella protetta», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn chiude_riapre_e_dimentica_la_password() {
    let p = Prova::nuova();
    p.file("mia/conti.txt", "segreto");
    let mut h = banco::apri("Protetta");
    let s = banco::sezione::<Protetta>(&mut h);
    s.campi.metti_testo("cartella", &p.d.join("mia").display().to_string());
    s.campi.metti_testo("password", "una password lunga");
    s.campi.metti_testo("ripeti", "un'altra");
    premi(&mut h, &t("Proteggi"));
    assert!(banco::messaggio(&mut h).is_some()); // non sono uguali
    banco::ok(&mut h);
    banco::sezione::<Protetta>(&mut h).campi.metti_testo("ripeti", "una password lunga");
    premi(&mut h, &t("Proteggi"));
    banco::si(&mut h);
    aspetta(&mut h);
    let s = banco::sezione::<Protetta>(&mut h);
    assert!(s.campi.testo("password").is_empty() && s.campi.testo("ripeti").is_empty());
    let zip = PathBuf::from(s.campi.testo("archivio"));
    assert!(zip.is_file() && p.d.join("mia/conti.txt").is_file());
    // le password non finiscono mai fra i valori salvati
    s.campi.metti_testo("password_apri", "sbagliata!");
    for ricordo in [true, false] {
        let salvati = serde_json::to_string(&Scheda::valori(s, ricordo)).unwrap();
        assert!(!salvati.contains("sbagliata"), "{salvati}");
    }
    premi(&mut h, &t("Riapri"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    banco::sezione::<Protetta>(&mut h).campi.metti_testo("password_apri", "una password lunga");
    premi(&mut h, &t("Riapri"));
    aspetta(&mut h);
    let letti = organizer_core::sicuro::tutti(&p.d, true, None).filter(|f| f.file_name().is_some_and(|n| n == "conti.txt")).count();
    assert_eq!(letti, 2);
}
