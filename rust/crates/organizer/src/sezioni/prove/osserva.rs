// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Osserva, con la finestra vera. L'ora dei controlli e' finta
//! (`adesso`): i file nuovi risultano «fermi» senza aspettare.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

const ORA: f64 = 1.0e12;

fn prepara(p: &Prova, h: &mut banco::Finestra) {
    let s = banco::sezione::<Osserva>(h);
    s.campi.metti_testo("cartella", &p.d.join("in").display().to_string());
    s.campi.metti_testo("destinazione", &p.d.join("fuori").display().to_string());
    s.adesso = Some(ORA);
}

/// Due controlli: il primo vede il file nuovo, il secondo (dopo «stabile») lo trova fermo.
fn due_giri(h: &mut banco::Finestra) {
    banco::usa::<Osserva, _>(h, |s, f| s.giro(f));
    banco::usa::<Osserva, _>(h, |s, f| {
        s.adesso = Some(ORA + 100.0);
        s.giro(f);
    });
}

#[test]
fn propone_solo_i_nuovi_e_sposta_al_mio_ok() {
    let p = Prova::nuova();
    p.file("in/vecchio.pdf", "v");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::sezione::<Osserva>(&mut h).attiva);
    assert!(banco::messaggio(&mut h).unwrap().contains(&tf("Ci sono già {0} file in questa cartella. Li metto in lista?", &[&1])));
    premi(&mut h, &t("No"));
    p.file("in/nuovo.pdf", "n");
    due_giri(&mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    assert_eq!(s.tab.len(), 1); // il file di prima dell'avvio non si tocca
    assert_eq!(s.tab.righe[0].valori[0], "nuovo.pdf");
    assert!(s.tab.righe[0].valori[1].ends_with("nuovo.pdf"));
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Osserva: {0} file in attesa del tuo ok.", &[&1]));
    // un altro controllo non lo propone due volte
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    assert!(p.d.join("fuori/PDF/nuovo.pdf").is_file());
    assert!(p.d.join("in/vecchio.pdf").is_file());
    assert!(banco::sezione::<Osserva>(&mut h).tab.is_empty());
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Spostati {0}.", &[&1]));
    premi(&mut h, &t("Avvia / Ferma"));
    let s = banco::sezione::<Osserva>(&mut h);
    assert!(!s.attiva);
    assert_eq!(s.stato_testo, t("Spenta."));
}

#[test]
fn da_solo_chiede_prima_e_poi_sposta_senza_chiedere() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    s.campi.metti_indice("modo", 1);
    s.campi.metti_indice("regola", 1); // dalla A alla Z
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(!banco::sezione::<Osserva>(&mut h).attiva); // prima la domanda
    banco::si(&mut h);
    assert!(banco::sezione::<Osserva>(&mut h).attiva);
    p.file("in/zeta.txt", "z");
    due_giri(&mut h);
    aspetta(&mut h);
    assert!(p.d.join("fuori/Z/zeta.txt").is_file());
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Osserva: spostati {0}.", &[&1]));
}

#[test]
fn riparte_da_sola_all_accensione_del_computer() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    s.campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    assert!(banco::sezione::<Osserva>(&mut h).attiva);
    assert!(file_acceso().is_some_and(|f| f.is_file())); // ricordata
    // una finestra nuova (il programma ripartito): spenta, ma il ricordo c'e'
    let mut h2 = banco::apri("Osserva");
    assert!(!banco::sezione::<Osserva>(&mut h2).attiva);
    banco::usa::<Osserva, _>(&mut h2, |s, f| s.riaccendi_da_sistema(f));
    let s2 = banco::sezione::<Osserva>(&mut h2);
    assert!(s2.attiva && s2.automazione_attiva());
    assert_eq!(s2.campi.testo("destinazione"), p.d.join("fuori").display().to_string());
    // fermata a mano: il ricordo sparisce e al prossimo avvio non riparte
    premi(&mut h2, &t("Avvia / Ferma"));
    assert!(!banco::sezione::<Osserva>(&mut h2).attiva);
    assert!(file_acceso().is_some_and(|f| !f.exists()));
    let mut h3 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h3, |s, f| s.riaccendi_da_sistema(f));
    assert!(!banco::sezione::<Osserva>(&mut h3).attiva);
}

