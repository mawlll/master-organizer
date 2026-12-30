// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Comandi esterni (winget, apt, schtasks, launchctl, 7z...): il `subprocess.run` di Python.
//!
//! Sempre senza finestra di console su Windows, con l'uscita raccolta e un tempo massimo.
//! Nei collaudi nessun comando vero: `Prova::innesta("processo.esegui", finto)` e
//! `Prova::innesta("processo.trova", finto)` mettono al loro posto due funzioni finte.

use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::ambiente;

/// Com'e' finito un comando.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uscita {
    /// Codice di uscita; `None` se il processo e' stato chiuso da un segnale.
    pub codice: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Uscita {
    /// True se il comando e' finito con codice 0.
    pub fn riuscito(&self) -> bool {
        self.codice == Some(0)
    }
}

/// Come lanciare un comando.
#[derive(Debug, Clone, Default)]
pub struct Opzioni {
    /// Tempo massimo; scaduto, il processo viene chiuso e l'errore e' `TimedOut`.
    pub attesa: Option<Duration>,
    /// Cartella di lavoro.
    pub cartella: Option<PathBuf>,
    /// Variabili d'ambiente da aggiungere (`Some`) o togliere (`None`).
    pub ambiente: Vec<(String, Option<String>)>,
    /// Testo da passare sull'ingresso del comando.
    pub ingresso: Option<Vec<u8>>,
}

/// Il comando finto dei collaudi.
pub type EseguiFinto = Arc<dyn Fn(&[String], &Opzioni) -> io::Result<Uscita> + Send + Sync>;
/// Il `shutil.which` finto dei collaudi.
pub type TrovaFinto = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// L'`apri` finto dei collaudi: riceve il percorso invece di aprirlo.
pub type ApriFinto = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// Apre un file o una cartella col programma predefinito del sistema (`apri` di Python:
/// `os.startfile`, `open`, `xdg-open`). Non aspetta: il programma resta aperto da solo.
pub fn apri(percorso: &Path) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.apri", ApriFinto) {
        return finto(percorso);
    }
    apri_da(percorso, None)
}

/// Come [`apri`]; `cartella`: quella da cui parte il programma.
fn apri_da(percorso: &Path, cartella: Option<&Path>) -> io::Result<()> {
    let programma = match ambiente::sistema() {
        ambiente::Sistema::Windows => "explorer",
        ambiente::Sistema::Mac => "open",
        _ => "xdg-open",
    };
    let mut c = Command::new(programma);
    c.arg(percorso).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = cartella {
        c.current_dir(d);
    }
    let mut figlio = c.spawn()?;
    // raccolto in un filo a parte: niente processi morti appesi, e la finestra non aspetta
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

/// Apre un indirizzo web (solo `http`/`https`) nel browser predefinito. Su Windows non con
/// `explorer`: con un indirizzo lungo pieno di `&` (il consenso di Spotify) explorer apre la
/// cartella Documenti invece del browser. `rundll32 url.dll,FileProtocolHandler` passa
/// l'indirizzo intero al browser predefinito.
pub fn apri_indirizzo(url: &str) -> io::Result<()> {
    let minuscolo = url.to_ascii_lowercase();
    if !(minuscolo.starts_with("https://") || minuscolo.starts_with("http://"))
        || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "indirizzo non valido"));
    }
    if let Some(finto) = crate::innesto!("processo.apri", ApriFinto) {
        return finto(Path::new(url));
    }
    let mut c = match ambiente::sistema() {
        ambiente::Sistema::Windows => {
            let mut c = Command::new("rundll32.exe");
            c.arg("url.dll,FileProtocolHandler");
            c
        }
        ambiente::Sistema::Mac => Command::new("open"),
        _ => Command::new("xdg-open"),
    };
    c.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut figlio = c.spawn()?;
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

/// Apre l'indirizzo di un programma (`steam://...`, `ms-settings:...`) o di un'app di Windows
/// (`shell:AppsFolder\...`). Quali sono ammessi lo decide chi chiama.
pub fn apri_schema(uri: &str) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.apri", ApriFinto) {
        return finto(Path::new(uri));
    }
    #[cfg(windows)]
    {
        // con i permessi di amministratore li avrebbe anche il programma aperto: lo fa partire Esplora risorse, che
        // gira con quelli normali. Separa i suoi argomenti anche su `=` e `,`: l'indirizzo va intero fra virgolette
        if crate::admin::e_admin() {
            use std::os::windows::process::CommandExt;
            if uri.contains('"') {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "indirizzo non valido"));
            }
            let mut c = Command::new("explorer");
            c.raw_arg(format!("\"{uri}\"")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let mut figlio = c.spawn()?;
            std::thread::spawn(move || figlio.wait());
            return Ok(());
        }
        esplora(Path::new(uri), "", None)
    }
    #[cfg(not(windows))]
    apri(Path::new(uri))
}

/// Quello che fa Esplora risorse con un doppio clic.
#[cfg(windows)]
fn esplora(cosa: &Path, argomenti: &str, cartella: Option<&Path>) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let largo = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let (verbo, dove, cartella) = (largo("open".as_ref()), largo(cosa.as_os_str()), cartella.map(|c| largo(c.as_os_str())));
    let argomenti = (!argomenti.is_empty()).then(|| largo(argomenti.as_ref()));
    let o_niente = |x: &Option<Vec<u16>>| x.as_ref().map_or(std::ptr::null(), |x| x.as_ptr());
    // SAFETY: testi chiusi da zero che vivono fino alla fine; il resto e' facoltativo
    let esito = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verbo.as_ptr(), dove.as_ptr(), o_niente(&argomenti), o_niente(&cartella), SW_SHOWNORMAL)
    };
    if esito as isize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Chiede al desktop, che gira coi permessi normali, di aprire `PROGRAMMA` in `CARTELLA` con `ARGOMENTI`.
