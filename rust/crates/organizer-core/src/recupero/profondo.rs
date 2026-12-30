// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Recupero profondo: i file di cui il disco non ricorda piu' niente, cercati dal contenuto.
//!
//! Si legge solo lo spazio libero: quello occupato e' dei file che ci sono ancora. I pezzi liberi,
//! messi in fila, fanno un unico flusso: un file cancellato che girava attorno a uno ancora vivo
//! torna intero. Chi era a pezzi sparsi no: nessuno ricorda piu' in che ordine stavano.
//!
//! Il lavoro e' diviso in tratti. Fermarsi lascia i risultati e i tratti gia' fatti: si riprende da li'.

use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::formati::{Fine, riconosci};
use super::ntfs::{Dati, Fuori, Pezzo, Volume};
use super::scansione::{Cancellato, Stato, inizio_giusto};
use crate::base::{Avanzamento, Ferma};
use crate::lingua::t;
use crate::{Errore, Esito};

/// Un tratto di flusso: quanto lavoro si rifa' al massimo dopo una pausa.
const TRATTO: u64 = 64 << 20;
/// Letture in fila.
const BLOCCO: usize = 4 << 20;
/// Letture di chi percorre un file: corte quando salta, lunghe quando va dritto.
const SALTO: usize = 64 << 10;
const DRITTO: usize = 1 << 20;
const PAGINA: u64 = 4096;

/// Un pezzo libero del disco e dove comincia nel flusso (in byte).
#[derive(Debug, Clone, Copy)]
struct Libero {
    lcn: u64,
    n: u64,
    da: u64,
}

/// Lo spazio libero letto come un file solo.
pub(super) struct Flusso<'a> {
    vol: &'a Volume,
    liberi: &'a [Libero],
    byte: u64,
    ferma: Option<&'a Ferma>,
    illeggibili: AtomicU64,
}

impl Flusso<'_> {
    fn fermato(&self) -> bool {
        self.ferma.is_some_and(Ferma::richiesto) || self.vol.sorgente.non_pronto()
    }

    /// I pezzi liberi da quello che contiene `da` in poi.
    fn pezzi(&self, da: u64) -> &[Libero] {
        let i = self.liberi.partition_point(|p| p.da <= da).saturating_sub(1);
        self.liberi.get(i..).unwrap_or_default()
    }

    fn leggi(&self, da: u64, mut b: &mut [u8]) {
        let mut qui = da;
        for p in self.pezzi(da) {
            if b.is_empty() {
                return;
            }
            let dentro = qui - p.da;
            let resta = (p.n * self.vol.cluster).saturating_sub(dentro);
            let n = usize::try_from(resta).unwrap_or(usize::MAX).min(b.len());
            let (ora, dopo) = b.split_at_mut(n);
            let posto = p.lcn * self.vol.cluster + dentro;
            if self.vol.sorgente.leggi(posto, ora).is_err() {
                // un settore rovinato non fa perdere tutto il blocco
                for (i, x) in ora.chunks_mut(PAGINA as usize).enumerate() {
                    if !self.fermato() && self.vol.sorgente.leggi(posto + i as u64 * PAGINA, x).is_err() {
                        x.fill(0);
                        self.illeggibili.fetch_add(x.len() as u64, Ordering::Relaxed);
                    }
                }
            }
            qui += n as u64;
            b = dopo;
        }
    }
}

/// Legge un file dal suo primo byte, ricordando l'ultimo blocco letto.
pub(super) struct Occhio<'a> {
    flusso: &'a Flusso<'a>,
    inizio: u64,
    da: u64,
    b: Vec<u8>,
}

impl<'a> Occhio<'a> {
    fn nuovo(flusso: &'a Flusso<'a>) -> Self {
        Occhio { flusso, inizio: 0, da: 0, b: Vec::new() }
    }

