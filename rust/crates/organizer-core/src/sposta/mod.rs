// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sposta e smista:
//! - raccogli: file (di certe estensioni o tutti) da tutte le sottocartelle in una cartella;
//! - smista per lettera: in cartelle A..Z, il resto in «#»;
//! - smista per estensione: in cartelle PDF, EPUB...;
//! - smista per data: Anno/Anno-Mese dalla data di scatto (o di modifica).
//!
//! Mai sovrascrivere: nome occupato = «x (2).pdf». Gli spostamenti si possono annullare.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization;

use crate::base::{Avanzamento, Errore, Esito, Ferma, nome, ordina_percorsi, suffisso, suffisso_minuscolo};
use crate::lingua::{t, tf};
use crate::nuvola::solo_cloud;
use crate::sicuro::{GiroCestino, assoluto, cammina, cestino, nome_libero, scrivi_registro, sposta_file, tutti};

#[cfg(test)]
mod prove;

/// Collaudi: file la cui data è «impossibile» (come una `cartella_data` che alza un errore).
pub type DataImpossibile = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Una mossa: (da, a).
pub type Mossa = (PathBuf, PathBuf);

fn estensioni_insieme<S: AsRef<str>>(estensioni: &[S]) -> HashSet<String> {
    estensioni
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect()
}

/// Un pezzo di percorso da confrontare: su Windows maiuscole e minuscole sono la stessa cosa.
fn pezzo(c: Component) -> String {
    let s = c.as_os_str().to_string_lossy();
    if cfg!(windows) { s.to_lowercase() } else { s.into_owned() }
}

/// `cartella` è `p` o la contiene (confronto per pezzi, come `Path` di Python).
fn sotto_o_uguale(p: &Path, cartella: &Path) -> bool {
    let a: Vec<String> = p.components().map(pezzo).collect();
    let b: Vec<String> = cartella.components().map(pezzo).collect();
    a.len() >= b.len() && a[..b.len()] == b[..]
}

/// Stessa cartella anche scritta in due modi (maiuscole, «.», nomi corti 8.3).
pub fn stessa_cartella(a: &Path, b: &Path) -> bool {
    // la cartella di «new.txt» e' "" per Rust, «.» per Python: e' quella di lavoro
    let punto = |p: &Path| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() };
    let (a, b) = (&punto(a), &punto(b));
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => {
            let (x, y) = (assoluto(a), assoluto(b));
            x.components().map(pezzo).eq(y.components().map(pezzo))
        }
    }
}

fn i_file<S: AsRef<str>>(
    sorgente: &Path,
    sottocartelle: bool,
    estensioni: &[S],
    escludi: Option<&Path>,
) -> Vec<PathBuf> {
    let est = estensioni_insieme(estensioni);
    // assoluto: «ordinati» e «C:\x\ordinati» sono la stessa
    let escludi = escludi.map(assoluto).filter(|e| !stessa_cartella(e, &assoluto(sorgente))); // smista sul posto: i gia' a posto li salta `piano`
    tutti(sorgente, sottocartelle, None)
        .filter(|p| p.is_file() && (est.is_empty() || est.contains(&suffisso_minuscolo(p))))
        .filter(|p| match &escludi {
            Some(e) => !sotto_o_uguale(&assoluto(p), e) || assoluto(p) == *e, // destinazione dentro la sorgente
            None => true,
        })
        .collect()
}

/// Le mosse senza sovrascrivere: nomi uguali diventano «x (2)»; un file già al suo posto si salta.
pub fn piano(coppie: Vec<Mossa>) -> Vec<Mossa> {
    let mut occupati = HashSet::new();
    let mut out = Vec::new();
    for (p, dest) in coppie {
        let stesso_nome = nome(&dest).to_lowercase() == nome(&p).to_lowercase();
        let (Some(sd), Some(sp)) = (dest.parent(), p.parent()) else { continue };
        if stesso_nome && stessa_cartella(sd, sp) {
            continue; // gia' al suo posto (anche scritta in un altro modo: ., 8.3)
        }
        let libero = nome_libero(&dest, Some(&mut occupati));
        out.push((p, libero));
    }
    out
}