#[cfg(windows)]
const DAL_DESKTOP: &str = "$ErrorActionPreference='Stop';$h=0;\
$w=(New-Object -ComObject Shell.Application).Windows().FindWindowSW(0,0,8,[ref]$h,1);\
$w.Document.Application.ShellExecute($env:PROGRAMMA,[string]$env:ARGOMENTI,$env:CARTELLA,'open',1)";

#[cfg(windows)]
fn coi_permessi_normali(programma: &Path, argomenti: &str, cartella: &Path) -> io::Result<()> {
    if !crate::admin::e_admin() {
        return esplora(programma, argomenti, Some(cartella));
    }
    let comando = [&*powershell().to_string_lossy(), "-NoProfile", "-NonInteractive", "-Command", DAL_DESKTOP].map(String::from);
    let di = |nome: &str, p: &Path| (nome.to_string(), Some(p.to_string_lossy().into_owned()));
    let ambiente = vec![di("PROGRAMMA", programma), di("CARTELLA", cartella), di("ARGOMENTI", Path::new(argomenti))];
    let esito = esegui_con(&comando, &Opzioni { attesa: Some(Duration::from_secs(20)), ambiente, ..Default::default() })?;
    if esito.riuscito() { Ok(()) } else { Err(io::Error::other(esito.err.trim().to_string())) }
}

/// Fa partire il programma di un negozio con `argomenti`, gia' scritti come li vuole la riga di comando: quali sono
/// ammessi lo decide chi chiama. `cartella`: quella da cui parte, se non e' la sua. Solo Windows.
#[cfg(feature = "giochi")]
pub(crate) fn apri_negozio(programma: &Path, argomenti: &str, cartella: Option<&Path>) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.apri", ApriFinto) {
        return finto(Path::new(format!("{} {argomenti}", programma.display()).trim_end()));
    }
    #[cfg(windows)]
    return coi_permessi_normali(programma, argomenti, cartella.or(programma.parent()).unwrap_or(Path::new(".")));
    #[cfg(not(windows))]
    let _ = cartella;
    #[cfg(not(windows))]
    Err(io::ErrorKind::Unsupported.into())
}

/// Fa partire un programma scelto dall'utente, dalla sua cartella: tanti giochi cercano i loro file li'. Non
/// aspetta. Su Windows parte coi permessi normali anche quando qui ci sono quelli di amministratore.
pub fn apri_programma(programma: &Path) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.apri", ApriFinto) {
        return finto(programma);
    }
    let cartella = programma.parent().unwrap_or(Path::new("."));
    #[cfg(windows)]
    {
        coi_permessi_normali(programma, "", cartella)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        // un'app del Mac e' una cartella; un programma per Windows lo apre chi sa farlo (Wine), e il permesso non
        // dice niente: su un disco NTFS o exFAT ce l'hanno tutti i file
        let di_windows = matches!(crate::base::suffisso_minuscolo(programma).as_str(), ".exe" | ".bat" | ".cmd" | ".msi");
        if di_windows || !std::fs::metadata(programma).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
            return apri_da(programma, Some(cartella));
        }
        let mut c = Command::new(programma);
        c.current_dir(cartella).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut c, 0); // resta aperto anche se qui si chiude
        let mut figlio = c.spawn()?;
        std::thread::spawn(move || figlio.wait());
        Ok(())
    }
}

/// Il lancio finto in una finestra nera dei collaudi: riceve il comando.
pub type ConsoleFinto = Arc<dyn Fn(&[String]) -> io::Result<()> + Send + Sync>;

/// Lancia `comando` in una finestra di console nuova e non aspetta (`CREATE_NEW_CONSOLE` di
/// Python): winget e lo script d'installazione mostrano li' il loro avanzamento.
pub fn avvia_in_console(comando: &[String]) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.console", ConsoleFinto) {
        return finto(comando);
    }
    let Some((programma, argomenti)) = comando.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando vuoto"));
    };
    let mut c = Command::new(programma);
    c.args(argomenti);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        c.creation_flags(CREATE_NEW_CONSOLE);
    }
    let mut figlio = c.spawn()?;
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

/// Lancia `comando` (programma + argomenti), aspetta al massimo `attesa` e ne raccoglie l'uscita.
/// Errori: programma che non c'e' = `NotFound`, tempo scaduto = `TimedOut`.
pub fn esegui(comando: &[&str], attesa: Option<Duration>) -> io::Result<Uscita> {
    let comando: Vec<String> = comando.iter().map(|s| s.to_string()).collect();
    esegui_con(&comando, &Opzioni { attesa, ..Opzioni::default() })
}

