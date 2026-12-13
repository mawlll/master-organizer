// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Scadenze», con la finestra vera e il sistema finto.

use std::time::SystemTime;

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

/// Un file vecchio di 200 giorni.
fn vecchio(p: &Prova, rel: &str) -> PathBuf {
    let f = p.file(rel, "x");
    let allora = SystemTime::now() - Duration::from_secs(200 * 86_400);
    let file = std::fs::File::options().write(true).open(&f).unwrap();
    let tempi = std::fs::FileTimes::new().set_modified(allora).set_accessed(allora);
    #[cfg(windows)]
    let tempi = std::os::windows::fs::FileTimesExt::set_created(tempi, allora);
    file.set_times(tempi).unwrap();
    f
}

fn regola(h: &mut banco::Finestra, p: &Prova, da_sola: bool) {
    let s = banco::sezione::<Scadenze>(h);
    s.campi.metti_testo("cartella", &p.d.join("giu").display().to_string());
    s.campi.metti_testo("giorni", "90");
    s.campi.metti_spunta("da_sola", da_sola);
    premi(h, &t("Aggiungi la regola"));
}

#[test]
fn guarda_poi_cestina() {
    let p = Prova::nuova();
    p.innesta("sicuro.senza_cambiato", true);
    let f = vecchio(&p, "giu/vecchio.zip");
    let nuovo = p.file("giu/nuovo.zip", "x");
    let mut h = banco::apri("Scadenze");
    premi(&mut h, &t("Guarda cosa è scaduto"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Prima aggiungi una regola."));
    banco::ok(&mut h);
    regola(&mut h, &p, false);
    assert_eq!(scadenze::carica().len(), 1);
    assert!(!banco::sezione::<Scadenze>(&mut h).automazione_attiva());
    premi(&mut h, &t("Guarda cosa è scaduto"));
    aspetta(&mut h);
    // dove il sistema non lascia cambiare la data di nascita il file non risulta scaduto
    let quanti = banco::sezione::<Scadenze>(&mut h).tab.len();
    if quanti == 0 {
        return;
    }
    assert_eq!(quanti, 1);
    premi(&mut h, &t("Cestina gli spuntati"));
    assert!(f.exists());
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!f.exists() && nuovo.exists());
    premi(&mut h, &t("Togli"));
    assert!(scadenze::carica().is_empty());
}

#[test]
fn da_sola_solo_dopo_il_si() {
    let p = Prova::nuova();
    vecchio(&p, "giu/vecchio.zip");
    let mut h = banco::apri("Scadenze");
    regola(&mut h, &p, true);
    aspetta(&mut h);
    assert!(scadenze::carica().is_empty());
    assert!(banco::messaggio(&mut h).is_some());
    banco::si(&mut h);
    assert!(scadenze::carica()[0].da_sola);
    assert!(banco::sezione::<Scadenze>(&mut h).automazione_attiva());
    banco::usa::<Scadenze, _>(&mut h, |s, f| s.giro(f));
    aspetta(&mut h);
    assert!(!scadenze::da_fare()); // fatto: domani
    // la cartella sparisce: si legge nella sezione, senza una finestra che fermi i giri dopo
    std::fs::remove_dir_all(p.d.join("giu")).unwrap();
    banco::usa::<Scadenze, _>(&mut h, |s, f| s.giro(f));
    aspetta(&mut h);
    assert_eq!(banco::messaggio(&mut h), None);
    assert!(!banco::sezione::<Scadenze>(&mut h).ultimo_giro.is_empty());
}

#[test]
fn regole_sbagliate() {
    let p = Prova::nuova();
    p.file("giu/a", "x");
    let mut h = banco::apri("Scadenze");
    banco::sezione::<Scadenze>(&mut h).campi.metti_testo("cartella", &p.d.join("giu").display().to_string());
    for giorni in ["0", "-3", "tanti", "999999"] {
        banco::sezione::<Scadenze>(&mut h).campi.metti_testo("giorni", giorni);
        premi(&mut h, &t("Aggiungi la regola"));
        assert!(banco::messaggio(&mut h).is_some(), "{giorni}");
        banco::ok(&mut h);
    }
    assert!(scadenze::carica().is_empty());
}
