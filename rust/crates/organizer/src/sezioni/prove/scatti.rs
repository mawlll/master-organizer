// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Scatti nei giochi», con la finestra vera e un finto Stuttometer.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, messaggio, premi};
#[cfg(windows)]
use crate::banco::{si, stato, usa};
#[cfg(windows)]
use organizer_core::scatti::finto;

#[test]
#[ignore = "non e' un collaudo: e' il finto programma"]
#[cfg(windows)]
fn finto_programma() {
    finto::fai();
}

#[cfg(windows)]
const FINTO: &str = "sezioni::scatti::prove::finto_programma";

#[cfg(windows)]
fn fino_a(h: &mut banco::Finestra, cosa: &str, mut fatto: impl FnMut(&mut Scatti) -> bool) {
    let da = Instant::now();
    while !usa::<Scatti, _>(h, |s, _| fatto(s)) {
        assert!(da.elapsed() < Duration::from_secs(40), "{cosa}: mai");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(windows)]
#[test]
fn si_registra_e_si_legge_chi_e_stato() {
    let p = Prova::nuova();
    finto::innesta(&p, FINTO, "");
    let mut h = banco::apri("Scatti");
    // la prima volta: l'avviso intero, e con «No» non parte niente
    premi(&mut h, &t("Registra mentre gioco"));
    assert!(messaggio(&mut h).unwrap().contains("anti-cheat"));
    premi(&mut h, &t("No"));
    assert!(!banco::sezione::<Scatti>(&mut h).registra_adesso() && !avviso_giochi::accettato());
    premi(&mut h, &t("Registra mentre gioco"));
    si(&mut h);
    assert!(avviso_giochi::accettato());
    assert!(banco::sezione::<Scatti>(&mut h).automazione_attiva(), "chiudere la finestra non la ferma");
    // arrivano mentre registra
    fino_a(&mut h, "i primi scatti", |s| s.scatti.len() == 3);
    // un lavoro di un'altra sezione intanto parte e finisce: la registrazione resta
    usa::<Scatti, _>(&mut h, |_, f| {
        f.in_fondo::<Scatti, ()>("altro", false, |_, _| Ok(()), |_, (), _| {});
    });
    banco::aspetta(&mut h);
    assert!(banco::sezione::<Scatti>(&mut h).registra_adesso());
    premi(&mut h, &t("Ferma la registrazione"));
    fino_a(&mut h, "la fine", |s| !s.registra_adesso());
    let s = banco::sezione::<Scatti>(&mut h);
    assert_eq!((s.quanti(), s.caricamenti, s.ridotto), (3, 1, true));
    assert_eq!(s.tab.righe[1].tag, Tag::Spento, "un caricamento non e' uno scatto");
    assert_eq!(s.tab.righe[0].valori[1], "gioco.exe");
    assert_eq!(s.tab.righe[0].valori[6], "nvlddmkm.sys");
    assert!(messaggio(&mut h).is_none(), "fermata da chi la usa: niente avvisi");
    assert!(stato(&mut h).contains('3'), "{}", stato(&mut h));
    // la seconda volta l'avviso non torna; e ricomincia da capo
    premi(&mut h, &t("Registra mentre gioco"));
    assert!(messaggio(&mut h).is_none());
    fino_a(&mut h, "i nuovi", |s| s.scatti.len() == 3);
    // il programma si chiude: la registrazione anche, e non lascia processi
    h.state_mut().app().chiudi();
    assert!(!banco::sezione::<Scatti>(&mut h).registra_adesso());
    drop(h);
    // aprendo di nuovo si rilegge l'ultima
    let mut h = banco::apri("Scatti");
    fino_a(&mut h, "la rilettura", |s| s.registrazione.is_none() && s.scatti.len() == 4);
    assert!(messaggio(&mut h).is_none());
}

#[cfg(windows)]
#[test]
fn se_non_parte_si_dice_perche() {
    let p = Prova::nuova();
    finto::innesta(&p, FINTO, "rotto");
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = banco::apri("Scatti");
    premi(&mut h, &t("Registra mentre gioco"));
    fino_a(&mut h, "l'errore", |s| !s.registra_adesso());
    assert!(messaggio(&mut h).unwrap().contains("Failed to start ETW sessions"), "{:?}", messaggio(&mut h));
}

/// Una registrazione buona, poi una che non parte: resta quella buona. E una che arriva al tetto lo dice.
#[cfg(windows)]
#[test]
fn quella_di_prima_resta_se_la_nuova_non_parte() {
    let p = Prova::nuova();
    finto::innesta(&p, FINTO, "pieno");
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = banco::apri("Scatti");
    premi(&mut h, &t("Registra mentre gioco"));
    fino_a(&mut h, "la fine", |s| !s.registra_adesso() && s.scatti.len() == 4);
    assert!(banco::sezione::<Scatti>(&mut h).tetto.is_some(), "si e' fermata da sola");
    finto::innesta(&p, FINTO, "rotto");
    premi(&mut h, &t("Registra mentre gioco"));
    assert!(banco::sezione::<Scatti>(&mut h).si_perde_ripartendo());
    assert!(h.state_mut().app().stato_da_riprendere().scatti, "la copia nuova lo dira'");
    fino_a(&mut h, "la rilettura", |s| s.registrazione.is_none() && s.scatti.len() == 4);
    let s = banco::sezione::<Scatti>(&mut h);
    assert!(!s.registra_adesso() && s.tetto.is_none() && !s.si_perde_ripartendo());
}

/// Un file in piu' accanto al programma: si dice cosa fare, e tolto quello si va avanti.
#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn con_un_file_accanto_si_apre_la_cartella() {
    let _p = Prova::nuova();
    std::fs::create_dir_all(scatti::cartella()).unwrap();
    std::fs::write(scatti::cartella().join("stuttometer.exe"), "x").unwrap();
    let altro = scatti::cartella().join("rapporto.json");
    std::fs::write(&altro, "x").unwrap();
    let mut h = banco::apri("Scatti");
    assert_eq!(banco::sezione::<Scatti>(&mut h).presenza, Some(Presenza::Accanto));
    std::fs::remove_file(altro).unwrap();
    banco::sezione::<Scatti>(&mut h).riguardata = None;
    h.step();
    assert_eq!(banco::sezione::<Scatti>(&mut h).presenza, Some(Presenza::Diverso), "si riguarda da sola");
    // un altro programma lo tiene aperto: non e' un altro file, e reinstallarlo non servirebbe
    let tenuto = std::fs::File::options().write(true).open(scatti::cartella().join("stuttometer.exe")).unwrap();
    let s = banco::sezione::<Scatti>(&mut h);
    s.guarda();
    assert_eq!(s.presenza, Some(Presenza::NonSiLegge));
    assert!(s.perche.contains("non si legge"), "{}", s.perche);
    s.riguardata = None;
    drop(tenuto);
    h.step();
    assert_eq!(banco::sezione::<Scatti>(&mut h).presenza, Some(Presenza::Diverso));
}

