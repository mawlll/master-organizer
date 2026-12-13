// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Console finta di Windows (ConPTY): il programma lanciato crede di avere un terminale (winget
//! mostra la percentuale solo cosi'), ma a video non compare niente e quello che scrive arriva qui.

use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::mpsc;

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

/// La console finta: si chiude da sola quando esce di scena.
struct Console(HPCON);

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: l'handle viene da CreatePseudoConsole riuscita e si chiude una volta sola.
        unsafe { ClosePseudoConsole(self.0) }
    }
}

/// Un tubo: (lato da cui si legge, lato in cui si scrive).
fn tubo() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut leggi: HANDLE = std::ptr::null_mut();
    let mut scrivi: HANDLE = std::ptr::null_mut();
    // SAFETY: i due puntatori sono validi; a esito positivo i due handle sono nostri.
    if unsafe { CreatePipe(&mut leggi, &mut scrivi, std::ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: handle appena creati, di proprieta' di nessun altro.
    Ok(unsafe { (OwnedHandle::from_raw_handle(leggi), OwnedHandle::from_raw_handle(scrivi)) })
}

/// La riga di comando. Qui passano solo nomi di programma, opzioni e id controllati: un pezzo con
/// spazi o virgolette non e' previsto e si rifiuta (niente regole di quotatura da sbagliare).
fn riga_di_comando(comando: &[String]) -> io::Result<Vec<u16>> {
    let cattivo = |p: &String| p.is_empty() || p.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"');
    if comando.is_empty() || comando.iter().any(cattivo) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando non valido"));
    }
    Ok(comando.join(" ").encode_utf16().chain(std::iter::once(0)).collect())
}

/// Il percorso intero (UTF-16 con lo zero) di un programma cercato solo nelle cartelle assolute del
/// PATH. `symlink_metadata`: winget e' un collegamento speciale delle app dello Store.
fn percorso_programma(nome: &str) -> Option<Vec<u16>> {
    let mut file = PathBuf::from(nome);
    if file.extension().is_none() {
        file.set_extension("exe");
    }
    let percorsi = crate::ambiente::variabile("PATH")?;
    std::env::split_paths(&percorsi)
        .filter(|cartella| cartella.is_absolute())
        .map(|cartella| cartella.join(&file))
        .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()))
        .map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect())
}

