// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quale gioco e' aperto adesso, per chi lo vuole sapere subito: il telefono abbinato.
//!
//! Il conteggio delle ore ([`super::tempo`]) guarda una volta al minuto e solo i giochi di cui il negozio non le dice;
//! qui contano tutti. Si guarda solo mentre qualcuno lo chiede: niente fili che girano per conto loro. Come la', si
//! legge solo il percorso dei programmi aperti: il gioco non si tocca. Un'eccezione: i giochi di Riot protetti da
//! Vanguard, di cui senza essere amministratore il percorso non si legge; di quelli vale il nome esatto del programma,
//! e solo se il gioco e' fra gli installati.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::tempo::{Cercato, SOTTOFONDO, cercati, di, di_chi, percorsi_aperti};
use super::{Gioco, Negozio, Stato, chiave};
use crate::processo;

/// Ogni quanto si guardano i programmi aperti.
const OGNI: Duration = Duration::from_secs(10);
/// Un cambiamento vale quando lo si vede due volte di fila: un programma che si apre e si chiude non e' un gioco partito.
const CONFERMA: Duration = Duration::from_secs(3);
/// Ogni quanto si rilegge quali giochi ci sono.
const RILEGGI: Duration = Duration::from_secs(600);
/// Dopo una pausa cosi' (nessuno chiedeva) un gioco ancora aperto puo' essere stato chiuso e riaperto.
const PAUSA: Duration = Duration::from_secs(60);
/// Due inizi piu' lontani di cosi' sono due partenze: il sistema conta i secondi interi.
const STESSO: Duration = Duration::from_secs(5);

/// Il prodotto di Riot (la sua cartella in `Metadata`, ramo «live») e il programma del gioco vero.
const DI_RIOT: [(&str, &str); 4] = [
    ("league_of_legends.live", "League of Legends.exe"),
    ("valorant.live", "VALORANT-Win64-Shipping.exe"),
    ("bacon.live", "LoR.exe"),
    ("lion.live", "Lion-Win64-Shipping.exe"),
];

/// Il client di League, che resta aperto anche fuori dalle partite.
const CLIENT_DI_LEAGUE: [&str; 2] = ["LeagueClient.exe", "LeagueClientUx.exe"];

/// I programmi aperti per nome (finti nei collaudi): nome, e se il percorso si legge.
pub type NomiFinti = std::sync::Arc<dyn Fn() -> Vec<(String, bool)> + Send + Sync>;

fn per_nome(nomi: &[&str]) -> Vec<(String, bool)> {
    let suoi = |n: &(String, bool)| nomi.iter().any(|x| x.eq_ignore_ascii_case(&n.0));
    crate::innesto!("giochi.nomi", NomiFinti).map_or_else(|| processo::per_nome(nomi), |f| f().into_iter().filter(suoi).collect())
}

/// League of Legends e' installato e il suo client e' aperto: campioni e build si guardano anche prima di giocare.
pub fn client_di_league() -> bool {
    let installato = GUARDIA.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|g| g.riot(DI_RIOT[0].0).is_some());
    installato && !per_nome(&CLIENT_DI_LEAGUE).is_empty()
}

/// Il gioco aperto; con piu' di uno, l'ultimo partito.
#[derive(Debug, Clone)]
pub struct InCorso {
    pub gioco: Gioco,
    pub da: Duration,
}

type Letti = (Vec<Gioco>, Vec<Cercato>);

#[derive(Default)]
struct Guardia {
    letti: Letti,
    letto: Option<Instant>,
    ricerca: Option<Receiver<Letti>>,
    /// il percorso di ogni programma aperto come lo scrive [`chiave`]: chiederlo al disco ogni volta costa piu' di tutto
    chiavi: HashMap<PathBuf, PathBuf>,
    guardato: Option<Instant>,
    /// visti una volta, da confermare
    forse: Option<BTreeSet<String>>,
    /// i giochi aperti, e da quando: con l'ora del sistema, che va avanti anche mentre il PC e' sospeso
    aperti: BTreeMap<String, SystemTime>,
    /// cambia col gioco: chi aspetta confronta questo numero
    volta: u64,
    /// diverso a ogni avvio del programma: un numero di prima non puo' sembrare quello di adesso
    avvio: String,
}

static GUARDIA: Mutex<Option<Guardia>> = Mutex::new(None);

fn ogni() -> Duration {
    crate::innesto!("giochi.adesso", Duration).unwrap_or(OGNI)
}

