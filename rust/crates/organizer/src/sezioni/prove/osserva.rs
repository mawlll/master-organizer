// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Osserva, con la finestra vera. L'ora dei controlli e' finta
//! (`adesso`): i file nuovi risultano «fermi» senza aspettare.

use std::sync::LazyLock;

use organizer_core::osserva::MontaggioFinto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

/// Quella di adesso: gli annullamenti si segnano con l'ora vera.
static ORA: LazyLock<f64> = LazyLock::new(|| {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
});

fn prepara(p: &Prova, h: &mut banco::Finestra) {
    let s = banco::sezione::<Osserva>(h);
    s.campi.metti_testo("cartella", &p.d.join("in").display().to_string());
    s.campi.metti_testo("destinazione", &p.d.join("fuori").display().to_string());
    s.adesso = Some(*ORA);
}

/// Due controlli: il primo vede il file nuovo, il secondo (dopo «stabile») lo trova fermo.
fn due_giri(h: &mut banco::Finestra) {
    banco::usa::<Osserva, _>(h, |s, f| s.giro(f));
    banco::usa::<Osserva, _>(h, |s, f| {
        s.adesso = Some(*ORA + 100.0);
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
        s.attive[1].visti.file.get_mut(&rete.join("scelto.pdf").display().to_string()).unwrap().gia = false;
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
        s.adesso = Some(*ORA);
        s.riaccendi(f);
    });
    assert!(banco::messaggio(&mut h2).is_none(), "nessuna domanda");
    assert_eq!(banco::stato(&mut h2).trim_end(), tf("{0} non raggiungibile", &[&rete.display()]));
    let s = banco::sezione::<Osserva>(&mut h2);
    assert!(s.attiva && s.attive.len() == 2 && s.attive[1].manca && s.tab.is_empty());
    assert_eq!(voci(), (2, 1), "ricordata per la prossima volta, col file in attesa");
    // la copia che prende il posto di questa non deve credere di sapere cosa c'era
    let visti = s.visti();
    assert_eq!(visti.keys().collect::<Vec<_>>(), [&p.d.join("in").display().to_string()]);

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
        s.adesso = Some(*ORA);
        s.riaccendi(f);
        s.continua_da(&visti);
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
    let visti = s.visti();
    assert_eq!(visti[&dentro.display().to_string()].file.values().filter(|v| v.gia).count(), 1);

    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA);
        s.riaccendi(f);
        s.continua_da(&visti);
    });
    let s = banco::sezione::<Osserva>(&mut h2);
    assert!(s.attive[0].manca && s.tab.is_empty());
    assert_eq!(s.visti(), visti, "passa anche alla copia dopo");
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
    banco::usa::<Osserva, _>(&mut h, |s, _| s.adesso = Some(*ORA + 100.0));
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
    banco::sezione::<Osserva>(&mut h).adesso = Some(*ORA + 200.0);
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    banco::sezione::<Osserva>(&mut h).adesso = Some(*ORA + 300.0);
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
    let visti = banco::sezione::<Osserva>(&mut h).visti();
    let dentro = p.d.join("in");
    let di_dentro = &visti[&dentro.display().to_string()].file;
    assert_eq!(di_dentro.keys().collect::<Vec<_>>(), [&dentro.join("vecchio.pdf").display().to_string()]);
    p.file("in/nuovo.pdf", "n");
    let mut h2 = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h2).adesso = Some(*ORA);
    banco::usa::<Osserva, _>(&mut h2, |s, f| s.riaccendi(f));
    banco::sezione::<Osserva>(&mut h2).continua_da(&visti);
    due_giri(&mut h2);
    let s = banco::sezione::<Osserva>(&mut h2);
    let lista: Vec<_> = s.tab.righe.iter().filter_map(|r| r.ogg.0.file_name()).collect();
    assert_eq!(lista, ["nuovo.pdf"]);
}

/// Accesa in «sposta da solo», senza prendere i file gia' presenti.
fn accendi_da_sola(p: &Prova, h: &mut banco::Finestra) {
    prepara(p, h);
    banco::sezione::<Osserva>(h).campi.metti_indice("modo", 1);
    premi(h, &t("Avvia / Ferma"));
    banco::si(h); // «senza chiedere»
    if banco::messaggio(h).is_some() {
        premi(h, &t("No")); // «sposto anche loro?»
    }
    assert!(banco::sezione::<Osserva>(h).attiva);
}

/// Tre controlli a cento secondi l'uno dall'altro, a partire da `da`.
fn tre_giri(h: &mut banco::Finestra, da: f64) {
    for i in 0..3 {
        banco::usa::<Osserva, _>(h, |s, f| {
            s.adesso = Some(*ORA + da + 100.0 * f64::from(i));
            s.giro(f);
        });
        aspetta(h);
    }
}

