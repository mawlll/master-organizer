// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File di dati che possono scrivere piu' programmi insieme (due finestre, i widget): un lucchetto
//! accanto al file, la scrittura mai a meta' e l'unione di due elenchi cambiati da parti diverse.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Fa `lavoro` mentre nessun altro Organizer tocca quel file.
pub fn sotto_lucchetto<R>(file: &Path, lavoro: impl FnOnce() -> R) -> io::Result<R> {
    if let Some(cartella) = file.parent() {
        fs::create_dir_all(cartella)?;
    }
    let lucchetto = File::options().create(true).truncate(false).write(true).open(file.with_extension("lucchetto"))?;
    match lucchetto.lock() {
        // dischi di rete che non conoscono i lucchetti: si va avanti senza, come prima
        Err(e) if e.kind() != io::ErrorKind::Unsupported => return Err(e),
        _ => {}
    }
    Ok(lavoro())
}

/// Scrive tutto il file o niente; fuori da Windows lo legge solo chi lo possiede.
pub fn scrivi(file: &Path, testo: &str) -> io::Result<()> {
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut opzioni = File::options();
    opzioni.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opzioni, 0o600);
    let _ = fs::remove_file(&tmp); // quello di un programma caduto col nostro stesso numero
    let esito = opzioni.open(&tmp).and_then(|mut f| f.write_all(testo.as_bytes()).and_then(|()| f.sync_all())).and_then(|()| fs::rename(&tmp, file));
    if esito.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    esito
}

/// L'elenco che sta sul disco con sopra solo quello che qui e' cambiato: `prima` e' com'era
/// all'ultima lettura, `mio` com'e' adesso. Le voci si riconoscono dalla chiave; una tolta qui ma
/// nel frattempo cambiata da un altro resta.
pub fn fondi<T: Clone + PartialEq, K: PartialEq>(disco: &[T], prima: &[T], mio: &[T], chiave: impl Fn(&T) -> K) -> Vec<T> {
    let cerca = |dove: &[T], k: &K| dove.iter().find(|x| chiave(x) == *k).cloned();
    let mut fuse: Vec<T> = disco
        .iter()
        .filter_map(|d| {
            let k = chiave(d);
            match (cerca(prima, &k), cerca(mio, &k)) {
                (Some(p), None) if p == *d => None,
                (p, Some(m)) if p.as_ref() != Some(&m) => Some(m),
                _ => Some(d.clone()),
            }
        })
        .collect();
    for m in mio {
        let k = chiave(m);
        // tolta da un altro e qui mai toccata: resta tolta
        if cerca(disco, &k).is_none() && cerca(prima, &k).as_ref() != Some(m) {
            fuse.push(m.clone());
        }
    }
    fuse
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn si_fondono_i_cambi_di_due_parti() {
        let k = |x: &(u8, u8)| x.0;
        let prima = [(1, 0), (2, 0), (3, 0)];
        // l'altro ha cambiato 1, tolto 3 e aggiunto 4; qui si e' cambiato 2 e aggiunto 5
        let disco = [(1, 9), (2, 0), (4, 0)];
        assert_eq!(fondi(&disco, &prima, &[(1, 0), (2, 7), (3, 0), (5, 0)], k), [(1, 9), (2, 7), (4, 0), (5, 0)]);
        // tolta qui (2) sparisce, ma non se l'altro l'ha cambiata (1); cambiata qui e tolta la' (3) resta
        assert_eq!(fondi(&disco, &prima, &[(3, 5)], k), [(1, 9), (4, 0), (3, 5)]);
    }

    #[test]
    fn si_scrive_tutto_e_solo_per_se() {
        let _p = Prova::nuova();
        let f = crate::ambiente::cartella_dati().join("cosa.json");
        sotto_lucchetto(&f, || scrivi(&f, "uno")).unwrap().unwrap();
        sotto_lucchetto(&f, || scrivi(&f, "due")).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "due");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
