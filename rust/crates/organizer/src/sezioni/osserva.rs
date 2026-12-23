// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Osserva (`SchedaOsserva`): guarda una cartella e smista i file nuovi appena sono fermi.
//! I file già presenti all'avvio non si toccano. Due modi: propone e aspetta l'ok, oppure
//! sposta da solo (si annulla dal Registro). Il controllo gira anche a sezione nascosta.
//! Si possono osservare piu' cartelle insieme, ognuna con le sue scelte.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::analisi;
use organizer_core::osserva::{self, Stato};
use organizer_core::sposta::{self, Esiti, Mossa, Uguali};
use serde_json::{Map, Value, json};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use super::uguali;
use crate::campi::{Campi, lista_est};
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

/// Le scelte del menu «Come» e la regola del nucleo per ognuna.
pub const REGOLE: [(&str, &str); 4] = [
    ("per estensione", "estensione"),
    ("dalla A alla Z", "az"),
    ("tutti in una cartella", "raccogli"),
    ("per data di scatto", "data"),
];
pub const MODI: [&str; 2] = ["avvisami e aspetto il mio ok", "sposta da solo (si annulla dal Registro)"];

/// Cosa fare, quando sposta da solo, di un file identico a uno gia' a destinazione.
pub const DOPPIONI: [&str; 3] =
    [segna("affianca"), segna("sostituisci (la vecchia va nel Cestino)"), segna("lascia dov'è")];

/// Le opzioni con cui la sorveglianza e' stata accesa.
#[derive(Clone)]
struct Cfg {
    cartella: PathBuf,
    destinazione: PathBuf,
    regola: &'static str,
    est: Vec<String>,
    ogni: f64,
    stabile: f64,
    auto: bool,
    uguali: Uguali,
}

/// Ogni quanto si riguarda se e' tornata una cartella che non si vede.
const RIPROVA: Duration = Duration::from_secs(60);

/// Come va la sonda di una cartella che non si vede.
const SONDA_IN_CORSO: u8 = 0;
const SONDA_NO: u8 = 1;
const SONDA_SI: u8 = 2;

/// Una cartella sorvegliata.
struct Attiva {
    cfg: Cfg,
    /// I campi com'erano all'avvio: servono a riaccenderla.
    valori: Map<String, Value>,
    visti: Stato,
    prossimo: Instant,
    /// Adesso non si legge: disco staccato, rete caduta, o un disco di rete che da amministratore non
    /// c'e'. Resta accesa e si riprova ogni tanto.
    manca: bool,
    /// Mai letta da quando e' accesa: alla prima lettura riuscita i file che ci sono sono «già presenti».
    da_leggere: bool,
    /// Per quella prima lettura: i «già presenti» della copia che ha lasciato il posto a questa.
    gia: Option<HashSet<String>>,
    /// I file che aspettavano l'ok in una cartella che all'accensione non si vedeva.
    attesa: Vec<Mossa>,
    sonda: Option<Arc<AtomicU8>>,
}

/// Lo stesso percorso, guardando solo com'e' scritto.
fn stesso_testo(a: &Path, b: &Path) -> bool {
    let pezzi = |p: &Path| -> Vec<String> {
        let pezzo = |c: std::path::Component| c.as_os_str().to_string_lossy().into_owned();
        p.components().map(|c| if cfg!(windows) { pezzo(c).to_lowercase() } else { pezzo(c) }).collect()
    };
    pezzi(a) == pezzi(b)
}

impl Attiva {
    /// Due percorsi portano alla stessa cartella? Di una che non si vede si guarda solo il testo:
    /// chiederlo al disco, a rete spenta, terrebbe ferma la finestra.
    fn stessa(&self, a: &Path, b: &Path) -> bool {
        if self.manca { stesso_testo(a, b) } else { sposta::stessa_cartella(a, b) }
    }

