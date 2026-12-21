// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Riconosce un file dal suo contenuto e ne trova la fine, percorrendo le strutture del formato.
//! Serve quando il disco non ricorda piu' nome, cartella e misura.
//!
//! Ogni formato e' una funzione: parte dal primo byte e restituisce la misura, oppure `None` se
//! quell'inizio era un caso. I dati vengono da un disco qualsiasi: nessun valore e' creduto.

use super::ntfs::{u16_da, u32_da, u64_da};
use super::profondo::Occhio;

/// Dove finisce un file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fine {
    pub est: &'static str,
    pub byte: u64,
    /// Le strutture tornano fino in fondo. Falso: la misura e' probabile, o il file si interrompe.
    pub certo: bool,
}

impl Fine {
    /// Quello che comincia qui dentro fa parte di questo file. Un flusso TV e' pieno di pacchetti
    /// che sembrano un inizio: anche se la fine e' incerta, il suo corpo non e' un altro file.
    pub fn copre(&self) -> bool {
        self.certo || matches!(self.est, "ts" | "m2ts")
    }
}

type Formato = fn(&mut Occhio) -> Option<Fine>;

const fn fine(est: &'static str, byte: u64, certo: bool) -> Option<Fine> {
    Some(Fine { est, byte, certo })
}

fn be16(b: [u8; 2]) -> u64 {
    u64::from(u16::from_be_bytes(b))
}
fn be32(b: [u8; 4]) -> u64 {
    u64::from(u32::from_be_bytes(b))
}
fn le32(b: [u8; 4]) -> u64 {
    u64::from(u32::from_le_bytes(b))
}

/// Il formato che comincia cosi'. `b`: almeno i primi 512 byte.
pub(super) fn riconosci(b: &[u8]) -> Option<Formato> {
    let a = |da: usize, s: &[u8]| b.get(da..da + s.len()) == Some(s);
    Some(match b.first()? {
        0xff if a(1, b"\xd8\xff") => jpeg,
        // musica senza etichetta iniziale: solo se il primo blocco dice d'essere il primo, altrimenti
        // ogni pezzo in mezzo a un MP3 sembrerebbe un MP3
        0xff if b.get(1).is_some_and(|x| x & 0xe0 == 0xe0) && b.get(..200)?.windows(4).any(|w| matches!(w, b"Xing" | b"Info" | b"VBRI")) => mp3,
        0x89 if a(1, b"PNG\r\n\x1a\n") => png,
        b'G' if a(1, b"IF87a") || a(1, b"IF89a") => gif,
        b'R' if a(1, b"IFF") && [b"WEBP", b"WAVE", b"AVI "].iter().any(|s| a(8, *s)) => riff,
        b'R' if a(1, b"ar!\x1a\x07\x01\0") => rar5,
        b'R' if a(1, b"ar!\x1a\x07\0") => rar4,
        b'%' if a(1, b"PDF-") => pdf,
        b'P' if a(1, b"K\x03\x04") => zip,
        b'7' if a(1, b"z\xbc\xaf\x27\x1c") => sette_zip,
        b'I' if a(1, b"D3") => mp3,
        b'I' if a(1, b"I*\0") => tiff,
        b'M' if a(1, b"M\0*") => tiff,
        b'f' if a(1, b"LaC") => flac,
        b'O' if a(1, b"ggS\0\x02") => ogg,
        b'8' if a(1, b"BPS\0") => psd,
        b'S' if a(1, b"QLite format 3\0") => sqlite,
        0xd0 if a(1, b"\xcf\x11\xe0\xa1\xb1\x1a\xe1") => ole,
        b'B' if a(1, b"M") && a(6, &[0; 4]) && a(15, &[0; 3]) => bmp,
        0x30 if a(1, b"\x26\xb2\x75\x8e\x66\xcf\x11") => asf,
        0x1a if a(1, b"\x45\xdf\xa3") => mkv,
        _ if a(4, b"ftyp") || a(4, b"moov") || a(4, b"wide") || a(4, b"mdat") => mp4,
        // il primo pacchetto elenca i programmi: cosi' non si prende un video dal mezzo
        0x47 if elenco_ts(b, 0) && a(188, b"G") && a(376, b"G") => ts,
        _ if elenco_ts(b, 4) && a(196, b"G") && a(388, b"G") => m2ts,
        _ => return None,
    })
}

/// Da `da` alla fine del settore ci sono solo zeri: e' come Windows riempie l'ultimo settore.
fn poi_zeri(o: &mut Occhio, da: u64) -> bool {
    let n = da.next_multiple_of(512) - da;
    // gia' a fine settore: non c'e' niente da provare
    if n == 0 {
        return false;
    }
    o.pezzo(da, n as usize).is_some_and(|b| b.iter().all(|x| *x == 0))
}

// --- immagini -------------------------------------------------------------------------------------

