// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il minimo dei formati di Source 2 che serve al negozio: l'archivio VPK (versione 1 e 2) e le immagini `.vtex_c`
//! (DXT5 o BGRA senza compressione). Sola lettura; un file rotto da' «niente», mai un panico.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const FIRMA: u32 = 0x55aa_1234;
/// L'elenco dei file di Dota 2 pesa 22 MB.
const ALBERO: u32 = 64 * 1024 * 1024;
/// Il piu' grosso che si legge (i testi di una lingua: 4,4 MB).
const VOCE: u64 = 24 * 1024 * 1024;

struct Voce {
    archivio: u16,
    da: u32,
    lungo: u32,
    inizio: Vec<u8>,
}

pub struct Vpk {
    cartella: PathBuf,
    dati: u64,
    voci: HashMap<String, Voce>,
}

struct Lettore<'a>(&'a [u8]);

impl<'a> Lettore<'a> {
    fn byte(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn testo(&mut self) -> Option<&'a [u8]> {
        let fine = self.0.iter().position(|b| *b == 0)?;
        let t = self.byte(fine)?;
        self.byte(1)?;
        Some(t)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.byte(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.byte(4)?.try_into().ok()?))
    }
}

impl Vpk {
    /// Apre `pak01_dir.vpk` tenendo solo i file che `serve` chiede.
    pub fn apri(indice: &Path, serve: &dyn Fn(&str) -> bool) -> Option<Vpk> {
        let mut f = File::open(indice).ok()?;
        let mut testata = [0; 12];
        f.read_exact(&mut testata).ok()?;
        let mut t = Lettore(&testata);
        let (firma, versione, albero) = (t.u32()?, t.u32()?, t.u32()?);
        if firma != FIRMA || !(1..=2).contains(&versione) || albero > ALBERO {
            return None;
        }
        let lunga = if versione == 2 { 28 } else { 12 };
        f.seek(SeekFrom::Start(lunga)).ok()?;
        let mut elenco = Vec::new();
        f.take(u64::from(albero)).read_to_end(&mut elenco).ok()?;
        let mut l = Lettore(&elenco);
        let mut voci = HashMap::new();
        // tipo, cartella, nome: ogni livello finisce con un testo vuoto
        loop {
            let tipo = l.testo()?;
            if tipo.is_empty() {
                break;
            }
            loop {
                let cartella = l.testo()?;
                if cartella.is_empty() {
                    break;
                }
                loop {
                    let nome = l.testo()?;
                    if nome.is_empty() {
                        break;
                    }
                    l.u32()?;
                    let prima = l.u16()?;
                    let archivio = l.u16()?;
                    let da = l.u32()?;
                    let lungo = l.u32()?;
                    l.u16()?;
                    let inizio = l.byte(prima.into())?;
                    let intero = format!("{}/{}.{}", String::from_utf8_lossy(cartella), String::from_utf8_lossy(nome), String::from_utf8_lossy(tipo));
                    if serve(&intero) {
                        voci.insert(intero, Voce { archivio, da, lungo, inizio: inizio.to_vec() });
                    }
                }
            }
        }
        Some(Vpk { cartella: indice.parent()?.to_path_buf(), dati: lunga + u64::from(albero), voci })
    }

    pub fn leggi(&self, nome: &str) -> Option<Vec<u8>> {
        let v = self.voci.get(nome)?;
        if u64::from(v.lungo) + v.inizio.len() as u64 > VOCE {
            return None;
        }
        let mut out = v.inizio.clone();
        if v.lungo > 0 {
            // 0x7fff = dentro l'indice stesso, dopo l'elenco
            let (file, da) = if v.archivio == 0x7fff {
                (self.cartella.join("pak01_dir.vpk"), self.dati + u64::from(v.da))
            } else {
                (self.cartella.join(format!("pak01_{:03}.vpk", v.archivio)), u64::from(v.da))
            };
            let mut f = File::open(file).ok()?;
            f.seek(SeekFrom::Start(da)).ok()?;
            let prima = out.len();
            f.take(v.lungo.into()).read_to_end(&mut out).ok()?;
            if out.len() - prima != v.lungo as usize {
                return None;
            }
        }
        Some(out)
    }
}

const DXT5: u8 = 2;
const BGRA: u8 = 28;
/// Le icone sono 88×64: molto oltre non e' un'icona.
const LATO: usize = 512;

