// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Duplicati. Tre modi:
//! - contenuto: file identici byte per byte (dimensione, poi impronta): l'unico modo sicuro;
//! - nome: «x.pdf», «x (1).pdf», «x_compressed.pdf»;
//! - cartelle: cartelle con lo stesso contenuto fra due percorsi.
//!
//! Ogni gruppo ha un file da tenere; gli altri vanno nel Cestino, dopo un ricontrollo fatto
//! subito prima (il disco può essere cambiato dopo l'anteprima).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::hash::Hash;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

use blake2::digest::consts::U20;
use blake2::{Blake2b, Digest};
use regex::Regex;

use crate::base::{Avanzamento, AvanzamentoMb, Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro::{assoluto, cammina, cestino, collegamento, di_sistema, giro_cestino, nome_libero, scrivi_registro, sposta_file, tutti};

#[cfg(test)]
mod prove;

fn regex(testo: &str) -> Option<Regex> {
    Regex::new(testo).ok()
}

/// Numero di copia: 1-3 cifre, così «Dune (1984)» (un anno) non è la copia di «Dune».
/// Gruppi: 1 = nome, 2 = numero di copia, 3 = «_compressed», 4 = estensione.
pub static NOME_COPIA: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"(?i)^(.*?)(?: \((\d{1,3})\))?(_compressed)?(\.[^.]*)?$"));

/// Primo confronto: l'inizio del file (64 KiB).
pub const INIZIO: u64 = 65536;
const BLOCCO: usize = 1 << 20;

/// Osservatore dei collaudi: chiamato dopo ogni impronta calcolata (percorso, solo l'inizio).
pub type ImprontaVista = Arc<dyn Fn(&Path, bool) + Send + Sync>;
/// Osservatore dei collaudi: chiamato all'inizio di ogni ricontrollo prima del Cestino.
pub type RicontrolloVisto = Arc<dyn Fn(&Path) + Send + Sync>;

/// Come è nato un gruppo: decide il ricontrollo prima del Cestino.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Contenuto,
    Nome,
    Cartelle,
    Ebook,
    Confronto,
    Foto,
}

/// Quale file tenere in un gruppo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criterio {
    PiuVecchio,
    PiuRecente,
    PercorsoCorto,
    PiuPiccolo,
    PiuGrande,
}

impl Criterio {
    /// Dal nome usato in impostazioni e riga di comando; sconosciuto = il più vecchio.
    pub fn da_nome(nome: &str) -> Criterio {
        match nome {
            "piu_recente" => Criterio::PiuRecente,
            "percorso_corto" => Criterio::PercorsoCorto,
            "piu_piccolo" => Criterio::PiuPiccolo,
            "piu_grande" => Criterio::PiuGrande,
            _ => Criterio::PiuVecchio,
        }
    }
}

/// Per nome, con una «x_compressed»: quale versione tenere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compressa {
    /// si tiene l'originale (piena qualità), la compressa va al Cestino
    Originale,
    /// si tiene la compressa, gli originali vanno al Cestino
    Compressa,
}

/// Un gruppo di doppioni.
#[derive(Debug, Clone, PartialEq)]
pub struct Gruppo {
    pub chiave: String,
    pub elementi: Vec<PathBuf>,
    pub tieni: PathBuf,
    pub dimensioni: HashMap<PathBuf, u64>,
    pub modo: Modo,
    /// stesso nome ma contenuto diverso (o stesso formato del tenuto): mai spuntati
    pub diversi: HashSet<PathBuf>,
    /// file -> avviso da mostrare (es. «rotto: ...», «1920x1080»)
    pub note: HashMap<PathBuf, String>,
    /// foto simili: distanza massima fra le impronte
    pub soglia: u32,
}

impl Gruppo {
    pub fn nuovo(
        chiave: String,
        elementi: Vec<PathBuf>,
        tieni: PathBuf,
        dimensioni: HashMap<PathBuf, u64>,
        modo: Modo,
    ) -> Self {
        Gruppo { chiave, elementi, tieni, dimensioni, modo, diversi: HashSet::new(), note: HashMap::new(), soglia: 0 }
    }

    /// Tutti tranne quello da tenere.
    pub fn da_togliere(&self) -> Vec<PathBuf> {
        self.elementi.iter().filter(|p| **p != self.tieni).cloned().collect()
    }
}

/// Perché un'impronta non c'è.
#[derive(Debug)]
pub enum Lettura {
    Io(io::Error),
    /// l'utente ha premuto Ferma (anche a metà di un file grande)
    Fermato,
}

impl From<io::Error> for Lettura {
    fn from(e: io::Error) -> Self {
        Lettura::Io(e)
    }
}

