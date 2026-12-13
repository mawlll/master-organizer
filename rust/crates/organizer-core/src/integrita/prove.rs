// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::io::{Cursor, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lopdf::{Document, Object, dictionary};
use zip::write::SimpleFileOptions;

use super::*;
use crate::prova::Prova;

pub(crate) fn pdf_bytes() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pagine = doc.new_object_id();
    let pagina = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pagine,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
    });
    doc.objects.insert(
        pagine,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![pagina.into()], "Count" => 1 }),
    );
    let radice = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pagine });
    doc.trailer.set("Root", radice);
    let mut dati = Vec::new();
    doc.save_to(&mut dati).unwrap();
    dati
}

fn zip_con(voci: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (nome, dati, compresso) in voci {
        let metodo = if *compresso { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        z.start_file(*nome, SimpleFileOptions::default().compression_method(metodo)).unwrap();
        z.write_all(dati).unwrap();
    }
    z.finish().unwrap().into_inner()
}

pub(crate) fn epub_bytes(extra: &[u8]) -> Vec<u8> {
    let mut testo = b"ciao".repeat(50);
    testo.extend_from_slice(extra);
    zip_con(&[
        ("mimetype", b"application/epub+zip", false),
        ("META-INF/container.xml", b"<container/>", true),
        ("testo.xhtml", &testo, true),
    ])
}

fn cbz_bytes(con_immagini: bool) -> Vec<u8> {
    zip_con(&[(if con_immagini { "001.jpg" } else { "nota.txt" }, &[b'x'; 40], true)])
}

pub(crate) fn mobi_bytes(troncato: bool) -> Vec<u8> {
    let mut testa = vec![0u8; 78];
    testa[..5].copy_from_slice(b"Libro");
    testa[60..68].copy_from_slice(b"BOOKMOBI");
    testa[76..78].copy_from_slice(&2u16.to_be_bytes());
    let mut dati = testa;
    dati.extend_from_slice(&100u32.to_be_bytes());
    dati.extend_from_slice(&[0; 4]);
    dati.extend_from_slice(&150u32.to_be_bytes());
    dati.extend_from_slice(&[0; 4]);
    dati.extend_from_slice(b"\0\0");
    dati.extend_from_slice(&[b'a'; 50]);
    dati.extend_from_slice(&[b'b'; 50]); // 78 + 16 + 2 + 100 = 196
    if troncato {
        dati.truncate(120);
    }
    dati
}

fn jpeg_bytes() -> Vec<u8> {
    let im = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 30, 30]));
    let mut b = Cursor::new(Vec::new());
    im.write_to(&mut b, image::ImageFormat::Jpeg).unwrap();
    b.into_inner()
}

fn png_bytes() -> Vec<u8> {
    let im = image::RgbImage::from_pixel(32, 32, image::Rgb([10, 120, 30]));
    let mut b = Cursor::new(Vec::new());
    im.write_to(&mut b, image::ImageFormat::Png).unwrap();
    b.into_inner()
}

