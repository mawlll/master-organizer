// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Aggiornamenti dei programmi gia' installati: elenco (winget upgrade, apt list --upgradable,
//! pacman -Qu, dnf check-update, zypper list-updates) e riga di comando per aggiornare SOLO quelli scelti. Si leggono le uscite dei programmi
//! di sistema: tutto quello che non ha la forma attesa si scarta, e gli id passano una lista bianca
//! prima di tornare su una riga di comando.

use std::io;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::base::{Errore, Esito};
use crate::pacchetti_linux::{self, NOME_RPM_OK, combacia, nome_ok, nome_valido, righe, spazio, togli_spazi};
use crate::processo::{self, Opzioni};
use crate::t;

pub mod automatico;
pub mod coda;
#[cfg(windows)]
pub mod console;
pub mod installati;
pub mod urgenza;

/// Un aggiornamento disponibile: (nome, id, versione installata, versione disponibile).
pub type Aggiornamento = (String, String, String, String);

pub static ID_WINGET: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9.+_-]{1,120}$").ok());
pub static VERSIONE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[0-9A-Za-z][0-9A-Za-z.+_~^:-]{0,60}$").ok());
static RIGA_APT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^([^/\s]+)/\S+\s+(\S+)\s+\S+\s+\[.*?:\s*(\S+)\]\s*$").ok());
static RIGA_PACMAN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(\S+)\s+(\S+)\s+->\s+(\S+)").ok());
static RIGA_DNF: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^(\S+)\.(x86_64|noarch|i686|aarch64|ppc64le|s390x|armv7hl)\s+(\S+)\s+\S+\s*$").ok());
static RIGA_BREW: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^(\S+)\s+\(([^)]+)\)\s+(?:<|!=)\s+(\S+)\s*$").ok());

/// True se `id` e' un id di winget accettabile (`ID_WINGET.match`).
pub fn id_winget_ok(id: &str) -> bool {
    combacia(&ID_WINGET, id)
}

/// True se `v` ha la forma di una versione (`VERSIONE.match`).
pub fn versione_ok(v: &str) -> bool {
    combacia(&VERSIONE, v)
}

/// `set(r.strip()) == {"-"}`: una riga fatta solo di trattini (e spazi intorno).
fn solo_trattini(r: &str) -> bool {
    let s = togli_spazi(r);
    !s.is_empty() && s.chars().all(|c| c == '-')
}

/// Uscita di `winget upgrade` -> [(nome, id, versione, disponibile)]. Le intestazioni cambiano con
/// la lingua di Windows: si parte dalla riga di trattini e si legge ogni riga da destra
/// (origine, disponibile, versione, id; il resto e' il nome).
pub fn analizza_winget(testo: &str) -> Vec<Aggiornamento> {
    let mut out = Vec::new();
    let mut dentro = false;
    for r in righe(testo) {
        // l'animazione di winget riscrive la riga con \r: conta l'ultimo pezzo
        let r = r.rsplit('\r').next().unwrap_or_default().trim_end_matches(spazio);
        if !dentro {
            dentro = r.chars().count() > 10 && solo_trattini(r);
            continue;
        }
        if solo_trattini(r) {
            // seconda tabella (aggiornamenti "da indicare a mano")
            continue;
        }
        let p: Vec<&str> = r.split(spazio).filter(|s| !s.is_empty()).collect();
        let n = p.len();
        if n < 5 {
            if togli_spazi(r).is_empty() {
                dentro = false; // fine tabella: dopo puo' essercene un'altra
            }
            continue;
        }
        let (Some(nomi), Some(&ident), Some(&attuale), Some(&nuova)) =
            (p.get(..n - 4), p.get(n - 4), p.get(n - 3), p.get(n - 2))
        else {
            continue;
        };
        let nome = nomi.join(" ");
        if attuale == "<" || ident == "<" {
            // "< 1.2.3": versione non precisa, si salta
            continue;
        }
        if id_winget_ok(ident) && versione_ok(attuale) && versione_ok(nuova) && !nome.is_empty() {
            out.push((nome, ident.to_string(), attuale.to_string(), nuova.to_string()));
        }
    }
    out
}