/// Raggruppa mantenendo l'ordine in cui le chiavi compaiono (come un dict di Python).
pub(crate) struct Gruppi<K, V> {
    pub voci: Vec<(K, Vec<V>)>,
    indice: HashMap<K, usize>,
}

impl<K: Hash + Eq + Clone, V> Gruppi<K, V> {
    pub fn nuovo() -> Self {
        Gruppi { voci: Vec::new(), indice: HashMap::new() }
    }

    pub fn metti(&mut self, k: K, v: V) {
        match self.indice.get(&k) {
            Some(&i) => self.voci[i].1.push(v),
            None => {
                self.indice.insert(k.clone(), self.voci.len());
                self.voci.push((k, vec![v]));
            }
        }
    }

    pub fn prendi(&mut self, k: &K) -> Option<&mut Vec<V>> {
        let i = *self.indice.get(k)?;
        Some(&mut self.voci[i].1)
    }
}

fn fermato(ferma: Option<&Ferma>) -> bool {
    ferma.is_some_and(Ferma::richiesto)
}

/// Il percorso in minuscolo, per ordinare come `str(p).lower()`.
pub(crate) fn minuscolo(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn estensioni_insieme<S: AsRef<str>>(estensioni: &[S]) -> HashSet<String> {
    estensioni
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect()
}

fn i_file<S: AsRef<str>>(cartella: &Path, sottocartelle: bool, estensioni: &[S]) -> Vec<PathBuf> {
    let est = estensioni_insieme(estensioni);
    tutti(cartella, sottocartelle, None)
        .filter(|p| p.is_file())
        .filter(|p| !di_sistema(&crate::base::nome(p)))
        .filter(|p| est.is_empty() || est.contains(&crate::base::suffisso_minuscolo(p)))
        .collect()
}

/// Impronta blake2b a 20 byte, in esadecimale. `solo_inizio`: i primi 64 KiB. Un file grande si
/// ferma anche a metà; `letto(byte)` a ogni blocco.
pub fn impronta(
    p: &Path,
    solo_inizio: bool,
    ferma: Option<&Ferma>,
    letto: Option<&mut dyn FnMut(usize)>,
) -> Result<String, Lettura> {
    // solo cloud: leggerlo lo scarica. Senza impronta il file non e' mai «uguale» a un altro,
    // quindi non si propone mai da togliere
    crate::nuvola::permetti_lettura(p)?;
    let mut h = Blake2b::<U20>::new();
    let mut f = File::open(p)?;
    if solo_inizio {
        let mut testa = Vec::with_capacity(INIZIO as usize);
        f.take(INIZIO).read_to_end(&mut testa)?;
        h.update(&testa);
    } else {
        let mut letto = letto;
        let mut buf = vec![0u8; BLOCCO];
        loop {
            let n = leggi_blocco(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            if fermato(ferma) {
                return Err(Lettura::Fermato);
            }
            h.update(&buf[..n]);
            if let Some(l) = letto.as_mut() {
                l(n);
            }
        }
    }
    let esito: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if let Some(vista) = crate::innesto!("duplicati.impronta", ImprontaVista) {
        vista(p, solo_inizio);
    }
    Ok(esito)
}

/// Riempie il blocco (come `f.read(1 << 20)`): meno byte solo alla fine del file.
fn leggi_blocco(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn data(p: &Path) -> io::Result<SystemTime> {
    fs::metadata(p)?.modified()
}

/// Il primo elemento con la chiave più grande (come `max` di Python).
fn primo_massimo<T, K: PartialOrd>(el: impl IntoIterator<Item = T>, chiave: impl Fn(&T) -> K) -> Option<T> {
    let mut meglio: Option<(T, K)> = None;
    for x in el {
        let k = chiave(&x);
        if meglio.as_ref().is_none_or(|(_, m)| k > *m) {
            meglio = Some((x, k));
        }
    }
    meglio.map(|(x, _)| x)
}

/// Il primo elemento con la chiave più piccola (come `min` di Python).
fn primo_minimo<T, K: PartialOrd>(el: impl IntoIterator<Item = T>, chiave: impl Fn(&T) -> K) -> Option<T> {
    let mut meglio: Option<(T, K)> = None;
    for x in el {
        let k = chiave(&x);
        if meglio.as_ref().is_none_or(|(_, m)| k < *m) {
            meglio = Some((x, k));
        }
    }
    meglio.map(|(x, _)| x)
}

pub(crate) fn scegli_massimo<T, K: PartialOrd>(el: impl IntoIterator<Item = T>, chiave: impl Fn(&T) -> K) -> Option<T> {
    primo_massimo(el, chiave)
}

fn scegli(elementi: &[PathBuf], criterio: Criterio, dim: &HashMap<PathBuf, u64>) -> io::Result<Option<PathBuf>> {
    let d = |p: &PathBuf| dim.get(p).copied().unwrap_or(0);
    let lung = |p: &PathBuf| crate::base::nome(p).chars().count() as i64;
    Ok(match criterio {
        Criterio::PiuRecente | Criterio::PiuVecchio => {
            let date = elementi.iter().map(|p| Ok((p, data(p)?))).collect::<io::Result<Vec<_>>>()?;
            if criterio == Criterio::PiuRecente {
                primo_massimo(date, |(_, t)| *t).map(|(p, _)| p.clone())
            } else {
                primo_minimo(date, |(_, t)| *t).map(|(p, _)| p.clone())
            }
        }
        Criterio::PercorsoCorto => primo_minimo(elementi.iter(), |p| {
            let s = p.to_string_lossy();
            (s.chars().count(), s.to_lowercase())
        })
        .cloned(),
        Criterio::PiuPiccolo => primo_minimo(elementi.iter(), |p| (d(p), lung(p))).cloned(),
        Criterio::PiuGrande => primo_massimo(elementi.iter(), |p| (d(p), -lung(p))).cloned(),
    })
}

/// Contatore dei MB letti nella seconda fase.
fn contatore_mb<'a>(avanzamento: AvanzamentoMb<'a>, da_leggere: u64) -> impl FnMut(usize) + 'a {
    let mut byte: u64 = 0;
    let totale = (da_leggere >> 20) as usize;
    move |n| {
        byte += n as u64;
        if let Some(av) = avanzamento
            && totale > 0
        {
            av(((byte >> 20) as usize).min(totale), totale, "MB");
        }
    }
}

/// File identici byte per byte: prima la dimensione, poi l'inizio, poi (solo per i sospetti
/// più grandi di 64 KiB) il contenuto intero. Fermato a metà: i gruppi già trovati.
pub fn per_contenuto<S: AsRef<str>>(
    cartella: &Path,
    sottocartelle: bool,
    estensioni: &[S],
    criterio: Criterio,
    ferma: Option<&Ferma>,
    avanzamento: AvanzamentoMb,
) -> Vec<Gruppo> {
    let mut per_dim: Gruppi<u64, PathBuf> = Gruppi::nuovo();
    for p in i_file(cartella, sottocartelle, estensioni) {
        let Ok(md) = fs::metadata(&p) else { continue };
        if md.len() > 0 {
            per_dim.metti(md.len(), p);
        }
    }
    let candidati: Vec<(u64, Vec<PathBuf>)> = per_dim.voci.into_iter().filter(|(_, l)| l.len() > 1).collect();
    let totale: usize = candidati.iter().map(|(_, l)| l.len()).sum();
    let mut fatto = 0;
    let mut gruppi = Vec::new();

    let aggiungi = |gruppi: &mut Vec<Gruppo>, imp: &str, elementi: Vec<PathBuf>, s: u64| {
        if elementi.len() < 2 {
            return;
        }
        // dimensione gia' letta: niente stat su file spariti
        let elementi: Vec<PathBuf> = elementi.into_iter().filter(|p| p.exists()).collect();
        if elementi.len() < 2 {
            return;
        }
        let dim: HashMap<PathBuf, u64> = elementi.iter().map(|p| (p.clone(), s)).collect();
        // sparito proprio adesso: gruppo non proposto
        if let Ok(Some(tieni)) = scegli(&elementi, criterio, &dim) {
            gruppi.push(Gruppo::nuovo(imp.chars().take(12).collect(), elementi, tieni, dim, Modo::Contenuto));
        }
    };

    // 1) l'inizio di tutti i candidati: veloce, e scarta quasi tutto
    let mut interi: Vec<(u64, Vec<PathBuf>)> = Vec::new();
    for (s, lista) in candidati {
        let mut per_inizio: Gruppi<String, PathBuf> = Gruppi::nuovo();
        for p in lista {
            if fermato(ferma) {
                return gruppi;
            }
            if let Ok(h) = impronta(&p, true, None, None) {
                per_inizio.metti(h, p);
            }
            fatto += 1;
            if let Some(av) = avanzamento {
                av(fatto, totale, "");
            }
        }
        for (h, sotto) in per_inizio.voci {
            if sotto.len() < 2 {
                continue;
            }
            if s <= INIZIO {
                aggiungi(&mut gruppi, &h, sotto, s); // l'inizio era gia' tutto il file
            } else {
                interi.push((s, sotto));
            }
        }
    }
    // 2) lettura intera dei soli sospetti: avanzamento in MB, Ferma anche a meta' file
    let mut letto = contatore_mb(avanzamento, interi.iter().map(|(s, l)| s * l.len() as u64).sum());
    for (s, sotto) in interi {
        let mut per_tutto: Gruppi<String, PathBuf> = Gruppi::nuovo();
        for p in sotto {
            match impronta(&p, false, ferma, Some(&mut letto)) {
                Ok(h) => per_tutto.metti(h, p),
                Err(Lettura::Fermato) => return gruppi,
                Err(Lettura::Io(_)) => {}
            }
        }
        for (h, el) in per_tutto.voci {
            aggiungi(&mut gruppi, &h, el, s);
        }
    }
    gruppi
}

/// Il percorso vero (collegamenti risolti) per capire se due cartelle si contengono.
fn vero(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| assoluto(p))
}

