// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il ponte provato sul PC: un PC finto in ascolto su 127.0.0.1 e il «telefono» nello stesso processo.

use std::sync::Arc;

use serde_json::{Value, json};

use organizer_core::prova::Prova;
use organizer_core::remoto::chiavi::Chiavi;
use organizer_core::remoto::comandi::{self, GestoreBase};
use organizer_core::remoto::invito::{self, Collegamento};
use organizer_core::remoto::server::Servizio;

use crate::ponte::chiama;

fn op(v: Value) -> Value {
    serde_json::from_str(&chiama(&v.to_string())).unwrap()
}

fn bene(v: Value) -> Value {
    let r = op(v.clone());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

#[test]
fn dal_qr_al_file_e_ritorno() {
    let p = Prova::nuova();
    assert_eq!(op(json!({"op": "boh"}))["ok"], false);
    assert_eq!(op(json!("non un oggetto"))["ok"], false);
    let pc = Chiavi::del_servizio().unwrap();
    let s = Servizio::avvia("127.0.0.1:0".parse().unwrap(), pc.clone(), Arc::new(GestoreBase)).unwrap();
    let codice = invito::crea().unwrap();
    let qr = Collegamento { chiave: pc.pubblica.clone(), codice, indirizzi: vec![s.indirizzo().to_string()], relay: None }.testo();

    let r = bene(json!({"op": "abbina", "testo": qr, "nome": "Telefono di prova"}));
    let id = r["pc"]["id"].as_str().unwrap().to_string();
    assert_eq!(bene(json!({"op": "pc"}))["pc"].as_array().unwrap().len(), 1);
    // un telefono gia' abbinato che rilegge il QR entra comunque, e il PC non si ripete nella lista
    bene(json!({"op": "abbina", "testo": qr, "nome": "Altro"}));
    assert_eq!(bene(json!({"op": "pc"}))["pc"].as_array().unwrap().len(), 1);
    // un QR rovinato no
    assert_eq!(op(json!({"op": "abbina", "testo": "organizer-remoto:1?k=00", "nome": "Altro"}))["ok"], false);

    let r = bene(json!({"op": "comando", "pc": id, "richiesta": {"cmd": "ping"}}));
    assert_eq!(r["risposta"]["esito"], "pong");

    // un file dal telefono al PC e ritorno
    let cond = p.d.join("condivisa");
    let tel = p.d.join("telefono");
    let giu = p.d.join("scaricati");
    for c in [&cond, &tel, &giu] {
        std::fs::create_dir_all(c).unwrap();
    }
    comandi::aggiungi_radice(&cond).unwrap();
    let cond = std::fs::canonicalize(&cond).unwrap();
    let contenuto: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(tel.join("foto.jpg"), &contenuto).unwrap();
    let r = bene(json!({"op": "carica", "pc": id, "file": tel.join("foto.jpg"), "cartella": cond}));
    let sul_pc = r["file"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read(&sul_pc).unwrap(), contenuto);
    let r = bene(json!({"op": "avanzamento"}));
    assert_eq!(r["fatti"], 200_000);

    let r = bene(json!({"op": "comando", "pc": id, "richiesta": {"cmd": "elenca", "cartella": cond, "da": 0}}));
    assert_eq!(r["risposta"]["voci"][0]["nome"], "foto.jpg");

    let r = bene(json!({"op": "scarica", "pc": id, "percorso": sul_pc, "cartella": giu}));
    assert_eq!(std::fs::read(r["file"].as_str().unwrap()).unwrap(), contenuto);
    // fuori dalle cartelle condivise niente
    assert_eq!(op(json!({"op": "scarica", "pc": id, "percorso": tel.join("foto.jpg"), "cartella": giu}))["ok"], false);
    // i trasferimenti non passano da «comando»
    assert_eq!(op(json!({"op": "comando", "pc": id, "richiesta": {"cmd": "scarica", "percorso": sul_pc, "da_byte": 0}}))["ok"], false);

    // il telefono lavora anche su se stesso
    bene(json!({"op": "condividi_locale", "cartella": tel}));
    let r = bene(json!({"op": "locale", "richiesta": {"cmd": "radici"}}));
    assert!(!r["risposta"]["radici"].as_array().unwrap().is_empty());

    bene(json!({"op": "rinomina_pc", "id": id, "nome": "Il mio PC"}));
    assert_eq!(bene(json!({"op": "pc"}))["pc"][0]["nome"], "Il mio PC");
    bene(json!({"op": "togli_pc", "id": id}));
    assert!(bene(json!({"op": "pc"}))["pc"].as_array().unwrap().is_empty());
    s.ferma();
}
