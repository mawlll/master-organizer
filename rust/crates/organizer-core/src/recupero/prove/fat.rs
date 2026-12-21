// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di FAT32 ed exFAT su piccoli dischi costruiti in memoria, byte per byte come li
//! scrive il sistema. Quello «dal vero» usa le immagini di `prove/crea_immagine_fat.sh`.

use std::path::PathBuf;
use std::sync::Arc;

use super::ntfs::{Dati, Volume};
use super::{Cancellato, Profondo, Scelte, Stato, cerca, salva};
use crate::prova::Prova;

const CLUSTER: usize = 4096;
const TOTALI: usize = 300;

fn scrivi(img: &mut [u8], da: usize, b: &[u8]) {
    img[da..da + b.len()].copy_from_slice(b);
}

/// Byte diversi dappertutto, sempre gli stessi.
fn finti(n: usize, seme: u32) -> Vec<u8> {
    let mut x = seme | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn foto(n: usize, seme: u32) -> Vec<u8> {
    let mut b = b"\xff\xd8\xff\xe0".to_vec();
    b.extend(finti(n - 4, seme));
    b
}

fn volume(img: Vec<u8>) -> Volume {
    Volume::apri(Arc::new(img)).unwrap()
}

fn tutti(v: &Volume, assaggia: bool) -> Vec<Cancellato> {
    cerca(v, Scelte { assaggia }, None, None).unwrap().file
}

fn quello<'a>(v: &'a [Cancellato], nome: &str) -> &'a Cancellato {
    v.iter().find(|c| c.nome == nome).unwrap_or_else(|| panic!("manca {nome}: {:?}", v.iter().map(|c| (&c.nome, &c.cartella)).collect::<Vec<_>>()))
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

const DATA: u16 = ((2026 - 1980) << 9) | (12 << 5) | 20;
const ORA: u16 = (10 << 11) | (30 << 5);

// ---- FAT32 ----

const F_DATI: usize = 40 * 512;

struct Fat32(Vec<u8>);

impl Fat32 {
    fn nuovo() -> Self {
        let mut i = vec![0u8; (40 + TOTALI * 8) * 512];
        scrivi(&mut i, 3, b"MSDOS5.0");
        scrivi(&mut i, 11, &512u16.to_le_bytes());
        i[13] = 8;
        scrivi(&mut i, 14, &32u16.to_le_bytes());
        i[16] = 2;
        scrivi(&mut i, 32, &((40 + TOTALI * 8) as u32).to_le_bytes());
        scrivi(&mut i, 36, &4u32.to_le_bytes());
        scrivi(&mut i, 44, &2u32.to_le_bytes());
        scrivi(&mut i, 82, b"FAT32   ");
        scrivi(&mut i, 510, &[0x55, 0xaa]);
        let mut d = Fat32(i);
        d.fat(0, 0x0fff_fff8);
        d.fat(1, 0x0fff_ffff);
        d.catena(&[2]);
        d
    }

    fn fat(&mut self, c: usize, v: u32) {
        for copia in 0..2 {
            scrivi(&mut self.0, (32 + copia * 4) * 512 + c * 4, &v.to_le_bytes());
        }
    }

    fn catena(&mut self, c: &[usize]) {
        for (k, x) in c.iter().enumerate() {
            self.fat(*x, c.get(k + 1).map_or(0x0fff_ffff, |n| *n as u32));
        }
    }

    fn dati(&mut self, cluster: usize, b: &[u8]) {
        scrivi(&mut self.0, F_DATI + (cluster - 2) * CLUSTER, b);
    }

    fn cartella(&mut self, cluster: usize, voci: &[Vec<[u8; 32]>]) {
        let b: Vec<u8> = voci.iter().flatten().flatten().copied().collect();
        self.dati(cluster, &b);
    }
}

fn somma(corto: &[u8; 11]) -> u8 {
    corto.iter().fold(0u8, |s, c| s.rotate_right(1).wrapping_add(*c))
}

fn corto(nome: &str, est: &str) -> [u8; 11] {
    let mut c = [b' '; 11];
    c[..nome.len()].copy_from_slice(nome.as_bytes());
    c[8..8 + est.len()].copy_from_slice(est.as_bytes());
    c
}

