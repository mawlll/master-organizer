// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I dischi da cui si puo' recuperare e come si aprono: sempre in sola lettura.
//!
//! Windows lascia leggere un volume intero solo all'amministratore. Per non far girare da
//! amministratore tutto il programma (che smonta dati scritti da altri) se ne lancia un'altra copia
//! con un compito solo: aprire il volume in lettura, passare quell'apertura a chi l'ha chiesta e
//! finire. Quello che arriva qui sa leggere quel volume e nient'altro, fino a quando non si chiude.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::ntfs::{Sorgente, Volume};
use crate::smart::eventi;
#[cfg(not(windows))]
use crate::lingua::t;
use crate::lingua::tf;
use crate::{Errore, Esito};

/// Argomento nascosto del programma: `--apri-volume <lettera> <processo>`.
pub const ARGOMENTO: &str = "--apri-volume";

/// I volumi si leggono solo a settori interi; 4096 va bene per tutti i dischi.
const SETTORE: u64 = 4096;

/// Un disco (o la sua immagine) letto a blocchi allineati. Se si dichiara non pronto non lo si
/// interroga piu': insistere su un disco che cede lo finisce.
struct Grezzo {
    file: File,
    /// il nome di adesso del disco, per la sezione Salute
    dove: Option<String>,
    perso: AtomicBool,
}

impl Grezzo {
    fn nuovo(file: File, dove: Option<String>) -> Self {
        Grezzo { file, dove, perso: AtomicBool::new(false) }
    }

    fn con_giudizio<T>(&self, leggi: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        if self.perso.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let esito = leggi();
        if let Err(e) = &esito
            && let Some(genere) = eventi::classe(e)
        {
            // una volta sola per gli errori di lettura: un settore rovinato se ne porta dietro molti
            let primo = if genere == eventi::Genere::NonPronto {
                !self.perso.swap(true, Ordering::Relaxed)
            } else {
                true
            };
            if primo && let Some(dove) = &self.dove {
                eventi::annota(dove, genere);
            }
        }
        esito
    }
}

impl Grezzo {
    /// Legge fin dove il disco arriva; dice quanti byte ha letto.
    fn quanto(&self, mut da: u64, buf: &mut [u8]) -> io::Result<usize> {
        let mut fatti = 0;
        while let Some(resto) = buf.get_mut(fatti..).filter(|r| !r.is_empty()) {
            #[cfg(windows)]
            let n = std::os::windows::fs::FileExt::seek_read(&self.file, resto, da)?;
            #[cfg(unix)]
            let n = std::os::unix::fs::FileExt::read_at(&self.file, resto, da)?;
            if n == 0 {
                break;
            }
            da += n as u64;
            fatti += n;
        }
        Ok(fatti)
    }

    fn esatto(&self, da: u64, buf: &mut [u8]) -> io::Result<()> {
        if self.quanto(da, buf)? == buf.len() { Ok(()) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
    }
}

impl Sorgente for Grezzo {
    fn leggi(&self, da: u64, buf: &mut [u8]) -> io::Result<()> {
        self.con_giudizio(|| self.a_settori(da, buf))
    }

