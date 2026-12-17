// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Tutti i programmi installati, con la versione nuova quando c'e'. Windows: `winget list` per
//! i nomi, `winget upgrade` per le versioni nuove e `winget export` per gli id completi (quando
//! l'uscita non va a una console winget taglia le colonne lunghe con «…», e un id tagliato non
//! si puo' aggiornare). Linux: i pacchetti installati a mano (`apt-mark showmanual` +
//! `dpkg-query`, `pacman -Qe`), macOS: `brew list`. In piu', sempre, i pacchetti con un
//! aggiornamento che l'elenco non mostrava (librerie installate come dipendenze).

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::{
    Aggiornamento, analizza_apt, analizza_brew, analizza_dnf, analizza_pacman, analizza_zypper, id_winget_ok,
    tumbleweed, versione_ok,
};
use crate::base::{Errore, Esito};
use crate::pacchetti_linux::{self, NOME_RPM_OK, combacia, nome_ok, nome_valido, righe, spazio, togli_spazi};
use crate::processo::{self, Opzioni};
use crate::t;

/// Un programma installato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installato {
    pub nome: String,
    /// L'id (winget) o il nome del pacchetto; quello mostrato se non e' stato possibile risolverlo.
    pub id: String,
    pub versione: String,
    /// La versione nuova, se ce n'e' una.
    pub nuova: Option<String>,
    /// True se si puo' aggiornare da qui: versione nuova e id valido sulla riga di comando.
    pub aggiornabile: bool,
    /// True se si puo' disinstallare da qui: id completo e valido sulla riga di comando.
    pub rimovibile: bool,
}

/// Una riga di una tabella di winget: nome, id e le colonne dopo (versione, disponibile, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigaWinget {
    pub nome: String,
    pub id: String,
    pub versione: String,
    pub resto: Vec<String>,
}

/// Quante colonne occupa un carattere sulla console: 2 per i caratteri larghi dell'Asia
/// orientale (winget allinea le colonne cosi'), 0 per i segni che si combinano, 1 per gli altri.
fn colonne(c: char) -> usize {
    let n = c as u32;
    let zero = matches!(n, 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F);
    if zero {
        return 0;
    }
    let larghi = matches!(
        n,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    );
    if larghi { 2 } else { 1 }
}

/// Senza caratteri di controllo (un nome di programma arriva dal registro di Windows).
fn pulito(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}

/// Dove comincia ogni colonna dell'intestazione, contando le colonne della console.
fn inizi(intestazione: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut col = 0;
    let mut prima_spazio = true;
    for c in intestazione.chars() {
        let sp = spazio(c);
        if !sp && prima_spazio {
            out.push(col);
        }
        prima_spazio = sp;
        col += colonne(c);
    }
    out
}

/// La riga tagliata alla colonna `da` della console: (prima, dopo).
fn taglia(riga: &str, da: usize) -> (&str, &str) {
    let mut col = 0;
    for (i, c) in riga.char_indices() {
        if col >= da {
            return riga.split_at(i);
        }
        col += colonne(c);
    }
    (riga, "")
}

/// `set(r.strip()) == {"-"}`, lunga almeno 11.
fn trattini(r: &str) -> bool {
    let s = togli_spazi(r);
    s.chars().count() > 10 && s.chars().all(|c| c == '-')
}

/// Le righe delle tabelle di `winget list` / `winget upgrade`. Le intestazioni cambiano con la
/// lingua: si parte dalla riga di trattini, l'intestazione e' la riga sopra e dice dove comincia la
/// colonna dell'id; il nome e' tutto quello prima, dopo l'id si legge a parole («< 1.2» e' una
/// versione sola). Una riga vuota chiude la tabella: dopo ce ne puo' essere un'altra.
pub fn tabelle_winget(testo: &str) -> Vec<RigaWinget> {
    let linee: Vec<&str> = righe(testo)
        .into_iter()
        // l'animazione di winget riscrive la riga con \r: conta l'ultimo pezzo
        .map(|r| r.rsplit('\r').next().unwrap_or_default().trim_end_matches(spazio))
        .collect();
    let mut out = Vec::new();
    let mut colonne_ora: Option<Vec<usize>> = None;
    for (i, r) in linee.iter().enumerate() {
        if trattini(r) {
            let intestazione = linee.get(..i).unwrap_or_default().iter().rev().find(|x| !togli_spazi(x).is_empty());
            colonne_ora = intestazione.map(|h| inizi(h)).filter(|v| v.len() >= 2);
            continue;
        }
        let Some(inizi_col) = &colonne_ora else { continue };
        if togli_spazi(r).is_empty() {
            colonne_ora = None;
            continue;
        }
        if let Some(celle) = celle(r, inizi_col) {
            let mut celle = celle.into_iter();
            let nome = celle.next().unwrap_or_default();
            let id = celle.next().unwrap_or_default();
            let versione = celle.next().unwrap_or_default();
            let mut resto: Vec<String> = celle.collect();
            while resto.last().is_some_and(String::is_empty) {
                resto.pop();
            }
            if !nome.is_empty() && !id.is_empty() {
                out.push(RigaWinget { nome, id, versione, resto });
            }
        }
    }
    out
}

