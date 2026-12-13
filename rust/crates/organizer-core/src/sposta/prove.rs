// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::collections::HashMap;
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::prova::Prova;
use crate::rinomina::prove::jpg_con_data;
use crate::sicuro::annulla_registro;

const TUTTE: &[&str] = &[];

fn leggi(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

// tests/test_core.py::TestSposta
#[test]
fn test_raccogli_senza_sovrascrivere_e_annulla() {
    let p = Prova::nuova();
    p.file("x/a.pdf", "1");
    p.file("y/a.pdf", "2");
    p.file("y/b.txt", "");
    let dest = p.d.join("PDF");
    let piano = piano_raccogli(&p.d, &dest, &["pdf"], true);
    let mut nomi: Vec<String> = piano.iter().map(|(_, a)| nome(a)).collect();
    nomi.sort();
    assert_eq!(nomi, ["a (2).pdf", "a.pdf"]);
    let e = esegui(&piano, false, Some(&p.d), None, None);
    assert_eq!((e.fatti, e.errori.clone()), (2, vec![]));
    assert!(!p.d.join("x").exists());
    assert!(p.d.join("y/b.txt").exists());
    annulla_registro(&e.registro.unwrap()).unwrap();
    assert_eq!(leggi(&p.d.join("x/a.pdf")), "1");
    assert_eq!(leggi(&p.d.join("y/a.pdf")), "2");
}

#[test]
fn test_az_e_destinazione_dentro_sorgente() {
    let p = Prova::nuova();
    for n in ["alfa.txt", "\u{c8}lite.txt", "1uno.txt", "_x.txt"] {
        p.file(n, "");
    }
    let piano = piano_smista_az(&p.d, &p.d, TUTTE, false);
    let dest: HashMap<String, String> =
        piano.iter().map(|(da, a)| (nome(da), a.parent().map(nome).unwrap_or_default())).collect();
    let attesi: HashMap<String, String> =
        [("alfa.txt", "A"), ("\u{c8}lite.txt", "E"), ("1uno.txt", "#"), ("_x.txt", "#")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
    assert_eq!(dest, attesi);
    esegui(&piano, false, None, None, None);
    assert!(piano_smista_az(&p.d, &p.d, TUTTE, true).is_empty());
}

#[test]
fn test_copia() {
    let p = Prova::nuova();
    p.file("a.epub", "");
    let out = p.t.join("out");
    let e = esegui(&piano_smista_estensione(&p.d, &out, TUTTE, false), true, None, None, None);
    assert_eq!((e.fatti, e.registro), (1, None));
    assert!(p.d.join("a.epub").exists() && out.join("EPUB/a.epub").exists());
}

// tests/test_debug_091.py: smista per data
#[test]
fn test_smista_per_data_di_scatto_e_data_del_file() {
    let p = Prova::nuova();
    let a = jpg_con_data(&p, "a.jpg", Some("2021:07:15 10:00:00"));
    let b = jpg_con_data(&p, "b.jpg", None);
    let t = UNIX_EPOCH + Duration::from_secs(1_600_000_000); // 13 settembre 2020
    fs::File::options().write(true).open(&b).unwrap().set_modified(t).unwrap();
    let dest = p.t.join("ordinate");
    let piano: HashMap<PathBuf, PathBuf> = piano_smista_data(&p.d, &dest, TUTTE, false).into_iter().collect();
    assert_eq!(piano[&a], dest.join("2021").join("2021-07").join("a.jpg"));
    assert_eq!(piano[&b], dest.join("2020").join("2020-09").join("b.jpg"));
    let mosse: Vec<Mossa> = piano.into_iter().collect();
    let e = esegui(&mosse, false, None, None, None);
    assert_eq!((e.fatti, e.errori), (2, vec![]));
    assert_eq!(annulla_registro(&e.registro.unwrap()).unwrap(), (2, vec![]));
    assert!(a.exists() && b.exists());
}

// tests/test_revisione_d.py::TestSmista
#[test]
fn test_destinazione_relativa_dentro_la_sorgente_si_esclude() {
    let p = Prova::nuova();
    p.file("ordinati/A/alfa.txt", "");
    p.file("ordinati/A/zeta.txt", ""); // fuori posto dentro la destinazione: senza l'esclusione verrebbe spostato
    p.file("beta.txt", "");
    let prima = std::env::current_dir().unwrap();
    std::env::set_current_dir(&p.d).unwrap();
    // il caso vero: sorgente scritta intera, destinazione relativa
    let piano = piano_smista_az(&p.d, Path::new("ordinati"), TUTTE, true);
    std::env::set_current_dir(prima).unwrap();
    assert_eq!(piano.iter().map(|(da, _)| nome(da)).collect::<Vec<_>>(), ["beta.txt"]);
}

#[test]
fn test_lettera() {
    assert_eq!(lettera("alfa"), "A");
    assert_eq!(lettera("\u{e9}t\u{e9}"), "E");
    assert_eq!(lettera("\u{3b1}lfa"), "#"); // greco: fuori da A..Z
    assert_eq!(lettera(""), "#");
}

#[test]
fn test_togli_cartelle_vuote() {
    let p = Prova::nuova();
    fs::create_dir_all(p.d.join("a/b/c")).unwrap();
    p.file("d/pieno.txt", "x");
    assert_eq!(togli_cartelle_vuote(&p.d), 3);
    assert!(p.d.join("d/pieno.txt").exists() && !p.d.join("a").exists());
}

#[test]
fn file_identici_sostituisci_affianca_o_lascia() {
    let p = Prova::nuova();
    let prepara = || {
        p.file("in/uguale.txt", "stesso");
        p.file("in/diverso.txt", "nuovo");
        p.file("fuori/uguale.txt", "stesso");
        p.file("fuori/diverso.txt", "vecchio");
        piano_raccogli::<&str>(&p.d.join("in"), &p.d.join("fuori"), &[], true)
    };
    let mosse = prepara();
    let doppi = identici(&mosse, None);
    assert_eq!(doppi.len(), 1);
    assert_eq!(mosse[doppi[0]].0, p.d.join("in/uguale.txt"));
    let (lasciato, _) = con_uguali(mosse.clone(), &doppi, Uguali::Lascia);
    assert_eq!(lasciato.len(), 1);
    let (affiancato, via) = con_uguali(mosse.clone(), &doppi, Uguali::Affianca);
    assert_eq!((affiancato, via.len()), (mosse.clone(), 0));
    let (piano, via) = con_uguali(mosse, &doppi, Uguali::Sostituisci);
    let e = esegui_sostituendo(&piano, &via, false, None, None, None);
    assert_eq!((e.fatti, e.errori.len()), (2, 0));
    assert!(p.d.join("fuori/uguale.txt").is_file());
    assert!(!p.d.join("fuori/uguale (2).txt").exists());
    assert!(p.d.join("fuori/diverso (2).txt").is_file()); // diversi: mai sostituiti
    assert!(p.cestino.join("uguale.txt").is_file());
    // la copia sostituita ha il suo registro, oltre a quello dello spostamento
    let nomi = p.nomi(Some(&p.dati.join("history")));
    assert!(nomi.iter().any(|n| n.contains("cestino")), "{nomi:?}");
}

// «.aux», «.con»: Windows non lascia creare la cartella AUX o CON
#[test]
fn estensione_dal_nome_riservato() {
    assert_eq!(cartella_estensione(Path::new("tesi.aux")), "_AUX");
    assert_eq!(cartella_estensione(Path::new("a.con")), "_CON");
    assert_eq!(cartella_estensione(Path::new("a.pdf")), "PDF");
}

// «togli le cartelle rimaste vuote»: solo quelle svuotate dalle mosse, mai una gia' vuota prima
#[test]
fn togli_vuote_lascia_quelle_gia_vuote() {
    let p = Prova::nuova();
    let a = p.file("origine/sotto/dentro/a.txt", "a");
    // due sorelle svuotate tutte e due: va via anche la madre
    let s1 = p.file("origine/artista/album1/s1.txt", "1");
    let s2 = p.file("origine/artista/album2/s2.txt", "2");
    fs::create_dir_all(p.d.join("origine/tenuta apposta")).unwrap();
    p.file("origine/piena/b.txt", "b");
    let piano = vec![(a, p.d.join("dest/a.txt")), (s1, p.d.join("dest/s1.txt")), (s2, p.d.join("dest/s2.txt"))];
    let esiti = esegui(&piano, false, Some(&p.d.join("origine")), None, None);
    assert_eq!((esiti.fatti, esiti.errori.len()), (3, 0));
    assert!(!p.d.join("origine/artista").exists(), "madre di due sorelle svuotate");
    assert!(!p.d.join("origine/sotto").exists(), "svuotata dalla mossa: tolta con la madre");
    assert!(p.d.join("origine/tenuta apposta").is_dir(), "gia' vuota prima: resta");
    assert!(p.d.join("origine/piena/b.txt").is_file() && p.d.join("origine").is_dir());
}
