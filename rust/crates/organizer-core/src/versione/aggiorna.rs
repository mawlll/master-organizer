// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Aggiornamento dal programma stesso, solo dopo il «si'» di chi lo usa.
//!
//! `versione.json` da' per ogni tipo di installazione la firma Ed25519 del file nuovo. Il file
//! si scarica da `download/` dello stesso sito (nome fisso: tipo + versione, mai preso dal
//! sito), se ne calcola l'impronta SHA-256 e si controlla la firma con la chiave pubblica scritta
//! qui sotto. La firma copre versione, tipo, nome e impronta: un file che non torna si cancella
//! e non si apre mai. La chiave privata sta solo sul computer di chi pubblica, fuori dal codice.
//!
//! Poi l'installazione cambia col tipo: installatore di Windows (silenzioso, riapre lui il
//! programma), file unico di Windows o di Linux e AppImage (il file si sostituisce), pacchetto
//! .deb o Arch (`pkexec`: il sistema chiede la password), .dmg del Mac (l'app in `/Applications`
//! si sostituisce). Finito, il programma nuovo parte e chi chiama chiude quello vecchio.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::Risposta;
use crate::ambiente::{self, Sistema};
use crate::processo::{self, Opzioni};
use crate::rete::{self, ErroreRete, Richiesta, Rimandi};

/// La chiave pubblica Ed25519 di chi pubblica Organizer (32 byte in esadecimale). La privata
/// non e' nel codice: `cargo run -p xtask -- firma chiave` la crea fuori dal progetto.
pub const CHIAVE_PUBBLICA: &str = "c7dd2263c6422aeda61998cddbb7f83b2c668b2207239ef905fff8bf45973386";
/// Il file piu' grande che si accetta (l'AppImage e' il piu' grosso: qualche decina di MB).
pub const TETTO_FILE: usize = 400 * 1024 * 1024;
/// Lo script che gira come root: `$1` file, `$2` impronta attesa, il resto il gestore di pacchetti.
const SCRIPT_ROOT: &str = r#"set -e; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT; f="$d/$(basename "$1")"; cp -- "$1" "$f"; echo "$2  $f" | sha256sum -c - >/dev/null; shift 2; "$@" "$f""#;

/// Il pacchetto Linux (`.deb` e Arch) si chiama cosi'.
const PACCHETTO: &str = "organizer";
/// L'inizio del testo firmato: cambia solo se cambia il formato.
const INTESTAZIONE: &str = "organizer-aggiornamento-1";

/// Come e' installato questo Organizer: ogni tipo ha il suo file e il suo modo di aggiornarsi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tipo {
    WindowsSetup,
    WindowsPortatile,
    AppImage,
    LinuxBinario,
    Deb,
    Arch,
    Rpm,
    MacArm64,
    MacX86_64,
}

impl Tipo {
    pub const TUTTI: [Tipo; 9] = [
        Tipo::WindowsSetup,
        Tipo::WindowsPortatile,
        Tipo::AppImage,
        Tipo::LinuxBinario,
        Tipo::Deb,
        Tipo::Arch,
        Tipo::Rpm,
        Tipo::MacArm64,
        Tipo::MacX86_64,
    ];

