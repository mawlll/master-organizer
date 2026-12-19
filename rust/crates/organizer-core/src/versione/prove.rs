// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use super::*;
use crate::ambiente::Sistema;
use crate::prova::Prova;
use crate::rete::{ErroreRete, ScaricaFinto as ReteFinta};

// tests/test_nuove_010.py::TestVersione
#[test]
fn test_confronto_di_versioni() {
    assert!(piu_nuova("0.10.0", "0.9.1")); // 10 > 9: numeri, non testo
    assert!(!piu_nuova("0.9.1", "0.9.1"));
    assert!(!piu_nuova("0.9.0", "0.10.0"));
    assert!(!piu_nuova("boh", "0.1.0"));
}

// tests/test_nuove_010.py::TestVersione
#[test]
fn test_risposta_del_sito_presa_solo_se_in_forma() {
    let sha = "a".repeat(64);
    let buona = format!(
        r#"{{"versione": "0.11.0", "sha256": {{"windows": "{sha}", "linux": "ZZ", "altro": "{sha}"}}, "messaggio": "<b>clicca qui</b>"}}"#
    );
    assert_eq!(
        leggi_risposta(buona.as_bytes()),
        Some(Risposta { versione: "0.11.0".into(), sha256: BTreeMap::from([("windows".into(), sha.clone())]), ..Default::default() })
    );
    for cattiva in [
        &b""[..],
        b"<html>",
        b"[1]",
        br#"{"versione": 3}"#,
        br#"{"versione": "1.0.0\nfalso"}"#,
        br#"{"versione": "1.0"}"#,
        b"\xff\xfe",
    ] {
        assert_eq!(leggi_risposta(cattiva), None, "{}", String::from_utf8_lossy(cattiva));
    }
}

// tests/test_nuove_010.py::TestVersione
#[test]
fn test_a_ogni_avvio_e_spegnibile() {
    let p = Prova::nuova();
    assert!(da_controllare());
    let nuova = Risposta { versione: "9.0.0".into(), ..Default::default() };
    let chiamate = Arc::new(AtomicUsize::new(0));
    let c = chiamate.clone();
    let n = nuova.clone();
    let finto: ScaricaFinto = Arc::new(move |_attuale: &str| {
        c.fetch_add(1, Ordering::SeqCst);
        Some(n.clone())
    });
    p.innesta("versione.scarica", finto);
    assert_eq!(controlla("0.10.0", false), Some(nuova.clone()));
    // un'apertura dopo, lo stesso giorno: la versione nuova si dice ancora
    assert_eq!(controlla("0.10.0", false), Some(nuova.clone()));
    assert_eq!(chiamate.load(Ordering::SeqCst), 2);
    assert_eq!(controlla("0.10.0", true), Some(nuova));
    assert_eq!(controlla("9.0.0", true), None); // non piu' nuova
    impostazioni::metti_generale("avviso_versione", json!(false)).unwrap();
    assert!(!da_controllare());
    assert_eq!(controlla("0.10.0", false), None); // spento: il sito non si legge
    assert_eq!(chiamate.load(Ordering::SeqCst), 4);
    p.togli_innesto("versione.scarica");
}

// tests/test_nuove_010.py::TestVersione
#[test]
fn test_senza_rete_nei_collaudi() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_SENZA_RETE", Some("1"));
    assert_eq!(scarica("0.10.0"), None);
}

