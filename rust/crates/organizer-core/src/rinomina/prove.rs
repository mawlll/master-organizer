// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::io::Write;
use std::time::Duration;

use image::ImageEncoder;
use zip::write::SimpleFileOptions;

use super::*;
use crate::exif::{EXIF, Tiff, Voce as VoceExif};
use crate::prova::Prova;
use crate::sicuro::annulla_registro;

const TUTTE: &[&str] = &[];

fn rin(p: &Prova, r: &Regole) -> Vec<Voce> {
    anteprima(&elenca(&p.d, false, TUTTE, "nome"), r, None, None).unwrap()
}

fn regole(f: impl FnOnce(&mut Regole)) -> Regole {
    let mut r = Regole::default();
    f(&mut r);
    r
}

fn nuovi(voci: &[Voce]) -> Vec<String> {
    voci.iter().map(|v| v.nuovo.clone()).collect()
}

fn esegui_tutte(voci: &[Voce]) -> (usize, Option<PathBuf>) {
    esegui(voci, None, None).unwrap()
}

// tests/test_core.py::TestRinomina
#[test]
fn test_base_e_annulla() {
    let p = Prova::nuova();
    for n in ["Foto_uno.JPG", "Foto_due.JPG"] {
        p.file(n, "");
    }
    let r = regole(|r| {
        r.trova = "foto_".into();
        r.caso = "iniziali".into();
        r.estensione = "minuscola".into();
    });
    let voci = rin(&p, &r);
    let mut n = nuovi(&voci);
    n.sort();
    assert_eq!(n, ["Due.jpg", "Uno.jpg"]);
    let (fatti, reg) = esegui_tutte(&voci);
    assert_eq!(fatti, 2);
    assert_eq!(p.nomi(None), ["Due.jpg", "Uno.jpg"]);
    assert_eq!(annulla_registro(&reg.unwrap()).unwrap(), (2, vec![]));
    assert_eq!(p.nomi(None), ["Foto_due.JPG", "Foto_uno.JPG"]);
}

#[test]
fn test_scambio_e_solo_maiuscole() {
    let p = Prova::nuova();
    p.file("a.txt", "A");
    p.file("b.txt", "B");
    let r = regole(|r| {
        r.trova = "^(a|b)$".into();
        r.regex = true;
    });
    let voci = rin(&p, &r); // svuota: errore
    assert!(voci.iter().filter(|v| v.cambia()).all(|v| v.problema.is_some()));
    // scambio a<->b fatto a mano sul piano
    let voci = [Voce::nuova(p.d.join("a.txt"), "b.txt"), Voce::nuova(p.d.join("b.txt"), "a.txt")];
    esegui_tutte(&voci);
    assert_eq!(fs::read_to_string(p.d.join("a.txt")).unwrap(), "B");
    assert_eq!(fs::read_to_string(p.d.join("b.txt")).unwrap(), "A");
    let voci = rin(&p, &regole(|r| r.caso = "maiuscole".into()));
    esegui_tutte(&voci);
    assert_eq!(p.nomi(None), ["A.txt", "B.txt"]);
}

#[test]
fn test_numerazione_regex_e_conflitti() {
    let p = Prova::nuova();
    for n in ["c.txt", "a.txt", "b.txt"] {
        p.file(n, "");
    }
    let voci = rin(
        &p,
        &regole(|r| {
            r.modello = "Cap".into();
            r.numera = "suffisso".into();
            r.numera_cifre = 2;
        }),
    );
    assert_eq!(nuovi(&voci), ["Cap 01.txt", "Cap 02.txt", "Cap 03.txt"]);
    let voci = rin(&p, &regole(|r| r.modello = "uguale".into()));
    assert!(voci.iter().all(|v| v.problema.is_some()));
    p.file("x.txt", "");
    let voci = rin(
        &p,
        &regole(|r| {
            r.trova = "^([a-c])$".into();
            r.sostituisci = "x".into();
            r.regex = true;
        }),
    );
    assert!(voci.iter().filter(|v| v.cambia()).all(|v| v.nuovo.starts_with('x') && v.problema.is_some()));
    let voci = rin(
        &p,
        &regole(|r| {
            r.trova = r"^(\w)$".into();
            r.sostituisci = r"\1_\1".into();
            r.regex = true;
        }),
    );
    assert!(nuovi(&voci).contains(&"a_a.txt".to_string()));
}

fn epub_con_titolo() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default();
    z.start_file("META-INF/container.xml", o).unwrap();
    z.write_all(
        br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#,
    )
    .unwrap();
    z.start_file("c.opf", o).unwrap();
    z.write_all(
        br#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>Il Titolo</dc:title><dc:creator>Un Autore</dc:creator></metadata></package>"#,
    )
    .unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn test_modello_epub_e_campo_mancante() {
    let p = Prova::nuova();
    p.file_byte("libro.epub", &epub_con_titolo());
    p.file("altro.txt", "");
    let voci = rin(&p, &regole(|r| r.modello = "{autore} - {titolo}".into()));
    let per: HashMap<String, &Voce> = voci.iter().map(|v| (nome(&v.vecchio), v)).collect();
    assert_eq!(per["libro.epub"].nuovo, "Un Autore - Il Titolo.epub");
    assert!(per["altro.txt"].problema.as_deref().is_some_and(|x| x.contains("manca")));
}