fn voce32(c: [u8; 11], attr: u8, primo: usize, byte: u32, cancellata: bool) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(&c);
    if cancellata {
        e[0] = 0xe5;
    }
    e[11] = attr;
    scrivi(&mut e, 20, &((primo >> 16) as u16).to_le_bytes());
    scrivi(&mut e, 22, &ORA.to_le_bytes());
    scrivi(&mut e, 24, &DATA.to_le_bytes());
    scrivi(&mut e, 26, &(primo as u16).to_le_bytes());
    scrivi(&mut e, 28, &byte.to_le_bytes());
    e
}

/// Il nome lungo, nell'ordine in cui sta sul disco (dall'ultimo pezzo al primo), piu' la voce corta.
fn con_nome(lungo: &str, c: [u8; 11], attr: u8, primo: usize, byte: u32, cancellata: bool) -> Vec<[u8; 32]> {
    let mut l = utf16(lungo);
    l.push(0);
    while !l.len().is_multiple_of(13) {
        l.push(0xffff);
    }
    let pezzi = l.len() / 13;
    let mut v = Vec::new();
    for k in (0..pezzi).rev() {
        let mut e = [0u8; 32];
        e[0] = if cancellata { 0xe5 } else { (k + 1) as u8 | if k + 1 == pezzi { 0x40 } else { 0 } };
        e[11] = 0x0f;
        e[13] = somma(&c);
        for (j, x) in l[k * 13..k * 13 + 13].iter().enumerate() {
            let da = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30][j];
            scrivi(&mut e, da, &x.to_le_bytes());
        }
        v.push(e);
    }
    v.push(voce32(c, attr, primo, byte, cancellata));
    v
}

fn punti(primo: usize, padre: usize) -> Vec<[u8; 32]> {
    vec![voce32(corto(".", ""), 0x10, primo, 0, false), voce32(corto("..", ""), 0x10, padre, 0, false)]
}

fn disco32() -> (Fat32, Vec<u8>, Vec<u8>) {
    let mut d = Fat32::nuovo();
    // un file vivo su due cluster
    d.catena(&[10, 11]);
    d.dati(10, &finti(5000, 7));
    // cartella viva «FOTO»
    d.catena(&[3]);
    let vacanza = foto(6000, 1);
    d.dati(20, &vacanza); // cluster 20 e 21, liberi: la catena e' stata azzerata
    let nota = b"ciao dalle note".to_vec();
    d.dati(30, &nota);
    // cartella cancellata «VECCHI» (cluster 4, libero)
    let mut vecchi = punti(4, 2);
    vecchi.push(voce32(corto("A", "TXT"), 0, 40, 50, false));
    d.cartella(4, &[vecchi]);
    d.dati(40, &[b'x'; 50]);
    d.cartella(
        3,
        &[
            punti(3, 2),
            con_nome("Vacanza 2025.jpg", corto("VACANZ~1", "JPG"), 0, 20, 6000, true),
            vec![voce32(corto("NOTE", "TXT"), 0, 30, nota.len() as u32, true)],
            // il suo posto adesso e' del file vivo
            vec![voce32(corto("PERSO", "BIN"), 0, 10, 4000, true)],
        ],
    );
    d.cartella(
        2,
        &[
            vec![voce32(corto("VIVO", "TXT"), 0, 10, 5000, false)],
            vec![voce32(corto("FOTO", ""), 0x10, 3, 0, false)],
            vec![voce32(corto("VECCHI", ""), 0x10, 4, 0, true)],
        ],
    );
    (d, vacanza, nota)
}