/// I tre gruppi di una riga che combacia con `regola`.
fn gruppi<'a>(regola: &LazyLock<Option<Regex>>, riga: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    let c = regola.as_ref()?.captures(riga)?;
    Some((c.get(1)?.as_str(), c.get(2)?.as_str(), c.get(3)?.as_str()))
}

/// `apt list --upgradable`: 'nome/suite nuova arch [upgradable from: vecchia]'.
pub fn analizza_apt(testo: &str) -> Vec<Aggiornamento> {
    righe(testo)
        .into_iter()
        .filter_map(|r| gruppi(&RIGA_APT, r))
        .filter(|(nome, nuova, vecchia)| nome_ok(nome) && versione_ok(nuova) && versione_ok(vecchia))
        .map(|(nome, nuova, vecchia)| (nome.to_string(), nome.to_string(), vecchia.to_string(), nuova.to_string()))
        .collect()
}

/// `pacman -Qu`: 'nome vecchia -> nuova'.
pub fn analizza_pacman(testo: &str) -> Vec<Aggiornamento> {
    righe(testo)
        .into_iter()
        .filter_map(|r| gruppi(&RIGA_PACMAN, r))
        .filter(|(nome, vecchia, nuova)| nome_ok(nome) && versione_ok(vecchia) && versione_ok(nuova))
        .map(|(nome, vecchia, nuova)| (nome.to_string(), nome.to_string(), vecchia.to_string(), nuova.to_string()))
        .collect()
}

/// `dnf check-update`: 'nome.architettura  nuova  deposito' (la versione installata non c'e').
/// Dopo «Obsoleting» vengono i pacchetti sostituiti, che non sono aggiornamenti.
pub fn analizza_dnf(testo: &str) -> Vec<Aggiornamento> {
    // fuori da un terminale dnf4 va a capo a 80 colonne: le righe rientrate continuano la precedente
    let mut intere: Vec<String> = Vec::new();
    for r in righe(testo).into_iter().take_while(|r| !r.starts_with("Obsoleting")) {
        match intere.last_mut() {
            Some(prima) if r.starts_with(' ') => {
                prima.push(' ');
                prima.push_str(togli_spazi(r));
            }
            _ => intere.push(r.to_string()),
        }
    }
    intere
        .iter()
        .filter_map(|r| gruppi(&RIGA_DNF, r))
        .filter(|(nome, _, nuova)| combacia(&NOME_RPM_OK, nome) && versione_ok(nuova))
        .map(|(nome, _, nuova)| (nome.to_string(), nome.to_string(), String::new(), nuova.to_string()))
        .collect()
}

/// `zypper list-updates`: tabella 'v | deposito | nome | installata | disponibile | architettura'.
pub fn analizza_zypper(testo: &str) -> Vec<Aggiornamento> {
    righe(testo)
        .into_iter()
        .filter_map(|r| {
            let c: Vec<&str> = r.split('|').map(togli_spazi).collect();
            match c.as_slice() {
                ["v", _, nome, vecchia, nuova, _] if combacia(&NOME_RPM_OK, nome) && versione_ok(vecchia) && versione_ok(nuova) => {
                    Some((nome.to_string(), nome.to_string(), vecchia.to_string(), nuova.to_string()))
                }
                _ => None,
            }
        })
        .collect()
}

/// `brew outdated --verbose`: 'nome (vecchia) < nuova' (formule) o 'nome (vecchia) != nuova' (cask).
pub fn analizza_brew(testo: &str) -> Vec<Aggiornamento> {
    let mut out = Vec::new();
    for r in righe(testo) {
        let Some((nome, installate, nuova)) = gruppi(&RIGA_BREW, r) else {
            continue;
        };
        // piu' versioni installate: l'ultima
        let vecchia = togli_spazi(installate.rsplit(',').next().unwrap_or_default());
        if nome_ok(nome) && versione_ok(vecchia) && versione_ok(nuova) {
            out.push((nome.to_string(), nome.to_string(), vecchia.to_string(), nuova.to_string()));
        }
    }
    out
}