    /// E' tornata? Lo guarda un filo a parte: una rete spenta puo' tenere ferma la finestra per molti secondi.
    fn tornata(&mut self) -> bool {
        match self.sonda.as_ref().map(|s| s.load(Ordering::SeqCst)) {
            None => {
                let (sonda, cartella) = (Arc::new(AtomicU8::new(SONDA_IN_CORSO)), self.cfg.cartella.clone());
                let s = sonda.clone();
                let filo = std::thread::Builder::new().name("organizer: cartella osservata".into()).spawn(move || {
                    let c_e = std::fs::read_dir(&cartella).is_ok();
                    s.store(if c_e { SONDA_SI } else { SONDA_NO }, Ordering::SeqCst);
                });
                self.sonda = filo.is_ok().then_some(sonda);
                false
            }
            Some(SONDA_IN_CORSO) => false,
            Some(esito) => {
                self.sonda = None;
                if esito != SONDA_SI {
                    self.prossimo = Instant::now() + RIPROVA;
                }
                esito == SONDA_SI
            }
        }
    }
}

/// Restano «già presenti» solo i file in elenco: gli altri aspettavano ancora, o sono arrivati mentre
/// non guardava nessuno.
fn solo_questi(visti: &mut Stato, gia: &HashSet<String>) {
    for (k, v) in visti {
        v.gia = v.gia && gia.contains(k);
    }
}

pub struct Osserva {
    pub campi: Campi,
    pub tab: Tabella<Mossa>,
    pub attiva: bool,
    pub stato_testo: String,
    /// Per i collaudi: l'ora (in secondi) da usare nei controlli al posto di quella vera.
    pub adesso: Option<f64>,
    attive: Vec<Attiva>,

    /// Riaccesa da sola all'avvio del computer: la domanda «sposto senza chiedere?» l'utente
    /// l'aveva gia' avuta quando l'ha accesa.
    senza_domanda: bool,
}

impl Default for Osserva {
    fn default() -> Self {
        let regole: Vec<&str> = REGOLE.iter().map(|r| r.0).collect();
        Osserva {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("destinazione", "")
                .con_scelta("regola", &regole)
                .con_testo("est", "")
                .con_scelta("modo", &MODI)
                .con_scelta("uguali", &DOPPIONI)
                .con_testo("ogni", "10")
                .con_testo("stabile", "10"),
            tab: Tabella::new(&["file", "verso", "dimensione"], &[360.0, 360.0, 100.0]),
            attiva: false,
            stato_testo: t("Spenta. All'avvio ti chiedo cosa fare dei file già presenti."),
            adesso: None,
            attive: Vec::new(),
            senza_domanda: false,
        }
    }
}

/// Il file dove si ricorda che la sorveglianza e' accesa (e con quali campi): all'avvio del
/// computer il programma riparte da qui. Mai nei collaudi senza una cartella dati di prova.
fn file_acceso() -> Option<PathBuf> {
    let vero = !cfg!(test) || organizer_core::ambiente::variabile_piena("ORGANIZER_DATI").is_some();
    vero.then(|| organizer_core::ambiente::cartella_dati().join("autostart_watch.json"))
}

