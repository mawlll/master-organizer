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

/// La sonda di una cartella che non si vede gira in un filo suo: si aspetta che risponda.
fn finche_torna(h: &mut banco::Finestra, cartella: &Path) {
    let fine = Instant::now() + Duration::from_secs(20);
    while banco::sezione::<Osserva>(h).attive.iter().any(|a| a.manca && a.cfg.cartella == cartella) {
        assert!(Instant::now() < fine, "non torna");
        banco::usa::<Osserva, _>(h, |s, f| s.giro(f));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Due cartelle, una su un disco che non si vede (rete spenta, o il programma e' amministratore):
/// resta accesa e ricordata, coi suoi file in attesa. Quando torna, quelli che c'erano non si muovono.
#[test]
fn una_cartella_che_non_si_vede_aspetta_e_non_si_dimentica() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("rete/vecchio.pdf", "v");
    p.file("rete/scelto.pdf", "s");
    let (rete, via) = (p.d.join("rete"), p.d.join("staccata"));
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("cartella", &rete.display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    premi(&mut h, &t("No"));
    // uno dei due aspetta l'ok
    banco::usa::<Osserva, _>(&mut h, |s, _| {
        let cfg = s.attive[1].cfg.clone();
        s.in_lista(&[rete.join("scelto.pdf")], &cfg);
        s.attive[1].visti.get_mut(&rete.join("scelto.pdf").display().to_string()).unwrap().gia = false;
        s.ricorda_accesa();
    });
    let file = file_acceso().unwrap();
    let voci = || -> (usize, usize) {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        (v["osservazioni"].as_array().unwrap().len(), v["lista"].as_array().unwrap().len())
    };
    assert_eq!(voci(), (2, 1));
    std::fs::rename(&rete, &via).unwrap();

    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(ORA);
        s.riaccendi(f);
    });
    assert!(banco::messaggio(&mut h2).is_none(), "nessuna domanda");
    assert_eq!(banco::stato(&mut h2).trim_end(), tf("{0} non raggiungibile", &[&rete.display()]));
    let s = banco::sezione::<Osserva>(&mut h2);
    assert!(s.attiva && s.attive.len() == 2 && s.attive[1].manca && s.tab.is_empty());
    assert_eq!(voci(), (2, 1), "ricordata per la prossima volta, col file in attesa");
    // la copia che prende il posto di questa non deve credere di sapere cosa c'era
    let gia = s.gia_visti();
    assert_eq!(gia.keys().collect::<Vec<_>>(), [&p.d.join("in").display().to_string()]);

    // torna il disco, nella stessa finestra
    std::fs::rename(&via, &rete).unwrap();
    finche_torna(&mut h2, &rete);
    due_giri(&mut h2);
    let s = banco::sezione::<Osserva>(&mut h2);
    let lista: Vec<_> = s.tab.righe.iter().filter_map(|r| r.ogg.0.file_name()).collect();
    assert_eq!(lista, ["scelto.pdf"], "il vecchio resta dov'e'");
    assert_eq!(voci(), (2, 1));

    // e nella copia nuova, che la vede: chi non era in elenco non diventa nuovo
    let mut h3 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h3, |s, f| {
        s.adesso = Some(ORA);
        s.riaccendi(f);
        s.restano_nuovi(&gia);
    });
    due_giri(&mut h3);
    assert_eq!(banco::sezione::<Osserva>(&mut h3).tab.len(), 1);

    // si spegne anche mentre non si vede, e allora si dimentica
    std::fs::rename(&rete, &via).unwrap();
    let mut h4 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h4, |s, f| s.riaccendi(f));
    banco::sezione::<Osserva>(&mut h4).campi.metti_testo("cartella", &rete.display().to_string());
    premi(&mut h4, &t("Avvia / Ferma"));
    assert_eq!(voci(), (1, 0));
}

/// Sparisce la seconda cartella e tocca prima alla prima: i file in attesa dell'altra restano in lista.
#[test]
fn il_giro_di_una_cartella_non_tocca_la_lista_delle_altre() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("rete/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("cartella", &p.d.join("rete").display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/a.pdf", "a");
    p.file("rete/b.pdf", "b");
    due_giri(&mut h);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 2);
    std::fs::remove_file(p.d.join("in/a.pdf")).unwrap();
    std::fs::rename(p.d.join("rete"), p.d.join("staccata")).unwrap();
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro_di(0, f));
    let s = banco::sezione::<Osserva>(&mut h);
    assert_eq!(s.tab.righe.iter().map(|r| nome(&r.ogg.0)).collect::<Vec<_>>(), ["b.pdf"]);
}

/// Il disco sparisce mentre la si guarda, e la copia nuova nasce prima che torni: i file in lista
/// restano, quelli arrivati intanto si vedono, i vecchi no.
#[test]
fn il_disco_sparisce_e_torna_dopo_la_copia_nuova() {
    let p = Prova::nuova();
    p.file("in/vecchio.pdf", "v");
    let (dentro, via) = (p.d.join("in"), p.d.join("staccata"));
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    premi(&mut h, &t("No"));
    p.file("in/primo.pdf", "1");
    due_giri(&mut h);
    std::fs::rename(&dentro, &via).unwrap();
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    let s = banco::sezione::<Osserva>(&mut h);
    assert!(s.attive[0].manca);
    assert_eq!(s.tab.len(), 1, "non si sa se il file c'e' ancora: resta in lista");
    let gia = s.gia_visti();
    assert_eq!(gia[&dentro.display().to_string()].len(), 1);

    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(ORA);
        s.riaccendi(f);
        s.restano_nuovi(&gia);
    });
    let s = banco::sezione::<Osserva>(&mut h2);
    assert!(s.attive[0].manca && s.tab.is_empty());
    assert_eq!(s.gia_visti(), gia, "passa anche alla copia dopo");
    std::fs::rename(&via, &dentro).unwrap();
    p.file("in/arrivato.pdf", "a");
    finche_torna(&mut h2, &dentro);
    due_giri(&mut h2);
    let mut lista: Vec<_> = banco::sezione::<Osserva>(&mut h2).tab.righe.iter().map(|r| nome(&r.ogg.0)).collect();
    lista.sort();
    assert_eq!(lista, ["arrivato.pdf", "primo.pdf"]);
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


/// La copia nuova del programma (scheda video interrotta, permessi di amministratore) riaccende la
/// cartella: chi aspettava ancora, o e' arrivato nel frattempo, non diventa «gia' presente».
#[test]
fn la_copia_nuova_non_dimentica_i_file_arrivati_nel_frattempo() {
    let p = Prova::nuova();
    p.file("in/vecchio.pdf", "v");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    premi(&mut h, &t("No")); // il vecchio resta dov'e'
    let gia = banco::sezione::<Osserva>(&mut h).gia_visti();
    let dentro = p.d.join("in");
    assert_eq!(gia[&dentro.display().to_string()], [dentro.join("vecchio.pdf").display().to_string()]);
    p.file("in/nuovo.pdf", "n");
    let mut h2 = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h2).adesso = Some(ORA);
    banco::usa::<Osserva, _>(&mut h2, |s, f| s.riaccendi(f));
    banco::sezione::<Osserva>(&mut h2).restano_nuovi(&gia);
    due_giri(&mut h2);
    let s = banco::sezione::<Osserva>(&mut h2);
    let lista: Vec<_> = s.tab.righe.iter().filter_map(|r| r.ogg.0.file_name()).collect();
    assert_eq!(lista, ["nuovo.pdf"]);
}
