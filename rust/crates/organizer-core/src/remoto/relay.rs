// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il relay: un punto d'incontro su internet, ospitato da chi lo vuole (nessun relay del progetto).
//!
//! Il PC si collega in uscita e lascia un paio di collegamenti «in attesa» col suo numero
//! (un'impronta della sua chiave pubblica: non e' segreto e non apre niente). Il telefono si
//! collega e chiede quel numero; il relay unisce i due collegamenti e da quel momento passa solo
//! byte. Dentro c'e' il canale Noise fra telefono e PC: il relay non lo puo' leggere ne' cambiare,
//! e chi si finge il PC non supera la stretta di mano (il telefono conosce la chiave vera dal QR).
//!
//! Il relay vede gli indirizzi IP dei due lati, gli orari e quanto traffico passa. Nient'altro.
//!
//! Righe di testo prima del canale (una per lato, poi solo byte):
//! - PC: `ORGR1 ASCOLTA <numero>`; il relay risponde `ATTENDI` ogni 20 secondi, poi `OK` quando arriva un telefono.
//! - telefono: `ORGR1 CHIAMA <numero>`; il relay risponde `OK` o `ASSENTE`.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::base::Ferma;

use super::in_esadecimale;

const PREFISSO: &str = "ORGR1";
/// Ogni quanto il relay dice al PC «sono vivo».
const BATTITO: Duration = Duration::from_secs(20);
/// Quanto si aspetta la prima riga.
const TEMPO_RIGA: Duration = Duration::from_secs(10);
/// Un collegamento unito che tace cosi' a lungo si chiude.
const TEMPO_FERMO: Duration = Duration::from_secs(15 * 60);
/// Collegamenti in attesa per lo stesso PC.
const ATTESA_PER_PC: usize = 4;
/// Collegamenti in attesa in tutto.
const ATTESA_TOTALE: usize = 1024;
/// Coppie unite in tutto.
const UNITE: usize = 256;
/// Chiamate (e attese) per IP in un minuto.
const CHIAMATE_PER_IP: usize = 30;
/// Collegamenti aperti insieme da uno stesso IP (IPv6: dalla stessa rete /64).
const APERTI_PER_IP: usize = 32;
/// Collegamenti aperti insieme in tutto (ognuno ha il suo filo).
const APERTI: usize = 2048;

/// Il numero con cui il PC si fa trovare: 16 byte di SHA-256 della chiave pubblica, in esadecimale.
pub fn numero(chiave_pubblica: &[u8]) -> String {
    let h = Sha256::digest(chiave_pubblica);
    in_esadecimale(h.get(..16).unwrap_or_default())
}

fn numero_valido(n: &str) -> bool {
    n.len() == 32 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Legge una riga corta (al massimo 100 byte) byte per byte: dopo la riga c'e' gia' il canale e
/// non si deve leggere un byte di troppo. `entro`: tempo per la riga intera (un byte ogni tanto non basta).
fn leggi_riga(s: &mut TcpStream, entro: Duration) -> io::Result<String> {
    let fine = Instant::now() + entro;
    let mut v = Vec::new();
    let mut b = [0u8; 1];
    while v.len() < 100 {
        let resta = fine.saturating_duration_since(Instant::now());
        if resta.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        s.set_read_timeout(Some(resta.max(Duration::from_millis(1))))?;
        if s.read(&mut b)? == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        if b[0] == b'\n' {
            return String::from_utf8(v).map_err(|_| io::Error::from(io::ErrorKind::InvalidData));
        }
        v.push(b[0]);
    }
    Err(io::Error::from(io::ErrorKind::InvalidData))
}

// --- lato PC: i collegamenti in attesa ----------------------------------------------------------

/// Apre un collegamento in attesa e lo restituisce quando arriva un telefono (dopo `OK`).
/// `None` se il relay chiude, non risponde o `ferma` e' chiesto.
pub fn attendi(relay: &str, chiave_pubblica: &[u8], ferma: &Ferma) -> io::Result<Option<TcpStream>> {
    let indirizzo = relay
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "relay non trovato"))?;
    let mut s = TcpStream::connect_timeout(&indirizzo, Duration::from_secs(10))?;
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    s.write_all(format!("{PREFISSO} ASCOLTA {}\n", numero(chiave_pubblica)).as_bytes())?;
    loop {
        if ferma.richiesto() {
            return Ok(None);
        }
        match leggi_riga(&mut s, BATTITO * 2)?.as_str() {
            "ATTENDI" => continue,
            "OK" => {
                // il canale riparte senza tempo massimo: lo rimette chi serve il telefono
                s.set_read_timeout(None)?;
                return Ok(Some(s));
            }
            _ => return Ok(None),
        }
    }
}

