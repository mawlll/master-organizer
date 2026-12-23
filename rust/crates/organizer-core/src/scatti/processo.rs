// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Windows: un programma da console che si ferma con Ctrl+Interr e non sopravvive a chi l'ha avviato, e i
//! programmi che adesso hanno una finestra.

use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, FILE_SHARE_READ, GetFinalPathNameByHandleW, VOLUME_NAME_DOS};
use windows_sys::Win32::System::Console::{
    AttachConsole, CTRL_BREAK_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleProcessList, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

/// Aperto in lettura; finche' resta aperto gli altri lo leggono e lo eseguono, ma non lo cambiano.
pub fn apri_bloccato(exe: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(exe)
}

/// Dove sta davvero un file aperto, coi rimandi gia' seguiti.
pub fn indirizzo(f: &File, _exe: &Path) -> io::Result<PathBuf> {
    let mut testo = vec![0u16; 32 * 1024];
    let posti = u32::try_from(testo.len()).unwrap_or(0);
    // SAFETY: il file e' aperto e `testo` ha i posti che si dichiarano
    let n = unsafe { GetFinalPathNameByHandleW(f.as_raw_handle(), testo.as_mut_ptr(), posti, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) };
    let scritto = testo.get(..n as usize).filter(|s| !s.is_empty()).ok_or_else(io::Error::last_os_error)?;
    let scritto = String::from_utf16(scritto).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    // CreateProcess accetta anche la forma lunga, ma molti programmi leggendo il proprio indirizzo no
    Ok(match scritto.strip_prefix(r"\\?\") {
        Some(rete) if rete.starts_with(r"UNC\") => PathBuf::from(format!(r"\\{}", rete.trim_start_matches(r"UNC\"))),
        Some(corto) if corto.len() < 240 => PathBuf::from(corto),
        _ => PathBuf::from(scritto),
    })
}

/// Degli errori scritti si tengono gli ultimi.
const TETTO_ERRORI: usize = 32 * 1024;

pub struct Processo {
    figlio: Child,
    errori: Arc<Mutex<Vec<u8>>>,
    /// Chiuso questo, Windows chiude anche il programma: vale pure se Organizer si interrompe.
    _lavoro: Option<OwnedHandle>,
}

/// Abbiamo una console nostra?
fn con_console() -> bool {
    let mut uno = [0u32; 1];
    // SAFETY: un posto solo, e lo si dice
    unsafe { GetConsoleProcessList(uno.as_mut_ptr(), 1) != 0 }
}

/// Il nostro Ctrl+Interr e' per l'altro programma, non per noi.
unsafe extern "system" fn ignora(evento: u32) -> i32 {
    i32::from(evento == CTRL_BREAK_EVENT)
}

impl Processo {
    pub fn avvia(mut comando: Command) -> io::Result<Self> {
        // con una console nostra il programma usa quella; senza, ne ha una sua che non si vede
        let finestra = if con_console() { 0 } else { CREATE_NO_WINDOW };
        comando.creation_flags(CREATE_NEW_PROCESS_GROUP | finestra);
        comando.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut figlio = comando.spawn()?;
        let lavoro = lavoro(&figlio);
        let errori = Arc::new(Mutex::new(Vec::new()));
        if let Some(mut tubo) = figlio.stderr.take() {
            let e = errori.clone();
            std::thread::spawn(move || {
                let mut pezzo = [0u8; 4096];
                while let Ok(n @ 1..) = tubo.read(&mut pezzo) {
                    let mut e = e.lock().unwrap_or_else(PoisonError::into_inner);
                    e.extend_from_slice(pezzo.get(..n).unwrap_or_default());
                    let troppi = e.len().saturating_sub(TETTO_ERRORI);
                    e.drain(..troppi);
                }
            });
        }
        Ok(Processo { figlio, errori, _lavoro: lavoro })
    }

    /// `None` = lavora ancora; altrimenti se e' finito bene.
    pub fn finito(&mut self) -> Option<bool> {
        match self.figlio.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) => {
                if !s.success() {
                    std::thread::sleep(Duration::from_millis(50)); // le ultime righe del tubo
                }
                Some(s.success())
            }
            Err(_) => Some(false),
        }
    }

    pub fn errori(&self) -> String {
        String::from_utf8_lossy(&self.errori.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }

    /// Ctrl+Interr, a lui solo: chiude le sessioni di Windows che ha aperto e scrive il riepilogo.
    pub fn chiedi_fine(&self) {
        let pid = self.figlio.id();
        // SAFETY: nessun puntatore ai dati; il gestore e' una funzione che vive quanto il programma, e
        // resta installato (l'evento arriva in un altro filo, quando vuole)
        unsafe {
            SetConsoleCtrlHandler(Some(ignora), 1);
            let entrati = AttachConsole(pid) != 0;
            GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
            if entrati {
                FreeConsole();
            }
        }
    }

    /// Non ha risposto: si chiude e basta, e le sue sessioni di Windows si chiudono da qui.
    pub fn uccidi(&mut self) {
        let _ = self.figlio.kill();
        let _ = self.figlio.wait();
        for tipo in ["User", "Kernel"] {
            let sessione = format!("Stuttometer{tipo}Session_{}", self.figlio.id());
            let comando = [crate::admin::sistema("logman.exe"), "stop".into(), sessione, "-ets".into()];
            let opzioni = crate::processo::Opzioni { attesa: Some(Duration::from_secs(10)), ..Default::default() };
            let _ = crate::processo::esegui_con(&comando, &opzioni);
        }
    }
}

/// Un «lavoro» di Windows col programma dentro: chiuso l'ultimo riferimento, si chiude anche lui.
fn lavoro(figlio: &Child) -> Option<OwnedHandle> {
    // SAFETY: i puntatori sono nulli (nessun nome, sicurezza normale) o a una struttura viva con la sua
    // misura; il riferimento appena creato e' solo nostro e lo chiude `OwnedHandle`
    unsafe {
        let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h.is_null() {
            return None;
        }
        let h = OwnedHandle::from_raw_handle(h);
        let mut limiti: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limiti.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let misura = u32::try_from(std::mem::size_of_val(&limiti)).ok()?;
        let dato = SetInformationJobObject(h.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limiti).cast(), misura);
        (dato != 0 && AssignProcessToJobObject(h.as_raw_handle(), figlio.as_raw_handle()) != 0).then_some(h)
    }
}