fn jpeg(o: &mut Occhio) -> Option<Fine> {
    let mut da = 2u64;
    let (mut misure, mut immagine, mut riempi) = (false, false, 0u32);
    loop {
        // dopo che l'immagine e' cominciata, un punto rotto vuol dire «interrotta», non «niente»
        let rotto = if immagine { fine("jpg", da, false) } else { None };
        let Some([0xff, segno]) = o.n::<2>(da) else { return rotto };
        match segno {
            0xff => {
                // riempimento: non piu' di qualche byte (una memoria svuotata e' tutta 0xff)
                riempi += 1;
                if riempi > 64 {
                    return rotto;
                }
                da += 1;
                continue;
            }
            0xd9 => return if immagine { fine("jpg", da + 2, true) } else { None },
            0xc0..=0xfe => {}
            _ => return rotto,
        }
        riempi = 0;
        let Some(lungo) = o.n(da + 2).map(be16).filter(|n| *n >= 2) else { return rotto };
        if matches!(segno, 0xc0..=0xcf) && !matches!(segno, 0xc4 | 0xc8 | 0xcc) {
            let Some([_, a, b, c, d]) = o.n(da + 4) else { return rotto };
            if [a, b] == [0, 0] || [c, d] == [0, 0] {
                return rotto;
            }
            misure = true;
        }
        da += 2 + lungo;
        if segno == 0xda {
            if !misure {
                return None;
            }
            immagine = true;
            da = dopo_i_punti(o, da)?;
        }
    }
}

/// Salta i dati compressi di un JPEG e si ferma al prossimo segno vero.
fn dopo_i_punti(o: &mut Occhio, mut da: u64) -> Option<u64> {
    loop {
        let b = o.resto(da)?;
        let Some(k) = b.iter().position(|x| *x == 0xff) else {
            da += b.len() as u64;
            continue;
        };
        da += k as u64;
        match o.n::<2>(da)? {
            [_, 0 | 0xd0..=0xd7] => da += 2,
            [_, 0xff] => da += 1,
            _ => return Some(da),
        }
    }
}

fn png(o: &mut Occhio) -> Option<Fine> {
    let (mut da, mut punti) = (8u64, false);
    loop {
        let rotto = if punti { fine("png", da, false) } else { None };
        let Some(lungo) = o.n(da).map(be32).filter(|n| *n < 1 << 31) else { return rotto };
        let Some(tipo) = o.n::<4>(da + 4).filter(|t| t.iter().all(u8::is_ascii_alphabetic)) else { return rotto };
        if da == 8 && (tipo != *b"IHDR" || lungo != 13) {
            return None;
        }
        // ogni blocco porta la sua prova
        if o.crc(da + 4, lungo + 4).is_none_or(|c| o.n(da + 8 + lungo).map(be32) != Some(u64::from(c))) {
            return rotto;
        }
        punti |= tipo == *b"IDAT";
        da += 12 + lungo;
        if tipo == *b"IEND" {
            return fine("png", da, true);
        }
    }
}

fn gif(o: &mut Occhio) -> Option<Fine> {
    let tavola = |b: u8| if b & 0x80 != 0 { 3u64 << ((b & 7) + 1) } else { 0 };
    let [segni] = o.n(10)?;
    let (mut da, mut punti) = (13 + tavola(segni), false);
    loop {
        let rotto = if punti { fine("gif", da, false) } else { None };
        match o.n::<1>(da) {
            Some([0x3b]) => return if punti { fine("gif", da + 1, true) } else { None },
            Some([0x2c]) => {
                let Some([s]) = o.n(da + 9) else { return rotto };
                da += 11 + tavola(s);
                punti = true;
            }
            Some([0x21]) => da += 2,
            _ => return rotto,
        }
        loop {
            let Some([n]) = o.n(da) else { return rotto };
            da += 1 + u64::from(n);
            if n == 0 {
                break;
            }
        }
    }
}

/// TIFF e le foto RAW fatte allo stesso modo: la fine e' il dato piu' lontano di cui si parla.
fn tiff(o: &mut Occhio) -> Option<Fine> {
    let grande = o.n::<1>(0)? == *b"M";
    let n2 = |b: &[u8], da: usize| Some(if grande { u16::from_be_bytes(b.get(da..da + 2)?.try_into().ok()?) } else { u16_da(b, da)? });
    let n4 = |b: &[u8], da: usize| {
        Some(u64::from(if grande { u32::from_be_bytes(b.get(da..da + 4)?.try_into().ok()?) } else { u32_da(b, da)? }))
    };
    let testa = o.pezzo(0, 12)?;
    let mut est = if testa.get(8..10) == Some(b"CR") { "cr2" } else { "tif" };
    // valori letti dalle tavole in tutto (4 milioni): un file costruito apposta non ne puo' leggere decine di GB
    let mut budget: usize = 1 << 22;
    let (mut tavole, mut viste) = (vec![n4(&testa, 4)?], Vec::new());
    let (mut tutto, mut punti) = (8u64, false);
    while let Some(da) = tavole.pop() {
        if da == 0 || viste.contains(&da) || viste.len() > 64 {
            continue;
        }
        viste.push(da);
        let buona = o.pezzo(da, 2).and_then(|b| n2(&b, 0)).filter(|n| (1..=512).contains(n));
        let Some(voci) = buona else {
            if viste.len() == 1 { return None } else { continue }
        };
        let lungo = usize::from(voci) * 12 + 4;
        let Some(b) = o.pezzo(da + 2, lungo) else { continue };
        tutto = tutto.max(da + 2 + lungo as u64);
        tavole.extend(n4(&b, lungo - 4));
        let (mut dove, mut quanto) = (Vec::new(), Vec::new());
        for v in b.as_chunks::<12>().0 {
            let (Some(segno), Some(tipo), Some(n)) = (n2(v, 0), n2(v, 2), n4(v, 4)) else { continue };
            let misura = match tipo {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => {
                    if viste.len() == 1 && tutto < 1 << 12 { return None } else { continue }
                }
            };
            let byte = n.saturating_mul(misura);
            let altrove = if byte > 4 { n4(v, 8) } else { None };
            if let Some(x) = altrove {
                tutto = tutto.max(x.saturating_add(byte));
            }
            let quanti = (n.min(1 << 18) as usize).min(budget);
            budget -= quanti;
            // i valori scritti nella voce o piu' in la', solo dove servono
            let valori = |o: &mut Occhio| -> Vec<u64> {
                let b = match altrove {
                    Some(x) => o.pezzo(x, quanti * misura as usize).unwrap_or_default(),
                    None => v.get(8..).unwrap_or_default().to_vec(),
                };
                (0..quanti).map_while(|i| if misura == 2 { n2(&b, i * 2).map(u64::from) } else { n4(&b, i * 4) }).collect()
            };
            match segno {
                // pezzi dell'immagine (strisce, quadrati, anteprima JPEG) e le loro misure
                0x111 | 0x144 | 0x201 => dove.extend(valori(o)),
                0x117 | 0x145 | 0x202 => quanto.extend(valori(o)),
                // altre tavole: immagini dentro l'immagine, dati dello scatto
                0x14a | 0x8769 if n < 64 => tavole.extend(valori(o)),
                0xc612 => est = "dng",
                0x10f if est == "tif" => {
                    est = match altrove.and_then(|x| o.n::<4>(x)).as_ref() {
                        Some(b"NIKO") => "nef",
                        Some(b"SONY") => "arw",
                        _ => est,
                    };
                }
                _ => {}
            }
        }
        punti |= !dove.is_empty();
        for (d, q) in dove.iter().zip(&quanto) {
            tutto = tutto.max(d.saturating_add(*q));
        }
    }
    if punti { fine(est, tutto, false) } else { None }
}