// --- lato telefono ---------------------------------------------------------------------------------

/// Chiede al relay il PC con questa chiave. Torna il flusso unito (su cui fare la stretta di mano).
pub fn chiama(relay: &str, chiave_pc: &[u8], tempo: Duration) -> io::Result<TcpStream> {
    let indirizzo = relay
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "relay non trovato"))?;
    let mut s = TcpStream::connect_timeout(&indirizzo, tempo)?;
    s.set_nodelay(true)?;
    s.write_all(format!("{PREFISSO} CHIAMA {}\n", numero(chiave_pc)).as_bytes())?;
    match leggi_riga(&mut s, TEMPO_RIGA)?.as_str() {
        "OK" => {
            s.set_read_timeout(Some(TEMPO_RIGA))?;
            Ok(s)
        }
        _ => Err(io::Error::new(io::ErrorKind::NotConnected, "il PC non è collegato al relay")),
    }
}

// --- il relay ---------------------------------------------------------------------------------------

type Posto = Arc<Mutex<Option<TcpStream>>>;

#[derive(Default)]
struct Tavolo {
    /// per numero: chi aspetta (con l'IP da cui e' arrivato)
    attese: Mutex<HashMap<String, VecDeque<(IpAddr, Posto)>>>,
    unite: AtomicUsize,
    chiamate: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
    aperti: Mutex<HashMap<IpAddr, usize>>,
    tutti: AtomicUsize,
}

/// L'IP per i conti: un IPv6 vale per tutta la sua rete /64 (chi ne ha una ne cambia a piacere).
fn chi(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => {
            let s = v.segments();
            IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// Un collegamento aperto, contato per IP e in tutto finche' esiste.
struct Aperto<'a> {
    t: &'a Tavolo,
    ip: IpAddr,
}

impl Drop for Aperto<'_> {
    fn drop(&mut self) {
        self.t.tutti.fetch_sub(1, Ordering::SeqCst);
        let mut m = self.t.aperti.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.ip);
            }
        }
    }
}

impl Tavolo {
    fn quante_attese(m: &HashMap<String, VecDeque<(IpAddr, Posto)>>) -> usize {
        m.values().map(VecDeque::len).sum()
    }

    /// Un posto per un collegamento nuovo da questo IP, se c'e'.
    fn apri(&self, ip: IpAddr) -> Option<Aperto<'_>> {
        if !super::prendi_posto(&self.tutti, APERTI) {
            return None;
        }
        let mut m = self.aperti.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(ip).or_default();
        if *n >= APERTI_PER_IP {
            drop(m);
            self.tutti.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        *n += 1;
        Some(Aperto { t: self, ip })
    }

    /// Troppe chiamate (o attese) da questo IP nell'ultimo minuto?
    fn troppe(&self, ip: IpAddr) -> bool {
        let mut m = self.chiamate.lock().unwrap_or_else(|e| e.into_inner());
        let vecchio = |v: &mut VecDeque<Instant>| {
            while v.front().is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
                v.pop_front();
            }
        };
        if m.len() > 10_000 {
            // si tolgono solo quelli fermi da piu' di un minuto: chi sta chiamando resta contato
            m.retain(|_, v| {
                vecchio(v);
                !v.is_empty()
            });
        }
        let v = m.entry(ip).or_default();
        vecchio(v);
        v.push_back(Instant::now());
        v.len() > CHIAMATE_PER_IP
    }
}

