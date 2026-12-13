// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::sync::Mutex;

use super::*;
use crate::prova::Prova;

const NESSUNA: &[&str] = &[];

fn contenuto(d: &Path) -> Vec<Gruppo> {
    per_contenuto(d, true, NESSUNA, Criterio::PiuVecchio, None, None)
}

fn nome_semplice(d: &Path, criterio: Criterio) -> Vec<Gruppo> {
    per_nome(d, false, NESSUNA, criterio, None, None, Compressa::Originale)
}

fn togli_tutti(g: &[Gruppo]) -> (usize, Vec<String>) {
    togli(g, &HashSet::new(), None, None)
}

fn nomi_di(el: &[PathBuf]) -> Vec<String> {
    let mut n: Vec<String> = el.iter().map(|p| crate::base::nome(p)).collect();
    n.sort();
    n
}

// tests/test_core.py::TestDuplicati
#[test]
fn test_contenuto() {
    let p = Prova::nuova();
    p.file("a.txt", "uguale");
    p.file("sub/b.txt", "uguale");
    p.file("c.txt", "diverso");
    let g = contenuto(&p.d);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].elementi.len(), 2);
    let tieni = g[0].tieni.clone();
    assert_eq!(togli_tutti(&g), (1, vec![]));
    assert!(tieni.exists());
}

#[test]
fn togli_per_sempre_cancella_senza_cestino_e_tiene_il_file_da_tenere() {
    let p = Prova::nuova();
    p.file("a.txt", "uguale");
    p.file("sub/b.txt", "uguale");
    p.file("sub/c.txt", "uguale");
    let g = contenuto(&p.d);
    let tieni = g[0].tieni.clone();
    let (fatti, errori) = togli_con(&g, &HashSet::new(), None, None, true);
    assert_eq!((fatti, errori.len()), (2, 0));
    assert!(tieni.exists());
    assert_eq!(p.nomi(None).len(), 1);
}

#[test]
fn test_stessa_dimensione_contenuto_diverso_non_doppione() {
    let p = Prova::nuova();
    p.file("a.txt", "AAAA");
    p.file("b.txt", "BBBB");
    assert!(contenuto(&p.d).is_empty());
}

#[test]
fn test_nome_e_esclusi() {
    let p = Prova::nuova();
    p.file("libro.pdf", "123456");
    p.file("libro (1).pdf", "123456"); // copia identica: un file diverso non si toglie mai
    p.file("libro_compressed.pdf", "12");
    let g = per_nome(&p.d, true, NESSUNA, Criterio::PiuPiccolo, None, None, Compressa::Compressa);
    assert_eq!(crate::base::nome(&g[0].tieni), "libro_compressed.pdf");
    let esclusi: HashSet<PathBuf> = [p.d.join("libro.pdf")].into_iter().collect();
    let (n, _) = togli(&g, &esclusi, None, None);
    assert_eq!(n, 1);
    assert_eq!(p.nomi(None), ["libro.pdf", "libro_compressed.pdf"]);
}

#[test]
fn test_cartelle() {
    let p = Prova::nuova();
    p.file("p1/Album/1.mp3", "aa");
    p.file("p2/Album/1.mp3", "aa");
    p.file("p1/Altro/1.mp3", "aa");
    p.file("p2/Altro/1.mp3", "aaaa");
    let g = cartelle_doppie(&p.d.join("p1"), &p.d.join("p2"), true, None, None).unwrap();
    assert_eq!(g.iter().map(|x| x.chiave.as_str()).collect::<Vec<_>>(), ["Album"]);
    togli_tutti(&g);
    assert!(p.d.join("p1/Album").exists());
    assert!(!p.d.join("p2/Album").exists());
}

// tests/test_correzioni.py::TestDuplicatiNome
#[test]
fn test_anni_e_numeri_senza_originale_non_sono_copie() {
    let p = Prova::nuova();
    p.file("Dune (1984).mkv", "a");
    p.file("Dune (2021).mkv", "a");
    p.file("Foto (1).jpg", "b");
    p.file("Foto (2).jpg", "b");
    assert!(nome_semplice(&p.d, Criterio::PiuPiccolo).is_empty());
}

