// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! FAT32 ed exFAT (chiavette, schede, dischi esterni), letti in sola lettura.
//!
//! Qui un file cancellato lascia nella cartella il nome, la misura e il primo cluster; la catena dei
//! cluster invece viene azzerata. Si ricostruisce supponendo il file in un pezzo solo (in exFAT, se
//! il file era segnato cosi', e' certo). Chi era a pezzi sparsi lo ritrova la ricerca profonda.
//!
//! Per il resto il volume e' un `Volume` come gli altri: i cluster si contano da 0 dall'inizio dei dati
//! e lo spazio libero e' gia' calcolato, cosi' la ricerca profonda lavora senza saperne niente.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::Arc;

use super::ntfs::{Dati, Fuori, Pezzo, Sorgente, Volume, u16_da, u32_da, u64_da};
use super::scansione::{Cancellato, Scelte, Stato, Trovati, assaggia};
use crate::base::{Avanzamento, Ferma};
use crate::lingua::t;
use crate::{Errore, Esito};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Fat32,
    ExFat,
}

/// Come e' fatto il volume, per sfogliarne le cartelle.
pub struct Fat {
    pub tipo: Tipo,
    grezza: Arc<dyn Sorgente>,
    /// dove comincia la tabella dei cluster e quanti byte e' lunga
    fat_da: u64,
    fat_byte: u64,
    /// i cluster dei dati (si contano da 2 nella tabella, da 0 qui)
    quanti: u64,
    radice: u32,
}

/// Il volume visto dal cluster 0 dei dati in poi.
struct Spostata {
    dentro: Arc<dyn Sorgente>,
    base: u64,
}

impl Sorgente for Spostata {
    fn leggi(&self, da: u64, buf: &mut [u8]) -> io::Result<()> {
        self.dentro.leggi(da.checked_add(self.base).ok_or(io::ErrorKind::UnexpectedEof)?, buf)
    }

    fn non_pronto(&self) -> bool {
        self.dentro.non_pronto()
    }
}

/// Piu' di cosi' per cluster non ne usiamo (come NTFS).
const CLUSTER_MASSIMO: u64 = 2 << 20;
/// Una cartella piu' grande di cosi' e' rotta.
const CARTELLA_MASSIMA: u64 = 32 << 20;
/// Cartelle una dentro l'altra al massimo.
const FONDO: usize = 256;
/// Cartelle in attesa al massimo.
const CODA_MASSIMA: usize = 1_000_000;
/// Pezzi di una catena al massimo.
const PEZZI_MASSIMI: usize = 1 << 20;
/// Lunghezza massima di un percorso.
const PERCORSO_MASSIMO: usize = 4096;
/// Voci di nome lungo di fila al massimo (in FAT32 sono 20).
const LUNGHI_MASSIMI: usize = 20;
/// File cancellati al massimo in un giro.
const TETTO: usize = 5_000_000;
const PAGINA: u64 = 4096;

fn non_riconosciuto() -> Errore {
    Errore::valore(t("questo disco non è in formato NTFS, FAT32 né exFAT"))
}

/// Apre un volume FAT32 o exFAT. `b` e' il primo settore.
pub(super) fn apri(sorgente: Arc<dyn Sorgente>, b: &[u8]) -> Esito<Volume> {
    if b.get(510..512) != Some(&[0x55, 0xaa]) {
        return Err(non_riconosciuto());
    }
    let (fat, dati_da, cluster, liberi) = if b.get(3..11) == Some(b"EXFAT   ".as_slice()) {
        esfat(&sorgente, b)?
    } else if b.get(82..87) == Some(b"FAT32".as_slice()) {
        fat32(&sorgente, b)?
    } else {
        return Err(non_riconosciuto());
    };
    let spostata: Arc<dyn Sorgente> = Arc::new(Spostata { dentro: Arc::clone(&sorgente), base: dati_da });
    Ok(Volume {
        sorgente: spostata,
        cluster,
        registro: 0,
        cluster_totali: fat.quanti,
        mft: Fuori::default(),
        mappa: Fuori::default(),
        libero: Some(Arc::new(liberi)),
        fat: Some(Arc::new(fat)),
    })
}

