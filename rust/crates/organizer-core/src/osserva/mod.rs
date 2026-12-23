// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cartella osservata: guarda una cartella (es. Download) e propone, o fa da solo se l'utente lo
//! sceglie, lo smistamento dei file NUOVI. Un file è pronto solo quando è stabile: stessa
//! dimensione e data per `stabile_s` secondi, non è un file temporaneo di un download in corso e
//! non è aperto da un altro programma. All'avvio i file già presenti non contano (baseline),
//! salvo che dalla finestra si risponda «Sì» alla domanda su di loro.
//! Nessuna cancellazione: si sposta con registro (annullabile). [`passo`] non tocca niente: stesso
//! codice per finestra, riga di comando e collaudi.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::base::{Errore, Esito, nome, suffisso_minuscolo};
use crate::lingua::tf;
use crate::sicuro::{collegamento, nome_storto};
use crate::sposta::{self, Mossa};

#[cfg(test)]
mod prove;

/// Estensioni dei download ancora in corso.
pub const TEMPORANEI: &[&str] =
    &[".part", ".crdownload", ".tmp", ".download", ".opdownload", ".partial", ".temp", ".!ut", ".aria2"];
/// Le regole di smistamento.
pub const REGOLE: &[&str] = &["estensione", "az", "raccogli", "data"];

/// Quello che si ricorda di un file visto (lo stesso JSON di Python).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visto {
    /// (byte, data di modifica in nanosecondi)
    pub firma: (u64, i64),
    /// quando la firma è stata vista così la prima volta (secondi)
    pub visto: f64,
    /// già presente all'avvio: non si propone mai
    pub gia: bool,
}

/// La firma di un file «già presente» che alla prima lettura non si leggeva.
const SENZA_FIRMA: (u64, i64) = (u64::MAX, 0);

/// Percorso del file -> quello che se ne ricorda.
pub type Stato = HashMap<String, Visto>;

/// Windows: un programma che scrive ancora il file ne impedisce l'apertura in scrittura.
fn in_uso(p: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    match fs::metadata(p) {
        Err(_) => return true,
        Ok(m) if m.permissions().readonly() => return false, // apertura in scrittura impossibile: basta la stabilita'
        Ok(_) => {}
    }
    fs::OpenOptions::new().read(true).write(true).open(p).is_err()
}

/// Nascosto o di sistema (desktop.ini, thumbs.db): solo su Windows.
#[cfg(windows)]
fn nascosto(m: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x6 != 0
}

#[cfg(not(windows))]
fn nascosto(_m: &fs::Metadata) -> bool {
    false
}

/// I file da guardare; `None` = la cartella adesso non si legge, o ha smesso a meta' elenco (disco
/// staccato, rete caduta).
fn candidati<S: AsRef<str>>(cartella: &Path, estensioni: &[S]) -> Option<Vec<PathBuf>> {
    let est: HashSet<String> = estensioni
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect();
    let voci = fs::read_dir(cartella).ok()?;
    let mut out = Vec::new();
    for v in voci {
        let v = v.ok()?;
        let p = v.path();
        let Ok(tipo) = v.file_type() else { continue };
        if !tipo.is_file() || collegamento(&p) {
            continue;
        }
        // illeggibile adesso: resta in elenco, decide `leggi` (un file sparito esce al giro dopo)
        if fs::symlink_metadata(&p).is_ok_and(|md| nascosto(&md)) {
            continue;
        }
        let n = nome(&p);
        if nome_storto(&n) {
            continue; // Windows non lo sa toccare (punto o spazio in fondo)
        }
        let e = suffisso_minuscolo(&p);
        if n.starts_with("~$") || n.starts_with('.') || TEMPORANEI.contains(&e.as_str()) {
            continue;
        }
        if !est.is_empty() && !est.contains(&e) {
            continue;
        }
        out.push(p);
    }
    Some(out)
}