#[test]
fn un_file_gia_presente_che_si_modifica_resta_dov_e() {
    let p = Prova::nuova();
    p.file("in/tesi.docx", "prima stesura");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    tre_giri(&mut h, 0.0);
    p.file("in/tesi.docx", "seconda stesura, piu' lunga");
    p.file("in/arrivato.txt", "a");
    tre_giri(&mut h, 1000.0);
    assert!(p.d.join("in/tesi.docx").is_file(), "c'era gia': non si sposta");
    assert!(p.d.join("fuori/TXT/arrivato.txt").is_file(), "i nuovi si'");
}

#[test]
fn un_file_rimesso_dal_registro_non_si_risposta() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    // annullato subito (la cartella non l'ha ancora riguardata) e annullato con calma
    for (nome, con_calma) in [("subito.txt", false), ("dopo.txt", true)] {
        let dentro = p.file(&format!("in/{nome}"), nome);
        let da = if con_calma { 5000.0 } else { 0.0 };
        for i in 0..2 {
            banco::usa::<Osserva, _>(&mut h, |s, f| {
                s.adesso = Some(*ORA + da + 100.0 * f64::from(i));
                s.giro(f);
            });
            aspetta(&mut h);
        }
        assert!(!dentro.exists(), "{nome}: spostato");
        if con_calma {
            tre_giri(&mut h, da + 1000.0);
        }
        let registro = organizer_core::sicuro::elenco_registri().into_iter().find(|d| d["annullato"] == false).unwrap();
        let registro = PathBuf::from(registro["file"].as_str().unwrap());
        assert_eq!(organizer_core::sicuro::annulla_registro(&registro).unwrap().0, 1);
        tre_giri(&mut h, da + 2000.0);
        assert!(dentro.is_file(), "{nome}: rimesso a posto, resta li'");
    }
    // la cartella funziona ancora, e un file nuovo con lo stesso nome e' nuovo
    std::fs::remove_file(p.d.join("in/dopo.txt")).unwrap();
    tre_giri(&mut h, 10_000.0);
    p.file("in/dopo.txt", "scaricato di nuovo");
    tre_giri(&mut h, 11_000.0);
    assert!(!p.d.join("in/dopo.txt").exists());
}

/// I dischi finti: `quale` e' quello montato in `posto`, tutto il resto sta sulla base.
fn dischi(p: &Prova, posto: &Path, quale: &str) {
    let (posto, quale) = (posto.to_path_buf(), quale.to_string());
    let finto: MontaggioFinto = Arc::new(move |c| if c.starts_with(&posto) { quale.clone() } else { "/|1".into() });
    p.innesta("osserva.montaggio", finto);
}

/// Il punto di montaggio di un disco di rete su Linux: a disco staccato e' una cartella vuota che si legge
/// bene. Accesa prima che il disco si monti, e poi col disco che va e viene, non sposta i file di prima.
#[test]
fn il_disco_montato_dopo_non_si_svuota() {
    let p = Prova::nuova();
    let (dentro, via) = (p.d.join("in"), p.d.join("disco"));
    p.file("disco/vecchio.txt", "v");
    std::fs::create_dir(&dentro).unwrap();
    let monta = |si: bool| {
        if si {
            std::fs::remove_dir(&dentro).unwrap();
            std::fs::rename(&via, &dentro).unwrap();
        } else {
            std::fs::rename(&dentro, &via).unwrap();
            std::fs::create_dir(&dentro).unwrap();
        }
        dischi(&p, &dentro, if si { "/mnt/nas|2" } else { "/|1" });
    };
    dischi(&p, &dentro, "/|1");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    monta(true);
    tre_giri(&mut h, 0.0);
    assert!(dentro.join("vecchio.txt").is_file());
    let disco = || -> String {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(file_acceso().unwrap()).unwrap()).unwrap();
        v["osservazioni"][0]["disco"].as_str().unwrap().to_string()
    };
    assert_eq!(disco(), "/mnt/nas|2", "ricordato per il prossimo avvio");
    // staccato e riattaccato
    monta(false);
    tre_giri(&mut h, 1000.0);
    assert!(banco::sezione::<Osserva>(&mut h).attive[0].manca);
    p.file("disco/arrivato.txt", "a");
    monta(true);
    finche_torna(&mut h, &dentro);
    tre_giri(&mut h, 2000.0);
    assert!(dentro.join("vecchio.txt").is_file());
    assert!(p.d.join("fuori/TXT/arrivato.txt").is_file());
    // al riavvio il disco non c'e' ancora: si aspetta
    monta(false);
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| s.riaccendi(f));
    assert_eq!(banco::stato(&mut h2).trim_end(), tf("{0} non raggiungibile", &[&dentro.display()]));
    assert_eq!(disco(), "/mnt/nas|2");
    monta(true);
    finche_torna(&mut h2, &dentro);
    tre_giri(&mut h2, 3000.0);
    assert!(dentro.join("vecchio.txt").is_file());
}