/// Lancia `comando` in una console finta. `pezzo` riceve quello che scrive (con le sequenze di
/// controllo); `chiudi()` vero = il programma e i suoi figli si chiudono subito e l'errore e'
/// `Interrupted`. Restituisce il codice di uscita.
pub fn esegui(comando: &[String], chiudi: &mut dyn FnMut() -> bool, pezzo: &mut dyn FnMut(&str)) -> io::Result<i32> {
    let mut riga = riga_di_comando(comando)?;
    // col solo nome CreateProcessW guarderebbe prima nella cartella di lavoro
    let programma = comando
        .first()
        .and_then(|nome| percorso_programma(nome))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "programma non trovato"))?;
    let (ingresso_leggi, _ingresso_scrivi) = tubo()?;
    let (uscita_leggi, uscita_scrivi) = tubo()?;

    let mut hpc: HPCON = 0;
    // larga: cosi' winget non taglia e non va a capo nella barra
    let misura = COORD { X: 200, Y: 50 };
    // SAFETY: gli handle sono validi per tutta la chiamata e `hpc` e' scrivibile.
    let esito = unsafe {
        CreatePseudoConsole(
            misura,
            ingresso_leggi.as_raw_handle(),
            uscita_scrivi.as_raw_handle(),
            0,
            &mut hpc,
        )
    };
    if esito < 0 {
        return Err(io::Error::other(format!("CreatePseudoConsole: {esito:#x}")));
    }
    let console = Console(hpc);
    // la console ha le sue copie
    drop((ingresso_leggi, uscita_scrivi));

    let mut serve = 0usize;
    // SAFETY: con lista nulla la funzione dice solo quanta memoria serve.
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut serve) };
    let mut memoria = vec![0usize; serve.div_ceil(std::mem::size_of::<usize>())];
    let lista = memoria.as_mut_ptr().cast();
    // SAFETY: `memoria` e' grande almeno `serve` byte, allineata, e vive fino a fine funzione.
    if unsafe { InitializeProcThreadAttributeList(lista, 1, 0, &mut serve) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: lista inizializzata; per la console finta il «valore» e' l'handle stesso.
    let messa = unsafe {
        UpdateProcThreadAttribute(
            lista,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console.0 as *const std::ffi::c_void,
            std::mem::size_of::<HPCON>(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    // SAFETY: strutture di soli numeri e puntatori: tutto a zero e' un valore valido.
    let mut avvio: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    avvio.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    // handle standard nulli: il figlio non eredita quelli (magari deviati) di questo programma
    avvio.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    avvio.lpAttributeList = lista;
    // SAFETY: come sopra.
    let mut processo: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `riga` e' UTF-16 terminata da zero e modificabile; `avvio` e `processo` sono validi.
    let partito = messa != 0
        && unsafe {
            CreateProcessW(
                programma.as_ptr(),
                riga.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT,
                std::ptr::null(),
                std::ptr::null(),
                &avvio.StartupInfo,
                &mut processo,
            )
        } != 0;
    let errore = io::Error::last_os_error();
    // SAFETY: lista inizializzata sopra, non piu' usata.
    unsafe { DeleteProcThreadAttributeList(lista) };
    if !partito {
        return Err(errore);
    }
    // SAFETY: CreateProcessW riuscita: i due handle sono nostri e si chiudono uscendo.
    let (figlio, _filo) = unsafe {
        (OwnedHandle::from_raw_handle(processo.hProcess), OwnedHandle::from_raw_handle(processo.hThread))
    };

    let (manda, pezzi) = mpsc::channel::<Vec<u8>>();
    let lettore = std::thread::spawn(move || {
        let mut uscita = File::from(uscita_leggi);
        let mut buf = [0u8; 4096];
        loop {
            match uscita.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if manda.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut consegna = |dati: Vec<u8>| pezzo(&String::from_utf8_lossy(&dati));
    let mut interrotto = false;
    loop {
        // SAFETY: handle del processo valido.
        if unsafe { WaitForSingleObject(figlio.as_raw_handle(), 100) } == WAIT_OBJECT_0 {
            break;
        }
        // prima si legge tutto quello arrivato: si decide su quello che sta facendo adesso
        while let Ok(dati) = pezzi.try_recv() {
            consegna(dati);
        }
        if chiudi() {
            interrotto = true;
            chiudi_albero(processo.dwProcessId);
            // SAFETY: handle del processo valido.
            unsafe {
                TerminateProcess(figlio.as_raw_handle(), 1);
                WaitForSingleObject(figlio.as_raw_handle(), 5000);
            }
            break;
        }
    }
    let mut codice = 0u32;
    // SAFETY: handle del processo valido, `codice` scrivibile.
    let letto = unsafe { GetExitCodeProcess(figlio.as_raw_handle(), &mut codice) } != 0;
    // chiusa la console, il tubo finisce e il lettore esce
    drop(console);
    while let Ok(dati) = pezzi.recv() {
        consegna(dati);
    }
    let _ = lettore.join();
    if interrotto {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "fermato"));
    }
    if !letto {
        return Err(io::Error::other("codice di uscita non letto"));
    }
    // i codici di winget sono HRESULT: negativi letti come numero con segno
    Ok(codice as i32)
}

fn chiudi_albero(pid: u32) {
    let comando = ["taskkill".to_string(), "/T".to_string(), "/F".to_string(), "/PID".to_string(), pid.to_string()];
    let _ = crate::processo::esegui(
        &comando.iter().map(String::as_str).collect::<Vec<_>>(),
        Some(std::time::Duration::from_secs(20)),
    );
}
