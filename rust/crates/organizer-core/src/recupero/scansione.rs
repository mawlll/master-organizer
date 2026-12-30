// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il giro veloce: si legge solo la MFT (pochi GB anche su dischi enormi) e se ne tirano fuori i
//! file cancellati, con nome, cartella e quanto del loro contenuto e' ancora al suo posto.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::ntfs::{Dati, Fuori, Nome, Volume, registrazione, u32_da, u64_da, utf16};
use crate::base::{Avanzamento, Ferma};
use crate::{Errore, Esito};

/// Quanto di un file cancellato si puo' ancora riprendere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stato {
    /// Tutto lo spazio del file e' ancora libero.
    Intero,
    /// Libero, ma un altro file cancellato dopo ha usato lo stesso posto, o l'inizio non e' quello
    /// di un file di quel tipo.
    Incerto,
    /// Una parte e' gia' stata riscritta: la percentuale e' quella ancora libera.
    Parziale(u8),
    /// Il disco risponde zeri: un SSD ha gia' svuotato quel posto (TRIM).
    Svuotato,
    /// Tutto riscritto.
    Perso,
}

#[derive(Debug, Clone)]
pub struct Cancellato {
    /// il numero nella MFT
    pub numero: u64,
    pub nome: String,
    /// la cartella, con `\` fra un pezzo e l'altro e senza lettera del disco
    pub cartella: String,
    /// falso: una delle cartelle non c'e' piu' e il percorso comincia da dove si e' potuto
    pub cartella_certa: bool,
    pub byte: u64,
    pub modificato: Option<i64>,
    pub stato: Stato,
    pub dati: Dati,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Scelte {
    /// Guarda anche l'inizio di ogni file: scopre gli SSD che hanno gia' svuotato tutto. Su un disco
    /// a piatti costa molte piccole letture sparse.
    pub assaggia: bool,
}

#[derive(Debug, Default)]
pub struct Trovati {
    pub file: Vec<Cancellato>,
    /// registrazioni guardate in tutto
    pub guardate: u64,
    /// byte della MFT che il disco non e' riuscito a leggere
    pub illeggibili: u64,
}

/// Quanto della MFT si legge per volta: letture grandi e in fila, come piace ai dischi a piatti.
const BLOCCO: usize = 4 << 20;
/// Cartelle una dentro l'altra al massimo (contro i giri a vuoto).
const FONDO: usize = 256;
/// Sotto questa misura un file quasi mai e' di chi usa il computer.
const BRICIOLA: u64 = 16;
/// La cartella `$Extend` di NTFS.
const EXTEND: u64 = 11;

struct Cartella {
    seq: u16,
    in_uso: bool,
    nome: Nome,
}

struct Grezzo {
    numero: u64,
    seq: u16,
    nome: Nome,
    modificato: Option<i64>,
    dati: Option<Dati>,
    a_pezzi: bool,
}

#[derive(Default)]
struct Raccolto {
    cartelle: HashMap<u64, Cartella>,
    file: Vec<Grezzo>,
    /// continuazioni di file cancellati: numero di base -> (sequenza, pezzi)
    seguiti: HashMap<u64, Vec<(u16, Fuori)>>,
    /// dal Cestino: «xxxxxx.est» -> percorso di prima
    cestino: HashMap<String, String>,
}

impl Raccolto {
    fn unisci(&mut self, altro: Raccolto) {
        self.cartelle.extend(altro.cartelle);
        self.file.extend(altro.file);
        for (k, v) in altro.seguiti {
            self.seguiti.entry(k).or_default().extend(v);
        }
        self.cestino.extend(altro.cestino);
    }