/// Come [`esegui`], con tutte le opzioni.
pub fn esegui_con(comando: &[String], opzioni: &Opzioni) -> io::Result<Uscita> {
    if let Some(finto) = crate::innesto!("processo.esegui", EseguiFinto) {
        return finto(comando, opzioni);
    }
    let Some((programma, argomenti)) = comando.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando vuoto"));
    };
    let mut c = Command::new(programma);
    c.args(argomenti);
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    c.stdin(if opzioni.ingresso.is_some() { Stdio::piped() } else { Stdio::null() });
    if let Some(cartella) = &opzioni.cartella {
        c.current_dir(cartella);
    }
    for (nome, valore) in &opzioni.ambiente {
        match valore {
            Some(v) => c.env(nome, v),
            None => c.env_remove(nome),
        };
    }
    senza_finestra(&mut c);
    let mut figlio = c.spawn()?;

    if let (Some(dati), Some(mut ingresso)) = (opzioni.ingresso.clone(), figlio.stdin.take()) {
        // in un filo a parte: un comando che non legge l'ingresso non deve bloccare la raccolta
        std::thread::spawn(move || {
            let _ = ingresso.write_all(&dati);
        });
    }
    let out = raccogli(figlio.stdout.take());
    let err = raccogli(figlio.stderr.take());

    let scadenza = opzioni.attesa.map(|a| Instant::now() + a);
    let stato = loop {
        match figlio.try_wait()? {
            Some(stato) => break stato,
            None => {
                if scadenza.is_some_and(|s| Instant::now() >= s) {
                    let _ = figlio.kill();
                    let _ = figlio.wait();
                    return Err(io::Error::new(io::ErrorKind::TimedOut, format!("tempo scaduto: {programma}")));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    };
    // il processo e' finito: l'uscita arriva subito; il tetto serve solo se un nipote tiene aperto il tubo
    let tetto = Duration::from_secs(5);
    let out = out.recv_timeout(tetto).unwrap_or_default();
    let err = err.recv_timeout(tetto).unwrap_or_default();
    Ok(Uscita { codice: stato.code(), out: decodifica(&out), err: decodifica(&err) })
}

/// Il comando lungo finto dei collaudi ([`esegui_a_righe`]): riceve il comando e restituisce
/// le righe della sua uscita (che arrivano una per una a chi chiama) e come finisce. Puo'
/// anche scrivere i file che il comando vero scriverebbe.
pub type RigheFinto = Arc<dyn Fn(&[String]) -> io::Result<(Vec<String>, Uscita)> + Send + Sync>;

/// Lancia un comando lungo (ffmpeg): ogni riga dell'uscita va subito a `riga`, l'errore si
/// raccoglie (le ultime 64 KB). `fermato()` vero = il processo si chiude e l'errore e'
/// `Interrupted`. Nessun tempo massimo: chi usa il programma puo' sempre fermare.
pub fn esegui_a_righe(
    comando: &[String],
    fermato: &dyn Fn() -> bool,
    riga: &mut dyn FnMut(&str),
) -> io::Result<Uscita> {
    esegui_a_righe_con(comando, &[], fermato, riga)
}

/// Come [`esegui_a_righe`], con variabili d'ambiente da aggiungere (`Some`) o togliere (`None`).
pub fn esegui_a_righe_con(
    comando: &[String],
    ambiente: &[(String, Option<String>)],
    fermato: &dyn Fn() -> bool,
    riga: &mut dyn FnMut(&str),
) -> io::Result<Uscita> {
    esegui_a_righe_in(comando, ambiente, None, fermato, riga)
}

/// Come [`esegui_a_righe_con`], lanciato nella `cartella` (None = quella corrente).
pub fn esegui_a_righe_in(
    comando: &[String],
    ambiente: &[(String, Option<String>)],
    cartella: Option<&Path>,
    fermato: &dyn Fn() -> bool,
    riga: &mut dyn FnMut(&str),
) -> io::Result<Uscita> {
    if let Some(finto) = crate::innesto!("processo.righe", RigheFinto) {
        let (righe, uscita) = finto(comando)?;
        for r in &righe {
            if fermato() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "fermato"));
            }
            riga(r);
        }
        return Ok(uscita);
    }
    let Some((programma, argomenti)) = comando.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando vuoto"));
    };
    let mut c = Command::new(programma);
    c.args(argomenti).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (nome, valore) in ambiente {
        match valore {
            Some(v) => c.env(nome, v),
            None => c.env_remove(nome),
        };
    }
    if let Some(dir) = cartella {
        c.current_dir(dir);
    }
    senza_finestra(&mut c);
    gruppo_proprio(&mut c);
    let mut figlio = c.spawn()?;
    let err = raccogli_coda(figlio.stderr.take(), 64 * 1024);
    let (manda, righe) = mpsc::channel::<String>();
    if let Some(out) = figlio.stdout.take() {
        std::thread::spawn(move || {
            // byte, non testo: una riga non UTF-8 (nomi di file nella codifica del sistema) non
            // deve fermare la lettura, altrimenti il tubo si riempie e il programma si blocca;
            // e una riga lunghissima si taglia (uscita di un programma esterno: non fidata)
            const TETTO_RIGA: usize = 64 * 1024;
            let mut lettore = io::BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match (&mut lettore).take(TETTO_RIGA as u64).read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if buf.len() >= TETTO_RIGA && buf.last() != Some(&b'\n') {
                    // il resto della riga troppo lunga si butta
                    let mut scarto = Vec::new();
                    if lettore.read_until(b'\n', &mut scarto).is_err() {
                        break;
                    }
                }
                let r = String::from_utf8_lossy(&buf);
                if manda.send(r.trim_end_matches(['\n', '\r']).to_string()).is_err() {
                    break;
                }
            }
        });
    }
    let stato = loop {
        while let Ok(r) = righe.try_recv() {
            riga(&r);
        }
        if fermato() {
            chiudi_albero(&figlio);
            let _ = figlio.kill();
            let _ = figlio.wait();
            return Err(io::Error::new(io::ErrorKind::Interrupted, "fermato"));
        }
        match figlio.try_wait()? {
            Some(stato) => break stato,
            None => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    // le righe rimaste nel tubo dopo la fine
    let tetto = Instant::now() + Duration::from_secs(5);
    while let Ok(r) = righe.recv_timeout(tetto.saturating_duration_since(Instant::now())) {
        riga(&r);
    }
    let err = err.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    Ok(Uscita { codice: stato.code(), out: String::new(), err: decodifica(&err) })
}

/// Come [`raccogli`], ma tiene solo gli ultimi `tetto` byte (un errore lunghissimo non riempie la memoria).
fn raccogli_coda<R: Read + Send + 'static>(flusso: Option<R>, tetto: usize) -> mpsc::Receiver<Vec<u8>> {
    let (manda, ricevi) = mpsc::channel();
    std::thread::spawn(move || {
        let mut dati: Vec<u8> = Vec::new();
        if let Some(mut f) = flusso {
            let mut pezzo = [0u8; 8192];
            while let Ok(n) = f.read(&mut pezzo) {
                if n == 0 {
                    break;
                }
                dati.extend_from_slice(pezzo.get(..n).unwrap_or_default());
                if dati.len() > tetto {
                    let via = dati.len() - tetto;
                    dati.drain(..via);
                }
            }
        }
        let _ = manda.send(dati);
    });
    ricevi
}