#[test]
fn test_copia_diversa_non_spuntata() {
    let p = Prova::nuova();
    p.file("x.pdf", "uguale");
    p.file("x (1).pdf", "uguale");
    p.file("x (2).pdf", "diverso!");
    p.file("x_compressed.pdf", "c");
    let g = nome_semplice(&p.d, Criterio::PiuPiccolo);
    assert_eq!(g.len(), 1);
    assert_eq!(nomi_di(&g[0].diversi.iter().cloned().collect::<Vec<_>>()), ["x (2).pdf"]);
}

#[test]
fn test_cartelle_stessi_nomi_e_pesi_contenuto_diverso() {
    let p = Prova::nuova();
    p.file("p1/Album/1.mp3", "ab");
    p.file("p2/Album/1.mp3", "ba");
    assert!(cartelle_doppie(&p.d.join("p1"), &p.d.join("p2"), true, None, None).unwrap().is_empty());
}

#[test]
fn test_ricontrollo_prima_del_cestino() {
    let p = Prova::nuova();
    let a = p.file("a.txt", "stesso");
    let b = p.file("b.txt", "stesso");
    let g = contenuto(&p.d);
    let doppio = if g[0].tieni == a { b } else { a };
    fs::write(&doppio, "cambia").unwrap(); // cambiato dopo l'anteprima
    let (n, err) = togli_tutti(&g);
    assert_eq!(n, 0);
    assert!(doppio.exists());
    assert!(err[0].contains("cambiato"), "{err:?}");
}

#[test]
fn test_tieni_sparito_niente_cestino() {
    let p = Prova::nuova();
    p.file("a.txt", "stesso");
    p.file("b.txt", "stesso");
    let g = contenuto(&p.d);
    fs::remove_file(&g[0].tieni).unwrap();
    let (n, _) = togli_tutti(&g);
    assert_eq!(n, 0);
    assert_eq!(p.nomi(None).len(), 1);
}

// tests/test_debug_052.py::Altri e Revisione3, Compressa
#[test]
fn test_per_nome_non_tiene_un_file_diverso() {
    let p = Prova::nuova();
    p.file_byte("x.pdf", &[b'o'; 100_000]);
    p.file_byte("x (1).pdf", &[b'd'; 10_000]);
    let g = nome_semplice(&p.d, Criterio::PiuPiccolo);
    assert_eq!(g[0].tieni, p.d.join("x.pdf"));
    assert!(g[0].diversi.contains(&p.d.join("x (1).pdf")));
}

#[test]
fn test_file_sparito_dopo_il_confronto() {
    let p = Prova::nuova();
    for n in ["a", "b"] {
        p.file_byte(n, &[b'z'; 200_000]);
    }
    let a = p.d.join("a");
    let vista: ImprontaVista = Arc::new(move |q: &Path, inizio: bool| {
        if !inizio && crate::base::nome(q) == "b" {
            let _ = fs::remove_file(&a);
        }
    });
    p.innesta("duplicati.impronta", vista);
    let g = per_contenuto(&p.d, false, NESSUNA, Criterio::PiuVecchio, None, None);
    assert!(g.is_empty()); // nessun crash, gruppo con un file solo non proposto
}

#[test]
fn test_diverso_mai_tenuto_anche_scelto_a_mano_no() {
    let p = Prova::nuova();
    p.file_byte("x.pdf", &[b'o'; 50_000]);
    p.file_byte("x (1).pdf", &[b'd'; 2000]);
    let mut g = nome_semplice(&p.d, Criterio::PiuPiccolo);
    assert_eq!(crate::base::nome(&g[0].tieni), "x.pdf");
    g[0].tieni = p.d.join("x (1).pdf"); // come se la finestra lo permettesse
    togli_tutti(&g);
    assert_eq!(p.nomi(None), ["x (1).pdf", "x.pdf"]);
}

#[test]
fn test_nome_ricontrolla_il_contenuto() {
    let p = Prova::nuova();
    p.file_byte("x.pdf", &[b'o'; 5000]);
    p.file_byte("x (1).pdf", &[b'o'; 5000]);
    let g = nome_semplice(&p.d, Criterio::PiuVecchio);
    p.file_byte("x (1).pdf", &[b'n'; 5000]); // stessa dimensione, contenuto nuovo
    let (fatti, errori) = togli_tutti(&g);
    assert_eq!((fatti, errori.len()), (0, 1));
    assert_eq!(p.nomi(None).len(), 2);
}