/// Il disco si monta durante un lavoro lungo, e subito dopo il programma riparte: la copia nuova non deve
/// prendere per arrivi i file che quella di prima non ha mai visto.
#[test]
fn la_copia_nuova_trova_un_disco_che_prima_non_c_era() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let dentro = p.d.join("in");
    dischi(&p, &dentro, "/|1");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    let visti = banco::sezione::<Osserva>(&mut h).visti();
    p.file("in/vecchio.txt", "sta sul NAS da anni");
    dischi(&p, &dentro, "/mnt/nas|2");
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA);
        s.riaccendi(f);
        s.continua_da(&visti);
    });
    tre_giri(&mut h2, 100.0);
    assert!(dentro.join("vecchio.txt").is_file());
    p.file("in/arrivato.txt", "a");
    tre_giri(&mut h2, 1000.0);
    assert!(p.d.join("fuori/TXT/arrivato.txt").is_file());
}

/// Un annullamento e subito la copia nuova: quella di prima non ha fatto in tempo a vedere i file rimessi.
#[test]
fn la_copia_nuova_sa_degli_annullamenti() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    let f = p.file("in/a.txt", "a");
    tre_giri(&mut h, 0.0);
    assert!(!f.exists());
    let registro = PathBuf::from(organizer_core::sicuro::elenco_registri()[0]["file"].as_str().unwrap());
    organizer_core::sicuro::annulla_registro(&registro).unwrap();
    let visti = banco::sezione::<Osserva>(&mut h).visti();
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA);
        s.riaccendi(f);
        s.continua_da(&visti);
    });
    tre_giri(&mut h2, 1000.0);
    assert!(f.is_file());
}

/// Da solo, e i file identici restano dov'e' sono: finche' non cambiano.
#[test]
fn un_file_identico_lasciato_li_parte_quando_cambia() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("fuori/CSV/export.csv", "A");
    let mut h = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("uguali", 2);
    accendi_da_sola(&p, &mut h);
    let f = p.file("in/export.csv", "A");
    tre_giri(&mut h, 0.0);
    assert!(f.is_file());
    p.file("in/export.csv", "quello di domani");
    tre_giri(&mut h, 1000.0);
    assert!(!f.exists());
    assert_eq!(std::fs::read_to_string(p.d.join("fuori/CSV/export (2).csv")).unwrap(), "quello di domani");
}

/// Si smista su un disco di rete che adesso e' staccato, anche dopo aver riacceso il computer: si aspetta.
#[test]
fn se_manca_il_disco_dove_si_smista_i_file_aspettano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let nas = p.d.join("nas");
    std::fs::create_dir(&nas).unwrap();
    let posto = nas.display().to_string();
    dischi(&p, &nas, &format!("{posto}|2"));
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    let dest = nas.join("ordinati");
    let s = banco::sezione::<Osserva>(&mut h);
    s.campi.metti_testo("destinazione", &dest.display().to_string());
    s.campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    dischi(&p, &nas, &format!("{}|1", p.d.display()));
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA);
        s.riaccendi(f);
    });
    let f = p.file("in/fattura.pdf", "f");
    tre_giri(&mut h2, 0.0);
    assert!(f.is_file() && !dest.exists());
    assert_eq!(banco::stato(&mut h2).trim_end(), tf("{0} non raggiungibile", &[&dest.display()]));
    // un altro riavvio, e il disco non c'e' ancora: chi aspettava non diventa «gia' presente»
    let mut h3 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h3, |s, f| {
        s.adesso = Some(*ORA + 500.0);
        s.riaccendi(f);
    });
    let fermi = |h: &mut banco::Finestra| -> Vec<PathBuf> {
        banco::sezione::<Osserva>(h).attive[0].fermi.iter().map(|x| x.file.clone()).collect()
    };
    assert_eq!(fermi(&mut h3), std::slice::from_ref(&f));
    tre_giri(&mut h3, 600.0);
    assert!(f.is_file());
    dischi(&p, &nas, &format!("{posto}|2"));
    tre_giri(&mut h3, 1000.0);
    assert!(dest.join("PDF/fattura.pdf").is_file());
    assert!(fermi(&mut h3).is_empty());
}

/// Tornato il disco se ne spostano cinquanta per volta: se si spegne prima della fine, gli altri aspettano ancora.
#[test]
fn quelli_del_gruppo_dopo_non_si_dimenticano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    for i in 0..60 {
        p.file(&format!("in/f{i:02}.txt"), "x");
    }
    let restano = || std::fs::read_dir(p.d.join("in")).unwrap().count() - 1;
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    banco::usa::<Osserva, _>(&mut h, |s, f| {
        s.adesso = Some(*ORA + 100.0);
        s.giro(f);
    });
    aspetta(&mut h);
    assert_eq!(restano(), 10);
    // spento qui: riacceso, i dieci non sono «gia' presenti»
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA + 200.0);
        s.riaccendi(f);
    });
    tre_giri(&mut h2, 300.0);
    assert_eq!(restano(), 0);
    assert!(banco::sezione::<Osserva>(&mut h2).attive[0].fermi.is_empty());
}

