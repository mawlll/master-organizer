// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Sincronizza», con la finestra vera e cartelle di prova.

use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use organizer_core::browser::Radice;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn file(p: &Prova, rel: &str, testo: &str, secondi: u64) -> std::path::PathBuf {
    let f = p.file(rel, testo);
    let quando: SystemTime = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secondi);
    fs::File::options().write(true).open(&f).unwrap().set_times(fs::FileTimes::new().set_modified(quando)).unwrap();
    f
}

#[test]
fn aggiungi_confronta_scegli_e_sincronizza() {
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<Radice>::new());
    file(&p, "O/nuovo.txt", "nuovo", 100);
    file(&p, "O/cambiato.txt", "versione nuova", 200);
    file(&p, "D/cambiato.txt", "vecchia", 100);
    file(&p, "O/conflitto.txt", "origine", 100);
    file(&p, "D/conflitto.txt", "destinazione", 900);
    let extra = file(&p, "D/extra.txt", "solo qui", 100);
    let mut h = banco::apri("Sincronizza");
    // senza coppia: chiede di sceglierne una
    premi(&mut h, &t("Confronta"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli prima una coppia nell'elenco."));
    banco::ok(&mut h);
    {
        let s = banco::sezione::<Sincronizza>(&mut h);
        s.campi.metti_testo("origine", &p.d.join("O").display().to_string());
        s.campi.metti_testo("destinazione", &p.d.join("D").display().to_string());
        s.campi.metti_testo("nome", "foto");
        s.campi.metti_indice("modo", 1);
    }
    premi(&mut h, &t("Aggiungi la coppia"));
    assert_eq!(sinc::carica().len(), 1);
    assert_eq!(sinc::carica()[0].modo, Modo::Specchio);
    premi(&mut h, &t("Confronta"));
    aspetta(&mut h);
    let s = banco::sezione::<Sincronizza>(&mut h);
    assert_eq!(s.tab.len(), 4); // nuovo, cambiato, conflitto, solo qui (l'uguale non si mostra)
    let i = s.tab.righe.iter().position(|r| r.ogg == "conflitto.txt").unwrap();
    assert!(s.tab.righe.iter().all(|r| !r.attivo));
    assert!(s.tab.righe.iter().enumerate().all(|(j, r)| r.bloccato == (j != i)));
    // il conflitto: «tieni entrambi»
    s.tab.inverti(i);
    premi(&mut h, &t("Conflitti spuntati: tieni entrambi"));
    let s = banco::sezione::<Sincronizza>(&mut h);
    assert_eq!(s.tab.righe[i].valori[COLONNA_SCELTA], t("tieni entrambi"));
    premi(&mut h, &t("Sincronizza adesso"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains("«foto»") && domanda.contains(&t("Cestino")), "{domanda}");
    assert!(!p.d.join("D/nuovo.txt").exists()); // prima del si' niente
    banco::si(&mut h);
    aspetta(&mut h);
    let d = p.d.join("D");
    assert_eq!(fs::read_to_string(d.join("nuovo.txt")).unwrap(), "nuovo");
    assert_eq!(fs::read_to_string(d.join("cambiato.txt")).unwrap(), "versione nuova");
    assert_eq!(fs::read_to_string(d.join("conflitto.txt")).unwrap(), "destinazione");
    assert_eq!(fs::read_to_string(d.join("conflitto (2).txt")).unwrap(), "origine");
    assert!(!extra.exists() && p.cestino.join("extra.txt").is_file() && p.cestino.join("cambiato.txt").is_file());
    let stato = banco::stato(&mut h);
    assert!(stato.contains(&tf("Tenuti entrambi: {0}.", &[&1])), "{stato}");
    assert!(banco::sezione::<Sincronizza>(&mut h).piano.is_none());
    // di nuovo: resta il conflitto, e nel modo Specchio la copia «tenuta» e' un file in piu'
    premi(&mut h, &t("Confronta"));
    aspetta(&mut h);
    let mut righe: Vec<String> =
        banco::sezione::<Sincronizza>(&mut h).tab.righe.iter().map(|r| r.ogg.clone()).collect();
    righe.sort();
    assert_eq!(righe, ["conflitto (2).txt", "conflitto.txt"]);
    // togliere la coppia chiede conferma e non tocca i file
    premi(&mut h, &t("Togli la coppia"));
    banco::si(&mut h);
    assert!(sinc::carica().is_empty());
    assert!(d.join("nuovo.txt").is_file() && p.d.join("O/nuovo.txt").is_file());
}

#[test]
fn cartelle_uguali_niente_da_fare() {
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<Radice>::new());
    file(&p, "O/a.txt", "stesso", 100);
    file(&p, "D/a.txt", "stesso", 100);
    let k = sinc::metti(Coppia::nuova("uguali", &p.d.join("O"), &p.d.join("D"), Modo::Copia)).unwrap();
    let mut h = banco::apri("Sincronizza");
    banco::usa::<Sincronizza, _>(&mut h, |s, _| {
        s.coppie = sinc::carica();
        s.usa(&k.id);
    });
    assert_eq!(banco::sezione::<Sincronizza>(&mut h).campi.testo("nome"), "uguali");
    premi(&mut h, &t("Sincronizza adesso"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Prima premi «Confronta»."));
    banco::ok(&mut h);
    premi(&mut h, &t("Confronta"));
    aspetta(&mut h);
    premi(&mut h, &t("Sincronizza adesso"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Niente da sincronizzare: le cartelle sono già allineate."));
}

/// Lo Specchio che toglierebbe la maggior parte della destinazione: avviso nella domanda e una
/// seconda domanda che parte da «No»; un'origine vuota non arriva nemmeno alla domanda.
#[test]
fn specchio_che_toglie_tanto_chiede_due_volte() {
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<Radice>::new());
    file(&p, "O/nuovo.txt", "nuovo", 100);
    let via = [file(&p, "D/a.txt", "a", 100), file(&p, "D/b.txt", "b", 100)];
    let k = sinc::metti(Coppia::nuova("tanti", &p.d.join("O"), &p.d.join("D"), Modo::Specchio)).unwrap();
    let mut h = banco::apri("Sincronizza");
    banco::usa::<Sincronizza, _>(&mut h, |s, _| {
        s.coppie = sinc::carica();
        s.usa(&k.id);
    });
    premi(&mut h, &t("Confronta"));
    aspetta(&mut h);
    premi(&mut h, &t("Sincronizza adesso"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains(&tf(
        "ATTENZIONE: lo Specchio toglierebbe {0} file su {1} della destinazione. Se l'origine è staccata o svuotata per sbaglio, fermati qui.",
        &[&2, &2]
    )), "{domanda}");
    banco::si(&mut h);
    let d = h.state_mut().app().finestra.dialogo().unwrap();
    assert!(d.irreversibile, "{}", d.testo);
    assert!(via.iter().all(|f| f.exists()));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(via.iter().all(|f| !f.exists()) && p.d.join("D/nuovo.txt").is_file());
    assert_eq!(fs::read_dir(&p.cestino).unwrap().count(), 2);
    // l'origine svuotata: si rifiuta subito
    fs::remove_file(p.d.join("O/nuovo.txt")).unwrap();
    premi(&mut h, &t("Confronta"));
    aspetta(&mut h);
    premi(&mut h, &t("Sincronizza adesso"));
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.starts_with(&t("L'origine è vuota e la destinazione no: nel modo Specchio la svuoterei tutta. Controlla l'origine (disco staccato?); non tolgo niente.")), "{m}");
    assert!(p.d.join("D/nuovo.txt").is_file());
}

#[test]
fn cartelle_rifiutate_non_si_salvano() {
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<Radice>::new());
    fs::create_dir_all(p.d.join("O/sotto")).unwrap();
    let mut h = banco::apri("Sincronizza");
    {
        let s = banco::sezione::<Sincronizza>(&mut h);
        s.campi.metti_testo("origine", &p.d.join("O").display().to_string());
        s.campi.metti_testo("destinazione", &p.d.join("O/sotto").display().to_string());
    }
    premi(&mut h, &t("Aggiungi la coppia"));
    assert!(banco::messaggio(&mut h).is_some());
    assert!(sinc::carica().is_empty());
}
