// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del disco intero: albero, pesi, estensioni, mappa annidata, cartelle intoccabili.

use super::*;
use crate::prova::Prova;

fn albero_di_prova() -> (Prova, Albero) {
    let p = Prova::nuova();
    p.file("a/grande.mkv", &"x".repeat(5000));
    p.file("a/s/medio.jpg", &"x".repeat(2000));
    p.file("a/s/piccolo.JPG", &"x".repeat(10));
    p.file("b/nota.txt", &"x".repeat(300));
    p.file("radice.bin", &"x".repeat(100));
    p.file("vuoto/.bashrc", "");
    let a = scansiona_con(&p.d, None, None, false);
    (p, a)
}

#[test]
fn pesi_e_ordine() {
    let (p, a) = albero_di_prova();
    let r = &a.nodi[0];
    assert_eq!(r.byte, 7410);
    assert_eq!(r.file, 6);
    let figli: Vec<&str> = a.figli(0).map(|c| a.nodi[c as usize].nome.as_str()).collect();
    assert_eq!(figli[..3], ["a", "b", "radice.bin"]);
    let ia = a.trova(&p.d.join("a")).unwrap();
    assert_eq!(a.nodi[ia as usize].byte, 7010);
    let is = a.trova(&p.d.join("a").join("s")).unwrap();
    assert_eq!(a.nodi[is as usize].file, 2);
    assert_eq!(a.percorso(is), crate::sicuro::assoluto(&p.d.join("a").join("s")));
    assert_eq!(a.catena(is), vec![0, ia, is]);
    assert_eq!(a.grandi[0].1.file_name().unwrap(), "grande.mkv");
    assert!(!a.fermato);
    assert_eq!(a.illeggibili, 0);
}

#[test]
fn estensioni_minuscole_e_dalla_piu_pesante() {
    let (_p, a) = albero_di_prova();
    assert_eq!(a.estensioni[0].nome, "mkv");
    let jpg = a.estensioni.iter().find(|e| e.nome == "jpg").unwrap();
    assert_eq!((jpg.byte, jpg.file), (2010, 2));
    // .bashrc non ha estensione
    assert!(a.estensioni.iter().any(|e| e.nome.is_empty() && e.file == 1));
    let f = a.nodi.iter().find(|n| n.nome == "grande.mkv").unwrap();
    assert_eq!(f.estensione, 0);
    assert_eq!(estensione_di("archivio.tar.gz"), "gz");
    assert_eq!(estensione_di("senza"), "");
    assert_eq!(estensione_di("nome.con-una-estensione-troppo-lunga"), "");
}

#[test]
fn i_file_piccoli_diventano_una_voce() {
    let p = Prova::nuova();
    for k in 0..(FILE_PER_CARTELLA + 5) {
        p.file(&format!("tanti/f{k:03}.dat"), &"x".repeat(k + 1));
    }
    let a = scansiona_con(&p.d, None, None, false);
    let t = a.trova(&p.d.join("tanti")).unwrap();
    let n = &a.nodi[t as usize];
    assert_eq!(n.file, (FILE_PER_CARTELLA + 5) as u64);
    let altri: Vec<&Nodo> = a.figli(t).map(|c| &a.nodi[c as usize]).filter(|n| n.tipo == Tipo::Altri).collect();
    assert_eq!(altri.len(), 1);
    assert_eq!(altri[0].file, 5);
    assert_eq!(altri[0].byte, 1 + 2 + 3 + 4 + 5);
    // gli altri file stanno nella loro cartella
    let i = a.figli(t).find(|&c| a.nodi[c as usize].tipo == Tipo::Altri).unwrap();
    assert_eq!(a.percorso(i), a.percorso(t));
}

#[test]
fn togli_fa_scendere_i_pesi() {
    let (p, mut a) = albero_di_prova();
    let is = a.trova(&p.d.join("a").join("s")).unwrap();
    a.togli(is);
    assert_eq!(a.nodi[0].byte, 7410 - 2010);
    assert_eq!(a.nodi[0].file, 4);
    assert!(a.trova(&p.d.join("a").join("s")).is_none());
    let jpg = a.estensioni.iter().find(|e| e.nome == "jpg").unwrap();
    assert_eq!((jpg.byte, jpg.file), (0, 0));
    // la radice resta
    a.togli(0);
    assert!(!a.nodi[0].tolto);
}

#[test]
fn togli_una_cartella_con_tanti_file_toglie_anche_le_estensioni_dei_file_messi_insieme() {
    let p = Prova::nuova();
    for k in 0..40 {
        p.file(&format!("molti/f{k}.txt"), "0123456789");
    }
    let mut a = scansiona_con(&p.d, None, None, false);
    let t = a.estensioni.iter().find(|e| e.nome == "txt").unwrap();
    assert_eq!((t.byte, t.file), (400, 40));
    let i = a.trova(&p.d.join("molti")).unwrap();
    a.togli(i);
    let t = a.estensioni.iter().find(|e| e.nome == "txt").unwrap();
    assert_eq!((t.byte, t.file), (0, 0));
}

