// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dei servizi della finestra senza disegnare: lavori, errori, domande.

use std::time::{Duration, Instant};

use organizer_core::prova::Prova;

use super::*;

#[derive(Default)]
struct Finta {
    visti: Vec<String>,
    firma: String,
}

impl Scheda for Finta {
    fn titolo(&self) -> &'static str {
        "Rinomina"
    }
    fn sezione(&self) -> &'static str {
        "Rinomina"
    }
    fn disegna(&mut self, _ui: &mut Ui, _f: &mut Finestra) {}
    fn firma(&self) -> Vec<(String, String)> {
        vec![("x".to_string(), self.firma.clone())]
    }
}

fn finestra() -> Finestra {
    Finestra::new(egui::Context::default(), Tema::Chiaro)
}

fn aspetta(f: &mut Finestra, schede: &mut [Box<dyn Scheda>]) {
    let inizio = Instant::now();
    while f.occupato() {
        assert!(inizio.elapsed() < Duration::from_secs(20), "il lavoro non finisce");
        f.leggi_coda(schede);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finta(schede: &mut [Box<dyn Scheda>]) -> &mut Finta {
    let s: &mut dyn Any = schede[0].as_mut();
    s.downcast_mut::<Finta>().unwrap()
}

#[test]
fn lavoro_con_avanzamento_e_fine() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    assert_eq!(f.testo_stato(), "Pronto");
    let (manda, ricevi) = mpsc::channel::<()>();
    assert!(f.in_fondo::<Finta, usize>(
        "Conto",
        true,
        move |_, av| {
            av.con_unita(1, 2, "file");
            let _ = ricevi.recv_timeout(Duration::from_secs(10)); // aspetta il via del collaudo
            av.av(2, 2);
            Ok(42)
        },
        |s, n, f| {
            s.visti.push(format!("fine {n}"));
            f.stato("finito");
        },
    ));
    assert!(f.occupato());
    assert!(f.si_puo_fermare());
    assert_eq!(f.barra(), Barra::Indeterminata);
    assert_eq!(f.testo_stato(), "Conto...");
    // un secondo lavoro mentre il primo gira: avviso, niente lavoro
    assert!(!f.in_fondo::<Finta, ()>("Altro", true, |_, _| Ok(()), |_, (), _| {}));
    assert_eq!(f.dialogo().map(|d| d.testo.as_str()), Some("Aspetta che finisca il lavoro in corso."));
    f.rispondi(true);
    // avanzamento a meta'
    let inizio = Instant::now();
    while f.testo_stato() != "1/2 file" {
        assert!(inizio.elapsed() < Duration::from_secs(10));
        f.leggi_coda(&mut schede);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(f.barra(), Barra::Determinata { fatto: 1, totale: 2 });
    manda.send(()).unwrap();
    aspetta(&mut f, &mut schede);
    assert_eq!(finta(&mut schede).visti, ["fine 42"]);
    assert_eq!(f.testo_stato(), "finito");
    assert_eq!(f.barra(), Barra::Ferma);
    assert!(!f.si_puo_fermare());
}

#[test]
fn senza_totale_file_letti() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    let (manda, ricevi) = mpsc::channel::<()>();
    f.in_fondo::<Finta, ()>(
        "Lettura",
        false,
        move |_, av| {
            av.av(7, 0);
            let _ = ricevi.recv_timeout(Duration::from_secs(10));
            Ok(())
        },
        |_, (), _| {},
    );
    assert!(!f.si_puo_fermare());
    let inizio = Instant::now();
    while f.testo_stato() != "7 file letti..." {
        assert!(inizio.elapsed() < Duration::from_secs(10));
        f.leggi_coda(&mut schede);
        std::thread::sleep(Duration::from_millis(2));
    }
    manda.send(()).unwrap();
    aspetta(&mut f, &mut schede);
}

#[test]
fn fermato_risultato_parziale() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    f.in_fondo::<Finta, usize>(
        "Lungo",
        true,
        |ferma, _| {
            let inizio = Instant::now();
            while !ferma.richiesto() && inizio.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(3)
        },
        |s, n, f| {
            s.visti.push(format!("{n}"));
            f.stato("3 trovati");
        },
    );
    f.ferma();
    aspetta(&mut f, &mut schede);
    assert_eq!(f.testo_stato(), "Fermato, risultato parziale. 3 trovati");
    // il prossimo lavoro riparte con «ferma» spento
    f.in_fondo::<Finta, bool>(
        "Dopo",
        true,
        |ferma, _| Ok(ferma.richiesto()),
        |s, fermo, _| s.visti.push(format!("{fermo}")),
    );
    aspetta(&mut f, &mut schede);
    assert_eq!(finta(&mut schede).visti, ["3", "false"]);
}

