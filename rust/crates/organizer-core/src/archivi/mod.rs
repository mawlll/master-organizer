// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Archivi in blocco: estrae ogni archivio in una cartella col suo nome, oppure chiude ogni
//! cartella in uno zip. zip e tar con librerie in Rust; 7z e rar con 7-Zip, se installato.
//!
//! Un archivio è un file scritto da altri, quindi:
//! - prima si controlla (integrità, nomi, peso dichiarato), poi si estrae;
//! - nessun file esce dalla cartella di destinazione (percorsi assoluti, «..», collegamenti:
//!   rifiutati o saltati);
//! - il peso estratto ha un tetto: lo spazio libero del disco e quello che l'archivio dichiara;
//! - si estrae in una cartella provvisoria, che prende il nome vero solo a lavoro finito;
//! - l'originale va nel Cestino solo se richiesto e solo se tutto è riuscito.
//!
//! «Archivio rifiutato» (rovinato, con password, pericoloso, troppo grande) = `Errore::Valore`.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::base::{Avanzamento, Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::processo;
use crate::sicuro::{self, cammina, tutti};

#[cfg(test)]
mod prove;

pub const ZIP: &[&str] = &[".zip", ".cbz"];
pub const TAR: &[&str] = &[".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tar.xz", ".txz"];
pub const SETTE: &[&str] = &[".7z", ".rar", ".cbr"];
const BLOCCO: u64 = 1024 * 1024;
/// Spazio che resta libero sul disco dopo l'estrazione.
const MARGINE: u64 = 200 * 1024 * 1024;

/// Che archivio è.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Zip,
    Tar,
    Sette,
}

impl Tipo {
    /// Il nome di Python: "zip", "tar", "7z".
    pub fn nome(self) -> &'static str {
        match self {
            Tipo::Zip => "zip",
            Tipo::Tar => "tar",
            Tipo::Sette => "7z",
        }
    }
}

/// Quello che l'archivio dichiara: tipo, file dentro, byte una volta estratto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub tipo: Tipo,
    pub file: usize,
    pub byte: u64,
}

/// Estrarre gli archivi o comprimere le cartelle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Estrai,
    Comprimi,
}

/// Esito di `esegui`: (origine, risultato, file) dei riusciti, errori, quanti originali cestinati.
#[derive(Debug, Default)]
pub struct Esiti {
    pub fatti: Vec<(PathBuf, PathBuf, usize)>,
    pub errori: Vec<String>,
    pub cestinati: usize,
}

pub(crate) fn rifiutato(messaggio: String) -> Errore {
    Errore::Valore(messaggio)
}

/// Il comando per installare 7-Zip nel modo del sistema in uso (winget, Homebrew, apt, pacman).
pub fn come_installare_sette_zip() -> String {
    processo::comando_installa("7zip.7zip", "sevenzip", "p7zip-full", "p7zip", "7zip")
}

