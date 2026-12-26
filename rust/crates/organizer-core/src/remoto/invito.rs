// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'invito: il codice monouso che sta nel QR. Vale pochi minuti e una volta sola.
//!
//! Il QR dice al telefono tre cose: la chiave pubblica del PC (cosi' sa con chi parla e nessuno
//! puo' fingersi il PC), il codice monouso (cosi' il PC sa che il telefono e' quello che ha
//! scansionato) e dove cercare il PC.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::base::{Errore, Esito};

use super::{casuali, da_esadecimale, in_esadecimale, uguali};

/// Per quanto tempo vale un invito.
pub const DURATA: Duration = Duration::from_secs(5 * 60);
const PREFISSO: &str = "organizer-remoto:1?";

struct Attivo {
    codice: Vec<u8>,
    scade: Instant,
}

static ATTIVO: Mutex<Option<Attivo>> = Mutex::new(None);

/// Crea un invito nuovo (ne vale uno solo: il vecchio muore) e ne da' il codice.
pub fn crea() -> Esito<Vec<u8>> {
    let codice = casuali(16)?;
    let mut a = ATTIVO.lock().unwrap_or_else(|e| e.into_inner());
    *a = Some(Attivo { codice: codice.clone(), scade: Instant::now() + DURATA });
    Ok(codice)
}

/// Annulla l'invito (si chiude la finestra del QR).
pub fn annulla() {
    *ATTIVO.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// C'e' un invito ancora valido?
pub fn aperto() -> bool {
    ATTIVO.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| Instant::now() < a.scade)
}

/// Usa l'invito: `true` solo se il codice e' quello giusto e non e' scaduto. Se e' giusto muore
/// subito (monouso); se e' sbagliato l'invito resta, ma chi sbaglia e' contato dal limite del server.
pub fn consuma(codice: &[u8]) -> bool {
    let mut a = ATTIVO.lock().unwrap_or_else(|e| e.into_inner());
    let giusto = a.as_ref().is_some_and(|x| Instant::now() < x.scade && uguali(&x.codice, codice));
    if giusto {
        *a = None;
    }
    giusto
}

/// Quello che il telefono legge dal QR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collegamento {
    /// la chiave pubblica del PC
    pub chiave: Vec<u8>,
    pub codice: Vec<u8>,
    /// «indirizzo:porta», uno o piu': provati nell'ordine
    pub indirizzi: Vec<String>,
    /// il relay scelto dall'utente («host:porta»), se c'e'
    pub relay: Option<String>,
}

fn indirizzo_valido(a: &str) -> bool {
    !a.is_empty() && a.len() <= 80 && a.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '[' | ']'))
}

impl Collegamento {
    /// Il testo da mettere nel QR.
    pub fn testo(&self) -> String {
        let mut s = format!(
            "{PREFISSO}k={}&t={}&a={}",
            in_esadecimale(&self.chiave),
            in_esadecimale(&self.codice),
            self.indirizzi.join(",")
        );
        if let Some(r) = &self.relay {
            s.push_str("&r=");
            s.push_str(r);
        }
        s
    }

    /// Legge il testo del QR, anche dentro il messaggio con cui e' arrivato al telefono. Quello che non torna
    /// (prefisso, lunghezze, indirizzi strani) si rifiuta.
    pub fn analizza(testo: &str) -> Esito<Self> {
        let resto = testo.split_once(PREFISSO).map(|(_, x)| x).ok_or_else(|| Errore::valore("non è un invito di Organizer"))?;
        // finisce dove cominciano i segni che un invito non usa: uno spazio, un a capo, una virgoletta
        let fine = resto.find(|c: char| !(c.is_ascii_alphanumeric() || "=&,.:-[]".contains(c))).unwrap_or(resto.len());
        let resto = resto.get(..fine).unwrap_or_default().trim_end_matches(['.', ',', ':', '-', '[', ']']);
        let (mut k, mut t, mut a, mut r) = (None, None, None, None);
        for coppia in resto.split('&') {
            match coppia.split_once('=') {
                Some(("k", v)) => k = da_esadecimale(v),
                Some(("t", v)) => t = da_esadecimale(v),
                Some(("a", v)) => a = Some(v.to_string()),
                Some(("r", v)) => r = Some(v.to_string()),
                _ => {}
            }
        }
        let chiave = k.filter(|x| x.len() == 32).ok_or_else(|| Errore::valore("invito: chiave non valida"))?;
        let codice = t.filter(|x| x.len() == 16).ok_or_else(|| Errore::valore("invito: codice non valido"))?;
        let indirizzi: Vec<String> = a.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
        if indirizzi.len() > 8 || !indirizzi.iter().all(|s| indirizzo_valido(s)) {
            return Err(Errore::valore("invito: indirizzi non validi"));
        }
        if r.as_deref().is_some_and(|x| !indirizzo_valido(x)) {
            return Err(Errore::valore("invito: relay non valido"));
        }
        Ok(Collegamento { chiave, codice, indirizzi, relay: r.filter(|x| !x.is_empty()) })
    }
}

/// Il QR come matrice di moduli (true = nero), con il bordo bianco di 4 moduli. `None` se il testo e' troppo lungo.
pub fn qr(testo: &str) -> Option<Vec<Vec<bool>>> {
    let codice = qrcode::QrCode::with_error_correction_level(testo.as_bytes(), qrcode::EcLevel::M).ok()?;
    let lato = codice.width();
    let colori = codice.into_colors();
    let bordo = 4;
    let tot = lato + 2 * bordo;
    let mut m = vec![vec![false; tot]; tot];
    for (i, c) in colori.iter().enumerate() {
        if *c == qrcode::Color::Dark
            && let Some(riga) = m.get_mut(i / lato + bordo)
            && let Some(x) = riga.get_mut(i % lato + bordo)
        {
            *x = true;
        }
    }
    Some(m)
}

/// Il QR per il terminale: due righe di moduli per riga di testo (mezzi blocchi), bianco su nero.
pub fn qr_terminale(testo: &str) -> Option<String> {
    let m = qr(testo)?;
    let mut s = String::new();
    for coppia in m.chunks(2) {
        let sopra = coppia.first()?;
        let sotto = coppia.get(1);
        for (x, &a) in sopra.iter().enumerate() {
            let b = sotto.and_then(|r| r.get(x).copied()).unwrap_or(false);
            // nel terminale lo sfondo e' scuro: si disegnano chiari i moduli bianchi
            s.push(match (!a, !b) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }
        s.push('\n');
    }
    Some(s)
}