/// Le celle di una riga, tagliata alle colonne dell'intestazione (un id puo' contenere spazi:
/// «ARP\Machine\X64\AMD Catalyst Install Manager»). `None` se la riga non e' allineata: winget
/// lascia sempre uno spazio prima di ogni colonna, e una cella piena che finisce dentro la
/// colonna dopo vuol dire riga storta (o una frase sotto la tabella): meglio saltarla.
fn celle(riga: &str, inizi_col: &[usize]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut resto = riga;
    let mut fatto = 0; // colonne della console gia' consumate
    for (k, &inizio) in inizi_col.iter().enumerate().skip(1) {
        let (prima, dopo) = taglia(resto, inizio.saturating_sub(fatto));
        if !dopo.is_empty() && !prima.chars().last().is_some_and(spazio) {
            return None;
        }
        if k == 1 && dopo.is_empty() {
            return None; // niente id: non e' una riga della tabella
        }
        fatto += prima.chars().map(colonne).sum::<usize>();
        out.push(pulito(prima));
        resto = dopo;
    }
    out.push(pulito(resto));
    Some(out)
}

/// Gli id completi del file di `winget export` (`Sources[].Packages[].PackageIdentifier`).
pub fn ids_export(testo: &str) -> Vec<String> {
    let Ok(dati) = serde_json::from_str::<Value>(testo.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let fonti = dati.get("Sources").and_then(Value::as_array).cloned().unwrap_or_default();
    fonti
        .iter()
        .filter_map(|f| f.get("Packages").and_then(Value::as_array))
        .flatten()
        .filter_map(|p| p.get("PackageIdentifier").and_then(Value::as_str))
        .filter(|id| id_winget_ok(id))
        .map(str::to_string)
        .collect()
}

/// L'id vero di un id mostrato da winget: com'e' se e' valido, oppure (tagliato con «…») l'unico
/// id completo che comincia allo stesso modo. `None` se non si sa.
pub fn risolvi(mostrato: &str, completi: &[String]) -> Option<String> {
    if let Some(inizio) = mostrato.strip_suffix('\u{2026}') {
        let mut c = completi.iter().filter(|x| x.starts_with(inizio) && x.len() > inizio.len());
        return match (c.next(), c.next()) {
            (Some(unico), None) => Some(unico.clone()),
            _ => None,
        };
    }
    id_winget_ok(mostrato).then(|| mostrato.to_string())
}

/// Mette insieme `winget list`, `winget upgrade` e gli id completi di `winget export`.
pub fn unisci_winget(elenco: &[RigaWinget], aggiornamenti: &[RigaWinget], completi: &[String]) -> Vec<Installato> {
    let mut nuove: HashMap<String, String> = HashMap::new();
    let mut nomi_nuovi: Vec<(String, String, String)> = Vec::new();
    for a in aggiornamenti {
        let Some(nuova) = a.resto.first().filter(|v| versione_ok(v)) else { continue };
        let id = risolvi(&a.id, completi).unwrap_or_else(|| a.id.clone());
        nuove.insert(id.clone(), nuova.clone());
        nomi_nuovi.push((id, a.nome.clone(), a.versione.clone()));
    }
    let mut visti: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for r in elenco {
        let vero = risolvi(&r.id, completi);
        let id = vero.clone().unwrap_or_else(|| r.id.clone());
        let nuova = nuove.get(&id).cloned();
        let aggiornabile = nuova.is_some() && vero.is_some();
        visti.insert(id.clone());
        let rimovibile = vero.is_some();
        out.push(Installato { nome: r.nome.clone(), id, versione: r.versione.clone(), nuova, aggiornabile, rimovibile });
    }
    for (id, nome, versione) in nomi_nuovi {
        if visti.insert(id.clone()) {
            let nuova = nuove.get(&id).cloned();
            let aggiornabile = id_winget_ok(&id);
            out.push(Installato { nome, id, versione, nuova, aggiornabile, rimovibile: aggiornabile });
        }
    }
    ordina(&mut out);
    out
}

/// Prima quelli da aggiornare, poi per nome (senza badare alle maiuscole).
fn ordina(v: &mut [Installato]) {
    v.sort_by_cached_key(|x| (!x.aggiornabile, x.nome.to_lowercase(), x.id.clone()));
}

/// `apt-mark showmanual`: un nome per riga.
pub fn analizza_manuali(testo: &str) -> HashSet<String> {
    righe(testo).into_iter().map(togli_spazi).filter(|n| nome_ok(n)).map(str::to_string).collect()
}

/// `dpkg-query -W -f '${db:Status-Abbrev}\t${Package}\t${Version}\n'`: solo i pacchetti «ii»
/// (installati davvero) e, se `manuali` non e' vuoto, solo quelli.
pub fn analizza_dpkg(testo: &str, manuali: &HashSet<String>) -> Vec<(String, String)> {
    righe(testo)
        .into_iter()
        .filter_map(|r| {
            let mut p = r.split('\t');
            let (stato, nome, versione) = (p.next()?, p.next()?, p.next()?);
            (togli_spazi(stato) == "ii").then(|| (togli_spazi(nome), togli_spazi(versione)))
        })
        .filter(|(n, v)| nome_ok(n) && versione_ok(v) && (manuali.is_empty() || manuali.contains(*n)))
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

/// `pacman -Qe` e `brew list --versions`: «nome versione [altre versioni]» (conta l'ultima).
pub fn analizza_nome_versione(testo: &str) -> Vec<(String, String)> {
    righe(testo)
        .into_iter()
        .filter_map(|r| {
            let p: Vec<&str> = r.split(spazio).filter(|s| !s.is_empty()).collect();
            match p.as_slice() {
                [nome, .., versione] if p.len() >= 2 => Some(((*nome).to_string(), (*versione).to_string())),
                _ => None,
            }
        })
        .filter(|(n, v)| nome_ok(n) && versione_ok(v))
        .collect()
}

/// `rpm -qa --qf '%{NAME}\t%{VERSION}-%{RELEASE}\n'`, senza le chiavi GPG (non sono programmi).
pub fn analizza_rpm(testo: &str) -> Vec<(String, String)> {
    righe(testo)
        .into_iter()
        .filter_map(|r| r.split_once('\t'))
        .map(|(n, v)| (togli_spazi(n), togli_spazi(v)))
        .filter(|(n, v)| *n != "gpg-pubkey" && combacia(&NOME_RPM_OK, n) && versione_ok(v))
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

/// I pacchetti installati con le loro versioni nuove (apt, dnf, zypper, pacman, brew).
pub fn unisci_pacchetti(installati: &[(String, String)], aggiornamenti: &[Aggiornamento]) -> Vec<Installato> {
    let nuove: HashMap<&str, &str> = aggiornamenti.iter().map(|a| (a.1.as_str(), a.3.as_str())).collect();
    let mut visti: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for (nome, versione) in installati {
        if !visti.insert(nome.as_str()) {
            continue;
        }
        let nuova = nuove.get(nome.as_str()).map(|s| (*s).to_string());
        let aggiornabile = nuova.is_some();
        let rimovibile = combacia(&NOME_RPM_OK, nome); // i nomi arrivano gia' filtrati dalle analisi
        out.push(Installato {
            nome: nome.clone(),
            id: nome.clone(),
            versione: versione.clone(),
            nuova,
            aggiornabile,
            rimovibile,
        });
    }
    for (nome, id, vecchia, nuova) in aggiornamenti {
        if visti.insert(id.as_str()) {
            out.push(Installato {
                nome: nome.clone(),
                id: id.clone(),
                versione: vecchia.clone(),
                nuova: Some(nuova.clone()),
                aggiornabile: true,
                rimovibile: nome_ok(id),
            });
        }
    }
    ordina(&mut out);
    out
}

/// Lancia il comando in inglese (LC_ALL=C): l'uscita anche se finisce male. Un programma che
/// manca o non risponde e' un errore.
fn esegui(cmd: &[&str], attesa: Duration) -> Esito<String> {
    let opzioni = Opzioni {
        attesa: Some(attesa),
        ambiente: vec![("LC_ALL".to_string(), Some("C".to_string())), ("LANG".to_string(), Some("C".to_string()))],
        ..Opzioni::default()
    };
    let cmd: Vec<String> = cmd.iter().map(|s| (*s).to_string()).collect();
    match processo::esegui_con(&cmd, &opzioni) {
        Ok(u) => {
            super::controlla_elenco(&cmd, &u).map_err(Errore::Io)?;
            Ok(u.out)
        }
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            Err(Errore::Io(io::Error::new(io::ErrorKind::TimedOut, t("il sistema non ha risposto in tempo"))))
        }
        Err(e) => Err(Errore::Io(e)),
    }
}

/// Il file di `winget export` in una cartella temporanea, letto e poi cancellato.
fn export_winget(attesa: Duration) -> Vec<String> {
    let nome = format!(
        "organizer-winget-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default()
    );
    let file = std::env::temp_dir().join(nome);
    let percorso = file.display().to_string();
    let cmd = [
        "winget",
        "export",
        "-o",
        percorso.as_str(),
        "--include-versions",
        "--accept-source-agreements",
        "--disable-interactivity",
    ];
    // winget export finisce male quando un programma non viene da nessuna fonte: il file c'e' lo stesso
    let _ = esegui(&cmd, attesa);
    let ids = leggi_e_cancella(&file);
    ids_export(&ids)
}

fn leggi_e_cancella(file: &Path) -> String {
    let testo = std::fs::read_to_string(file).unwrap_or_default();
    let _ = std::fs::remove_file(file);
    testo
}

/// fam = winget | apt | dnf | zypper | pacman | brew. Errore `Io` se il programma di sistema manca o non risponde,
/// `Valore` se la famiglia non e' conosciuta.
pub fn installati(fam: &str) -> Esito<Vec<Installato>> {
    let attesa = Duration::from_secs(180);
    let opzioni = ["--accept-source-agreements", "--disable-interactivity"];
    match fam {
        "winget" => {
            let elenco = esegui(&["winget", "list", opzioni[0], opzioni[1]], attesa)?;
            let aggiornamenti = esegui(&["winget", "upgrade", opzioni[0], opzioni[1]], attesa)?;
            let elenco = tabelle_winget(&elenco);
            let aggiornamenti = tabelle_winget(&aggiornamenti);
            let tagliati = elenco.iter().chain(&aggiornamenti).any(|r| r.id.ends_with('\u{2026}'));
            let completi = if tagliati { export_winget(attesa) } else { Vec::new() };
            Ok(unisci_winget(&elenco, &aggiornamenti, &completi))
        }
        "apt" => {
            let manuali = analizza_manuali(&esegui(&["apt-mark", "showmanual"], attesa)?);
            let formato = "${db:Status-Abbrev}\t${Package}\t${Version}\n";
            let tutti = esegui(&["dpkg-query", "-W", "-f", formato], attesa)?;
            let nuovi = analizza_apt(&esegui(&["apt", "list", "--upgradable"], attesa)?);
            Ok(unisci_pacchetti(&analizza_dpkg(&tutti, &manuali), &nuovi))
        }
        "pacman" => {
            let tutti = analizza_nome_versione(&esegui(&["pacman", "-Qe"], attesa)?);
            let nuovi = analizza_pacman(&esegui(&["pacman", "-Qu"], attesa)?);
            Ok(unisci_pacchetti(&tutti, &nuovi))
        }
        "dnf" | "zypper" => {
            let formato = "%{NAME}\t%{VERSION}-%{RELEASE}\n";
            let mut tutti = analizza_rpm(&esegui(&["rpm", "-qa", "--qf", formato], attesa)?);
            // solo quello che ha chiesto qualcuno, non le dipendenze; se non si sa, tutto
            let nuovi = if fam == "dnf" {
                let chiesti = esegui(&["dnf", "-q", "repoquery", "--userinstalled", "--qf", "%{name}\n"], attesa)?;
                let chiesti: HashSet<&str> = righe(&chiesti).into_iter().map(togli_spazi).collect();
                if tutti.iter().any(|(n, _)| chiesti.contains(n.as_str())) {
                    tutti.retain(|(n, _)| chiesti.contains(n.as_str()));
                }
                analizza_dnf(&esegui(&["dnf", "-q", "check-update"], attesa)?)
            } else {
                let auto = esegui(&["cat", "/var/lib/zypp/AutoInstalled"], attesa)?;
                let auto: HashSet<&str> = righe(&auto).into_iter().map(togli_spazi).collect();
                tutti.retain(|(n, _)| !auto.contains(n.as_str()));
                analizza_zypper(&esegui(&["zypper", "--non-interactive", "list-updates"], attesa)?)
            };
            tutti.sort();
            Ok(unisci_pacchetti(&tutti, &nuovi))
        }
        "brew" => {
            let Some(b) = pacchetti_linux::brew() else {
                return Err(Errore::Io(io::Error::new(io::ErrorKind::NotFound, t("Homebrew non c'è su questo Mac"))));
            };
            let lunga = Duration::from_secs(300);
            let mut tutti = analizza_nome_versione(&esegui(&[b.as_str(), "list", "--versions"], lunga)?);
            tutti.extend(analizza_nome_versione(&esegui(&[b.as_str(), "list", "--cask", "--versions"], lunga)?));
            let nuovi = analizza_brew(&esegui(&[b.as_str(), "outdated", "--verbose"], lunga)?);
            Ok(unisci_pacchetti(&tutti, &nuovi))
        }
        _ => Err(Errore::valore(t("sistema non supportato"))),
    }
}

/// Riga di comando che aggiorna TUTTO quello che ha un aggiornamento.
/// `root`: `None` = guarda se il programma gira gia' come root.
pub fn comando_tutto(fam: &str, root: Option<bool>) -> Esito<Vec<String>> {
    let parole = |p: &[&str]| -> Vec<String> { p.iter().map(|s| (*s).to_string()).collect() };
    match fam {
        "winget" => Ok(parole(&[
            "cmd.exe",
            "/k",
            "winget upgrade --all --silent --accept-package-agreements --accept-source-agreements \
             --disable-interactivity",
        ])),
        "brew" => Ok(vec![pacchetti_linux::brew().unwrap_or_else(|| "brew".to_string()), "upgrade".to_string()]),
        "dnf" | "zypper" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut c: Vec<String> = if root { Vec::new() } else { parole(&["pkexec"]) };
            c.extend(if fam == "dnf" {
                parole(&["dnf", "upgrade", "-y"])
            } else if tumbleweed() {
                parole(&["zypper", "--non-interactive", "dup"])
            } else {
                parole(&["zypper", "--non-interactive", "update"])
            });
            Ok(c)
        }
        "apt" | "pacman" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut c: Vec<String> = if root { Vec::new() } else { parole(&["pkexec"]) };
            if fam == "apt" {
                c.extend(parole(&[
                    "/bin/sh",
                    "-c",
                    "export DEBIAN_FRONTEND=noninteractive; apt-get update && apt-get upgrade -y \
                     -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold",
                ]));
            } else {
                c.extend(parole(&["pacman", "-Syu", "--noconfirm"]));
            }
            Ok(c)
        }
        _ => Err(Errore::valore(t("sistema non supportato"))),
    }
}

