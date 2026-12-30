// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! NTFS letto direttamente dal disco, in sola lettura: settore di avvio, registrazioni della MFT,
//! elenchi dei pezzi, mappa dei cluster occupati. Tutto quello che arriva da qui e' scritto da
//! altri e puo' essere rotto: ogni misura si controlla, niente indici fuori dai limiti.

use std::io;
use std::sync::Arc;

use crate::lingua::t;
use crate::{Errore, Esito};

/// Da dove si legge: un volume, un disco o la sua immagine. Non sa scrivere, apposta.
pub trait Sorgente: Send + Sync {
    /// Riempie tutto `buf` partendo dal byte `da`.
    fn leggi(&self, da: u64, buf: &mut [u8]) -> io::Result<()>;

    /// Il disco si e' dichiarato non pronto o guasto: non va piu' interrogato.
    fn non_pronto(&self) -> bool {
        false
    }
}

impl Sorgente for Vec<u8> {
    fn leggi(&self, da: u64, buf: &mut [u8]) -> io::Result<()> {
        let da = usize::try_from(da).map_err(|_| io::ErrorKind::UnexpectedEof)?;
        let pezzo = da.checked_add(buf.len()).and_then(|a| self.get(da..a)).ok_or(io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(pezzo);
        Ok(())
    }
}

pub(super) fn u16_da(b: &[u8], da: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(da..da.checked_add(2)?)?.try_into().ok()?))
}

pub(super) fn u32_da(b: &[u8], da: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(da..da.checked_add(4)?)?.try_into().ok()?))
}

pub(super) fn u64_da(b: &[u8], da: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(da..da.checked_add(8)?)?.try_into().ok()?))
}

/// Testo UTF-16 little endian; i caratteri rotti diventano il segno di sostituzione.
pub(super) fn utf16(b: &[u8]) -> String {
    let parole: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&parole)
}

/// Un pezzo di file sul disco: `n` cluster da `lcn`; `None` = buco (si legge come zeri).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pezzo {
    pub lcn: Option<u64>,
    pub n: u64,
}

/// Piu' cluster di cosi' non ce ne sono in nessun volume NTFS.
const CLUSTER_MASSIMI: u64 = 1 << 48;

/// L'elenco dei pezzi di un attributo. `None` se e' rotto.
pub fn pezzi(mut b: &[u8]) -> Option<Vec<Pezzo>> {
    let mut v = Vec::new();
    let mut lcn: i64 = 0;
    loop {
        let testa = *b.first()?;
        if testa == 0 {
            return Some(v);
        }
        let (lunghi, salti) = (usize::from(testa & 15), usize::from(testa >> 4));
        if lunghi == 0 || lunghi > 8 || salti > 8 {
            return None;
        }
        let mut n = [0u8; 8];
        n.get_mut(..lunghi)?.copy_from_slice(b.get(1..1 + lunghi)?);
        let n = u64::from_le_bytes(n);
        if n == 0 || n > CLUSTER_MASSIMI {
            return None;
        }
        let salto = b.get(1 + lunghi..1 + lunghi + salti)?;
        if let Some(ultimo) = salto.last() {
            // la differenza e' col segno: si allunga col segno dell'ultimo byte
            let mut d = [if ultimo & 0x80 == 0 { 0u8 } else { 0xff }; 8];
            d.get_mut(..salti)?.copy_from_slice(salto);
            lcn = lcn.checked_add(i64::from_le_bytes(d))?;
            let da = u64::try_from(lcn).ok()?;
            if da.checked_add(n)? > CLUSTER_MASSIMI {
                return None;
            }
            v.push(Pezzo { lcn: Some(da), n });
        } else {
            v.push(Pezzo { lcn: None, n });
        }
        b = b.get(1 + lunghi + salti..)?;
    }
}

/// Il contenuto di un file come lo descrive la MFT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dati {
    /// File piccolissimo: sta tutto dentro la MFT (e sopravvive anche al TRIM).
    Dentro(Vec<u8>),
    Fuori(Fuori),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fuori {
    /// a quale cluster del file cominciano i pezzi (non 0 = continuazione)
    pub da_vcn: u64,
    pub pezzi: Vec<Pezzo>,
    pub byte: u64,
    /// oltre questo punto il file si legge come zeri
    pub validi: u64,
    /// cluster per unita' di compressione; 0 = non compresso
    pub unita: u64,
    pub cifrato: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nome {
    pub testo: String,
    pub padre: u64,
    pub padre_seq: u16,
}

/// Una registrazione della MFT, gia' smontata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registrazione {
    pub seq: u16,
    pub in_uso: bool,
    pub cartella: bool,
    /// se continua un'altra registrazione: numero e sequenza di quella
    pub base: Option<(u64, u16)>,
    pub nome: Option<Nome>,
    pub dati: Option<Dati>,
    /// l'elenco degli attributi: c'e' quando il resto sta in altre registrazioni
    pub elenco: Option<Dati>,
    /// data di modifica (secondi Unix)
    pub modificato: Option<i64>,
}

