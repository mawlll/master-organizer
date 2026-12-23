// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'avvio (il `if __name__ == "__main__"` di organizer_file.pyw):
//! - sul Mac il Finder puo' aggiungere `-psn_0_123`: non e' una riga di comando, si scarta;
//! - `apri <cartella>` (dal menu delle cartelle di Esplora risorse): finestra gia' su quella cartella;
//! - [`GIA_CHIESTO`] davanti: la copia che prende il posto di un'altra, coi permessi gia' decisi;
//! - altri argomenti: riga di comando, senza finestra (su Windows agganciata alla console di chi
//!   l'ha lanciata);
//! - niente argomenti: la finestra.

pub mod grafica;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use organizer_core::{admin, ambiente, lingua};

/// Primo argomento della copia fatta partire dal programma stesso: i permessi di amministratore sono
/// gia' stati chiesti (dati o negati), non si chiedono un'altra volta.
pub const GIA_CHIESTO: &str = "--gia-chiesto";

/// In questa copia i permessi di amministratore sono gia' stati chiesti.
static CHIESTO: AtomicBool = AtomicBool::new(false);

/// I permessi di amministratore si possono chiedere? Una volta sola per copia: `true` la prima.
pub fn da_chiedere() -> bool {
    !CHIESTO.swap(true, Ordering::SeqCst)
}

/// In questa copia sono gia' stati chiesti?
pub fn chiesto() -> bool {
    CHIESTO.load(Ordering::SeqCst)
}

/// Cosa fare all'avvio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Avvio {
    /// La finestra; `cartella` = aperta da «Apri con Organizer».
    Finestra { cartella: Option<PathBuf> },
    /// La riga di comando con questi argomenti (senza il nome del programma).
    RigaDiComando(Vec<OsString>),
    /// Partito da solo all'accensione del computer (`--sistema`): finestra nascosta, se ci sono
    /// automazioni accese; altrimenti se ne va subito.
    Sistema,
    /// La finestrella sul desktop con le misure del computer (`--widget`), o il widget piccolo
    /// con quel numero (`--widget <numero>`).
    Widget(Option<u32>),
}

/// Decide cosa fare dagli argomenti (senza il nome del programma). `mac` = gira sul Mac.
pub fn analizza(argomenti: Vec<OsString>, mac: bool) -> Avvio {
    let argomenti: Vec<OsString> = if mac {
        // il Finder puo' aggiungere -psn_0_123: non e' una riga di comando
        argomenti.into_iter().filter(|a| !a.to_string_lossy().starts_with("-psn_")).collect()
    } else {
        argomenti
    };
    match argomenti.split_first() {
        None => Avvio::Finestra { cartella: None },
        Some((primo, resto)) if primo == OsStr::new(crate::widget::ARGOMENTO) => {
            Avvio::Widget(resto.first().and_then(|n| n.to_str()?.parse().ok()))
        }
        // dal menu delle cartelle: finestra gia' su quella cartella
        Some((primo, _)) if primo == OsStr::new(organizer_core::avvio_sistema::ARGOMENTO) => Avvio::Sistema,
        Some((primo, resto)) if primo == OsStr::new("apri") => {
            Avvio::Finestra { cartella: cartella_da_argomenti(resto) }
        }
        Some(_) => Avvio::RigaDiComando(argomenti),
    }
}

