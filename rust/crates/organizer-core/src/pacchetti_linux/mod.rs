// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi su Linux: apt (Debian, Ubuntu e derivate), dnf (Fedora, RHEL, Alma, Rocky), zypper
//! (openSUSE) o pacman (Arch e derivate); su macOS Homebrew, che installa come utente (niente pkexec).
//! I permessi li chiede pkexec (finestra della password del sistema). I nomi dei pacchetti
//! passano da una lista bianca: finiscono in una riga di comando eseguita come root.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::base::{Errore, Esito, testo};
use crate::{ambiente, processo, t};

/// Quello che si legge da `/etc/os-release` (chiave = valore, senza virgolette).
pub type InfoSistema = HashMap<String, String>;

/// L'ultimo carattere mai "-": per apt "nome-" vuol dire RIMUOVI (e gira da root); "g++" resta valido.
/// `None` solo se la regola non si compila (non succede: lo verifica un collaudo); allora nessun
/// nome passa.
pub static NOME_OK: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9](?:[a-z0-9@._+-]{0,98}[a-z0-9+])?$").ok());

/// True se `nome` passa la lista bianca dei nomi di pacchetto (`NOME_OK.match(nome)`).
/// Al contrario di Python, un a-capo in fondo NON passa (in Python `$` lo lascia passare).
pub fn nome_ok(nome: &str) -> bool {
    combacia(&NOME_OK, nome)
}

/// Su Fedora e openSUSE i nomi hanno anche le maiuscole (NetworkManager, MozillaFirefox). Resta la
/// stessa lista bianca: niente spazi, niente caratteri di shell, mai un «-» davanti o in fondo.
pub static NOME_RPM_OK: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9](?:[A-Za-z0-9._+-]{0,98}[A-Za-z0-9+])?$").ok());

/// `nome_ok` secondo la famiglia (dnf e zypper ammettono le maiuscole).
pub fn nome_valido(fam: &str, nome: &str) -> bool {
    match fam {
        "dnf" | "zypper" => combacia(&NOME_RPM_OK, nome),
        _ => nome_ok(nome),
    }
}

/// Una regola fallita (mai compilata) non lascia passare niente.
pub(crate) fn combacia(regola: &LazyLock<Option<Regex>>, testo: &str) -> bool {
    regola.as_ref().is_some_and(|r| r.is_match(testo))
}