/// Il disco sparisce mentre si guardano le date: quei file non sono «senza un posto», e al ritorno partono.
#[test]
fn chi_non_si_legge_per_un_momento_non_resta_li() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let (foto, via) = (p.d.join("in/foto.jpg"), p.d.join("foto.jpg"));
    let (da, a) = (foto.clone(), via.clone());
    let finto: sposta::DataImpossibile = Arc::new(move |q: &Path| nome(q) == "foto.jpg" && std::fs::rename(&da, &a).is_ok());
    p.innesta("sposta.data_impossibile", finto);
    let mut h = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("regola", 3);
    accendi_da_sola(&p, &mut h);
    p.file("in/foto.jpg", "f");
    due_giri(&mut h);
    aspetta(&mut h);
    assert!(via.is_file() && !foto.exists());
    p.togli_innesto("sposta.data_impossibile");
    std::fs::rename(&via, &foto).unwrap();
    tre_giri(&mut h, 1000.0);
    tre_giri(&mut h, 2000.0);
    assert!(!foto.exists() && !via.exists(), "smistata");
}

/// Riacceso a disco di rete staccato, con un file salvato nella cartella che sta sotto: la lista che aspettava
/// l'ok e' ancora quella, anche dopo un altro riavvio.
#[test]
fn la_lista_aspetta_il_suo_disco() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let (dentro, via) = (p.d.join("in"), p.d.join("disco"));
    dischi(&p, &dentro, "/mnt/nas|2");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/arrivo.pdf", "a");
    due_giri(&mut h);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
    std::fs::rename(&dentro, &via).unwrap();
    std::fs::create_dir(&dentro).unwrap();
    dischi(&p, &dentro, "/|1");
    for _ in 0..2 {
        let mut h2 = banco::apri("Osserva");
        banco::usa::<Osserva, _>(&mut h2, |s, f| {
            s.adesso = Some(*ORA + 200.0);
            s.riaccendi(f);
        });
        p.file("in/sotto.txt", "salvato nella cartella che sta sotto");
        finche_torna(&mut h2, &dentro);
        tre_giri(&mut h2, 300.0);
        let s = banco::sezione::<Osserva>(&mut h2);
        assert_eq!((s.attive[0].manca, s.attive[0].attesa.len()), (false, 1));
        assert!(s.tab.righe.iter().all(|r| nome(&r.ogg.0) != "arrivo.pdf"));
    }
    let mut h3 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h3, |s, f| {
        s.adesso = Some(*ORA + 500.0);
        s.riaccendi(f);
    });
    std::fs::remove_dir_all(&dentro).unwrap();
    std::fs::rename(&via, &dentro).unwrap();
    dischi(&p, &dentro, "/mnt/nas|2");
    tre_giri(&mut h3, 600.0);
    let s = banco::sezione::<Osserva>(&mut h3);
    assert!(s.attive[0].attesa.is_empty() && s.tab.righe.iter().any(|r| nome(&r.ogg.0) == "arrivo.pdf"));
}

/// Lo stesso, col mio ok: le righe restano in lista.
#[test]
fn se_manca_il_disco_dove_si_smista_le_righe_aspettano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let nas = p.d.join("nas");
    std::fs::create_dir(&nas).unwrap();
    let posto = nas.display().to_string();
    dischi(&p, &nas, &format!("{posto}|2"));
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    let dest = nas.join("ordinati");
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("destinazione", &dest.display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    let f = p.file("in/fattura.pdf", "f");
    due_giri(&mut h);
    dischi(&p, &nas, &format!("{}|1", p.d.display()));
    premi(&mut h, &t("Sposta gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&tf("{0} non raggiungibile", &[&dest.display()])));
    banco::ok(&mut h);
    assert!(f.is_file() && !dest.exists());
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 1);
    dischi(&p, &nas, &format!("{posto}|2"));
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    assert!(dest.join("PDF/fattura.pdf").is_file());
}

/// La domanda conta solo i file con le estensioni scelte: gli altri non si toccano comunque.
#[test]
fn la_domanda_conta_solo_le_estensioni_scelte() {
    let p = Prova::nuova();
    for n in ["in/a.pdf", "in/b.jpg", "in/c.jpg"] {
        p.file(n, n);
    }
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("est", "pdf");
    premi(&mut h, &t("Avvia / Ferma"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&tf("Ci sono già {0} file in questa cartella. Li metto in lista?", &[&1])));
    banco::si(&mut h);
    let lista: Vec<_> = banco::sezione::<Osserva>(&mut h).tab.righe.iter().map(|r| nome(&r.ogg.0)).collect();
    assert_eq!(lista, ["a.pdf"]);
}

/// Cinquanta file con una data impossibile non tengono il posto a quelli buoni.
#[test]
fn chi_non_ha_un_posto_non_ferma_gli_altri() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let finto: sposta::DataImpossibile = Arc::new(|q: &Path| nome(q).starts_with("storto"));
    p.innesta("sposta.data_impossibile", finto);
    let mut h = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("regola", 3);
    accendi_da_sola(&p, &mut h);
    for i in 0..50 {
        p.file(&format!("in/storto{i}.txt"), "x");
    }
    let buono = p.file("in/zeta.txt", "b");
    tre_giri(&mut h, 0.0);
    tre_giri(&mut h, 1000.0);
    assert!(!buono.exists() && p.d.join("in/storto0.txt").is_file());
}