/// Da «centinaia di nanosecondi dal 1601» a secondi Unix.
fn data(n: u64) -> Option<i64> {
    let s = i64::try_from(n / 10_000_000).ok()? - 11_644_473_600;
    (n != 0 && s < 253_402_300_800).then_some(s)
}

/// Ogni settore di 512 byte finisce con un numero di controllo: si verifica e si rimettono i byte veri.
fn ripristina(r: &mut [u8]) -> Option<()> {
    let da = usize::from(u16_da(r, 4)?);
    let quanti = usize::from(u16_da(r, 6)?);
    if quanti < 2 || (quanti - 1) * 512 != r.len() {
        return None;
    }
    // sulla pila: di registrazioni ce ne sono milioni (da 4096 byte al massimo, cioe' 9 voci)
    let mut tavola = [0u8; 18];
    let tavola = tavola.get_mut(..quanti * 2)?;
    tavola.copy_from_slice(r.get(da..da + quanti * 2)?);
    let controllo = [*tavola.first()?, *tavola.get(1)?];
    for (settore, vero) in r.as_chunks_mut::<512>().0.iter_mut().zip(tavola.as_chunks::<2>().0.iter().skip(1)) {
        let coda = settore.get_mut(510..512)?;
        if *coda != controllo {
            return None;
        }
        coda.copy_from_slice(vero);
    }
    Some(())
}

/// Numero e sequenza di un riferimento a un'altra registrazione.
fn riferimento(n: u64) -> (u64, u16) {
    (n & 0xffff_ffff_ffff, (n >> 48) as u16)
}

/// Gli attributi di una registrazione gia' ripristinata: (tipo, byte). A quello rotto ci si ferma.
fn attributi(r: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let fine = u32_da(r, 24).map_or(0, |f| (f as usize).min(r.len()));
    let mut da = u16_da(r, 20).map_or(fine, usize::from);
    std::iter::from_fn(move || {
        if da + 16 > fine {
            return None;
        }
        let tipo = u32_da(r, da).filter(|t| *t != u32::MAX)?;
        let lungo = u32_da(r, da + 4)? as usize;
        let a = da.checked_add(lungo).filter(|f| lungo >= 24 && *f <= fine).and_then(|f| r.get(da..f))?;
        da += lungo;
        Some((tipo, a))
    })
}

/// Quello che serve per pesare un disco: solo file e cartelle vivi, senza i loro pezzi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Peso {
    /// se continua un'altra registrazione: numero e sequenza di quella
    pub base: Option<(u64, u16)>,
    pub seq: u16,
    pub cartella: bool,
    /// collegamento o giunzione: il contenuto sta altrove
    pub altrove: bool,
    pub nome: Option<Nome>,
    /// lunghezza del file; `None` = la dice un'altra registrazione
    pub lungo: Option<u64>,
    /// quanto occupa davvero sul disco
    pub occupa: u64,
}

/// Il flusso dove Windows tiene i file compressi di sistema: quello principale allora e' vuoto.
const COMPATTO: &str = "WofCompressedData";