/// Gli spazi di `str.split()`/`str.strip()` di Python: quelli Unicode piu' i separatori \x1c-\x1f.
pub(crate) fn spazio(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.splitlines()` di Python: si va a capo anche con \r, \v, \f, \x1c-\x1e, \x85, \u{2028}, \u{2029}.
pub(crate) fn righe(testo: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut inizio = 0;
    let mut caratteri = testo.char_indices().peekable();
    while let Some((i, c)) = caratteri.next() {
        let fine_riga = matches!(
            c,
            '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !fine_riga {
            continue;
        }
        out.push(testo.get(inizio..i).unwrap_or_default());
        let mut dopo = i + c.len_utf8();
        if c == '\r'
            && let Some(&(j, '\n')) = caratteri.peek()
        {
            caratteri.next();
            dopo = j + 1;
        }
        inizio = dopo;
    }
    if inizio < testo.len() {
        out.push(testo.get(inizio..).unwrap_or_default());
    }
    out
}

/// `str.strip()` di Python.
pub(crate) fn togli_spazi(s: &str) -> &str {
    s.trim_matches(spazio)
}

/// Legge `os-release` (dal testo dato, o dai file del sistema se `None`): {chiave: valore}.
pub fn leggi_os_release(testo: Option<&str>) -> InfoSistema {
    let letto;
    let testo = match testo {
        Some(t) => t,
        None => {
            // collaudi: un os-release finto (Debian, Arch...) anche su Windows e Mac
            if let Some(finto) = crate::innesto!("pacchetti_linux.os_release", String) {
                return leggi_os_release(Some(&finto));
            }
            // un file illeggibile (anche non UTF-8) = si prova il prossimo
            let Some(t) =
                ["/etc/os-release", "/usr/lib/os-release"].iter().find_map(|f| std::fs::read_to_string(f).ok())
            else {
                return InfoSistema::new();
            };
            letto = t;
            &letto
        }
    };
    let mut out = InfoSistema::new();
    for riga in righe(testo) {
        if riga.contains('=')
            && !riga.starts_with('#')
            && let Some((k, v)) = riga.split_once('=')
        {
            let v = togli_spazi(v).trim_matches('"').trim_matches('\'');
            out.insert(togli_spazi(k).to_string(), v.to_string());
        }
    }
    out
}

/// Percorso di Homebrew. Un'app aperta dal Finder ha un PATH corto (/usr/bin:/bin...):
/// si guardano anche i due posti dove Homebrew si installa (Apple Silicon e Intel).
/// Qui il collegamento si segue (come `os.path.isfile`): `/usr/local/bin/brew` di solito lo e'.
pub fn brew() -> Option<String> {
    if let Some(finto) = crate::innesto!("pacchetti_linux.brew", Option<String>) {
        return finto;
    }
    let nel_path = processo::trova("brew").map(|p| testo(&p));
    [nel_path, Some("/opt/homebrew/bin/brew".to_string()), Some("/usr/local/bin/brew".to_string())]
        .into_iter()
        .flatten()
        .find(|p| eseguibile(Path::new(p)))
}

#[cfg(unix)]
fn eseguibile(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn eseguibile(p: &Path) -> bool {
    p.is_file()
}

/// "apt", "dnf", "zypper", "pacman", "brew" (macOS con Homebrew) o `None` (sistema non supportato).
pub fn famiglia(info: Option<&InfoSistema>) -> Option<&'static str> {
    if info.is_none() && ambiente::mac() {
        return brew().map(|_| "brew");
    }
    let letta;
    let info = match info {
        Some(i) => i,
        None => {
            letta = leggi_os_release(None);
            &letta
        }
    };
    let prendi = |k: &str| info.get(k).map(|v| v.to_lowercase()).unwrap_or_default();
    let id = prendi("ID");
    let simili = prendi("ID_LIKE");
    let nomi: Vec<&str> = std::iter::once(id.as_str()).chain(simili.split(spazio).filter(|s| !s.is_empty())).collect();
    if nomi.iter().any(|n| matches!(*n, "debian" | "ubuntu")) {
        return Some("apt");
    }
    if nomi.iter().any(|n| matches!(*n, "arch" | "archlinux")) {
        return Some("pacman");
    }
    if nomi.iter().any(|n| matches!(*n, "fedora" | "rhel" | "centos")) {
        return Some("dnf");
    }
    if nomi.iter().any(|n| *n == "suse" || *n == "sles" || n.starts_with("opensuse")) {
        return Some("zypper");
    }
    None
}

/// Il nome del sistema da mostrare ("Ubuntu 24.04 LTS", "macOS 15.1").
pub fn nome_sistema(info: Option<&InfoSistema>) -> String {
    if info.is_none() && ambiente::mac() {
        return format!("macOS {}", versione_mac()).trim().to_string();
    }
    let letta;
    let info = match info {
        Some(i) => i,
        None => {
            letta = leggi_os_release(None);
            &letta
        }
    };
    [info.get("PRETTY_NAME"), info.get("NAME")]
        .into_iter()
        .flatten()
        .find(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| "Linux".to_string())
}

/// `platform.mac_ver()[0]`: la versione scritta nel file di sistema del Mac ("" se non c'e').
fn versione_mac() -> String {
    static VERSIONE: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"<key>ProductVersion</key>\s*<string>([^<]*)</string>").ok());
    let Ok(plist) = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist") else {
        return String::new();
    };
    VERSIONE
        .as_ref()
        .and_then(|r| r.captures(&plist))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

/// Nome del pacchetto per questa famiglia, solo se valido. `voce` e' la voce del catalogo dei
/// programmi (un oggetto JSON {"apt": "...", "pacman": "...", ...}).
pub fn pacchetto(voce: &serde_json::Value, fam: &str) -> Option<String> {
    let p = voce.as_object()?.get(fam)?.as_str()?;
    nome_valido(fam, p).then(|| p.to_string())
}

/// True se il pacchetto `nome` e' installato (per la famiglia `fam`); ogni problema = false.
pub fn installato(nome: &str, fam: &str) -> bool {
    if !nome_valido(fam, nome) {
        return false;
    }
    let esito = match fam {
        "apt" => processo::esegui(&["dpkg-query", "-W", "-f=${Status}", nome], Some(Duration::from_secs(20)))
            .map(|r| r.riuscito() && r.out.trim().ends_with(" installed")),
        "pacman" => processo::esegui(&["pacman", "-Q", nome], Some(Duration::from_secs(20))).map(|r| r.riuscito()),
        "dnf" | "zypper" => processo::esegui(&["rpm", "-q", nome], Some(Duration::from_secs(20))).map(|r| r.riuscito()),
        "brew" => match brew() {
            Some(b) => processo::esegui(&[&b, "list", "--versions", nome], Some(Duration::from_secs(60)))
                .map(|r| r.riuscito() && !r.out.trim().is_empty()),
            None => Ok(false),
        },
        _ => Ok(false),
    };
    esito.unwrap_or(false)
}

/// True se il programma gira come root (`os.geteuid() == 0`); su Windows mai.
pub fn root() -> bool {
    if let Some(finto) = crate::innesto!("pacchetti_linux.root", bool) {
        return finto;
    }
    siamo_root()
}

#[cfg(unix)]
fn siamo_root() -> bool {
    // SAFETY: geteuid non ha argomenti, non tocca memoria e non puo' fallire.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
fn siamo_root() -> bool {
    false
}

/// Riga di comando che installa `nomi`. Errore `Valore` su nomi non validi.
/// `root`: `None` = guarda se il programma gira gia' come root.
pub fn comando<S: AsRef<str>>(fam: &str, nomi: &[S], root: Option<bool>) -> Esito<Vec<String>> {
    let nomi: Vec<String> = nomi.iter().map(|n| n.as_ref().to_string()).collect();
    let cattivi: Vec<&str> = nomi.iter().filter(|n| !nome_valido(fam, n)).map(String::as_str).collect();
    if !cattivi.is_empty() || nomi.is_empty() {
        let elenco = if cattivi.is_empty() { "(nessuno)".to_string() } else { cattivi.join(", ") };
        return Err(Errore::valore(t("nomi di pacchetto non validi: ") + &elenco));
    }
    if fam == "brew" {
        // Homebrew non vuole root
        let mut c = vec![brew().unwrap_or_else(|| "brew".to_string()), "install".to_string()];
        c.extend(nomi);
        return Ok(c);
    }
    let root = root.unwrap_or_else(self::root);
    let mut prima: Vec<String> = if root { Vec::new() } else { vec!["pkexec".to_string()] };
    match fam {
        "apt" => {
            // un solo pkexec = una sola password: aggiorna gli indici e installa
            let script = "export DEBIAN_FRONTEND=noninteractive; apt-get update && apt-get install -y -- ".to_string()
                + &nomi.join(" ");
            prima.extend(["/bin/sh".to_string(), "-c".to_string(), script]);
            Ok(prima)
        }
        "pacman" => {
            prima.extend(["pacman", "-S", "--needed", "--noconfirm", "--"].map(String::from));
            prima.extend(nomi);
            Ok(prima)
        }
        "dnf" => {
            prima.extend(["dnf", "install", "-y", "--"].map(String::from));
            prima.extend(nomi);
            Ok(prima)
        }
        "zypper" => {
            prima.extend(["zypper", "--non-interactive", "install", "--"].map(String::from));
            prima.extend(nomi);
            Ok(prima)
        }
        _ => Err(Errore::valore(t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew"))),
    }
}

/// True se per installare servirebbe pkexec e non c'e'.
pub fn manca_pkexec() -> bool {
    if ambiente::mac() {
        return false; // Homebrew gira come utente
    }
    !root() && processo::trova("pkexec").is_none()
}

#[cfg(test)]
mod prove;