/// Il gioco aperto adesso, e un segno che cambia quando cambia lui.
pub fn guarda() -> (String, Option<InCorso>) {
    let mut g = GUARDIA.lock().unwrap_or_else(PoisonError::into_inner);
    let g = g.get_or_insert_with(Guardia::nuova);
    // prima della rilettura, che azzera `guardato` senza che nessuno abbia smesso di chiedere
    let dopo_una_pausa = g.guardato.is_some_and(|x| x.elapsed() > PAUSA);
    g.leggi_i_giochi();
    let pausa = if g.forse.is_some() { ogni().min(CONFERMA) } else { ogni() };
    if g.guardato.is_none_or(|x| x.elapsed() >= pausa) {
        g.guardato = Some(Instant::now());
        g.giro(dopo_una_pausa);
    }
    (format!("{}-{}", g.avvio, g.volta), g.adesso())
}

/// Dimentica tutto (collaudi: ogni prova ha i suoi giochi).
#[cfg(any(test, feature = "prova"))]
pub fn azzera() {
    let g = GUARDIA.lock().unwrap_or_else(PoisonError::into_inner).take();
    // la ricerca in corso legge la cartella dei dati: finita la prova sarebbe quella vera
    if let Some(r) = g.and_then(|g| g.ricerca) {
        let _ = r.recv_timeout(Duration::from_secs(20));
    }
}

/// Da quando e' aperto il primo di questi programmi, come lo dice il sistema: il telefono puo' averlo chiesto molto dopo.
fn da_quando(programmi: &[PathBuf]) -> Option<SystemTime> {
    let da = crate::innesto!("giochi.da", Duration).or_else(|| processo::acceso_da(programmi))?;
    SystemTime::now().checked_sub(da)
}

impl Guardia {
    fn nuova() -> Self {
        let dal_1970 = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        Guardia { avvio: format!("{:x}", dal_1970.as_nanos()), ..Default::default() }
    }

    /// In un filo suo: un disco di rete che non risponde non deve fermare chi aspetta.
    fn leggi_i_giochi(&mut self) {
        if let Some(r) = &self.ricerca {
            match r.try_recv() {
                Ok(letti) => {
                    self.letti = letti;
                    // si guarda subito, coi giochi nuovi
                    (self.letto, self.ricerca, self.guardato) = (Some(Instant::now()), None, None);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => (self.letto, self.ricerca) = (Some(Instant::now()), None),
            }
        }
        if self.letto.is_some_and(|x| x.elapsed() < RILEGGI) {
            return;
        }
        let (manda, arriva) = channel();
        let cerca = move || {
            let di_sottofondo = |g: &Gioco| g.negozio == Negozio::Steam && SOTTOFONDO.contains(&g.id.as_str());
            let giochi: Vec<Gioco> = super::trova().giochi.into_iter().filter(|g| !di_sottofondo(g)).collect();
            let quali = cercati(&giochi);
            let _ = manda.send((giochi, quali)); // nessuno ascolta piu': il programma si chiude
        };
        if std::thread::Builder::new().name("gioco aperto: ricerca".into()).spawn(cerca).is_ok() {
            self.ricerca = Some(arriva);
        }
    }

    fn giro(&mut self, dopo_una_pausa: bool) {
        // l'orologio del PC rimesso indietro: un inizio nel futuro darebbe «da 0 secondi» a ogni domanda
        let adesso = SystemTime::now();
        self.aperti.values_mut().for_each(|x| *x = (*x).min(adesso));
        let programmi: BTreeSet<PathBuf> = percorsi_aperti().into_iter().collect();
        self.chiavi.retain(|p, _| programmi.contains(p));
        let mut visti: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for p in programmi {
            let k = self.chiavi.entry(p.clone()).or_insert_with(|| chiave(&p).into());
            if let Some(c) = di_chi(&self.letti.1, k) {
                visti.entry(c.di.clone()).or_default().push(p);
            }
        }
        // i giochi di Riot di cui il percorso non si legge: nome esatto, e il gioco fra gli installati
        let riot: Vec<(&str, String)> = DI_RIOT.iter().filter_map(|(id, exe)| Some((*exe, di(self.riot(id)?)))).collect();
        if !riot.is_empty() {
            let nomi: Vec<&str> = riot.iter().map(|x| x.0).collect();
            for (nome, leggibile) in per_nome(&nomi) {
                // col percorso leggibile ha gia' deciso il percorso
                if let Some((_, gioco)) = riot.iter().find(|x| !leggibile && x.0.eq_ignore_ascii_case(&nome)) {
                    visti.entry(gioco.clone()).or_default();
                }
            }
        }
        if dopo_una_pausa {
            for (k, programmi) in &visti {
                let Some(inizio) = self.aperti.get_mut(k) else { continue };
                let lontani = |da: SystemTime| da.duration_since(*inizio).unwrap_or_else(|e| e.duration()) > STESSO;
                if let Some(da) = da_quando(programmi).filter(|da| lontani(*da)) {
                    *inizio = da;
                    self.volta += 1;
                }
            }
        }
        let ora: BTreeSet<String> = visti.keys().cloned().collect();
        if ora.iter().eq(self.aperti.keys()) {
            self.forse = None;
            return;
        }
        if self.forse.as_ref() != Some(&ora) {
            self.forse = Some(ora);
            return;
        }
        self.forse = None;
        let prima = self.ultimo().cloned();
        self.aperti.retain(|k, _| ora.contains(k));
        for (k, programmi) in visti {
            self.aperti.entry(k).or_insert_with(|| da_quando(&programmi).unwrap_or_else(SystemTime::now));
        }
        if self.ultimo() != prima.as_ref() {
            self.volta += 1;
        }
    }

    fn riot(&self, id: &str) -> Option<&Gioco> {
        self.letti.0.iter().find(|g| g.negozio == Negozio::Riot && g.id == id && !matches!(g.stato, Stato::Manca))
    }

    fn ultimo(&self) -> Option<&String> {
        self.aperti.iter().max_by_key(|(_, da)| **da).map(|(k, _)| k)
    }

    fn adesso(&self) -> Option<InCorso> {
        let quale = self.ultimo()?;
        let da = self.aperti.get(quale)?.elapsed().unwrap_or_default();
        self.letti.0.iter().find(|g| di(g) == *quale).map(|g| InCorso { gioco: g.clone(), da })
    }
}

#[cfg(test)]
mod prove {
    use std::sync::Arc;

