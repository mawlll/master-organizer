// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un client IMAP piccolo e di SOLA LETTURA: entra, elenca le cartelle, le apre con `EXAMINE`
//! (mai `SELECT`) e legge i messaggi con `BODY.PEEK[]`, che non li segna come letti. Nessun
//! comando che scrive sul server esiste in questo file.
//!
//! Solo TLS fin dal primo byte (porta 993), certificato e nome controllati. Quello che dice il
//! server non e' fidato: ogni misura ha un tetto, i testi si puliscono prima di mostrarli.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::base::{Errore, Ferma};
use crate::lingua::{t, tf};

/// Il messaggio piu' grande che si legge (i servizi si fermano molto prima, fra 25 e 150 MB).
pub const MESSAGGIO_MASSIMO: u64 = 512 * 1024 * 1024;
/// Una riga di risposta, fuori dai blocchi con la lunghezza dichiarata.
const RIGA_MASSIMA: usize = 4 * 1024 * 1024;
/// Una risposta intera (righe e blocchi insieme) quando non si chiedono messaggi.
const RISPOSTA_MASSIMA: u64 = 16 * 1024 * 1024;
/// Quanto puo' durare la stretta di mano TLS.
const STRETTA: Duration = Duration::from_secs(30);
/// Silenzio del server oltre il quale la connessione si da' per caduta.
const SILENZIO: Duration = Duration::from_secs(90);
/// Ogni quanto si guarda se chi usa il programma ha premuto «Ferma».
const GIRO: Duration = Duration::from_millis(500);

/// Quello che puo' andare storto: la rete caduta si riprova, il resto no.
#[derive(Debug)]
pub enum Guasto {
    Rete,
    Altro(Errore),
}

impl From<Errore> for Guasto {
    fn from(e: Errore) -> Self {
        Guasto::Altro(e)
    }
}

impl From<io::Error> for Guasto {
    fn from(_: io::Error) -> Self {
        Guasto::Rete
    }
}

pub type Fatto<T> = Result<T, Guasto>;

/// Chi riceve le risposte del server mentre arrivano: i valori della riga e la riga com'e'.
type PerRisposta<'a> = dyn FnMut(&[Valore], &[u8]) -> Fatto<()> + 'a;

/// Il filo col server: TLS vero, o una coppia finta nei collaudi.
pub trait Filo: Read + Write + Send {}
impl<T: Read + Write + Send> Filo for T {}

/// La connessione finta dei collaudi (`p.innesta("posta.filo", finto)`).
pub type FiloFinto = Arc<dyn Fn(&str, u16) -> io::Result<Box<dyn Filo>> + Send + Sync>;

/// Un valore di una risposta IMAP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Valore {
    /// parola senza virgolette (`FETCH`, `12`, `\Seen`, `NIL`)
    Parola(Vec<u8>),
    /// testo fra virgolette o blocco con la lunghezza dichiarata
    Testo(Vec<u8>),
    Lista(Vec<Valore>),
}

impl Valore {
    pub fn byte(&self) -> &[u8] {
        match self {
            Valore::Parola(b) | Valore::Testo(b) => b,
            Valore::Lista(_) => &[],
        }
    }

    pub fn numero(&self) -> Option<u64> {
        std::str::from_utf8(self.byte()).ok()?.parse().ok()
    }

    fn lista(&self) -> &[Valore] {
        if let Valore::Lista(v) = self { v } else { &[] }
    }

    pub fn e(&self, parola: &str) -> bool {
        matches!(self, Valore::Parola(b) if b.eq_ignore_ascii_case(parola.as_bytes()))
    }
}

/// Una cartella della casella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cartella {
    /// il nome com'e' sul server: si rimanda identico
    pub grezzo: Vec<u8>,
    /// le parti leggibili («INBOX», «Lavoro», «2024»)
    pub parti: Vec<String>,
    /// raccoglie messaggi che stanno anche altrove («Tutti i messaggi» di Gmail, «Speciali»)
    pub doppia: bool,
}

/// Un messaggio visto nell'elenco di una cartella.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voce {
    pub uid: u32,
    pub byte: u64,
    /// quando e' arrivato (unix), 0 = non si sa
    pub arrivo: i64,
    /// il numero unico di Gmail, 0 = non c'e'
    pub gm: u64,
}