/// Pacchetti senza i quali il computer non parte o non si gestisce piu' (o il programma stesso):
/// da qui non si tolgono, nemmeno se l'utente li spunta.
pub fn critico(fam: &str, id: &str) -> bool {
    let id = id.to_lowercase();
    match fam {
        "winget" => matches!(id.as_str(), "microsoft.appinstaller" | "microsoft.desktopappinstaller")
            || id.starts_with("microsoft.windowsappruntime")
            || id.contains("organizer"),
        _ => {
            let base = id.split(':').next().unwrap_or(&id);
            // Fedora e openSUSE
            const RPM: [&str; 14] = [
                "rpm", "dnf", "dnf5", "zypper", "libzypp", "filesystem", "selinux-policy", "fedora-release",
                "opensuse-release", "kernel", "kernel-core", "kernel-default", "shim-x64", "firewalld",
            ];
            if RPM.contains(&base) || base.starts_with("kernel-") || base.starts_with("grub2") {
                return true;
            }
            const ESATTI: [&str; 22] = [
                "linux", "base", "glibc", "pacman", "sudo", "systemd", "apt", "dpkg", "libc6", "bash", "coreutils",
                "pkexec", "polkit", "policykit-1", "network-manager", "networkmanager", "grub", "ubuntu-desktop",
                "ubuntu-minimal", "ubuntu-standard", "linux-firmware", "organizer",
            ];
            const INIZI: [&str; 6] = ["linux-image", "linux-generic", "linux-headers", "grub-", "polkit-", "systemd-"];
            ESATTI.contains(&base) || INIZI.iter().any(|i| base.starts_with(i))
        }
    }
}