/// Rifiuta due cartelle uguali o una dentro l'altra.
pub fn separate(a: &Path, b: &Path) -> Esito<()> {
    let (ra, rb) = (vero(a), vero(b));
    if ra == rb || rb.starts_with(&ra) || ra.starts_with(&rb) {
        return Err(Errore::valore(t("le due cartelle sono la stessa o una sta dentro l'altra")));
    }
    Ok(())
}

/// File di `altra` che esistono identici (byte per byte) in `origine`. In ogni gruppo si tiene
/// la copia in `origine` e si propone solo quella in `altra`: `origine` non si tocca mai,
/// nemmeno i suoi doppioni interni. Serve a liberare un disco che ripete l'altro.
pub fn fra_cartelle<S: AsRef<str>>(
    origine: &Path,
    altra: &Path,
    sottocartelle: bool,
    estensioni: &[S],
    ferma: Option<&Ferma>,
    avanzamento: AvanzamentoMb,
) -> Esito<Vec<Gruppo>> {
    separate(origine, altra)?;
    let mut in_a: Gruppi<u64, PathBuf> = Gruppi::nuovo();
    for p in i_file(origine, sottocartelle, estensioni) {
        let Ok(md) = fs::metadata(&p) else { continue };
        if md.len() > 0 {
            in_a.metti(md.len(), p);
        }
    }
    let mut in_b: Gruppi<u64, PathBuf> = Gruppi::nuovo();
    for p in i_file(altra, sottocartelle, estensioni) {
        let Ok(md) = fs::metadata(&p) else { continue };
        if in_a.prendi(&md.len()).is_some() {
            in_b.metti(md.len(), p);
        }
    }
    let mut totale = 0;
    for (sz, l) in &in_b.voci {
        totale += l.len() + in_a.prendi(sz).map_or(0, |x| x.len());
    }
    let mut fatto = 0;
    let mut gruppi = Vec::new();
    let mut interi: Vec<(u64, Vec<PathBuf>, Vec<PathBuf>)> = Vec::new();

    let chiudi = |gruppi: &mut Vec<Gruppo>, imp: &str, ea: Vec<PathBuf>, eb: Vec<PathBuf>, sz: u64| {
        let mut ea: Vec<PathBuf> = ea.into_iter().filter(|p| p.exists()).collect();
        let mut eb: Vec<PathBuf> = eb.into_iter().filter(|p| p.exists()).collect();
        if ea.is_empty() || eb.is_empty() {
            return;
        }
        ea.sort_by_key(|p| minuscolo(p));
        eb.sort_by_key(|p| minuscolo(p));
        let tieni = ea.swap_remove(0);
        let mut elementi = vec![tieni.clone()];
        elementi.extend(eb);
        let dim = elementi.iter().map(|p| (p.clone(), sz)).collect();
        gruppi.push(Gruppo::nuovo(imp.chars().take(12).collect(), elementi, tieni, dim, Modo::Confronto));
    };

    // 1) l'inizio, solo dove c'e' un candidato
    for (sz, lb) in std::mem::take(&mut in_b.voci) {
        let la = in_a.prendi(&sz).map(std::mem::take).unwrap_or_default();
        let mut teste: Gruppi<String, (usize, PathBuf)> = Gruppi::nuovo();
        for (lato, lista) in [(0, la), (1, lb)] {
            for p in lista {
                if fermato(ferma) {
                    return Ok(gruppi);
                }
                if let Ok(h) = impronta(&p, true, None, None) {
                    teste.metti(h, (lato, p));
                }
                fatto += 1;
                if let Some(av) = avanzamento {
                    av(fatto, totale, "");
                }
            }
        }
        for (h, voci) in teste.voci {
            let (ea, eb) = dividi(voci);
            if !ea.is_empty() && !eb.is_empty() {
                if sz <= INIZIO {
                    chiudi(&mut gruppi, &h, ea, eb, sz);
                } else {
                    interi.push((sz, ea, eb));
                }
            }
        }
    }
    // 2) lettura intera dei soli sospetti
    let mut letto =
        contatore_mb(avanzamento, interi.iter().map(|(sz, ea, eb)| sz * (ea.len() + eb.len()) as u64).sum());
    for (sz, ea, eb) in interi {
        let mut per_tutto: Gruppi<String, (usize, PathBuf)> = Gruppi::nuovo();
        for (lato, lista) in [(0, ea), (1, eb)] {
            for p in lista {
                match impronta(&p, false, ferma, Some(&mut letto)) {
                    Ok(h) => per_tutto.metti(h, (lato, p)),
                    Err(Lettura::Fermato) => return Ok(gruppi),
                    Err(Lettura::Io(_)) => {}
                }
            }
        }
        for (h, voci) in per_tutto.voci {
            let (xa, xb) = dividi(voci);
            chiudi(&mut gruppi, &h, xa, xb, sz);
        }
    }
    gruppi.sort_by_key(|g| minuscolo(&g.tieni));
    Ok(gruppi)
}