type Aperto = (Fat, u64, u64, Vec<(u64, u64)>);

fn fat32(sorgente: &Arc<dyn Sorgente>, b: &[u8]) -> Esito<Aperto> {
    let rotto = || Errore::esecuzione(t("l'indice dei file di questo disco è rovinato"));
    let n = |v: Option<u32>| v.map(u64::from).ok_or_else(rotto);
    let bps = u64::from(u16_da(b, 11).ok_or_else(rotto)?);
    let spc = u64::from(*b.get(13).ok_or_else(rotto)?);
    let (riservati, copie) = (u64::from(u16_da(b, 14).ok_or_else(rotto)?), u64::from(*b.get(16).ok_or_else(rotto)?));
    let (totale, per_fat, radice) = (n(u32_da(b, 32))?, n(u32_da(b, 36))?, u32_da(b, 44).ok_or_else(rotto)?);
    let cluster = bps * spc;
    if !matches!(bps, 512 | 1024 | 2048 | 4096)
        || !spc.is_power_of_two()
        || spc > 128
        || cluster > CLUSTER_MASSIMO
        || riservati == 0
        || !(1..=4).contains(&copie)
        || per_fat == 0
        || u16_da(b, 17) != Some(0)
        || radice < 2
    {
        return Err(rotto());
    }
    let prima_dei_dati = riservati + copie.saturating_mul(per_fat);
    let quanti = totale.checked_sub(prima_dei_dati).map(|x| x / spc).filter(|q| *q > 0).ok_or_else(rotto)?;
    let fat_byte = per_fat * bps;
    // la tabella deve coprire tutti i cluster
    if (quanti + 2) * 4 > fat_byte {
        return Err(rotto());
    }
    let fat = Fat { tipo: Tipo::Fat32, grezza: Arc::clone(sorgente), fat_da: riservati * bps, fat_byte, quanti, radice };
    let mut corsa = Corsa::default();
    let mut blocco = vec![0u8; 1 << 20];
    let mut c = 0u64;
    let totale_voci = quanti + 2;
    while c < totale_voci {
        let voci = (totale_voci - c).min((blocco.len() / 4) as u64);
        let lungo = usize::try_from(voci * 4).map_err(|_| rotto())?;
        let Some(x) = blocco.get_mut(..lungo) else { return Err(rotto()) };
        sorgente.leggi(fat.fat_da + c * 4, x)?;
        for (i, v) in x.as_chunks::<4>().0.iter().enumerate() {
            if c + (i as u64) >= 2 {
                corsa.dai(u32::from_le_bytes(*v) & 0x0fff_ffff == 0);
            }
        }
        c += voci;
    }
    if corsa.troppi {
        return Err(rotto());
    }
    Ok((fat, prima_dei_dati * bps, cluster, corsa.fine()))
}