/// Cosa dice il server aprendo una cartella.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aperta {
    pub quanti: u64,
    pub validita: u64,
}

pub struct Imap<'a> {
    filo: Box<dyn Filo>,
    ferma: &'a Ferma,
    /// byte letti e non ancora usati
    dentro: Vec<u8>,
    da: usize,
    numero: u32,
    capacita: Vec<String>,
    /// quanti byte al piu' in una risposta sola
    tetto: u64,
    /// la password in ogni forma in cui si manda: non deve tornare fuori con le parole del server
    segreti: Vec<Zeroizing<Vec<u8>>>,
}

/// Un testo del server per chi legge: una riga, niente caratteri invisibili, corto.
pub fn pulito(testo: &[u8], tetto: usize) -> String {
    let s = String::from_utf8_lossy(testo);
    s.chars().filter(|&c| !invisibile(c)).take(tetto).collect::<String>().trim().to_string()
}

/// Caratteri di controllo, di direzione o a larghezza zero: in un nome di file ingannano
/// («fdp.exe» che si legge «exe.pdf»).
pub fn invisibile(c: char) -> bool {
    c.is_control()
        || matches!(u32::from(c), 0xAD | 0x61C | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0xE0000..=0xE007F)
}

/// Il filo TCP che si lascia fermare: `rustls` legge in un ciclo tutto suo finche' non ha un pezzo
/// intero, e un server che manda un byte ogni tanto lo terrebbe li' per ore.
struct Vigile {
    tcp: TcpStream,
    ferma: Ferma,
    scadenza: Option<Instant>,
}

impl Read for Vigile {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.ferma.richiesto() || self.scadenza.is_some_and(|s| Instant::now() > s) {
            return Err(io::Error::other("fermato"));
        }
        self.tcp.read(b)
    }
}

impl Write for Vigile {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.tcp.write(b)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

fn collega_vero(host: &str, porta: u16, ferma: &Ferma) -> io::Result<Box<dyn Filo>> {
    let mut ultimo = io::Error::from(io::ErrorKind::AddrNotAvailable);
    for dove in (host, porta).to_socket_addrs()? {
        match TcpStream::connect_timeout(&dove, Duration::from_secs(15)) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(GIRO))?;
                tcp.set_write_timeout(Some(Duration::from_secs(30)))?;
                tcp.set_nodelay(true)?;
                return in_tls(host, Vigile { tcp, ferma: ferma.clone(), scadenza: Some(Instant::now() + STRETTA) });
            }
            Err(e) => ultimo = e,
        }
    }
    Err(ultimo)
}

// ring: stessa scelta di `rete` (aws-lc vuole cmake e nasm)
#[allow(deprecated)]
fn in_tls(host: &str, mut tcp: Vigile) -> io::Result<Box<dyn Filo>> {
    let radici = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(radici)
        .with_no_client_auth();
    let nome = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(io::Error::other)?;
    let mut tls = rustls::ClientConnection::new(Arc::new(config), nome).map_err(io::Error::other)?;
    // la stretta di mano si fa qui: un certificato sbagliato si dice subito e non si riprova
    while tls.is_handshaking() {
        match tls.complete_io(&mut tcp) {
            Ok(_) => {}
            Err(e) if aspetta_ancora(&e) => {} // la scadenza la guarda il filo
            Err(e) => return Err(e),
        }
    }
    tcp.scadenza = None;
    Ok(Box::new(rustls::StreamOwned::new(tls, tcp)))
}

fn aspetta_ancora(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted)
}

/// Un pezzo di risposta: la riga scritta o un blocco con la lunghezza dichiarata.
enum Pezzo {
    Scritto(Vec<u8>),
    Blocco(Vec<u8>),
}