#[test]
fn tempi_sbagliati_e_cartelle_mancanti() {
    let p = Prova::nuova();
    p.file("in/a.txt", "a");
    let mut h = banco::apri("Osserva");
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("destinazione", "  ");
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Scegli la cartella da osservare e dove smistare.")));
    banco::ok(&mut h);
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("ogni", "inf");
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("I tempi sono numeri di secondi.")));
    banco::ok(&mut h);
    assert!(!banco::sezione::<Osserva>(&mut h).attiva);
}

#[test]
fn il_controllo_gira_anche_a_sezione_nascosta() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("ogni", "0"); // diventa 2 s
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/b.pdf", "b");
    // un'altra sezione in vista: il tic della finestra fa lo stesso i controlli
    let app = h.state_mut().app();
    let i = app.indice_di("Spazio").unwrap();
    app.scegli(i);
    banco::usa::<Osserva, _>(&mut h, |s, _| s.adesso = Some(ORA + 100.0));
    let fine = Instant::now() + Duration::from_secs(10);
    while banco::sezione::<Osserva>(&mut h).tab.is_empty() && Instant::now() < fine {
        std::thread::sleep(Duration::from_millis(200));
        banco::usa::<Osserva, _>(&mut h, |s, _| s.adesso = s.adesso.map(|x| x + 100.0));
        h.step();
    }
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
}

#[test]
fn riavviando_i_file_in_attesa_restano_e_gli_zero_byte_non_contano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("in/vuoto.pdf", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/nuovo.pdf", "n");
    due_giri(&mut h);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
    premi(&mut h, &t("Avvia / Ferma")); // ferma
    premi(&mut h, &t("Avvia / Ferma")); // riavvia
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Osserva: {0} file in attesa del tuo ok.", &[&1]));
    // il vuoto, riempito, e' un file nuovo
    p.file("in/vuoto.pdf", "adesso c'e'");
    banco::sezione::<Osserva>(&mut h).adesso = Some(ORA + 200.0);
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    banco::sezione::<Osserva>(&mut h).adesso = Some(ORA + 300.0);
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 2);
    // anche dopo la chiusura del programma: i file in attesa tornano in lista
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| s.riaccendi(f));
    assert_eq!(banco::sezione::<Osserva>(&mut h2).tab.len(), 2);
    assert!(banco::sezione::<Osserva>(&mut h2).attiva);
}

#[test]
fn due_cartelle_insieme() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("altra/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("cartella", &p.d.join("altra").display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    assert_eq!(banco::sezione::<Osserva>(&mut h).stato_testo, tf("Accesa: guardo {0} cartelle.", &[&2]));
    p.file("in/uno.pdf", "1");
    p.file("altra/due.pdf", "2");
    due_giri(&mut h);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 2);
    premi(&mut h, &t("Avvia / Ferma")); // ferma solo quella scritta nel campo
    assert!(banco::sezione::<Osserva>(&mut h).attiva);
    assert_eq!(banco::sezione::<Osserva>(&mut h).stato_testo, t("Accesa: guardo la cartella."));
}

#[test]
fn mai_in_tondo_fra_due_cartelle_che_spostano_da_sole() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("fuori/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    s.campi.metti_testo("cartella", &p.d.join("fuori").display().to_string());
    s.campi.metti_testo("destinazione", &p.d.join("in").display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::messaggio(&mut h).is_some_and(|m| m.contains(&t(
        "Così i file girerebbero in tondo fra le cartelle osservate: scegli un'altra destinazione."
    ))));
}

#[test]
fn file_identici_al_mio_ok_chiede_cosa_fare() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("fuori/PDF/a.pdf", "stesso");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/a.pdf", "stesso");
    due_giri(&mut h);
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).is_some());
    premi(&mut h, &t("Annulla e chiudi"));
    assert!(p.d.join("in/a.pdf").is_file()); // annullato: non si muove niente
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    premi(&mut h, &t("Affianca"));
    aspetta(&mut h);
    assert!(p.d.join("fuori/PDF/a (2).pdf").is_file());
    assert!(!p.d.join("in/a.pdf").exists());
}

#[test]
fn con_si_i_file_gia_presenti_vanno_in_lista() {
    let p = Prova::nuova();
    p.file("in/vecchio.pdf", "v");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    assert_eq!(s.tab.len(), 1);
    assert_eq!(s.tab.righe[0].valori[0], "vecchio.pdf");
    due_giri(&mut h);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1); // niente doppi
}
