// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I file che un annullamento ha rimesso al loro posto, da qualunque parte sia partito (Registro,
//! riga di comando, telefono). Chi sorveglia una cartella li vede comparire, e senza questo elenco li
//! prenderebbe per arrivi. Una riga JSON per file, `[percorso, byte, data in ns, quando]`, scritta PRIMA
//! di muoverlo: chi lo vede comparire la trova gia'. Le righe sono in ordine di tempo.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::cartella_dati;
use super::registro::ora_secondi;
use crate::base::{nome, testo};
use crate::condiviso;

/// Dopo tanto tempo una riga non serve piu': chi sorveglia ha riguardato la cartella da un pezzo.
const SCADENZA_S: f64 = 60.0 * 86_400.0;
/// Oltre questa misura si tolgono le righe scadute.
const TROPPO: u64 = 4 * 1024 * 1024;
/// Oltre questa se ne va anche la meta' piu' vecchia di quelle buone.
const MASSIMO: u64 = 32 * 1024 * 1024;
/// Un disco FAT arrotonda la data a due secondi.
const SCARTO_NS: u64 = 2_100_000_000;

/// (byte, data di modifica in nanosecondi)
pub type Firma = (u64, i64);

type Riga = (String, u64, i64, f64);

fn file() -> PathBuf {
    cartella_dati().join("rimessi.jsonl")
}

/// Byte e data di modifica di un file.
pub fn firma(md: &fs::Metadata) -> Firma {
    let passati = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    (md.len(), passati.and_then(|d| i64::try_from(d.as_nanos()).ok()).unwrap_or(0))
}

/// Segna i file che si stanno per rimettere: (dove sono adesso, dove tornano). Un errore va detto, ma non
/// deve fermare l'annullamento, che conta di piu'.
pub(crate) fn segna<'a>(mosse: impl IntoIterator<Item = (&'a Path, &'a Path)>) -> io::Result<()> {
    let ora = ora_secondi();
    let mut righe = String::new();
    for (da, a) in mosse {
        let Some(md) = fs::symlink_metadata(da).ok().filter(fs::Metadata::is_file) else { continue };
        let (byte, ns) = firma(&md);
        let a = std::path::absolute(a).unwrap_or_else(|_| a.to_path_buf()); // chi legge sta in un'altra cartella
        righe.push_str(&json!([testo(&a), byte, ns, ora]).to_string());
        righe.push('\n');
    }
    if righe.is_empty() {
        return Ok(());
    }
    let f = file();
    // senza lucchetto si aggiunge e basta: una riga in fondo non rovina quelle degli altri
    condiviso::sotto_lucchetto(&f, || {
        pulisci(&f, ora);
        aggiungi(&f, &righe)
    })
    .unwrap_or_else(|_| aggiungi(&f, &righe))
}

fn aggiungi(f: &Path, righe: &str) -> io::Result<()> {
    let mut opzioni = OpenOptions::new();
    opzioni.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opzioni, 0o600);
    // l'a-capo davanti: una riga rimasta a meta' (computer spento) non si porta via la prima di queste
    opzioni.open(f)?.write_all(format!("\n{righe}").as_bytes())
}

/// Toglie le righe che non servono piu', se il file e' grande. Dopo, la prima e' buona e la misura e' sotto
/// il massimo: non si rifa' a ogni file rimesso. Se non riesce, il file resta com'era.
fn pulisci(f: &Path, ora: f64) {
    let misura = fs::metadata(f).map_or(0, |m| m.len());
    if misura <= TROPPO || (misura <= MASSIMO && !prima_scaduta(f, ora)) {
        return;
    }
    let Ok(byte) = fs::read(f) else { return };
    let vecchie = String::from_utf8_lossy(&byte);
    let mut posto = MASSIMO as usize / 2;
    let mut buone: Vec<&str> = vecchie
        .lines()
        .rev()
        .filter(|r| leggi_riga(r).is_some_and(|r| ora - r.3 < SCADENZA_S))
        .take_while(|r| {
            let ci_sta = r.len() < posto;
            posto = posto.saturating_sub(r.len() + 1);
            ci_sta
        })
        .collect();
    buone.reverse();
    let _ = condiviso::scrivi(f, &(buone.join("\n") + "\n"));
}

fn prima_scaduta(f: &Path, ora: f64) -> bool {
    let Ok(f) = File::open(f) else { return false };
    let mut righe = BufReader::new(f).split(b'\n').map_while(Result::ok);
    righe.find_map(|r| leggi_riga(&String::from_utf8_lossy(&r))).is_none_or(|r| ora - r.3 >= SCADENZA_S)
}

fn leggi_riga(r: &str) -> Option<Riga> {
    serde_json::from_str(r).ok()
}

