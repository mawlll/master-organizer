// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Disco, con la finestra vera.

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

fn analizzata(p: &Prova) -> banco::Finestra {
    // pesi a numeri tondi: la lunghezza dei file, non lo spazio a cluster
    p.innesta("spazio.fisica", false);
    let mut h = banco::apri("Disco");
    banco::sezione::<Disco>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    h
}

#[test]
fn analizza_entra_sale_e_cestina_una_cartella_intera() {
    let p = Prova::nuova();
    p.file("film/a.mkv", &"x".repeat(4000));
    p.file("film/extra/b.srt", &"x".repeat(50));
    p.file("foto/c.jpg", &"x".repeat(900));
    let mut h = analizzata(&p);
    let s = banco::sezione::<Disco>(&mut h);
    let a = s.albero.as_ref().unwrap();
    assert_eq!(a.nodi[0].byte, 4950);
    assert!(!s.unita.is_empty(), "i dischi del computer");
    assert!(banco::stato(&mut h).starts_with(&tf("{0} file, {1} in {2} cartelle.", &[&3, &misura(4950.0), &4])));
    // nella mappa c'e' un blocco per ogni file
    h.run_ok();
    let s = banco::sezione::<Disco>(&mut h);
    let a = s.albero.as_ref().unwrap();
    let blocchi = &s.mappa.as_ref().unwrap().1;
    for nome in ["a.mkv", "b.srt", "c.jpg"] {
        assert!(blocchi.iter().any(|b| a.nodi[b.nodo as usize].nome == nome), "{nome}");
    }
    // dentro «film» e su
    let film = a.trova(&p.d.join("film")).unwrap();
    s.entra(film);
    assert_eq!(s.qui, film);
    premi(&mut h, &t("Cartella superiore"));
    let s = banco::sezione::<Disco>(&mut h);
    assert_eq!(s.qui, 0);
    // salendo resta scelta la cartella da cui si viene
    assert_eq!(s.scelto, Some(film));
    s.scelto = None;
    // senza scelta: avviso
    premi(&mut h, &t("Manda al Cestino"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Scegli prima una voce: clic sulla mappa o sull'elenco.")));
    banco::ok(&mut h);
    // la radice non si cancella da qui
    banco::sezione::<Disco>(&mut h).scelto = Some(0);
    premi(&mut h, &t("Manda al Cestino"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    assert!(p.d.exists());
    // la cartella «film» intera al Cestino: i pesi scendono senza rileggere
    banco::sezione::<Disco>(&mut h).scelto = Some(film);
    premi(&mut h, &t("Manda al Cestino"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&misura(4050.0)));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!p.d.join("film").exists());
    assert!(p.d.join("foto/c.jpg").exists());
    let s = banco::sezione::<Disco>(&mut h);
    assert_eq!(s.albero.as_ref().unwrap().nodi[0].byte, 900);
    assert_eq!(s.scelto, None);
}

#[cfg(windows)]
#[test]
fn la_lettura_veloce_vale_per_un_disco_intero() {
    use crate::sezioni::recupera::prove::disco_finto;
    let p = Prova::nuova();
    p.innesta("spazio.unita", Vec::<Unita>::new());
    let mut d = disco_finto::Disco::nuovo();
    d.registro(30, 1, 3, 0, &[disco_finto::nome("Foto", 5, 5, 1)]);
    d.registro(31, 1, 1, 0, &[disco_finto::nome("mare.jpg", 30, 1, 1), disco_finto::attributo(0x80, "", &[7; 100])]);
    p.innesta("recupero.apri", organizer_core::recupero::Volume::apri(std::sync::Arc::new(d.0)).unwrap());
    let mut h = banco::apri("Disco");
    // una cartella che c'e' davvero, e il disco finto al posto di quello vero
    let disco: String = p.d.to_string_lossy().trim_start_matches(r"\\?\").chars().take(2).chain(['\\']).collect();
    banco::usa::<Disco, _>(&mut h, |s, f| {
        s.campi.metti_testo("cartella", &disco);
        s.campi.metti_spunta("veloce", true);
        s.analizza(f);
    });
    banco::aspetta(&mut h);
    let s = banco::sezione::<Disco>(&mut h);
    let a = s.albero.as_ref().unwrap();
    assert_eq!((a.nodi[0].file, a.nodi[0].byte), (1, 104));
    assert!(a.trova(&Path::new(&disco).join("Foto").join("mare.jpg")).is_some());
}

#[test]
fn elimina_per_sempre_solo_i_file() {
    let p = Prova::nuova();
    p.file("dati/grande.bin", &"x".repeat(3000));
    p.file("dati/piccolo.bin", &"x".repeat(30));
    let mut h = analizzata(&p);
    let s = banco::sezione::<Disco>(&mut h);
    let a = s.albero.as_ref().unwrap();
    let dati = a.trova(&p.d.join("dati")).unwrap();
    let grande = a.trova(&p.d.join("dati").join("grande.bin")).unwrap();
    s.scelto = Some(dati);
    premi(&mut h, &t("Elimina per sempre"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Per sempre si eliminano solo i file: le cartelle vanno al Cestino.")));
    banco::ok(&mut h);
    banco::sezione::<Disco>(&mut h).scelto = Some(grande);
    premi(&mut h, &t("Elimina per sempre"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!p.d.join("dati/grande.bin").exists());
    let s = banco::sezione::<Disco>(&mut h);
    assert_eq!(s.albero.as_ref().unwrap().nodi[0].byte, 30);
}

#[test]
fn elenchi_estensioni_grandi_e_albero() {
    let p = Prova::nuova();
    p.file("x/uno.mp4", &"x".repeat(2000));
    p.file("y/due.txt", &"x".repeat(20));
    let mut h = analizzata(&p);
    for vista in [Vista::Estensioni, Vista::Grandi, Vista::Cartelle] {
        banco::sezione::<Disco>(&mut h).vista = vista;
        h.run_ok();
    }
    let s = banco::sezione::<Disco>(&mut h);
    let a = s.albero.as_ref().unwrap();
    assert_eq!(a.estensioni[0].nome, "mp4");
    assert_eq!(a.grandi[0].1.file_name().unwrap(), "uno.mp4");
    // l'albero mostra radice e figli (radice aperta); aprendo «x» compare il suo file
    assert_eq!(s.righe_albero().len(), 3);
    let x = a.trova(&p.d.join("x")).unwrap();
    s.aperti.insert(x);
    assert_eq!(s.righe_albero().len(), 4);
}

/// A mano: disegna la mappa a cuscini di una cartella vera in un file PPM (`ORGANIZER_DISCO`, `ORGANIZER_PPM`).
#[test]
#[ignore = "a mano, per guardare la mappa"]
fn sul_campo_immagine_mappa() {
    let d = organizer_core::ambiente::variabile("ORGANIZER_DISCO").unwrap();
    let fuori = organizer_core::ambiente::variabile("ORGANIZER_PPM").unwrap();
    let a = dc::scansiona(std::path::Path::new(&d), None, None);
    let (w, h) = (1100usize, 520usize);
    let blocchi = dc::mappa(&a, 0, w as f64, h as f64, 6.0, 30_000);
    let img = crate::sezioni::disco::immagine_mappa(&a, &blocchi, w, h, egui::Color32::from_gray(30));
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in img.pixels() {
        out.extend_from_slice(&[c.r(), c.g(), c.b()]);
    }
    std::fs::write(fuori, out).unwrap();
}
