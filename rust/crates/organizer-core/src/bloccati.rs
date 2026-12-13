// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File bloccati: quale programma tiene aperto un file (o un file di una cartella) che non si
//! riesce a spostare o cancellare. Solo lettura; a richiesta si CHIEDE al programma di chiudersi
//! mai la chiusura forzata. Su Windows e' come il suo pulsante X: se c'e' lavoro non salvato lo
//! chiede lui. Su Linux e Mac il segnale TERM lo chiude subito: la finestra lo dice prima.
//!
//! Windows: Restart Manager (lo stesso degli installatori). Linux: `/proc`. Mac: `lsof`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::processo;
use crate::sicuro::tutti;

/// Un programma che tiene aperto qualcosa.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Programma {
    pub pid: u32,
    pub nome: String,
    /// true = servizio o parte del sistema: non gli si chiede di chiudersi
    pub sistema: bool,
    /// quali file tiene (vuoto se il sistema dice solo «uno di questi»)
    pub file: Vec<PathBuf>,
    /// quando e' partito (secondi dal 1970, 0 = non si sa): il numero di un programma chiuso passa a
    /// un altro
    pub nato: u64,
}

/// Quando e' partito il programma con questo numero.
fn nato(pid: u32) -> u64 {
    if let Some(finto) = crate::innesto!("bloccati.nato", u64) {
        return finto;
    }
    let Ok(mut s) = System::new() else { return 0 };
    let pid = Pid::from_u32(pid);
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
    s.process(pid).map_or(0, sysinfo::Process::start_time)
}

/// I pezzi della scrivania: chiuderli chiude tutta la sessione, con ogni programma aperto.
#[cfg_attr(windows, allow(dead_code))]
fn della_scrivania(nome: &str) -> bool {
    const INIZI: [&str; 31] = [
        "systemd", "dbus-", "gnome-session", "gnome-shell", "gnome-keyring", "mutter", "gdm", "sddm", "lightdm", "kwin",
        "ksmserver", "plasmashell", "kded", "startplasma", "xorg", "xwayland", "xfce4-session", "xfwm4", "xfdesktop",
        "cinnamon", "mate-session", "lxqt-session", "hyprland", "pipewire", "wireplumber", "polkit",
        "launchd", "windowserver", "systemuiserver", "controlcenter", "notificationcent",
    ];
    // questi solo interi: «dock» e' anche l'inizio di Docker
    const INTERI: [&str; 6] = ["dock", "finder", "login", "loginwindow", "marco", "sway"];
    let n = nome.to_lowercase();
    INTERI.contains(&n.as_str()) || INIZI.iter().any(|i| n.starts_with(i))
}

/// File guardati al massimo in una cartella: oltre, la ricerca durerebbe minuti.
pub const MASSIMO: usize = 20_000;

/// Chi tiene aperto `percorso`; per una cartella, chi tiene aperto uno dei file dentro.
pub fn chi_usa(percorso: &Path, ferma: &Ferma) -> Esito<Vec<Programma>> {
    if std::fs::symlink_metadata(percorso).is_err() {
        return Err(Errore::valore(tf("non c'è: {0}", &[&percorso.display()])));
    }
    if let Some(finti) = crate::innesto!("bloccati.chi_usa", Vec<Programma>) {
        return Ok(finti);
    }
    let file: Vec<PathBuf> = if percorso.is_dir() {
        tutti(percorso, true, None).filter(|p| !ferma.richiesto() && p.is_file()).take(MASSIMO).collect()
    } else {
        vec![percorso.to_path_buf()]
    };
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let mut out = sistema::chi_usa(percorso, &file, ferma)?;
    out.retain(|p| p.pid != std::process::id());
    for p in &mut out {
        p.nato = nato(p.pid);
    }
    out.sort_by_key(|p| (p.sistema, p.nome.to_lowercase(), p.pid));
    Ok(out)
}

