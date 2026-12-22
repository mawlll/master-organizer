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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::base::{Errore, Esito, Ferma};

use super::canale::{self, Flusso, JSON};
use super::chiavi::Chiavi;
use super::dispositivi::{self, Dispositivo};
use super::protocollo::{Richiesta, Risposta};
use super::{da_esadecimale, in_esadecimale, invito};

/// Collegamenti contemporanei al massimo.
pub const COLLEGAMENTI: usize = 4;
/// Quanto tempo ha chi chiama per stringere la mano.
const TEMPO_MANO: Duration = Duration::from_secs(5);
/// Quanto tempo si aspetta un comando prima di chiudere (il telefono manda un Ping ogni tanto).
const TEMPO_FERMO: Duration = Duration::from_secs(120);
/// Tentativi falliti in un minuto prima di smettere di rispondere.
const TROPPI_FALLITI: usize = 8;
const FINESTRA: Duration = Duration::from_secs(60);

/// Chi esegue i comandi.
pub trait Gestore: Send + Sync {
    /// Esegue un comando e scrive la risposta (o le risposte) sul flusso.
    fn gestisci(&self, d: &Dispositivo, r: Richiesta, f: &mut dyn Flusso) -> io::Result<()>;
}

/// Da dove arriva un collegamento: un indirizzo della rete locale o di Tailscale, oppure il relay
/// (che li mescola tutti: un conto a parte, cosi' chi sbaglia dal relay non blocca la rete di casa).
type Fonte = Option<IpAddr>;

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

    fn bloccato(&self, da: Fonte) -> bool {
        let mut m = self.falliti.lock().unwrap_or_else(|e| e.into_inner());
        let Some(v) = m.get_mut(&da) else { return false };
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
}

/// Collegamenti in attesa tenuti aperti sul relay.
const ATTESE_RELAY: usize = 2;

/// Il servizio in ascolto. Si ferma con [`Servizio::ferma`], quando scade o quando si lascia cadere.
pub struct Servizio {
    indirizzi: Vec<SocketAddr>,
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
        if o.ascolto.is_empty() && o.relay.is_none() {
            return Err(Errore::valore(crate::lingua::t("Nessuna rete su cui ascoltare: collega il PC alla rete di casa o a Tailscale, oppure indica un relay.")));
        }
        // mai su tutti gli indirizzi: solo quelli scelti
        if o.ascolto.iter().any(|a| a.ip().is_unspecified()) {
            return Err(Errore::valore("indirizzo di ascolto non ammesso"));
        }
        let mut ascolti = Vec::new();
        for a in &o.ascolto {
            let l = TcpListener::bind(a)?;
            l.set_nonblocking(true)?;
            ascolti.push(l);
        }
        let indirizzi = ascolti.iter().filter_map(|l| l.local_addr().ok()).collect();
        let ferma = Ferma::nuovo();
        let stato = Arc::new(Stato { chiavi, gestore, limite: Limite::default(), attivi: AtomicUsize::new(0) });
        let mut fili = Vec::new();
        let scade = o.scade.map(|d| Instant::now() + d);
        if !ascolti.is_empty() {
            let (st, f) = (Arc::clone(&stato), ferma.clone());
            fili.push(
                thread::Builder::new()
                    .name("remoto-ascolto".into())
                    .spawn(move || ascolta(&ascolti, &st, &f, scade))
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
        Ok(Servizio { indirizzi, ferma, fili })
    }

    /// Il primo indirizzo locale (i collaudi ascoltano su uno solo).
    pub fn indirizzo(&self) -> SocketAddr {
        self.indirizzi.first().copied().unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    pub fn indirizzi(&self) -> &[SocketAddr] {
        &self.indirizzi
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

fn scaduto(scade: Option<Instant>, ferma: &Ferma) -> bool {
    if scade.is_some_and(|s| Instant::now() >= s) {
        ferma.ferma();
    }
    ferma.richiesto()
}

/// Fa partire un collegamento in un filo suo, se c'e' posto.
fn affida(s: TcpStream, da: Fonte, stato: &Arc<Stato>, ferma: &Ferma) {
    // spento, bloccato, o i posti sono finiti: chiusura muta
    if ferma.richiesto() || stato.limite.bloccato(da) {
        return;
    }
    // posto preso in un colpo solo: l'ascolto e i fili del relay non lo prendono in due
    if !super::prendi_posto(&stato.attivi, COLLEGAMENTI) {
        return;
    }
    let st = Arc::clone(stato);
    let fr = ferma.clone();
    let avviato = thread::Builder::new().name("remoto-collegamento".into()).spawn(move || {
        servi(s, da, &st, &fr);
        st.attivi.fetch_sub(1, Ordering::SeqCst);
    });
    if avviato.is_err() {
        stato.attivi.fetch_sub(1, Ordering::SeqCst);
    }
}

fn ascolta(ascolti: &[TcpListener], stato: &Arc<Stato>, ferma: &Ferma, scade: Option<Instant>) {
    while !scaduto(scade, ferma) {
        let mut qualcuno = false;
        for a in ascolti {
            match a.accept() {
                Ok((s, chi)) => {
                    qualcuno = true;
                    affida(s, Some(chi.ip()), stato, ferma);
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
        match super::relay::attendi(relay, &stato.chiavi.pubblica, ferma) {
            Ok(Some(s)) => {
                pausa = Duration::from_secs(5);
                affida(s, None, stato, ferma);
            }
            // il relay ha chiuso o ha risposto una riga strana: stessa pausa crescente, mai un giro a vuoto
            Ok(None) | Err(_) => {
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
fn servi(s: TcpStream, da: Fonte, stato: &Stato, ferma: &Ferma) {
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
    let mut primo = true;
    while !ferma.richiesto() {
        let Ok((tipo, dati)) = canale.ricevi() else {
            if primo {
                stato.limite.fallito(da);
            }
            return;
        };
        if tipo != JSON {
            return;
        }
        if primo {
            primo = false;
            dispositivi::visto(&chiave, &presentazione.modello);
            // da qui ogni pezzo intero ha TEMPO_FERMO
            canale.limita(Some(TEMPO_FERMO));
        }
        // un telefono revocato nel frattempo non fa piu' niente: il canale si chiude
        if dispositivi::abilitato(canale.chiave_remota()).is_none() {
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
        if stato.gestore.gestisci(&d, r, &mut canale).is_err() {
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
        let cattivo: Fonte = Some("192.0.2.7".parse().unwrap());
        let buono: Fonte = Some("192.0.2.8".parse().unwrap());
        for _ in 0..TROPPI_FALLITI {
            l.fallito(cattivo);
        }
        assert!(l.bloccato(cattivo));
        assert!(!l.bloccato(buono));
        // il relay ha un conto suo
        assert!(!l.bloccato(None));
    }
}
