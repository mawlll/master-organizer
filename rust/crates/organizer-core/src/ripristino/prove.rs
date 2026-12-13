// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di `ripristino`: tutto in cartelle temporanee, Cestino finto.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::ambiente::Sistema;
use crate::prova::Prova;

// tests/test_debug_091.py::TestCorrezioni091
#[test]
fn test_ripristino_sceglie_la_voce_piu_vicina_all_ora() {
    let cand = vec![(100.0, "vecchia".to_string(), None), (500.0, "nuova".to_string(), None)];
    assert_eq!(piu_vicina(&cand, Some(110.0)).unwrap().0, "vecchia");
    assert_eq!(piu_vicina(&cand, None).unwrap().0, "nuova");
    assert_eq!(piu_vicina::<String>(&[], None), None);
}

// tests/test_mac.py::TestRipristinoMac
#[test]
fn test_posto_annotato_solo_dentro_un_cestino() {
    let p = Prova::nuova();
    let cest = p.t.join("utente").join(".Trash");
    fs::create_dir_all(&cest).unwrap();
    let f = cest.join("foto 12.34.56.jpg");
    fs::write(&f, "x").unwrap();
    assert_eq!(mac(&p.d.join("foto.jpg"), &testo(&f)), Some((f.clone(), None)));
    let fuori = p.file("altrove.jpg", "x");
    p.casa(&p.t.join("nessuno"));
    assert_eq!(mac(&p.d.join("altrove.jpg"), &testo(&fuori)), None); // mai da fuori del Cestino
}

// tests/test_mac.py::TestRipristinoMac
#[test]
fn test_senza_posto_cerca_nel_cestino_dell_utente() {
    let p = Prova::nuova();
    let casa = p.t.join("casa");
    fs::create_dir_all(casa.join(".Trash")).unwrap();
    fs::write(casa.join(".Trash").join("a.pdf"), "x").unwrap();
    p.casa(&casa);
    assert_eq!(mac(&p.d.join("a.pdf"), ""), Some((casa.join(".Trash").join("a.pdf"), None)));
    assert_eq!(mac(&p.d.join("b.pdf"), ""), None);
}

// tests/test_revisione_d.py::TestRegistro
#[test]
fn test_il_ripristino_passa_l_ora_del_cestino() {
    let p = Prova::nuova();
    let visto: Arc<Mutex<Vec<Option<f64>>>> = Arc::new(Mutex::new(Vec::new()));
    let v2 = visto.clone();
    let finta: TrovaFinta = Arc::new(move |_o, _b, _d, quando| {
        v2.lock().unwrap().push(quando);
        Ok(None)
    });
    p.innesta("ripristino.trova", finta);
    let voce = json!([testo(&p.d.join("x.txt")), 3, false, "", 1234.5]);
    ripristina(std::slice::from_ref(&voce));
    let corta = json!([testo(&p.d.join("x.txt")), 3, false, ""]);
    ripristina(&[corta]);
    assert_eq!(*visto.lock().unwrap(), vec![Some(1234.5), None]);
}

// --- nuovi: le parti di ogni sistema, collaudabili ovunque ----------------------------------------

/// Un file `$I` del Cestino di Windows, versione 2.
fn dollaro_i_v2(percorso: &str, dim: i64) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&2i64.to_le_bytes());
    b.extend_from_slice(&dim.to_le_bytes());
    b.extend_from_slice(&0i64.to_le_bytes()); // data
    let nome: Vec<u16> = percorso.encode_utf16().chain([0]).collect();
    b.extend_from_slice(&i32::try_from(nome.len()).unwrap().to_le_bytes());
    for u in nome {
        b.extend_from_slice(&u.to_le_bytes());
    }
    b
}

/// Versione 1: nome fisso di 260 caratteri.
fn dollaro_i_v1(percorso: &str, dim: i64) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&1i64.to_le_bytes());
    b.extend_from_slice(&dim.to_le_bytes());
    b.extend_from_slice(&0i64.to_le_bytes());
    let mut nome: Vec<u16> = percorso.encode_utf16().collect();
    nome.resize(260, 0);
    for u in nome {
        b.extend_from_slice(&u.to_le_bytes());
    }
    b
}

#[test]
fn legge_i_metadati_del_cestino_di_windows() {
    assert_eq!(leggi_dollaro_i(&dollaro_i_v2(r"C:\a\b.txt", 5)), Some((r"C:\a\b.txt".to_string(), 5)));
    assert_eq!(leggi_dollaro_i(&dollaro_i_v1(r"C:\a\è.txt", 7)), Some((r"C:\a\è.txt".to_string(), 7)));
    assert_eq!(leggi_dollaro_i(b"corto"), None);
    let mut dispari = dollaro_i_v2("x", 1);
    dispari.truncate(29); // un byte di troppo: UTF-16 rotto
    assert_eq!(leggi_dollaro_i(&dispari), None);
    // lunghezza negativa o enorme: niente arresti
    let mut storto = dollaro_i_v2("x", 1);
    storto.splice(24..28, (-5i32).to_le_bytes());
    assert_eq!(leggi_dollaro_i(&storto), None);
    let mut enorme = dollaro_i_v2("abc", 1);
    enorme.splice(24..28, i32::MAX.to_le_bytes());
    assert_eq!(leggi_dollaro_i(&enorme).map(|x| x.0), Some("abc".to_string()));
}