/// Chiede al programma di chiudersi, senza forzare. Solo se e' ancora quello dell'elenco.
pub fn chiedi_chiusura(p: &Programma) -> Esito<()> {
    if p.sistema || p.pid <= 4 || p.pid == std::process::id() {
        return Err(Errore::valore(tf("{0} è una parte del sistema: non si chiude da qui", &[&p.nome])));
    }
    // due secondi di gioco: l'ora di partenza si ricava dall'orologio del computer
    if nato(p.pid).abs_diff(p.nato) > 2 {
        return Err(Errore::valore(t("nel frattempo si è già chiuso: cerca di nuovo")));
    }
    let pid = p.pid.to_string();
    let attesa = Some(Duration::from_secs(15));
    let u = if cfg!(windows) {
        // senza /F: taskkill manda la richiesta di chiusura alle finestre
        processo::esegui(&["taskkill", "/PID", &pid], attesa)?
    } else {
        processo::esegui(&["kill", "-TERM", &pid], attesa)?
    };
    if u.riuscito() {
        Ok(())
    } else {
        Err(Errore::esecuzione(t("il programma non accetta di chiudersi da qui: chiudilo dalla sua finestra")))
    }
}

#[cfg(windows)]
mod sistema {
    use std::collections::BTreeMap;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmConsole, RmCritical, RmEndSession, RmExplorer, RmGetList,
        RmRegisterResources, RmService, RmStartSession,
    };

    use super::Programma;
    use crate::base::{Errore, Esito, Ferma};
    use crate::tf;

    /// Quanti file si registrano per volta.
    const BLOCCO: usize = 500;

    struct Sessione(u32);

    impl Sessione {
        fn nuova() -> Esito<Self> {
            let mut s = 0u32;
            let mut chiave = [0u16; CCH_RM_SESSION_KEY as usize + 1];
            // SAFETY: il secondo argomento dev'essere zero; la chiave ha il posto chiesto da Windows
            let e = unsafe { RmStartSession(&mut s, 0, chiave.as_mut_ptr()) };
            if e == 0 { Ok(Sessione(s)) } else { Err(errore(e)) }
        }
    }

    impl Drop for Sessione {
        fn drop(&mut self) {
            // SAFETY: sessione aperta da `nuova`, chiusa una volta sola
            unsafe { RmEndSession(self.0) };
        }
    }

    fn errore(codice: u32) -> Errore {
        Errore::esecuzione(tf("Windows non dice chi usa il file (errore {0})", &[&codice]))
    }

    /// I programmi che tengono uno di questi file.
    fn di(file: &[PathBuf]) -> Esito<Vec<Programma>> {
        let s = Sessione::nuova()?;
        let larghi: Vec<Vec<u16>> =
            file.iter().map(|f| f.as_os_str().encode_wide().chain(std::iter::once(0)).collect()).collect();
        let puntatori: Vec<*const u16> = larghi.iter().map(|l| l.as_ptr()).collect();
        // SAFETY: stringhe terminate da zero, vive fino alla fine della funzione
        let e = unsafe {
            RmRegisterResources(
                s.0,
                puntatori.len() as u32,
                puntatori.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            )
        };
        if e != 0 {
            return Err(errore(e));
        }
        let mut posti = 16u32;
        for _ in 0..5 {
            let (mut servono, mut quanti, mut motivo) = (0u32, posti, 0u32);
            // SAFETY: struttura di soli numeri e testo: tutti zeri e' un valore valido
            let mut v: Vec<RM_PROCESS_INFO> = vec![unsafe { std::mem::zeroed() }; posti as usize];
            // SAFETY: `v` ha `quanti` posti; gli altri puntatori sono variabili nostre
            let e = unsafe { RmGetList(s.0, &mut servono, &mut quanti, v.as_mut_ptr(), &mut motivo) };
            if e == 234 {
                posti = servono.saturating_add(8); // ERROR_MORE_DATA
                continue;
            }
            if e != 0 {
                return Err(errore(e));
            }
            return Ok(v
                .iter()
                .take(quanti as usize)
                .map(|x| {
                    let fine = x.strAppName.iter().position(|c| *c == 0).unwrap_or(x.strAppName.len());
                    Programma {
                        pid: x.Process.dwProcessId,
                        nome: String::from_utf16_lossy(x.strAppName.get(..fine).unwrap_or_default()),
                        sistema: x.ApplicationType == RmService
                            || x.ApplicationType == RmCritical
                            || x.ApplicationType == RmExplorer // la scrivania di Windows
                            || (x.ApplicationType == RmConsole && x.Process.dwProcessId <= 4),
                        ..Programma::default()
                    }
                })
                .collect());
        }
        Ok(Vec::new())
    }

    pub fn chi_usa(_percorso: &Path, file: &[PathBuf], ferma: &Ferma) -> Esito<Vec<Programma>> {
        let mut per_pid: BTreeMap<u32, Programma> = BTreeMap::new();
        let mut da_dire = 64usize; // ricerche file per file: oltre ci vorrebbe troppo
        for blocco in file.chunks(BLOCCO) {
            if ferma.richiesto() {
                return Err(Errore::Annullato);
            }
            let trovati = di(blocco)?;
            if trovati.is_empty() {
                continue;
            }
            for p in trovati {
                per_pid.entry(p.pid).or_insert(p);
            }
            cerca_file(blocco, &mut per_pid, &mut da_dire)?;
        }
        Ok(per_pid.into_values().collect())
    }

    /// Windows dice solo «uno di questi file»: si divide a meta' finche' si trova quale.
    fn cerca_file(file: &[PathBuf], per_pid: &mut BTreeMap<u32, Programma>, da_dire: &mut usize) -> Esito<()> {
        if *da_dire == 0 {
            return Ok(());
        }
        *da_dire -= 1;
        let trovati = di(file)?;
        if trovati.is_empty() {
            return Ok(());
        }
        if let [uno] = file {
            for p in trovati {
                per_pid.entry(p.pid).or_insert(p).file.push(uno.clone());
            }
            return Ok(());
        }
        let (a, b) = file.split_at(file.len() / 2);
        cerca_file(a, per_pid, da_dire)?;
        cerca_file(b, per_pid, da_dire)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod sistema {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{Programma, della_scrivania};
    use crate::base::{Esito, Ferma};

    pub fn chi_usa(percorso: &Path, _file: &[PathBuf], ferma: &Ferma) -> Esito<Vec<Programma>> {
        // i collegamenti di /proc sono percorsi veri: si confronta con quello vero
        let vero = fs::canonicalize(percorso)?;
        let dentro = |p: &Path| p == vero || p.starts_with(&vero);
        let mut out = Vec::new();
        for v in fs::read_dir("/proc")?.flatten() {
            if ferma.richiesto() {
                return Err(crate::Errore::Annullato);
            }
            let Some(pid) = v.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let c = v.path();
            let mut file: Vec<PathBuf> = fs::read_dir(c.join("fd"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|f| fs::read_link(f.path()).ok())
                .filter(|p| dentro(p))
                .collect();
            // il programma stesso conta come un file aperto; la cartella di lavoro no: su Linux non
            // impedisce niente, e nella cartella personale ci stanno quasi tutti
            file.extend(fs::read_link(c.join("exe")).ok().filter(|p| dentro(p)));
            if file.is_empty() {
                continue;
            }
            file.sort();
            file.dedup();
            let nome = fs::read_to_string(c.join("comm")).unwrap_or_default().trim().to_string();
            let sistema = pid == 1 || della_scrivania(&nome);
            out.push(Programma { pid, nome, sistema, file, ..Programma::default() });
        }
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
mod sistema {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{Programma, analizza_lsof};
    use crate::base::{Esito, Ferma, testo};
    use crate::processo;

    pub fn chi_usa(percorso: &Path, _file: &[PathBuf], _ferma: &Ferma) -> Esito<Vec<Programma>> {
        let p = testo(&std::fs::canonicalize(percorso)?);
        let mut comando = vec!["/usr/sbin/lsof", "-n", "-Fpcfn"];
        if percorso.is_dir() {
            comando.push("+D");
        } else {
            comando.push("--");
        }
        comando.push(&p);
        // lsof esce con 1 anche quando trova: si guarda solo quello che scrive
        Ok(analizza_lsof(&processo::esegui(&comando, Some(Duration::from_secs(120)))?.out))
    }
}

/// `lsof -Fpcfn`: righe p (pid), c (nome), f (che tipo di apertura), n (file). La cartella di lavoro
/// (cwd) non conta: non impedisce niente.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn analizza_lsof(testo: &str) -> Vec<Programma> {
    let mut out: Vec<Programma> = Vec::new();
    let mut lavoro = false;
    for r in testo.lines() {
        let (Some(tipo), Some(resto)) = (r.chars().next(), r.get(1..)) else { continue };
        match (tipo, out.last_mut()) {
            ('p', _) => {
                let pid = resto.parse().unwrap_or(0);
                out.push(Programma { pid, sistema: pid <= 1, ..Programma::default() });
            }
            ('c', Some(p)) => {
                p.sistema |= della_scrivania(resto);
                p.nome = resto.to_string();
            }
            ('f', _) => lavoro = matches!(resto, "cwd" | "rtd"),
            ('n', Some(p)) if !lavoro && !p.file.iter().any(|f| f == Path::new(resto)) => p.file.push(PathBuf::from(resto)),
            _ => {}
        }
    }
    out.retain(|p| !p.file.is_empty());
    out
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    /// Un programma vero (un altro processo) tiene aperto un file: si trova, col file giusto.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn trova_il_programma_che_tiene_un_file() {
        use std::process::{Command, Stdio};
        let p = Prova::nuova();
        let f = p.file("cartella/aperto.txt", "ciao");
        for i in 0..20 {
            p.file(&format!("cartella/altro{i}.txt"), "x");
        }
        let mut figlio = if cfg!(windows) {
            let comando = format!(
                "$f=[IO.File]::Open('{}','Open','Read','None'); 'pronto'; [Console]::In.ReadLine(); $f.Close()",
                f.display()
            );
            Command::new("powershell").args(["-NoProfile", "-Command", &comando])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        } else {
            Command::new("sh").args(["-c", "exec 3<\"$0\"; echo pronto; read x", &f.display().to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let mut riga = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(figlio.stdout.take().unwrap()), &mut riga).unwrap();
        let per_file = chi_usa(&f, &Ferma::nuovo());
        let per_cartella = chi_usa(f.parent().unwrap(), &Ferma::nuovo());
        drop(figlio.stdin.take());
        let _ = figlio.wait();
        for esito in [per_file, per_cartella] {
            let v = esito.unwrap();
            let x = v.iter().find(|x| x.pid == figlio.id()).expect("non trovato");
            assert!(!x.nome.is_empty() && !x.sistema);
            assert!(x.file.iter().any(|q| q.file_name() == f.file_name()), "{x:?}");
        }
        assert!(chi_usa(&f, &Ferma::nuovo()).unwrap().is_empty()); // chiuso: libero
    }

    #[test]
    fn non_chiude_il_sistema_e_dice_se_il_file_non_c_e() {
        let p = Prova::nuova();
        assert!(chi_usa(&p.d.join("manca"), &Ferma::nuovo()).is_err());
        let s = Programma { pid: 900, nome: "svc".into(), sistema: true, ..Programma::default() };
        assert!(chiedi_chiusura(&s).is_err());
        assert!(chiedi_chiusura(&Programma { pid: 4, sistema: false, ..s.clone() }).is_err());
        assert!(chiedi_chiusura(&Programma { pid: std::process::id(), sistema: false, ..s }).is_err());
    }

    #[test]
    fn chiede_con_le_buone() {
        let p = Prova::nuova();
        let visti: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let v2 = visti.clone();
        p.innesta::<processo::EseguiFinto>(
            "processo.esegui",
            std::sync::Arc::new(move |c: &[String], _: &processo::Opzioni| {
                v2.lock().unwrap().extend(c.iter().cloned());
                Ok(processo::Uscita { codice: Some(0), ..Default::default() })
            }),
        );
        p.innesta("bloccati.nato", 1000u64);
        let mut word = Programma { pid: 4242, nome: "word".into(), nato: 900, ..Programma::default() };
        assert!(chiedi_chiusura(&word).is_err()); // quel numero adesso e' di un altro programma
        assert!(visti.lock().unwrap().is_empty());
        word.nato = 1000;
        chiedi_chiusura(&word).unwrap();
        let c = visti.lock().unwrap().join(" ");
        assert!(c.contains("4242") && !c.contains("/F") && !c.contains("-9"), "{c}");
    }

    #[test]
    fn legge_lsof() {
        let v = analizza_lsof(
            "p10\ncVLC\nf3\nn/a/film.mkv\nf4\nn/a/film.mkv\np11\ncsh\nfcwd\nn/a\np12\ncFinder\nfcwd\nn/a\nf9\nn/a/x\n",
        );
        assert_eq!(v.len(), 2); // la shell ha solo la cartella di lavoro: non blocca
        assert_eq!((v[0].pid, v[0].nome.as_str(), v[0].file.len(), v[0].sistema), (10, "VLC", 1, false));
        assert_eq!((v[1].file.clone(), v[1].sistema), (vec![PathBuf::from("/a/x")], true));
        assert!(della_scrivania("gnome-shell") && della_scrivania("kwin_wayland") && !della_scrivania("gedit"));
        assert!(della_scrivania("Dock") && !della_scrivania("Docker Desktop"));
    }
}