impl<'a> Imap<'a> {
    /// Si collega e legge il saluto. Il saluto non si mostra mai: spesso contiene l'indirizzo IP.
    pub fn apri(host: &str, porta: u16, ferma: &'a Ferma) -> Fatto<Self> {
        let filo = if let Some(finto) = crate::innesto!("posta.filo", FiloFinto) {
            finto(host, porta)
        } else if crate::ambiente::senza_rete() {
            return Err(Errore::valore(tf("Rete spenta: {0} non raggiungibile.", &[&host])).into());
        } else {
            collega_vero(host, porta, ferma)
        }
        .map_err(|e| {
            if ferma.richiesto() {
                Errore::Annullato.into()
            } else if e.get_ref().is_some_and(|d| d.is::<rustls::Error>()) {
                Guasto::Altro(Errore::valore(tf("{0} non ha una connessione cifrata valida (certificato o protocollo): non mando la password.", &[&host])))
            } else {
                Guasto::Rete
            }
        })?;
        let mut i = Imap { filo, ferma, dentro: Vec::new(), da: 0, numero: 0, capacita: Vec::new(), tetto: RISPOSTA_MASSIMA, segreti: Vec::new() };
        let saluto = i.risposta()?;
        let Some(Pezzo::Scritto(riga)) = saluto.first() else { return Err(Guasto::Rete) };
        let grande = riga.to_ascii_uppercase();
        if grande.starts_with(b"* BYE") {
            return Err(Guasto::Rete); // occupato, o conta ancora la connessione caduta: si riprova
        }
        if !grande.starts_with(b"* OK") {
            return Err(Errore::valore(tf("{0} non risponde come un server IMAP.", &[&host])).into());
        }
        Ok(i)
    }

    fn altri_byte(&mut self) -> Fatto<()> {
        if self.da > 0 {
            self.dentro.drain(..self.da);
            self.da = 0;
        }
        let mut blocco = [0u8; 32 * 1024];
        let inizio = Instant::now();
        loop {
            if self.ferma.richiesto() {
                return Err(Errore::Annullato.into());
            }
            match self.filo.read(&mut blocco) {
                Ok(0) => return Err(Guasto::Rete),
                Ok(n) => {
                    self.dentro.extend_from_slice(&blocco[..n]);
                    return Ok(());
                }
                Err(e) if aspetta_ancora(&e) && inizio.elapsed() < SILENZIO => {}
                Err(_) if self.ferma.richiesto() => return Err(Errore::Annullato.into()),
                Err(_) => return Err(Guasto::Rete),
            }
        }
    }

    fn riga(&mut self) -> Fatto<Vec<u8>> {
        let mut visti = 0;
        loop {
            let resto = &self.dentro[self.da..];
            if let Some(p) = resto[visti..].iter().position(|&b| b == b'\n') {
                let fine = visti + p;
                let mut riga = resto[..fine].to_vec();
                if riga.last() == Some(&b'\r') {
                    riga.pop();
                }
                self.da += fine + 1;
                return Ok(riga);
            }
            visti = resto.len();
            if visti > RIGA_MASSIMA {
                return Err(risposta_strana());
            }
            self.altri_byte()?;
        }
    }

    fn blocco(&mut self, quanti: u64) -> Fatto<Vec<u8>> {
        if quanti > MESSAGGIO_MASSIMO {
            return Err(risposta_strana());
        }
        let quanti = usize::try_from(quanti).map_err(|_| risposta_strana())?;
        // la memoria cresce coi byte arrivati davvero, non con quelli dichiarati
        let mut fuori = Vec::with_capacity(quanti.min(1024 * 1024));
        loop {
            let pronti = &self.dentro[self.da..];
            let presi = pronti.len().min(quanti - fuori.len());
            fuori.extend_from_slice(&pronti[..presi]);
            self.da += presi;
            if fuori.len() == quanti {
                return Ok(fuori);
            }
            self.altri_byte()?;
        }
    }

    /// Una risposta intera, coi suoi blocchi.
    fn risposta(&mut self) -> Fatto<Vec<Pezzo>> {
        let mut pezzi = Vec::new();
        let mut resta = self.tetto;
        loop {
            let mut riga = self.riga()?;
            resta = resta.checked_sub(riga.len() as u64).ok_or_else(risposta_strana)?;
            if pezzi.is_empty() && e_stato(&riga) {
                return Ok(vec![Pezzo::Scritto(riga)]);
            }
            match lunghezza_blocco(&riga) {
                Some((n, taglia)) if pezzi.len() < 64 => {
                    riga.truncate(taglia);
                    pezzi.push(Pezzo::Scritto(riga));
                    resta = resta.checked_sub(n).ok_or_else(risposta_strana)?;
                    let b = self.blocco(n)?;
                    pezzi.push(Pezzo::Blocco(b));
                }
                Some(_) => return Err(risposta_strana()),
                None => {
                    pezzi.push(Pezzo::Scritto(riga));
                    return Ok(pezzi);
                }
            }
        }
    }