#[test]
fn cestino_di_windows_finto() {
    let p = Prova::nuova();
    let bin = p.t.join("$Recycle.Bin");
    let sid = bin.join("S-1-5-21-prova");
    fs::create_dir_all(&sid).unwrap();
    let orig = p.d.join("Foto.JPG");
    // due copie dello stesso file cestinate in momenti diversi, piu' una con dimensione diversa
    for (n, dim) in [("AAAAAA", 4), ("BBBBBB", 4), ("CCCCCC", 99)] {
        fs::write(sid.join(format!("$I{n}.JPG")), dollaro_i_v2(&testo(&orig).to_uppercase(), dim)).unwrap();
        fs::write(sid.join(format!("$R{n}.JPG")), "dati").unwrap();
    }
    p.sistema(Sistema::Windows);
    let (fr, fi) = windows_in(&bin, &orig, 4, None).unwrap().unwrap();
    assert!(["$RAAAAAA.JPG", "$RBBBBBB.JPG"].contains(&crate::base::nome(&fr).as_str()));
    assert!(fi.is_some());
    // la dimensione conta (non per le cartelle: byte = -1)
    assert_eq!(windows_in(&bin, &orig, 5, None).unwrap(), None);
    assert!(windows_in(&bin, &orig, -1, None).unwrap().is_some());
    // fuori da Windows le maiuscole contano
    p.sistema(Sistema::Linux);
    assert_eq!(windows_in(&bin, &orig, 4, None).unwrap(), None);
    // un $Recycle.Bin che non c'e'
    assert_eq!(windows_in(&p.t.join("niente"), &orig, 4, None).unwrap(), None);
}

#[test]
fn unita_dei_percorsi_windows() {
    assert_eq!(unita(r"C:\a\b"), "C:");
    assert_eq!(unita(r"\\server\share\x"), r"\\server\share");
    assert_eq!(unita("//server/share/x"), r"\\server\share");
    assert_eq!(unita("relativo"), "");
    assert_eq!(unita("é:"), "");
}

#[test]
fn percorsi_xdg() {
    assert_eq!(togli_percento("/a/b%20c/%C3%A8.txt"), "/a/b c/è.txt");
    assert_eq!(togli_percento("100%"), "100%");
    assert_eq!(togli_percento("%zz%4"), "%zz%4");
    assert_eq!(togli_percento("%FF"), "\u{fffd}");
}

/// Un elemento finto nel Cestino XDG di `c`.
fn metti_xdg(c: &Path, nome: &str, riga_path: &str, contenuto: &str) -> PathBuf {
    fs::create_dir_all(c.join("info")).unwrap();
    fs::create_dir_all(c.join("files")).unwrap();
    fs::write(
        c.join("info").join(format!("{nome}.trashinfo")),
        format!("[Trash Info]\r\n{riga_path}\nDeletionDate=2026-01-01T00:00:00\n"),
    )
    .unwrap();
    let fr = c.join("files").join(nome);
    fs::write(&fr, contenuto).unwrap();
    fr
}

#[test]
fn cestino_xdg_finto() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    let casa = p.t.join("xdg").join("Trash");
    let orig = p.d.join("a b.txt");
    let codificato = testo(&orig).replace(' ', "%20");
    metti_xdg(&casa, "a b.txt", &format!("Path={codificato}"), "x");
    metti_xdg(&casa, "altro.txt", "Path=/da/altra/parte.txt", "y");
    let (fr, fi) = linux_in(&[(casa.clone(), None)], &orig, None).unwrap().unwrap();
    assert_eq!(fr, casa.join("files").join("a b.txt"));
    assert_eq!(fi, Some(casa.join("info").join("a b.txt.trashinfo")));
    // cestino in cima al disco: percorso relativo alla cima
    let cima = p.t.clone();
    let alto = p.t.join(".Trash-1000");
    let rel = orig.strip_prefix(&cima).unwrap();
    metti_xdg(&alto, "r.txt", &format!("Path={}", testo(rel)), "z");
    let (fr, _) = linux_in(&[(alto.clone(), Some(cima))], &orig, None).unwrap().unwrap();
    assert_eq!(fr, alto.join("files").join("r.txt"));
}

