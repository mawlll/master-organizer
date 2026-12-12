// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dei programmi installati. Nessun comando vero: winget, apt, dpkg, pacman e brew sono
//! finti (innesto `processo.esegui`).

use std::sync::{Arc, Mutex};

use super::*;
use crate::processo::{EseguiFinto, Uscita};
use crate::prova::Prova;

/// Una riga di tabella come la scrive winget: ogni cella riempita di spazi fino alla sua
/// larghezza, contando le colonne della console (un carattere cinese ne occupa due).
fn riga(celle: &[(&str, usize)]) -> String {
    let mut s = String::new();
    for (testo, larghezza) in celle {
        let occupate: usize = testo.chars().map(colonne).sum();
        s.push_str(testo);
        s.push_str(&" ".repeat(larghezza.saturating_sub(occupate)));
    }
    s.trim_end().to_string()
}

const L: [usize; 5] = [27, 32, 15, 12, 8];

fn tabella(righe_dati: &[[&str; 5]]) -> String {
    let mut s = String::from("   -\r   \\\r      \r");
    let intestazione: Vec<(&str, usize)> =
        ["Nome", "ID", "Versione", "Disponibile", "Origine"].iter().copied().zip(L).collect();
    s.push_str(&riga(&intestazione));
    s.push('\n');
    s.push_str(&"-".repeat(94));
    s.push('\n');
    for r in righe_dati {
        let celle: Vec<(&str, usize)> = r.iter().copied().zip(L).collect();
        s.push_str(&riga(&celle));
        s.push('\n');
    }
    s
}

fn elenco_winget() -> String {
    let mut s = tabella(&[
        ["7-Zip 26.03 (x64)", "7zip.7zip", "26.03", "26.06", "winget"],
        ["Git", "Git.Git", "2.40.0", "", "winget"],
        ["Microsoft Visual Studio C\u{2026}", "Microsoft.VisualStudioCode.Ins\u{2026}", "1.95.0", "1.96.0", "winget"],
        ["\u{8bb0}\u{4e8b}\u{672c} Pro", "ARP\\Machine\\X64\\Blocco", "1.0", "", ""],
        ["Vecchio", "Ditta.Vecchio", "< 2.0", "", "winget"],
        ["AMD Software", "ARP\\Machine\\X64\\AMD Catalyst", "26.11", "", ""],
    ]);
    s.push_str("\nAltre righe dopo la tabella non contano 1 2 3 4\n");
    s
}

fn aggiornamenti_winget() -> String {
    let mut s = tabella(&[
        ["7-Zip 26.03 (x64)", "7zip.7zip", "26.03", "26.06", "winget"],
        ["Microsoft Visual Studio C\u{2026}", "Microsoft.VisualStudioCode.Ins\u{2026}", "1.95.0", "1.96.0", "winget"],
        ["Solo negli aggiornamenti", "Ditta.Nuovo", "1.0", "1.1", "winget"],
    ]);
    s.push_str("3 aggiornamenti disponibili.\n");
    s
}