    fn scrivi(&mut self, dati: &[u8]) -> Fatto<()> {
        self.filo.write_all(dati)?;
        self.filo.flush()?;
        Ok(())
    }

    /// Manda un comando e legge fino alla sua risposta finale; le righe «*» vanno a `ogni`.
    /// `Ok(Err(testo))` = il server ha detto di no.
    fn comando(
        &mut self,
        testo: &[u8],
        continua: Option<&[u8]>,
        ogni: &mut PerRisposta<'_>,
    ) -> Fatto<Result<(), String>> {
        self.numero += 1;
        let segno = format!("O{}", self.numero);
        let mut riga = Zeroizing::new(Vec::with_capacity(testo.len() + 16));
        riga.extend_from_slice(segno.as_bytes());
        riga.push(b' ');
        riga.extend_from_slice(testo);
        riga.extend_from_slice(b"\r\n");
        self.scrivi(&riga)?;
        let mut continua = continua;
        loop {
            let pezzi = self.risposta()?;
            let Some(Pezzo::Scritto(prima)) = pezzi.first() else { return Err(risposta_strana()) };
            if prima.first() == Some(&b'+') {
                match continua.take() {
                    Some(c) => {
                        let mut r = Zeroizing::new(c.to_vec());
                        r.extend_from_slice(b"\r\n");
                        self.scrivi(&r)?;
                    }
                    // col token il «+» in piu' e' il motivo del rifiuto: riga vuota, poi arriva il «NO»
                    None if testo.ends_with(b"XOAUTH2") => self.scrivi(b"\r\n")?,
                    None => self.scrivi(b"*\r\n")?, // non lo sappiamo dire: si rinuncia
                }
                continue;
            }
            if let Some(resto) = prima.strip_prefix(b"* ") {
                if e_stato(prima) {
                    if resto.to_ascii_uppercase().starts_with(b"BYE") {
                        return Err(Guasto::Rete);
                    }
                    ogni(&[], resto)?;
                } else {
                    let v = valori(pezzi)?;
                    ogni(v.get(1..).unwrap_or_default(), &[])?;
                }
                continue;
            }
            let Some(resto) = prima.strip_prefix(segno.as_bytes()).and_then(|r| r.strip_prefix(b" ")) else {
                return Err(risposta_strana());
            };
            let esito = if resto.to_ascii_uppercase().starts_with(b"OK") {
                self.prendi_capacita(resto);
                Ok(())
            } else {
                // prima si tolgono i segreti, poi si taglia: meta' password e' ancora un segreto
                Err(pulito(&self.senza_segreti(resto.splitn(2, |&b| b == b' ').nth(1).unwrap_or_default()), 200))
            };
            return Ok(esito);
        }
    }

    /// Le parole del server senza la password, comunque la ripeta: intera, in base64, a pezzi.
    fn senza_segreti(&self, testo: &[u8]) -> Vec<u8> {
        let mut fuori = testo.to_vec();
        for s in self.segreti.iter().filter(|s| !s.is_empty()) {
            let mut pulita = Vec::with_capacity(fuori.len());
            let mut i = 0;
            while i < fuori.len() {
                if fuori[i..].starts_with(s) {
                    pulita.extend_from_slice("…".as_bytes());
                    i += s.len();
                } else {
                    pulita.push(fuori[i]);
                    i += 1;
                }
            }
            fuori = pulita;
        }
        let separa = |b: &u8| b" \t\"'<>()[]{},;".contains(b);
        let pezzo = |p: &[u8]| p.len() >= 4 && self.segreti.iter().any(|s| s.windows(p.len()).any(|w| w == p));
        let mut esito = Vec::with_capacity(fuori.len());
        for parola in fuori.split_inclusive(separa) {
            let (p, coda) = match parola.split_last() {
                Some((u, p)) if separa(u) => (p, &parola[p.len()..]),
                _ => (parola, &[][..]),
            };
            esito.extend_from_slice(if pezzo(p) { "…".as_bytes() } else { p });
            esito.extend_from_slice(coda);
        }
        esito
    }