fn raccogli<R: Read + Send + 'static>(flusso: Option<R>) -> mpsc::Receiver<Vec<u8>> {
    let (manda, ricevi) = mpsc::channel();
    std::thread::spawn(move || {
        let mut dati = Vec::new();
        if let Some(mut f) = flusso {
            // si legge fino in fondo (il programma non deve bloccarsi sul tubo pieno) ma si tiene
            // solo l'inizio: un programma che scrive senza fine non riempie la memoria
            let mut pezzo = vec![0u8; 1 << 16];
            while let Ok(n) = f.read(&mut pezzo) {
                if n == 0 {
                    break;
                }
                let posto = TETTO_USCITA.saturating_sub(dati.len());
                dati.extend_from_slice(&pezzo[..n.min(posto)]);
            }
        }
        let _ = manda.send(dati);
    });
    ricevi
}

/// Quanto si tiene, al massimo, di quello che scrive un programma esterno.
const TETTO_USCITA: usize = 64 << 20;

/// Unix: il comando lungo in un gruppo di processi suo, cosi' fermandolo si chiudono anche i
/// figli (ab-av1 lancia ffmpeg).
#[cfg(unix)]
fn gruppo_proprio(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    c.process_group(0);
}

#[cfg(not(unix))]
fn gruppo_proprio(_c: &mut Command) {}

