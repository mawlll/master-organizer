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
//! Il relay vede gli indirizzi IP dei due lati, gli orari, quanto traffico passa e la chiave pubblica del PC. Nient'altro.
//!
//! Righe di testo prima del canale, poi solo byte:
//! - PC: `ORGR2 ASCOLTA <chiave pubblica>`; il relay risponde `PROVA <sfida>` e il PC `PROVA <risposta>`: solo chi ha la
//!   chiave privata la sa dare ([`prova`]). Poi `ATTENDI` ogni 20 secondi, e `OK <etichetta>` quando arriva
//!   un telefono: l'etichetta e' sempre la stessa per lo stesso IP, che pero' non si dice ([`Tavolo::etichetta`]).
//! - PC di prima: `ORGR1 ASCOLTA <numero>`, senza prova. Vale ancora, ma lascia il posto a chi la prova la da'.
//! - telefono: `ORGR1 CHIAMA <numero>`; il relay risponde `OK`, `ASSENTE` o `PIENO`.
//!
//! `PIENO` a chiunque = niente posto adesso, o finito il traffico del giorno di quel PC ([`Regole`]).

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::base::Ferma;

use super::{da_esadecimale, in_esadecimale};

const PREFISSO: &str = "ORGR1";
/// Il PC che dimostra di avere la sua chiave.
const PREFISSO_PROVA: &str = "ORGR2";
/// Piu' lunga di cosi' una riga non e' nostra.
const RIGA: usize = 200;
/// Ogni quanto il relay dice al PC «sono vivo».
const BATTITO: Duration = Duration::from_secs(20);
/// Quanto si aspetta la prima riga.
const TEMPO_RIGA: Duration = Duration::from_secs(10);
/// Un collegamento unito che tace cosi' a lungo si chiude.
const TEMPO_FERMO: Duration = Duration::from_secs(15 * 60);
/// Collegamenti in attesa per lo stesso PC.
const ATTESA_PER_PC: usize = 4;
/// Collegamenti in attesa in tutto.
const ATTESA_TOTALE: usize = 2048;
/// Coppie unite in tutto.
const UNITE: usize = 256;
/// Chiamate per IP in un minuto.
const CHIAMATE_PER_IP: usize = 120;
/// Attese per IP in un minuto, con un conto loro: ogni chiamata, anche di un estraneo, ne costa una al PC. Se fossero
/// poche quanto le chiamate, un solo estraneo gliele finirebbe.
const ATTESE_PER_IP: usize = 600;
/// Quanto puo' mandare chi chiama prima che il PC risponda: la stretta di mano ci sta larga.
const PRIMA_DELLA_RISPOSTA: u64 = 64 << 10;
/// Collegamenti aperti insieme da uno stesso IP (IPv6: dalla stessa rete /64).
const APERTI_PER_IP: usize = 32;
/// Collegamenti aperti insieme in tutto. Quelli in attesa non hanno un filo loro: li segue tutti [`batti`].
const APERTI: usize = 4096;
/// Quanto dura un giorno, contato da quando il relay e' partito.
const GIORNO: Duration = Duration::from_secs(24 * 3600);

/// Quello che decide chi ospita il relay.
#[derive(Debug, Clone)]
pub struct Regole {
    /// byte al giorno per ogni PC, nei due versi insieme; 0 = senza limite
    pub al_giorno: u64,
    /// i soli PC ammessi ([`numero`]); vuoto = tutti
    pub solo: Vec<String>,
}

impl Default for Regole {
    fn default() -> Self {
        Regole { al_giorno: 100 << 30, solo: Vec::new() }
    }
}

/// Il numero da dare a [`Regole::solo`], se e' scritto giusto.
pub fn numero_scritto(n: &str) -> Option<String> {
    let n = n.trim().to_lowercase();
    numero_valido(&n).then_some(n)
}

/// Il numero con cui il PC si fa trovare: 16 byte di SHA-256 della chiave pubblica, in esadecimale.
pub fn numero(chiave_pubblica: &[u8]) -> String {
    let h = Sha256::digest(chiave_pubblica);
    in_esadecimale(h.get(..16).unwrap_or_default())
}