#[test]
fn errori_e_panic_del_lavoro() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    f.in_fondo::<Finta, ()>("Prova", false, |_, _| Err(Errore::valore("scelta sbagliata")), |_, (), _| {});
    aspetta(&mut f, &mut schede);
    assert_eq!(f.testo_stato(), "Prova: errore");
    let d = f.dialogo().unwrap();
    assert_eq!((d.tipo, d.titolo.as_str(), d.testo.as_str()), (TipoDialogo::Avviso, "Prova", "scelta sbagliata"));
    f.rispondi(true);
    #[allow(clippy::panic)]
    f.in_fondo::<Finta, ()>("Rotto", false, |_, _| panic!("rotto apposta"), |_, (), _| {});
    aspetta(&mut f, &mut schede);
    let d = f.dialogo().unwrap();
    assert_eq!((d.tipo, d.testo.as_str()), (TipoDialogo::Errore, "panic: rotto apposta"));
    f.rispondi(true);
    // anche la `fine` che si rompe diventa un messaggio, e la finestra si libera
    #[allow(clippy::panic)]
    f.in_fondo::<Finta, ()>("Fine rotta", false, |_, _| Ok(()), |_, (), _| panic!("fine rotta"));
    aspetta(&mut f, &mut schede);
    assert!(!f.occupato());
    assert_eq!(f.dialogo().map(|d| d.testo.as_str()), Some("panic: fine rotta"));
}

#[test]
fn mostra_errore_come_python() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let casi: Vec<(Problema, TipoDialogo, &str)> = vec![
        (Errore::Annullato.into(), TipoDialogo::Info, "Fermato."),
        (Errore::valore("scegli una cartella").into(), TipoDialogo::Avviso, "scegli una cartella"),
        (std::io::Error::new(std::io::ErrorKind::NotFound, "x.txt").into(), TipoDialogo::Avviso, "Non trovato: x.txt"),
        (
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "y").into(),
            TipoDialogo::Avviso,
            "Accesso negato: y\nFile aperto in un altro programma o cartella protetta.",
        ),
        (std::io::Error::other("disco pieno").into(), TipoDialogo::Errore, "OSError: disco pieno"),
        (Errore::esecuzione("gs ha fallito").into(), TipoDialogo::Errore, "RuntimeError: gs ha fallito"),
        (Problema::Panico("oops".to_string()), TipoDialogo::Errore, "panic: oops"),
    ];
    for (problema, tipo, testo) in casi {
        f.mostra_errore("Titolo", problema);
        let d = f.dialogo().unwrap();
        assert_eq!((d.tipo, d.titolo.as_str(), d.testo.as_str()), (tipo, "Titolo", testo));
        f.rispondi(true);
    }
    assert!(f.dialogo().is_none());
}

#[test]
fn un_avviso_non_e_una_domanda_e_non_si_ripete() {
    let _p = Prova::nuova();
    let mut f = finestra();
    f.avviso("Titolo", "uguale");
    f.attenzione("Titolo", "uguale");
    f.avviso("Titolo", "uguale");
    assert_eq!(f.dialoghi().count(), 2, "lo stesso avviso una volta sola");
    assert!(!f.domanda_aperta());
    // la domanda conta anche dietro a un avviso
    f.chiedi::<Finta>("Titolo", "uguale", |_, _| {});
    f.chiedi::<Finta>("Titolo", "uguale", |_, _| {});
    assert!(f.domanda_aperta() && f.dialoghi().count() == 4, "le domande restano tutte");
}

/// Un lavoro automatico annullerebbe lo spegnimento chiesto alla fine di quello di prima.
#[test]
fn durante_il_conto_alla_rovescia_niente_parte_da_solo() {
    let _p = Prova::nuova();
    let mut f = finestra();
    f.avviso("Titolo", "finito");
    assert!(f.libera_da_sola());
    f.in_uscita = Some((AllaFine::Chiudi, std::time::Instant::now()));
    assert!(!f.libera_da_sola());
    f.in_uscita = None;
    f.chiedi::<Finta>("Titolo", "allora?", |_, _| {});
    assert!(!f.libera_da_sola());
}

