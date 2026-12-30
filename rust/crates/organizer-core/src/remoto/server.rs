// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'ascolto sul PC. Spento finche' non lo accende chi usa il PC.
//!
//! Limiti: pochi collegamenti insieme, poco tempo per stringere la mano, e dopo troppi tentativi
//! falliti si smette di rispondere per un minuto. Chi non e' abilitato non riceve nemmeno un errore:
//! la connessione si chiude e basta. Niente finisce nei registri che permetta di risalire a una rete
//! (ne' nomi di WiFi ne' indirizzi di casa).

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::base::{Errore, Esito, Ferma};

use super::canale::{self, Flusso, JSON};
use super::chiavi::Chiavi;
use super::dispositivi::{self, Dispositivo};
use super::strade::{self, Livello};
use super::protocollo::{Richiesta, Risposta};
use super::{da_esadecimale, in_esadecimale, invito};

/// Collegamenti contemporanei al massimo.
pub const COLLEGAMENTI: usize = 4;
/// Quanti possono arrivare dal relay senza essersi ancora fatti riconoscere. Hanno un conto loro: un posto di
/// [`COLLEGAMENTI`] lo prendono solo dopo, cosi' gli estranei non lo tolgono ai telefoni veri.
const DAL_RELAY: usize = 3;
/// Quanto tempo ha chi chiama per stringere la mano.
const TEMPO_MANO: Duration = Duration::from_secs(5);
/// Quanto tempo si aspetta un comando prima di chiudere (il telefono manda un Ping ogni tanto).
const TEMPO_FERMO: Duration = Duration::from_secs(120);
/// Tentativi falliti in un minuto prima di smettere di rispondere.
const TROPPI_FALLITI: usize = 8;
const FINESTRA: Duration = Duration::from_secs(60);
/// Ogni quanto si guarda se il PC ha cambiato indirizzo.
const RETE: Duration = Duration::from_secs(20);
/// Ogni quanto, durante un'attesa lunga, si controlla che il telefono sia ancora abilitato.
const REVOCA: Duration = Duration::from_secs(5);

/// Quello che un comando puo' voler sapere del servizio.
pub struct Contesto<'a> {
    /// smettere di aspettare: Remoto spento, telefono revocato, o lo stesso telefono aspetta gia' da un'altra parte.
    /// Con `true` la revoca si guarda subito: prima di rispondere a chi ha aspettato
    pub basta: &'a dyn Fn(bool) -> bool,
    /// dove si ascolta adesso
    pub indirizzi: &'a dyn Fn() -> Vec<SocketAddr>,
    /// il Remoto resta acceso ([`strade::Scelte::sempre`])
    pub sempre: bool,
}

/// Chi esegue i comandi.
pub trait Gestore: Send + Sync {
    /// Esegue un comando e scrive la risposta (o le risposte) sul flusso.
    fn gestisci(&self, d: &Dispositivo, r: Richiesta, f: &mut dyn Flusso, c: &Contesto) -> io::Result<()>;
}

/// Da dove arriva un collegamento: un indirizzo della rete locale o di Tailscale, oppure il relay
/// (che li mescola tutti: un conto a parte, cosi' chi sbaglia dal relay non blocca la rete di casa).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Fonte {
    Ip(IpAddr),
    /// con l'etichetta che il relay da' a chi chiama: uno che insiste non chiude la porta agli altri
    Relay(String),
}

/// Tentativi falliti per fonte: chi sbaglia troppo blocca solo se stesso, non il telefono vero.
#[derive(Default)]
struct Limite {
    falliti: Mutex<HashMap<Fonte, VecDeque<Instant>>>,
}

impl Limite {
    fn ripulisci(v: &mut VecDeque<Instant>) {
        while v.front().is_some_and(|t| t.elapsed() > FINESTRA) {
            v.pop_front();
        }
    }

    fn bloccato(&self, da: &Fonte) -> bool {
        let mut m = self.falliti.lock().unwrap_or_else(|e| e.into_inner());
        let Some(v) = m.get_mut(da) else { return false };
        Self::ripulisci(v);
        v.len() >= TROPPI_FALLITI
    }