/// Per gli elenchi di dnf, zypper e rpm il codice d'uscita conta: un guasto (niente rete, deposito
/// rotto, blocco di un altro programma) darebbe un elenco vuoto, cioe' «tutto aggiornato».
pub(crate) fn controlla_elenco<S: AsRef<str>>(cmd: &[S], u: &processo::Uscita) -> io::Result<()> {
    let parole: Vec<&str> = cmd.iter().map(|s| s.as_ref()).collect();
    let bene = match parole.as_slice() {
        ["dnf", .., "check-update"] => matches!(u.codice, Some(0 | 100)),
        // 100-103 e 106: avvisi di zypper (aggiornamenti presenti, deposito saltato)
        ["zypper", .., "list-updates"] => matches!(u.codice, Some(0 | 100..=103 | 106)),
        ["rpm", "-qa", ..] => u.codice == Some(0),
        // apt, brew e pacman: guasto solo se oltre al codice c'e' un messaggio d'errore (un
        // elenco letto con un codice strano resta buono). pacman -Qu: 1 = niente da aggiornare
        ["apt", "list", "--upgradable"] | [_, "outdated", "--verbose"] => {
            u.codice == Some(0) || u.err.trim().is_empty()
        }
        ["pacman", "-Qu"] => matches!(u.codice, Some(0 | 1)) || u.err.trim().is_empty(),
        _ => true,
    };
    if bene {
        return Ok(());
    }
    let riga = u.err.lines().map(str::trim).find(|r| !r.is_empty()).unwrap_or_default();
    Err(io::Error::other(format!("{}: {} {riga}", parole[0], u.codice.map_or_else(String::new, |c| c.to_string()))))
}

/// Lancia il comando in inglese (LC_ALL=C) e ne restituisce l'uscita, anche se finisce male
/// (tranne gli elenchi di [`controlla_elenco`]).
fn esegui(cmd: &[String], attesa: Duration) -> io::Result<String> {
    let opzioni = Opzioni {
        attesa: Some(attesa),
        ambiente: vec![("LC_ALL".to_string(), Some("C".to_string())), ("LANG".to_string(), Some("C".to_string()))],
        ..Opzioni::default()
    };
    let u = processo::esegui_con(cmd, &opzioni)?;
    controlla_elenco(cmd, &u)?;
    Ok(u.out)
}

fn parole(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

/// fam = winget | apt | dnf | zypper | pacman | brew. Errore `Io` se il programma di sistema manca o non risponde,
/// `Valore` se la famiglia non e' conosciuta.
pub fn disponibili(fam: &str) -> Esito<Vec<Aggiornamento>> {
    let breve = Duration::from_secs(180);
    let esito = match fam {
        "winget" => {
            esegui(&parole(&["winget", "upgrade", "--accept-source-agreements", "--disable-interactivity"]), breve)
                .map(|o| analizza_winget(&o))
        }
        "apt" => esegui(&parole(&["apt", "list", "--upgradable"]), breve).map(|o| analizza_apt(&o)),
        "pacman" => esegui(&parole(&["pacman", "-Qu"]), breve).map(|o| analizza_pacman(&o)),
        "dnf" => esegui(&parole(&["dnf", "-q", "check-update"]), breve).map(|o| analizza_dnf(&o)),
        "zypper" => {
            esegui(&parole(&["zypper", "--non-interactive", "list-updates"]), breve).map(|o| analizza_zypper(&o))
        }
        "brew" => {
            let Some(b) = pacchetti_linux::brew() else {
                return Err(Errore::Io(io::Error::new(io::ErrorKind::NotFound, t("Homebrew non c'è su questo Mac"))));
            };
            esegui(&[b, "outdated".to_string(), "--verbose".to_string()], Duration::from_secs(300))
                .map(|o| analizza_brew(&o))
        }
        _ => return Err(Errore::valore(t("sistema non supportato"))),
    };
    esito.map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            Errore::Io(io::Error::new(io::ErrorKind::TimedOut, t("il sistema non ha risposto in tempo")))
        } else {
            Errore::Io(e)
        }
    })
}

