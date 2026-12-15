// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un programma esterno gestito da Organizer (tsMuxer, cyanrip): versione fissata qui con la
//! sua impronta SHA-256, scaricato solo dal suo indirizzo fisso, nella cartella dei dati.
//! Dove non c'e' un file pronto si usa il pacchetto del sistema (apt, pacman, Homebrew), se
//! esiste; quello del sistema si usa e non si toglie mai da qui.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::base::Ferma;
use crate::rete::{self, Richiesta};
use crate::{ambiente, ffmpeg, pacchetti_linux, processo, t, tf};

/// Tetto del file scaricato.
const TETTO: usize = 64 * 1024 * 1024;

/// Come arriva il programma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// l'eseguibile stesso
    Eseguibile,
    /// uno zip con dentro l'eseguibile (in qualunque cartella)
    Zip,
}

/// Il file pronto per un sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pacchetto {
    pub url: &'static str,
    pub sha256: &'static str,
    pub tipo: Tipo,
}

/// Dove sta il programma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stato {
    Mancante,
    /// scaricato da Organizer
    Gestito(PathBuf),
    /// gia' nel sistema: si usa, non si toglie
    Sistema(PathBuf),
}

impl Stato {
    pub fn programma(&self) -> Option<&Path> {
        match self {
            Stato::Mancante => None,
            Stato::Gestito(p) | Stato::Sistema(p) => Some(p),
        }
    }
}

/// Un programma esterno.
pub struct Strumento {
    /// nome da mostrare e della cartella
    pub nome: &'static str,
    /// nome dell'eseguibile (senza `.exe`)
    pub programma: &'static str,
    /// altri nomi con cui puo' stare nel PATH
    pub alias: &'static [&'static str],
    /// il file pronto per (sistema, processore)
    pub pacchetto: fn(ambiente::Sistema, &str) -> Option<Pacchetto>,
    /// il nome del pacchetto del sistema (apt/pacman/brew); vuoto = nessuno
    pub pacchetto_sistema: &'static str,
}

/// Il gestore dei pacchetti dice che il pacchetto non ce l'ha (es. cyanrip su Fedora e Leap).
fn manca_nei_depositi(errore: &str) -> bool {
    ["No match for argument", "Unable to find a match", "not found in package names", "No provider of"]
        .iter()
        .any(|m| errore.contains(m))
}

fn arch() -> &'static str {
    crate::innesto!("ffmpeg.arch", &'static str).unwrap_or(std::env::consts::ARCH)
}

impl Strumento {
    fn eseguibile(&self) -> String {
        if ambiente::windows() { format!("{}.exe", self.programma) } else { self.programma.to_string() }
    }

    pub fn cartella(&self) -> PathBuf {
        ambiente::cartella_dati().join(self.nome)
    }

    /// Il file pronto per questo computer, se c'e'.
    pub fn pronto(&self) -> Option<Pacchetto> {
        (self.pacchetto)(ambiente::sistema(), arch())
    }

    /// Dove sta, se c'e'.
    pub fn stato(&self) -> Stato {
        let gestito = self.cartella().join(self.eseguibile());
        if gestito.is_file() {
            return Stato::Gestito(gestito);
        }
        for n in std::iter::once(self.programma).chain(self.alias.iter().copied()) {
            if let Some(p) = processo::trova(n) {
                return Stato::Sistema(p);
            }
        }
        if crate::innesto!("processo.trova", processo::TrovaFinto).is_none()
            && let Some(brew) = pacchetti_linux::brew()
            && let Some(dir) = Path::new(&brew).parent()
        {
            let p = dir.join(self.programma);
            if p.is_file() {
                return Stato::Sistema(p);
            }
        }
        Stato::Mancante
    }

    /// True se si sa installare su questo computer.
    pub fn installabile(&self) -> bool {
        self.pronto().is_some() || self.comando_sistema().is_some()
    }

