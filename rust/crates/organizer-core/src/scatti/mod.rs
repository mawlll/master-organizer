// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scatti nei giochi: quando un gioco si blocca per un attimo, chi e' stato? Lo dice Stuttometer
//! (github.com/xdr0p/stuttometer, GPL-3.0), un programma esterno solo per Windows che ascolta gli eventi
//! del sistema senza toccare il gioco. Qui: scaricarlo, avviarlo, leggere quello che scrive mentre lavora,
//! fermarlo, e dire in parole semplici cosa vuol dire.
//!
//! Gira come amministratore ma sta in una cartella dove puo' scrivere ogni programma di chi usa il PC:
//! prima di ogni avvio si ricontrolla l'impronta, il file resta chiuso alle modifiche finche' lavora e si
//! lancia proprio lui, non quello che nel frattempo sta al suo indirizzo. Quello che il controllo NON copre: la
//! cartella resta scrivibile, e una libreria messa li' accanto dopo il controllo Windows potrebbe caricarla.
//! Chi puo' farlo puo' cambiare anche Master Organizer, che sta in una cartella uguale.

use std::fs::{self, File};
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::video::strumento::{Pacchetto, Strumento, Tipo};
use crate::{ambiente, t, tf};

#[cfg(not(windows))]
#[path = "altrove.rs"]
mod processo;
#[cfg(windows)]
mod processo;

mod cause;
#[cfg(any(test, feature = "prova"))]
pub mod finto;
#[cfg(test)]
mod prove;

pub use cause::{Causa, causa, piu_frequenti};
pub use processo::programmi_aperti;

fn pacchetto(s: ambiente::Sistema, arch: &str) -> Option<Pacchetto> {
    match (s, arch) {
        (ambiente::Sistema::Windows, "x86_64") => Some(Pacchetto {
            url: "https://github.com/xdr0p/stuttometer/releases/download/v0.16.2/stuttometer.exe",
            sha256: "6035b327c90198113f54efedd692c524b28cab0405d29599b328bd2907491454",
            tipo: Tipo::Eseguibile,
        }),
        _ => None,
    }
}

pub const STUTTOMETER: Strumento =
    Strumento { nome: "Stuttometer", programma: "stuttometer", alias: &[], pacchetto, pacchetto_sistema: "" };

/// Oltre questi il programma si ferma da solo: ore di registrazione non riempiono il disco.
const MASSIMO_SCATTI: u32 = 2000;
/// Lo stesso, per i caricamenti che scrive senza contarli.
const MASSIMO_BYTE: u64 = 512 * 1024 * 1024;
/// Ogni quanto si guarda se ha scritto qualcosa.
const OGNI: Duration = Duration::from_millis(400);
/// Quanto gli si lascia per chiudere le sue sessioni di Windows.
const CHIUSURA: Duration = Duration::from_secs(8);

/// Il programma c'e'?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presenza {
    /// non per questo computer
    NonQui,
    Mancante,
    /// un'altra versione, o il file non e' quello scaricato
    Diverso,
    /// c'e' ma non si apre (un antivirus, un altro programma): perche', lo dice [`perche_non_si_legge`]
    NonSiLegge,
    /// e' quello giusto, ma nella sua cartella c'e' anche altro
    Accanto,
    Pronto,
}

/// Dove lo mette «Installa». Mai quello trovato nel PATH: parte come amministratore.
fn eseguibile() -> PathBuf {
    STUTTOMETER.cartella().join("stuttometer.exe")
}

pub fn presenza() -> Presenza {
    if crate::innesto!("scatti.comando", ComandoFinto).is_some() {
        return Presenza::Pronto;
    }
    let Some(p) = STUTTOMETER.pronto() else { return Presenza::NonQui };
    let exe = eseguibile();
    match exe.symlink_metadata() {
        Err(_) => Presenza::Mancante,
        Ok(_) => match controlla(&exe, p.sha256) {
            Ok(_) => Presenza::Pronto,
            Err(No::Accanto) => Presenza::Accanto,
            Err(No::NonSiLegge(_)) => Presenza::NonSiLegge,
            Err(No::Diverso) => Presenza::Diverso,
        },
    }
}

/// Perche' non lo si avvia.
#[derive(Debug, PartialEq, Eq)]
enum No {
    Diverso,
    Accanto,
    NonSiLegge(String),
}

impl No {
    fn testo(self) -> String {
        match self {
            No::Diverso => tf("{0} non è più quello scaricato: toglilo e installalo di nuovo.", &[&STUTTOMETER.nome]),
            No::Accanto => testo_accanto(),
            No::NonSiLegge(e) => e,
        }
    }
}

