// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Rete», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn scheda(nome: &str, gateway: bool, ricevuti: u64) -> rete_pc::Scheda {
    rete_pc::Scheda {
        nome: nome.into(),
        attiva: true,
        indirizzi: vec!["192.0.2.10".into()],
        gateway: if gateway { vec!["192.0.2.1".into()] } else { Vec::new() },
        ricevuti,
        ..Default::default()
    }
}

fn aspetta_campione(h: &mut banco::Finestra, quanti: usize) {
    let inizio = Instant::now();
    while banco::sezione::<Rete>(h).contatore.storia.len() < quanti {
        assert!(inizio.elapsed() < Duration::from_secs(20), "nessun campione");
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn il_monitor_misura_quanto_passa() {
    let p = Prova::nuova();
    p.innesta("rete_pc.schede", vec![scheda("Vera", true, 1000), scheda("Virtuale", false, 9)]);
    let mut h = banco::apri("Rete");
    // la prima lettura fa solo da partenza
    let inizio = Instant::now();
    while banco::sezione::<Rete>(&mut h).schede.is_empty() {
        assert!(inizio.elapsed() < Duration::from_secs(20));
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    p.innesta("rete_pc.schede", vec![scheda("Vera", true, 5_001_000), scheda("Virtuale", false, 9)]);
    aspetta_campione(&mut h, 1);
    let s = banco::sezione::<Rete>(&mut h);
    assert_eq!(s.contatore.ricevuti, 5_000_000);
    assert!(s.contatore.massimo.giu > 0.0);
    assert_eq!(s.mostrate().count(), 1);
    assert!(s.testo().contains("192.0.2.1") && !s.testo().contains("Virtuale"));
    s.campi.metti_spunta("tutte", true);
    assert_eq!(s.mostrate().count(), 2);
    premi(&mut h, &t("Copia i dati"));
    assert_eq!(banco::stato(&mut h), t("Dati di rete copiati."));
}

#[test]
fn la_prova_parte_solo_dopo_il_si() {
    let p = Prova::nuova();
    p.innesta("rete_pc.schede", Vec::<rete_pc::Scheda>::new());
    let finta = velocita::Prova { ritardo: Some(12.0), giu: 1e7, su: 5e6, ip: "192.0.2.7".into(), paese: "IT".into(), usati: 99, ..Default::default() };
    p.innesta("rete_pc.prova", Ok::<_, String>(finta.clone()));
    let mut h = banco::apri("Rete");
    premi(&mut h, &t("Prova con Cloudflare"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.contains(velocita::HOST), "{domanda}");
    assert!(banco::sezione::<Rete>(&mut h).prova.is_none());
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Rete>(&mut h).prova, Some(finta));
    p.innesta("rete_pc.prova", Err::<velocita::Prova, _>("niente rete".to_string()));
    premi(&mut h, &t("Prova con Cloudflare"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("niente rete"));
}

#[test]
fn elenca_i_programmi_collegati() {
    let p = Prova::nuova();
    p.innesta("rete_pc.schede", Vec::<rete_pc::Scheda>::new());
    let mio = std::process::id();
    p.innesta::<Vec<collegati::Connessione>>("rete_pc.connessioni", vec![(mio, "198.51.100.4".parse().unwrap(), 443)]);
    let mut h = banco::apri("Rete");
    premi(&mut h, &t("Programmi collegati"));
    aspetta(&mut h);
    let v = banco::sezione::<Rete>(&mut h).collegati.clone().unwrap();
    assert_eq!((v.len(), v[0].pid), (1, mio));
}

#[test]
fn la_prova_di_ookla_chiede_la_licenza_o_propone_di_installarla() {
    let p = Prova::nuova();
    p.innesta("rete_pc.schede", Vec::<rete_pc::Scheda>::new());
    let assente: organizer_core::processo::TrovaFinto = Arc::new(|_| None);
    p.innesta("processo.trova", assente);
    let mut h = banco::apri("Rete");
    premi(&mut h, &t("Prova la velocità"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains("Ookla"));
    premi(&mut h, &t("No"));
    aspetta(&mut h);
    let presente: organizer_core::processo::TrovaFinto = Arc::new(|_| Some("speedtest".into()));
    p.innesta("processo.trova", presente);
    let finta = velocita::Prova { giu: 1e7, su: 5e6, server: "Uno, Roma".into(), ..Default::default() };
    p.innesta("rete_pc.prova", Ok::<_, String>(finta.clone()));
    premi(&mut h, &t("Prova la velocità"));
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains(ookla::LICENZA));
    assert!(banco::sezione::<Rete>(&mut h).prova.is_none());
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Rete>(&mut h).prova, Some(finta));
    // la prova resta nello storico, che si cancella solo col sì
    assert_eq!(banco::sezione::<Rete>(&mut h).storico.len(), 1);
    premi(&mut h, &t("Cancella lo storico"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Rete>(&mut h).storico.len(), 1);
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(banco::sezione::<Rete>(&mut h).storico.is_empty());
}
