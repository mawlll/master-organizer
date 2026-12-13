// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di aggiorna (tests/test_nuove_010.py::TestAggiorna, tests/test_mac.py::TestHomebrew).

use std::sync::{Arc, Mutex};

use super::*;
use crate::processo::{EseguiFinto, Uscita};
use crate::prova::Prova;

const WINGET: &str = "   -\r   \\\r                                                                                \r
Nome                           ID                      Versione    Disponibile Origine
---------------------------------------------------------------------------------------
7-Zip 26.03 (x64)              7zip.7zip               26.03       26.06       winget
Bionic 1.1.10+8                ElementLabs.Bionic      1.1.10+8    1.2.6+2     winget
Vecchio Programma              Ditta.Vecchio           < 2.0       3.0         winget
Cattivo & calc                 a&calc                  1.0         2.0         winget
3 aggiornamenti disponibili.

I pacchetti seguenti hanno un aggiornamento disponibile, ma richiedono la selezione esplicita:
Nome     ID            Versione Disponibile Origine
---------------------------------------------------
Discord  Discord.Discord 1.0.9  1.0.10      winget
";

fn q(a: &str, b: &str, c: &str, d: &str) -> Aggiornamento {
    (a.to_string(), b.to_string(), c.to_string(), d.to_string())
}

// tests/test_nuove_010.py::TestAggiorna
#[test]
fn test_winget_letto_da_destra_e_filtrato() {
    let r = analizza_winget(WINGET);
    let ids: Vec<&str> = r.iter().map(|x| x.1.as_str()).collect();
    assert_eq!(ids, ["7zip.7zip", "ElementLabs.Bionic", "Discord.Discord"]);
    assert_eq!(r[0], q("7-Zip 26.03 (x64)", "7zip.7zip", "26.03", "26.06"));
}

// tests/test_nuove_010.py::TestAggiorna
#[test]
fn test_apt_e_pacman() {
    let apt = "Listing... Done\n\
               vlc/jammy-updates 3.0.20-1 amd64 [upgradable from: 3.0.16-1]\n\
               cattivo;rm/jammy 1 amd64 [upgradable from: 0]\n";
    assert_eq!(analizza_apt(apt), [q("vlc", "vlc", "3.0.16-1", "3.0.20-1")]);
    assert_eq!(analizza_pacman("vlc 3.0.16-1 -> 3.0.20-1\nriga strana\n"), [q("vlc", "vlc", "3.0.16-1", "3.0.20-1")]);
}

// tests/test_nuove_010.py::TestAggiorna
#[test]
fn test_comando_solo_id_validi() {
    let _p = Prova::nuova();
    let c = comando("winget", &["7zip.7zip", "Discord.Discord"], None).unwrap();
    assert_eq!(c[..2], ["cmd.exe", "/k"]);
    assert_eq!(c[2].matches("winget upgrade --id").count(), 2);
    for cattivo in ["a&calc", "x y", "a|b", "", "\"q\""] {
        assert!(matches!(comando("winget", &[cattivo], None), Err(Errore::Valore(_))), "{cattivo}");
    }
    assert!(matches!(comando("apt", &["nano-"], None), Err(Errore::Valore(_))));
    assert!(comando("apt", &["vlc"], Some(true)).unwrap().last().unwrap().contains("--only-upgrade -- vlc"));
    assert_eq!(comando("pacman", &["vlc"], Some(true)).unwrap(), ["pacman", "-Syu", "--noconfirm"]);
}

// tests/test_mac.py::TestHomebrew
#[test]
fn test_brew_outdated() {
    let testo = "ffmpeg (7.1_1) < 8.0\nvlc (3.0.20) != 3.0.21\nwget (1.24.5, 1.25.0) < 1.25.1\n\
                 rotto senza versione\n--rimuovi (1.0) < 2.0\n";
    let atteso = if versione_ok("7.1_1") {
        vec![
            q("ffmpeg", "ffmpeg", "7.1_1", "8.0"),
            q("vlc", "vlc", "3.0.20", "3.0.21"),
            q("wget", "wget", "1.25.0", "1.25.1"),
        ]
    } else {
        vec![q("vlc", "vlc", "3.0.20", "3.0.21"), q("wget", "wget", "1.25.0", "1.25.1")]
    };
    assert_eq!(analizza_brew(testo), atteso);
    assert!(versione_ok("7.1_1"));
}

// tests/test_mac.py::TestHomebrew (la parte di aggiorna)
#[test]
fn test_comandi_senza_root_e_senza_nomi_cattivi() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert_eq!(comando("brew", &["vlc"], None).unwrap(), ["/opt/homebrew/bin/brew", "upgrade", "vlc"]);
    assert!(matches!(comando("brew", &["vlc; rm -rf ~"], None), Err(Errore::Valore(_))));
}

