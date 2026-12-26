// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Backup del telefono sul PC: il piano (cartella, cosa salvare, ritmo), l'ordine «Avvia», l'avanzamento
//! e i percorsi sicuri dove finiscono i file.
//!
//! - La cartella la sceglie solo chi usa il PC; senza cartella il telefono non scrive niente.
//! - Il telefono manda percorsi relativi: ogni pezzo si ripulisce, niente `..`, niente collegamenti
//!   lungo la strada.
//! - Sul PC non si cancella e non si sovrascrive mai: un file cambiato diventa «nome (2)».

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::base::{Errore, Esito};
use crate::lingua::t;
use crate::sicuro::problema_nome;

use super::dispositivi::Dispositivo;
use super::{cartella, in_esadecimale, scrivi_intero};

/// Cosa si puo' salvare (lista chiusa, l'ordine e' quello della finestra).
pub const CATEGORIE: [&str; 10] =
    ["foto", "documenti", "musica", "altre", "contatti", "agenda", "sms", "chiamate", "app", "impostazioni"];
/// Il ritmo del giro automatico.
pub const CADENZE: [&str; 3] = ["mai", "giorno", "settimana"];
/// Quante voci al massimo in una domanda «cosa manca».
pub const MASSIMO_VOCI: usize = 200;
const PROFONDITA: usize = 32;
/// Oltre questo tempo senza notizie un giro non e' piu' «in corso».
const FERMO_DOPO: u64 = 120;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Giro {
    /// secondi dal 1970
    pub quando: u64,
    pub fatti: u64,
    pub totali: u64,
    pub byte: u64,
    pub errori: u64,
    pub finito: bool,
    /// categorie scelte ma non salvate: manca il permesso, o il telefono non le lascia leggere
    pub assenti: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Piano {
    pub cartella: Option<PathBuf>,
    pub categorie: Vec<String>,
    pub cadenza: String,
    /// quando dal PC si e' premuto «Avvia» (0 = nessun ordine in attesa)
    pub richiesta: u64,
    pub ferma: bool,
    pub ultimo: Option<Giro>,
}

impl Default for Piano {
    fn default() -> Self {
        Piano {
            cartella: None,
            categorie: vec!["foto".into(), "documenti".into()],
            cadenza: "mai".into(),
            richiesta: 0,
            ferma: false,
            ultimo: None,
        }
    }
}

static BLOCCO: Mutex<()> = Mutex::new(());
/// I giri in corso (solo in memoria: cambiano a ogni file).
static IN_CORSO: Mutex<Option<HashMap<String, Giro>>> = Mutex::new(None);

fn adesso() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file() -> std::io::Result<PathBuf> {
    Ok(cartella()?.join("telefono.json"))
}

fn leggi() -> BTreeMap<String, Piano> {
    file().ok().and_then(|f| fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Il piano del telefono con questa chiave (quello di partenza se non c'e').
pub fn piano(chiave: &str) -> Piano {
    let _u = BLOCCO.lock().unwrap_or_else(|e| e.into_inner());
    leggi().remove(chiave).unwrap_or_default()
}

fn cambia(chiave: &str, via: impl FnOnce(&mut Piano)) -> Esito<Piano> {
    let _u = BLOCCO.lock().unwrap_or_else(|e| e.into_inner());
    let f = file()?;
    let mut tutti = match fs::read(&f) {
        // un file rotto non si riscrive da capo: si perderebbero le cartelle scelte
        Ok(b) => serde_json::from_slice::<BTreeMap<String, Piano>>(&b).map_err(|_| Errore::esecuzione("telefono.json rotto"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e.into()),
    };
    let p = tutti.entry(chiave.to_string()).or_default();
    via(p);
    let fatto = p.clone();
    let byte = serde_json::to_vec_pretty(&tutti).map_err(|e| Errore::esecuzione(e.to_string()))?;
    scrivi_intero(&f, &byte)?;
    Ok(fatto)
}

/// La cartella sul PC dove salvare (stessi limiti delle cartelle condivise).
pub fn metti_cartella(chiave: &str, p: &Path) -> Esito<()> {
    super::comandi::controlla(p)?;
    if !p.is_dir() {
        return Err(Errore::valore(t("Scegli una cartella che esiste.")));
    }
    let p = p.to_path_buf();
    cambia(chiave, |x| x.cartella = Some(p)).map(drop)
}

/// «Non fare più il backup»: senza cartella il telefono non scrive più niente. I file restano.
pub fn togli_cartella(chiave: &str) -> Esito<()> {
    cambia(chiave, |x| {
        x.cartella = None;
        x.richiesta = 0;
        // anche il giro in corso si ferma
        x.ferma = true;
    })
    .map(drop)
}

/// Il telefono chiede il piano (lo fa all'inizio di ogni giro): un «Ferma» rimasto da prima, senza
/// giro in corso, non vale per quello che sta per partire.
pub fn domanda(chiave: &str) -> Piano {
    let p = piano(chiave);
    if p.ferma && p.richiesta == 0 && in_corso(chiave).is_none() {
        return cambia(chiave, |x| x.ferma = false).unwrap_or(p);
    }
    p
}

pub fn metti_categoria(chiave: &str, categoria: &str, accesa: bool) -> Esito<()> {
    if !CATEGORIE.contains(&categoria) {
        return Err(Errore::valore("categoria sconosciuta"));
    }
    cambia(chiave, |x| {
        x.categorie.retain(|c| c != categoria);
        if accesa {
            x.categorie.push(categoria.to_string());
        }
        x.categorie.sort_by_key(|c| CATEGORIE.iter().position(|k| k == c));
    })
    .map(drop)
}

pub fn metti_cadenza(chiave: &str, cadenza: &str) -> Esito<()> {
    if !CADENZE.contains(&cadenza) {
        return Err(Errore::valore("cadenza sconosciuta"));
    }
    cambia(chiave, |x| x.cadenza = cadenza.to_string()).map(drop)
}

/// «Avvia» sul PC: il telefono lo legge alla prossima domanda.
pub fn avvia(chiave: &str) -> Esito<()> {
    cambia(chiave, |x| {
        x.richiesta = adesso();
        x.ferma = false;
    })
    .map(drop)
}

/// «Ferma» sul PC.
pub fn ferma(chiave: &str) -> Esito<()> {
    cambia(chiave, |x| {
        x.richiesta = 0;
        x.ferma = true;
    })
    .map(drop)
}

/// Il giro in corso di un telefono, se ha dato notizie da poco.
pub fn in_corso(chiave: &str) -> Option<Giro> {
    let m = IN_CORSO.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref()?.get(chiave).filter(|g| adesso().saturating_sub(g.quando) < FERMO_DOPO).cloned()
}

/// Arrivano ancora pezzi di un file: il giro e' vivo anche se il telefono non manda notizie.
pub fn vivo(chiave: &str) {
    let mut m = IN_CORSO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = m.as_mut().and_then(|m| m.get_mut(chiave)) {
        g.quando = adesso();
    }
}

/// Il telefono racconta a che punto e'. Restituisce il piano (per sapere se deve fermarsi).
pub fn avanzamento(chiave: &str, mut giro: Giro) -> Esito<Piano> {
    giro.quando = adesso();
    // arriva dal telefono: solo categorie vere, una volta sola
    giro.assenti = CATEGORIE.iter().filter(|c| giro.assenti.iter().any(|a| a == *c)).map(|c| c.to_string()).collect();
    let mut m = IN_CORSO.lock().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_with(HashMap::new);
    if giro.finito {
        m.remove(chiave);
        return cambia(chiave, |x| {
            x.richiesta = 0;
            x.ferma = false;
            x.ultimo = Some(giro);
        });
    }
    m.insert(chiave.to_string(), giro);
    let p = piano(chiave);
    if p.richiesta != 0 {
        // il giro e' partito: l'ordine non serve piu' (anche se quello di prima era caduto a meta')
        return cambia(chiave, |x| x.richiesta = 0);
    }
    Ok(p)
}

/// Quanto puo' essere lungo un nome (unita' UTF-16): resta posto per « (999)» e per il parziale.
const NOME_LUNGO: usize = 200;

/// Accorcia un nome troppo lungo sempre allo stesso modo: inizio, impronta del nome intero, estensione.
fn accorcia(n: String) -> String {
    // Windows conta le unita' UTF-16, Linux e macOS i byte
    let lungo = |c: char| if cfg!(windows) { c.len_utf16() } else { c.len_utf8() };
    if n.chars().map(lungo).sum::<usize>() <= NOME_LUNGO {
        return n;
    }
    let coda = n.rfind('.').map(|i| &n[i..]).filter(|c| c.len() <= 20).unwrap_or("");
    let mut sigla = in_esadecimale(&Sha256::digest(n.as_bytes()));
    sigla.truncate(8);
    let mut resta = NOME_LUNGO - coda.chars().map(lungo).sum::<usize>() - 9;
    let radice: String = n
        .chars()
        .take_while(|c| {
            let sta = lungo(*c) <= resta;
            resta = resta.saturating_sub(lungo(*c));
            sta
        })
        .collect();
    format!("{radice}~{sigla}{coda}")
}

/// Un pezzo di percorso scritto da Android reso valido anche per Windows.
fn ripulisci(pezzo: &str) -> Option<String> {
    if pezzo == "." || pezzo == ".." {
        return None;
    }
    let mut n: String = pezzo
        .chars()
        .map(|c| {
            let strano = c.is_control()
                || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\' | '/')
                || matches!(c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2066..=0x2069 | 0x061c | 0xfeff | 0x7f..=0x9f);
            if strano { '_' } else { c }
        })
        .collect();
    while n.ends_with([' ', '.']) {
        n.pop();
    }
    let n = n.trim_start();
    if n.is_empty() {
        return None;
    }
    // davanti a un punto o a un nome riservato di Windows si mette un trattino basso
    let mut n = n.to_string();
    if n.starts_with('.') || problema_nome(&n).is_some() {
        n.insert(0, '_');
    }
    super::condivisione::nome_accettabile(&accorcia(n))
}

/// I pezzi puliti di un percorso relativo «DCIM/Camera/foto.jpg»; `None` se non si puo' usare.
pub fn pezzi(percorso: &str) -> Option<Vec<String>> {
    let v: Vec<&str> = percorso.split('/').collect();
    if v.len() > PROFONDITA {
        return None;
    }
    v.into_iter().map(ripulisci).collect()
}

/// La cartella di questo telefono dentro quella scelta: nome leggibile piu' l'inizio della chiave.
pub fn cartella_del_telefono(p: &Piano, d: &Dispositivo) -> Option<PathBuf> {
    let nome = ripulisci(&d.nome.chars().take(40).collect::<String>()).unwrap_or_else(|| "telefono".into());
    let sigla: String = d.chiave.chars().take(6).collect();
    Some(p.cartella.as_ref()?.join(format!("{nome}-{sigla}")))
}

fn collegamento(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// La cartella dove va il file, creata, senza attraversare collegamenti; con il nome del file.
pub fn posto(base: &Path, pezzi: &[String]) -> Option<(PathBuf, String)> {
    let (nome, cartelle) = pezzi.split_last()?;
    let mut c = base.to_path_buf();
    if collegamento(&c) {
        return None;
    }
    fs::create_dir_all(&c).ok()?;
    for pezzo in cartelle {
        c.push(pezzo);
        match fs::create_dir(&c) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if collegamento(&c) || !c.is_dir() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some((c, nome.clone()))
}

/// I file di `c` salvati con questo nome: «nome», poi «nome (2)», «nome (3)»... Uno alla volta: su un
/// disco di rete ogni lettura costa, e di solito basta la prima.
pub(super) fn con_questo_nome(c: &Path, nome: &str) -> impl Iterator<Item = (PathBuf, fs::Metadata)> {
    let p = Path::new(nome);
    let radice = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let coda = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let (c, nome) = (c.to_path_buf(), nome.to_string());
    (1..1000)
        .map_while(move |n| {
            let cand = if n == 1 { c.join(&nome) } else { c.join(format!("{radice} ({n}){coda}")) };
            fs::symlink_metadata(&cand).ok().map(|m| (cand, m))
        })
        .filter(|(_, m)| m.is_file())
}

/// `true` se il file c'e' gia' (stesso peso e stessa data, anche sotto «nome (2)»).
pub fn presente(base: &Path, pezzi: &[String], byte: u64, modificato: u64) -> bool {
    let Some((nome, cartelle)) = pezzi.split_last() else { return false };
    let mut c = base.to_path_buf();
    c.extend(cartelle);
    con_questo_nome(&c, nome).any(|(_, m)| {
        let data = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        // le chiavette in FAT arrotondano le date ai due secondi
        m.len() == byte && data.abs_diff(modificato) <= 2
    })
}
