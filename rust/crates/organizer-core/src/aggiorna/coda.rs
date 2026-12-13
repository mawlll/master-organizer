// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La coda degli aggiornamenti: un programma alla volta, senza finestre, con lo stato di ognuno
//! (in coda, percentuale, fatto, non riuscito, fermato) da mostrare accanto al suo nome.
//! «Ferma» annulla subito uno scaricamento in corso; un'installazione gia' partita si lascia
//! finire (troncarla puo' rompere il programma) e i successivi si saltano.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use crate::processo;

/// A che punto e' l'aggiornamento di un programma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passo {
    InCoda,
    /// Con la percentuale dello scaricamento, quando il gestore la dice.
    Aggiorno(Option<u8>),
    Fatto,
    Fallito(i32),
    Fermato,
}

/// Gli stati per id, scritti dal lavoro in fondo e letti dalla finestra.
pub type Stati = Arc<Mutex<HashMap<String, Passo>>>;

/// Un comando della coda e gli id che aggiorna (di solito uno).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elemento {
    pub ids: Vec<String>,
    pub comando: Vec<String>,
}

/// La funzione finta dei collaudi: (comando, riceve l'uscita) -> codice.
pub type Finto = Arc<dyn Fn(&[String], &mut dyn FnMut(&str)) -> io::Result<i32> + Send + Sync>;

/// Come `Finto`, ma riceve anche la domanda «va chiuso adesso?».
#[cfg(test)]
pub(crate) type FintoConStop =
    Arc<dyn Fn(&[String], &mut dyn FnMut() -> bool, &mut dyn FnMut(&str)) -> io::Result<i32> + Send + Sync>;

