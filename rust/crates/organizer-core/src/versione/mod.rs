// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Avviso di versione nuova: al massimo una volta al giorno legge un piccolo file dal sito
//! (`versione.json`) e dice se c'e' una versione piu' recente. Non manda niente: nessun dato,
//! nessun identificativo; il sito vede solo quello che vede di ogni visita. Si spegne dalle
//! Impostazioni. Scarica e installa solo se chi lo usa dice si' (vedi [`aggiorna`]: file firmato).

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::Value;

use crate::rete::{self, Richiesta, Rimandi};
use crate::{ambiente, impostazioni};

pub const INDIRIZZO: &str = "https://master-organizer.multiutility.space/versione.json";
pub const PAGINA: &str = "https://master-organizer.multiutility.space/";
pub const TETTO: usize = 16384;
/// Secondi fra un controllo e l'altro.
pub const OGNI: u64 = 24 * 3600;
pub const SISTEMI: [&str; 4] = ["windows", "linux", "mac-arm64", "mac-x86_64"];

// `\d` di Python e' anche le cifre di altre scritture: qui solo 0-9 (vedi il rapporto)
#[allow(clippy::unwrap_used)] // espressioni fisse, provate dai collaudi
static VERSIONE_OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\z").unwrap());
#[allow(clippy::unwrap_used)]
static SHA_OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9a-f]{64}\z").unwrap());

/// Una versione trovata sul sito: il numero, le impronte SHA-256 {sistema: impronta} e le firme
/// dei file per l'aggiornamento {tipo: firma Ed25519} (vedi [`aggiorna::Tipo::chiave`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Risposta {
    pub versione: String,
    pub sha256: BTreeMap<String, String>,
    pub firme: BTreeMap<String, Vec<u8>>,
}

/// La funzione finta dei collaudi al posto di [`scarica`] (`mock.patch.object(versione, "scarica")`).
pub type ScaricaFinto = Arc<dyn Fn(&str) -> Option<Risposta> + Send + Sync>;