fn esfat(sorgente: &Arc<dyn Sorgente>, b: &[u8]) -> Esito<Aperto> {
    let rotto = || Errore::esecuzione(t("l'indice dei file di questo disco è rovinato"));
    let (s1, s2) = (u32::from(*b.get(108).ok_or_else(rotto)?), u32::from(*b.get(109).ok_or_else(rotto)?));
    if !(9..=12).contains(&s1) || s1 + s2 > 21 {
        return Err(rotto());
    }
    let (bps, cluster) = (1u64 << s1, 1u64 << (s1 + s2));
    let (fat_sett, fat_lungo, dati_sett, quanti, radice) =
        (u32_da(b, 80), u32_da(b, 84), u32_da(b, 88), u32_da(b, 92), u32_da(b, 96));
    let (Some(fat_sett), Some(fat_lungo), Some(dati_sett), Some(quanti), Some(radice)) = (fat_sett, fat_lungo, dati_sett, quanti, radice) else {
        return Err(rotto());
    };
    let (quanti, fat_byte) = (u64::from(quanti), u64::from(fat_lungo) * bps);
    if quanti == 0 || radice < 2 || u64::from(radice) - 2 >= quanti || (quanti + 2) * 4 > fat_byte {
        return Err(rotto());
    }
    let dati_da = u64::from(dati_sett) * bps;
    let fat = Fat { tipo: Tipo::ExFat, grezza: Arc::clone(sorgente), fat_da: u64::from(fat_sett) * bps, fat_byte, quanti, radice };
    // la mappa dei cluster occupati sta in una voce della cartella principale
    let spostata = Spostata { dentro: Arc::clone(sorgente), base: dati_da };
    let mut cache = HashMap::new();
    let pezzi = fat.catena(radice, CARTELLA_MASSIMA.div_ceil(cluster), &mut cache);
    let mut r = vec![0u8; usize::try_from((pezzi.iter().map(|p| p.n).sum::<u64>() * cluster).min(CARTELLA_MASSIMA)).map_err(|_| rotto())?];
    leggi_pezzi(&spostata, cluster, &pezzi, &mut r)?;
    let mappa = r
        .as_chunks::<32>()
        .0
        .iter()
        .take_while(|e| e.first() != Some(&0))
        .find(|e| e.first() == Some(&0x81))
        .and_then(|e| Some((u32_da(e, 20)?, u64_da(e, 24)?)))
        .filter(|(primo, lungo)| *primo >= 2 && u64::from(*primo) - 2 < quanti && *lungo >= quanti.div_ceil(8))
        .ok_or_else(rotto)?;
    let byte = quanti.div_ceil(8);
    if (u64::from(mappa.0) - 2) * cluster + byte > quanti * cluster {
        return Err(rotto());
    }
    let (mut corsa, mut blocco, mut fatto) = (Corsa::default(), vec![0u8; 1 << 20], 0u64);
    while fatto < byte {
        let n = (byte - fatto).min(blocco.len() as u64);
        let Some(x) = blocco.get_mut(..n as usize) else { return Err(rotto()) };
        spostata.leggi((u64::from(mappa.0) - 2) * cluster + fatto, x)?;
        for (i, v) in x.iter().enumerate() {
            for bit in 0..8u64 {
                let c = (fatto + i as u64) * 8 + bit;
                if c < quanti {
                    corsa.dai(v >> bit & 1 == 0);
                }
            }
        }
        fatto += n;
    }
    if corsa.troppi {
        return Err(rotto());
    }
    Ok((fat, dati_da, cluster, corsa.fine()))
}

/// Mette in fila i cluster liberi come intervalli (primo, quanti).
#[derive(Default)]
struct Corsa {
    v: Vec<(u64, u64)>,
    aperto: Option<u64>,
    c: u64,
    /// troppi intervalli: il disco e' rotto o ostile
    troppi: bool,
}

/// Piu' intervalli liberi di cosi' non servono a nessuno: sono memoria sprecata.
const INTERVALLI_MASSIMI: usize = 20_000_000;

impl Corsa {
    fn dai(&mut self, libero: bool) {
        match (self.aperto, libero) {
            (None, true) => self.aperto = Some(self.c),
            (Some(da), false) => {
                if self.v.len() >= INTERVALLI_MASSIMI {
                    self.troppi = true;
                } else {
                    self.v.push((da, self.c - da));
                }
                self.aperto = None;
            }
            _ => {}
        }
        self.c += 1;
    }

    fn fine(mut self) -> Vec<(u64, u64)> {
        if let Some(da) = self.aperto {
            self.v.push((da, self.c - da));
        }
        self.v
    }
}