    fn guarda(&mut self, numero: u64, r: &mut [u8]) {
        let Some(x) = registrazione(r) else { return };
        if let Some((base, seq)) = x.base {
            if !x.in_uso && let Some(Dati::Fuori(f)) = x.dati {
                self.seguiti.entry(base).or_default().push((seq, f));
            }
            return;
        }
        let Some(nome) = x.nome else { return };
        if x.cartella {
            self.cartelle.insert(numero, Cartella { seq: x.seq, in_uso: x.in_uso, nome });
            return;
        }
        if let Some(sigla) = nome.testo.strip_prefix("$I")
            && let Some(Dati::Dentro(b)) = &x.dati
            && let Some(p) = dal_cestino(b)
        {
            self.cestino.insert(sigla.to_lowercase(), p);
        }
        // i file di servizio di NTFS occupano i primi posti
        if !x.in_uso && numero >= 24 {
            let a_pezzi = x.elenco.is_some();
            self.file.push(Grezzo { numero, seq: x.seq, nome, modificato: x.modificato, dati: x.dati, a_pezzi });
        }
    }

    /// Il percorso di prima di una cosa passata dal Cestino di Windows (`$R` + sigla).
    fn prima_del_cestino(&self, nome: &str) -> Option<&String> {
        self.cestino.get(&nome.strip_prefix("$R")?.to_lowercase())
    }
}

/// I file `$I...` del Cestino di Windows dicono dove stava il file `$R...` con la stessa sigla.
pub(super) fn dal_cestino(b: &[u8]) -> Option<String> {
    let nome = match u64_da(b, 0)? {
        1 => b.get(24..544)?,
        2 => b.get(28..28usize.checked_add((u32_da(b, 24)? as usize).checked_mul(2)?)?)?,
        _ => return None,
    };
    let s = utf16(nome);
    let s = s.split('\0').next()?;
    // «C:\...»: via la lettera
    let s = s.get(2..).filter(|_| s.get(1..3) == Some(":\\"))?.trim_matches('\\');
    (!s.is_empty()).then(|| s.to_string())
}

/// Cerca i file cancellati. Non scrive mai niente.
pub fn cerca(vol: &Volume, scelte: Scelte, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Trovati> {
    let trovati = cerca_qui(vol, scelte, ferma, avanzamento);
    // un disco che ha smesso di rispondere: un elenco a meta' non va preso per tutto quello che c'e'
    if vol.sorgente.non_pronto() { Err(super::estrai::non_pronto()) } else { trovati }
}

fn cerca_qui(vol: &Volume, scelte: Scelte, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Trovati> {
    if vol.fat.is_some() {
        return super::fat::cerca(vol, scelte, ferma, avanzamento);
    }
    let giro = giro_mft(vol, ferma, avanzamento, Raccolto::guarda)?;
    let mut tutto = Raccolto::default();
    giro.raccolti.into_iter().for_each(|r| tutto.unisci(r));
    let mut file = componi(tutto);
    giudica(vol, &mut file, ferma)?;
    if scelte.assaggia {
        assaggia(vol, &mut file, ferma, avanzamento)?;
    }
    // le briciole lasciate dai programmi in fondo al loro gruppo, se no coprono i file veri
    let briciola = |c: &Cancellato| c.byte < BRICIOLA;
    file.sort_by(|a, b| a.stato.cmp(&b.stato).then(briciola(a).cmp(&briciola(b))).then(b.modificato.cmp(&a.modificato)).then(a.numero.cmp(&b.numero)));
    Ok(Trovati { file, guardate: giro.guardate, illeggibili: giro.illeggibili })
}

/// Quello che resta di un giro della MFT.
pub(super) struct Giro<R> {
    /// uno per filo
    pub raccolti: Vec<R>,
    pub guardate: u64,
    /// byte che il disco non e' riuscito a leggere
    pub illeggibili: u64,
}

/// Passa tutte le registrazioni della MFT a `guarda`, con piu' fili insieme.
pub(super) fn giro_mft<R: Default + Send>(
    vol: &Volume,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
    guarda: impl Fn(&mut R, u64, &mut [u8]) + Sync,
) -> Esito<Giro<R>> {
    let fermato = || ferma.is_some_and(Ferma::richiesto);
    let byte = vol.mft.pezzi.iter().fold(0u64, |s, p| s.saturating_add(p.n.saturating_mul(vol.cluster))).min(vol.mft.byte);
    let registro = vol.registro as u64;
    let byte = byte - byte % registro;
    let prossimo = Mutex::new(0u64);
    let fatti = AtomicUsize::new(0);
    let illeggibili = AtomicU64::new(0);
    let totale = usize::try_from(byte.div_ceil(BLOCCO as u64)).unwrap_or(usize::MAX);

    let lavora = || -> R {
        let mut r = R::default();
        let mut buf = vec![0u8; BLOCCO];
        while !fermato() {
            // uno solo legge per volta, in fila: gli altri intanto smontano
            let Ok(mut da) = prossimo.lock() else { break };
            let qui = *da;
            let lungo = usize::try_from(byte - qui).unwrap_or(BLOCCO).min(BLOCCO);
            let Some(pezzo) = buf.get_mut(..lungo).filter(|b| !b.is_empty()) else { break };
            if vol.leggi_flusso(&vol.mft.pezzi, qui, pezzo).is_err() {
                illeggibili.fetch_add(a_pezzetti(vol, qui, pezzo), Ordering::Relaxed);
            }
            *da += lungo as u64;
            drop(da);
            for (i, reg) in pezzo.chunks_exact_mut(vol.registro).enumerate() {
                guarda(&mut r, qui / registro + i as u64, reg);
            }
            let n = fatti.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(av) = avanzamento {
                av(n, totale);
            }
        }
        r
    };
    let fili = std::thread::available_parallelism().map_or(2, std::num::NonZero::get).clamp(1, 8);
    let raccolti: Vec<Option<R>> = std::thread::scope(|s| {
        let lavori: Vec<_> = (0..fili).map(|_| s.spawn(lavora)).collect();
        lavori.into_iter().map(|l| l.join().ok()).collect()
    });
    if fermato() {
        return Err(Errore::Annullato);
    }
    let Some(raccolti) = raccolti.into_iter().collect::<Option<Vec<R>>>() else {
        return Err(Errore::esecuzione(crate::lingua::t("la lettura del disco si è interrotta")));
    };
    Ok(Giro { raccolti, guardate: byte / registro, illeggibili: illeggibili.into_inner() })
}

/// Un blocco non si legge tutto insieme: si riprova a pezzetti, quelli rovinati diventano zeri.
fn a_pezzetti(vol: &Volume, da: u64, buf: &mut [u8]) -> u64 {
    let mut persi = 0;
    for (i, p) in buf.chunks_mut(4096).enumerate() {
        if vol.leggi_flusso(&vol.mft.pezzi, da + i as u64 * 4096, p).is_err() {
            p.fill(0);
            persi += p.len() as u64;
        }
    }
    persi
}

/// Mette insieme pezzi, cartelle e nomi di prima del Cestino.
fn componi(mut r: Raccolto) -> Vec<Cancellato> {
    let mut gia: HashMap<(u64, u16), (String, bool)> = HashMap::new();
    let mut file = Vec::with_capacity(r.file.len());
    for g in std::mem::take(&mut r.file) {
        let dati = if g.a_pezzi { unisci_pezzi(g.dati, r.seguiti.remove(&g.numero).unwrap_or_default(), g.seq) } else { g.dati };
        let Some(dati) = dati else { continue };
        let byte = match &dati {
            Dati::Dentro(b) => b.len() as u64,
            Dati::Fuori(f) => f.byte,
        };
        if byte == 0 {
            continue;
        }
        let (cartella, nome, cartella_certa) = if let Some(prima) = r.prima_del_cestino(&g.nome.testo) {
            let (c, n) = prima.rsplit_once('\\').unwrap_or(("", prima));
            (c.to_string(), n.to_string(), true)
        } else {
            let (c, certa) =
                gia.entry((g.nome.padre, g.nome.padre_seq)).or_insert_with(|| percorso(&r, g.nome.padre, g.nome.padre_seq)).clone();
            (c, g.nome.testo, certa)
        };
        file.push(Cancellato { numero: g.numero, nome, cartella, cartella_certa, byte, modificato: g.modificato, stato: Stato::Intero, dati });
    }
    file
}

/// Un file molto frammentato ha l'elenco dei pezzi sparso in piu' registrazioni. La cancellazione
/// aumenta la sequenza di quella principale, le altre ricordano quella di prima.
fn unisci_pezzi(primo: Option<Dati>, seguiti: Vec<(u16, Fuori)>, seq: u16) -> Option<Dati> {
    let mut parti: Vec<Fuori> = seguiti.into_iter().filter(|(s, _)| *s == seq || s.wrapping_add(1) == seq).map(|(_, f)| f).collect();
    match primo {
        Some(Dati::Fuori(f)) => parti.push(f),
        Some(d) => return Some(d),
        None => {}
    }
    parti.sort_by_key(|f| f.da_vcn);
    let mut parti = parti.into_iter();
    let mut tutto = parti.next().filter(|f| f.da_vcn == 0)?;
    let mut fin_qui: u64 = tutto.pezzi.iter().map(|p| p.n).sum();
    for f in parti {
        // un pezzo che manca in mezzo: ci si ferma, il resto finirebbe nel posto sbagliato
        if f.da_vcn != fin_qui {
            break;
        }
        fin_qui += f.pezzi.iter().map(|p| p.n).sum::<u64>();
        tutto.pezzi.extend(f.pezzi);
    }
    Some(Dati::Fuori(tutto))
}

/// Il percorso di una cartella, risalendo fino alla radice (numero 5).
fn percorso(r: &Raccolto, mut numero: u64, mut seq: u16) -> (String, bool) {
    let mut nomi: Vec<String> = Vec::new();
    let mut certo = false;
    for _ in 0..FONDO {
        if numero == 5 {
            certo = true;
            break;
        }
        let Some(c) = r.cartelle.get(&numero) else { break };
        // il posto puo' essere passato a un'altra cartella: lo dice la sequenza
        if c.seq != seq && (c.in_uso || c.seq != seq.wrapping_add(1)) {
            break;
        }
        if let Some(prima) = r.prima_del_cestino(&c.nome.testo) {
            nomi.push(prima.clone());
            certo = true;
            break;
        }
        // Windows sposta qui quello che si cancella mentre e' ancora aperto, con un numero al posto
        // del nome: la cartella di prima non la ricorda piu' nessuno
        if c.nome.padre == EXTEND && c.nome.testo == "$Deleted" {
            nomi.pop();
            break;
        }
        nomi.push(c.nome.testo.clone());
        (numero, seq) = (c.nome.padre, c.nome.padre_seq);
    }
    nomi.reverse();
    (nomi.join("\\"), certo)
}

/// I cluster occupati di adesso, letti a pezzi: su un disco da 26 TB la mappa intera pesa 800 MB.
struct Mappa<'a> {
    vol: &'a Volume,
    da: u64,
    b: Vec<u8>,
}

impl Mappa<'_> {
    const FINESTRA: u64 = 1 << 20;

    /// Quanti cluster sono occupati fra `da` e `da + n`. Fuori dal disco o illeggibile = occupato.
    fn occupati(&mut self, da: u64, n: u64) -> u64 {
        let fine = da.saturating_add(n);
        let buoni = fine.min(self.vol.cluster_totali);
        let mut conto = fine - buoni.max(da);
        let mut c = da;
        while c < buoni {
            let byte = c / 8;
            if self.b.is_empty() || byte < self.da || byte - self.da >= self.b.len() as u64 {
                self.da = byte - byte % Self::FINESTRA;
                let lungo = self.vol.mappa.byte.saturating_sub(self.da).min(Self::FINESTRA);
                self.b = vec![0u8; lungo as usize];
                if byte - self.da >= lungo || self.vol.leggi_flusso(&self.vol.mappa.pezzi, self.da, &mut self.b).is_err() {
                    self.b = vec![0xff; Self::FINESTRA as usize];
                }
            }
            let Some(v) = self.b.get((byte - self.da) as usize) else { return conto + (buoni - c) };
            let da_bit = c % 8;
            let quanti = (8 - da_bit).min(buoni - c);
            let filtro = ((1u16 << quanti) - 1) << da_bit;
            conto += u64::from((u16::from(*v) & filtro).count_ones());
            c += quanti;
        }
        conto
    }
}

/// Quanto di ogni file e' ancora libero, e chi si contende lo stesso posto.
fn giudica(vol: &Volume, file: &mut [Cancellato], ferma: Option<&Ferma>) -> Esito<()> {
    // in ordine di posizione: la mappa si legge una volta sola, in fila
    let mut tratti: Vec<(u64, u64, usize)> = Vec::new();
    for (i, f) in file.iter().enumerate() {
        if let Dati::Fuori(d) = &f.dati {
            tratti.extend(d.pezzi.iter().filter_map(|p| p.lcn.map(|l| (l, p.n, i))));
        }
    }
    tratti.sort_unstable();
    let mut conti = vec![(0u64, 0u64); file.len()];
    let mut contesi = vec![false; file.len()];
    let mut mappa = Mappa { vol, da: 0, b: Vec::new() };
    let mut largo: Option<(u64, usize)> = None;
    for (k, &(lcn, n, i)) in tratti.iter().enumerate() {
        if k % 4096 == 0 && ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let occupati = mappa.occupati(lcn, n);
        if let Some(c) = conti.get_mut(i) {
            c.0 += n;
            c.1 += occupati;
        }
        // due file cancellati sullo stesso posto: il contenuto e' del piu' recente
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
    for ((f, (tutti, occupati)), conteso) in file.iter_mut().zip(conti).zip(contesi) {
        let Dati::Fuori(d) = &f.dati else { continue };
        // pezzi che mancano dall'elenco contano come persi
        let descritti = d.pezzi.iter().fold(0u64, |s, p| s.saturating_add(p.n));
        let mancano = d.byte.div_ceil(vol.cluster).saturating_sub(descritti);
        let (base, persi) = (tutti.saturating_add(mancano), occupati.saturating_add(mancano));
        f.stato = if persi == 0 {
            if conteso { Stato::Incerto } else { Stato::Intero }
        } else if persi >= base {
            Stato::Perso
        } else {
            Stato::Parziale((((base - persi) as f64 / base as f64) * 100.0).clamp(1.0, 99.0) as u8)
        };
    }
    Ok(())
}

/// Un testo non ha caratteri di comando; se ha degli zeri e' scritto a due byte per lettera.
fn sembra_testo(b: &[u8]) -> bool {
    !b.iter().any(|x| matches!(x, 1..=8 | 0x0e..=0x19 | 0x1c..=0x1f)) && (!b.contains(&0) || b.len() > 3 && b.iter().filter(|x| **x == 0).count() * 3 > b.len())
        || b.starts_with(b"\xff\xfe")
        || b.starts_with(b"\xfe\xff")
}

/// L'inizio che devono avere i tipi di file piu' comuni. `None` = tipo che non si sa riconoscere.
pub fn inizio_giusto(nome: &str, b: &[u8]) -> Option<bool> {
    let est = nome.rsplit_once('.')?.1.to_lowercase();
    let a = |da: usize, s: &[u8]| b.get(da..da + s.len()) == Some(s);
    Some(match est.as_str() {
        "jpg" | "jpeg" | "jfif" => a(0, b"\xff\xd8\xff"),
        "png" => a(0, b"\x89PNG\r\n\x1a\n"),
        "gif" => a(0, b"GIF8"),
        "bmp" => a(0, b"BM"),
        "webp" => a(0, b"RIFF") && a(8, b"WEBP"),
        "wav" => a(0, b"RIFF") || a(0, b"RF64"),
        "avi" => a(0, b"RIFF") && a(8, b"AVI "),
        "pdf" => b.get(..b.len().min(1024)).is_some_and(|x| x.windows(5).any(|w| w == b"%PDF-")),
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" | "cbz" | "jar" | "apk" => a(0, b"PK"),
        "tif" | "tiff" | "dng" | "nef" | "arw" | "cr2" => a(0, b"II*\0") || a(0, b"MM\0*"),
        "cr3" => a(4, b"ftyp"),
        "psd" => a(0, b"8BPS"),
        "wmv" | "wma" => a(0, b"\x30\x26\xb2\x75"),
        "mts" | "m2ts" => a(0, b"G") || a(4, b"G"),
        "mpg" | "mpeg" => a(0, b"\0\0\x01") || a(0, b"G"),
        "3gp" => a(4, b"ftyp"),
        "aiff" => a(0, b"FORM"),
        "aac" => a(0, b"ID3") || a(0, b"ADIF") || (b.first() == Some(&0xff) && b.get(1).is_some_and(|x| x & 0xf6 == 0xf0)),
        "bz2" => a(0, b"BZh"),
        "xz" => a(0, b"\xfd7zXZ\0"),
        "rtf" => a(0, b"{\\rtf"),
        "txt" | "csv" | "md" => sembra_testo(b),
        "rar" | "cbr" => a(0, b"Rar!") || a(0, b"PK"),
        "7z" => a(0, b"7z\xbc\xaf\x27\x1c"),
        "gz" | "tgz" => a(0, b"\x1f\x8b"),
        "mp4" | "m4v" | "m4a" | "mov" | "heic" | "avif" => {
            [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"].iter().any(|s| a(4, s.as_slice()))
        }
        "mkv" | "webm" | "mka" => a(0, b"\x1a\x45\xdf\xa3"),
        "flac" => a(0, b"fLaC") || a(0, b"ID3"),
        "ogg" | "opus" => a(0, b"OggS"),
        "mp3" => a(0, b"ID3") || (b.first() == Some(&0xff) && b.get(1).is_some_and(|x| x & 0xe0 == 0xe0)),
        "doc" | "xls" | "ppt" | "msi" => a(0, b"\xd0\xcf\x11\xe0"),
        "exe" | "dll" => a(0, b"MZ"),
        _ => return None,
    })
}

/// Guarda l'inizio di ogni file ancora libero.
pub(super) fn assaggia(vol: &Volume, file: &mut [Cancellato], ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<()> {
    let primo = |f: &Cancellato| match &f.dati {
        Dati::Fuori(d) => d.pezzi.iter().find_map(|p| p.lcn),
        Dati::Dentro(_) => None,
    };
    let mut ordine: Vec<(u64, usize)> =
        file.iter().enumerate().filter(|(_, f)| f.stato != Stato::Perso).filter_map(|(i, f)| Some((primo(f)?, i))).collect();
    ordine.sort_unstable();
    let mut b = [0u8; 4096];
    let quanti = ordine.len();
    for (k, (lcn, i)) in ordine.into_iter().enumerate() {
        if k % 256 == 0 {
            if ferma.is_some_and(Ferma::richiesto) {
                return Err(Errore::Annullato);
            }
            if let Some(av) = avanzamento {
                av(k, quanti);
            }
        }
        let Some(f) = file.get_mut(i) else { continue };
        if vol.sorgente.leggi(lcn.saturating_mul(vol.cluster), &mut b).is_err() {
            continue;
        }
        let semplice = matches!(&f.dati, Dati::Fuori(d) if d.unita == 0 && !d.cifrato && d.pezzi.first().is_some_and(|p| p.lcn.is_some()));
        // dopo la fine del file c'e' roba d'altri
        let suo = b.get(..usize::try_from(f.byte).unwrap_or(usize::MAX).min(b.len())).unwrap_or_default();
        if b.iter().all(|x| *x == 0) {
            f.stato = Stato::Svuotato;
        } else if semplice && f.stato == Stato::Intero && inizio_giusto(&f.nome, suo) == Some(false) {
            f.stato = Stato::Incerto;
        }
    }
    Ok(())
}
