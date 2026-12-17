// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Backup», con la finestra vera e cartelle di prova.

use std::fs;
use std::sync::Arc;

use organizer_core::browser::Radice;
use organizer_core::pianifica::{CreaFinto, Job};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn prepara(p: &Prova) {
    p.innesta("browser.radici", Vec::<Radice>::new());
    p.file("O/a.txt", "alfa");
    p.file("O/sotto [1]/b.txt", "beta");
    fs::create_dir_all(p.d.join("D")).unwrap();
}

#[test]
fn aggiungi_esegui_verifica_ripristina_e_togli() {
    let p = Prova::nuova();
    prepara(&p);
    let mut h = banco::apri("Backup");
    // senza processo: chiede di sceglierne uno
    premi(&mut h, &t("Esegui ora"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli prima un backup nell'elenco."));
    banco::ok(&mut h);
    banco::sezione::<Backup>(&mut h).campi.metti_testo("origine", &p.d.join("O").display().to_string());
    premi(&mut h, &t("Aggiungi l'origine"));
    {
        let s = banco::sezione::<Backup>(&mut h);
        assert_eq!(s.origini, [p.d.join("O")]);
        s.campi.metti_testo("destinazione", &p.d.join("D").display().to_string());
        s.campi.metti_testo("nome", "foto");
    }
    premi(&mut h, &t("Aggiungi il backup"));
    let k = bk::carica();
    assert_eq!(k.len(), 1);
    assert_eq!(k[0].nome, "foto");
    // nuovo e senza versioni: rosso
    assert_eq!(banco::sezione::<Backup>(&mut h).stati[0].semaforo, Semaforo::Rosso);
    premi(&mut h, &t("Esegui ora"));
    aspetta(&mut h);
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains("«foto»"), "{domanda}");
    assert!(bk::versioni(&k[0]).is_empty()); // prima del si' niente
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(bk::versioni(&k[0]).len(), 1);
    let stato = banco::stato(&mut h);
    assert!(stato.contains("foto"), "{stato}");
    let s = banco::sezione::<Backup>(&mut h);
    assert_eq!(s.stati[0].semaforo, Semaforo::Verde);
    assert_eq!(s.tab.len(), 1);
    // senza versione scelta: avviso
    premi(&mut h, &t("Verifica completa"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli una versione nell'elenco."));
    banco::ok(&mut h);
    banco::sezione::<Backup>(&mut h).tab.seleziona(0);
    premi(&mut h, &t("Verifica completa"));
    aspetta(&mut h);
    assert_eq!(banco::stato(&mut h), tf("Verificati {0}, rovinati {1}.", &[&2, &0]));
    // ripristino in una cartella nuova, dopo la conferma
    let dove = p.t.join("rimessi");
    banco::sezione::<Backup>(&mut h).campi.metti_testo("ripristino", &dove.display().to_string());
    premi(&mut h, &t("Ripristina…"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains(&dove.display().to_string()) && domanda.contains(&misura(8.0)), "{domanda}");
    assert!(!dove.exists());
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(fs::read_to_string(dove.join("O/sotto [1]/b.txt")).unwrap(), "beta");
    // di nuovo nella stessa cartella: non e' vuota, rifiutata
    premi(&mut h, &t("Ripristina…"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    // togliere il processo chiede conferma e non tocca i backup
    let versione = k[0].radice().join(bk::versioni(&k[0])[0].nome.clone());
    premi(&mut h, &t("Togli il backup"));
    banco::si(&mut h);
    assert!(bk::carica().is_empty());
    assert!(versione.join("O/a.txt").is_file());
}

#[test]
fn pianifica_crea_e_poi_porta_alla_sezione() {
    let p = Prova::nuova();
    prepara(&p);
    p.innesta("pianifica.crea", Arc::new(|_: &Job| Ok(())) as CreaFinto);
    let k = bk::metti(bk::Processo::nuovo("sera", &[p.d.join("O")], &p.d.join("D"))).unwrap();
    let mut h = banco::apri("Backup");
    banco::usa::<Backup, _>(&mut h, |s, _| {
        s.ricarica();
        s.usa(&k.id);
    });
    premi(&mut h, &t("Pianifica…"));
    banco::scrivi(&mut h, "22:30");
    let j = bk::pianificazione(&k.id).unwrap();
    assert_eq!(j.ora, "22:30");
    // la finestra e' passata a «Pianifica»
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Pianifica"));
    // di nuovo dal Backup: c'e' gia'
    let i = h.state_mut().app().indice_di("Backup").unwrap();
    h.state_mut().app().scegli(i);
    h.run_ok();
    premi(&mut h, &t("Pianifica…"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), tf("Questo backup è già pianificato alle {0}.", &[&"22:30"]));
}

/// «Svuota…»: dice quante versioni e quanto spazio, la domanda parte da «No», e solo col «Sì»
/// cancella; «Esegui ora» dice quante versioni andrebbero in «_da_svuotare».
#[test]
fn svuota_chiede_e_poi_cancella() {
    let p = Prova::nuova();
    prepara(&p);
    let mut k = bk::Processo::nuovo("sera", &[p.d.join("O")], &p.d.join("D"));
    k.conserva = bk::Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    let k = bk::metti(k).unwrap();
    bk::esegui(&k, bk::Opzioni::default(), None, None).unwrap();
    let mut h = banco::apri("Backup");
    banco::usa::<Backup, _>(&mut h, |s, _| {
        s.ricarica();
        s.usa(&k.id);
    });
    // la conferma di «Esegui ora» dice cosa va in «_da_svuotare»
    premi(&mut h, &t("Esegui ora"));
    aspetta(&mut h);
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(
        domanda.contains(&tf("Versioni vecchie che vanno in «_da_svuotare» se il giro riesce del tutto: {0}.", &[&1])),
        "{domanda}"
    );
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(bk::da_svuotare(&k).versioni.len(), 1);
    premi(&mut h, &t("Svuota…"));
    aspetta(&mut h);
    let d = h.state_mut().app().finestra.dialogo().unwrap();
    assert!(d.irreversibile && d.testo.contains("1"), "{}", d.testo);
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(bk::da_svuotare(&k).versioni.is_empty());
    assert_eq!(bk::versioni(&k).len(), 1);
    assert_eq!(banco::stato(&mut h), tf("Cancellate per sempre {0} versioni.", &[&1]));
}

#[test]
fn cartelle_rifiutate_non_si_salvano() {
    let p = Prova::nuova();
    prepara(&p);
    let mut h = banco::apri("Backup");
    {
        let s = banco::sezione::<Backup>(&mut h);
        s.origini = vec![p.d.join("O")];
        s.campi.metti_testo("destinazione", &p.d.join("O/sotto [1]").display().to_string());
    }
    premi(&mut h, &t("Aggiungi il backup"));
    assert!(banco::messaggio(&mut h).is_some());
    assert!(bk::carica().is_empty());
    // numeri sbagliati per le versioni da tenere
    {
        let s = banco::sezione::<Backup>(&mut h);
        s.campi.metti_testo("destinazione", &p.d.join("D").display().to_string());
        s.campi.metti_testo("mensili", "tanti");
    }
    banco::ok(&mut h);
    premi(&mut h, &t("Aggiungi il backup"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Versioni da tenere: numeri da 0 a 999."));
}