fn r(nome: &str, id: &str, versione: &str, resto: &[&str]) -> RigaWinget {
    RigaWinget {
        nome: nome.into(),
        id: id.into(),
        versione: versione.into(),
        resto: resto.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn tabella_di_winget_letta_per_colonne() {
    let righe = tabelle_winget(&elenco_winget());
    assert_eq!(righe.len(), 6);
    // un id con spazi (programmi fuori da winget) resta intero
    assert_eq!(righe[5], r("AMD Software", "ARP\\Machine\\X64\\AMD Catalyst", "26.11", &[]));
    assert_eq!(righe[0], r("7-Zip 26.03 (x64)", "7zip.7zip", "26.03", &["26.06", "winget"]));
    // colonna «Disponibile» vuota: resta vuota, «winget» non le scivola dentro
    assert_eq!(righe[1], r("Git", "Git.Git", "2.40.0", &["", "winget"]));
    assert_eq!(righe[2].id, "Microsoft.VisualStudioCode.Ins\u{2026}");
    // il nome cinese occupa due colonne a carattere: l'id comincia comunque al posto giusto
    assert_eq!(righe[3], r("\u{8bb0}\u{4e8b}\u{672c} Pro", "ARP\\Machine\\X64\\Blocco", "1.0", &[]));
    assert_eq!(righe[4].versione, "< 2.0");
}

#[test]
fn tabelle_di_winget_casi_limite() {
    assert!(tabelle_winget("").is_empty());
    // senza riga di trattini niente tabella
    assert!(tabelle_winget("Nome  ID  Versione\nA     a.a 1\n").is_empty());
    // una riga storta (l'id non comincia sotto «ID») si salta
    let storta = "Nome    ID       Versione\n-----------------------\nNome lungo a.b 1.0\nBuono   b.c      2.0\n";
    assert_eq!(tabelle_winget(storta), [r("Buono", "b.c", "2.0", &[])]);
    // versione mancante: il programma c'e' lo stesso
    assert_eq!(tabelle_winget("Nome ID\n-----------\nA    a.b\n"), [r("A", "a.b", "", &[])]);
    // riga vuota = fine tabella; un'altra tabella dopo si legge con la SUA intestazione
    let due = "Nome ID   V\n-----------\nA    a.b  1\n\nfine\nN  ID  V\n-----------\nB  c.d 2\n";
    assert_eq!(tabelle_winget(due), [r("A", "a.b", "1", &[]), r("B", "c.d", "2", &[])]);
    // caratteri di controllo tolti
    assert_eq!(tabelle_winget("Nome ID\n-----------\nA\u{7}b  x.y 1\n")[0].nome, "Ab");
}

#[test]
fn id_tagliati_risolti_con_export() {
    let completi: Vec<String> =
        ["Microsoft.VisualStudioCode.Insiders", "Ditta.Uno", "Ditta.Due"].iter().map(|s| s.to_string()).collect();
    assert_eq!(
        risolvi("Microsoft.VisualStudioCode.Ins\u{2026}", &completi).as_deref(),
        Some("Microsoft.VisualStudioCode.Insiders")
    );
    // due candidati: non si indovina
    assert_eq!(risolvi("Ditta.\u{2026}", &completi), None);
    assert_eq!(risolvi("Altro.\u{2026}", &completi), None);
    assert_eq!(risolvi("Git.Git", &completi).as_deref(), Some("Git.Git"));
    assert_eq!(risolvi("ARP\\Machine\\X64\\Blocco", &completi), None);
    assert_eq!(risolvi("a&calc", &[]), None);
}

#[test]
fn export_di_winget() {
    let testo = "\u{feff}{\"Sources\": [{\"Packages\": [{\"PackageIdentifier\": \"Git.Git\", \"Version\": \"2.40\"}, \
                 {\"PackageIdentifier\": \"a&b\"}, {\"Version\": \"1\"}]}, {\"Packages\": [{\"PackageIdentifier\": \"7zip.7zip\"}]}]}";
    assert_eq!(ids_export(testo), ["Git.Git", "7zip.7zip"]);
    assert!(ids_export("non json").is_empty());
    assert!(ids_export("{}").is_empty());
}

#[test]
fn winget_unito() {
    let elenco = tabelle_winget(&elenco_winget());
    let agg = tabelle_winget(&aggiornamenti_winget());
    let completi = vec!["Microsoft.VisualStudioCode.Insiders".to_string(), "Git.Git".to_string()];
    let v = unisci_winget(&elenco, &agg, &completi);
    let ids: Vec<(&str, bool)> = v.iter().map(|x| (x.id.as_str(), x.aggiornabile)).collect();
    // prima quelli da aggiornare, poi per nome; l'id cinese (ARP) resta com'e' e non si aggiorna
    assert_eq!(
        ids,
        [
            ("7zip.7zip", true),
            ("Microsoft.VisualStudioCode.Insiders", true),
            ("Ditta.Nuovo", true),
            ("ARP\\Machine\\X64\\AMD Catalyst", false),
            ("Git.Git", false),
            ("Ditta.Vecchio", false),
            ("ARP\\Machine\\X64\\Blocco", false),
        ]
    );
    assert_eq!(v[1].nuova.as_deref(), Some("1.96.0"));
    assert_eq!(v[2].nome, "Solo negli aggiornamenti");
    assert_eq!(v[4].nuova, None);
    // senza export l'id tagliato si mostra, con la versione nuova, ma non si aggiorna
    let v = unisci_winget(&elenco, &agg, &[]);
    let code = v.iter().find(|x| x.id.starts_with("Microsoft")).unwrap();
    assert_eq!((code.nuova.as_deref(), code.aggiornabile), (Some("1.96.0"), false));
}

#[test]
fn pacchetti_linux_e_mac() {
    let manuali = analizza_manuali("vlc\ngit\nNOME;CATTIVO\n\n");
    assert_eq!(manuali.len(), 2);
    let dpkg = "ii \tvlc\t3.0.16-1\nii \tlibc6\t2.36-9\nrc \tgit\t1:2.39-1\nii \tgit\t1:2.39.2-1\nii\tx;y\t1\n";
    assert_eq!(analizza_dpkg(dpkg, &manuali), [("vlc".into(), "3.0.16-1".into()), ("git".into(), "1:2.39.2-1".into())]);
    // senza l'elenco dei manuali: tutti gli installati
    assert_eq!(analizza_dpkg(dpkg, &HashSet::new()).len(), 3);
    assert_eq!(
        analizza_nome_versione("firefox 133.0-1\nwget 1.24.5 1.25.0\nsolo\nx;y 1\n"),
        [("firefox".to_string(), "133.0-1".to_string()), ("wget".to_string(), "1.25.0".to_string())]
    );
    let inst = vec![("vlc".to_string(), "3.0.16-1".to_string()), ("git".to_string(), "2.39".to_string())];
    let agg = vec![
        ("vlc".to_string(), "vlc".to_string(), "3.0.16-1".to_string(), "3.0.20-1".to_string()),
        ("libc6".to_string(), "libc6".to_string(), "2.36-9".to_string(), "2.36-10".to_string()),
    ];
    let v = unisci_pacchetti(&inst, &agg);
    let righe: Vec<(&str, Option<&str>, bool)> =
        v.iter().map(|x| (x.id.as_str(), x.nuova.as_deref(), x.aggiornabile)).collect();
    // la libreria non era nell'elenco dei manuali ma ha un aggiornamento: si mostra
    assert_eq!(righe, [("libc6", Some("2.36-10"), true), ("vlc", Some("3.0.20-1"), true), ("git", None, false)]);
}

type Chiamate = Arc<Mutex<Vec<Vec<String>>>>;

fn finto(p: &Prova, risposta: fn(&[String]) -> String) -> Chiamate {
    let visti: Chiamate = Arc::default();
    let registro = Arc::clone(&visti);
    let f: EseguiFinto = Arc::new(move |c, _| {
        registro.lock().unwrap().push(c.to_vec());
        Ok(Uscita { codice: Some(1), out: risposta(c), err: String::new() })
    });
    p.innesta("processo.esegui", f);
    visti
}

#[test]
fn installati_con_winget_finto() {
    let p = Prova::nuova();
    let visti = finto(&p, |c| match c.get(1).map(String::as_str) {
        Some("list") => elenco_winget(),
        Some("upgrade") => aggiornamenti_winget(),
        Some("export") => {
            // winget scrive il file e finisce male (programmi senza fonte): si legge lo stesso
            let file = c.get(3).unwrap();
            let json = r#"{"Sources":[{"Packages":[{"PackageIdentifier":"Microsoft.VisualStudioCode.Insiders"}]}]}"#;
            std::fs::write(file, json).unwrap();
            String::new()
        }
        _ => String::new(),
    });
    let v = installati("winget").unwrap();
    assert!(v.iter().any(|x| x.id == "Microsoft.VisualStudioCode.Insiders" && x.aggiornabile));
    let visti = visti.lock().unwrap();
    assert_eq!(visti[0], ["winget", "list", "--accept-source-agreements", "--disable-interactivity"]);
    assert_eq!(visti[1], ["winget", "upgrade", "--accept-source-agreements", "--disable-interactivity"]);
    assert_eq!(visti[2][..3], ["winget", "export", "-o"]);
    // il file temporaneo non resta
    assert!(!std::path::Path::new(&visti[2][3]).exists());
}

#[test]
fn installati_senza_id_tagliati_niente_export() {
    let p = Prova::nuova();
    let visti = finto(&p, |c| match c.get(1).map(String::as_str) {
        Some("list" | "upgrade") => tabella(&[["Git", "Git.Git", "2.40.0", "2.41.0", "winget"]]),
        _ => String::new(),
    });
    let v = installati("winget").unwrap();
    assert_eq!(v.len(), 1);
    assert!(v[0].aggiornabile);
    assert_eq!(visti.lock().unwrap().len(), 2);
}

#[test]
fn installati_apt_pacman_brew() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    let visti = finto(&p, |c| {
        let c: Vec<&str> = c.iter().map(String::as_str).collect();
        match c.as_slice() {
            ["apt-mark", "showmanual"] => "vlc\n",
            ["dpkg-query", ..] => "ii \tvlc\t3.0.16-1\nii \tlibc6\t2.36-9\n",
            ["apt", ..] => "vlc/jammy-updates 3.0.20-1 amd64 [upgradable from: 3.0.16-1]\n",
            ["pacman", "-Qe"] => "vlc 3.0.16-1\n",
            ["pacman", "-Qu"] => "vlc 3.0.16-1 -> 3.0.20-1\n",
            [_, "list", "--versions"] => "wget 1.24.5\n",
            [_, "list", "--cask", "--versions"] => "firefox 133.0\n",
            [_, "outdated", "--verbose"] => "firefox (133.0) != 134.0\n",
            _ => "",
        }
        .to_string()
    });
    let apt = installati("apt").unwrap();
    assert_eq!(apt.len(), 1);
    assert_eq!((apt[0].id.as_str(), apt[0].nuova.as_deref()), ("vlc", Some("3.0.20-1")));
    let pacman = installati("pacman").unwrap();
    assert_eq!(pacman[0].nuova.as_deref(), Some("3.0.20-1"));
    let brew = installati("brew").unwrap();
    let ids: Vec<&str> = brew.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(ids, ["firefox", "wget"]);
    let visti = visti.lock().unwrap();
    assert_eq!(visti[1], ["dpkg-query", "-W", "-f", "${db:Status-Abbrev}\t${Package}\t${Version}\n"]);
    assert_eq!(visti[5][0], "/opt/homebrew/bin/brew");
}

#[test]
fn installati_errori() {
    let p = Prova::nuova();
    assert_eq!(installati("apk").unwrap_err().to_string(), "sistema non supportato");
    p.innesta("pacchetti_linux.brew", None::<String>);
    assert_eq!(installati("brew").unwrap_err().to_string(), "Homebrew non c'è su questo Mac");
    let manca: EseguiFinto = Arc::new(|_, _| Err(io::Error::from(io::ErrorKind::NotFound)));
    p.innesta("processo.esegui", manca);
    assert_eq!(installati("winget").unwrap_err().tipo_io(), Some(io::ErrorKind::NotFound));
    let lento: EseguiFinto = Arc::new(|_, _| Err(io::Error::from(io::ErrorKind::TimedOut)));
    p.innesta("processo.esegui", lento);
    assert_eq!(installati("apt").unwrap_err().to_string(), "il sistema non ha risposto in tempo");
}

#[test]
fn comandi_per_aggiornare_tutto() {
    let p = Prova::nuova();
    let w = comando_tutto("winget", None).unwrap();
    assert_eq!(w[..2], ["cmd.exe", "/k"]);
    assert_eq!(
        w[2],
        "winget upgrade --all --silent --accept-package-agreements --accept-source-agreements --disable-interactivity"
    );
    let apt = comando_tutto("apt", Some(false)).unwrap();
    assert_eq!(apt[..3], ["pkexec", "/bin/sh", "-c"]);
    assert!(apt[3].contains("apt-get update && apt-get upgrade -y") && apt[3].contains("--force-confold"));
    assert_eq!(comando_tutto("pacman", Some(true)).unwrap(), ["pacman", "-Syu", "--noconfirm"]);
    p.innesta("pacchetti_linux.brew", Some("/usr/local/bin/brew".to_string()));
    assert_eq!(comando_tutto("brew", None).unwrap(), ["/usr/local/bin/brew", "upgrade"]);
    assert_eq!(comando_tutto("apk", None).unwrap_err().to_string(), "sistema non supportato");
}

#[test]
fn disinstallare_solo_id_validi() {
    let p = crate::prova::Prova::nuova();
    let w = comando_rimuovi("winget", &["Mozilla.Firefox", "7zip.7zip"], None).unwrap();
    assert_eq!(w[..2], ["cmd.exe", "/k"]);
    assert_eq!(
        w[2],
        "winget uninstall --id Mozilla.Firefox --exact --accept-source-agreements --disable-interactivity & winget uninstall --id 7zip.7zip --exact --accept-source-agreements --disable-interactivity"
    );
    assert!(!w[2].contains("--silent"));
    // niente comandi infilati negli id
    assert!(comando_rimuovi("winget", &["a & del x"], None).is_err());
    assert!(comando_rimuovi("winget", &[r"ARP\Machine\X64\Foo"], None).is_err());
    assert!(comando_rimuovi::<&str>("apt", &[], None).is_err());
    assert!(comando_rimuovi("apt", &["vlc; rm -rf ~"], None).is_err());
    let apt = comando_rimuovi("apt", &["vlc", "gimp"], Some(false)).unwrap();
    assert_eq!(apt[..3], ["pkexec", "/bin/sh", "-c"]);
    assert_eq!(apt[3], "export DEBIAN_FRONTEND=noninteractive; apt-get remove -y -- vlc gimp");
    assert_eq!(comando_rimuovi("pacman", &["vlc"], Some(true)).unwrap(), ["pacman", "-R", "--noconfirm", "vlc"]);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    assert_eq!(comando_rimuovi("brew", &["wget"], None).unwrap(), ["/opt/homebrew/bin/brew", "uninstall", "wget"]);
    assert_eq!(comando_rimuovi("apk", &["x"], None).unwrap_err().to_string(), "sistema non supportato");
}

#[test]
fn simulazione_apt_dice_tutto_quello_che_se_ne_va() {
    let uscita = [
        "NOTE: This is only a simulation!",
        "Reading package lists...",
        "The following packages will be REMOVED:",
        "  gimp gimp-plugins",
        "Remv gimp-plugins [2.10.34-1]",
        "Remv gimp [2.10.34-1]",
        "Remv $(rm) [1]",
    ]
    .join("\n");
    let uscita = uscita.as_str();
    assert_eq!(analizza_simulazione_apt(uscita), ["gimp-plugins", "gimp"]);
    assert_eq!(anteprima_rimozione("pacman", &["vlc"]).unwrap(), ["vlc"]);
    assert!(anteprima_rimozione("apt", &["a;b"]).is_err());
}

#[test]
fn rimovibili_solo_con_id_vero() {
    let elenco = vec![
        RigaWinget { nome: "Firefox".into(), id: "Mozilla.Firefox".into(), versione: "1".into(), resto: vec![] },
        RigaWinget { nome: "Vecchio".into(), id: r"ARP\Machine\X64\Vecchio".into(), versione: "1".into(), resto: vec![] },
    ];
    let v = unisci_winget(&elenco, &[], &[]);
    let f = v.iter().find(|x| x.nome == "Firefox").unwrap();
    assert!(f.rimovibile && !f.aggiornabile);
    assert!(!v.iter().find(|x| x.nome == "Vecchio").unwrap().rimovibile);
    let pac = unisci_pacchetti(&[("vlc".into(), "3.0".into())], &[]);
    assert!(pac[0].rimovibile);
}

/// Prova sul campo, a mano: le uscite vere di `winget list` e `winget upgrade` salvate in due
/// file (`ORGANIZER_WINGET_ELENCO`, `ORGANIZER_WINGET_AGGIORNAMENTI`). Non lancia niente.
#[test]
#[ignore = "a mano, con le uscite vere di winget"]
fn sul_campo_winget() {
    let leggi = |v: &str| std::fs::read_to_string(crate::ambiente::variabile(v).unwrap()).unwrap();
    let elenco = tabelle_winget(&leggi("ORGANIZER_WINGET_ELENCO"));
    let agg_testo = leggi("ORGANIZER_WINGET_AGGIORNAMENTI");
    let agg = tabelle_winget(&agg_testo);
    let v = unisci_winget(&elenco, &agg, &[]);
    let da_fare = v.iter().filter(|x| x.nuova.is_some()).count();
    let aggiornabili = v.iter().filter(|x| x.aggiornabile).count();
    println!("righe elenco {} aggiornamenti {} voci {} con nuova {} aggiornabili {}", elenco.len(), agg.len(), v.len(), da_fare, aggiornabili);
    for x in v.iter().filter(|x| x.nuova.is_some() && !x.aggiornabile) {
        println!("NON aggiornabile: {:?}", x);
    }
    for x in &agg {
        assert!(versione_ok(x.resto.first().map(String::as_str).unwrap_or_default()), "{x:?}");
    }
}

#[test]
fn i_pacchetti_del_sistema_non_si_tolgono() {
    assert!(critico("apt", "linux-image-6.1.0-18-amd64"));
    assert!(critico("apt", "libc6:i386"));
    assert!(critico("pacman", "linux"));
    assert!(critico("winget", "Microsoft.AppInstaller"));
    assert!(!critico("apt", "vlc"));
    assert!(!critico("winget", "VideoLAN.VLC"));
    let e = comando_rimuovi("apt", &["vlc", "sudo"], Some(true)).unwrap_err().to_string();
    assert!(e.contains("sudo") && !e.contains("vlc"), "{e}");
    assert!(comando_rimuovi("apt", &["vlc"], Some(true)).is_ok());
    // il multiarch conta come il suo pacchetto
    assert_eq!(analizza_simulazione_apt("Remv libfoo:i386 [1.0]\nRemv vlc [3]\n"), ["libfoo", "vlc"]);
}

#[test]
fn installati_con_dnf_e_zypper() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.os_release", "ID=opensuse-leap\n".to_string());
    let finto: EseguiFinto = Arc::new(|c: &[String], _| {
        let out = match (c[0].as_str(), c.get(1).map(String::as_str), c.get(2).map(String::as_str)) {
            ("rpm", ..) => "MozillaFirefox\t140.0-1\nlibfoo1\t1.0-1\ngpg-pubkey\t3dbdc284-53674dd4\n",
            ("cat", ..) => "# AutoInstalled\nlibfoo1\n",
            ("dnf", _, Some("repoquery")) => "MozillaFirefox\n",
            ("dnf", _, Some("check-update")) => "MozillaFirefox.x86_64 141.0-1 updates\n",
            _ => "v | Main | MozillaFirefox | 140.0-1 | 141.0-1 | x86_64\n",
        };
        Ok(Uscita { codice: Some(0), out: out.to_string(), err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    for fam in ["dnf", "zypper"] {
        let v = installati(fam).unwrap();
        assert_eq!(v.len(), 1, "{fam}: {v:?}");
        assert_eq!((v[0].id.as_str(), v[0].nuova.as_deref()), ("MozillaFirefox", Some("141.0-1")));
        assert!(v[0].rimovibile && v[0].aggiornabile);
        assert_eq!(comando_rimuovi(fam, &["MozillaFirefox"], Some(true)).unwrap(), ["rpm", "-e", "--", "MozillaFirefox"]);
    }
    assert_eq!(comando_tutto("dnf", Some(true)).unwrap(), ["dnf", "upgrade", "-y"]);
    assert_eq!(comando_tutto("zypper", Some(true)).unwrap(), ["zypper", "--non-interactive", "update"]);
    p.innesta("pacchetti_linux.os_release", "ID=opensuse-tumbleweed\n".to_string());
    assert_eq!(comando_tutto("zypper", Some(true)).unwrap(), ["zypper", "--non-interactive", "dup"]);
    for critico_ in ["kernel-default", "zypper", "rpm"] {
        assert!(comando_rimuovi("zypper", &[critico_], Some(true)).is_err(), "{critico_}");
    }
    assert!(comando_rimuovi("zypper", &["a;b"], Some(true)).is_err());
}