/// La cartella passata da Esplora risorse dopo «apri», o `None` se non e' una cartella
/// (`menu_esplora.cartella_da_argomenti` di Python). Sulla radice di un disco «"%V"» arriva come
/// `C:"`: la barra finale si e' mangiata la virgoletta. `C:` da solo sarebbe la cartella corrente
/// di quel disco, non la radice.
pub fn cartella_da_argomenti(argomenti: &[OsString]) -> Option<PathBuf> {
    let mut unito = OsString::new();
    for (i, a) in argomenti.iter().enumerate() {
        if i > 0 {
            unito.push(" ");
        }
        unito.push(a);
    }
    let Some(testo) = unito.to_str() else {
        // un nome che non e' Unicode valido non si ritocca: vale solo se e' gia' una cartella
        let p = PathBuf::from(unito);
        return p.is_dir().then_some(p);
    };
    let mut c = testo.trim().trim_matches('"').trim().to_string();
    let caratteri: Vec<char> = c.chars().collect();
    if let [disco, ':'] = caratteri.as_slice()
        && disco.is_alphabetic()
    {
        c.push('\\');
    }
    let p = PathBuf::from(&c);
    (!c.is_empty() && p.is_dir()).then_some(p)
}

/// L'avvio vero: lingua, poi finestra o riga di comando.
pub fn principale() -> ExitCode {
    // la versione portatile tiene tutto nella cartella «data» accanto all'exe; PRIMA della lingua,
    // che si legge dalle impostazioni
    if cfg!(feature = "portatile")
        && let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && !ambiente::usa_cartella_portatile(&dir.join("data"))
    {
        eprintln!("Master Organizer: la cartella accanto al programma non si scrive, uso quella dell'utente");
    }
    lingua::imposta(None);
    let mut argomenti: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(codice) = passa_volume(&argomenti) {
        // il codice e' un numero intero di Windows: ExitCode ne terrebbe solo un byte
        std::process::exit(codice);
    }
    togli_gia_chiesto(&mut argomenti);
    match analizza(argomenti, ambiente::mac()) {
        Avvio::RigaDiComando(argomenti) => {
            if ambiente::windows() {
                console_windows();
            }
            let codice = riga_di_comando(argomenti);
            ExitCode::from(u8::try_from(codice.clamp(0, 255)).unwrap_or(1))
        }
        Avvio::Finestra { cartella } => {
            // uno spostamento di programma interrotto (corrente andata via) si sistema subito:
            // non e' una ricerca, si legge solo il registro di Organizer
            std::thread::spawn(|| {
                let _ = organizer_core::sposta_programmi::ripara();
            });
            porta_la_scelta();
            if crate::widget::gia_aperto(cartella.as_deref(), true) {
                return ExitCode::SUCCESS;
            }
            if passa_ad_admin(cartella.as_deref()) {
                return ExitCode::SUCCESS;
            }
            organizer_core::avvio_sistema::rinfresca();
            crate::widget::riapri();
            grafica::apri(cartella, false)
        }
        Avvio::Sistema => {
            porta_la_scelta();
            if crate::widget::gia_aperto(None, false) {
                return ExitCode::SUCCESS;
            }
            // dopo aver preso il posto: un widget riaperto deve trovare il programma acceso
            crate::widget::riapri();
            grafica::apri(None, true)
        }
        Avvio::Widget(quale) => grafica::apri_widget(quale),
    }
}

fn togli_gia_chiesto(argomenti: &mut Vec<OsString>) {
    if argomenti.first().is_some_and(|a| a == OsStr::new(GIA_CHIESTO)) {
        argomenti.remove(0);
        CHIESTO.store(true, Ordering::SeqCst);
    }
}

/// Gli argomenti per la copia coi permessi di amministratore: la finestra, su quella cartella se c'e'.
pub fn argomenti_admin(cartella: Option<&Path>) -> Vec<String> {
    let mut a = vec![GIA_CHIESTO.to_string()];
    if let Some(c) = cartella.and_then(Path::to_str) {
        a.extend(["apri".to_string(), c.to_string()]);
    }
    a
}

/// La voce «esegui come amministratore» di una versione di prima ferma i lavori pianificati: si
/// sistema subito, anche se poi si apre la finestra di una copia gia' accesa.
fn porta_la_scelta() {
    // le prove vere (dati da un'altra parte) non toccano il registro
    if ambiente::windows()
        && ambiente::variabile_piena("ORGANIZER_DATI").is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        admin::porta_la_scelta(&exe);
    }
}