#[test]
fn test_scelta_fra_originale_e_compressa() {
    let p = Prova::nuova();
    p.file_byte("x.pdf", &[b'o'; 50_000]);
    p.file_byte("x_compressed.pdf", &[b'c'; 2000]);
    let g = nome_semplice(&p.d, Criterio::PiuPiccolo); // predefinito: originale
    assert_eq!(crate::base::nome(&g[0].tieni), "x.pdf");
    assert_eq!(nomi_di(&g[0].da_togliere()), ["x_compressed.pdf"]);
    let g = per_nome(&p.d, false, NESSUNA, Criterio::PiuGrande, None, None, Compressa::Compressa);
    assert_eq!(crate::base::nome(&g[0].tieni), "x_compressed.pdf");
    assert_eq!(togli_tutti(&g), (1, vec![]));
    assert_eq!(p.nomi(None), ["x_compressed.pdf"]);
}

#[test]
fn test_mai_doppione_di_se_stesso() {
    let p = Prova::nuova();
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    fs::write(fuori.join("x.mkv"), "contenuto").unwrap();
    p.file("A/x.pdf", "pdf");
    let l1 = p.d.join("verso_fuori");
    let l2 = p.d.join("A").join("ciclo");
    if !crate::prova::giunzione(&l1, &fuori) || !crate::prova::giunzione(&l2, &p.d) {
        return; // qui non si possono creare collegamenti
    }
    let g = contenuto(&p.d);
    crate::prova::togli_giunzione(&l1);
    crate::prova::togli_giunzione(&l2);
    assert!(g.is_empty());
}

// tests/test_mac.py::TestFileDiSistema
#[test]
fn test_ds_store_mai_doppione() {
    let p = Prova::nuova();
    for c in ["a", "b"] {
        p.file(&format!("{c}/.DS_Store"), "uguale");
        p.file(&format!("{c}/._foto.jpg"), "uguale");
    }
    assert!(contenuto(&p.d).is_empty());
}

// tests/test_confronti_spazio.py::TestFraCartelle
fn due(p: &Prova) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    p.file("A/x.txt", "stesso");
    p.file("A/x2.txt", "stesso"); // doppione dentro A: non si tocca
    p.file("A/solo.txt", "soloA");
    let b1 = p.file("B/y.txt", "stesso");
    let b2 = p.file("B/sub/z.txt", "stesso");
    p.file("B/diverso.txt", "altro!");
    p.file("B/stesso_peso.txt", "STESSO"); // stessa dimensione, contenuto diverso
    (p.d.join("A"), p.d.join("B"), b1, b2)
}

fn fra(a: &Path, b: &Path) -> Esito<Vec<Gruppo>> {
    fra_cartelle(a, b, true, NESSUNA, None, None)
}

#[test]
fn test_propone_solo_la_seconda() {
    let p = Prova::nuova();
    let (a, b, b1, b2) = due(&p);
    let g = fra(&a, &b).unwrap();
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].tieni.parent(), Some(a.as_path()));
    let mut tolti = g[0].da_togliere();
    tolti.sort();
    let mut attesi = vec![b1.clone(), b2.clone()];
    attesi.sort();
    assert_eq!(tolti, attesi);
    assert_eq!(togli_tutti(&g), (2, vec![]));
    assert_eq!(fs::read_dir(&a).unwrap().count(), 3); // A intatta
    assert!(!b1.exists() && !b2.exists());
    assert!(b.join("diverso.txt").exists() && b.join("stesso_peso.txt").exists());
}

#[test]
fn test_file_grandi_letti_per_intero() {
    let p = Prova::nuova();
    let grande = vec![b'x'; INIZIO as usize + 10];
    let mut altro = grande.clone();
    if let Some(u) = altro.last_mut() {
        *u = b'y'; // stesso inizio e dimensione, fine diversa
    }
    p.file_byte("A/g.bin", &grande);
    p.file_byte("B/g.bin", &grande);
    p.file_byte("B/h.bin", &altro);
    let g = fra(&p.d.join("A"), &p.d.join("B")).unwrap();
    assert_eq!(nomi_di(&g[0].da_togliere()), ["g.bin"]);
}

#[test]
fn test_cartelle_annidate_o_uguali_rifiutate() {
    let p = Prova::nuova();
    p.file("A/x.txt", "");
    assert!(matches!(fra(&p.d.join("A"), &p.d.join("A")), Err(Errore::Valore(_))));
    assert!(matches!(fra(&p.d, &p.d.join("A")), Err(Errore::Valore(_))));
}

