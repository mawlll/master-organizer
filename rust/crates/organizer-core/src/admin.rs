// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Avvia come amministratore» (solo Windows): il programma e' gia' elevato?, la scelta di
//! avviarlo sempre cosi' e il riavvio con la finestra di consenso.
//!
//! La scelta sta nel registro dell'utente, una per ogni copia del programma ([`SCELTA`]), e la
//! guarda solo chi apre la finestra. Non fra le impostazioni: la versione portatile in una cartella
//! protetta ne ha due serie, una coi permessi e una senza. Fino alla 0.27.0 era la voce «Esegui
//! questo programma come amministratore» delle proprieta' del file (`RUNASADMIN`): quella vale per
//! OGNI avvio, e i lavori pianificati, che girano coi permessi normali, non partivano piu' (errore
//! 740). Una voce rimasta diventa la scelta del programma alla prima apertura ([`porta_la_scelta`]).

use std::path::Path;

use crate::processo::{self, Opzioni};
use crate::{Errore, Esito, t};

const CHIAVE: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const FLAG: &str = "RUNASADMIN";
/// Qui un valore per programma: il nome e' il percorso dell'exe (come per le voci di Windows).
const SCELTA: &str = r"HKCU\Software\Master Organizer\SempreAdmin";

/// Il programma gira gia' con i permessi di amministratore?
#[cfg(windows)]
pub fn e_admin() -> bool {
    // SAFETY: nessun argomento, nessun puntatore
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(windows))]
pub fn e_admin() -> bool {
    false
}

/// Il valore letto da `reg query` (riga `    nome    REG_SZ    dati`). I dati sono solo bandierine:
/// il REG_SZ che conta e' l'ultimo della riga, perche' il nome del programma puo' contenerlo.
pub fn valore_da_reg(uscita: &str) -> Option<String> {
    uscita.lines().find_map(|r| {
        let (_, dati) = r.rsplit_once("REG_SZ")?;
        Some(dati.trim().to_string())
    })
}

/// Un programma di Windows per percorso intero (`%SystemRoot%\System32\...`), mai per nome: il nome
/// nudo lo cerca anche nella cartella del programma, dove potrebbe stare un file falso.
pub fn sistema(relativo: &str) -> String {
    let radice = crate::ambiente::variabile("SystemRoot").unwrap_or_else(|| "C:\\Windows".to_string());
    format!("{radice}\\System32\\{relativo}")
}

fn percorso_ok(exe: &Path) -> Esito<String> {
    let s = exe.display().to_string();
    if s.is_empty() || s.contains('"') || s.contains('\n') || s.contains('\r') {
        return Err(Errore::valore(t("percorso del programma non valido")));
    }
    Ok(s)
}

fn reg(argomenti: &[&str]) -> std::io::Result<processo::Uscita> {
    let mut c = vec![sistema("reg.exe")];
    c.extend(argomenti.iter().map(|a| (*a).to_string()));
    processo::esegui_con(&c, &Opzioni { attesa: Some(std::time::Duration::from_secs(20)), ..Default::default() })
}

/// Il valore che `exe` ha in quella chiave del registro, se c'e'.
fn valore(chiave: &str, exe: &Path) -> Option<String> {
    let u = reg(&["query", chiave, "/v", &percorso_ok(exe).ok()?]).ok()?;
    u.riuscito().then(|| valore_da_reg(&u.out)).flatten()
}

fn cambia_reg(argomenti: &[&str]) -> Esito<()> {
    if reg(argomenti)?.riuscito() { Ok(()) } else { Err(Errore::esecuzione(t("non riesco a cambiare le impostazioni del programma"))) }
}

/// Chi usa il programma vuole la finestra sempre come amministratore?
pub fn voluto(exe: &Path) -> bool {
    crate::ambiente::windows() && valore(SCELTA, exe).is_some()
}

/// Ricorda (o dimentica) «sempre come amministratore». La voce di Windows sul file, se c'e', si
/// toglie comunque: con quella i lavori pianificati non partono.
pub fn ricorda(exe: &Path, si: bool) -> Esito<()> {
    let nome = percorso_ok(exe)?;
    if si {
        cambia_reg(&["add", SCELTA, "/v", &nome, "/t", "REG_SZ", "/d", "1", "/f"])?;
    } else if valore(SCELTA, exe).is_some() {
        cambia_reg(&["delete", SCELTA, "/v", &nome, "/f"])?;
    }
    togli_flag(exe)
}

/// La voce di Windows lasciata da una versione di prima (o messa a mano) diventa la scelta del
/// programma. Prima si scrive la scelta, poi si toglie la voce: se si interrompe in mezzo, il
/// programma si apre ancora come amministratore. `true` = c'era ed e' stata portata.
pub fn porta_la_scelta(exe: &Path) -> bool {
    valore(CHIAVE, exe).is_some_and(|v| v.split_whitespace().any(|p| p == FLAG)) && ricorda(exe, true).is_ok()
}

