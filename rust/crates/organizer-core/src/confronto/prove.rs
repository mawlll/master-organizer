// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use super::*;
use crate::prova::{Prova, giunzione, togli_giunzione};

const NESSUNA: &[&str] = &[];

fn confr(a: &Path, b: &Path) -> Risultato {
    confronta(a, b, NESSUNA, false, None, None).unwrap()
}

fn rel(v: &[Voce]) -> Vec<&str> {
    v.iter().map(|x| x.rel.as_str()).collect()
}

fn leggi(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn tutti_i_file(c: &Path) -> Vec<PathBuf> {
    crate::sicuro::tutti(c, true, None).filter(|p| p.is_file()).collect()
}

// tests/test_confronti_spazio.py::TestConfronto
#[test]
fn test_confronto_per_percorso() {
    let p = Prova::nuova();
    p.file("A/uguale.txt", "1");
    p.file("B/uguale.txt", "1");
    p.file("A/solo_a.txt", "a");
    p.file("B/solo_b.txt", "b");
    p.file("A/d/x.txt", "aaa");
    p.file("B/d/X.txt", "bbb"); // maiuscole: stesso percorso
    let r = confr(&p.d.join("A"), &p.d.join("B"));
    assert_eq!(r.uguali, 1);
    if confonde(&p.d.join("A")) {
        assert_eq!(rel(&r.solo_a), ["solo_a.txt"]);
        assert_eq!(rel(&r.solo_b), ["solo_b.txt"]);
        assert_eq!(r.diversi.iter().map(|x| x.rel.as_str()).collect::<Vec<_>>(), ["d/x.txt"]);
        assert_eq!(r.percentuale, 25.0);
    } else {
        // Linux: x.txt e X.txt sono due file
        assert_eq!(rel(&r.solo_a), ["d/x.txt", "solo_a.txt"]);
        assert_eq!(rel(&r.solo_b), ["d/X.txt", "solo_b.txt"]);
        assert!(r.diversi.is_empty());
        assert_eq!(r.percentuale, 20.0);
    }
}

#[test]
fn test_copia_mancanti_senza_sovrascrivere() {
    let p = Prova::nuova();
    p.file("A/n/uno.txt", "A1");
    p.file("A/due.txt", "A2");
    p.file("B/due.txt", "B2"); // gia' presente e diverso
    let b = p.d.join("B");
    let r = confr(&p.d.join("A"), &b);
    let piano = piano_copia(&r.solo_a, &b).unwrap();
    assert_eq!(piano.iter().map(|(_, d)| relativo(d, &b).unwrap()).collect::<Vec<_>>(), ["n/uno.txt"]);
}

// tests/test_mac.py::TestFileDiSistema
#[test]
fn test_ds_store_non_e_una_differenza() {
    let p = Prova::nuova();
    p.file("a/x.txt", "1");
    p.file("b/x.txt", "1");
    p.file("a/.DS_Store", "finder a");
    p.file("b/Thumbs.db", "esplora b");
    let r = confr(&p.d.join("a"), &p.d.join("b"));
    assert!(r.solo_a.is_empty() && r.solo_b.is_empty() && r.diversi.is_empty());
}

// tests/test_debug_091.py e test_revisione_d.py: maiuscole
#[test]
fn test_confronto_maiuscole_distinte_dove_il_disco_le_distingue() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/Foto.jpg", "uno");
    p.file("B/foto.jpg", "uno");
    p.innesta("confronto.maiuscole_uguali", false);
    let finto: ConfondeFinto = Arc::new(|_: &Path| false);
    p.innesta("confronto.confonde", finto);
    let r = confr(&a, &b);
    assert_eq!((r.solo_a.len(), r.solo_b.len(), r.uguali), (1, 1, 0));
    p.togli_innesto("confronto.maiuscole_uguali");
    p.togli_innesto("confronto.confonde");
    if cfg!(windows) {
        assert_eq!(confr(&a, &b).uguali, 1);
    }
}