#[test]
fn test_ricontrollo_se_cambia_dopo_l_anteprima() {
    let p = Prova::nuova();
    let (a, b, b1, _b2) = due(&p);
    let g = fra(&a, &b).unwrap();
    fs::write(&b1, "modificato!").unwrap();
    let (n, err) = togli_tutti(&g);
    assert_eq!((n, err.len()), (1, 1));
    assert!(b1.exists());
}

// tests/test_duplicati_ferma.py
fn ferma_prova(p: &Prova) {
    let dati: Vec<u8> = (0..3u32 << 20).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    for n in ["a.bin", "b.bin"] {
        p.file_byte(n, &dati);
    }
    for n in ["c.txt", "d.txt"] {
        p.file(n, "piccolo");
    }
    for c in ["p1", "p2"] {
        p.file_byte(&format!("{c}/x/g.bin"), &dati);
    }
}

#[test]
fn test_avanzamento_in_mb() {
    let p = Prova::nuova();
    ferma_prova(&p);
    let visti: Mutex<Vec<(usize, usize, String)>> = Mutex::new(Vec::new());
    let av = |a: usize, b: usize, u: &str| visti.lock().unwrap().push((a, b, u.to_string()));
    let g = per_contenuto(&p.d, false, NESSUNA, Criterio::PiuVecchio, None, Some(&av));
    assert_eq!(g.len(), 2);
    let visti = visti.into_inner().unwrap();
    let mb: Vec<_> = visti.iter().filter(|x| x.2 == "MB").collect();
    assert_eq!(mb.last().map(|x| (x.0, x.1)), Some((6, 6)));
    assert!(mb.len() > 3);
}

#[test]
fn test_piccoli_letti_una_volta() {
    let p = Prova::nuova();
    ferma_prova(&p);
    let interi: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let copia = Arc::clone(&interi);
    let vista: ImprontaVista = Arc::new(move |q: &Path, inizio: bool| {
        if !inizio {
            copia.lock().unwrap().push(crate::base::nome(q));
        }
    });
    p.innesta("duplicati.impronta", vista);
    per_contenuto(&p.d, false, NESSUNA, Criterio::PiuVecchio, None, None);
    let mut n = interi.lock().unwrap().clone();
    n.sort();
    assert_eq!(n, ["a.bin", "b.bin"]);
}

#[test]
fn test_ferma_a_meta_file() {
    let p = Prova::nuova();
    ferma_prova(&p);
    let stop = Ferma::nuovo();
    let visti: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let av = |_: usize, _: usize, u: &str| {
        visti.lock().unwrap().push(u.to_string());
        if u == "MB" {
            stop.ferma();
        }
    };
    let g = per_contenuto(&p.d, false, NESSUNA, Criterio::PiuVecchio, Some(&stop), Some(&av));
    // il grande non confrontato
    assert_eq!(g.iter().map(|x| crate::base::suffisso(&x.elementi[0])).collect::<Vec<_>>(), [".txt"]);
    assert_eq!(visti.into_inner().unwrap().iter().filter(|u| *u == "MB").count(), 1); // fermo al primo blocco
}

#[test]
fn test_cartelle_e_nomi_si_fermano() {
    let p = Prova::nuova();
    ferma_prova(&p);
    let stop = Ferma::nuovo();
    stop.ferma();
    assert!(matches!(impronta(&p.d.join("a.bin"), false, Some(&stop), None), Err(Lettura::Fermato)));
    assert!(cartelle_doppie(&p.d.join("p1"), &p.d.join("p2"), true, Some(&stop), None).unwrap().is_empty());
    p.file_byte("a (1).bin", &fs::read(p.d.join("a.bin")).unwrap());
    assert!(per_nome(&p.d, false, NESSUNA, Criterio::PiuPiccolo, Some(&stop), None, Compressa::Originale).is_empty());
}

#[test]
fn test_ferma_durante_il_ricontrollo_non_cestina() {
    let p = Prova::nuova();
    ferma_prova(&p);
    let g = per_contenuto(&p.d, false, NESSUNA, Criterio::PiuVecchio, None, None);
    let stop = Ferma::nuovo();
    let premi = stop.clone();
    let visto: RicontrolloVisto = Arc::new(move |_: &Path| premi.ferma());
    p.innesta("duplicati.ricontrollo", visto);
    let (fatti, errori) = togli(&g, &HashSet::new(), Some(&stop), None);
    assert_eq!((fatti, errori), (0, vec![]));
    assert_eq!(p.nomi(None).len(), 4);
}

