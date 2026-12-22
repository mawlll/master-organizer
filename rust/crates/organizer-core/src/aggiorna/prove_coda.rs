// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use super::*;
use crate::prova::Prova;

fn el(id: &str) -> Elemento {
    Elemento { ids: vec![id.to_string()], comando: comando_winget_uno(id) }
}

fn stato(s: &Stati, id: &str) -> Passo {
    s.lock().unwrap()[id]
}

#[test]
fn percentuale_dalla_barra() {
    assert_eq!(percentuale("  \u{2588}\u{2588}\u{2592}\u{2592}  42 MB / 168 MB"), Some(25));
    assert_eq!(percentuale("\u{1b}[2K\r  \u{2588}\u{2592} 1,50 MB / 3,00 MB\u{1b}[0m"), Some(50));
    assert_eq!(percentuale("\u{2588}\u{2592} 10 KB / 1.00 MB\r\u{2588}\u{2588} 1.00 MB / 1.00 MB"), Some(100));
    assert_eq!(percentuale("\u{2588}\u{2588}\u{2592}  45%"), Some(45));
    assert_eq!(percentuale("sconto del 45%"), None);
    assert_eq!(percentuale("Download in corso https://example.test/x.exe"), None);
    assert_eq!(senza_controlli("\u{1b}]0;titolo\u{7}a\u{1b}[31mb\u{1b}[5;1Hc"), "ab\nc");
}

#[test]
fn si_chiude_solo_mentre_scarica() {
    assert_eq!(scaricamento("\u{2588}\u{2592} 160 MB / 168 MB\r\n   "), Some(true));
    assert_eq!(scaricamento("\u{2588}\u{2588} 168 MB / 168 MB"), Some(false));
    assert_eq!(scaricamento("\u{2588}\u{2592} 1 MB / 2 MB\r\nInstallazione del pacchetto..."), Some(false));
    assert_eq!(scaricamento("\u{2588}\u{2588}\u{2592}  45%"), Some(false));
    assert_eq!(scaricamento("\u{1b}[0m\r\n  "), None);
}

/// Barra quasi piena, poi l'installazione: «Ferma» non deve chiudere; lo stesso con la sola
/// percentuale. Durante la barra in byte invece si'.
#[test]
fn ferma_non_tronca_un_installazione() {
    for (testi, chiuso) in [
        (&["\u{2588}\u{2592} 98 MB / 100 MB", "Installazione del pacchetto in corso"][..], false),
        (&["\u{2588}\u{2592} 98 MB / 100 MB", "\u{2588}\u{2592}  40%"][..], false),
        (&["\u{2588}\u{2592} 40%"][..], false),
        (&["\u{2588}\u{2592} 98 MB / 100 MB", "\r\n"][..], true),
    ] {
        let p = Prova::nuova();
        let testi: Vec<String> = testi.iter().map(|t| (*t).to_string()).collect();
        let visto: Arc<Mutex<bool>> = Arc::default();
        let v = visto.clone();
        let finto: FintoConStop = Arc::new(move |_, chiudi, pezzo| {
            for t in &testi {
                pezzo(t);
            }
            *v.lock().unwrap() = chiudi();
            Ok(0)
        });
        p.innesta("aggiorna.coda.stop", finto);
        let premuto = Cell::new(0);
        // il primo controllo (prima di partire) risponde «no», poi «Ferma» risulta premuto
        let ferma = || {
            premuto.set(premuto.get() + 1);
            premuto.get() > 1
        };
        esegui(&[el("A.a")], &Stati::default(), &ferma, &|_, _| {}, &|| {});
        assert_eq!(*visto.lock().unwrap(), chiuso);
    }
}

#[test]
fn coda_fatti_falliti_e_stati() {
    let p = Prova::nuova();
    let visti: Arc<Mutex<Vec<String>>> = Arc::default();
    let v = visti.clone();
    let finto: Finto = Arc::new(move |c, pezzo| {
        v.lock().unwrap().push(c[3].clone());
        pezzo("\u{2588}\u{2592} 1 MB / 2 MB");
        Ok(if c[3] == "B.b" { 5 } else { 0 })
    });
    p.innesta("aggiorna.coda", finto);
    let stati = Stati::default();
    let passi = Mutex::new(Vec::new());
    esegui(&[el("A.a"), el("B.b")], &stati, &|| false, &|i, n| passi.lock().unwrap().push((i, n)), &|| {});
    assert_eq!(*visti.lock().unwrap(), ["A.a", "B.b"]);
    assert_eq!(stato(&stati, "A.a"), Passo::Fatto);
    assert_eq!(stato(&stati, "B.b"), Passo::Fallito(5));
    assert_eq!(conta(&stati), (1, 2));
    assert_eq!(passi.lock().unwrap().last(), Some(&(2, 2)));
}

#[test]
fn ferma_finisce_il_programma_in_corso_e_salta_gli_altri() {
    let p = Prova::nuova();
    let premuto = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let q = premuto.clone();
    let finto: Finto = Arc::new(move |_, _| {
        q.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(0)
    });
    p.innesta("aggiorna.coda", finto);
    let stati = Stati::default();
    let ferma = || premuto.load(std::sync::atomic::Ordering::SeqCst);
    esegui(&[el("A.a"), el("B.b"), el("C.c")], &stati, &ferma, &|_, _| {}, &|| {});
    assert_eq!(stato(&stati, "A.a"), Passo::Fatto);
    assert_eq!(stato(&stati, "B.b"), Passo::Fermato);
    assert_eq!(stato(&stati, "C.c"), Passo::Fermato);
}