/// Percorso di 7-Zip (7z, 7zz, 7za) se c'è.
pub fn sette_zip() -> Option<PathBuf> {
    for nome in ["7z", "7zz", "7za"] {
        if let Some(p) = processo::trova_o_sistema(nome) {
            return Some(p);
        }
    }
    if crate::ambiente::windows() {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = crate::ambiente::variabile_piena(var) {
                let p = Path::new(&base).join("7-Zip").join("7z.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// UnRAR (o Rar di WinRAR) se c'è: apre i rar quando manca 7-Zip.
pub fn unrar() -> Option<PathBuf> {
    for nome in ["unrar", "rar"] {
        if let Some(p) = processo::trova_o_sistema(nome) {
            return Some(p);
        }
    }
    if crate::ambiente::windows() {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = crate::ambiente::variabile_piena(var) {
                // UnRAR.exe e Rar.exe sono i programmi a riga di comando; WinRAR.exe e' la finestra
                for exe in ["UnRAR.exe", "Rar.exe"] {
                    let p = Path::new(&base).join("WinRAR").join(exe);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Il programma per un rar quando 7-Zip manca; 7-Zip resta il primo (apre anche i 7z).
fn con_unrar(p: &Path) -> Option<PathBuf> {
    let n = nome_minuscolo(p);
    if !(n.ends_with(".rar") || n.ends_with(".cbr")) || sette_zip().is_some() {
        return None;
    }
    unrar()
}

/// Gli argomenti di UnRAR per l'elenco tecnico: niente commento (`-c-`), niente intestazione del
/// copyright (`-idc`), uscita in UTF-8 (`-scfr`, altrimenti sulla console di Windows i nomi accentati
/// escono nella codifica OEM), mai la domanda della password (`-p-`).
const UNRAR_ELENCO: [&str; 5] = ["lt", "-c-", "-idc", "-scfr", "-p-"];

/// (nome, peso, cartella) dall'elenco tecnico di UnRAR (`unrar lt`). Le etichette («Name», «Nome»...)
/// sono tradotte nella lingua di WinRAR, quindi conta la posizione: un blocco per voce, separato da
/// righe vuote; prima riga il nome, terza il peso in cifre (assente o non numerica: una cartella).
/// Il primo blocco e' l'intestazione dell'archivio (il suo valore e' il percorso dato).
pub(crate) fn voci_unrar(out: &str, percorso: &str) -> Vec<(String, u64, bool)> {
    let valore = |riga: &str| riga.split_once(": ").map(|(_, v)| v.trim_end().to_string()).unwrap_or_default();
    let mut blocchi: Vec<Vec<&str>> = Vec::new();
    let mut corrente: Vec<&str> = Vec::new();
    for riga in out.lines() {
        if riga.trim().is_empty() {
            if !corrente.is_empty() {
                blocchi.push(std::mem::take(&mut corrente));
            }
        } else {
            corrente.push(riga);
        }
    }
    if !corrente.is_empty() {
        blocchi.push(corrente);
    }
    let inizio = blocchi.iter().position(|b| valore(b[0]) == percorso).map_or(1, |i| i + 1);
    blocchi
        .iter()
        .skip(inizio)
        .map(|b| {
            let peso = b.get(2).map(|r| valore(r)).filter(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()));
            match peso {
                Some(v) => (valore(b[0]), v.parse().unwrap_or(u64::MAX), false),
                None => (valore(b[0]), 0, true),
            }
        })
        .collect()
}

fn nome_minuscolo(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Zip, tar, 7z, oppure None se non è un archivio che conosciamo.
pub fn tipo(p: &Path) -> Option<Tipo> {
    let n = nome_minuscolo(p);
    if ZIP.iter().any(|e| n.ends_with(e)) {
        Some(Tipo::Zip)
    } else if TAR.iter().any(|e| n.ends_with(e)) {
        Some(Tipo::Tar)
    } else if SETTE.iter().any(|e| n.ends_with(e)) {
        Some(Tipo::Sette)
    } else {
        None
    }
}

/// Il nome dell'archivio senza estensione: «foto.tar.gz» = «foto».
pub fn nome_cartella(p: &Path) -> String {
    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let minuscolo = n.to_lowercase();
    let mut tutte: Vec<&str> = ZIP.iter().chain(TAR).chain(SETTE).copied().collect();
    tutte.sort_by_key(|e| std::cmp::Reverse(e.chars().count()));
    for e in tutte {
        if minuscolo.ends_with(e) {
            // le estensioni sono ASCII: stesso numero di caratteri in maiuscolo e minuscolo
            let quanti = n.chars().count() - e.chars().count();
            let resto: String = n.chars().take(quanti).collect();
            return if resto.is_empty() { n } else { resto };
        }
    }
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Gli archivi della cartella, in ordine.
pub fn trova(cartella: &Path, sottocartelle: bool) -> Vec<PathBuf> {
    // solo cloud: per controllarlo o estrarlo va letto, e leggerlo lo scarica: fuori, contato
    let mut v: Vec<PathBuf> =
        tutti(cartella, sottocartelle, None).filter(|p| tipo(p).is_some() && !crate::nuvola::da_saltare(p)).collect();
    crate::base::ordina_percorsi(&mut v);
    v
}

/// Le parti di un percorso dentro l'archivio; rifiuta se porta fuori dalla destinazione o se il
/// sistema non accetta il nome.
pub(crate) fn parti(nome: &str) -> Esito<Vec<String>> {
    let pulito = nome.replace('\\', "/");
    let non_ammesso = || rifiutato(tf("percorso non ammesso nell'archivio: {0!r}", &[&nome]));
    let secondo = pulito.chars().nth(1);
    if pulito.trim_matches('/').is_empty() || pulito.starts_with('/') || secondo == Some(':') {
        return Err(non_ammesso());
    }
    let parti: Vec<String> = pulito.split('/').filter(|x| !x.is_empty() && *x != ".").map(str::to_string).collect();
    for x in &parti {
        if x == ".." {
            return Err(rifiutato(tf("percorso che esce dalla cartella: {0!r}", &[&nome])));
        }
        let motivo = if crate::ambiente::windows() {
            sicuro::problema_nome(x)
        } else if x.contains('\0') {
            Some(t("carattere non ammesso"))
        } else {
            None
        };
        if let Some(m) = motivo {
            return Err(rifiutato(tf("nome non valido nell'archivio ({0}): {1!r}", &[&m, &nome])));
        }
    }
    if parti.is_empty() {
        return Err(non_ammesso());
    }
    Ok(parti)
}

/// Byte liberi sul disco di `p` per l'utente.
pub fn spazio_libero(p: &Path) -> io::Result<u64> {
    if let Some(finto) = crate::innesto!("archivi.spazio_libero", u64) {
        return Ok(finto);
    }
    libero_vero(p)
}

#[cfg(windows)]
fn libero_vero(p: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let largo: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut libero: u64 = 0;
    // SAFETY: stringa terminata da zero; i due puntatori nulli sono ammessi dall'API
    let ok = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut libero, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(libero) }
}

#[cfg(unix)]
fn libero_vero(p: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: statvfs scrive solo nella struttura che gli passiamo
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    #[allow(clippy::unnecessary_cast)] // i tipi cambiano da un sistema all'altro
    Ok((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
}

/// Byte che l'estrazione può scrivere: quanto dichiara l'archivio, se il disco li regge.
pub(crate) fn tetto(dichiarato: u64, cartella: &Path) -> Esito<u64> {
    let libero = spazio_libero(cartella)?;
    if dichiarato.saturating_add(MARGINE) > libero {
        let (s, l) = ((dichiarato / BLOCCO).to_string(), (libero / BLOCCO).to_string());
        return Err(rifiutato(tf("non c'e' spazio: servono {0} MB, liberi {1} MB", &[&s, &l])));
    }
    Ok(dichiarato)
}

fn sette(argomenti: &[&str], attesa: Option<Duration>) -> Esito<processo::Uscita> {
    let Some(exe) = sette_zip() else {
        return Err(rifiutato(tf("serve 7-Zip ({0})", &[&come_installare_sette_zip()])));
    };
    lancia(&exe, argomenti, attesa)
}

/// Lancia 7-Zip o UnRAR con l'ingresso chiuso e un tetto di tempo facoltativo.
fn lancia(exe: &Path, argomenti: &[&str], attesa: Option<Duration>) -> Esito<processo::Uscita> {
    let mut comando = vec![exe.to_string_lossy().into_owned()];
    comando.extend(argomenti.iter().map(|a| a.to_string()));
    // ingresso chiuso: un archivio con password non resta ad aspettare la tastiera
    let opzioni = processo::Opzioni { attesa, ..Default::default() };
    processo::esegui_con(&comando, &opzioni).map_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            rifiutato(tf("rovinato o non leggibile: {0}", &[&e]))
        } else {
            Errore::Io(e)
        }
    })
}

/// (nome, peso, cartella) delle voci di un archivio letto da 7-Zip.
fn elenco_sette(p: &Path) -> Esito<Vec<(String, u64, bool)>> {
    let percorso = p.to_string_lossy();
    let r = sette(&["l", "-slt", "-ba", "-sccUTF-8", "--", &percorso], Some(Duration::from_secs(600)))?;
    if !r.riuscito() {
        return Err(rifiutato(t("non si legge: rovinato o con password")));
    }
    let mut voci = Vec::new();
    let mut corrente: Option<(String, u64, bool)> = None;
    for riga in r.out.lines() {
        let (chiave, valore) = riga.split_once(" = ").unwrap_or((riga, ""));
        match chiave {
            "Path" => {
                voci.extend(corrente.take());
                corrente = Some((valore.to_string(), 0, false));
            }
            "Size" if !valore.is_empty() && valore.bytes().all(|b| b.is_ascii_digit()) => {
                if let Some(c) = corrente.as_mut() {
                    c.1 = valore.parse().unwrap_or(u64::MAX);
                }
            }
            "Folder" | "Attributes" if valore == "+" || valore.starts_with('D') => {
                if let Some(c) = corrente.as_mut() {
                    c.2 = true;
                }
            }
            _ => {}
        }
    }
    voci.extend(corrente);
    Ok(voci)
}

fn rovinato<E: std::fmt::Display>(e: E) -> Errore {
    rifiutato(tf("rovinato o non leggibile: {0}", &[&e]))
}

/// Errore della libreria zip: i guasti del disco restano tali, il resto è un archivio rovinato.
pub(crate) fn errore_zip(e: zip::result::ZipError) -> Errore {
    match e {
        zip::result::ZipError::Io(io) if !dati_rovinati(&io) => Errore::Io(io),
        altro => rovinato(altro),
    }
}

/// Errore di lettura che viene dai dati dell'archivio (CRC, compressione, fine anticipata), non
/// dal disco.
fn dati_rovinati(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput)
        || e.to_string().contains("Invalid checksum")
}

/// Apre un tar riconoscendo la compressione dal contenuto (come `tarfile.open`).
fn apri_tar(p: &Path) -> io::Result<tar::Archive<Box<dyn Read>>> {
    let mut f = File::open(p)?;
    let mut magia = [0u8; 6];
    let letti = f.read(&mut magia)?;
    f.seek(SeekFrom::Start(0))?;
    let f = BufReader::new(f);
    let lettore: Box<dyn Read> = if letti >= 2 && magia[..2] == [0x1f, 0x8b] {
        Box::new(flate2::read::MultiGzDecoder::new(f))
    } else if letti >= 3 && &magia[..3] == b"BZh" {
        Box::new(bzip2::read::MultiBzDecoder::new(f))
    } else if letti >= 6 && magia == [0xfd, b'7', b'z', b'X', b'Z', 0] {
        Box::new(lzma_rust2::XzReader::new(f, true))
    } else {
        Box::new(f)
    };
    Ok(tar::Archive::new(lettore))
}

fn nome_tar(e: &tar::Entry<'_, Box<dyn Read>>) -> String {
    String::from_utf8_lossy(&e.path_bytes()).into_owned()
}

fn regolare(e: &tar::Entry<'_, Box<dyn Read>>) -> bool {
    use tar::EntryType::{Continuous, GNUSparse, Regular};
    matches!(e.header().entry_type(), Regular | Continuous | GNUSparse)
}

/// Le voci (nome, peso) dell'archivio zip, cartelle escluse; con password = rifiutato.
fn voci_zip(z: &mut zip::ZipArchive<BufReader<File>>) -> Esito<Vec<(String, u64)>> {
    let mut voci = Vec::new();
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(errore_zip)?;
        if f.is_dir() {
            continue;
        }
        if f.encrypted() {
            return Err(rifiutato(t("archivio con password")));
        }
        voci.push((f.name().map_err(errore_zip)?.into_owned(), f.size()));
    }
    Ok(voci)
}

/// Tipo, file e byte dell'archivio; rifiutato se non si può estrarre. Non scrive niente.
pub fn controlla(p: &Path) -> Esito<Info> {
    // solo cloud: aprirlo lo scarica (anche 7-Zip lo leggerebbe tutto)
    crate::nuvola::permetti_lettura(p)?;
    match tipo(p) {
        Some(Tipo::Zip) => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(p)?)).map_err(errore_zip)?;
            let voci = voci_zip(&mut z)?;
            for (nome, _) in &voci {
                parti(nome)?;
            }
            // come testzip: legge tutto e controlla i CRC
            for i in 0..z.len() {
                let mut f = z.by_index(i).map_err(errore_zip)?;
                if f.is_dir() {
                    continue;
                }
                let nome = f.name().map(|n| n.into_owned()).unwrap_or_default();
                if let Err(e) = io::copy(&mut f, &mut io::sink()) {
                    if dati_rovinati(&e) {
                        return Err(rifiutato(tf("rovinato: {0}", &[&nome])));
                    }
                    return Err(Errore::Io(e));
                }
            }
            Ok(Info { tipo: Tipo::Zip, file: voci.len(), byte: voci.iter().map(|v| v.1).sum() })
        }
        Some(Tipo::Tar) => {
            let (mut n, mut peso) = (0usize, 0u64);
            let mut a = apri_tar(p)?;
            // il peso di ogni file: un collegamento fisico verra' estratto come copia
            let mut pesi: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
            for voce in a.entries().map_err(rovinato)? {
                let voce = voce.map_err(rovinato)?;
                let quanto = if regolare(&voce) {
                    let q = voce.size(); // nei file sparsi: la dimensione vera, non quella nell'archivio
                    pesi.insert(nome_tar(&voce), q);
                    q
                } else if voce.header().entry_type() == tar::EntryType::Link {
                    let Some(origine) = voce.link_name_bytes() else { continue };
                    pesi.get(String::from_utf8_lossy(&origine).as_ref()).copied().unwrap_or(0)
                } else {
                    continue;
                };
                parti(&nome_tar(&voce))?;
                n += 1;
                peso = peso.saturating_add(quanto);
            }
            Ok(Info { tipo: Tipo::Tar, file: n, byte: peso })
        }
        Some(Tipo::Sette) => {
            let percorso = p.to_string_lossy();
            // -p-: mai chiedere la password (con password = rifiutato, come con 7-Zip)
            let rar = con_unrar(p);
            let voci: Vec<_> = match &rar {
                Some(u) => {
                    let mut argomenti = UNRAR_ELENCO.to_vec();
                    argomenti.extend(["--", &percorso]);
                    let r = lancia(u, &argomenti, Some(Duration::from_secs(600)))?;
                    if !r.riuscito() {
                        return Err(rifiutato(t("non si legge: rovinato o con password")));
                    }
                    voci_unrar(&r.out, &percorso)
                }
                None => elenco_sette(p)?,
            };
            let voci: Vec<_> = voci.into_iter().filter(|v| !v.2).collect();
            for (nome, _, _) in &voci {
                parti(nome)?;
            }
            let provato = match &rar {
                Some(u) => lancia(u, &["t", "-y", "-p-", "--", &percorso], None)?,
                None => sette(&["t", "-y", "-bso0", "-bsp0", "--", &percorso], None)?,
            };
            if !provato.riuscito() {
                return Err(rifiutato(t("rovinato o con password")));
            }
            Ok(Info {
                tipo: Tipo::Sette,
                file: voci.len(),
                byte: voci.iter().map(|v| v.1).fold(0, u64::saturating_add),
            })
        }
        None => Err(rifiutato(t("non e' un archivio che so aprire"))),
    }
}

/// Copia un file dell'archivio; `resto` = byte ancora permessi (un archivio può mentire sul
/// peso: si conta quello che esce davvero). Mai sopra un file che c'è già.
pub(crate) fn scrivi(sorgente: &mut dyn Read, dest: &Path, resto: &mut u64, ferma: Option<&Ferma>) -> Esito<()> {
    if let Some(su) = dest.parent() {
        fs::create_dir_all(su)?;
    }
    let mut f = File::options().write(true).create_new(true).open(dest)?;
    let mut pezzo = vec![0u8; BLOCCO as usize];
    loop {
        if ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let letti = match sorgente.read(&mut pezzo) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if dati_rovinati(&e) => return Err(rovinato(e)),
            Err(e) => return Err(Errore::Io(e)),
        };
        match resto.checked_sub(letti as u64) {
            Some(r) => *resto = r,
            None => return Err(rifiutato(t("l'archivio contiene piu' dati di quanti ne dichiara"))),
        }
        f.write_all(&pezzo[..letti])?;
    }
    Ok(())
}

pub(crate) fn dentro(radice: &Path, parti: &[String]) -> Esito<PathBuf> {
    let mut dest = radice.to_path_buf();
    for x in parti {
        dest.push(x);
    }
    let ok = dest.starts_with(radice)
        && dest
            .strip_prefix(radice)
            .is_ok_and(|r| r.components().all(|c| matches!(c, std::path::Component::Normal(_))));
    if !ok {
        return Err(rifiutato(tf("percorso che esce dalla cartella: {0}", &[&parti.join("/")])));
    }
    Ok(dest)
}

/// Nome provvisorio, diverso a ogni chiamata.
pub(crate) fn provvisorio(cartella: &Path, coda: &str) -> PathBuf {
    crate::base::nome_provvisorio(cartella, coda)
}

/// Toglie una cartella provvisoria creata da noi (mai file dell'utente).
pub(crate) fn togli_albero(c: &Path) {
    if fs::remove_dir_all(c).is_ok() || !c.exists() {
        return;
    }
    // qualcosa in sola lettura: si rimette scrivibile e si riprova
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for passo in cammina(c, false, None) {
            let _ = fs::set_permissions(&passo.cartella, fs::Permissions::from_mode(0o700));
        }
    }
    for passo in cammina(c, false, None) {
        for f in &passo.file {
            let q = passo.cartella.join(f);
            if let Ok(m) = fs::metadata(&q) {
                let mut perm = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)] // file nostro, da cancellare
                perm.set_readonly(false);
                let _ = fs::set_permissions(&q, perm);
            }
        }
    }
    let _ = fs::remove_dir_all(c);
}