// tests/test_mac.py::TestCartellaEVersione
#[test]
fn test_impronta_giusta_per_il_mac() {
    let p = Prova::nuova();
    p.sistema(Sistema::Mac);
    p.innesta("versione.macchina", "arm64".to_string());
    assert_eq!(chiave_sistema(), "mac-arm64");
    p.innesta("versione.macchina", "x86_64".to_string());
    assert_eq!(chiave_sistema(), "mac-x86_64");
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    let r = leggi_risposta(
        format!(r#"{{"versione": "1.0.0", "sha256": {{"mac-arm64": "{a}", "mac-x86_64": "{b}", "mac": "{a}"}}}}"#)
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(r.sha256, BTreeMap::from([("mac-arm64".into(), a), ("mac-x86_64".into(), b)]));
}

// --- in piu' per Rust ---------------------------------------------------------------------------

#[test]
fn chiave_degli_altri_sistemi() {
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    assert_eq!(chiave_sistema(), "windows");
    p.sistema(Sistema::Linux);
    assert_eq!(chiave_sistema(), "linux");
}

/// La richiesta che parte: indirizzo, intestazioni, tetto di 16 KB, nessun rimando, 6 secondi.
#[test]
fn richiesta_al_sito_e_risposte_cattive() {
    let p = Prova::nuova();
    p.ambiente("ORGANIZER_SENZA_RETE", None);
    let vista: Arc<Mutex<Option<Richiesta>>> = Arc::default();
    let v = vista.clone();
    let corpo = Arc::new(Mutex::new(br#"{"versione": "0.12.0"}"#.to_vec()));
    let c = corpo.clone();
    let finta: ReteFinta = Arc::new(move |r: &Richiesta| {
        *v.lock().unwrap() = Some(r.clone());
        Ok(c.lock().unwrap().clone())
    });
    p.innesta("rete.scarica", finta);
    assert_eq!(scarica("0.11.0").unwrap().versione, "0.12.0");
    let r = vista.lock().unwrap().clone().unwrap();
    assert_eq!(r.url, INDIRIZZO);
    assert_eq!(r.valore("User-Agent"), Some("Organizer/0.11.0"));
    assert_eq!(r.valore("Accept"), Some("application/json"));
    assert_eq!((r.tetto, r.tempo_massimo, r.corpo), (16384, Duration::from_secs(6), None));
    assert!(matches!(r.rimandi, Rimandi::Nessuno));
    // risposta oltre i 16 KB: niente
    *corpo.lock().unwrap() = format!(r#"{{"versione": "0.12.0", "x": "{}"}}"#, "a".repeat(17000)).into_bytes();
    assert_eq!(scarica("0.11.0"), None);
    // errore di rete: niente, mai un errore a video
    let errore: ReteFinta = Arc::new(|_r: &Richiesta| Err(ErroreRete::Http(302)));
    p.innesta("rete.scarica", errore);
    assert_eq!(scarica("0.11.0"), None);
}

#[test]
fn un_vecchio_ultimo_controllo_non_ferma_piu_niente() {
    let _p = Prova::nuova();
    // lasciato nelle impostazioni dalle versioni fino alla 0.18.0
    impostazioni::metti("ultimo_controllo", json!(4_000_000_000_i64)).unwrap();
    assert!(da_controllare());
}

#[test]
fn numeri_come_int_di_python() {
    assert_eq!(numeri("0.10.0"), Some(vec![0, 10, 0]));
    assert_eq!(numeri(" 1.+2.1_0"), Some(vec![1, 2, 10]));
    assert_eq!(numeri("1..2"), None);
    assert_eq!(numeri("1.x"), None);
    assert_eq!(numeri("1._2"), None);
    assert!(piu_nuova("1.0.0.1", "1.0.0")); // tuple: piu' lunga = piu' nuova
    assert!(!piu_nuova("", "0.0.1"));
    assert!(piu_nuova(crate::VERSIONE, "0.0.1"));
}

#[test]
fn indirizzo_di_prova_solo_su_questo_computer() {
    let p = crate::prova::Prova::nuova();
    assert_eq!(indirizzo(), INDIRIZZO);
    p.ambiente("ORGANIZER_VERSIONE_PROVA", Some("http://127.0.0.1:8099/versione.json"));
    assert_eq!(indirizzo(), "http://127.0.0.1:8099/versione.json");
    for altrove in [
        "https://esempio.org/versione.json",
        "http://127.0.0.1.esempio.org/versione.json",
        "http://127.0.0.1:80@esempio.org/versione.json",
        "http://127.0.0.1:8099.esempio.org/",
        "http://localhost:/x",
        "file:///etc/passwd",
    ] {
        p.ambiente("ORGANIZER_VERSIONE_PROVA", Some(altrove));
        assert_eq!(indirizzo(), INDIRIZZO, "{altrove}");
    }
    assert!(indirizzo_locale("http://localhost:6090"));
}

#[test]
fn novita_lette_pulite_e_tagliate() {
    let lunga = "a".repeat(NOVITA_CARATTERI + 50);
    let dati = json!({
        "versione": "1.2.3",
        "novita": {
            "it": {"voci": ["Prima\n✅ tutto a posto", "Seconda\u{202e}rovescia", lunga, "Quarta", 7], "totale": 12},
            "en": {"voci": ["  ", 5], "totale": 2},
            "fr": {"voci": ["Non letta"], "totale": 1}
        }
    });
    let r = leggi_risposta(dati.to_string().as_bytes()).unwrap();
    let it = &r.novita["it"];
    // a-capo e caratteri di direzione diventano spazi: nessuna riga inventata nell'avviso
    assert_eq!(it.voci[0], "Prima ✅ tutto a posto");
    assert_eq!(it.voci[1], "Seconda rovescia");
    assert_eq!(it.voci[2].chars().count(), NOVITA_CARATTERI);
    assert!(it.voci[2].ends_with('…'));
    assert_eq!((it.voci.len(), it.totale), (NOVITA_VOCI, 12));
    // senza voci vere la lingua non c'e'; le lingue diverse da it/en si scartano
    assert_eq!(r.novita.keys().collect::<Vec<_>>(), ["it"]);
    assert_eq!(r.novita_per("de").unwrap(), it, "manca l'inglese: si ripiega sull'italiano");
    // totale piu' piccolo delle voci o assurdo: mai meno delle voci, mai oltre 999
    let r = leggi_risposta(json!({"versione": "1.2.3", "novita": {"en": {"voci": ["A", "B"], "totale": 1}}}).to_string().as_bytes()).unwrap();
    assert_eq!(r.novita["en"].totale, 2);
    let r = leggi_risposta(json!({"versione": "1.2.3", "novita": {"en": {"voci": ["A"], "totale": 1u64 << 40}}}).to_string().as_bytes()).unwrap();
    assert_eq!(r.novita["en"].totale, 999);
    // forma sbagliata: niente novita', la versione resta buona
    let r = leggi_risposta(json!({"versione": "1.2.3", "novita": "testo"}).to_string().as_bytes()).unwrap();
    assert!(r.novita.is_empty());
    assert_eq!(pagina_versione("1.2.3").unwrap(), "https://github.com/mawlll/master-organizer/releases/tag/v1.2.3");
    assert_eq!(pagina_versione("1.2.3/../x"), None);
}
