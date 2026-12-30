// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salva i file ritrovati in un'altra cartella. Il disco di partenza non si tocca; a destinazione
//! non si sovrascrive mai niente.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::ntfs::{Dati, Fuori, Pezzo, Volume, scompatta};
use super::scansione::{Cancellato, inizio_giusto};
use crate::base::{Avanzamento, Ferma};
use crate::lingua::{t, tf};
use crate::{Errore, Esito, archivi, integrita, sicuro};

/// Oltre questa misura non si rilegge tutto il file per controllarlo.
const A_FONDO: u64 = 256 << 20;
/// La foto piu' grande di cui si mostra l'anteprima.
const ANTEPRIMA: u64 = 128 << 20;

/// Com'e' uscito un file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Salvato {
    pub dove: PathBuf,
    pub byte: u64,
    /// byte che il disco non ha saputo leggere (messi a zero)
    pub illeggibili: u64,
    pub giudizio: Giudizio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Giudizio {
    /// comincia come un file di quel tipo e, se lo si sa controllare, si apre
    Buono,
    /// tipo che non si sa controllare
    NonSiSa,
    /// comincia come un altro file: quasi certamente e' rovinato
    Rovinato,
    /// solo zeri: il contenuto non c'e' piu'
    Vuoto,
}

/// Il resoconto di un salvataggio: quanti, quanti rovinati e quanti non si sa dire.
pub fn in_breve(salvati: &[Salvato], errori: usize) -> String {
    let quanti = |g: &dyn Fn(&Salvato) -> bool| salvati.iter().filter(|s| g(s)).count();
    let rovinati = quanti(&Salvato::rovinato);
    let mut s = tf("{0} file salvati, {1} sembrano rovinati, {2} errori.", &[&salvati.len(), &rovinati, &errori]);
    let ignoti = quanti(&|s| !s.rovinato() && s.giudizio == Giudizio::NonSiSa);
    if ignoti > 0 {
        s.push(' ');
        s.push_str(&tf("{0} sono di un tipo che non so controllare: aprili per vedere se sono buoni.", &[&ignoti]));
    }
    s
}

impl Salvato {
    pub fn rovinato(&self) -> bool {
        matches!(self.giudizio, Giudizio::Rovinato | Giudizio::Vuoto) || self.illeggibili > 0
    }
}

/// Spazio che deve restare libero a destinazione.
const MARGINE: u64 = 100 << 20;
const BLOCCO: u64 = 4 << 20;

/// Un pezzo di percorso scritto nel disco, reso innocuo: niente `..`, niente caratteri vietati.
fn nome_innocuo(nome: &str) -> String {
    let mut s: String = nome.chars().map(|c| if sicuro::carattere_vietato(c) { '_' } else { c }).take(200).collect();
    while s.ends_with([' ', '.']) {
        s.pop();
    }
    if sicuro::problema_nome(&s).is_some() {
        s.insert(0, '_');
    }
    s
}

/// Un pezzo di percorso innocuo, anche da vedere: i caratteri che girano il verso del testo fanno
/// sembrare un programma un documento.
pub fn pulito(nome: &str) -> String {
    let gira = |c: char| matches!(c as u32, 0x61C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069);
    nome_innocuo(&nome.replace(gira, "_"))
}

/// Dove finisce un file dentro `dest`; `con_cartelle` ricrea le cartelle di prima.
pub fn percorso(c: &Cancellato, dest: &Path, con_cartelle: bool) -> PathBuf {
    let mut p = dest.to_path_buf();
    if con_cartelle {
        p.extend(c.cartella.split('\\').filter(|x| !x.is_empty()).map(pulito));
    }
    p.join(pulito(&c.nome))
}