/// Il comando winget (senza finestra) che aggiorna un programma.
pub fn comando_winget_uno(id: &str) -> Vec<String> {
    [
        "winget",
        "upgrade",
        "--id",
        id,
        "--exact",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

/// Il comando winget per tutto il resto (id che l'elenco non ha saputo leggere interi).
pub fn comando_winget_tutto() -> Vec<String> {
    ["winget", "upgrade", "--all", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn scrivi(stati: &Stati, ids: &[String], passo: Passo) {
    let mut s = stati.lock().unwrap_or_else(PoisonError::into_inner);
    for id in ids {
        s.insert(id.clone(), passo);
    }
}

/// Il testo senza le sequenze di controllo del terminale; quelle che spostano il cursore
/// diventano un a capo (la console finta ridisegna la barra cosi').
pub fn senza_controlli(testo: &str) -> String {
    let mut out = String::with_capacity(testo.len());
    let mut c = testo.chars();
    while let Some(x) = c.next() {
        if x == '\r' {
            out.push('\n');
            continue;
        }
        if x != '\u{1b}' {
            if x == '\n' || !x.is_control() {
                out.push(x);
            }
            continue;
        }
        match c.next() {
            // CSI: parametri fino alla lettera finale
            Some('[') => {
                for f in c.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&f) {
                        if matches!(f, 'H' | 'f' | 'E' | 'F') {
                            out.push('\n');
                        }
                        break;
                    }
                }
            }
            // OSC (titolo della finestra): fino al campanello o a ESC \
            Some(']') => {
                while let Some(f) = c.next() {
                    if f == '\u{7}' {
                        break;
                    }
                    if f == '\u{1b}' {
                        c.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// «12,5 MB» -> byte.
fn byte(numero: &str, unita: &str) -> Option<f64> {
    let n: f64 = numero.replace(',', ".").parse().ok()?;
    let per = match unita {
        "B" => 1.0,
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(n * per)
}

/// «12 MB / 168 MB» in una riga: (fatti, totale) in byte.
fn coppia(riga: &str) -> Option<(f64, f64)> {
    let parole: Vec<&str> = riga.split_whitespace().collect();
    parole.windows(5).find_map(|w| match w {
        [a, ua, "/", b, ub] => Some((byte(a, ua)?, byte(b, ub)?)),
        _ => None,
    })
}

/// Si sta ancora scaricando? `Some(true)` solo se l'ultima riga scritta e' la barra in byte di
/// uno scaricamento non finito: e' l'unico momento in cui chiudere il programma non fa danni.
/// Una barra in sola percentuale puo' essere gia' l'installazione. `None` = il pezzo non scrive niente.
pub fn scaricamento(testo: &str) -> Option<bool> {
    let pulito = senza_controlli(testo);
    let riga = pulito.lines().rev().find(|r| !r.trim().is_empty())?;
    Some(coppia(riga).is_some_and(|(fatti, totale)| fatti < totale))
}

/// La percentuale dell'ultima barra di avanzamento nel testo: «12 MB / 168 MB» oppure «45%» su una
/// riga con i blocchi della barra. Senza barra, `None`.
pub fn percentuale(testo: &str) -> Option<u8> {
    let pulito = senza_controlli(testo);
    pulito.lines().rev().find_map(|riga| {
        if let Some((fatti, totale)) = coppia(riga) {
            return (totale > 0.0).then(|| (fatti * 100.0 / totale).clamp(0.0, 100.0) as u8);
        }
        if !riga.contains(['\u{2588}', '\u{2592}']) {
            return None;
        }
        riga.split_whitespace().find_map(|p| p.strip_suffix('%')?.parse::<u8>().ok().filter(|n| *n <= 100))
    })
}

/// Un comando della coda: codice di uscita, oppure `Interrupted` se fermato nello scaricamento.
fn lancia(
    comando: &[String],
    chiudi: &mut dyn FnMut() -> bool,
    pezzo: &mut dyn FnMut(&str),
    errori: &mut String,
) -> io::Result<i32> {
    #[cfg(test)]
    if let Some(finto) = crate::innesto!("aggiorna.coda.stop", FintoConStop) {
        return finto(comando, chiudi, pezzo);
    }
    if let Some(finto) = crate::innesto!("aggiorna.coda", Finto) {
        return finto(comando, pezzo);
    }
    #[cfg(windows)]
    if comando.first().is_some_and(|c| c == "winget") {
        return super::console::esegui(comando, chiudi, pezzo);
    }
    let _ = chiudi;
    // brew: nessuna percentuale e mai chiuso a meta'
    let u = processo::esegui_a_righe(comando, &|| false, pezzo)?;
    let codice = u.codice.unwrap_or(-1);
    if codice != 0 {
        // bastano le ultime righe: il motivo sta in fondo
        let righe: Vec<&str> = u.err.lines().filter(|r| !r.trim().is_empty()).collect();
        for riga in righe.iter().skip(righe.len().saturating_sub(8)) {
            errori.push_str(riga);
            errori.push('\n');
        }
    }
    Ok(codice)
}

/// Esegue la coda. `fermato()` = e' stato premuto «Ferma»; `avanza(fatti, totale)` per la barra
/// generale; `cambiato()` quando cambia uno stato (la finestra si ridisegna). Restituisce il codice
/// e il testo degli errori, quando il gestore li scrive a parte (brew).
pub fn esegui(
    elementi: &[Elemento],
    stati: &Stati,
    fermato: &dyn Fn() -> bool,
    avanza: &dyn Fn(usize, usize),
    cambiato: &dyn Fn(),
) -> Option<(i32, String)> {
    let mut errori = String::new();
    let mut ultimo_codice = 0;
    for e in elementi {
        scrivi(stati, &e.ids, Passo::InCoda);
    }
    for (i, e) in elementi.iter().enumerate() {
        if fermato() {
            scrivi(stati, &e.ids, Passo::Fermato);
            cambiato();
            continue;
        }
        avanza(i, elementi.len());
        scrivi(stati, &e.ids, Passo::Aggiorno(None));
        cambiato();
        // la percentuale dell'ultima barra vista, e se in questo momento si sta scaricando
        let ultima = std::cell::Cell::new(None::<u8>);
        let scarica = std::cell::Cell::new(false);
        let prima = errori.len();
        let esito = lancia(
            &e.comando,
            &mut || fermato() && scarica.get(),
            &mut |testo| {
                if let Some(s) = scaricamento(testo) {
                    scarica.set(s);
                }
                if let Some(p) = percentuale(testo)
                    && ultima.get() != Some(p)
                {
                    ultima.set(Some(p));
                    // finito lo scaricamento la barra torna «sto installando»
                    scrivi(stati, &e.ids, Passo::Aggiorno((p < 100).then_some(p)));
                    cambiato();
                }
            },
            &mut errori,
        );
        if errori.len() > prima
            && let Ok(c) = esito
        {
            ultimo_codice = c;
        }
        let passo = match esito {
            Ok(0) => Passo::Fatto,
            Ok(c) => Passo::Fallito(c),
            Err(x) if x.kind() == io::ErrorKind::Interrupted => Passo::Fermato,
            Err(x) => Passo::Fallito(x.raw_os_error().unwrap_or(127)),
        };
        scrivi(stati, &e.ids, passo);
        avanza(i + 1, elementi.len());
        cambiato();
    }
    (!errori.is_empty()).then(|| (ultimo_codice, errori.trim_end().to_string()))
}

/// Quanti programmi risultano aggiornati e quanti ce ne sono in tutto.
pub fn conta(stati: &Stati) -> (usize, usize) {
    let s = stati.lock().unwrap_or_else(PoisonError::into_inner);
    (s.values().filter(|p| **p == Passo::Fatto).count(), s.len())
}

/// Il comando di Homebrew che aggiorna un programma.
pub fn comando_brew_uno(id: &str) -> Vec<String> {
    let brew = crate::pacchetti_linux::brew().unwrap_or_else(|| "brew".to_string());
    vec![brew, "upgrade".to_string(), id.to_string()]
}

#[cfg(test)]
#[path = "prove_coda.rs"]
mod prove;
