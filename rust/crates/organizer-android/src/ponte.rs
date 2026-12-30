// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le operazioni che l'app chiede al nucleo. Ognuna riceve un JSON e restituisce un JSON:
//! `{"ok": true, ...}` oppure `{"ok": false, "errore": "testo"}`, con un `codice` quando l'app deve distinguerlo:
//! `non_risponde`, `pc_non_trovato`, `fermata`, `comando_sconosciuto`.
//!
//! - `avvia` {dati, casa, lingua}: la cartella dei dati dell'app e la memoria del telefono.
//! - `pc`: i PC abbinati. `abbina` {testo, nome}: il testo del QR mostrato dal PC.
//!   `togli_pc` {id}, `rinomina_pc` {id, nome}, `livello_pc` {id, livello}.
//! - `comando` {pc, richiesta}: un comando del protocollo con una risposta sola.
//! - `pannello` {pc, richiesta}: come `comando`, col canale tenuto aperto fra una lettura e l'altra.
//!   `chiudi_pannello` {pc}.
//! - `attendi_gioco` {pc, noto, secondi}: il gioco aperto sul PC; torna quando non e' piu' quello di `noto`, o alla
//!   fine dei secondi. Il canale resta aperto per la domanda dopo. `ferma_attesa` {pc}: la interrompe.
//! - `locale` {richiesta}: lo stesso comando eseguito sul telefono (Disco, Duplicati, Cestino...),
//!   solo nelle cartelle scelte con `condividi_locale` {cartella} (`togli_locale` {cartella}).
//! - `scarica` {pc, percorso, cartella}: un file del PC nella cartella del telefono.
//! - `carica` {pc, file, cartella}: un file del telefono nella cartella del PC.
//! - `backup` {pc, origini: [{percorso, nome}]}: il backup del telefono sul PC (solo cio' che manca);
//!   durante il giro `avanzamento` conta i file.
//! - `avanzamento`: byte fatti e totali del trasferimento in corso. `ferma`: lo interrompe (il
//!   parziale resta: la volta dopo si riprende da li').

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use organizer_core::ambiente;
use organizer_core::remoto::canale::{Canale, DATI, Flusso, JSON, MASSIMO_PEZZO};
use organizer_core::remoto::chiavi::Chiavi;
use organizer_core::remoto::comandi::{self, GestoreBase};
use organizer_core::remoto::condivisione::{impronta_file, nome_accettabile};
use organizer_core::remoto::dispositivi::Dispositivo;
use organizer_core::remoto::invito::Collegamento;
use organizer_core::remoto::protocollo::{Richiesta, Risposta};
use organizer_core::remoto::server::{Contesto, Gestore};
use organizer_core::remoto::strade::{Livello, Strada, strada};
use organizer_core::remoto::telefono_invio::{Origine, copia};
use organizer_core::remoto::{cliente, da_esadecimale, in_esadecimale};

/// PC abbinati al massimo.
const MASSIMO_PC: usize = 16;
const PARZIALE: &str = ".organizer-parziale";

static FATTI: AtomicU64 = AtomicU64::new(0);
static TOTALE: AtomicU64 = AtomicU64::new(0);
static FERMA: AtomicBool = AtomicBool::new(false);
/// Un solo trasferimento alla volta (l'avanzamento e' uno).
static TRASFERIMENTO: Mutex<()> = Mutex::new(());
/// Il file dei PC si legge e si scrive uno alla volta.
static ELENCO: Mutex<()> = Mutex::new(());

type Esito = Result<Value, Guasto>;

/// Un errore per chi legge, col codice per l'app quando serve.
#[derive(Debug, Default)]
pub struct Guasto {
    testo: String,
    codice: &'static str,
}

impl<T: Into<String>> From<T> for Guasto {
    fn from(testo: T) -> Self {
        Guasto { testo: testo.into(), codice: "" }
    }
}

impl Guasto {
    fn con(codice: &'static str, testo: &str) -> Self {
        Guasto { testo: testo.into(), codice }
    }
}

/// Un PC abbinato.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pc {
    /// i primi 16 caratteri della chiave: basta a distinguerli
    pub id: String,
    pub nome: String,
    /// la chiave pubblica del PC, in esadecimale
    pub chiave: String,
    pub indirizzi: Vec<String>,
    #[serde(default)]
    pub relay: Option<String>,
    #[serde(default)]
    pub livello: Livello,
}