/// Toglie i file provvisori quando esce (anche per errore).
pub(crate) struct Pulisci<F: Fn(&Path)>(pub(crate) PathBuf, pub(crate) F);

impl<F: Fn(&Path)> Drop for Pulisci<F> {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.0).is_ok() {
            (self.1)(&self.0);
        }
    }
}

/// Dà al provvisorio il nome libero vero; riprova se nel frattempo qualcuno lo prende.
pub(crate) fn dai_nome(tmp: &Path, voluto: &Path) -> Esito<PathBuf> {
    for _ in 0..1000 {
        let finale = sicuro::nome_libero(voluto, None);
        match sicuro::rinomina_esclusiva(tmp, &finale) {
            Ok(()) => return Ok(finale),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Errore::Io(e)),
        }
    }
    Err(Errore::Io(io::Error::from(io::ErrorKind::AlreadyExists)))
}

/// Estrae `p` in una cartella nuova accanto, col suo nome («foto.zip» = «foto», poi
/// «foto (2)»). Ritorna (cartella, file estratti). Collegamenti e voci speciali: saltati.
pub fn estrai(p: &Path, ferma: Option<&Ferma>) -> Esito<(PathBuf, usize)> {
    let info = controlla(p)?;
    let cartella = p.parent().filter(|c| !c.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut resto = tetto(info.byte, cartella)?;
    let mut tmp = provvisorio(cartella, "");
    let mut prove = 0;
    while let Err(e) = fs::create_dir(&tmp) {
        prove += 1;
        if e.kind() != io::ErrorKind::AlreadyExists || prove > 100 {
            return Err(Errore::Io(e));
        }
        tmp = provvisorio(cartella, "");
    }
    let _pulisci = Pulisci(tmp.clone(), togli_albero);
    let mut n = 0usize;
    match info.tipo {
        Tipo::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(p)?)).map_err(errore_zip)?;
            for i in 0..z.len() {
                let mut f = z.by_index(i).map_err(errore_zip)?;
                if f.is_symlink() {
                    continue;
                }
                let nome = f.name().map_err(errore_zip)?.into_owned();
                if f.is_dir() {
                    // quelle con qualcosa dentro nascono da sole: serve per le cartelle vuote
                    if let Ok(c) = parti(&nome).and_then(|x| dentro(&tmp, &x)) {
                        let _ = fs::create_dir_all(c);
                    }
                    continue;
                }
                let dest = dentro(&tmp, &parti(&nome)?)?;
                scrivi(&mut f, &dest, &mut resto, ferma)?;
                n += 1;
            }
        }
        Tipo::Tar => {
            let mut a = apri_tar(p)?;
            for voce in a.entries().map_err(rovinato)? {
                let mut voce = voce.map_err(rovinato)?;
                // collegamento fisico (frequente nei backup Linux): copia del file gia' estratto
                if voce.header().entry_type() == tar::EntryType::Link {
                    let Some(origine) = voce.link_name_bytes().map(|b| String::from_utf8_lossy(&b).into_owned()) else {
                        continue;
                    };
                    let origine = dentro(&tmp, &parti(&origine)?)?;
                    let mut letto = File::open(&origine).map_err(|_| rovinato(io::Error::from(io::ErrorKind::NotFound)))?;
                    let dest = dentro(&tmp, &parti(&nome_tar(&voce))?)?;
                    scrivi(&mut letto, &dest, &mut resto, ferma)?;
                    n += 1;
                    continue;
                }
                if !regolare(&voce) {
                    continue; // cartelle (create quando servono), collegamenti, dispositivi
                }
                let dest = dentro(&tmp, &parti(&nome_tar(&voce))?)?;
                scrivi(&mut voce, &dest, &mut resto, ferma)?;
                n += 1;
            }
        }
        Tipo::Sette => {
            let percorso = p.to_string_lossy();
            let estratto = match con_unrar(p) {
                // UnRAR vuole la cartella di destinazione col separatore in fondo
                Some(u) => {
                    let dest = format!("{}{}", tmp.to_string_lossy(), std::path::MAIN_SEPARATOR);
                    lancia(&u, &["x", "-y", "-p-", "-o+", "--", &percorso, &dest], None)?
                }
                None => {
                    let uscita = format!("-o{}", tmp.to_string_lossy());
                    sette(&["x", "-y", "-bso0", "-bsp0", &uscita, "--", &percorso], None)?
                }
            };
            if !estratto.riuscito() {
                return Err(rifiutato(t("estrazione non riuscita: rovinato o con password")));
            }
            n = ripulisci_sette(&tmp, &mut resto)?;
        }
    }
    if ferma.is_some_and(Ferma::richiesto) {
        return Err(Errore::Annullato);
    }
    let finale = dai_nome(&tmp, &cartella.join(nome_cartella(p)))?;
    Ok((finale, n))
}