    fn fallito(&self, da: Fonte) {
        let mut m = self.falliti.lock().unwrap_or_else(|e| e.into_inner());
        if !m.contains_key(&da) {
            // le fonti vecchie se ne vanno da sole: la mappa non cresce senza fine
            m.retain(|_, v| {
                Self::ripulisci(v);
                !v.is_empty()
            });
        }
        let v = m.entry(da).or_default();
        Self::ripulisci(v);
        v.push_back(Instant::now());
    }
}

struct Stato {
    chiavi: Chiavi,
    gestore: Arc<dyn Gestore>,
    limite: Limite,
    attivi: AtomicUsize,
    /// quelli del relay che non hanno ancora mandato un comando vero
    ignoti: AtomicUsize,
    /// l'ultima attesa lunga di ogni telefono: una nuova manda via quella di prima, che puo' essere di un
    /// collegamento caduto senza che il PC lo sappia
    attese: Mutex<HashMap<String, u64>>,
    volta: AtomicU64,
    indirizzi: Mutex<Vec<SocketAddr>>,
    /// perche' non si ascolta su un indirizzo che il PC ha
    guasto: Mutex<Option<String>>,
    sempre: bool,
}

/// Uno del relay che non si e' ancora fatto riconoscere: vedi [`DAL_RELAY`].
struct Ignoto(Option<Arc<Stato>>);