fn dividi(voci: Vec<(usize, PathBuf)>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (a, b): (Vec<_>, Vec<_>) = voci.into_iter().partition(|(lato, _)| *lato == 0);
    (a.into_iter().map(|(_, p)| p).collect(), b.into_iter().map(|(_, p)| p).collect())
}

fn parti_nome(nome: &str) -> Option<(String, bool, bool, String)> {
    let m = NOME_COPIA.as_ref()?.captures(nome)?;
    let testo = |i| m.get(i).map_or("", |x| x.as_str()).to_string();
    Some((testo(1), m.get(2).is_some(), m.get(3).is_some(), testo(4)))
}

/// Il nome è una versione «_compressed».
pub fn compresso(p: &Path) -> bool {
    parti_nome(&crate::base::nome(p)).is_some_and(|(_, _, c, _)| c)
}

/// «x.pdf» con «x (1).pdf» / «x_compressed.pdf». Serve che esista il nome semplice «x.pdf»:
/// «Foto (1)» e «Foto (2)» da soli sono due foto, non due copie. Le copie con contenuto diverso
/// dall'originale (tranne _compressed, diverso per forza) finiscono in `diversi`.
/// `compressa`: quale versione tenere quando c'è una «_compressed»; il criterio sceglie fra le
/// copie dello stesso tipo.
pub fn per_nome<S: AsRef<str>>(
    cartella: &Path,
    sottocartelle: bool,
    estensioni: &[S],
    criterio: Criterio,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
    compressa: Compressa,
) -> Vec<Gruppo> {
    let mut per_base: Gruppi<String, (PathBuf, bool, bool)> = Gruppi::nuovo();
    for p in i_file(cartella, sottocartelle, estensioni) {
        let n = crate::base::nome(&p);
        let (base, semplice, compr) = match parti_nome(&n) {
            Some((radice, numero, compr, est)) => {
                (format!("{}{}", radice.trim(), est).to_lowercase(), !(numero || compr), compr)
            }
            None => (n.to_lowercase(), true, false),
        };
        per_base.metti(base, (p, semplice, compr));
    }
    let quanti = per_base.voci.len();
    let mut gruppi = Vec::new();
    for (n, (base, voci)) in per_base.voci.into_iter().enumerate() {
        if fermato(ferma) {
            break;
        }
        let semplici: Vec<&PathBuf> = voci.iter().filter(|(_, s, _)| *s).map(|(p, _, _)| p).collect();
        if voci.len() < 2 || semplici.is_empty() {
            continue;
        }
        let rif = semplici[0].clone();
        let el: Vec<PathBuf> = voci.iter().map(|(p, _, _)| p.clone()).collect();
        let Ok(dim) = el.iter().map(|p| Ok((p.clone(), fs::metadata(p)?.len()))).collect::<io::Result<HashMap<_, _>>>()
        else {
            continue;
        };
        let mut g = Gruppo::nuovo(base, el.clone(), el[0].clone(), dim, Modo::Nome);
        let mut h_rif: Option<String> = None; // letto una volta sola, e solo se serve
        let mut interrotto = false;
        for (p, _, compr) in &voci {
            if *compr {
                // diverso per forza, si sceglie apposta; in un'altra cartella puo' essere un altro documento
                if p.parent() != rif.parent() {
                    g.diversi.insert(p.clone());
                }
                continue;
            }
            if *p == rif {
                continue;
            }
            if g.dimensioni.get(p) != g.dimensioni.get(&rif) {
                g.diversi.insert(p.clone());
                continue;
            }
            let confronto = (|| -> Result<bool, Lettura> {
                if h_rif.is_none() {
                    h_rif = Some(impronta(&rif, false, ferma, None)?);
                }
                Ok(Some(impronta(p, false, ferma, None)?) == h_rif)
            })();
            match confronto {
                Ok(true) => {}
                Ok(false) | Err(Lettura::Io(_)) => {
                    g.diversi.insert(p.clone());
                }
                Err(Lettura::Fermato) => {
                    interrotto = true;
                    break;
                }
            }
        }
        if interrotto {
            return gruppi; // gruppo non confrontato per intero: non si propone
        }
        // da tenere solo fra le copie vere: mai tenere un file diverso e cestinare l'originale
        let uguali: Vec<PathBuf> = el.iter().filter(|p| !g.diversi.contains(*p)).cloned().collect();
        let compresse: Vec<PathBuf> = uguali.iter().filter(|p| compresso(p)).cloned().collect();
        // originali diversi fra loro: non si sa da quale viene una compressa. Tenere solo
        // quella cestinerebbe forse un documento intero: si tiene un originale.
        let incerte = g.diversi.iter().any(|p| !compresso(p));
        let scelte = if compressa == Compressa::Compressa && !compresse.is_empty() && !incerte {
            compresse
        } else {
            uguali.into_iter().filter(|p| !compresso(p)).collect()
        };
        let Ok(Some(tieni)) = scegli(&scelte, criterio, &g.dimensioni) else {
            continue;
        };
        g.tieni = tieni;
        gruppi.push(g);
        if let Some(av) = avanzamento {
            av(n + 1, quanti);
        }
    }
    gruppi
}