fn ordinati<S: AsRef<str>>(sorgente: &Path, sottocartelle: bool, estensioni: &[S], escludi: &Path) -> Vec<PathBuf> {
    let mut f = i_file(sorgente, sottocartelle, estensioni, Some(escludi));
    ordina_percorsi(&mut f);
    f
}

/// Tutti i file (di quelle estensioni) in una cartella sola.
pub fn piano_raccogli<S: AsRef<str>>(
    sorgente: &Path,
    destinazione: &Path,
    estensioni: &[S],
    sottocartelle: bool,
) -> Vec<Mossa> {
    piano(
        ordinati(sorgente, sottocartelle, estensioni, destinazione)
            .into_iter()
            .map(|p| (p.clone(), destinazione.join(nome(&p))))
            .collect(),
    )
}

/// La cartella A..Z di un nome; «#» per cifre, simboli e lettere di altri alfabeti.
pub fn lettera(nome: &str) -> String {
    let primo: String = nome.chars().take(1).collect();
    let c: String = primo.nfkd().take(1).collect::<String>().to_uppercase();
    if c.as_str() >= "A" && c.as_str() <= "Z" { c } else { "#".to_string() }
}

/// In cartelle A..Z.
pub fn piano_smista_az<S: AsRef<str>>(
    sorgente: &Path,
    destinazione: &Path,
    estensioni: &[S],
    sottocartelle: bool,
) -> Vec<Mossa> {
    piano(
        ordinati(sorgente, sottocartelle, estensioni, destinazione)
            .into_iter()
            .map(|p| {
                let n = nome(&p);
                (p, destinazione.join(lettera(&n)).join(&n))
            })
            .collect(),
    )
}

/// La cartella di un'estensione: «PDF», «SENZA_ESTENSIONE».
pub fn cartella_estensione(p: &Path) -> String {
    let e = suffisso(p).trim_start_matches('.').to_uppercase();
    if e.is_empty() {
        "SENZA_ESTENSIONE".to_string()
    } else if crate::sicuro::NOMI_RISERVATI.contains(&e.as_str()) {
        // «.aux», «.prn», «.con»: Windows non lascia creare una cartella con quel nome
        format!("_{e}")
    } else {
        e
    }
}

/// In cartelle PDF, EPUB...
pub fn piano_smista_estensione<S: AsRef<str>>(
    sorgente: &Path,
    destinazione: &Path,
    estensioni: &[S],
    sottocartelle: bool,
) -> Vec<Mossa> {
    piano(
        ordinati(sorgente, sottocartelle, estensioni, destinazione)
            .into_iter()
            .map(|p| {
                let d = destinazione.join(cartella_estensione(&p)).join(nome(&p));
                (p, d)
            })
            .collect(),
    )
}

/// «2026/2026-12»: anno e mese dello scatto (EXIF) per le foto, altrimenti della data di modifica.
pub fn cartella_data(p: &Path) -> Esito<String> {
    if let Some(finto) = crate::innesto!("sposta.data_impossibile", DataImpossibile)
        && finto(p)
    {
        return Err(Errore::valore(tf("{0}: data del file impossibile, rinominalo senza {{data}}", &[&nome(p)])));
    }
    let scatto = if crate::rinomina::ESTENSIONI_FOTO.contains(&suffisso_minuscolo(p).as_str()) {
        crate::rinomina::data_scatto(p)
    } else {
        None
    };
    let d = match scatto {
        Some(d) => d,
        None => crate::rinomina::data_file(p)?,
    };
    Ok(format!("{}/{}", d.format("%Y"), d.format("%Y-%m")))
}

/// `cartella` + un percorso relativo con «/».
pub fn unisci(cartella: &Path, rel: &str) -> PathBuf {
    rel.split('/').filter(|x| !x.is_empty()).fold(cartella.to_path_buf(), |c, x| c.join(x))
}