    fn prendi_capacita(&mut self, riga: &[u8]) {
        let s = String::from_utf8_lossy(riga).to_uppercase();
        if let Some((_, dopo)) = s.split_once("[CAPABILITY ") {
            self.capacita = dopo.split(']').next().unwrap_or("").split_whitespace().map(String::from).collect();
        }
    }

    fn sa(&self, cosa: &str) -> bool {
        self.capacita.iter().any(|c| c == cosa)
    }

    fn chiedi_capacita(&mut self) -> Fatto<()> {
        let mut nuove = Vec::new();
        let r = self.comando(b"CAPABILITY", None, &mut |v, _| {
            if v.first().is_some_and(|p| p.e("CAPABILITY")) {
                nuove = v[1..].iter().map(|c| String::from_utf8_lossy(c.byte()).to_uppercase()).collect();
            }
            Ok(())
        })?;
        if r.is_ok() && !nuove.is_empty() {
            self.capacita = nuove;
        }
        Ok(())
    }

    /// Entra. `Ok(Err(testo))` = accesso rifiutato, con le parole del server (mai la password).
    pub fn entra(&mut self, utente: &str, password: &str) -> Fatto<Result<(), String>> {
        if [utente, password].iter().any(|s| s.contains(['\r', '\n', '\0'])) {
            return Err(Errore::valore(t("Nome utente o password con caratteri non ammessi.")).into());
        }
        self.chiedi_capacita()?;
        let chiaro = Zeroizing::new(format!("\0{utente}\0{password}"));
        let b64 = Zeroizing::new(base64(chiaro.as_bytes()));
        let protetta = Zeroizing::new(fra_virgolette(password.as_bytes()));
        self.segreti = [b64.as_bytes(), &protetta[1..protetta.len() - 1], password.as_bytes(), password.trim().as_bytes()]
            .iter()
            .map(|s| Zeroizing::new(s.to_vec()))
            .collect();
        let esito = if self.sa("AUTH=PLAIN") {
            self.comando(b"AUTHENTICATE PLAIN", Some(b64.as_bytes()), &mut |_, _| Ok(()))?
        } else {
            let mut riga = Zeroizing::new(b"LOGIN ".to_vec());
            riga.extend(fra_virgolette(utente.as_bytes()));
            riga.push(b' ');
            riga.extend_from_slice(&protetta);
            self.comando(&riga, None, &mut |_, _| Ok(()))?
        };
        if let Err(testo) = esito {
            return Ok(Err(testo));
        }
        self.chiedi_capacita()?; // dopo l'accesso cambiano (Gmail mostra le sue estensioni)
        Ok(Ok(()))
    }

    /// Entra col token avuto dal login nel browser (`XOAUTH2`, Google e Microsoft).
    pub fn entra_con_token(&mut self, utente: &str, token: &str) -> Fatto<Result<(), String>> {
        if [utente, token].iter().any(|s| s.chars().any(char::is_control)) {
            return Err(Errore::valore(t("Nome utente o password con caratteri non ammessi.")).into());
        }
        self.chiedi_capacita()?;
        if !self.sa("AUTH=XOAUTH2") {
            return Ok(Err(t("il server non accetta il login dal browser")));
        }
        let chiaro = Zeroizing::new(format!("user={utente}\u{1}auth=Bearer {token}\u{1}\u{1}"));
        let b64 = Zeroizing::new(base64(chiaro.as_bytes()));
        self.segreti = [b64.as_bytes(), token.as_bytes()].iter().map(|s| Zeroizing::new(s.to_vec())).collect();
        if let Err(testo) = self.comando(b"AUTHENTICATE XOAUTH2", Some(b64.as_bytes()), &mut |_, _| Ok(()))? {
            return Ok(Err(testo));
        }
        self.chiedi_capacita()?;
        Ok(Ok(()))
    }

