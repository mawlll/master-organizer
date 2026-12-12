// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::io::Cursor;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use zip::write::SimpleFileOptions;

use super::*;
use crate::prova::Prova;

fn fai_zip(p: &Prova, nome: &str, voci: &[(&str, &str)]) -> PathBuf {
    let dest = p.d.join(nome);
    let mut z = zip::ZipWriter::new(File::create(&dest).unwrap());
    for (n, testo) in voci {
        z.start_file(*n, SimpleFileOptions::default()).unwrap();
        z.write_all(testo.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    dest
}

fn nomi(c: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(c).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn rifiutato_e(e: &Esito<impl std::fmt::Debug>) -> bool {
    matches!(e, Err(Errore::Valore(_)))
}

/// Un tar con le voci (nome, dati, tipo) scritte a mano.
fn fai_tar(voci: &[(&str, &[u8], tar::EntryType, &str)]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (nome, dati, tipo_voce, link) in voci {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(*tipo_voce);
        h.set_size(dati.len() as u64);
        h.set_mode(0o644);
        // nome scritto a mano: `set_path` rifiuta «..», che qui serve proprio
        let campo = &mut h.as_old_mut().name;
        campo[..nome.len()].copy_from_slice(nome.as_bytes());
        if !link.is_empty() {
            h.set_link_name(link).unwrap();
        }
        h.set_cksum();
        b.append(&h, *dati).unwrap();
    }
    b.into_inner().unwrap()
}

fn gz(dati: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(dati).unwrap();
    e.finish().unwrap()
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_estrae_in_cartella_col_suo_nome() {
    let p = Prova::nuova();
    let z = fai_zip(&p, "foto.zip", &[("a.txt", "uno"), ("sub/b.txt", "due")]);
    assert_eq!(controlla(&z).unwrap(), Info { tipo: Tipo::Zip, file: 2, byte: 6 });
    let (c, n) = estrai(&z, None).unwrap();
    assert_eq!((c.clone(), n), (p.d.join("foto"), 2));
    assert_eq!(fs::read_to_string(c.join("sub").join("b.txt")).unwrap(), "due");
    let (c2, _) = estrai(&z, None).unwrap(); // mai dentro una cartella che c'è già
    assert_eq!(c2, p.d.join("foto (2)"));
    assert!(z.exists());
    assert!(!nomi(&p.d).iter().any(|x| x.starts_with(".orgtmp_")));
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_percorsi_che_escono_rifiutati() {
    let p = Prova::nuova();
    for cattivo in ["../fuori.txt", "/assoluto.txt", "C:/win.txt", "a/../../fuori.txt", "..\\fuori.txt"] {
        let z = fai_zip(&p, "cattivo.zip", &[("buono.txt", "x"), (cattivo, "male")]);
        assert!(rifiutato_e(&estrai(&z, None)), "{cattivo}");
        fs::remove_file(&z).unwrap();
    }
    assert!(nomi(&p.d).is_empty()); // niente uscito, niente provvisorio
    assert!(!p.t.join("fuori.txt").exists() && !p.t.parent().unwrap().join("fuori.txt").exists());
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_archivio_che_mente_sul_peso() {
    let p = Prova::nuova();
    let mut resto = 3u64;
    let mut sorgente = Cursor::new(b"12345".to_vec());
    assert!(rifiutato_e(&scrivi(&mut sorgente, &p.d.join("x.bin"), &mut resto, None)));
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_senza_spazio_non_comincia() {
    let p = Prova::nuova();
    let z = fai_zip(&p, "grande.zip", &[("a.txt", "uno")]);
    p.innesta("archivi.spazio_libero", 10u64);
    assert!(rifiutato_e(&estrai(&z, None)));
    assert_eq!(nomi(&p.d), ["grande.zip"]);
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_rovinato_non_va_nel_cestino() {
    let p = Prova::nuova();
    let buono = fai_zip(&p, "buono.zip", &[("a.txt", "uno")]);
    let rotto = p.file_byte("rotto.zip", &fs::read(&buono).unwrap()[..40]);
    let r = esegui(&[buono.clone(), rotto.clone()], Modo::Estrai, true, None, None);
    assert_eq!((r.fatti.len(), r.errori.len(), r.cestinati), (1, 1, 1));
    assert!(rotto.exists());
    assert!(!buono.exists());
    let nel_cestino: Vec<_> = tutti(&p.cestino, true, None).filter(|x| x.ends_with("buono.zip")).collect();
    assert_eq!(nel_cestino.len(), 1);
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_tar_salta_i_collegamenti() {
    let p = Prova::nuova();
    let dati = fai_tar(&[
        ("dir/a.txt", b"contenuto", tar::EntryType::Regular, ""),
        ("dir/link", b"", tar::EntryType::Symlink, "../../../fuori"),
    ]);
    let t = p.file_byte("roba.tar.gz", &gz(&dati));
    let (c, n) = estrai(&t, None).unwrap();
    assert_eq!((c.file_name().unwrap().to_string_lossy().into_owned(), n), ("roba".to_string(), 1));
    assert_eq!(nomi(&c.join("dir")), ["a.txt"]);
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_tar_con_percorso_che_esce() {
    let p = Prova::nuova();
    let t = p.file_byte("male.tar", &fai_tar(&[("../fuori.txt", b"x", tar::EntryType::Regular, "")]));
    assert!(rifiutato_e(&estrai(&t, None)));
    assert_eq!(nomi(&p.d), ["male.tar"]);
}

// nuovo: tar compresso con bzip2 riconosciuto dal contenuto, anche col nome sbagliato
#[test]
fn test_tar_bz2_dal_contenuto() {
    let p = Prova::nuova();
    let dati = fai_tar(&[("x/uno.txt", b"bz", tar::EntryType::Regular, "")]);
    let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    e.write_all(&dati).unwrap();
    let t = p.file_byte("pacco.tar", &e.finish().unwrap());
    assert_eq!(controlla(&t).unwrap(), Info { tipo: Tipo::Tar, file: 1, byte: 2 });
    let (c, _) = estrai(&t, None).unwrap();
    assert_eq!(fs::read_to_string(c.join("x").join("uno.txt")).unwrap(), "bz");
}

// nuovo: un tar.gz troncato è rifiutato, non estratto a metà
#[test]
fn test_tar_troncato_rifiutato() {
    let p = Prova::nuova();
    let pieno = gz(&fai_tar(&[("a.txt", &[b'q'; 5000], tar::EntryType::Regular, "")]));
    let t = p.file_byte("t.tgz", &pieno[..pieno.len() / 2]);
    assert!(rifiutato_e(&estrai(&t, None)));
    assert_eq!(nomi(&p.d), ["t.tgz"]);
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_comprimi_e_cestina_solo_se_riuscito() {
    let p = Prova::nuova();
    p.file("album/a.txt", "uno");
    p.file("album/sub/b.txt", "due");
    fs::create_dir(p.d.join("album").join("vuota")).unwrap();
    let r = esegui(&[p.d.join("album")], Modo::Comprimi, true, None, None);
    assert!(r.errori.is_empty(), "{:?}", r.errori);
    let (z, n) = (r.fatti[0].1.clone(), r.fatti[0].2);
    assert_eq!((z.clone(), n), (p.d.join("album.zip"), 2));
    let a = zip::ZipArchive::new(File::open(&z).unwrap()).unwrap();
    let mut dentro: Vec<String> = a.file_names().map(|r| r.unwrap().into_owned()).collect();
    dentro.sort();
    assert_eq!(dentro, ["a.txt", "sub/b.txt", "vuota/"]);
    assert!(!p.d.join("album").exists()); // nel Cestino, zip verificato
    p.file("album/a.txt", "nuovo");
    let (z2, _) = comprimi(&p.d.join("album"), None).unwrap(); // mai sopra lo zip che c'è già
    assert_eq!(z2, p.d.join("album (2).zip"));
}

// tests/test_nuove_010.py::TestArchivi
#[test]
fn test_nome_cartella_e_tipo() {
    let p = Prova::nuova();
    assert_eq!(nome_cartella(Path::new("foto.tar.gz")), "foto");
    assert_eq!(nome_cartella(Path::new("a.b.ZIP")), "a.b");
    assert_eq!(nome_cartella(Path::new(".zip")), ".zip");
    assert_eq!(tipo(Path::new("x.TGZ")), Some(Tipo::Tar));
    assert_eq!(tipo(Path::new("x.pdf")), None);
    fai_zip(&p, "uno.zip", &[("a", "b")]);
    p.file("no.txt", "");
    let trovati: Vec<_> =
        trova(&p.d, true).iter().map(|x| x.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(trovati, ["uno.zip"]);
}

// tests/test_revisione_d.py::TestArchivi
#[test]
fn test_zip_con_dati_rovinati_e_un_rifiuto_non_un_errore() {
    let p = Prova::nuova();
    let dest = p.d.join("x.zip");
    let mut z = zip::ZipWriter::new(File::create(&dest).unwrap());
    z.start_file("a.txt", SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
    z.write_all("ciao ".repeat(500).as_bytes()).unwrap();
    z.finish().unwrap();
    let mut dati = fs::read(&dest).unwrap();
    let i = dati.windows(5).position(|w| w == b"a.txt").unwrap() + 5 + 4;
    for b in &mut dati[i..i + 8] {
        *b ^= 0x5a; // dati compressi rovinati
    }
    fs::write(&dest, &dati).unwrap();
    assert!(rifiutato_e(&controlla(&dest)));
}

// tests/test_revisione_d.py::TestArchivi
#[test]
fn test_cartella_con_un_file_prima_del_1980_si_comprime() {
    let p = Prova::nuova();
    let f = p.file("vecchia/a.txt", "antico");
    File::options().write(true).open(&f).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(86400 * 365)).unwrap();
    let (z, n) = comprimi(&p.d.join("vecchia"), None).unwrap();
    assert_eq!(n, 1);
    let mut a = zip::ZipArchive::new(File::open(&z).unwrap()).unwrap();
    let mut testo = String::new();
    a.by_name("a.txt").unwrap().read_to_string(&mut testo).unwrap();
    assert_eq!(testo, "antico");
}

// tests/test_revisione_d.py::test_nome_libero_vede_un_collegamento_rotto (parte di archivi)
#[test]
fn test_comprimi_accanto_a_un_collegamento_rotto() {
    let p = Prova::nuova();
    let (link, bersaglio) = (p.d.join("x.zip"), p.t.join("bersaglio"));
    fs::create_dir(&bersaglio).unwrap();
    if !crate::prova::giunzione(&link, &bersaglio) {
        return; // qui non si possono creare collegamenti
    }
    fs::remove_dir(&bersaglio).unwrap(); // ora il collegamento non porta a niente
    p.file("x/a.txt", "dentro");
    let esito = comprimi(&p.d.join("x"), None);
    crate::prova::togli_giunzione(&link);
    let (z, n) = esito.unwrap();
    assert_eq!((z.file_name().unwrap().to_string_lossy().into_owned(), n), ("x (2).zip".to_string(), 1));
}

// nuovo: una cartella con un collegamento dentro non diventa uno zip a metà
#[test]
fn test_comprimi_rifiuta_cartella_con_collegamento() {
    let p = Prova::nuova();
    p.file("c/a.txt", "x");
    let fuori = p.t.join("fuori");
    fs::create_dir(&fuori).unwrap();
    if !crate::prova::giunzione(&p.d.join("c").join("link"), &fuori) {
        return;
    }
    let esito = comprimi(&p.d.join("c"), None);
    crate::prova::togli_giunzione(&p.d.join("c").join("link"));
    assert!(esito.is_err());
    assert_eq!(nomi(&p.d), ["c"]);
}

// nuovo: zip con password rifiutato prima di scrivere
#[test]
fn test_zip_con_password_rifiutato() {
    let p = Prova::nuova();
    let mut dati = fs::read(fai_zip(&p, "s.zip", &[("a.txt", "segreto")])).unwrap();
    // bit 0 dei flag: nell'intestazione locale (offset 6) e in quella centrale (offset 8)
    let locale = dati.windows(4).position(|w| w == b"PK\x03\x04").unwrap();
    dati[locale + 6] |= 1;
    let centrale = dati.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    dati[centrale + 8] |= 1;
    let z = p.file_byte("s.zip", &dati);
    let e = controlla(&z);
    assert!(matches!(&e, Err(Errore::Valore(m)) if m.contains("password")), "{e:?}");
}

// nuovo: fermare a metà lascia tutto com'era
#[test]
fn test_fermare_non_lascia_provvisori() {
    let p = Prova::nuova();
    let z = fai_zip(&p, "f.zip", &[("a.txt", "uno")]);
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(matches!(estrai(&z, Some(&ferma)), Err(Errore::Annullato)));
    assert_eq!(nomi(&p.d), ["f.zip"]);
    let r = esegui(&[z], Modo::Estrai, false, Some(&ferma), None);
    assert!(r.fatti.is_empty() && r.errori.is_empty());
}

// nuovo: 7z senza 7-Zip = rifiuto chiaro; con 7-Zip finto l'elenco si legge
#[test]
fn test_sette_finto() {
    let p = Prova::nuova();
    let a = p.file("x.7z", "finto");
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    p.ambiente("ProgramFiles", Some(p.t.to_str().unwrap()));
    p.ambiente("ProgramFiles(x86)", None);
    p.ambiente("ProgramW6432", None);
    let e = controlla(&a);
    assert!(matches!(&e, Err(Errore::Valore(m)) if m.contains("7-Zip")), "{e:?}");
    let elenco = "Path = a.txt\nSize = 3\nFolder = -\n\nPath = sotto\nSize = 0\nFolder = +\n";
    p.innesta("processo.trova", Arc::new(|_: &str| Some(PathBuf::from("7z"))) as processo::TrovaFinto);
    let finto: processo::EseguiFinto = Arc::new(move |c: &[String], _: &processo::Opzioni| {
        let out = if c.get(1).map(String::as_str) == Some("l") { elenco.to_string() } else { String::new() };
        Ok(processo::Uscita { codice: Some(0), out, err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    assert_eq!(controlla(&a).unwrap(), Info { tipo: Tipo::Sette, file: 1, byte: 3 });
}

// file solo cloud: un archivio non si apre (lo scaricherebbe) e una cartella con un file solo cloud
// non si chiude in uno zip a meta'
#[test]
fn solo_cloud_non_si_legge_e_si_conta() {
    let p = Prova::nuova();
    let nube = fai_zip(&p, "nube.zip", &[("a.txt", "uno")]);
    let qui = fai_zip(&p, "qui.zip", &[("a.txt", "uno")]);
    p.innesta("nuvola.solo_cloud", vec![nube.clone()]);
    crate::nuvola::azzera_saltati();
    assert_eq!(trova(&p.d, false), vec![qui.clone()]);
    assert_eq!(crate::nuvola::saltati(), 1);
    assert!(controlla(&nube).is_err());
    assert!(controlla(&qui).is_ok());
    // cartella con un file solo cloud: niente zip
    let dentro = p.file("album/a.txt", "uno");
    p.file("album/b.txt", "due");
    p.innesta("nuvola.solo_cloud", vec![dentro.clone()]);
    crate::nuvola::azzera_saltati();
    assert!(comprimi(&p.d.join("album"), None).is_err());
    assert_eq!(crate::nuvola::saltati(), 1);
    assert!(!p.d.join("album.zip").exists());
    p.innesta("nuvola.saltare", false);
    assert_eq!(comprimi(&p.d.join("album"), None).unwrap().1, 2);
}

// UnRAR (WinRAR) al posto di 7-Zip, solo per i rar: l'elenco si legge per posizione perche' le
// etichette sono tradotte (WinRAR italiano: «Nome», «Dimensione»)
#[test]
fn voci_unrar_per_posizione_in_ogni_lingua() {
    let italiano = "\r\nArchivio: x.rar\r\nDettagli: RAR 5\r\n\r\n        Nome: a.txt\r\n        Tipo: File\r\n  Dimensione: 5\r\nDimensione compressa: 5\r\n\r\n        Nome: sotto/è b.txt\r\n        Tipo: File\r\n  Dimensione: 3000000\r\n\r\n        Nome: sotto\r\n        Tipo: Cartella\r\n    Modifica: 2026-12-11 21:37:31,79\r\n";
    let attese = vec![("a.txt".to_string(), 5, false), ("sotto/è b.txt".to_string(), 3_000_000, false), ("sotto".to_string(), 0, true)];
    assert_eq!(voci_unrar(italiano, "x.rar"), attese);
    let inglese = italiano.replace("Archivio", "Archive").replace("Nome", "Name").replace("Dimensione", "Size").replace("Cartella", "Directory");
    assert_eq!(voci_unrar(&inglese, "x.rar"), attese);
    assert!(voci_unrar("", "x.rar").is_empty());
}

#[test]
fn rar_con_unrar_quando_manca_sette_zip() {
    let p = Prova::nuova();
    let a = p.file("x.rar", "finto");
    let b = p.file("y.7z", "finto");
    p.ambiente("ProgramFiles", Some(p.t.to_str().unwrap()));
    p.ambiente("ProgramFiles(x86)", None);
    p.ambiente("ProgramW6432", None);
    // c'e' solo unrar: i rar passano da lui, i 7z restano rifiutati
    p.innesta("processo.trova", Arc::new(|n: &str| (n == "unrar").then(|| PathBuf::from("unrar"))) as processo::TrovaFinto);
    let elenco = "Archive: PERCORSO\nDetails: RAR 5\n\n  Name: a.txt\n  Type: File\n  Size: 3\n\n  Name: d\n  Type: Directory\n  Modified: 2026-12-11 21:37:31,79\n";
    let percorso = a.to_string_lossy().into_owned();
    let comandi = Arc::new(std::sync::Mutex::new(Vec::<Vec<String>>::new()));
    let visti = comandi.clone();
    let finto: processo::EseguiFinto = Arc::new(move |c: &[String], _: &processo::Opzioni| {
        visti.lock().unwrap().push(c.to_vec());
        let out = if c.get(1).map(String::as_str) == Some("lt") { elenco.replace("PERCORSO", &percorso) } else { String::new() };
        Ok(processo::Uscita { codice: Some(0), out, err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    assert_eq!(controlla(&a).unwrap(), Info { tipo: Tipo::Sette, file: 1, byte: 3 });
    let c = comandi.lock().unwrap().clone();
    assert_eq!(c[0][..6], ["unrar", "lt", "-c-", "-idc", "-scfr", "-p-"]);
    assert!(c.iter().all(|c| c.contains(&"-p-".to_string())), "mai la domanda della password: {c:?}");
    assert!(matches!(controlla(&b), Err(Errore::Valore(m)) if m.contains("7-Zip")));
}

// giro vero con WinRAR, se installato (Windows): crea un rar con Rar.exe e lo estrae con UnRAR.exe
#[test]
fn rar_vero_estratto_con_unrar() {
    let cartella = Path::new(r"C:\Program Files\WinRAR");
    if !cfg!(windows) || !cartella.join("Rar.exe").is_file() {
        return;
    }
    let p = Prova::nuova();
    p.file("src/a.txt", "ciao");
    p.file("src/sotto/è b.txt", "xyz12");
    let rar = p.t.join("prova.rar");
    let fatto = std::process::Command::new(cartella.join("Rar.exe"))
        .args(["a", "-r", "-ep1", "-idq"])
        .arg(&rar)
        .arg(p.d.join("src").join("*"))
        .output()
        .unwrap();
    assert!(fatto.status.success(), "{}{}", String::from_utf8_lossy(&fatto.stdout), String::from_utf8_lossy(&fatto.stderr));
    // 7-Zip nascosto: una Program Files finta con dentro solo WinRAR\UnRAR.exe
    let pf = p.t.join("pf");
    fs::create_dir_all(pf.join("WinRAR")).unwrap();
    fs::copy(cartella.join("UnRAR.exe"), pf.join("WinRAR").join("UnRAR.exe")).unwrap();
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    p.ambiente("ProgramFiles", Some(pf.to_str().unwrap()));
    p.ambiente("ProgramFiles(x86)", None);
    p.ambiente("ProgramW6432", None);
    assert!(sette_zip().is_none() && unrar().is_some());
    assert_eq!(controlla(&rar).unwrap(), Info { tipo: Tipo::Sette, file: 2, byte: 9 });
    let (dove, n) = estrai(&rar, None).unwrap();
    assert_eq!(n, 2);
    assert_eq!(fs::read_to_string(dove.join("sotto").join("è b.txt")).unwrap(), "xyz12");
}

#[test]
fn tar_con_collegamento_fisico_estrae_la_copia() {
    let p = Prova::nuova();
    let dati = fai_tar(&[
        ("a.txt", b"contenuto", tar::EntryType::Regular, ""),
        ("b.txt", b"", tar::EntryType::Link, "a.txt"),
    ]);
    let t = p.file_byte("fisico.tar", &dati);
    let (c, n) = estrai(&t, None).unwrap();
    assert_eq!(n, 2);
    assert_eq!(std::fs::read(c.join("b.txt")).unwrap(), b"contenuto");
}