fn nome(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Un numero di secondi scritto a mano (`float()` di Python, ma solo numeri finiti).
fn secondi(testo: &str) -> Option<f64> {
    testo.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

impl Osserva {
    /// Scrive (o toglie) il ricordo «accesa»: i campi di ogni cartella e i file in lista.
    /// Un errore qui non ferma niente: al peggio non riparte.
    fn ricorda_accesa(&self) {
        let Some(file) = file_acceso() else { return };
        if self.attive.is_empty() && self.tab.is_empty() {
            let _ = std::fs::remove_file(&file);
            return;
        }
        let voci: Vec<Value> = self.attive.iter().map(|a| json!({ "campi": a.valori })).collect();
        let in_lista = self.tab.righe.iter().map(|r| &r.ogg);
        let lista: Vec<[String; 2]> = in_lista
            .chain(self.attive.iter().flat_map(|a| &a.attesa))
            .map(|(da, a)| [da.display().to_string(), a.display().to_string()])
            .collect();
        if let Ok(testo) = serde_json::to_string(&json!({ "osservazioni": voci, "lista": lista })) {
            let _ = std::fs::write(&file, testo);
        }
    }

    /// I file di una cartella che sono in lista ad aspettare l'ok.
    fn in_attesa(&self, cartella: &Path) -> Vec<PathBuf> {
        self.tab
            .righe
            .iter()
            .map(|r| r.ogg.0.clone())
            .filter(|p| p.parent().is_some_and(|c| sposta::stessa_cartella(c, cartella)))
            .collect()
    }

    /// All'avvio del computer: riaccende le sorveglianze che erano accese, con gli stessi campi. Una
    /// cartella che adesso non si vede si riaccende lo stesso, e aspetta che torni.
    pub fn riaccendi(&mut self, f: &mut Finestra) {
        let Some(file) = file_acceso() else { return };
        let Ok(testo) = std::fs::read_to_string(&file) else { return };
        let Ok(Value::Object(dati)) = serde_json::from_str::<Value>(&testo) else { return };
        // fino alla 0.16 il file erano i campi di una cartella sola
        let voci: Vec<Map<String, Value>> = match dati.get("osservazioni").and_then(Value::as_array) {
            Some(elenco) => elenco
                .iter()
                .filter_map(|v| v.get("campi")?.as_object().cloned())
                .collect(),
            None => vec![dati.clone()],
        };
        // prima i file in lista (accendendo una cartella il ricordo si riscrive)
        let mut non_visti: Vec<Mossa> = Vec::new();
        if let Some(lista) = dati.get("lista").and_then(Value::as_array) {
            for coppia in lista {
                if let (Some(da), Some(a)) = (coppia[0].as_str(), coppia[1].as_str()) {
                    let mossa = (PathBuf::from(da), PathBuf::from(a));
                    if !self.aggiungi(mossa.clone()) {
                        non_visti.push(mossa);
                    }
                }
            }
        }
        self.senza_domanda = true;
        for campi in &voci {
            self.campi.metti_valori(campi, false);
            if self.gia_accesa().is_none() {
                self.alterna(f);
            }
        }
        self.senza_domanda = false;
        let mut mancano = Vec::new();
        for a in self.attive.iter_mut().filter(|a| a.da_leggere) {
            a.attesa.extend(non_visti.extract_if(.., |m| m.0.parent() == Some(&a.cfg.cartella)));
            mancano.push(a.cfg.cartella.display().to_string());
        }
        if !mancano.is_empty() {
            self.ricorda_accesa();
            f.stato(tf("{0} non raggiungibile", &[&mancano.join(", ")]));
        }
    }

    /// Per ogni cartella, i file che c'erano gia' quando la sorveglianza si e' accesa (mai proposti):
    /// li passa alla copia nuova quella che le lascia il posto. Una cartella mai letta non c'e'.
    pub fn gia_visti(&self) -> BTreeMap<String, Vec<String>> {
        let di = |a: &Attiva| -> Option<Vec<String>> {
            if a.da_leggere {
                return a.gia.as_ref().map(|g| g.iter().cloned().collect());
            }
            Some(a.visti.iter().filter(|(_, v)| v.gia).map(|(k, _)| k.clone()).collect())
        };
        self.attive.iter().filter_map(|a| Some((a.cfg.cartella.display().to_string(), di(a)?))).collect()
    }

    /// Appena riaccesa dalla copia nuova: i file fuori da `gia` aspettavano ancora, o sono arrivati
    /// mentre non guardava nessuno. Contano come nuovi. Vale solo per le cartelle in elenco: delle
    /// altre la copia di prima non sapeva niente.
    pub fn restano_nuovi(&mut self, gia: &BTreeMap<String, Vec<String>>) {
        for a in &mut self.attive {
            let Some(gia) = gia.get(&a.cfg.cartella.display().to_string()) else { continue };
            let gia: HashSet<String> = gia.iter().cloned().collect();
            if a.da_leggere {
                a.gia = Some(gia);
            } else {
                solo_questi(&mut a.visti, &gia);
            }
        }
    }

    /// La sorveglianza della cartella scritta nel campo, se c'e'. Col campo vuoto e una sola
    /// accesa, quella.
    fn gia_accesa(&self) -> Option<usize> {
        let testo = self.campi.testo("cartella");
        let testo = testo.trim().trim_matches('"');
        if testo.is_empty() {
            return (self.attive.len() == 1).then_some(0);
        }
        self.attive.iter().position(|a| a.stessa(&a.cfg.cartella, Path::new(testo)))
    }

    /// «Avvia / Ferma»: vale per la cartella scritta nel campo.
    pub fn alterna(&mut self, f: &mut Finestra) {
        if let Some(i) = self.gia_accesa() {
            self.ferma(i, f);
            return;
        }
        let Some(cfg) = self.leggi_campi(f) else { return };
        if cfg.auto && !self.senza_domanda {
            f.chiedi::<Osserva>(
                &t("Osserva"),
                t("Ogni file nuovo e fermo verrà spostato senza chiedere.\nSi può annullare dal Registro. Avviare?"),
                move |s, f| s.accendi(cfg, f),
            );
        } else {
            self.accendi(cfg, f);
        }
    }

    /// Spegne una sorveglianza. I file in attesa restano in lista.
    fn ferma(&mut self, i: usize, f: &mut Finestra) {
        self.attive.remove(i);
        self.attiva = !self.attive.is_empty();
        self.stato_testo = match self.attive.len() {
            0 => t("Spenta."),
            1 => t("Accesa: guardo la cartella."),
            n => tf("Accesa: guardo {0} cartelle.", &[&n]),
        };
        self.ricorda_accesa();
        f.stato(self.stato_testo.clone());
    }

    /// Le scelte dei campi, gia' controllate; `None` con il messaggio di cosa manca.
    fn leggi_campi(&mut self, f: &mut Finestra) -> Option<Cfg> {
        let scritta = self.campi.testo("cartella");
        let scritta = scritta.trim().trim_matches('"');
        let c = if self.senza_domanda && !scritta.is_empty() {
            PathBuf::from(scritta) // riaccesa: se adesso non si vede, aspetta che torni
        } else {
            self.campi.cartella_valida("cartella", f, "cartella da osservare")?
        };
        let dest = self.campi.testo("destinazione");
        if dest.trim().is_empty() {
            f.attenzione("Master Organizer", t("Scegli la cartella da osservare e dove smistare."));
            return None;
        }
        let (Some(ogni), Some(stabile)) = (secondi(&self.campi.testo("ogni")), secondi(&self.campi.testo("stabile")))
        else {
            f.attenzione("Master Organizer", t("I tempi sono numeri di secondi."));
            return None;
        };
        let cfg = Cfg {
            cartella: c,
            destinazione: PathBuf::from(dest.trim().trim_matches('"')),
            regola: REGOLE.get(self.campi.indice("regola")).map_or("estensione", |r| r.1),
            est: lista_est(&self.campi.testo("est")),
            ogni: ogni.max(2.0),
            stabile: stabile.max(0.0),
            auto: self.campi.indice("modo") == 1,
            uguali: match self.campi.indice("uguali") {
                1 => Uguali::Sostituisci,
                2 => Uguali::Lascia,
                _ => Uguali::Affianca,
            },
        };
        if cfg.auto && self.in_tondo(&cfg) {
            let testo = t("Così i file girerebbero in tondo fra le cartelle osservate: scegli un'altra destinazione.");
            f.attenzione("Master Organizer", testo);
            return None;
        }
        Some(cfg)
    }

    fn accendi(&mut self, cfg: Cfg, f: &mut Finestra) {
        let mut visti = Stato::new();
        // i file che ci sono adesso sono «già presenti»: non si propongono mai...
        let manca = osserva::leggi(&cfg.cartella, &mut visti, self.adesso, cfg.stabile, true, &cfg.est[..]).is_none();
        let cartella = cfg.cartella.clone();
        // ...tranne quelli che stavano gia' aspettando l'ok: restano, con le scelte di adesso
        if !manca {
            let attesa: Vec<PathBuf> = self.in_attesa(&cartella).into_iter().filter(|p| p.is_file()).collect();
            self.tab.togli(|m| m.0.parent().is_some_and(|c| sposta::stessa_cartella(c, &cartella)));
            self.aspettavano(&attesa, &mut visti, &cfg);
        }
        let gia: Vec<PathBuf> = visti.iter().filter(|(_, v)| v.gia).map(|(k, _)| PathBuf::from(k)).collect();
        let (cartella, sposta_da_solo) = (cfg.cartella.clone(), cfg.auto);
        let prossimo = Instant::now() + Duration::from_secs_f64(cfg.ogni);
        self.attive.push(Attiva {
            cfg,
            valori: self.campi.valori(false),
            visti,
            prossimo,
            manca,
            da_leggere: manca,
            gia: None,
            attesa: Vec::new(),
            sonda: None,
        });
        self.attiva = true;
        self.ricorda_accesa();
        self.stato_testo = match self.attive.len() {
            1 => t("Accesa: guardo la cartella."),
            n => tf("Accesa: guardo {0} cartelle.", &[&n]),
        };
        // il messaggio in basso non resta quello di prima
        match self.tab.len() {
            0 => f.stato(self.stato_testo.clone()),
            n => f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&n])),
        }
        f.ctx().request_repaint();
        // riaccesa all'avvio del programma (senza domande): i presenti restano dove sono
        if !gia.is_empty() && !self.senza_domanda {
            let domanda = if sposta_da_solo {
                tf("Ci sono già {0} file in questa cartella. Sposto anche loro?", &[&gia.len()])
            } else {
                tf("Ci sono già {0} file in questa cartella. Li metto in lista?", &[&gia.len()])
            };
            f.chiedi::<Osserva>(&t("Osserva"), domanda, move |s, f| s.prendi_presenti(&cartella, &gia, f));
        }
    }

    /// I file che aspettavano gia' l'ok non sono «già presenti»: tornano in lista.
    fn aspettavano(&mut self, file: &[PathBuf], visti: &mut Stato, cfg: &Cfg) {
        for p in file {
            if let Some(v) = visti.get_mut(&p.display().to_string()) {
                v.gia = false;
            }
        }
        self.in_lista(file, cfg);
    }

    /// La prima lettura riuscita di una cartella che all'accensione non si vedeva.
    fn prima_lettura(&mut self, i: usize) {
        let Some(a) = self.attive.get_mut(i) else { return };
        a.da_leggere = false;
        let mut visti = std::mem::take(&mut a.visti);
        if let Some(gia) = a.gia.take() {
            solo_questi(&mut visti, &gia);
        }
        let attesa: Vec<PathBuf> = std::mem::take(&mut a.attesa).into_iter().map(|m| m.0).filter(|p| p.is_file()).collect();
        let cfg = a.cfg.clone();
        self.aspettavano(&attesa, &mut visti, &cfg);
        if let Some(a) = self.attive.get_mut(i) {
            a.visti = visti;
        }
        self.ricorda_accesa();
    }

    /// «Sì» alla domanda dell'accensione: i file gia' presenti contano come nuovi.
    fn prendi_presenti(&mut self, cartella: &Path, file: &[PathBuf], f: &mut Finestra) {
        let Some(a) = self.attive.iter_mut().find(|a| sposta::stessa_cartella(&a.cfg.cartella, cartella)) else {
            return;
        };
        for p in file {
            if let Some(v) = a.visti.get_mut(&p.display().to_string()) {
                v.gia = false;
            }
        }
        // chi sposta da solo li prende al prossimo giro; gli altri li vedono subito in lista
        if !a.cfg.auto {
            let cfg = a.cfg.clone();
            self.in_lista(file, &cfg);
            self.ricorda_accesa();
            f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
        }
        f.ctx().request_repaint();
    }

    /// Mette in lista (ad aspettare l'ok) i file che non ci sono gia'.
    fn in_lista(&mut self, file: &[PathBuf], cfg: &Cfg) {
        let Ok(mosse) = osserva::piano(file, cfg.regola, &cfg.destinazione) else { return };
        for mossa in mosse {
            self.aggiungi(mossa);
        }
    }

    /// Una riga in lista, se non c'e' gia'. `false` = il file non si legge.
    fn aggiungi(&mut self, (da, a): Mossa) -> bool {
        if self.tab.righe.iter().any(|r| r.ogg.0 == da) {
            return true;
        }
        let Ok(md) = da.metadata() else { return false };
        let valori = vec![nome(&da), a.display().to_string(), analisi::misura(md.len() as f64)];
        self.tab.aggiungi((da, a), valori, Come::default());
        true
    }

    /// Con `nuova` accesa i file girerebbero in tondo fra le cartelle che spostano da sole?
    fn in_tondo(&self, nuova: &Cfg) -> bool {
        let dentro = |a: &Attiva, cartella: &Path, di: &Path| cartella.ancestors().any(|c| a.stessa(c, di));
        let mut da_vedere = vec![nuova.destinazione.clone()];
        let mut visti = vec![false; self.attive.len()];
        while let Some(destinazione) = da_vedere.pop() {
            for (i, a) in self.attive.iter().enumerate() {
                if visti[i] || !a.cfg.auto || !dentro(a, &a.cfg.cartella, &destinazione) {
                    continue;
                }
                visti[i] = true;
                if dentro(a, &nuova.cartella, &a.cfg.destinazione) {
                    return true;
                }
                da_vedere.push(a.cfg.destinazione.clone());
            }
        }
        false
    }

    /// Un controllo di tutte le cartelle (`_tick` di Python).
    pub fn giro(&mut self, f: &mut Finestra) {
        for i in 0..self.attive.len() {
            self.giro_di(i, f);
        }
    }

    /// Un controllo di una cartella. Mai un errore che ferma la finestra: diventa il testo
    /// accanto ai tempi.
    fn giro_di(&mut self, i: usize, f: &mut Finestra) {
        if f.occupato() {
            return;
        }
        let adesso = self.adesso;
        let Some(a) = self.attive.get_mut(i) else { return };
        if a.manca && !a.tornata() {
            return;
        }
        let cfg = a.cfg.clone();
        let letti = osserva::leggi(&cfg.cartella, &mut a.visti, adesso, cfg.stabile, a.da_leggere, &cfg.est[..]);
        a.manca = letti.is_none();
        let Some(pronti) = letti else {
            a.prossimo = Instant::now() + RIPROVA;
            return;
        };
        if a.da_leggere {
            self.prima_lettura(i);
        }
        // spostato o cancellato da altri: via dalla lista. Solo in questa cartella, appena letta: le
        // altre potrebbero non vedersi, e le guarda il loro giro
        let altre: Vec<PathBuf> = self.attive.iter().map(|a| a.cfg.cartella.clone()).filter(|c| *c != cfg.cartella).collect();
        let prima = self.tab.len();
        self.tab.togli(|m| !altre.iter().any(|c| m.0.parent() == Some(c)) && !m.0.exists());
        if self.tab.len() != prima {
            self.ricorda_accesa();
            f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
        }
        if pronti.is_empty() {
            return;
        }
        let primi = &pronti[..pronti.len().min(50)];
        if !cfg.auto {
            let prima = self.tab.len();
            self.in_lista(primi, &cfg);
            if self.tab.len() != prima {
                self.ricorda_accesa();
                f.stato(tf("Osserva: {0} file in attesa del tuo ok.", &[&self.tab.len()]));
            }
            return;
        }
        let mosse = match osserva::piano(primi, cfg.regola, &cfg.destinazione) {
            Ok(m) => m,
            Err(e) => {
                self.stato_testo = tf("Errore: {0}", &[&e]);
                return;
            }
        };
        if mosse.is_empty() {
            return;
        }
        let scelta = cfg.uguali;
        f.in_fondo::<Osserva, (Esiti, Vec<PathBuf>)>(
            &t("Sposta (cartella osservata)"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let doppi = if scelta == Uguali::Affianca { Vec::new() } else { sposta::identici(&mosse, Some(ferma)) };
                let lasciati: Vec<PathBuf> = if scelta == Uguali::Lascia {
                    doppi.iter().filter_map(|&i| mosse.get(i).map(|m| m.0.clone())).collect()
                } else {
                    Vec::new()
                };
                let (mosse, sostituire) = sposta::con_uguali(mosse, &doppi, scelta);
                let r = sposta::esegui_sostituendo(&mosse, &sostituire, false, None, Some(ferma), Some(&g));
                Ok((r, lasciati))
            },
            |s, (r, lasciati), f| {
                // quelli lasciati dove sono non si ripropongono
                for p in &lasciati {
                    let k = p.display().to_string();
                    for a in &mut s.attive {
                        if let Some(v) = a.visti.get_mut(&k) {
                            v.gia = true;
                        }
                    }
                }
                let mut stato = tf("Osserva: spostati {0}.", &[&r.fatti]);
                if !r.errori.is_empty() {
                    stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                }
                f.stato(stato);
            },
        );
    }

    /// «Sposta gli spuntati».
    pub fn esegui(&mut self, f: &mut Finestra) {
        // la lista si riempie da sola: vale con le opzioni di adesso
        self.tab.metti_firma(self.campi.firma());
        let firma = self.campi.firma();
        let mosse: Vec<Mossa> = self.tab.scelti(f, &firma).into_iter().filter(|m| m.0.exists()).cloned().collect();
        if mosse.is_empty() {
            return;
        }
        // le righe sono nate in momenti diversi: due non devono avere lo stesso posto
        let mosse = sposta::piano(mosse);
        let fatte: Vec<PathBuf> = mosse.iter().map(|m| m.0.clone()).collect();
        uguali::esegui::<Osserva>(
            f,
            &t("Sposta"),
            mosse,
            false,
            None,
            move |s, r, f| {
                let mut stato = tf("Spostati {0}.", &[&r.fatti]);
                if !r.errori.is_empty() {
                    stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                }
                f.stato(stato);
                if !r.errori.is_empty() {
                    let primi: Vec<&str> = r.errori.iter().take(20).map(String::as_str).collect();
                    f.attenzione(&t("Osserva"), primi.join("\n"));
                }
                s.tab.togli(|m| fatte.contains(&m.0));
                s.ricorda_accesa();
            },
        );
    }
}