fn numero_valido(n: &str) -> bool {
    n.len() == 32 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Legge una riga corta (al massimo [`RIGA`] byte) byte per byte: dopo la riga c'e' gia' il canale e
/// non si deve leggere un byte di troppo. `entro`: tempo per la riga intera (un byte ogni tanto non basta).
fn leggi_riga(s: &mut TcpStream, entro: Duration) -> io::Result<String> {
    let fine = Instant::now() + entro;
    let mut v = Vec::new();
    let mut b = [0u8; 1];
    while v.len() < RIGA {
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

// --- la prova ---------------------------------------------------------------------------------------

/// Noise NK: chi chiede (il relay) conosce solo la chiave pubblica, e la risposta la sa dare solo chi ha la privata. Il
/// nome diverso da quello del canale vero, e il prologo, fanno si' che una prova non serva a nient'altro.
pub(super) mod prova {
    use std::io;

    const PARAMETRI: &str = "Noise_NK_25519_ChaChaPoly_BLAKE2s";
    const PROLOGO: &[u8] = b"organizer-relay prova 1";

    fn male<E>(_: E) -> io::Error {
        io::Error::from(io::ErrorKind::InvalidData)
    }

    fn costruisci<'a>() -> io::Result<snow::Builder<'a>> {
        snow::Builder::new(PARAMETRI.parse().map_err(male)?).prologue(PROLOGO).map_err(male)
    }

    /// La domanda del relay, e quello che gli serve per guardare la risposta.
    pub fn sfida(pubblica: &[u8]) -> io::Result<(snow::HandshakeState, Vec<u8>)> {
        let mut mano = costruisci()?.remote_public_key(pubblica).map_err(male)?.build_initiator().map_err(male)?;
        let mut b = [0u8; 128];
        let n = mano.write_message(&[], &mut b).map_err(male)?;
        Ok((mano, b.get(..n).unwrap_or_default().to_vec()))
    }

    pub fn rispondi(privata: &[u8], sfida: &[u8]) -> io::Result<Vec<u8>> {
        let mut mano = costruisci()?.local_private_key(privata).map_err(male)?.build_responder().map_err(male)?;
        let mut b = [0u8; 128];
        mano.read_message(sfida, &mut b).map_err(male)?;
        let n = mano.write_message(&[], &mut b).map_err(male)?;
        Ok(b.get(..n).unwrap_or_default().to_vec())
    }

    pub fn giusta(mut mano: snow::HandshakeState, risposta: &[u8]) -> bool {
        let mut b = [0u8; 128];
        mano.read_message(risposta, &mut b).is_ok() && mano.is_handshake_finished()
    }
}

// --- lato PC: i collegamenti in attesa ----------------------------------------------------------

/// Un telefono arrivato dal relay, con l'etichetta di chi chiama (vuota se il relay e' di prima).
pub type Arrivato = (TcpStream, String);

/// Apre un collegamento in attesa e lo restituisce quando arriva un telefono (dopo `OK`).
/// `None` se il relay non ha posto, risponde altro o `ferma` e' chiesto.
pub fn attendi(relay: &str, pubblica: &[u8], privata: &[u8], ferma: &Ferma) -> io::Result<Option<Arrivato>> {
    let mut s = collegati(relay)?;
    s.write_all(format!("{PREFISSO_PROVA} ASCOLTA {}\n", in_esadecimale(pubblica)).as_bytes())?;
    match leggi_riga(&mut s, TEMPO_RIGA) {
        Ok(r) => {
            let Some(sfida) = r.strip_prefix("PROVA ").and_then(da_esadecimale) else { return Ok(None) };
            let risposta = prova::rispondi(privata, &sfida)?;
            s.write_all(format!("PROVA {}\n", in_esadecimale(&risposta)).as_bytes())?;
        }
        // un relay di prima chiude senza dire niente davanti a una riga che non conosce: gli si parla come allora
        Err(e) if matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => {
            s = collegati(relay)?;
            s.write_all(format!("{PREFISSO} ASCOLTA {}\n", numero(pubblica)).as_bytes())?;
        }
        Err(e) => return Err(e),
    }
    aspetta_telefono(s, ferma)
}

fn collegati(relay: &str) -> io::Result<TcpStream> {
    let indirizzo = relay
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "relay non trovato"))?;
    let s = TcpStream::connect_timeout(&indirizzo, Duration::from_secs(10))?;
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    Ok(s)
}

fn aspetta_telefono(mut s: TcpStream, ferma: &Ferma) -> io::Result<Option<Arrivato>> {
    loop {
        if ferma.richiesto() {
            return Ok(None);
        }
        let riga = leggi_riga(&mut s, BATTITO * 2)?;
        if riga == "ATTENDI" {
            continue;
        }
        let Some(chi) = riga.strip_prefix("OK").filter(|x| x.is_empty() || x.starts_with(' ')) else { return Ok(None) };
        // il canale riparte senza tempo massimo: lo rimette chi serve il telefono
        s.set_read_timeout(None)?;
        return Ok(Some((s, chi.trim().to_string())));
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
        "PIENO" => Err(io::Error::new(io::ErrorKind::NotConnected, "il relay non ha posto, o il PC ha finito il traffico di oggi")),
        _ => Err(io::Error::new(io::ErrorKind::NotConnected, "il PC non è collegato al relay")),
    }
}

// --- il relay ---------------------------------------------------------------------------------------

/// Un collegamento di un PC che aspetta un telefono. Buttarlo via lo chiude e libera il suo posto.
struct Attesa {
    ip: IpAddr,
    s: TcpStream,
    /// ha dimostrato di avere la chiave
    provata: bool,
    battito: Instant,
    _aperto: Aperto,
}

impl Attesa {
    /// Il PC non ha chiuso. Mentre aspetta non ha niente da dire: chi manda byte non e' un PC.
    fn viva(&self) -> bool {
        let mut b = [0u8; 1];
        matches!(self.s.peek(&mut b), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
    }
}

type Attese = HashMap<String, VecDeque<Attesa>>;

/// Il traffico di un PC in un giorno.
#[derive(Default)]
struct Conto {
    giorno: AtomicU64,
    byte: AtomicU64,
}

/// Quanti conti si tengono prima di buttare quelli quasi vuoti.
const CONTI: usize = 10_000;
const QUASI_VUOTO: u64 = 1 << 20;

#[derive(Default)]
struct Tavolo {
    regole: Regole,
    partito: Option<Instant>,
    sale: OnceLock<String>,
    /// per numero
    attese: Mutex<Attese>,
    traffico: Mutex<HashMap<String, Arc<Conto>>>,
    unite: AtomicUsize,
    /// vero = attese, falso = chiamate
    chiamate: Mutex<HashMap<(IpAddr, bool), VecDeque<Instant>>>,
    aperti: Mutex<HashMap<IpAddr, usize>>,
    tutti: AtomicUsize,
}

/// L'IP per i conti: un IPv6 vale per tutta la sua rete /64 (chi ne ha una ne cambia a piacere).
fn chi(ip: IpAddr) -> IpAddr {
    // ascoltando su [::] gli IPv4 arrivano scritti come IPv6: sono sempre loro
    match ip.to_canonical() {
        IpAddr::V6(v) => {
            let s = v.segments();
            IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// Un collegamento aperto, contato per IP e in tutto finche' esiste.
struct Aperto {
    t: Arc<Tavolo>,
    ip: IpAddr,
}

impl Drop for Aperto {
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
    fn ammesso(&self, numero: &str) -> bool {
        self.regole.solo.is_empty() || self.regole.solo.iter().any(|x| x == numero)
    }

    fn oggi(&self) -> u64 {
        self.partito.map_or(0, |x| x.elapsed().as_secs() / GIORNO.as_secs())
    }

    /// Il conto di un PC. Chi non ha dato la prova ne ha uno a parte: chi si finge il PC non consuma il traffico di
    /// quello vero (chi finge di essere un telefono lo ferma [`PRIMA_DELLA_RISPOSTA`]). I numeri inventati non riempiono la memoria.
    fn conto(&self, numero: &str, provata: bool) -> Arc<Conto> {
        let oggi = self.oggi();
        let mut m = self.traffico.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= CONTI {
            m.retain(|_, c| Arc::strong_count(c) > 1 || (c.giorno.load(Ordering::Relaxed) == oggi && c.byte.load(Ordering::Relaxed) > QUASI_VUOTO));
        }
        let nome = if provata { numero.to_string() } else { format!("{numero} senza prova") };
        Arc::clone(m.entry(nome).or_insert_with(|| Arc::new(Conto { giorno: AtomicU64::new(oggi), byte: AtomicU64::new(0) })))
    }

    /// Segna `n` byte sul giorno di adesso: un'unione puo' durare oltre la mezzanotte. Vero = per oggi ha finito.
    fn finito(&self, c: &Conto, n: u64) -> bool {
        let oggi = self.oggi();
        if c.giorno.swap(oggi, Ordering::Relaxed) != oggi {
            c.byte.store(0, Ordering::Relaxed);
        }
        let tot = c.byte.fetch_add(n, Ordering::Relaxed) + n;
        self.regole.al_giorno > 0 && tot >= self.regole.al_giorno
    }

    /// Per il PC: distingue chi chiama, senza dirgli l'IP. Cambia a ogni avvio del relay.
    fn etichetta(&self, ip: IpAddr) -> String {
        let sale = self.sale.get_or_init(|| {
            use std::hash::{BuildHasher, RandomState};
            format!("{:x}{:x}", RandomState::new().hash_one(0), RandomState::new().hash_one(1))
        });
        in_esadecimale(Sha256::digest(format!("{sale}|{ip}").as_bytes()).get(..8).unwrap_or_default())
    }

    /// Un posto per un collegamento nuovo da questo IP, se c'e'.
    fn apri(self: &Arc<Self>, ip: IpAddr) -> Option<Aperto> {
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
        Some(Aperto { t: Arc::clone(self), ip })
    }

    /// Troppe chiamate (o attese) da questo IP nell'ultimo minuto?
    fn troppe(&self, ip: IpAddr, attesa: bool) -> bool {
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
        let v = m.entry((ip, attesa)).or_default();
        vecchio(v);
        // quelle rifiutate non si contano: chi riprova da solo resterebbe fuori per sempre
        if v.len() >= if attesa { ATTESE_PER_IP } else { CHIAMATE_PER_IP } {
            return true;
        }
        v.push_back(Instant::now());
        false
    }
}

/// Il relay in ascolto. Torna l'indirizzo vero (porta 0 = una libera, per i collaudi).
pub fn avvia_relay(dove: SocketAddr, ferma: Ferma) -> io::Result<SocketAddr> {
    avvia_relay_con(dove, Regole::default(), ferma)
}

pub fn avvia_relay_con(dove: SocketAddr, regole: Regole, ferma: Ferma) -> io::Result<SocketAddr> {
    let ascolto = TcpListener::bind(dove)?;
    ascolto.set_nonblocking(true)?;
    let indirizzo = ascolto.local_addr()?;
    let tavolo = Arc::new(Tavolo { regole, partito: Some(Instant::now()), ..Tavolo::default() });
    let (t, f) = (Arc::clone(&tavolo), ferma.clone());
    thread::Builder::new().name("relay-battito".into()).spawn(move || {
        while !f.richiesto() {
            batti(&t);
            thread::sleep(Duration::from_millis(500));
        }
        // chi aspetta tiene vivo il tavolo, e il tavolo loro
        t.attese.lock().unwrap_or_else(|e| e.into_inner()).clear();
    })?;
    thread::Builder::new().name("relay".into()).spawn(move || {
        while !ferma.richiesto() {
            match ascolto.accept() {
                Ok((s, da)) => {
                    let t = Arc::clone(&tavolo);
                    let _ = thread::Builder::new().name("relay-collegamento".into()).spawn(move || {
                        let ip = chi(da.ip());
                        // troppi aperti da questo IP o in tutto: chiuso subito, senza filo che resti
                        let Some(aperto) = t.apri(ip) else { return };
                        accogli(s, aperto, &t);
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
                Err(_) => thread::sleep(Duration::from_millis(200)),
            }
        }
    })?;
    Ok(indirizzo)
}

fn accogli(mut s: TcpStream, aperto: Aperto, t: &Tavolo) {
    let ip = aperto.ip;
    if s.set_nonblocking(false).is_err() || s.set_nodelay(true).is_err() {
        return;
    }
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(riga) = leggi_riga(&mut s, TEMPO_RIGA) else { return };
    let parti: Vec<&str> = riga.split(' ').collect();
    match parti.as_slice() {
        [PREFISSO_PROVA, "ASCOLTA", chiave] => {
            let Some(chiave) = da_esadecimale(chiave).filter(|k| k.len() == 32) else { return };
            let n = numero(&chiave);
            // si dice: un PC che vede solo chiudere crederebbe di parlare con un relay di prima
            if t.troppe(ip, true) || !t.ammesso(&n) {
                let _ = s.write_all(b"PIENO\n");
            } else if dimostra(&mut s, &chiave).unwrap_or(false) {
                in_attesa(s, aperto, &n, true, t);
            }
        }
        // senza la prova chiunque direbbe di essere uno dei PC ammessi
        [PREFISSO, "ASCOLTA", n] if numero_valido(n) && !t.troppe(ip, true) && t.regole.solo.is_empty() => in_attesa(s, aperto, n, false, t),
        [PREFISSO, "CHIAMA", n] if numero_valido(n) && !t.troppe(ip, false) => chiamata(s, ip, n, t),
        _ => {}
    }
}

fn dimostra(s: &mut TcpStream, chiave: &[u8]) -> io::Result<bool> {
    let (mano, sfida) = prova::sfida(chiave)?;
    s.write_all(format!("PROVA {}\n", in_esadecimale(&sfida)).as_bytes())?;
    let r = leggi_riga(s, TEMPO_RIGA)?;
    Ok(r.strip_prefix("PROVA ").and_then(da_esadecimale).is_some_and(|x| prova::giusta(mano, &x)))
}

/// Il PC aspetta: il collegamento resta nel tavolo, e il suo filo finisce qui.
fn in_attesa(mut s: TcpStream, aperto: Aperto, numero: &str, provata: bool, t: &Tavolo) {
    let mut m = t.attese.lock().unwrap_or_else(|e| e.into_inner());
    let quante: usize = m.values().map(VecDeque::len).sum();
    if quante >= ATTESA_TOTALE {
        let _ = s.write_all(b"PIENO\n");
        return;
    }
    // d'ora in poi non si aspetta mai su di lui: chi non legge non ferma gli altri
    if s.set_nonblocking(true).is_err() {
        return;
    }
    let coda = m.entry(numero.to_string()).or_default();
    if provata {
        // c'e' quello vero: chi ha detto solo il numero se ne va
        coda.retain(|a| a.provata);
    } else if coda.iter().any(|a| a.provata) {
        return;
    }
    if coda.len() >= ATTESA_PER_PC {
        // il piu' vecchio lascia il posto: con la prova e' lo stesso PC, senza lo e' forse solo dallo stesso IP (chi
        // arriva da un altro non caccia il PC vero, resta fuori lui)
        let Some(i) = coda.iter().position(|a| provata || a.ip == aperto.ip) else { return };
        coda.remove(i);
    }
    coda.push_back(Attesa { ip: aperto.ip, s, provata, battito: Instant::now(), _aperto: aperto });
}

/// Un giro su chi aspetta: via chi ha chiuso, e a chi tocca si dice «sono vivo».
fn batti(t: &Tavolo) {
    let mut m = t.attese.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|_, coda| {
        coda.retain_mut(|a| {
            if !a.viva() {
                return false;
            }
            if a.battito.elapsed() < BATTITO {
                return true;
            }
            a.battito = Instant::now();
            a.s.write_all(b"ATTENDI\n").is_ok()
        });
        !coda.is_empty()
    });
}

/// L'attesa da dare al telefono. Fra quelle con la prova la piu' nuova: sono tutte dello stesso PC, e uno caduto senza
/// salutare (corrente, rete) ne lascia di morte che sembrano vive. Senza la prova: la piu' nuova fra quelle dell'IP
/// arrivato per primo, poi tocca a un altro IP. Chi conosce solo il numero, o un indirizzo di prima, porta via al
/// massimo una chiamata su due (dallo stesso IP anche tutte: legge solo byte cifrati, ma i telefoni non arrivano).
fn prendi(m: &mut Attese, numero: &str) -> Option<(TcpStream, bool)> {
    let coda = m.get_mut(numero)?;
    let mut preso = None;
    while let Some(primo) = coda.front().map(|a| a.ip) {
        let quale = coda.iter().rposition(|a| a.provata || a.ip == primo)?;
        let Some(a) = coda.remove(quale) else { break };
        if !a.provata {
            coda.make_contiguous().sort_by_key(|x| x.ip == primo);
        }
        if a.viva() && a.s.set_nonblocking(false).is_ok() {
            preso = a.s.try_clone().ok().map(|s| (s, a.provata));
            break;
        }
    }
    if coda.is_empty() {
        m.remove(numero);
    }
    preso
}

/// Il telefono chiama: si prende un PC in attesa e si uniscono.
fn chiamata(mut telefono: TcpStream, ip: IpAddr, numero: &str, t: &Tavolo) {
    let mut no = |perche: &[u8]| _ = telefono.write_all(perche);
    let c_e = t.attese.lock().unwrap_or_else(|e| e.into_inner()).get(numero).map(|coda| coda.iter().any(|a| a.provata));
    let Some(provata) = c_e.filter(|_| t.ammesso(numero)) else { return no(b"ASSENTE\n") };
    if t.finito(&t.conto(numero, provata), 0) || !super::prendi_posto(&t.unite, UNITE) {
        return no(b"PIENO\n");
    }
    let pc = prendi(&mut t.attese.lock().unwrap_or_else(|e| e.into_inner()), numero);
    match pc {
        None => no(b"ASSENTE\n"),
        Some((mut pc, provata)) => {
            // quelli di prima vogliono la riga di prima
            let ok = if provata { format!("OK {}\n", t.etichetta(ip)) } else { "OK\n".into() };
            if pc.write_all(ok.as_bytes()).is_ok() && telefono.write_all(b"OK\n").is_ok() {
                unisci(&pc, &telefono, t, &t.conto(numero, provata), TEMPO_FERMO);
            }
        }
    }
    t.unite.fetch_sub(1, Ordering::SeqCst);
}

/// Passa byte nei due sensi finche' uno dei due chiude, tacciono tutti e due per `fermo` o finisce il traffico di oggi.
fn unisci(pc: &TcpStream, telefono: &TcpStream, t: &Tavolo, conto: &Conto, fermo: Duration) {
    for s in [pc, telefono] {
        let _ = s.set_read_timeout(Some(fermo / 4));
        let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
    }
    // l'ultimo byte passato, in un verso o nell'altro: chi scarica un file grosso tace a lungo
    let ultimo = Mutex::new(Instant::now());
    let risposto = AtomicBool::new(false);
    let passa = |mut da: &TcpStream, mut a: &TcpStream, dal_pc: bool| {
        let mut buf = [0u8; 16 * 1024];
        let mut prima = 0;
        loop {
            let n = match da.read(&mut buf) {
                Ok(n @ 1..) => n,
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if ultimo.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < fermo {
                        continue;
                    }
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                _ => break,
            };
            *ultimo.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
            if dal_pc {
                risposto.store(true, Ordering::SeqCst);
            }
            // il PC risponde solo a chi conosce: fino ad allora non si segna niente sul suo conto, e non passa molto
            let basta = if risposto.load(Ordering::SeqCst) {
                t.finito(conto, n as u64)
            } else {
                prima += n as u64;
                prima > PRIMA_DELLA_RISPOSTA
            };
            if basta || a.write_all(buf.get(..n).unwrap_or_default()).is_err() {
                break;
            }
        }
        let _ = da.shutdown(Shutdown::Both);
        let _ = a.shutdown(Shutdown::Both);
    };
    thread::scope(|s| {
        // senza il secondo filo non si passa niente: si chiude
        if thread::Builder::new().name("relay-andata".into()).spawn_scoped(s, || passa(pc, telefono, true)).is_ok() {
            passa(telefono, pc, false);
        }
    });
}

#[cfg(test)]
mod prove_chiamate {
    use super::*;

    /// La chiamata va all'attesa piu' nuova dell'IP di turno, e gli IP si alternano: un estraneo che riapre subito, o
    /// l'indirizzo che il PC aveva prima, non si tiene i telefoni.
    #[test]
    fn gli_ip_in_attesa_si_alternano() {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let coppia = || {
            let a = TcpStream::connect(ascolto.local_addr().unwrap()).unwrap();
            a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            (a, ascolto.accept().unwrap().0)
        };
        let t = Arc::new(Tavolo::default());
        let (pc, estraneo): (IpAddr, IpAddr) = ("192.0.2.7".parse().unwrap(), "192.0.2.8".parse().unwrap());
        let aspetta = |ip: IpAddr| {
            let (a, b) = coppia();
            in_attesa(b, t.apri(ip).unwrap(), "77", false, &t);
            a
        };
        let mut fuori = vec![(estraneo, aspetta(estraneo)), (estraneo, aspetta(estraneo)), (pc, aspetta(pc)), (pc, aspetta(pc))];
        let chiama = || {
            let (a, b) = coppia();
            let t = Arc::clone(&t);
            thread::spawn(move || chiamata(b, "192.0.2.9".parse().unwrap(), "77", &t));
            a
        };
        // chi e' preso riapre subito la sua attesa, che va in fondo
        for (giro, di) in [estraneo, pc, estraneo, pc, estraneo, pc].into_iter().enumerate() {
            let quale = fuori.iter().rposition(|(ip, _)| *ip == di).unwrap();
            let (mut tel, (_, mut suo)) = (chiama(), fuori.remove(quale));
            for s in [&mut tel, &mut suo] {
                let mut b = [0u8; 3];
                s.read_exact(&mut b).unwrap();
                assert_eq!(&b, b"OK\n", "{giro}");
            }
            fuori.push((di, aspetta(di)));
        }
    }

    #[test]
    fn chi_chiama_troppo_aspetta_ma_non_resta_fuori_per_sempre() {
        let t = Tavolo::default();
        let ip: IpAddr = "192.0.2.7".parse().unwrap();
        assert!((0..CHIAMATE_PER_IP).all(|_| !t.troppe(ip, false)));
        for _ in 0..50 {
            assert!(t.troppe(ip, false));
        }
        assert!(!t.troppe("192.0.2.8".parse().unwrap(), false), "gli altri chiamano");
        assert!((0..ATTESE_PER_IP).all(|_| !t.troppe(ip, true)) && t.troppe(ip, true), "il PC sullo stesso IP ha un conto suo");
        // passa un minuto dalle chiamate buone: quelle rifiutate nel frattempo non lo allungano
        let un_minuto_fa = Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
        let mut m = t.chiamate.lock().unwrap();
        let v = m.get_mut(&(ip, false)).unwrap();
        assert_eq!(v.len(), CHIAMATE_PER_IP);
        v.iter_mut().for_each(|x| *x = un_minuto_fa);
        drop(m);
        assert!(!t.troppe(ip, false));
    }

    fn relay(regole: Regole) -> (Ferma, SocketAddr) {
        let f = Ferma::nuovo();
        (f.clone(), avvia_relay_con("127.0.0.1:0".parse().unwrap(), regole, f).unwrap())
    }

    /// Una coppia di chiavi: (pubblica, privata).
    fn chiavi() -> (Vec<u8>, Vec<u8>) {
        let k = snow::Builder::new("Noise_NK_25519_ChaChaPoly_BLAKE2s".parse().unwrap()).generate_keypair().unwrap();
        (k.public, k.private)
    }

    /// Un PC vero in attesa: torna quando arriva un telefono.
    fn pc(r: SocketAddr, k: &(Vec<u8>, Vec<u8>), f: &Ferma) -> thread::JoinHandle<Option<TcpStream>> {
        let (k, f) = (k.clone(), f.clone());
        let filo = thread::spawn(move || attendi(&r.to_string(), &k.0, &k.1, &f).ok().flatten().map(|(s, chi)| {
            assert_eq!(chi.len(), 16);
            s
        }));
        thread::sleep(Duration::from_millis(300));
        filo
    }

    fn di_prima(r: SocketAddr, k: &(Vec<u8>, Vec<u8>)) -> TcpStream {
        let mut s = TcpStream::connect(r).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(format!("ORGR1 ASCOLTA {}\n", numero(&k.0)).as_bytes()).unwrap();
        thread::sleep(Duration::from_millis(200));
        s
    }

    fn telefona(r: SocketAddr, k: &(Vec<u8>, Vec<u8>)) -> io::Result<TcpStream> {
        chiama(&r.to_string(), &k.0, Duration::from_secs(5))
    }

    fn chiuso(mut s: &TcpStream) -> bool {
        let mut b = [0u8; 8];
        matches!(s.read(&mut b), Ok(0)) || matches!(s.read(&mut b), Err(e) if e.kind() == io::ErrorKind::ConnectionReset)
    }

    #[test]
    fn chi_non_ha_la_chiave_lascia_il_posto_al_pc_vero() {
        let (f, r) = relay(Regole::default());
        let k = chiavi();
        let falsi: Vec<TcpStream> = (0..4).map(|_| di_prima(r, &k)).collect();
        let vero = pc(r, &k, &f);
        assert!(falsi.iter().all(chiuso), "arrivato il PC vero se ne vanno");
        assert!(chiuso(&di_prima(r, &k)), "e non tornano finche' lui aspetta");
        let mut tel = telefona(r, &k).unwrap();
        tel.write_all(b"ciao").unwrap();
        let mut b = [0u8; 4];
        vero.join().unwrap().unwrap().read_exact(&mut b).unwrap();
        assert_eq!(&b, b"ciao");
        f.ferma();
    }

    #[test]
    fn la_prova_vuole_la_chiave_privata_di_quel_pc() {
        let (f, r) = relay(Regole::default());
        let (k, altra) = (chiavi(), chiavi());
        // la chiave pubblica del PC, che chi ha visto il QR conosce, con una privata qualunque
        assert!(attendi(&r.to_string(), &k.0, &altra.1, &f).is_err());
        assert!(telefona(r, &k).is_err(), "nessuno in attesa");
        // la risposta a un'altra domanda non vale
        let (mano, _) = prova::sfida(&k.0).unwrap();
        let (_, seconda) = prova::sfida(&k.0).unwrap();
        assert!(!prova::giusta(mano, &prova::rispondi(&k.1, &seconda).unwrap()));
        let (mano, prima) = prova::sfida(&k.0).unwrap();
        assert!(prova::giusta(mano, &prova::rispondi(&k.1, &prima).unwrap()));
        f.ferma();
    }

    #[test]
    fn solo_i_pc_ammessi() {
        let (k, altro) = (chiavi(), chiavi());
        let (f, r) = relay(Regole { solo: vec![numero_scritto(&format!(" {} ", numero(&k.0).to_uppercase())).unwrap()], ..Regole::default() });
        assert!(numero_scritto("77").is_none());
        assert!(matches!(attendi(&r.to_string(), &altro.0, &altro.1, &f), Ok(None)));
        assert!(chiuso(&di_prima(r, &k)), "senza la prova non si sa chi e'");
        let vero = pc(r, &k, &f);
        assert!(telefona(r, &k).is_ok() && telefona(r, &altro).is_err());
        assert!(vero.join().unwrap().is_some());
        f.ferma();
    }

    #[test]
    fn finito_il_traffico_di_oggi_si_chiude_e_gli_altri_continuano() {
        let (f, r) = relay(Regole { al_giorno: 100_000, ..Regole::default() });
        let (k, altro) = (chiavi(), chiavi());
        let filo = pc(r, &k, &f);
        let mut tel = telefona(r, &k).unwrap();
        let mut suo = filo.join().unwrap().unwrap();
        let mut b = vec![0u8; 60_000];
        suo.write_all(&[1]).unwrap();
        tel.read_exact(&mut b[..1]).unwrap();
        tel.write_all(&[7; 60_000]).unwrap();
        suo.read_exact(&mut b).unwrap();
        let _ = suo.write_all(&[8; 60_000]);
        let mut arrivati = Vec::new();
        let _ = tel.read_to_end(&mut arrivati);
        assert!(arrivati.len() < 60_000, "{}", arrivati.len());
        let filo = pc(r, &k, &f);
        assert!(telefona(r, &k).unwrap_err().to_string().contains("traffico"));
        let quello = pc(r, &altro, &f);
        assert!(telefona(r, &altro).is_ok() && quello.join().unwrap().is_some());
        f.ferma();
        assert!(filo.join().unwrap().is_none());
    }

    #[test]
    fn col_solo_numero_non_si_consuma_il_traffico_del_pc() {
        let (f, r) = relay(Regole { al_giorno: 1000, ..Regole::default() });
        let k = chiavi();
        let mut falso = di_prima(r, &k);
        let mut suo = telefona(r, &k).unwrap();
        let mut b = [0u8; 3];
        falso.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"OK\n", "la riga di prima, senza etichetta");
        falso.write_all(&[1]).unwrap();
        suo.read_exact(&mut b[..1]).unwrap();
        suo.write_all(&[1; 5000]).unwrap();
        thread::sleep(Duration::from_millis(200));
        // e nemmeno chi chiama senza che il PC gli risponda, che oltre un tanto resta tagliato fuori
        let vero = pc(r, &k, &f);
        let mut estraneo = telefona(r, &k).unwrap();
        let mut pc_vero = vero.join().unwrap().unwrap();
        let _ = estraneo.write_all(&vec![1; 200_000]);
        let mut letti = Vec::new();
        let _ = pc_vero.read_to_end(&mut letti);
        assert!(letti.len() as u64 <= PRIMA_DELLA_RISPOSTA, "{}", letti.len());
        let vero = pc(r, &k, &f);
        assert!(telefona(r, &k).is_ok() && vero.join().unwrap().is_some());
        f.ferma();
    }

    /// La chiave pubblica senza la privata: la risposta inventata arriva fino al relay, che non ci casca.
    #[test]
    fn una_risposta_inventata_non_prende_il_posto() {
        let (f, r) = relay(Regole::default());
        let k = chiavi();
        for risposta in [format!("PROVA {}\n", "ab".repeat(48)), "PROVA \n".into(), "OK\n".into()] {
            let mut s = TcpStream::connect(r).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s.write_all(format!("ORGR2 ASCOLTA {}\n", in_esadecimale(&k.0)).as_bytes()).unwrap();
            assert!(leggi_riga(&mut s, TEMPO_RIGA).unwrap().starts_with("PROVA "));
            s.write_all(risposta.as_bytes()).unwrap();
            assert!(chiuso(&s), "{risposta}");
            assert!(telefona(r, &k).is_err());
        }
        f.ferma();
    }

    /// Un file che scende a lungo: il telefono tace, ma il collegamento e' vivo. Quando tacciono tutti e due si chiude.
    #[test]
    fn un_verso_muto_non_taglia_l_altro() {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let coppia = || (TcpStream::connect(ascolto.local_addr().unwrap()).unwrap(), ascolto.accept().unwrap().0);
        let ((mut suo, a), (mut tel, b)) = (coppia(), coppia());
        tel.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let filo = thread::spawn(move || {
            let t = Tavolo::default();
            unisci(&a, &b, &t, &t.conto("77", true), Duration::from_millis(800));
        });
        for _ in 0..12 {
            suo.write_all(b"pezzo").unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        let mut letti = Vec::new();
        let _ = tel.read_to_end(&mut letti);
        assert_eq!(letti.len(), 60);
        filo.join().unwrap();
    }

    #[test]
    fn i_conti() {
        let t = Tavolo { regole: Regole { al_giorno: 100, ..Regole::default() }, ..Tavolo::default() };
        let c = t.conto("a", true);
        assert!(!t.finito(&c, 60) && t.finito(&c, 60) && t.finito(&t.conto("a", true), 0) && !t.finito(&t.conto("a", false), 0));
        // il giorno cambia mentre l'unione e' aperta
        c.giorno.store(7, Ordering::Relaxed);
        assert!(!t.finito(&c, 60) && t.finito(&c, 60));
        (0..CONTI + 5).for_each(|i| _ = t.conto(&i.to_string(), true));
        assert!(t.traffico.lock().unwrap().len() < CONTI && Arc::ptr_eq(&c, &t.conto("a", true)));
        let ip = |x: &str| chi(x.parse().unwrap());
        assert_eq!((ip("::ffff:192.0.2.7"), ip("2001:db8::1")), (ip("192.0.2.7"), ip("2001:db8::2")));
        assert!(t.etichetta(ip("192.0.2.7")) == t.etichetta(ip("192.0.2.7")) && t.etichetta(ip("192.0.2.7")) != t.etichetta(ip("192.0.2.8")));
    }

    /// Il PC nuovo con un relay di prima, che davanti alla riga nuova chiude e basta.
    #[test]
    fn con_un_relay_di_prima_si_parla_come_allora() {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let r = ascolto.local_addr().unwrap();
        let k = chiavi();
        let n = numero(&k.0);
        let vecchio = thread::spawn(move || {
            let (mut s, _) = ascolto.accept().unwrap();
            assert!(leggi_riga(&mut s, TEMPO_RIGA).unwrap().starts_with("ORGR2 "));
            drop(s);
            let (mut s, _) = ascolto.accept().unwrap();
            assert_eq!(leggi_riga(&mut s, TEMPO_RIGA).unwrap(), format!("ORGR1 ASCOLTA {n}"));
            s.write_all(b"ATTENDI\nOK\n").unwrap();
        });
        assert!(attendi(&r.to_string(), &k.0, &k.1, &Ferma::nuovo()).unwrap().is_some());
        vecchio.join().unwrap();
    }

    /// Chi aspetta non occupa un filo, e chi se ne va libera subito il posto.
    #[test]
    fn chi_chiude_libera_il_posto() {
        let ascolto = TcpListener::bind("127.0.0.1:0").unwrap();
        let t = Arc::new(Tavolo::default());
        let a = TcpStream::connect(ascolto.local_addr().unwrap()).unwrap();
        in_attesa(ascolto.accept().unwrap().0, t.apri("192.0.2.7".parse().unwrap()).unwrap(), "77", true, &t);
        batti(&t);
        assert_eq!((t.attese.lock().unwrap().len(), t.tutti.load(Ordering::SeqCst)), (1, 1));
        drop(a);
        thread::sleep(Duration::from_millis(100));
        batti(&t);
        assert_eq!((t.attese.lock().unwrap().len(), t.tutti.load(Ordering::SeqCst)), (0, 0));
        assert!(t.aperti.lock().unwrap().is_empty());
    }
}