    /// Ogni quanti byte puo' cominciare un file.
    pub fn griglia(&self) -> u64 {
        self.flusso.vol.cluster.min(PAGINA)
    }

    /// Quello che si ha gia' in mano dal byte `da` del file (mai vuoto). `None` = fine del disco, o
    /// e' stato chiesto di fermarsi.
    pub fn resto(&mut self, da: u64) -> Option<&[u8]> {
        let posto = self.inizio.checked_add(da).filter(|p| *p < self.flusso.byte)?;
        let finito = self.da + self.b.len() as u64;
        if posto < self.da || posto >= finito {
            if self.flusso.fermato() {
                return None;
            }
            let lungo = if posto == finito && !self.b.is_empty() { DRITTO } else { SALTO };
            self.da = posto - posto % PAGINA;
            let n = usize::try_from(self.flusso.byte - self.da).unwrap_or(lungo).min(lungo);
            self.b.resize(n, 0);
            self.flusso.leggi(self.da, &mut self.b);
        }
        self.b.get((posto - self.da) as usize..).filter(|b| !b.is_empty())
    }

    /// Fino a `n` byte da `da`: di meno se il disco finisce.
    pub fn fino_a(&mut self, da: u64, n: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(n.min(DRITTO));
        while v.len() < n {
            let manca = n - v.len();
            let Some(b) = self.resto(da.saturating_add(v.len() as u64)) else { break };
            v.extend_from_slice(b.get(..manca.min(b.len())).unwrap_or_default());
        }
        v
    }

    /// Proprio `n` byte da `da`.
    pub fn pezzo(&mut self, da: u64, n: usize) -> Option<Vec<u8>> {
        // prima di mettere da parte la memoria: il disco e' lungo abbastanza?
        self.inizio.checked_add(da)?.checked_add(n as u64).filter(|f| *f <= self.flusso.byte)?;
        Some(self.fino_a(da, n)).filter(|v| v.len() == n)
    }

    pub fn n<const N: usize>(&mut self, da: u64) -> Option<[u8; N]> {
        if let Some(b) = self.resto(da)?.first_chunk::<N>() {
            return Some(*b);
        }
        self.pezzo(da, N)?.try_into().ok()
    }

    /// Il controllo CRC-32 di `n` byte da `da`.
    pub fn crc(&mut self, da: u64, n: u64) -> Option<u32> {
        let mut c = crc32fast::Hasher::new();
        let mut fatti = 0u64;
        while fatti < n {
            let b = self.resto(da.checked_add(fatti)?)?;
            let k = usize::try_from(n - fatti).unwrap_or(usize::MAX).min(b.len());
            c.update(b.get(..k)?);
            fatti += k as u64;
        }
        Some(c.finalize())
    }
}

/// Una ricerca profonda: si manda avanti, si ferma e si riprende.
pub struct Profondo {
    vol: Volume,
    liberi: Vec<Libero>,
    byte: u64,
    /// tratti da guardare, il primo in cima
    mancano: Vec<u64>,
    tratti: usize,
    fili: usize,
    /// per posizione nel flusso
    trovati: BTreeMap<u64, Fine>,
    /// dove cominciano i file che la ricerca veloce ha gia' trovato interi, coi loro nomi
    noti: Noti,
    illeggibili: u64,
}