fn bmp(o: &mut Occhio) -> Option<Fine> {
    let h: [u8; 54] = o.n(0)?;
    let n4 = |da: usize| u32_da(&h, da).map(u64::from);
    let (byte, punti, testa) = (n4(2)?, n4(10)?, n4(14)?);
    let (largo, alto, bit) = (n4(18)?, u64::from(u32_da(&h, 22)?.cast_signed().unsigned_abs()), u64::from(u16_da(&h, 28)?));
    if !matches!(testa, 40 | 52 | 56 | 108 | 124) || !matches!(bit, 1 | 4 | 8 | 16 | 24 | 32) || largo > 1 << 20 || alto > 1 << 20 {
        return None;
    }
    // i conti devono tornare con le misure dell'immagine; quelle compresse (rare) si credono
    let atteso = punti + (largo * bit).div_ceil(32) * 4 * alto;
    let compresso = !matches!(n4(30)?, 0 | 3);
    let torna = byte >= atteso && byte <= atteso + 4;
    if torna || compresso && byte > punti { fine("bmp", byte, torna) } else { None }
}

fn psd(o: &mut Occhio) -> Option<Fine> {
    let grande = match o.n::<2>(4)? {
        [0, 1] => false,
        [0, 2] => true,
        _ => return None,
    };
    let canali = o.n(12).map(be16).filter(|n| (1..=56).contains(n))?;
    let (alto, largo) = (o.n(14).map(be32)?, o.n(18).map(be32)?);
    let bit = o.n(22).map(be16).filter(|n| matches!(n, 1 | 8 | 16 | 32))?;
    if alto == 0 || largo == 0 || alto > 300_000 || largo > 300_000 {
        return None;
    }
    let mut da = 26 + 4 + o.n(26).map(be32)?;
    da += 4 + o.n(da).map(be32)?;
    let livelli = if grande { u64::from_be_bytes(o.n(da)?) } else { o.n(da).map(be32)? };
    da = da.checked_add(livelli)?.checked_add(if grande { 8 } else { 4 })?;
    let righe = canali * alto;
    match o.n::<2>(da)? {
        [0, 0] => da += 2 + righe * (largo * bit).div_ceil(8),
        [0, 1] => {
            let voce = if grande { 4 } else { 2 };
            let tavola = o.pezzo(da + 2, usize::try_from(righe * voce).ok().filter(|n| *n < 64 << 20)?)?;
            let somma: u64 = tavola.chunks_exact(voce as usize).map(|c| c.iter().fold(0, |s, x| s << 8 | u64::from(*x))).sum();
            da += 2 + righe * voce + somma;
        }
        _ => return None,
    }
    fine(if grande { "psb" } else { "psd" }, da, livelli > 0)
}

// --- video e suono --------------------------------------------------------------------------------

fn riff(o: &mut Occhio) -> Option<Fine> {
    let est = match &o.n::<4>(8)? {
        b"WEBP" => "webp",
        b"WAVE" => "wav",
        _ => "avi",
    };
    let (mut inizio, mut certo) = (0u64, false);
    loop {
        let lungo = o.n(inizio + 4).map(le32)?;
        let tutto = inizio + 8 + lungo;
        let (mut da, mut salti) = (inizio + 12, 0);
        while da + 8 <= tutto {
            let buono = o.n::<4>(da).is_some_and(|t| t.iter().all(|c| (0x20..0x7f).contains(c)));
            let Some(n) = o.n(da + 4).map(le32).filter(|_| buono) else { break };
            salti += 1;
            da += 8 + n + (n & 1);
        }
        if salti == 0 {
            return if inizio == 0 { None } else { fine(est, inizio, false) };
        }
        // almeno un blocco trovato al suo posto dopo averne saltato un altro, e i conti tornano
        certo = (certo || salti > 1) && da.abs_diff(tutto) <= 1;
        // i video grandi sono piu' blocchi in fila
        if est == "avi" && o.n::<4>(tutto) == Some(*b"RIFF") && o.n::<4>(tutto + 8) == Some(*b"AVIX") {
            inizio = tutto;
            continue;
        }
        return fine(est, tutto, certo);
    }
}