    fn comando_sistema(&self) -> Option<Vec<String>> {
        if self.pacchetto_sistema.is_empty() || ambiente::windows() {
            return None;
        }
        let fam = if ambiente::mac() { "brew" } else { pacchetti_linux::famiglia(None)? };
        // openSUSE non ha wodim: cdrecord sta in cdrtools
        let nome = if fam == "zypper" && self.pacchetto_sistema == "wodim" { "cdrtools" } else { self.pacchetto_sistema };
        pacchetti_linux::comando(fam, &[nome], None).ok()
    }

    /// Installa: il file pronto verificato, altrimenti il pacchetto del sistema.
    pub fn installa(&self, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Result<(), String> {
        let Some(p) = self.pronto() else {
            let comando = self
                .comando_sistema()
                .ok_or_else(|| tf("{0}: nessuna versione per questo computer", &[&self.nome]))?;
            let u = processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |_| {}).map_err(|e| {
                if e.kind() == io::ErrorKind::Interrupted { t("fermato dall'utente") } else { e.to_string() }
            })?;
            if u.riuscito() {
                return Ok(());
            }
            // l'ultima riga di dnf in quel caso e' un consiglio che non aiuta: si dice che manca
            return Err(if manca_nei_depositi(&u.err) {
                tf("{0}: nessuna versione per questo computer", &[&self.nome])
            } else {
                crate::esterni::motivo(&u.err, &comando)
            });
        };
        let r = Richiesta::get(p.url)
            .intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE))
            .tempo(Duration::from_secs(60))
            .tetto(TETTO);
        let mut dati: Vec<u8> = Vec::new();
        rete::scarica_su(&r, &mut dati, &mut |fatti, totale| {
            av(fatti, totale.unwrap_or(0));
            !ferma.richiesto()
        })
        .map_err(|e| ffmpeg::testo_rete(&e))?;
        let calcolato = Sha256::digest(&dati).iter().map(|b| format!("{b:02x}")).collect::<String>();
        if calcolato != p.sha256 {
            return Err(t("il file scaricato non corrisponde all'impronta: non installato"));
        }
        let programma = match p.tipo {
            Tipo::Eseguibile => dati,
            Tipo::Zip => dallo_zip(&dati, &self.eseguibile())?,
        };
        let c = self.cartella();
        fs::create_dir_all(&c).map_err(|e| e.to_string())?;
        let nuovo = c.join(format!("{}.nuovo", self.eseguibile()));
        let scritto = fs::File::create(&nuovo)
            .and_then(|mut f| f.write_all(&programma).and_then(|()| f.flush()))
            .and_then(|()| {
                rendi_eseguibile(&nuovo);
                fs::rename(&nuovo, c.join(self.eseguibile()))
            });
        if let Err(e) = scritto {
            let _ = fs::remove_file(&nuovo);
            return Err(e.to_string());
        }
        Ok(())
    }

    /// Toglie quello scaricato da Organizer; quello del sistema mai.
    pub fn togli(&self) -> Result<(), String> {
        let gestito = self.cartella().join(self.eseguibile());
        if !gestito.exists() {
            return Err(tf("Questo {0} non l'ha installato Master Organizer: non lo tocco.", &[&self.nome]));
        }
        fs::remove_file(&gestito).map_err(|e| tf("non riesco a togliere {0}: {1}", &[&gestito.display(), &e]))?;
        let _ = fs::remove_dir(self.cartella());
        Ok(())
    }
}

/// Dallo zip solo il file `nome` (in qualunque cartella), con un tetto.
pub fn dallo_zip(dati: &[u8], nome: &str) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipArchive::new(io::Cursor::new(dati)).map_err(|_| t("archivio non valido"))?;
    for i in 0..z.len() {
        let mut voce = z.by_index(i).map_err(|_| t("archivio non valido"))?;
        if !voce.is_file() {
            continue;
        }
        let percorso = voce.name().map(|n| n.replace('\\', "/")).unwrap_or_default();
        if percorso.rsplit('/').next() != Some(nome) {
            continue;
        }
        let mut fuori = Vec::new();
        let letti = (&mut voce).take(TETTO as u64 + 1).read_to_end(&mut fuori).map_err(|_| t("archivio non valido"))?;
        if letti > TETTO {
            return Err(t("archivio non valido"));
        }
        return Ok(fuori);
    }
    Err(tf("l'archivio non contiene {0}", &[&nome]))
}

