// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Browser», con la finestra vera e profili finti.

use std::path::PathBuf;

use organizer_core::browser::Radice;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn cerca_spunta_e_pulisce_solo_la_cache_degli_spuntati() {
    let p = Prova::nuova();
    let ud = p.d.join("ud");
    for prof in ["Default", "Profile 1"] {
        p.file(&format!("ud/{prof}/Preferences"), "{}");
        p.file(&format!("ud/{prof}/Cache/Cache_Data/f"), "1234567890");
    }
    let tenuti: Vec<PathBuf> = ["Cookies", "Login Data", "History", "Local Storage/leveldb/1.log", "Bookmarks", "CacheX/k"]
        .iter()
        .map(|r| p.file(&format!("ud/Default/{r}"), "non toccare"))
        .collect();
    let via = p.file("ud/Default/Code Cache/js/x", "123");
    p.innesta(
        "browser.radici",
        vec![Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() }],
    );
    p.innesta("browser.processi", vec![("chrome.exe".to_string(), String::new())]);
    let mut h = banco::apri("Browser");
    // il comportamento di Windows (i profili aperti si puliscono, i file in uso restano) su ogni
    // sistema: su Linux e Mac il profilo aperto si salterebbe; forzato dopo la finestra
    p.sistema(organizer_core::ambiente::Sistema::Windows);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Browser>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert_eq!(s.tab.righe[0].valori[1], "Default");
    assert_eq!(s.tab.righe[0].valori[6], t("sì"));
    // solo il primo profilo
    s.tab.inverti(1);
    premi(&mut h, &t("Pulisci la cache degli spuntati"));
    let testo = banco::messaggio(&mut h).unwrap();
    assert!(testo.contains("Chrome - Default") && !testo.contains("Profile 1") && testo.contains(&t("Alcuni browser sono aperti: chiudili per liberare di più (i file in uso restano).")));
    assert!(h.state_mut().app().finestra.dialogo().unwrap().irreversibile);
    assert!(via.exists()); // prima del si' niente
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!via.exists() && !ud.join("Default/Cache/Cache_Data/f").exists());
    assert!(ud.join("Profile 1/Cache/Cache_Data/f").is_file());
    for f in &tenuti {
        assert!(f.is_file(), "toccato: {}", f.display());
    }
    assert!(banco::stato(&mut h).contains("2"));
}