/// Anno/Anno-Mese dalla data di scatto: le foto del telefono tornano in ordine di tempo.
/// Un file sparito, illeggibile o con una data impossibile non si propone.
pub fn piano_smista_data<S: AsRef<str>>(
    sorgente: &Path,
    destinazione: &Path,
    estensioni: &[S],
    sottocartelle: bool,
) -> Vec<Mossa> {
    let coppie = ordinati(sorgente, sottocartelle, estensioni, destinazione)
        .into_iter()
        .filter_map(|p| {
            let c = cartella_data(&p).ok()?;
            let d = unisci(destinazione, &c).join(nome(&p));
            Some((p, d))
        })
        .collect();
    piano(coppie)
}

/// L'esito di [`esegui`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Esiti {
    pub fatti: usize,
    pub errori: Vec<String>,
    /// il registro per annullare (nessuno con `copia`)
    pub registro: Option<PathBuf>,
    /// i file andati, da dov'erano
    pub andati: Vec<PathBuf>,
}

/// Cosa fare di un file identico, byte per byte, a quello che a destinazione ha il suo nome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uguali {
    /// restano tutti e due: il nuovo prende « (2)»
    Affianca,
    /// la copia vecchia va nel Cestino e il nuovo prende il suo posto
    Sostituisci,
    /// il file resta dov'è
    Lascia,
}

/// Il posto che il file avrebbe col suo nome, senza il « (2)».
fn originale(da: &Path, a: &Path) -> Option<PathBuf> {
    Some(a.parent()?.join(da.file_name()?))
}