/// Il valore senza `RUNASADMIN`; `None` se non resta niente da tenere (solo `~` o vuoto).
pub fn senza_flag(attuale: &str) -> Option<String> {
    let resto: Vec<&str> = attuale.split_whitespace().filter(|p| *p != FLAG && *p != "~").collect();
    (!resto.is_empty()).then(|| format!("~ {}", resto.join(" ")))
}

/// Toglie a `exe` la voce di Windows «esegui come amministratore»; le altre scelte di compatibilita' restano.
fn togli_flag(exe: &Path) -> Esito<()> {
    let nome = percorso_ok(exe)?;
    let Some(prima) = valore(CHIAVE, exe).filter(|v| v.split_whitespace().any(|p| p == FLAG)) else {
        return Ok(()); // niente da togliere
    };
    match senza_flag(&prima) {
        Some(nuovo) => cambia_reg(&["add", CHIAVE, "/v", &nome, "/t", "REG_SZ", "/d", &nuovo, "/f"]),
        None => cambia_reg(&["delete", CHIAVE, "/v", &nome, "/f"]),
    }
}

/// Gli argomenti in una riga sola, come li rilegge Windows: fra virgolette, con le barre rovesciate
/// prima di una virgoletta raddoppiate (`C:\` in fondo se no si mangia la virgoletta di chiusura).
pub fn riga_argomenti(argomenti: &[String]) -> String {
    let uno = |a: &String| {
        let mut s = String::from("\"");
        let mut barre = 0;
        for c in a.chars() {
            match c {
                '\\' => barre += 1,
                '"' => {
                    s.push_str(&"\\".repeat(barre + 1));
                    barre = 0;
                }
                _ => barre = 0,
            }
            s.push(c);
        }
        s.push_str(&"\\".repeat(barre));
        s.push('"');
        s
    };
    argomenti.iter().map(uno).collect::<Vec<_>>().join(" ")
}

/// Avvia una nuova copia SENZA permessi di amministratore, anche da un programma che li ha:
/// la fa partire `explorer.exe`, che gira con i permessi normali dell'utente. Non aspetta.
pub fn avvia_senza_admin(exe: &Path) -> Esito<()> {
    percorso_ok(exe)?;
    std::process::Command::new(sistema("explorer.exe")).arg(exe).spawn()?;
    Ok(())
}