    fn non_pronto(&self) -> bool {
        self.perso.load(Ordering::Relaxed)
    }
}

impl Grezzo {
    fn a_settori(&self, da: u64, buf: &mut [u8]) -> io::Result<()> {
        if da.is_multiple_of(SETTORE) && (buf.len() as u64).is_multiple_of(SETTORE) {
            return self.esatto(da, buf);
        }
        let inizio = da - da % SETTORE;
        let fine = da.checked_add(buf.len() as u64).ok_or(io::ErrorKind::UnexpectedEof)?.checked_next_multiple_of(SETTORE).ok_or(io::ErrorKind::UnexpectedEof)?;
        let mut b = vec![0u8; usize::try_from(fine - inizio).map_err(|_| io::ErrorKind::OutOfMemory)?];
        // l'ultimo settore puo' finire prima del multiplo di 4096: basta che ci sia quello che serve
        let letti = self.quanto(inizio, &mut b)?;
        let da = (da - inizio) as usize;
        if letti < da + buf.len() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.copy_from_slice(b.get(da..da + buf.len()).ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// Un disco fra cui scegliere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unita {
    pub lettera: char,
    pub nome: String,
    pub byte: u64,
    /// Un SSD svuota da solo i file cancellati (TRIM). `None` = non si sa.
    pub ssd: Option<bool>,
}

/// I dischi NTFS, FAT32 ed exFAT di questo computer.
pub fn unita() -> Vec<Unita> {
    if let Some(finte) = crate::innesto!("recupero.unita", Vec<Unita>) {
        return finte;
    }
    #[cfg(windows)]
    {
        sistema::unita()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Apre un disco di Windows; se serve chiede il permesso di amministratore (una finestra del sistema).
pub fn apri(lettera: char) -> Esito<Volume> {
    if let Some(finto) = crate::innesto!("recupero.apri", Volume) {
        return Ok(finto);
    }
    if !lettera.is_ascii_alphabetic() {
        return Err(Errore::valore(tf("disco non valido: {0}", &[&lettera])));
    }
    #[cfg(windows)]
    {
        let f = match sistema::apri_volume(lettera) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => sistema::con_permesso(lettera)?,
            altro => altro?,
        };
        Volume::apri(Arc::new(Grezzo::nuovo(f, eventi::bersaglio_di_lettera(lettera))))
    }
    #[cfg(not(windows))]
    {
        Err(Errore::valore(t("qui si apre solo l'immagine di un disco")))
    }
}

/// Apre l'immagine di un volume NTFS, FAT32 o exFAT (o, su Linux, il suo dispositivo).
pub fn apri_immagine(p: &Path) -> Esito<Volume> {
    let f = File::open(p).map_err(|e| crate::base::con_percorso(e, p))?;
    Volume::apri(Arc::new(Grezzo::nuovo(f, None)))
}

/// `C:` (o `C`) e' quel disco; tutto il resto e' il file con l'immagine di un disco.
pub fn apri_scelto(scelto: &str) -> Esito<(Option<char>, Volume)> {
    if let Some(l) = lettera_di(scelto) {
        return Ok((Some(l), apri(l)?));
    }
    // `\\.\PhysicalDrive0` e simili non sono file: non si aprono da qui, e non sfuggono al divieto
    let p = Path::new(scelto);
    if (scelto.starts_with(r"\\.\") || scelto.starts_with(r"\\?\")) && !p.is_file() {
        return Err(Errore::valore(tf("disco non valido: {0}", &[&scelto])));
    }
    Ok((None, apri_immagine(p)?))
}

/// La lettera, se `scelto` dice un disco: `C:`, `C`, `C:\`, `\\.\C:`, `\\?\C:`.
pub fn lettera_di(scelto: &str) -> Option<char> {
    let corto = scelto.trim().trim_end_matches(['\\', '/']);
    let corto = corto.strip_prefix(r"\\.\").or_else(|| corto.strip_prefix(r"\\?\")).unwrap_or(corto);
    let mut c = corto.trim_end_matches(':').chars();
    match (c.next(), c.next()) {
        (Some(l), None) if l.is_ascii_alphabetic() => Some(l.to_ascii_uppercase()),
        _ => None,
    }
}

/// Salvare sul disco da cui si recupera riscrive proprio i file che si cercano: mai. Se non si
/// riesce a sapere su che disco sta la destinazione, e' come se fosse lo stesso.
pub fn destinazione_vietata(lettera: char, dest: &Path) -> bool {
    if let Some(finto) = crate::innesto!("recupero.vietata", bool) {
        return finto;
    }
    let Some(esiste) = dest.ancestors().find(|p| p.exists()) else { return true };
    let radice = format!("{lettera}:\\");
    match (crate::sicuro::numero_disco(Path::new(&radice), true), crate::sicuro::numero_disco(esiste, true)) {
        (Ok(a), Ok(b)) => a == b,
        _ => true,
    }
}

/// Il compito della copia lanciata come amministratore: apre il volume in lettura e lo passa al
/// processo `pid`, che deve essere questo stesso programma. Restituisce il codice d'uscita:
/// il numero dell'apertura (sempre multiplo di 4) oppure un numero dispari se qualcosa non va.
pub fn passa_volume(lettera: &str, pid: &str) -> i32 {
    #[cfg(windows)]
    {
        let mut l = lettera.chars();
        match (l.next().filter(char::is_ascii_alphabetic), l.next(), pid.parse()) {
            (Some(l), None, Ok(pid)) => sistema::passa(l, pid).unwrap_or(3),
            _ => 5,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (lettera, pid);
        5
    }
}

#[cfg(windows)]
mod sistema {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, GENERIC_READ, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_TYPE_DISK, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileType, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};

    use super::{ARGOMENTO, Unita};
    use crate::lingua::t;
    use crate::{Errore, Esito};

    fn largo(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn apri_volume(lettera: char) -> io::Result<File> {
        // solo GENERIC_READ: con questa apertura Windows rifiuta ogni scrittura
        OpenOptions::new().access_mode(GENERIC_READ).share_mode(7).open(format!(r"\\.\{lettera}:"))
    }

    /// Lancia una copia di questo programma come amministratore e riceve da lei il volume aperto.
    pub fn con_permesso(lettera: char) -> Esito<File> {
        let exe = std::env::current_exe()?;
        let (verbo, file) = (largo("runas".as_ref()), largo(exe.as_os_str()));
        let argomenti = largo(format!("{ARGOMENTO} {lettera} {}", std::process::id()).as_ref());
        // SAFETY: struttura di soli numeri e puntatori: tutta a zero e' valida
        let mut i: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        i.lpVerb = verbo.as_ptr();
        i.lpFile = file.as_ptr();
        i.lpParameters = argomenti.as_ptr();
        // SAFETY: le tre stringhe finiscono con zero e vivono fino alla fine della funzione
        let ok = unsafe { ShellExecuteExW(&mut i) };
        if ok == 0 || i.hProcess.is_null() {
            return Err(Errore::valore(t("permesso di amministratore non dato")));
        }
        // SAFETY: hProcess e' nostro (SEE_MASK_NOCLOSEPROCESS): da qui lo chiude OwnedHandle
        let processo = unsafe { OwnedHandle::from_raw_handle(i.hProcess) };
        let mut codice = 0u32;
        // SAFETY: processo valido; `codice` e' scrivibile
        let finito = unsafe {
            WaitForSingleObject(processo.as_raw_handle(), 60_000) == WAIT_OBJECT_0
                && GetExitCodeProcess(processo.as_raw_handle(), &mut codice) != 0
        };
        let no = || Errore::esecuzione(t("il disco non si lascia aprire"));
        // un codice che non puo' essere un'apertura: la copia non ce l'ha fatta
        if !finito || codice == 0 || !codice.is_multiple_of(4) || codice > 0x00ff_ffff {
            return Err(no());
        }
        let mano = codice as usize as HANDLE;
        // SAFETY: si chiede solo il tipo; un numero sbagliato da' «sconosciuto»
        if unsafe { GetFileType(mano) } != FILE_TYPE_DISK {
            return Err(no());
        }
        // SAFETY: l'apertura e' stata creata in questo processo per noi: da qui la chiude File
        Ok(unsafe { File::from_raw_handle(mano) })
    }

    /// Il programma del processo `p`.
    fn programma(p: HANDLE) -> Option<PathBuf> {
        let mut b = vec![0u16; 32_768];
        let mut n = b.len() as u32;
        // SAFETY: il blocco ha la lunghezza dichiarata in `n`
        let ok = unsafe { QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n) };
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(b.get(..n as usize).unwrap_or_default())))
    }

    pub fn passa(lettera: char, pid: u32) -> Option<i32> {
        // SAFETY: si apre un processo per numero; il risultato si controlla
        let p = unsafe { OpenProcess(PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if p.is_null() {
            return None;
        }
        // SAFETY: processo appena aperto da noi: lo chiude OwnedHandle
        let p = unsafe { OwnedHandle::from_raw_handle(p) };
        // il volume si consegna solo a un'altra copia di questo stesso programma
        let suo = std::fs::canonicalize(programma(p.as_raw_handle())?).ok()?;
        if suo != std::fs::canonicalize(std::env::current_exe().ok()?).ok()? {
            return None;
        }
        let f = apri_volume(lettera).ok()?;
        let mut mano: HANDLE = std::ptr::null_mut();
        // SAFETY: i due processi e l'apertura sono validi; `mano` e' scrivibile. Stesso accesso di
        // `f`: sola lettura.
        let ok = unsafe {
            DuplicateHandle(GetCurrentProcess(), f.as_raw_handle(), p.as_raw_handle(), &mut mano, 0, 0, DUPLICATE_SAME_ACCESS)
        };
        (ok != 0).then_some(mano as usize).and_then(|m| i32::try_from(m).ok())
    }

    pub fn unita() -> Vec<Unita> {
        // SAFETY: nessun argomento
        let presenti = unsafe { GetLogicalDrives() };
        (0..26u8).filter(|i| presenti >> i & 1 != 0).filter_map(|i| una(char::from(b'A' + i))).collect()
    }

    fn una(lettera: char) -> Option<Unita> {
        let radice = largo(format!("{lettera}:\\").as_ref());
        // SAFETY: stringa terminata da zero. 2 = rimovibile, 3 = fisso
        if !matches!(unsafe { GetDriveTypeW(radice.as_ptr()) }, 2 | 3) {
            return None;
        }
        let (mut nome, mut formato) = ([0u16; 261], [0u16; 261]);
        let nullo = std::ptr::null_mut();
        // SAFETY: i due blocchi hanno la lunghezza dichiarata; i puntatori nulli sono ammessi
        let ok = unsafe { GetVolumeInformationW(radice.as_ptr(), nome.as_mut_ptr(), 261, nullo, nullo, nullo, formato.as_mut_ptr(), 261) };
        let testo = |b: &[u16]| String::from_utf16_lossy(b.split(|c| *c == 0).next().unwrap_or_default());
        if ok == 0 || !matches!(testo(&formato).as_str(), "NTFS" | "FAT32" | "exFAT") {
            return None;
        }
        let mut byte = 0u64;
        // SAFETY: stringa terminata da zero; `byte` e' scrivibile, gli altri nulli sono ammessi
        unsafe { GetDiskFreeSpaceExW(radice.as_ptr(), std::ptr::null_mut(), &mut byte, std::ptr::null_mut()) };
        Some(Unita { lettera, nome: testo(&nome), byte, ssd: ssd(lettera) })
    }

    /// Il disco non ha testine da spostare (`StorageDeviceSeekPenaltyProperty`).
    fn ssd(lettera: char) -> Option<bool> {
        // accesso 0: si fanno solo domande, senza permessi
        let f = OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\{lettera}:")).ok()?;
        let domanda = [7u32, 0, 0];
        let mut risposta = [0u8; 12];
        let mut scritti = 0u32;
        // SAFETY: handle valido; i due blocchi hanno la lunghezza dichiarata; chiamata sincrona
        let ok = unsafe {
            DeviceIoControl(
                f.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                domanda.as_ptr().cast(),
                12,
                risposta.as_mut_ptr().cast(),
                12,
                &mut scritti,
                std::ptr::null_mut(),
            )
        };
        (ok != 0 && scritti >= 9).then_some(risposta[8] == 0)
    }
}

#[cfg(all(test, windows))]
mod prove_non_pronto {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn dopo_non_pronto_il_disco_non_si_tocca_piu() {
        let p = Prova::nuova();
        p.file("immagine", "x");
        let g = Grezzo::nuovo(File::open(p.d.join("immagine")).unwrap(), None);
        // un settore rovinato non ferma niente
        assert!(g.con_giudizio(|| Err::<(), _>(io::Error::from_raw_os_error(23))).is_err());
        assert!(!g.non_pronto() && g.con_giudizio(|| Ok(1)).is_ok());
        assert!(g.con_giudizio(|| Err::<(), _>(io::Error::from_raw_os_error(21))).is_err());
        let mut chiesto = false;
        let dopo = g.con_giudizio(|| {
            chiesto = true;
            Ok(())
        });
        assert!(g.non_pronto() && dopo.is_err() && !chiesto);
    }
}
