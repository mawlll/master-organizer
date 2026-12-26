// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quanto si e' giocato, per i giochi di cui il negozio non lo dice: lo scrive l'utente, e da quando lo chiede lo
//! conta il programma. Si guarda solo quali programmi sono aperti (il loro percorso, come fa Gestione attivita'):
//! il gioco non si tocca, della sua memoria non si legge niente, e niente esce dal computer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{Gioco, Negozio, Stato, Trovati, a_mano, anticheat, chiave};
use crate::base::{Errore, Esito, Ferma, nome};
use crate::{ambiente, condiviso, processo, t, tf};

/// Ogni quanto si guarda quali giochi sono aperti.
pub const OGNI: Duration = Duration::from_secs(60);
/// Ogni quanto si rilegge quali giochi ci sono.
const RILEGGI: Duration = Duration::from_secs(600);
/// Dopo quanto una ricerca che non finisce si dice.
const PAZIENZA: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Voce {
    /// scritti dall'utente, piu' quelli contati dopo
    secondi: u64,
    /// l'utente ne ha scritti: valgono anche quando il negozio comincia a contare per conto suo
    #[serde(default)]
    scritte: bool,
    /// l'ultima volta che lo si e' visto aperto (secondi Unix)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ultima: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Tempi {
    /// la scelta dell'utente; `None` = non ha detto niente, e si conta. Il «no» scritto dalla 0.28.0 puo' essere di chi
    /// non ha mai toccato la spunta: non si distingue da chi l'ha tolta, e un no si rispetta
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conta: Option<bool>,
    /// si e' visto almeno un gioco di cui il negozio non dice le ore
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    da_contare: bool,
    /// col negozio e il numero del gioco ([`di`])
    #[serde(default)]
    giochi: BTreeMap<String, Voce>,
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_tempo.json")
}

/// Un file che non si legge e' un errore: riscriverlo perderebbe le ore scritte a mano.
fn carica() -> Esito<Tempi> {
    let f = file();
    let testo = match std::fs::read_to_string(&f) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Tempi::default()),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&testo).map_err(|_| Errore::valore(tf("Il file con le ore di gioco non si legge: non lo tocco.\n{0}", &[&f.display()])))
}

fn modifica(cambia: impl FnOnce(&mut Tempi)) -> Esito<()> {
    let f = file();
    condiviso::sotto_lucchetto(&f, || {
        let mut t = carica()?;
        let prima = t.clone();
        cambia(&mut t);
        if t != prima {
            let testo = serde_json::to_string_pretty(&t).map_err(|e| Errore::valore(e.to_string()))?;
            condiviso::scrivi(&f, &testo)?;
        }
        Ok(())
    })?
}

/// Il gioco nel file: i nomi dei negozi qui non cambiano con la lingua. Quelli aggiunti a mano col loro nome: il
/// programma aggiornato puo' chiamarsi in un altro modo, e il disco cambiare lettera.
pub(super) fn di(g: &Gioco) -> String {
    let nome = anticheat::chiave(&g.nome);
    match g.negozio {
        Negozio::AMano if !nome.is_empty() => format!("AMano|{nome}"),
        _ if g.id.is_empty() => format!("{:?}|{}", g.negozio, g.nome),
        _ => format!("{:?}|{}", g.negozio, g.id),
    }
}

impl Gioco {
    /// I minuti da mostrare: quelli del negozio, o i nostri se sono di piu'.
    pub fn giocati(&self) -> Option<u64> {
        self.minuti.max(self.minuti_miei)
    }

    /// Il tempo mostrato lo ha scritto l'utente, o lo ha contato il programma.
    pub fn tempo_mio(&self) -> bool {
        self.minuti_miei.is_some_and(|m| m > self.minuti.unwrap_or(0))
    }

    /// Il negozio non dice quanto ci si e' giocato: lo si puo' scrivere, e contare.
    pub fn senza_tempo(&self) -> bool {
        self.minuti.unwrap_or(0) == 0 || self.tempo_mio()
    }
}

