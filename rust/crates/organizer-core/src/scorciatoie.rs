// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le scorciatoie da tastiera e i comandi da terminale piu' utili del sistema su cui si gira.
//! Una scorciatoia si puo' attivare da qui; i comandi si mostrano e si copiano soltanto.

use std::sync::Arc;
use std::time::Duration;

use crate::ambiente::Sistema;
use crate::lingua::{segna, t};
use crate::processo;

/// Come si attiva una scorciatoia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// Windows: i codici dei tasti, premuti in ordine e lasciati al contrario.
    Tasti(&'static [u16]),
    /// Mac: quello che System Events deve premere.
    Mac(&'static str),
    /// Linux con X11: i tasti come li scrive xdotool.
    X11(&'static str),
    /// Tasti che il sistema non accetta da un programma: il comando che fa la stessa cosa.
    Comando(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scorciatoia {
    pub tasti: &'static str,
    /// da tradurre a video
    pub cosa: &'static str,
    pub modo: Modo,
}

const fn s(tasti: &'static str, cosa: &'static str, modo: Modo) -> Scorciatoia {
    Scorciatoia { tasti, cosa, modo }
}

const APRI_FILE: &str = segna("Apri i file");
const IMPOSTAZIONI: &str = segna("Impostazioni del sistema");
const APPUNTI: &str = segna("Cronologia degli appunti");
const CATTURA: &str = segna("Cattura una parte dello schermo");
const ESEGUI: &str = segna("Avvia un programma scrivendone il nome");
const CERCA: &str = segna("Cerca nel computer");
const FINESTRE: &str = segna("Vedi tutte le finestre");
const DESKTOP: &str = segna("Mostra il desktop");
const BLOCCA: &str = segna("Blocca lo schermo");
const NOTIFICHE: &str = segna("Notifiche e calendario");
const SCHERMI: &str = segna("Schermi e proiettore");
const EMOJI: &str = segna("Emoji e simboli");
const ATTIVITA: &str = segna("Programmi in esecuzione");
const TERMINALE: &str = segna("Apri il terminale");
const CHIUDI: &str = segna("Chiudi a forza un programma");

const WIN: u16 = 0x5B;
const CTRL: u16 = 0x11;
const MAIUSC: u16 = 0x10;

const WINDOWS: &[Scorciatoia] = &[
    s("Win+E", APRI_FILE, Modo::Tasti(&[WIN, 0x45])),
    s("Win+I", IMPOSTAZIONI, Modo::Tasti(&[WIN, 0x49])),
    s("Win+S", CERCA, Modo::Tasti(&[WIN, 0x53])),
    s("Win+R", ESEGUI, Modo::Tasti(&[WIN, 0x52])),
    s("Win+V", APPUNTI, Modo::Tasti(&[WIN, 0x56])),
    s("Win+Shift+S", CATTURA, Modo::Tasti(&[WIN, MAIUSC, 0x53])),
    s("Win+.", EMOJI, Modo::Tasti(&[WIN, 0xBE])),
    s("Win+Tab", FINESTRE, Modo::Tasti(&[WIN, 0x09])),
    s("Win+D", DESKTOP, Modo::Tasti(&[WIN, 0x44])),
    s("Win+N", NOTIFICHE, Modo::Tasti(&[WIN, 0x4E])),
    s("Win+P", SCHERMI, Modo::Tasti(&[WIN, 0x50])),
    s("Ctrl+Shift+Esc", ATTIVITA, Modo::Tasti(&[CTRL, MAIUSC, 0x1B])),
    s("Win+L", BLOCCA, Modo::Comando(&["rundll32.exe", "user32.dll,LockWorkStation"])),
];

const MAC: &[Scorciatoia] = &[
    s("Cmd+Space", CERCA, Modo::Mac("key code 49 using command down")),
    s("Cmd+Shift+4", CATTURA, Modo::Mac("key code 21 using {command down, shift down}")),
    s("Ctrl+Cmd+Space", EMOJI, Modo::Mac("key code 49 using {control down, command down}")),
    s("Ctrl+\u{2191}", FINESTRE, Modo::Mac("key code 126 using control down")),
    s("F11", DESKTOP, Modo::Mac("key code 103")),
    s("Cmd+Option+Esc", CHIUDI, Modo::Mac("key code 53 using {command down, option down}")),
    s("Ctrl+Cmd+Q", BLOCCA, Modo::Mac("key code 12 using {control down, command down}")),
];

const LINUX: &[Scorciatoia] = &[
    s("Super", FINESTRE, Modo::X11("super")),
    s("Ctrl+Alt+T", TERMINALE, Modo::X11("ctrl+alt+t")),
    s("Alt+F2", ESEGUI, Modo::X11("alt+F2")),
    s("Super+D", DESKTOP, Modo::X11("super+d")),
    s("Print", CATTURA, Modo::X11("Print")),
    s("Super+L", BLOCCA, Modo::Comando(&["loginctl", "lock-session"])),
];

/// Un comando da terminale e a cosa serve (da tradurre a video).
pub type Comando = (&'static str, &'static str);

const RETI: &str = segna("Indirizzi e schede di rete");
const DNS: &str = segna("Svuota la memoria del DNS");
const PING: &str = segna("Controlla se la connessione risponde");
const PORTE: &str = segna("Connessioni e porte aperte");
const FERMA: &str = segna("Chiudi a forza un programma (al posto di 1234 il suo numero)");
const SPAZIO: &str = segna("Spazio libero sui dischi");
const CARTELLE: &str = segna("Quanto occupano le cartelle");
const PARTIZIONI: &str = segna("Dischi e partizioni");
const CONTROLLA_DISCO: &str = segna("Controlla il disco");
const AGGIORNA: &str = segna("Aggiorna tutti i programmi");
const RIAVVIA: &str = segna("Riavvia subito il computer");

const COMANDI_WINDOWS: &[Comando] = &[
    ("ipconfig /all", RETI),
    ("ipconfig /flushdns", DNS),
    ("ping 1.1.1.1", PING),
    ("netstat -ano", PORTE),
    ("tasklist", ATTIVITA),
    ("taskkill /PID 1234 /F", FERMA),
    ("systeminfo", segna("Dati del computer")),
    ("winget upgrade --all", AGGIORNA),
    ("chkdsk C: /scan", CONTROLLA_DISCO),
    ("sfc /scannow", segna("Controlla e ripara i file di sistema (da amministratore)")),
    ("DISM /Online /Cleanup-Image /RestoreHealth", segna("Ripara l'immagine di Windows (da amministratore)")),
    ("shutdown /r /t 0", RIAVVIA),
];

const COMANDI_MAC: &[Comando] = &[
    ("ifconfig", RETI),
    ("sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder", DNS),
    ("ping -c 4 1.1.1.1", PING),
    ("sudo lsof -i -P -n", PORTE),
    ("top -o cpu", ATTIVITA),
    ("kill -9 1234", FERMA),
    ("df -h", SPAZIO),
    ("du -sh *", CARTELLE),
    ("diskutil list", PARTIZIONI),
    ("diskutil verifyVolume /", CONTROLLA_DISCO),
    ("brew upgrade", AGGIORNA),
    ("softwareupdate -l", segna("Controlla gli aggiornamenti del sistema")),
    ("sudo shutdown -r now", RIAVVIA),
];

const COMANDI_LINUX: &[Comando] = &[
    ("ip a", RETI),
    ("ping -c 4 1.1.1.1", PING),
    ("ss -tulpn", PORTE),
    ("top", ATTIVITA),
    ("kill -9 1234", FERMA),
    ("df -h", SPAZIO),
    ("du -sh *", CARTELLE),
    ("lsblk", PARTIZIONI),
    ("free -h", segna("Memoria usata")),
    ("journalctl -p err -b", segna("Errori dall'ultimo avvio")),
    ("systemctl --failed", segna("Servizi che non sono partiti")),
    ("sudo apt update && sudo apt upgrade", AGGIORNA),
    ("sudo dnf upgrade", AGGIORNA),
    ("sudo pacman -Syu", AGGIORNA),
    ("sudo reboot", RIAVVIA),
];

pub fn elenco(sistema: Sistema) -> &'static [Scorciatoia] {
    match sistema {
        Sistema::Windows => WINDOWS,
        Sistema::Mac => MAC,
        Sistema::Linux => LINUX,
    }
}

pub fn comandi(sistema: Sistema) -> &'static [Comando] {
    match sistema {
        Sistema::Windows => COMANDI_WINDOWS,
        Sistema::Mac => COMANDI_MAC,
        Sistema::Linux => COMANDI_LINUX,
    }
}

/// Nei collaudi i tasti non si premono davvero.
pub type AttivaFinto = Arc<dyn Fn(&Scorciatoia) -> Result<(), String> + Send + Sync>;

/// Si fa in un attimo? Le altre lanciano un programma, che puo' anche aspettare un permesso.
pub fn immediata(cosa: &Scorciatoia) -> bool {
    matches!(cosa.modo, Modo::Tasti(_))
}

/// Fa quello che farebbero quei tasti.
pub fn attiva(cosa: &Scorciatoia) -> Result<(), String> {
    if let Some(finto) = crate::innesto!("scorciatoie.attiva", AttivaFinto) {
        return finto(cosa);
    }
    match cosa.modo {
        Modo::Tasti(tasti) => premi(tasti),
        // la prima volta il Mac chiede il permesso, e aspetta la risposta
        Modo::Mac(tasti) => lancia(&["osascript", "-e", &format!("tell application \"System Events\" to {tasti}")], 120),
        Modo::X11(tasti) => {
            let wayland = crate::ambiente::variabile_piena("WAYLAND_DISPLAY").is_some();
            if wayland || processo::trova("xdotool").is_none() {
                return Err(t("serve xdotool, e su Wayland non si può: premi i tasti"));
            }
            lancia(&["xdotool", "key", "--clearmodifiers", tasti], 10)
        }
        Modo::Comando(comando) => lancia(comando, 10),
    }
}

fn lancia(comando: &[&str], secondi: u64) -> Result<(), String> {
    let u = processo::esegui(comando, Some(Duration::from_secs(secondi))).map_err(|e| e.to_string())?;
    if u.riuscito() { Ok(()) } else { Err(u.err.trim().chars().take(200).collect()) }
}

#[cfg(windows)]
fn premi(tasti: &[u16]) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    };
    let tasto = |&codice: &u16, modo: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: codice, wScan: 0, dwFlags: modo, time: 0, dwExtraInfo: 0 } },
    };
    let mut colpi: Vec<INPUT> = tasti.iter().map(|c| tasto(c, 0)).collect();
    colpi.extend(tasti.iter().rev().map(|c| tasto(c, KEYEVENTF_KEYUP)));
    // SAFETY: `colpi` e' un vettore di INPUT da tastiera ben formati, con la loro misura.
    let passati = unsafe { SendInput(colpi.len() as u32, colpi.as_ptr(), size_of::<INPUT>() as i32) };
    if passati as usize == colpi.len() { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}

#[cfg(not(windows))]
fn premi(_tasti: &[u16]) -> Result<(), String> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported).to_string())
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn ogni_sistema_ha_le_sue_e_nessuna_si_ripete() {
        for sistema in [Sistema::Windows, Sistema::Mac, Sistema::Linux] {
            let mut tasti: Vec<&str> = elenco(sistema).iter().map(|x| x.tasti).collect();
            let mut scritti: Vec<&str> = comandi(sistema).iter().map(|c| c.0).collect();
            let quanti = (tasti.len(), scritti.len());
            tasti.sort_unstable();
            tasti.dedup();
            scritti.sort_unstable();
            scritti.dedup();
            assert!(quanti.0 >= 6 && quanti.1 >= 12);
            assert_eq!((tasti.len(), scritti.len()), quanti);
            for x in elenco(sistema) {
                let suo = match x.modo {
                    Modo::Tasti(_) => sistema == Sistema::Windows,
                    Modo::Mac(_) => sistema == Sistema::Mac,
                    Modo::X11(_) => sistema == Sistema::Linux,
                    Modo::Comando(_) => true,
                };
                assert!(suo, "{}", x.tasti);
            }
        }
    }
}
