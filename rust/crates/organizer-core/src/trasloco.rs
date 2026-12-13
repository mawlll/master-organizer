// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Trasloco PC: l'elenco dei programmi installati in un file, da riaprire sul computer nuovo per
//! reinstallarli col gestore di pacchetti del sistema (winget, apt, dnf, zypper, pacman, Homebrew).
//!
//! Il file e' JSON leggibile, con solo nome, codice e versione dei programmi. Puo' arrivare da
//! chiunque: ogni codice si ricontrolla prima di finire in un comando.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::aggiorna::{self, installati::Installato};
use crate::base::{Errore, Esito};
use crate::lingua::{t, tf};
use crate::pacchetti_linux as pl;

/// La scritta che riconosce il file.
const FORMATO: &str = "organizer-trasloco";
/// Un elenco piu' grande di cosi' non e' un elenco.
const TETTO: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Programma {
    pub nome: String,
    pub id: String,
    #[serde(default)]
    pub versione: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Elenco {
    pub formato: String,
    /// winget, apt, dnf, zypper, pacman, brew: chi sa reinstallarli
    pub gestore: String,
    pub fatto_il: String,
    pub programmi: Vec<Programma>,
}

/// Il codice va bene per questo gestore (finisce in una riga di comando).
fn codice_ok(gestore: &str, id: &str) -> bool {
    if gestore == "winget" { aggiorna::id_winget_ok(id) } else { pl::nome_valido(gestore, id) }
}

/// Prepara l'elenco da salvare: solo i programmi che il gestore sa reinstallare. Restituisce anche
/// i nomi di quelli rimasti fuori (installati a mano: vanno rimessi a mano).
pub fn prepara(gestore: &str, installati: &[Installato]) -> (Elenco, Vec<String>) {
    let mut e = Elenco {
        formato: FORMATO.into(),
        gestore: gestore.into(),
        fatto_il: chrono::Local::now().format("%Y-%m-%d").to_string(),
        programmi: Vec::new(),
    };
    let mut fuori = Vec::new();
    for i in installati {
        if codice_ok(gestore, &i.id) && (gestore != "winget" || !arp(&i.id)) {
            if !e.programmi.iter().any(|p| p.id == i.id) {
                e.programmi.push(Programma { nome: i.nome.clone(), id: i.id.clone(), versione: i.versione.clone() });
            }
        } else {
            fuori.push(i.nome.clone());
        }
    }
    (e, fuori)
}

/// I codici che winget inventa per i programmi che non sono nel suo catalogo.
fn arp(id: &str) -> bool {
    id.starts_with("ARP\\") || id.starts_with("MSIX\\") || !id.contains('.') && !id.chars().all(|c| c.is_ascii_alphanumeric())
}

pub fn salva(e: &Elenco, file: &Path) -> Esito<()> {
    let testo = serde_json::to_string_pretty(e).map_err(|x| Errore::esecuzione(x.to_string()))?;
    fs::write(file, testo + "\n")?;
    Ok(())
}

/// Legge un elenco: le voci con un codice storto si scartano (contate).
pub fn leggi(file: &Path) -> Esito<(Elenco, usize)> {
    if fs::metadata(file)?.len() > TETTO {
        return Err(Errore::valore(t("non è un elenco di programmi di Master Organizer")));
    }
    let testo = fs::read_to_string(file)?;
    let mut e: Elenco = serde_json::from_str(testo.trim_start_matches('\u{feff}'))
        .ok()
        .filter(|e: &Elenco| e.formato == FORMATO)
        .ok_or_else(|| Errore::valore(t("non è un elenco di programmi di Master Organizer")))?;
    let prima = e.programmi.len();
    let gestore = e.gestore.clone();
    e.programmi.retain(|p| codice_ok(&gestore, &p.id));
    for p in &mut e.programmi {
        // il nome va a video: niente caratteri di controllo o che girano il testo
        p.nome = p.nome.chars().filter(|c| !c.is_control() && !bidi(*c)).take(200).collect();
        if p.nome.trim().is_empty() {
            p.nome.clone_from(&p.id);
        }
    }
    let scartati = prima - e.programmi.len();
    Ok((e, scartati))
}

fn bidi(c: char) -> bool {
    matches!(c as u32, 0x61C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
}

/// Il gestore di questo computer («» se non c'e').
pub fn gestore() -> String {
    if crate::ambiente::windows() { "winget".into() } else { pl::famiglia(None).unwrap_or("").to_string() }
}

/// Come comincia la riga dei pacchetti che non si sono potuti installare.
const NO: &str = "organizer-no:";

/// I pacchetti non installati, dalla risposta del comando unico di Linux.
pub fn non_riusciti(risposta: &str) -> Option<Vec<String>> {
    let r = risposta.lines().rev().find_map(|r| r.trim().strip_prefix(NO))?;
    Some(r.split_whitespace().map(String::from).collect())
}

/// Linux: una password sola. Prova tutti insieme; se uno non si trova (i gestori allora non
/// installano niente) li fa uno per uno e dice quali mancano.
fn comando_linux(gestore: &str, ids: &[String]) -> Esito<Vec<String>> {
    let uno = match gestore {
        "apt" => "export DEBIAN_FRONTEND=noninteractive; apt-get update; i() { apt-get install -y -- \"$@\"; }",
        "dnf" => "i() { dnf install -y -- \"$@\"; }",
        "zypper" => "i() { zypper --non-interactive install -- \"$@\"; }",
        "pacman" => "i() { pacman -S --needed --noconfirm -- \"$@\"; }",
        _ => return Err(Errore::valore(t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew"))),
    };
    let script = format!(
        "{uno}; i \"$@\" && exit 0; no=; for p in \"$@\"; do i \"$p\" || no=\"$no $p\"; done; \
         [ -z \"$no\" ] && exit 0; echo \"{NO}$no\"; exit 1"
    );
    let root = pl::comando(gestore, ids, None)?.first().is_none_or(|x| x != "pkexec");
    let mut c: Vec<String> = if root { Vec::new() } else { vec!["pkexec".into()] };
    c.extend(["/bin/sh".into(), "-c".into(), script, "organizer".into()]);
    c.extend(ids.iter().cloned());
    Ok(c)
}

/// I comandi che reinstallano i programmi scelti: uno per programma con winget e Homebrew (uno che
/// non va non ferma gli altri), uno solo per tutti su Linux, per chiedere la password una volta.
pub fn comandi(gestore_elenco: &str, ids: &[String]) -> Esito<Vec<Vec<String>>> {
    let qui = gestore();
    if qui.is_empty() {
        return Err(Errore::valore(t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew")));
    }
    if qui != gestore_elenco {
        return Err(Errore::valore(tf(
            "L'elenco è stato fatto con {0}, questo computer usa {1}: i programmi hanno codici diversi e vanno installati a mano.",
            &[&gestore_elenco, &qui],
        )));
    }
    if let Some(storto) = ids.iter().find(|i| !codice_ok(&qui, i)) {
        return Err(Errore::valore(tf("codice non valido: {0}", &[storto])));
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if qui == "winget" {
        let fisso = ["--accept-source-agreements", "--accept-package-agreements", "--disable-interactivity"];
        return Ok(ids
            .iter()
            .map(|i| ["winget", "install", "-e", "--id", i].into_iter().chain(fisso).map(String::from).collect())
            .collect());
    }
    if qui == "brew" {
        return ids.iter().map(|i| pl::comando(&qui, std::slice::from_ref(i), None)).collect();
    }
    Ok(vec![comando_linux(&qui, ids)?])
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::ambiente::Sistema;
    use crate::prova::Prova;

    fn inst(nome: &str, id: &str) -> Installato {
        Installato {
            nome: nome.into(),
            id: id.into(),
            versione: "1.0".into(),
            nuova: None,
            aggiornabile: false,
            rimovibile: true,
        }
    }

    #[test]
    fn salva_e_rilegge_solo_quello_che_si_reinstalla() {
        let p = Prova::nuova();
        let v = [
            inst("VLC", "VideoLAN.VLC"),
            inst("VLC bis", "VideoLAN.VLC"),
            inst("Fatto a mano", "ARP\\Machine\\X64\\{123}"),
            inst("Dallo Store", "MSIX\\Pippo_1.0"),
        ];
        let (e, fuori) = prepara("winget", &v);
        assert_eq!(e.programmi.len(), 1);
        assert_eq!(fuori, vec!["Fatto a mano", "Dallo Store"]);
        let f = p.d.join("elenco.json");
        salva(&e, &f).unwrap();
        assert_eq!(leggi(&f).unwrap(), (e, 0));
    }

    #[test]
    fn un_elenco_cattivo_non_passa() {
        let p = Prova::nuova();
        assert!(leggi(&p.file("a.json", "[]")).is_err());
        assert!(leggi(&p.file("b.json", r#"{"formato":"altro","gestore":"winget","fatto_il":"","programmi":[]}"#)).is_err());
        let f = p.file(
            "c.json",
            "{\"formato\":\"organizer-trasloco\",\"gestore\":\"winget\",\"fatto_il\":\"\",\"programmi\":[\
             {\"nome\":\"A\\u202e\\n\",\"id\":\"A.B\"},{\"nome\":\"x\",\"id\":\"A.B & calc\"},{\"nome\":\"y\",\"id\":\"--manifest\"}]}",
        );
        let (e, scartati) = leggi(&f).unwrap();
        assert_eq!((e.programmi.len(), scartati, e.programmi[0].nome.as_str()), (1, 2, "A"));
    }

    #[test]
    fn linux_dice_quali_non_si_trovano() {
        let _p = Prova::nuova();
        let ids = vec!["vlc".to_string(), "google-chrome-stable".to_string()];
        for g in ["apt", "dnf", "zypper", "pacman"] {
            let c = comando_linux(g, &ids).unwrap();
            assert_eq!(c[c.len() - 2..], ids[..]);
        }
        assert!(comando_linux("apt", &["a; rm".into()]).is_err());
        assert_eq!(non_riusciti("E: boh\norganizer-no: a b\n"), Some(vec!["a".into(), "b".into()]));
        assert_eq!(non_riusciti("tutto bene"), None);
        // lo script vero, con un gestore finto che non conosce «google-chrome-stable»
        #[cfg(unix)]
        {
            let script = comando_linux("pacman", &ids).unwrap().into_iter().find(|x| x.contains("i()")).unwrap();
            let finto = "pacman() { case \"$*\" in *google*) return 1;; *) echo \"messo $*\";; esac; }; ";
            let u = std::process::Command::new("/bin/sh").args(["-c", &format!("{finto}{script}"), "organizer"]).args(&ids).output().unwrap();
            let out = String::from_utf8(u.stdout).unwrap();
            assert!(out.contains("messo") && out.contains("vlc"), "{out}");
            assert_eq!(non_riusciti(&out), Some(vec!["google-chrome-stable".into()]));
        }
    }

    #[test]
    fn i_comandi_sono_del_gestore_giusto() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        let ids = vec!["VideoLAN.VLC".to_string(), "7zip.7zip".to_string()];
        let c = comandi("winget", &ids).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0][..5], ["winget", "install", "-e", "--id", "VideoLAN.VLC"]);
        assert!(comandi("winget", &["a;b".into()]).is_err());
        assert!(comandi("apt", &ids).unwrap_err().to_string().contains("apt"));
        assert!(comandi("winget", &[]).unwrap().is_empty());
    }
}
