// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di pacchetti_linux (tests/test_linux.py, test_mac.py, test_debug_091.py).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::ambiente::Sistema;
use crate::processo::{EseguiFinto, TrovaFinto, Uscita};
use crate::prova::Prova;

const UBUNTU: &str = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nPRETTY_NAME=\"Ubuntu 24.04 LTS\"\n";
const MINT: &str = "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
const ARCH: &str = "NAME=\"Arch Linux\"\nID=arch\n";
const MANJARO: &str = "ID=manjaro\nID_LIKE=arch\n";
const FEDORA: &str = "ID=fedora\n";

fn fam(testo: &str) -> Option<&'static str> {
    famiglia(Some(&leggi_os_release(Some(testo))))
}

// tests/test_linux.py::TestPacchettiLinux
#[test]
fn test_famiglia() {
    for (testo, atteso) in [
        (UBUNTU, Some("apt")),
        (MINT, Some("apt")),
        ("ID=debian\n", Some("apt")),
        (ARCH, Some("pacman")),
        (MANJARO, Some("pacman")),
        (FEDORA, Some("dnf")),
        ("ID=rocky\nID_LIKE=\"rhel centos fedora\"\n", Some("dnf")),
        ("ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n", Some("zypper")),
        ("ID=opensuse-tumbleweed\n", Some("zypper")),
        ("ID=alpine\n", None),
        ("", None),
    ] {
        assert_eq!(fam(testo), atteso, "{testo}");
    }
    assert_eq!(nome_sistema(Some(&leggi_os_release(Some(UBUNTU)))), "Ubuntu 24.04 LTS");
}

// tests/test_linux.py::TestPacchettiLinux
#[test]
fn test_nomi_lista_bianca() {
    assert_eq!(pacchetto(&json!({"apt": "vlc", "pacman": "vlc"}), "apt").as_deref(), Some("vlc"));
    assert_eq!(pacchetto(&json!({"apt": "libreoffice-writer"}), "apt").as_deref(), Some("libreoffice-writer"));
    let lungo = "x".repeat(101);
    for cattivo in [
        json!("vlc; rm -rf /"),
        json!("$(id)"),
        json!("-y"),
        json!("VLC"),
        json!("a b"),
        json!(""),
        json!(lungo),
        json!(5),
        json!(null),
    ] {
        assert_eq!(pacchetto(&json!({"apt": cattivo}), "apt"), None, "{cattivo}");
    }
    assert_eq!(pacchetto(&json!({"pacman": "vlc"}), "apt"), None);
    assert!(!installato("vlc;id", "apt"));
}

// tests/test_linux.py::TestPacchettiLinux
#[test]
fn test_comandi() {
    let _p = Prova::nuova();
    let c = comando("apt", &["vlc", "gimp"], Some(false)).unwrap();
    assert_eq!(c[..3], ["pkexec", "/bin/sh", "-c"]);
    assert!(c[3].ends_with("apt-get install -y -- vlc gimp"));
    assert_eq!(
        comando("pacman", &["vlc"], Some(true)).unwrap(),
        ["pacman", "-S", "--needed", "--noconfirm", "--", "vlc"]
    );
    assert!(matches!(comando("apt", &["vlc", "x;id"], Some(false)), Err(Errore::Valore(_))));
    assert!(matches!(comando::<&str>("apt", &[], Some(false)), Err(Errore::Valore(_))));
    assert!(matches!(comando("apk", &["vlc"], Some(false)), Err(Errore::Valore(_))));
}

// tests/test_debug_091.py
#[test]
fn test_apt_nome_con_meno_in_fondo_rifiutato() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    assert_eq!(pacchetto(&json!({"apt": "nano-"}), "apt"), None);
    assert_eq!(pacchetto(&json!({"apt": "g++"}), "apt").as_deref(), Some("g++"));
    assert_eq!(pacchetto(&json!({"apt": "vlc"}), "apt").as_deref(), Some("vlc"));
    assert!(matches!(comando("apt", &["coreutils-"], None), Err(Errore::Valore(_))));
}