#[cfg(unix)]
fn rendi_eseguibile(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn rendi_eseguibile(_p: &Path) {}

// --- i programmi --------------------------------------------------------------------------------------

fn pacchetto_tsmuxer(s: ambiente::Sistema, arch: &str) -> Option<Pacchetto> {
    match (s, arch) {
        (ambiente::Sistema::Windows, "x86_64") => Some(Pacchetto {
            url: "https://github.com/justdan96/tsMuxer/releases/download/2.7.0/tsMuxer-2.7.0-win64.zip",
            sha256: "e3cf117d2c6f01332188123641c63fe38ab9731ae7aa23645f6f9a261a7a301c",
            tipo: Tipo::Zip,
        }),
        (ambiente::Sistema::Linux, "x86_64") => Some(Pacchetto {
            url: "https://github.com/justdan96/tsMuxer/releases/download/2.7.0/tsMuxer-2.7.0-linux.zip",
            sha256: "ceaaa181ab70e201685b1e45260d337d1cbdb0aba1408d4fbc47e232a7e4c987",
            tipo: Tipo::Zip,
        }),
        (ambiente::Sistema::Mac, "aarch64") => Some(Pacchetto {
            url: "https://github.com/justdan96/tsMuxer/releases/download/2.7.0/tsMuxer-2.7.0-mac.zip",
            sha256: "bf90b608321f491b955fd9432000a8370c048e9c306e3a5833dfd75e5fa530e1",
            tipo: Tipo::Zip,
        }),
        _ => None,
    }
}

/// tsMuxer (github.com/justdan96/tsMuxer, Apache-2.0): Blu-ray (cartella BDMV o ISO).
pub const TSMUXER: Strumento = Strumento {
    nome: "tsMuxer",
    programma: "tsMuxeR",
    alias: &["tsmuxer"],
    pacchetto: pacchetto_tsmuxer,
    pacchetto_sistema: "",
};

fn pacchetto_cyanrip(s: ambiente::Sistema, arch: &str) -> Option<Pacchetto> {
    match (s, arch) {
        (ambiente::Sistema::Windows, "x86_64") => Some(Pacchetto {
            url: "https://github.com/cyanreg/cyanrip/releases/download/v0.9.3.1/cyanrip-win64.exe",
            sha256: "ea9075cad63ccecedfacefb8481c13b40d3ffb124a5c8c1bad7b408660a1c08d",
            tipo: Tipo::Eseguibile,
        }),
        _ => None,
    }
}

/// cyanrip (github.com/cyanreg/cyanrip, LGPL): legge i CD audio. Su Linux il pacchetto del
/// sistema; sul Mac non serve (il Finder mostra le tracce come file AIFF).
pub const CYANRIP: Strumento = Strumento {
    nome: "cyanrip",
    programma: "cyanrip",
    alias: &[],
    pacchetto: pacchetto_cyanrip,
    pacchetto_sistema: "cyanrip",
};

/// dvdauthor (GPL): DVD-Video. Solo pacchetto del sistema (Linux, Mac): per Windows non c'e'
/// una build affidabile.
pub const DVDAUTHOR: Strumento = Strumento {
    nome: "dvdauthor",
    programma: "dvdauthor",
    alias: &[],
    pacchetto: |_, _| None,
    pacchetto_sistema: "dvdauthor",
};

/// xorriso (GPL): immagini ISO e masterizzazione su Linux. Solo pacchetto del sistema.
pub const XORRISO: Strumento = Strumento {
    nome: "xorriso",
    programma: "xorriso",
    alias: &[],
    pacchetto: |_, _| None,
    pacchetto_sistema: "xorriso",
};

/// wodim (cdrkit, GPL): masterizza i CD audio su Linux. Solo pacchetto del sistema.
pub const WODIM: Strumento = Strumento {
    nome: "wodim",
    programma: "wodim",
    alias: &["cdrecord"],
    pacchetto: |_, _| None,
    pacchetto_sistema: "wodim",
};
