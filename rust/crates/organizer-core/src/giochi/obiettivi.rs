// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Gli obiettivi di Steam del gioco aperto, da guardare sul telefono: **sola lettura** dei file che Steam tiene in
//! `appcache/stats`. `UserGameStatsSchema_<appid>.bin` dice quali sono (nomi in tante lingue), `UserGameStats_
//! <account>_<appid>.bin` quali sono sbloccati e quando. Formato «VDF binario»: non documentato da Valve, letto dai
//! file veri.
//!
//! I file non sono fidati: tetti di dimensione, di profondita' e di voci, testi ripuliti. Il numero dell'account (sta
//! nel nome del file) non si manda e non si scrive da nessuna parte. Di un obiettivo nascosto e non sbloccato non escono
//! ne' nome ne' descrizione, e l'identificativo e' solo la sua posizione (`gruppo.bit`): il nome interno lo svelerebbe.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use super::registro::{Dato, Ramo};
use super::{Gioco, Negozio, registro, steam};
use crate::remoto::protocollo::{Obiettivo, PaginaObiettivi};

const TETTO: u64 = 16 * 1024 * 1024;
const PROFONDITA: usize = 16;
/// Voci in un file, in tutto.
const VOCI: usize = 200_000;
/// Obiettivi di un gioco, al massimo.
const MASSIMO: usize = 5000;
/// Byte di testi in una pagina: il messaggio intero deve stare in un pezzo del canale.
const PESO_PAGINA: usize = 40_000;
const NOME: usize = 120;
const DESCRIZIONE: usize = 300;

#[derive(Debug, Clone, PartialEq)]
enum Nodo {
    Gruppo(Vec<(String, Nodo)>),
    Testo(String),
    Numero(i64),
}

impl Nodo {
    fn voci(&self) -> &[(String, Nodo)] {
        match self {
            Nodo::Gruppo(v) => v,
            _ => &[],
        }
    }

    fn di(&self, chiave: &str) -> Option<&Nodo> {
        self.voci().iter().find(|(k, _)| k.eq_ignore_ascii_case(chiave)).map(|(_, x)| x)
    }

    fn testo(&self) -> Option<&str> {
        match self {
            Nodo::Testo(s) => Some(s),
            _ => None,
        }
    }

    /// Un numero, anche scritto come testo (i file fanno in tutti e due i modi).
    fn numero(&self) -> Option<i64> {
        match self {
            Nodo::Numero(n) => Some(*n),
            Nodo::Testo(s) => s.trim().parse().ok(),
            Nodo::Gruppo(_) => None,
        }
    }
}

/// Fino allo zero, e il resto.
fn parola(b: &[u8]) -> Option<(String, &[u8])> {
    let fine = b.iter().position(|c| *c == 0)?;
    let (s, resto) = b.split_at_checked(fine)?;
    Some((String::from_utf8_lossy(s).into_owned(), resto.get(1..)?))
}

/// Un gruppo fino al suo segno di chiusura. Un file troncato o assurdo da' quello che si e' capito fin li'.
fn gruppo<'a>(mut b: &'a [u8], livello: usize, restano: &mut usize) -> (Vec<(String, Nodo)>, &'a [u8]) {
    let mut out = Vec::new();
    while let Some((&tipo, dopo)) = b.split_first() {
        if tipo == 8 || *restano == 0 {
            return (out, dopo);
        }
        *restano -= 1;
        let Some((chiave, dopo)) = parola(dopo) else { break };
        let (nodo, dopo) = match tipo {
            0 if livello < PROFONDITA => {
                let (v, dopo) = gruppo(dopo, livello + 1, restano);
                (Nodo::Gruppo(v), dopo)
            }
            1 => match parola(dopo) {
                Some((s, dopo)) => (Nodo::Testo(s), dopo),
                None => break,
            },
            // intero, decimale, puntatore, colore: quattro byte
            2 | 3 | 4 | 6 => match dopo.split_first_chunk::<4>() {
                Some((n, dopo)) => (Nodo::Numero(i64::from(i32::from_le_bytes(*n))), dopo),
                None => break,
            },
            7 | 10 => match dopo.split_first_chunk::<8>() {
                Some((n, dopo)) => (Nodo::Numero(i64::from_le_bytes(*n)), dopo),
                None => break,
            },
            // un tipo che non si conosce (o troppo annidato): da qui non si sa piu' dove si e'
            _ => break,
        };
        out.push((chiave, nodo));
        b = dopo;
    }
    (out, &[])
}

fn analizza(b: &[u8]) -> Nodo {
    let mut restano = VOCI;
    Nodo::Gruppo(gruppo(b, 0, &mut restano).0)
}

fn leggi(file: &Path) -> Option<Nodo> {
    let m = std::fs::metadata(file).ok().filter(|m| m.is_file() && m.len() <= TETTO)?;
    let mut byte = Vec::with_capacity(usize::try_from(m.len()).unwrap_or(0));
    std::fs::File::open(file).ok()?.take(TETTO).read_to_end(&mut byte).ok()?;
    Some(analizza(&byte))
}