// tests/test_mac.py::TestHomebrew (la parte di pacchetti_linux; quella di aggiorna sta in aggiorna/prove.rs)
#[test]
fn test_comandi_senza_root_e_senza_nomi_cattivi() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert_eq!(
        comando("brew", &["vlc", "ffmpeg"], None).unwrap(),
        ["/opt/homebrew/bin/brew", "install", "vlc", "ffmpeg"]
    );
    assert!(matches!(comando("brew", &["--force"], None), Err(Errore::Valore(_))));
}

// tests/test_mac.py::TestHomebrew
#[test]
fn test_famiglia_sul_mac() {
    let p = Prova::nuova();
    p.sistema(Sistema::Mac);
    p.innesta("pacchetti_linux.brew", Some("/usr/local/bin/brew".to_string()));
    assert_eq!(famiglia(None), Some("brew"));
    assert!(!manca_pkexec());
    p.innesta("pacchetti_linux.brew", None::<String>);
    assert_eq!(famiglia(None), None);
    // con os-release esplicito resta Linux, anche sul Mac
    let info: InfoSistema = [("ID".to_string(), "debian".to_string())].into();
    assert_eq!(famiglia(Some(&info)), Some("apt"));
}

// --- collaudi nuovi (Rust) ---

#[test]
fn regola_dei_nomi_compilata_e_senza_a_capo() {
    assert!(NOME_OK.is_some());
    assert!(nome_ok("g++"));
    assert!(nome_ok("a"));
    assert!(nome_ok(&"x".repeat(100)));
    assert!(!nome_ok(&"x".repeat(101)));
    // Python lascia passare "vlc\n" ($ combacia prima dell'a-capo finale): qui no
    assert!(!nome_ok("vlc\n"));
    assert!(!nome_ok("nano-"));
    assert!(!nome_ok("-y"));
}

#[test]
fn os_release_come_python() {
    let info = leggi_os_release(Some("A = \"'x'\" \n#B=1\nC==2\nPRETTY_NAME=\nsenza uguale\r\nD=\"y\"\r\n"));
    assert_eq!(info.get("A").map(String::as_str), Some("x"));
    assert_eq!(info.get("C").map(String::as_str), Some("=2"));
    assert_eq!(info.get("D").map(String::as_str), Some("y"));
    assert!(!info.contains_key("B") && !info.contains_key("#B"));
    assert_eq!(info.len(), 4);
    let vuoti: InfoSistema = [("PRETTY_NAME".to_string(), String::new()), ("NAME".to_string(), String::new())].into();
    assert_eq!(nome_sistema(Some(&vuoti)), "Linux");
    let solo_nome: InfoSistema = [("NAME".to_string(), "Arch Linux".to_string())].into();
    assert_eq!(nome_sistema(Some(&solo_nome)), "Arch Linux");
}