fn adesso_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Un giro di controllo. `stato` ricorda quello che si è visto (si aggiorna da solo).
/// `baseline`: i file che ci sono ora sono «già presenti» e non si propongono mai.
/// Ritorna i file nuovi e stabili, pronti per essere smistati, in ordine di nome.
pub fn passo<S: AsRef<str>>(
    cartella: &Path,
    stato: &mut Stato,
    adesso: Option<f64>,
    stabile_s: f64,
    baseline: bool,
    estensioni: &[S],
) -> Vec<PathBuf> {
    leggi(cartella, stato, adesso, stabile_s, baseline, estensioni).unwrap_or_default()
}

/// Come [`passo`], ma `None` = la cartella adesso non si legge: quello che si e' visto resta, se no al
/// ritorno i file di prima sembrerebbero tutti nuovi. Un file solo che non si legge (su Windows uno
/// chiamato `nul` non si legge mai) non ferma gli altri: con `baseline` e' «già presente» anche lui.
pub fn leggi<S: AsRef<str>>(
    cartella: &Path,
    stato: &mut Stato,
    adesso: Option<f64>,
    stabile_s: f64,
    baseline: bool,
    estensioni: &[S],
) -> Option<Vec<PathBuf>> {
    let adesso = adesso.unwrap_or_else(adesso_s);
    let mut pronti = Vec::new();
    let presenti = candidati(cartella, estensioni)?;
    let mut visti = HashSet::new();
    let mut illeggibili = false;
    for p in presenti {
        let k = p.display().to_string();
        let Ok(md) = fs::metadata(&p) else {
            illeggibili = true;
            if baseline {
                stato.insert(k.clone(), Visto { firma: SENZA_FIRMA, visto: adesso, gia: true });
            }
            visti.insert(k);
            continue;
        };
        // vuoto = download non ancora partito o segnaposto: non conta, nemmeno fra i «già presenti»
        if md.len() == 0 {
            continue;
        }
        visti.insert(k.clone());
        let ns = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_nanos()).ok())
            .unwrap_or(0);
        let firma = (md.len(), ns);
        match stato.get(&k) {
            None => {
                stato.insert(k, Visto { firma, visto: adesso, gia: baseline });
            }
            Some(v) if v.firma == SENZA_FIRMA => {
                stato.insert(k, Visto { firma, visto: adesso, gia: true }); // adesso si legge: c'era gia'
            }
            Some(v) if v.firma != firma => {
                // cambia ancora: riparte l'attesa
                stato.insert(k, Visto { firma, visto: adesso, gia: false });
            }
            Some(v) => {
                if !v.gia && adesso - v.visto >= stabile_s && !in_uso(&p) {
                    pronti.push(p);
                }
            }
        }
    }
    if baseline && illeggibili && fs::read_dir(cartella).is_err() {
        stato.clear(); // il disco e' sparito a meta' della prima lettura: si rifa' tutta
        return None;
    }
    stato.retain(|k, _| visti.contains(k)); // spostato o cancellato da altri
    pronti.sort_by_key(|p| nome(p).to_lowercase());
    Some(pronti)
}

/// (da, a) per i file pronti secondo la regola; i nomi uguali non si sovrascrivono («nome (2)»).
/// Un file con la data illeggibile o sparito resta dov'è.
pub fn piano(pronti: &[PathBuf], regola: &str, destinazione: &Path) -> Esito<Vec<Mossa>> {
    if !REGOLE.contains(&regola) {
        return Err(Errore::valore(tf("regola sconosciuta: {0}", &[&regola])));
    }
    let dove = |p: &Path| -> Esito<PathBuf> {
        let n = nome(p);
        Ok(match regola {
            "estensione" => destinazione.join(sposta::cartella_estensione(p)).join(n),
            "az" => destinazione.join(sposta::lettera(&n)).join(n),
            "data" => sposta::unisci(destinazione, &sposta::cartella_data(p)?).join(n),
            _ => destinazione.join(n),
        })
    };
    let coppie = pronti.iter().filter_map(|p| dove(p).ok().map(|d| (p.clone(), d))).collect();
    Ok(sposta::piano(coppie))
}
