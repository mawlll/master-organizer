// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Recupera file», con la finestra vera e un disco finto.

use std::path::PathBuf;

use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, messaggio, ok, premi, usa};

#[path = "../../../../organizer-core/src/recupero/prove/disco_finto.rs"]
pub(crate) mod disco_finto;

fn disco(p: &Prova) {
    p.innesta("recupero.unita", vec![Unita { lettera: 'D', nome: "Foto".into(), byte: 1 << 30, ssd: Some(true) }]);
    p.innesta("recupero.apri", Volume::apri(Arc::new(disco_finto::con_tre_file().0)).unwrap());
}

#[test]
fn cerca_filtra_e_salva_su_un_altro_disco() {
    let p = Prova::nuova();
    disco(&p);
    p.innesta("recupero.vietata", false);
    let mut h = banco::apri("Recupera");
    premi(&mut h, &t("Cerca i file cancellati"));
    aspetta(&mut h);
    // quello gia' riscritto non si vede, e niente e' spuntato da solo
    let s = banco::sezione::<Recupera>(&mut h);
    assert_eq!((s.tab.len(), s.tab.spuntati()), (2, 0));
    premi(&mut h, &t("Recupera gli scelti"));
    assert_eq!(messaggio(&mut h), Some(t("Spunta i file da recuperare.")));
    ok(&mut h);
    let dest = p.d.join("salvati");
    std::fs::create_dir(&dest).unwrap();
    usa::<Recupera, _>(&mut h, |s, f| {
        s.campi.metti_spunta("persi", true);
        s.elenca(f);
        assert_eq!(s.tab.len(), 3);
        s.campi.metti_spunta("persi", false);
        s.campi.metti_indice("tipo", 1);
        s.elenca(f);
        assert_eq!(s.tab.len(), 0);
        s.campi.metti_indice("tipo", 4);
        s.campi.metti_testo("cerca", "Viaggi");
        s.elenca(f);
        assert_eq!((s.tab.len(), s.tab.righe[0].valori[0].as_str()), (1, "gita.txt"));
        s.tab.tutti(true);
        s.campi.metti_testo("destinazione", &dest.display().to_string());
    });
    premi(&mut h, &t("Recupera gli scelti"));
    aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains('1'));
    assert_eq!(std::fs::read(dest.join("Viaggi").join("gita.txt")).unwrap(), b"al mare");
}

#[test]
fn ricerca_profonda_e_anteprima() {
    let p = Prova::nuova();
    disco(&p);
    let mut d = disco_finto::con_tre_file();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(70, 70).write_to(&mut png, image::ImageFormat::Png).unwrap();
    d.scrivi(200, &png.into_inner());
    p.innesta("recupero.apri", Volume::apri(Arc::new(d.0)).unwrap());
    let mut h = banco::apri("Recupera");
    premi(&mut h, &t("Cerca i file cancellati"));
    aspetta(&mut h);
    premi(&mut h, &t("Ricerca profonda"));
    aspetta(&mut h);
    let s = banco::sezione::<Recupera>(&mut h);
    assert_eq!((s.tab.len(), s.letto.as_ref().unwrap().profondo.as_ref().unwrap().finita()), (3, true));
    let riga = s.tab.righe.iter().position(|r| r.valori[0].ends_with(".png")).unwrap();
    s.tab.seleziona(riga);
    premi(&mut h, &t("Anteprima"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Recupera>(&mut h).anteprima.as_ref().map(|a| (a.foto.0, a.foto.1)), Some((70, 70)));
    // un testo non ha anteprima, e si dice
    banco::sezione::<Recupera>(&mut h).tab.seleziona(usize::from(riga == 0));
    premi(&mut h, &t("Anteprima"));
    aspetta(&mut h);
    assert!(messaggio(&mut h).is_some() && banco::sezione::<Recupera>(&mut h).anteprima.is_none());
}

#[test]
fn sullo_stesso_disco_non_si_salva_niente() {
    let p = Prova::nuova();
    disco(&p);
    p.innesta("recupero.vietata", true);
    let mut h = banco::apri("Recupera");
    premi(&mut h, &t("Cerca i file cancellati"));
    aspetta(&mut h);
    usa::<Recupera, _>(&mut h, |s, f| {
        s.tab.tutti(true);
        s.campi.metti_testo("destinazione", &p.d.display().to_string());
        s.salva(f);
    });
    aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Scegli una cartella su un altro disco: salvare qui cancellerebbe per sempre proprio i file che cerchi.")));
    assert!(p.nomi(None).is_empty());
}

#[test]
fn da_un_immagine_senza_dischi() {
    let p = Prova::nuova();
    p.innesta("recupero.unita", Vec::<Unita>::new());
    let file = p.d.join("disco.img");
    std::fs::write(&file, disco_finto::con_tre_file().0).unwrap();
    p.innesta("finestra.apri_file", Some(PathBuf::from(&file)));
    let mut h = banco::apri("Recupera");
    premi(&mut h, &t("Apri l'immagine di un disco"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<Recupera>(&mut h).tab.len(), 2);
    // un file qualunque non e' un disco
    std::fs::write(&file, b"ciao").unwrap();
    premi(&mut h, &t("Apri l'immagine di un disco"));
    aspetta(&mut h);
    assert!(messaggio(&mut h).is_some());
    assert_eq!(banco::sezione::<Recupera>(&mut h).tab.len(), 0);
}