/// Il motivo di [`Presenza::Accanto`], e cosa fare.
pub fn testo_accanto() -> String {
    tf(
        "Nella cartella di {0} ci sono altri file, e per sicurezza così non lo avvio. Apri la cartella e togli tutto tranne {1}.",
        &[&STUTTOMETER.nome, &"stuttometer.exe"],
    )
}

/// Il motivo di [`Presenza::NonSiLegge`], riprovando; `None` = adesso si legge.
pub fn perche_non_si_legge() -> Option<String> {
    match controlla(&eseguibile(), STUTTOMETER.pronto()?.sha256) {
        Err(No::NonSiLegge(e)) => Some(tf("{0} c'è ma non si legge: {1}. Guarda se l'antivirus lo blocca, o se lo usa un altro programma.", &[&STUTTOMETER.nome, &e])),
        _ => None,
    }
}

/// Dove sta, per chi deve metterci le mani.
pub fn cartella() -> PathBuf {
    STUTTOMETER.cartella()
}

/// Il file, aperto cosi' che nessuno lo possa cambiare finche' non si chiude, e il suo indirizzo vero; errore se
/// non e' proprio quello, o se accanto ce n'e' altri (Windows cercherebbe li' le sue librerie).
fn controlla(exe: &Path, sha256: &str) -> Result<(File, PathBuf), No> {
    let rotto = |e: io::Error| No::NonSiLegge(e.to_string());
    let mut f = processo::apri_bloccato(exe).map_err(rotto)?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(No::Diverso);
    }
    // l'indirizzo del file aperto: se una cartella del percorso e' un rimando, cambiarlo adesso non serve piu'
    let vero = processo::indirizzo(&f, exe).map_err(rotto)?;
    let nome = vero.file_name().map(|n| n.to_ascii_lowercase());
    let altro = |v: io::Result<fs::DirEntry>| v.map_or(true, |v| Some(v.file_name().to_ascii_lowercase()) != nome);
    if fs::read_dir(vero.parent().unwrap_or(&vero)).map_err(rotto)?.any(altro) {
        return Err(No::Accanto);
    }
    let mut h = Sha256::new();
    let mut pezzo = [0u8; 64 * 1024];
    loop {
        match f.read(&mut pezzo).map_err(rotto)? {
            0 => break,
            n => h.update(pezzo.get(..n).unwrap_or_default()),
        }
    }
    let calcolato = h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>();
    if calcolato == sha256 { Ok((f, vero)) } else { Err(No::Diverso) }
}

/// Serve essere amministratore: gli eventi del sistema si leggono solo cosi'.
pub fn permesso() -> bool {
    crate::innesto!("scatti.admin", bool).unwrap_or_else(crate::admin::e_admin)
}

// --- cosa e' successo -----------------------------------------------------------------------------------

/// Che genere di scatto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genere {
    Fermo,
    Irregolare,
    Desktop,
    Audio,
}

/// Uno scatto, con la causa piu' probabile.
#[derive(Debug, Clone, PartialEq)]
pub struct Scatto {
    /// l'ora del computer (`21:04:35`)
    pub ora: String,
    pub gioco: String,
    pub genere: Genere,
    /// quanto e' durato (ms); 0 = non si sa (audio)
    pub ms: f64,
    /// la chiave della causa: vedi [`causa`]
    pub causa: String,
    /// da 0 a 1
    pub certezza: f64,
    /// il driver o il programma che c'entra, se si sa
    pub chi: String,
    /// un caricamento o un cambio di scena: capita, e non conta fra gli scatti
    pub caricamento: bool,
    /// il racconto di Stuttometer, in inglese
    pub dettaglio: String,
}