/// Un file nuovo, col primo nome libero: se qualcuno lo prende intanto si passa al successivo.
fn file_nuovo(p: &Path) -> io::Result<(PathBuf, File)> {
    for _ in 0..100 {
        let libero = sicuro::nome_libero(p, None);
        match OpenOptions::new().write(true).create_new(true).open(&libero) {
            Ok(f) => return Ok((libero, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub(super) fn non_pronto() -> Errore {
    Errore::esecuzione(t("Il disco di origine non è pronto o si è guastato: non insisto. Non scriverci, niente chkdsk. Se fa rumori meccanici ripetitivi spegnilo."))
}

/// Salva un file ritrovato.
pub fn salva(vol: &Volume, c: &Cancellato, dest: &Path, con_cartelle: bool, ferma: Option<&Ferma>) -> Esito<Salvato> {
    if let Dati::Fuori(f) = &c.dati {
        if f.cifrato {
            return Err(Errore::valore(t("file cifrato da Windows: non si può recuperare")));
        }
        // una misura rotta non deve riempire il disco di zeri
        let descritti = f.pezzi.iter().fold(0u64, |s, p| s.saturating_add(p.n)).saturating_mul(vol.cluster);
        if f.byte > descritti {
            return Err(Errore::valore(t("manca una parte dell'elenco dei pezzi di questo file")));
        }
    }
    let p = percorso(c, dest, con_cartelle);
    let cartella = p.parent().unwrap_or(dest);
    fs::create_dir_all(cartella)?;
    if c.byte.saturating_add(MARGINE) > archivi::spazio_libero(cartella)? {
        return Err(Errore::valore(tf("non c'è abbastanza spazio in {0}", &[&dest.display()])));
    }
    let (dove, mut file) = file_nuovo(&p)?;
    let scritto = scrivi(vol, &c.dati, &mut file, ferma);
    // disco non piu' pronto: un file di soli zeri non va scambiato per recuperato
    let scritto = scritto.and_then(|x| if vol.sorgente.non_pronto() { Err(non_pronto()) } else { Ok(x) });
    let (illeggibili, inizio, solo_zeri) = match scritto {
        Ok(x) => x,
        Err(e) => {
            // file nostro, appena creato e rimasto a meta'
            drop(file);
            let _ = sicuro::togli_nostro(&dove);
            return Err(e);
        }
    };
    if let Some(quando) = c.modificato.and_then(|m| u64::try_from(m).ok()).and_then(|m| UNIX_EPOCH.checked_add(Duration::from_secs(m))) {
        let _ = file.set_modified(quando);
    }
    drop(file);
    let giudizio = match inizio_giusto(&c.nome, &inizio) {
        _ if solo_zeri => Giudizio::Vuoto,
        // si apre davvero? (immagini, PDF, archivi)
        Some(true) if integrita::controlla(&dove, c.byte < A_FONDO).is_some() => Giudizio::Rovinato,
        Some(true) => Giudizio::Buono,
        Some(false) => Giudizio::Rovinato,
        None => Giudizio::NonSiSa,
    };
    Ok(Salvato { dove, byte: c.byte, illeggibili, giudizio })
}

/// Una foto ancora da salvare, rimpicciolita per stare in un quadrato di `lato`: (largo, alto, RGBA).
/// `None` = non e' una foto che sappiamo aprire, o e' rovinata.
pub fn anteprima(vol: &Volume, c: &Cancellato, lato: u32) -> Option<(u32, u32, Vec<u8>)> {
    let cifrato = matches!(&c.dati, Dati::Fuori(f) if f.cifrato);
    if c.byte > ANTEPRIMA || cifrato {
        return None;
    }
    let mut b = Vec::new();
    scrivi(vol, &c.dati, &mut b, None).ok()?;
    let mut l = image::ImageReader::new(io::Cursor::new(b)).with_guessed_format().ok()?;
    // un file rovinato puo' dichiarare misure assurde
    let mut tetto = image::Limits::default();
    tetto.max_alloc = Some(512 << 20);
    l.limits(tetto);
    // byte di chiunque: un decodificatore che inciampa non deve fermare il programma
    let img = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.decode())).ok()?.ok()?;
    let img = if img.width().max(img.height()) > lato { img.thumbnail(lato, lato) } else { img }.into_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

/// Salva piu' file; i problemi finiscono in `errori` e si va avanti.
pub fn salva_tutti(
    vol: &Volume,
    voci: &[Cancellato],
    dest: &Path,
    con_cartelle: bool,
    errori: &mut Vec<String>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Vec<Salvato> {
    // in ordine di posizione sul disco: la testina fa meno strada
    let posto = |c: &Cancellato| match &c.dati {
        Dati::Fuori(f) => f.pezzi.iter().find_map(|p| p.lcn).unwrap_or(0),
        Dati::Dentro(_) => 0,
    };
    let mut ordine: Vec<&Cancellato> = voci.iter().collect();
    ordine.sort_by_key(|c| posto(c));
    let mut fatti = Vec::new();
    for (i, c) in ordine.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        if vol.sorgente.non_pronto() {
            errori.push(non_pronto().to_string());
            break;
        }
        match salva(vol, c, dest, con_cartelle, ferma) {
            Ok(s) => fatti.push(s),
            Err(Errore::Annullato) => break,
            Err(e) => errori.push(format!("{}: {e}", pulito(&c.nome))),
        }
        if let Some(av) = avanzamento {
            av(i + 1, ordine.len());
        }
    }
    fatti
}

/// Scrive il contenuto: (byte illeggibili, primi byte, erano tutti zeri).
fn scrivi(vol: &Volume, dati: &Dati, file: &mut dyn Write, ferma: Option<&Ferma>) -> Esito<(u64, Vec<u8>, bool)> {
    let f = match dati {
        Dati::Dentro(b) => {
            file.write_all(b)?;
            return Ok((0, b.clone(), b.iter().all(|x| *x == 0)));
        }
        Dati::Fuori(f) => f,
    };
    let passo = if f.unita > 0 { f.unita * vol.cluster } else { BLOCCO };
    let (mut illeggibili, mut inizio, mut solo_zeri, mut da) = (0u64, Vec::new(), true, 0u64);
    let mut lettore = Lettore { pezzi: &f.pezzi, i: 0, prima: 0 };
    while da < f.byte {
        if ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let lungo = (f.byte - da).min(passo);
        let mut b = if f.unita > 0 {
            lettore.unita_compressa(vol, f, da, &mut illeggibili)
        } else {
            let mut b = vec![0u8; lungo as usize];
            if da < f.validi {
                lettore.leggi(vol, da, &mut b, &mut illeggibili);
            }
            b
        };
        b.resize(lungo as usize, 0);
        // oltre la parte davvero scritta il file vale zero, qualunque cosa ci sia sul disco
        let validi = usize::try_from(f.validi.saturating_sub(da)).unwrap_or(usize::MAX);
        if let Some(coda) = b.get_mut(validi..) {
            coda.fill(0);
        }
        if da == 0 {
            inizio = b.get(..b.len().min(4096)).unwrap_or_default().to_vec();
        }
        solo_zeri = solo_zeri && b.iter().all(|x| *x == 0);
        file.write_all(&b)?;
        da += lungo;
    }
    Ok((illeggibili, inizio, solo_zeri))
}

/// Legge i pezzi in fila ricordando dov'era: un file puo' averne centinaia di migliaia.
struct Lettore<'a> {
    pezzi: &'a [Pezzo],
    i: usize,
    /// cluster del file prima del pezzo `i`
    prima: u64,
}

impl Lettore<'_> {
    /// I pezzi da quello che contiene il cluster `vcn` in poi, e il cluster a cui cominciano.
    fn da(&mut self, vcn: u64) -> (&[Pezzo], u64) {
        while let Some(p) = self.pezzi.get(self.i).filter(|p| self.prima + p.n <= vcn) {
            self.prima += p.n;
            self.i += 1;
        }
        (self.pezzi.get(self.i..).unwrap_or_default(), self.prima)
    }

    fn leggi(&mut self, vol: &Volume, da: u64, b: &mut [u8], illeggibili: &mut u64) {
        let (pezzi, prima) = self.da(da / vol.cluster);
        let da = da - prima * vol.cluster;
        if vol.leggi_flusso(pezzi, da, b).is_ok() {
            return;
        }
        // un settore rovinato non fa perdere tutto il blocco
        for (k, p) in b.chunks_mut(4096).enumerate() {
            if vol.leggi_flusso(pezzi, da + k as u64 * 4096, p).is_err() {
                p.fill(0);
                *illeggibili += p.len() as u64;
            }
        }
    }

    /// Un'unita' di compressione (di solito 16 cluster): tutta piena = non compressa, tutta vuota =
    /// zeri, piena solo all'inizio = compressa.
    fn unita_compressa(&mut self, vol: &Volume, f: &Fuori, da: u64, illeggibili: &mut u64) -> Vec<u8> {
        let intera = (f.unita * vol.cluster) as usize;
        let (pezzi, prima) = self.da(da / vol.cluster);
        let mut salta = da / vol.cluster - prima;
        let (mut pieni, mut visti) = (0, 0);
        for p in pezzi {
            let n = (p.n - salta).min(f.unita - visti);
            salta = 0;
            visti += n;
            if p.lcn.is_none() || visti > f.unita {
                break;
            }
            pieni += n;
            if visti == f.unita {
                break;
            }
        }
        if pieni == 0 {
            return vec![0; intera];
        }
        let mut b = vec![0u8; (pieni * vol.cluster) as usize];
        self.leggi(vol, da, &mut b, illeggibili);
        if pieni == f.unita {
            return b;
        }
        scompatta(&b, intera).unwrap_or_else(|| {
            *illeggibili += intera as u64;
            vec![0; intera]
        })
    }
}