/// Senza il programma (o non su Windows) non c'e' niente da registrare, e lo si dice.
#[test]
fn senza_programma_non_si_registra() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Scatti");
    let s = banco::sezione::<Scatti>(&mut h);
    let attesa = if cfg!(all(windows, target_arch = "x86_64")) { Presenza::Mancante } else { Presenza::NonQui };
    assert_eq!(s.presenza, Some(attesa));
    premi(&mut h, &t("Registra mentre gioco"));
    assert!(messaggio(&mut h).is_none(), "spento");
    // la riga dell'avviso si vede sempre, e si apre intera
    premi(&mut h, &t("Leggi l'avviso"));
    assert!(messaggio(&mut h).unwrap().contains("anti-cheat"));
    banco::ok(&mut h);
    assert!(!avviso_giochi::accettato(), "leggerlo non e' accettarlo");
}

#[cfg(windows)]
#[test]
fn senza_permessi_si_propone_di_ripartire() {
    let p = Prova::nuova();
    finto::innesta(&p, FINTO, "");
    p.innesta("scatti.admin", false);
    let mut h = banco::apri("Scatti");
    premi(&mut h, &t("Registra mentre gioco"));
    assert!(messaggio(&mut h).is_none(), "spento senza permessi");
    premi(&mut h, &t("Avvia come amministratore"));
    assert!(messaggio(&mut h).is_some());
}