/// Un'immagine `.vtex_c` come (larghezza, altezza, RGBA). I punti stanno in fondo al file, dopo la testata della
/// risorsa: con piu' misure la piu' grande e' l'ultima. I formati che non si conoscono, o compressi, danno «niente».
pub fn immagine(d: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let numero = |da: usize| Some(u32::from_le_bytes(d.get(da..da.checked_add(4)?)?.try_into().ok()?) as usize);
    let corto = |da: usize| Some(u16::from_le_bytes(d.get(da..da.checked_add(2)?)?.try_into().ok()?) as usize);
    let testata = numero(0)?;
    let blocchi = 8usize.checked_add(numero(8)?)?;
    let quanti = numero(12)?.min(32);
    let dati = (0..quanti).find_map(|i| {
        let b = blocchi.checked_add(i * 12)?;
        (d.get(b..b.checked_add(4)?)? == b"DATA").then(|| (b + 4).checked_add(numero(b + 4)?))?
    })?;
    let largo = corto(dati.checked_add(20)?)?;
    let alto = corto(dati.checked_add(22)?)?;
    let formato = *d.get(dati.checked_add(26)?)?;
    if !(1..=LATO).contains(&largo) || !(1..=LATO).contains(&alto) {
        return None;
    }
    let lungo = match formato {
        DXT5 => largo.div_ceil(4) * alto.div_ceil(4) * 16,
        BGRA => largo * alto * 4,
        _ => return None,
    };
    let inizio = d.len().checked_sub(lungo).filter(|x| *x >= testata)?;
    let punti = d.get(inizio..)?;
    let mut rgba = vec![0u8; largo * alto * 4];
    if formato == BGRA {
        for (a, &[b, g, r, al]) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(punti.as_chunks::<4>().0) {
            *a = [r, g, b, al];
        }
    } else {
        for (n, blocco) in punti.as_chunks::<16>().0.iter().enumerate() {
            let (bx, by) = (n % largo.div_ceil(4) * 4, n / largo.div_ceil(4) * 4);
            for (i, p) in dxt5(blocco).iter().enumerate() {
                let (x, y) = (bx + i % 4, by + i / 4);
                if x < largo
                    && y < alto
                    && let Some(q) = rgba.get_mut((y * largo + x) * 4..(y * largo + x) * 4 + 4)
                {
                    q.copy_from_slice(p);
                }
            }
        }
        // Valve mette in certe texture il colore come luminanza + due differenze: lo dice il nome del filtro nel file
        if d.windows(5).any(|w| w == b"YCoCg") {
            for p in rgba.as_chunks_mut::<4>().0 {
                *p = ycocg(*p);
            }
        }
    }
    Some((u32::try_from(largo).ok()?, u32::try_from(alto).ok()?, rgba))
}

fn ycocg([r, g, b, y]: [u8; 4]) -> [u8; 4] {
    let scala = i32::from(b >> 3) + 1;
    let (co, cg) = ((i32::from(r) - 128) / scala, (i32::from(g) - 128) / scala);
    let y = i32::from(y);
    let taglia = |v: i32| v.clamp(0, 255) as u8;
    [taglia(y + co - cg), taglia(y + cg), taglia(y - co - cg), 255]
}

#[allow(clippy::indexing_slicing)] // indici fissi su vettori di misura fissa, mascherati
fn dxt5(b: &[u8; 16]) -> [[u8; 4]; 16] {
    let (a0, a1) = (u32::from(b[0]), u32::from(b[1]));
    let mut alfa = [a0, a1, 0, 0, 0, 0, 0, 255];
    let passi = if a0 > a1 { 7 } else { 5 };
    for i in 1..passi {
        alfa[i as usize + 1] = ((passi - i) * a0 + i * a1) / passi;
    }
    let bit_alfa = b[2..8].iter().rev().fold(0u64, |n, x| n << 8 | u64::from(*x));
    let colore = |da: usize| {
        let c = u16::from_le_bytes([b[da], b[da + 1]]);
        let (r, g, bl) = (u32::from(c >> 11), u32::from(c >> 5 & 63), u32::from(c & 31));
        [r << 3 | r >> 2, g << 2 | g >> 4, bl << 3 | bl >> 2]
    };
    let (c0, c1) = (colore(8), colore(10));
    let in_mezzo = |x: u32, y: u32| std::array::from_fn(|i| (x * c0[i] + y * c1[i]) / 3);
    let colori: [[u32; 3]; 4] = [c0, c1, in_mezzo(2, 1), in_mezzo(1, 2)];
    let bit = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    std::array::from_fn(|i| {
        let [r, g, bl] = colori[(bit >> (2 * i) & 3) as usize];
        [r as u8, g as u8, bl as u8, alfa[(bit_alfa >> (3 * i) & 7) as usize] as u8]
    })
}