    /// Il nome del tipo in `versione.json` («firme»).
    pub fn chiave(self) -> &'static str {
        match self {
            Tipo::WindowsSetup => "windows-setup",
            Tipo::WindowsPortatile => "windows-portatile",
            Tipo::AppImage => "linux-appimage",
            Tipo::LinuxBinario => "linux-binario",
            Tipo::Deb => "linux-deb",
            Tipo::Arch => "linux-arch",
            Tipo::Rpm => "linux-rpm",
            Tipo::MacArm64 => "mac-arm64",
            Tipo::MacX86_64 => "mac-x86_64",
        }
    }

    pub fn da_chiave(chiave: &str) -> Option<Tipo> {
        Tipo::TUTTI.into_iter().find(|t| t.chiave() == chiave)
    }

    /// Il nome del file della versione `v` in `download/` (gli stessi del sito e dei rilasci).
    pub fn nome_file(self, v: &str) -> String {
        match self {
            Tipo::WindowsSetup => format!("Master-Organizer-{v}-setup.exe"),
            Tipo::WindowsPortatile => format!("Master-Organizer-{v}-portable.exe"),
            Tipo::AppImage => format!("Master-Organizer-{v}-x86_64.AppImage"),
            Tipo::LinuxBinario => format!("Master-Organizer-{v}-linux-x86_64"),
            Tipo::Deb => format!("{PACCHETTO}_{v}_amd64.deb"),
            Tipo::Arch => format!("{PACCHETTO}-{v}-1-x86_64.pkg.tar.zst"),
            Tipo::Rpm => format!("{PACCHETTO}-{v}-1.x86_64.rpm"),
            Tipo::MacArm64 => format!("Master-Organizer-{v}-macos-arm64.dmg"),
            Tipo::MacX86_64 => format!("Master-Organizer-{v}-macos-x86_64.dmg"),
        }
    }
}

/// Perche' l'aggiornamento non e' andato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problema {
    /// Questo tipo di installazione non si aggiorna da solo, o il sito non ha il suo file.
    NonPrevisto,
    /// Il sito non risponde o il file non arriva intero.
    Rete,
    /// L'impronta o la firma non tornano: il file e' stato cancellato.
    Firma,
    /// Fermato da chi lo usa (scaricamento) o password non data (pacchetti Linux).
    Fermato,
    /// Scrivere o sostituire i file non e' riuscito: il testo dice dove.
    File(String),
    /// Il programma d'installazione ha detto di no: il testo e' il suo.
    Installazione(String),
}

impl std::fmt::Display for Problema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problema::NonPrevisto => write!(f, "non previsto"),
            Problema::Rete => write!(f, "rete"),
            Problema::Firma => write!(f, "firma"),
            Problema::Fermato => write!(f, "fermato"),
            Problema::File(t) | Problema::Installazione(t) => write!(f, "{t}"),
        }
    }
}

/// Il testo che la firma copre.
pub fn messaggio(versione: &str, tipo: Tipo, sha256: &str) -> String {
    format!("{INTESTAZIONE}\n{versione}\n{}\n{}\n{sha256}\n", tipo.chiave(), tipo.nome_file(versione))
}

pub fn esadecimale(dati: &[u8]) -> String {
    dati.iter().map(|b| format!("{b:02x}")).collect()
}

/// I byte di un testo esadecimale minuscolo; `None` se non lo e'.
pub fn da_esadecimale(testo: &str) -> Option<Vec<u8>> {
    if !testo.len().is_multiple_of(2) || !testo.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    (0..testo.len()).step_by(2).map(|i| u8::from_str_radix(&testo[i..i + 2], 16).ok()).collect()
}

/// La chiave con cui si controllano le firme. `ORGANIZER_CHIAVE_PROVA` vale SOLO insieme a un
/// sito finto su questo computer (`ORGANIZER_VERSIONE_PROVA`, vedi `rust/linux/desktop`): il
/// sito vero si controlla sempre con la chiave scritta qui.
pub fn chiave_pubblica() -> Option<Vec<u8>> {
    if super::indirizzo() != super::INDIRIZZO {
        let prova = ambiente::variabile_piena("ORGANIZER_CHIAVE_PROVA")?;
        return da_esadecimale(&prova).filter(|c| c.len() == 32);
    }
    da_esadecimale(CHIAVE_PUBBLICA).filter(|c| c.len() == 32 && c.iter().any(|b| *b != 0))
}

/// True se `firma` e' la firma Ed25519 di `messaggio` fatta con la privata di `chiave`.
pub fn firma_valida(chiave: &[u8], messaggio: &str, firma: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, chiave)
        .verify(messaggio.as_bytes(), firma)
        .is_ok()
}

// ---- che installazione e' questa -----------------------------------------------------------

/// Il programma che sta girando.
pub fn eseguibile() -> Option<PathBuf> {
    if let Some(finto) = crate::innesto!("aggiorna.eseguibile", PathBuf) {
        return Some(finto);
    }
    std::env::current_exe().ok()
}