    /// Tutte le cartelle che si possono aprire.
    pub fn cartelle(&mut self) -> Fatto<Vec<Cartella>> {
        let mut fuori: Vec<Cartella> = Vec::new();
        let r = self.comando(br#"LIST "" "*""#, None, &mut |v, _| {
            let [tipo, segni, taglio, nome, ..] = v else { return Ok(()) };
            if !tipo.e("LIST") || nome.byte().is_empty() || fuori.len() >= 20_000 {
                return Ok(());
            }
            let segno = |s: &str| segni.lista().iter().any(|x| x.e(s));
            if segno("\\Noselect") || segno("\\NonExistent") || nome.byte().iter().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
                return Ok(());
            }
            let intero = nome_leggibile(nome.byte());
            // NIL (senza virgolette) = cartelle senza livelli
            let parti: Vec<String> = match taglio {
                Valore::Testo(t) if t.len() == 1 => intero.split(char::from(t[0])).map(str::to_string).collect(),
                _ => vec![intero],
            };
            let c = Cartella {
                grezzo: nome.byte().to_vec(),
                parti: parti.into_iter().filter(|p| !p.trim().is_empty()).collect(),
                doppia: segno("\\All") || segno("\\Flagged") || segno("\\Important"),
            };
            if !fuori.iter().any(|x| x.grezzo == c.grezzo) {
                fuori.push(c);
            }
            Ok(())
        })?;
        r.map_err(|e| Errore::valore(tf("Il server non dà l'elenco delle cartelle: {0}", &[&e])))?;
        // le raccolte di doppioni per ultime: i messaggi stanno prima nella loro cartella vera
        fuori.sort_by_key(|c| c.doppia);
        Ok(fuori)
    }

    /// Apre una cartella in sola lettura.
    pub fn guarda(&mut self, c: &Cartella) -> Fatto<Result<Aperta, String>> {
        let mut a = Aperta::default();
        let mut riga = b"EXAMINE ".to_vec();
        riga.extend(fra_virgolette(&c.grezzo));
        let r = self.comando(&riga, None, &mut |v, stato| {
            if let [n, cosa, ..] = v
                && cosa.e("EXISTS")
            {
                a.quanti = n.numero().unwrap_or(0);
            }
            let s = String::from_utf8_lossy(stato).to_uppercase();
            if let Some((_, dopo)) = s.split_once("[UIDVALIDITY ") {
                a.validita = dopo.split(']').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            }
            Ok(())
        })?;
        Ok(r.map(|()| a))
    }

    /// I messaggi della cartella aperta: numero, misura, arrivo. Il secondo valore e' falso se il
    /// server non li ha dati tutti: un messaggio illeggibile fa dire di no a tutto l'elenco.
    pub fn elenco(&mut self, quanti: u64) -> Fatto<Result<(Vec<Voce>, bool), String>> {
        if quanti == 0 {
            return Ok(Ok((Vec::new(), true)));
        }
        let mut fuori: Vec<Voce> = Vec::new();
        let testo: &[u8] =
            if self.sa("X-GM-EXT-1") { b"FETCH 1:* (UID RFC822.SIZE INTERNALDATE X-GM-MSGID)" } else { b"FETCH 1:* (UID RFC822.SIZE INTERNALDATE)" };
        let r = self.comando(testo, None, &mut |v, _| {
            let mut voce = Voce::default();
            for (nome, x) in campi(v) {
                match nome.as_str() {
                    "UID" => voce.uid = x.numero().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
                    "RFC822.SIZE" => voce.byte = x.numero().unwrap_or(0),
                    "INTERNALDATE" => voce.arrivo = data_interna(x.byte()),
                    "X-GM-MSGID" => voce.gm = x.numero().unwrap_or(0),
                    _ => {}
                }
            }
            if voce.uid > 0 && fuori.len() < 5_000_000 {
                fuori.push(voce);
            }
            Ok(())
        })?;
        let mut intero = true;
        if let Err(testo) = r {
            // la ricerca non apre i messaggi: da' i numeri di quelli rimasti fuori
            let mut altri: Vec<u32> = Vec::new();
            let r = self.comando(b"UID SEARCH ALL", None, &mut |v, _| {
                if v.first().is_some_and(|p| p.e("SEARCH")) {
                    altri.extend(v[1..].iter().filter_map(Valore::numero).filter_map(|n| u32::try_from(n).ok()).filter(|&n| n > 0).take(5_000_000));
                }
                Ok(())
            })?;
            if r.is_err() && fuori.is_empty() {
                return Ok(Err(testo));
            }
            intero = r.is_ok();
            let visti: std::collections::HashSet<u32> = fuori.iter().map(|v| v.uid).collect();
            fuori.extend(altri.into_iter().filter(|u| !visti.contains(u)).map(|uid| Voce { uid, ..Default::default() }));
        }
        fuori.sort_by_key(|v| v.uid);
        fuori.dedup_by_key(|v| v.uid);
        Ok(Ok((fuori, intero)))
    }

    /// Legge i messaggi interi, uno alla volta, senza segnarli come letti.
    pub fn messaggi(&mut self, uid: &[u32], uno: &mut dyn FnMut(u32, &[u8]) -> Fatto<()>) -> Fatto<Result<(), String>> {
        let elenco: Vec<String> = uid.iter().map(u32::to_string).collect();
        let testo = format!("UID FETCH {} (UID BODY.PEEK[])", elenco.join(","));
        self.tetto = MESSAGGIO_MASSIMO + RISPOSTA_MASSIMA;
        let r = self.comando(testo.as_bytes(), None, &mut |v, _| {
            let c = campi(v);
            let u = c.iter().find(|(n, _)| n == "UID").and_then(|(_, x)| x.numero()).and_then(|n| u32::try_from(n).ok());
            let corpo = c.iter().find(|(n, _)| n == "BODY[]").map(|(_, x)| *x);
            if let (Some(u), Some(Valore::Testo(b))) = (u, corpo)
                && uid.contains(&u)
            {
                uno(u, b)?;
            }
            Ok(())
        });
        self.tetto = RISPOSTA_MASSIMA;
        r
    }

    /// Saluta e chiude; un errore qui non conta.
    pub fn esci(mut self) {
        let _ = self.scrivi(b"OFINE LOGOUT\r\n");
    }
}