    use super::super::tempo::ApertiFinti;
    use super::super::a_mano;
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn si_vede_l_ultimo_partito_e_solo_se_resta_aperto() {
        let p = Prova::nuova();
        azzera();
        p.casa(&p.d.join("casa"));
        p.innesta("giochi.adesso", Duration::ZERO);
        let mio = |nome: &str| {
            let programma = p.file(&format!("{nome}/{nome}.exe"), "x");
            a_mano::AMano { nome: nome.into(), cartella: p.d.join(nome), programma, sua: true, ultima: None }
        };
        let (uno, due) = (mio("Uno"), mio("Due"));
        let (exe1, exe2) = (uno.programma.clone(), due.programma.clone());
        a_mano::aggiungi(vec![uno, due]).unwrap();
        let aperti: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let a = aperti.clone();
        p.innesta("giochi.aperti", Arc::new(move || a.lock().unwrap().clone()) as ApertiFinti);
        // la prima volta l'elenco non c'e' ancora, e chi chiede non aspetta
        assert!(guarda().1.is_none());
        let limite = Instant::now() + Duration::from_secs(30);
        while GUARDIA.lock().unwrap().as_ref().unwrap().letto.is_none() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
            guarda();
        }
        let (fermo, _) = guarda();
        let nome = |x: &Option<InCorso>| x.as_ref().map(|x| x.gioco.nome.clone());

        aperti.lock().unwrap().push(exe1);
        assert_eq!(guarda().0, fermo, "una volta sola non basta");
        let (con_uno, g) = guarda();
        assert!(con_uno != fermo && nome(&g).as_deref() == Some("Uno"), "{g:?}");
        // aperto e richiuso subito: non e' partito niente
        aperti.lock().unwrap().push(exe2.clone());
        assert_eq!(guarda().0, con_uno);
        aperti.lock().unwrap().pop();
        assert_eq!(guarda().0, con_uno);
        aperti.lock().unwrap().push(exe2);
        guarda();
        let (con_due, g) = guarda();
        assert!(con_due != con_uno && nome(&g).as_deref() == Some("Due"), "{g:?}");
        // chiuso il primo non cambia niente; chiuso anche l'altro non c'e' piu' nessuno
        aperti.lock().unwrap().remove(0);
        guarda();
        assert_eq!(guarda().0, con_due);
        aperti.lock().unwrap().clear();
        guarda();
        let (vuoto, g) = guarda();
        assert!(vuoto != con_due && g.is_none());
        azzera();
        assert_ne!(guarda().0.split('-').next(), vuoto.split('-').next(), "un altro avvio, un altro segno");
        azzera();
    }