/// Da dove si leggono i registri dei pacchetti Linux («/»; nei collaudi una cartella finta).
fn radice() -> PathBuf {
    crate::innesto!("aggiorna.radice", PathBuf).unwrap_or_else(|| PathBuf::from("/"))
}

/// L'AppImage che sta girando (la variabile la mette l'AppImage stessa), se c'e'.
fn appimage() -> Option<PathBuf> {
    // la variabile puo' essere ereditata da un'altra AppImage: vale solo se questo programma
    // gira davvero dentro l'AppImage (la sua cartella montata, `APPDIR`, contiene l'exe)
    let exe = eseguibile()?;
    let dir = ambiente::variabile_piena("APPDIR").map(PathBuf::from)?;
    if !exe.starts_with(&dir) {
        return None;
    }
    ambiente::variabile_piena("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file())
}

/// La cartella `.app` del Mac che contiene `exe`.
pub fn pacchetto_app(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

/// Il tipo di questa installazione; `None` = non si aggiorna da solo (si apre la pagina).
pub fn tipo_installazione() -> Option<Tipo> {
    let exe = eseguibile()?;
    match ambiente::sistema() {
        Sistema::Windows => {
            // l'installatore (Inno Setup) mette il suo disinstallatore accanto all'exe
            let cartella = exe.parent()?;
            Some(if cartella.join("unins000.exe").is_file() { Tipo::WindowsSetup } else { Tipo::WindowsPortatile })
        }
        Sistema::Mac => {
            pacchetto_app(&exe)?;
            Some(if super::macchina() == "arm64" { Tipo::MacArm64 } else { Tipo::MacX86_64 })
        }
        Sistema::Linux => {
            // nel contenitore Docker si aggiorna scaricando l'immagine nuova, non il programma
            if ambiente::variabile_piena("ORGANIZER_DOCKER").is_some() || radice().join(".dockerenv").is_file() {
                return None;
            }
            if appimage().is_some() {
                return Some(Tipo::AppImage);
            }
            if exe.starts_with("/usr") {
                let r = radice();
                if r.join(format!("var/lib/dpkg/info/{PACCHETTO}.list")).is_file() {
                    return Some(Tipo::Deb);
                }
                let arch = fs::read_dir(r.join("var/lib/pacman/local")).is_ok_and(|elenco| {
                    elenco.flatten().any(|v| {
                        let nome = v.file_name().to_string_lossy().into_owned();
                        nome.strip_prefix(&format!("{PACCHETTO}-")).is_some_and(|resto| resto.starts_with(|c: char| c.is_ascii_digit()))
                    })
                });
                if arch {
                    return Some(Tipo::Arch);
                }
                // Fedora, RHEL, openSUSE: registro rpm, programma in /usr/bin e il suo .desktop (non
                // la documentazione: con tsflags=nodocs non viene installata)
                let rpm = ["var/lib/rpm", "usr/lib/sysimage/rpm"].iter().any(|d| r.join(d).is_dir())
                    && exe == Path::new("/usr/bin").join(PACCHETTO)
                    && r.join(format!("usr/share/applications/{PACCHETTO}.desktop")).is_file();
                return rpm.then_some(Tipo::Rpm);
            }
            Some(Tipo::LinuxBinario)
        }
    }
}

/// Il tipo di questa installazione, se il sito ha il suo file firmato per la versione nuova.
pub fn previsto(r: &Risposta) -> Option<Tipo> {
    tipo_installazione().filter(|t| r.firme.contains_key(t.chiave()))
}

// ---- scaricare -----------------------------------------------------------------------------

/// Dove si scarica (cartella dei dati, `aggiornamento/`): si svuota a ogni aggiornamento.
pub fn cartella() -> PathBuf {
    ambiente::cartella_dati().join("aggiornamento")
}

/// L'indirizzo del file: `download/<nome>` accanto a `versione.json`.
pub fn indirizzo_file(tipo: Tipo, versione: &str) -> String {
    let sito = super::indirizzo();
    let base = sito.rsplit_once('/').map_or(sito.as_str(), |(b, _)| b);
    format!("{base}/download/{}", tipo.nome_file(versione))
}

/// Scrive sul file e intanto calcola l'impronta.
struct ConImpronta<'a> {
    file: &'a mut File,
    h: Sha256,
}

impl Write for ConImpronta<'_> {
    fn write(&mut self, pezzo: &[u8]) -> io::Result<usize> {
        let n = self.file.write(pezzo)?;
        self.h.update(&pezzo[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn errore_file(p: &Path, e: &io::Error) -> Problema {
    Problema::File(format!("{}: {e}", p.display()))
}

/// Scarica il file di `tipo` e ne controlla la firma; il percorso del file buono e la sua impronta
/// (serve a [`installa`] per i pacchetti root).
/// `avanza(fatti, totale)` a ogni pezzo; `false` = fermati.
pub fn scarica(r: &Risposta, tipo: Tipo, avanza: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<(PathBuf, String), Problema> {
    let firma = r.firme.get(tipo.chiave()).ok_or(Problema::NonPrevisto)?;
    let chiave = chiave_pubblica().ok_or(Problema::Firma)?;
    let dir = cartella();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| errore_file(&dir, &e))?;
    let nome = tipo.nome_file(&r.versione);
    let finale = dir.join(&nome);
    let parziale = dir.join(format!("{nome}.parziale"));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&parziale).map_err(|e| errore_file(&parziale, &e))?;
    let mut scrittore = ConImpronta { file: &mut file, h: Sha256::new() };
    let richiesta = Richiesta::get(&indirizzo_file(tipo, &r.versione))
        .intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(60))
        .tetto(TETTO_FILE)
        .rimandi(Rimandi::Nessuno); // il file sta li' o non c'e'
    let esito = rete::scarica_su(&richiesta, &mut scrittore, avanza);
    let sha = esadecimale(&scrittore.h.finalize());
    let scritto = file.sync_all();
    drop(file);
    let via = |p: Problema| {
        let _ = fs::remove_file(&parziale);
        p
    };
    match esito {
        Err(ErroreRete::Fermato) => return Err(via(Problema::Fermato)),
        Err(ErroreRete::Scrittura) => return Err(via(Problema::File(parziale.display().to_string()))),
        Err(_) => return Err(via(Problema::Rete)),
        Ok(_) => {}
    }
    if let Err(e) = scritto {
        return Err(via(errore_file(&parziale, &e)));
    }
    if !firma_valida(&chiave, &messaggio(&r.versione, tipo, &sha), firma) {
        return Err(via(Problema::Firma));
    }
    fs::rename(&parziale, &finale).map_err(|e| via(errore_file(&finale, &e)))?;
    Ok((finale, sha))
}

// ---- installare ----------------------------------------------------------------------------

/// Il lancio finto dei collaudi: riceve il comando invece di avviarlo.
pub type LanciaFinto = Arc<dyn Fn(&[String]) -> io::Result<()> + Send + Sync>;

/// Avvia `comando` e non lo aspetta: resta acceso anche quando questo programma si chiude.
pub fn lancia(comando: &[String]) -> io::Result<()> {
    if let Some(finto) = crate::innesto!("aggiorna.lancia", LanciaFinto) {
        return finto(comando);
    }
    let Some((programma, argomenti)) = comando.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "comando vuoto"));
    };
    let mut c = std::process::Command::new(programma);
    c.args(argomenti)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        c.creation_flags(DETACHED_PROCESS);
    }
    let mut figlio = c.spawn()?;
    std::thread::spawn(move || figlio.wait());
    Ok(())
}