fn metti_data(f: &Path, secondi: u64) {
    let t = UNIX_EPOCH + Duration::from_secs(secondi);
    fs::File::options().write(true).open(f).unwrap().set_modified(t).unwrap();
}

#[test]
fn test_data_modifica() {
    let p = Prova::nuova();
    let f = p.file("x.txt", "");
    metti_data(&f, 946_684_800 + 12 * 3600); // 2000-01-01 a mezzogiorno
    let voci = rin(&p, &regole(|r| r.modello = "{mdata:%Y} {nome}".into()));
    assert_eq!(voci[0].nuovo, "2000 x.txt");
}

// tests/test_debug_052.py::Altri::test_data_impossibile
#[test]
fn test_data_impossibile() {
    let p = Prova::nuova();
    let f = p.file("vecchio.jpg", "x");
    p.innesta("sicuro.data_impossibile", true);
    assert!(matches!(data_file(&f), Err(Errore::Valore(_))));
    assert!(anteprima(&[f], &regole(|r| r.modello = "{data} {nome}".into()), None, None).is_err());
}

pub(crate) fn jpg_con_data(p: &Prova, nome: &str, data: Option<&str>) -> PathBuf {
    let img = image::RgbImage::from_pixel(16, 16, image::Rgb([20, 90, 200]));
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    if let Some(d) = data {
        let mut testo = d.as_bytes().to_vec();
        testo.push(0);
        let originale =
            VoceExif { tag: crate::exif::DATA_ORIGINALE, tipo: 2, conta: testo.len() as u32, dati: testo, sotto: None };
        let voci = vec![VoceExif { tag: EXIF, tipo: 4, conta: 1, dati: vec![0; 4], sotto: Some(vec![originale]) }];
        enc.set_exif_metadata(Tiff { grande: false, voci }.in_byte()).unwrap();
    }
    enc.write_image(img.as_raw(), 16, 16, image::ExtendedColorType::Rgb8).unwrap();
    p.file_byte(nome, &out)
}

#[test]
fn test_data_di_scatto_prima_della_data_del_file() {
    let p = Prova::nuova();
    let f = jpg_con_data(&p, "foto.jpg", Some("2021:07:15 10:00:00"));
    metti_data(&f, 1_600_000_000);
    assert_eq!(data_scatto(&f).map(|d| d.to_string()), Some("2021-07-15 10:00:00".to_string()));
    let voci = rin(&p, &regole(|r| r.modello = "{data} {nome}".into()));
    assert_eq!(voci[0].nuovo, "2021-07-15 foto.jpg");
}

#[test]
fn test_ordine_naturale_e_sostituzione_python() {
    let p = Prova::nuova();
    for n in ["file10.txt", "file2.txt", "File1.txt"] {
        p.file(n, "");
    }
    let nomi: Vec<String> = elenca(&p.d, false, TUTTE, "nome").iter().map(|x| nome(x)).collect();
    assert_eq!(nomi, ["File1.txt", "file2.txt", "file10.txt"]);
    assert_eq!(sostituzione_python(r"\1-\g<2>$\\").unwrap(), r"${1}-${2}$$\");
    assert!(sostituzione_python(r"\q").is_err());
    assert_eq!(zfill("-5", 3), "-05");
    assert_eq!(caso("ciao MONDO_bello", "iniziali"), "Ciao Mondo_Bello");
}

// file solo cloud: data di scatto e tag non letti (lo scaricherebbero); la data del file si
// vede lo stesso (metadati del disco), contato
#[test]
fn solo_cloud_non_si_legge_e_si_conta() {
    let p = Prova::nuova();
    let nube = jpg_con_data(&p, "nube.jpg", Some("2021:07:15 10:00:00"));
    p.innesta("nuvola.solo_cloud", vec![nube.clone()]);
    crate::nuvola::azzera_saltati();
    assert_eq!(data_scatto(&nube), None);
    assert_eq!(crate::nuvola::saltati(), 1);
    let servono: HashSet<String> = ["data".to_string()].into_iter().collect();
    assert!(metadati(&nube, &servono).unwrap().contains_key("data")); // dalla data del file
    p.innesta("nuvola.saltare", false);
    assert!(data_scatto(&nube).is_some());
}

#[test]
fn catena_con_l_ultimo_occupato_blocca_tutta_la_catena() {
    let p = Prova::nuova();
    let voce = |da: &str, a: &str| Voce { vecchio: p.d.join(da), nuovo: a.to_string(), problema: None, attivo: false };
    for f in ["a.txt", "b.txt", "c.txt"] {
        p.file(f, f);
    }
    let mut voci = [voce("a.txt", "b.txt"), voce("b.txt", "c.txt")];
    segna_conflitti(&mut voci);
    assert!(voci.iter().all(|v| v.problema.is_some()));
}