/// Un testo che arriva da un file: niente comandi ne' caratteri invisibili o che girano la scrittura, e non troppo lungo.
fn pulito(t: &str, quanto: usize) -> String {
    let invisibile = |c: char| {
        matches!(c, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    let t: String = t.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !invisibile(*c)).collect();
    t.trim().chars().take(quanto).collect::<String>().trim_end().to_string()
}

/// Il testo nella lingua chiesta, se no in inglese. A volte non c'e' la tabella delle lingue ma il testo e basta.
fn tradotto(n: Option<&Nodo>, lingua: &str, quanto: usize) -> String {
    let Some(n) = n else { return String::new() };
    let scritto = n.testo().or_else(|| {
        [lingua, "english"].iter().find_map(|l| n.di(l).and_then(Nodo::testo).filter(|s| !s.trim().is_empty()))
    });
    pulito(scritto.unwrap_or_default(), quanto)
}

struct Uno {
    gruppo: String,
    bit: u32,
    nome: String,
    descrizione: String,
    nascosto: bool,
    /// l'impronta delle due immagini (sbloccato, da sbloccare)
    icone: [String; 2],
}

/// «<40 cifre esadecimali>.jpg» dello schema: entra in un indirizzo, quindi solo quella forma.
fn impronta(n: Option<&Nodo>) -> String {
    n.and_then(Nodo::testo)
        .and_then(|s| s.strip_suffix(".jpg"))
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// Gli obiettivi scritti nello schema: i gruppi delle statistiche che hanno dei «bits».
fn elenco(schema: &Nodo, lingua: &str) -> Vec<Uno> {
    let mut out = Vec::new();
    for (_, app) in schema.voci() {
        for (gruppo, stat) in app.di("stats").map(Nodo::voci).unwrap_or_default() {
            for (chiave, x) in stat.di("bits").map(Nodo::voci).unwrap_or_default() {
                let Some(bit) = chiave.parse::<u32>().ok().filter(|b| *b < 32) else { continue };
                if out.len() >= MASSIMO || gruppo.len() > 10 || !gruppo.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let mostra = x.di("display");
                let campo = |n: &str| mostra.and_then(|m| m.di(n));
                out.push(Uno {
                    gruppo: gruppo.clone(),
                    bit,
                    nome: tradotto(campo("name"), lingua, NOME),
                    descrizione: tradotto(campo("desc"), lingua, DESCRIZIONE),
                    nascosto: campo("hidden").and_then(Nodo::numero).is_some_and(|n| n != 0),
                    icone: [impronta(campo("icon")), impronta(campo("icon_gray"))],
                });
            }
        }
    }
    out.sort_by_key(|u| (u.gruppo.parse::<u64>().unwrap_or(0), u.bit));
    out
}

/// (sbloccato, quando) dal file dell'account.
fn stato_di(utente: &Nodo, u: &Uno) -> (bool, Option<i64>) {
    let Some(stat) = utente.di("cache").and_then(|c| c.di(&u.gruppo)) else { return (false, None) };
    let quando = stat
        .di("AchievementTimes")
        .and_then(|t| t.di(&u.bit.to_string()))
        .and_then(Nodo::numero)
        .filter(|t| *t > 0);
    let acceso = stat.di("data").and_then(Nodo::numero).is_some_and(|d| (d >> u.bit) & 1 == 1);
    (acceso || quando.is_some(), quando)
}

/// Il nome che Steam da' alle lingue, da quello del telefono («it-IT»).
fn lingua_di(l: &str) -> &'static str {
    let l = l.to_ascii_lowercase().replace('_', "-");
    if l.starts_with("zh-tw") || l.starts_with("zh-hk") || l.starts_with("zh-hant") {
        return "tchinese";
    }
    if l.starts_with("pt-br") {
        return "brazilian";
    }
    if l.starts_with("es-") && !l.starts_with("es-es") {
        return "latam";
    }
    match l.split('-').next().unwrap_or_default() {
        "it" => "italian",
        "de" => "german",
        "fr" => "french",
        "es" => "spanish",
        "pt" => "portuguese",
        "ru" => "russian",
        "pl" => "polish",
        "nl" => "dutch",
        "sv" => "swedish",
        "da" => "danish",
        "fi" => "finnish",
        "nb" | "no" => "norwegian",
        "cs" => "czech",
        "hu" => "hungarian",
        "ro" => "romanian",
        "bg" => "bulgarian",
        "el" => "greek",
        "tr" => "turkish",
        "uk" => "ukrainian",
        "th" => "thai",
        "vi" => "vietnamese",
        "id" => "indonesian",
        "ja" => "japanese",
        "ko" => "koreana",
        "zh" => "schinese",
        "ar" => "arabic",
        _ => "english",
    }
}

fn cartelle_stats() -> Vec<PathBuf> {
    steam::cartelle(&*registro::registro()).0.iter().map(|r| r.join("appcache").join("stats")).collect()
}

/// La cartella che ha lo schema di questo gioco.
fn cartella_di(app: u32) -> Option<PathBuf> {
    cartelle_stats().into_iter().find(|c| c.join(format!("UserGameStatsSchema_{app}.bin")).is_file())
}

fn modificato(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok().filter(std::fs::Metadata::is_file)?;
    Some((m.modified().ok()?, m.len()))
}

/// Il file dell'account che sta usando Steam; dove non lo si sa, quello scritto per ultimo.
fn file_utente(cartella: &Path, app: u32) -> Option<PathBuf> {
    let reg = registro::registro();
    if let Ok(Some(Dato::Numero(n))) = reg.leggi(Ramo::Utente, r"Software\Valve\Steam\ActiveProcess", "ActiveUser")
        && n != 0
    {
        // un account senza file per questo gioco non ha ancora sbloccato niente: non si prende quello di un altro
        return Some(cartella.join(format!("UserGameStats_{n}_{app}.bin")));
    }
    let (prima, dopo) = ("UserGameStats_", format!("_{app}.bin"));
    std::fs::read_dir(cartella)
        .ok()?
        .flatten()
        .filter(|v| {
            let n = v.file_name().to_string_lossy().into_owned();
            n.strip_prefix(prima).and_then(|n| n.strip_suffix(&dopo)).is_some_and(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|v| v.path())
        .max_by_key(|p| modificato(p).map(|m| m.0))
}

/// Il numero del gioco, se e' di Steam.
fn app_di(g: &Gioco) -> Option<u32> {
    (g.negozio == Negozio::Steam).then(|| g.id.parse().ok()).flatten()
}

type Visto = (PathBuf, Option<(SystemTime, u64)>, bool);
static VISTO: Mutex<Option<Visto>> = Mutex::new(None);

/// Il gioco ha obiettivi? Si chiede a ogni lettura della partita: lo schema si rilegge solo se cambia.
pub fn ha(g: &Gioco) -> bool {
    let Some(app) = app_di(g) else { return false };
    let Some(cartella) = cartella_di(app) else { return false };
    let file = cartella.join(format!("UserGameStatsSchema_{app}.bin"));
    let ora = modificato(&file);
    let mut v = VISTO.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((f, m, ha)) = v.as_ref()
        && *f == file
        && *m == ora
    {
        return *ha;
    }
    let ha = leggi(&file).is_some_and(|s| !elenco(&s, "english").is_empty());
    *v = Some((file, ora, ha));
    ha
}

/// Una pagina degli obiettivi del gioco, dal `da`-esimo. `noto` = la versione che il telefono ha gia': se e' ancora
/// quella non si rimanda niente.
pub fn pagina(g: Option<&Gioco>, lingua: &str, noto: &str, da: u32) -> PaginaObiettivi {
    let nessuno = || PaginaObiettivi { stato: "nessuno".into(), ..PaginaObiettivi::default() };
    let Some(app) = g.and_then(app_di) else { return nessuno() };
    let Some(cartella) = cartella_di(app) else { return nessuno() };
    let schema = cartella.join(format!("UserGameStatsSchema_{app}.bin"));
    let utente = file_utente(&cartella, app);
    let lingua = lingua_di(lingua);
    let mut h = DefaultHasher::new();
    (app, lingua, modificato(&schema), utente.as_deref().and_then(modificato)).hash(&mut h);
    let versione = format!("{:016x}", h.finish());
    let base = PaginaObiettivi { stato: "dati".into(), gioco: app.to_string(), versione: versione.clone(), da, ..PaginaObiettivi::default() };
    if da == 0 && noto == versione {
        return PaginaObiettivi { stato: "uguale".into(), ..base };
    }
    let tutti = leggi(&schema).map(|s| elenco(&s, lingua)).unwrap_or_default();
    if tutti.is_empty() {
        return nessuno();
    }
    let utente = utente.and_then(|f| leggi(&f)).unwrap_or(Nodo::Gruppo(Vec::new()));
    let stati: Vec<(bool, Option<i64>)> = tutti.iter().map(|u| stato_di(&utente, u)).collect();
    let mut peso = 0;
    let mut voci = Vec::new();
    for (u, &(fatto, quando)) in tutti.into_iter().zip(&stati).skip(da as usize) {
        let segreto = u.nascosto && !fatto;
        // di uno segreto neanche l'immagine: lo svelerebbe
        let immagine = &u.icone[usize::from(!fatto)];
        let icona = if segreto || immagine.is_empty() { String::new() } else { format!("{app}_{immagine}") };
        let o = Obiettivo {
            icona,
            id: format!("{}.{}", u.gruppo, u.bit),
            nome: if segreto { String::new() } else { u.nome },
            descrizione: if segreto { String::new() } else { u.descrizione },
            fatto,
            quando,
            nascosto: u.nascosto,
        };
        peso += o.id.len() + o.nome.len() + o.descrizione.len() + o.icona.len() + 112;
        if peso > PESO_PAGINA && !voci.is_empty() {
            break;
        }
        voci.push(o);
    }
    PaginaObiettivi {
        totale: u32::try_from(stati.len()).unwrap_or(u32::MAX),
        sbloccati: u32::try_from(stati.iter().filter(|s| s.0).count()).unwrap_or(u32::MAX),
        voci,
        ..base
    }
}

#[cfg(test)]
#[path = "obiettivi_prove.rs"]
mod prove;
