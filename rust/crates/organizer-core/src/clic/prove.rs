// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di clic automatici e macro, con mouse e tastiera finti.

use super::*;
use crate::prova::Prova;

/// Un istante di mouse e tastiera: tasti, bottoni, posizione, F8.
type Stato = (Vec<u16>, [bool; 3], (i32, i32), bool);

/// Mani che scrivono quello che fanno e leggono un copione (l'ultimo stato resta).
#[derive(Default)]
struct Finte {
    fatto: Vec<Passo>,
    copione: Vec<Stato>,
    giro: usize,
    /// F8 dopo tante azioni
    ferma_dopo: Option<usize>,
}

impl Finte {
    fn ora(&self) -> Stato {
        self.copione.get(self.giro).or(self.copione.last()).cloned().unwrap_or_default()
    }
}

impl Mani for Finte {
    fn posizione(&mut self) -> Result<(i32, i32), String> {
        // e' l'ultima cosa che si legge in un giro: si passa allo stato dopo
        let p = self.ora().2;
        self.giro += 1;
        Ok(p)
    }
    fn bottoni(&mut self) -> Result<[bool; 3], String> {
        Ok(self.ora().1)
    }
    fn tasti(&mut self) -> Result<Vec<u16>, String> {
        Ok(self.ora().0)
    }
    fn funzione(&mut self, _: u8) -> bool {
        false
    }
    fn premuto_ferma(&mut self) -> bool {
        self.ora().3 || self.ferma_dopo.is_some_and(|n| self.fatto.len() >= n)
    }
    fn muovi(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.fatto.push(Passo::Muovi(x, y));
        Ok(())
    }
    fn bottone(&mut self, n: u8, giu: bool) -> Result<(), String> {
        self.fatto.push(Passo::Bottone(n, giu));
        Ok(())
    }
    fn tasto(&mut self, c: u16, giu: bool) -> Result<(), String> {
        self.fatto.push(Passo::Tasto(c, giu));
        Ok(())
    }
    fn nome(&mut self, c: u16) -> String {
        format!("T{c}")
    }
}

fn senza_attese(p: Vec<Passo>) -> Vec<Passo> {
    p.into_iter().filter(|p| !matches!(p, Passo::Aspetta(_))).collect()
}

#[test]
fn l_autoclick_fa_i_clic_chiesti_nel_punto_chiesto() {
    let mut m = Finte::default();
    let a = Autoclick { ogni: 10, bottone: 2, fisso: true, punto: (5, 6), quanti: 2, ..Autoclick::default() };
    assert_eq!(autoclick(&mut m, &a, &Ferma::nuovo(), &|_| {}), Ok(2));
    let uno = [Passo::Muovi(5, 6), Passo::Bottone(2, true), Passo::Bottone(2, false)];
    assert_eq!(m.fatto, [uno, uno].concat());
}

#[test]
fn f8_e_ferma_fermano_l_autoclick_senza_fine() {
    let a = Autoclick { ogni: 10, doppio: true, ..Autoclick::default() };
    let mut m = Finte { ferma_dopo: Some(8), ..Finte::default() };
    assert_eq!(autoclick(&mut m, &a, &Ferma::nuovo(), &|_| {}), Ok(2));
    assert_eq!(m.fatto.len(), 8);
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert_eq!(autoclick(&mut Finte::default(), &a, &ferma, &|_| {}), Ok(0));
}

#[test]
fn la_macro_fermata_a_meta_lascia_i_tasti() {
    let passi = [Passo::Tasto(65, true), Passo::Bottone(0, true), Passo::Aspetta(60_000), Passo::Tasto(65, false)];
    let mut m = Finte { ferma_dopo: Some(2), ..Finte::default() };
    assert_eq!(esegui(&mut m, &passi, 1, 100, &Ferma::nuovo(), &|_| {}), Ok(0));
    assert_eq!(m.fatto[2..], [Passo::Tasto(65, false), Passo::Bottone(0, false)]);
}

#[test]
fn la_macro_si_ripete_e_va_piu_veloce() {
    let passi = [Passo::Aspetta(1000), Passo::Tasto(65, true), Passo::Tasto(65, false)];
    let mut m = Finte::default();
    let inizio = Instant::now();
    assert_eq!(esegui(&mut m, &passi, 3, 1000, &Ferma::nuovo(), &|_| {}), Ok(3));
    assert!(inizio.elapsed() >= Duration::from_millis(300) && inizio.elapsed() < Duration::from_millis(2500));
    assert_eq!(m.fatto.len(), 6);
    assert_eq!(esegui(&mut m, &[], 0, 100, &Ferma::nuovo(), &|_| {}), Ok(0), "una macro vuota non gira a vuoto");
}

#[test]
fn registra_tasti_e_clic_fino_a_f8() {
    let su = [false; 3];
    let copione: Vec<Stato> = vec![
        // il 9 era gia' premuto: non conta, nemmeno quando si lascia
        (vec![9], su, (1, 1), false),
        (vec![], su, (1, 1), false),
        (vec![65], su, (2, 2), false),
        (vec![65], [true, false, false], (3, 3), false),
        (vec![], su, (4, 4), false),
        (vec![66], su, (4, 4), false),
        (vec![66], su, (4, 4), true),
    ];
    let mut m = Finte { copione: copione.clone(), ..Finte::default() };
    let passi = senza_attese(registra(&mut m, false, &Ferma::nuovo(), &|_| {}).unwrap());
    let attesi = [
        Passo::Tasto(65, true),
        Passo::Muovi(3, 3),
        Passo::Bottone(0, true),
        Passo::Muovi(4, 4),
        Passo::Bottone(0, false),
        Passo::Tasto(65, false),
        Passo::Tasto(66, true),
        // rimasto premuto: si lascia in fondo
        Passo::Tasto(66, false),
    ];
    assert_eq!(passi, attesi);
    let mut m = Finte { copione, ..Finte::default() };
    let passi = registra(&mut m, true, &Ferma::nuovo(), &|_| {}).unwrap();
    assert!(passi.contains(&Passo::Muovi(2, 2)));
}

