// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Clic e macro», con mouse e tastiera finti.

use std::sync::{Arc, Mutex};

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

/// F6 tenuto premuto dal collaudo dei tasti rapidi.
static PREMUTO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Lo stesso, nel collaudo dell'avviso: girano insieme.
static PREMUTO_SENZA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Mani finte: segnano quello che fanno; da registrare c'e' il tasto 65 premuto e lasciato, poi F8.
struct Finte {
    fatto: Arc<Mutex<Vec<Passo>>>,
    giro: usize,
    premuto: &'static std::sync::atomic::AtomicBool,
}

impl Mani for Finte {
    fn posizione(&mut self) -> Result<(i32, i32), String> {
        self.giro += 1;
        Ok((7, 8))
    }
    fn bottoni(&mut self) -> Result<[bool; 3], String> {
        Ok([false; 3])
    }
    fn tasti(&mut self) -> Result<Vec<u16>, String> {
        Ok(if self.giro == 1 { vec![65] } else { vec![] })
    }
    fn funzione(&mut self, n: u8) -> bool {
        n == 6 && self.premuto.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn premuto_ferma(&mut self) -> bool {
        self.giro > 3
    }
    fn muovi(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.fatto.lock().unwrap().push(Passo::Muovi(x, y));
        Ok(())
    }
    fn bottone(&mut self, n: u8, giu: bool) -> Result<(), String> {
        self.fatto.lock().unwrap().push(Passo::Bottone(n, giu));
        Ok(())
    }
    fn tasto(&mut self, c: u16, giu: bool) -> Result<(), String> {
        self.fatto.lock().unwrap().push(Passo::Tasto(c, giu));
        Ok(())
    }
    fn nome(&mut self, _: u16) -> String {
        "A".to_string()
    }
}

/// Con l'avviso sui giochi online gia' accettato.
fn innesta(p: &Prova) -> Arc<Mutex<Vec<Passo>>> {
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    innesta_con(p, &PREMUTO)
}

fn innesta_con(p: &Prova, premuto: &'static std::sync::atomic::AtomicBool) -> Arc<Mutex<Vec<Passo>>> {
    let fatto: Arc<Mutex<Vec<Passo>>> = Arc::default();
    let f = fatto.clone();
    p.innesta("clic.mani", Arc::new(move || Box::new(Finte { fatto: f.clone(), giro: 0, premuto }) as Box<dyn Mani>) as clic::ApriFinto);
    fatto
}

#[test]
fn l_autoclick_parte_dal_pulsante_e_si_ricorda() {
    let p = Prova::nuova();
    let fatto = innesta(&p);
    let mut h = banco::apri("Clic");
    {
        let s = banco::sezione::<Clic>(&mut h);
        (s.archivio.autoclick.ogni, s.archivio.autoclick.quanti) = (10, 2);
    }
    premi(&mut h, &t("Avvia tra 3 secondi"));
    aspetta(&mut h);
    assert_eq!(fatto.lock().unwrap().len(), 4);
    assert_eq!(banco::stato(&mut h), tf("Clic fatti: {0}.", &[&2]));
    assert_eq!(Archivio::leggi().unwrap().autoclick.quanti, 2);
    premi(&mut h, &t("Prendi il punto tra 3 secondi"));
    aspetta(&mut h);
    let a = Archivio::leggi().unwrap().autoclick;
    assert_eq!((a.fisso, a.punto), (true, (7, 8)));
}

#[test]
fn si_registra_dopo_il_si_si_esegue_e_si_elimina_chiedendo() {
    let p = Prova::nuova();
    let fatto = innesta(&p);
    let mut h = banco::apri("Clic");
    banco::sezione::<Clic>(&mut h).faccia = Faccia::Macro;
    h.step();
    premi(&mut h, &t("Registra una macro"));
    aspetta(&mut h);
    assert!(Archivio::leggi().unwrap().macro_.is_empty(), "senza il sì non si registra");
    premi(&mut h, &t("Sì"));
    aspetta(&mut h);
    let m = Archivio::leggi().unwrap().macro_;
    assert_eq!(m.len(), 1);
    assert!(m[0].passi.contains(&Passo::Tasto(65, true)) && m[0].passi.contains(&Passo::Tasto(65, false)));
    premi(&mut h, &t("Esegui tra 3 secondi"));
    aspetta(&mut h);
    assert_eq!(*fatto.lock().unwrap(), [Passo::Tasto(65, true), Passo::Tasto(65, false)]);
    premi(&mut h, &t("Elimina"));
    aspetta(&mut h);
    assert_eq!(Archivio::leggi().unwrap().macro_.len(), 1, "senza il sì non si elimina");
    premi(&mut h, &t("Sì"));
    aspetta(&mut h);
    assert!(Archivio::leggi().unwrap().macro_.is_empty());
}

#[test]
fn la_macro_di_un_altro_sistema_non_si_esegue() {
    let p = Prova::nuova();
    let fatto = innesta(&p);
    let passi = vec![Passo::Tasto(65, true), Passo::Tasto(65, false)];
    Archivio { macro_: vec![Macro { nome: "Altrove".into(), sistema: "altro".into(), passi }], ..Archivio::default() }.salva().unwrap();
    let mut h = banco::apri("Clic");
    banco::sezione::<Clic>(&mut h).faccia = Faccia::Macro;
    h.step();
    premi(&mut h, &t("Esegui tra 3 secondi"));
    aspetta(&mut h);
    assert!(fatto.lock().unwrap().is_empty());
}

#[test]
fn una_macro_non_salvata_resta_e_la_scelta_non_salta() {
    let p = Prova::nuova();
    innesta(&p);
    let una = |nome: &str, ms| Macro { nome: nome.into(), sistema: clic::questo_sistema().into(), passi: vec![Passo::Aspetta(ms)] };
    Archivio { macro_: vec![una("A", 1), una("B", 2), una("C", 3)], ..Archivio::default() }.salva().unwrap();
    let mut h = banco::apri("Clic");
    let s = banco::sezione::<Clic>(&mut h);
    s.scelta = 1;
    // un'altra finestra toglie A
    let nuovo = Archivio { macro_: vec![una("B", 2), una("C", 3)], ..Archivio::default() };
    nuovo.salva().unwrap();
    s.rileggi();
    assert_eq!(s.archivio.macro_[s.scelta].nome, "B");
    // una macro che non si e' riusciti a scrivere si riprova tornando nella sezione
    s.archivio.macro_.push(una("D", 4));
    let mut f = Finestra::new(egui::Context::default(), crate::tema::Tema::Scuro);
    s.mostrata(&mut f);
    assert_eq!(Archivio::leggi().unwrap().macro_.len(), 3);
}

#[test]
fn la_macro_scelta_resta_quella_dopo_un_riavvio() {
    let p = Prova::nuova();
    innesta(&p);
    let una = |nome: &str, ms| Macro { nome: nome.into(), sistema: clic::questo_sistema().into(), passi: vec![Passo::Aspetta(ms)] };
    Archivio { macro_: vec![una("A", 1), una("B", 2)], ..Archivio::default() }.salva().unwrap();
    let mut h = banco::apri("Clic");
    let mut f = Finestra::new(egui::Context::default(), crate::tema::Tema::Scuro);
    let s = banco::sezione::<Clic>(&mut h);
    s.scelta = 1;
    s.salva(&mut f);
    assert_eq!(Clic::default().scelta, 1, "F7 deve far partire la stessa");
}

#[test]
fn senza_l_avviso_accettato_non_clicca_niente() {
    let p = Prova::nuova();
    let fatto = innesta_con(&p, &PREMUTO_SENZA);
    let mut h = banco::apri("Clic");
    {
        let s = banco::sezione::<Clic>(&mut h);
        // accesi da una versione di prima, che l'avviso non l'aveva
        (s.archivio.rapidi, s.archivio.autoclick.ogni, s.archivio.autoclick.quanti) = (true, 10, 1);
    }
    h.step();
    PREMUTO_SENZA.store(true, std::sync::atomic::Ordering::SeqCst);
    h.step();
    aspetta(&mut h);
    PREMUTO_SENZA.store(false, std::sync::atomic::Ordering::SeqCst);
    h.step();
    assert!(fatto.lock().unwrap().is_empty(), "F6 non basta");
    assert!(banco::messaggio(&mut h).is_none(), "nessuna domanda sopra il gioco");
    assert!(banco::stato(&mut h).contains("F6"), "ma lo si dice: {}", banco::stato(&mut h));
    // tornando nella sezione si chiede
    banco::usa::<Clic, _>(&mut h, |s, f| s.mostrata(f));
    assert!(banco::messaggio(&mut h).unwrap().contains("anti-cheat"));
    premi(&mut h, &t("No"));
    // «Leggi l'avviso», che il messaggio di F6 indica, chiede anche lui
    premi(&mut h, &t("Leggi l'avviso"));
    assert!(banco::messaggio(&mut h).unwrap().contains("anti-cheat"));
    premi(&mut h, &t("No"));
    // registrare una macro guarda mouse e tastiera: prima l'avviso, poi la domanda sulle password
    banco::sezione::<Clic>(&mut h).faccia = Faccia::Macro;
    h.step();
    premi(&mut h, &t("Registra una macro"));
    assert!(banco::messaggio(&mut h).unwrap().contains("anti-cheat"));
    premi(&mut h, &t("No"));
    assert!(banco::messaggio(&mut h).is_none() && !avviso_giochi::accettato());
    banco::sezione::<Clic>(&mut h).faccia = Faccia::Autoclick;
    h.step();
    // il pulsante chiede, e col «no» non parte
    premi(&mut h, &t("Avvia tra 3 secondi"));
    premi(&mut h, &t("No"));
    aspetta(&mut h);
    assert!(fatto.lock().unwrap().is_empty());
    premi(&mut h, &t("Avvia tra 3 secondi"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(fatto.lock().unwrap().len(), 2);
    // e non si chiede piu'
    premi(&mut h, &t("Avvia tra 3 secondi"));
    assert!(banco::messaggio(&mut h).is_none());
    aspetta(&mut h);
    assert_eq!(fatto.lock().unwrap().len(), 4);
}

#[test]
fn f6_avvia_l_autoclick_una_volta_sola() {
    let p = Prova::nuova();
    let fatto = innesta(&p);
    let mut h = banco::apri("Clic");
    {
        let s = banco::sezione::<Clic>(&mut h);
        (s.archivio.rapidi, s.archivio.autoclick.ogni, s.archivio.autoclick.quanti) = (true, 10, 1);
    }
    h.step();
    assert!(fatto.lock().unwrap().is_empty());
    PREMUTO.store(true, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..3 {
        h.step();
        aspetta(&mut h);
    }
    PREMUTO.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(fatto.lock().unwrap().len(), 2, "tenuto premuto parte una volta sola");
}

#[test]
fn si_esporta_e_si_importa_chiedendo() {
    let p = Prova::nuova();
    innesta(&p);
    let file = p.d.join("una.json");
    let passi = vec![Passo::Tasto(65, true), Passo::Tasto(65, false)];
    Archivio { macro_: vec![Macro { nome: "Una".into(), sistema: clic::questo_sistema().into(), passi }], ..Archivio::default() }.salva().unwrap();
    p.innesta("finestra.salva_file", Some(file.clone()));
    p.innesta("finestra.apri_file", Some(file.clone()));
    let mut h = banco::apri("Clic");
    banco::sezione::<Clic>(&mut h).faccia = Faccia::Macro;
    h.step();
    premi(&mut h, &t("Esporta"));
    aspetta(&mut h);
    premi(&mut h, &t("Importa"));
    aspetta(&mut h);
    assert_eq!(Archivio::leggi().unwrap().macro_.len(), 1, "senza il sì non si importa");
    premi(&mut h, &t("Sì"));
    aspetta(&mut h);
    let nomi: Vec<String> = Archivio::leggi().unwrap().macro_.into_iter().map(|m| m.nome).collect();
    assert_eq!(nomi, ["Una", "Una (2)"]);
}

#[test]
fn un_archivio_rotto_non_si_riscrive() {
    let p = Prova::nuova();
    innesta(&p);
    let file = organizer_core::ambiente::cartella_dati().join("macro.json");
    std::fs::write(&file, "{rotto").unwrap();
    let mut h = banco::apri("Clic");
    banco::sezione::<Clic>(&mut h).da_salvare = true;
    h.step();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{rotto");
}