/// Chiude il processo con tutti i suoi figli (Windows: `taskkill /T`; Unix: il gruppo).
#[cfg(windows)]
fn chiudi_albero(figlio: &std::process::Child) {
    let mut c = Command::new("taskkill");
    c.args(["/T", "/F", "/PID", &figlio.id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    senza_finestra(&mut c);
    let _ = c.status();
}

#[cfg(unix)]
fn chiudi_albero(figlio: &std::process::Child) {
    // -pid = il gruppo creato da `gruppo_proprio`
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", figlio.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(windows, unix)))]
fn chiudi_albero(_figlio: &std::process::Child) {}

#[cfg(windows)]
fn senza_finestra(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn senza_finestra(_c: &mut Command) {}

/// UTF-8 se lo e'; altrimenti, su Windows, la codifica del sistema (come `text=True` di Python).
fn decodifica(dati: &[u8]) -> String {
    match std::str::from_utf8(dati) {
        Ok(s) => s.to_string(),
        Err(_) => dalla_codifica_di_sistema(dati).unwrap_or_else(|| String::from_utf8_lossy(dati).into_owned()),
    }
}

#[cfg(windows)]
fn dalla_codifica_di_sistema(dati: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
    let lunghezza = i32::try_from(dati.len()).ok()?;
    if lunghezza == 0 {
        return Some(String::new());
    }
    // SAFETY: `dati` e' valido per `lunghezza` byte; con uscita nulla e 0 la funzione conta soltanto.
    let serve = unsafe { MultiByteToWideChar(CP_ACP, 0, dati.as_ptr(), lunghezza, std::ptr::null_mut(), 0) };
    if serve <= 0 {
        return None;
    }
    let mut larghi = vec![0u16; usize::try_from(serve).ok()?];
    // SAFETY: `larghi` ha esattamente `serve` posti, quelli chiesti dalla chiamata precedente.
    let scritti = unsafe { MultiByteToWideChar(CP_ACP, 0, dati.as_ptr(), lunghezza, larghi.as_mut_ptr(), serve) };
    if scritti <= 0 {
        return None;
    }
    larghi.truncate(usize::try_from(scritti).ok()?);
    Some(String::from_utf16_lossy(&larghi))
}

#[cfg(not(windows))]
fn dalla_codifica_di_sistema(_dati: &[u8]) -> Option<String> {
    None
}

/// Il percorso di un programma cercato nel PATH (`shutil.which`); `None` se non c'e'.
pub fn trova(nome: &str) -> Option<PathBuf> {
    if let Some(finto) = crate::innesto!("processo.trova", TrovaFinto) {
        return finto(nome);
    }
    if nome.is_empty() {
        return None;
    }
    let diretto = Path::new(nome);
    if diretto.components().count() > 1 {
        return candidati(diretto).into_iter().find(|p| eseguibile(p));
    }
    let percorsi = ambiente::variabile("PATH")?;
    let separatore = if cfg!(windows) { ';' } else { ':' };
    // le voci relative del PATH («.», «bin») dipendono dalla cartella corrente: si saltano
    percorsi
        .split(separatore)
        .map(|c| c.trim_matches('"'))
        .filter(|c| !c.is_empty() && Path::new(c).is_absolute())
        .flat_map(|cartella| candidati(&Path::new(cartella).join(nome)))
        .find(|p| eseguibile(p))
}

/// Tutti i programmi con quel nome, non solo il primo: nelle cartelle del PATH, poi in quelle di sistema.
pub fn trova_tutti(nome: &str) -> Vec<PathBuf> {
    let separatore = if cfg!(windows) { ';' } else { ':' };
    let percorsi = ambiente::variabile("PATH").unwrap_or_default();
    let mut v: Vec<PathBuf> = percorsi
        .split(separatore)
        .map(|c| c.trim_matches('"'))
        .filter(|c| !c.is_empty() && Path::new(c).is_absolute())
        .flat_map(|cartella| candidati(&Path::new(cartella).join(nome)))
        .filter(|p| eseguibile(p))
        .collect();
    v.extend(trova_o_sistema(nome));
    let mut visti = Vec::new();
    v.retain(|p| !visti.contains(p) && (visti.push(p.clone()), true).1);
    v
}

/// Il PowerShell di Windows col percorso completo (cartella di sistema data da Windows stesso),
/// mai cercato nel PATH o nella cartella corrente.
#[cfg(windows)]
pub fn powershell() -> PathBuf {
    cartella_di_sistema().join("WindowsPowerShell").join("v1.0").join("powershell.exe")
}

/// La cartella `System32` (`GetSystemDirectoryW`); se Windows non risponde, `SystemRoot` solo se
/// e' un percorso assoluto, altrimenti `C:\Windows\System32`.
#[cfg(windows)]
pub fn cartella_di_sistema() -> PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: `buf` ha la lunghezza dichiarata; la funzione scrive al massimo quei caratteri.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > 0 && n < buf.len() {
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        if p.is_absolute() {
            return p;
        }
    }
    ambiente::variabile_piena("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
}

/// Una cartella dove un utente normale non scrive: chi parte da li' non trova file messi apposta.
#[cfg(all(not(windows), feature = "scatti"))]
pub(crate) fn cartella_di_sistema() -> PathBuf {
    PathBuf::from("/")
}

/// Come `trova`, ma su Mac e Linux guarda anche i posti dove si mettono di solito i programmi
/// installati a mano o con Homebrew: un'app aperta dal Finder o dal menu ha un PATH corto
/// (/usr/bin:/bin...) e non vedrebbe `gs`, `7z` e simili (Ghostscript «non funziona su Mac»).
/// Nei collaudi i posti veri non si guardano, salvo l'innesto `processo.cartelle_extra`.
pub fn trova_o_sistema(nome: &str) -> Option<PathBuf> {
    if let Some(p) = trova(nome) {
        return Some(p);
    }
    if nome.is_empty() || Path::new(nome).components().count() > 1 {
        return None;
    }
    let extra: Vec<PathBuf> = match crate::innesto!("processo.cartelle_extra", Vec<PathBuf>) {
        Some(v) => v,
        // cfg!(test) vale solo per i collaudi di questo crate: quelli dell'app innestano `processo.trova`
        None if cfg!(windows) || cfg!(test) || crate::innesto!("processo.trova", TrovaFinto).is_some() => Vec::new(),
        // le sbin: Debian tiene li' smartctl e non le mette nel PATH degli utenti, Homebrew uguale
        None => [
            "/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin", "/snap/bin", "/opt/homebrew/sbin",
            "/usr/local/sbin", "/usr/sbin", "/sbin",
        ]
        .iter()
        .map(PathBuf::from)
        .collect(),
    };
    extra.iter().map(|c| c.join(nome)).find(|p| eseguibile(p))
}

/// Il comando per installare un programma dal terminale, nel modo del sistema in uso: winget su
/// Windows, Homebrew sul Mac, apt, dnf, zypper o pacman su Linux (se non si riconosce, apt).
/// `rpm` e' il nome del pacchetto per dnf e zypper.
pub fn comando_installa(winget: &str, brew: &str, apt: &str, pacman: &str, rpm: &str) -> String {
    if ambiente::windows() {
        format!("winget install {winget}")
    } else if ambiente::mac() {
        format!("brew install {brew}")
    } else {
        // senza la funzione «pacchetti_linux» (xtask) non si indaga: apt
        #[cfg(feature = "pacchetti_linux")]
        let famiglia = crate::pacchetti_linux::famiglia(None);
        #[cfg(not(feature = "pacchetti_linux"))]
        let famiglia: Option<&str> = None;
        match famiglia {
            Some("pacman") => format!("sudo pacman -S {pacman}"),
            Some("dnf") => format!("sudo dnf install {rpm}"),
            Some("zypper") => format!("sudo zypper install {rpm}"),
            _ => format!("sudo apt install {apt}"),
        }
    }
}

/// Su Windows un nome senza estensione si prova con quelle di PATHEXT (.exe, .cmd...).
fn candidati(p: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) {
        return vec![p.to_path_buf()];
    }
    let estensioni = ambiente::variabile_piena("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
    let nome = p.to_string_lossy().to_lowercase();
    let mut tutti = Vec::new();
    if estensioni.split(';').any(|e| !e.is_empty() && nome.ends_with(&e.to_lowercase())) {
        tutti.push(p.to_path_buf());
    }
    for e in estensioni.split(';').filter(|e| !e.is_empty()) {
        let mut con = p.as_os_str().to_os_string();
        con.push(e);
        tutti.push(PathBuf::from(con));
    }
    tutti
}

#[cfg(unix)]
fn eseguibile(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn eseguibile(p: &Path) -> bool {
    p.is_file()
}

/// Il comando che fa girare un comando di PowerShell con il permesso di amministratore e ne scrive la risposta.
/// L'uscita di quel processo non si puo' leggere: la manda su un canale (named pipe) aperto da qui.
/// Un file provvisorio no: un altro programma potrebbe metterci un collegamento e far scrivere
/// l'amministratore dove vuole lui.
#[cfg(any(feature = "smart", feature = "aggiorna"))]
pub(crate) fn con_permesso(verbo: &str, comando: &str) -> String {
    let nome = format!("organizer-dischi-{}-{}", std::process::id(), caso());
    let dentro = format!(
        "$j=& {{ {comando} }}; $c=New-Object IO.Pipes.NamedPipeClientStream('.','{nome}','Out'); $c.Connect(20000); \
         $b=[Text.Encoding]::UTF8.GetBytes([string]$j); $c.Write($b,0,$b.Length); $c.WaitForPipeDrain(); $c.Dispose()"
    );
    format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
         $p=New-Object IO.Pipes.NamedPipeServerStream('{nome}','In',1,'Byte','Asynchronous'); if(-not $p){{exit 5}}; \
         $x=Start-Process powershell -Verb {verbo} -WindowStyle Hidden -PassThru \
         -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{}'; if(-not $x){{exit 5}}; \
         $a=$p.BeginWaitForConnection($null,$null); \
         while(-not $a.AsyncWaitHandle.WaitOne(300)){{ if($x.HasExited -and -not $a.IsCompleted){{exit 5}} }}; \
         $p.EndWaitForConnection($a); $r=New-Object IO.StreamReader($p,[Text.Encoding]::UTF8); \
         [Console]::Out.Write($r.ReadToEnd())",
        base64_utf16(&dentro)
    )
}

/// Un numero che non si ripete, per il nome del canale.
#[cfg(any(feature = "smart", feature = "aggiorna"))]
fn caso() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// `-EncodedCommand` di PowerShell: base64 del testo in UTF-16. Cosi' niente virgolette da proteggere.
#[cfg(any(feature = "smart", feature = "aggiorna"))]
pub(crate) fn base64_utf16(s: &str) -> String {
    const CIFRE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let byte: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for tre in byte.chunks(3) {
        let n = tre.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            let cifra = CIFRE.get((n >> (18 - 6 * i) & 63) as usize).copied().unwrap_or(b'A');
            out.push(if i <= tre.len() { char::from(cifra) } else { '=' });
        }
    }
    out
}

/// Il percorso del programma con questo numero. Si chiede solo il nome, come fa Gestione attivita': niente accesso
/// alla sua memoria, e dove il sistema dice di no non si insiste.
#[cfg(all(windows, any(feature = "scatti", feature = "giochi")))]
pub(crate) fn percorso_di(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let mut testo = [0u16; 1024];
    let mut n = 1024u32;
    // SAFETY: il riferimento si chiude qui; `testo` ha i posti che si dichiarano in `n`
    let fatto = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let fatto = QueryFullProcessImageNameW(h, 0, testo.as_mut_ptr(), &raw mut n) != 0;
        CloseHandle(h);
        fatto
    };
    let scritto = testo.get(..n as usize).filter(|_| fatto)?;
    Some(std::ffi::OsString::from_wide(scritto).into())
}

/// I percorsi dei programmi aperti; quelli che il sistema non dice mancano.
#[cfg(all(windows, feature = "giochi"))]
pub(crate) fn aperti() -> Vec<PathBuf> {
    numeri().into_iter().filter_map(percorso_di).collect()
}

/// I numeri dei programmi aperti.
#[cfg(all(windows, feature = "giochi"))]
fn numeri() -> Vec<u32> {
    use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
    let mut numeri = vec![0u32; 2048];
    loop {
        let posto = u32::try_from(numeri.len() * 4).unwrap_or(u32::MAX);
        let mut scritti = 0u32;
        // SAFETY: `numeri` ha i byte che si dichiarano in `posto`
        if unsafe { K32EnumProcesses(numeri.as_mut_ptr(), posto, &raw mut scritti) } == 0 {
            return Vec::new();
        }
        // pieno fino in fondo: forse ce n'erano altri
        if scritti == posto && numeri.len() < 1 << 20 {
            numeri.resize(numeri.len() * 2, 0);
            continue;
        }
        numeri.truncate(scritti as usize / 4);
        return numeri;
    }
}

/// Fra i programmi aperti, quelli che si chiamano **esattamente** come uno di `nomi` (maiuscole a parte), e se il
/// sistema ne dice il percorso. I nomi Windows li da' di tutti; il percorso di un gioco protetto (Vanguard) no, a meno
/// di essere amministratore.
#[cfg(all(windows, feature = "giochi"))]
pub(crate) fn per_nome(nomi: &[&str]) -> Vec<(String, bool)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: l'istantanea si chiude qui; `voce` ha la misura dichiarata in `dwSize`
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut voce: PROCESSENTRY32W = std::mem::zeroed();
        voce.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
        let mut ce = Process32FirstW(h, &raw mut voce) != 0;
        while ce {
            let fine = voce.szExeFile.iter().position(|c| *c == 0).unwrap_or(voce.szExeFile.len());
            let nome = String::from_utf16_lossy(&voce.szExeFile[..fine]);
            if nomi.iter().any(|n| n.eq_ignore_ascii_case(&nome)) {
                out.push((nome, percorso_di(voce.th32ProcessID).is_some()));
            }
            ce = Process32NextW(h, &raw mut voce) != 0;
        }
        CloseHandle(h);
    }
    out
}