/// Dopo 7-Zip: via i collegamenti (potrebbero puntare fuori), conta file e peso veri.
fn ripulisci_sette(tmp: &Path, resto: &mut u64) -> Esito<usize> {
    let mut n = 0usize;
    let mut peso = 0u64;
    for passo in cammina(tmp, false, None) {
        for nome in &passo.collegamenti {
            let q = passo.cartella.join(nome);
            if sicuro::collegamento(&q) {
                if fs::remove_file(&q).is_err() {
                    fs::remove_dir(&q)?; // giunzione di Windows
                }
            } else if let Ok(m) = fs::symlink_metadata(&q) {
                n += 1; // nome che il sistema scrive male ma è un file vero
                peso = peso.saturating_add(m.len());
            }
        }
        for f in &passo.file {
            n += 1;
            peso = peso.saturating_add(fs::symlink_metadata(passo.cartella.join(f)).map(|m| m.len()).unwrap_or(0));
        }
    }
    match resto.checked_sub(peso) {
        Some(r) => *resto = r,
        None => return Err(rifiutato(t("l'archivio contiene piu' dati di quanti ne dichiara"))),
    }
    Ok(n)
}

/// Data per lo zip (ora locale, come Python); prima del 1980 lo zip non la sa scrivere: 1980.
pub(crate) fn data_zip(quando: Option<SystemTime>) -> zip::DateTime {
    use chrono::{Datelike, Timelike};
    quando
        .map(chrono::DateTime::<chrono::Local>::from)
        .and_then(|d| {
            let anno = u16::try_from(d.year()).ok()?;
            zip::DateTime::from_date_and_time(
                anno,
                d.month() as u8,
                d.day() as u8,
                d.hour() as u8,
                d.minute() as u8,
                d.second().min(59) as u8,
            )
            .ok()
        })
        .unwrap_or_default()
}