/// Smonta una registrazione viva per pesarla. `None` = libera, vuota o rotta.
pub(super) fn peso(r: &mut [u8]) -> Option<Peso> {
    if r.get(..4)? != b"FILE" || u16_da(r, 22)? & 1 == 0 {
        return None;
    }
    ripristina(r)?;
    let base = u64_da(r, 32)?;
    let mut x = Peso {
        base: (base != 0).then(|| riferimento(base)),
        seq: u16_da(r, 16)?,
        cartella: u16_da(r, 22)? & 2 != 0,
        ..Peso::default()
    };
    let mut corto_finora = true;
    for (tipo, a) in attributi(r) {
        match tipo {
            // un file con piu' nomi si conta una volta sola, sotto il primo
            0x30 if corto_finora => {
                let Some((v, (testo, corto))) = dentro(a).and_then(|v| Some((v, nome(v)?))) else { continue };
                if x.nome.is_none() || !corto {
                    let (padre, padre_seq) = riferimento(u64_da(v, 0)?);
                    x.nome = Some(Nome { testo, padre, padre_seq });
                    corto_finora = corto;
                }
            }
            0x80 => {
                let principale = a.get(9) == Some(&0);
                let altro = || {
                    let da = usize::from(u16_da(a, 10)?);
                    Some(utf16(a.get(da..da + usize::from(*a.get(9)?) * 2)?) == COMPATTO)
                };
                if !principale && altro() != Some(true) {
                    continue;
                }
                let Some((lungo, occupa)) = misure(a) else { continue };
                x.occupa = x.occupa.saturating_add(occupa);
                if principale {
                    x.lungo = Some(lungo);
                }
            }
            0xC0 => x.altrove = dentro(a).and_then(|v| u32_da(v, 0)).is_some_and(|t| t & 0x2000_0000 != 0),
            _ => {}
        }
    }
    Some(x)
}

/// (lunghezza, spazio occupato) di un contenuto. `None` = continuazione di un altro pezzo.
fn misure(a: &[u8]) -> Option<(u64, u64)> {
    if a.get(8) == Some(&0) {
        let n = u64::from(u32_da(a, 16)?);
        return Some((n, n.next_multiple_of(8)));
    }
    if u64_da(a, 16)? != 0 {
        return None;
    }
    // compresso o sparso: lo spazio vero sta in un campo in piu'
    let occupa = if u16_da(a, 12)? & 0x80ff != 0 && u16_da(a, 34)? != 0 { u64_da(a, 64)? } else { u64_da(a, 40)? };
    Some((u64_da(a, 48)?, occupa))
}

/// Smonta una registrazione. `None` = vuota, rotta o scritta a meta'.
pub fn registrazione(r: &mut [u8]) -> Option<Registrazione> {
    if r.get(..4)? != b"FILE" {
        return None;
    }
    ripristina(r)?;
    let segni = u16_da(r, 22)?;
    let base = u64_da(r, 32)?;
    let mut x = Registrazione {
        seq: u16_da(r, 16)?,
        in_uso: segni & 1 != 0,
        cartella: segni & 2 != 0,
        base: (base != 0).then(|| riferimento(base)),
        nome: None,
        dati: None,
        elenco: None,
        modificato: None,
    };
    let mut corto_finora = true;
    for (tipo, a) in attributi(r) {
        match tipo {
            0x10 => x.modificato = dentro(a).and_then(|v| u64_da(v, 8)).and_then(data),
            0x20 => x.elenco = contenuto(a),
            0x30 => {
                let Some((v, (testo, corto))) = dentro(a).and_then(|v| Some((v, nome(v)?))) else { continue };
                // il nome vero vince sempre su quello corto del DOS
                if x.nome.is_none() || (corto_finora && !corto) {
                    let (padre, padre_seq) = riferimento(u64_da(v, 0)?);
                    x.nome = Some(Nome { testo, padre, padre_seq });
                    corto_finora = corto;
                }
            }
            // solo il contenuto principale, non i flussi alternativi (che hanno un nome)
            0x80 if a.get(9) == Some(&0) && x.dati.is_none() => x.dati = contenuto(a),
            _ => {}
        }
    }
    Some(x)
}

fn dentro(a: &[u8]) -> Option<&[u8]> {
    if a.get(8) != Some(&0) {
        return None;
    }
    let da = usize::from(u16_da(a, 20)?);
    a.get(da..da.checked_add(u32_da(a, 16)? as usize)?)
}

fn nome(v: &[u8]) -> Option<(String, bool)> {
    let lungo = usize::from(*v.get(64)?) * 2;
    Some((utf16(v.get(66..66 + lungo)?), *v.get(65)? == 2))
}

fn contenuto(a: &[u8]) -> Option<Dati> {
    if a.get(8) == Some(&0) {
        return dentro(a).map(|d| Dati::Dentro(d.to_vec()));
    }
    let segni = u16_da(a, 12)?;
    let da_vcn = u64_da(a, 16)?;
    let unita = u32::from(u16_da(a, 34)?);
    if unita > 8 {
        return None;
    }
    let misura = |dove: usize| if da_vcn == 0 { u64_da(a, dove) } else { Some(0) };
    Some(Dati::Fuori(Fuori {
        da_vcn,
        pezzi: pezzi(a.get(usize::from(u16_da(a, 32)?)..)?)?,
        byte: misura(48)?,
        validi: misura(56)?,
        unita: if segni & 0xff != 0 && unita > 0 { 1 << unita } else { 0 },
        cifrato: segni & 0x4000 != 0,
    }))
}