/// Altrove il ripiego non serve.
#[cfg(all(not(windows), feature = "giochi"))]
pub(crate) fn per_nome(_nomi: &[&str]) -> Vec<(String, bool)> {
    Vec::new()
}

/// Da quanto e' aperto il primo di questi programmi.
#[cfg(all(windows, feature = "giochi"))]
pub(crate) fn acceso_da(programmi: &[PathBuf]) -> Option<Duration> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let nato = |pid: u32| {
        let vuoto = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut nato, mut a, mut b, mut c) = (vuoto, vuoto, vuoto, vuoto);
        // SAFETY: il riferimento si chiude qui; i quattro posti sono di questa funzione
        let fatto = unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let fatto = GetProcessTimes(h, &raw mut nato, &raw mut a, &raw mut b, &raw mut c) != 0;
            CloseHandle(h);
            fatto
        };
        // cento nanosecondi dal 1601
        let da_allora = (u64::from(nato.dwHighDateTime) << 32 | u64::from(nato.dwLowDateTime)) / 10_000_000;
        fatto.then_some(da_allora.checked_sub(11_644_473_600)?)
    };
    let primo = numeri().into_iter().filter(|pid| percorso_di(*pid).is_some_and(|p| programmi.contains(&p))).filter_map(nato).min()?;
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH + Duration::from_secs(primo)).ok()
}