/// Legge i pezzi (cluster dei dati) uno dopo l'altro in `buf`.
fn leggi_pezzi(s: &Spostata, cluster: u64, pezzi: &[Pezzo], mut buf: &mut [u8]) -> io::Result<()> {
    for p in pezzi {
        if buf.is_empty() {
            break;
        }
        let lungo = usize::try_from(p.n.saturating_mul(cluster)).unwrap_or(usize::MAX).min(buf.len());
        let (ora, dopo) = buf.split_at_mut(lungo);
        s.leggi(p.lcn.unwrap_or(0).saturating_mul(cluster), ora)?;
        buf = dopo;
    }
    if buf.is_empty() { Ok(()) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
}

/// Quanti dei cluster `[da, da + n)` sono liberi.
fn liberi_in(liberi: &[(u64, u64)], da: u64, n: u64) -> u64 {
    let fine = da.saturating_add(n);
    let i = liberi.partition_point(|(d, q)| d + q <= da);
    liberi.get(i..).unwrap_or_default().iter().take_while(|(d, _)| *d < fine).map(|(d, q)| (d + q).min(fine) - (*d).max(da)).sum()
}

impl Fat {
    /// Il cluster che segue `c` nella tabella. `None` = fine, vuoto o rotto.
    fn dopo(&self, c: u32, cache: &mut HashMap<u64, Vec<u8>>) -> Option<u32> {
        let da = u64::from(c) * 4;
        if da + 4 > self.fat_byte {
            return None;
        }
        let pagina = da / PAGINA;
        // la tabella intera non si tiene in memoria
        if cache.len() > 4096 {
            cache.clear();
        }
        if let std::collections::hash_map::Entry::Vacant(libera) = cache.entry(pagina) {
            let mut b = vec![0u8; usize::try_from((self.fat_byte - pagina * PAGINA).min(PAGINA)).ok()?];
            self.grezza.leggi(self.fat_da + pagina * PAGINA, &mut b).ok()?;
            libera.insert(b);
        }
        let v = u32_da(cache.get(&pagina)?, usize::try_from(da - pagina * PAGINA).ok()?)?;
        let (maschera, fine) = if self.tipo == Tipo::Fat32 { (0x0fff_ffff, 0x0fff_fff8) } else { (u32::MAX, 0xffff_fff8) };
        let v = v & maschera;
        (v >= 2 && v < fine && u64::from(v) - 2 < self.quanti).then_some(v)
    }

    /// I cluster di una catena (al massimo `tetto`), a pezzi contigui.
    fn catena(&self, primo: u32, tetto: u64, cache: &mut HashMap<u64, Vec<u8>>) -> Vec<Pezzo> {
        let mut v: Vec<Pezzo> = Vec::new();
        let mut c = Some(primo);
        let mut quanti = 0u64;
        let tetto = tetto.min(self.quanti);
        // un giro nella tabella (A->B->A) si riconosce con la tartaruga di Brent
        let (mut lento, mut potenza, mut passi) = (0u32, 1u64, 0u64);
        while let Some(x) = c.filter(|x| *x >= 2 && u64::from(*x) - 2 < self.quanti) {
            if quanti >= tetto || x == lento || v.len() >= PEZZI_MASSIMI {
                break;
            }
            passi += 1;
            if passi == potenza {
                (lento, potenza, passi) = (x, potenza * 2, 0);
            }
            let lcn = u64::from(x) - 2;
            match v.last_mut() {
                Some(u) if u.lcn.is_some_and(|l| l + u.n == lcn) => u.n += 1,
                _ => v.push(Pezzo { lcn: Some(lcn), n: 1 }),
            }
            quanti += 1;
            c = self.dopo(x, cache);
        }
        v
    }
}

/// Una voce di una cartella.
struct Voce {
    nome: String,
    cartella: bool,
    cancellata: bool,
    primo: u32,
    byte: u64,
    validi: u64,
    modificato: Option<i64>,
    /// exFAT: il file sta in un pezzo solo (lo dice la voce stessa)
    contiguo: bool,
}

/// Data e ora di FAT in secondi Unix.
fn dos(data: u16, ora: u16) -> Option<i64> {
    let d = chrono::NaiveDate::from_ymd_opt(1980 + i32::from(data >> 9), u32::from(data >> 5 & 15), u32::from(data & 31))?;
    Some(d.and_hms_opt(u32::from(ora >> 11), u32::from(ora >> 5 & 63), u32::from(ora & 31) * 2)?.and_utc().timestamp())
}

fn senza_separatori(s: String) -> String {
    s.chars().map(|c| if matches!(c, '\\' | '/') { '_' } else { c }).collect()
}

/// Le lettere di un pezzo di nome lungo (FAT32), fino al terminatore.
fn lettere32(e: &[u8]) -> Vec<u16> {
    let mut v = Vec::new();
    for (da, a) in [(1usize, 10usize), (14, 12), (28, 4)] {
        let Some(x) = e.get(da..da + a) else { return v };
        for c in x.as_chunks::<2>().0 {
            let c = u16::from_le_bytes(*c);
            if c == 0 || c == 0xffff {
                return v;
            }
            v.push(c);
        }
    }
    v
}

/// La somma di controllo che lega i pezzi del nome lungo al nome corto.
fn somma_corto(c: &[u8; 11]) -> u8 {
    c.iter().fold(0u8, |s, x| s.rotate_right(1).wrapping_add(*x))
}

fn voci32(b: &[u8], dentro: bool) -> Vec<Voce> {
    let mut v = Vec::new();
    let mut lunghi: Vec<&[u8]> = Vec::new();
    for e in b.as_chunks::<32>().0 {
        let Some(&p) = e.first() else { break };
        if p == 0 {
            break;
        }
        let attr = e.get(11).copied().unwrap_or(0);
        if attr & 0x3f == 0x0f {
            if lunghi.len() >= LUNGHI_MASSIMI {
                lunghi.clear();
            }
            lunghi.push(e);
            continue;
        }
        let pezzi = std::mem::take(&mut lunghi);
        // etichetta del volume, «.» e «..»
        if attr & 0x08 != 0 || p == b'.' {
            continue;
        }
        let cancellata = p == 0xe5 || dentro;
        let corto = |e: &[u8]| -> String {
            let mut s: String = e.get(..8).unwrap_or_default().iter().map(|c| char::from(*c)).collect();
            s = s.trim_end().to_string();
            let est: String = e.get(8..11).unwrap_or_default().iter().map(|c| char::from(*c)).collect();
            let est = est.trim_end();
            if !est.is_empty() {
                s.push('.');
                s.push_str(est);
            }
            if p == 0xe5 {
                s.replace_range(..s.chars().next().map_or(0, char::len_utf8), "_");
            }
            s
        };
        // i pezzi del nome lungo stanno prima, dall'ultimo al primo; vanno d'accordo fra loro
        let somma = pezzi.first().and_then(|x| x.get(13)).copied();
        let corto11: Option<[u8; 11]> = e.get(..11).and_then(|c| c.try_into().ok());
        // la somma di controllo e' sul nome corto com'era: in un cancellato la prima lettera e' persa
        let somma_buona = |s: u8| {
            corto11.is_some_and(|mut c| {
                if p != 0xe5 {
                    return somma_corto(&c) == s;
                }
                (0..=255u8).any(|prima| {
                    c[0] = prima;
                    somma_corto(&c) == s
                })
            })
        };
        let nome = if !pezzi.is_empty() && pezzi.iter().all(|x| x.get(13).copied() == somma) && somma.is_some_and(somma_buona) {
            let mut lettere: Vec<u16> = pezzi.iter().rev().flat_map(|x| lettere32(x)).collect();
            lettere.truncate(255);
            String::from_utf16_lossy(&lettere)
        } else {
            String::new()
        };
        let nome = if nome.is_empty() { corto(e) } else { nome };
        let (alto, basso) = (u16_da(e, 20).unwrap_or(0), u16_da(e, 26).unwrap_or(0));
        let byte = u64::from(u32_da(e, 28).unwrap_or(0));
        v.push(Voce {
            nome: senza_separatori(nome),
            cartella: attr & 0x10 != 0,
            cancellata,
            primo: u32::from(alto) << 16 | u32::from(basso),
            byte,
            validi: byte,
            modificato: dos(u16_da(e, 24).unwrap_or(0), u16_da(e, 22).unwrap_or(0)),
            contiguo: false,
        });
    }
    v
}

fn voci_ex(b: &[u8], dentro: bool) -> Vec<Voce> {
    let mut v = Vec::new();
    let voci: Vec<&[u8]> = b.as_chunks::<32>().0.iter().map(|e| e.as_slice()).collect();
    let mut i = 0;
    while let Some(e) = voci.get(i) {
        let tipo = e.first().copied().unwrap_or(0);
        if tipo == 0 {
            break;
        }
        if tipo != 0x85 && tipo != 0x05 {
            i += 1;
            continue;
        }
        let altre = usize::from(e.get(1).copied().unwrap_or(0));
        if altre < 2 {
            // un gruppo rotto: si salta solo lui
            i += 1 + altre;
            continue;
        }
        let (Some(flusso), Some(nomi)) = (voci.get(i + 1), voci.get(i + 2..=i + altre)) else { break };
        i += 1 + altre;
        if !matches!(flusso.first(), Some(0xc0 | 0x40)) {
            continue;
        }
        let lunghezza = usize::from(flusso.get(3).copied().unwrap_or(0));
        let mut lettere: Vec<u16> = Vec::new();
        for n in nomi.iter().filter(|n| matches!(n.first(), Some(0xc1 | 0x41))) {
            lettere.extend(n.get(2..32).unwrap_or_default().as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)));
        }
        lettere.truncate(lunghezza.min(255));
        let attr = u16_da(e, 4).unwrap_or(0);
        let ora = u32_da(e, 12).unwrap_or(0);
        v.push(Voce {
            nome: senza_separatori(String::from_utf16_lossy(&lettere)),
            cartella: attr & 0x10 != 0,
            cancellata: tipo == 0x05 || dentro,
            primo: u32_da(flusso, 20).unwrap_or(0),
            byte: u64_da(flusso, 24).unwrap_or(0),
            validi: u64_da(flusso, 8).unwrap_or(0),
            modificato: dos((ora >> 16) as u16, ora as u16),
            contiguo: flusso.get(1).is_some_and(|f| f & 2 != 0),
        });
    }
    v
}

