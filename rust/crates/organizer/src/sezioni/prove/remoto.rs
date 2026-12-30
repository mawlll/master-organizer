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
    // il codice copiato e' quello del QR, e il telefono lo legge
    let codice = banco::sezione::<Remoto>(&mut h).qr.as_ref().unwrap().testo.clone();
    let letto = Collegamento::analizza(&codice).unwrap();
    assert_eq!(letto.relay.as_deref(), Some("127.0.0.1:9"));
    h.get_by_label(&t("Copia il codice")).scroll_to_me();
    h.run_ok();
    h.get_by_label(&t("Copia il codice")).click();
    h.step();
    let copiati: Vec<_> = h.output().platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(x) = c { Some(x.clone()) } else { None }).collect();
    assert_eq!(copiati, [codice]);
    assert!(invito::aperto(), "copiare non chiude");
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
    h.get_by_label(&t("SMS")).scroll_to_me();
    h.run_ok();
    h.get_by_label(&t("SMS")).click();
    h.run_ok();
    assert!(telefono::piano(&chiave).categorie.iter().any(|c| c == "sms"));
    h.get_by_label(&t("Ogni giorno")).scroll_to_me();
    h.run_ok();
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

#[test]
fn il_backup_del_telefono_dice_cosa_manca() {
    use organizer_core::remoto::telefono::{self, Giro};
    let _p = Prova::nuova();
    let chiave = dispositivi::aggiungi("Telefono di prova", &[7; 32]).unwrap().chiave;
    telefono::avanzamento(&chiave, Giro { finito: true, assenti: vec!["sms".into(), "contatti".into()], ..Default::default() }).unwrap();
    let h = banco::apri("Remoto");
    let quali = format!("{}, {}", t("Contatti"), t("SMS"));
    let testo = tf("Non salvati: {0}. Sul telefono manca il permesso, o la lettura non è riuscita.", &[&quali]);
    assert!(h.query_by_label(&testo).is_some());
    telefono::avanzamento(&chiave, Giro { finito: true, ..Default::default() }).unwrap();
    let h = banco::apri("Remoto");
    assert!(h.query_by_label(&testo).is_none());
}

/// Con un campo sbagliato la spunta non si ricorda: altrimenti il Remoto si accenderebbe da solo con le scelte di prima.
#[test]
fn la_spunta_degli_avvisi_con_un_campo_sbagliato_non_accende() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Remoto");
    banco::sezione::<Remoto>(&mut h).campi.metti_testo("relay", "senza-porta");
    h.get_by_label(&t("Avvisa i telefoni quando parte un gioco")).click();
    h.run_ok();
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    let s = banco::sezione::<Remoto>(&mut h);
    assert!(!s.acceso() && !s.sempre && !Scelte::leggi().sempre);
}

/// Acceso ma senza ancora una rete ne' un relay: niente QR che non porta da nessuna parte.
#[test]
fn senza_un_indirizzo_il_qr_non_si_apre() {
    let p = Prova::nuova();
    p.innesta("remoto.indirizzi", Arc::new(Vec::new) as organizer_core::remoto::server::IndirizziFinti);
    let mut h = banco::apri("Remoto");
    let o = organizer_core::remoto::server::Opzioni { segui: Some((Livello::Casa, 1)), sempre: true, ..Default::default() };
    banco::sezione::<Remoto>(&mut h).servizio = Some(Servizio::avvia_con(&o, Chiavi::nuove().unwrap(), Arc::new(GestoreBase)).unwrap());
    invito::annulla();
    h.run_ok();
    premi(&mut h, &t("Abbina un telefono"));
    assert!(banco::messaggio(&mut h).is_some() && !invito::aperto());
    banco::ok(&mut h);
    let s = banco::sezione::<Remoto>(&mut h);
    assert!(s.qr.is_none());
    s.ferma();
}

/// La spunta scrive il file nel gioco, e toglierla lo cancella.
#[test]
fn i_dati_della_partita_si_accendono_e_si_spengono() {
    let p = Prova::nuova();
    p.sistema(ambiente::Sistema::Linux);
    p.casa(&p.d);
    let steam = ".local/share/Steam/steamapps";
    p.file(&format!("{steam}/appmanifest_570.acf"), "\"AppState\"\n{\n\"appid\" \"570\"\n\"name\" \"Dota 2\"\n\"StateFlags\" \"4\"\n\"installdir\" \"dota\"\n}\n");
    let sua = p.file(&format!("{steam}/common/dota/game/dota/cfg/config.cfg"), "suo");
    let mio = sua.with_file_name("gamestate_integration").join("gamestate_integration_organizer.cfg");
    let mut h = banco::apri("Remoto");
    let spunta = t("Manda al telefono anche i dati della partita (Dota 2 e Counter-Strike 2)");
    for acceso in [true, false] {
        h.get_by_label(&spunta).scroll_to_me();
        h.run_ok();
        h.get_by_label(&spunta).click();
        h.run_ok();
        banco::aspetta(&mut h);
        assert_eq!((mio.is_file(), partita::accesa(), banco::sezione::<Remoto>(&mut h).partita), (acceso, acceso, acceso));
        assert!(banco::messaggio(&mut h).is_none(), "{:?}", banco::messaggio(&mut h));
    }
    assert!(sua.is_file());
}