/// Un file rimesso: dove, com'era, quando.
type Rimesso = (PathBuf, Firma, f64);
/// Due cartelle sono la stessa? E quando lo si e' chiesto.
type Uguali = (bool, Instant);

/// L'elenco com'era in un certo momento.
#[derive(Debug, Default)]
struct Elenco {
    file: PathBuf,
    /// misura e data del file quando si e' letto, e da quando valgono le righe tenute
    com_era: Option<(u64, SystemTime)>,
    dal: f64,
    righe: Vec<Rimesso>,
    /// nome in minuscolo -> le righe che si chiamano cosi'
    nomi: HashMap<String, Vec<usize>>,
    /// firma -> le righe: un file rimesso puo' cambiare nome prima che lo si guardi
    firme: HashMap<Firma, Vec<usize>>,
    /// le coppie di cartelle gia' confrontate: chiederlo al disco per ogni file, in rete, e' lento
    cartelle: Mutex<HashMap<(PathBuf, PathBuf), Uguali>>,
}

/// L'ultimo letto: chi sorveglia lo chiede a ogni giro, e quasi sempre il file e' quello di prima.
static ULTIMO: Mutex<Option<Arc<Elenco>>> = Mutex::new(None);

/// Un «no» si richiede dopo un po': la cartella poteva non vedersi.
const NO_VALE: Duration = Duration::from_secs(600);

/// I file rimessi da un certo momento.
#[derive(Debug, Default)]
pub struct Rimessi {
    elenco: Arc<Elenco>,
}

impl Rimessi {
    /// Quelli rimessi da `dal` in poi (secondi). Se da allora non si e' scritto niente, non si legge neanche.
    pub fn leggi(dal: f64) -> Self {
        let f = file();
        let com_era = fs::metadata(&f).and_then(|m| Ok((m.len(), m.modified()?))).ok();
        let scritto = com_era.and_then(|(_, t)| t.duration_since(UNIX_EPOCH).ok());
        if scritto.is_none_or(|t| t.as_secs_f64() + 2.0 < dal) {
            return Rimessi::default();
        }
        let mut ultimo = ULTIMO.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(e) = ultimo.as_ref().filter(|e| e.file == f && e.com_era == com_era && e.dal <= dal) {
            return Rimessi { elenco: e.clone() };
        }
        let testo = fs::read(&f).unwrap_or_default();
        let mut e = Elenco { file: f, com_era, dal, ..Default::default() };
        for (p, byte, ns, quando) in String::from_utf8_lossy(&testo).lines().filter_map(leggi_riga) {
            if quando >= dal {
                let (p, i) = (PathBuf::from(p), e.righe.len());
                e.nomi.entry(nome(&p).to_lowercase()).or_default().push(i);
                e.firme.entry((byte, ns)).or_default().push(i);
                e.righe.push((p, (byte, ns), quando));
            }
        }
        let elenco = Arc::new(e);
        *ultimo = Some(elenco.clone());
        Rimessi { elenco }
    }

    /// `p` e' uno di loro, col suo nome o con uno nuovo? `vale` guarda una riga: il file da allora e'
    /// cambiato?, e quando e' stato rimesso. `stessa`: due cartelle sono la stessa?
    pub fn contiene(
        &self,
        p: &Path,
        firma: Firma,
        vale: impl Fn(bool, f64) -> bool,
        stessa: impl Fn(&Path, &Path) -> bool,
    ) -> bool {
        let e = &self.elenco;
        let col_nome = e.nomi.get(&nome(p).to_lowercase()).into_iter().flatten();
        let righe = col_nome.chain(e.firme.get(&firma).into_iter().flatten()).filter_map(|i| e.righe.get(*i));
        for (q, f, quando) in righe {
            let cambiato = f.0 != firma.0 || f.1.abs_diff(firma.1) >= SCARTO_NS;
            let (true, Some(a), Some(b)) = (vale(cambiato, *quando), p.parent(), q.parent()) else { continue };
            if a == b || e.stessa(a, b, &stessa) {
                return true;
            }
        }
        false
    }
}