/// Una riga del file della sessione: solo i campi che servono, tutti facoltativi.
#[derive(Deserialize)]
struct Riga {
    #[serde(rename = "type")]
    tipo: String,
    report: Option<Rapporto>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Rapporto {
    timestamp_utc: String,
    trigger: Origine,
    attribution: Attribuzione,
    diagnoses: Vec<Diagnosi>,
    event_context: Contesto,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Origine {
    source: String,
    target_process: String,
    duration_ms: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Attribuzione {
    tag: String,
    process: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Diagnosi {
    hypothesis: String,
    confidence: Option<f64>,
    summary: String,
    evidence: Vec<Indizio>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Indizio {
    driver_module: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Contesto {
    classification: String,
}

/// Il testo di un programma esterno (nomi di file e di programmi compresi) in una riga sola, senza
/// caratteri che non si vedono, con un tetto.
fn pulito(s: &str, tetto: usize) -> String {
    let invisibile = |c: char| matches!(u32::from(c), 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2069 | 0xFEFF);
    let buono = |c: &char| !c.is_control() && !invisibile(*c);
    s.chars().filter(buono).take(tetto).collect::<String>().trim().to_string()
}

fn ora_locale(utc: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(utc)
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| pulito(utc, 30))
}

/// Una riga del file; `None` = non e' uno scatto (l'intestazione, il riepilogo, una riga rotta).
pub fn leggi_riga(riga: &[u8]) -> Option<Scatto> {
    let r: Riga = serde_json::from_slice(riga).ok()?;
    let r = r.report.filter(|_| r.tipo == "report")?;
    let genere = match r.trigger.source.as_str() {
        "AUDIO_GLITCH" => Genere::Audio,
        "DWM_GLITCH" => Genere::Desktop,
        "FRAME_PACING_JUDDER" => Genere::Irregolare,
        _ => Genere::Fermo,
    };
    let prima = r.diagnoses.into_iter().next().unwrap_or_default();
    // il driver conta solo quando e' lui la causa: altrimenti e' sempre un pezzo di Windows
    let chi = if prima.hypothesis == "dpc_isr_spike" {
        prima.evidence.into_iter().next().map(|e| e.driver_module).unwrap_or_default()
    } else if r.attribution.tag == "EXTERNAL_CONTENTION" {
        r.attribution.process
    } else {
        String::new()
    };
    let numero = |n: Option<f64>| n.filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0);
    Some(Scatto {
        ora: ora_locale(&r.timestamp_utc),
        gioco: pulito(&r.trigger.target_process, 120),
        genere,
        ms: numero(r.trigger.duration_ms),
        causa: pulito(&prima.hypothesis, 80),
        certezza: numero(prima.confidence).min(1.0),
        chi: pulito(&chi, 120),
        caricamento: matches!(r.event_context.classification.as_str(), "LOADING_SCREEN" | "STATE_TRANSITION"),
        dettaglio: pulito(&prima.summary, 600),
    })
}

// --- la registrazione ----------------------------------------------------------------------------------

/// Dove scrive: l'ultima sessione soltanto.
pub fn file_sessione() -> PathBuf {
    ambiente::cartella_dati().join("scatti.jsonl")
}

/// Quella di prima, finche' la nuova non ha preso almeno uno scatto o non e' finita bene.
fn precedente() -> PathBuf {
    ambiente::cartella_dati().join("scatti.precedente.jsonl")
}

/// La nuova non e' partita: quella di prima torna al suo posto.
fn rimetti_precedente() {
    if precedente().is_file() {
        // sopra al file nuovo, che non ha dentro niente
        let _ = fs::rename(precedente(), file_sessione());
    }
}

/// Interrotti mentre si registrava (la corrente, Gestione attivita'), di registrazioni ne restano due: se la
/// nuova non ha preso niente vale quella di prima, altrimenti quella di prima non serve piu'.
fn ripara() {
    let ha_scatti = |f: File| io::BufReader::new(f).split(b'\n').map_while(Result::ok).any(|r| leggi_riga(&r).is_some());
    if !precedente().is_file() {
        return;
    }
    if File::open(file_sessione()).is_ok_and(ha_scatti) {
        let _ = fs::remove_file(precedente());
    } else {
        rimetti_precedente();
    }
}

/// La registrazione in corso, per chi deve fermarla senza averla in mano: chi la ferma, e se ha finito.
static IN_CORSO: Mutex<Option<(Arc<AtomicBool>, Arc<AtomicBool>)>> = Mutex::new(None);

/// Il programma sta per interrompersi senza passare dalla finestra: si ferma la registrazione, se c'e', e si
/// aspetta che le sessioni di Windows siano chiuse (altrimenti resterebbero aperte fino al riavvio).
pub fn ferma_e_aspetta() {
    let Some((ferma, finita)) = IN_CORSO.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
    ferma.store(true, Ordering::SeqCst);
    let da = Instant::now();
    while !finita.load(Ordering::SeqCst) && da.elapsed() < CHIUSURA * 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Le righe nuove di un file che un altro programma sta ancora scrivendo.
struct Lettore {
    file: PathBuf,
    letti: u64,
    /// l'inizio di una riga non ancora finita
    resto: Vec<u8>,
}

impl Lettore {
    fn nuovo(file: PathBuf) -> Self {
        Lettore { file, letti: 0, resto: Vec::new() }
    }

    /// Un pezzo per volta: vero = ce n'e' ancora.
    fn nuovi(&mut self, out: &mut Vec<Scatto>) -> bool {
        const PEZZO: u64 = 8 * 1024 * 1024;
        let letto = File::open(&self.file).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.letti))?;
            f.take(PEZZO).read_to_end(&mut self.resto)
        });
        let n = letto.unwrap_or(0) as u64;
        self.letti += n;
        let fine = self.resto.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let righe: Vec<u8> = self.resto.drain(..fine).collect();
        out.extend(righe.split(|b| *b == b'\n').filter_map(leggi_riga));
        if self.resto.len() as u64 > PEZZO {
            self.resto.clear(); // una riga cosi' lunga non e' sua
        }
        n == PEZZO
    }
}

/// Quello che arriva mentre registra.
#[derive(Debug)]
pub enum Evento {
    Scatti(Vec<Scatto>),
    /// Windows non gli da' tutti gli eventi: alcune cause non si vedranno
    Ridotto,
    /// si e' fermato da solo: troppi scatti, il resto della partita non c'e'
    Tetto,
    /// ha finito; con il motivo, se non l'ha fermato nessuno
    Fine(Result<(), String>),
}

/// Per i collaudi: cosa si lancia al posto di Stuttometer, dati i suoi argomenti.
pub type ComandoFinto = Arc<dyn Fn(&[String]) -> Command + Send + Sync>;

/// Una registrazione in corso, o la rilettura dell'ultima. Lasciata cadere si ferma, e aspetta che
/// Stuttometer abbia chiuso.
pub struct Registrazione {
    pub arriva: Receiver<Evento>,
    ferma: Arc<AtomicBool>,
    filo: Option<JoinHandle<()>>,
}

impl Registrazione {
    /// Comincia. `gioco` = il nome del programma (vuoto = tutti); se non e' ancora aperto lo aspetta.
    /// `sveglia` si chiama quando c'e' qualcosa da leggere.
    pub fn avvia(gioco: &str, sveglia: impl Fn() + Send + 'static) -> Result<Self, String> {
        if !permesso() {
            return Err(t("Servono i permessi di amministratore."));
        }
        let gioco = nome_valido(gioco)?;
        let sessione = file_sessione();
        let mut argomenti = vec![
            format!("--session-file={}", sessione.display()),
            format!("--max-reports={MASSIMO_SCATTI}"),
            "--redact".to_string(),
            "--redact-addresses".to_string(),
            "--quiet".to_string(),
        ];
        if !gioco.is_empty() {
            argomenti.push(format!("--target-process={gioco}"));
        }
        let (comando, bloccato) = match crate::innesto!("scatti.comando", ComandoFinto) {
            Some(finto) => (finto(&argomenti), None),
            None => {
                let manca = || tf("{0}: nessuna versione per questo computer", &[&STUTTOMETER.nome]);
                let (bloccato, vero) = controlla(&eseguibile(), STUTTOMETER.pronto().ok_or_else(manca)?.sha256).map_err(No::testo)?;
                let mut c = Command::new(vero);
                c.args(&argomenti).current_dir(crate::processo::cartella_di_sistema());
                (c, Some(bloccato))
            }
        };
        // aggiunge in fondo a quello che trova: si ricomincia da capo, ma quella di prima si butta solo se questa parte
        fs::create_dir_all(ambiente::cartella_dati()).map_err(|e| e.to_string())?;
        ripara();
        if let Err(e) = fs::rename(&sessione, precedente())
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(tf("non riesco a togliere {0}: {1}", &[&sessione.display(), &e]));
        }
        let processo = processo::Processo::avvia(comando).map_err(|e| {
            rimetti_precedente();
            e.to_string()
        })?;
        let finita = Arc::new(AtomicBool::new(false));
        let f = finita.clone();
        let r = Self::in_un_filo(move |ferma, manda| {
            let _bloccato = bloccato;
            registra(processo, Lettore::nuovo(sessione), ferma, manda, &sveglia);
            f.store(true, Ordering::SeqCst);
        })?;
        *IN_CORSO.lock().unwrap_or_else(PoisonError::into_inner) = Some((r.ferma.clone(), finita));
        Ok(r)
    }

