// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::fs;
use std::sync::{Arc, Mutex};

use super::*;
use crate::processo::{EseguiFinto, Opzioni, Uscita};
use crate::prova::Prova;

fn comando() -> Vec<String> {
    vec!["/opt/Master Organizer/organizer".to_string(), ARGOMENTO.to_string()]
}

#[test]
fn i_testi_hanno_il_comando_giusto() {
    let d = testo_desktop(&comando());
    assert!(d.contains("Exec=\"/opt/Master Organizer/organizer\" \"--sistema\"\n"), "{d}");
    assert!(d.starts_with("[Desktop Entry]\n"));
    let p = testo_plist(&["/a&b/organizer".to_string(), ARGOMENTO.to_string()]);
    assert!(p.contains("<string>/a&amp;b/organizer</string>") && p.contains("<string>--sistema</string>"));
    assert!(p.contains("<key>RunAtLoad</key>\n\t<true/>"));
    assert_eq!(valore_run(&comando()), "\"/opt/Master Organizer/organizer\" \"--sistema\"");
    assert_eq!(tra_virgolette("a\"b$c"), "\"a\\\"b\\$c\"");
}

#[test]
fn linux_scrive_e_toglie_il_file() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    p.casa(&p.d);
    p.ambiente("XDG_CONFIG_HOME", None);
    p.innesta("pianifica.avvio", vec!["/usr/bin/organizer".to_string()]);
    assert!(!attivo());
    imposta(true).unwrap();
    assert!(attivo());
    let t = fs::read_to_string(p.d.join(".config/autostart/organizer.desktop")).unwrap();
    assert!(t.contains("Exec=\"/usr/bin/organizer\" \"--sistema\""), "{t}");
    imposta(false).unwrap();
    assert!(!attivo());
    imposta(false).unwrap(); // gia' spento: nessun errore
}

#[test]
fn mac_scrive_l_agente() {
    let p = Prova::nuova();
    p.sistema(Sistema::Mac);
    p.casa(&p.d);
    p.innesta("pianifica.avvio", vec!["/Applications/Master Organizer.app/Contents/MacOS/organizer".to_string()]);
    imposta(true).unwrap();
    assert!(p.d.join("Library/LaunchAgents/space.multiutility.organizer.avvio.plist").is_file());
    assert!(attivo());
    // quello di una versione vecchia si aggiorna; spento resta spento
    let f = p.d.join("Library/LaunchAgents/space.multiutility.organizer.avvio.plist");
    let nuovo = fs::read_to_string(&f).unwrap();
    assert!(nuovo.contains("<key>AbandonProcessGroup</key>\n\t<true/>"));
    fs::write(&f, nuovo.replace("AbandonProcessGroup", "Altro")).unwrap();
    rinfresca();
    assert_eq!(fs::read_to_string(&f).unwrap(), nuovo);
    imposta(false).unwrap();
    rinfresca();
    assert!(!attivo());
}

#[test]
fn windows_usa_reg() {
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    p.innesta("pianifica.avvio", vec![r"C:\Programmi\Organizer\Organizer.exe".to_string()]);
    let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let presente = Arc::new(Mutex::new(false));
    let (v, pr) = (visti.clone(), presente.clone());
    let finto: EseguiFinto = Arc::new(move |c: &[String], _o: &Opzioni| {
        v.lock().unwrap().push(c.to_vec());
        let codice = match c[1].as_str() {
            "add" => {
                *pr.lock().unwrap() = true;
                0
            }
            "delete" => {
                *pr.lock().unwrap() = false;
                0
            }
            _ => i32::from(!*pr.lock().unwrap()),
        };
        Ok(Uscita { codice: Some(codice), out: String::new(), err: String::new() })
    });
    p.innesta("processo.esegui", finto);
    assert!(!attivo());
    imposta(true).unwrap();
    let aggiunto = visti.lock().unwrap().iter().find(|c| c[1] == "add").cloned().unwrap();
    assert_eq!(aggiunto[0], "reg");
    assert_eq!(aggiunto[2], CHIAVE_RUN);
    assert_eq!(aggiunto[8], r#""C:\Programmi\Organizer\Organizer.exe" "--sistema""#);
    assert!(attivo());
    imposta(false).unwrap();
    assert!(!attivo());
    let n = visti.lock().unwrap().len();
    imposta(false).unwrap(); // spento: solo la domanda, nessun «delete»
    assert!(visti.lock().unwrap()[n..].iter().all(|c| c[1] == "query"));
}

// nei .desktop «%» apre un codice di campo: in un percorso va raddoppiato
#[test]
fn percento_raddoppiato_nel_desktop() {
    assert_eq!(tra_virgolette("/home/u/100%/organizer"), "\"/home/u/100%%/organizer\"");
}