#[test]
fn fat32_nomi_cartelle_e_contenuto() {
    let p = Prova::nuova();
    let (d, vacanza, nota) = disco32();
    let v = volume(d.0);
    assert!(v.fat.is_some() && v.cluster == 4096 && v.cluster_totali == TOTALI as u64);
    let t = tutti(&v, true);
    let nomi: Vec<_> = t.iter().map(|c| (c.cartella.as_str(), c.nome.as_str(), c.stato)).collect();
    assert_eq!(t.len(), 4, "{nomi:?}");
    let f = quello(&t, "Vacanza 2025.jpg");
    assert_eq!((f.cartella.as_str(), f.cartella_certa, f.stato, f.byte), ("FOTO", true, Stato::Intero, 6000));
    assert_eq!(f.modificato, Some(chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap().and_hms_opt(10, 30, 0).unwrap().and_utc().timestamp()));
    let s = salva(&v, f, &p.d, true, None).unwrap();
    assert_eq!(s.dove, p.d.join("FOTO").join("Vacanza 2025.jpg"));
    assert_eq!(std::fs::read(&s.dove).unwrap(), vacanza);
    // senza nome lungo: la prima lettera e' persa
    let n = quello(&t, "_OTE.TXT");
    assert_eq!((n.cartella.as_str(), n.stato), ("FOTO", Stato::Intero));
    assert_eq!(std::fs::read(salva(&v, n, &p.d, true, None).unwrap().dove).unwrap(), nota);
    // il posto e' di un file vivo
    assert_eq!(quello(&t, "_ERSO.BIN").stato, Stato::Perso);
    // dentro una cartella cancellata
    let a = quello(&t, "A.TXT");
    assert_eq!((a.cartella.as_str(), a.stato, a.byte), ("_ECCHI", Stato::Intero, 50));
    assert_eq!(std::fs::read(salva(&v, a, &p.d, true, None).unwrap().dove).unwrap(), [b'x'; 50]);
}

#[test]
fn fat32_la_ricerca_profonda_trova_quello_senza_nome() {
    let (mut d, _, _) = disco32();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(60, 60).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    d.dati(100, &png);
    let v = volume(d.0);
    let gia = tutti(&v, true);
    let mut p = Profondo::nuovo(&v, &gia, true).unwrap();
    p.avanti(None, None).unwrap();
    assert!(p.finita());
    let f = p.file();
    let f = f.iter().find(|c| c.nome.ends_with(".png")).unwrap_or_else(|| panic!("{:?}", f.iter().map(|c| &c.nome).collect::<Vec<_>>()));
    assert_eq!((f.byte, f.stato), (png.len() as u64, Stato::Intero));
    // quello che sta ancora in una cartella non si ripete
    assert!(p.file().iter().all(|c| c.nome != "Vacanza 2025.jpg"));
}

#[test]
fn fat32_strutture_rotte_non_fanno_cadere_niente() {
    // cartella che gira su se stessa, nome senza fine, cluster fuori dal disco
    let mut d = Fat32::nuovo();
    d.catena(&[3]);
    d.cartella(2, &[vec![voce32(corto("GIRO", ""), 0x10, 2, 0, false)], vec![voce32(corto("FUORI", "TXT"), 0, 70_000, 10, true)], vec![voce32(corto("ZERO", "TXT"), 0, 5, 0, true)]]);
    assert!(tutti(&volume(d.0.clone()), true).is_empty());
    // un disco con la tabella troncata o il settore di avvio rotto si rifiuta
    let mut r = d.0.clone();
    scrivi(&mut r, 36, &1u32.to_le_bytes());
    assert!(Volume::apri(Arc::new(r)).is_err());
    let mut r = d.0.clone();
    r[13] = 3;
    assert!(Volume::apri(Arc::new(r)).is_err());
    assert!(Volume::apri(Arc::new(vec![0u8; 4096])).is_err());
}

// ---- exFAT ----

const E_DATI: usize = 32 * 512;

struct ExFat(Vec<u8>);

