// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Giochi gratis», con la finestra vera e i siti finti: niente rete, niente browser.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use organizer_core::prova::Prova;
use organizer_core::rete::{ErroreRete, Richiesta, ScaricaFinto};

use super::*;
use crate::banco::{self, messaggio, premi, usa};

const PAGINA: &str = "https://freebies.indiegala.com/botte";

/// Risponde solo IndieGala e GamerPower. Restituisce quante richieste e quali pagine aperte.
fn siti(p: &Prova) -> (Arc<AtomicUsize>, Arc<Mutex<Vec<PathBuf>>>) {
    let quante = Arc::new(AtomicUsize::new(0));
    let q = quante.clone();
    let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
        q.fetch_add(1, Ordering::SeqCst);
        if r.url.starts_with("https://freebies.indiegala.com") {
            return Ok(format!(r#"<a class="fit-click" href="{PAGINA}" title="x"></a><div class="left product-title">Botte</div>"#).into_bytes());
        }
        if r.url.starts_with(GAMERPOWER) {
            let voce = |titolo: &str, tipo: &str, su: &str| {
                format!(r#"{{"title":"{titolo}","type":"{tipo}","platforms":"PC, {su}","end_date":"N/A","open_giveaway_url":"https://www.gamerpower.com/open/x","worth":"$4.99","instructions":"1. Press it."}}"#)
            };
            return Ok(format!("[{},{}]", voce("Botte (IndieGala) Giveaway", "Game", "DRM-Free"), voce("Cappello (Steam) DLC Giveaway", "DLC", "Steam")).into_bytes());
        }
        Err(ErroreRete::NonRaggiungibile)
    });
    p.innesta("rete.scarica", finto);
    let aperte = Arc::new(Mutex::new(Vec::new()));
    let a = aperte.clone();
    let apri: processo::ApriFinto = Arc::new(move |x: &Path| {
        a.lock().unwrap().push(x.to_path_buf());
        Ok(())
    });
    p.innesta("processo.apri", apri);
    (quante, aperte)
}

fn righe(h: &mut banco::Finestra) -> Vec<Vec<String>> {
    banco::sezione::<Gratis>(h).tab.righe.iter().map(|r| r.valori.clone()).collect()
}

#[test]
fn si_cerca_solo_quando_lo_si_chiede_e_si_apre_la_pagina() {
    let p = Prova::nuova();
    let (quante, aperte) = siti(&p);
    let mut h = banco::apri("Gratis");
    banco::aspetta(&mut h);
    assert_eq!(quante.load(Ordering::SeqCst), 0, "aprire la pagina non va in rete");
    premi(&mut h, &t("Cerca i giochi gratis"));
    banco::aspetta(&mut h);
    let visti = righe(&mut h);
    assert_eq!(visti.len(), 1, "{visti:?}");
    assert_eq!((visti[0][0].as_str(), visti[0][3].as_str(), visti[0][5].as_str()), ("Botte", "$4.99", PAGINA));
    assert_eq!(banco::sezione::<Gratis>(&mut h).letti.as_ref().unwrap().mute, ["Epic Games", "Steam"]);
    assert!(messaggio(&mut h).is_none(), "due siti muti si dicono nella pagina, non con un messaggio");
    usa::<Gratis, _>(&mut h, |s, _| s.tab.seleziona(0));
    premi(&mut h, &t("Apri nel browser"));
    assert_eq!(aperte.lock().unwrap().as_slice(), [PathBuf::from(PAGINA)]);
    premi(&mut h, &t("Come si riscatta"));
    assert!(messaggio(&mut h).unwrap().contains("1. Press it."));
    banco::ok(&mut h);
    usa::<Gratis, _>(&mut h, |s, f| {
        s.campi.metti_indice("vista", 1);
        s.elenca(f);
    });
    assert_eq!(righe(&mut h)[0][0], "Cappello");
}

#[test]
fn si_riscatta_nel_programma_del_negozio_e_si_segna_preso() {
    let p = Prova::nuova();
    let (_, aperte) = siti(&p);
    let mut h = banco::apri("Gratis");
    premi(&mut h, &t("Cerca i giochi gratis"));
    banco::aspetta(&mut h);
    usa::<Gratis, _>(&mut h, |s, _| s.tab.seleziona(0));
    premi(&mut h, &t("Riscatta"));
    banco::aspetta(&mut h);
    assert_eq!(aperte.lock().unwrap().as_slice(), [PathBuf::from(PAGINA)], "IndieGala non ha un programma");
    premi(&mut h, &t("L'ho preso"));
    assert!(righe(&mut h).is_empty());
    usa::<Gratis, _>(&mut h, |s, f| {
        s.campi.metti_indice("vista", PRESI);
        s.elenca(f);
        assert!(s.scelta().is_none());
        s.tab.seleziona(0);
    });
    assert_eq!(righe(&mut h)[0][0], "Botte");
    premi(&mut h, &t("Non l'ho preso"));
    assert!(righe(&mut h).is_empty());
    usa::<Gratis, _>(&mut h, |s, f| {
        s.campi.metti_indice("vista", 0);
        s.elenca(f);
    });
    assert_eq!(righe(&mut h).len(), 1);
    premi(&mut h, &t("I miei account"));
    premi(&mut h, &tf("Entra in {0}", &[&"itch.io"]));
    assert_eq!(aperte.lock().unwrap().last().unwrap(), &PathBuf::from("https://itch.io/login"));
}

#[test]
fn gli_avvisi_si_accendono_e_tengono_vivo_il_programma() {
    let p = Prova::nuova();
    let (quante, _) = siti(&p);
    let mut h = banco::apri("Gratis");
    assert!(!banco::sezione::<Gratis>(&mut h).automazione_attiva());
    usa::<Gratis, _>(&mut h, |s, f| s.metti_avvisa(true, f));
    banco::aspetta(&mut h);
    let s = banco::sezione::<Gratis>(&mut h);
    assert!(s.automazione_attiva() && s.detto.is_none(), "il primo giro impara e basta");
    let fatte = quante.load(Ordering::SeqCst);
    assert!(fatte > 0 && !righe(&mut h).is_empty());
    // manca ancora: non si torna in rete
    usa::<Gratis, _>(&mut h, |s, _| s.prossimo = Some(Instant::now()));
    banco::aspetta(&mut h);
    assert_eq!(quante.load(Ordering::SeqCst), fatte);
    // senza rete non compare un errore, e si riprova
    let finto: ScaricaFinto = Arc::new(|_: &Richiesta| Err(ErroreRete::NonRaggiungibile));
    p.innesta("rete.scarica", finto);
    usa::<Gratis, _>(&mut h, |s, f| s.giro(f));
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).is_none() && !righe(&mut h).is_empty());
}