fn scrivi(p: &Prova, rel: &str, dati: &[u8]) -> PathBuf {
    p.file_byte(rel, dati)
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_file_buoni() {
    let p = Prova::nuova();
    let casi: [(&str, Vec<u8>); 6] = [
        ("a.pdf", pdf_bytes()),
        ("a.epub", epub_bytes(b"")),
        ("a.cbz", cbz_bytes(true)),
        ("a.mobi", mobi_bytes(false)),
        ("a.jpg", jpeg_bytes()),
        ("a.png", png_bytes()),
    ];
    for (rel, dati) in casi {
        let f = scrivi(&p, rel, &dati);
        assert_eq!(controlla(&f, false), None, "{rel}");
        assert_eq!(controlla(&f, true), None, "{rel} a fondo");
    }
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_file_rotti() {
    let p = Prova::nuova();
    let png = png_bytes();
    let casi: Vec<(&str, Vec<u8>)> = vec![
        ("v.pdf", Vec::new()),
        ("t.pdf", pdf_bytes()[..200].to_vec()),
        ("no.pdf", b"niente ".repeat(100)),
        ("t.epub", epub_bytes(b"")[..150].to_vec()),
        ("t.cbz", cbz_bytes(true)[..30].to_vec()),
        ("senza.cbz", cbz_bytes(false)),
        ("t.mobi", mobi_bytes(true)),
        ("no.mobi", vec![b'x'; 200]),
        ("t.jpg", {
            let j = jpeg_bytes();
            j[..j.len() - 30].to_vec()
        }),
        ("t.png", png[..png.len() / 2].to_vec()),
    ];
    for (rel, dati) in casi {
        let f = scrivi(&p, rel, &dati);
        assert!(controlla(&f, false).is_some(), "{rel}");
    }
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_pdf_veloce_non_usa_pypdf_se_l_indice_e_buono() {
    let p = Prova::nuova();
    let buono = pdf_bytes();
    let re = regex::bytes::Regex::new(r"startxref\s+\d+").unwrap();
    let rotto = re.replace_all(&buono, &b"startxref\n99"[..]).into_owned(); // indirizzo nel vuoto
    assert_ne!(rotto, buono);
    let pr = scrivi(&p, "r.pdf", &rotto);
    let pb = scrivi(&p, "b.pdf", &buono);
    let conta = Arc::new(AtomicUsize::new(0));
    p.innesta("integrita.pdf_letto", conta.clone());
    assert_eq!(controlla(&pb, false), None);
    assert_eq!(conta.load(Ordering::SeqCst), 0); // buono: solo testa e coda
    let _ = controlla(&pr, false); // sospetto: confermato leggendo tutto
    assert_eq!(conta.load(Ordering::SeqCst), 1);
}

// nuovo: un PDF con l'indice nel vuoto che si riapre solo ricostruendo tutto è rotto, e il motivo
// parla dell'indice (in Python pypdf falliva)
#[test]
fn test_pdf_indice_nel_vuoto_e_rotto() {
    let p = Prova::nuova();
    let re = regex::bytes::Regex::new(r"startxref\s+\d+").unwrap();
    let rotto = re.replace_all(&pdf_bytes(), &b"startxref\n99"[..]).into_owned();
    let m = controlla(&scrivi(&p, "r.pdf", &rotto), false);
    assert!(m.as_deref().is_some_and(|m| m.contains("indice")), "{m:?}");
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_pdf_con_dati_dopo_la_fine_ma_leggibile_non_e_rotto() {
    let p = Prova::nuova();
    let mut dati = pdf_bytes();
    dati.extend_from_slice(&[0u8; 5000]);
    assert_eq!(controlla(&scrivi(&p, "junk.pdf", &dati), false), None);
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_casi_della_revisione_non_sono_rotti() {
    let p = Prova::nuova();
    let mut moto = jpeg_bytes();
    moto.extend_from_slice(&b"MOTIONPHOTO".repeat(20));
    assert_eq!(controlla(&scrivi(&p, "moto.jpg", &moto), false), None);
    assert_eq!(controlla(&scrivi(&p, "app.prc", &[b'x'; 200]), false), None);
    let vuoto = zip_con(&[]);
    assert_eq!(controlla(&scrivi(&p, "vuoto.zip", &vuoto), false), None);
    assert!(controlla(&scrivi(&p, "vuoto.cbz", &vuoto), false).is_some());
    let j = jpeg_bytes();
    assert!(controlla(&scrivi(&p, "t2.jpg", &j[..j.len() - 30]), false).is_some());
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_sconosciuto_e_cifrato_non_sono_rotti() {
    let p = Prova::nuova();
    assert_eq!(controlla(&scrivi(&p, "a.txt", b"qualunque"), false), None);
    let mut kfx = b"CONT".to_vec();
    kfx.extend_from_slice(&[0; 100]);
    assert_eq!(controlla(&scrivi(&p, "kfx.azw", &kfx), false), None);
}

// nuovo: un'immagine con un'estensione sbagliata ma leggibile non è rotta
#[test]
fn test_immagine_col_nome_sbagliato_non_e_rotta() {
    let p = Prova::nuova();
    assert_eq!(controlla(&scrivi(&p, "foto.jpg", &png_bytes()), true), None);
    let m = controlla(&scrivi(&p, "testo.png", &[b'z'; 300]), false);
    assert!(m.as_deref().is_some_and(|m| m.contains("UnidentifiedImageError") || m.contains("troncata")), "{m:?}");
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_a_fondo_trova_dati_rovinati() {
    let p = Prova::nuova();
    let mut dati = epub_bytes(&[b'x'; 400]);
    let nome = b"testo.xhtml";
    let i = dati.windows(nome.len()).position(|w| w == nome).unwrap(); // nome nell'intestazione locale
    let extra = u16::from_le_bytes([dati[i - 2], dati[i - 1]]) as usize;
    let pos = i + nome.len() + extra; // primo byte dei dati compressi
    dati[pos + 3] ^= 0xFF;
    let f = scrivi(&p, "r.epub", &dati);
    assert_eq!(controlla(&f, false), None); // veloce: l'indice è a posto
    assert!(controlla(&f, true).is_some());
}

// nuovo: un byte cambiato in una voce NON compressa lo scopre solo il CRC
#[test]
fn test_a_fondo_crc_sbagliato_dice_il_nome() {
    let p = Prova::nuova();
    let mut dati = zip_con(&[("dentro.txt", &[b'q'; 300], false)]);
    let nome = b"dentro.txt";
    let i = dati.windows(nome.len()).position(|w| w == nome).unwrap();
    let extra = u16::from_le_bytes([dati[i - 2], dati[i - 1]]) as usize;
    dati[i + nome.len() + extra + 10] = b'Q';
    let f = scrivi(&p, "a.zip", &dati);
    assert_eq!(controlla(&f, false), None);
    assert_eq!(controlla(&f, true), Some("dati rovinati in «dentro.txt»".to_string()));
}

// tests/test_integrita_ebook.py::TestIntegrita
#[test]
fn test_cartella_solo_rotti_e_ordinati() {
    let p = Prova::nuova();
    scrivi(&p, "ok.pdf", &pdf_bytes());
    scrivi(&p, "z/b.epub", &epub_bytes(b"")[..100]);
    scrivi(&p, "a.cbz", &cbz_bytes(true)[..20]);
    scrivi(&p, "nota.txt", b"x");
    let nomi = |r: Vec<(PathBuf, String)>| -> Vec<String> {
        r.into_iter().map(|(f, _)| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
    };
    assert_eq!(nomi(controlla_tutti::<&str>(&p.d, true, &[], false, None, None)), ["a.cbz", "b.epub"]);
    assert_eq!(nomi(controlla_tutti(&p.d, true, &["epub"], false, None, None)), ["b.epub"]);
    assert_eq!(nomi(controlla_tutti::<&str>(&p.d, false, &[], false, None, None)), ["a.cbz"]);
    assert!(controlla_tutti(&p.d, true, &[".txt"], false, None, None).is_empty()); // restringe, non allarga
}

// nuovo: fermare a metà e l'avanzamento
#[test]
fn test_fermare_e_avanzamento() {
    let p = Prova::nuova();
    scrivi(&p, "a.cbz", &cbz_bytes(true)[..20]);
    scrivi(&p, "b.cbz", &cbz_bytes(true)[..20]);
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(controlla_tutti::<&str>(&p.d, true, &[], false, Some(&ferma), None).is_empty());
    let passi = std::sync::Mutex::new(Vec::new());
    let av = |i: usize, n: usize| passi.lock().unwrap().push((i, n));
    assert_eq!(controlla_tutti::<&str>(&p.d, true, &[], false, None, Some(&av)).len(), 2);
    assert_eq!(*passi.lock().unwrap(), [(1, 2), (2, 2)]);
}

// tests/test_debug_091.py::test_integrita_file_bloccato_non_e_rotto
#[test]
fn test_integrita_file_bloccato_non_e_rotto() {
    let p = Prova::nuova();
    p.innesta("integrita.apertura", io::ErrorKind::PermissionDenied);
    for nome in ["a.png", "b.zip", "c.pdf", "d.mobi"] {
        let f = p.file(nome, "dati");
        assert_eq!(controlla(&f, false), None, "{nome}");
    }
}

// tests/test_revisione_d.py::TestEbook::test_illeggibile
#[test]
fn test_illeggibile() {
    let p = Prova::nuova();
    let f = p.file("a.txt", "x");
    assert!(!illeggibile(&f));
    assert!(illeggibile(&p.d.join("non_esiste.txt")));
    let finto: IlleggibileFinto = Arc::new(|q: &Path| q.ends_with("a.txt"));
    p.innesta("integrita.illeggibile", finto);
    assert!(illeggibile(&f));
}

// nuovo: i motivi si traducono
#[test]
fn test_motivo_tradotto() {
    let p = Prova::nuova();
    p.lingua("en");
    let m = controlla(&p.file("v.pdf", ""), false).unwrap();
    assert_ne!(m, "file vuoto");
}

// file solo cloud: non si apre (lo scaricherebbe), quindi NON e' rotto; si conta
#[test]
fn solo_cloud_non_si_controlla_e_si_conta() {
    let p = Prova::nuova();
    let vuoto = p.file("v.pdf", ""); // rotto: file vuoto
    let sano = p.file("s.pdf", "");
    assert_eq!(controlla_tutti(&p.d, true, &[] as &[&str], false, None, None).len(), 2);
    p.innesta("nuvola.solo_cloud", vec![vuoto.clone()]);
    crate::nuvola::azzera_saltati();
    let rotti = controlla_tutti(&p.d, true, &[] as &[&str], false, None, None);
    assert_eq!(rotti.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>(), vec![sano.clone()]);
    assert_eq!(crate::nuvola::saltati(), 1);
    assert!(controlla(&vuoto, false).is_none());
    assert!(illeggibile(&vuoto)); // chi sceglie la copia da tenere non lo sceglie
    // impostazione spenta: si legge
    p.innesta("nuvola.saltare", false);
    assert_eq!(controlla_tutti(&p.d, true, &[] as &[&str], false, None, None).len(), 2);
}

// estensione sbagliata su un file sano di un formato che qui non si controlla: mai «rotto»
#[test]
fn altro_formato_con_estensione_sbagliata_non_e_rotto() {
    let p = Prova::nuova();
    let mut heic = vec![0, 0, 0, 24];
    heic.extend_from_slice(b"ftypheic");
    heic.extend_from_slice(&[7u8; 200]);
    let mut rar = b"Rar!\x1a\x07\x01\x00".to_vec();
    rar.extend_from_slice(&[9u8; 200]);
    for (rel, dati) in [("foto.jpg", heic), ("archivio.zip", rar)] {
        let f = p.file_byte(rel, &dati);
        assert_eq!(controlla(&f, false), None, "{rel}");
        assert_eq!(controlla(&f, true), None, "{rel} a fondo");
    }
    // spazzatura vera resta «rotta»
    let f = p.file_byte("rumore.jpg", &[0x55u8; 300]);
    assert!(controlla(&f, false).is_some());
    let f = p.file_byte("rumore.zip", &[0x55u8; 300]);
    assert!(controlla(&f, false).is_some());
}