#[test]
fn ferma_subito() {
    let (p, _) = albero_di_prova();
    let f = Ferma::nuovo();
    f.ferma();
    let a = scansiona_con(&p.d, Some(&f), None, false);
    assert!(a.fermato);
}

#[cfg(unix)]
#[test]
fn i_collegamenti_non_si_seguono() {
    let (p, _) = albero_di_prova();
    std::os::unix::fs::symlink(p.d.join("a"), p.d.join("giro")).unwrap();
    let a = scansiona_con(&p.d, None, None, false);
    assert_eq!(a.nodi[0].byte, 7410);
    assert!(a.trova(&p.d.join("giro")).is_none());
}

#[test]
fn mappa_annidata_senza_sovrapposizioni() {
    let (_p, a) = albero_di_prova();
    let b = mappa(&a, 0, 400.0, 300.0, 4.0, 1000);
    // tutti i nodi con peso ci sono, i figli dentro il padre
    assert!(b.iter().any(|x| a.nodi[x.nodo as usize].nome == "medio.jpg"));
    let cartella_a = b.iter().find(|x| a.nodi[x.nodo as usize].nome == "a").unwrap();
    assert!(cartella_a.aperto);
    let dentro = b.iter().find(|x| a.nodi[x.nodo as usize].nome == "grande.mkv").unwrap();
    assert!(dentro.x >= cartella_a.x && dentro.x + dentro.w <= cartella_a.x + cartella_a.w + 1e-6);
    assert_eq!(dentro.fondo, 1);
    // il punto dentro grande.mkv trova grande.mkv, non la cartella «a»
    let q = blocco_in(&b, dentro.x + 1.0, dentro.y + 1.0).unwrap();
    assert_eq!(q.nodo, dentro.nodo);
    // area dei figli diretti = area intera
    let area: f64 = b.iter().filter(|x| x.fondo == 0).map(|x| x.w * x.h).sum();
    assert!((area - 400.0 * 300.0).abs() < 1.0, "{area}");
    // col tetto non si apre niente oltre
    let poca = mappa(&a, 0, 400.0, 300.0, 4.0, 0);
    assert!(poca.iter().all(|x| x.fondo == 0));
}

#[test]
fn dischi_e_cartelle_intoccabili() {
    let d = unita();
    assert!(!d.is_empty());
    assert!(d.iter().all(|u| u.totale >= u.libero));
    assert!(intoccabile(&d[0].percorso));
    if let Some(casa) = crate::ambiente::variabile_piena(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        assert!(intoccabile(Path::new(&casa)));
        assert!(!intoccabile(&Path::new(&casa).join("Scaricati_prova")));
    }
    if cfg!(windows) {
        assert!(intoccabile(Path::new("C:\\Windows")));
        assert!(intoccabile(Path::new("c:\\program files\\")));
    } else {
        assert!(intoccabile(Path::new("/usr")));
        assert!(!intoccabile(Path::new("/usr/share/qualcosa")));
    }
    let p = Prova::nuova();
    assert!(!intoccabile(&p.d));
    assert!(!dentro_sistema(&p.d.join("x")));
    if cfg!(windows) {
        assert!(dentro_sistema(Path::new(r"C:\Windows\System32\x.dll")));
        assert!(!dentro_sistema(Path::new(r"C:\Windowsx\a")));
    } else {
        assert!(dentro_sistema(Path::new("/usr/share/qualcosa")));
        assert!(!dentro_sistema(Path::new("/usrx/a")));
    }
}

/// A mano: quanto ci mette su un disco vero (`ORGANIZER_DISCO=C:\`).
#[test]
#[ignore = "a mano, su un disco vero"]
fn sul_campo_tempo() {
    let d = crate::ambiente::variabile("ORGANIZER_DISCO").unwrap();
    let t0 = std::time::Instant::now();
    let a = scansiona(Path::new(&d), None, None);
    let r = &a.nodi[0];
    println!(
        "{:?}: {} file, {} byte, {} nodi, {} illeggibili, {} estensioni",
        t0.elapsed(),
        r.file,
        r.byte,
        a.nodi.len(),
        a.illeggibili,
        a.estensioni.len()
    );
    let cartelle = a.nodi.iter().filter(|n| n.tipo == Tipo::Cartella).count();
    let nomi: usize = a.nodi.iter().map(|n| n.nome.capacity() + n.figli.capacity() * 4).sum();
    println!("cartelle {cartelle}, Nodo {} byte, nomi+figli {} MB", std::mem::size_of::<Nodo>(), nomi / 1_000_000);
    let t1 = std::time::Instant::now();
    let b = mappa(&a, 0, 1400.0, 330.0, 6.0, 30_000);
    println!("mappa {:?}: {} blocchi", t1.elapsed(), b.len());
}

