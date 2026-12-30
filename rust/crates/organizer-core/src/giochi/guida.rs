// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I cruscotti dei giochi di guida, solo su questo computer e letti quando il telefono chiede, a gioco aperto.
//!
//! Forza Horizon 5: la funzione «Data Out» del gioco manda un pacchetto UDP a ogni fotogramma all'indirizzo scritto
//! dall'utente nelle sue impostazioni (127.0.0.1, porta [`PORTA_FORZA`]): formato «Car Dash» di Horizon, con 12 byte in
//! piu' dopo la prima parte (324 byte; alcuni ne contano 323).
//!
//! Assetto Corsa: il suo «UDP remoto» sta sempre in ascolto sulla 9996: stretta di mano, iscrizione, un pacchetto, addio.
//!
//! I pacchetti non sono fidati: si guardano lunghezza e intestazione, i numeri impossibili si scartano. Fatti sulla
//! documentazione e sul codice di terzi: **mai visti da una partita vera**.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::remoto::protocollo::{Guida, Partita};

pub const PORTA_FORZA: u16 = 47477;
const PORTA_ASSETTO: u16 = 9996;
const ATTESA: Duration = Duration::from_millis(300);
/// La risposta alla stretta di mano di Assetto Corsa e il pacchetto dell'auto.
const SALUTO: usize = 408;
const AUTO: usize = 328;

static OCCUPATA: AtomicBool = AtomicBool::new(false);
/// Una lettura alla volta: con due telefoni la porta risulterebbe presa da noi stessi.
static FORZA: Mutex<()> = Mutex::new(());
/// Il contagiri di Assetto Corsa non dice il massimo: si tiene il piu' alto visto con quest'auto.
static MASSIMO: Mutex<(String, i64)> = Mutex::new((String::new(), 0));

/// Un altro programma ha gia' preso la porta di «Data Out».
pub fn porta_occupata() -> bool {
    OCCUPATA.load(Ordering::SeqCst)
}

fn quattro(b: &[u8], da: usize) -> Option<[u8; 4]> {
    b.get(da..da + 4)?.try_into().ok()
}

fn intero(b: &[u8], da: usize) -> Option<i32> {
    quattro(b, da).map(i32::from_le_bytes)
}

/// Un decimale vero: ne' infinito ne' «non un numero».
fn decimale(b: &[u8], da: usize) -> Option<f32> {
    quattro(b, da).map(f32::from_le_bytes).filter(|x| x.is_finite())
}

fn tra(x: f32, da: f32, a: f32) -> i64 {
    x.clamp(da, a).round() as i64
}

/// Secondi (decimali) in millesimi; zero o assurdi = non c'e'.
fn tempo(x: Option<f32>) -> Option<i64> {
    x.filter(|x| *x > 0.0 && *x < 86_400.0).map(|x| (x * 1000.0).round() as i64)
}

fn millesimi(x: Option<i32>) -> Option<i64> {
    x.filter(|x| *x > 0 && *x < 86_400_000).map(i64::from)
}

fn partita(gioco: &str, auto: Option<String>, guida: Guida) -> Partita {
    Partita { gioco: gioco.into(), fase: "in_corso".into(), personaggio: auto, guida: Some(guida), ..Partita::default() }
}

/// Un pacchetto di Forza Horizon. `None` = non e' lui, o non si sta guidando.
pub(super) fn interpreta_forza(b: &[u8]) -> Option<Partita> {
    if !matches!(b.len(), 323 | 324) || intero(b, 0)? != 1 {
        return None;
    }
    let byte = |i: usize| b.get(i).copied().unwrap_or(0);
    let pedale = |i: usize| Some((i64::from(byte(i)) * 100 + 127) / 255);
    // 0 = retromarcia, 11 = folle (fra un cambio e l'altro)
    let marcia = match byte(319) {
        0 => -1,
        11 => 0,
        n => i64::from(n.min(10)),
    };
    let gomma = |i: usize| decimale(b, i).map(|f| tra((f - 32.0) * 5.0 / 9.0, -60.0, 999.0));
    let gomme = match (gomma(268), gomma(272), gomma(276), gomma(280)) {
        (Some(a), Some(c), Some(d), Some(e)) => Some([a, c, d, e]),
        _ => None,
    };
    Some(partita(
        "forza",
        None,
        Guida {
            velocita: tra(decimale(b, 256)?.abs() * 3.6, 0.0, 2000.0),
            marcia,
            giri: tra(decimale(b, 16)?, 0.0, 30_000.0),
            giri_massimi: tra(decimale(b, 8)?, 0.0, 30_000.0),
            acceleratore: pedale(315),
            freno: pedale(316),
            frizione: pedale(317),
            gomme,
            giro: tempo(decimale(b, 304)),
            ultimo: tempo(decimale(b, 300)),
            migliore: tempo(decimale(b, 296)),
            giri_fatti: b.get(312..314).and_then(|x| x.try_into().ok()).map(|x| i64::from(u16::from_le_bytes(x))),
            posizione: Some(i64::from(byte(314))).filter(|p| *p > 0),
        },
    ))
}