/// openSUSE Tumbleweed (a rilascio continuo).
pub fn tumbleweed() -> bool {
    pacchetti_linux::leggi_os_release(None).get("ID").is_some_and(|i| i.contains("tumbleweed"))
}

/// La domanda dove non si puo' aggiornare un programma alla volta (Arch, Tumbleweed); `None` altrove.
pub fn domanda_sistema_intero(fam: &str) -> Option<String> {
    match fam {
        "pacman" => Some(t("Su Arch si aggiorna tutto il sistema insieme (gli aggiornamenti a pezzi lo rompono). Procedere?")),
        "zypper" if tumbleweed() => Some(t("Su openSUSE Tumbleweed si aggiorna tutto il sistema insieme (zypper dup). Procedere?")),
        _ => None,
    }
}

/// Riga di comando che aggiorna SOLO `ids`. Errore `Valore` su id non validi.
/// pacman: gli aggiornamenti a pezzi rompono Arch, quindi si aggiorna tutto il sistema.
/// `root`: `None` = guarda se il programma gira gia' come root.
pub fn comando<S: AsRef<str>>(fam: &str, ids: &[S], root: Option<bool>) -> Esito<Vec<String>> {
    let ids: Vec<String> = ids.iter().map(|i| i.as_ref().to_string()).collect();
    let valido = |i: &str| if fam == "winget" { id_winget_ok(i) } else { nome_valido(fam, i) };
    let cattivi: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !valido(i)).collect();
    if !cattivi.is_empty() || ids.is_empty() {
        let elenco = if cattivi.is_empty() { "(nessuno)".to_string() } else { cattivi.join(", ") };
        return Err(Errore::valore(t("nomi non validi: ") + &elenco));
    }
    match fam {
        "winget" => {
            let righe: Vec<String> = ids
                .iter()
                .map(|i| {
                    format!(
                        "winget upgrade --id {i} --exact --silent --accept-package-agreements \
                         --accept-source-agreements --disable-interactivity"
                    )
                })
                .collect();
            Ok(vec!["cmd.exe".to_string(), "/k".to_string(), righe.join(" & ")])
        }
        "brew" => {
            let mut c = vec![pacchetti_linux::brew().unwrap_or_else(|| "brew".to_string()), "upgrade".to_string()];
            c.extend(ids);
            Ok(c)
        }
        "apt" | "pacman" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut prima: Vec<String> = if root { Vec::new() } else { vec!["pkexec".to_string()] };
            if fam == "apt" {
                let script =
                    "export DEBIAN_FRONTEND=noninteractive; apt-get update && apt-get install -y \
                     -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold --only-upgrade -- "
                        .to_string()
                        + &ids.join(" ");
                prima.extend(["/bin/sh".to_string(), "-c".to_string(), script]);
            } else {
                prima.extend(parole(&["pacman", "-Syu", "--noconfirm"]));
            }
            Ok(prima)
        }
        "dnf" | "zypper" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut prima: Vec<String> = if root { Vec::new() } else { vec!["pkexec".to_string()] };
            if fam == "dnf" {
                prima.extend(parole(&["dnf", "upgrade", "-y", "--"]));
                prima.extend(ids);
            } else if tumbleweed() {
                // Tumbleweed e' a rilascio continuo: si aggiorna tutto insieme, come Arch
                prima.extend(parole(&["zypper", "--non-interactive", "dup"]));
            } else {
                prima.extend(parole(&["zypper", "--non-interactive", "update", "--"]));
                prima.extend(ids);
            }
            Ok(prima)
        }
        _ => Err(Errore::valore(t("sistema non supportato"))),
    }
}

#[cfg(test)]
mod prove;