fn mp4(o: &mut Occhio) -> Option<Fine> {
    let est = match (&o.n::<4>(4)?, &o.n::<4>(8)?) {
        (b"ftyp", b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc") => "heic",
        (b"ftyp", b"avif" | b"avis") => "avif",
        (b"ftyp", b"crx ") => "cr3",
        (b"ftyp", b"M4A ") => "m4a",
        (b"ftyp", b"M4B ") => "m4b",
        (b"ftyp", b"M4V ") => "m4v",
        (b"ftyp", [b'3', b'g', ..]) => "3gp",
        (b"ftyp", [b'q', b't', ..]) => "mov",
        (b"ftyp", _) => "mp4",
        _ => "mov",
    };
    let (mut da, mut indice, mut dati, mut ultimo) = (0u64, false, false, *b"    ");
    while let Some(tipo) = o.n::<4>(da + 4) {
        let noto = matches!(
            &tipo,
            b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"uuid" | b"meta" | b"moof" | b"mfra" | b"sidx" | b"styp" | b"pnot" | b"PICT" | b"udta" | b"emsg" | b"prft" | b"ssix"
        );
        let lungo = match o.n(da).map(be32) {
            Some(1) => u64::from_be_bytes(o.n(da + 8)?),
            Some(n) => n,
            None => break,
        };
        if !noto || lungo < 8 {
            break;
        }
        indice |= matches!(&tipo, b"moov" | b"meta" | b"moof");
        dati |= tipo == *b"mdat";
        ultimo = tipo;
        da = da.checked_add(lungo)?;
    }
    // se l'indice sta dopo i dati, trovarlo proprio li' prova che in mezzo non manca niente
    if indice && dati { fine(est, da, ultimo != *b"mdat") } else { None }
}

/// Un numero EBML: (valore, byte usati). `None` nel valore = «non si sa».
fn ebml(o: &mut Occhio, da: u64) -> Option<(Option<u64>, u64)> {
    let b: [u8; 8] = o.n(da)?;
    let n = b.first()?.leading_zeros() + 1;
    if n > 8 {
        return None;
    }
    let tutto = u64::from_be_bytes(b) >> (64 - 8 * n);
    let filtro = (1u64 << (7 * n)) - 1;
    let v = tutto & filtro;
    Some(((v != filtro).then_some(v), u64::from(n)))
}

fn mkv(o: &mut Occhio) -> Option<Fine> {
    let (testa, usati) = ebml(o, 4)?;
    let mut da = 4 + usati + testa.filter(|n| *n < 4096)?;
    let tipo = o.pezzo(0, da as usize)?;
    let est = if tipo.windows(4).any(|w| w == b"webm") {
        "webm"
    } else if tipo.windows(8).any(|w| w == b"matroska") {
        "mkv"
    } else {
        return None;
    };
    if o.n::<4>(da)? != [0x18, 0x53, 0x80, 0x67] {
        return None;
    }
    let (lungo, usati) = ebml(o, da + 4)?;
    da += 4 + usati;
    let tutto = match lungo {
        Some(n) => Some(da.checked_add(n)?),
        None => None,
    };
    let mut visti = 0;
    while tutto.is_none_or(|t| da < t) {
        let segno = match o.n::<4>(da) {
            Some([0xec | 0xbf, ..]) => 1,
            Some([0x11, 0x4d, 0x9b, 0x74] | [0x15, 0x49, 0xa9, 0x66] | [0x16, 0x54, 0xae, 0x6b] | [0x1f, 0x43, 0xb6, 0x75]) => 4,
            Some([0x1c, 0x53, 0xbb, 0x6b] | [0x19, 0x41, 0xa4, 0x69] | [0x10, 0x43, 0xa7, 0x70] | [0x12, 0x54, 0xc3, 0x67]) => 4,
            _ => break,
        };
        let Some((Some(n), usati)) = ebml(o, da + segno) else { break };
        visti += 1;
        da = da.checked_add(segno + usati + n)?;
    }
    if visti < 2 {
        return None;
    }
    fine(est, tutto.unwrap_or(da), tutto == Some(da))
}

fn asf(o: &mut Occhio) -> Option<Fine> {
    let testa = u64::from_le_bytes(o.n(16)?).min(1 << 20);
    let b = o.pezzo(0, testa as usize)?;
    let dove = b.windows(16).position(|w| w == b"\xa1\xdc\xab\x8c\x47\xa9\xcf\x11\x8e\xe4\x00\xc0\x0c\x20\x53\x65")?;
    let byte = u64_da(&b, dove + 40).filter(|n| *n > testa && *n < 1 << 44)?;
    // dopo la testata devono cominciare i dati
    let certo = o.n::<4>(testa)? == [0x36, 0x26, 0xb2, 0x75];
    // c'e' anche il video? (il tipo di flusso sta nella testata)
    let video = b.windows(16).any(|w| w == b"\xc0\xef\x19\xbc\x4d\x5b\xcf\x11\xa8\xfd\x00\x80\x5f\x5c\x44\x2b");
    if certo { fine(if video { "wmv" } else { "wma" }, byte, false) } else { None }
}

/// Un pacchetto video che porta l'elenco dei programmi (PAT) o dei canali (SDT).
fn elenco_ts(b: &[u8], da: usize) -> bool {
    matches!(b.get(da..da + 3), Some([0x47, 0x40, 0 | 0x11]))
}

/// Registrazioni TV: pacchetti da 188 byte, ognuno col suo segno.
fn ts(o: &mut Occhio) -> Option<Fine> {
    let da = pacchetti::<188>(o, 0);
    if da < 188 * 320 { None } else { fine("ts", da, poi_zeri(o, da)) }
}

/// Video delle videocamere: gli stessi pacchetti con 4 byte davanti.
fn m2ts(o: &mut Occhio) -> Option<Fine> {
    // i file veri sono fatti di gruppi da 32 pacchetti
    let da = pacchetti::<192>(o, 4);
    if da < 192 * 320 { None } else { fine("m2ts", da, da.is_multiple_of(192 * 32)) }
}

/// Dove finiscono i pacchetti lunghi `N` col segno al byte `segno`.
fn pacchetti<const N: usize>(o: &mut Occhio, segno: usize) -> u64 {
    let mut da = 0u64;
    'tutto: while let Some(b) = o.resto(da) {
        if b.len() < N {
            // a cavallo fra due letture
            if o.n::<N>(da).and_then(|b| b.get(segno).copied()) != Some(0x47) {
                break;
            }
            da += N as u64;
            continue;
        }
        for p in b.as_chunks::<N>().0 {
            if p.get(segno) != Some(&0x47) {
                break 'tutto;
            }
            da += N as u64;
        }
    }
    da
}