#[test]
fn test_disco_che_confonde_le_maiuscole_anche_fuori_da_windows() {
    let p = Prova::nuova();
    p.file("A/Foto.jpg", "uno");
    p.file("B/foto.jpg", "uno");
    p.innesta("confronto.maiuscole_uguali", false);
    let finto: ConfondeFinto = Arc::new(|_: &Path| true);
    p.innesta("confronto.confonde", finto);
    let r = confr(&p.d.join("A"), &p.d.join("B"));
    assert_eq!((r.uguali, r.solo_a.len(), r.solo_b.len()), (1, 0, 0));
}

#[test]
fn test_la_prova_delle_maiuscole_scende_nelle_sottocartelle() {
    let p = Prova::nuova();
    p.file("2024/Foto.jpg", "");
    assert_eq!(confonde(&p.d), p.d.join("2024").join("fOTO.JPG").exists());
    let vuota = p.d.join("vuota");
    fs::create_dir(&vuota).unwrap();
    assert!(!confonde(&vuota));
}

#[test]
fn test_la_prova_delle_maiuscole_guarda_il_disco() {
    let p = Prova::nuova();
    p.file("Nome.txt", "");
    assert_eq!(confonde(&p.d), p.d.join("nOME.TXT").exists());
    assert!(confonde(&p.d.join("non_esiste"))); // non si sa: prudente
}

#[test]
fn test_scambia() {
    assert_eq!(scambia("Foto 2024.JPG"), "fOTO 2024.jpg");
    assert_eq!(scambia("2024"), "2024");
}

// tests/test_revisione_d.py::TestConfronto
#[test]
fn test_file_di_a_non_letto_rende_il_confronto_incompleto() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/bloccato.txt", "uno");
    p.file("B/bloccato.txt", "uno");
    let a2 = a.clone();
    let finto: IlleggibileFinto = Arc::new(move |q: &Path| q.parent() == Some(a2.as_path()));
    p.innesta("confronto.illeggibile", finto);
    let r = confr(&a, &b);
    assert!(r.incompleto);
    assert_eq!(r.illeggibili.len(), 1);
    assert!(matches!(piano_specchio(&r, &b, true), Err(Errore::Valore(_)))); // niente si toglie da B
}

#[test]
fn test_collegamento_in_a_rende_il_confronto_incompleto() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    fs::create_dir_all(&a).unwrap();
    let altrove = p.t.join("altrove");
    fs::create_dir_all(&altrove).unwrap();
    fs::write(altrove.join("x.txt"), "vero").unwrap();
    if !giunzione(&a.join("docs"), &altrove) {
        return; // qui non si possono creare collegamenti
    }
    p.file("B/docs/x.txt", "vero");
    let r = confr(&a, &b);
    togli_giunzione(&a.join("docs"));
    assert!(r.incompleto);
    assert!(matches!(piano_specchio(&r, &b, true), Err(Errore::Valore(_))));
}

#[test]
fn test_la_copia_dello_specchio_non_esce_da_b() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/sub/nuovo.txt", "da copiare");
    fs::create_dir_all(&b).unwrap();
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    if !giunzione(&b.join("sub"), &fuori) {
        return;
    }
    let r = confr(&a, &b);
    let azioni = piano_specchio(&r, &b, false).unwrap();
    assert_eq!(azioni.iter().map(Azione::nome).collect::<Vec<_>>(), ["copia"]);
    let s = esegui_specchio(&azioni, None, None, Some(&b));
    assert_eq!((s.copiati, s.errori.len()), (0, 1));
    assert_eq!(fs::read_dir(&fuori).unwrap().count(), 0);
    // senza la cartella B la copia non parte nemmeno
    let s = esegui_specchio(&azioni, None, None, None);
    assert_eq!((s.copiati, s.errori.len()), (0, 1));
    togli_giunzione(&b.join("sub"));
}

