// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi all'avvio: l'elenco di quello che parte da solo all'accesso, da spegnere o riaccendere.
//!
//! Regola: mai cancellare la voce. Si spegne come fa il sistema stesso, e si riaccende uguale:
//! - Windows: il valore in `StartupApproved` (lo stesso di Gestione attivita'); la voce resta.
//! - Linux: un file nella cartella dell'utente (`~/.config/autostart`) con `Hidden=true`; quello
//!   del sistema in `/etc/xdg/autostart` non si tocca.
//! - Mac: `launchctl disable|enable` nel dominio dell'utente; il file .plist non si tocca.
//!
//! Le voci di tutti gli utenti di Windows vogliono l'amministratore: si vedono, non si cambiano.

#[cfg(any(not(windows), test))]
use std::path::{Path, PathBuf};

use crate::base::Esito;

/// Una voce dell'avvio.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Voce {
    pub nome: String,
    pub comando: String,
    pub accesa: bool,
    /// da dove viene, in breve (registro dell'utente, cartella Esecuzione automatica...)
    pub dove: String,
    /// false = la puo' cambiare solo l'amministratore
    pub modificabile: bool,
    /// come ritrovarla per cambiarla: dipende dal sistema
    pub chiave: String,
}

/// L'elenco, in ordine di nome.
pub fn elenco() -> Vec<Voce> {
    let mut v = crate::innesto!("avvio_programmi.elenco", Vec<Voce>).unwrap_or_else(sistema::elenco);
    v.sort_by_key(|x| x.nome.to_lowercase());
    v
}

/// La funzione finta dei collaudi.
pub type CambiaFinto = std::sync::Arc<dyn Fn(&Voce, bool) -> Esito<()> + Send + Sync>;

/// Accende o spegne una voce.
pub fn cambia(v: &Voce, accendi: bool) -> Esito<()> {
    if let Some(finto) = crate::innesto!("avvio_programmi.cambia", CambiaFinto) {
        return finto(v, accendi);
    }
    if !v.modificabile {
        return Err(crate::Errore::valore(crate::tf("{0}: la può cambiare solo l'amministratore", &[&v.nome])));
    }
    sistema::cambia(v, accendi)
}

/// Il valore di `StartupApproved`: il primo byte pari = accesa, dispari = spenta; dal quinto la
/// data in cui e' stata spenta. Assente = accesa.
#[cfg_attr(not(windows), allow(dead_code))]
fn approvata(valore: Option<&[u8]>) -> bool {
    valore.and_then(|v| v.first()).is_none_or(|b| b & 1 == 0)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn valore_approvata(accesa: bool, adesso: u64) -> Vec<u8> {
    let mut v = vec![if accesa { 2u8 } else { 3 }, 0, 0, 0];
    // FILETIME: decimi di microsecondo dal 1601
    let quando = if accesa { 0 } else { (adesso + 11_644_473_600) * 10_000_000 };
    v.extend(quando.to_le_bytes());
    v
}

#[cfg(windows)]
mod sistema {
    use std::path::PathBuf;

    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY};
    use winreg::{HKEY, RegKey, RegValue};

    use super::{Voce, approvata, valore_approvata};
    use crate::base::{Errore, Esito, nome, radice, suffisso_minuscolo, testo};
    use crate::lingua::t;
    use crate::{ambiente, tf};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVATE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    const CARTELLA: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";

    /// (utente, chiave dei programmi, sottochiave di StartupApproved).
    const LUOGHI: [(bool, &str, &str); 4] =
        [(true, RUN, "Run"), (true, RUN_32, "Run32"), (false, RUN, "Run"), (false, RUN_32, "Run32")];

    fn radice_di(utente: bool) -> HKEY {
        if utente { HKEY_CURRENT_USER } else { HKEY_LOCAL_MACHINE }
    }

    fn stato(utente: bool, sotto: &str, nome: &str) -> bool {
        let chiave = RegKey::predef(radice_di(utente)).open_subkey(format!(r"{APPROVATE}\{sotto}"));
        let valore = chiave.and_then(|k| k.get_raw_value(nome)).ok();
        approvata(valore.as_ref().map(|v| v.bytes.as_ref()))
    }

    pub fn elenco() -> Vec<Voce> {
        let mut out: Vec<Voce> = Vec::new();
        for (utente, dove, sotto) in LUOGHI {
            let Ok(k) = RegKey::predef(radice_di(utente)).open_subkey_with_flags(dove, KEY_READ) else { continue };
            for (nome, valore) in k.enum_values().flatten() {
                if nome.is_empty() {
                    continue;
                }
                out.push(Voce {
                    accesa: stato(utente, sotto, &nome),
                    comando: valore.to_string().trim().to_string(),
                    dove: if utente { t("solo per te") } else { t("per tutti gli utenti") },
                    modificabile: utente,
                    chiave: format!("{}|{sotto}|{nome}", if utente { "U" } else { "M" }),
                    nome,
                });
            }
        }
        for (utente, variabile) in [(true, "APPDATA"), (false, "ProgramData")] {
            let Some(c) = ambiente::variabile_piena(variabile).map(|b| PathBuf::from(b).join(CARTELLA)) else { continue };
            for f in std::fs::read_dir(&c).into_iter().flatten().flatten().map(|v| v.path()) {
                if !f.is_file() || suffisso_minuscolo(&f) == ".ini" {
                    continue;
                }
                let file = nome(&f);
                out.push(Voce {
                    nome: radice(&f),
                    comando: testo(&f),
                    accesa: stato(utente, "StartupFolder", &file),
                    dove: if utente { t("cartella Esecuzione automatica") } else { t("per tutti gli utenti") },
                    modificabile: utente,
                    chiave: format!("{}|StartupFolder|{file}", if utente { "U" } else { "M" }),
                });
            }
        }
        out
    }

    pub fn cambia(v: &Voce, accendi: bool) -> Esito<()> {
        let mut pezzi = v.chiave.splitn(3, '|');
        let (Some("U"), Some(sotto @ ("Run" | "Run32" | "StartupFolder")), Some(nome)) =
            (pezzi.next(), pezzi.next(), pezzi.next())
        else {
            return Err(Errore::valore(tf("voce non valida: {0}", &[&v.nome])));
        };
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(format!(r"{APPROVATE}\{sotto}"), KEY_READ | KEY_SET_VALUE)?;
        let adesso = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        k.set_raw_value(nome, &RegValue { bytes: valore_approvata(accendi, adesso).into(), vtype: REG_BINARY })?;
        if stato(true, sotto, nome) == accendi {
            Ok(())
        } else {
            Err(Errore::esecuzione(tf("Windows non ha accettato il cambio per {0}", &[&v.nome])))
        }
    }
}

