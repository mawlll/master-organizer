// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I segnali di un disco che sta cedendo, che SMART e Windows spesso non dicono: gli errori scritti
//! dal sistema nel suo registro e quelli incontrati da Organizer leggendo i file.
//!
//! - Windows: registro «Sistema» (si legge anche senza amministratore), ultime 24 ore e solo
//!   dall'ultimo avvio. Un evento vale per un disco soltanto se il nome che porta
//!   (`\Device\HarddiskN\DRm`, o il volume) e' quello che quel disco ha ADESSO: un disco staccato,
//!   o un numero passato a un altro, non si attribuisce a nessuno.
//! - Linux: il registro del nucleo (`journalctl -k`), se si legge senza essere root.
//! - Mac: non si controlla.
//!
//! Numeri di serie: stanno negli eventi, ma non si leggono e non si conservano.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::Giudizio;
use crate::lingua::tf;
use crate::{ambiente, processo};

const GIORNO: u64 = 24 * 3600;
const FILE: &str = "dischi_errori.json";

/// Che cosa e' stato visto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Genere {
    /// `disk` 7: blocco difettoso
    Blocco,
    /// `disk` 51: errore di paginazione
    Paginazione,
    /// `disk` 11: errore del controller
    Controllore,
    /// `disk` 153: operazione ripetuta
    Ripetuta,
    /// `Ntfs` 140: non riesce a scrivere il registro del volume
    Registro,
    /// `Ntfs` 55 e 98: file system rovinato
    FileSystem,
    /// Organizer: disco non pronto o guasto del dispositivo (Windows 21, 483, 1117)
    NonPronto,
    /// Organizer: errore di ridondanza ciclica (23), o errore di lettura del nucleo Linux
    Lettura,
}

impl Genere {
    /// Quanto pesa vederlo `volte` volte in un giorno. Un evento solo, o pochi tentativi ripetuti,
    /// capitano anche ai dischi sani (e staccando una chiavetta).
    pub fn peso(self, volte: u32) -> Option<Giudizio> {
        let (attenzione, pericolo) = match self {
            Genere::Blocco => (2, 5),
            Genere::Paginazione => (10, 50),
            Genere::Controllore => (5, 50),
            Genere::Ripetuta => (30, u32::MAX),
            Genere::Registro => (3, 10),
            Genere::FileSystem => (1, u32::MAX),
            Genere::NonPronto => (1, 1),
            Genere::Lettura => (1, 5),
        };
        if volte >= pericolo {
            Some(Giudizio::Pericolo)
        } else {
            (volte >= attenzione).then_some(Giudizio::Attenzione)
        }
    }