impl Drop for Ignoto {
    fn drop(&mut self) {
        if let Some(s) = &self.0 {
            s.ignoti.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Il posto di [`COLLEGAMENTI`] preso da un collegamento: torna libero da solo.
struct Posto<'a> {
    attivi: &'a AtomicUsize,
    preso: bool,
}

impl Posto<'_> {
    fn lascia(&mut self) {
        if std::mem::take(&mut self.preso) {
            self.attivi.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn riprendi(&mut self) -> bool {
        self.preso = self.preso || super::prendi_posto(self.attivi, COLLEGAMENTI);
        self.preso
    }
}

impl Drop for Posto<'_> {
    fn drop(&mut self) {
        self.lascia();
    }
}

/// Dove e come ascoltare.
#[derive(Debug, Clone, Default)]
pub struct Opzioni {
    /// Indirizzi locali (rete di casa, Tailscale): vedi [`super::strade::indirizzi`].
    pub ascolto: Vec<SocketAddr>,
    /// Il relay scelto dall'utente («host:porta»), se c'e'.
    pub relay: Option<String>,
    /// Dopo quanto tempo il servizio si spegne da solo.
    pub scade: Option<Duration>,
    /// Quando il PC cambia indirizzo (router, WiFi, Tailscale) si ascolta su quello nuovo.
    pub segui: Option<(Livello, u16)>,
    /// Resta acceso anche se adesso non c'e' una rete: si ascolta appena arriva.
    pub sempre: bool,
    /// Riceve anche i dati delle partite, se accesi: vedi `giochi::partita`.
    pub partite: bool,
}

/// Collegamenti in attesa tenuti aperti sul relay.
const ATTESE_RELAY: usize = 2;

/// Il servizio in ascolto. Si ferma con [`Servizio::ferma`], quando scade o quando si lascia cadere.
pub struct Servizio {
    stato: Arc<Stato>,
    ferma: Ferma,
    fili: Vec<JoinHandle<()>>,
}

// i fili del relay non si aspettano allo spegnimento: si accorgono del fermo al battito successivo
// (al massimo 40 secondi) e intanto non accettano piu' nessuno

impl Servizio {
    /// Comincia ad ascoltare su `dove` (porta 0 = una libera, per i collaudi).
    pub fn avvia(dove: SocketAddr, chiavi: Chiavi, gestore: Arc<dyn Gestore>) -> Esito<Servizio> {
        Self::avvia_con(&Opzioni { ascolto: vec![dove], ..Default::default() }, chiavi, gestore)
    }

    /// Comincia ad ascoltare come dicono le opzioni. Nessun indirizzo e nessun relay = errore.
    pub fn avvia_con(o: &Opzioni, chiavi: Chiavi, gestore: Arc<dyn Gestore>) -> Esito<Servizio> {
        let aspetta = o.sempre && o.segui.is_some();
        if o.ascolto.is_empty() && o.relay.is_none() && !aspetta {
            return Err(Errore::valore(crate::lingua::t("Nessuna rete su cui ascoltare: collega il PC alla rete di casa o a Tailscale, oppure indica un relay.")));
        }
        // mai su tutti gli indirizzi: solo quelli scelti
        if o.ascolto.iter().any(|a| a.ip().is_unspecified()) {
            return Err(Errore::valore("indirizzo di ascolto non ammesso"));
        }
        let (mut ascolti, mut guasto) = (Vec::new(), None);
        for a in &o.ascolto {
            match ascolta_su(a) {
                Ok(l) => ascolti.push(l),
                // un indirizzo appena nato puo' non essere pronto: si riprova da soli
                Err(e) if aspetta && e.kind() == io::ErrorKind::AddrNotAvailable => {}
                Err(e) if aspetta => guasto = Some(motivo(&e, a)),
                Err(e) => return Err(motivo(&e, a)),
            }
        }
        // porta presa da un altro: detto subito, invece di «aspetto la rete»
        if ascolti.is_empty()
            && o.relay.is_none()
            && let Some(e) = guasto
        {
            return Err(e);
        }
        let ferma = Ferma::nuovo();
        let stato = Arc::new(Stato {
            chiavi,
            gestore,
            limite: Limite::default(),
            attivi: AtomicUsize::new(0),
            ignoti: AtomicUsize::new(0),
            attese: Mutex::default(),
            volta: AtomicU64::new(0),
            indirizzi: Mutex::new(ascolti.iter().filter_map(|l| l.local_addr().ok()).collect()),
            guasto: Mutex::new(guasto.map(|e| e.to_string())),
            sempre: o.sempre,
        });
        let mut fili = Vec::new();
        let scade = o.scade.map(|d| Instant::now() + d);
        if !ascolti.is_empty() || o.segui.is_some() {
            let (st, f, segui) = (Arc::clone(&stato), ferma.clone(), o.segui);
            fili.push(
                thread::Builder::new()
                    .name("remoto-ascolto".into())
                    .spawn(move || ascolta(ascolti, segui, &st, &f, scade))
                    .map_err(|e| Errore::esecuzione(e.to_string()))?,
            );
        }
        if let Some(relay) = o.relay.clone() {
            for _ in 0..ATTESE_RELAY {
                let (st, f, r) = (Arc::clone(&stato), ferma.clone(), relay.clone());
                thread::Builder::new()
                    .name("remoto-relay".into())
                    .spawn(move || attendi_relay(&r, &st, &f, scade))
                    .map_err(|e| Errore::esecuzione(e.to_string()))?;
            }
        }
        #[cfg(feature = "giochi")]
        if o.partite {
            let f = ferma.clone();
            fili.push(
                thread::Builder::new()
                    .name("remoto-partite".into())
                    .spawn(move || crate::giochi::partita::ricevi(&f))
                    .map_err(|e| Errore::esecuzione(e.to_string()))?,
            );
            // nei collaudi no: guarderebbe il computer vero
            #[cfg(not(any(test, feature = "prova")))]
            {
                let f = ferma.clone();
                fili.push(
                    thread::Builder::new()
                        .name("remoto-finale".into())
                        .spawn(move || crate::giochi::finale::sorveglia(&f))
                        .map_err(|e| Errore::esecuzione(e.to_string()))?,
                );
            }
        }
        Ok(Servizio { stato, ferma, fili })
    }

    /// Il primo indirizzo locale (i collaudi ascoltano su uno solo).
    pub fn indirizzo(&self) -> SocketAddr {
        self.indirizzi().first().copied().unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    /// Dove si ascolta adesso: cambia se il PC cambia rete.
    pub fn indirizzi(&self) -> Vec<SocketAddr> {
        self.stato.indirizzi()
    }

    /// Perche' non si ascolta su un indirizzo che il PC ha: la porta e' di un altro programma. Si riprova da soli.
    pub fn guasto(&self) -> Option<String> {
        self.stato.guasto.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Ancora acceso? (si spegne da solo quando scade)
    pub fn acceso(&self) -> bool {
        !self.ferma.richiesto()
    }

    /// Smette di ascoltare e aspetta la fine dei fili (i collegamenti aperti finiscono al loro tempo massimo).
    pub fn ferma(mut self) {
        self.chiudi();
    }

    fn chiudi(&mut self) {
        self.ferma.ferma();
        for f in self.fili.drain(..) {
            let _ = f.join();
        }
    }
}

impl Drop for Servizio {
    fn drop(&mut self) {
        self.chiudi();
    }
}

impl Stato {
    fn indirizzi(&self) -> Vec<SocketAddr> {
        self.indirizzi.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn attese(&self) -> std::sync::MutexGuard<'_, HashMap<String, u64>> {
        self.attese.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn motivo(e: &io::Error, a: &SocketAddr) -> Errore {
    if e.kind() == io::ErrorKind::AddrInUse {
        return Errore::valore(crate::lingua::tf("La porta {0} è già usata da un altro programma.", &[&a.port()]));
    }
    Errore::valore(e.to_string())
}

fn ascolta_su(a: &SocketAddr) -> io::Result<TcpListener> {
    let l = TcpListener::bind(a)?;
    l.set_nonblocking(true)?;
    Ok(l)
}

/// Gli indirizzi del PC adesso (finti nei collaudi).
pub type IndirizziFinti = Arc<dyn Fn() -> Vec<SocketAddr> + Send + Sync>;

fn indirizzi_di_adesso(livello: Livello, porta: u16) -> Vec<SocketAddr> {
    crate::innesto!("remoto.indirizzi", IndirizziFinti).map_or_else(|| strade::indirizzi(livello, porta), |finti| finti())
}

/// Lascia gli indirizzi che il PC non ha piu' e ascolta su quelli nuovi; quello che non riesce si riprova al giro dopo.
fn segui_la_rete(ascolti: &mut Vec<TcpListener>, voluti: &[SocketAddr], stato: &Stato) {
    ascolti.retain(|l| l.local_addr().is_ok_and(|a| voluti.contains(&a)));
    let mut guasto = None;
    for a in voluti.iter().filter(|a| !a.ip().is_unspecified()) {
        if ascolti.iter().any(|l| l.local_addr().is_ok_and(|x| x == *a)) {
            continue;
        }
        match ascolta_su(a) {
            Ok(l) => ascolti.push(l),
            Err(e) if e.kind() == io::ErrorKind::AddrNotAvailable => {}
            Err(e) => guasto = Some(motivo(&e, a).to_string()),
        }
    }
    *stato.guasto.lock().unwrap_or_else(|e| e.into_inner()) = guasto;
    *stato.indirizzi.lock().unwrap_or_else(|e| e.into_inner()) = ascolti.iter().filter_map(|l| l.local_addr().ok()).collect();
}

fn scaduto(scade: Option<Instant>, ferma: &Ferma) -> bool {
    if scade.is_some_and(|s| Instant::now() >= s) {
        ferma.ferma();
    }
    ferma.richiesto()
}

/// Fa partire un collegamento in un filo suo, se c'e' posto. Falso = lasciato fuori.
fn affida(s: TcpStream, da: Fonte, stato: &Arc<Stato>, ferma: &Ferma) -> bool {
    // spento, bloccato, o i posti sono finiti: chiusura muta
    if ferma.richiesto() || stato.limite.bloccato(&da) {
        return false;
    }
    let dal_relay = matches!(da, Fonte::Relay(_));
    if dal_relay && !super::prendi_posto(&stato.ignoti, DAL_RELAY) {
        return false;
    }
    // si libera da solo: al primo comando vero o alla fine
    let ignoto = Ignoto(dal_relay.then(|| Arc::clone(stato)));
    // posto preso in un colpo solo: l'ascolto e i fili del relay non lo prendono in due
    if !dal_relay && !super::prendi_posto(&stato.attivi, COLLEGAMENTI) {
        return false;
    }
    let st = Arc::clone(stato);
    let fr = ferma.clone();
    let avviato = thread::Builder::new().name("remoto-collegamento".into()).spawn(move || {
        servi(s, da, &st, &fr, Posto { attivi: &st.attivi, preso: !dal_relay }, ignoto);
    });
    if avviato.is_err() && !dal_relay {
        stato.attivi.fetch_sub(1, Ordering::SeqCst);
    }
    avviato.is_ok()
}

fn ascolta(mut ascolti: Vec<TcpListener>, segui: Option<(Livello, u16)>, stato: &Arc<Stato>, ferma: &Ferma, scade: Option<Instant>) {
    let ogni = crate::innesto!("remoto.rete", Duration).unwrap_or(RETE);
    let mut guardata = Instant::now();
    while !scaduto(scade, ferma) {
        if let Some((livello, porta)) = segui.filter(|_| guardata.elapsed() >= ogni) {
            segui_la_rete(&mut ascolti, &indirizzi_di_adesso(livello, porta), stato);
            guardata = Instant::now();
        }
        let mut qualcuno = false;
        for a in &ascolti {
            match a.accept() {
                Ok((s, chi)) => {
                    qualcuno = true;
                    affida(s, Fonte::Ip(chi.ip()), stato, ferma);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => thread::sleep(Duration::from_millis(200)),
            }
        }
        if !qualcuno {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Tiene aperto un collegamento in attesa sul relay; quando arriva un telefono lo serve e ne apre
/// un altro. Se il relay non risponde riprova con calma (da 5 secondi fino a un minuto).
fn attendi_relay(relay: &str, stato: &Arc<Stato>, ferma: &Ferma, scade: Option<Instant>) {
    let mut pausa = Duration::from_secs(5);
    while !scaduto(scade, ferma) {
        let da = Instant::now();
        match super::relay::attendi(relay, &stato.chiavi.pubblica, stato.chiavi.privata(), ferma) {
            Ok(Some((s, chi))) => {
                pausa = Duration::from_secs(5);
                // un relay che ne manda uno dietro l'altro non deve far girare il PC a vuoto
                if !affida(s, Fonte::Relay(chi), stato, ferma) {
                    thread::sleep(Duration::from_millis(100));
                }
            }
            // il relay ha chiuso o ha risposto una riga strana: stessa pausa crescente, mai un giro a vuoto
            Ok(None) | Err(_) => {
                // era andata bene ed e' caduta dopo: non e' un altro rifiuto di fila
                if da.elapsed() > Duration::from_secs(60) {
                    pausa = Duration::from_secs(5);
                }
                let fine = Instant::now() + pausa;
                while Instant::now() < fine && !scaduto(scade, ferma) {
                    thread::sleep(Duration::from_millis(100));
                }
                pausa = (pausa * 2).min(Duration::from_secs(60));
            }
        }
    }
}

/// Un collegamento: stringe la mano, poi risponde ai comandi finche' il telefono tace o chiude.
fn servi(s: TcpStream, da: Fonte, stato: &Stato, ferma: &Ferma, mut posto: Posto, ignoto: Ignoto) {
    if s.set_nonblocking(false).is_err()
        || s.set_nodelay(true).is_err()
        || s.set_read_timeout(Some(TEMPO_MANO)).is_err()
        || s.set_write_timeout(Some(Duration::from_secs(15))).is_err()
    {
        return;
    }
    let mut nuovo: Option<Dispositivo> = None;
    // TEMPO_MANO vale per il messaggio intero, non per ogni byte
    let esito = canale::accetta(s, &stato.chiavi, Some(TEMPO_MANO), |chiave, p| {
        if dispositivi::abilitato(chiave).is_some() {
            return true;
        }
        // un telefono nuovo entra solo con l'invito giusto
        match da_esadecimale(&p.invito) {
            Some(codice) if invito::consuma(&codice) => match dispositivi::aggiungi(&p.nome, chiave) {
                Ok(d) => {
                    nuovo = Some(d);
                    true
                }
                Err(_) => false,
            },
            _ => false,
        }
    });
    let Ok((mut canale, presentazione)) = esito else {
        stato.limite.fallito(da);
        return;
    };
    let chiave = in_esadecimale(canale.chiave_remota());
    let Some(d) = nuovo.or_else(|| dispositivi::abilitato(canale.chiave_remota())) else {
        return;
    };
    // Il primo messaggio di Noise IK si puo' ripetere (chi l'ha registrato lo rimanda), ma chi lo
    // ripete non ha le chiavi della sessione: il primo comando vero deve arrivare entro TEMPO_MANO,
    // altrimenti il posto torna libero e conta come tentativo fallito.
    let mut primo = Some(ignoto);
    while !ferma.richiesto() {
        let Ok((tipo, dati)) = canale.ricevi() else {
            if primo.is_some() {
                stato.limite.fallito(da);
            }
            return;
        };
        if tipo != JSON {
            return;
        }
        if primo.take().is_some() {
            // chi arriva dal relay il posto lo prende adesso che si sa chi e'
            if !posto.riprendi() {
                return;
            }
            dispositivi::visto(&chiave, &presentazione.modello);
            // da qui ogni pezzo intero ha TEMPO_FERMO
            canale.limita(Some(TEMPO_FERMO));
        }
        // un telefono revocato nel frattempo non fa piu' niente: il canale si chiude. Lo stesso se intanto il Remoto si
        // e' spento: un canale aperto da prima non deve far passare un altro comando
        if ferma.richiesto() || dispositivi::abilitato(canale.chiave_remota()).is_none() {
            return;
        }
        let r = match serde_json::from_slice::<Richiesta>(&dati) {
            Ok(r) => r,
            Err(_) => {
                let e = Risposta::errore("comando_sconosciuto", "comando non riconosciuto");
                if super::comandi::rispondi(&mut canale, &e).is_err() {
                    return;
                }
                continue;
            }
        };
        let lunga = r.lunga();
        let volta = stato.volta.fetch_add(1, Ordering::SeqCst);
        if lunga {
            stato.attese().insert(chiave.clone(), volta);
            posto.lascia();
        }
        let ogni_revoca = crate::innesto!("remoto.revoca", Duration).unwrap_or(REVOCA);
        let revoca = Cell::new(Instant::now());
        let basta = |subito: bool| {
            if subito || revoca.get().elapsed() >= ogni_revoca {
                revoca.set(Instant::now());
                if da_esadecimale(&chiave).is_none_or(|k| dispositivi::abilitato(&k).is_none()) {
                    return true;
                }
            }
            ferma.richiesto() || (lunga && stato.attese().get(&chiave) != Some(&volta))
        };
        let c = Contesto { basta: &basta, indirizzi: &|| stato.indirizzi(), sempre: stato.sempre };
        if stato.gestore.gestisci(&d, r, &mut canale, &c).is_err() || !posto.riprendi() {
            return;
        }
    }
}

#[cfg(test)]
mod prove_limite {
    use super::*;

    #[test]
    fn chi_sbaglia_troppo_blocca_solo_se_stesso() {
        let l = Limite::default();
        let ip = |x: &str| Fonte::Ip(x.parse().unwrap());
        let relay = |x: &str| Fonte::Relay(x.into());
        for _ in 0..TROPPI_FALLITI {
            l.fallito(ip("192.0.2.7"));
            l.fallito(relay("a1"));
        }
        assert!(l.bloccato(&ip("192.0.2.7")) && !l.bloccato(&ip("192.0.2.8")));
        // dal relay si blocca chi sbaglia, non tutti quelli che passano di li'
        assert!(l.bloccato(&relay("a1")) && !l.bloccato(&relay("b2")) && !l.bloccato(&relay("")));
    }
}