/// Un volume NTFS aperto.
#[derive(Clone)]
pub struct Volume {
    pub sorgente: Arc<dyn Sorgente>,
    /// byte per cluster
    pub cluster: u64,
    /// byte per registrazione della MFT
    pub registro: usize,
    pub cluster_totali: u64,
    pub mft: Fuori,
    /// la mappa dei cluster occupati
    pub mappa: Fuori,
    /// FAT32 ed exFAT: i cluster liberi (primo, quanti), gia' calcolati; i cluster si contano da 0
    pub libero: Option<Arc<Vec<(u64, u64)>>>,
    /// FAT32 ed exFAT: come sfogliare le cartelle
    pub fat: Option<Arc<super::fat::Fat>>,
}

impl Volume {
    pub fn apri(sorgente: Arc<dyn Sorgente>) -> Esito<Volume> {
        let mut b = [0u8; 512];
        sorgente.leggi(0, &mut b)?;
        if b.get(3..11) != Some(b"NTFS    ".as_slice()) {
            return super::fat::apri(sorgente, &b);
        }
        let settore = u64::from(u16_da(&b, 11).unwrap_or(0));
        let per_cluster = match b[13] {
            n @ 0..=128 => u64::from(n),
            n => 1u64.checked_shl(256 - u32::from(n)).unwrap_or(0),
        };
        let cluster = settore.saturating_mul(per_cluster);
        let registro = match b[64].cast_signed() {
            n if n > 0 => cluster.saturating_mul(u64::from(n.unsigned_abs())),
            n => 1u64.checked_shl(u32::from(n.unsigned_abs())).unwrap_or(0),
        };
        if b.get(3..11) != Some(b"NTFS    ".as_slice())
            || !matches!(settore, 512 | 1024 | 2048 | 4096)
            || !cluster.is_power_of_two()
            || cluster > 2 << 20
            || !matches!(registro, 1024 | 2048 | 4096)
        {
            return Err(Errore::valore(t("questo disco non è in formato NTFS")));
        }
        let mut vol = Volume {
            sorgente,
            cluster,
            registro: registro as usize,
            cluster_totali: u64_da(&b, 40).unwrap_or(0) / per_cluster,
            mft: Fuori::default(),
            mappa: Fuori::default(),
            libero: None,
            fat: None,
        };
        // la MFT descrive se stessa nella registrazione 0; se e' rovinata c'e' la sua copia
        let rotta = || Errore::esecuzione(t("l'indice dei file di questo disco è rovinato"));
        let prima = [48usize, 56]
            .iter()
            .filter_map(|dove| u64_da(&b, *dove)?.checked_mul(cluster))
            .find_map(|da| {
                let mut r = vec![0u8; vol.registro];
                vol.sorgente.leggi(da, &mut r).ok()?;
                registrazione(&mut r).filter(|x| matches!(x.dati, Some(Dati::Fuori(_))))
            })
            .ok_or_else(rotta)?;
        let Some(Dati::Fuori(mft)) = prima.dati else { return Err(rotta()) };
        vol.mft = mft;
        // MFT molto frammentata: il seguito dei suoi pezzi sta in altre registrazioni
        if let Some(elenco) = prima.elenco {
            vol.allunga_mft(&elenco);
        }
        vol.mappa = match vol.leggi_registrazione(6).and_then(|x| x.dati) {
            Some(Dati::Fuori(m)) => m,
            _ => return Err(rotta()),
        };
        Ok(vol)
    }

    fn allunga_mft(&mut self, elenco: &Dati) {
        let Some(b) = self.leggi_piccolo(elenco) else { return };
        let mut seguiti: Vec<(u64, u64)> = Vec::new();
        let mut da = 0usize;
        while let (Some(tipo), Some(lungo)) = (u32_da(&b, da), u16_da(&b, da + 4)) {
            if lungo < 26 {
                break;
            }
            if let (0x80, Some(vcn), Some(rif)) = (tipo, u64_da(&b, da + 8), u64_da(&b, da + 16))
                && vcn != 0
            {
                seguiti.push((vcn, rif & 0xffff_ffff_ffff));
            }
            da += usize::from(lungo);
        }
        seguiti.sort_unstable();
        for (vcn, numero) in seguiti {
            if let Some(Dati::Fuori(f)) = self.leggi_registrazione(numero).and_then(|x| x.dati)
                && f.da_vcn == vcn
                && vcn == self.mft.pezzi.iter().map(|p| p.n).sum::<u64>()
            {
                self.mft.pezzi.extend(f.pezzi);
            }
        }
    }

