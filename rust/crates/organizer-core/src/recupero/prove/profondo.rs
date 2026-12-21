// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del recupero profondo: file veri nascosti nello spazio libero di un disco finto.

use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::Arc;

use super::disco_finto::{CLUSTER, CLUSTER_TUTTI, Disco, IN_USO, attributo, fuori, nome};
use super::{Cancellato, Giudizio, Profondo, Scelte, Stato, Volume, anteprima, cerca, salva};
use crate::base::Ferma;
use crate::prova::Prova;

fn foto(formato: image::ImageFormat, lato: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(lato, lato, |x, y| image::Rgb([((x * 7) ^ (y * 3)) as u8, (x * y) as u8, (x + y * 5) as u8]));
    let mut b = Cursor::new(Vec::new());
    img.write_to(&mut b, formato).unwrap();
    b.into_inner()
}

fn archivio(nomi: &[&str], in_coda: bool) -> Vec<u8> {
    let mut b = Cursor::new(Vec::new());
    let opz = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    if in_coda {
        // misure scritte dopo i dati, come fa chi scrive senza poter tornare indietro
        let mut z = zip::ZipWriter::new_stream(&mut b);
        for n in nomi {
            z.start_file(*n, opz).unwrap();
            z.write_all(&[b'x'; 5000]).unwrap();
        }
        z.finish().unwrap();
    } else {
        let mut z = zip::ZipWriter::new(&mut b);
        for n in nomi {
            z.start_file(*n, opz).unwrap();
            z.write_all(&[b'x'; 5000]).unwrap();
        }
        z.finish().unwrap();
    }
    b.into_inner()
}

fn atomo(tipo: &[u8; 4], n: usize) -> Vec<u8> {
    let mut b = (n as u32 + 8).to_be_bytes().to_vec();
    b.extend(tipo);
    b.resize(n + 8, 0x11);
    b
}

fn video() -> Vec<u8> {
    let mut b = b"\0\0\0\x14ftypisom\0\0\0\0isom".to_vec();
    b.extend(atomo(b"mdat", 30_000));
    b.extend(atomo(b"moov", 700));
    b
}

fn volume(d: Disco) -> Volume {
    Volume::apri(Arc::new(d.0)).unwrap()
}

fn profondo(v: &Volume, gia: &[Cancellato]) -> Vec<Cancellato> {
    let mut p = Profondo::nuovo(v, gia, true).unwrap();
    p.avanti(None, None).unwrap();
    assert!(p.finita() && p.percento() == 100);
    p.file()
}

fn tipi(v: &[Cancellato]) -> Vec<(&str, u64, Stato)> {
    v.iter().map(|c| (c.cartella.as_str(), c.byte, c.stato)).collect()
}

#[test]
fn file_interi_dal_solo_contenuto() {
    let p = Prova::nuova();
    use image::ImageFormat as F;
    let pdf = [b"%PDF-1.4\n%%EOF\n altra parte\n".to_vec(), vec![b'a'; 9000], b"\nstartxref\n0\n%%EOF\n".to_vec()].concat();
    let veri: Vec<(&str, Vec<u8>)> = vec![
        ("jpg", foto(F::Jpeg, 200)),
        ("png", foto(F::Png, 90)),
        ("gif", foto(F::Gif, 60)),
        ("bmp", foto(F::Bmp, 60)),
        ("docx", archivio(&["[Content_Types].xml", "word/document.xml"], false)),
        ("zip", archivio(&["uno.txt", "due.txt"], true)),
        ("mp4", video()),
        ("pdf", pdf),
    ];
    let mut d = Disco::nuovo();
    let mut dove = 30;
    for (_, b) in &veri {
        d.scrivi(dove, b);
        dove += b.len().div_ceil(CLUSTER) + 1;
    }
    let v = volume(d);
    let t = profondo(&v, &[]);
    assert_eq!(t.len(), veri.len(), "{:?}", tipi(&t));
    for (est, b) in &veri {
        let c = t.iter().find(|c| c.cartella == *est).unwrap_or_else(|| panic!("manca {est}: {:?}", tipi(&t)));
        assert_eq!((c.byte, c.stato), (b.len() as u64, Stato::Intero), "{est}");
        let s = salva(&v, c, &p.d, true, None).unwrap();
        assert!(std::fs::read(&s.dove).unwrap() == *b, "{est}");
        // il PDF di prova non ha pagine vere: giustamente non si apre
        assert_eq!(s.giudizio, if *est == "pdf" { Giudizio::Rovinato } else { Giudizio::Buono }, "{est}");
    }
    let (largo, alto, punti) = anteprima(&v, t.iter().find(|c| c.cartella == "jpg").unwrap(), 50).unwrap();
    assert_eq!((largo, alto, punti.len()), (50, 50, 10_000));
    assert!(anteprima(&v, t.iter().find(|c| c.cartella == "zip").unwrap(), 50).is_none());
}