/// Dal telefono non si disinstallano, oltre ai [`critico`], i pacchetti che tengono in piedi il PC
/// o il collegamento: runtime (Visual C++, .NET, WebView2, Edge), driver (schede video, audio,
/// rete), VPN e reti private, antivirus. Chi e' lontano non vede le domande e non puo' rimediare.
/// Solo per togliere: aggiornarli resta permesso.
pub fn critico_dal_telefono(fam: &str, id: &str) -> bool {
    if critico(fam, id) {
        return true;
    }
    if fam != "winget" {
        return false;
    }
    let id = id.to_lowercase();
    const INIZI: [&str; 16] = [
        "microsoft.vcredist", "microsoft.dotnet", "microsoft.edgewebview2runtime", "microsoft.edge", "tailscale.",
        "wireguard.", "cloudflare.", "nvidia.", "amd.", "intel.", "realtek.", "nordsecurity.", "proton.vpn",
        "malwarebytes.", "eset.", "avg.",
    ];
    const PAROLE: [&str; 5] = ["openvpn", "protonvpn", "kaspersky", "bitdefender", "avast"];
    INIZI.iter().any(|i| id.starts_with(i)) || PAROLE.iter().any(|p| id.contains(p))
}

/// Riga di comando che disinstalla SOLO `ids`. Errore `Valore` su id non validi.
/// winget: una riga per programma, senza `--silent` (il programma di disinstallazione mostra le sue
/// domande); apt: `remove` (i file di configurazione restano); pacman: `-R` (si rifiuta da solo se
/// un altro pacchetto ne ha bisogno); brew: `uninstall` (idem).
/// `root`: `None` = guarda se il programma gira gia' come root.
pub fn comando_rimuovi<S: AsRef<str>>(fam: &str, ids: &[S], root: Option<bool>) -> Esito<Vec<String>> {
    let ids: Vec<String> = ids.iter().map(|i| i.as_ref().to_string()).collect();
    let valido = |i: &str| if fam == "winget" { id_winget_ok(i) } else { nome_valido(fam, i) };
    let cattivi: Vec<&str> = ids.iter().map(String::as_str).filter(|i| !valido(i)).collect();
    if !cattivi.is_empty() || ids.is_empty() {
        let elenco = if cattivi.is_empty() { "(nessuno)".to_string() } else { cattivi.join(", ") };
        return Err(Errore::valore(t("nomi non validi: ") + &elenco));
    }
    let critici: Vec<&str> = ids.iter().filter(|i| critico(fam, i)).map(String::as_str).collect();
    if !critici.is_empty() {
        return Err(Errore::valore(t("Pacchetto del sistema, non si disinstalla da qui: ") + &critici.join(", ")));
    }
    match fam {
        "winget" => {
            let righe: Vec<String> = ids
                .iter()
                .map(|i| format!("winget uninstall --id {i} --exact --accept-source-agreements --disable-interactivity"))
                .collect();
            Ok(vec!["cmd.exe".to_string(), "/k".to_string(), righe.join(" & ")])
        }
        "brew" => {
            let mut c = vec![pacchetti_linux::brew().unwrap_or_else(|| "brew".to_string()), "uninstall".to_string()];
            c.extend(ids);
            Ok(c)
        }
        "apt" | "pacman" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut c: Vec<String> = if root { Vec::new() } else { vec!["pkexec".to_string()] };
            if fam == "apt" {
                let script = "export DEBIAN_FRONTEND=noninteractive; apt-get remove -y -- ".to_string() + &ids.join(" ");
                c.extend(["/bin/sh".to_string(), "-c".to_string(), script]);
            } else {
                c.extend(["pacman".to_string(), "-R".to_string(), "--noconfirm".to_string()]);
                c.extend(ids);
            }
            Ok(c)
        }
        // `rpm -e` si rifiuta se un altro pacchetto ne ha bisogno (dnf e zypper toglierebbero anche quello)
        "dnf" | "zypper" => {
            let root = root.unwrap_or_else(pacchetti_linux::root);
            let mut c: Vec<String> = if root { Vec::new() } else { vec!["pkexec".to_string()] };
            c.extend(["rpm".to_string(), "-e".to_string(), "--".to_string()]);
            c.extend(ids);
            Ok(c)
        }
        _ => Err(Errore::valore(t("sistema non supportato"))),
    }
}

