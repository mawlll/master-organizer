// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Impostazioni salvate, in `settings.json` nella cartella dei dati (lo stesso file di tema
//! e chiave TMDB). Tre livelli:
//! - generali: scelte che valgono per tutto il programma (lingua, avviso di versione, ricorda...);
//! - per sezione: preimpostazioni con un nome («foto delle vacanze») e gli ultimi valori usati;
//! - profili: una fotografia dei valori di TUTTE le sezioni, con un nome.
//!
//! I valori sono solo testo, numeri interi e si'/no: quello che torna dal file si controlla.
//!
//! Qui sta anche la parte «file» di `tema.py` ([`leggi_valore`], [`salva_valore`]): le chiavi in
//! cima al file come «tema», «lingua», «tmdb». La scelta del tema del sistema resta alla finestra.

mod json_python;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::ambiente;
use crate::{Errore, Esito, tf};

pub use json_python::dumps;

/// I valori di una sezione: {campo: testo | intero | si'/no}.
pub type Valori = Map<String, Value>;
/// {sezione: valori}, nell'ordine del file (o alfabetico, dove Python ordina).
pub type Sezioni = Vec<(String, Valori)>;

/// Le impostazioni generali e il loro valore di fabbrica (`GENERALI` di Python): il tipo del
/// valore di fabbrica e' anche l'unico tipo accettato.
pub const GENERALI: &[(&str, Generale)] =
    &[
        ("ricorda", Generale::SiNo(true)),
        ("avviso_versione", Generale::SiNo(true)),
        ("lingua", Generale::Testo("")),
        // i file «solo cloud» (OneDrive, iCloud...) non si leggono: leggerli li scarica
        ("salta_cloud", Generale::SiNo(true)),
        // avviso del sistema quando finisce un lavoro lungo con la finestra in secondo piano
        ("notifica_fine", Generale::SiNo(false)),
        // parte da solo all'accesso al computer (la scelta; la voce vera sta nel sistema)
        ("avvio_sistema", Generale::SiNo(false)),
        // minimizzando va nell'area di notifica (Windows e Mac)
        ("vassoio", Generale::SiNo(false)),
        // la X della finestra: «chiedi», «chiudi» o «vassoio»
        ("chiusura", Generale::Testo("chiedi")),
        // la versione dell'avviso sui giochi online e gli anti-cheat che e' stata accettata
        ("avviso_giochi", Generale::Testo("")),
    ];
pub const NOME_MAX: usize = 40;
pub const VOCI_MAX: usize = 60;
pub const TESTO_MAX: usize = 2000;

/// Il valore di fabbrica di un'impostazione generale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generale {
    SiNo(bool),
    Testo(&'static str),
}

impl Generale {
    fn valore(self) -> Value {
        match self {
            Generale::SiNo(b) => Value::Bool(b),
            Generale::Testo(s) => Value::String(s.to_string()),
        }
    }

    /// `isinstance(v, type(GENERALI[chiave]))`.
    fn stesso_tipo(self, v: &Value) -> bool {
        match self {
            Generale::SiNo(_) => v.is_boolean(),
            Generale::Testo(_) => v.is_string(),
        }
    }
}

fn di_fabbrica(chiave: &str) -> Option<Generale> {
    GENERALI.iter().find(|(k, _)| *k == chiave).map(|(_, g)| *g)
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("settings.json")
}

/// Il contenuto del file, se e' un dizionario JSON. `Err` = file rovinato (testo non UTF-8, JSON
/// rotto o troppo annidato: il «mille [» che in Python era `RecursionError`).
fn analizza(byte: &[u8]) -> Result<Value, ()> {
    let testo = std::str::from_utf8(byte).map_err(|_| ())?;
    serde_json::from_str::<Value>(testo).map_err(|_| ())
}

/// Tutto il file come dizionario; `{}` se manca, e' rotto o non e' un dizionario.
pub fn leggi() -> Valori {
    leggi_da(&file())
}

fn leggi_da(f: &Path) -> Valori {
    match fs::read(f).ok().and_then(|b| analizza(&b).ok()) {
        Some(Value::Object(m)) => m,
        _ => Valori::new(),
    }
}

/// Scrive una chiave lasciando stare le altre (tema, chiave TMDB). File rotto: se ne tiene
/// una copia e si riparte; file occupato: si rilancia, mai sovrascrivere a caso.
pub fn metti(chiave: &str, valore: Value) -> Esito<()> {
    scrivi_chiave(&file(), chiave, valore, false)?;
    Ok(())
}