/// Avvia una nuova copia del programma col permesso di amministratore (finestra di consenso di
/// Windows). Non aspetta. Se il consenso non viene dato e' un errore e niente e' partito.
#[cfg(windows)]
pub fn avvia_come_admin(exe: &Path, argomenti: &[String]) -> Esito<()> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    let largo = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let (verbo, file) = (largo("runas".as_ref()), largo(exe.as_os_str()));
    let riga = largo(riga_argomenti(argomenti).as_ref());
    // SAFETY: struttura di soli numeri e puntatori: tutta a zero e' valida
    let mut i: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    i.nShow = 1;
    i.lpVerb = verbo.as_ptr();
    i.lpFile = file.as_ptr();
    i.lpParameters = riga.as_ptr();
    // SAFETY: le stringhe finiscono con zero e vivono fino alla fine della funzione
    if unsafe { ShellExecuteExW(&mut i) } == 0 {
        return Err(Errore::valore(t("permesso di amministratore non dato")));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn avvia_come_admin(_exe: &Path, _argomenti: &[String]) -> Esito<()> {
    Err(Errore::valore(t("solo su Windows")))
}

#[cfg(test)]
mod prove {
    use super::*;

    type Registro = std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<(String, String), String>>>;

    /// `reg` finto con dentro queste voci: `query`, `add` e `delete` le leggono e le cambiano davvero.
    fn registro_finto(p: &crate::prova::Prova, voci: &[(&str, &str, &str)]) -> Registro {
        p.sistema(crate::ambiente::Sistema::Windows);
        let reg: Registro = std::sync::Arc::default();
        reg.lock().unwrap().extend(voci.iter().map(|(k, n, v)| ((k.to_string(), n.to_string()), v.to_string())));
        let r = reg.clone();
        let finto: processo::EseguiFinto = std::sync::Arc::new(move |c, _| {
            assert_eq!(c[3], "/v", "{c:?}");
            let (mut r, posto) = (r.lock().unwrap(), (c[2].clone(), c[4].clone()));
            let (riuscito, out) = match c[1].as_str() {
                "query" => r.get(&posto).map_or((false, String::new()), |v| (true, format!("\r\n{}\r\n    {}    REG_SZ    {v}\r\n", c[2], c[4]))),
                "add" => {
                    r.insert(posto, c[8].clone());
                    (true, String::new())
                }
                "delete" => (r.remove(&posto).is_some(), String::new()),
                altro => panic!("reg {altro}"),
            };
            Ok(processo::Uscita { codice: Some(i32::from(!riuscito)), out, err: String::new() })
        });
        p.innesta("processo.esegui", finto);
        reg
    }

    /// Con la voce di Windows i lavori pianificati non partono (errore 740): diventa una scelta del programma.
    #[test]
    fn la_voce_di_windows_diventa_una_scelta_del_programma() {
        let p = crate::prova::Prova::nuova();
        let (exe, altro) = (Path::new("C:\\o.exe"), Path::new("C:\\altra copia\\o.exe"));
        let reg = registro_finto(&p, &[(CHIAVE, "C:\\o.exe", "~ WIN7RTM RUNASADMIN"), (CHIAVE, "C:\\altra copia\\o.exe", "~ RUNASADMIN")]);
        assert!(!voluto(exe));
        assert!(porta_la_scelta(exe));
        assert!(voluto(exe) && !voluto(altro), "una scelta per copia");
        assert_eq!(reg.lock().unwrap()[&(CHIAVE.to_string(), "C:\\o.exe".to_string())], "~ WIN7RTM", "le altre scelte restano");
        assert!(!porta_la_scelta(exe), "una volta sola");
        assert!(porta_la_scelta(altro) && voluto(altro));
        assert!(!reg.lock().unwrap().contains_key(&(CHIAVE.to_string(), "C:\\altra copia\\o.exe".to_string())));
    }

    #[test]
    fn ricordare_e_dimenticare_non_scrivono_mai_la_voce_di_windows() {
        let p = crate::prova::Prova::nuova();
        let reg = registro_finto(&p, &[]);
        let exe = Path::new("C:\\o.exe");
        assert!(!porta_la_scelta(exe) && !voluto(exe), "niente voce, niente scelta");
        ricorda(exe, false).unwrap(); // niente da togliere: nessun errore
        ricorda(exe, true).unwrap();
        assert!(voluto(exe));
        assert!(reg.lock().unwrap().keys().all(|(k, _)| k == SCELTA));
        // la scelta e' solo di Windows
        p.sistema(crate::ambiente::Sistema::Linux);
        assert!(!voluto(exe));
        p.sistema(crate::ambiente::Sistema::Windows);
        ricorda(exe, false).unwrap();
        assert!(!voluto(exe) && reg.lock().unwrap().is_empty());
    }

    #[test]
    fn gli_argomenti_tornano_interi() {
        let riga = |a: &[&str]| riga_argomenti(&a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>());
        assert_eq!(riga(&[]), "");
        assert_eq!(riga(&["apri", "C:\\Le mie foto"]), r#""apri" "C:\Le mie foto""#);
        assert_eq!(riga(&["D:\\"]), r#""D:\\""#, "la barra in fondo non si mangia la virgoletta");
        assert_eq!(riga(&["a\\\"b"]), r#""a\\\"b""#);
    }

    #[test]
    fn il_valore_si_legge_dalla_risposta_di_reg() {
        let u = "\r\nHKEY_CURRENT_USER\\Software\\...\\Layers\r\n    C:\\a b\\organizer.exe    REG_SZ    ~ WIN7RTM RUNASADMIN\r\n\r\n";
        assert_eq!(valore_da_reg(u).as_deref(), Some("~ WIN7RTM RUNASADMIN"));
        assert_eq!(valore_da_reg("ERRORE"), None);
    }

    #[test]
    fn il_flag_si_toglie_e_il_resto_resta() {
        assert_eq!(senza_flag("~ RUNASADMIN"), None);
        assert_eq!(senza_flag("RUNASADMIN"), None);
        assert_eq!(senza_flag("~ WIN7RTM RUNASADMIN").as_deref(), Some("~ WIN7RTM"));
        assert_eq!(senza_flag("~ WIN7RTM").as_deref(), Some("~ WIN7RTM"));
    }

    #[test]
    fn togliere_il_flag_cancella_la_voce_se_resta_vuota() {
        use std::sync::{Arc, Mutex};

        use crate::prova::Prova;
        let p = Prova::nuova();
        let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let v = visti.clone();
        let finto: processo::EseguiFinto = Arc::new(move |c, _| {
            v.lock().unwrap().push(c.to_vec());
            let out = if c[1] == "query" { "    C:\\o.exe    REG_SZ    ~ RUNASADMIN\r\n".to_string() } else { String::new() };
            Ok(processo::Uscita { codice: Some(0), out, err: String::new() })
        });
        p.innesta("processo.esegui", finto);
        togli_flag(Path::new("C:\\o.exe")).unwrap();
        let visti = visti.lock().unwrap();
        assert_eq!(visti.last().unwrap()[1], "delete");
    }

    #[test]
    fn i_percorsi_strani_si_rifiutano() {
        assert!(percorso_ok(Path::new("C:\\a\"b.exe")).is_err());
        assert!(percorso_ok(Path::new("")).is_err());
        assert!(percorso_ok(Path::new("C:\\Programmi\\organizer.exe")).is_ok());
    }
}