fn testo(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `<nome><coda>` accanto a `p` (stessa cartella, quindi stesso disco: `rename` funziona).
fn accanto(p: &Path, coda: &str) -> PathBuf {
    let nome = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    p.with_file_name(format!("{nome}{coda}"))
}

/// Mette `nuovo` al posto di `bersaglio`, anche se `bersaglio` e' il programma acceso: prima la
/// copia accanto, poi due rinomine (Windows lascia rinominare un exe acceso, non sovrascriverlo).
/// Se qualcosa va storto `bersaglio` torna com'era.
pub fn sostituisci(nuovo: &Path, bersaglio: &Path) -> Result<(), Problema> {
    let copia = accanto(bersaglio, ".nuovo");
    let vecchio = accanto(bersaglio, ".old");
    let _ = fs::remove_file(&vecchio);
    let _ = fs::remove_file(&copia); // un avanzo (o un collegamento messo da altri) non si segue
    if let Err(e) = fs::copy(nuovo, &copia) {
        let _ = fs::remove_file(&copia);
        return Err(errore_file(&copia, &e));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&copia, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&copia);
            return Err(errore_file(&copia, &e));
        }
    }
    if let Err(e) = fs::rename(bersaglio, &vecchio) {
        let _ = fs::remove_file(&copia);
        return Err(errore_file(bersaglio, &e));
    }
    if let Err(e) = fs::rename(&copia, bersaglio) {
        let _ = fs::rename(&vecchio, bersaglio);
        let _ = fs::remove_file(&copia);
        return Err(errore_file(bersaglio, &e));
    }
    // su Windows l'exe vecchio e' ancora acceso: lo toglie [`pulisci`] al prossimo avvio
    let _ = fs::remove_file(&vecchio);
    Ok(())
}