/// Il disco osservato si stacca a finestra aperta, e nella cartella che sta sotto si salva un file: le righe in
/// lista aspettano il loro disco, anche se intanto si riavvia.
#[test]
fn staccato_a_finestra_aperta_la_lista_resta() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let (dentro, via) = (p.d.join("in"), p.d.join("disco"));
    dischi(&p, &dentro, "/mnt/nas|2");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/arrivo.pdf", "a");
    due_giri(&mut h);
    std::fs::rename(&dentro, &via).unwrap();
    p.file("in/sotto.txt", "salvato nella cartella che sta sotto");
    dischi(&p, &dentro, "/|1");
    tre_giri(&mut h, 200.0);
    let s = banco::sezione::<Osserva>(&mut h);
    assert_eq!((s.attive[0].attesa.len(), s.attive[0].attesa[0].0.as_str()), (1, "/mnt/nas|2"));
    let di_nuovo = |h: &mut banco::Finestra, ora: f64| {
        std::fs::remove_dir_all(&dentro).unwrap();
        std::fs::rename(&via, &dentro).unwrap();
        dischi(&p, &dentro, "/mnt/nas|2");
        tre_giri(h, ora);
        let s = banco::sezione::<Osserva>(h);
        assert!(s.tab.righe.iter().any(|r| nome(&r.ogg.0) == "arrivo.pdf"));
        assert!(s.attive[0].attesa.is_empty());
    };
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA + 600.0);
        s.riaccendi(f);
    });
    di_nuovo(&mut h2, 700.0);
}

/// Il disco osservato si toglie a meta' del gruppo: chi non e' andato aspetta ancora, anche dopo un riavvio.
#[test]
fn tolto_il_disco_a_meta_gli_altri_aspettano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let (dentro, via) = (p.d.join("in"), p.d.join("tolto"));
    let (da, a) = (dentro.clone(), via.clone());
    let finto: sposta::DataImpossibile = Arc::new(move |q: &Path| nome(q) == "c.jpg" && std::fs::rename(&da, &a).is_err());
    p.innesta("sposta.data_impossibile", finto);
    let mut h = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("regola", 3);
    accendi_da_sola(&p, &mut h);
    for n in ["a", "b", "c"] {
        p.file(&format!("in/{n}.jpg"), n);
    }
    due_giri(&mut h);
    aspetta(&mut h);
    assert!(via.is_dir() && !dentro.exists());
    assert_eq!(banco::sezione::<Osserva>(&mut h).attive[0].fermi.len(), 3);
    p.togli_innesto("sposta.data_impossibile");
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA + 300.0);
        s.riaccendi(f);
    });
    std::fs::rename(&via, &dentro).unwrap();
    finche_torna(&mut h2, &dentro);
    tre_giri(&mut h2, 400.0);
    assert!(["a.jpg", "b.jpg", "c.jpg"].iter().all(|n| !dentro.join(n).exists()), "smistati");
    assert!(banco::sezione::<Osserva>(&mut h2).attive[0].fermi.is_empty());
}