    /// Rilegge l'ultima sessione; `None` = non ce n'e'.
    pub fn rileggi(sveglia: impl Fn() + Send + 'static) -> Option<Self> {
        ripara();
        let sessione = file_sessione();
        if !sessione.is_file() {
            return None;
        }
        Self::in_un_filo(move |ferma, manda| {
            tutti(&mut Lettore::nuovo(sessione), ferma, manda);
            let _ = manda.send(Evento::Fine(Ok(())));
            sveglia();
        })
        .ok()
    }

    fn in_un_filo(lavoro: impl FnOnce(&AtomicBool, &Sender<Evento>) + Send + 'static) -> Result<Self, String> {
        let (manda, arriva) = mpsc::channel();
        let ferma = Arc::new(AtomicBool::new(false));
        let f = ferma.clone();
        let filo = std::thread::Builder::new().name("organizer: scatti".into()).spawn(move || lavoro(&f, &manda));
        Ok(Registrazione { arriva, ferma, filo: Some(filo.map_err(|e| e.to_string())?) })
    }

    /// Chiede di smettere: la fine arriva fra gli eventi, un attimo dopo.
    pub fn ferma(&self) {
        self.ferma.store(true, Ordering::SeqCst);
    }

    pub fn in_chiusura(&self) -> bool {
        self.ferma.load(Ordering::SeqCst)
    }
}