impl ExFat {
    fn nuovo(usati: &[usize]) -> Self {
        let mut i = vec![0u8; (32 + TOTALI * 8) * 512];
        scrivi(&mut i, 3, b"EXFAT   ");
        scrivi(&mut i, 80, &24u32.to_le_bytes());
        scrivi(&mut i, 84, &4u32.to_le_bytes());
        scrivi(&mut i, 88, &32u32.to_le_bytes());
        scrivi(&mut i, 92, &(TOTALI as u32).to_le_bytes());
        scrivi(&mut i, 96, &3u32.to_le_bytes());
        i[108] = 9;
        i[109] = 3;
        scrivi(&mut i, 510, &[0x55, 0xaa]);
        // la mappa sta al cluster 2: un bit per cluster, dal 2
        let mut mappa = vec![0u8; TOTALI.div_ceil(8)];
        for c in [2usize, 3].iter().chain(usati) {
            mappa[(c - 2) / 8] |= 1 << ((c - 2) % 8);
        }
        scrivi(&mut i, E_DATI, &mappa);
        scrivi(&mut i, 24 * 512, &[0xf8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        ExFat(i)
    }

    fn dati(&mut self, cluster: usize, b: &[u8]) {
        scrivi(&mut self.0, E_DATI + (cluster - 2) * CLUSTER, b);
    }

    fn cartella(&mut self, cluster: usize, voci: &[Vec<[u8; 32]>]) {
        let b: Vec<u8> = voci.iter().flatten().flatten().copied().collect();
        self.dati(cluster, &b);
    }
}

fn gruppo(nome: &str, attr: u16, primo: usize, byte: u64, di_fila: bool, cancellato: bool) -> Vec<[u8; 32]> {
    let l = utf16(nome);
    let nomi = l.len().div_ceil(15);
    let (p, s, n) = if cancellato { (0x05, 0x40, 0x41) } else { (0x85, 0xc0, 0xc1) };
    let mut a = [0u8; 32];
    a[0] = p;
    a[1] = (1 + nomi) as u8;
    scrivi(&mut a, 4, &attr.to_le_bytes());
    scrivi(&mut a, 12, &((u32::from(DATA) << 16) | u32::from(ORA)).to_le_bytes());
    let mut f = [0u8; 32];
    f[0] = s;
    f[1] = if di_fila { 3 } else { 1 };
    f[3] = l.len() as u8;
    scrivi(&mut f, 8, &byte.to_le_bytes());
    scrivi(&mut f, 20, &(primo as u32).to_le_bytes());
    scrivi(&mut f, 24, &byte.to_le_bytes());
    let mut v = vec![a, f];
    for k in 0..nomi {
        let mut e = [0u8; 32];
        e[0] = n;
        for (j, x) in l[k * 15..(k * 15 + 15).min(l.len())].iter().enumerate() {
            scrivi(&mut e, 2 + j * 2, &x.to_le_bytes());
        }
        v.push(e);
    }
    v
}

fn bitmap() -> Vec<[u8; 32]> {
    let mut e = [0u8; 32];
    e[0] = 0x81;
    scrivi(&mut e, 20, &2u32.to_le_bytes());
    scrivi(&mut e, 24, &(TOTALI.div_ceil(8) as u64).to_le_bytes());
    vec![e]
}

fn disco_ex() -> (ExFat, Vec<u8>, Vec<u8>) {
    // usati: cartella FOTO (5) e il file vivo (6)
    let mut d = ExFat::nuovo(&[5, 6]);
    let vacanza = foto(6000, 3);
    let pezzi = finti(9000, 5);
    d.dati(20, &vacanza);
    d.dati(30, &pezzi);
    d.dati(6, &finti(100, 9));
    d.cartella(
        5,
        &[
            gruppo("Vacanza è bella.jpg", 0x20, 20, 6000, true, true),
            gruppo("frammentato.bin", 0x20, 30, 9000, false, true),
            gruppo("perso.bin", 0x20, 6, 100, true, true),
        ],
    );
    d.cartella(3, &[bitmap(), gruppo("Foto", 0x10, 5, CLUSTER as u64, true, false), gruppo("vivo.txt", 0x20, 6, 100, true, false)]);
    (d, vacanza, pezzi)
}

#[test]
fn exfat_nomi_cartelle_e_contenuto() {
    let p = Prova::nuova();
    let (d, vacanza, pezzi) = disco_ex();
    let v = volume(d.0);
    assert!(v.fat.is_some() && v.cluster == 4096);
    let t = tutti(&v, true);
    let nomi: Vec<_> = t.iter().map(|c| (c.cartella.as_str(), c.nome.as_str(), c.stato)).collect();
    assert_eq!(t.len(), 3, "{nomi:?}");
    let f = quello(&t, "Vacanza è bella.jpg");
    assert_eq!((f.cartella.as_str(), f.stato, f.byte), ("Foto", Stato::Intero, 6000));
    assert_eq!(std::fs::read(salva(&v, f, &p.d, true, None).unwrap().dove).unwrap(), vacanza);
    // senza la tabella dei cluster si suppone di fila: qui e' vero
    let g = quello(&t, "frammentato.bin");
    assert_eq!(g.stato, Stato::Intero);
    assert_eq!(std::fs::read(salva(&v, g, &p.d, true, None).unwrap().dove).unwrap(), pezzi);
    assert_eq!(quello(&t, "perso.bin").stato, Stato::Perso);
}

#[test]
fn exfat_ricerca_profonda_e_dischi_rotti() {
    let (mut d, _, _) = disco_ex();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(50, 50).write_to(&mut png, image::ImageFormat::Png).unwrap();
    d.dati(100, &png.into_inner());
    let v = volume(d.0.clone());
    let mut p = Profondo::nuovo(&v, &tutti(&v, true), true).unwrap();
    p.avanti(None, None).unwrap();
    assert!(p.file().iter().any(|c| c.nome.ends_with(".png")));
    // niente mappa dei cluster, o una mappa fuori dal disco
    let mut r = d.0.clone();
    r[E_DATI + 3 * CLUSTER - 4096..][..32].fill(0xaa);
    r[96] = 9;
    assert!(Volume::apri(Arc::new(r)).is_err());
    let mut r = d.0.clone();
    r[108] = 20;
    assert!(Volume::apri(Arc::new(r)).is_err());
}

#[test]
fn la_lettura_veloce_di_ntfs_rifiuta_fat() {
    let v = volume(disco32().0.0);
    assert!(super::albero(&v, std::path::Path::new("E:\\"), true, None, None).is_err());
}

/// `ORGANIZER_PROVA_NTFS=<cartella> cargo test ... fat_dal_vero -- --ignored --nocapture`
#[test]
#[ignore = "serve l'immagine di prove/crea_immagine_fat.sh"]
fn fat_dal_vero() {
    let Some(base) = crate::ambiente::variabile_piena("ORGANIZER_PROVA_NTFS").map(PathBuf::from) else { panic!("ORGANIZER_PROVA_NTFS") };
    for img in ["fat32.img", "exfat.img"] {
        let p = Prova::nuova();
        let v = super::apri_immagine(&base.join(img)).unwrap();
        let via = std::time::Instant::now();
        let t = tutti(&v, true);
        println!("{img}: {} file in {:?}", t.len(), via.elapsed());
        let mut errori = Vec::new();
        super::salva_tutti(&v, &t, &p.d, true, &mut errori, None, None);
        assert!(errori.is_empty(), "{errori:?}");
        let (mut veloci, mut male) = (0, Vec::new());
        let vero = base.join("veri");
        for f in crate::sicuro::tutti(&vero, true, None).filter(|x| x.is_file()) {
            let rel = f.strip_prefix(&vero).unwrap();
            if std::fs::read(p.d.join(rel)).is_ok_and(|m| m == std::fs::read(&f).unwrap()) { veloci += 1 } else { male.push(rel.to_path_buf()) }
        }
        let mut prof = Profondo::nuovo(&v, &t, true).unwrap();
        prof.avanti(None, None).unwrap();
        println!("{img}: {veloci} identici con la ricerca veloce, {} in piu' con la profonda; mancano {male:?}", prof.file().len());
        let q = p.d.join("profondo");
        let mut e = Vec::new();
        super::salva_tutti(&v, &prof.file(), &q, true, &mut e, None, None);
        let tutto: Vec<Vec<u8>> = crate::sicuro::tutti(&q, true, None).filter(|x| x.is_file()).map(|x| std::fs::read(x).unwrap()).collect();
        let ancora: Vec<_> = male.iter().filter(|m| !tutto.contains(&std::fs::read(vero.join(m)).unwrap())).collect();
        println!("{img}: non ritrovati da nessuno dei due: {ancora:?}");
        assert!(veloci > 0 && matches!(t.first().map(|c| &c.dati), Some(Dati::Fuori(_))));
    }
}

/// Dopo una formattazione veloce le cartelle non ci sono piu': resta solo il contenuto.
#[test]
#[ignore = "serve l'immagine di prove/crea_immagine_fat.sh"]
fn fat_formattata_dal_vero() {
    let Some(base) = crate::ambiente::variabile_piena("ORGANIZER_PROVA_NTFS").map(PathBuf::from) else { panic!("ORGANIZER_PROVA_NTFS") };
    let p = Prova::nuova();
    let v = super::apri_immagine(&base.join("formattata.img")).unwrap();
    let t = tutti(&v, true);
    let via = std::time::Instant::now();
    let mut prof = Profondo::nuovo(&v, &t, true).unwrap();
    prof.avanti(None, None).unwrap();
    println!("{} dalla ricerca veloce, {} dalla profonda in {:?}", t.len(), prof.file().len(), via.elapsed());
    let mut e = Vec::new();
    super::salva_tutti(&v, &prof.file(), &p.d, true, &mut e, None, None);
    let tutto: Vec<Vec<u8>> = crate::sicuro::tutti(&p.d, true, None).filter(|x| x.is_file()).map(|x| std::fs::read(x).unwrap()).collect();
    let vero = base.join("veri");
    let (mut si, mut no) = (0, Vec::new());
    for f in crate::sicuro::tutti(&vero, true, None).filter(|x| x.is_file()) {
        if tutto.contains(&std::fs::read(&f).unwrap()) { si += 1 } else { no.push(f.strip_prefix(&vero).unwrap().to_path_buf()) }
    }
    println!("{si} file identici, non ritrovati: {no:?}");
    assert!(t.is_empty() && si > 25);
}

#[test]
fn exfat_tabella_a_giro_e_gruppi_rotti_non_bloccano_niente() {
    let mut d = ExFat::nuovo(&[]);
    // la tabella dei cluster gira: 30 -> 32 -> 30
    scrivi(&mut d.0, 24 * 512 + 30 * 4, &32u32.to_le_bytes());
    scrivi(&mut d.0, 24 * 512 + 32 * 4, &30u32.to_le_bytes());
    d.dati(40, b"dieci byte");
    let mut rotto = [0u8; 32];
    rotto[0] = 0x85; // nessuna voce secondaria
    d.cartella(3, &[bitmap(), vec![rotto], gruppo("ciclo.bin", 0x20, 30, 1 << 40, false, true), gruppo("ok.txt", 0x20, 40, 10, true, true)]);
    let via = std::time::Instant::now();
    let t = tutti(&volume(d.0), true);
    assert!(via.elapsed().as_secs() < 5);
    // dopo il gruppo rotto la cartella si legge ancora; un file piu' lungo del disco non e' intero
    assert_eq!(quello(&t, "ok.txt").stato, Stato::Intero);
    assert_ne!(quello(&t, "ciclo.bin").stato, Stato::Intero);
}

#[test]
fn fat32_nome_lungo_con_somma_sbagliata_e_cartelle_ripetute() {
    let mut d = Fat32::nuovo();
    d.dati(20, &foto(100, 1));
    let mut nome = con_nome("Vacanza 2025.jpg", corto("VACANZ~1", "JPG"), 0, 20, 100, true);
    // i pezzi del nome non sono di questa voce
    for e in nome.iter_mut().take(1) {
        e[13] ^= 1;
    }
    // tante voci che portano alla stessa cartella: si legge una volta sola
    let mut voci = vec![nome];
    for _ in 0..200 {
        voci.push(vec![voce32(corto("DOPPIA", ""), 0x10, 3, 0, false)]);
    }
    d.cartella(2, &voci);
    d.catena(&[3]);
    d.cartella(3, &[punti(3, 2), vec![voce32(corto("N", "TXT"), 0, 21, 10, true)]]);
    let t = tutti(&volume(d.0), true);
    assert_eq!(t.iter().filter(|c| c.nome == "_.TXT" && c.cartella == "DOPPIA").count(), 1, "{t:?}");
    assert_eq!(quello(&t, "_ACANZ~1.JPG").cartella, "");
}

#[test]
fn si_riconosce_il_disco_scritto_in_tanti_modi() {
    use super::volume::{apri_scelto, lettera_di};
    for (testo, lettera) in [("c:", Some('C')), ("D", Some('D')), ("E:\\", Some('E')), (r"\\.\F:", Some('F')), (r"\\?\g:", Some('G')), ("foto.img", None), (r"\\.\PhysicalDrive0", None)] {
        assert_eq!(lettera_di(testo), lettera, "{testo}");
    }
    // un disco fisico o un volume per nome non e' un file e non si apre da qui
    assert!(apri_scelto(r"\\.\PhysicalDrive0").is_err());
    assert!(apri_scelto(r"\\?\Volume{00000000-0000-0000-0000-000000000000}").is_err());
}