#[test]
fn ripristino_dal_cestino_xdg_della_casa() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_CESTINO_PROVA", None);
    p.sistema(Sistema::Linux);
    let xdg = p.t.join("xdg");
    p.ambiente("XDG_DATA_HOME", Some(&testo(&xdg)));
    let orig = p.d.join("sotto").join("a.txt");
    let fr = metti_xdg(&xdg.join("Trash"), "a.txt", &format!("Path={}", testo(&orig)), "linux");
    let voce = json!([testo(&orig), 5, false, "", 1.0]);
    let (rimesse, problemi) = ripristina(&[voce]);
    assert_eq!((rimesse, problemi), (vec![0], vec![]));
    assert_eq!(fs::read_to_string(&orig).unwrap(), "linux");
    assert!(!fr.exists());
    assert!(!xdg.join("Trash").join("info").join("a.txt.trashinfo").exists()); // metadati tolti
}

#[test]
fn ripristino_dal_cestino_del_mac() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_CESTINO_PROVA", None);
    p.sistema(Sistema::Mac);
    let casa = p.t.join("casa");
    fs::create_dir_all(casa.join(".Trash")).unwrap();
    p.casa(&casa);
    let finito = casa.join(".Trash").join("a 10.11.12.txt");
    fs::write(&finito, "mac").unwrap();
    let orig = p.d.join("a.txt");
    let (rimesse, problemi) = ripristina(&[json!([testo(&orig), 3, false, testo(&finito), 1.0])]);
    assert_eq!((rimesse, problemi), (vec![0], vec![]));
    assert_eq!(fs::read_to_string(&orig).unwrap(), "mac");
}

#[test]
fn ripristino_mai_sopra_e_metadati_tolti() {
    let p = Prova::nuova();
    let nel_cestino = p.t.join("bin").join("$R1.txt");
    let meta = p.t.join("bin").join("$I1.txt");
    fs::create_dir_all(nel_cestino.parent().unwrap()).unwrap();
    fs::write(&nel_cestino, "vecchio").unwrap();
    fs::write(&meta, "meta").unwrap();
    let (r, m) = (nel_cestino.clone(), meta.clone());
    let finta: TrovaFinta = Arc::new(move |_o, _b, _d, _q| Ok(Some((r.clone(), Some(m.clone())))));
    p.innesta("ripristino.trova", finta);
    let orig = p.file("a.txt", "nuovo");
    let voce = json!([testo(&orig), 7, false, ""]);
    let (rimesse, problemi) = ripristina(std::slice::from_ref(&voce));
    assert!(rimesse.is_empty());
    assert!(problemi[0].contains("posto occupato"));
    assert_eq!(fs::read_to_string(&orig).unwrap(), "nuovo");
    fs::remove_file(&orig).unwrap();
    let (rimesse, problemi) = ripristina(&[voce]);
    assert_eq!((rimesse, problemi), (vec![0], vec![]));
    assert_eq!(fs::read_to_string(&orig).unwrap(), "vecchio");
    assert!(!meta.exists());
}

#[test]
fn voci_rovinate_non_fermano_le_altre() {
    let p = Prova::nuova();
    let voci = vec![json!(5), json!([]), json!([7, 1]), json!(["/x", "abc", false, null, "ora"])];
    let (rimesse, problemi) = ripristina(&voci);
    assert!(rimesse.is_empty());
    assert_eq!(problemi.len(), 4);
    assert!(problemi.iter().all(|x| x.contains("non è più nel Cestino")));
    drop(p);
}

#[test]
fn cestino_di_prova_solo_dentro_la_sua_cartella() {
    let p = Prova::nuova();
    let fuori = p.file("fuori.txt", "x");
    assert_eq!(trova(&p.d.join("a.txt"), 1, &testo(&fuori), None).unwrap(), None);
    assert_eq!(trova(&p.d.join("a.txt"), 1, "", None).unwrap(), None);
    fs::create_dir_all(&p.cestino).unwrap();
    let dentro = p.cestino.join("a.txt");
    fs::write(&dentro, "x").unwrap();
    assert_eq!(trova(&p.d.join("a.txt"), 1, &testo(&dentro), None).unwrap(), Some((dentro, None)));
}

// il posto annotato nel Cestino non c'e' piu': un file con lo stesso nome in ~/.Trash e' un
// altro file, cestinato dopo. Non si rimette quello.
#[test]
fn mac_non_rimette_un_omonimo_cestinato_dopo() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_CESTINO_PROVA", None);
    p.sistema(Sistema::Mac);
    let casa = p.t.join("casa");
    fs::create_dir_all(casa.join(".Trash")).unwrap();
    p.casa(&casa);
    fs::write(casa.join(".Trash").join("a.txt"), "un altro").unwrap();
    let annotato = casa.join(".Trash").join("a 10.11.12.txt");
    assert!(mac(&p.d.join("a.txt"), &testo(&annotato)).is_none());
    // registro vecchio, senza posto annotato: vale ancora il nome
    assert!(mac(&p.d.join("a.txt"), "").is_some());
}