impl Elenco {
    fn stessa(&self, a: &Path, b: &Path, chiedi: impl Fn(&Path, &Path) -> bool) -> bool {
        let coppia = (a.to_path_buf(), b.to_path_buf());
        let mut cartelle = self.cartelle.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((si, quando)) = cartelle.get(&coppia)
            && (*si || quando.elapsed() < NO_VALE)
        {
            return *si;
        }
        let si = chiedi(a, b);
        cartelle.insert(coppia, (si, Instant::now()));
        si
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    fn c_e(p: &Path, firma: Firma) -> bool {
        Rimessi::leggi(0.0).contiene(p, firma, |cambiato, _| !cambiato, |a, b| a == b)
    }

    #[test]
    fn si_riconosce_finche_non_cambia() {
        let p = Prova::nuova();
        let da = p.file("ordinati/a.txt", "x");
        let a = p.d.join("A.txt");
        let prima = ora_secondi();
        segna([(da.as_path(), a.as_path()), (&p.d.join("non_c_e"), &p.d.join("b.txt"))]).unwrap();
        let (byte, ns) = firma(&fs::metadata(&da).unwrap());
        assert!(c_e(&a, (byte, ns)));
        assert!(c_e(&a, (byte, ns - 1_500_000_000)), "la data di un disco FAT");
        assert!(!c_e(&a, (byte, ns + 5_000_000_000)));
        assert!(!c_e(&a, (byte + 1, ns)));
        assert!(!c_e(&p.d.join("b.txt"), (byte, ns - 1_500_000_000)), "non c'era: non e' scritto");
        assert!(!c_e(&p.t.join("A.txt"), (byte, ns)), "in un'altra cartella");
        // chi legge sa quando, e se da allora il file e' cambiato
        let dopo = |t: f64| Rimessi::leggi(prima).contiene(&a, (byte + 1, ns), |cambiato, q| cambiato && q >= t, |a, b| a == b);
        assert!(dopo(prima) && !dopo(prima + 60.0));
        assert!(Rimessi::leggi(prima + 60.0).elenco.righe.is_empty());
        // ha gia' cambiato nome: lo si riconosce da com'e'; un altro file con quel nome no
        assert!(c_e(&p.d.join("rinominato.txt"), (byte, ns)));
        assert!(!c_e(&p.d.join("rinominato.txt"), (byte, ns - 1_500_000_000)));
        // lo stesso file non si rilegge; se si scrive ancora, si'
        let (uno, due) = (Rimessi::leggi(prima), Rimessi::leggi(prima));
        assert!(Arc::ptr_eq(&uno.elenco, &due.elenco));
        segna([(da.as_path(), &*p.d.join("c.txt"))]).unwrap();
        assert!(c_e(&p.d.join("c.txt"), (byte, ns)));
    }

    #[test]
    fn i_percorsi_relativi_diventano_assoluti() {
        let p = Prova::nuova();
        let f = p.file("a.txt", "x");
        segna([(f.as_path(), Path::new("dentro/a.txt"))]).unwrap();
        let scritta = fs::read_to_string(file()).unwrap();
        let riga = leggi_riga(scritta.trim()).unwrap();
        assert_eq!(PathBuf::from(riga.0), std::path::absolute("dentro/a.txt").unwrap());
    }

    #[test]
    fn le_righe_scadute_e_quelle_rotte_se_ne_vanno() {
        let p = Prova::nuova();
        let f = p.file("a.txt", "x");
        let riga = |n: &str, quando: f64| json!([testo(&p.d.join(n)), 1, 2, quando]).to_string();
        let (vecchia, recente) = (riga("vecchia.txt", 3.0), riga("recente.txt", ora_secondi()));
        fs::create_dir_all(cartella_dati()).unwrap();
        // l'ultima e' rimasta a meta': la prossima si legge lo stesso
        fs::write(file(), [vecchia.as_bytes(), b"\nrotta \xff\n", recente.as_bytes(), b"\n[\"a met"].concat()).unwrap();
        assert!(c_e(&p.d.join("recente.txt"), (1, 2)));
        segna([(f.as_path(), f.as_path())]).unwrap();
        assert!(c_e(&f, firma(&fs::metadata(&f).unwrap())));
        // oltre la misura si riscrive senza quelle che non servono
        let buone = || fs::read_to_string(file()).unwrap().lines().filter(|r| !r.is_empty()).count();
        let tante = |r: &str, misura: u64| format!("{r}\n").repeat(misura as usize / r.len() + 1);
        fs::write(file(), tante(&vecchia, TROPPO) + &recente).unwrap();
        segna([(f.as_path(), f.as_path())]).unwrap();
        assert_eq!(buone(), 2);
        // tutte buone: si aggiunge e basta, fino al massimo; oltre, resta la meta' piu' nuova
        fs::write(file(), tante(&recente, TROPPO)).unwrap();
        let prima = buone();
        segna([(f.as_path(), f.as_path())]).unwrap();
        assert_eq!(buone(), prima + 1);
        fs::write(file(), tante(&recente, MASSIMO)).unwrap();
        segna([(f.as_path(), f.as_path())]).unwrap();
        assert!(fs::metadata(file()).unwrap().len() <= MASSIMO / 2 + 1000);
        assert!(c_e(&f, firma(&fs::metadata(&f).unwrap())));
    }
}