// --- Linux ---------------------------------------------------------------------------------------

/// I campi di un file .desktop che servono qui (solo il gruppo principale).
#[cfg(any(not(windows), test))]
#[derive(Debug, Default, PartialEq, Eq)]
struct Desktop {
    nome: String,
    comando: String,
    nascosto: bool,
}

#[cfg(any(not(windows), test))]
fn leggi_desktop(testo: &str) -> Desktop {
    let mut d = Desktop::default();
    let mut dentro = false;
    for r in testo.lines().map(str::trim) {
        if r.starts_with('[') {
            dentro = r == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = r.split_once('=').filter(|_| dentro) else { continue };
        let v = v.trim();
        match k.trim() {
            "Name" => d.nome = v.to_string(),
            "Exec" => d.comando = v.to_string(),
            "Hidden" => d.nascosto |= v.eq_ignore_ascii_case("true"),
            "X-GNOME-Autostart-enabled" => d.nascosto |= v.eq_ignore_ascii_case("false"),
            _ => {}
        }
    }
    d
}

/// Lo stesso file con `Hidden` acceso o spento, il resto com'era.
#[cfg(any(not(windows), test))]
fn scrivi_desktop(testo: &str, accendi: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut dentro = false;
    let mut messo = false;
    for r in testo.lines() {
        let pulita = r.trim();
        if pulita.starts_with('[') {
            dentro = pulita == "[Desktop Entry]";
            out.push(r.to_string());
            if dentro && !accendi && !messo {
                out.push("Hidden=true".to_string());
                messo = true;
            }
            continue;
        }
        let chiave = pulita.split('=').next().unwrap_or("").trim();
        if dentro && (chiave == "Hidden" || chiave == "X-GNOME-Autostart-enabled") {
            continue;
        }
        out.push(r.to_string());
    }
    out.join("\n") + "\n"
}

/// Le voci di due cartelle autostart: quella dell'utente vince su quella del sistema con lo stesso
/// nome di file (regola di freedesktop).
#[cfg(any(not(windows), test))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn elenco_linux(utente: &Path, di_sistema: &Path) -> Vec<Voce> {
    use crate::base::{nome, radice, suffisso_minuscolo, testo};
    let file = |c: &Path| -> Vec<PathBuf> {
        let voci = std::fs::read_dir(c).into_iter().flatten().flatten().map(|v| v.path());
        voci.filter(|f| suffisso_minuscolo(f) == ".desktop" && f.is_file()).collect()
    };
    let miei = file(utente);
    let mut out = Vec::new();
    for (f, mio) in miei.iter().map(|f| (f, true)).chain(file(di_sistema).iter().map(|f| (f, false))) {
        if !mio && miei.iter().any(|m| m.file_name() == f.file_name()) {
            continue;
        }
        let d = leggi_desktop(&std::fs::read_to_string(f).unwrap_or_default());
        out.push(Voce {
            nome: if d.nome.is_empty() { radice(f) } else { d.nome },
            comando: d.comando,
            accesa: !d.nascosto,
            dove: if mio { crate::t("solo per te") } else { crate::t("per tutti gli utenti") },
            modificabile: true, // quelle del sistema si spengono con una copia nella cartella dell'utente
            chiave: testo(f),
        });
        debug_assert!(!nome(f).is_empty());
    }
    out
}