#[test]
fn con_la_spunta_cerca_da_solo_e_senza_rete_lo_dice() {
    let p = Prova::nuova();
    let (quante, _) = siti(&p);
    let mut h = banco::apri("Gratis");
    usa::<Gratis, _>(&mut h, |s, f| {
        s.campi.metti_spunta("da_sola", true);
        s.mostrata(f);
    });
    banco::aspetta(&mut h);
    assert!(quante.load(Ordering::SeqCst) >= 4 && !righe(&mut h).is_empty());
    let finto: ScaricaFinto = Arc::new(|_: &Richiesta| Err(ErroreRete::NonRaggiungibile));
    p.innesta("rete.scarica", finto);
    let letto = banco::sezione::<Gratis>(&mut h).letto;
    premi(&mut h, &t("Cerca i giochi gratis"));
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).is_some());
    assert_eq!(righe(&mut h).len(), 1, "l'elenco di prima resta");
    assert_eq!(banco::sezione::<Gratis>(&mut h).letto, letto, "con l'ora di quando e' stato letto davvero");
}

#[test]
fn col_passare_del_tempo_le_offerte_cominciano_scadono_e_si_richiedono() {
    let p = Prova::nuova();
    let (quante, _) = siti(&p);
    let mut h = banco::apri("Gratis");
    premi(&mut h, &t("Cerca i giochi gratis"));
    banco::aspetta(&mut h);
    let fatte = quante.load(Ordering::SeqCst);
    // letto dieci minuti fa: da allora una e' cominciata e una e' scaduta
    let ora = adesso();
    usa::<Gratis, _>(&mut h, |s, f| {
        let r = s.letti.as_mut().unwrap();
        let mut dopo = r.offerte.iter().find(|o| o.nome == "Botte").unwrap().clone();
        (dopo.nome, dopo.dal, dopo.fino) = ("Cominciata".into(), Some(ora - 60), Some(ora + 9000));
        let mut via = dopo.clone();
        (via.nome, via.dal, via.fino, via.ora_certa) = ("Scaduta".into(), None, Some(ora - 60), true);
        r.offerte.extend([dopo, via]);
        s.letto = Some(ora - 600);
        assert_eq!((s.conta(ora - 600), s.conta(ora)), ((1, 0), (0, 1)));
        s.elenca(f);
    });
    let nomi: Vec<String> = righe(&mut h).into_iter().map(|v| v[0].clone()).collect();
    assert_eq!(nomi, ["Botte", "Cominciata"]);
    usa::<Gratis, _>(&mut h, |s, f| s.mostrata(f));
    assert_eq!(quante.load(Ordering::SeqCst), fatte, "senza la spunta non si va in rete");
    usa::<Gratis, _>(&mut h, |s, f| {
        s.campi.metti_spunta("da_sola", true);
        s.mostrata(f);
    });
    banco::aspetta(&mut h);
    let dopo = quante.load(Ordering::SeqCst);
    assert!(dopo > fatte, "l'elenco era vecchio");
    usa::<Gratis, _>(&mut h, |s, f| s.mostrata(f));
    banco::aspetta(&mut h);
    assert_eq!(quante.load(Ordering::SeqCst), dopo, "appena letto: non si richiede");
}