impl Profondo {
    /// `gia`: quello che ha trovato la ricerca veloce, per non mostrarlo due volte. `piatti`: disco
    /// con le testine, da leggere tutto in fila.
    pub fn nuovo(vol: &Volume, gia: &[Cancellato], piatti: bool) -> Esito<Self> {
        let liberi = liberi(vol)?;
        let byte = liberi.last().map_or(0, |p| p.da + p.n * vol.cluster);
        let tratti = byte.div_ceil(TRATTO);
        let interi = gia.iter().filter(|c| c.stato == Stato::Intero);
        let inizi = interi.clone().filter_map(|c| match &c.dati {
            Dati::Fuori(f) if f.unita == 0 && !f.cifrato => Some((f.pezzi.first()?.lcn?, c.nome.clone())),
            _ => None,
        });
        let mut occupati: Vec<(u64, u64)> = interi
            .filter_map(|c| match &c.dati {
                Dati::Fuori(f) if f.unita == 0 && !f.cifrato => Some(f.pezzi.iter().filter_map(|p| Some((p.lcn?, p.lcn?.saturating_add(p.n)))).collect::<Vec<_>>()),
                _ => None,
            })
            .flatten()
            .collect();
        occupati.sort_unstable();
        Ok(Profondo {
            vol: vol.clone(),
            liberi,
            byte,
            mancano: (0..tratti).rev().collect(),
            tratti: usize::try_from(tratti).unwrap_or(usize::MAX),
            fili: if piatti { 1 } else { std::thread::available_parallelism().map_or(2, std::num::NonZero::get).clamp(1, 6) },
            trovati: BTreeMap::new(),
            noti: Noti { inizi: inizi.collect(), tratti: occupati },
            illeggibili: 0,
        })
    }

    pub fn finita(&self) -> bool {
        self.mancano.is_empty()
    }

    /// Quanto spazio libero e' gia' stato guardato, da 0 a 100.
    pub fn percento(&self) -> usize {
        ((self.tratti - self.mancano.len()) * 100).checked_div(self.tratti).unwrap_or(100)
    }

    /// Byte che il disco non ha saputo leggere.
    pub fn illeggibili(&self) -> u64 {
        self.illeggibili
    }

