// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di ANR con giochi, archivi e rete finti: niente si scarica e niente parte davvero.

use std::io::Write;
use std::sync::{Arc, Mutex};

use super::*;
use crate::ambiente::Sistema;
use crate::giochi::online::Gioca;
use crate::giochi::tempo::ApertiFinti;
use crate::giochi::upscaler::finto;
use crate::prova::Prova;
use crate::rete::{ErroreRete, ScaricaFinto};

fn zip_di(voci: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, dati) in voci {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(dati.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const BUONO: [(&str, &str); 6] = [
    ("install.ps1", "non si esegue"),
    ("anr_package.json", "{}"),
    ("game/_nvngx.dll", "ANR"),
    ("game/anr/anr.ini", "sr = 1"),
    ("game/anr/kernels/pack.nrx", "nuclei"),
    ("game/anr/programs/uno/pack.nrx", "programma"),
];

/// La rete finta con questo archivio e le somme che dicono `scritta`. `pinnata`: l'impronta attesa dal programma.
fn rete(p: &Prova, zip: Vec<u8>, pinnata: Option<String>, scritta: Option<String>) -> Arc<Mutex<usize>> {
    let somme = format!("0000 *altro.zip\n{} *{ARCHIVIO}\n", scritta.unwrap_or_else(|| sha256(&zip))).into_bytes();
    let finte: HashMap<&'static str, String> = [(PACCHETTO.url, pinnata.unwrap_or_else(|| sha256(&zip))), (SOMME.url, sha256(&somme))].into();
    p.innesta("giochi.impronte", finte);
    let chiesti = Arc::new(Mutex::new(0));
    let c = chiesti.clone();
    let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
        *c.lock().unwrap() += 1;
        match r.url.as_str() {
            u if u == PACCHETTO.url => Ok(zip.clone()),
            u if u == SOMME.url => Ok(somme.clone()),
            _ => Err(ErroreRete::Http(404)),
        }
    });
    p.innesta("rete.scarica", finto);
    chiesti
}

fn aperti(p: &Prova, quali: Vec<PathBuf>) {
    let finti: ApertiFinti = Arc::new(move || quali.clone());
    p.innesta("giochi.aperti", finti);
}

/// Un gioco con DLSS, e la rete con l'archivio buono.
fn pronto(p: &Prova) -> (Gioco, PathBuf) {
    p.sistema(Sistema::Windows);
    p.casa(&p.d.join("casa"));
    p.innesta("giochi.nvidia", true);
    aperti(p, Vec::new());
    p.file_byte("Giochi/Drago/bin/x64/drago.exe", &finto::a_64_bit());
    p.file("Giochi/Drago/bin/x64/nvngx_dlss.dll", "di NVIDIA");
    let g = Gioco { nome: "Drago".into(), cartella: p.d.join("Giochi/Drago"), ..Default::default() };
    let d = g.cartella.join("bin").join("x64");
    (g, d)
}

fn foto(d: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    for passo in crate::sicuro::cammina(d, false, None) {
        let qui = |f: &Path| f.strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/");
        v.extend(passo.file.iter().map(|f| (qui(&passo.cartella.join(f)), fs::read(passo.cartella.join(f)).unwrap())));
        v.push((format!("{}/", qui(&passo.cartella)), Vec::new()));
    }
    v.sort();
    v
}

fn guarda_adesso(g: &Gioco) -> Sa {
    guarda(g, &Ferma::nuovo())
}

fn mette(g: &Gioco) -> Esito<()> {
    metti(g, &guarda_adesso(g), &Ferma::nuovo(), &|_, _| {})
}