#[test]
fn righe_come_splitlines() {
    assert_eq!(righe("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
    assert_eq!(righe("a\n\nb\n"), ["a", "", "b"]);
    assert_eq!(righe(""), Vec::<&str>::new());
    assert_eq!(righe("\u{2028}x\u{0c}y"), ["", "x", "y"]);
}

#[test]
fn installato_chiede_al_comando_giusto() {
    let p = Prova::nuova();
    let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let registro = Arc::clone(&visti);
    let finto: EseguiFinto = Arc::new(move |c, _| {
        registro.lock().unwrap().push(c.to_vec());
        let out = match c.first().map(String::as_str) {
            Some("dpkg-query") => "install ok installed",
            Some("/opt/homebrew/bin/brew") => "vlc 3.0.21",
            _ => "",
        };
        Ok(Uscita { codice: Some(0), out: out.to_string(), err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert!(installato("vlc", "apt"));
    assert!(installato("vlc", "pacman"));
    assert!(installato("vlc", "brew"));
    assert!(installato("vlc", "dnf"));
    assert!(installato("vlc", "zypper"));
    assert!(!installato("vlc", "apk"));
    let visti = visti.lock().unwrap().clone();
    assert_eq!(visti[0], ["dpkg-query", "-W", "-f=${Status}", "vlc"]);
    assert_eq!(visti[1], ["pacman", "-Q", "vlc"]);
    assert_eq!(visti[3], ["rpm", "-q", "vlc"]);
    assert_eq!(visti[4], ["rpm", "-q", "vlc"]);
    assert_eq!(visti[2], ["/opt/homebrew/bin/brew", "list", "--versions", "vlc"]);
    assert_eq!(visti.len(), 5);
}

#[test]
fn installato_falso_se_non_installato_o_comando_rotto() {
    let p = Prova::nuova();
    let finto: EseguiFinto = Arc::new(|c, _| match c.first().map(String::as_str) {
        Some("dpkg-query") => {
            Ok(Uscita { codice: Some(0), out: "deinstall ok config-files".into(), err: String::new() })
        }
        Some("pacman") => Ok(Uscita { codice: Some(1), out: String::new(), err: "non trovato".into() }),
        _ => Err(std::io::Error::from(std::io::ErrorKind::TimedOut)),
    });
    p.innesta("processo.esegui", finto);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert!(!installato("vlc", "apt"));
    assert!(!installato("vlc", "pacman"));
    assert!(!installato("vlc", "brew"));
    p.innesta("pacchetti_linux.brew", None::<String>);
    assert!(!installato("vlc", "brew"));
}

#[test]
fn pkexec_e_root() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    p.innesta("pacchetti_linux.root", false);
    let senza: TrovaFinto = Arc::new(|_| None);
    p.innesta("processo.trova", senza);
    assert!(manca_pkexec());
    assert_eq!(comando("pacman", &["vlc"], None).unwrap()[0], "pkexec");
    p.innesta("pacchetti_linux.root", true);
    assert!(!manca_pkexec());
    assert_eq!(comando("pacman", &["vlc"], None).unwrap()[0], "pacman");
    p.innesta("pacchetti_linux.root", false);
    let con: TrovaFinto = Arc::new(|n| (n == "pkexec").then(|| PathBuf::from("/usr/bin/pkexec")));
    p.innesta("processo.trova", con);
    assert!(!manca_pkexec());
}

#[test]
fn brew_cercato_nel_path_solo_se_eseguibile() {
    let p = Prova::nuova();
    let finto_brew = p.file("bin/brew", "#!/bin/sh\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&finto_brew, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let percorso = finto_brew.clone();
    let trova: TrovaFinto = Arc::new(move |n| (n == "brew").then(|| percorso.clone()));
    p.innesta("processo.trova", trova);
    assert_eq!(brew(), Some(testo(&finto_brew)));
    // nel PATH c'e' ma il file non esiste: si guardano solo i due posti fissi
    let manca = p.d.join("non_c_e").join("brew");
    let trova: TrovaFinto = Arc::new(move |_| Some(manca.clone()));
    p.innesta("processo.trova", trova);
    let atteso = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
        .into_iter()
        .find(|f| eseguibile(Path::new(f)))
        .map(String::from);
    assert_eq!(brew(), atteso);
}

#[test]
fn messaggi_degli_errori() {
    let _p = Prova::nuova();
    let e = comando::<&str>("apt", &[], Some(true)).unwrap_err();
    assert_eq!(e.to_string(), "nomi di pacchetto non validi: (nessuno)");
    let e = comando("apt", &["a b", "vlc", "C"], Some(true)).unwrap_err();
    assert_eq!(e.to_string(), "nomi di pacchetto non validi: a b, C");
    let e = comando("apk", &["vlc"], Some(true)).unwrap_err();
    assert_eq!(e.to_string(), "sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew");
}

#[test]
fn comandi_dnf_e_zypper() {
    let _p = Prova::nuova();
    assert_eq!(comando("dnf", &["vlc"], Some(false)).unwrap(), ["pkexec", "dnf", "install", "-y", "--", "vlc"]);
    assert_eq!(
        comando("zypper", &["vlc", "git"], Some(true)).unwrap(),
        ["zypper", "--non-interactive", "install", "--", "vlc", "git"]
    );
}