type Voce = (String, u64, String);

/// L'impronta di una cartella: (percorso relativo minuscolo, byte, impronta) di ogni file, in
/// ordine. `None` = mai «uguale» (collegamenti dentro, file o sottocartelle illeggibili).
fn impronta_cartella(c: &Path, con_impronta: bool, ferma: Option<&Ferma>) -> Result<Option<Vec<Voce>>, Lettura> {
    let mut voci = Vec::new();
    let mut errori = Vec::new();
    for passo in cammina(c, false, Some(&mut errori)) {
        if !passo.collegamenti.is_empty() {
            return Ok(None); // collegamenti dentro: mai "uguale"
        }
        for f in &passo.file {
            let n = f.to_string_lossy();
            if di_sistema(&n) {
                continue; // .DS_Store, Thumbs.db: non decidono se due cartelle sono uguali
            }
            let p = passo.cartella.join(f);
            let rel = p.strip_prefix(c).unwrap_or(&p).to_string_lossy().to_lowercase();
            let Ok(md) = fs::metadata(&p) else { return Ok(None) };
            let imp = if con_impronta {
                match impronta(&p, false, ferma, None) {
                    Ok(h) => h,
                    Err(Lettura::Fermato) => return Err(Lettura::Fermato),
                    Err(Lettura::Io(_)) => return Ok(None), // illeggibile: mai "uguale"
                }
            } else {
                String::new()
            };
            voci.push((rel, md.len(), imp));
        }
    }
    if !errori.is_empty() {
        return Ok(None); // sottocartella illeggibile: contenuto ignoto
    }
    voci.sort();
    Ok(Some(voci))
}