/// La console finta vera: il programma parte, scrive nella console e il codice torna.
#[cfg(windows)]
#[test]
fn console_finta_vera() {
    let testo = std::cell::RefCell::new(String::new());
    let cmd: Vec<String> = ["cmd.exe", "/c", "echo", "prova-console"].iter().map(|s| (*s).to_string()).collect();
    let codice = super::super::console::esegui(&cmd, &mut || false, &mut |t| testo.borrow_mut().push_str(t)).unwrap();
    assert_eq!(codice, 0);
    assert!(testo.borrow().contains("prova-console"), "{:?}", testo.borrow());

    // chiusura a richiesta: un comando lungo si interrompe subito
    let lungo: Vec<String> = ["cmd.exe", "/c", "ping", "-n", "30", "127.0.0.1"].iter().map(|s| (*s).to_string()).collect();
    let giri = Cell::new(0);
    let inizio = std::time::Instant::now();
    let e = super::super::console::esegui(
        &lungo,
        &mut || {
            giri.set(giri.get() + 1);
            giri.get() > 3
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::Interrupted);
    assert!(inizio.elapsed().as_secs() < 15);
}

#[test]
fn motivi_in_parole_e_codici_particolari() {
    let c = |x: u32| x.cast_signed();
    assert!(motivo(c(0x8007_3D28)).unwrap().1.contains("amministratore"));
    assert!(motivo(c(0x8A15_0030)).unwrap().1.contains("versione vecchia"));
    assert!(motivo(c(0x8A15_0006)).unwrap().1.contains("chiudilo"));
    assert!(motivo(c(0xC000_0005)).unwrap().0.contains("winget"));
    assert_eq!(motivo(5), None);
    assert!(caduto(c(0xC000_0005)) && !caduto(c(0x8A15_0006)) && !caduto(1));
    // con i permessi si riprova chi li chiede e i codici sconosciuti, non «programma aperto»
    assert!(da_riprovare_con_permesso(c(0x8007_3D28)) && da_riprovare_con_permesso(c(0x8A15_0030)) && da_riprovare_con_permesso(5));
    // «installazione interrotta» di winget: SD Card Formatter (MSI per tutti gli utenti) fallisce senza permessi (1603) e con quelli riesce
    assert!(da_riprovare_con_permesso(c(0x8A15_0006)) && !da_riprovare_con_permesso(c(0xC000_0005)) && !da_riprovare_con_permesso(0));
    // tecnologia diversa e nessun aggiornamento adatto: i permessi non cambiano niente
    assert!(!da_riprovare_con_permesso(c(0x8A15_008E)) && !da_riprovare_con_permesso(c(0x8A15_002B)));
    assert!(motivo(c(0x8A15_008E)).is_some() && motivo(c(0x8A15_002B)).is_some());
    // «nessun aggiornamento applicabile» non e' un successo: WinRAR restava alla versione vecchia
    let p = Prova::nuova();
    let finto: Finto = Arc::new(|_, _| Ok(GIA_AGGIORNATO));
    p.innesta("aggiorna.coda", finto);
    let stati = Stati::default();
    esegui(&[el("A.a")], &stati, &|| false, &|_, _| {}, &|| {});
    assert_eq!(stato(&stati, "A.a"), Passo::Fallito(GIA_AGGIORNATO));
}

#[test]
fn con_permesso_legge_i_codici_e_salta_gli_id_strani() {
    let p = Prova::nuova();
    let visti: Arc<Mutex<Vec<String>>> = Arc::default();
    let v = visti.clone();
    let finto: FintoPermesso = Arc::new(move |ids| {
        v.lock().unwrap().extend(ids.iter().cloned());
        "\u{feff}A.a=0;B.b=-2147009240;Altro=7;rotto".to_string()
    });
    p.innesta("aggiorna.permesso", finto);
    let r = con_permesso(&["A.a".into(), "B.b".into(), "x'; calc; '".into()]).unwrap();
    assert_eq!(*visti.lock().unwrap(), ["A.a", "B.b"], "un id con apici non arriva al comando");
    assert_eq!((r.get("A.a"), r.get("B.b"), r.len()), (Some(&0), Some(&0x8007_3D28u32.cast_signed()), 2));
    assert!(con_permesso(&["a b".into()]).unwrap().is_empty());
}

/// Prova dal vero (Windows, serve il clic sul consenso): `ORGANIZER_PROVA_ID=<id winget> cargo test ... permesso_dal_vero -- --ignored --nocapture`
#[test]
#[ignore = "installa davvero un programma e chiede il consenso di Windows"]
fn permesso_dal_vero() {
    let id = crate::ambiente::variabile_piena("ORGANIZER_PROVA_ID").expect("ORGANIZER_PROVA_ID");
    let r = con_permesso(std::slice::from_ref(&id)).unwrap();
    println!("{r:?}");
    assert_eq!(r.get(&id).copied().filter(|c| *c == 0 || *c == GIA_AGGIORNATO), r.get(&id).copied());
    assert!(!r.is_empty());
}