fn risposta_strana() -> Guasto {
    Guasto::Altro(Errore::valore(t("Il server di posta ha mandato una risposta che non capisco.")))
}

/// Le righe di stato («* OK …», «O3 NO …»): testo libero, non si dividono in valori.
fn e_stato(riga: &[u8]) -> bool {
    let mut parole = riga.splitn(3, |&b| b == b' ');
    let _ = parole.next();
    let Some(seconda) = parole.next() else { return riga.first() == Some(&b'+') };
    riga.first() == Some(&b'+') || ["OK", "NO", "BAD", "BYE", "PREAUTH"].iter().any(|s| seconda.eq_ignore_ascii_case(s.as_bytes()))
}

/// `… {123}` in fondo alla riga: quanti byte seguono e dove tagliare la riga.
fn lunghezza_blocco(riga: &[u8]) -> Option<(u64, usize)> {
    let senza = riga.strip_suffix(b"}")?;
    let da = senza.iter().rposition(|&b| b == b'{')?;
    let n = senza.get(da + 1..)?;
    let n = n.strip_suffix(b"+").unwrap_or(n);
    if n.is_empty() || !n.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // un numero troppo grande diventa «troppo», non «nessun blocco»
    let taglia = if da > 0 && riga[da - 1] == b'~' { da - 1 } else { da };
    Some((std::str::from_utf8(n).ok()?.parse().unwrap_or(u64::MAX), taglia))
}