/// I programmi con una finestra che si vede, dalla piu' grande: (`gioco.exe`, titolo). Non noi, non il
/// desktop.
pub fn programmi_aperti() -> Vec<(String, String)> {
    let mut finestre: Vec<HWND> = Vec::new();
    // SAFETY: `metti` riceve indietro il puntatore a `finestre`, che vive fino a dopo la chiamata
    unsafe { EnumWindows(Some(metti), &raw mut finestre as LPARAM) };
    let mut aperti: Vec<(i64, String, String)> = finestre.into_iter().filter_map(finestra).collect();
    aperti.sort_by_key(|(area, _, _)| -area);
    let mut visti = std::collections::HashSet::new();
    aperti.into_iter().filter(|(_, n, _)| visti.insert(n.to_lowercase())).map(|(_, n, t)| (n, t)).collect()
}

unsafe extern "system" fn metti(h: HWND, elenco: LPARAM) -> i32 {
    // SAFETY: e' il puntatore passato da `programmi_aperti`, e nessun altro lo usa adesso
    let elenco = unsafe { &mut *(elenco as *mut Vec<HWND>) };
    elenco.push(h);
    1
}

fn finestra(h: HWND) -> Option<(i64, String, String)> {
    /// Pezzi di Windows con una finestra sempre aperta.
    const DI_WINDOWS: [&str; 5] =
        ["explorer.exe", "applicationframehost.exe", "textinputhost.exe", "shellexperiencehost.exe", "searchhost.exe"];
    // SAFETY: la finestra puo' sparire in ogni momento: le funzioni allora rispondono con un errore; ogni
    // puntatore e' a una variabile viva, con la sua misura
    let (pid, area, titolo) = unsafe {
        if IsWindowVisible(h) == 0 {
            return None;
        }
        let mut nascosta = 0u32;
        DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&raw mut nascosta).cast(), 4);
        let mut r: RECT = std::mem::zeroed();
        if nascosta != 0 || GetClientRect(h, &raw mut r) == 0 {
            return None;
        }
        let mut testo = [0u16; 200];
        let n = GetWindowTextW(h, testo.as_mut_ptr(), 200);
        let titolo = String::from_utf16_lossy(testo.get(..usize::try_from(n).ok()?)?);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &raw mut pid);
        (pid, i64::from(r.right) * i64::from(r.bottom), titolo)
    };
    let titolo = super::pulito(&titolo, 80);
    if titolo.is_empty() || area < 200 * 200 || pid == std::process::id() {
        return None;
    }
    let nome = nome_di(pid)?;
    (!DI_WINDOWS.contains(&nome.to_lowercase().as_str())).then_some((area, nome, titolo))
}

/// `gioco.exe` dal numero del processo.
fn nome_di(pid: u32) -> Option<String> {
    crate::processo::percorso_di(pid)?.file_name().map(|f| f.to_string_lossy().into_owned())
}