/// Il cuore di `metti` (impostazioni.py) e di `salva_valore` (tema.py): stesse regole, cambia
/// solo `ensure_ascii` di `json.dumps` (tema.py lo lasciava acceso).
fn scrivi_chiave(f: &Path, chiave: &str, valore: Value, solo_ascii: bool) -> io::Result<()> {
    // una scrittura alla volta in questo processo (il controllo di versione scrive da un altro
    // filo): stesso file temporaneo, e leggi-cambia-scrivi non perde la chiave dell'altro
    static UNA_ALLA_VOLTA: Mutex<()> = Mutex::new(());
    let _turno = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    // collaudi: il file c'e' ma non si legge (occupato da un altro programma)
    let letto = match crate::innesto!("impostazioni.errore_lettura", io::ErrorKind) {
        Some(tipo) => Err(io::Error::from(tipo)),
        None => fs::read(f),
    };
    let mut dati = match letto {
        Ok(byte) => match analizza(&byte) {
            Ok(v) => v,
            Err(()) => {
                // rotto: se ne tiene una copia (os.replace: una copia vecchia si sostituisce), poi si riparte
                fs::rename(f, f.with_extension("broken"))?;
                Value::Object(Map::new())
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(e), // occupato, permessi: mai sovrascrivere chiave TMDB e altro
    };
    if !dati.is_object() {
        dati = Value::Object(Map::new());
    }
    if let Value::Object(m) = &mut dati {
        m.insert(chiave.to_string(), valore);
    }
    let tmp = f.with_file_name(format!("impostazioni.{}.tmp", std::process::id())); // mai un file scritto a meta'
    let testo = dumps(&dati, solo_ascii);
    if let Err(e) = scrivi_tmp(&tmp, testo.as_bytes()).and_then(|()| fs::rename(&tmp, f)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Scrive il file temporaneo (nostro) e, fuori da Windows, lo lascia leggere solo a chi lo
/// possiede: c'e' la chiave TMDB dell'utente.
fn scrivi_tmp(tmp: &Path, byte: &[u8]) -> io::Result<()> {
    fs::write(tmp, byte)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Un'impostazione generale; il valore di fabbrica se manca o ha la forma sbagliata.
/// Una chiave che non e' fra le generali da' `Value::Null` (in Python era un `KeyError`).
pub fn generale(chiave: &str) -> Value {
    let Some(fabbrica) = di_fabbrica(chiave) else {
        return Value::Null;
    };
    match leggi().get(chiave) {
        Some(v) if fabbrica.stesso_tipo(v) => v.clone(),
        _ => fabbrica.valore(),
    }
}

/// [`generale`] per le impostazioni si'/no.
pub fn generale_si_no(chiave: &str) -> bool {
    generale(chiave).as_bool().unwrap_or(false)
}

/// [`generale`] per le impostazioni di testo.
pub fn generale_testo(chiave: &str) -> String {
    generale(chiave).as_str().unwrap_or("").to_string()
}

pub fn metti_generale(chiave: &str, valore: Value) -> Esito<()> {
    match di_fabbrica(chiave) {
        Some(g) if g.stesso_tipo(&valore) => metti(chiave, valore),
        _ => Err(Errore::valore(tf("impostazione sconosciuta: {0}", &[&chiave]))),
    }
}

/// Gli spazi di `str.split()` di Python (anche i separatori 0x1c-0x1f, che Rust non conta).
fn spazio_python(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Il nome con gli spazi messi in ordine; errore se vuoto, troppo lungo o con caratteri di controllo.
pub fn nome_valido(nome: &str) -> Esito<String> {
    let n = nome.split(spazio_python).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
    if n.is_empty() || n.chars().count() > NOME_MAX || n.chars().any(|c| u32::from(c) < 32) {
        return Err(Errore::valore(tf("Nome: da 1 a {0} caratteri.", &[&NOME_MAX])));
    }
    Ok(n)
}

/// Solo {testo: testo | intero | si'/no}: il resto si scarta (file modificato a mano o rotto).
/// I testi si tagliano a [`TESTO_MAX`] caratteri.
pub fn valori_puliti(v: &Value) -> Valori {
    let Value::Object(m) = v else {
        return Valori::new();
    };
    let mut out = Valori::new();
    for (k, x) in m {
        let tenuto = match x {
            Value::String(s) => Value::String(s.chars().take(TESTO_MAX).collect()),
            Value::Bool(_) => x.clone(),
            Value::Number(n) if n.is_i64() || n.is_u64() => x.clone(),
            _ => continue,
        };
        out.insert(k.clone(), tenuto);
    }
    out
}

fn gruppo(chiave: &str) -> Map<String, Value> {
    match leggi().remove(chiave) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Le voci di un dizionario in ordine alfabetico senza maiuscole (`key=lambda x: x[0].lower()`),
/// a parita' nell'ordine del file.
fn in_ordine(m: Map<String, Value>) -> Vec<(String, Value)> {
    let mut voci: Vec<(String, Value)> = m.into_iter().collect();
    voci.sort_by_cached_key(|(n, _)| n.to_lowercase());
    voci
}

// --- per sezione -------------------------------------------------------------------------------

/// {nome: valori} della sezione, in ordine alfabetico.
pub fn preimpostate(sezione: &str) -> Sezioni {
    match gruppo("preimpostate").remove(sezione) {
        Some(Value::Object(g)) => in_ordine(g).into_iter().map(|(n, v)| (n, valori_puliti(&v))).collect(),
        _ => Vec::new(),
    }
}

pub fn salva_preimpostata(sezione: &str, nome: &str, valori: &Valori) -> Esito<()> {
    let nome = nome_valido(nome)?;
    let mut tutte = gruppo("preimpostate");
    let mut della = match tutte.get(sezione) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    if !della.contains_key(&nome) && della.len() >= VOCI_MAX {
        return Err(Errore::valore(tf(
            "Troppe preimpostazioni in questa sezione (massimo {0}): togline una.",
            &[&VOCI_MAX],
        )));
    }
    della.insert(nome, Value::Object(valori_puliti(&Value::Object(valori.clone()))));
    tutte.insert(sezione.to_string(), Value::Object(della));
    metti("preimpostate", Value::Object(tutte))
}

pub fn togli_preimpostata(sezione: &str, nome: &str) -> Esito<()> {
    let mut tutte = gruppo("preimpostate");
    let tolta = match tutte.get_mut(sezione) {
        // `pop(nome, None) is not None`: una voce che vale null non conta
        Some(Value::Object(della)) => della.shift_remove(nome).is_some_and(|v| !v.is_null()),
        _ => false,
    };
    if tolta {
        metti("preimpostate", Value::Object(tutte))?;
    }
    Ok(())
}

/// {sezione: valori} dell'ultima chiusura.
pub fn ultime() -> Sezioni {
    gruppo("ultime").into_iter().map(|(s, v)| (s, valori_puliti(&v))).collect()
}

pub fn salva_ultime(tutte: &[(String, Valori)]) -> Esito<()> {
    metti("ultime", Value::Object(sezioni_pulite(tutte)))
}

fn sezioni_pulite(tutte: &[(String, Valori)]) -> Map<String, Value> {
    let mut m = Map::new();
    for (s, v) in tutte {
        m.insert(s.clone(), Value::Object(valori_puliti(&Value::Object(v.clone()))));
    }
    m
}

// --- profili: tutte le sezioni insieme ---------------------------------------------------------

/// {nome: {sezione: valori}}, in ordine alfabetico.
pub fn profili() -> Vec<(String, Sezioni)> {
    let mut out = Vec::new();
    for (n, p) in in_ordine(gruppo("profili")) {
        if let Value::Object(p) = p {
            out.push((n, p.into_iter().map(|(s, v)| (s, valori_puliti(&v))).collect()));
        }
    }
    out
}

pub fn salva_profilo(nome: &str, tutte: &[(String, Valori)]) -> Esito<()> {
    let nome = nome_valido(nome)?;
    let mut p = gruppo("profili");
    if !p.contains_key(&nome) && p.len() >= VOCI_MAX {
        return Err(Errore::valore(tf("Troppi profili (massimo {0}): toglierne uno.", &[&VOCI_MAX])));
    }
    p.insert(nome, Value::Object(sezioni_pulite(tutte)));
    metti("profili", Value::Object(p))
}

pub fn togli_profilo(nome: &str) -> Esito<()> {
    let mut p = gruppo("profili");
    if p.shift_remove(nome).is_some_and(|v| !v.is_null()) {
        metti("profili", Value::Object(p))?;
    }
    Ok(())
}

// --- la parte «file» di tema.py ----------------------------------------------------------------

/// Una chiave in cima a `settings.json` come testo ("" se manca, e' vuota o il file e' rotto):
/// `str(d.get(chiave) or "")` di `tema.leggi_valore`.
pub fn leggi_valore(chiave: &str) -> String {
    leggi_valore_in(&ambiente::cartella_dati(), chiave)
}

/// [`leggi_valore`] con la cartella dei dati data (`tema.leggi_valore(cartella, chiave)`).
pub fn leggi_valore_in(cartella: &Path, chiave: &str) -> String {
    match leggi_da(&cartella.join("settings.json")).get(chiave) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => {
            if n.as_f64() == Some(0.0) {
                String::new()
            } else {
                json_python::numero(n)
            }
        }
        Some(Value::Array(a)) if a.is_empty() => String::new(),
        Some(Value::Object(o)) if o.is_empty() => String::new(),
        Some(altro) => dumps(altro, false),
    }
}

/// Scrive una chiave in cima a `settings.json` senza perdere le altre (`tema.salva_valore`).
pub fn salva_valore(chiave: &str, valore: &str) -> Esito<()> {
    salva_valore_in(&ambiente::cartella_dati(), chiave, valore)
}

/// [`salva_valore`] con la cartella dei dati data (`tema.salva_valore(cartella, chiave, valore)`).
pub fn salva_valore_in(cartella: &Path, chiave: &str, valore: &str) -> Esito<()> {
    scrivi_chiave(&cartella.join("settings.json"), chiave, Value::String(valore.to_string()), true)?;
    Ok(())
}

#[cfg(test)]
mod prove;