/// «Sempre come amministratore»: la finestra la apre una copia con quei permessi (Windows chiede la
/// conferma). `true` = questa non serve piu'. Negato il permesso, si apre senza.
/// Solo aprendo la finestra: lavori pianificati, riga di comando e avvio col computer restano coi
/// permessi normali.
fn passa_ad_admin(cartella: Option<&Path>) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if admin::e_admin() || !admin::voluto(&exe) || !da_chiedere() {
        return false;
    }
    crate::widget::lascia_il_posto();
    if admin::avvia_come_admin(&exe, &argomenti_admin(cartella)).is_ok() {
        return true;
    }
    // il posto torna a questa, a meno che intanto l'abbia preso un'altra copia: allora viene avanti lei
    crate::widget::gia_aperto(cartella, true)
}

/// La copia lanciata come amministratore da «Recupera file»: apre un disco in sola lettura, lo passa
/// alla finestra e finisce. Non fa altro, qualunque cosa ci sia negli argomenti.
#[cfg(feature = "cli")]
fn passa_volume(argomenti: &[OsString]) -> Option<i32> {
    use organizer_core::recupero::volume;
    let (primo, resto) = argomenti.split_first()?;
    if primo != OsStr::new(volume::ARGOMENTO) {
        return None;
    }
    Some(match resto {
        [lettera, pid] => volume::passa_volume(&lettera.to_string_lossy(), &pid.to_string_lossy()),
        _ => 5,
    })
}

#[cfg(not(feature = "cli"))]
fn passa_volume(_argomenti: &[OsString]) -> Option<i32> {
    None
}

/// La riga di comando del nucleo (`core.cli.main`): restituisce il codice di uscita.
#[cfg(feature = "cli")]
fn riga_di_comando(argomenti: Vec<OsString>) -> i32 {
    let argomenti: Vec<String> = argomenti.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    organizer_core::cli::main(&argomenti)
}

/// Senza il feature «cli» (nucleo non ancora completo) la riga di comando non c'e'.
#[cfg(not(feature = "cli"))]
fn riga_di_comando(_argomenti: Vec<OsString>) -> i32 {
    eprintln!("Master Organizer: questa compilazione non ha la riga di comando (feature «cli»).");
    2
}

/// L'exe e' «windowed»: per scrivere nel terminale che l'ha lanciato ci si aggancia ad esso.
/// Uscita gia' rediretta (`> file`, `| pipe`): resta quella, solo i flussi mancanti vanno alla
/// console. Lanciato da Esplora risorse (nessuna console): non succede niente.
pub fn console_windows() {
    #[cfg(windows)]
    console::aggancia();
}

#[cfg(windows)]
mod console {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };

    fn manca(h: HANDLE) -> bool {
        h.is_null() || h == INVALID_HANDLE_VALUE
    }

    fn maniglia(quale: STD_HANDLE) -> HANDLE {
        // SAFETY: GetStdHandle legge soltanto una maniglia del processo.
        unsafe { GetStdHandle(quale) }
    }

    pub(super) fn aggancia() {
        let flussi = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
        if !flussi.iter().any(|q| manca(maniglia(*q))) {
            return;
        }
        // SAFETY: nessun puntatore; fallisce (0) se chi ci ha lanciato non ha una console.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            return;
        }
        let nome: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        for quale in flussi {
            if !manca(maniglia(quale)) {
                continue; // rediretto: resta quello
            }
            // SAFETY: `nome` e' una stringa larga terminata da zero, valida per tutta la chiamata;
            // niente attributi di sicurezza ne' modello.
            let console = unsafe {
                CreateFileW(
                    nome.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if !manca(console) {
                // SAFETY: `console` e' una maniglia valida appena aperta; resta aperta per tutto il processo.
                unsafe { SetStdHandle(quale, console) };
            }
        }
    }
}

#[cfg(test)]
#[path = "../prove/avvio.rs"]
mod prove;