/// I valori di una risposta, coi blocchi al loro posto. Le liste stanno in una pila nostra: un
/// server cattivo con mille parentesi non esaurisce quella del programma.
fn valori(pezzi: Vec<Pezzo>) -> Fatto<Vec<Valore>> {
    let mut pila: Vec<Vec<Valore>> = vec![Vec::new()];
    fn metti(pila: &mut [Vec<Valore>], v: Valore) {
        if let Some(cima) = pila.last_mut() {
            cima.push(v);
        }
    }
    for pezzo in pezzi {
        let riga = match pezzo {
            Pezzo::Blocco(b) => {
                metti(&mut pila, Valore::Testo(b)); // si sposta, non si copia: puo' essere grande
                continue;
            }
            Pezzo::Scritto(r) => r,
        };
        let mut i = 0;
        while let Some(&b) = riga.get(i) {
            match b {
                b' ' => i += 1,
                b'(' => {
                    if pila.len() > 32 {
                        return Err(risposta_strana());
                    }
                    pila.push(Vec::new());
                    i += 1;
                }
                b')' => {
                    if pila.len() > 1
                        && let Some(l) = pila.pop()
                    {
                        metti(&mut pila, Valore::Lista(l));
                    }
                    i += 1;
                }
                b'"' => {
                    let mut s = Vec::new();
                    i += 1;
                    while let Some(&c) = riga.get(i) {
                        i += 1;
                        match c {
                            b'"' => break,
                            b'\\' => {
                                if let Some(&d) = riga.get(i) {
                                    s.push(d);
                                    i += 1;
                                }
                            }
                            _ => s.push(c),
                        }
                    }
                    metti(&mut pila, Valore::Testo(s));
                }
                _ => {
                    let da = i;
                    // `BODY[HEADER.FIELDS (DATE)]`: dentro le quadre spazi e tonde non dividono
                    let mut quadre = 0usize;
                    while let Some(&c) = riga.get(i) {
                        match c {
                            b'[' => quadre += 1,
                            b']' => quadre = quadre.saturating_sub(1),
                            b' ' | b'(' | b')' | b'"' if quadre == 0 => break,
                            _ => {}
                        }
                        i += 1;
                    }
                    metti(&mut pila, Valore::Parola(riga[da..i].to_vec()));
                }
            }
        }
    }
    while pila.len() > 1 {
        if let Some(l) = pila.pop() {
            metti(&mut pila, Valore::Lista(l));
        }
    }
    Ok(pila.pop().unwrap_or_default())
}

/// `12 FETCH (UID 5 …)`: le coppie nome-valore; vuoto se non e' un FETCH.
fn campi(v: &[Valore]) -> Vec<(String, &Valore)> {
    let [_, tipo, dentro, ..] = v else { return Vec::new() };
    if !tipo.e("FETCH") {
        return Vec::new();
    }
    dentro.lista().as_chunks::<2>().0.iter().map(|[k, v]| (String::from_utf8_lossy(k.byte()).to_uppercase(), v)).collect()
}

/// `"17-Jul-1996 02:44:25 -0700"`, col giorno anche di una cifra sola.
fn data_interna(b: &[u8]) -> i64 {
    let s = String::from_utf8_lossy(b);
    chrono::DateTime::parse_from_str(s.trim(), "%d-%b-%Y %H:%M:%S %z").map_or(0, |d| d.timestamp())
}

fn fra_virgolette(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len() + 2);
    v.push(b'"');
    for &c in b {
        if matches!(c, b'"' | b'\\') {
            v.push(b'\\');
        }
        v.push(c);
    }
    v.push(b'"');
    v
}

const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 con `=` in fondo.
pub fn base64(dati: &[u8]) -> String {
    let mut s = String::with_capacity(dati.len().div_ceil(3) * 4);
    for c in dati.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                s.push(char::from(ALFABETO[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Il nome di una cartella: UTF-7 modificato (RFC 3501), o UTF-8 dai server che lo mandano cosi'.
pub fn nome_leggibile(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    if !s.is_ascii() {
        return s.into_owned();
    }
    let mut fuori = String::new();
    let mut resto: &str = &s;
    while let Some(da) = resto.find('&') {
        fuori.push_str(&resto[..da]);
        let dopo = &resto[da + 1..];
        let Some(fine) = dopo.find('-') else {
            fuori.push_str(&resto[da..]);
            return fuori;
        };
        let codice = &dopo[..fine];
        if codice.is_empty() {
            fuori.push('&');
        } else {
            match da_utf7(codice) {
                Some(x) => fuori.push_str(&x),
                None => fuori.push_str(&resto[da..=da + 1 + fine]),
            }
        }
        resto = &dopo[fine + 1..];
    }
    fuori.push_str(resto);
    fuori
}

fn da_utf7(codice: &str) -> Option<String> {
    let (mut acc, mut bit, mut byte) = (0u32, 0u32, Vec::new());
    for c in codice.bytes() {
        let c = if c == b',' { b'/' } else { c };
        let v = u32::try_from(ALFABETO.iter().position(|&a| a == c)?).ok()?;
        acc = (acc << 6) | v;
        bit += 6;
        if bit >= 8 {
            bit -= 8;
            byte.push(u8::try_from((acc >> bit) & 0xFF).ok()?);
        }
    }
    let u: Vec<u16> = byte.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
    String::from_utf16(&u).ok()
}