/// I pacchetti che `apt-get -s remove` toglierebbe (righe «Remv nome [versione]»).
pub fn analizza_simulazione_apt(testo: &str) -> Vec<String> {
    let mut out: Vec<String> = testo
        .lines()
        .filter_map(|r| r.strip_prefix("Remv "))
        .filter_map(|r| r.split_whitespace().next())
        .map(|n| n.split(':').next().unwrap_or(n)) // «libc6:i386»: conta il nome
        .filter(|n| nome_ok(n))
        .map(str::to_string)
        .collect();
    out.dedup();
    out
}

/// Prima di disinstallare con apt: TUTTI i pacchetti che se ne andrebbero (anche quelli che
/// dipendono dagli spuntati), senza toccare niente e senza permessi. Con gli altri sistemi sono gli
/// stessi id: pacman e brew si rifiutano da soli se servono ad altro.
pub fn anteprima_rimozione<S: AsRef<str>>(fam: &str, ids: &[S]) -> Esito<Vec<String>> {
    let ids: Vec<String> = ids.iter().map(|i| i.as_ref().to_string()).collect();
    if fam != "apt" {
        return Ok(ids);
    }
    if ids.is_empty() || !ids.iter().all(|i| nome_ok(i)) {
        return Err(Errore::valore(t("nomi non validi: ") + &ids.join(", ")));
    }
    let mut cmd: Vec<&str> = vec!["apt-get", "-s", "remove", "--"];
    cmd.extend(ids.iter().map(String::as_str));
    let uscita = esegui(&cmd, Duration::from_secs(120))?;
    // «E: Unable to locate package...»: la simulazione e' fallita, non c'e' niente da mostrare
    if let Some(e) = uscita.lines().find(|r| r.starts_with("E: ")) {
        return Err(Errore::valore(e.trim().to_string()));
    }
    Ok(analizza_simulazione_apt(&uscita))
}