    /// La frase per l'utente.
    pub fn testo(self, volte: u32) -> String {
        match self {
            Genere::Blocco => tf("Windows segnala settori difettosi ({0} volte in 24 ore)", &[&volte]),
            Genere::Paginazione => tf("Windows segnala errori di paginazione sul disco ({0} volte in 24 ore)", &[&volte]),
            Genere::Controllore => tf("Windows segnala errori del controller del disco ({0} volte in 24 ore)", &[&volte]),
            Genere::Ripetuta => tf("il disco risponde solo dopo ripetuti tentativi ({0} volte in 24 ore)", &[&volte]),
            Genere::Registro => tf("Windows non riesce a scrivere sul disco ({0} volte in 24 ore)", &[&volte]),
            Genere::FileSystem => tf("il file system risulta danneggiato ({0} volte in 24 ore)", &[&volte]),
            Genere::NonPronto => tf("il disco ha smesso di rispondere mentre Organizer lo leggeva ({0} volte)", &[&volte]),
            Genere::Lettura => tf("errori di lettura sul disco ({0} volte in 24 ore)", &[&volte]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segnale {
    pub genere: Genere,
    pub volte: u32,
}

/// I nomi che il sistema da' adesso ai dischi e ai volumi.
#[derive(Debug, Clone, Default)]
pub struct Correnti {
    /// (`\Device\HarddiskN\DRm`, N)
    pub dischi: Vec<(String, u32)>,
    /// (`\Device\HarddiskVolumeM`, N)
    pub volumi: Vec<(String, u32)>,
    /// (lettera, N)
    pub lettere: Vec<(char, u32)>,
}

impl Correnti {
    fn numero(&self, nome: &str) -> Option<u32> {
        self.dischi.iter().chain(&self.volumi).find(|(n, _)| n.eq_ignore_ascii_case(nome)).map(|(_, d)| *d)
    }

    pub fn adesso() -> Correnti {
        if let Some(finti) = crate::innesto!("smart.correnti", Correnti) {
            return finti;
        }
        #[cfg(windows)]
        {
            let lettere = super::ioctl::lettere();
            Correnti {
                dischi: (0..64).filter_map(|n| Some((bersaglio(&format!("PhysicalDrive{n}"))?, n))).collect(),
                volumi: lettere.iter().filter_map(|(l, n)| Some((bersaglio(&format!("{l}:"))?, *n))).collect(),
                lettere,
            }
        }
        #[cfg(not(windows))]
        {
            Correnti::default()
        }
    }
}

#[cfg(windows)]
fn bersaglio(nome: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let nome: Vec<u16> = nome.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 512];
    // SAFETY: `nome` finisce con zero; `buf` ha la lunghezza dichiarata.
    let n = unsafe { QueryDosDeviceW(nome.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let primo = buf.get(..n)?.split(|c| *c == 0).next()?;
    (!primo.is_empty()).then(|| String::from_utf16_lossy(primo))
}

/// Secondi dall'avvio del computer.
fn dall_avvio() -> u64 {
    #[cfg(windows)]
    {
        // SAFETY: nessun argomento
        unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() / 1000 }
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|t| t.split('.').next()?.parse().ok())
            .unwrap_or(GIORNO)
    }
}

fn adesso() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// --- il registro di Windows ----------------------------------------------------------------------

fn domanda(millisecondi: u64) -> String {
    format!(
        "*[System[((Provider[@Name='disk'] and (EventID=7 or EventID=11 or EventID=51 or EventID=153)) \
         or (Provider[@Name='Ntfs'] and EventID=55) \
         or (Provider[@Name='Microsoft-Windows-Ntfs'] and (EventID=55 or EventID=98 or EventID=140))) \
         and TimeCreated[timediff(@SystemTime) <= {millisecondi}]]]"
    )
}

/// Il registro in XML; `None` = non si e' potuto leggere.
fn registro_windows() -> Option<String> {
    if let Some(finto) = crate::innesto!("smart.eventi", Option<String>) {
        return finto;
    }
    #[cfg(windows)]
    {
        let programma = processo::cartella_di_sistema().join("wevtutil.exe").display().to_string();
        let q = format!("/q:{}", domanda(dall_avvio().min(GIORNO) * 1000));
        let u = processo::esegui(&[&programma, "qe", "System", &q, "/c:5000", "/rd:true", "/f:xml"], Some(Duration::from_secs(30))).ok()?;
        u.riuscito().then_some(u.out)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn tra<'a>(testo: &'a str, prima: &str, dopo: &str) -> Option<&'a str> {
    let da = testo.find(prima)? + prima.len();
    let resto = testo.get(da..)?;
    resto.get(..resto.find(dopo)?)
}

/// (nome del dato se c'e', valore) di un evento.
fn dati(evento: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    evento.split("<Data").skip(1).filter_map(|p| {
        let (testa, resto) = p.split_once('>')?;
        // `<DataName…` non c'e'; `<Data/>` e' vuoto
        if testa.ends_with('/') {
            return None;
        }
        Some((tra(testa, "Name='", "'"), resto.get(..resto.find("</Data>")?)?))
    })
}

/// Gli eventi contati per disco. Quelli che non si possono attribuire si lasciano perdere.
pub fn analizza_windows(xml: &str, correnti: &Correnti) -> BTreeMap<u32, BTreeMap<Genere, u32>> {
    let mut conti: BTreeMap<u32, BTreeMap<Genere, u32>> = BTreeMap::new();
    for evento in xml.split("</Event>") {
        let Some(fornitore) = tra(evento, "<Provider Name='", "'") else { continue };
        let Some(numero) = tra(evento, "<EventID", "</EventID>").and_then(|t| t.rsplit('>').next()?.trim().parse::<u32>().ok()) else {
            continue;
        };
        let valore = |nome: &str| dati(evento).find(|(n, _)| *n == Some(nome)).map(|(_, v)| v);
        let ntfs = fornitore == "Ntfs" || fornitore == "Microsoft-Windows-Ntfs";
        let genere = match numero {
            7 if fornitore == "disk" => Genere::Blocco,
            11 if fornitore == "disk" => Genere::Controllore,
            51 if fornitore == "disk" => Genere::Paginazione,
            153 if fornitore == "disk" => Genere::Ripetuta,
            140 if ntfs => Genere::Registro,
            55 if ntfs => Genere::FileSystem,
            // 98 lo scrive anche per dire che il volume e' a posto (stato 0)
            98 if ntfs && valore("CorruptionActionState").is_some_and(|s| s.trim() != "0") => Genere::FileSystem,
            _ => continue,
        };
        let disco = if ntfs {
            valore("DeviceName").and_then(|n| correnti.numero(n))
        } else {
            dati(evento).find_map(|(_, v)| correnti.numero(v))
        };
        if let Some(d) = disco {
            *conti.entry(d).or_default().entry(genere).or_default() += 1;
        }
    }
    conti
}

// --- il nucleo di Linux ---------------------------------------------------------------------------

/// `nvme0n1p2` e `sda1` -> `nvme0` e `sda`, come li nomina `smartctl`.
pub fn corto(dispositivo: &str) -> String {
    let d = dispositivo.trim_start_matches("/dev/");
    if let Some(resto) = d.strip_prefix("nvme") {
        let cifre: String = resto.chars().take_while(char::is_ascii_digit).collect();
        return format!("nvme{cifre}");
    }
    d.chars().take_while(char::is_ascii_alphabetic).collect()
}

/// Gli errori di lettura per disco. Quando un nome torna a un disco appena collegato, il conto
/// riparte: gli errori di prima erano di un altro.
pub fn analizza_nucleo(righe: &str) -> BTreeMap<String, u32> {
    let mut conti = BTreeMap::new();
    for r in righe.lines() {
        if let Some(nome) = tra(r, "[", "] Attached SCSI") {
            let nome = nome.rsplit('[').next().unwrap_or(nome);
            conti.remove(nome);
            continue;
        }
        if !(r.contains("I/O error") || r.contains("critical medium error")) {
            continue;
        }
        let dopo = r.split(" dev ").nth(1);
        let Some(d) = dopo.and_then(|d| d.split([',', ' ']).next()).filter(|d| d.starts_with("sd") || d.starts_with("nvme")) else {
            continue;
        };
        *conti.entry(corto(d)).or_insert(0) += 1;
    }
    conti
}

fn registro_nucleo() -> Option<String> {
    if let Some(finto) = crate::innesto!("smart.nucleo", Option<String>) {
        return finto;
    }
    if !ambiente::linux() {
        return None;
    }
    let u = processo::esegui(&["journalctl", "-k", "-b", "--since", "-24 hours", "--no-pager", "-o", "cat"], Some(Duration::from_secs(30))).ok()?;
    // senza il permesso esce bene ma non da' niente: un nucleo avviato qualcosa lo scrive sempre
    (u.riuscito() && u.out.lines().count() > 5).then_some(u.out)
}

/// Gli errori del sistema si possono leggere, su questo computer e con questi permessi?
pub fn leggibile() -> bool {
    if ambiente::windows() { registro_windows().is_some() } else { registro_nucleo().is_some() }
}

// --- gli errori incontrati da Organizer -----------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Visto {
    /// il nome del disco in quel momento (`\Device\HarddiskN\DRm`)
    dove: String,
    genere: Genere,
    quando: u64,
}

fn visti() -> Vec<Visto> {
    std::fs::read(ambiente::cartella_dati().join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Che cosa vuol dire un errore di lettura per la salute del disco; `None` = niente.
pub fn classe(e: &io::Error) -> Option<Genere> {
    let n = e.raw_os_error()?;
    if ambiente::windows() {
        match n {
            // ERROR_NOT_READY, _DEVICE_HARDWARE_ERROR, _IO_DEVICE. «Non c'e' piu'» (433, 1167) no:
            // e' quello che da' anche un disco staccato a mano
            21 | 483 | 1117 => Some(Genere::NonPronto),
            // ERROR_CRC, ERROR_SECTOR_NOT_FOUND
            23 | 27 => Some(Genere::Lettura),
            _ => None,
        }
    } else {
        // ENOMEDIUM; EIO
        match n {
            123 => Some(Genere::NonPronto),
            5 => Some(Genere::Lettura),
            _ => None,
        }
    }
}

/// Il disco (col nome di adesso) su cui sta quel percorso. Si chiede prima di cominciare a leggere:
/// dopo un guasto il sistema puo' non rispondere piu'.
pub fn bersaglio_di(p: &Path) -> Option<String> {
    let lettera = match p.components().next()? {
        std::path::Component::Prefix(x) => match x.kind() {
            std::path::Prefix::Disk(l) | std::path::Prefix::VerbatimDisk(l) => char::from(l).to_ascii_uppercase(),
            _ => return None,
        },
        _ => return None,
    };
    bersaglio_di_lettera(lettera)
}

pub fn bersaglio_di_lettera(lettera: char) -> Option<String> {
    let c = Correnti::adesso();
    let (_, n) = c.lettere.iter().find(|(l, _)| l.eq_ignore_ascii_case(&lettera))?;
    c.dischi.iter().find(|(_, d)| d == n).map(|(nome, _)| nome.clone())
}

/// Ricorda un errore vero, per la sezione Salute.
pub fn annota(dove: &str, genere: Genere) {
    let ora = adesso();
    let mut tutti = visti();
    tutti.retain(|v| ora.saturating_sub(v.quando) <= GIORNO);
    tutti.push(Visto { dove: dove.to_string(), genere, quando: ora });
    let inizio = tutti.len().saturating_sub(200);
    let file = ambiente::cartella_dati().join(FILE);
    if let Some(cartella) = file.parent() {
        let _ = std::fs::create_dir_all(cartella);
    }
    if let Ok(testo) = serde_json::to_vec(tutti.get(inizio..).unwrap_or_default()) {
        let _ = std::fs::write(file, testo);
    }
}

// --- tutto insieme --------------------------------------------------------------------------------

fn elenco(conti: BTreeMap<Genere, u32>) -> Vec<Segnale> {
    conti.into_iter().map(|(genere, volte)| Segnale { genere, volte }).collect()
}

/// I segnali di ogni disco di Windows, per numero.
pub fn di_windows() -> BTreeMap<u32, Vec<Segnale>> {
    let correnti = Correnti::adesso();
    let mut conti = registro_windows().map(|x| analizza_windows(&x, &correnti)).unwrap_or_default();
    let (ora, avvio) = (adesso(), dall_avvio().min(GIORNO));
    for v in visti() {
        if ora.saturating_sub(v.quando) <= avvio
            && let Some(n) = correnti.numero(&v.dove)
        {
            *conti.entry(n).or_default().entry(v.genere).or_default() += 1;
        }
    }
    conti.into_iter().map(|(n, c)| (n, elenco(c))).collect()
}

/// I segnali di Linux, per nome corto (`sda`, `nvme0`).
pub fn di_linux() -> BTreeMap<String, Vec<Segnale>> {
    registro_nucleo()
        .map(|r| analizza_nucleo(&r))
        .unwrap_or_default()
        .into_iter()
        .map(|(d, volte)| (d, vec![Segnale { genere: Genere::Lettura, volte }]))
        .collect()
}

#[cfg(test)]
#[path = "prove_eventi.rs"]
mod prove;