// --- collaudi nuovi (Rust) ---

#[test]
fn regole_compilate() {
    assert!(ID_WINGET.is_some() && VERSIONE.is_some());
    assert!(RIGA_APT.is_some() && RIGA_PACMAN.is_some() && RIGA_BREW.is_some());
    assert!(!id_winget_ok("x"));
    assert!(id_winget_ok("7zip.7zip"));
    assert!(!versione_ok("1.0\n"));
}

#[test]
fn winget_casi_limite() {
    // senza riga di trattini nessuna tabella; una tabella con 4 colonne si scarta
    assert!(analizza_winget("Nome ID Versione Disponibile Origine\nA a.a 1 2 winget\n").is_empty());
    assert_eq!(analizza_winget("-----------\nNome ID V D O\n"), [q("Nome", "ID", "V", "D")]);
    assert!(analizza_winget("").is_empty());
    assert!(analizza_winget("-----------\nA b.c 1 2\n").is_empty());
    // riga vuota = fine tabella: dopo serve un'altra riga di trattini
    assert!(analizza_winget("-----------\n\nA b.c 1 2 winget\n").is_empty());
    // nomi non ASCII contati a caratteri
    assert_eq!(
        analizza_winget("ééééééééééé\n-----------\nCittà Ünïcode  a.b  1.0  2.0  winget\n"),
        [q("Città Ünïcode", "a.b", "1.0", "2.0")]
    );
}

#[test]
fn brew_piu_versioni_e_vuote() {
    assert!(analizza_brew("wget (1.24.5, ) < 1.25.1\n").is_empty());
    assert_eq!(analizza_brew("wget (1.24.5,1.25.0) < 1.25.1   \n"), [q("wget", "wget", "1.25.0", "1.25.1")]);
}

#[test]
fn messaggi_degli_errori() {
    let _p = Prova::nuova();
    assert_eq!(comando("winget", &["a&b", "x"], None).unwrap_err().to_string(), "nomi non validi: a&b, x");
    assert_eq!(comando::<&str>("apt", &[], None).unwrap_err().to_string(), "nomi non validi: (nessuno)");
    assert_eq!(comando("apk", &["vlc"], Some(true)).unwrap_err().to_string(), "sistema non supportato");
    assert_eq!(disponibili("apk").unwrap_err().to_string(), "sistema non supportato");
}

#[test]
fn winget_riga_esatta() {
    let _p = Prova::nuova();
    let c = comando("winget", &["7zip.7zip"], None).unwrap();
    assert_eq!(
        c[2],
        "winget upgrade --id 7zip.7zip --exact --silent --accept-package-agreements \
         --accept-source-agreements --disable-interactivity"
    );
    assert_eq!(comando("apt", &["vlc", "gimp"], Some(false)).unwrap()[..3], ["pkexec", "/bin/sh", "-c"]);
}