#[cfg(test)]
#[path = "prove_installati.rs"]
mod prove;

// --- quali programmi si toccano in silenzio (Windows) ------------------------------------------------

/// Una voce del registro di Windows «Programmi e funzionalita'».
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct VoceRegistro {
    #[serde(default, rename = "n")]
    pub nome: String,
    #[serde(default, rename = "u")]
    pub disinstalla: String,
    #[serde(default, rename = "q")]
    pub silenziosa: String,
}

/// Il disinstallatore di questa voce si lascia comandare senza finestre? E' una PREVISIONE dal tipo di
/// programma, non una garanzia: vale se c'e' un comando silenzioso dichiarato dal programma, se e' un MSI
/// (`msiexec`, sempre silenzioso con `/qn`) o se e' Inno Setup (`unins000.exe`, accetta `/VERYSILENT`).
/// NSIS e gli altri «exe» non contano: ArtCraft e' NSIS e ha aperto la sua finestra lo stesso.
pub fn disinstallazione_silenziosa(v: &VoceRegistro) -> bool {
    if !v.silenziosa.trim().is_empty() {
        return true;
    }
    let u = v.disinstalla.trim().to_lowercase();
    if u.is_empty() {
        return false;
    }
    u.starts_with("msiexec") || u.contains("msiexec.exe") || u.contains("\\unins0") && u.contains(".exe")
}

