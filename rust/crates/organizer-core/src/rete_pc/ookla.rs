// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La prova di velocita' con Speedtest di Ookla, attraverso il suo programma ufficiale da riga di
//! comando. Non e' software libero e non si puo' ridistribuire: si usa quello installato dal
//! sistema, o lo si installa dalla fonte ufficiale dopo un si'. La sua licenza (uso personale) e
//! la sua informativa le accetta chi avvia la prova, dalla domanda che la precede.

use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::velocita::{Avanti, Fase, Prova};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::{ambiente, processo};

pub const ID_WINGET: &str = "Ookla.Speedtest.CLI";
/// La pagina ufficiale del programma, per i sistemi senza winget.
pub const PAGINA: &str = "https://www.speedtest.net/apps/cli";
pub const LICENZA: &str = "https://www.speedtest.net/about/eula";
pub const INFORMATIVA: &str = "https://www.speedtest.net/about/privacy";
const RISULTATI: &str = "https://www.speedtest.net/result/";

/// Il programma di Ookla, se c'e'. «speedtest» e' anche il nome di un programma diverso, non di
/// Ookla e con altri argomenti: si chiede a ognuno chi e'. Lancia programmi: mai nel filo della finestra.
pub fn trova() -> Option<PathBuf> {
    if crate::innesto!("processo.trova", processo::TrovaFinto).is_some() {
        return processo::trova("speedtest");
    }
    candidati().into_iter().find(|p| {
        let chi = processo::esegui(&[&p.display().to_string(), "--version"], Some(Duration::from_secs(10)));
        chi.is_ok_and(|u| di_ookla(&u.out))
    })
}

fn di_ookla(versione: &str) -> bool {
    versione.contains("Speedtest by Ookla")
}

/// Dove puo' stare: dove lo mette winget (una finestra aperta da prima dell'installazione ha
/// ancora il PATH vecchio), poi il PATH.
fn candidati() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(dati) = ambiente::variabile_piena("LOCALAPPDATA").filter(|_| ambiente::windows()) {
        let base = PathBuf::from(dati).join("Microsoft").join("WinGet");
        v.push(base.join("Links").join("speedtest.exe"));
        let pacchetti = std::fs::read_dir(base.join("Packages")).into_iter().flatten().flatten();
        v.extend(pacchetti.filter(|d| d.file_name().to_string_lossy().starts_with(ID_WINGET)).map(|d| d.path().join("speedtest.exe")));
        v.retain(|p| p.is_file());
    }
    v.extend(processo::trova_tutti("speedtest"));
    v
}

/// Installa il programma con winget (solo Windows).
pub fn installa(ferma: &Ferma) -> Result<(), String> {
    let comando: Vec<String> = [
        "winget",
        "install",
        "-e",
        "--id",
        ID_WINGET,
        "--accept-source-agreements",
        "--accept-package-agreements",
        "--disable-interactivity",
    ]
    .map(String::from)
    .to_vec();
    let u = processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |_| {}).map_err(|e| {
        if e.kind() == io::ErrorKind::Interrupted { t("fermato dall'utente") } else { e.to_string() }
    })?;
    if u.riuscito() || trova().is_some() { Ok(()) } else { Err(crate::esterni::motivo(&u.err, &comando)) }
}

/// Misura ritardo, scaricamento e caricamento col server Ookla piu' vicino (circa mezzo minuto).
pub fn prova(ferma: &Ferma, avanti: Avanti) -> Esito<Prova> {
    if let Some(finta) = crate::innesto!("rete_pc.prova", Result<Prova, String>) {
        return finta.map_err(Errore::valore);
    }
    if ambiente::senza_rete() {
        return Err(Errore::valore(t("la rete è spenta (ORGANIZER_SENZA_RETE)")));
    }
    let assente = || Errore::valore(t("Speedtest di Ookla non è installato"));
    let programma = trova().ok_or_else(assente)?.display().to_string();
    avanti(Fase::Ritardo, 0.0);
    let comando = [
        &programma,
        "--format=jsonl",
        "--progress=yes",
        "--progress-update-interval=200",
        "--accept-license",
        "--accept-gdpr",
    ]
    .map(String::from);
    let (mut esito, mut errore) = (None, String::new());
    let u = processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |r| match analizza(r) {
        Some(Riga::Avanti(fase, quanto)) => avanti(fase, quanto),
        Some(Riga::Fine(p)) => esito = Some(*p),
        Some(Riga::Errore(e)) => errore = e,
        None => {}
    });
    match u {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(Errore::Annullato),
        Err(e) => Err(e.into()),
        Ok(_) if errore.is_empty() => {
            esito.ok_or_else(|| Errore::valore(t("Speedtest non ha dato un risultato: controlla la connessione")))
        }
        Ok(_) => esito.ok_or_else(|| Errore::valore(errore)),
    }
}