/// Un comando che deve riuscire; l'uscita d'errore diventa il problema. `pkexec` esce con 126
/// quando la password non viene data.
fn esegui(comando: &[String], attesa: Duration) -> Result<(), Problema> {
    let u = processo::esegui_con(comando, &Opzioni { attesa: Some(attesa), ..Opzioni::default() })
        .map_err(|e| Problema::Installazione(format!("{}: {e}", comando.first().map_or("", String::as_str))))?;
    if u.riuscito() {
        return Ok(());
    }
    if comando.first().is_some_and(|c| c == "pkexec") && matches!(u.codice, Some(126) | Some(127)) {
        return Err(Problema::Fermato);
    }
    let mut t = u.err.trim().to_string();
    if t.is_empty() {
        t = u.out.trim().to_string();
    }
    let t: String = t.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
    Err(Problema::Installazione(t))
}

/// Installa `file` (gia' controllato da [`scarica`]) e avvia il programma nuovo. Dopo un `Ok`
/// chi chiama chiude questo programma subito: l'installatore di Windows aspetta che sia chiuso.
pub fn installa(tipo: Tipo, file: &Path, sha256: &str) -> Result<(), Problema> {
    let exe = eseguibile().ok_or(Problema::NonPrevisto)?;
    let s = |x: &str| x.to_string();
    match tipo {
        Tipo::WindowsSetup => {
            // silenzioso, e alla fine riapre lui Organizer (/RIAVVIA=1, vedi installatore.iss)
            let comando = [testo(file), s("/VERYSILENT"), s("/SUPPRESSMSGBOXES"), s("/NORESTART"), s("/RIAVVIA=1")];
            lancia(&comando).map_err(|e| Problema::Installazione(e.to_string()))
        }
        Tipo::WindowsPortatile | Tipo::LinuxBinario => {
            sostituisci(file, &exe)?;
            lancia(&[testo(&exe)]).map_err(|e| Problema::Installazione(e.to_string()))
        }
        Tipo::AppImage => {
            let bersaglio = appimage().ok_or(Problema::NonPrevisto)?;
            sostituisci(file, &bersaglio)?;
            lancia(&[testo(&bersaglio)]).map_err(|e| Problema::Installazione(e.to_string()))
        }
        Tipo::Deb | Tipo::Arch | Tipo::Rpm => {
            if processo::trova("pkexec").is_none() {
                return Err(Problema::Installazione(s("pkexec")));
            }
            // copia, impronta e installazione in UN solo processo root: fra il controllo e
            // l'installazione nessun altro programma dell'utente puo' cambiare il file
            let gestore: &[&str] = match tipo {
                Tipo::Deb => &["apt-get", "install", "-y"],
                // openSUSE non ha dnf; il pacchetto non ha firma rpm (l'Ed25519 e' gia' controllata qui)
                Tipo::Rpm if processo::trova("dnf").is_none() && processo::trova("zypper").is_some() => {
                    &["zypper", "--non-interactive", "install", "--allow-unsigned-rpm"]
                }
                Tipo::Rpm => &["dnf", "install", "-y"],
                _ => &["pacman", "-U", "--noconfirm"],
            };
            let mut comando = vec![s("pkexec"), s("sh"), s("-c"), s(SCRIPT_ROOT), s("sh"), testo(file), s(sha256)];
            comando.extend(gestore.iter().map(|g| s(g)));
            esegui(&comando, Duration::from_secs(1800))?;
            lancia(&[testo(&exe)]).map_err(|e| Problema::Installazione(e.to_string()))
        }
        Tipo::MacArm64 | Tipo::MacX86_64 => {
            let app = pacchetto_app(&exe).ok_or(Problema::NonPrevisto)?;
            installa_mac(file, &app)?;
            lancia(&[s("open"), s("-n"), testo(&app)]).map_err(|e| Problema::Installazione(e.to_string()))
        }
    }
}

