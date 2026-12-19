// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Spotify» con la finestra vera (niente rete: la copia e il login veri
//! li prova il nucleo con lo Spotify finto).

use std::sync::{Arc, Mutex};

use organizer_core::pianifica::{CreaFinto, Job, TogliFinto};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, premi};

fn con_profilo(p: &Prova) -> Arc<Mutex<Vec<Job>>> {
    let creati = Arc::new(Mutex::new(Vec::new()));
    let c = creati.clone();
    let crea: CreaFinto = Arc::new(move |j: &Job| {
        c.lock().unwrap().push(j.clone());
        Ok(())
    });
    p.innesta("pianifica.crea", crea);
    let togli: TogliFinto = Arc::new(|_| {});
    p.innesta("pianifica.togli", togli);
    sp::modifica(|a| {
        a.client_id = "0123456789abcdef0123456789abcdef".into();
        a.profili.push(Profilo { id: "utente:1".into(), nome: "Prova Uno".into(), cartella: "prova".into(), accesso: sp::adesso(), ..Profilo::default() });
        Ok(())
    })
    .unwrap();
    creati
}

#[test]
fn client_id_cartella_e_guida() {
    let _p = Prova::nuova();
    let mut h = banco::apri("Spotify");
    premi(&mut h, &t("Copia adesso"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Scegli prima un profilo nell'elenco (o collegane uno)."));
    banco::ok(&mut h);
    premi(&mut h, "Tutorial Spotify");
    banco::usa::<Spotify, _>(&mut h, |s, _| assert_eq!(s.tutorial.unwrap().quale.nome, "Spotify"));
    banco::usa::<Spotify, _>(&mut h, |s, _| s.tutorial = None);
    h.run_ok();
    // un segreto o un testo a caso non si salva
    banco::sezione::<Spotify>(&mut h).campi.metti_testo("client_id", "spak_foKe5cMikdcsA3mMDu2h9tkQGjJnsGtc");
    premi(&mut h, &t("Salva i Client ID"));
    assert!(banco::messaggio(&mut h).unwrap().contains("32"));
    banco::ok(&mut h);
    assert!(sp::carica().unwrap().client_id.is_empty());
    banco::sezione::<Spotify>(&mut h).campi.metti_testo("client_id", "0123456789ABCDEF0123456789abcdef");
    premi(&mut h, &t("Salva i Client ID"));
    assert_eq!(sp::carica().unwrap().client_id, "0123456789abcdef0123456789abcdef");
    // cartella: percorso relativo rifiutato, giorni fuori campo rifiutati
    {
        let s = banco::sezione::<Spotify>(&mut h);
        s.campi.metti_testo("destinazione", "relativa");
    }
    premi(&mut h, &t("Salva la cartella"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Serve un percorso completo."));
    banco::ok(&mut h);
    banco::sezione::<Spotify>(&mut h).campi.metti_testo("giorni", "99999");
    premi(&mut h, &t("Salva la cartella"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
}

#[test]
fn profilo_pianificato_ogni_settimana_e_scollegato() {
    let p = Prova::nuova();
    let creati = con_profilo(&p);
    let mut h = banco::apri("Spotify");
    assert_eq!(banco::sezione::<Spotify>(&mut h).scelto.as_deref(), Some("utente:1"));
    premi(&mut h, &t("Pianifica…"));
    banco::scrivi(&mut h, "04:30");
    premi(&mut h, &t("Una volta a settimana"));
    h.run_ok();
    banco::scrivi(&mut h, "3");
    let q = sp::carica().unwrap().profili[0].clone();
    assert_eq!(q.cadenza, Cadenza::Settimanale { giorno: 3 });
    let j = creati.lock().unwrap()[0].clone();
    assert_eq!(j.ora, "04:30");
    assert_eq!(j.comando, organizer_core::pianifica::comando_spotify(&sp::impronta("utente:1")));
    let (testo, _) = stato_profilo(&q);
    assert!(testo.contains("04:30") && testo.contains(&t("mercoledì")), "{testo}");
    premi(&mut h, &t("Apri la cartella"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Nessuna copia ancora: prima «Copia adesso»."));
    banco::ok(&mut h);
    // scollega: solo dopo il sì
    premi(&mut h, &t("Scollega…"));
    assert!(banco::messaggio(&mut h).unwrap().contains("Prova Uno"));
    assert_eq!(sp::carica().unwrap().profili.len(), 1);
    banco::si(&mut h);
    assert!(sp::carica().unwrap().profili.is_empty());
    assert_eq!(banco::sezione::<Spotify>(&mut h).scelto, None);
}

#[test]
fn stato_avvisa_login_scaduto_e_ritardo() {
    let mut q = Profilo { nome: "x".into(), accesso: sp::adesso(), ..Profilo::default() };
    assert_eq!(stato_profilo(&q), (t("mai copiato"), false));
    q.scaduto = true;
    assert!(stato_profilo(&q).1);
    q.scaduto = false;
    q.accesso = sp::adesso() - sp::DURATA_ACCESSO + 86_400;
    assert!(stato_profilo(&q).1, "scade fra un giorno");
    assert_eq!(cadenza_in_parole(Cadenza::OgniGiorni { giorni: 5 }), tf("ogni {0} giorni", &[&5]));
}