fn testo(p: PathBuf) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn si_mette_e_si_toglie_lasciando_tutto_come_prima() {
    let p = Prova::nuova();
    let (g, d) = pronto(&p);
    let chiesti = rete(&p, zip_di(&BUONO), None, None);
    assert_eq!(da_scaricare(), (PACCHETTO.byte + SOMME.byte) as u64);
    let prima = foto(&g.cartella);
    mette(&g).unwrap();
    assert_eq!((testo(d.join(ENTRATA)), testo(d.join(INI)), testo(d.join("anr/programs/uno/pack.nrx"))), ("ANR".into(), "sr = 1".into(), "programma".into()));
    assert!(!d.join("install.ps1").exists() && !d.join(COPIA).exists());
    assert_eq!(guarda_adesso(&g).anr, Messo::DaQui);
    assert_eq!(messi().unwrap().len(), 1);
    assert_eq!(da_scaricare(), 0);
    // un registro di ANR non e' un anti-cheat ne' OptiScaler
    assert!(super::super::perche_no(&[], &guarda_adesso(&g)).unwrap().contains("ANR"));
    fs::write(d.join("anr/anr-1.log"), "registro").unwrap();
    assert!(togli(&d).unwrap().is_empty());
    assert_eq!(foto(&g.cartella), prima);
    assert!(messi().unwrap().is_empty());
    mette(&g).unwrap();
    assert_eq!(*chiesti.lock().unwrap(), 2, "la seconda volta non si scarica niente");
}

#[test]
fn l_originale_si_salva_e_torna_e_le_impostazioni_restano() {
    let p = Prova::nuova();
    let (g, d) = pronto(&p);
    rete(&p, zip_di(&BUONO), None, None);
    fs::write(d.join(ENTRATA), "di prima").unwrap();
    mette(&g).unwrap();
    assert_eq!((testo(d.join(ENTRATA)), testo(d.join(COPIA))), ("ANR".into(), "di prima".into()));
    fs::write(d.join(INI), "fg = 0").unwrap();
    fs::write(d.join("anr/cattura.nr"), "di chi gioca").unwrap();
    let rimasti = togli(&d).unwrap();
    assert_eq!(rimasti.len(), 2, "{rimasti:?}");
    assert_eq!(testo(d.join(ENTRATA)), "di prima");
    assert!(!d.join("anr/anr_backup").exists() && !d.join("anr/kernels").exists() && !d.join(SEGNO).exists());
    assert_eq!(guarda_adesso(&g).anr, Messo::No);
    // rimesso: le impostazioni cambiate restano, e togliendo di nuovo pure
    mette(&g).unwrap();
    assert_eq!(testo(d.join(INI)), "fg = 0");
    togli(&d).unwrap();
    assert_eq!((testo(d.join(INI)), testo(d.join(ENTRATA))), ("fg = 0".into(), "di prima".into()));
}

#[test]
fn una_copia_cambiata_o_un_file_cambiato_non_si_toccano() {
    let p = Prova::nuova();
    let (g, d) = pronto(&p);
    rete(&p, zip_di(&BUONO), None, None);
    fs::write(d.join(ENTRATA), "di prima").unwrap();
    mette(&g).unwrap();
    fs::write(d.join(COPIA), "rovinata").unwrap();
    let com_e = foto(&d);
    assert!(togli(&d).is_err());
    assert_eq!(foto(&d), com_e);
    // il gioco aggiornato ha scritto il suo: resta quello, e la copia pure
    fs::write(d.join(COPIA), "di prima").unwrap();
    fs::write(d.join(ENTRATA), "nuovo del gioco").unwrap();
    let rimasti = togli(&d).unwrap();
    assert!(rimasti.contains(&d.join(ENTRATA)));
    assert_eq!((testo(d.join(ENTRATA)), testo(d.join(COPIA))), ("nuovo del gioco".into(), "di prima".into()));
}

#[test]
fn impronta_o_somme_diverse_non_si_mette() {
    for (pinnata, scritta) in [(Some("0".repeat(64)), None), (None, Some("0".repeat(64)))] {
        let p = Prova::nuova();
        let (g, _) = pronto(&p);
        rete(&p, zip_di(&BUONO), pinnata, scritta);
        let prima = foto(&g.cartella);
        assert!(mette(&g).is_err());
        assert_eq!(foto(&g.cartella), prima);
        assert!(!deposito().exists() && messi().unwrap().is_empty());
    }
}