/// Un testo UTF-16 di Assetto Corsa: finisce a zero o a «%».
fn nome_utf16(b: &[u8]) -> String {
    let lettere = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0 && *c != u16::from(b'%'));
    let invisibile = |c: char| matches!(c, '\u{00ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let t: String = char::decode_utf16(lettere).filter_map(Result::ok).filter(|c| !c.is_control() && !invisibile(*c)).take(40).collect();
    t.trim().to_string()
}

/// Il pacchetto dell'auto di Assetto Corsa.
pub(super) fn interpreta_assetto(b: &[u8], auto: &str) -> Option<Partita> {
    if b.len() != AUTO || b.first() != Some(&b'a') || intero(b, 4)? != AUTO as i32 {
        return None;
    }
    // 0 = retromarcia, 1 = folle, 2 = prima
    let marcia = i64::from(intero(b, 76)?.clamp(0, 11)) - 1;
    let giri = tra(decimale(b, 68)?, 0.0, 30_000.0);
    let giri_massimi = {
        let mut m = MASSIMO.lock().unwrap_or_else(PoisonError::into_inner);
        if m.0 != auto {
            *m = (auto.to_string(), 0);
        }
        m.1 = m.1.max(giri);
        m.1
    };
    let pedale = |i: usize| decimale(b, i).map(|x| tra(x * 100.0, 0.0, 100.0));
    Some(partita(
        "assetto",
        Some(auto.to_string()).filter(|a| !a.is_empty()),
        Guida {
            velocita: tra(decimale(b, 8)?.abs(), 0.0, 2000.0),
            marcia,
            giri,
            giri_massimi,
            acceleratore: pedale(56),
            freno: pedale(60),
            giro: millesimi(intero(b, 40)),
            ultimo: millesimi(intero(b, 44)),
            migliore: millesimi(intero(b, 48)),
            giri_fatti: intero(b, 52).filter(|n| (0..10_000).contains(n)).map(i64::from),
            ..Guida::default()
        },
    ))
}

/// L'ultimo stato di Forza Horizon: si ascolta il tempo di un pacchetto, poi la porta si lascia.
pub fn forza() -> Option<Partita> {
    let porta = crate::innesto!("giochi.forza", u16).unwrap_or(PORTA_FORZA);
    let _solo = FORZA.lock().unwrap_or_else(PoisonError::into_inner);
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, porta));
    OCCUPATA.store(s.is_err(), Ordering::SeqCst);
    let s = s.ok()?;
    let fine = Instant::now() + ATTESA;
    let mut b = [0u8; 1024];
    while let Some(resta) = fine.checked_duration_since(Instant::now()).filter(|x| !x.is_zero()) {
        s.set_read_timeout(Some(resta)).ok()?;
        // un pacchetto troppo grande su Windows e' un errore: si aspetta il prossimo
        let Ok(n) = s.recv(&mut b) else { continue };
        if let Some(p) = b.get(..n).and_then(interpreta_forza) {
            return Some(p);
        }
    }
    None
}

/// Chiede ad Assetto Corsa come va l'auto. `None` = non risponde (menu, o gioco chiuso).
pub fn assetto() -> Option<Partita> {
    let porta = crate::innesto!("giochi.assetto", u16).unwrap_or(PORTA_ASSETTO);
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    s.connect((Ipv4Addr::LOCALHOST, porta)).ok()?;
    s.set_read_timeout(Some(ATTESA)).ok()?;
    // (dispositivo, versione, operazione): 0 = salve, 1 = mandami lo stato, 3 = basta
    let manda = |cosa: i32| {
        let mut m = Vec::with_capacity(12);
        for x in [1i32, 1, cosa] {
            m.extend_from_slice(&x.to_le_bytes());
        }
        s.send(&m).ok()
    };
    manda(0)?;
    let mut b = [0u8; 1024];
    let n = s.recv(&mut b).ok()?;
    if n != SALUTO {
        return None;
    }
    let auto = nome_utf16(b.get(..100)?);
    manda(1)?;
    let fine = Instant::now() + ATTESA;
    let mut out = None;
    while out.is_none() && Instant::now() < fine {
        let Ok(n) = s.recv(&mut b) else { break };
        out = b.get(..n).and_then(|x| interpreta_assetto(x, &auto));
    }
    let _ = manda(3);
    out
}

#[cfg(test)]
#[path = "guida_prove.rs"]
mod prove;