#[test]
fn test_nome_copia_e_compresso() {
    assert!(compresso(Path::new("x_COMPRESSED.pdf")));
    assert!(!compresso(Path::new("x (1).pdf")));
    assert_eq!(parti_nome("Dune (1984).mkv").map(|x| (x.0, x.1)), Some(("Dune (1984)".to_string(), false)));
    assert_eq!(parti_nome("a (12).b.txt").map(|x| (x.0, x.3)), Some(("a (12).b".to_string(), ".txt".to_string())));
}

// file solo cloud: mai letti per l'impronta, quindi mai doppioni; contati
#[test]
fn solo_cloud_non_si_legge_e_si_conta() {
    let p = Prova::nuova();
    p.file("a/x.bin", "stesso contenuto");
    let nube = p.file("b/x.bin", "stesso contenuto");
    p.file("c/x.bin", "stesso contenuto");
    p.innesta("nuvola.solo_cloud", vec![nube.clone()]);
    let letti = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let l = letti.clone();
    let vista: ImprontaVista = Arc::new(move |q: &Path, _inizio: bool| l.lock().unwrap().push(q.to_path_buf()));
    p.innesta("duplicati.impronta", vista);
    crate::nuvola::azzera_saltati();
    let g = contenuto(&p.d);
    assert_eq!(g.len(), 1);
    assert!(!g[0].elementi.contains(&nube));
    assert_eq!(g[0].elementi.len(), 2);
    assert!(!letti.lock().unwrap().contains(&nube));
    assert_eq!(crate::nuvola::saltati(), 1);
    // per nome: il file solo cloud non si legge, quindi non e' mai «uguale»: non si propone di toglierlo
    crate::nuvola::azzera_saltati();
    p.file("b/x (1).bin", "stesso contenuto");
    p.innesta("nuvola.solo_cloud", vec![p.d.join("b/x (1).bin")]);
    let g = per_nome(&p.d.join("b"), false, NESSUNA, Criterio::PiuVecchio, None, None, Compressa::Originale);
    assert_eq!(g.len(), 1);
    assert!(g[0].diversi.contains(&p.d.join("b/x (1).bin")));
    assert!(crate::nuvola::saltati() >= 1);
    // impostazione spenta: si legge e il file solo cloud e' un doppione come gli altri
    p.togli_innesto("duplicati.impronta");
    p.innesta("nuvola.solo_cloud", vec![nube.clone()]);
    p.innesta("nuvola.saltare", false);
    let g = contenuto(&p.d);
    assert_eq!(g[0].elementi.len(), 4);
    assert!(g[0].elementi.contains(&nube));
}

#[test]
fn compressa_di_un_altra_cartella_non_si_tocca() {
    let p = Prova::nuova();
    p.file("a/report.pdf", "documento lungo di a");
    p.file("b/report_compressed.pdf", "altro");
    let g = per_nome(&p.d, true, NESSUNA, Criterio::PiuGrande, None, None, Compressa::Compressa);
    let (tolti, _) = togli_tutti(&g);
    assert_eq!(tolti, 0);
}

// due originali diversi e due compresse: non si sa quale compressa viene da quale originale.
// Tenere una compressa sola cestinerebbe un documento intero: si tiene un originale.
#[test]
fn compresse_di_originali_diversi_non_fanno_perdere_un_documento() {
    let p = Prova::nuova();
    p.file_byte("x.pdf", &[b'a'; 50_000]);
    p.file_byte("x (1).pdf", &[b'b'; 40_000]);
    p.file_byte("x_compressed.pdf", &[b'c'; 2000]);
    p.file_byte("x (1)_compressed.pdf", &[b'd'; 1000]);
    let g = per_nome(&p.d, false, NESSUNA, Criterio::PiuPiccolo, None, None, Compressa::Compressa);
    assert_eq!(g.len(), 1);
    assert!(!compresso(&g[0].tieni), "{:?}", g[0].tieni);
    let _ = togli_tutti(&g);
    let rimasti = p.nomi(None);
    assert!(rimasti.contains(&"x.pdf".to_string()) && rimasti.contains(&"x (1).pdf".to_string()), "{rimasti:?}");
}