#[test]
fn si_salva_e_si_rilegge_e_un_file_rotto_non_si_calpesta() {
    let _p = Prova::nuova();
    assert_eq!(Archivio::leggi().unwrap(), Archivio::default());
    let mut a = Archivio::default();
    a.autoclick.ogni = 50;
    a.autoclick.punto = (-3, 7);
    let passi = vec![Passo::Aspetta(5), Passo::Muovi(-1, 2), Passo::Bottone(1, true), Passo::Tasto(65, false)];
    a.macro_.push(Macro { nome: "Una".into(), sistema: questo_sistema().into(), passi });
    a.salva().unwrap();
    assert_eq!(Archivio::leggi().unwrap(), a);
    assert_eq!((a.nome_libero(" Una "), a.nome_libero("Due")), ("Una (2)".to_string(), "Due".to_string()));
    std::fs::write(file(), "{").unwrap();
    assert!(Archivio::leggi().is_err());
}

#[test]
fn due_finestre_non_si_cancellano_le_macro() {
    let _p = Prova::nuova();
    let una = |nome: &str, ms| Macro { nome: nome.into(), sistema: "x".into(), passi: vec![Passo::Aspetta(ms)] };
    let prima = Archivio { macro_: vec![una("Vecchia", 1)], ..Archivio::default() };
    prima.salva().unwrap();
    // l'altra finestra registra «Macro»; questa cambia l'intervallo, poi registra anche lei
    let mut altra = prima.clone();
    altra.macro_.push(una("Macro", 2));
    altra.unisci(&prima).unwrap();
    let mut questa = prima.clone();
    questa.autoclick.ogni = 77;
    let adesso = questa.unisci(&prima).unwrap();
    assert_eq!((adesso.autoclick.ogni, adesso.macro_.len()), (77, 2));
    let mut questa = prima.clone();
    questa.macro_.push(una("Macro", 3));
    let adesso = questa.unisci(&prima).unwrap();
    assert_eq!(adesso.macro_, [una("Vecchia", 1), una("Macro", 2), una("Macro (2)", 3)]);
    assert_eq!(Archivio::leggi().unwrap(), adesso);
    // l'altra ha rifatto «Vecchia» con lo stesso nome: toglierla qui non toglie quella nuova
    Archivio { macro_: vec![una("Vecchia", 9)], ..Archivio::default() }.salva().unwrap();
    assert_eq!(Archivio::default().unisci(&prima).unwrap().macro_, [una("Vecchia", 9)]);
    // cambiata da tutte e due: restano le due versioni
    let mut questa = prima.clone();
    questa.macro_[0].passi = vec![Passo::Aspetta(5)];
    assert_eq!(questa.unisci(&prima).unwrap().macro_, [una("Vecchia", 9), una("Vecchia (2)", 5)]);
}

#[test]
fn una_macro_va_e_torna_da_un_file() {
    let m = Macro { nome: "Due".into(), sistema: "linux".into(), passi: vec![Passo::Aspetta(5), Passo::Tasto(38, true)] };
    assert_eq!(Macro::da_testo(&m.a_testo()), Some(m));
    for no in ["", "{}", r#"{"nome":"x","sistema":"linux","passi":[]}"#, r#"{"nome":" ","sistema":"linux","passi":[["aspetta",1]]}"#] {
        assert_eq!(Macro::da_testo(no), None, "{no}");
    }
}

#[test]
fn passi_senza_senso_si_saltano() {
    for v in [json!(["bottone", 9, true]), json!(["tasto", 70_000, true]), json!(["boh"]), json!(3), json!(["muovi", 1])] {
        assert_eq!(Passo::da_json(&v), None, "{v}");
    }
    assert_eq!(Passo::da_json(&json!(["aspetta", 999_999_999])), Some(Passo::Aspetta(ATTESA_MASSIMA)));
}

/// Con un X11 vero (`DISPLAY`, anche Xvfb): quello che si preme si rilegge. A mano, con `--ignored`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "serve un X11 vero, dove si puo' muovere il mouse"]
fn x11_vero_preme_e_rilegge() {
    let mut m = mani::apri().unwrap();
    m.muovi(123, 45).unwrap();
    assert_eq!(m.posizione().unwrap(), (123, 45));
    let tasto = (8..=255u16).find(|c| m.nome(*c) == "A").unwrap();
    m.tasto(tasto, true).unwrap();
    assert_eq!(m.tasti().unwrap(), [tasto]);
    m.tasto(tasto, false).unwrap();
    assert!(m.tasti().unwrap().is_empty());
    m.bottone(2, true).unwrap();
    assert_eq!(m.bottoni().unwrap(), [false, false, true]);
    m.bottone(2, false).unwrap();
    assert_eq!(m.bottoni().unwrap(), [false; 3]);
    let f8 = (8..=255u16).find(|c| m.nome(*c) == "F8").unwrap();
    m.tasto(f8, true).unwrap();
    assert!(m.premuto_ferma() && m.tasti().unwrap().is_empty());
    m.tasto(f8, false).unwrap();
}