#[cfg(any(not(windows), test))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn cambia_linux(v: &Voce, accendi: bool, utente: &Path) -> Esito<()> {
    let da = PathBuf::from(&v.chiave);
    let Some(nome) = da.file_name() else {
        return Err(crate::Errore::valore(crate::tf("voce non valida: {0}", &[&v.nome])));
    };
    let nuovo = scrivi_desktop(&std::fs::read_to_string(&da)?, accendi);
    std::fs::create_dir_all(utente)?;
    // prima accanto e poi al suo posto: un disco pieno non lascia un file a meta'
    let provvisorio = crate::base::nome_provvisorio(utente, ".tmp");
    std::fs::write(&provvisorio, nuovo)?;
    if let Err(e) = std::fs::rename(&provvisorio, utente.join(nome)) {
        let _ = std::fs::remove_file(&provvisorio);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
mod sistema {
    use std::path::{Path, PathBuf};

    use super::Voce;
    use crate::ambiente;
    use crate::base::Esito;

    fn cartella_utente() -> PathBuf {
        ambiente::variabile_piena("XDG_CONFIG_HOME")
            .map_or_else(|| ambiente::casa().join(".config"), PathBuf::from)
            .join("autostart")
    }

    pub fn elenco() -> Vec<Voce> {
        super::elenco_linux(&cartella_utente(), Path::new("/etc/xdg/autostart"))
    }

    pub fn cambia(v: &Voce, accendi: bool) -> Esito<()> {
        super::cambia_linux(v, accendi, &cartella_utente())
    }
}

// --- Mac -----------------------------------------------------------------------------------------

/// Le etichette spente di `launchctl print-disabled`: `"com.x.y" => disabled` (o `=> true`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn spente_mac(testo: &str) -> Vec<String> {
    testo
        .lines()
        .filter_map(|r| r.split_once("=>"))
        .filter(|(_, v)| matches!(v.trim(), "disabled" | "true"))
        .map(|(k, _)| k.trim().trim_matches('"').to_string())
        .collect()
}

#[cfg(target_os = "macos")]
mod sistema {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{Voce, spente_mac};
    use crate::base::{Errore, Esito, suffisso_minuscolo, testo};
    use crate::lingua::{t, tf};
    use crate::{ambiente, processo};

    const ATTESA: Option<Duration> = Some(Duration::from_secs(10));

    fn dominio() -> String {
        // SAFETY: nessun argomento, non fallisce mai
        format!("gui/{}", unsafe { libc::getuid() })
    }

    /// Un valore di un .plist (anche binario) con `plutil`.
    fn valore(f: &Path, chiave: &str) -> Option<String> {
        let comando = ["/usr/bin/plutil", "-extract", chiave, "raw", "-o", "-", &testo(f)];
        let u = processo::esegui(&comando, ATTESA).ok()?;
        u.riuscito().then(|| u.out.trim().to_string()).filter(|v| !v.is_empty())
    }

    pub fn elenco() -> Vec<Voce> {
        let u = processo::esegui(&["/bin/launchctl", "print-disabled", &dominio()], ATTESA);
        let spente = spente_mac(&u.map(|u| u.out).unwrap_or_default());
        let mut out = Vec::new();
        for (c, mio) in [(ambiente::casa().join("Library/LaunchAgents"), true), (PathBuf::from("/Library/LaunchAgents"), false)] {
            for f in std::fs::read_dir(&c).into_iter().flatten().flatten().map(|v| v.path()) {
                if suffisso_minuscolo(&f) != ".plist" {
                    continue;
                }
                let Some(etichetta) = valore(&f, "Label") else { continue };
                out.push(Voce {
                    nome: etichetta.clone(),
                    comando: valore(&f, "Program").or_else(|| valore(&f, "ProgramArguments.0")).unwrap_or_default(),
                    accesa: !spente.contains(&etichetta),
                    dove: if mio { t("solo per te") } else { t("per tutti gli utenti") },
                    modificabile: true,
                    chiave: etichetta,
                });
            }
        }
        out
    }