/// I percorsi dei programmi aperti; quelli che il sistema non dice mancano. Un gioco di Windows aperto con Wine e'
/// il file `.exe` scritto nel suo comando.
#[cfg(all(not(windows), feature = "giochi"))]
pub(crate) fn aperti() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut s) = System::new() else { return Vec::new() };
    let cosa = ProcessRefreshKind::nothing().without_tasks().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always);
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, cosa);
    let di_wine = |p: &sysinfo::Process| p.cmd().iter().take(4).filter_map(|x| di_windows(&x.to_string_lossy())).collect::<Vec<_>>();
    s.processes().values().flat_map(|p| p.exe().map(Path::to_path_buf).into_iter().chain(di_wine(p))).collect()
}

/// Da quanto e' aperto il primo di questi programmi.
#[cfg(all(not(windows), feature = "giochi"))]
pub(crate) fn acceso_da(programmi: &[PathBuf]) -> Option<Duration> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut s = System::new().ok()?;
    let cosa = ProcessRefreshKind::nothing().without_tasks().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always);
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, cosa);
    let suo = |p: &&sysinfo::Process| {
        p.exe().is_some_and(|x| programmi.iter().any(|y| y == x))
            || p.cmd().iter().take(4).filter_map(|x| di_windows(&x.to_string_lossy())).any(|x| programmi.contains(&x))
    };
    s.processes().values().filter(suo).map(|p| Duration::from_secs(p.run_time())).max()
}