    /// Va avanti fino alla fine o finche' non le si chiede di fermarsi; poi si puo' richiamare.
    /// `avanzamento` conta i MB.
    pub fn avanti(&mut self, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<()> {
        let flusso = Flusso { vol: &self.vol, liberi: &self.liberi, byte: self.byte, ferma, illeggibili: AtomicU64::new(0) };
        let fatti = AtomicUsize::new(self.tratti - self.mancano.len());
        let mancano = Mutex::new(std::mem::take(&mut self.mancano));
        let trovati = Mutex::new(std::mem::take(&mut self.trovati));
        let noti = &self.noti;
        let mb = |tratti: usize| tratti * (TRATTO >> 20) as usize;
        let lavora = || {
            let mut occhio = Occhio::nuovo(&flusso);
            let mut b = vec![0u8; BLOCCO];
            loop {
                let Some(tratto) = mancano.lock().unwrap_or_else(PoisonError::into_inner).pop() else { return };
                if !flusso.fermato() {
                    un_tratto(&flusso, tratto, &mut occhio, &mut b, noti, &trovati);
                }
                if flusso.fermato() {
                    mancano.lock().unwrap_or_else(PoisonError::into_inner).push(tratto);
                    return;
                }
                let n = fatti.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(av) = avanzamento {
                    av(mb(n).min((self.byte >> 20) as usize), (self.byte >> 20) as usize);
                }
            }
        };
        let interi = std::thread::scope(|s| {
            let lavori: Vec<_> = (0..self.fili).map(|_| s.spawn(lavora)).collect();
            lavori.into_iter().all(|l| l.join().is_ok())
        });
        self.illeggibili += flusso.illeggibili.into_inner();
        self.mancano = mancano.into_inner().unwrap_or_else(PoisonError::into_inner);
        self.mancano.sort_unstable_by(|a, b| b.cmp(a));
        self.trovati = trovati.into_inner().unwrap_or_else(PoisonError::into_inner);
        if self.vol.sorgente.non_pronto() {
            return Err(super::estrai::non_pronto());
        }
        if interi { Ok(()) } else { Err(Errore::esecuzione(t("la lettura del disco si è interrotta"))) }
    }

    /// I file trovati fin qui: prima quelli interi, per tipo, i piu' grandi in cima.
    pub fn file(&self) -> Vec<Cancellato> {
        let flusso = Flusso { vol: &self.vol, liberi: &self.liberi, byte: self.byte, ferma: None, illeggibili: AtomicU64::new(0) };
        let mut v = Vec::new();
        let mut coperto = 0u64;
        for (da, f) in &self.trovati {
            // quello che sta dentro un file sicuro ne fa parte
            if *da < coperto {
                continue;
            }
            if f.copre() {
                coperto = da.saturating_add(f.byte);
            }
            let Some((pezzi, lcn)) = a_pezzi(&flusso, *da, f.byte) else { continue };
            v.push(Cancellato {
                numero: lcn,
                nome: format!("{} {lcn:09}.{}", f.est, f.est),
                cartella: f.est.to_string(),
                cartella_certa: true,
                byte: f.byte,
                modificato: None,
                stato: if f.certo { Stato::Intero } else { Stato::Incerto },
                dati: Dati::Fuori(Fuori { pezzi, byte: f.byte, validi: f.byte, ..Fuori::default() }),
            });
        }
        v.sort_by(|a, b| a.stato.cmp(&b.stato).then_with(|| a.cartella.cmp(&b.cartella)).then(b.byte.cmp(&a.byte)));
        v
    }
}

/// I pezzi di disco di un file che comincia in `da`, e il suo primo cluster. `None` se il disco
/// finisce prima.
fn a_pezzi(flusso: &Flusso, da: u64, byte: u64) -> Option<(Vec<Pezzo>, u64)> {
    let cluster = flusso.vol.cluster;
    let mut mancano = byte.div_ceil(cluster);
    let mut salta = (da - flusso.pezzi(da).first()?.da) / cluster;
    let mut pezzi = Vec::new();
    for p in flusso.pezzi(da) {
        let n = (p.n - salta).min(mancano);
        pezzi.push(Pezzo { lcn: Some(p.lcn + salta), n });
        salta = 0;
        mancano -= n;
        if mancano == 0 {
            break;
        }
    }
    let primo = pezzi.first()?.lcn?;
    (mancano == 0).then_some((pezzi, primo))
}

/// Guarda gli inizi di un tratto e segue i file che ci cominciano, anche oltre la sua fine.
fn un_tratto(
    flusso: &Flusso,
    tratto: u64,
    occhio: &mut Occhio,
    b: &mut [u8],
    noti: &Noti,
    trovati: &Mutex<BTreeMap<u64, Fine>>,
) {
    let cluster = flusso.vol.cluster;
    let griglia = occhio.griglia();
    let mut da = tratto * TRATTO;
    let fine = (da + TRATTO).min(flusso.byte);
    // un file sicuro cominciato nel tratto di prima puo' arrivare fin qui
    let prima = trovati.lock().unwrap_or_else(PoisonError::into_inner).range(..da).next_back().map(|(d, f)| (*d, *f));
    if let Some((d, f)) = prima.filter(|(_, f)| f.copre()) {
        da = da.max(d.saturating_add(f.byte).next_multiple_of(griglia));
    }
    while da < fine && !flusso.fermato() {
        let lungo = usize::try_from(fine - da).unwrap_or(BLOCCO).min(b.len());
        let Some(blocco) = b.get_mut(..lungo) else { return };
        flusso.leggi(da, blocco);
        let mut prossimo = da + lungo as u64;
        let mut k = 0u64;
        while k < lungo as u64 {
            let qui = da + k;
            k += griglia;
            // con cluster grandi un file comincia sempre a un limite di cluster
            if cluster > griglia && !qui.is_multiple_of(cluster) {
                continue;
            }
            let Some(inizio) = blocco.get((qui - da) as usize..) else { break };
            let Some(formato) = riconosci(inizio.get(..griglia as usize).unwrap_or(inizio)) else { continue };
            if qui.is_multiple_of(cluster) && gia_noto(flusso, qui, inizio, noti) {
                continue;
            }
            occhio.inizio = qui;
            // byte di chiunque: se un formato inciampa si perde un file, non la ricerca
            let letto = catch_unwind(AssertUnwindSafe(|| formato(occhio))).ok().flatten();
            let esito = letto.filter(|f| f.byte > 0 && qui.saturating_add(f.byte) <= flusso.byte);
            if flusso.fermato() {
                return;
            }
            let Some(f) = esito else { continue };
            trovati.lock().unwrap_or_else(PoisonError::into_inner).insert(qui, f);
            if f.copre() {
                let dopo = (qui + f.byte).next_multiple_of(griglia);
                k = dopo - da;
                prossimo = prossimo.max(dopo);
            }
        }
        da = prossimo;
    }
}

/// Qui comincia un file che la ricerca veloce ha gia' trovato, col suo nome?
/// Quello che la ricerca veloce ha gia' trovato intero.
#[derive(Default)]
struct Noti {
    /// dove comincia ognuno, col nome
    inizi: HashMap<u64, String>,
    /// i cluster che occupano, in ordine: (primo, dopo l'ultimo)
    tratti: Vec<(u64, u64)>,
}

fn gia_noto(flusso: &Flusso, qui: u64, inizio: &[u8], noti: &Noti) -> bool {
    let Some(p) = flusso.pezzi(qui).first() else { return false };
    let lcn = p.lcn + (qui - p.da) / flusso.vol.cluster;
    // tipi che non si sanno riconoscere (ts, sqlite...) contano: l'inizio non e' sbagliato
    if noti.inizi.get(&lcn).is_some_and(|nome| inizio_giusto(nome, inizio) != Some(false)) {
        return true;
    }
    // un pezzo dentro un file gia' trovato (un video ha l'intestazione ripetuta) non e' un altro file
    let i = noti.tratti.partition_point(|(da, _)| *da < lcn);
    noti.tratti.get(..i).is_some_and(|prima| prima.iter().rev().take(64).any(|(da, fine)| *da < lcn && lcn < *fine))
}

/// I pezzi liberi del disco, dalla mappa dei cluster occupati.
fn liberi(vol: &Volume) -> Esito<Vec<Libero>> {
    if let Some(l) = &vol.libero {
        let mut da = 0u64;
        return Ok(l
            .iter()
            .map(|(lcn, n)| {
                let p = Libero { lcn: *lcn, n: *n, da };
                da += n * vol.cluster;
                p
            })
            .collect());
    }
    let mut v: Vec<Libero> = Vec::new();
    let (mut b, mut da_byte, mut c) = (vec![0u8; 1 << 20], 0u64, 0u64);
    let mappa = vol.mappa.byte.min(vol.cluster_totali.div_ceil(8));
    let (mut da, mut aperto) = (0u64, None::<u64>);
    let mut chiudi = |lcn: u64, fine: u64| {
        let n = fine - lcn;
        v.push(Libero { lcn, n, da });
        da += n * vol.cluster;
    };
    while da_byte < mappa {
        let n = (mappa - da_byte).min(b.len() as u64);
        let Some(x) = b.get_mut(..n as usize) else { break };
        vol.leggi_flusso(&vol.mappa.pezzi, da_byte, x)?;
        for byte in x.iter() {
            // otto uguali in un colpo: quasi sempre
            if *byte == 0xff && aperto.is_none() || *byte == 0 && aperto.is_some() {
                c += 8;
                continue;
            }
            for bit in 0..8 {
                let libero = byte >> bit & 1 == 0 && c < vol.cluster_totali;
                match aperto {
                    None if libero => aperto = Some(c),
                    Some(lcn) if !libero => {
                        chiudi(lcn, c);
                        aperto = None;
                    }
                    _ => {}
                }
                c += 1;
            }
        }
        da_byte += n;
    }
    if let Some(lcn) = aperto {
        chiudi(lcn, c.min(vol.cluster_totali));
    }
    Ok(v)
}