impl Drop for Registrazione {
    fn drop(&mut self) {
        self.ferma();
        if let Some(filo) = self.filo.take() {
            let _ = filo.join();
        }
    }
}

/// Un nome di programma, non un percorso ne' un'opzione.
fn nome_valido(gioco: &str) -> Result<String, String> {
    let g = gioco.trim().trim_matches('"');
    let g = Path::new(g).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if g.chars().count() > 200 || g.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)) {
        return Err(tf("Nome del gioco non valido: {0}", &[&pulito(&g, 60)]));
    }
    Ok(g)
}

/// Manda tutto quello che c'e' gia' nel file. Vero = c'era qualcosa.
fn tutti(lettore: &mut Lettore, ferma: &AtomicBool, manda: &Sender<Evento>) -> bool {
    let mut qualcosa = false;
    loop {
        let mut scatti = Vec::new();
        let ancora = lettore.nuovi(&mut scatti);
        if !scatti.is_empty() {
            qualcosa = true;
            let _ = manda.send(Evento::Scatti(scatti));
        }
        if !ancora || ferma.load(Ordering::SeqCst) {
            return qualcosa;
        }
    }
}

fn registra(
    mut processo: processo::Processo,
    mut lettore: Lettore,
    ferma: &AtomicBool,
    manda: &Sender<Evento>,
    sveglia: &dyn Fn(),
) {
    let mai = AtomicBool::new(false);
    let (mut ridotto, mut presi) = (false, false);
    let mut chiesto: Option<Instant> = None;
    let fine = loop {
        // prima si guarda se e' finito, poi si legge: l'ultima riga non si perde
        let finito = processo.finito();
        let mut novita = tutti(&mut lettore, &mai, manda);
        presi |= novita;
        if !ridotto && processo.errori().contains("DEGRADED") {
            (ridotto, novita) = (true, true);
            let _ = manda.send(Evento::Ridotto);
        }
        if novita {
            sveglia();
        }
        if let Some(bene) = finito {
            // finito bene senza che glielo si sia chiesto: e' arrivato a MASSIMO_SCATTI
            if bene && chiesto.is_none() {
                let _ = manda.send(Evento::Tetto);
            }
            break if bene || chiesto.is_some() { Ok(()) } else { Err(motivo(&processo.errori())) };
        }
        match chiesto {
            None if ferma.load(Ordering::SeqCst) || lettore.letti > MASSIMO_BYTE => {
                if !ferma.load(Ordering::SeqCst) {
                    let _ = manda.send(Evento::Tetto);
                }
                processo.chiedi_fine();
                chiesto = Some(Instant::now());
            }
            Some(da) if da.elapsed() > CHIUSURA => {
                processo.uccidi();
                break Ok(());
            }
            _ => {}
        }
        // a chi lo ferma si risponde subito, anche a meta' dell'attesa
        let da = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(40));
            if chiesto.is_some() || ferma.load(Ordering::SeqCst) || da.elapsed() >= OGNI {
                break;
            }
        }
    };
    if fine.is_err() && !presi {
        rimetti_precedente();
    } else {
        let _ = fs::remove_file(precedente());
    }
    let _ = manda.send(Evento::Fine(fine));
    sveglia();
}

/// Perche' non e' partito, dalle righe che ha scritto (in inglese).
fn motivo(errori: &str) -> String {
    let righe = || errori.lines().map(str::trim).filter(|r| !r.is_empty());
    let riga = righe().rfind(|r| r.starts_with("error:")).or_else(|| righe().next_back()).unwrap_or_default();
    let riga = riga.trim_start_matches("error:").trim_start().trim_start_matches("[STUTTOMETER]");
    let riga = pulito(riga, 300);
    if riga.is_empty() { t("si è chiuso da solo") } else { riga }
}
