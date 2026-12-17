// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi esterni che Organizer non scarica da solo (Ghostscript, 7-Zip) ma sa installare e
//! aggiornare col gestore del sistema: winget su Windows, Homebrew sul Mac, apt o pacman su
//! Linux. Un pulsante nella sezione che li usa lancia il comando e rilegge dove sta il programma.

use std::io;
use std::path::PathBuf;

use crate::base::Ferma;
use crate::{ambiente, pacchetti_linux, processo, t, tf};

/// Dove si installa Homebrew, mostrato quando manca.
pub const SITO_HOMEBREW: &str = "https://brew.sh";

/// Un programma esterno: nomi del pacchetto per ogni gestore e come si trova.
pub struct Esterno {
    pub nome: &'static str,
    pub id_winget: &'static str,
    pub brew: &'static str,
    pub apt: &'static str,
    pub pacman: &'static str,
    /// dnf e zypper
    pub rpm: &'static str,
}

/// Ghostscript: serve a PDF e fumetti.
pub static GHOSTSCRIPT: Esterno = Esterno {
    nome: "Ghostscript",
    id_winget: "ArtifexSoftware.GhostScript",
    brew: "ghostscript",
    apt: "ghostscript",
    pacman: "ghostscript",
    rpm: "ghostscript",
};

/// 7-Zip: serve ad Archivi per 7z e rar.
pub static SETTE_ZIP: Esterno = Esterno {
    nome: "7-Zip",
    id_winget: "7zip.7zip",
    brew: "sevenzip",
    apt: "p7zip-full",
    pacman: "p7zip",
    rpm: "7zip",
};

/// WinRAR (UnRAR su Mac e Linux): apre i rar quando manca 7-Zip. WinRAR e' a pagamento dopo la
/// prova, UnRAR gratuito; su Debian e Ubuntu il pacchetto sta nei depositi «non-free»/«multiverse».
pub static WINRAR: Esterno = Esterno {
    nome: "WinRAR",
    id_winget: "RARLab.WinRAR",
    brew: "rar",
    apt: "unrar",
    pacman: "unrar",
    rpm: "unrar",
};

impl Esterno {
    /// Il comando che installa (o, con `aggiorna`, aggiorna) il programma; `Err` con il perche' se
    /// su questo computer non si puo' (Homebrew assente, sistema non supportato).
    pub fn comando(&self, aggiorna: bool) -> Result<Vec<String>, String> {
        if ambiente::windows() {
            let verbo = if aggiorna { "upgrade" } else { "install" };
            return Ok([
                "winget",
                verbo,
                "-e",
                "--id",
                self.id_winget,
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--disable-interactivity",
            ]
            .map(String::from)
            .to_vec());
        }
        if ambiente::mac() {
            let Some(brew) = pacchetti_linux::brew() else {
                return Err(tf("Manca Homebrew: installalo da {0} e riprova.", &[&SITO_HOMEBREW]));
            };
            let verbo = if aggiorna { "upgrade" } else { "install" };
            return Ok(vec![brew, verbo.to_string(), self.brew.to_string()]);
        }
        let fam = pacchetti_linux::famiglia(None)
            .ok_or_else(|| t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew"))?;
        let nome = match fam {
            "pacman" => self.pacman,
            "dnf" | "zypper" => self.rpm,
            _ => self.apt,
        };
        // apt-get install, dnf/zypper install e pacman -S aggiornano anche quello che c'e' gia'
        pacchetti_linux::comando(fam, &[nome], None).map_err(|e| e.to_string())
    }

    /// Lancia il comando. Puo' chiedere la password o il permesso di amministratore. Riuscito =
    /// il comando e' finito bene, o (solo installando) il programma adesso si trova (`trova`: anche
    /// se il gestore ha dato un avviso). Aggiornando il programma c'era gia': conta solo l'esito.
    pub fn installa(&self, aggiorna: bool, ferma: &Ferma, trova: &dyn Fn() -> Option<PathBuf>) -> Result<(), String> {
        let comando = self.comando(aggiorna)?;
        let u = processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |_| {}).map_err(|e| {
            if e.kind() == io::ErrorKind::Interrupted { t("fermato dall'utente") } else { e.to_string() }
        })?;
        if u.riuscito() || (!aggiorna && trova().is_some()) || u.codice.is_some_and(|c| gia_a_posto(c, aggiorna)) {
            return Ok(());
        }
        // winget scrive i suoi errori sull'uscita normale, non su quella degli errori
        Err(motivo(if u.err.trim().is_empty() { &u.out } else { &u.err }, &comando))
    }
}