/// Un file che aspettava il disco dove si smista, spostato a mano e poi rimesso da un annullamento: non e' piu'
/// un arrivo, nemmeno dopo un riavvio.
#[test]
fn chi_aspettava_e_viene_rimesso_resta_dov_e() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let nas = p.d.join("nas");
    std::fs::create_dir(&nas).unwrap();
    let posto = nas.display().to_string();
    dischi(&p, &nas, &format!("{posto}|2"));
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    let s = banco::sezione::<Osserva>(&mut h);
    s.campi.metti_testo("destinazione", &nas.join("ordinati").display().to_string());
    s.campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    dischi(&p, &nas, &format!("{}|1", p.d.display()));
    let f = p.file("in/fattura.pdf", "f");
    let altra = p.file("in/altra.pdf", "lunga diversa: stessa misura e stessa ora sarebbero lo stesso file");
    tre_giri(&mut h, 0.0);
    let fermi = |h: &mut banco::Finestra| banco::sezione::<Osserva>(h).attive[0].fermi.len();
    assert_eq!(fermi(&mut h), 2);
    let r = sposta::esegui(&[(f.clone(), p.d.join("mano/fattura.pdf"))], false, None, None, None);
    assert_eq!(r.andati, std::slice::from_ref(&f));
    tre_giri(&mut h, 500.0);
    assert_eq!(fermi(&mut h), 1, "quello portato via da altri non aspetta piu'");
    assert_eq!(organizer_core::sicuro::annulla_registro(&r.registro.unwrap()).unwrap().0, 1);
    tre_giri(&mut h, 1000.0);
    let mut h2 = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h2, |s, f| {
        s.adesso = Some(*ORA + 1500.0);
        s.riaccendi(f);
    });
    dischi(&p, &nas, &format!("{posto}|2"));
    tre_giri(&mut h2, 1600.0);
    assert!(f.is_file(), "rimesso: resta dov'e'");
    assert!(!altra.exists(), "l'altra aspettava davvero");
}

/// Al mio ok: i primi cinquanta in lista non nascondono gli altri, e chi non ha un posto non si richiede sempre.
#[test]
fn al_mio_ok_entrano_in_lista_tutti() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("regola", 3);
    premi(&mut h, &t("Avvia / Ferma"));
    for i in 0..120 {
        p.file(&format!("in/f{i:03}.txt"), "x");
    }
    let chiesti = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c = chiesti.clone();
    // i primi sessanta non hanno una data
    let finto: sposta::DataImpossibile = Arc::new(move |q: &Path| nome(q).as_str() < "f060" && c.fetch_add(1, Ordering::SeqCst) < usize::MAX);
    p.innesta("sposta.data_impossibile", finto);
    due_giri(&mut h);
    tre_giri(&mut h, 200.0);
    tre_giri(&mut h, 600.0);
    assert_eq!(banco::sezione::<Osserva>(&mut h).tab.len(), 60);
    let quanti = chiesti.load(Ordering::SeqCst);
    tre_giri(&mut h, 1000.0);
    assert_eq!(chiesti.load(Ordering::SeqCst), quanti, "non si richiedono a ogni giro");
}

/// La rete manca solo per la lettura di una foto: alla seconda domanda un posto ce l'ha, e parte.
#[test]
fn una_caduta_breve_non_lascia_li_nessuno() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let volte = std::sync::atomic::AtomicUsize::new(0);
    let finto: sposta::DataImpossibile = Arc::new(move |q: &Path| nome(q) == "foto.jpg" && volte.fetch_add(1, Ordering::SeqCst) == 0);
    p.innesta("sposta.data_impossibile", finto);
    let mut h = banco::apri("Osserva");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("regola", 3);
    accendi_da_sola(&p, &mut h);
    let foto = p.file("in/foto.jpg", "f");
    due_giri(&mut h);
    aspetta(&mut h);
    assert!(foto.is_file());
    tre_giri(&mut h, 200.0);
    assert!(!foto.exists(), "smistata");
}

/// Una cartella osservata che sta su un disco che va e viene: quello che si vede quando c'e', e la cartella che
/// sta sotto quando non c'e'.
struct VaEViene {
    dentro: PathBuf,
    via: PathBuf,
    sotto: PathBuf,
}

impl VaEViene {
    fn nuovo(p: &Prova) -> Self {
        p.file("sotto/salvato.txt", "nella cartella che sta sotto");
        p.file("in/.keep", "");
        dischi(p, &p.d.join("in"), "/mnt/nas|2");
        VaEViene { dentro: p.d.join("in"), via: p.d.join("disco"), sotto: p.d.join("sotto") }
    }

    fn monta(&self, p: &Prova, si: bool) {
        let (fuori, entra) = if si { (&self.sotto, &self.via) } else { (&self.via, &self.sotto) };
        std::fs::rename(&self.dentro, fuori).unwrap();
        std::fs::rename(entra, &self.dentro).unwrap();
        dischi(p, &self.dentro, if si { "/mnt/nas|2" } else { "/|1" });
    }
}

fn riaccesa(ora: f64) -> banco::Finestra {
    let mut h = banco::apri("Osserva");
    banco::usa::<Osserva, _>(&mut h, |s, f| {
        s.adesso = Some(*ORA + ora);
        s.riaccendi(f);
    });
    h
}

fn in_lista(h: &mut banco::Finestra) -> Vec<String> {
    let mut nomi: Vec<_> = banco::sezione::<Osserva>(h).tab.righe.iter().map(|r| nome(&r.ogg.0)).collect();
    nomi.sort();
    nomi
}