/// Una riga scritta dal programma.
#[derive(Debug, PartialEq)]
enum Riga {
    Avanti(Fase, f64),
    Fine(Box<Prova>),
    Errore(String),
}

/// Un testo venuto da fuori, buono da mostrare: corto e senza caratteri di controllo.
fn pulito(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(80).collect()
}

fn analizza(riga: &str) -> Option<Riga> {
    let v: Value = serde_json::from_str(riga.trim()).ok()?;
    // la banda e' in byte al secondo
    let banda = |verso: &str| v[verso]["bandwidth"].as_f64().filter(|b| b.is_finite() && *b >= 0.0).unwrap_or(0.0);
    Some(match v["type"].as_str()? {
        "ping" => Riga::Avanti(Fase::Ritardo, 0.0),
        "download" => Riga::Avanti(Fase::Giu, banda("download")),
        "upload" => Riga::Avanti(Fase::Su, banda("upload")),
        "log" if v["level"] == "error" => Riga::Errore(pulito(&v["message"])),
        "result" => {
            let byte = |verso: &str| v[verso]["bytes"].as_u64().unwrap_or(0);
            let ip = pulito(&v["interface"]["externalIp"]);
            let pagina = pulito(&v["result"]["url"]);
            let server: Vec<String> =
                [&v["server"]["name"], &v["server"]["location"]].into_iter().map(pulito).filter(|s| !s.is_empty()).collect();
            Riga::Fine(Box::new(Prova {
                ritardo: v["ping"]["latency"].as_f64(),
                giu: banda("download"),
                su: banda("upload"),
                ip: if ip.parse::<IpAddr>().is_ok() { ip } else { String::new() },
                paese: pulito(&v["isp"]),
                usati: byte("download").saturating_add(byte("upload")),
                server: server.join(", "),
                pagina: if pagina.starts_with(RISULTATI) { pagina } else { String::new() },
            }))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn legge_l_avanzamento_e_il_risultato() {
        let giu = r#"{"type":"download","download":{"bandwidth":1412927,"bytes":1275556,"progress":0.06}}"#;
        assert_eq!(analizza(giu), Some(Riga::Avanti(Fase::Giu, 1_412_927.0)));
        let fine = r#"{"type":"result","ping":{"latency":54.2},"download":{"bandwidth":3000,"bytes":10},"upload":{"bandwidth":2000,"bytes":5},"isp":"Linea","interface":{"externalIp":"192.0.2.9"},"server":{"name":"Uno","location":"Roma"},"result":{"url":"https://www.speedtest.net/result/c/abc"}}"#;
        let Some(Riga::Fine(p)) = analizza(fine) else { panic!("niente risultato") };
        assert_eq!((p.ritardo, p.giu, p.su, p.usati), (Some(54.2), 3000.0, 2000.0, 15));
        assert_eq!((p.ip.as_str(), p.paese.as_str(), p.server.as_str()), ("192.0.2.9", "Linea", "Uno, Roma"));
        assert_eq!(p.pagina, "https://www.speedtest.net/result/c/abc");
    }

    #[test]
    fn riconosce_il_programma_di_ookla() {
        assert!(di_ookla("Speedtest by Ookla 1.2.0.84 (ea6b6773cf) Linux/x86_64"));
        assert!(!di_ookla("speedtest-cli 2.1.3\nPython 3.12"));
    }

    #[test]
    fn quello_che_non_ha_senso_non_si_crede() {
        let fine = r#"{"type":"result","interface":{"externalIp":"<b>"},"result":{"url":"https://altro.example/x"}}"#;
        let Some(Riga::Fine(p)) = analizza(fine) else { panic!("niente risultato") };
        assert_eq!((p.ip.as_str(), p.pagina.as_str(), p.giu), ("", "", 0.0));
        assert_eq!(analizza("non e' json"), None);
        let e = r#"{"type":"log","level":"error","message":"Cannot open socket\n"}"#;
        assert_eq!(analizza(e), Some(Riga::Errore("Cannot open socket".into())));
    }
}