/// La misura di un blocco MP3 dalla sua testata.
fn blocco_mp3(t: [u8; 4]) -> Option<u64> {
    const V1: [[u64; 14]; 3] = [
        [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    ];
    const V2: [[u64; 14]; 2] = [
        [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let [a, b, c, _] = t;
    if a != 0xff || b & 0xe0 != 0xe0 {
        return None;
    }
    let (versione, strato) = (b >> 3 & 3, 4 - usize::from(b >> 1 & 3));
    let riga = usize::from(c >> 4).checked_sub(1)?;
    let base = *[44_100u64, 48_000, 32_000].get(usize::from(c >> 2 & 3))?;
    let (bit, hz) = match versione {
        3 => (V1.get(strato.checked_sub(1)?)?.get(riga)?, base),
        2 => (V2.get(usize::from(strato > 1))?.get(riga)?, base / 2),
        0 => (V2.get(usize::from(strato > 1))?.get(riga)?, base / 4),
        _ => return None,
    };
    let extra = u64::from(c >> 1 & 1);
    Some(match strato {
        1 => (12_000 * bit / hz + extra) * 4,
        3 if versione != 3 => 72_000 * bit / hz + extra,
        2 | 3 => 144_000 * bit / hz + extra,
        _ => return None,
    })
}

fn mp3(o: &mut Occhio) -> Option<Fine> {
    let mut da = 0u64;
    if o.n::<3>(0)? == *b"ID3" {
        let [versione, _, segni, a, b, c, d]: [u8; 7] = o.n(3)?;
        if !(2..=4).contains(&versione) || (a | b | c | d) & 0x80 != 0 {
            return None;
        }
        da = 10 + [a, b, c, d].iter().fold(0, |s, x| s << 7 | u64::from(*x)) + if segni & 0x10 != 0 { 10 } else { 0 };
        if o.n::<4>(da)? == *b"fLaC" {
            return flac_da(o, da);
        }
        // certe etichette lasciano un po' di vuoto prima della musica
        let vuoto = o.pezzo(da, 4096).map_or(0, |b| b.iter().take_while(|x| **x == 0).count());
        da += vuoto as u64;
    }
    let mut blocchi = 0u64;
    while let Some(n) = o.n(da).and_then(blocco_mp3) {
        da += n;
        blocchi += 1;
    }
    if blocchi < 20 {
        return None;
    }
    if o.n::<8>(da) == Some(*b"APETAGEX") {
        da += 32 + o.n(da + 12).map(le32).filter(|n| *n < 16 << 20)?;
    }
    if o.n::<3>(da) == Some(*b"TAG") {
        da += 128;
    }
    fine("mp3", da, poi_zeri(o, da))
}

fn ogg(o: &mut Occhio) -> Option<Fine> {
    let inizio = o.pezzo(0, 64)?;
    let est = if inizio.windows(8).any(|w| w == b"OpusHead") { "opus" } else { "ogg" };
    let (mut da, mut pagine, mut finita) = (0u64, 0, false);
    while let Some([b'O', b'g', b'g', b'S', 0, segni]) = o.n(da) {
        let Some([quanti]) = o.n(da + 26) else { break };
        let Some(t) = o.pezzo(da + 27, usize::from(quanti)) else { break };
        da += 27 + u64::from(quanti) + t.iter().map(|x| u64::from(*x)).sum::<u64>();
        pagine += 1;
        finita = segni & 4 != 0;
    }
    if pagine < 3 { None } else { fine(est, da, finita) }
}

fn flac(o: &mut Occhio) -> Option<Fine> {
    flac_da(o, 0)
}

/// La testata di un blocco FLAC: (numero, campioni, numero di campione invece che di blocco).
fn blocco_flac(o: &mut Occhio, da: u64) -> Option<(u64, u64, bool)> {
    let b: [u8; 16] = o.n(da)?;
    let [0xff, s @ (0xf8 | 0xf9), misure, canali, primo, ..] = b else { return None };
    if canali & 1 != 0 || misure >> 4 == 0 || misure & 15 == 15 {
        return None;
    }
    // il numero e' scritto come una lettera UTF-8, fino a 7 byte
    let seguono = match primo.leading_ones() {
        0 => 0,
        n @ 2..=7 => n as usize - 1,
        _ => return None,
    };
    let mut numero = u64::from(primo) & if seguono == 0 { 0x7f } else { 0x3f >> seguono };
    for x in b.get(5..5 + seguono)? {
        numero = numero << 6 | u64::from(x & 0x3f);
    }
    let mut k = 5 + seguono;
    let campioni = match misure >> 4 {
        1 => 192,
        n @ 2..=5 => 576 << (n - 2),
        6 => {
            k += 1;
            u64::from(*b.get(k - 1)?) + 1
        }
        7 => {
            k += 2;
            u64::from(u16::from_be_bytes([*b.get(k - 2)?, *b.get(k - 1)?])) + 1
        }
        n => 256 << (n - 8),
    };
    k += match misure & 15 {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let crc = b.get(..k)?.iter().fold(0u8, |c, x| (0..8).fold(c ^ x, |c, _| if c & 0x80 != 0 { c << 1 ^ 7 } else { c << 1 }));
    (b.get(k) == Some(&crc)).then_some((numero, campioni, s & 1 != 0))
}

fn flac_da(o: &mut Occhio, inizio: u64) -> Option<Fine> {
    let info: [u8; 18] = o.n(inizio + 8)?;
    let totale = info.get(13..18)?.iter().fold(0u64, |s, x| s << 8 | u64::from(*x)) & 0xf_ffff_ffff;
    let massimo = match info.get(7..10)?.iter().fold(0u64, |s, x| s << 8 | u64::from(*x)) {
        0 => 1 << 20,
        n => n,
    };
    let mut da = inizio + 4;
    // i blocchi di metadati sono pochi: zeri dopo `fLaC` non devono girare per tutto il disco
    let mut ultimo = false;
    for _ in 0..1024 {
        let [tipo, a, b, c] = o.n(da)?;
        if tipo & 0x7f > 6 {
            return None;
        }
        da += 4 + be32([0, a, b, c]);
        if tipo & 0x80 != 0 {
            ultimo = true;
            break;
        }
    }
    if !ultimo {
        return None;
    }
    let (mut numero, mut campioni, per_campione) = blocco_flac(o, da)?;
    let mut fatti = campioni;
    while totale == 0 || fatti < totale {
        let atteso = numero + if per_campione { campioni } else { 1 };
        // il prossimo blocco: entro la misura massima, col numero giusto
        let (mut k, limite) = (da + 8, da + massimo + 16);
        let trovato = loop {
            if k > limite {
                break None;
            }
            let b = o.resto(k)?;
            match b.iter().position(|x| *x == 0xff) {
                None => k += b.len() as u64,
                Some(i) => {
                    k += i as u64;
                    if let Some(x) = blocco_flac(o, k).filter(|x| x.0 == atteso) {
                        break Some(x);
                    }
                    k += 1;
                }
            }
        };
        let Some((n, c, _)) = trovato else { return fine("flac", da, false) };
        (da, numero, campioni) = (k, n, c);
        fatti += c;
    }
    // l'ultimo blocco finisce dove torna il suo controllo e il resto del settore e' vuoto
    let b = o.fino_a(da, (massimo + 16) as usize);
    let mut crc = 0u16;
    for (i, x) in b.iter().enumerate() {
        crc = (0..8).fold(crc ^ u16::from(*x) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 });
        let qui = da + i as u64 + 1;
        if crc == 0 && i > 8 && poi_zeri(o, qui) {
            return fine("flac", qui, true);
        }
    }
    fine("flac", da + massimo, false)
}

// --- documenti e archivi --------------------------------------------------------------------------

/// Il prossimo `cosa` da `da` in poi. Si arrende se prima comincia chiaramente un altro file.
fn cerca(o: &mut Occhio, mut da: u64, cosa: &[u8]) -> Option<u64> {
    const TETTO: u64 = 2 << 30;
    let limite = da + TETTO;
    let coda = cosa.len() as u64 - 1;
    while da < limite {
        let griglia = o.griglia();
        let b = o.resto(da)?;
        let trovato = b.windows(cosa.len()).position(|w| w == cosa);
        let entro = trovato.unwrap_or(b.len());
        let primo = (da.next_multiple_of(griglia) - da) as usize;
        let altro = (primo..entro).step_by(griglia as usize).any(|k| da + k as u64 > 0 && b.get(k..k + 512).and_then(riconosci).is_some());
        if altro {
            return None;
        }
        if let Some(k) = trovato {
            return Some(da + k as u64);
        }
        if b.len() as u64 > coda {
            da += b.len() as u64 - coda;
        } else {
            // «cosa» a cavallo fra due letture
            if o.pezzo(da, cosa.len())? == cosa {
                return Some(da);
            }
            da += 1;
        }
    }
    None
}

fn pdf(o: &mut Occhio) -> Option<Fine> {
    let testa = o.pezzo(0, 1024)?;
    let mut da = 8u64;
    // «ottimizzato per il web»: la misura e' scritta all'inizio, e la prima fine non e' la fine
    if testa.windows(11).any(|w| w == b"/Linearized") {
        let cifre = |k: usize| -> Vec<u8> {
            testa.get(k + 2..).unwrap_or_default().iter().copied().skip_while(|c| *c == b' ').take_while(u8::is_ascii_digit).collect()
        };
        let lungo = testa.windows(2).enumerate().filter(|(_, w)| *w == b"/L").find_map(|(k, _)| String::from_utf8(cifre(k)).ok()?.parse::<u64>().ok());
        if let Some(l) = lungo.filter(|l| (1024..1 << 34).contains(l))
            && o.pezzo(l - 64, 64).is_some_and(|b| b.windows(5).any(|w| w == b"%%EOF"))
        {
            da = l - 64;
        }
    }
    let mut ultima = None;
    while let Some(k) = cerca(o, da, b"%%EOF") {
        da = k + 5;
        match o.n::<2>(da) {
            Some([b'\r', b'\n']) => da += 2,
            Some([b'\r' | b'\n', _]) => da += 1,
            _ => {}
        }
        if poi_zeri(o, da) {
            return fine("pdf", da, true);
        }
        ultima = Some(da);
    }
    fine("pdf", ultima?, false)
}

fn zip(o: &mut Occhio) -> Option<Fine> {
    let mut est = match o.pezzo(30, 80)?.strip_prefix(b"mimetypeapplication/") {
        Some(m) if m.starts_with(b"epub+zip") => "epub",
        Some(m) if m.starts_with(b"vnd.oasis.opendocument.text") => "odt",
        Some(m) if m.starts_with(b"vnd.oasis.opendocument.spreadsheet") => "ods",
        Some(m) if m.starts_with(b"vnd.oasis.opendocument.presentation") => "odp",
        _ => "zip",
    };
    let (mut da, mut indice, mut file) = (0u64, None, 0u64);
    loop {
        let rotto = if file > 1 { fine(est, da, false) } else { None };
        let Some([b'P', b'K', x, y]) = o.n(da) else { return rotto };
        match (x, y) {
            (3, 4) => {
                let h: [u8; 30] = o.n(da)?;
                let (segni, scritti) = (u16_da(&h, 6)?, u32_da(&h, 18)?);
                let (nome, extra) = (u64::from(u16_da(&h, 26)?), u64::from(u16_da(&h, 28)?));
                let n = o.pezzo(da + 30, nome as usize)?;
                est = match n.as_slice() {
                    _ if est != "zip" => est,
                    n if n.starts_with(b"word/") => "docx",
                    n if n.starts_with(b"xl/") => "xlsx",
                    n if n.starts_with(b"ppt/") => "pptx",
                    b"AndroidManifest.xml" => "apk",
                    _ => "zip",
                };
                let dati = da + 30 + nome + extra;
                let misura = if scritti == u32::MAX {
                    // oltre 4 GB: la misura vera sta fra gli extra (misura intera, poi compressa)
                    let e = o.pezzo(da + 30 + nome, extra as usize)?;
                    let mut k = 0usize;
                    loop {
                        let (Some(tipo), Some(lungo)) = (u16_da(&e, k), u16_da(&e, k + 2)) else { return rotto };
                        if tipo == 1 {
                            break u64_da(&e, k + 12)?;
                        }
                        k += 4 + usize::from(lungo);
                    }
                } else {
                    u64::from(scritti)
                };
                file += 1;
                if segni & 8 != 0 && misura == 0 {
                    // misura scritta dopo i dati: si cerca il segno che la riporta giusta
                    let mut k = dati;
                    da = loop {
                        let Some(p) = cerca(o, k, b"PK\x07\x08") else { return rotto };
                        let c: [u8; 24] = o.n(p)?;
                        if u64_da(&c, 8) == Some(p - dati) {
                            break p + 24;
                        }
                        if u32_da(&c, 8).map(u64::from) == Some(p - dati) {
                            break p + 16;
                        }
                        k = p + 4;
                    };
                } else {
                    da = dati.checked_add(misura)?;
                    if o.n::<4>(da) == Some(*b"PK\x07\x08") {
                        da += if o.n::<2>(da + 16) == Some(*b"PK") { 16 } else { 24 };
                    }
                }
            }
            (1, 2) => {
                let h: [u8; 46] = o.n(da)?;
                indice = indice.or(Some(da));
                da += 46 + [28, 30, 32].iter().filter_map(|k| u16_da(&h, *k)).map(u64::from).sum::<u64>();
            }
            (6, 6) => da = da.checked_add(12)?.checked_add(u64::from_le_bytes(o.n(da + 4)?))?,
            (6, 7) => da += 20,
            (5, 6) => {
                let h: [u8; 22] = o.n(da)?;
                let dove = u32_da(&h, 16)?;
                // l'indice dice da se' dove comincia: se torna, non manca niente
                let certo = dove == u32::MAX || indice == Some(u64::from(dove));
                return fine(est, da + 22 + u64::from(u16_da(&h, 20)?), certo);
            }
            _ => return rotto,
        }
    }
}

fn sette_zip(o: &mut Occhio) -> Option<Fine> {
    if o.crc(12, 20)? != u32::from_le_bytes(o.n(8)?) {
        return None;
    }
    let (dove, lungo) = (u64::from_le_bytes(o.n(12)?), u64::from_le_bytes(o.n(20)?));
    let da = dove.checked_add(32)?;
    let certo = lungo < 64 << 20 && o.crc(da, lungo) == Some(u32::from_le_bytes(o.n(28)?));
    fine("7z", da.checked_add(lungo)?, certo)
}

/// Un numero di RAR 5: sette bit per byte, dal piu' basso. (valore, byte usati)
fn vint(b: &[u8], da: usize) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for k in 0..9 {
        let x = *b.get(da + k)?;
        v |= u64::from(x & 0x7f) << (7 * k);
        if x & 0x80 == 0 {
            return Some((v, k + 1));
        }
    }
    None
}

fn rar5(o: &mut Occhio) -> Option<Fine> {
    let mut da = 8u64;
    loop {
        let rotto = if da > 8 { fine("rar", da, false) } else { None };
        let b = o.fino_a(da, 64);
        let Some((lungo, usati)) = vint(&b, 4).filter(|(n, _)| (2..2 << 20).contains(n)) else { return rotto };
        let intero = lungo + usati as u64;
        if o.crc(da + 4, intero) != u32_da(&b, 0) {
            return rotto;
        }
        let mut k = 4 + usati;
        let mut campo = || {
            let (v, n) = vint(&b, k)?;
            k += n;
            Some(v)
        };
        let (tipo, segni) = (campo()?, campo()?);
        if segni & 1 != 0 {
            campo()?;
        }
        let dati = if segni & 2 != 0 { campo()? } else { 0 };
        da = da.checked_add(4 + intero)?.checked_add(dati)?;
        if tipo == 5 {
            return fine("rar", da, true);
        }
    }
}

fn rar4(o: &mut Occhio) -> Option<Fine> {
    let mut da = 7u64;
    loop {
        let rotto = if da > 7 { fine("rar", da, false) } else { None };
        let Some(h) = o.n::<7>(da) else { return rotto };
        let (Some(crc), tipo, Some(segni), Some(lungo)) = (u16_da(&h, 0), h[2], u16_da(&h, 3), u16_da(&h, 5)) else { return rotto };
        if !(0x72..=0x7b).contains(&tipo) || lungo < 7 || o.crc(da + 2, u64::from(lungo) - 2).map(|c| c as u16) != Some(crc) {
            return rotto;
        }
        let mut dati = if segni & 0x8000 != 0 { le32(o.n(da + 7)?) } else { 0 };
        if tipo == 0x74 && segni & 0x100 != 0 {
            dati |= le32(o.n(da + 32)?) << 32;
        }
        da = da.checked_add(u64::from(lungo))?.checked_add(dati)?;
        if tipo == 0x7b {
            return fine("rar", da, true);
        }
    }
}

/// I vecchi documenti di Office: un piccolo disco dentro un file, con la sua tavola dei settori.
fn ole(o: &mut Occhio) -> Option<Fine> {
    const LIBERO: u32 = u32::MAX;
    let h: [u8; 512] = o.n(0)?;
    let esponente = u16_da(&h, 30).filter(|n| matches!(n, 9 | 12))?;
    let settore = 1u64 << esponente;
    let posto = |s: u32| (u64::from(s) + 1) * settore;
    let quante = u32_da(&h, 44).filter(|n| (1..1 << 20).contains(n))? as usize;
    let mut tavole: Vec<u32> = (0..109).filter_map(|i| u32_da(&h, 76 + i * 4)).collect();
    let mut altre = u32_da(&h, 68)?;
    while tavole.len() < quante && altre < 0xffff_fff0 {
        let b = o.pezzo(posto(altre), settore as usize)?;
        let voci = settore as usize / 4 - 1;
        tavole.extend((0..voci).filter_map(|i| u32_da(&b, i * 4)));
        altre = u32_da(&b, voci * 4)?;
    }
    tavole.truncate(quante);
    // la tavola segna anche se stessa: se il segno c'e', e' davvero lei
    let per_tavola = settore / 4;
    let prima = *tavole.first()?;
    let segno = |o: &mut Occhio, s: u32| -> Option<u32> {
        let t = *tavole.get(usize::try_from(u64::from(s) / per_tavola).ok()?)?;
        o.n(posto(t) + u64::from(s) % per_tavola * 4).map(u32::from_le_bytes)
    };
    if segno(o, prima) != Some(0xffff_fffd) {
        return None;
    }
    let certo = tavole.last().is_some_and(|t| segno(o, *t) == Some(0xffff_fffd));
    let mut ultimo = None;
    for (i, t) in tavole.iter().enumerate().rev() {
        let Some(b) = o.pezzo(posto(*t), settore as usize) else { continue };
        if let Some(k) = (0..per_tavola as usize).rev().find(|k| u32_da(&b, k * 4).is_some_and(|x| x != LIBERO)) {
            ultimo = Some(i as u64 * per_tavola + k as u64);
            break;
        }
    }
    // che documento e': lo dicono i nomi nell'elenco
    let (mut est, mut dove) = ("ole", u32_da(&h, 48)?);
    for _ in 0..32 {
        let Some(b) = o.pezzo(posto(dove), settore as usize) else { break };
        for v in b.as_chunks::<128>().0 {
            let nome: Vec<u8> = v.iter().step_by(2).copied().take(32).take_while(|x| *x != 0).collect();
            est = match nome.as_slice() {
                b"WordDocument" => "doc",
                b"Workbook" | b"Book" => "xls",
                b"PowerPoint Document" => "ppt",
                n if n.starts_with(b"__substg1.0_") => "msg",
                _ => est,
            };
        }
        match segno(o, dove) {
            Some(s) if est == "ole" && s < 0xffff_fff0 => dove = s,
            _ => break,
        }
    }
    fine(est, (ultimo? + 2) * settore, certo)
}

fn sqlite(o: &mut Occhio) -> Option<Fine> {
    let h: [u8; 100] = o.n(0)?;
    let pagina = match be16([h[16], h[17]]) {
        1 => 65_536,
        n => n,
    };
    let pagine = be32([h[28], h[29], h[30], h[31]]);
    if !pagina.is_power_of_two() || pagina < 512 || pagine == 0 {
        return None;
    }
    // l'ultima pagina conta solo se il numero delle pagine e' aggiornato
    let certo = h.get(24..28) == h.get(92..96) && o.n::<1>(pagina * pagine - 1).is_some();
    fine("sqlite", pagina * pagine, certo)
}