/// Con la spunta il Remoto non scade, si riaccende da solo al prossimo avvio, e «Spegni» lo spegne davvero.
#[test]
fn avvisare_i_telefoni_lo_tiene_acceso_finche_non_si_spegne() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Remoto");
    let s = banco::sezione::<Remoto>(&mut h);
    s.campi.metti_indice("livello", 3);
    s.campi.metti_testo("relay", "127.0.0.1:9");
    s.campi.metti_testo("minuti", "5");
    premi(&mut h, &t("Accendi"));
    assert!(banco::sezione::<Remoto>(&mut h).si_perde_ripartendo());
    h.get_by_label(&t("Avvisa i telefoni quando parte un gioco")).click();
    h.run_ok();
    let s = banco::sezione::<Remoto>(&mut h);
    assert!(s.acceso() && s.sempre && s.minuti == 0 && !s.si_perde_ripartendo());
    assert!(Scelte::leggi().sempre && Scelte::leggi().minuti == 5, "i minuti di prima restano per dopo");
    // il programma si chiude: la scelta resta scritta
    s.alla_chiusura();
    drop(h);
    assert!(Scelte::leggi().sempre);

    let mut h = banco::apri("Remoto");
    h.run_ok();
    assert!(banco::sezione::<Remoto>(&mut h).acceso(), "riacceso da solo");
    premi(&mut h, &t("Spegni"));
    let s = banco::sezione::<Remoto>(&mut h);
    assert!(!s.acceso() && !s.sempre && !Scelte::leggi().sempre);
    s.riprova = None;
    h.run_ok();
    assert!(!banco::sezione::<Remoto>(&mut h).acceso(), "chi lo spegne lo vuole spento");
}

#[test]
fn le_schermate_di_gioco_si_scelgono_e_si_vedono_in_anteprima() {
    use organizer_core::giochi::schermate as scelte;
    let _p = Prova::nuova();
    let mut h = banco::apri("Remoto");
    premi_voce(&mut h, &t("Schermate di gioco sul telefono"));
    let v = &banco::sezione::<Remoto>(&mut h).schermate;
    assert_eq!(v.scelta, scelte::predefinita("dota2"));
    assert!(v.disegnati.contains(&"soldi") && v.disegnati.contains(&"computer"), "{:?}", v.disegnati);
    // un blocco spento sparisce dall'anteprima e resta scritto
    premi_voce(&mut h, &t("Oro"));
    assert!(!banco::sezione::<Remoto>(&mut h).schermate.disegnati.contains(&"soldi"));
    assert_eq!(scelte::di("dota2").nascosti, ["soldi"]);
    // il negozio prima della build: la prima freccia «a sinistra» accesa dopo quella della build
    h.get_all_by_label(&t("Più a sinistra")).last().unwrap().scroll_to_me();
    h.run_ok();
    h.get_all_by_label(&t("Più a sinistra")).last().unwrap().click();
    h.run_ok();
    assert_eq!(scelte::di("dota2").pagine, ["pannello", "negozio", "build"]);
    // l'anteprima di un'altra pagina
    banco::sezione::<Remoto>(&mut h).schermate.pagina = "build".into();
    h.run_ok();
    assert_eq!(banco::sezione::<Remoto>(&mut h).schermate.disegnati, ["build"]);
    // ogni gioco ha le sue
    premi_voce(&mut h, "Counter-Strike 2");
    assert_eq!(banco::sezione::<Remoto>(&mut h).schermate.scelta, scelte::predefinita("cs2"));
    premi_voce(&mut h, "Dota 2");
    assert_eq!(banco::sezione::<Remoto>(&mut h).schermate.scelta.nascosti, ["soldi"]);
    premi(&mut h, &t("Torna com’era"));
    assert_eq!(scelte::di("dota2"), scelte::predefinita("dota2"));
}

/// Una spunta, una voce a scelta o un titolo: porta in vista e preme.
fn premi_voce(h: &mut banco::Finestra, testo: &str) {
    h.get_by_label(testo).scroll_to_me();
    h.run_ok();
    h.get_by_label(testo).click();
    h.run_ok();
}