/// Stessi byte. Un collegamento, un file solo cloud (leggerlo lo scarica) o illeggibile non è
/// mai «uguale».
fn stesso_contenuto(uno: &Path, altro: &Path, ferma: Option<&Ferma>) -> bool {
    use std::io::Read;
    let (Ok(m1), Ok(m2)) = (fs::symlink_metadata(uno), fs::symlink_metadata(altro)) else { return false };
    if !m1.is_file() || !m2.is_file() || m1.len() != m2.len() || solo_cloud(&m1) || solo_cloud(&m2) {
        return false;
    }
    let (Ok(mut a), Ok(mut b)) = (fs::File::open(uno), fs::File::open(altro)) else { return false };
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        if ferma.is_some_and(Ferma::richiesto) {
            return false;
        }
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            // anche l'altro deve essere finito: uno dei due potrebbe stare crescendo
            return b.read(&mut y).is_ok_and(|resto| resto == 0);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Le mosse (posizioni nel piano) il cui file c'è già, identico e con lo stesso nome, a
/// destinazione.
pub fn identici(piano: &[Mossa], ferma: Option<&Ferma>) -> Vec<usize> {
    piano
        .iter()
        .enumerate()
        .filter(|(_, (da, a))| originale(da, a).is_some_and(|o| o != *a && stesso_contenuto(da, &o, ferma)))
        .map(|(i, _)| i)
        .collect()
}

/// Applica la scelta ai file identici. Ritorna il piano da eseguire e le destinazioni la cui
/// copia vecchia va prima nel Cestino (una sola mossa per destinazione: le altre restano « (2)»).
pub fn con_uguali(mut piano: Vec<Mossa>, uguali: &[usize], scelta: Uguali) -> (Vec<Mossa>, HashSet<PathBuf>) {
    let mut sostituire = HashSet::new();
    let mut presi = HashSet::new();
    match scelta {
        Uguali::Affianca => {}
        Uguali::Sostituisci => {
            for &i in uguali {
                if let Some((da, a)) = piano.get_mut(i)
                    && let Some(o) = originale(da, a)
                    // Windows e Mac non distinguono maiuscole e minuscole nei nomi
                    && presi.insert(o.to_string_lossy().to_lowercase())
                {
                    sostituire.insert(o.clone());
                    *a = o;
                }
            }
        }
        Uguali::Lascia => {
            let fuori: HashSet<usize> = uguali.iter().copied().collect();
            piano = piano.into_iter().enumerate().filter(|(i, _)| !fuori.contains(i)).map(|(_, m)| m).collect();
        }
    }
    (piano, sostituire)
}

/// Sposta (o copia) secondo il piano. Copia = nessun registro (l'originale resta).
/// `togli_vuote_da`: dopo lo spostamento toglie le sottocartelle rimaste vuote.
pub fn esegui(
    piano: &[Mossa],
    copia: bool,
    togli_vuote_da: Option<&Path>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esiti {
    esegui_sostituendo(piano, &HashSet::new(), copia, togli_vuote_da, ferma, avanzamento)
}

/// [`esegui`], mandando prima nel Cestino le copie identiche indicate da [`con_uguali`]. Se il
/// Cestino non c'è, o i due file non sono più uguali, quella mossa non si fa.
pub fn esegui_sostituendo(
    piano: &[Mossa],
    sostituire: &HashSet<PathBuf>,
    copia: bool,
    togli_vuote_da: Option<&Path>,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esiti {
    let mut fatte = Vec::new();
    let mut esiti = Esiti::default();
    // le copie sostituite finiscono in un registro del Cestino: si rimettono dalla scheda Registro
    let _giro = (!sostituire.is_empty()).then(|| GiroCestino::nuovo(&t("File identici")));
    for (i, (da, a)) in piano.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let esito = a.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| {
            if sostituire.contains(a) && a.exists() {
                // ricontrollo: fra la domanda e adesso uno dei due può essere cambiato
                if !stesso_contenuto(da, a, ferma) {
                    return Err(std::io::Error::other(t("i due file non sono più identici: non tocco niente")));
                }
                cestino(a, true)?;
            }
            sposta_file(da, a, copia)
        });
        match esito {
            Ok(()) => fatte.push((da.clone(), a.clone())),
            Err(e) => esiti.errori.push(format!("{}: {e}", nome(da))),
        }
        if let Some(av) = avanzamento {
            av(i + 1, piano.len());
        }
    }
    if !copia {
        match scrivi_registro("sposta", &fatte, &tf("{0} file", &[&fatte.len()])) {
            Ok(r) => esiti.registro = r,
            // i file sono gia' spostati: dirlo
            Err(e) => {
                esiti.errori.push(tf("spostati, ma registro non scritto (annullamento non disponibile): {0}", &[&e]))
            }
        }
        if let Some(radice) = togli_vuote_da {
            togli_vuote_lasciate(radice, &fatte);
        }
    }
    esiti.fatti = fatte.len();
    esiti.andati = fatte.into_iter().map(|(da, _)| da).collect();
    esiti
}

/// Toglie le cartelle rimaste vuote DOPO le mosse: quelle da cui e' partito un file, e le loro
/// madri fino a `radice` (esclusa). Una cartella che era gia' vuota prima non si tocca: forse
/// qualcuno la tiene apposta, e l'annullamento non saprebbe ricrearla.
fn togli_vuote_lasciate(radice: &Path, fatte: &[Mossa]) {
    for (da, _) in fatte {
        let mut cartella = da.parent();
        while let Some(c) = cartella {
            if c == radice || !c.starts_with(radice) {
                break;
            }
            // `remove_dir` rifiuta quelle non vuote (e quelle gia' tolte): si riprova a ogni
            // mossa, perche' una madre si svuota solo quando parte l'ultima figlia
            if fs::remove_dir(c).is_err() {
                break;
            }
            cartella = c.parent();
        }
    }
}

/// Toglie le sottocartelle rimaste vuote (`remove_dir` rifiuta quelle non vuote).
pub fn togli_cartelle_vuote(radice: &Path) -> usize {
    let mut n = 0;
    for passo in cammina(radice, true, None) {
        if passo.cartella == radice {
            continue;
        }
        if fs::remove_dir(&passo.cartella).is_ok() {
            n += 1;
        }
    }
    n
}