#[test]
fn esporta_i_segnalibri_della_riga_scelta() {
    let p = Prova::nuova();
    let ud = p.d.join("ud");
    p.file("ud/Default/Preferences", "{}");
    p.file("ud/Default/Bookmarks", r#"{"roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","name":"A & <b>","url":"https://a.example/"}]}}}"#);
    p.innesta(
        "browser.radici",
        vec![Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud, ..Radice::default() }],
    );
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let dest = p.t.join("esportati");
    std::fs::create_dir_all(&dest).unwrap();
    p.innesta("finestra.scegli_cartella", Some(dest.clone()));
    let mut h = banco::apri("Browser");
    // senza ricerca: chiede di scegliere un profilo
    premi(&mut h, &t("Esporta segnalibri"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Avvia ricerca")));
    banco::ok(&mut h);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    banco::usa::<Browser, _>(&mut h, |s, _| s.tab.seleziona(0));
    premi(&mut h, &t("Esporta segnalibri"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("1"));
    let file: Vec<PathBuf> = std::fs::read_dir(&dest).unwrap().flatten().map(|x| x.path()).collect();
    assert_eq!(file.len(), 1);
    assert!(std::fs::read_to_string(&file[0]).unwrap().contains("A &amp; &lt;b&gt;"));
}

#[test]
fn copia_cifrata_e_riapertura_con_la_finestra_della_password() {
    let p = Prova::nuova();
    let ud = p.d.join("ud");
    p.file("ud/Default/Preferences", r#"{"homepage":"https://casa.example/"}"#);
    p.file("ud/Default/Login Data", "SENTINELLA_PASSWORD");
    p.file("ud/Default/Bookmarks", r#"{"roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","name":"Uno","url":"https://a.example/"}]}}}"#);
    p.innesta(
        "browser.radici",
        vec![Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() }],
    );
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    p.innesta("browser.costo", copia::Costo { memoria_kib: 64, passi: 1, fili: 1 });
    let copie = p.t.join("copie");
    std::fs::create_dir_all(&copie).unwrap();
    p.innesta("finestra.scegli_cartella", Some(copie.clone()));
    let mut h = banco::apri("Browser");
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    banco::usa::<Browser, _>(&mut h, |s, _| s.tab.seleziona(0));
    premi(&mut h, &t("Copia cifrata dei segnalibri..."));
    assert!(banco::sezione::<Browser>(&mut h).chiesta.is_some());
    // password diverse: avviso, la finestra resta
    let s = banco::sezione::<Browser>(&mut h);
    s.campi.metti_testo("password", "una password lunga");
    s.campi.metti_testo("ripeti", "un'altra password");
    premi(&mut h, &t("Cifra e salva"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Le due password non sono uguali.")));
    banco::ok(&mut h);
    assert!(banco::sezione::<Browser>(&mut h).chiesta.is_some());
    banco::sezione::<Browser>(&mut h).campi.metti_testo("ripeti", "una password lunga");
    premi(&mut h, &t("Cifra e salva"));
    aspetta(&mut h);
    let testo = banco::messaggio(&mut h).unwrap();
    assert!(!testo.contains("una password lunga") && !banco::stato(&mut h).contains("una password lunga"));
    banco::ok(&mut h);
    let s = banco::sezione::<Browser>(&mut h);
    assert!(s.chiesta.is_none() && s.campi.grezzo("password").is_empty() && s.campi.grezzo("ripeti").is_empty());
    // le password non finiscono mai fra i valori salvati
    s.campi.metti_testo("password", "una password lunga");
    for ricordo in [true, false] {
        assert!(!serde_json::to_string(&Scheda::valori(s, ricordo)).unwrap().contains("una password lunga"));
    }
    s.campi.metti_testo("password", "");
    let file: Vec<PathBuf> = std::fs::read_dir(&copie).unwrap().flatten().map(|x| x.path()).collect();
    assert_eq!(file.len(), 1);
    assert!(file[0].extension().is_some_and(|e| e == copia::ESTENSIONE));
    // riapertura: password sbagliata = niente scritto, poi quella giusta
    let fuori = p.t.join("aperte");
    std::fs::create_dir_all(&fuori).unwrap();
    p.innesta("finestra.apri_file", Some(file[0].clone()));
    p.innesta("finestra.scegli_cartella", Some(fuori.clone()));
    premi(&mut h, &t("Apri una copia cifrata..."));
    banco::sezione::<Browser>(&mut h).campi.metti_testo("password", "sbagliata sbagliata");
    premi(&mut h, &t("Apri la copia"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Password sbagliata, oppure il file è stato cambiato o è rovinato.")));
    banco::ok(&mut h);
    assert_eq!(std::fs::read_dir(&fuori).unwrap().count(), 0);
    premi(&mut h, &t("Apri una copia cifrata..."));
    banco::sezione::<Browser>(&mut h).campi.metti_testo("password", "una password lunga");
    premi(&mut h, &t("Apri la copia"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains('1'));
    banco::ok(&mut h);
    let cartelle: Vec<PathBuf> = std::fs::read_dir(&fuori).unwrap().flatten().map(|x| x.path()).collect();
    assert_eq!(cartelle.len(), 1);
    let leggimi = std::fs::read_to_string(cartelle[0].join("leggimi.txt")).unwrap();
    assert!(leggimi.contains("https://casa.example/") && !leggimi.contains("SENTINELLA"));
    // «Annulla» chiude la finestra e dimentica quello che era scritto
    premi(&mut h, &t("Apri una copia cifrata..."));
    banco::sezione::<Browser>(&mut h).campi.metti_testo("password", "scritta e lasciata");
    h.run();
    // il campo ha il suo stato (con la cronologia per annullare); «Annulla» lo cancella
    let stato = |h: &banco::Finestra| egui::text_edit::TextEditState::load(&h.ctx, crate::campi::Campi::id_segreto("password"));
    assert!(stato(&h).is_some());
    premi(&mut h, &t("Annulla"));
    let s = banco::sezione::<Browser>(&mut h);
    assert!(s.chiesta.is_none() && s.campi.grezzo("password").is_empty());
    assert!(stato(&h).is_none());
}