#[test]
fn domande_si_e_no() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    f.chiedi::<Finta>("Profilo", "Eliminare?", |s, f| {
        s.visti.push("sì".to_string());
        f.stato("eliminato");
    });
    f.chiedi::<Finta>("Profilo", "Di nuovo?", |s, _| s.visti.push("di nuovo".to_string()));
    assert_eq!(f.dialoghi().count(), 2);
    assert_eq!(f.dialogo().map(|d| d.tipo), Some(TipoDialogo::Domanda));
    f.rispondi(true);
    f.rispondi(false);
    f.esegui_pendenti(&mut schede);
    assert_eq!(finta(&mut schede).visti, ["sì"]);
    assert_eq!(f.testo_stato(), "eliminato");
    f.rispondi(true); // niente in coda: niente
}

#[test]
fn firme_al_via() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta { firma: "prima".to_string(), ..Default::default() })];
    let (manda, ricevi) = mpsc::channel::<()>();
    f.in_fondo::<Finta, ()>(
        "Anteprima",
        false,
        move |_, _| {
            let _ = ricevi.recv_timeout(Duration::from_secs(10));
            Ok(())
        },
        |_, (), _| {},
    );
    let g = f.prendi_richiesta_firme().unwrap();
    assert!(f.prendi_richiesta_firme().is_none());
    let firme = schede.iter().map(|s| s.firma()).collect();
    f.metti_firme_al_via(g, firme);
    finta(&mut schede).firma = "cambiata durante il lavoro".to_string();
    assert_eq!(f.firma_al_via(0), Some(&[("x".to_string(), "prima".to_string())][..]));
    assert_eq!(f.firma_al_via(5), None);
    manda.send(()).unwrap();
    aspetta(&mut f, &mut schede);
    assert_eq!(f.firma_al_via(0), None); // finito il lavoro, valgono le opzioni di adesso
}

#[test]
fn firme_al_via_di_un_lavoro_gia_finito_non_restano() {
    // Il lavoro finisce (e la coda si legge) prima che `app.rs` scriva le firme a fine
    // fotogramma: firme appese a un lavoro morto farebbero dire a ogni «Ricarica» successiva
    // «Hai cambiato le opzioni dopo l'anteprima» (visto sul Mac Intel, lento).
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta { firma: "prima".to_string(), ..Default::default() })];
    f.in_fondo::<Finta, ()>("Anteprima", false, |_, _| Ok(()), |_, (), _| {});
    aspetta(&mut f, &mut schede);
    let g = f.prendi_richiesta_firme().unwrap();
    let firme = schede.iter().map(|s| s.firma()).collect();
    f.metti_firme_al_via(g, firme);
    assert_eq!(f.firma_al_via(0), None);
}

#[test]
fn cartella_scelta_e_trascinata() {
    let p = Prova::nuova();
    assert_eq!(scegli_cartella(""), None); // nei collaudi mai la finestra vera
    p.innesta("finestra.scegli_cartella", Some(p.d.clone()));
    assert_eq!(scegli_cartella(""), Some(p.d.clone()));
    let f = p.file("a/b.txt", "x");
    assert_eq!(cartella_trascinata(&f), p.d.join("a"));
    assert_eq!(cartella_trascinata(&p.d), p.d);
}

#[test]
fn solo_i_lavori_lunghi_a_finestra_nascosta_si_annunciano() {
    use std::time::Duration;
    assert!(!crate::scheda::da_annunciare(Duration::from_secs(5), false));
    assert!(!crate::scheda::da_annunciare(Duration::from_secs(60), true));
    assert!(crate::scheda::da_annunciare(Duration::from_secs(60), false));
}

// «Ferma» su un lavoro che risponde «annullato»: la barra dice fermato, non errore
#[test]
fn annullato_non_e_un_errore_nella_barra() {
    let _p = Prova::nuova();
    let mut f = finestra();
    let mut schede: Vec<Box<dyn Scheda>> = vec![Box::new(Finta::default())];
    f.in_fondo::<Finta, ()>("Ricerca", true, |_, _| Err(Errore::Annullato), |_, (), _| {});
    aspetta(&mut f, &mut schede);
    assert_eq!(f.testo_stato(), t("Fermato."));
}