/// Il primo livello di una cartella: le sottocartelle vere (niente collegamenti), per nome.
fn sottocartelle(c: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> =
        fs::read_dir(c)?.filter_map(Result::ok).map(|e| e.path()).filter(|d| d.is_dir() && !collegamento(d)).collect();
    out.sort();
    Ok(out)
}

/// Sottocartelle (primo livello) con lo stesso nome nei due percorsi e lo stesso contenuto:
/// stessi nomi relativi, stesse dimensioni e stessa impronta di ogni file. Diverse = non proposte.
/// `tieni_primo`: si tiene quella del primo percorso.
pub fn cartelle_doppie(
    percorso1: &Path,
    percorso2: &Path,
    tieni_primo: bool,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<Vec<Gruppo>> {
    if vero(percorso1) == vero(percorso2) {
        return Err(Errore::valore(t("i due percorsi sono la stessa cartella")));
    }
    let nomi2: HashMap<String, PathBuf> =
        sottocartelle(percorso2)?.into_iter().map(|d| (crate::base::nome(&d).to_lowercase(), d)).collect();
    let coppie: Vec<(PathBuf, PathBuf)> = sottocartelle(percorso1)?
        .into_iter()
        .filter_map(|d| nomi2.get(&crate::base::nome(&d).to_lowercase()).map(|b| (d.clone(), b.clone())))
        .collect();
    let mut gruppi = Vec::new();
    for (i, (a, b)) in coppie.iter().enumerate() {
        if fermato(ferma) {
            break;
        }
        let ia = impronta_cartella(a, false, None).ok().flatten();
        if let Some(ia) = ia
            && Some(&ia) == impronta_cartella(b, false, None).ok().flatten().as_ref()
        {
            let uguali = match (impronta_cartella(a, true, ferma), impronta_cartella(b, true, ferma)) {
                (Err(Lettura::Fermato), _) | (_, Err(Lettura::Fermato)) => break,
                (Ok(Some(ha)), Ok(Some(hb))) => ha == hb,
                _ => false,
            };
            if uguali {
                let peso: u64 = ia.iter().map(|v| v.1).sum();
                let tieni = if tieni_primo { a.clone() } else { b.clone() };
                let dim = [(a.clone(), peso), (b.clone(), peso)].into_iter().collect();
                gruppi.push(Gruppo::nuovo(
                    crate::base::nome(a),
                    vec![a.clone(), b.clone()],
                    tieni,
                    dim,
                    Modo::Cartelle,
                ));
            }
        }
        if let Some(av) = avanzamento {
            av(i + 1, coppie.len());
        }
    }
    Ok(gruppi)
}

fn stessa_impronta(a: &Path, b: &Path, ferma: Option<&Ferma>) -> Result<bool, Lettura> {
    Ok(impronta(a, false, ferma, None)? == impronta(b, false, ferma, None)?)
}

fn dimensione(p: &Path) -> Result<u64, Lettura> {
    Ok(fs::metadata(p)?.len())
}

/// Lo stesso file visto da due percorsi (bind mount): toglierne uno toglie anche l'altro. Un
/// collegamento fisico invece ha due nomi (`nlink` > 1) e l'altro resta.
#[cfg(unix)]
fn stesso_file_montato(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((fs::metadata(a), fs::metadata(b)),
        (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino() && (a.nlink() == 1 || a.is_dir()))
}

#[cfg(not(unix))]
fn stesso_file_montato(_: &Path, _: &Path) -> bool {
    false
}

/// Ricontrollo subito prima del Cestino: il motivo per saltare, o `None` se si può togliere.
fn ancora_doppio(g: &Gruppo, p: &Path, ferma: Option<&Ferma>) -> Result<Option<String>, Lettura> {
    if let Some(visto) = crate::innesto!("duplicati.ricontrollo", RicontrolloVisto) {
        visto(p);
    }
    if !g.tieni.exists() {
        return Ok(Some(tf("il file da tenere non c'è più: {0}", &[&g.tieni.display()])));
    }
    if !p.exists() {
        return Ok(Some(tf("non c'è più: {0}", &[&p.display()])));
    }
    if stesso_file_montato(p, &g.tieni) {
        return Ok(Some(tf("è lo stesso file di quello da tenere: {0}", &[&p.display()])));
    }
    let esito = (|| -> Result<Option<String>, Lettura> {
        let cambiato = |p: &Path| -> Result<bool, Lettura> { Ok(Some(dimensione(p)?) != g.dimensioni.get(p).copied()) };
        Ok(match g.modo {
            Modo::Cartelle => {
                // impronta che non si riesce a fare (file bloccato, collegamento) = non si tocca
                match (impronta_cartella(p, true, ferma)?, impronta_cartella(&g.tieni, true, ferma)?) {
                    (Some(a), Some(b)) if a == b => None,
                    _ => Some(tf("cartella cambiata dopo l'anteprima: {0}", &[&p.display()])),
                }
            }
            Modo::Contenuto | Modo::Confronto => {
                if dimensione(p)? != dimensione(&g.tieni)? || !stessa_impronta(p, &g.tieni, ferma)? {
                    Some(tf("contenuto cambiato dopo l'anteprima: {0}", &[&p.display()]))
                } else {
                    None
                }
            }
            Modo::Foto => {
                // ancora simile alla tenuta, stessa dimensione
                if cambiato(p)? {
                    Some(tf("file cambiato dopo l'anteprima: {0}", &[&p.display()]))
                } else {
                    match (crate::foto::dhash(p), crate::foto::dhash(&g.tieni)) {
                        (Ok(a), Ok(b)) if crate::foto::distanza(a.0, b.0) > g.soglia => {
                            Some(tf("non è più simile alla foto da tenere: {0}", &[&p.display()]))
                        }
                        (Ok(_), Ok(_)) => None,
                        _ => Some(tf("foto illeggibile: {0}", &[&p.display()])),
                    }
                }
            }
            Modo::Ebook => {
                // altro formato: basta che il tenuto sia ancora integro
                if g.diversi.contains(p) {
                    Some(tf("stesso formato del file da tenere: {0}", &[&p.display()]))
                } else if cambiato(p)? {
                    Some(tf("file cambiato dopo l'anteprima: {0}", &[&p.display()]))
                } else if crate::integrita::illeggibile(&g.tieni)
                    || crate::integrita::controlla(&g.tieni, false).is_some()
                {
                    Some(tf("il file da tenere non è più integro: {0}", &[&g.tieni.display()]))
                } else {
                    None
                }
            }
            Modo::Nome => {
                // per nome: si toglie solo una copia identica
                if g.diversi.contains(p) {
                    Some(tf("contenuto diverso: {0}", &[&p.display()]))
                } else if compresso(p) || compresso(&g.tieni) {
                    // versione compressa: basta che non sia cambiata
                    cambiato(p)?.then(|| tf("file cambiato dopo l'anteprima: {0}", &[&p.display()]))
                } else if dimensione(p)? != dimensione(&g.tieni)? || !stessa_impronta(p, &g.tieni, ferma)? {
                    Some(tf("non e' piu' una copia identica del file da tenere: {0}", &[&p.display()]))
                } else {
                    None
                }
            }
        })
    })();
    match esito {
        Err(Lettura::Io(e)) => Ok(Some(format!("{}: {e}", p.display()))),
        altro => altro,
    }
}

/// Sposta i `da_togliere` di ogni gruppo in `destinazione`, senza sovrascrivere niente e con
/// un registro «sposta» per rimetterli dov'erano. Stessi ricontrolli di `togli`.
/// Ritorna (quanti spostati, errori e file saltati).
pub fn sposta_doppi(
    gruppi: &[Gruppo],
    destinazione: &Path,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> (usize, Vec<String>) {
    let lista: Vec<(&Gruppo, PathBuf)> =
        gruppi.iter().flat_map(|g| g.da_togliere().into_iter().map(move |p| (g, p))).collect();
    let mut fatte: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut errori = Vec::new();
    for (i, (g, p)) in lista.iter().enumerate() {
        if fermato(ferma) {
            break;
        }
        let esito = ancora_doppio(g, p, ferma);
        if let Some(av) = avanzamento {
            av(i + 1, lista.len());
        }
        match esito {
            Err(Lettura::Fermato) => break,
            Err(Lettura::Io(e)) => errori.push(format!("{}: {e}", p.display())),
            Ok(Some(motivo)) => errori.push(tf("saltato, {0}", &[&motivo])),
            Ok(None) => {
                let dove = nome_libero(&destinazione.join(p.file_name().unwrap_or_default()), None);
                match sposta_file(p, &dove, false) {
                    Ok(()) => fatte.push((p.clone(), dove)),
                    Err(e) => errori.push(format!("{}: {e}", p.display())),
                }
            }
        }
    }
    if !fatte.is_empty()
        && let Err(e) = scrivi_registro("sposta", &fatte, &tf("{0} file", &[&fatte.len()]))
    {
        errori.push(tf("spostati, ma registro non scritto (annullamento non disponibile): {0}", &[&e]));
    }
    (fatte.len(), errori)
}

/// Manda al Cestino i `da_togliere` di ogni gruppo, tranne gli `esclusi`. Mai il file da
/// tenere, e ogni file solo se il ricontrollo dice che è ancora un doppione.
/// Ritorna (quanti tolti, errori e file saltati).
pub fn togli(
    gruppi: &[Gruppo],
    esclusi: &HashSet<PathBuf>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> (usize, Vec<String>) {
    togli_con(gruppi, esclusi, ferma, avanzamento, false)
}

/// Come `togli`; con `per_sempre` i doppioni non vanno al Cestino ma si cancellano (solo su
/// richiesta esplicita dell'utente: non si annulla e non resta nel Registro). Stessi ricontrolli.
pub fn togli_con(
    gruppi: &[Gruppo],
    esclusi: &HashSet<PathBuf>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
    per_sempre: bool,
) -> (usize, Vec<String>) {
    let lista: Vec<(&Gruppo, PathBuf)> = gruppi
        .iter()
        .flat_map(|g| g.da_togliere().into_iter().filter(|p| !esclusi.contains(p)).map(move |p| (g, p)))
        .collect();
    let giro = |lavoro: &dyn Fn() -> (usize, Vec<String>)| {
        if per_sempre { lavoro() } else { giro_cestino(&t("Doppioni"), lavoro) }
    };
    giro(&|| {
        let mut fatti = 0;
        let mut errori = Vec::new();
        for (i, (g, p)) in lista.iter().enumerate() {
            if fermato(ferma) {
                break;
            }
            let esito = ancora_doppio(g, p, ferma);
            if let Some(av) = avanzamento {
                av(i + 1, lista.len());
            }
            match esito {
                Err(Lettura::Fermato) => break,
                Err(Lettura::Io(e)) => errori.push(format!("{}: {e}", p.display())),
                Ok(Some(motivo)) => errori.push(tf("saltato, {0}", &[&motivo])),
                Ok(None) => {
                    let tolto = if per_sempre { crate::pulizia::togli_file(p) } else { cestino(p, true) };
                    match tolto {
                        Ok(()) => fatti += 1,
                        Err(e) => errori.push(format!("{}: {e}", p.display())),
                    }
                }
            }
        }
        (fatti, errori)
    })
}