/// `int(x)` di Python per un pezzo di versione: spazi intorno, segno, «_» fra le cifre.
fn intero(pezzo: &str) -> Option<i128> {
    let t = pezzo.trim();
    let (negativo, cifre) = match t.strip_prefix('-') {
        Some(resto) => (true, resto),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if cifre.is_empty() || cifre.starts_with('_') || cifre.ends_with('_') || cifre.contains("__") {
        return None;
    }
    let pulite: String = cifre.chars().filter(|c| *c != '_').collect();
    if !pulite.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n: i128 = pulite.parse().ok()?;
    Some(if negativo { -n } else { n })
}

/// I numeri di una versione («0.10.0» = [0, 10, 0]); `None` se un pezzo non e' un numero.
pub fn numeri(v: &str) -> Option<Vec<i128>> {
    v.split('.').map(intero).collect()
}

/// True se `trovata` e' piu' nuova di `attuale`: numeri, non testo (10 > 9).
pub fn piu_nuova(trovata: &str, attuale: &str) -> bool {
    match (numeri(trovata), numeri(attuale)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Il processore della macchina come lo dice `platform.machine()` sul Mac («arm64», «x86_64»).
pub(crate) fn macchina() -> String {
    if let Some(finta) = crate::innesto!("versione.macchina", String) {
        return finta;
    }
    match std::env::consts::ARCH {
        "aarch64" => "arm64".to_string(),
        altro => altro.to_string(),
    }
}

/// Quale impronta di versione.json vale per questo programma (i .dmg del Mac sono due).
pub fn chiave_sistema() -> &'static str {
    if ambiente::mac() {
        return if macchina() == "arm64" { "mac-arm64" } else { "mac-x86_64" };
    }
    if ambiente::windows() {
        return "windows";
    }
    "linux"
}

/// {"versione", "sha256": {sistema: impronta}} se la risposta ha la forma attesa, senno' None.
/// Tutto quello che non e' nella forma attesa si scarta: quel testo finisce a video.
pub fn leggi_risposta(dati: &[u8]) -> Option<Risposta> {
    let testo = std::str::from_utf8(dati).ok()?;
    let d: Value = serde_json::from_str(testo).ok()?;
    let d = d.as_object()?;
    let versione = d.get("versione")?.as_str()?;
    if !VERSIONE_OK.is_match(versione) {
        return None;
    }
    let mut sha256 = BTreeMap::new();
    if let Some(Value::Object(sha)) = d.get("sha256") {
        for (k, v) in sha {
            if let Some(v) = v.as_str()
                && SISTEMI.contains(&k.as_str())
                && SHA_OK.is_match(v)
            {
                sha256.insert(k.clone(), v.to_string());
            }
        }
    }
    let mut firme = BTreeMap::new();
    if let Some(Value::Object(f)) = d.get("firme") {
        for (k, v) in f {
            if let (Some(tipo), Some(v)) = (aggiorna::Tipo::da_chiave(k), v.as_str())
                && let Some(firma) = aggiorna::da_esadecimale(v).filter(|b| b.len() == 64)
            {
                firme.insert(tipo.chiave().to_string(), firma);
            }
        }
    }
    Some(Risposta { versione: versione.to_string(), sha256, firme })
}

/// Legge il file dal sito. None se non raggiungibile o non valido: mai un errore a video.
pub fn scarica(attuale: &str) -> Option<Risposta> {
    scarica_con(attuale, Duration::from_secs(6))
}

/// [`scarica`] con un tempo massimo scelto (`timeout=` di Python).
pub fn scarica_con(attuale: &str, tempo: Duration) -> Option<Risposta> {
    if let Some(finto) = crate::innesto!("versione.scarica", ScaricaFinto) {
        return finto(attuale);
    }
    if ambiente::senza_rete() {
        return None;
    }
    let richiesta = Richiesta::get(&indirizzo())
        .intestazione("User-Agent", &format!("Organizer/{attuale}"))
        .intestazione("Accept", "application/json")
        .tempo(tempo)
        .tetto(TETTO)
        .rimandi(Rimandi::Nessuno); // nessun rimando: il file sta li' o non c'e'
    let dati = rete::scarica(&richiesta).ok()?;
    leggi_risposta(&dati)
}

/// Da dove si legge `versione.json`: il sito, oppure (ambienti di prova, vedi
/// `rust/linux/desktop`) `ORGANIZER_VERSIONE_PROVA` se e' un indirizzo di QUESTO computer
/// (`http://127.0.0.1:<porta>/...` o `http://localhost:<porta>/...`): un sito finto che annuncia
/// una versione nuova. Qualunque altro valore si ignora: la variabile non porta mai altrove.
pub fn indirizzo() -> String {
    match ambiente::variabile_piena("ORGANIZER_VERSIONE_PROVA") {
        Some(u) if indirizzo_locale(&u) => u,
        _ => INDIRIZZO.to_string(),
    }
}

/// True per `http://127.0.0.1:<porta>/...` e `http://localhost:<porta>/...`, senza credenziali.
pub fn indirizzo_locale(u: &str) -> bool {
    let Some(resto) = u.strip_prefix("http://127.0.0.1:").or_else(|| u.strip_prefix("http://localhost:")) else {
        return false;
    };
    let porta: String = resto.chars().take_while(char::is_ascii_digit).collect();
    let dopo = &resto[porta.len()..];
    !porta.is_empty() && porta.len() <= 5 && (dopo.is_empty() || dopo.starts_with('/')) && !u.contains('@') && u.len() <= 200
}

fn adesso() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// True se l'avviso e' acceso e l'ultimo controllo e' piu' vecchio di un giorno
/// (o nel futuro: orologio spostato). `ora` = secondi dal 1970; `None` = adesso.
pub fn da_controllare(ora: Option<f64>) -> bool {
    if !impostazioni::generale_si_no("avviso_versione") {
        return false;
    }
    // `isinstance(ultimo, (int, float))`: in Python anche true/false sono numeri (1 e 0)
    let ultimo = match impostazioni::leggi().get("ultimo_controllo") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    };
    let ora = ora.unwrap_or_else(adesso);
    match ultimo {
        None => true,
        Some(ultimo) => ora - ultimo >= OGNI as f64 || ultimo > ora,
    }
}

/// La versione nuova o None. Segna l'ora del controllo. `attuale` di solito e' [`crate::VERSIONE`].
pub fn controlla(attuale: &str, forza: bool) -> Option<Risposta> {
    if !forza && !da_controllare(None) {
        return None;
    }
    controlla_esito(attuale).ok().flatten()
}

/// Il controllo chiesto a mano: la versione nuova, `None` se si ha gia' l'ultima, `Err` se il sito
/// non si e' potuto leggere (per non dire «sei aggiornato» senza saperlo).
#[allow(clippy::result_unit_err)]
pub fn controlla_esito(attuale: &str) -> Result<Option<Risposta>, ()> {
    let r = scarica(attuale);
    // se non si riesce a scrivere l'ora, al prossimo avvio si riprova: niente di grave
    let _ = impostazioni::metti("ultimo_controllo", Value::from(adesso() as i64));
    r.map(|r| Some(r).filter(|r| piu_nuova(&r.versione, attuale))).ok_or(())
}

pub mod aggiorna;

#[cfg(test)]
mod prove;