fn testo_relativo(rel: &Path, nome: Option<&OsStr>) -> String {
    let mut parti: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if let Some(n) = nome {
        parti.push(n.to_string_lossy().into_owned());
    }
    parti.join("/")
}

/// Mette nello zip tutto quello che c'è in `c`. Ritorna quanti file; in `saltati` quelli rimasti
/// fuori (collegamenti, illeggibili, solo cloud): con anche uno solo l'archivio non è completo.
pub(crate) fn riempi<W: Write + io::Seek>(
    z: &mut zip::ZipWriter<W>,
    c: &Path,
    base: zip::write::FileOptions<'_, '_, ()>,
    saltati: &mut Vec<String>,
    ferma: Option<&Ferma>,
) -> Esito<usize> {
    let mut n = 0usize;
    let mut errori_giro = Vec::new();
    for passo in cammina(c, false, Some(&mut errori_giro)) {
        saltati.extend(passo.collegamenti.iter().map(|x| x.to_string_lossy().into_owned()));
        let rel = passo.cartella.strip_prefix(c).unwrap_or(Path::new("")).to_path_buf();
        if passo.file.is_empty()
            && passo.cartelle.is_empty()
            && passo.collegamenti.is_empty()
            && passo.cartella != c
        {
            // cartella vuota: resta nell'archivio
            z.add_directory(format!("{}/", testo_relativo(&rel, None)), base).map_err(errore_zip)?;
        }
        for f in &passo.file {
            if ferma.is_some_and(Ferma::richiesto) {
                return Err(Errore::Annullato);
            }
            let q = passo.cartella.join(f);
            // solo cloud: leggerlo lo scarica, e uno zip senza di lui sarebbe a meta': niente zip
            if crate::nuvola::da_saltare(&q) {
                saltati.push(f.to_string_lossy().into_owned());
                continue;
            }
            let mut sorgente = File::open(&q)?;
            let m = sorgente.metadata()?;
            let opzioni = base
                .last_modified_time(data_zip(m.modified().ok()))
                .large_file(m.len() >= u64::from(u32::MAX) - BLOCCO);
            #[cfg(unix)]
            let opzioni = {
                use std::os::unix::fs::PermissionsExt;
                opzioni.unix_permissions(m.permissions().mode())
            };
            z.start_file(testo_relativo(&rel, Some(f)), opzioni).map_err(errore_zip)?;
            io::copy(&mut sorgente, z)?;
            n += 1;
        }
    }
    saltati.extend(errori_giro);
    Ok(n)
}

