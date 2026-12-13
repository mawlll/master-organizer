// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quali aggiornamenti mettere in evidenza: «importante» (rosso) se e' di sicurezza, se riguarda un
//! programma esposto (browser, posta, lettori di PDF, ambienti di esecuzione, accesso remoto...) o
//! se cambia la versione principale; «vecchio» (arancione) se il programma non si aggiorna da piu'
//! di sei mesi. Se la data non si sa, niente arancione: meglio non colorare che inventare.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::processo::{self, Opzioni};

/// Dopo quanti secondi senza aggiornamenti un programma e' «vecchio» (sei mesi).
pub const VECCHIO_DOPO: u64 = 183 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgenza {
    Importante,
    Vecchio,
}

/// Un programma con un aggiornamento da valutare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    pub nome: String,
    pub id: String,
    pub versione: String,
    pub nuova: String,
}

/// Le date finte dei collaudi: id -> secondi dal 1970 dell'ultimo aggiornamento.
pub type DateFinte = HashMap<String, u64>;

/// Id di winget (e il loro seguito dopo un punto) dei programmi esposti.
const ESPOSTI_WINGET: [&str; 31] = [
    "google.chrome", "mozilla.firefox", "mozilla.thunderbird", "microsoft.edge", "brave.brave", "opera.opera",
    "vivaldi.vivaldi", "oracle.javaruntimeenvironment", "oracle.jdk", "eclipseadoptium", "microsoft.dotnet",
    "adobe.acrobat", "foxit.foxitreader", "7zip.7zip", "rarlab.winrar", "videolan.vlc", "openjs.nodejs",
    "python.python", "git.git", "openvpntechnologies", "wireguard.wireguard", "teamviewer",
    "anydeskanydeskgmbh", "zoom.zoom", "notepad++.notepad++", "putty.putty", "winscp.winscp",
    "dominikreichl.keepass", "bitwarden", "docker.dockerdesktop", "openssl",
];

/// Nomi di pacchetto (Linux e Homebrew) dei programmi esposti.
const ESPOSTI_PACCHETTI: [&str; 17] = [
    "firefox", "firefox-esr", "chromium", "google-chrome", "google-chrome-stable", "thunderbird", "openssl",
    "openssh-client", "openssh-server", "openssh", "sudo", "curl", "p7zip", "vlc", "nodejs", "node", "git",
];

pub fn esposto(fam: &str, id: &str) -> bool {
    let id = id.to_lowercase();
    if fam != "winget" {
        return ESPOSTI_PACCHETTI.contains(&id.split(':').next().unwrap_or(&id));
    }
    ESPOSTI_WINGET.iter().any(|p| id.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with('.')))
}

/// Il primo numero di una versione, senza l'epoca di Debian («1:2.3» -> 2).
fn principale(v: &str) -> Option<u64> {
    let v = v.rsplit(':').next().unwrap_or(v).trim_start_matches(['v', 'V']);
    let cifre: String = v.chars().take_while(char::is_ascii_digit).collect();
    cifre.parse().ok()
}

pub fn salto_di_versione(versione: &str, nuova: &str) -> bool {
    matches!((principale(versione), principale(nuova)), (Some(a), Some(b)) if b > a)
}

/// Il giorno «20260131» del registro di Windows in secondi dal 1970.
pub fn data_registro(testo: &str) -> Option<u64> {
    let t = testo.trim();
    if t.len() != 8 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (a, m, g) = (t[0..4].parse::<i64>().ok()?, t[4..6].parse::<i64>().ok()?, t[6..8].parse::<i64>().ok()?);
    if !(1990..=2200).contains(&a) || !(1..=12).contains(&m) || !(1..=31).contains(&g) {
        return None;
    }
    // giorni dal 1970 (calendario gregoriano, con l'anno che comincia a marzo)
    let a = if m <= 2 { a - 1 } else { a };
    let era = a / 400;
    let nell_era = a - era * 400;
    let nell_anno = (153 * ((m + 9) % 12) + 2) / 5 + g - 1;
    let giorni = era * 146_097 + nell_era * 365 + nell_era / 4 - nell_era / 100 + nell_anno - 719_468;
    u64::try_from(giorni * 86_400).ok()
}

fn secondi(t: SystemTime) -> Option<u64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

fn modificato(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok()?.modified().ok().and_then(secondi)
}

fn uscita(cmd: &[&str]) -> Option<(Option<i32>, String)> {
    let opzioni = Opzioni {
        attesa: Some(Duration::from_secs(60)),
        ambiente: vec![("LC_ALL".to_string(), Some("C".to_string()))],
        ..Opzioni::default()
    };
    let cmd: Vec<String> = cmd.iter().map(|s| (*s).to_string()).collect();
    processo::esegui_con(&cmd, &opzioni).ok().map(|u| (u.codice, u.out))
}

/// I pacchetti che il sistema segna come aggiornamenti di sicurezza (apt e dnf lo sanno).
fn di_sicurezza(fam: &str) -> Vec<String> {
    match fam {
        "apt" => uscita(&["apt", "list", "--upgradable"]).map(|(_, o)| analizza_sicurezza_apt(&o)),
        "dnf" => uscita(&["dnf", "-q", "check-update", "--security"])
            .map(|(_, o)| super::analizza_dnf(&o).into_iter().map(|a| a.1).collect()),
        _ => None,
    }
    .unwrap_or_default()
}