/// `Z:\home\x\gioco.exe` come lo chiama Linux: `Z:` di Wine e' la radice. Quelli sugli altri dischi restano come
/// li chiama Wine, in minuscolo e con le barre dritte (`c:/giochi/gioco.exe`).
#[cfg(all(not(windows), feature = "giochi"))]
fn di_windows(argomento: &str) -> Option<PathBuf> {
    if !argomento.to_lowercase().ends_with(".exe") {
        return None;
    }
    let vero = match argomento.strip_prefix("Z:").or_else(|| argomento.strip_prefix("z:")) {
        Some(x) => x.replace('\\', "/"),
        None if argomento.get(1..3) == Some(":\\") => return Some(argomento.to_lowercase().replace('\\', "/").into()),
        None => argomento.to_string(),
    };
    vero.starts_with('/').then(|| vero.into())
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn trova_o_sistema_guarda_anche_le_cartelle_di_sistema() {
        let p = Prova::nuova();
        p.file("homebrew/bin/gs", "x");
        p.ambiente("PATH", Some("/non/esiste"));
        assert_eq!(trova_o_sistema("gs"), None); // nei collaudi i posti veri non si guardano
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = p.d.join("homebrew/bin/gs");
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
            p.innesta("processo.cartelle_extra", vec![p.d.join("homebrew/bin")]);
            assert_eq!(trova_o_sistema("gs"), Some(f));
            assert_eq!(trova_o_sistema("assente"), None);
        }
    }

    #[test]
    fn il_comando_per_installare_dipende_dal_sistema() {
        let p = Prova::nuova();
        p.sistema(crate::ambiente::Sistema::Windows);
        assert_eq!(comando_installa("A.B", "b", "ba", "bp", "br"), "winget install A.B");
        p.sistema(crate::ambiente::Sistema::Mac);
        assert_eq!(comando_installa("A.B", "b", "ba", "bp", "br"), "brew install b");
    }

    #[test]
    fn comando_finto_al_posto_di_quello_vero() {
        let p = Prova::nuova();
        let finto: EseguiFinto =
            Arc::new(|comando, _| Ok(Uscita { codice: Some(3), out: comando.join(" "), err: String::new() }));
        p.innesta("processo.esegui", finto);
        let u = esegui(&["winget", "--version"], None).unwrap();
        assert_eq!(u.codice, Some(3));
        assert_eq!(u.out, "winget --version");
        assert!(!u.riuscito());
    }

    #[test]
    fn trova_finto() {
        let p = Prova::nuova();
        let finto: TrovaFinto = Arc::new(|nome| (nome == "apt").then(|| PathBuf::from("/usr/bin/apt")));
        p.innesta("processo.trova", finto);
        assert_eq!(trova("apt"), Some(PathBuf::from("/usr/bin/apt")));
        assert_eq!(trova("pacman"), None);
    }

    #[test]
    fn programma_che_non_esiste() {
        let _p = Prova::nuova();
        let e = esegui(&["organizer-comando-che-non-esiste-7f3a"], None).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert_eq!(trova("organizer-comando-che-non-esiste-7f3a"), None);
        assert!(esegui(&[], None).is_err());
    }

    #[test]
    fn comando_vero_con_uscita_e_codice() {
        let _p = Prova::nuova();
        let (comando, atteso): (Vec<&str>, &str) = if cfg!(windows) {
            (vec!["cmd", "/c", "echo ciao& exit 4"], "ciao")
        } else {
            (vec!["sh", "-c", "echo ciao; exit 4"], "ciao")
        };
        let u = esegui(&comando, Some(Duration::from_secs(30))).unwrap();
        assert_eq!(u.codice, Some(4));
        assert_eq!(u.out.trim(), atteso);
        assert!(trova(comando[0]).is_some());
    }

    #[test]
    fn tempo_scaduto_chiude_il_processo() {
        let _p = Prova::nuova();
        let comando: Vec<&str> = if cfg!(windows) {
            vec!["powershell", "-NoProfile", "-Command", "Start-Sleep -Seconds 20"]
        } else {
            vec!["sh", "-c", "sleep 20"]
        };
        let inizio = Instant::now();
        let e = esegui(&comando, Some(Duration::from_millis(400))).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(inizio.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn righe_una_per_una_e_fermato_a_meta() {
        let _p = Prova::nuova();
        let comando: Vec<String> = if cfg!(windows) {
            ["cmd", "/c", "echo uno& echo due& echo errore 1>&2& exit 3"].map(String::from).to_vec()
        } else {
            ["sh", "-c", "echo uno; echo due; echo errore >&2; exit 3"].map(String::from).to_vec()
        };
        let mut righe = Vec::new();
        let u = esegui_a_righe(&comando, &|| false, &mut |r| righe.push(r.trim().to_string())).unwrap();
        assert_eq!(righe, ["uno", "due"]);
        assert_eq!(u.codice, Some(3));
        assert_eq!(u.err.trim(), "errore");
        let lungo: Vec<String> = if cfg!(windows) {
            ["powershell", "-NoProfile", "-Command", "Start-Sleep -Seconds 20"].map(String::from).to_vec()
        } else {
            ["sh", "-c", "sleep 20"].map(String::from).to_vec()
        };
        let inizio = Instant::now();
        let e = esegui_a_righe(&lungo, &|| inizio.elapsed() > Duration::from_millis(300), &mut |_| {}).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        assert!(inizio.elapsed() < Duration::from_secs(15));
        assert_eq!(esegui_a_righe(&["organizer-che-non-esiste-7f3a".to_string()], &|| false, &mut |_| {}).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn decodifica_utf8_e_non() {
        assert_eq!(decodifica("città".as_bytes()), "città");
        assert!(!decodifica(&[b'a', 0xE8, b'b']).is_empty());
    }

    #[cfg(feature = "giochi")]
    #[test]
    fn fra_i_programmi_aperti_c_e_questo() {
        let mio = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let v = aperti();
        assert!(v.iter().any(|p| std::fs::canonicalize(p).is_ok_and(|p| p == mio)), "{} programmi", v.len());
    }

    #[cfg(all(not(windows), feature = "giochi"))]
    #[test]
    fn un_gioco_di_windows_aperto_con_wine() {
        assert_eq!(di_windows(r"Z:\home\x\Un gioco\G.EXE"), Some("/home/x/Un gioco/G.EXE".into()));
        assert_eq!(di_windows("/home/x/g.exe"), Some("/home/x/g.exe".into()));
        assert_eq!(di_windows(r"C:\Giochi\G.exe"), Some("c:/giochi/g.exe".into()));
        for x in ["/home/x/g.txt", "g.exe", ""] {
            assert_eq!(di_windows(x), None, "{x}");
        }
    }
}
