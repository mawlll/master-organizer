// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi delle sezioni «File scaricati» e «Servizi con API» con la finestra vera (i login e le
//! copie dei servizi li prova il nucleo coi servizi finti).

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn file_scaricati_da_una_cartella() {
    let p = Prova::nuova();
    let dentro = p.t.join("scaricati");
    std::fs::create_dir_all(&dentro).unwrap();
    std::fs::write(dentro.join("NetflixViewingHistory.csv"), "Title,Date\nRoma,25/12/2024\n").unwrap();
    let copie = p.t.join("copie").display().to_string();
    sv::modifica(|i| {
        i.destinazione = copie;
        Ok(())
    })
    .unwrap();
    p.innesta("finestra.scegli_cartella", Some(dentro));
    let mut h = banco::apri("FileScaricati");
    premi(&mut h, &t("Scegli una cartella…"));
    aspetta(&mut h);
    assert!(banco::stato(&mut h).contains("netflix.csv"), "{}", banco::stato(&mut h));
    let csv = std::fs::read_to_string(p.t.join("copie/File scaricati/netflix.csv")).unwrap();
    assert!(csv.contains("\"2024-12-25\""), "{csv}");
    // il tutorial: avanti fino all'ultimo passo, poi «Fine» lo chiude
    premi(&mut h, "Tutorial Netflix");
    banco::usa::<FileScaricati, _>(&mut h, |s, _| assert_eq!(s.tutorial.unwrap().passo, 0));
    premi(&mut h, &t("Avanti"));
    premi(&mut h, &t("Avanti"));
    banco::usa::<FileScaricati, _>(&mut h, |s, _| assert_eq!(s.tutorial.unwrap().passo, 2));
    premi(&mut h, &t("Indietro"));
    premi(&mut h, &t("Avanti"));
    premi(&mut h, &t("Fine"));
    banco::usa::<FileScaricati, _>(&mut h, |s, _| assert!(s.tutorial.is_none()));
}