/// Spento col disco al suo posto, riacceso prima che si monti, con un file nella cartella che sta sotto: la lista
/// lo aspetta.
#[test]
fn riacceso_prima_del_disco_la_lista_aspetta() {
    let p = Prova::nuova();
    let disco = VaEViene::nuovo(&p);
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/arrivo.pdf", "a");
    due_giri(&mut h);
    assert_eq!(in_lista(&mut h), ["arrivo.pdf"]);
    disco.monta(&p, false);
    let mut h2 = riaccesa(200.0);
    tre_giri(&mut h2, 300.0);
    assert!(in_lista(&mut h2).is_empty());
    disco.monta(&p, true);
    tre_giri(&mut h2, 1000.0);
    assert_eq!(in_lista(&mut h2), ["arrivo.pdf"]);
}

/// Lo stesso per chi sposta da solo e aspetta il disco dove si smista.
#[test]
fn riacceso_prima_del_disco_i_fermi_aspettano() {
    let p = Prova::nuova();
    let disco = VaEViene::nuovo(&p);
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    // una destinazione che non si puo' creare: al suo posto c'e' un file
    let ostacolo = p.file("fuori", "un file");
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    let arrivo = p.file("in/arrivo.pdf", "a");
    tre_giri(&mut h, 0.0);
    assert!(arrivo.is_file());
    assert_eq!(banco::sezione::<Osserva>(&mut h).attive[0].fermi.len(), 1);
    disco.monta(&p, false);
    let mut h2 = riaccesa(400.0);
    tre_giri(&mut h2, 500.0);
    std::fs::remove_file(&ostacolo).unwrap();
    disco.monta(&p, true);
    tre_giri(&mut h2, 1000.0);
    tre_giri(&mut h2, 2000.0);
    assert!(!arrivo.exists() && p.d.join("fuori/PDF/arrivo.pdf").is_file());
}

/// Aspettano file di due dischi, quello che va e viene e la cartella che sta sotto: nessuno si perde riavviando.
#[test]
fn le_liste_di_due_dischi_non_si_confondono() {
    let p = Prova::nuova();
    let disco = VaEViene::nuovo(&p);
    disco.monta(&p, false);
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    premi(&mut h, &t("No")); // «li metto in lista?»
    p.file("in/uno.pdf", "della cartella che sta sotto");
    due_giri(&mut h);
    assert_eq!(in_lista(&mut h), ["uno.pdf"]);
    disco.monta(&p, true);
    tre_giri(&mut h, 200.0);
    p.file("in/due.pdf", "del disco");
    tre_giri(&mut h, 600.0);
    assert_eq!(in_lista(&mut h), ["due.pdf"]);
    disco.monta(&p, false);
    let mut h2 = riaccesa(1000.0);
    tre_giri(&mut h2, 1100.0);
    assert_eq!(in_lista(&mut h2), ["uno.pdf"]);
    // e adesso a finestra aperta
    disco.monta(&p, true);
    tre_giri(&mut h2, 2000.0);
    assert_eq!(in_lista(&mut h2), ["due.pdf"]);
    disco.monta(&p, false);
    tre_giri(&mut h2, 3000.0);
    let mut h3 = riaccesa(4000.0);
    disco.monta(&p, true);
    tre_giri(&mut h3, 4100.0);
    assert_eq!(in_lista(&mut h3), ["due.pdf"]);
}

/// Aspettava, e fra l'ultimo giro e il riavvio lo si e' spostato a mano e poi rimesso con un annullamento: non parte.
#[test]
fn rimesso_mentre_era_spento_resta_dov_e() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let ostacolo = p.file("fuori", "un file");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    banco::sezione::<Osserva>(&mut h).campi.metti_indice("modo", 1);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::si(&mut h);
    let f = p.file("in/fattura.pdf", "f");
    let altra = p.file("in/altra.pdf", "lunga diversa: stessa misura e stessa ora sarebbero lo stesso file");
    tre_giri(&mut h, 0.0); // visti la prima volta prima di annullare
    assert_eq!(banco::sezione::<Osserva>(&mut h).attive[0].fermi.len(), 2);
    let r = sposta::esegui(&[(f.clone(), p.d.join("mano/fattura.pdf"))], false, None, None, None);
    assert_eq!(organizer_core::sicuro::annulla_registro(&r.registro.unwrap()).unwrap().0, 1);
    std::fs::remove_file(&ostacolo).unwrap();
    let mut h2 = riaccesa(1000.0);
    tre_giri(&mut h2, 1100.0);
    assert!(f.is_file(), "rimesso: resta dov'e'");
    assert!(!altra.exists(), "l'altra aspettava davvero");
}