/// Il programma di nome `nome` (come lo scrive winget) si disinstalla in silenzio secondo il registro?
/// Un nome che nel registro c'e' piu' volte conta solo se TUTTE le sue voci sono silenziose. Un nome
/// tagliato da winget con «…» vale solo se il pezzo rimasto combacia con una voce sola del registro.
pub fn silenzioso(nome: &str, voci: &[VoceRegistro]) -> bool {
    let n = nome.trim().to_lowercase();
    let nomi = || voci.iter().map(|v| (v.nome.trim().to_lowercase(), v));
    if let Some(pezzo) = n.strip_suffix('\u{2026}') {
        let pezzo = pezzo.trim_end();
        if pezzo.is_empty() {
            return false;
        }
        let mut uguali = nomi().filter(|(x, _)| x.starts_with(pezzo));
        return match (uguali.next(), uguali.next()) {
            (Some((_, v)), None) => disinstallazione_silenziosa(v),
            _ => false,
        };
    }
    if n.is_empty() {
        return false;
    }
    let mut uguali = nomi().filter(|(x, _)| *x == n).peekable();
    uguali.peek().is_some() && uguali.all(|(_, v)| disinstallazione_silenziosa(v))
}

/// Legge il registro (HKLM, HKLM 32 bit, HKCU) con PowerShell, in sola lettura. PowerShell col
/// percorso completo (mai cercato nel PATH) e l'uscita in UTF-8 (nomi con accenti o ideogrammi).
#[cfg(windows)]
pub fn leggi_registro() -> Esito<Vec<VoceRegistro>> {
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $p='HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKLM:\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'; \
        $r=@(Get-ItemProperty $p -ErrorAction SilentlyContinue | Where-Object DisplayName | ForEach-Object { @{n=[string]$_.DisplayName;u=[string]$_.UninstallString;q=[string]$_.QuietUninstallString} }); \
        ConvertTo-Json -InputObject $r -Compress";
    let mut cmd = vec![processo::powershell().to_string_lossy().into_owned()];
    cmd.extend(["-NoProfile", "-NonInteractive", "-Command", script].map(String::from));
    let opz = Opzioni { attesa: Some(Duration::from_secs(60)), ..Opzioni::default() };
    let u = processo::esegui_con(&cmd, &opz).map_err(Errore::Io)?;
    leggi_json_registro(&u.out)
}