/// Mette su ogni gioco il tempo scritto o contato qui.
pub fn riporta(giochi: &mut [Gioco]) -> Esito<()> {
    let t = carica()?;
    for g in giochi {
        let voce = t.giochi.get(&di(g));
        // solo contati: appena li dice il negozio valgono i suoi, e non si conta piu'
        let valgono = |v: &&Voce| v.scritte || g.minuti.unwrap_or(0) == 0;
        g.minuti_miei = voce.filter(valgono).map(|v| v.secondi / 60).filter(|m| *m > 0);
        g.ultima = g.ultima.max(voce.and_then(|v| v.ultima));
    }
    Ok(())
}

pub(super) fn trova(out: &mut Trovati) {
    out.ore = riporta(&mut out.giochi).err().map(|e| e.to_string());
}

/// Scrive quanto si e' giocato finora; con 0 si torna a non saperlo. Quello che si conta dopo si aggiunge, e anche
/// quello contato da quando si e' letto `g`.
pub fn scrivi(g: &Gioco, minuti: u64) -> Esito<()> {
    modifica(|t| {
        let v = t.giochi.entry(di(g)).or_default();
        let dopo = v.secondi.saturating_sub(g.minuti_miei.unwrap_or(0).saturating_mul(60));
        (v.secondi, v.scritte) = if minuti == 0 { (0, false) } else { (minuti.saturating_mul(60).saturating_add(dopo), true) };
        // l'ultima volta puo' saperla solo questo file
        if v.secondi == 0 && v.ultima.is_none() {
            t.giochi.remove(&di(g));
        }
    })
}

/// La scelta dell'utente; `None` = non ha detto niente, e si conta. Un file che non si legge non vuol dire di no.
pub fn scelta() -> Esito<Option<bool>> {
    Ok(carica()?.conta)
}

pub fn conta(si: bool) -> Esito<()> {
    modifica(|t| t.conta = Some(si))
}

/// Per contare conviene restare accanto all'orologio: lo ha chiesto l'utente, o c'e' almeno un gioco da contare. A
/// chi non ha giochi la finestra si chiude e basta.
fn conviene_restare() -> bool {
    carica().is_ok_and(|t| t.conta.unwrap_or(t.da_contare))
}

/// Un gioco da riconoscere fra i programmi aperti. I percorsi sono quelli di [`chiave`].
pub(super) struct Cercato {
    pub(super) di: String,
    /// il nome, come lo scrive [`anticheat::chiave`]
    nome: String,
    /// solo se dentro c'e' lui e basta
    cartella: Vec<PathBuf>,
    programma: Vec<PathBuf>,
    /// il tempo di questo non lo dice il negozio
    conta: bool,
}

/// Un posto come lo dicono i programmi aperti: su Linux anche come lo chiama Wine da dentro il suo disco `C:`.
fn posti(p: &Path) -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from(chiave(p))];
    if !cfg!(windows)
        && let Some((_, dentro)) = p.to_string_lossy().split_once("/drive_c/")
    {
        v.push(format!("c:/{}", dentro.to_lowercase()).into());
    }
    v
}

pub(super) fn cercati(giochi: &[Gioco]) -> Vec<Cercato> {
    let cercato = |g: &Gioco| {
        let nome = anticheat::chiave(&g.nome);
        // se il programma scelto e' un lanciatore e il gioco vero sta nella sua cartella, vale quello
        let altro = |p: &Path| !accompagna(p, &nome) && a_mano::parte(p);
        let suo = |p: &&Path| g.mista || !accompagna(p, &nome) || a_mano::programma_di(&g.cartella, &altro, &Ferma::nuovo()).is_none();
        Cercato {
            di: di(g),
            cartella: if g.mista { Vec::new() } else { posti(&g.cartella) },
            programma: g.programma.as_deref().filter(suo).map(posti).unwrap_or_default(),
            conta: g.senza_tempo(),
            nome,
        }
    };
    let mut v: Vec<Cercato> = giochi.iter().filter(|g| !matches!(g.stato, Stato::Manca | Stato::SenzaProgramma)).map(cercato).collect();
    // il programma ha cambiato nome: la cartella e' ancora sua, se non l'ha presa un altro
    for g in giochi.iter().filter(|g| g.stato == Stato::SenzaProgramma && !g.mista) {
        let c = cercato(g);
        if !v.iter().any(|x| x.cartella == c.cartella) {
            v.push(c);
        }
    }
    v
}