#[test]
fn un_file_con_due_nomi_si_conta_una_volta() {
    let p = Prova::nuova();
    p.file("a/originale.bin", &"x".repeat(3000));
    std::fs::create_dir_all(p.d.join("b")).unwrap();
    std::fs::hard_link(p.d.join("a/originale.bin"), p.d.join("b/secondo_nome.bin")).unwrap();
    p.file("b/altro.bin", &"x".repeat(100));
    let a = scansiona_con(&p.d, None, None, false);
    assert_eq!(a.nodi[0].byte, 3100);
    assert_eq!(a.nodi[0].file, 2);
}

#[test]
fn la_misura_fisica_non_e_sotto_la_lunghezza() {
    let p = Prova::nuova();
    p.file("x/uno.bin", &"x".repeat(5000));
    p.file("x/due.bin", &"x".repeat(9000));
    let logica = scansiona_con(&p.d, None, None, false);
    let fisica = scansiona(&p.d, None, None);
    assert_eq!(logica.nodi[0].byte, 14_000);
    // a cluster il disco tiene almeno quanto e' lungo il file (nessun file qui e' compresso o sparso)
    assert!(fisica.nodi[0].byte >= 14_000, "{}", fisica.nodi[0].byte);
    assert!(fisica.nodi[0].byte < 14_000 + 2 * 65_536, "{}", fisica.nodi[0].byte);
    assert_eq!(fisica.nodi[0].file, 2);
}

#[test]
fn un_disco_intero_mostra_libero_e_non_letto() {
    let p = Prova::nuova();
    p.file("a/dato.bin", &"x".repeat(1000));
    p.innesta("spazio.unita", vec![Unita { percorso: p.d.clone(), totale: 10_000, libero: 6_000 }]);
    let a = scansiona_con(&p.d, None, None, false);
    p.togli_innesto("spazio.unita");
    // il libero e il non letto (10000 - 6000 - 1000) stanno accanto ai file, la radice resta quella letta
    assert_eq!(a.nodi[0].byte, 1000);
    let voce = |t: Tipo| a.nodi.iter().find(|n| n.tipo == t).map(|n| (n.byte, n.padre));
    assert_eq!(voce(Tipo::Libero), Some((6_000, 0)));
    assert_eq!(voce(Tipo::Ignoto), Some((3_000, 0)));
    let b = mappa(&a, 0, 400.0, 300.0, 4.0, 1000);
    let area: f64 = b.iter().filter(|x| x.fondo == 0).map(|x| x.w * x.h).sum();
    assert!((area - 400.0 * 300.0).abs() < 1.0);
    // le voci senza percorso non si confondono con la radice
    let l = a.nodi.iter().position(|n| n.tipo == Tipo::Libero).unwrap() as u32;
    assert_eq!(a.percorso(l), a.radice);
}

#[test]
fn una_cartella_qualunque_non_ha_libero_ne_non_letto() {
    let (_p, a) = albero_di_prova();
    assert!(a.nodi.iter().all(|n| !matches!(n.tipo, Tipo::Libero | Tipo::Ignoto)));
}

#[test]
fn i_cuscini_illuminano_come_windirstat() {
    let (_p, a) = albero_di_prova();
    let b = mappa(&a, 0, 400.0, 300.0, 4.0, 1000);
    // le creste si sommano a ogni livello: un blocco in fondo ha una superficie diversa dal padre
    let padre = b.iter().find(|x| a.nodi[x.nodo as usize].nome == "a").unwrap();
    let figlio = b.iter().find(|x| a.nodi[x.nodo as usize].nome == "grande.mkv").unwrap();
    assert_ne!(padre.cuscino, figlio.cuscino);
    // il centro di un blocco e' il punto piu' chiaro, gli angoli sono piu' scuri
    let base = rendi_brillante([255, 0, 0]);
    let somma = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
    let centro = ombreggia(base, figlio.cuscino, figlio.x + figlio.w / 2.0, figlio.y + figlio.h / 2.0);
    let angolo = ombreggia(base, figlio.cuscino, figlio.x + figlio.w - 1.0, figlio.y + figlio.h - 1.0);
    assert!(somma(centro) > somma(angolo), "{centro:?} {angolo:?}");
    // un blocco piatto (nessuna cresta) prende la luce ambiente piena: il colore non esce da 0..255
    let piatto = ombreggia([200, 100, 50], [0.0; 4], 5.0, 5.0);
    assert!(piatto[0] >= piatto[1] && piatto[1] >= piatto[2]);
}

#[test]
fn i_colori_brillanti_stanno_vicino_alla_media() {
    for c in [[0u8, 0, 255], [255, 0, 0], [255, 255, 0], [85, 0, 255]] {
        let b = rendi_brillante(c);
        let media = (u32::from(b[0]) + u32::from(b[1]) + u32::from(b[2])) as f64 / 3.0 / 255.0;
        assert!((0.5..=0.62).contains(&media), "{c:?} -> {b:?} {media}");
    }
}