/// Chiude una cartella in «nome.zip» accanto (mai sopra uno zip che c'è già), poi lo rilegge per
/// controllo. Ritorna (zip, file dentro). Collegamenti: non seguiti e non inclusi.
pub fn comprimi(cartella: &Path, ferma: Option<&Ferma>) -> Esito<(PathBuf, usize)> {
    let c = cartella;
    if !c.is_dir() || sicuro::collegamento(c) {
        let nome = c.display().to_string();
        return Err(Errore::Io(io::Error::other(tf("non e' una cartella: {0}", &[&nome]))));
    }
    let su = c.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut saltati: Vec<String> = Vec::new();
    let mut tmp = provvisorio(su, ".zip");
    let mut prove = 0;
    let file_tmp = loop {
        match File::options().write(true).create_new(true).open(&tmp) {
            Ok(f) => break f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && prove < 100 => {
                prove += 1;
                tmp = provvisorio(su, ".zip");
            }
            Err(e) => return Err(Errore::Io(e)),
        }
    };
    let _pulisci = Pulisci(tmp.clone(), |q: &Path| {
        let _ = sicuro::togli_nostro(q);
    });
    let n;
    {
        let mut z = zip::ZipWriter::new(BufWriter::new(file_tmp));
        let base = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        n = riempi(&mut z, c, base, &mut saltati, ferma)?;
        let mut scrittore = z.finish().map_err(errore_zip)?;
        scrittore.flush()?;
        scrittore.get_ref().sync_all()?;
    }
    if !saltati.is_empty() {
        let quanti = saltati.len().to_string();
        return Err(Errore::Io(io::Error::other(tf(
            "{0} elementi non letti o collegamenti: archivio non completo, non creato",
            &[&quanti],
        ))));
    }
    if !zip_buono(&tmp, n) {
        return Err(Errore::Io(io::Error::other(t("lo zip appena scritto non supera il controllo"))));
    }
    let nome = format!("{}.zip", c.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default());
    let finale = dai_nome(&tmp, &su.join(nome))?;
    Ok((finale, n))
}

