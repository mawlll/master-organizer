// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'avviso del sistema operativo (in basso a destra su Windows, in alto a destra sul Mac) quando
//! finisce un lavoro lungo. Nessuna libreria in piu': lo manda il programma del sistema
//! (PowerShell, osascript, notify-send). Titolo e testo passano come argomenti o variabili
//! d'ambiente, mai dentro il testo di un comando: un nome di file strano non diventa codice.

use std::time::Duration;

use crate::ambiente::{self, Sistema};
use crate::processo;

/// Lo script di PowerShell: legge titolo e testo dalle variabili, li mette in un avviso di Windows.
const SCRIPT_WINDOWS: &str = concat!(
    "$x=[Security.SecurityElement]::Escape($env:ORG_TITOLO);",
    "$y=[Security.SecurityElement]::Escape($env:ORG_TESTO);",
    "[void][Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime];",
    "[void][Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime];",
    "$d=New-Object Windows.Data.Xml.Dom.XmlDocument;",
    "$d.LoadXml(\"<toast><visual><binding template='ToastGeneric'><text>$x</text><text>$y</text></binding></visual></toast>\");",
    "$a='{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe';",
    "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($a).Show([Windows.UI.Notifications.ToastNotification]::new($d))"
);

/// Il comando e le variabili d'ambiente per mandare l'avviso su questo sistema.
pub fn comando(titolo: &str, testo: &str) -> (Vec<String>, Vec<(String, Option<String>)>) {
    let titolo: String = titolo.chars().filter(|c| !c.is_control()).take(80).collect();
    let testo: String = testo.chars().filter(|c| !c.is_control()).take(200).collect();
    match ambiente::sistema() {
        Sistema::Windows => (
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", SCRIPT_WINDOWS].map(String::from).to_vec(),
            vec![("ORG_TITOLO".into(), Some(titolo)), ("ORG_TESTO".into(), Some(testo))],
        ),
        Sistema::Mac => (
            vec![
                "osascript".into(),
                "-e".into(),
                "on run argv".into(),
                "-e".into(),
                "display notification (item 2 of argv) with title (item 1 of argv)".into(),
                "-e".into(),
                "end run".into(),
                titolo,
                testo,
            ],
            Vec::new(),
        ),
        Sistema::Linux => (vec!["notify-send".into(), "--".into(), titolo, testo], Vec::new()),
    }
}

/// Manda l'avviso in un filo a parte (non ferma la finestra); se non riesce, pazienza.
pub fn manda(titolo: &str, testo: &str) {
    let (titolo, testo) = (titolo.to_string(), testo.to_string());
    std::thread::spawn(move || {
        manda_ora(&titolo, &testo);
    });
}

/// Manda l'avviso e aspetta: false = il sistema non l'ha preso.
pub fn manda_ora(titolo: &str, testo: &str) -> bool {
    let (c, env) = comando(titolo, testo);
    let inizio = std::time::Instant::now();
    processo::esegui_a_righe_con(&c, &env, &|| inizio.elapsed() > Duration::from_secs(20), &mut |_| {})
        .is_ok_and(|u| u.riuscito())
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn testo_mai_dentro_il_comando() {
        let p = Prova::nuova();
        let cattivo = "a'; rm -rf / ; \"$(x)\n<b>";
        p.sistema(Sistema::Windows);
        let (c, env) = comando("Master Organizer", cattivo);
        assert!(!c.iter().any(|a| a.contains("rm -rf")));
        assert_eq!(env[1].1.as_deref(), Some("a'; rm -rf / ; \"$(x)<b>")); // a capo tolto
        p.sistema(Sistema::Mac);
        let (c, _) = comando("T", cattivo);
        assert_eq!(c[c.len() - 2], "T");
        assert!(c[4].starts_with("display notification (item 2"));
        p.sistema(Sistema::Linux);
        let (c, _) = comando("T", "x");
        assert_eq!(c, ["notify-send", "--", "T", "x"]);
    }
}