struct Lavoro<'a> {
    vol: &'a Volume,
    fat: &'a Fat,
    liberi: &'a [(u64, u64)],
    cache: HashMap<u64, Vec<u8>>,
    visti: HashSet<u64>,
    file: Vec<Cancellato>,
    guardate: u64,
    illeggibili: u64,
}

impl Lavoro<'_> {
    /// Il contenuto di una cartella; `None` se non si legge.
    fn leggi(&mut self, pezzi: &[Pezzo]) -> Option<Vec<u8>> {
        let n: u64 = pezzi.iter().map(|p| p.n).sum();
        let lungo = n.saturating_mul(self.vol.cluster).min(CARTELLA_MASSIMA);
        let mut b = vec![0u8; usize::try_from(lungo).ok()?];
        if self.vol.leggi_flusso(pezzi, 0, &mut b).is_err() {
            self.illeggibili += lungo;
            return None;
        }
        Some(b)
    }

    /// I pezzi di un file o di una cartella.
    fn pezzi_di(&mut self, x: &Voce) -> Vec<Pezzo> {
        let cluster = self.vol.cluster;
        let n = x.byte.div_ceil(cluster).max(1);
        if x.primo < 2 || u64::from(x.primo) - 2 >= self.fat.quanti {
            return Vec::new();
        }
        let lcn = u64::from(x.primo) - 2;
        let di_fila = || vec![Pezzo { lcn: Some(lcn), n: n.min(self.fat.quanti - lcn) }];
        match (self.fat.tipo, x.cancellata) {
            (Tipo::ExFat, _) if x.contiguo => di_fila(),
            (_, false) => {
                let tetto = if x.cartella { CARTELLA_MASSIMA / cluster + 1 } else { n };
                self.fat.catena(x.primo, tetto, &mut self.cache)
            }
            // la tabella di un file cancellato di solito e' azzerata; se e' ancora li, vale
            (Tipo::ExFat, true) => {
                let c = self.fat.catena(x.primo, n, &mut self.cache);
                if c.iter().map(|p| p.n).sum::<u64>() == n { c } else { di_fila() }
            }
            (Tipo::Fat32, true) => di_fila(),
        }
    }

    fn cerca(&mut self, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<()> {
        let radice = self.fat.catena(self.fat.radice, CARTELLA_MASSIMA / self.vol.cluster + 1, &mut self.cache);
        let mut coda: VecDeque<(Vec<Pezzo>, String, bool, usize)> = VecDeque::new();
        if let Some(primo) = radice.first().and_then(|p| p.lcn) {
            self.visti.insert(primo);
        }
        coda.push_back((radice, String::new(), false, 0));
        let mut fatte = 0usize;
        while let Some((pezzi, percorso, dentro, fondo)) = coda.pop_front() {
            if ferma.is_some_and(Ferma::richiesto) {
                return Err(Errore::Annullato);
            }
            if let Some(av) = avanzamento {
                av(fatte, fatte + coda.len() + 1);
            }
            fatte += 1;
            let Some(b) = self.leggi(&pezzi) else { continue };
            let voci = if self.fat.tipo == Tipo::Fat32 { voci32(&b, dentro) } else { voci_ex(&b, dentro) };
            self.guardate += voci.len() as u64;
            for x in voci {
                if self.file.len() >= TETTO {
                    return Ok(());
                }
                if !x.cartella && !x.cancellata {
                    continue;
                }
                // una cartella gia' vista non si rilegge: due voci non fanno due cartelle
                if x.cartella && (fondo >= FONDO || x.primo < 2 || coda.len() >= CODA_MASSIMA || !self.visti.insert(u64::from(x.primo) - 2)) {
                    continue;
                }
                let pezzi_x = self.pezzi_di(&x);
                if x.cartella {
                    if pezzi_x.is_empty() {
                        continue;
                    }
                    // una cartella cancellata e' credibile solo se il suo posto non e' stato riusato
                    let lcn = pezzi_x.first().and_then(|p| p.lcn).unwrap_or(0);
                    let pezzi_x = if x.cancellata && self.fat.tipo == Tipo::Fat32 {
                        let un_cluster: Vec<Pezzo> = pezzi_x.into_iter().take(1).map(|p| Pezzo { lcn: p.lcn, n: 1 }).collect();
                        if liberi_in(self.liberi, lcn, 1) == 0 || !self.ha_i_punti(lcn) {
                            continue;
                        }
                        un_cluster
                    } else if x.cancellata && liberi_in(self.liberi, lcn, 1) == 0 {
                        continue;
                    } else {
                        pezzi_x
                    };
                    let sotto = if percorso.is_empty() { x.nome.clone() } else { format!("{percorso}\\{}", x.nome) };
                    if sotto.len() > PERCORSO_MASSIMO {
                        continue;
                    }
                    coda.push_back((pezzi_x, sotto, x.cancellata || dentro, fondo + 1));
                    continue;
                }
                if x.cancellata && x.byte > 0 && !pezzi_x.is_empty() {
                    self.aggiungi(&x, percorso.clone(), pezzi_x);
                }
            }
        }
        Ok(())
    }

    /// Una cartella FAT32 comincia sempre con «.» che dice dove si trova.
    fn ha_i_punti(&self, lcn: u64) -> bool {
        let mut e = [0u8; 32];
        self.vol.sorgente.leggi(lcn.saturating_mul(self.vol.cluster), &mut e).is_ok()
            && e.first() == Some(&b'.')
            && e.get(1) == Some(&b' ')
            && u32::try_from(lcn + 2).is_ok_and(|c| (u32::from(u16_da(&e, 20).unwrap_or(0)) << 16 | u32::from(u16_da(&e, 26).unwrap_or(0))) == c)
    }

    fn aggiungi(&mut self, x: &Voce, cartella: String, pezzi: Vec<Pezzo>) {
        let descritti: u64 = pezzi.iter().map(|p| p.n).sum();
        let liberi: u64 = pezzi.iter().map(|p| liberi_in(self.liberi, p.lcn.unwrap_or(0), p.n)).sum();
        // quello che il disco finisce prima di aver coperto la misura del file e' perso
        let mancano = x.byte.div_ceil(self.vol.cluster).saturating_sub(descritti);
        let n = descritti.saturating_add(mancano);
        let stato = if liberi == n {
            Stato::Intero
        } else if liberi == 0 {
            Stato::Perso
        } else {
            Stato::Parziale((liberi as f64 / n as f64 * 100.0).clamp(1.0, 99.0) as u8)
        };
        let numero = self.file.len() as u64;
        self.file.push(Cancellato {
            numero,
            nome: x.nome.clone(),
            cartella,
            cartella_certa: true,
            byte: x.byte,
            modificato: x.modificato,
            stato,
            dati: Dati::Fuori(Fuori { da_vcn: 0, pezzi, byte: x.byte, validi: x.validi.min(x.byte), unita: 0, cifrato: false }),
        });
    }
}