/// Rilegge lo zip appena scritto: tutti i CRC giusti e `n` file dentro.
pub(crate) fn zip_buono(p: &Path, n: usize) -> bool {
    let Ok(f) = File::open(p) else { return false };
    let Ok(mut z) = zip::ZipArchive::new(BufReader::new(f)) else { return false };
    let mut file = 0usize;
    for i in 0..z.len() {
        let Ok(mut voce) = z.by_index(i) else { return false };
        if voce.is_dir() {
            continue;
        }
        if io::copy(&mut voce, &mut io::sink()).is_err() {
            return false;
        }
        file += 1;
    }
    file == n
}

/// `voci` = archivi (modo Estrai) o cartelle (modo Comprimi). L'originale va nel Cestino solo
/// se `cestina` e solo dopo un risultato riuscito.
pub fn esegui(voci: &[PathBuf], modo: Modo, cestina: bool, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esiti {
    let descrizione = match modo {
        Modo::Comprimi => t("archivi: comprimi"),
        Modo::Estrai => t("archivi: estrai"),
    };
    sicuro::giro_cestino(&descrizione, || {
        let mut r = Esiti::default();
        for (i, p) in voci.iter().enumerate() {
            if ferma.is_some_and(Ferma::richiesto) {
                break;
            }
            let esito = match modo {
                Modo::Estrai => estrai(p, ferma),
                Modo::Comprimi => comprimi(p, ferma),
            };
            let nome = p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            match esito {
                Err(Errore::Annullato) => break,
                Err(e) => r.errori.push(format!("{nome}: {e}")),
                Ok((risultato, n)) => {
                    r.fatti.push((p.clone(), risultato, n));
                    if cestina {
                        match sicuro::cestino(p, true) {
                            Ok(()) => r.cestinati += 1,
                            Err(e) => r
                                .errori
                                .push(tf("{0}: fatto, ma l'originale non e' andato nel Cestino: {1}", &[&nome, &e])),
                        }
                    }
                }
            }
            if let Some(a) = avanzamento {
                a(i + 1, voci.len());
            }
        }
        r
    })
}