#[test]
fn attorno_a_un_file_vivo_e_senza_doppioni() {
    let p = Prova::nuova();
    let b = foto(image::ImageFormat::Png, 120);
    assert!(b.len() > 4 * CLUSTER);
    let mut d = Disco::nuovo();
    // due cluster, poi un file ancora vivo, poi il resto
    d.scrivi(60, &b[..2 * CLUSTER]);
    d.scrivi(62, &vec![0x55; 3 * CLUSTER]);
    d.occupa(62, 3);
    d.scrivi(65, &b[2 * CLUSTER..]);
    // questo invece la ricerca veloce lo trova col suo nome
    let j = foto(image::ImageFormat::Jpeg, 80);
    d.scrivi(200, &j);
    let n = j.len().div_ceil(CLUSTER) as u8;
    d.registro(40, 2, 0, 0, &[nome("gatto.jpg", 5, 5, 1), fuori(0, &[(Some(200), n)], j.len() as u64, j.len() as u64, 0)]);
    // un file vivo non si guarda mai, anche se e' una foto
    d.scrivi(300, &j);
    d.occupa(300, usize::from(n));
    d.registro(41, 2, IN_USO, 0, &[nome("viva.jpg", 5, 5, 1), attributo(0x80, "", b"x")]);
    let v = volume(d);
    let gia = cerca(&v, Scelte { assaggia: true }, None, None).unwrap().file;
    assert_eq!(gia.len(), 1);
    let t = profondo(&v, &gia);
    assert_eq!(tipi(&t), [("png", b.len() as u64, Stato::Intero)]);
    let s = salva(&v, &t[0], &p.d, false, None).unwrap();
    assert!(std::fs::read(&s.dove).unwrap() == b && s.giudizio == Giudizio::Buono);
    assert_eq!(profondo(&v, &[]).len(), 2);
}

#[test]
fn una_foto_interrotta_e_dichiarata_incerta() {
    let p = Prova::nuova();
    let b = foto(image::ImageFormat::Jpeg, 300);
    let mut d = Disco::nuovo();
    d.scrivi(50, &b[..3 * CLUSTER]);
    d.scrivi(53, &[0xff, 0x01].repeat(CLUSTER / 2));
    let v = volume(d);
    let t = profondo(&v, &[]);
    assert_eq!((t.len(), t[0].stato), (1, Stato::Incerto));
    assert!(t[0].byte.abs_diff(3 * CLUSTER as u64) < 2);
    let s = salva(&v, &t[0], &p.d, false, None).unwrap();
    assert!(s.dove.is_file());
}

#[test]
fn si_ferma_e_riprende() {
    let mut d = Disco::nuovo();
    d.scrivi(100, &foto(image::ImageFormat::Png, 60));
    let v = volume(d);
    let mut p = Profondo::nuovo(&v, &[], false).unwrap();
    let ferma = Ferma::nuovo();
    ferma.ferma();
    p.avanti(Some(&ferma), None).unwrap();
    assert!(!p.finita() && p.percento() == 0 && p.file().is_empty());
    ferma.azzera();
    p.avanti(Some(&ferma), None).unwrap();
    assert!(p.finita() && p.file().len() == 1);
    // un disco senza niente di libero
    let mut d = Disco::nuovo();
    d.occupa(0, CLUSTER_TUTTI);
    assert!(profondo(&volume(d), &[]).is_empty());
}