/// Lo stesso nome sul disco e nella cartella che sta sotto: la riga in lista e' quella del disco, e non diventa mai
/// l'altra, ne' a finestra aperta ne' riaccendendo prima del disco.
#[test]
fn lo_stesso_nome_sotto_non_prende_il_posto_della_riga() {
    let p = Prova::nuova();
    let disco = VaEViene::nuovo(&p);
    p.file("sotto/arrivo.pdf", "un altro file, sul computer");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/arrivo.pdf", "a");
    due_giri(&mut h);
    assert_eq!(in_lista(&mut h), ["arrivo.pdf"]);
    disco.monta(&p, false);
    tre_giri(&mut h, 200.0);
    assert!(in_lista(&mut h).is_empty(), "a finestra aperta");
    disco.monta(&p, true);
    tre_giri(&mut h, 600.0);
    assert_eq!(in_lista(&mut h), ["arrivo.pdf"]);
    disco.monta(&p, false);
    let mut h2 = riaccesa(1000.0);
    tre_giri(&mut h2, 1100.0);
    assert!(in_lista(&mut h2).is_empty(), "riaccesa");
    disco.monta(&p, true);
    tre_giri(&mut h2, 2000.0);
    assert_eq!(in_lista(&mut h2), ["arrivo.pdf"]);
}

/// Col mio ok: chi non e' andato, per un errore, resta in lista.
#[test]
fn chi_non_e_andato_resta_in_lista() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/a.txt", "a");
    p.file("in/b.pdf", "b");
    due_giri(&mut h);
    let ostacolo = p.file("fuori/PDF", "un file al posto della cartella");
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    banco::ok(&mut h); // gli errori
    assert!(p.d.join("fuori/TXT/a.txt").is_file());
    assert_eq!(in_lista(&mut h), ["b.pdf"]);
    std::fs::remove_file(&ostacolo).unwrap();
    premi(&mut h, &t("Sposta gli spuntati"));
    aspetta(&mut h);
    assert!(p.d.join("fuori/PDF/b.pdf").is_file() && in_lista(&mut h).is_empty());
}

/// Quelli da spostare si scrivono prima di cominciare: se il computer si spegne a meta', al riavvio partono.
#[test]
fn spento_a_meta_del_lavoro_gli_altri_partono_al_riavvio() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    let mut h = banco::apri("Osserva");
    accendi_da_sola(&p, &mut h);
    let ostacolo = p.file("fuori", "al posto della destinazione");
    let f = p.file("in/arrivo.pdf", "a");
    banco::usa::<Osserva, _>(&mut h, |s, f| s.giro(f));
    // il lavoro parte, e della sua fine la finestra non sa ancora niente
    let ricordo = banco::usa::<Osserva, _>(&mut h, |s, f| {
        s.adesso = Some(*ORA + 100.0);
        s.giro(f);
        std::fs::read_to_string(file_acceso().unwrap()).unwrap()
    });
    aspetta(&mut h);
    assert!(f.is_file());
    std::fs::remove_file(&ostacolo).unwrap();
    std::fs::write(file_acceso().unwrap(), ricordo).unwrap();
    let mut h2 = riaccesa(200.0);
    tre_giri(&mut h2, 300.0);
    assert!(!f.exists());
}

/// Due cartelle con le loro righe: riaccendendole il ricordo resta intero, e le righe restano di chi sono.
#[test]
fn riaccese_due_cartelle_le_righe_restano() {
    let p = Prova::nuova();
    p.file("in/.keep", "");
    p.file("due/.keep", "");
    let mut h = banco::apri("Osserva");
    prepara(&p, &mut h);
    premi(&mut h, &t("Avvia / Ferma"));
    banco::sezione::<Osserva>(&mut h).campi.metti_testo("cartella", &p.d.join("due").display().to_string());
    premi(&mut h, &t("Avvia / Ferma"));
    p.file("in/uno.pdf", "1");
    p.file("due/altro.pdf", "due");
    due_giri(&mut h);
    assert_eq!(in_lista(&mut h), ["altro.pdf", "uno.pdf"]);
    let prima = std::fs::read_to_string(file_acceso().unwrap()).unwrap();
    // la seconda non si vede: le sue righe aspettano, e il ricordo le ha tutte
    std::fs::rename(p.d.join("due"), p.d.join("via")).unwrap();
    let mut h2 = riaccesa(200.0);
    assert_eq!(in_lista(&mut h2), ["uno.pdf"]);
    let dopo = std::fs::read_to_string(file_acceso().unwrap()).unwrap();
    let quante = |testo: &str| serde_json::from_str::<Value>(testo).unwrap()["lista"].as_array().unwrap().len();
    assert_eq!((quante(&prima), quante(&dopo)), (2, 2));
    std::fs::rename(p.d.join("via"), p.d.join("due")).unwrap();
    finche_torna(&mut h2, &p.d.join("due"));
    due_giri(&mut h2);
    assert_eq!(in_lista(&mut h2), ["altro.pdf", "uno.pdf"]);
}