/// Cerca i file cancellati di un volume FAT32 o exFAT. Non scrive mai niente.
pub(super) fn cerca(vol: &Volume, _scelte: Scelte, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Trovati> {
    let (Some(fat), Some(liberi)) = (&vol.fat, &vol.libero) else { return Err(non_riconosciuto()) };
    let mut l = Lavoro {
        vol,
        fat,
        liberi,
        cache: HashMap::new(),
        visti: HashSet::new(),
        file: Vec::new(),
        guardate: 0,
        illeggibili: 0,
    };
    l.cerca(ferma, avanzamento)?;
    let mut file = l.file;
    // due cancellati sullo stesso posto: il contenuto e' del piu' recente
    let mut tratti: Vec<(u64, u64, usize)> = Vec::new();
    for (i, f) in file.iter().enumerate() {
        if let Dati::Fuori(d) = &f.dati {
            tratti.extend(d.pezzi.iter().filter_map(|p| p.lcn.map(|l| (l, p.n, i))));
        }
    }
    tratti.sort_unstable();
    let mut largo: Option<(u64, usize)> = None;
    let mut contesi = vec![false; file.len()];
    for &(lcn, n, i) in &tratti {
        if let Some((_, j)) = largo.filter(|(fine, j)| *fine > lcn && *j != i) {
            let quando = |x: usize| file.get(x).and_then(|f| f.modificato);
            let vecchio = if quando(i) >= quando(j) { j } else { i };
            if let Some(c) = contesi.get_mut(vecchio) {
                *c = true;
            }
        }
        if largo.is_none_or(|(fine, _)| lcn + n > fine) {
            largo = Some((lcn + n, i));
        }
    }
    for (f, conteso) in file.iter_mut().zip(contesi) {
        if conteso && f.stato == Stato::Intero {
            f.stato = Stato::Incerto;
        }
    }
    // l'inizio si guarda sempre: una chiavetta si legge a caso senza costi
    assaggia(vol, &mut file, ferma, avanzamento)?;
    file.sort_by(|a, b| a.stato.cmp(&b.stato).then((a.byte < 16).cmp(&(b.byte < 16))).then(b.modificato.cmp(&a.modificato)).then(a.numero.cmp(&b.numero)));
    Ok(Trovati { file, guardate: l.guardate, illeggibili: l.illeggibili })
}