    pub fn leggi_registrazione(&self, numero: u64) -> Option<Registrazione> {
        let mut r = vec![0u8; self.registro];
        self.leggi_flusso(&self.mft.pezzi, numero.checked_mul(self.registro as u64)?, &mut r).ok()?;
        registrazione(&mut r)
    }

    /// Un contenuto piccolo tutto insieme (elenchi di attributi): al massimo 1 MB.
    fn leggi_piccolo(&self, d: &Dati) -> Option<Vec<u8>> {
        match d {
            Dati::Dentro(b) => Some(b.clone()),
            Dati::Fuori(f) => {
                let mut b = vec![0u8; usize::try_from(f.byte.min(1 << 20)).ok()?];
                self.leggi_flusso(&f.pezzi, 0, &mut b).ok()?;
                Some(b)
            }
        }
    }

    /// Legge dal file descritto da `pezzi`, dal suo byte `da`.
    pub fn leggi_flusso(&self, pezzi: &[Pezzo], da: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut salta = da;
        let mut resto = buf;
        for p in pezzi {
            if resto.is_empty() {
                break;
            }
            let lungo = p.n.saturating_mul(self.cluster);
            if salta >= lungo {
                salta -= lungo;
                continue;
            }
            let qui = usize::try_from(lungo - salta).unwrap_or(usize::MAX).min(resto.len());
            let (ora, dopo) = resto.split_at_mut(qui);
            match p.lcn {
                Some(lcn) => self.sorgente.leggi(lcn.saturating_mul(self.cluster).saturating_add(salta), ora)?,
                None => ora.fill(0),
            }
            salta = 0;
            resto = dopo;
        }
        if resto.is_empty() { Ok(()) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
    }
}

/// Scompatta LZNT1 (la compressione di NTFS) in `tetto` byte esatti: quello che manca in fondo a
/// ogni blocco da 4096 sono zeri. `None` se e' rotto.
pub fn scompatta(b: &[u8], tetto: usize) -> Option<Vec<u8>> {
    let mut fuori: Vec<u8> = Vec::with_capacity(tetto + 4096);
    let mut da = 0usize;
    while fuori.len() < tetto {
        let Some(testa) = u16_da(b, da).filter(|t| *t != 0) else { break };
        let lungo = usize::from(testa & 0xfff) + 1;
        let blocco = b.get(da + 2..da + 2 + lungo)?;
        da += 2 + lungo;
        let inizio = fuori.len();
        if testa & 0x8000 == 0 {
            fuori.extend_from_slice(blocco);
        } else {
            let mut i = 0;
            while let Some(segni) = blocco.get(i) {
                i += 1;
                for bit in 0..8 {
                    if segni >> bit & 1 == 0 {
                        let Some(c) = blocco.get(i) else { break };
                        fuori.push(*c);
                        i += 1;
                        continue;
                    }
                    let Some(gettone) = u16_da(blocco, i).map(usize::from) else { break };
                    i += 2;
                    // quanti bit per la distanza dipende da quanto si e' gia' scritto nel blocco
                    let mut scritti = (fuori.len() - inizio).checked_sub(1)?;
                    let mut bit_lungo = 12u32;
                    while scritti >= 16 {
                        scritti >>= 1;
                        bit_lungo = bit_lungo.checked_sub(1).filter(|b| *b >= 4)?;
                    }
                    let indietro = (gettone >> bit_lungo) + 1;
                    let quanti = (gettone & ((1 << bit_lungo) - 1)) + 3;
                    let copia_da = fuori.len().checked_sub(indietro).filter(|d| *d >= inizio)?;
                    if fuori.len() - inizio + quanti > 4096 {
                        return None;
                    }
                    for k in 0..quanti {
                        fuori.push(*fuori.get(copia_da + k)?);
                    }
                }
            }
        }
        if fuori.len() - inizio > 4096 {
            return None;
        }
        fuori.resize(inizio + 4096, 0);
    }
    fuori.resize(tetto, 0);
    Some(fuori)
}