#[test]
fn un_archivio_che_esce_o_strano_non_vale() {
    for cattivo in ["game/anr/../../fuori", "../fuori", "/assoluto", "game\\anr\\..\\x", "C:/x", "game/anr/con", "game/altro.exe", "game/anr/anr_backup/_nvngx.dll", "game/anr/anr_standalone_install.json", "game/ANR.INI"] {
        let mut voci = BUONO.to_vec();
        voci.push((cattivo, "male"));
        assert!(spacchetta(&zip_di(&voci), &Ferma::nuovo()).is_err(), "{cattivo}");
    }
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    z.add_symlink("game/anr/kernels/x", "/etc/passwd", zip::write::SimpleFileOptions::default()).unwrap();
    assert!(spacchetta(&z.finish().unwrap().into_inner(), &Ferma::nuovo()).is_err());
    assert!(spacchetta(&zip_di(&BUONO[..2]), &Ferma::nuovo()).is_err(), "senza i file");
    assert_eq!(spacchetta(&zip_di(&BUONO), &Ferma::nuovo()).unwrap().len(), 4);
}

#[test]
fn quando_non_si_mette() {
    let p = Prova::nuova();
    let (g, d) = pronto(&p);
    let chiesti = rete(&p, zip_di(&BUONO), None, None);
    let prima = foto(&g.cartella);
    // gioco aperto
    aperti(&p, vec![d.join("drago.exe")]);
    assert!(mette(&g).unwrap_err().to_string().contains(&t("Il gioco è aperto: chiudilo e riprova.")));
    aperti(&p, Vec::new());
    // online, anti-cheat
    assert!(mette(&Gioco { online: Some(Gioca::Contro), ..g.clone() }).is_err());
    assert!(mette(&Gioco { anticheat: vec!["BattlEye".into()], ..g.clone() }).unwrap_err().to_string().contains("BattlEye"));
    // senza scheda NVIDIA
    p.innesta("giochi.nvidia", false);
    assert!(mette(&g).unwrap_err().to_string().contains("NVIDIA"));
    p.innesta("giochi.nvidia", true);
    // senza DLSS
    let mut sa = guarda_adesso(&g);
    sa.dlss = false;
    assert!(perche_no(&[], false, &sa).is_some());
    // con OptiScaler gia' li'
    finto::scaricati();
    super::super::metti(&g, &guarda_adesso(&g), false, &Ferma::nuovo(), &|_, _| {}).unwrap();
    assert!(mette(&g).unwrap_err().to_string().contains("OptiScaler"));
    super::super::togli(&d).unwrap();
    assert_eq!(foto(&g.cartella), prima);
    // messo a mano o col loro installatore
    p.file("Giochi/Drago/bin/x64/anr/anr_standalone_install.json", "{}");
    assert_eq!(guarda_adesso(&g).anr, Messo::DaAltri);
    assert!(mette(&g).is_err() && togli(&d).is_err());
    assert_eq!(*chiesti.lock().unwrap(), 0, "rifiutato prima di scaricare");
}

#[test]
fn un_file_in_mezzo_ferma_tutto_prima_di_scrivere() {
    let p = Prova::nuova();
    let (g, d) = pronto(&p);
    rete(&p, zip_di(&BUONO), None, None);
    fs::create_dir_all(d.join("anr")).unwrap();
    fs::write(d.join("anr/programs"), "").unwrap();
    // «programs» c'e': sembra di un altro
    assert!(mette(&g).is_err());
    fs::remove_file(d.join("anr/programs")).unwrap();
    fs::create_dir_all(d.join("anr/anr_backup")).unwrap();
    fs::write(d.join(COPIA), "di qualcuno").unwrap();
    fs::write(d.join(ENTRATA), "di prima").unwrap();
    let prima = foto(&g.cartella);
    assert!(mette(&g).is_err());
    assert_eq!(foto(&g.cartella), prima);
}
