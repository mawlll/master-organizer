// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi delle Impostazioni e di quello che collegano nella finestra: profili,
//! preimpostazioni di una sezione, ricordo degli ultimi valori, lingua, voce del menu delle
//! cartelle (registro finto) e avviso di versione (sito finto).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable as _;
use organizer_core::ambiente::Sistema;
use organizer_core::menu_esplora::{Registro, RegistroFinto};
use organizer_core::prova::Prova;
use organizer_core::versione::{Risposta, ScaricaFinto};

use super::*;
use crate::banco::{self, premi};
use crate::sezioni::analisi::Analisi;

fn cartella_analisi(h: &mut banco::Finestra) -> String {
    banco::sezione::<Analisi>(h).campi.testo("cartella")
}

#[test]
fn donazioni_indirizzi_e_copia() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Impostazioni");
    for (_, _, indirizzo) in organizer_core::DONAZIONI {
        assert!(h.query_all_by_label(indirizzo).next().is_some(), "{indirizzo}");
    }
    let copia = t("Copia");
    let primo = h.get_all_by_role_and_label(egui::Role::Button, &copia).next().unwrap();
    primo.scroll_to_me();
    h.run_ok();
    h.get_all_by_role_and_label(egui::Role::Button, &copia).next().unwrap().click();
    h.run_ok();
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Indirizzo {0} copiato.", &[&"BTC"]));
}

#[test]
fn profili_salva_carica_sostituisci_elimina() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Impostazioni");
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "C:/uno");
    premi(&mut h, &t("Salva tutte le sezioni come profilo..."));
    banco::scrivi(&mut h, "lavoro");
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Profilo «{0}» salvato.", &[&"lavoro"]));
    let s = banco::sezione::<Impostazioni>(&mut h);
    assert_eq!(s.profili, ["lavoro"]);
    assert_eq!(s.profilo, "lavoro");
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "C:/due");
    premi(&mut h, &t("Carica"));
    assert_eq!(cartella_analisi(&mut h), "C:/uno");
    // stesso nome: si chiede prima di sostituire
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "C:/tre");
    premi(&mut h, &t("Salva tutte le sezioni come profilo..."));
    banco::scrivi(&mut h, "lavoro");
    assert!(banco::messaggio(&mut h).unwrap().contains(&tf("«{0}» esiste: sostituirlo?", &[&"lavoro"])));
    banco::si(&mut h);
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "");
    premi(&mut h, &t("Carica"));
    assert_eq!(cartella_analisi(&mut h), "C:/tre");
    premi(&mut h, &t("Elimina"));
    banco::si(&mut h);
    assert!(banco::sezione::<Impostazioni>(&mut h).profili.is_empty());
    assert!(impostazioni::profili().is_empty());
}

#[test]
fn preimpostazioni_della_sezione_in_alto_a_destra() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Analisi");
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "C:/foto");
    premi(&mut h, &format!("{}: {}", t("Preimpostazione"), t("Salva...")));
    banco::scrivi(&mut h, "foto");
    let app = h.state_mut().app();
    assert_eq!(app.pre_voci, ["foto"]);
    assert_eq!(app.pre_nome, "foto");
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "altrove");
    h.state_mut().app().applica_preimpostata();
    assert_eq!(cartella_analisi(&mut h), "C:/foto");
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Preimpostazione «{0}» applicata.", &[&"foto"]));
    // nome vuoto: niente salvato
    premi(&mut h, &format!("{}: {}", t("Preimpostazione"), t("Salva...")));
    banco::scrivi(&mut h, "");
    assert_eq!(h.state_mut().app().pre_voci, ["foto"]);
    premi(&mut h, &format!("{}: {}", t("Preimpostazione"), t("Togli")));
    banco::si(&mut h);
    let app = h.state_mut().app();
    assert!(app.pre_voci.is_empty() && app.pre_nome.is_empty());
}

#[test]
fn ricorda_alla_chiusura_e_dimentica() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Impostazioni");
    banco::sezione::<Analisi>(&mut h).campi.metti_testo("cartella", "C:/ricordata");
    h.state_mut().app().chiudi();
    assert!(impostazioni::ultime().iter().any(|(s, _)| s == "Analisi"));
    // finestra nuova: il valore torna
    let mut h = banco::apri("Impostazioni");
    assert_eq!(cartella_analisi(&mut h), "C:/ricordata");
    premi(&mut h, &t("Dimentica i valori ricordati"));
    banco::si(&mut h);
    assert!(impostazioni::ultime().is_empty());
    assert!(h.state_mut().app().dimenticati);
    h.state_mut().app().chiudi(); // non li riscrive
    assert!(impostazioni::ultime().is_empty());
    // senza «ricorda» non si ricorda niente
    let mut h = banco::apri("Impostazioni");
    banco::usa::<Impostazioni, _>(&mut h, |s, f| {
        s.ricorda = false;
        Impostazioni::generale(f, "ricorda", false);
    });
    h.state_mut().app().chiudi();
    assert!(impostazioni::ultime().is_empty());
}

#[test]
fn lingua_salvata_per_il_prossimo_avvio() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Impostazioni");
    banco::usa::<Impostazioni, _>(&mut h, |s, f| {
        s.lingua = "English".into();
        s.cambia_lingua(f);
    });
    assert_eq!(impostazioni::generale_testo("lingua"), "en");
    assert_eq!(banco::stato(&mut h).trim_end(), t("Lingua salvata: vale dal prossimo avvio di Master Organizer."));
    banco::usa::<Impostazioni, _>(&mut h, |s, f| {
        s.lingua = t("automatica (lingua del sistema)");
        s.cambia_lingua(f);
    });
    assert_eq!(impostazioni::generale_testo("lingua"), "");
}

#[test]
fn voce_nel_menu_delle_cartelle_col_registro_finto() {
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    let reg = Arc::new(RegistroFinto::nuovo());
    let come_registro: Arc<dyn Registro> = reg.clone();
    p.innesta("menu_esplora.registro", come_registro);
    let mut h = banco::apri("Impostazioni");
    assert_eq!(banco::sezione::<Impostazioni>(&mut h).menu, Some(false));
    banco::usa::<Impostazioni, _>(&mut h, |s, f| {
        s.menu = Some(true);
        s.cambia_menu(f);
    });
    assert!(menu_esplora::attivo(menu_esplora::BASE));
    banco::usa::<Impostazioni, _>(&mut h, |s, f| {
        s.menu = Some(false);
        s.cambia_menu(f);
    });
    assert!(!menu_esplora::attivo(menu_esplora::BASE));
}

#[test]
fn controlla_adesso_col_sito_finto() {
    let p = Prova::nuova();
    p.innesta(
        "versione.scarica",
        Arc::new(|_: &str| Some(Risposta { versione: "99.0.0".into(), ..Default::default() })) as ScaricaFinto,
    );
    let mut h = banco::apri("Impostazioni");
    premi(&mut h, &t("Cerca aggiornamento"));
    let fine = Instant::now() + Duration::from_secs(20);
    while h.state_mut().app().nuova.is_none() && Instant::now() < fine {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.run_ok();
    assert_eq!(h.state_mut().app().nuova.as_ref().unwrap().versione, "99.0.0");
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.contains("99.0.0"), "{m}");
    premi(&mut h, &t("No")); // la pagina non si apre
    // il pulsante nella barra di stato riapre la domanda
    premi(&mut h, &tf("Versione {0} disponibile", &[&"99.0.0"]));
    assert!(banco::messaggio(&mut h).unwrap().contains("99.0.0"));
}