    /// Chiuso e riaperto mentre nessuno chiedeva: e' una partenza nuova. Guardato di continuo, resta la stessa.
    #[test]
    fn riaperto_mentre_nessuno_guardava_e_una_partenza_nuova() {
        let p = Prova::nuova();
        azzera();
        p.casa(&p.d.join("casa"));
        p.innesta("giochi.adesso", Duration::ZERO);
        let programma = p.file("Uno/Uno.exe", "x");
        let g = a_mano::AMano { nome: "Uno".into(), cartella: p.d.join("Uno"), programma: programma.clone(), sua: true, ultima: None };
        a_mano::aggiungi(vec![g]).unwrap();
        p.innesta("giochi.aperti", Arc::new(move || vec![programma.clone()]) as ApertiFinti);
        p.innesta("giochi.da", Duration::from_secs(7200));
        let limite = Instant::now() + Duration::from_secs(30);
        while guarda().1.is_none() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
        }
        let (prima, g) = guarda();
        assert!(g.unwrap().da.as_secs() >= 7199);
        p.innesta("giochi.da", Duration::from_secs(40));
        let (uguale, g) = guarda();
        assert!(uguale == prima && g.unwrap().da.as_secs() >= 7199, "senza una pausa il gioco e' quello di prima");
        // l'elenco riletto non e' una pausa
        let mia = |f: &dyn Fn(&mut Guardia)| f(GUARDIA.lock().unwrap().as_mut().unwrap());
        mia(&|g| g.guardato = None);
        let (uguale, g) = guarda();
        assert!(uguale == prima && g.unwrap().da.as_secs() >= 7199);
        // un PC acceso da meno di un minuto non sa dire «un minuto fa»
        let Some(prima_della_pausa) = Instant::now().checked_sub(PAUSA + Duration::from_secs(1)) else { return azzera() };
        mia(&|g| g.guardato = Some(prima_della_pausa));
        let (nuovo, g) = guarda();
        assert!(nuovo != prima && g.unwrap().da.as_secs() < 60);
        // e guardandolo ancora non cambia piu'
        mia(&|g| g.guardato = Some(prima_della_pausa));
        assert_eq!(guarda().0, nuovo);
        // l'orologio del PC torna indietro di un'ora: si riparte da adesso, e il tempo va avanti
        mia(&|g| g.aperti.values_mut().for_each(|x| *x += Duration::from_secs(3600)));
        assert_eq!(guarda().1.unwrap().da.as_secs(), 0);
        std::thread::sleep(Duration::from_millis(1100));
        let (uguale, g) = guarda();
        assert!(uguale == nuovo && g.unwrap().da.as_secs() >= 1);
        azzera();
    }

    /// Vanguard: senza essere amministratore il percorso del gioco non si legge.
    #[test]
    fn un_gioco_di_riot_senza_percorso_si_riconosce_dal_nome_esatto_e_solo_se_c_e() {
        let p = Prova::nuova();
        azzera();
        p.casa(&p.d.join("casa"));
        p.innesta("giochi.adesso", Duration::ZERO);
        p.innesta("giochi.aperti", Arc::new(Vec::new) as ApertiFinti);
        let nomi: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let n = nomi.clone();
        p.innesta("giochi.nomi", Arc::new(move || n.lock().unwrap().clone()) as NomiFinti);
        let lol = Gioco { nome: "League of Legends".into(), negozio: Negozio::Riot, id: "league_of_legends.live".into(), stato: Stato::NonSiSa, ..Gioco::default() };
        // l'elenco gia' letto: i negozi veri del computer qui non c'entrano
        let mut g = Guardia::nuova();
        g.letti = (vec![lol], Vec::new());
        let mut con = |quali: &[(&str, bool)]| {
            *nomi.lock().unwrap() = quali.iter().map(|x| (x.0.to_string(), x.1)).collect();
            g.giro(false);
            g.giro(false);
            g.adesso().map(|x| x.gioco.nome)
        };
        assert_eq!(con(&[("league of legends.exe", false)]).as_deref(), Some("League of Legends"));
        // col percorso leggibile decide il percorso; il client, un nome simile e un gioco non installato non bastano
        for quali in [("League of Legends.exe", true), ("LeagueClient.exe", false), ("League of Legends2.exe", false), ("VALORANT-Win64-Shipping.exe", false)] {
            assert_eq!(con(&[quali]), None, "{quali:?}");
        }
        *GUARDIA.lock().unwrap() = Some(g);
        assert!(!client_di_league());
        *nomi.lock().unwrap() = vec![("LeagueClientUx.exe".into(), false)];
        assert!(client_di_league());
        GUARDIA.lock().unwrap().as_mut().unwrap().letti.0.clear();
        assert!(!client_di_league(), "senza il gioco installato il nome non conta");
        azzera();
    }

    /// Sul computer vero: quanto costa un giro, col programma dei collaudi al posto di un gioco.
    #[test]
    #[ignore = "legge il computer vero"]
    fn quanto_costa_un_giro_vero() {
        let mut g = Guardia::nuova();
        for _ in 0..5 {
            let da = Instant::now();
            g.giro(false);
            println!("{} programmi in {:?}", g.chiavi.len(), da.elapsed());
        }
        let io = std::env::current_exe().unwrap();
        println!("questo programma e' aperto da {:?}", processo::acceso_da(&[io]));
    }
}