impl Scheda for Osserva {
    fn titolo(&self) -> &'static str {
        "Osserva"
    }

    fn sezione(&self) -> &'static str {
        "Osserva"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn automazione_attiva(&self) -> bool {
        self.attiva
    }

    fn riaccendi_da_sistema(&mut self, f: &mut Finestra) {
        self.riaccendi(f);
    }

    fn tic(&mut self, f: &mut Finestra) {
        if !self.attiva {
            return;
        }
        // una cartella per passaggio: le altre scadute al prossimo
        let ora = Instant::now();
        if let Some(i) = self.attive.iter().position(|a| a.prossimo <= ora) {
            self.attive[i].prossimo = ora + Duration::from_secs_f64(self.attive[i].cfg.ogni);
            self.giro_di(i, f);
        }
        if let Some(quando) = self.attive.iter().map(|a| a.prossimo).min() {
            f.ctx().request_repaint_after(quando.saturating_duration_since(ora));
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella da osservare"));
        self.campi.cartella(ui, p, "destinazione", &t("Smista in"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Come"));
            self.campi.tendina(ui, "regola", "", 170.0);
            self.campi.campo(ui, "est", &t("solo estensioni"), 110.0);
            self.campi.tendina(ui, "modo", "", 280.0);
            if self.campi.indice("modo") == 1 {
                self.campi.tendina(ui, "uguali", &t("file identici"), 260.0);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Tempi"));
            self.campi.campo(ui, "ogni", &t("controlla ogni (s)"), 40.0);
            self.campi.campo(ui, "stabile", &t("file fermo da (s)"), 52.0);
            ui.label(RichText::new(&self.stato_testo).color(p.tenue));
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia / Ferma", "Sposta gli spuntati"], true) {
            Some(0) => self.alterna(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        let mut spegni = None;
        for (i, a) in self.attive.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if ui.add(Pulsante::new(t("Ferma"), p)).clicked() {
                    spegni = Some(i);
                }
                let modo = t(MODI[usize::from(a.cfg.auto)]);
                let mut testo = format!("{} → {} · {modo}", a.cfg.cartella.display(), a.cfg.destinazione.display());
                if a.manca {
                    testo = format!("{testo} · {}", tf("{0} non raggiungibile", &[&a.cfg.cartella.display()]));
                }
                ui.label(RichText::new(testo).color(p.tenue));
            });
        }
        if let Some(i) = spegni {
            self.ferma(i, f);
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/osserva.rs"]
mod prove;
