// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Prestazioni nei giochi», con la finestra vera e un Windows finto: registro,
//! schermi e computer dei collaudi. Niente di quello vero viene letto o cambiato.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use organizer_core::ambiente::Sistema;
use organizer_core::giochi::registro::{Dato, Finto, Ramo, Registro};
use organizer_core::giochi::schermi::{Come, Finti, Schermi};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, messaggio, premi, stato, usa};

const BARRA: &str = r"Software\Microsoft\GameBar";

fn windows(p: &Prova) -> (Arc<Finto>, Arc<Finti>) {
    p.sistema(Sistema::Windows);
    let reg = Arc::new(Finto::default());
    reg.testi(Ramo::Macchina, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", &[("CurrentBuildNumber", "26100")]);
    let come: Arc<dyn Registro> = reg.clone();
    p.innesta("giochi.registro", come);
    let finti = Arc::new(Finti::default());
    let uno = Schermo { id: "1".into(), nome: "Prova".into(), largo: 1920, alto: 1080, hz: 60, possibili: vec![144, 120, 60] };
    finti.schermi.lock().unwrap().push(uno);
    let come: Arc<dyn Schermi> = finti.clone();
    p.innesta("giochi.schermi", come);
    (reg, finti)
}

fn hz(finti: &Finti) -> u32 {
    finti.schermi.lock().unwrap()[0].hz
}

fn fino_a(h: &mut banco::Finestra, cosa: &str, mut fatto: impl FnMut(&mut Prestazioni) -> bool) {
    let da = std::time::Instant::now();
    while !usa::<Prestazioni, _>(h, |s, _| fatto(s)) {
        assert!(da.elapsed() < Duration::from_secs(20), "{cosa}: mai");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn prova_a(h: &mut banco::Finestra, hz: u32) {
    usa::<Prestazioni, _>(h, |s, f| {
        let schermo = s.schermi[0].clone();
        s.prova(&schermo, hz, f);
    });
    banco::aspetta(h);
}

#[test]
fn si_accende_si_spegne_e_si_rimette() {
    let p = Prova::nuova();
    let (reg, _) = windows(&p);
    let mut h = banco::apri("Prestazioni");
    let gioco = t(Interruttore::ModalitaGioco.nome());
    let di = |testo: &str| format!("{}: {gioco}", t(testo));
    // aprirla non scrive niente
    assert!(reg.utente().is_empty());
    premi(&mut h, &di("Spegni"));
    assert_eq!(reg.utente(), [(BARRA.to_string(), "AutoGameModeEnabled".to_string(), Dato::Numero(0))]);
    assert!(stato(&mut h).contains(&gioco));
    premi(&mut h, &di("Rimetti com'era"));
    assert!(reg.utente().is_empty(), "com'era: senza il valore, non col valore acceso");
    // non riesce: si dice, e la riga resta com'e' davvero
    reg.rifiuta("AutoGameModeEnabled");
    premi(&mut h, &di("Spegni"));
    assert!(messaggio(&mut h).is_some());
    let s = banco::sezione::<Prestazioni>(&mut h);
    assert_eq!(s.interruttori[0], (Interruttore::ModalitaGioco, Stato { acceso: Some(true), nostra: false }));
}

#[test]
fn la_frequenza_si_prova_e_si_tiene_solo_se_lo_si_dice() {
    let p = Prova::nuova();
    let (_, finti) = windows(&p);
    let mut h = banco::apri("Prestazioni");
    prova_a(&mut h, 144);
    assert_eq!(hz(&finti), 144);
    premi(&mut h, &t("Torna com'era"));
    fino_a(&mut h, "il ritorno", |s| s.risposta.is_none());
    assert_eq!(hz(&finti), 60);
    prova_a(&mut h, 144);
    assert!(banco::sezione::<Prestazioni>(&mut h).in_prova.is_some(), "{:?} {:?} {}", messaggio(&mut h), stato(&mut h), hz(&finti));
    // un altro lavoro nel frattempo non mangia la risposta
    usa::<Prestazioni, _>(&mut h, |_, f| {
        let lento = |_: &_, _: &_| {
            std::thread::sleep(Duration::from_millis(300));
            Ok(())
        };
        f.in_fondo::<Prestazioni, ()>("altro", false, lento, |_, (), _| {});
    });
    premi(&mut h, &t("Tieni questa frequenza"));
    fino_a(&mut h, "la conferma", |s| s.risposta.is_none());
    banco::aspetta(&mut h);
    assert_eq!(hz(&finti), 144);
    let per_sempre = |finti: &Finti| finti.cambi.lock().unwrap().iter().filter(|c| c.2 == Come::PerSempre).count();
    assert_eq!(per_sempre(&finti), 1);
    assert_eq!(banco::sezione::<Prestazioni>(&mut h).schermi[0].hz, 144, "l'elenco e' riletto");
    // Windows non la accetta: si dice, e non resta niente in prova
    finti.rifiuta.store(120, Ordering::SeqCst);
    prova_a(&mut h, 120);
    assert!(messaggio(&mut h).is_some());
    assert!(banco::sezione::<Prestazioni>(&mut h).in_prova.is_none());
    assert_eq!(hz(&finti), 144);
}

#[test]
fn senza_risposta_o_chiudendo_torna_com_era() {
    let p = Prova::nuova();
    let (_, finti) = windows(&p);
    let mut h = banco::apri("Prestazioni");
    usa::<Prestazioni, _>(&mut h, |s, _| {
        s.in_prova = Some(InProva::avvia(Cambio::prova(&s.schermi[0], 144).unwrap(), Duration::from_millis(50), || {}));
    });
    fino_a(&mut h, "la scadenza", |s| s.in_prova.is_none());
    assert_eq!(hz(&finti), 60);
    assert!(stato(&mut h).contains(&t("Nessuna risposta: schermo riportato com'era.")));
    // il ritorno non riesce: lo si dice, invece di «com'era»
    usa::<Prestazioni, _>(&mut h, |s, _| {
        s.in_prova = Some(InProva::avvia(Cambio::prova(&s.schermi[0], 144).unwrap(), Duration::from_millis(50), || {}));
    });
    finti.rifiuta.store(60, Ordering::SeqCst);
    fino_a(&mut h, "la scadenza", |s| s.in_prova.is_none());
    assert!(messaggio(&mut h).unwrap().contains("Windows"));
    banco::ok(&mut h);
    finti.rifiuta.store(0, Ordering::SeqCst);
    finti.metti("1", 60, Come::Prova).unwrap();
    prova_a(&mut h, 144);
    assert_eq!(hz(&finti), 144);
    h.state_mut().app().chiudi();
    assert_eq!(hz(&finti), 60, "chiuso il programma a meta' prova");
    // chiuso appena data la risposta, con lo schermo ancora nero: il cambio finisce prima
    prova_a(&mut h, 144);
    finti.lento.store(400, Ordering::SeqCst);
    usa::<Prestazioni, _>(&mut h, |s, f| {
        s.rispondi(true, f);
        s.alla_chiusura();
        assert_eq!((hz(&finti), finti.cambi.lock().unwrap().last().unwrap().2), (144, Come::PerSempre));
    });
}

/// Finche' la prova e' aperta il programma ha un lavoro in corso, e non riparte da solo; intanto che lo
/// schermo torna com'era la finestra non aspetta.
#[test]
fn la_prova_e_un_lavoro_e_la_finestra_non_aspetta() {
    let p = Prova::nuova();
    let (_, finti) = windows(&p);
    let mut h = banco::apri("Prestazioni");
    banco::aspetta(&mut h);
    let prima = crate::ripresa::quanti_lavori();
    prova_a(&mut h, 144);
    assert!(crate::ripresa::quanti_lavori() > prima, "la prova conta come lavoro");
    usa::<Prestazioni, _>(&mut h, |s, f| s.rispondi(false, f));
    let da = std::time::Instant::now();
    while crate::ripresa::quanti_lavori() > prima {
        assert!(da.elapsed() < Duration::from_secs(20), "finita la prova il lavoro resta contato");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(hz(&finti), 60);
    // scade, e lo schermo ci mette quattro secondi: tempi larghi, una macchina carica si ferma anche per mezzo secondo
    usa::<Prestazioni, _>(&mut h, |s, _| {
        s.in_prova = Some(InProva::avvia(Cambio::prova(&s.schermi[0], 144).unwrap(), Duration::from_millis(50), || {}));
        finti.lento.store(4000, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(1000));
        let da = std::time::Instant::now();
        let prova = s.in_prova.as_ref().unwrap();
        assert!(prova.finita().is_none() && prova.risposta().is_none());
        assert!(da.elapsed() < Duration::from_millis(1500), "la finestra aspetta lo schermo");
    });
    fino_a(&mut h, "la scadenza", |s| s.in_prova.is_none());
    assert_eq!(hz(&finti), 60);
}

/// Fuori da Windows non ci sono interruttori ne' schermi: si apre e basta.
#[test]
fn senza_windows_si_apre_lo_stesso() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    let mut h = banco::apri("Prestazioni");
    let s = banco::sezione::<Prestazioni>(&mut h);
    assert!(s.interruttori.is_empty() && s.schermi.is_empty());
    assert!(messaggio(&mut h).is_none());
}
