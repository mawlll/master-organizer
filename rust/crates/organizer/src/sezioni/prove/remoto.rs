// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Remoto», con la finestra vera e la cartella dei dati di prova.

use egui_kittest::kittest::Queryable;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, premi};

#[test]
fn si_accende_solo_con_scelte_valide() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Remoto");
    banco::sezione::<Remoto>(&mut h).campi.metti_testo("porta", "80");
    premi(&mut h, &t("Accendi"));
    assert!(!banco::sezione::<Remoto>(&mut h).acceso(), "porta sotto 1024");
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    let s = banco::sezione::<Remoto>(&mut h);
    s.campi.metti_testo("porta", "47474");
    s.campi.metti_testo("relay", "non valido");
    premi(&mut h, &t("Accendi"));
    assert!(!banco::sezione::<Remoto>(&mut h).acceso(), "relay senza porta");
}

#[test]
fn solo_relay_si_accende_e_si_spegne_e_apre_il_qr() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Remoto");
    let s = banco::sezione::<Remoto>(&mut h);
    // un relay che non risponde: il servizio resta acceso e riprova da solo
    s.campi.metti_indice("livello", 3);
    s.campi.metti_testo("relay", "127.0.0.1:9");
    s.campi.metti_testo("minuti", "5");
    premi(&mut h, &t("Accendi"));
    assert!(banco::sezione::<Remoto>(&mut h).acceso());
    assert!(banco::sezione::<Remoto>(&mut h).automazione_attiva());
    premi(&mut h, &t("Abbina un telefono"));
    assert!(banco::sezione::<Remoto>(&mut h).qr.is_some());
    assert!(invito::aperto());
    premi(&mut h, &t("Chiudi il QR"));
    assert!(!invito::aperto());
    premi(&mut h, &t("Spegni"));
    assert!(!banco::sezione::<Remoto>(&mut h).acceso());
    assert_eq!(Scelte::leggi().livello, Livello::Relay, "le scelte restano salvate");
}

#[test]
fn le_cartelle_condivise_si_aggiungono_e_si_tolgono() {
    let p = Prova::nuova();
    let c = p.d.join("condivisa");
    std::fs::create_dir_all(&c).unwrap();
    let mut h = banco::apri("Remoto");
    banco::sezione::<Remoto>(&mut h).campi.metti_testo("cartella", &c.display().to_string());
    premi(&mut h, &t("Condividi"));
    assert_eq!(banco::sezione::<Remoto>(&mut h).radici.len(), 1);
    premi(&mut h, &t("Togli"));
    assert!(banco::sezione::<Remoto>(&mut h).radici.is_empty());
    assert!(comandi::radici().is_empty());
}

#[test]
fn un_telefono_si_revoca_dopo_la_conferma() {
    let _p = Prova::nuova();
    dispositivi::aggiungi("Pixel di prova", &[5; 32]).unwrap();
    let mut h = banco::apri("Remoto");
    banco::usa::<Remoto, _>(&mut h, |s, f| s.mostrata(f));
    premi(&mut h, &t("Revoca"));
    assert!(dispositivi::abilitato(&[5; 32]).is_some(), "prima la domanda");
    banco::si(&mut h);
    assert!(dispositivi::abilitato(&[5; 32]).is_none());
    assert!(banco::sezione::<Remoto>(&mut h).dispositivi.iter().all(|d| d.revocato));
}

#[test]
fn le_strade_della_tendina_sono_quelle_del_nucleo() {
    for (i, _) in LIVELLI.iter().enumerate() {
        assert_eq!(indice_di(livello_di(i)), i);
    }
}

#[test]
fn il_backup_del_telefono_si_imposta_e_si_avvia() {
    use organizer_core::remoto::telefono;
    let p = Prova::nuova();
    let chiave = dispositivi::aggiungi("Telefono di prova", &[7; 32]).unwrap().chiave;
    let dove = p.d.join("backup");
    std::fs::create_dir_all(&dove).unwrap();
    p.innesta("finestra.scegli_cartella", Some(dove.clone()));
    let mut h = banco::apri("Remoto");
    assert!(telefono::piano(&chiave).cartella.is_none());
    premi(&mut h, &t("Scegli la cartella"));
    assert_eq!(telefono::piano(&chiave).cartella, Some(dove));
    h.get_by_label(&t("SMS")).click();
    h.run_ok();
    assert!(telefono::piano(&chiave).categorie.iter().any(|c| c == "sms"));
    h.get_by_label(&t("Ogni giorno")).click();
    h.run_ok();
    assert_eq!(telefono::piano(&chiave).cadenza, "giorno");
    // «Avvia» solo col Remoto acceso
    let s = banco::sezione::<Remoto>(&mut h);
    s.campi.metti_indice("livello", 3);
    s.campi.metti_testo("relay", "127.0.0.1:9");
    premi(&mut h, &t("Accendi"));
    premi(&mut h, &t("Avvia il backup"));
    assert_ne!(telefono::piano(&chiave).richiesta, 0);
    premi(&mut h, &t("Ferma il backup"));
    assert_eq!(telefono::piano(&chiave).richiesta, 0);
    premi(&mut h, &t("Spegni"));
}