/// Il JSON scritto da PowerShell (una voce sola o nessuna arrivano comunque come elenco).
pub fn leggi_json_registro(testo: &str) -> Esito<Vec<VoceRegistro>> {
    serde_json::from_str(testo.trim().trim_start_matches('\u{feff}')).map_err(|e| Errore::valore(format!("registro: {e}")))
}

#[cfg(not(windows))]
pub fn leggi_registro() -> Esito<Vec<VoceRegistro>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod prove_silenzio {
    use super::*;

    fn voce(u: &str, q: &str) -> VoceRegistro {
        VoceRegistro { nome: "X".into(), disinstalla: u.into(), silenziosa: q.into() }
    }

    #[test]
    fn si_prevede_il_silenzio_dal_tipo_di_disinstallatore() {
        assert!(disinstallazione_silenziosa(&voce("", "\"C:\\p\\u.exe\" /S")));
        assert!(disinstallazione_silenziosa(&voce("MsiExec.exe /X{44651775-1A24-402D-8FEB-69ABDFC598A0}", "")));
        assert!(disinstallazione_silenziosa(&voce("\"C:\\Programmi\\App\\unins000.exe\"", "")));
        // NSIS come ArtCraft, o niente: non si promette il silenzio
        assert!(!disinstallazione_silenziosa(&voce("\"C:\\Users\\x\\AppData\\Local\\ArtCraft\\uninstall.exe\"", "")));
        assert!(!disinstallazione_silenziosa(&voce("", "")));
    }

    #[test]
    fn il_registro_si_legge_dal_json_di_powershell() {
        let v = leggi_json_registro("\u{feff}[{\"n\":\"ArtCraft\",\"u\":\"x\\\\uninstall.exe\",\"q\":\"\"},{\"n\":\"7-Zip\",\"u\":\"msiexec /x{1}\",\"q\":\"\"}]\r\n").unwrap();
        assert!(silenzioso("7-Zip", &v) && !silenzioso("ArtCraft", &v) && !silenzioso("Altro", &v));
    }

    fn di(nome: &str, u: &str) -> VoceRegistro {
        VoceRegistro { nome: nome.into(), disinstalla: u.into(), silenziosa: String::new() }
    }

    #[test]
    fn un_nome_doppio_o_tagliato_non_promette_il_silenzio() {
        let msi = "msiexec /x{1}";
        let nsis = "C:\\p\\uninstall.exe";
        // accenti e ideogrammi arrivano interi (PowerShell scrive in UTF-8)
        let v = vec![di("Café Studio", msi), di("写真ツール", msi), di("Doppio", msi), di("Doppio", nsis), di("Lungo nome di programma uno", msi)];
        assert!(silenzioso("café studio", &v) && silenzioso("写真ツール", &v));
        // lo stesso nome con due disinstallatori diversi: non si sa quale tocca, non e' silenzioso
        assert!(!silenzioso("Doppio", &v));
        // tagliato da winget: vale se il pezzo combacia con una voce sola
        assert!(silenzioso("Lungo nome di\u{2026}", &v));
        let mut due = v.clone();
        due.push(di("Lungo nome di programma due", msi));
        assert!(!silenzioso("Lungo nome di\u{2026}", &due));
        assert!(!silenzioso("\u{2026}", &v) && !silenzioso("", &v));
    }

    #[test]
    fn dal_telefono_non_si_tolgono_driver_runtime_vpn_e_antivirus() {
        for id in [
            "Microsoft.VCRedist.2015+.x64", "Microsoft.DotNet.DesktopRuntime.8", "Microsoft.EdgeWebView2Runtime", "Microsoft.Edge",
            "tailscale.tailscale", "WireGuard.WireGuard", "Cloudflare.Warp", "Nvidia.GeForceExperience", "AMD.RyzenMaster",
            "Intel.IntelDriverAndSupportAssistant", "Realtek.AudioDriver", "OpenVPNTechnologies.OpenVPN", "NordSecurity.NordVPN",
            "Proton.ProtonVPN", "Malwarebytes.Malwarebytes", "ESET.Nod32", "Kaspersky.KasperskyFree", "Bitdefender.Bitdefender",
            "XPDNZ9TBFFRGGB.AvastFreeAntivirus", "AVG.AVG", "Microsoft.AppInstaller",
        ] {
            assert!(critico_dal_telefono("winget", id), "{id}");
        }
        assert!(!critico_dal_telefono("winget", "VideoLAN.VLC") && !critico_dal_telefono("apt", "nvidia-driver"));
        // il controllo e' solo per togliere dal telefono: dal PC (e per aggiornarli) restano normali
        assert!(!critico("winget", "tailscale.tailscale") && !critico("winget", "Microsoft.VCRedist.2015+.x64"));
    }
}
