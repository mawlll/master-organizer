// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::sync::Arc;

use super::*;
use crate::prova::Prova;
use crate::sposta::DataImpossibile;

const TUTTE: &[&str] = &[];
const PDF: &[&str] = &["pdf"];

fn giro(d: &Path, stato: &mut Stato, adesso: f64, stabile: f64) -> Vec<PathBuf> {
    passo(d, stato, Some(adesso), stabile, false, TUTTE)
}

// tests/test_automatico.py::TestOsserva
#[test]
fn test_baseline_poi_nuovo_e_stabile() {
    let p = Prova::nuova();
    p.file("vecchio.pdf", "x");
    let mut stato = Stato::new();
    assert!(passo(&p.d, &mut stato, Some(100.0), 10.0, true, TUTTE).is_empty());
    assert!(giro(&p.d, &mut stato, 200.0, 10.0).is_empty()); // il vecchio non conta mai
    let nuovo = p.file("nuovo.pdf", "x");
    assert!(giro(&p.d, &mut stato, 300.0, 10.0).is_empty()); // appena visto
    assert!(giro(&p.d, &mut stato, 305.0, 10.0).is_empty()); // fermo da 5 s: presto
    assert_eq!(giro(&p.d, &mut stato, 311.0, 10.0), [nuovo]); // fermo da 11 s
}

#[test]
fn test_file_che_cambia_riparte_l_attesa() {
    let p = Prova::nuova();
    let mut stato = Stato::new();
    passo(&p.d, &mut stato, Some(0.0), 10.0, true, TUTTE);
    let f = p.file("in_scarico.zip", "a");
    giro(&p.d, &mut stato, 100.0, 10.0);
    p.file("in_scarico.zip", "piu' grande"); // sta ancora arrivando
    assert!(giro(&p.d, &mut stato, 111.0, 10.0).is_empty());
    assert_eq!(giro(&p.d, &mut stato, 122.0, 10.0), [f]);
}

#[test]
fn test_temporanei_e_nascosti_mai() {
    let p = Prova::nuova();
    let mut stato = Stato::new();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    for n in ["a.crdownload", "b.part", "~$c.docx", ".nascosto", "d.tmp"] {
        p.file(n, "x");
    }
    let ok = p.file("e.txt", "x");
    giro(&p.d, &mut stato, 10.0, 0.0);
    assert_eq!(giro(&p.d, &mut stato, 20.0, 0.0), [ok]);
}

#[test]
fn test_cartelle_e_filtro_estensioni() {
    let p = Prova::nuova();
    let mut stato = Stato::new();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, PDF);
    p.file("sotto/x.pdf", "x");
    p.file("a.txt", "x");
    let b = p.file("b.pdf", "x");
    passo(&p.d, &mut stato, Some(10.0), 0.0, false, PDF);
    assert_eq!(passo(&p.d, &mut stato, Some(20.0), 0.0, false, PDF), [b]);
}

#[test]
fn test_file_sparito_si_dimentica() {
    let p = Prova::nuova();
    let mut stato = Stato::new();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    let f = p.file("a.txt", "x");
    giro(&p.d, &mut stato, 1.0, 0.0);
    fs::remove_file(f).unwrap();
    giro(&p.d, &mut stato, 2.0, 0.0);
    assert!(stato.is_empty());
}

#[test]
fn test_piano_regole_senza_sovrascrivere() {
    let p = Prova::nuova();
    let a = p.file("Foto.JPG", "x");
    let b = p.file("zeta.pdf", "x");
    let dest = p.t.join("ordinati");
    fs::create_dir_all(dest.join("PDF")).unwrap();
    fs::write(dest.join("PDF/zeta.pdf"), "").unwrap(); // c'e' gia': nome (2)
    let mosse: HashMap<PathBuf, PathBuf> =
        piano(&[a.clone(), b.clone()], "estensione", &dest).unwrap().into_iter().collect();
    assert_eq!(mosse[&a], dest.join("JPG").join("Foto.JPG"));
    assert_eq!(nome(&mosse[&b]), "zeta (2).pdf");
    assert_eq!(piano(std::slice::from_ref(&b), "az", &dest).unwrap()[0].1, dest.join("Z").join("zeta.pdf"));
    assert_eq!(piano(std::slice::from_ref(&b), "raccogli", &dest).unwrap()[0].1, dest.join("zeta.pdf"));
    assert!(matches!(piano(&[a], "boh", &dest), Err(Errore::Valore(_))));
}

#[test]
fn test_stato_nello_stesso_json_di_python() {
    let v: Stato =
        serde_json::from_str(r#"{"C:\\x\\a.pdf": {"firma": [12, 1700000000000000000], "visto": 5.5, "gia": true}}"#)
            .unwrap();
    assert_eq!(v.values().next(), Some(&Visto { firma: (12, 1_700_000_000_000_000_000), visto: 5.5, gia: true }));
    assert!(serde_json::to_string(&v).unwrap().contains(r#""firma":[12,1700000000000000000]"#));
}

// tests/test_debug_091.py e test_revisione_d.py
#[test]
fn test_osserva_cartella_scritta_in_due_modi_non_rinomina() {
    let p = Prova::nuova();
    let f = p.file("new.txt", "x");
    let prima = std::env::current_dir().unwrap();
    std::env::set_current_dir(&p.d).unwrap();
    let mosse = piano(&[PathBuf::from("new.txt")], "raccogli", &p.d);
    std::env::set_current_dir(prima).unwrap();
    assert_eq!(mosse.unwrap(), vec![]);
    assert!(f.exists());
}

#[test]
fn test_osserva_una_data_impossibile_non_ferma_gli_altri() {
    let p = Prova::nuova();
    let buono = p.file("in/buono.txt", "x");
    let storto = p.file("in/storto.txt", "x");
    let finto: DataImpossibile = Arc::new(|q: &Path| nome(q) == "storto.txt");
    p.innesta("sposta.data_impossibile", finto);
    let mosse = piano(&[buono, storto], "data", &p.d.join("fuori")).unwrap();
    assert_eq!(mosse.iter().map(|(da, _)| nome(da)).collect::<Vec<_>>(), ["buono.txt"]);
}