/// Il .dmg si monta in sola lettura, l'app si copia accanto a quella vecchia (`ditto` tiene
/// firma e attributi), poi le due si scambiano. Il .dmg si smonta sempre.
fn installa_mac(dmg: &Path, app: &Path) -> Result<(), Problema> {
    let s = |x: &str| x.to_string();
    let montato = cartella().join("montato");
    fs::create_dir_all(&montato).map_err(|e| errore_file(&montato, &e))?;
    let monta = [s("hdiutil"), s("attach"), s("-nobrowse"), s("-readonly"), s("-noautoopen"), s("-mountpoint"), testo(&montato), testo(dmg)];
    if let Err(p) = esegui(&monta, Duration::from_secs(120)) {
        // montato a meta' (tempo scaduto): si smonta lo stesso, altrimenti resta li'
        let _ = esegui(&[s("hdiutil"), s("detach"), s("-force"), testo(&montato)], Duration::from_secs(60));
        return Err(p);
    }
    let copia = accanto(app, ".nuovo");
    let esito = (|| {
        let dentro = fs::read_dir(&montato)
            .map_err(|e| errore_file(&montato, &e))?
            .flatten()
            .map(|v| v.path())
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or_else(|| Problema::Installazione(format!("{}: .app", dmg.display())))?;
        let _ = fs::remove_dir_all(&copia);
        esegui(&[s("ditto"), testo(&dentro), testo(&copia)], Duration::from_secs(600))
    })();
    let _ = esegui(&[s("hdiutil"), s("detach"), s("-force"), testo(&montato)], Duration::from_secs(60));
    if let Err(p) = esito {
        let _ = fs::remove_dir_all(&copia);
        return Err(p);
    }
    let vecchio = accanto(app, ".old");
    let _ = fs::remove_dir_all(&vecchio);
    if let Err(e) = fs::rename(app, &vecchio) {
        let _ = fs::remove_dir_all(&copia);
        return Err(errore_file(app, &e));
    }
    if let Err(e) = fs::rename(&copia, app) {
        let _ = fs::rename(&vecchio, app);
        let _ = fs::remove_dir_all(&copia);
        return Err(errore_file(app, &e));
    }
    let _ = fs::remove_dir_all(&vecchio);
    Ok(())
}

/// All'avvio: toglie quello che un aggiornamento passato ha lasciato (l'exe `.old` di Windows,
/// la cartella dei file scaricati). Niente di grave se non riesce: ci si riprova la volta dopo.
pub fn pulisci() {
    for p in [eseguibile(), appimage()].into_iter().flatten() {
        let _ = fs::remove_file(accanto(&p, ".old"));
    }
    let _ = fs::remove_dir_all(cartella());
}

#[cfg(test)]
#[path = "prove_aggiorna.rs"]
mod prove;
