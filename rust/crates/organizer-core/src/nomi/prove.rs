// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use super::*;
use crate::prova::Prova;

// tests/test_nuove_010.py::TestNomi
#[test]
fn test_problema_e_nome_sistemato() {
    let _p = Prova::nuova();
    assert_eq!(problema("nota. "), Some("fine"));
    assert_eq!(problema("a:b.txt"), Some("carattere"));
    assert_eq!(problema("NUL.txt"), Some("riservato"));
    assert_eq!(problema("normale.txt"), None);
    assert_eq!(nome_sistemato("nota. "), "nota");
    assert_eq!(nome_sistemato("a:b?.txt"), "a_b_.txt");
    assert_eq!(nome_sistemato("con.txt"), "_con.txt");
    assert_eq!(nome_sistemato(" . "), "senza nome");
}

/// File con un nome che solo il percorso lungo sa scrivere su Windows.
fn crea(p: &Prova, nome: &str, contenuto: &str) -> String {
    let percorso = unisci(&lungo(&testo(&p.d)), nome);
    fs::write(&percorso, contenuto).unwrap();
    percorso
}

fn elenco(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(lungo(&testo(d)))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

// tests/test_nuove_010.py::TestNomi
#[test]
fn test_trova_e_sistema_il_punto_finale() {
    let p = Prova::nuova();
    crea(&p, "nota.", "x");
    p.file("nota", "occupato");
    p.file("vuoto.txt", "");
    p.file("buono.txt", "x");
    let mut trovati: Vec<(String, &str)> =
        cerca(&p.d, true, true, None, None).into_iter().map(|v| (v.nome, v.problema)).collect();
    trovati.sort();
    assert_eq!(trovati, vec![("nota.".to_string(), "fine"), ("vuoto.txt".to_string(), "vuoto")]);
    let r = sistema(&cerca(&p.d, true, true, None, None), None, None);
    assert_eq!(r.errori, Vec::<String>::new());
    assert_eq!(r.cestinati, 1);
    assert_eq!(elenco(&p.d), vec!["buono.txt", "nota", "nota (2)"]);
    assert_eq!(fs::read_to_string(p.d.join("nota")).unwrap(), "occupato"); // mai sopra un altro file
    assert_eq!(fs::read_to_string(p.d.join("nota (2)")).unwrap(), "x");
    assert!(cerca(&p.d, true, true, None, None).is_empty());
}

// tests/test_nuove_010.py::TestNomi
#[test]
fn test_percorso_lungo_segnalato_non_toccato() {
    let p = Prova::nuova();
    let mut lunga = PathBuf::from(lungo(&testo(&p.d)));
    for _ in 0..6 {
        lunga = lunga.join("c".repeat(50));
    }
    fs::create_dir_all(&lunga).unwrap();
    fs::write(lunga.join("file.txt"), "x").unwrap();
    let trovati: Vec<Voce> =
        cerca(&p.d, true, true, None, None).into_iter().filter(|v| v.problema == "lungo").collect();
    assert!(trovati.iter().any(|v| v.nome == "file.txt"));
    let r = sistema(&trovati, None, None);
    assert_eq!(r.errori.len(), trovati.len());
    assert!(lunga.join("file.txt").exists());
    fs::remove_dir_all(PathBuf::from(lungo(&testo(&p.d))).join("c".repeat(50))).unwrap();
}

// tests/test_nuove_010.py::TestNomi
#[test]
fn test_cartella_e_file_dentro_dal_fondo() {
    let p = Prova::nuova();
    let base = PathBuf::from(lungo(&testo(&p.d)));
    fs::create_dir(base.join("dir ")).unwrap();
    fs::write(base.join("dir ").join("f."), "x").unwrap();
    let fine: Vec<Voce> = cerca(&p.d, true, true, None, None).into_iter().filter(|v| v.problema == "fine").collect();
    let r = sistema(&fine, None, None);
    assert_eq!(r.errori, Vec::<String>::new());
    assert_eq!(fs::read_to_string(p.d.join("dir").join("f")).unwrap(), "x");
}

// tests/test_revisione_d.py::TestNomiStorti
#[cfg(windows)]
#[test]
fn test_file_vuoto_in_cartella_col_punto_non_cestina_il_gemello() {
    let p = Prova::nuova();
    let storta = format!("{}.", lungo(&testo(&p.d.join("cart"))));
    fs::create_dir(&storta).unwrap();
    fs::write(format!(r"{storta}\x.txt"), "").unwrap();
    let buono = p.file("cart/x.txt", ""); // stesso nome, nella cartella senza punto
    let vuoti: Vec<Voce> = cerca(&p.d, true, true, None, None)
        .into_iter()
        .filter(|v| v.problema == "vuoto" && v.percorso.contains("cart."))
        .collect();
    assert_eq!(vuoti.len(), 1);
    let r = sistema(&vuoti, None, None);
    assert_eq!(r.cestinati, 0);
    assert_eq!(r.errori.len(), 1);
    assert!(buono.exists()); // prima finiva lui nel Cestino
    assert!(Path::new(&format!(r"{storta}\x.txt")).exists());
    fs::remove_dir_all(&storta).unwrap();
}

#[test]
fn rinomina_annullabile_dal_registro() {
    let p = Prova::nuova();
    // un nome riservato si sistema anche fuori da Windows (disco condiviso)
    p.file("con.txt", "x");
    let voci = cerca(&p.d, true, false, None, None);
    assert_eq!(voci.len(), 1);
    assert_eq!((voci[0].problema, voci[0].nuovo.as_str()), ("riservato", "_con.txt"));
    let r = sistema(&voci, None, None);
    assert!(r.errori.is_empty());
    assert!(p.d.join("_con.txt").exists());
    if cfg!(windows) {
        // «con.txt» Windows non lo saprebbe ricreare: niente registro, come in Python
        assert!(r.registro.is_none());
        return;
    }
    let reg = r.registro.expect("registro scritto");
    let (n, problemi) = sicuro::annulla_registro(Path::new(&reg)).unwrap();
    assert_eq!((n, problemi.len()), (1, 0));
    assert!(p.d.join("con.txt").exists());
}

// cartella e file dentro sistemati insieme: un annulla solo li rimette tutti e due
#[test]
fn annulla_cartella_e_file_in_un_colpo() {
    let p = Prova::nuova();
    let finale = p.file("nuova/nuovo.txt", "x");
    let (vecchia, nuova) = (p.d.join("vecchia"), p.d.join("nuova"));
    let mosse = [(vecchia.join("vecchio.txt"), vecchia.join("nuovo.txt")), (vecchia.clone(), nuova.clone())];
    let reg = sicuro::scrivi_registro("rinomina", &mosse, "prova").unwrap().expect("registro scritto");
    let (n, problemi) = sicuro::annulla_registro(&reg).unwrap();
    assert_eq!((n, problemi), (2, Vec::new()));
    assert!(vecchia.join("vecchio.txt").exists());
    assert!(!finale.exists() && !nuova.exists());
}

#[test]
fn piu_voci_con_lo_stesso_nome_nuovo() {
    let p = Prova::nuova();
    crea(&p, "a.", "1");
    crea(&p, "a ", "2");
    let r = sistema(&cerca(&p.d, true, true, None, None), None, None);
    assert!(r.errori.is_empty(), "{:?}", r.errori);
    assert_eq!(elenco(&p.d), vec!["a", "a (2)"]);
}

#[test]
fn splitext_come_python() {
    assert_eq!(splitext("x.txt"), ("x", ".txt"));
    assert_eq!(splitext(".bashrc"), (".bashrc", ""));
    assert_eq!(splitext("..a"), ("..a", ""));
    assert_eq!(splitext("a.b.c"), ("a.b", ".c"));
    assert_eq!(splitext("senza"), ("senza", ""));
}

#[test]
fn lungo_e_corto() {
    if cfg!(windows) {
        assert_eq!(lungo(r"\\?\C:\x"), r"\\?\C:\x");
        assert_eq!(lungo(r"\\srv\cond\x"), r"\\?\UNC\srv\cond\x");
        assert_eq!(lungo(r"C:\a\b."), r"\\?\C:\a\b");
        assert_eq!(corto(r"\\?\UNC\srv\x"), r"\\srv\x");
        assert_eq!(corto(r"\\?\C:\x"), r"C:\x");
    } else {
        assert_eq!(lungo("/a/b."), "/a/b.");
    }
    assert_eq!(corto("/a"), "/a");
}

#[test]
fn problema_che_non_si_sistema() {
    let p = Prova::nuova();
    let v = Voce {
        percorso: testo(&p.d.join("x")),
        nome: "x".into(),
        problema: "rotto",
        cartella: false,
        nuovo: String::new(),
    };
    let r = sistema(&[v], None, None);
    assert_eq!(r.errori, vec![format!("x: {}", t("questo problema non si sistema da qui"))]);
    assert_eq!(descrizione("vuoto"), "file vuoto (0 byte)");
}