#[test]
fn test_copia_dei_mancanti_non_esce_dalla_cartella() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/sub/nuovo.txt", "da copiare");
    fs::create_dir_all(&b).unwrap();
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    if !giunzione(&b.join("sub"), &fuori) {
        return;
    }
    let r = confr(&a, &b);
    let esito = piano_copia(&r.solo_a, &b);
    togli_giunzione(&b.join("sub"));
    assert!(matches!(esito, Err(Errore::Io(_))));
}

// tests/test_nuove_010.py::TestSpecchio
fn specchio(p: &Prova) -> (PathBuf, PathBuf) {
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/uguale.txt", "stesso");
    p.file("B/uguale.txt", "stesso");
    p.file("A/sub/nuovo.txt", "nuovo");
    fs::create_dir_all(b.join("sub")).unwrap();
    p.file("A/cambiato.txt", "versione di A");
    p.file("B/cambiato.txt", "B vecchia");
    p.file("B/extra.txt", "solo in B");
    (a, b)
}

#[test]
fn test_senza_togli_extra_b_tiene_i_suoi() {
    let p = Prova::nuova();
    let (a, b) = specchio(&p);
    let r = confr(&a, &b);
    assert!(!r.incompleto);
    let azioni = piano_specchio(&r, &b, false).unwrap();
    let mut nomi: Vec<_> = azioni.iter().map(Azione::nome).collect();
    nomi.sort();
    assert_eq!(nomi, ["aggiorna", "copia"]);
    let s = esegui_specchio(&azioni, None, None, Some(&b));
    assert_eq!(s, Specchio { copiati: 1, aggiornati: 1, tolti: 0, errori: vec![] });
    assert_eq!(leggi(&b.join("sub/nuovo.txt")), "nuovo");
    assert_eq!(leggi(&b.join("cambiato.txt")), "versione di A");
    assert!(b.join("extra.txt").exists());
    assert_eq!(leggi(&a.join("cambiato.txt")), "versione di A"); // A mai toccata
    assert!(tutti_i_file(&b).iter().all(|f| !crate::base::nome(f).starts_with(".orgtmp_")));
    // la versione vecchia di B e' nel Cestino, con un registro per rimetterla
    let vecchie: Vec<String> =
        tutti_i_file(&p.cestino).iter().filter(|f| crate::base::nome(f) == "cambiato.txt").map(|f| leggi(f)).collect();
    assert_eq!(vecchie, ["B vecchia"]);
    let registri = crate::sicuro::elenco_registri();
    assert_eq!(registri.iter().filter(|x| x.get("tipo").and_then(|v| v.as_str()) == Some("cestino")).count(), 1);
}

#[test]
fn test_togli_extra_e_poi_tutto_uguale() {
    let p = Prova::nuova();
    let (a, b) = specchio(&p);
    let r = confr(&a, &b);
    let s = esegui_specchio(&piano_specchio(&r, &b, true).unwrap(), None, None, Some(&b));
    assert_eq!((s.copiati, s.aggiornati, s.tolti), (1, 1, 1));
    assert!(!b.join("extra.txt").exists());
    let r = confronta(&a, &b, NESSUNA, true, None, None).unwrap();
    assert_eq!((r.percentuale, r.solo_a.len(), r.solo_b.len(), r.diversi.len()), (100.0, 0, 0, 0));
}

#[test]
fn test_confronto_fermato_non_toglie() {
    let p = Prova::nuova();
    let (a, b) = specchio(&p);
    let stop = Ferma::nuovo();
    stop.ferma();
    let r = confronta(&a, &b, NESSUNA, false, Some(&stop), None).unwrap();
    assert!(r.incompleto);
    assert!(matches!(piano_specchio(&r, &b, true), Err(Errore::Valore(_))));
    assert!(piano_specchio(&r, &b, false).is_ok()); // senza togliere resta permesso
}