/// Il relay in ascolto. Torna l'indirizzo vero (porta 0 = una libera, per i collaudi).
pub fn avvia_relay(dove: SocketAddr, ferma: Ferma) -> io::Result<SocketAddr> {
    let ascolto = TcpListener::bind(dove)?;
    ascolto.set_nonblocking(true)?;
    let indirizzo = ascolto.local_addr()?;
    let tavolo = Arc::new(Tavolo::default());
    thread::Builder::new().name("relay".into()).spawn(move || {
        while !ferma.richiesto() {
            match ascolto.accept() {
                Ok((s, da)) => {
                    let t = Arc::clone(&tavolo);
                    let _ = thread::Builder::new().name("relay-collegamento".into()).spawn(move || {
                        let ip = chi(da.ip());
                        // troppi aperti da questo IP o in tutto: chiuso subito, senza filo che resti
                        let Some(_aperto) = t.apri(ip) else { return };
                        accogli(s, ip, &t);
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
                Err(_) => thread::sleep(Duration::from_millis(200)),
            }
        }
    })?;
    Ok(indirizzo)
}

fn accogli(mut s: TcpStream, ip: IpAddr, t: &Arc<Tavolo>) {
    if s.set_nonblocking(false).is_err() || s.set_nodelay(true).is_err() {
        return;
    }
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(riga) = leggi_riga(&mut s, TEMPO_RIGA) else { return };
    let parti: Vec<&str> = riga.split(' ').collect();
    match parti.as_slice() {
        [PREFISSO, "ASCOLTA", n] if numero_valido(n) && !t.troppe(ip) => in_attesa(s, ip, n, t),
        [PREFISSO, "CHIAMA", n] if numero_valido(n) && !t.troppe(ip) => chiamata(s, n, t),
        _ => {}
    }
}

/// Il PC aspetta: il collegamento resta nel tavolo, con un battito ogni 20 secondi.
fn in_attesa(s: TcpStream, ip: IpAddr, numero: &str, t: &Tavolo) {
    let posto: Posto = Arc::new(Mutex::new(Some(s)));
    {
        let mut m = t.attese.lock().unwrap_or_else(|e| e.into_inner());
        if Tavolo::quante_attese(&m) >= ATTESA_TOTALE {
            return;
        }
        let coda = m.entry(numero.to_string()).or_default();
        if coda.len() >= ATTESA_PER_PC {
            // il piu' vecchio lascia il posto solo allo stesso IP (un PC che si ricollega dopo una
            // caduta): chi arriva da un altro IP non caccia il PC vero, resta fuori lui
            let Some(i) = coda.iter().position(|(da, _)| *da == ip) else { return };
            if let Some((_, vecchio)) = coda.remove(i)
                && let Some(v) = vecchio.lock().unwrap_or_else(|e| e.into_inner()).take()
            {
                let _ = v.shutdown(Shutdown::Both);
            }
        }
        coda.push_back((ip, Arc::clone(&posto)));
    }
    loop {
        thread::sleep(BATTITO);
        let mut g = posto.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = g.as_mut() else { return }; // preso da un telefono
        if s.write_all(b"ATTENDI\n").is_err() {
            *g = None;
            drop(g);
            togli_posto(t, numero, &posto);
            return;
        }
    }
}

fn togli_posto(t: &Tavolo, numero: &str, posto: &Posto) {
    let mut m = t.attese.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(coda) = m.get_mut(numero) {
        coda.retain(|(_, p)| !Arc::ptr_eq(p, posto));
        if coda.is_empty() {
            m.remove(numero);
        }
    }
}

/// Il telefono chiama: si prende un PC in attesa e si uniscono.
fn chiamata(mut telefono: TcpStream, numero: &str, t: &Tavolo) {
    if t.unite.load(Ordering::SeqCst) >= UNITE {
        let _ = telefono.write_all(b"ASSENTE\n");
        return;
    }
    let pc = {
        let mut m = t.attese.lock().unwrap_or_else(|e| e.into_inner());
        let mut preso = None;
        if let Some(coda) = m.get_mut(numero) {
            while let Some((_, posto)) = coda.pop_front() {
                if let Some(s) = posto.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    preso = Some(s);
                    break;
                }
            }
            if coda.is_empty() {
                m.remove(numero);
            }
        }
        preso
    };
    let Some(mut pc) = pc else {
        let _ = telefono.write_all(b"ASSENTE\n");
        return;
    };
    if pc.write_all(b"OK\n").is_err() || telefono.write_all(b"OK\n").is_err() {
        return;
    }
    t.unite.fetch_add(1, Ordering::SeqCst);
    unisci(pc, telefono);
    t.unite.fetch_sub(1, Ordering::SeqCst);
}

/// Passa byte nei due sensi finche' uno dei due chiude o tace troppo a lungo.
fn unisci(a: TcpStream, b: TcpStream) {
    for s in [&a, &b] {
        let _ = s.set_read_timeout(Some(TEMPO_FERMO));
        let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
    }
    let (Ok(mut a2), Ok(mut b2)) = (a.try_clone(), b.try_clone()) else { return };
    let andata = thread::Builder::new().name("relay-andata".into()).spawn(move || {
        let mut a = a;
        let mut b = b;
        let _ = io::copy(&mut a, &mut b);
        let _ = a.shutdown(Shutdown::Both);
        let _ = b.shutdown(Shutdown::Both);
    });
    let _ = io::copy(&mut b2, &mut a2);
    let _ = a2.shutdown(Shutdown::Both);
    let _ = b2.shutdown(Shutdown::Both);
    if let Ok(f) = andata {
        let _ = f.join();
    }
}
