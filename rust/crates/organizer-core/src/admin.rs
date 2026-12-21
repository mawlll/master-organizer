// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Avvia come amministratore» (solo Windows): il programma e' gia' elevato?, la scelta di
//! avviarlo sempre cosi' (la voce «Esegui questo programma come amministratore» delle
//! proprieta' del file, che sta nel registro dell'utente) e il riavvio con la finestra di consenso.

use std::path::Path;

use crate::processo::{self, Opzioni};
use crate::{Errore, Esito, t};

const CHIAVE: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const FLAG: &str = "RUNASADMIN";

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

/// Il valore da scrivere: quello che c'e' gia' (altre scelte di compatibilita' restano) con
/// `RUNASADMIN` in piu'. `~` e' il segno che lo apre.
pub fn con_flag(attuale: Option<&str>) -> String {
    let mut parole: Vec<&str> = attuale.unwrap_or("").split_whitespace().collect();
    if !parole.contains(&"~") {
        parole.insert(0, "~");
    }
    if !parole.contains(&FLAG) {
        parole.push(FLAG);
    }
    parole.join(" ")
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

/// Il programma `exe` e' gia' segnato «sempre come amministratore»?
pub fn e_sempre_admin(exe: &Path) -> bool {
    let Ok(nome) = percorso_ok(exe) else { return false };
    let Ok(u) = reg(&["query", CHIAVE, "/v", &nome]) else { return false };
    u.riuscito() && valore_da_reg(&u.out).is_some_and(|v| v.split_whitespace().any(|p| p == FLAG))
}

/// Segna `exe` «sempre come amministratore» (solo per questo utente, niente permessi).
pub fn imposta_sempre_admin(exe: &Path) -> Esito<()> {
    let nome = percorso_ok(exe)?;
    let prima = reg(&["query", CHIAVE, "/v", &nome]).ok().filter(processo::Uscita::riuscito).and_then(|u| valore_da_reg(&u.out));
    let nuovo = con_flag(prima.as_deref());
    let u = reg(&["add", CHIAVE, "/v", &nome, "/t", "REG_SZ", "/d", &nuovo, "/f"])?;
    if u.riuscito() { Ok(()) } else { Err(Errore::esecuzione(t("non riesco a cambiare le impostazioni del programma"))) }
}

/// Il valore senza `RUNASADMIN`; `None` se non resta niente da tenere (solo `~` o vuoto).
pub fn senza_flag(attuale: &str) -> Option<String> {
    let resto: Vec<&str> = attuale.split_whitespace().filter(|p| *p != FLAG && *p != "~").collect();
    (!resto.is_empty()).then(|| format!("~ {}", resto.join(" ")))
}

/// Toglie «sempre come amministratore» a `exe`; le altre scelte di compatibilita' restano.
pub fn togli_sempre_admin(exe: &Path) -> Esito<()> {
    let nome = percorso_ok(exe)?;
    let Some(prima) = reg(&["query", CHIAVE, "/v", &nome]).ok().filter(processo::Uscita::riuscito).and_then(|u| valore_da_reg(&u.out)) else {
        return Ok(()); // niente da togliere
    };
    let u = match senza_flag(&prima) {
        Some(nuovo) => reg(&["add", CHIAVE, "/v", &nome, "/t", "REG_SZ", "/d", &nuovo, "/f"])?,
        None => reg(&["delete", CHIAVE, "/v", &nome, "/f"])?,
    };
    if u.riuscito() { Ok(()) } else { Err(Errore::esecuzione(t("non riesco a cambiare le impostazioni del programma"))) }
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
pub fn avvia_come_admin(exe: &Path) -> Esito<()> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    let largo = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let (verbo, file) = (largo("runas".as_ref()), largo(exe.as_os_str()));
    // SAFETY: struttura di soli numeri e puntatori: tutta a zero e' valida
    let mut i: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    i.nShow = 1;
    i.lpVerb = verbo.as_ptr();
    i.lpFile = file.as_ptr();
    // SAFETY: le stringhe finiscono con zero e vivono fino alla fine della funzione
    if unsafe { ShellExecuteExW(&mut i) } == 0 {
        return Err(Errore::valore(t("permesso di amministratore non dato")));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn avvia_come_admin(_exe: &Path) -> Esito<()> {
    Err(Errore::valore(t("solo su Windows")))
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn il_flag_si_aggiunge_senza_perdere_le_altre_scelte() {
        assert_eq!(con_flag(None), "~ RUNASADMIN");
        assert_eq!(con_flag(Some("~ WIN7RTM")), "~ WIN7RTM RUNASADMIN");
        assert_eq!(con_flag(Some("WIN7RTM")), "~ WIN7RTM RUNASADMIN");
        assert_eq!(con_flag(Some("~ RUNASADMIN")), "~ RUNASADMIN");
        assert_eq!(con_flag(Some("")), "~ RUNASADMIN");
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
        togli_sempre_admin(Path::new("C:\\o.exe")).unwrap();
        let visti = visti.lock().unwrap();
        assert_eq!(visti.last().unwrap()[1], "delete");
    }

    #[test]
    fn i_percorsi_strani_si_rifiutano() {
        assert!(percorso_ok(Path::new("C:\\a\"b.exe")).is_err());
        assert!(percorso_ok(Path::new("")).is_err());
        assert!(percorso_ok(Path::new("C:\\Programmi\\organizer.exe")).is_ok());
    }

    #[test]
    fn imposta_scrive_il_valore_unito_e_non_tocca_altro() {
        use std::sync::{Arc, Mutex};

        use crate::prova::Prova;
        let p = Prova::nuova();
        let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let v = visti.clone();
        let finto: processo::EseguiFinto = Arc::new(move |c, _| {
            v.lock().unwrap().push(c.to_vec());
            let out = if c[1] == "query" { "    C:\\o.exe    REG_SZ    ~ WIN7RTM\r\n".to_string() } else { String::new() };
            Ok(processo::Uscita { codice: Some(0), out, err: String::new() })
        });
        p.innesta("processo.esegui", finto);
        imposta_sempre_admin(Path::new("C:\\o.exe")).unwrap();
        let visti = visti.lock().unwrap();
        let scrive = visti.last().unwrap();
        assert_eq!(scrive[1], "add");
        assert!(scrive.contains(&"~ WIN7RTM RUNASADMIN".to_string()), "{scrive:?}");
        assert!(scrive.contains(&"/f".to_string()));
    }
}