#[test]
fn test_copia_mai_sopra_un_file_comparso() {
    let p = Prova::nuova();
    let (a, b) = specchio(&p);
    let r = confr(&a, &b);
    let azioni = piano_specchio(&r, &b, false).unwrap();
    p.file("B/sub/nuovo.txt", "comparso dopo");
    let s = esegui_specchio(&azioni, None, None, Some(&b));
    assert_eq!(s.errori.len(), 1, "{:?}", s.errori);
    assert_eq!(leggi(&b.join("sub/nuovo.txt")), "comparso dopo");
}

#[test]
fn test_righe_spuntate() {
    let p = Prova::nuova();
    let (a, b) = specchio(&p);
    let r = confr(&a, &b);
    let scelti = [
        Scelto::SoloA { file: r.solo_a[0].percorso.clone(), rel: r.solo_a[0].rel.clone() },
        Scelto::Diverso { a: r.diversi[0].a.clone(), b: r.diversi[0].b.clone() },
        Scelto::SoloB { file: r.solo_b[0].percorso.clone() },
    ];
    assert_eq!(
        azioni_specchio(&scelti, &b).iter().map(Azione::nome).collect::<Vec<_>>(),
        ["copia", "aggiorna", "togli"]
    );
}

#[test]
fn test_cartelle_annidate_rifiutate() {
    let p = Prova::nuova();
    p.file("A/x.txt", "");
    assert!(matches!(confronta(&p.d, &p.d.join("A"), NESSUNA, false, None, None), Err(Errore::Valore(_))));
}

// file solo cloud: stessa dimensione ma contenuto non letto (lo scaricherebbe): ne' uguale ne'
// diverso, quindi mai proposto per la copia o l'aggiornamento; contato
#[test]
fn solo_cloud_non_si_legge_e_si_conta() {
    let p = Prova::nuova();
    p.file("A/x.txt", "11");
    let nube = p.file("B/x.txt", "22");
    p.file("A/y.txt", "33");
    p.file("B/y.txt", "44");
    p.innesta("nuvola.solo_cloud", vec![nube.clone()]);
    crate::nuvola::azzera_saltati();
    let r = confr(&p.d.join("A"), &p.d.join("B"));
    assert_eq!((r.uguali, r.diversi.len()), (0, 1));
    assert_eq!(r.diversi[0].rel, "y.txt");
    assert_eq!(crate::nuvola::saltati(), 1);
    p.innesta("nuvola.saltare", false);
    let r = confr(&p.d.join("A"), &p.d.join("B"));
    assert_eq!(r.diversi.len(), 2);
}

/// Lo specchio della scheda: se tutto cio' che va nel Cestino non ci sta insieme, niente ci va
/// (le copie dei mancanti si fanno lo stesso).
#[test]
fn test_specchio_col_cestino_troppo_piccolo_non_toglie_niente() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/nuovo.txt", "nuovo");
    let extra = p.file("B/extra.txt", "in piu'");
    let r = confr(&a, &b);
    let azioni = piano_specchio(&r, &b, true).unwrap();
    p.innesta("cestino.capacita", Some(3u64));
    let s = esegui_specchio(&azioni, None, None, Some(&b));
    assert_eq!((s.copiati, s.tolti, s.errori.len()), (1, 0, 1), "{s:?}");
    assert!(extra.exists());
    p.innesta("cestino.capacita", Some(100u64));
    let s = esegui_specchio(&azioni[1..], None, None, Some(&b));
    assert_eq!(s.tolti, 1, "{s:?}");
}

/// Un percorso che esce dalla cartella di arrivo: l'errore dice il motivo, non solo il percorso.
#[test]
fn test_dentro_dice_il_motivo() {
    let p = Prova::nuova();
    let e = dentro(&p.t.join("altrove/x.txt"), Some(&p.d.join("B"))).unwrap_err().to_string();
    assert!(e.contains("fuori dalla cartella di arrivo"), "{e}");
}
