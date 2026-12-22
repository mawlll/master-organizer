// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le operazioni che l'app chiede al nucleo. Ognuna riceve un JSON e restituisce un JSON:
//! `{"ok": true, ...}` oppure `{"ok": false, "errore": "testo"}`.
//!
//! - `avvia` {dati, casa, lingua}: la cartella dei dati dell'app e la memoria del telefono.
//! - `pc`: i PC abbinati. `abbina` {testo, nome}: il testo del QR mostrato dal PC.
//!   `togli_pc` {id}, `rinomina_pc` {id, nome}, `livello_pc` {id, livello}.
//! - `comando` {pc, richiesta}: un comando del protocollo con una risposta sola.
//! - `locale` {richiesta}: lo stesso comando eseguito sul telefono (Disco, Duplicati, Cestino...),
//!   solo nelle cartelle scelte con `condividi_locale` {cartella} (`togli_locale` {cartella}).
//! - `scarica` {pc, percorso, cartella}: un file del PC nella cartella del telefono.
//! - `carica` {pc, file, cartella}: un file del telefono nella cartella del PC.
//! - `backup` {pc, origini: [{percorso, nome}]}: il backup del telefono sul PC (solo cio' che manca);
//!   durante il giro `avanzamento` conta i file.
//! - `avanzamento`: byte fatti e totali del trasferimento in corso. `ferma`: lo interrompe (il
//!   parziale resta: la volta dopo si riprende da li').

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
use organizer_core::remoto::server::Gestore;
use organizer_core::remoto::strade::Livello;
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

type Esito = Result<Value, String>;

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
    let esito = serde_json::from_str::<Value>(richiesta).map_err(|_| "richiesta non valida".to_string()).and_then(|v| esegui(&v));
    let risposta = match esito {
        Ok(Value::Object(mut m)) => {
            m.insert("ok".into(), Value::Bool(true));
            Value::Object(m)
        }
        Ok(altro) => json!({"ok": true, "valore": altro}),
        Err(e) => json!({"ok": false, "errore": e}),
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
        "comando" => comando(testo(v, "pc")?, richiesta(v)?),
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
        "backup" => backup(testo(v, "pc")?, v.get("origini").and_then(Value::as_array).ok_or("manca origini")?),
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
        altro => Err(format!("operazione sconosciuta: {altro}")),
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

fn trova_pc(id: &str) -> Result<Pc, String> {
    elenco_pc().into_iter().find(|p| p.id == id).ok_or_else(|| "PC non trovato".to_string())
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

fn apri(pc: &Pc) -> Result<Canale<TcpStream>, String> {
    let c = Collegamento {
        chiave: da_esadecimale(&pc.chiave).ok_or("chiave del PC rovinata")?,
        codice: Vec::new(),
        indirizzi: pc.indirizzi.clone(),
        relay: pc.relay.clone(),
    };
    cliente::collega(&c, pc.livello, &chiavi()?, "", "").map_err(|_| "il PC non risponde: è acceso, con il Remoto attivo e sulla stessa rete?".to_string())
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

fn comando(id: &str, r: Richiesta) -> Esito {
    if trasferimento(&r) {
        return Err("per i file: scarica o carica".into());
    }
    let mut k = apri(&trova_pc(id)?)?;
    k.invia_json(&r).map_err(err)?;
    let risposta: Value = k.ricevi_json().map_err(err)?;
    Ok(json!({"risposta": risposta}))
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
    GestoreBase.gestisci(&d, r, &mut m).map_err(err)?;
    let risposta = m.uscita.into_iter().next().ok_or("nessuna risposta")?;
    Ok(json!({"risposta": risposta}))
}

// --- file ----------------------------------------------------------------------------------------

/// Il nome del file in fondo a un percorso del PC (con `\` o `/`).
fn nome_in_fondo(percorso: &str) -> &str {
    percorso.rsplit(['\\', '/']).next().unwrap_or(percorso)
}

fn errore_remoto(r: Risposta) -> String {
    match r {
        Risposta::Errore { messaggio, .. } => messaggio,
        altro => format!("risposta inattesa: {altro:?}"),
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

fn backup(id: &str, origini: &[Value]) -> Esito {
    let _uno = TRASFERIMENTO.try_lock().map_err(|_| "c'è già un trasferimento in corso")?;
    let origini = origini
        .iter()
        .map(|o| Ok(Origine { percorso: testo(o, "percorso")?.into(), nome: testo(o, "nome")?.to_string() }))
        .collect::<Result<Vec<_>, String>>()?;
    let pc = trova_pc(id)?;
    TOTALE.store(0, Ordering::SeqCst);
    FATTI.store(0, Ordering::SeqCst);
    let e = copia(
        || apri(&pc),
        &origini,
        &|| FERMA.load(Ordering::SeqCst),
        &|e| {
            TOTALE.store(e.totali, Ordering::SeqCst);
            FATTI.store(e.fatti, Ordering::SeqCst);
        },
    )?;
    Ok(json!({"fatti": e.fatti, "totali": e.totali, "byte": e.byte, "errori": e.errori, "fermato": e.fermato}))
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