    pub fn cambia(v: &Voce, accendi: bool) -> Esito<()> {
        let verbo = if accendi { "enable" } else { "disable" };
        let u = processo::esegui(&["/bin/launchctl", verbo, &format!("{}/{}", dominio(), v.chiave)], ATTESA)?;
        if u.riuscito() { Ok(()) } else { Err(Errore::esecuzione(tf("{0}: errore", &[&u.err.trim()]))) }
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn il_valore_di_windows_si_legge_e_si_scrive_come_gestione_attivita() {
        assert!(approvata(None) && approvata(Some(&[])) && approvata(Some(&[2, 0])) && approvata(Some(&[6])));
        assert!(!approvata(Some(&[3, 0, 0])) && !approvata(Some(&[7])));
        let acceso = valore_approvata(true, 1_700_000_000);
        assert_eq!(acceso, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let spento = valore_approvata(false, 1_700_000_000);
        assert_eq!((spento.len(), spento[0]), (12, 3));
        assert_eq!(u64::from_le_bytes(spento[4..].try_into().unwrap()), 133_444_736_000_000_000);
    }

    #[test]
    fn l_elenco_vero_si_legge() {
        let _p = Prova::nuova();
        for v in elenco() {
            assert!(!v.nome.is_empty() && !v.chiave.is_empty(), "{v:?}");
        }
        let chiusa = Voce { nome: "x".into(), chiave: "M|Run|x".into(), ..Voce::default() };
        assert!(cambia(&chiusa, false).is_err());
    }

    /// Windows vero: una voce finta nel registro dell'utente, spenta e riaccesa, poi tolta.
    #[cfg(windows)]
    #[test]
    fn spegne_e_riaccende_una_voce_vera() {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let _p = Prova::nuova();
        let nome = format!("OrganizerCollaudo{}", std::process::id());
        let (run, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .unwrap();
        run.set_value(&nome, &"C:\\non\\esiste.exe --x").unwrap();
        let trova = || elenco().into_iter().find(|v| v.nome == nome).unwrap();
        let esito = std::panic::catch_unwind(|| {
            let v = trova();
            assert!(v.accesa && v.modificabile && v.comando.contains("esiste.exe"));
            cambia(&v, false).unwrap();
            assert!(!trova().accesa);
            cambia(&v, true).unwrap();
            assert!(trova().accesa);
        });
        run.delete_value(&nome).unwrap();
        let approvate = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                winreg::enums::KEY_ALL_ACCESS,
            )
            .unwrap();
        let _ = approvate.delete_value(&nome);
        esito.unwrap();
    }

    #[test]
    fn linux_spegne_con_una_copia_dell_utente_e_riaccende_uguale() {
        let p = Prova::nuova();
        let sistema = p.file("etc/cloud.desktop", "[Desktop Entry]\nName=Cloud\nExec=cloud --avvio\nIcon=x\n\n[Desktop Action Y]\nHidden=true\n");
        p.file("etc/nota.txt", "no");
        let (etc, mie) = (sistema.parent().unwrap().to_path_buf(), p.d.join("mie"));
        let v = elenco_linux(&mie, &etc);
        assert_eq!(v.len(), 1);
        assert!(v[0].accesa && v[0].nome == "Cloud" && v[0].comando == "cloud --avvio");
        cambia_linux(&v[0], false, &mie).unwrap();
        // quello del sistema non si tocca; quello dell'utente vince
        assert!(!std::fs::read_to_string(&sistema).unwrap().starts_with("[Desktop Entry]\nHidden"));
        let v = elenco_linux(&mie, &etc);
        assert_eq!((v.len(), v[0].accesa), (1, false));
        cambia_linux(&v[0], true, &mie).unwrap();
        let v = elenco_linux(&mie, &etc);
        assert!(v[0].accesa);
        assert_eq!(std::fs::read_to_string(mie.join("cloud.desktop")).unwrap(), std::fs::read_to_string(&sistema).unwrap());
        assert_eq!(std::fs::read_dir(&mie).unwrap().count(), 1); // nessun provvisorio
    }

    #[test]
    fn gnome_spento_e_launchctl() {
        assert!(leggi_desktop("[Desktop Entry]\nName=A\nX-GNOME-Autostart-enabled=false\n").nascosto);
        let s = scrivi_desktop("[Desktop Entry]\nName=A\nX-GNOME-Autostart-enabled=false\n", true);
        assert!(!leggi_desktop(&s).nascosto);
        let l = "disabled services = {\n\t\"com.a\" => disabled\n\t\"com.b\" => enabled\n\t\"com.c\" => true\n}\n";
        assert_eq!(spente_mac(l), vec!["com.a", "com.c"]);
    }
}