#[test]
fn disponibili_con_comandi_finti() {
    let p = Prova::nuova();
    type Chiamate = Arc<Mutex<Vec<(Vec<String>, Opzioni)>>>;
    let visti: Chiamate = Arc::default();
    let registro = Arc::clone(&visti);
    let finto: EseguiFinto = Arc::new(move |c, o| {
        registro.lock().unwrap().push((c.to_vec(), o.clone()));
        let out = match c.first().map(String::as_str) {
            Some("winget") => WINGET,
            Some("apt") => "vlc/jammy-updates 3.0.20-1 amd64 [upgradable from: 3.0.16-1]\n",
            Some("pacman") => "vlc 3.0.16-1 -> 3.0.20-1\n",
            _ => "vlc (3.0.20) != 3.0.21\n",
        };
        // anche un codice di uscita diverso da 0 restituisce l'elenco letto (come Python)
        Ok(Uscita { codice: Some(1), out: out.to_string(), err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert_eq!(disponibili("winget").unwrap().len(), 3);
    assert_eq!(disponibili("apt").unwrap(), [q("vlc", "vlc", "3.0.16-1", "3.0.20-1")]);
    assert_eq!(disponibili("pacman").unwrap(), [q("vlc", "vlc", "3.0.16-1", "3.0.20-1")]);
    assert_eq!(disponibili("brew").unwrap(), [q("vlc", "vlc", "3.0.20", "3.0.21")]);
    let visti = visti.lock().unwrap();
    assert_eq!(visti[0].0, ["winget", "upgrade", "--accept-source-agreements", "--disable-interactivity"]);
    assert_eq!(visti[1].0, ["apt", "list", "--upgradable"]);
    assert_eq!(visti[2].0, ["pacman", "-Qu"]);
    assert_eq!(visti[3].0, ["/opt/homebrew/bin/brew", "outdated", "--verbose"]);
    assert_eq!(visti[0].1.attesa, Some(Duration::from_secs(180)));
    assert_eq!(visti[3].1.attesa, Some(Duration::from_secs(300)));
    assert!(visti[0].1.ambiente.contains(&("LC_ALL".to_string(), Some("C".to_string()))));
    assert!(visti[0].1.ambiente.contains(&("LANG".to_string(), Some("C".to_string()))));
}

#[test]
fn disponibili_errori_di_sistema() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.brew", None::<String>);
    let e = disponibili("brew").unwrap_err();
    assert!(e.tipo_io().is_some());
    assert_eq!(e.to_string(), "Homebrew non c'è su questo Mac");
    let lento: EseguiFinto = Arc::new(|_, _| Err(io::Error::from(io::ErrorKind::TimedOut)));
    p.innesta("processo.esegui", lento);
    let e = disponibili("apt").unwrap_err();
    assert_eq!(e.tipo_io(), Some(io::ErrorKind::TimedOut));
    assert_eq!(e.to_string(), "il sistema non ha risposto in tempo");
    let manca: EseguiFinto = Arc::new(|_, _| Err(io::Error::from(io::ErrorKind::NotFound)));
    p.innesta("processo.esegui", manca);
    assert_eq!(disponibili("winget").unwrap_err().tipo_io(), Some(io::ErrorKind::NotFound));
}

#[test]
fn test_dnf_e_zypper() {
    let _p = Prova::nuova();
    let dnf = "audit-libs.x86_64                    4.2.2-2.fc45               updates\n\
               ca-certificates.noarch 2026.2.94_v10.0.405-1.fc45 updates\nriga strana\n\
               Obsoleting packages\nvecchio.x86_64 1-1 updates\n";
    assert_eq!(
        analizza_dnf(dnf),
        [
            q("audit-libs", "audit-libs", "", "4.2.2-2.fc45"),
            q("ca-certificates", "ca-certificates", "", "2026.2.94_v10.0.405-1.fc45")
        ]
    );
    let zy = "Loading repository data...\n\
              S | Repository | Name | Current Version | Available Version | Arch\n\
              --+------------+------+-----------------+-------------------+-------\n\
              v | Main       | vlc  | 3.0.20-1.1      | 3.0.21-1.2        | x86_64\n";
    assert_eq!(analizza_zypper(zy), [q("vlc", "vlc", "3.0.20-1.1", "3.0.21-1.2")]);
    let a_capo = "NetworkManager-config-connectivity-redhat.noarch\n                                 1:1.48.10-2.el9\n\
                  \x20                                                      baseos\n";
    let nome = "NetworkManager-config-connectivity-redhat";
    assert_eq!(analizza_dnf(a_capo), [q(nome, nome, "", "1:1.48.10-2.el9")]);
    let esce = |c: i32| Uscita { codice: Some(c), out: String::new(), err: "rotto".to_string() };
    for (cmd, buoni, cattivo) in [
        (["dnf", "-q", "check-update"], [0, 100], 1),
        (["zypper", "--non-interactive", "list-updates"], [0, 106], 7),
    ] {
        assert!(buoni.iter().all(|c| controlla_elenco(&cmd, &esce(*c)).is_ok()), "{cmd:?}");
        assert!(controlla_elenco(&cmd, &esce(cattivo)).is_err(), "{cmd:?}");
    }
    assert!(controlla_elenco(&["cat", "/var/lib/zypp/AutoInstalled"], &esce(1)).is_ok());
    // apt, brew e pacman: un guasto non deve sembrare «tutto aggiornato»
    assert!(controlla_elenco(&["apt", "list", "--upgradable"], &esce(0)).is_ok());
    assert!(controlla_elenco(&["apt", "list", "--upgradable"], &esce(100)).is_err());
    assert!(controlla_elenco(&["/opt/homebrew/bin/brew", "outdated", "--verbose"], &esce(1)).is_err());
    assert!(controlla_elenco(&["pacman", "-Qu"], &esce(1)).is_ok());
    assert!(controlla_elenco(&["pacman", "-Qu"], &esce(2)).is_err());
    assert_eq!(comando("dnf", &["vlc"], Some(true)).unwrap(), ["dnf", "upgrade", "-y", "--", "vlc"]);
    assert_eq!(
        comando("zypper", &["vlc"], Some(false)).unwrap(),
        ["pkexec", "zypper", "--non-interactive", "update", "--", "vlc"]
    );
}