/// Lanciatori, aggiornamenti e rapporti d'errore: aperti loro non si sta ancora giocando.
pub(super) fn accompagna(programma: &Path, gioco: &str) -> bool {
    let n = nome(programma).to_lowercase();
    // il programma di League of Legends sta nella cartella del gioco e resta aperto fra una partita e l'altra
    a_mano::di_servizio(&n, gioco) || (n.contains("launcher") && !gioco.contains("launcher")) || n.starts_with("leagueclient")
}

/// Di quale gioco e' questo programma aperto.
pub(super) fn di_chi<'a>(cercati: &'a [Cercato], p: &Path) -> Option<&'a Cercato> {
    cercati.iter().find(|c| c.programma.iter().any(|x| x == p)).or_else(|| {
        let profonda = |c: &Cercato| c.cartella.iter().find(|d| p.starts_with(d)).map(|d| d.components().count());
        let massima = cercati.iter().filter_map(profonda).max()?;
        let mut suoi = cercati.iter().filter(|c| profonda(c) == Some(massima));
        // due giochi nella stessa cartella: non si sa quale dei due
        let uno = suoi.next().filter(|_| suoi.next().is_none())?;
        (!accompagna(p, &uno.nome)).then_some(uno)
    })
}

/// Di quali giochi c'e' un programma aperto.
fn aperti(cercati: &[Cercato], programmi: &BTreeSet<PathBuf>) -> BTreeSet<String> {
    programmi.iter().filter_map(|p| di_chi(cercati, p)).filter(|c| c.conta).map(|c| c.di.clone()).collect()
}

/// Su Steam ci sono anche programmi che restano aperti tutto il giorno: sfondi animati, suoni, finestre senza bordo.
pub(super) const SOTTOFONDO: [&str; 3] = ["431960", "629520", "388080"];

/// Il gioco aperto, uno qualunque.
pub(super) fn si_gioca(giochi: &[Gioco]) -> Option<String> {
    let veri: Vec<Gioco> = giochi.iter().filter(|g| g.negozio != Negozio::Steam || !SOTTOFONDO.contains(&g.id.as_str())).cloned().collect();
    let mut tutti = cercati(&veri);
    tutti.iter_mut().for_each(|c| c.conta = true);
    let quale = aperti(&tutti, &programmi()).into_iter().next()?;
    Some(veri.iter().find(|g| di(g) == quale).map(|g| g.nome.clone()).unwrap_or(quale))
}

/// Aggiunge il tempo passato. Mai piu' di quello che c'e' dall'ultima volta: con due copie del programma
/// aperte lo stesso minuto si conta una volta sola.
fn segna(quali: &BTreeMap<String, u64>, ora: i64) -> Esito<()> {
    modifica(|t| {
        for (k, secondi) in quali.iter().filter(|_| t.conta != Some(false)) {
            let v = t.giochi.entry(k.clone()).or_default();
            let dall_ultima = v.ultima.and_then(|u| u64::try_from(ora - u).ok());
            v.secondi = v.secondi.saturating_add(dall_ultima.map_or(*secondi, |d| d.min(*secondi)));
            v.ultima = Some(ora);
        }
    })
}

/// I programmi aperti (finti nei collaudi).
pub type ApertiFinti = Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

/// Uno per ogni programma aperto: lo stesso percorso puo' esserci piu' volte.
pub(super) fn percorsi_aperti() -> Vec<PathBuf> {
    crate::innesto!("giochi.aperti", ApertiFinti).map_or_else(processo::aperti, |finti| finti())
}

fn programmi() -> BTreeSet<PathBuf> {
    let tutti: BTreeSet<PathBuf> = percorsi_aperti().into_iter().collect();
    tutti.iter().map(|p| chiave(p).into()).collect()
}

#[derive(Default)]
struct Notizie {
    /// quante volte ha scritto
    scritture: AtomicU64,
    /// i giochi sono cambiati: si rilegge l'elenco al prossimo giro
    rileggi: AtomicBool,
    /// [`conviene_restare`]
    resta: AtomicBool,
    /// perche' adesso non riesce a contare
    problema: Mutex<Option<String>>,
}

/// Conta finche' esiste.
pub struct Contatore {
    basta: Option<Sender<()>>,
    filo: Option<std::thread::JoinHandle<()>>,
    notizie: Arc<Notizie>,
}