/// Codici di winget che non sono errori: «nessun aggiornamento disponibile» (aggiornando) e
/// «pacchetto gia' installato» (installando). Il programma e' gia' come lo si voleva.
pub fn gia_a_posto(codice: i32, aggiorna: bool) -> bool {
    const NESSUN_AGGIORNAMENTO: i32 = -1_978_335_189; // 0x8A15002B
    const GIA_INSTALLATO: i32 = -1_978_335_135; // 0x8A150061
    codice == if aggiorna { NESSUN_AGGIORNAMENTO } else { GIA_INSTALLATO }
}

/// Perche' un'installazione non e' riuscita: l'ultima riga d'errore del gestore di pacchetti
/// (al massimo 300 caratteri), oppure «<programma>: errore» se non ha scritto niente. Senza il
/// prefisso «installazione non riuscita»: lo mette la finestra, una volta sola.
pub fn motivo(err: &str, comando: &[String]) -> String {
    match err.lines().rev().find(|r| !r.trim().is_empty()) {
        Some(r) => r.trim().chars().take(300).collect(),
        None => tf("{0}: errore", &[&comando.first().map(String::as_str).unwrap_or_default()]),
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::ambiente::Sistema;
    use crate::prova::Prova;

    #[test]
    fn windows_usa_winget_con_installa_e_aggiorna() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        let c = GHOSTSCRIPT.comando(false).unwrap();
        assert_eq!(&c[..5], ["winget", "install", "-e", "--id", "ArtifexSoftware.GhostScript"]);
        assert!(c.contains(&"--disable-interactivity".to_string()));
        assert_eq!(SETTE_ZIP.comando(true).unwrap()[1], "upgrade");
    }

    #[test]
    fn winget_gia_a_posto_non_e_un_errore() {
        assert!(gia_a_posto(0x8A15002Bu32.cast_signed(), true));
        assert!(!gia_a_posto(0x8A15002Bu32.cast_signed(), false));
        assert!(gia_a_posto(0x8A150061u32.cast_signed(), false));
        assert!(!gia_a_posto(1, true) && !gia_a_posto(-1, false));
    }

    #[test]
    fn il_mac_usa_homebrew_e_senza_dice_dove_prenderlo() {
        let p = Prova::nuova();
        p.sistema(Sistema::Mac);
        p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
        assert_eq!(GHOSTSCRIPT.comando(false).unwrap(), ["/opt/homebrew/bin/brew", "install", "ghostscript"]);
        assert_eq!(SETTE_ZIP.comando(true).unwrap(), ["/opt/homebrew/bin/brew", "upgrade", "sevenzip"]);
        p.innesta("pacchetti_linux.brew", None::<String>);
        let e = GHOSTSCRIPT.comando(false).unwrap_err();
        assert!(e.contains(SITO_HOMEBREW), "{e}");
    }

    #[test]
    fn installa_lancia_il_comando_e_riesce_se_il_programma_compare() {
        use crate::processo::{RigheFinto, Uscita};
        use std::sync::{Arc, Mutex};
        let p = Prova::nuova();
        p.sistema(Sistema::Mac);
        p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
        let visti = Arc::new(Mutex::new(Vec::new()));
        let v = visti.clone();
        p.innesta(
            "processo.righe",
            Arc::new(move |c: &[String]| {
                v.lock().unwrap().push(c.to_vec());
                Ok((vec![], Uscita { codice: Some(1), err: "Error: boom\n".into(), ..Default::default() }))
            }) as RigheFinto,
        );
        let e = GHOSTSCRIPT.installa(false, &Ferma::default(), &|| None).unwrap_err();
        assert!(e.contains("boom"), "{e}");
        // aggiornare un programma che c'e' gia' non e' «riuscito» se il comando fallisce
        let c = || Some(PathBuf::from("/opt/homebrew/bin/gs"));
        assert!(GHOSTSCRIPT.installa(true, &Ferma::default(), &c).is_err());
        assert!(GHOSTSCRIPT.installa(false, &Ferma::default(), &c).is_ok());
        assert_eq!(visti.lock().unwrap()[0], ["/opt/homebrew/bin/brew", "install", "ghostscript"]);
    }
}