#[test]
fn servizi_api_scelta_e_scollega() {
    let _p = Prova::nuova();
    let mut h = banco::apri("ServiziApi");
    premi(&mut h, &t("Copia adesso"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli prima un account nell'elenco (o collegane uno)."));
    banco::ok(&mut h);
    sv::modifica(|i| {
        i.account.push(Account {
            id: "jellyfin|http://casa:8096|u1".into(),
            servizio: Servizio::Jellyfin,
            nome: "Anna".into(),
            indirizzo: "http://casa:8096".into(),
            utente: "u1".into(),
            ultima_ok: 0,
            errore: String::new(),
        });
        Ok(())
    })
    .unwrap();
    banco::usa::<ServiziApi, _>(&mut h, |s, _| s.ricarica());
    h.run_ok();
    banco::usa::<ServiziApi, _>(&mut h, |s, _| assert_eq!(s.scelto.as_deref(), Some("jellyfin|http://casa:8096|u1")));
    premi(&mut h, &t("Scollega…"));
    assert!(banco::messaggio(&mut h).unwrap().contains("Anna"));
    banco::si(&mut h);
    assert!(sv::carica().unwrap().account.is_empty());
    // Jellyfin o Emby: un indirizzo sbagliato si ferma subito, prima di chiedere la password
    premi(&mut h, &t("Collega Jellyfin"));
    banco::scrivi(&mut h, "ftp://casa");
    assert!(banco::messaggio(&mut h).unwrap().contains("Indirizzo del server non valido"));
    banco::ok(&mut h);
}

#[test]
fn un_collegamento_in_attesa_si_ferma_da_solo_se_si_chiede_altro() {
    let _p = Prova::nuova();
    let mut h = banco::apri("ServiziApi");
    // un collegamento che aspetta un codice mai dato
    banco::usa::<ServiziApi, _>(&mut h, |_, f| {
        f.in_fondo::<ServiziApi, ()>(
            &t("Collega"),
            true,
            |ferma, _| loop {
                if ferma.richiesto() {
                    return Err(organizer_core::base::Errore::Annullato);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            },
            |_, (), _| {},
        )
    });
    assert!(banco::usa::<ServiziApi, _>(&mut h, |_, f| f.occupato()));
    // «Copia adesso» (nessun account): ferma l'attesa in silenzio e poi parte
    banco::usa::<ServiziApi, _>(&mut h, |s, f| s.esegui(f, 5));
    aspetta(&mut h);
    for _ in 0..5 {
        h.step();
    }
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli prima un account nell'elenco (o collegane uno)."), "niente «Fermato.», solo l'azione chiesta");
    banco::ok(&mut h);
    assert!(banco::messaggio(&mut h).is_none());
}

/// Senza Client ID «Collega» apre il tutorial; il passo dell'app chiede proprio quel servizio e
/// l'ultimo passo parte con l'azione vera.
#[test]
fn senza_app_si_apre_il_tutorial() {
    let _p = Prova::nuova();
    let mut h = banco::apri("ServiziApi");
    premi(&mut h, "Collega Trakt");
    assert!(!banco::usa::<ServiziApi, _>(&mut h, |_, f| f.occupato()));
    banco::usa::<ServiziApi, _>(&mut h, |s, _| {
        let a = s.tutorial.as_mut().unwrap();
        assert_eq!(a.quale.nome, "Trakt");
        a.passo = 2;
    });
    h.run_ok();
    premi(&mut h, &t("Scrivi il Client ID"));
    banco::scrivi(&mut h, "abc123");
    assert_eq!(sv::carica().unwrap().client.get("Trakt").map(String::as_str), Some("abc123"));
    banco::usa::<ServiziApi, _>(&mut h, |s, _| assert!(s.tutorial.is_some(), "il tutorial resta aperto"));
    // Emby: l'ultima azione chiede l'indirizzo e chiude il tutorial
    banco::usa::<ServiziApi, _>(&mut h, |s, _| s.tutorial = Some(Aperto { quale: &tutorial::EMBY, passo: 2 }));
    h.run_ok();
    premi(&mut h, &t("Collega adesso"));
    banco::scrivi(&mut h, "ftp://casa");
    assert!(banco::messaggio(&mut h).unwrap().contains("Indirizzo del server non valido"));
    banco::ok(&mut h);
    banco::usa::<ServiziApi, _>(&mut h, |s, _| assert!(s.tutorial.is_none()));
}

/// «Altri servizi»: solo i non ufficiali e i loro account; Deezer chiede l'indirizzo del profilo.
#[test]
fn altri_servizi_solo_non_ufficiali() {
    let _p = Prova::nuova();
    let conto = |id: &str, servizio| Account { id: id.into(), servizio, nome: "Anna".into(), indirizzo: String::new(), utente: "42".into(), ultima_ok: 0, errore: String::new() };
    sv::modifica(|i| {
        i.account.push(conto("trakt|anna", Servizio::Trakt));
        i.account.push(conto("deezer|42", Servizio::Deezer));
        Ok(())
    })
    .unwrap();
    let mut h = banco::apri("AltriServizi");
    banco::usa::<AltriServizi, _>(&mut h, |s, _| {
        s.0.ricarica();
        assert_eq!(s.0.scelto.as_deref(), Some("deezer|42"));
    });
    h.run_ok();
    premi(&mut h, "Collega Deezer");
    banco::scrivi(&mut h, "https://example.test/x");
    assert!(banco::messaggio(&mut h).unwrap().contains("Profilo Deezer non valido"));
    banco::ok(&mut h);
    // YouTube Music: cookie senza la parte che serve = rifiutati subito, senza citarli
    premi(&mut h, "Collega YouTube Music");
    banco::scrivi(&mut h, "SID=segretissimo");
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.contains("Cookie di YouTube Music non validi") && !m.contains("segretissimo"), "{m}");
    banco::ok(&mut h);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_role_and_label(egui::Role::Button, "Collega Tidal Link");
    }
    let mut h = banco::apri("ServiziApi");
    banco::usa::<ServiziApi, _>(&mut h, |s, _| {
        s.ricarica();
        assert_eq!(s.scelto.as_deref(), Some("trakt|anna"), "qui Deezer non compare");
    });
}

/// «Posta»: solo le caselle; il server si propone dall'indirizzo, Microsoft si ferma prima della
/// password, e l'accesso parte solo alla fine.
#[test]
fn posta_dall_indirizzo_alla_copia() {
    use std::io;
    use std::sync::Arc;
    let p = Prova::nuova();
    let conto = |id: &str, servizio| Account { id: id.into(), servizio, nome: "Anna".into(), indirizzo: String::new(), utente: "42".into(), ultima_ok: 0, errore: String::new() };
    sv::modifica(|i| {
        i.account.push(conto("trakt|anna", Servizio::Trakt));
        Ok(())
    })
    .unwrap();
    let finto: sv::posta::imap::FiloFinto = Arc::new(|host: &str, _: u16| {
        assert_eq!(host, "imap.gmail.com");
        Err(io::ErrorKind::ConnectionRefused.into())
    });
    p.innesta("posta.filo", finto);
    let mut h = banco::apri("Posta");
    banco::usa::<Posta, _>(&mut h, |s, _| {
        s.0.ricarica();
        assert!(s.0.scelto.is_none(), "Trakt qui non compare");
    });
    premi(&mut h, "Collega E-mail");
    banco::scrivi(&mut h, "anna@outlook.com");
    assert!(banco::messaggio(&mut h).unwrap().contains("Collega Outlook"));
    banco::ok(&mut h);
    // dal browser senza un'app: si apre il tutorial, non un errore; con l'app si chiede l'indirizzo
    for (quale, id) in [("Gmail", "1-a.apps.googleusercontent.com"), ("Outlook", "11111111-2222-3333-4444-555555555555")] {
        premi(&mut h, &format!("Collega {quale}"));
        assert!(banco::messaggio(&mut h).is_none());
        banco::usa::<Posta, _>(&mut h, |s, f| {
            assert_eq!(s.0.tutorial.map(|t| t.quale.nome), Some(quale));
            s.0.tutorial = None;
            s.0.imposta_app_di(f, quale);
        });
        h.run_steps(3);
        banco::scrivi(&mut h, id);
        if quale == "Gmail" {
            banco::scrivi(&mut h, "sec-g");
            assert_eq!(sv::oauth::segreto("Gmail").unwrap().as_str(), "sec-g");
        }
        assert_eq!(sv::carica().unwrap().client.get(quale).map(String::as_str), Some(id));
    }
    // Client ID corretto: il secret di prima se ne va, e la domanda lo dice
    banco::usa::<Posta, _>(&mut h, |s, f| s.0.imposta_app_di(f, "Gmail"));
    h.run_steps(3);
    banco::scrivi(&mut h, "2-b.apps.googleusercontent.com");
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains("Client secret:") && !domanda.contains("quello di prima"), "{domanda}");
    banco::scrivi(&mut h, "");
    assert!(sv::oauth::segreto("Gmail").is_none());
    premi(&mut h, "Collega Gmail");
    banco::scrivi(&mut h, "senza chiocciola");
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("indirizzo e-mail"));
    banco::ok(&mut h);
    // un dominio proprio su Microsoft 365: si ferma al server, prima di chiedere la password
    premi(&mut h, "Collega E-mail");
    banco::scrivi(&mut h, "anna@azienda.example");
    banco::scrivi(&mut h, "outlook.office365.com");
    assert!(banco::messaggio(&mut h).unwrap().contains("Collega Outlook"));
    banco::ok(&mut h);
    premi(&mut h, "Collega E-mail");
    banco::scrivi(&mut h, "anna@gmail.com");
    banco::scrivi(&mut h, "imap.gmail.com");
    banco::scrivi(&mut h, "segretissima");
    aspetta(&mut h);
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.contains("imap.gmail.com") && !m.contains("segretissima"), "{m}");
    banco::ok(&mut h);
    assert_eq!(sv::carica().unwrap().account.len(), 1, "accesso fallito: niente salvato");
}