impl Contatore {
    pub fn parti() -> Esito<Self> {
        let ogni = crate::innesto!("giochi.ogni", Duration).unwrap_or(OGNI);
        let (basta, ascolta) = channel();
        let notizie = Arc::<Notizie>::default();
        notizie.resta.store(conviene_restare(), Ordering::SeqCst);
        let n = notizie.clone();
        let filo = std::thread::Builder::new().name("ore di gioco".into()).spawn(move || gira(&ascolta, ogni, &n))?;
        Ok(Contatore { basta: Some(basta), filo: Some(filo), notizie })
    }

    /// Cambia ogni volta che c'e' del tempo nuovo.
    pub fn scritture(&self) -> u64 {
        self.notizie.scritture.load(Ordering::SeqCst)
    }

    /// Un gioco aggiunto, tolto o installato adesso si conta subito.
    pub fn rileggi(&self) {
        self.notizie.rileggi.store(true, Ordering::SeqCst);
    }

    /// Chiusa la finestra, il programma resta aperto per contare.
    pub fn resta(&self) -> bool {
        self.notizie.resta.load(Ordering::SeqCst)
    }

    pub fn problema(&self) -> Option<String> {
        self.notizie.problema.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Contatore {
    fn drop(&mut self) {
        self.basta = None;
        // nella finestra non si aspetta: puo' star leggendo un disco di rete che non risponde
        if cfg!(any(test, feature = "prova"))
            && let Some(f) = self.filo.take()
        {
            let _ = f.join();
        }
    }
}

/// La ricerca dei giochi, in un filo suo: un disco di rete che non risponde non deve fermare il conto.
struct Ricerca {
    da: Instant,
    /// i giochi, e se i negozi si sono letti tutti
    arriva: Receiver<(Vec<Cercato>, bool)>,
    filo: std::thread::JoinHandle<()>,
}

impl Ricerca {
    fn parti() -> Option<Self> {
        let (manda, arriva) = channel();
        let cerca = move || {
            let v = super::trova();
            let interi = v.scollegate.is_empty() && v.non_letti.is_empty() && !v.giochi.iter().any(|g| g.stato == Stato::Manca);
            let _ = manda.send((cercati(&v.giochi), interi)); // nessuno ascolta piu': il conto e' finito
        };
        let filo = std::thread::Builder::new().name("ore di gioco: ricerca".into()).spawn(cerca).ok()?;
        Some(Ricerca { da: Instant::now(), arriva, filo })
    }
}

fn gira(basta: &Receiver<()>, ogni: Duration, notizie: &Notizie) {
    let mut elenco: Vec<Cercato> = Vec::new();
    let mut letto = Instant::now();
    let mut ricerca = Ricerca::parti();
    // quello che non si e' ancora riusciti a scrivere
    let mut sospesi: BTreeMap<String, u64> = BTreeMap::new();
    let mut prima = Instant::now();
    while basta.recv_timeout(ogni) == Err(RecvTimeoutError::Timeout) {
        let passato = prima.elapsed();
        prima = Instant::now();
        // il computer era sospeso: quel tempo non e' di gioco
        let secondi = if passato > ogni * 2 { ogni } else { passato }.as_secs();
        if let Some(r) = ricerca.take() {
            match r.arriva.try_recv() {
                Ok((nuovo, interi)) => {
                    (elenco, letto) = (nuovo, Instant::now());
                    // si scrive: all'accensione del computer si decide prima di aver cercato i giochi
                    let ci_sono = elenco.iter().any(|c| c.conta);
                    if (ci_sono || interi) && modifica(|t| t.da_contare = ci_sono).is_ok() {
                        notizie.resta.store(conviene_restare(), Ordering::SeqCst);
                    }
                }
                Err(TryRecvError::Empty) => ricerca = Some(r),
                Err(TryRecvError::Disconnected) => letto = Instant::now(),
            }
        }
        for k in aperti(&elenco, &programmi()) {
            *sospesi.entry(k).or_default() += secondi;
        }
        let mut problema = ricerca.as_ref().filter(|r| r.da.elapsed() > PAZIENZA).map(|_| {
            t("Sto ancora cercando i giochi, forse un disco non risponde: intanto conto solo quelli che conoscevo già.")
        });
        if !sospesi.is_empty() {
            match segna(&sospesi, chrono::Utc::now().timestamp()) {
                Ok(()) => {
                    sospesi.clear();
                    notizie.scritture.fetch_add(1, Ordering::SeqCst);
                }
                Err(e) => problema = Some(e.to_string()),
            }
        }
        *notizie.problema.lock().unwrap_or_else(PoisonError::into_inner) = problema;
        if ricerca.is_none() && (notizie.rileggi.swap(false, Ordering::SeqCst) || letto.elapsed() >= RILEGGI) {
            ricerca = Ricerca::parti();
        }
    }
    if cfg!(any(test, feature = "prova"))
        && let Some(r) = ricerca
    {
        let _ = r.filo.join();
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::giochi::Negozio;
    use crate::prova::Prova;

    fn gioco(p: &Prova, nome: &str, negozio: Negozio, minuti: Option<u64>) -> Gioco {
        let cartella = p.d.join(nome);
        std::fs::create_dir_all(&cartella).unwrap();
        Gioco { nome: nome.into(), negozio, id: format!("id{nome}"), cartella, minuti, ..Default::default() }
    }

    fn visti(giochi: &[Gioco], programmi: &[PathBuf]) -> Vec<String> {
        let programmi = programmi.iter().map(|p| chiave(p).into()).collect();
        aperti(&cercati(giochi), &programmi).into_iter().collect()
    }

    #[test]
    fn le_ore_scritte_restano_e_quelle_contate_si_aggiungono() {
        let p = Prova::nuova();
        let mut g = [gioco(&p, "A", Negozio::Battlenet, None), gioco(&p, "B", Negozio::Steam, Some(30))];
        assert!(g[0].senza_tempo() && !g[1].senza_tempo());
        scrivi(&g[0], 600).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!((g[0].giocati(), g[0].tempo_mio(), g[1].giocati(), g[1].tempo_mio()), (Some(600), true, Some(30), false));
        let quali = BTreeMap::from([(di(&g[0]), 60)]);
        segna(&quali, 100).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!((g[0].giocati(), scelta().unwrap()), (Some(601), None), "si conta anche senza averlo chiesto");
        scrivi(&g[0], 600).unwrap();
        conta(false).unwrap();
        segna(&quali, 1_000).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!(g[0].giocati(), Some(600), "chi lo ha spento non e' contato");
        conta(true).unwrap();
        segna(&quali, 1_000).unwrap();
        // un'altra copia del programma, dieci secondi dopo; poi l'orologio torna indietro
        segna(&quali, 1_010).unwrap();
        segna(&quali, 1_060).unwrap();
        segna(&quali, 500).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!((g[0].giocati(), g[0].ultima), (Some(603), Some(500)), "60 + 10 + 50 + 60 secondi");
        // il negozio adesso ne sa di piu': vale lui
        g[0].minuti = Some(9_000);
        assert!(g[0].giocati() == Some(9_000) && !g[0].senza_tempo());
        g[0].minuti = None;
        scrivi(&g[0], 0).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!((g[0].giocati(), g[0].ultima), (None, Some(500)), "l'ultima volta resta");
        assert_eq!(scelta().unwrap(), Some(true), "togliere le ore di un gioco non spegne il conto");
    }

    #[test]
    fn quello_contato_mentre_si_scrive_non_si_perde() {
        let p = Prova::nuova();
        let mut g = [gioco(&p, "A", Negozio::Epic, None)];
        conta(true).unwrap();
        scrivi(&g[0], 750).unwrap();
        riporta(&mut g).unwrap();
        // il modulo e' aperto con 12 h 30 min, e intanto si gioca tre ore
        segna(&BTreeMap::from([(di(&g[0]), 3 * 3_600)]), 1_000).unwrap();
        scrivi(&g[0], 750).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!(g[0].giocati(), Some(930));
        scrivi(&g[0], 10).unwrap();
        riporta(&mut g).unwrap();
        assert_eq!(g[0].giocati(), Some(10));
    }

    #[test]
    fn appena_conta_il_negozio_si_smette() {
        let p = Prova::nuova();
        let mut g = [gioco(&p, "A", Negozio::Steam, Some(0)), gioco(&p, "B", Negozio::Steam, Some(0))];
        conta(true).unwrap();
        scrivi(&g[1], 300).unwrap();
        segna(&BTreeMap::from([(di(&g[0]), 61 * 60), (di(&g[1]), 60)]), 1_000).unwrap();
        riporta(&mut g).unwrap();
        assert!(g[0].giocati() == Some(61) && g[0].senza_tempo());
        // Steam ne ha contati sessanta: valgono i suoi, ma quelli scritti dall'utente restano
        (g[0].minuti, g[1].minuti) = (Some(60), Some(60));
        riporta(&mut g).unwrap();
        assert_eq!((g[0].giocati(), g[0].tempo_mio(), g[0].senza_tempo()), (Some(60), false, false));
        assert_eq!((g[1].giocati(), g[1].tempo_mio()), (Some(301), true));
    }

    /// Aggiornato, il programma si chiama in un altro modo: le ore restano, e si conta ancora dalla cartella.
    #[test]
    fn il_programma_cambia_nome_e_le_ore_restano() {
        let p = Prova::nuova();
        let vecchio = Gioco { id: "D:/Perla/perla_1.exe".into(), stato: Stato::SenzaProgramma, ..gioco(&p, "Perla", Negozio::AMano, None) };
        scrivi(&vecchio, 120).unwrap();
        let exe = p.file("Perla/perla_2.exe", "x");
        assert_eq!(visti(std::slice::from_ref(&vecchio), std::slice::from_ref(&exe)), ["AMano|perla"]);
        let nuovo = Gioco { id: "E:/Perla/perla_2.exe".into(), stato: Stato::Pronto, programma: Some(exe.clone()), ..vecchio.clone() };
        let mut tutti = [vecchio, nuovo];
        assert_eq!(visti(&tutti, &[exe]), ["AMano|perla"]);
        assert_eq!(visti(&tutti, &[p.file("Perla/bin/altro.exe", "x")]), ["AMano|perla"], "la voce vecchia non la rende dubbia");
        riporta(&mut tutti).unwrap();
        assert_eq!(tutti[1].giocati(), Some(120));
    }

    #[test]
    fn un_file_rovinato_non_si_riscrive() {
        let p = Prova::nuova();
        std::fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        std::fs::write(file(), "{ rotto").unwrap();
        let g = gioco(&p, "A", Negozio::Epic, None);
        assert!(scrivi(&g, 5).is_err() && conta(true).is_err() && scelta().is_err() && !conviene_restare());
        assert_eq!(std::fs::read_to_string(file()).unwrap(), "{ rotto");
        let mut out = Trovati { giochi: vec![g], ..Default::default() };
        trova(&mut out);
        assert!(out.ore.is_some() && out.non_letti.is_empty() && out.giochi[0].giocati().is_none());
    }

    #[test]
    fn si_riconosce_il_gioco_dai_programmi_aperti() {
        let p = Prova::nuova();
        let mut mano = gioco(&p, "Sciolto", Negozio::AMano, None);
        let suo = p.file("Sciolto/Gioco Launcher.exe", "x");
        (mano.mista, mano.programma) = (true, Some(suo.clone()));
        let dentro = Gioco { cartella: p.d.join("Grande/Piccolo"), ..gioco(&p, "Piccolo", Negozio::Gog, None) };
        let gemelli = ["Uno", "Due"].map(|n| Gioco { cartella: p.d.join("Insieme"), ..gioco(&p, n, Negozio::Steam, None) });
        let mut tutti = vec![mano, dentro, gioco(&p, "Grande", Negozio::Battlenet, None), gioco(&p, "Contato", Negozio::Steam, Some(5))];
        tutti.extend(gemelli);
        let apre = |x: &str| visti(&tutti, &[p.file(x, "x")]);
        assert_eq!(apre("Grande/Grande.exe"), ["Battlenet|idGrande"]);
        assert_eq!(apre("Grande/Piccolo/bin/p.exe"), ["Gog|idPiccolo"], "vale la cartella piu' interna");
        // non e' ancora il gioco, e non lo e' un programma qualunque in una cartella con di tutto
        for x in ["Grande/Grande Launcher.exe", "Grande/CrashReporter.exe", "Sciolto/altro.exe", "Fuori/x.exe", "Grandee/x.exe"] {
            assert!(apre(x).is_empty(), "{x}");
        }
        assert!(apre("Contato/c.exe").is_empty(), "lo conta gia' Steam");
        assert!(apre("Insieme/hl.exe").is_empty(), "due giochi nella stessa cartella");
        assert_eq!(visti(&tutti, &[suo]), ["AMano|sciolto"], "il programma scelto dall'utente vale comunque si chiami");
    }

    /// Un lanciatore messo da «Cerca in una cartella»: se il gioco vero e' li' accanto, da solo non conta.
    #[test]
    fn il_lanciatore_non_e_il_gioco() {
        let p = Prova::nuova();
        let lancia = p.file("Foo/FooLauncher.exe", "MZ");
        let g = [Gioco { programma: Some(lancia.clone()), ..gioco(&p, "Foo", Negozio::AMano, None) }];
        assert_eq!(visti(&g, std::slice::from_ref(&lancia)), ["AMano|foo"], "c'e' solo lui: e' il gioco");
        p.sistema(ambiente::Sistema::Windows);
        let vero = p.file("Foo/bin64/foo64.exe", "MZ");
        assert!(visti(&g, &[lancia]).is_empty());
        assert_eq!(visti(&g, &[vero]), ["AMano|foo"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn dentro_il_disco_c_di_wine() {
        let p = Prova::nuova();
        let g = [Gioco { cartella: p.d.join("pfx/drive_c/Games/Foo"), ..gioco(&p, "Foo", Negozio::AMano, None) }];
        assert_eq!(visti(&g, &["c:/games/foo/foo.exe".into()]), ["AMano|foo"]);
        assert!(visti(&g, &["c:/games/bar/foo.exe".into()]).is_empty());
    }

    /// Un programma vero, copiato in una cartella e aperto da li'.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn un_programma_vero_si_riconosce_dalla_sua_cartella() {
        let p = Prova::nuova();
        let g = gioco(&p, "Vero", Negozio::Epic, None);
        // aspettano finche' qualcuno scrive o chiude
        let (da, nome, argomenti) = if cfg!(windows) {
            (PathBuf::from(r"C:\Windows\System32\cmd.exe"), "vero.exe", vec!["/d", "/c", "set /p x="])
        } else {
            (std::fs::canonicalize("/bin/sh").unwrap(), "vero", vec!["-c", "read x"])
        };
        let exe = g.cartella.join(nome);
        std::fs::copy(da, &exe).unwrap();
        let chiuso = std::process::Stdio::null;
        let mut aperto = std::process::Command::new(&exe).args(argomenti).stdin(std::process::Stdio::piped()).stdout(chiuso()).spawn().unwrap();
        let inizio = Instant::now();
        let tutti = programmi();
        println!("{} programmi guardati in {:?}", tutti.len(), inizio.elapsed());
        let visti = aperti(&cercati(std::slice::from_ref(&g)), &tutti);
        aperto.kill().unwrap();
        aperto.wait().unwrap();
        assert_eq!(visti, BTreeSet::from([di(&g)]));
        assert!(aperti(&cercati(&[g]), &programmi()).is_empty());
    }

    #[test]
    fn il_contatore_conta_finche_c_e() {
        let p = Prova::nuova();
        p.casa(&p.d.join("casa"));
        let exe = p.file("Mio/mio.exe", "x");
        a_mano::aggiungi(vec![a_mano::AMano { nome: "Mio".into(), cartella: p.d.join("Mio"), programma: exe.clone(), sua: true, ultima: None }]).unwrap();
        let finti: ApertiFinti = Arc::new(move || vec![exe.clone()]);
        p.innesta("giochi.aperti", finti);
        p.innesta("giochi.ogni", Duration::from_millis(1_050));
        conta(true).unwrap();
        let c = Contatore::parti().unwrap();
        let limite = Instant::now() + Duration::from_secs(30);
        while c.scritture() < 2 && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(c.scritture() >= 2 && c.problema().is_none(), "{:?}", c.problema());
        drop(c);
        let t = carica().unwrap();
        let v = t.giochi.values().next().unwrap();
        assert!(t.giochi.len() == 1 && (1..=30).contains(&v.secondi) && v.ultima.is_some(), "{t:?}");
    }
}