/// Inizi veri e il resto a caso: nessun formato deve cadere o non finire.
#[test]
fn contenuti_rotti_non_fanno_cadere_niente() {
    use image::ImageFormat as F;
    const INIZI: &[&[u8]] = &[
        b"\xff\xd8\xff\xe0", b"\xff\xfb\x90\x64Xing", b"\x89PNG\r\n\x1a\n", b"GIF89a", b"RIFF\x40\x9c\0\0AVI ", b"RIFF\xff\xff\xff\xffWAVE",
        b"Rar!\x1a\x07\x01\0", b"Rar!\x1a\x07\0", b"%PDF-1.5 /Linearized /L 5000", b"PK\x03\x04", b"7z\xbc\xaf\x27\x1c", b"ID3\x03\0\0\0\0\0\x10",
        b"II*\0\x08\0\0\0", b"MM\0*\0\0\0\x08", b"fLaC\0\0\0\x22", b"OggS\0\x02", b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x09\0\0\0\x09\0\x08", b"SQLite format 3\0\x10\0",
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", b"\x30\x26\xb2\x75\x8e\x66\xcf\x11", b"\x1a\x45\xdf\xa3\x84webm\x18\x53\x80\x67\x01\xff\xff\xff\xff\xff\xff\xff",
        b"\0\0\0\x14ftypisom", b"\0\0\0\x01moov\xff\xff\xff\xff\xff\xff\xff\xf0", b"BM", b"\0\0\0\0\x47\x40\0",
    ];
    let mut seme = 12_345u32;
    let mut caso = move || {
        seme ^= seme << 13;
        seme ^= seme >> 17;
        seme ^= seme << 5;
        seme
    };
    let buoni = [foto(F::Jpeg, 60), foto(F::Png, 40), foto(F::Gif, 40), foto(F::Bmp, 30), foto(F::Tiff, 40), archivio(&["a", "b"], true), archivio(&["a"], false), video()];
    for giro in 0..60 {
        let mut d = Disco::nuovo();
        let mut c = 30;
        for i in INIZI {
            let mut b: Vec<u8> = (0..2 * CLUSTER).map(|_| if giro % 3 == 0 { (caso() >> 30) as u8 } else { (caso() >> 8) as u8 }).collect();
            b[..i.len()].copy_from_slice(i);
            d.scrivi(c, &b);
            c += 2;
        }
        for b in &buoni {
            let mut b = b.clone();
            for _ in 0..1 + giro / 6 {
                let k = 8 + caso() as usize % (b.len() - 8);
                b[k] = if giro % 2 == 0 { 0xff } else { caso() as u8 };
            }
            d.scrivi(c, &b);
            c += b.len().div_ceil(CLUSTER) + 1;
        }
        let v = volume(d);
        for c in profondo(&v, &[]) {
            assert!(c.byte > 0 && c.byte <= (CLUSTER * CLUSTER_TUTTI) as u64);
            let _ = anteprima(&v, &c, 20);
        }
    }
}

/// `ORGANIZER_PROVA_NTFS=<cartella> cargo test ... profondo_dal_vero -- --ignored --nocapture`
#[test]
#[ignore = "serve l'immagine di prove/crea_immagine_profonda.sh"]
fn profondo_dal_vero() {
    use std::collections::HashMap;
    let Some(base) = crate::ambiente::variabile_piena("ORGANIZER_PROVA_NTFS").map(PathBuf::from) else { panic!("ORGANIZER_PROVA_NTFS") };
    let p = Prova::nuova();
    let v = super::apri_immagine(&base.join("ntfs.img")).unwrap();
    let via = std::time::Instant::now();
    let t = profondo(&v, &[]);
    println!("{} file in {:?}", t.len(), via.elapsed());
    let mut usciti = HashMap::new();
    for c in &t {
        let s = salva(&v, c, &p.d, true, None).unwrap();
        usciti.insert(std::fs::read(&s.dove).unwrap(), (c.nome.clone(), c.stato, s.giudizio));
    }
    let mut mancano = 0;
    let mut veri: Vec<PathBuf> = crate::sicuro::tutti(&base.join("veri"), true, None).filter(|x| x.is_file()).collect();
    veri.sort();
    for vero in veri {
        let b = std::fs::read(&vero).unwrap();
        let chi = usciti.remove(&b);
        println!("{:<22} {:>9}  {chi:?}", crate::base::nome(&vero), b.len());
        // i file piccolissimi stanno dentro la MFT, non nello spazio libero
        mancano += usize::from(chi.is_none() && b.len() > 700);
    }
    for (b, chi) in &usciti {
        println!("IN PIU' {:>9} {chi:?}", b.len());
    }
    assert_eq!(mancano, 0);
}
