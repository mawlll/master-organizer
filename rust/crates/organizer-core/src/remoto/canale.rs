// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il canale cifrato: Noise IK sopra un flusso qualunque (rete di casa, Tailscale o relay).
//!
//! Chi chiama (il telefono) conosce la chiave pubblica del PC; il PC impara quella del telefono
//! dal primo messaggio e decide se farlo entrare. Una volta stretta la mano ogni pezzo e' cifrato
//! e autenticato, con un contatore: un pezzo ripetuto o cambiato rompe il canale.
//!
//! Sul filo: pezzi da «2 byte di lunghezza + cifrato». Dentro, un tipo (1 byte) e i dati.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::chiavi::{Chiavi, PARAMETRI};

/// Il tipo di un pezzo: un messaggio JSON.
pub const JSON: u8 = 1;
/// Il tipo di un pezzo: dati binari (un pezzo di file).
pub const DATI: u8 = 2;
/// Quanti byte al massimo in un pezzo (il limite di Noise e' 65519: si resta sotto).
pub const MASSIMO_PEZZO: usize = 60_000;
const VERSIONE: u32 = 1;

/// Cosa il telefono dice di se' nel primo messaggio (cifrato e autenticato dalla sua chiave).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Presentazione {
    pub v: u32,
    pub nome: String,
    /// il codice dell'invito in esadecimale, vuoto se il telefono e' gia' abilitato
    #[serde(default)]
    pub invito: String,
    /// marca e modello del telefono, da mostrare sul PC (vuoto nelle versioni di prima)
    #[serde(default)]
    pub modello: String,
}

static MODELLO: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Il modello che questo telefono dichiara a ogni collegamento.
pub fn imposta_modello(modello: &str) {
    *MODELLO.lock().unwrap_or_else(|e| e.into_inner()) = modello.chars().take(80).collect();
}

impl Presentazione {
    pub fn nuova(nome: &str, invito: &str) -> Self {
        Presentazione { v: VERSIONE, nome: nome.to_string(), invito: invito.to_string(), modello: MODELLO.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    }
}

/// Quello che serve ai comandi per parlare: mandare e ricevere pezzi.
pub trait Flusso {
    fn invia(&mut self, tipo: u8, dati: &[u8]) -> io::Result<()>;
    fn ricevi(&mut self) -> io::Result<(u8, Vec<u8>)>;
    /// Quanto aspettare la prossima risposta (una verifica di un file grande dura piu' del solito).
    fn attesa(&mut self, _tempo: Duration) -> io::Result<()> {
        Ok(())
    }
}

pub struct Canale<S: Read + Write + Tempo> {
    s: S,
    t: snow::TransportState,
    remota: Vec<u8>,
    /// tempo massimo per un pezzo intero (None = solo quello del flusso)
    limite: Option<Duration>,
}

fn errore(e: snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("canale: {e}"))
}