/// Esegue un'operazione. Non va mai in errore: un problema diventa `{"ok": false, "errore": ...}`.
pub fn chiama(richiesta: &str) -> String {
    let esito = serde_json::from_str::<Value>(richiesta).map_err(|_| "richiesta non valida".into()).and_then(|v| esegui(&v));
    let risposta = match esito {
        Ok(Value::Object(mut m)) => {
            m.insert("ok".into(), Value::Bool(true));
            Value::Object(m)
        }
        Ok(altro) => json!({"ok": true, "valore": altro}),
        Err(e) if e.codice.is_empty() => json!({"ok": false, "errore": e.testo}),
        Err(e) => json!({"ok": false, "errore": e.testo, "codice": e.codice}),
    };
    risposta.to_string()
}

fn testo<'a>(v: &'a Value, campo: &str) -> Result<&'a str, String> {
    v.get(campo).and_then(Value::as_str).ok_or_else(|| format!("manca {campo}"))
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn esegui(v: &Value) -> Esito {
    match testo(v, "op")? {
        "avvia" => avvia(v),
        "pc" => Ok(json!({"pc": elenco_pc()})),
        "abbina" => abbina(testo(v, "testo")?, testo(v, "nome")?),
        "togli_pc" => cambia_pc(testo(v, "id")?, |_| None),
        "rinomina_pc" => {
            let nome = testo(v, "nome")?.trim().chars().take(60).collect::<String>();
            cambia_pc(testo(v, "id")?, |mut p| {
                if !nome.is_empty() {
                    p.nome.clone_from(&nome);
                }
                Some(p)
            })
        }
        "livello_pc" => {
            let livello: Livello = serde_json::from_value(v.get("livello").cloned().unwrap_or_default()).map_err(err)?;
            cambia_pc(testo(v, "id")?, |mut p| {
                p.livello = livello;
                Some(p)
            })
        }
        "comando" => comando(testo(v, "pc")?, &richiesta(v)?),
        "pannello" => pannello(testo(v, "pc")?, &richiesta(v)?),
        "negozio" => negozio(testo(v, "pc")?, &richiesta(v)?),
        "chiudi_pannello" => {
            linea(Uso::Pannello, testo(v, "pc")?).chiudi();
            linea(Uso::Negozio, testo(v, "pc")?).chiudi();
            Ok(json!({}))
        }
        "attendi_gioco" => {
            let secondi = v.get("secondi").and_then(Value::as_u64).unwrap_or(0).min(300);
            attendi_gioco(testo(v, "pc")?, testo(v, "noto")?, secondi as u32)
        }
        "ferma_attesa" => {
            linea(Uso::Attesa, testo(v, "pc")?).ferma();
            Ok(json!({}))
        }
        "locale" => locale(richiesta(v)?),
        "condividi_locale" => {
            comandi::aggiungi_radice(Path::new(testo(v, "cartella")?)).map_err(err)?;
            Ok(json!({}))
        }
        "togli_locale" => {
            comandi::togli_radice(Path::new(testo(v, "cartella")?)).map_err(err)?;
            Ok(json!({}))
        }
        "scarica" => scarica(testo(v, "pc")?, testo(v, "percorso")?, Path::new(testo(v, "cartella")?)),
        "carica" => carica(testo(v, "pc")?, Path::new(testo(v, "file")?), testo(v, "cartella")?),
        "backup" => backup(testo(v, "pc")?, v.get("origini").and_then(Value::as_array).ok_or("manca origini")?, v.get("assenti")),
        "avanzamento" => Ok(json!({"fatti": FATTI.load(Ordering::SeqCst), "totale": TOTALE.load(Ordering::SeqCst)})),
        // il giro di backup azzera «ferma» all'inizio, non dopo aver preparato i dati
        "backup_inizio" => {
            FERMA.store(false, Ordering::SeqCst);
            Ok(json!({}))
        }
        "ferma" => {
            FERMA.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        altro => Err(format!("operazione sconosciuta: {altro}").into()),
    }
}

fn richiesta(v: &Value) -> Result<Richiesta, String> {
    serde_json::from_value(v.get("richiesta").cloned().unwrap_or_default()).map_err(|_| "comando non valido".to_string())
}

fn avvia(v: &Value) -> Esito {
    let dati = Path::new(testo(v, "dati")?);
    if !ambiente::portatile() && !ambiente::usa_cartella_portatile(dati) {
        return Err("la cartella dei dati non si può usare".into());
    }
    // la «casa» e' la memoria del telefono: il Cestino dell'app sta li' (spostare e' un attimo)
    if let Some(c) = v.get("casa").and_then(Value::as_str) {
        ambiente::forza_casa(Some(Path::new(c)));
    }
    if let Some(m) = v.get("modello").and_then(Value::as_str) {
        organizer_core::remoto::canale::imposta_modello(m);
    }
    let lingua = organizer_core::lingua::imposta(v.get("lingua").and_then(Value::as_str));
    Ok(json!({"versione": organizer_core::VERSIONE, "lingua": lingua}))
}

// --- i PC abbinati ------------------------------------------------------------------------------

fn file_pc() -> PathBuf {
    ambiente::cartella_dati().join("telefono").join("pc.json")
}

pub fn elenco_pc() -> Vec<Pc> {
    fs::read(file_pc()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn salva_pc(v: &[Pc]) -> Result<(), String> {
    let f = file_pc();
    if let Some(c) = f.parent() {
        fs::create_dir_all(c).map_err(err)?;
    }
    let byte = serde_json::to_vec_pretty(v).map_err(err)?;
    let tmp = f.with_extension("tmp");
    fs::write(&tmp, byte).map_err(err)?;
    fs::rename(&tmp, &f).map_err(err)
}

fn trova_pc(id: &str) -> Result<Pc, Guasto> {
    elenco_pc().into_iter().find(|p| p.id == id).ok_or_else(|| Guasto::con("pc_non_trovato", "PC non trovato"))
}

/// Cambia (o toglie, se `f` da' None) un PC.
fn cambia_pc(id: &str, f: impl FnOnce(Pc) -> Option<Pc>) -> Esito {
    let _g = ELENCO.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = elenco_pc();
    let i = v.iter().position(|p| p.id == id).ok_or("PC non trovato")?;
    let p = v.remove(i);
    if let Some(nuovo) = f(p) {
        v.insert(i, nuovo);
    }
    salva_pc(&v)?;
    Ok(json!({"pc": v}))
}

fn chiavi() -> Result<Chiavi, String> {
    Chiavi::del_servizio().map_err(err)
}

fn apri(pc: &Pc) -> Result<Canale<TcpStream>, Guasto> {
    let c = Collegamento {
        chiave: da_esadecimale(&pc.chiave).ok_or("chiave del PC rovinata")?,
        codice: Vec::new(),
        indirizzi: pc.indirizzi.clone(),
        relay: pc.relay.clone(),
    };
    cliente::collega(&c, pc.livello, &chiavi()?, "", "").map_err(|_| Guasto::con("non_risponde", "il PC non risponde: è acceso, con il Remoto attivo e sulla stessa rete?"))
}

fn abbina(qr: &str, nome: &str) -> Esito {
    let c = Collegamento::analizza(qr.trim()).map_err(err)?;
    let mie = chiavi()?;
    let mut k = cliente::collega(&c, Livello::Automatico, &mie, nome, &in_esadecimale(&c.codice))
        .map_err(|_| "abbinamento non riuscito: il QR è scaduto o il PC non è raggiungibile".to_string())?;
    // il primo comando subito: il PC aspetta pochi secondi
    k.invia_json(&Richiesta::Stato).map_err(err)?;
    let sistema = match k.ricevi_json::<Risposta>().map_err(err)? {
        Risposta::Stato(s) => s.sistema,
        _ => String::new(),
    };
    let chiave = in_esadecimale(&c.chiave);
    let pc = Pc {
        id: chiave.chars().take(16).collect(),
        nome: if sistema.is_empty() { "PC".into() } else { format!("PC {sistema}") },
        chiave,
        indirizzi: c.indirizzi,
        relay: c.relay,
        livello: Livello::Automatico,
    };
    let _g = ELENCO.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<Pc> = elenco_pc().into_iter().filter(|p| p.chiave != pc.chiave).collect();
    if v.len() >= MASSIMO_PC {
        return Err("troppi PC abbinati: togline uno".into());
    }
    v.push(pc.clone());
    salva_pc(&v)?;
    Ok(json!({"pc": pc}))
}

// --- comandi -------------------------------------------------------------------------------------

fn trasferimento(r: &Richiesta) -> bool {
    matches!(r, Richiesta::Scarica { .. } | Richiesta::Carica { .. })
}

fn comando(id: &str, r: &Richiesta) -> Esito {
    if trasferimento(r) {
        return Err("per i file: scarica o carica".into());
    }
    let mut k = apri(&trova_pc(id)?)?;
    k.invia_json(r).map_err(err)?;
    let risposta: Value = k.ricevi_json().map_err(err)?;
    Ok(json!({"risposta": risposta}))
}

// --- canali che restano aperti ---------------------------------------------------------------------

/// A cosa serve un canale tenuto aperto: l'attesa e il pannello non si aspettano a vicenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Uso {
    Attesa,
    Pannello,
    Negozio,
}

/// Un canale verso un PC che resta aperto fra una domanda e l'altra: aprirne uno ogni secondo costa a tutti e due.
#[derive(Default)]
struct Linea {
    canale: Mutex<Option<Canale<TcpStream>>>,
    /// lo stesso collegamento, per chiuderlo da un altro filo mentre si aspetta
    presa: Mutex<Option<TcpStream>>,
    fermata: AtomicBool,
}

static LINEE: Mutex<BTreeMap<(Uso, String), Arc<Linea>>> = Mutex::new(BTreeMap::new());

fn linea(uso: Uso, id: &str) -> Arc<Linea> {
    let mut l = LINEE.lock().unwrap_or_else(|e| e.into_inner());
    // un PC che non c'e' piu' non lascia niente qui
    if l.len() > 2 * MASSIMO_PC {
        l.retain(|_, x| Arc::strong_count(x) > 1);
    }
    Arc::clone(l.entry((uso, id.to_string())).or_default())
}

impl Linea {
    /// Una domanda e la sua risposta. Un canale di prima puo' essere caduto senza che si sappia: se non va se ne apre
    /// uno nuovo, una volta sola.
    fn chiedi(&self, id: &str, r: &Richiesta, tempo: Duration) -> Result<Value, Guasto> {
        let mut c = self.canale.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.fermata.load(Ordering::SeqCst) {
                *c = None;
                return Err(Guasto::con("fermata", "fermata"));
            }
            let nuovo = c.is_none();
            if nuovo {
                let k = apri(&trova_pc(id)?)?;
                *self.presa.lock().unwrap_or_else(|e| e.into_inner()) = k.flusso().try_clone().ok();
                *c = Some(k);
                // fermata mentre si apriva: chi l'ha chiesto non aveva ancora niente da chiudere
                if self.fermata.load(Ordering::SeqCst) {
                    continue;
                }
            }
            let Some(k) = c.as_mut() else { continue };
            let esito = k.invia_json(r).and_then(|()| self.arriva(k, tempo)).and_then(|()| k.ricevi_json::<Value>());
            match esito {
                Ok(v) => return Ok(v),
                Err(_) => {
                    *c = None;
                    if nuovo && !self.fermata.load(Ordering::SeqCst) {
                        return Err(Guasto::con("non_risponde", "il PC non risponde: è acceso, con il Remoto attivo e sulla stessa rete?"));
                    }
                }
            }
        }
    }

    /// Aspetta che la risposta cominci ad arrivare. Sul telefono in un colpo solo: chiudere il collegamento sveglia chi
    /// legge, e un'attesa a pezzetti sveglierebbe il processore per niente. Windows (i collaudi) non si sveglia.
    fn arriva(&self, k: &mut Canale<TcpStream>, tempo: Duration) -> io::Result<()> {
        let fine = Instant::now() + tempo;
        let passo = if cfg!(windows) { Duration::from_millis(100) } else { tempo };
        k.attesa(passo.min(tempo))?;
        loop {
            match k.flusso().peek(&mut [0]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => return k.attesa(Duration::from_secs(10)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err(e),
                Err(_) if Instant::now() < fine && !self.fermata.load(Ordering::SeqCst) => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn ferma(&self) {
        self.fermata.store(true, Ordering::SeqCst);
        self.stacca();
    }

    /// Chi sta aspettando si accorge subito che il collegamento non c'e' piu'.
    fn stacca(&self) {
        if let Some(s) = self.presa.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    fn chiudi(&self) {
        self.stacca();
        // una lettura in corso lo toglie da sola quando si accorge
        if let Ok(mut c) = self.canale.try_lock() {
            *c = None;
        }
    }
}

fn pannello(id: &str, r: &Richiesta) -> Esito {
    if trasferimento(r) || r.lunga() {
        return Err("non dal pannello".into());
    }
    Ok(json!({"risposta": linea(Uso::Pannello, id).chiedi(id, r, Duration::from_secs(10))?}))
}

/// Negozio e build della pagina del gioco: un canale a parte, cosi' chi legge la partita non aspetta. La prima volta il
/// PC puo' doversi scaricare il catalogo: il tempo e' lungo.
fn negozio(id: &str, r: &Richiesta) -> Esito {
    if !matches!(r, Richiesta::Negozio { .. } | Richiesta::NegozioIcone { .. } | Richiesta::Build { .. } | Richiesta::BuildCampione { .. } | Richiesta::Storico { .. } | Richiesta::Obiettivi { .. }) {
        return Err("non dal negozio".into());
    }
    Ok(json!({"risposta": linea(Uso::Negozio, id).chiedi(id, r, Duration::from_secs(60))?}))
}

fn attendi_gioco(id: &str, noto: &str, secondi: u32) -> Esito {
    let l = linea(Uso::Attesa, id);
    l.fermata.store(false, Ordering::SeqCst);
    let r = Richiesta::GiocoAperto { noto: noto.into(), attendi: secondi };
    let v = l.chiedi(id, &r, Duration::from_secs(u64::from(secondi) + 15))?;
    match serde_json::from_value::<Risposta>(v) {
        Ok(Risposta::GiocoAperto(g)) => {
            tieni_indirizzi(id, &g.indirizzi);
            Ok(json!({"segno": g.segno, "gioco": g.gioco, "sempre": g.sempre}))
        }
        // un Organizer di prima, o senza i giochi
        Ok(Risposta::Errore { codice, messaggio }) if codice == "comando_sconosciuto" || codice == "non_disponibile" => {
            Err(Guasto { testo: messaggio, codice: "comando_sconosciuto" })
        }
        Ok(altro) => Err(errore_remoto(altro)),
        Err(_) => Err("risposta inattesa dal PC".into()),
    }
}

/// Il PC dice dove ascolta adesso: se si aggiunge una strada (Tailscale) o ne cambia una mentre l'altra regge, il
/// telefono la impara senza rifare il QR. Solo indirizzi di casa o di Tailscale, come nel QR. Di una strada che adesso
/// manca (Tailscale che parte dopo il Remoto) si tengono quelli di prima: fuori casa puo' essere l'unica.
fn tieni_indirizzi(id: &str, detti: &[String]) {
    let Ok(prima) = trova_pc(id).map(|p| p.indirizzi) else { return };
    let buoni = uniti(detti, &prima);
    if buoni == prima {
        return;
    }
    let _ = cambia_pc(id, |mut p| {
        p.indirizzi = buoni;
        Some(p)
    });
}

pub(crate) fn uniti(detti: &[String], prima: &[String]) -> Vec<String> {
    let con_strada = |v: &[String]| -> Vec<(Strada, String)> {
        v.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).filter_map(|a| Some((strada(&a.ip())?, a.to_string()))).collect()
    };
    let nuovi = con_strada(detti);
    if nuovi.is_empty() {
        return prima.to_vec();
    }
    let vecchi = con_strada(prima).into_iter().filter(|(s, _)| !nuovi.iter().any(|(n, _)| n == s));
    let mut tutti: Vec<(Strada, String)> = nuovi.iter().cloned().chain(vecchi).collect();
    // otto al massimo, e se sono troppi (le reti di Docker) si tagliano quelli di casa; poi casa davanti
    tutti.sort_by_key(|(s, _)| *s == Strada::Casa);
    tutti.truncate(8);
    tutti.sort_by_key(|(s, _)| *s == Strada::Tailscale);
    tutti.into_iter().map(|(_, a)| a).collect()
}

/// Il flusso del telefono con se stesso: le risposte restano in memoria.
#[derive(Default)]
struct Memoria {
    uscita: Vec<Value>,
}

impl Flusso for Memoria {
    fn invia(&mut self, tipo: u8, dati: &[u8]) -> io::Result<()> {
        if tipo == JSON {
            self.uscita.push(serde_json::from_slice(dati).map_err(io::Error::other)?);
        }
        Ok(())
    }

    fn ricevi(&mut self) -> io::Result<(u8, Vec<u8>)> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

fn locale(r: Richiesta) -> Esito {
    if trasferimento(&r) {
        return Err("non serve sul telefono".into());
    }
    let d = Dispositivo { nome: "Questo telefono".into(), chiave: String::new(), aggiunto: 0, ultimo: 0, revocato: false, modello: String::new() };
    let mut m = Memoria::default();
    let c = Contesto { basta: &|_| false, indirizzi: &Vec::new, sempre: false };
    GestoreBase.gestisci(&d, r, &mut m, &c).map_err(err)?;
    let risposta = m.uscita.into_iter().next().ok_or("nessuna risposta")?;
    Ok(json!({"risposta": risposta}))
}

// --- file ----------------------------------------------------------------------------------------

/// Il nome del file in fondo a un percorso del PC (con `\` o `/`).
fn nome_in_fondo(percorso: &str) -> &str {
    percorso.rsplit(['\\', '/']).next().unwrap_or(percorso)
}

fn errore_remoto(r: Risposta) -> Guasto {
    match r {
        Risposta::Errore { messaggio, .. } => messaggio.into(),
        altro => format!("risposta inattesa: {altro:?}").into(),
    }
}

fn inizia_trasferimento(totale: u64, fatti: u64) {
    FERMA.store(false, Ordering::SeqCst);
    TOTALE.store(totale, Ordering::SeqCst);
    FATTI.store(fatti, Ordering::SeqCst);
}

fn scarica(id: &str, percorso: &str, cartella: &Path) -> Esito {
    let _uno = TRASFERIMENTO.try_lock().map_err(|_| "c'è già un trasferimento in corso")?;
    if !cartella.is_dir() {
        return Err("la cartella del telefono non c'è".into());
    }
    let nome = nome_accettabile(nome_in_fondo(percorso)).ok_or("nome del file non valido")?;
    let parziale = cartella.join(format!("{nome}{PARZIALE}"));
    let pc = trova_pc(id)?;
    let mut k = apri(&pc)?;
    let mut gia = fs::metadata(&parziale).map(|m| m.len()).unwrap_or(0);
    k.invia_json(&Richiesta::Scarica { percorso: percorso.into(), da_byte: gia }).map_err(err)?;
    let (byte, da_byte) = match k.ricevi_json::<Risposta>().map_err(err)? {
        Risposta::Invio { byte, da_byte, .. } => (byte, da_byte),
        // il parziale e' di un file diverso (piu' lungo del file vero): si riparte da capo
        Risposta::Errore { codice, .. } if codice == "ripresa_non_valida" => {
            let _ = fs::remove_file(&parziale);
            gia = 0;
            k = apri(&pc)?;
            k.invia_json(&Richiesta::Scarica { percorso: percorso.into(), da_byte: 0 }).map_err(err)?;
            match k.ricevi_json::<Risposta>().map_err(err)? {
                Risposta::Invio { byte, da_byte, .. } => (byte, da_byte),
                altro => return Err(errore_remoto(altro)),
            }
        }
        altro => return Err(errore_remoto(altro)),
    };
    if da_byte != gia {
        return Err("risposta inattesa dal PC".into());
    }
    let mut out = OpenOptions::new().create(true).write(true).truncate(false).open(&parziale).map_err(err)?;
    out.set_len(da_byte).map_err(err)?;
    out.seek(SeekFrom::Start(da_byte)).map_err(err)?;
    inizia_trasferimento(byte, da_byte);
    let mut ricevuti = da_byte;
    while ricevuti < byte {
        if FERMA.load(Ordering::SeqCst) {
            return Err("fermato: la prossima volta riprende da qui".into());
        }
        let (tipo, dati) = k.ricevi().map_err(err)?;
        if tipo != DATI {
            let r: Risposta = serde_json::from_slice(&dati).map_err(err)?;
            return Err(errore_remoto(r));
        }
        if ricevuti + dati.len() as u64 > byte {
            drop(out);
            let _ = fs::remove_file(&parziale);
            return Err("il PC ha mandato più dati del previsto".into());
        }
        out.write_all(&dati).map_err(err)?;
        ricevuti += dati.len() as u64;
        FATTI.store(ricevuti, Ordering::SeqCst);
    }
    out.sync_all().map_err(err)?;
    drop(out);
    let atteso = match k.ricevi_json::<Risposta>().map_err(err)? {
        Risposta::FineInvio { sha256 } => sha256,
        altro => return Err(errore_remoto(altro)),
    };
    if !impronta_file(&parziale).map_err(err)?.eq_ignore_ascii_case(&atteso) {
        let _ = fs::remove_file(&parziale);
        return Err("il file arrivato non corrisponde: riprova".into());
    }
    let dest = organizer_core::sicuro::nome_libero(&cartella.join(&nome), None);
    organizer_core::sicuro::rinomina_esclusiva(&parziale, &dest).map_err(err)?;
    Ok(json!({"file": dest.to_string_lossy()}))
}

fn backup(id: &str, origini: &[Value], assenti: Option<&Value>) -> Esito {
    let _uno = TRASFERIMENTO.try_lock().map_err(|_| "c'è già un trasferimento in corso")?;
    let origini = origini
        .iter()
        .map(|o| Ok(Origine { percorso: testo(o, "percorso")?.into(), nome: testo(o, "nome")?.to_string() }))
        .collect::<Result<Vec<_>, String>>()?;
    let assenti: Vec<String> =
        assenti.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let pc = trova_pc(id)?;
    TOTALE.store(0, Ordering::SeqCst);
    FATTI.store(0, Ordering::SeqCst);
    let e = copia(
        || apri(&pc).map_err(|e| e.testo),
        &origini,
        &assenti,
        &|| FERMA.load(Ordering::SeqCst),
        &|e| {
            TOTALE.store(e.totali, Ordering::SeqCst);
            FATTI.store(e.fatti, Ordering::SeqCst);
        },
    )?;
    Ok(json!({"fatti": e.fatti, "totali": e.totali, "byte": e.byte, "errori": e.errori, "fermato": e.fermato, "assenti": assenti}))
}

fn carica(id: &str, file: &Path, cartella: &str) -> Esito {
    let _uno = TRASFERIMENTO.try_lock().map_err(|_| "c'è già un trasferimento in corso")?;
    let m = fs::symlink_metadata(file).map_err(err)?;
    if !m.is_file() {
        return Err("non è un file".into());
    }
    let nome = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let nome = nome_accettabile(&nome).ok_or("nome del file non valido per il PC")?;
    let byte = m.len();
    inizia_trasferimento(byte, 0);
    let sha256 = impronta_file(file).map_err(err)?;
    let mut k = apri(&trova_pc(id)?)?;
    k.invia_json(&Richiesta::Carica { cartella: cartella.into(), nome, byte, sha256 }).map_err(err)?;
    let da_byte = match k.ricevi_json::<Risposta>().map_err(err)? {
        Risposta::Pronto { da_byte } => da_byte,
        altro => return Err(errore_remoto(altro)),
    };
    let mut f = File::open(file).map_err(err)?;
    f.seek(SeekFrom::Start(da_byte)).map_err(err)?;
    FATTI.store(da_byte, Ordering::SeqCst);
    let mut buf = vec![0u8; MASSIMO_PEZZO];
    let mut mandati = da_byte;
    while mandati < byte {
        if FERMA.load(Ordering::SeqCst) {
            return Err("fermato: la prossima volta riprende da qui".into());
        }
        let quanti = usize::try_from((byte - mandati).min(MASSIMO_PEZZO as u64)).unwrap_or(MASSIMO_PEZZO);
        let n = f.read(buf.get_mut(..quanti).unwrap_or_default()).map_err(err)?;
        if n == 0 {
            return Err("il file è cambiato durante l'invio".into());
        }
        k.invia(DATI, buf.get(..n).unwrap_or_default()).map_err(err)?;
        mandati += n as u64;
        FATTI.store(mandati, Ordering::SeqCst);
    }
    match k.ricevi_json::<Risposta>().map_err(err)? {
        Risposta::Ricevuto { percorso } => Ok(json!({"file": percorso})),
        altro => Err(errore_remoto(altro)),
    }
}