/// `apt list --upgradable`: i nomi il cui deposito contiene «security» («nome/noble-security ...»).
pub fn analizza_sicurezza_apt(testo: &str) -> Vec<String> {
    testo
        .lines()
        .filter_map(|r| {
            let (nome, resto) = r.split_once('/')?;
            let deposito = resto.split_whitespace().next()?;
            deposito.to_lowercase().contains("security").then(|| nome.to_string())
        })
        .collect()
}

/// I programmi registrati in Windows: (nome mostrato in minuscolo, ultimo aggiornamento).
#[cfg(windows)]
fn registro() -> Vec<(String, u64)> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const RAMO: &str = r"Microsoft\Windows\CurrentVersion\Uninstall";
    let luoghi = [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\{RAMO}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\{RAMO}")),
        (HKEY_CURRENT_USER, format!(r"Software\{RAMO}")),
    ];
    let mut out = Vec::new();
    for (radice, ramo) in luoghi {
        let Ok(k) = RegKey::predef(radice).open_subkey(ramo) else { continue };
        for nome in k.enum_keys().flatten() {
            let Ok(voce) = k.open_subkey(nome) else { continue };
            let Ok(mostrato) = voce.get_value::<String, _>("DisplayName") else { continue };
            // la data scritta dall'installatore; se manca, quella del file dell'icona (l'exe)
            let data = voce.get_value::<String, _>("InstallDate").ok().and_then(|d| data_registro(&d)).or_else(|| {
                let icona = voce.get_value::<String, _>("DisplayIcon").ok()?;
                let file = icona.rsplit_once(',').map_or(icona.as_str(), |(f, n)| {
                    if n.trim().parse::<i32>().is_ok() { f } else { icona.as_str() }
                });
                let file = file.trim().trim_matches('"');
                // mai un percorso di rete: leggerlo potrebbe bloccare a lungo
                (!file.starts_with(r"\\")).then(|| modificato(Path::new(file)))?
            });
            if let Some(data) = data {
                out.push((mostrato.trim().to_lowercase(), data));
            }
        }
    }
    out
}

/// La data piu' recente fra le voci del registro con questo nome (winget taglia i nomi con «…»).
pub fn data_per_nome(registro: &[(String, u64)], nome: &str) -> Option<u64> {
    let nome = nome.to_lowercase();
    let (cercato, tagliato) = match nome.strip_suffix('\u{2026}') {
        Some(n) => (n.trim_end(), true),
        None => (nome.as_str(), false),
    };
    if cercato.is_empty() {
        return None;
    }
    registro
        .iter()
        .filter(|(n, _)| if tagliato { n.starts_with(cercato) } else { n == cercato })
        .map(|(_, d)| *d)
        .max()
}

/// L'ultimo aggiornamento di un pacchetto, dai file del gestore.
fn data_pacchetto(fam: &str, v: &Voce) -> Option<u64> {
    if !crate::pacchetti_linux::nome_valido(fam, &v.id) {
        return None;
    }
    match fam {
        "apt" => {
            let info = Path::new("/var/lib/dpkg/info");
            let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
            modificato(&info.join(format!("{}.list", v.id)))
                .or_else(|| modificato(&info.join(format!("{}:{arch}.list", v.id))))
        }
        "pacman" => super::versione_ok(&v.versione)
            .then(|| modificato(&PathBuf::from(format!("/var/lib/pacman/local/{}-{}/desc", v.id, v.versione))))?,
        "dnf" | "zypper" => uscita(&["rpm", "-q", "--qf", "%{INSTALLTIME}\n", &v.id])
            .filter(|(c, _)| *c == Some(0))
            .and_then(|(_, o)| o.lines().filter_map(|r| r.trim().parse::<u64>().ok()).max()),
        "brew" => {
            let brew = PathBuf::from(crate::pacchetti_linux::brew()?);
            let base = brew.parent()?.parent()?;
            if !super::versione_ok(&v.versione) {
                return None;
            }
            ["Cellar", "Caskroom"].iter().find_map(|c| modificato(&base.join(c).join(&v.id).join(&v.versione)))
        }
        _ => None,
    }
}

/// id -> perche' metterlo in evidenza; chi non c'e' e' un aggiornamento normale.
pub fn valuta(fam: &str, voci: &[Voce]) -> HashMap<String, Urgenza> {
    if voci.is_empty() {
        return HashMap::new();
    }
    let finte = crate::innesto!("urgenza.date", DateFinte);
    // nei collaudi con le date finte non si interroga il sistema vero
    let sicurezza = if finte.is_some() { Vec::new() } else { di_sicurezza(fam) };
    #[cfg(windows)]
    let registrati = if finte.is_some() || fam != "winget" { Vec::new() } else { registro() };
    #[cfg(not(windows))]
    let registrati: Vec<(String, u64)> = Vec::new();
    let adesso = secondi(SystemTime::now()).unwrap_or(0);
    let mut out = HashMap::new();
    for v in voci {
        let importante = sicurezza.contains(&v.id) || esposto(fam, &v.id) || salto_di_versione(&v.versione, &v.nuova);
        if importante {
            out.insert(v.id.clone(), Urgenza::Importante);
            continue;
        }
        let data = match &finte {
            Some(f) => f.get(&v.id).copied(),
            None if fam == "winget" => data_per_nome(&registrati, &v.nome),
            None => data_pacchetto(fam, v),
        };
        if data.is_some_and(|d| adesso.saturating_sub(d) > VECCHIO_DOPO) {
            out.insert(v.id.clone(), Urgenza::Vecchio);
        }
    }
    out
}

#[cfg(test)]
#[path = "prove_urgenza.rs"]
mod prove;