fn scrivi_pezzo<W: Write>(w: &mut W, byte: &[u8]) -> io::Result<()> {
    let n = u16::try_from(byte.len()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pezzo troppo grande"))?;
    let mut tutto = Vec::with_capacity(byte.len() + 2);
    tutto.extend_from_slice(&n.to_be_bytes());
    tutto.extend_from_slice(byte);
    w.write_all(&tutto)?;
    w.flush()
}

/// Un flusso a cui si puo' cambiare il tempo massimo di una lettura (per il TCP, `set_read_timeout`).
/// Serve per dare a un pezzo intero un tempo massimo: chi manda un byte ogni tanto non tiene il posto.
pub trait Tempo {
    fn tempo_lettura(&self, _d: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl Tempo for TcpStream {
    fn tempo_lettura(&self, d: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(d)
    }
}

/// Riempie `buf`; con `fine` tutto deve arrivare entro quell'istante, non solo ogni singola lettura.
fn leggi_entro<R: Read + Tempo>(r: &mut R, buf: &mut [u8], fine: Option<Instant>) -> io::Result<()> {
    let Some(fine) = fine else { return r.read_exact(buf) };
    let mut fatti = 0;
    while fatti < buf.len() {
        let resta = fine.saturating_duration_since(Instant::now());
        if resta.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        r.tempo_lettura(Some(resta.max(Duration::from_millis(1))))?;
        match r.read(buf.get_mut(fatti..).unwrap_or_default()) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            Ok(n) => fatti += n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn leggi_pezzo<R: Read + Tempo>(r: &mut R, limite: Option<Duration>) -> io::Result<Vec<u8>> {
    let fine = limite.map(|d| Instant::now() + d);
    let mut l = [0u8; 2];
    leggi_entro(r, &mut l, fine)?;
    let mut v = vec![0u8; usize::from(u16::from_be_bytes(l))];
    leggi_entro(r, &mut v, fine)?;
    Ok(v)
}

/// Chi chiama: il telefono. `sua_pubblica` e' la chiave del PC (dal QR).
pub fn inizia<S: Read + Write + Tempo>(mut s: S, mie: &Chiavi, sua_pubblica: &[u8], p: &Presentazione) -> io::Result<Canale<S>> {
    let parametri = PARAMETRI.parse().map_err(errore)?;
    let mut mano = snow::Builder::new(parametri)
        .local_private_key(mie.privata())
        .map_err(errore)?
        .remote_public_key(sua_pubblica)
        .map_err(errore)?
        .build_initiator()
        .map_err(errore)?;
    let mut buf = vec![0u8; 65_535];
    let carico = serde_json::to_vec(p).map_err(io::Error::other)?;
    let n = mano.write_message(&carico, &mut buf).map_err(errore)?;
    scrivi_pezzo(&mut s, buf.get(..n).unwrap_or_default())?;
    let risposta = leggi_pezzo(&mut s, None)?;
    mano.read_message(&risposta, &mut buf).map_err(errore)?;
    let t = mano.into_transport_mode().map_err(errore)?;
    Ok(Canale { s, t, remota: sua_pubblica.to_vec(), limite: None })
}

/// Chi risponde: il PC. `decidi` riceve la chiave del telefono e la sua presentazione e dice se
/// farlo entrare; se dice di no il canale non si apre e il telefono non riceve niente. `limite`: tempo
/// massimo per il primo messaggio intero (e poi per ogni pezzo, finche' non lo cambia [`Canale::limita`]).
pub fn accetta<S, F>(mut s: S, mie: &Chiavi, limite: Option<Duration>, decidi: F) -> io::Result<(Canale<S>, Presentazione)>
where
    S: Read + Write + Tempo,
    F: FnOnce(&[u8], &Presentazione) -> bool,
{
    let parametri = PARAMETRI.parse().map_err(errore)?;
    let mut mano = snow::Builder::new(parametri)
        .local_private_key(mie.privata())
        .map_err(errore)?
        .build_responder()
        .map_err(errore)?;
    let primo = leggi_pezzo(&mut s, limite)?;
    let mut buf = vec![0u8; 65_535];
    let n = mano.read_message(&primo, &mut buf).map_err(errore)?;
    let presentazione: Presentazione = serde_json::from_slice(buf.get(..n).unwrap_or_default())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "presentazione non valida"))?;
    if presentazione.v != VERSIONE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "versione del protocollo non supportata"));
    }
    let remota = mano.get_remote_static().map(<[u8]>::to_vec).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "manca la chiave"))?;
    if !decidi(&remota, &presentazione) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "telefono non abilitato"));
    }
    let n = mano.write_message(&[], &mut buf).map_err(errore)?;
    scrivi_pezzo(&mut s, buf.get(..n).unwrap_or_default())?;
    let t = mano.into_transport_mode().map_err(errore)?;
    Ok((Canale { s, t, remota, limite }, presentazione))
}

impl<S: Read + Write + Tempo> Canale<S> {
    /// Tempo massimo per ogni pezzo intero che arriva da ora in poi.
    pub fn limita(&mut self, limite: Option<Duration>) {
        self.limite = limite;
    }

    /// La chiave pubblica dell'altro lato.
    pub fn chiave_remota(&self) -> &[u8] {
        &self.remota
    }

    /// Il flusso sotto (per i tempi massimi di attesa).
    pub fn flusso(&self) -> &S {
        &self.s
    }

    pub fn invia_json<T: Serialize>(&mut self, valore: &T) -> io::Result<()> {
        let byte = serde_json::to_vec(valore).map_err(io::Error::other)?;
        self.invia(JSON, &byte)
    }

    pub fn ricevi_json<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let (tipo, dati) = self.ricevi()?;
        if tipo != JSON {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "atteso un messaggio, arrivati dati"));
        }
        serde_json::from_slice(&dati).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "messaggio non valido"))
    }
}

impl<S: Read + Write + Tempo> Flusso for Canale<S> {
    fn attesa(&mut self, tempo: Duration) -> io::Result<()> {
        self.s.tempo_lettura(Some(tempo))
    }

    fn invia(&mut self, tipo: u8, dati: &[u8]) -> io::Result<()> {
        if dati.len() > MASSIMO_PEZZO {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "pezzo troppo grande"));
        }
        let mut chiaro = Vec::with_capacity(dati.len() + 1);
        chiaro.push(tipo);
        chiaro.extend_from_slice(dati);
        let mut cifrato = vec![0u8; chiaro.len() + 16];
        let n = self.t.write_message(&chiaro, &mut cifrato).map_err(errore)?;
        scrivi_pezzo(&mut self.s, cifrato.get(..n).unwrap_or_default())
    }

    fn ricevi(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let cifrato = leggi_pezzo(&mut self.s, self.limite)?;
        let mut chiaro = vec![0u8; cifrato.len()];
        let n = self.t.read_message(&cifrato, &mut chiaro).map_err(errore)?;
        let chiaro = chiaro.get(..n).unwrap_or_default();
        match chiaro.split_first() {
            Some((tipo, dati)) if dati.len() <= MASSIMO_PEZZO => Ok((*tipo, dati.to_vec())),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "pezzo non valido")),
        }
    }
}
