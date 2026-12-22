// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Avvia all'accensione del computer»: Organizer parte da solo all'accesso dell'utente, con
//! l'argomento [`ARGOMENTO`]. Se in quel momento non c'e' nessuna automazione accesa se ne va
//! subito; se c'e', resta nell'area di notifica (vedi il programma). Si registra solo per
//! l'utente che lo chiede, mai per tutto il computer.
//!
//! Windows: voce `Run` dell'utente (`reg`). Linux: file `.desktop` in `autostart`. Mac: agente
//! launchd dell'utente (parte al prossimo accesso, non subito).

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::ambiente::{self, Sistema};
use crate::base::{Errore, Esito};
use crate::processo;

/// L'argomento con cui parte da solo.
pub const ARGOMENTO: &str = "--sistema";
const CHIAVE_RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NOME_VOCE: &str = "Organizer";
const ETICHETTA: &str = "space.multiutility.organizer.avvio";

/// Il comando che il sistema lancia all'accensione: questo programma + `--sistema`.
fn comando_avvio() -> Vec<String> {
    let mut c = crate::pianifica::avvio_exe();
    c.push(ARGOMENTO.to_string());
    c
}

fn cartella_autostart() -> PathBuf {
    let base = ambiente::variabile_piena("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| ambiente::casa().join(".config"));
    base.join("autostart")
}

fn file_linux() -> PathBuf {
    cartella_autostart().join("organizer.desktop")
}

fn file_mac() -> PathBuf {
    ambiente::casa().join("Library").join("LaunchAgents").join(format!("{ETICHETTA}.plist"))
}

/// Una riga di `.desktop` o un argomento: tra virgolette, con `\` e `"` protetti.
fn tra_virgolette(testo: &str) -> String {
    let mut s = String::from("\"");
    for c in testo.chars() {
        if matches!(c, '"' | '\\' | '`' | '$') {
            s.push('\\');
        }
        // nei .desktop «%» apre un codice di campo: quello vero si raddoppia
        if c == '%' {
            s.push('%');
        }
        s.push(c);
    }
    s.push('"');
    s
}

/// Il testo del `.desktop` di Linux.
pub fn testo_desktop(comando: &[String]) -> String {
    let exec: Vec<String> = comando.iter().map(|c| tra_virgolette(c)).collect();
    format!(
        "[Desktop Entry]\nType=Application\nName=Master Organizer\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec.join(" ")
    )
}

fn xml(testo: &str) -> String {
    testo.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Il testo del plist di launchd. `AbandonProcessGroup`: i widget che riapre restano quando lui se ne va.
pub fn testo_plist(comando: &[String]) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n");
    s.push_str(&format!("\t<key>Label</key>\n\t<string>{ETICHETTA}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n"));
    for c in comando {
        s.push_str(&format!("\t\t<string>{}</string>\n", xml(c)));
    }
    s.push_str("\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>AbandonProcessGroup</key>\n\t<true/>\n</dict>\n</plist>\n");
    s
}

/// Il valore della voce `Run` di Windows: programma e argomento, con le virgolette.
pub fn valore_run(comando: &[String]) -> String {
    comando.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(" ")
}

fn lancia(cmd: &[&str]) -> io::Result<processo::Uscita> {
    let c: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    processo::esegui_con(&c, &processo::Opzioni { attesa: Some(std::time::Duration::from_secs(30)), ..Default::default() })
}

/// E' acceso: la voce c'e' per questo utente?
pub fn attivo() -> bool {
    match ambiente::sistema() {
        Sistema::Windows => lancia(&["reg", "query", CHIAVE_RUN, "/v", NOME_VOCE]).is_ok_and(|u| u.riuscito()),
        Sistema::Linux => file_linux().is_file(),
        Sistema::Mac => file_mac().is_file(),
    }
}

/// Accende o spegne. Spegnere una voce che non c'e' non e' un errore.
pub fn imposta(si: bool) -> Esito<()> {
    match ambiente::sistema() {
        Sistema::Windows => {
            let u = if si {
                let valore = valore_run(&comando_avvio());
                lancia(&["reg", "add", CHIAVE_RUN, "/v", NOME_VOCE, "/t", "REG_SZ", "/d", &valore, "/f"])?
            } else if !attivo() {
                return Ok(());
            } else {
                lancia(&["reg", "delete", CHIAVE_RUN, "/v", NOME_VOCE, "/f"])?
            };
            if u.riuscito() {
                Ok(())
            } else {
                Err(Errore::Io(io::Error::other(format!("{}{}", u.err.trim(), u.out.trim()))))
            }
        }
        Sistema::Linux => scrivi_o_togli(file_linux(), si.then(|| testo_desktop(&comando_avvio()))),
        Sistema::Mac => scrivi_o_togli(file_mac(), si.then(|| testo_plist(&comando_avvio()))),
    }
}

/// Linux e Mac: la voce scritta da una versione di prima si riscrive com'e' adesso, se e' cambiata.
/// Chi non l'ha accesa resta senza. Mai un errore: ci si riprova al prossimo avvio.
pub fn rinfresca() {
    let (file, testo) = match ambiente::sistema() {
        Sistema::Windows => return,
        Sistema::Linux => (file_linux(), testo_desktop(&comando_avvio())),
        Sistema::Mac => (file_mac(), testo_plist(&comando_avvio())),
    };
    // solo se accende proprio questo programma: una seconda copia non ruba il posto alla prima
    let comando = comando_avvio();
    let mio = comando.first().map(|c| if ambiente::mac() { xml(c) } else { tra_virgolette(c) }).unwrap_or_default();
    if fs::read_to_string(&file).is_ok_and(|t| t != testo && t.contains(&mio) && t.contains(ARGOMENTO)) {
        let _ = scrivi_o_togli(file, Some(testo));
    }
}

fn scrivi_o_togli(file: PathBuf, testo: Option<String>) -> Esito<()> {
    match testo {
        Some(t) => {
            if let Some(d) = file.parent() {
                fs::create_dir_all(d)?;
            }
            fs::write(&file, t)?;
        }
        None => match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        },
    }
    Ok(())
}

#[cfg(test)]
mod prove;
