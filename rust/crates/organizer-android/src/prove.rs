// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il ponte provato sul PC: un PC finto in ascolto su 127.0.0.1 e il «telefono» nello stesso processo.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use organizer_core::prova::Prova;
use organizer_core::remoto::chiavi::Chiavi;
use organizer_core::remoto::comandi::{self, GestoreBase};
use organizer_core::remoto::invito::{self, Collegamento};
use organizer_core::remoto::canale::Flusso;
use organizer_core::remoto::dispositivi::Dispositivo;
use organizer_core::remoto::protocollo::{GiocoAperto, GiocoInCorso, Richiesta, Risposta};
use organizer_core::remoto::server::{Contesto, Gestore, Servizio};

use crate::ponte::{chiama, uniti};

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

/// Un PC che sa rispondere solo sul gioco aperto: chi non lo conosce ancora ha subito la risposta, gli altri aspettano.
#[derive(Default)]
struct ConUnGioco {
    chieste: AtomicU32,
}

impl Gestore for ConUnGioco {
    fn gestisci(&self, d: &Dispositivo, r: Richiesta, f: &mut dyn Flusso, c: &Contesto) -> std::io::Result<()> {
        let Richiesta::GiocoAperto { noto, attendi } = r else { return GestoreBase.gestisci(d, r, f, c) };
        self.chieste.fetch_add(1, Ordering::SeqCst);
        let fine = Instant::now() + Duration::from_secs(attendi.into());
        while noto == "a-1" && Instant::now() < fine {
            if (c.basta)(false) {
                return Err(std::io::ErrorKind::ConnectionAborted.into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let gioco = GiocoInCorso { id: "x".into(), nome: "Alfa".into(), negozio: "Steam".into(), da_secondi: 3 };
        let dove = |ip: &str| ip.to_string();
        let r = Risposta::GiocoAperto(Box::new(GiocoAperto {
            segno: "a-1".into(),
            gioco: Some(gioco),
            sempre: true,
            // il primo non serve a nessuno, il terzo non e' un indirizzo: si tengono solo quelli di casa
            indirizzi: vec![dove("192.0.2.1:47474"), dove("192.168.77.5:47474"), dove("boh")],
        }));
        f.invia(organizer_core::remoto::canale::JSON, &serde_json::to_vec(&r)?)
    }
}

fn abbinato(s: &Servizio, pc: &Chiavi) -> String {
    let codice = invito::crea().unwrap();
    let qr = Collegamento { chiave: pc.pubblica.clone(), codice, indirizzi: vec![s.indirizzo().to_string()], relay: None }.testo();
    bene(json!({"op": "abbina", "testo": qr, "nome": "Telefono di prova"}))["pc"]["id"].as_str().unwrap().to_string()
}

#[test]
fn il_telefono_aspetta_il_gioco_e_si_puo_fermare() {
    let _p = Prova::nuova();
    let pc = Chiavi::del_servizio().unwrap();
    let g = Arc::new(ConUnGioco::default());
    let s = Servizio::avvia("127.0.0.1:0".parse().unwrap(), pc.clone(), g.clone()).unwrap();
    let id = abbinato(&s, &pc);
    let r = bene(json!({"op": "attendi_gioco", "pc": id, "noto": "", "secondi": 60}));
    assert_eq!((r["segno"].as_str(), r["gioco"]["nome"].as_str(), r["sempre"].as_bool()), (Some("a-1"), Some("Alfa"), Some(true)));
    assert!(r.get("indirizzi").is_none());
    // il telefono ha imparato dove trovarlo, ma solo gli indirizzi di casa
    assert_eq!(bene(json!({"op": "pc"}))["pc"][0]["indirizzi"], json!(["192.168.77.5:47474"]));

    // da qui l'indirizzo vero non c'e' piu': se risponde e' perche' il canale e' rimasto lo stesso
    let r = bene(json!({"op": "attendi_gioco", "pc": id, "noto": "a-1", "secondi": 1}));
    assert_eq!(r["segno"], "a-1");
    assert_eq!(g.chieste.load(Ordering::SeqCst), 2);

    let quale = id.clone();
    let aspetta = std::thread::spawn(move || op(json!({"op": "attendi_gioco", "pc": quale, "noto": "a-1", "secondi": 60})));
    std::thread::sleep(Duration::from_millis(300));
    let da = Instant::now();
    bene(json!({"op": "ferma_attesa", "pc": id}));
    let r = aspetta.join().unwrap();
    assert_eq!((r["ok"].as_bool(), r["codice"].as_str()), (Some(false), Some("fermata")), "{r}");
    assert!(da.elapsed() < Duration::from_secs(2), "{:?}", da.elapsed());
    s.ferma();
}

/// Tailscale che non e' ancora partito non si perde; una strada che cambia indirizzo si aggiorna.
#[test]
fn gli_indirizzi_del_pc_si_uniscono_per_strada() {
    let v = |x: &[&str]| x.iter().map(ToString::to_string).collect::<Vec<_>>();
    let prima = v(&["192.168.1.5:47474", "100.64.0.2:47474"]);
    assert_eq!(uniti(&v(&["192.168.1.9:47474"]), &prima), v(&["192.168.1.9:47474", "100.64.0.2:47474"]));
    assert_eq!(uniti(&v(&["100.64.0.3:47474"]), &prima), v(&["192.168.1.5:47474", "100.64.0.3:47474"]));
    let tanti: Vec<String> = (1..=9).map(|i| format!("192.168.{i}.5:47474")).chain(["100.64.0.2:47474".into()]).collect();
    let u = uniti(&tanti, &prima);
    assert!(u.len() == 8 && u.last().unwrap() == "100.64.0.2:47474" && u[0] == tanti[0], "{u:?}");
    // niente di utile, o indirizzi pubblici: resta com'era
    assert_eq!(uniti(&[], &prima), prima);
    assert_eq!(uniti(&v(&["203.0.113.7:47474", "x"]), &prima), prima);
}

#[test]
fn il_pannello_si_ricollega_da_solo_e_gli_errori_hanno_un_codice() {
    let _p = Prova::nuova();
    let pc = Chiavi::del_servizio().unwrap();
    let s = Servizio::avvia("127.0.0.1:0".parse().unwrap(), pc.clone(), Arc::new(GestoreBase)).unwrap();
    let (id, dove) = (abbinato(&s, &pc), s.indirizzo());
    let ping = || op(json!({"op": "pannello", "pc": id, "richiesta": {"cmd": "ping"}}));
    assert_eq!(ping()["risposta"]["esito"], "pong");
    assert_eq!(ping()["risposta"]["esito"], "pong");
    // niente attese ne' file da qui
    for r in [json!({"cmd": "gioco_aperto", "noto": "", "attendi": 9}), json!({"cmd": "scarica", "percorso": "x", "da_byte": 0})] {
        assert_eq!(op(json!({"op": "pannello", "pc": id, "richiesta": r}))["ok"], false);
    }
    // un Organizer senza i giochi (o di prima)
    let r = op(json!({"op": "attendi_gioco", "pc": id, "noto": "", "secondi": 5}));
    // collaudando tutto insieme il nucleo ha i giochi: allora il PC risponde, con nessun gioco aperto
    if r["ok"] == true {
        assert!(r["gioco"].is_null(), "{r}");
    } else {
        assert_eq!(r["codice"], "comando_sconosciuto", "{r}");
    }

    // il PC si riavvia: il canale di prima e' morto e se ne apre un altro
    s.ferma();
    let s = Servizio::avvia(dove, pc, Arc::new(GestoreBase)).unwrap();
    assert_eq!(ping()["risposta"]["esito"], "pong");
    // dal canale del negozio passano solo le sue domande
    let n = |r: serde_json::Value| op(json!({"op": "negozio", "pc": id, "richiesta": r}));
    assert_eq!(n(json!({"cmd": "ping"}))["ok"], false);
    assert_eq!(n(json!({"cmd": "negozio", "gioco": "x", "lingua": "it", "da": 0}))["ok"], true);
    bene(json!({"op": "chiudi_pannello", "pc": id}));
    assert_eq!(ping()["risposta"]["esito"], "pong");
    s.ferma();
    for r in [ping(), op(json!({"op": "attendi_gioco", "pc": id, "noto": "", "secondi": 5}))] {
        assert_eq!((r["ok"].as_bool(), r["codice"].as_str()), (Some(false), Some("non_risponde")), "{r}");
    }
    assert_eq!(op(json!({"op": "attendi_gioco", "pc": "nessuno", "noto": "", "secondi": 5}))["codice"], "pc_non_trovato");
}
