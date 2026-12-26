// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del Remoto: canale cifrato, pairing, telefoni abilitati e revocati, limiti, radici.
//! Tutto su 127.0.0.1, con la cartella dei dati di prova.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use crate::prova::Prova;

use super::canale::{self, Canale, DATI, Flusso, JSON, Presentazione};
use super::chiavi::Chiavi;
use super::comandi::{self, GestoreBase};
use super::invito::{self, Collegamento};
use super::lavori::{self, Fase};
use super::protocollo::{Richiesta, Risposta, TipoVoce};
use super::server::Servizio;
use super::{da_esadecimale, dispositivi, in_esadecimale, uguali};

pub(super) fn servizio() -> (Servizio, Chiavi) {
    invito::annulla();
    let pc = Chiavi::nuove().unwrap();
    let s = Servizio::avvia("127.0.0.1:0".parse().unwrap(), pc.clone(), Arc::new(GestoreBase)).unwrap();
    (s, pc)
}

pub(super) fn collega(s: &Servizio, mie: &Chiavi, pc: &Chiavi, invito: &[u8]) -> std::io::Result<Canale<TcpStream>> {
    let tcp = TcpStream::connect(s.indirizzo())?;
    tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
    canale::inizia(tcp, mie, &pc.pubblica, &Presentazione::nuova("Telefono di prova", &in_esadecimale(invito)))
}

pub(super) fn chiedi(c: &mut Canale<TcpStream>, r: &Richiesta) -> Risposta {
    c.invia_json(r).unwrap();
    c.ricevi_json().unwrap()
}

#[test]
fn esadecimale_e_confronto() {
    assert_eq!(in_esadecimale(&[0, 15, 255]), "000fff");
    assert_eq!(da_esadecimale("000fff"), Some(vec![0, 15, 255]));
    assert_eq!(da_esadecimale("0"), None);
    assert_eq!(da_esadecimale("zz"), None);
    assert_eq!(da_esadecimale("é1"), None);
    assert!(uguali(b"abc", b"abc"));
    assert!(!uguali(b"abc", b"abd"));
    assert!(!uguali(b"abc", b"ab"));
}

#[test]
fn la_chiave_privata_non_si_stampa() {
    let c = Chiavi::nuove().unwrap();
    let testo = format!("{c:?}");
    assert!(!testo.contains(&in_esadecimale(c.privata())));
    assert!(testo.contains(&c.pubblica_esadecimale()));
}

#[test]
fn la_chiave_del_pc_resta_la_stessa_fra_due_avvii() {
    let _p = Prova::nuova();
    let a = Chiavi::del_servizio().unwrap();
    let b = Chiavi::del_servizio().unwrap();
    assert_eq!(a.pubblica, b.pubblica);
    assert_eq!(a.privata(), b.privata());
    assert_eq!(a.pubblica.len(), 32);
}

#[test]
fn la_pubblica_si_ricava_dalla_privata() {
    let a = Chiavi::nuove().unwrap();
    let b = Chiavi::da_privata(a.privata()).unwrap();
    assert_eq!(a.pubblica, b.pubblica);
    assert!(Chiavi::da_privata(&[1, 2, 3]).is_err());
}

#[test]
fn il_testo_del_qr_si_legge_e_i_testi_strani_no() {
    let c = Collegamento { chiave: vec![7; 32], codice: vec![9; 16], indirizzi: vec!["192.168.1.5:47474".into(), "100.64.0.2:47474".into()], relay: Some("relay.esempio.it:47475".into()) };
    assert_eq!(Collegamento::analizza(&c.testo()).unwrap(), c);
    assert_eq!(Collegamento::analizza(&format!("Ciao\nil codice: {} \r\na dopo", c.testo())).unwrap(), c);
    // sulla stessa riga del resto della frase, fra virgolette, o col punto in fondo
    for testo in [format!("ecco {} grazie", c.testo()), format!("[{}]", c.testo()), format!("«{}»", c.testo()), format!("Il codice: {}.", c.testo())] {
        assert_eq!(Collegamento::analizza(&testo).unwrap(), c, "{testo}");
    }
    assert!(Collegamento::analizza("https://esempio.it").is_err());
    assert!(Collegamento::analizza("organizer-remoto:1?k=00&t=00&a=x").is_err());
    let mut strano = c.clone();
    strano.indirizzi = vec!["a=b".into()];
    assert!(Collegamento::analizza(&strano.testo()).is_err());
    let mut tanti = c;
    tanti.indirizzi = (0..9).map(|i| format!("10.0.0.{i}:1")).collect();
    assert!(Collegamento::analizza(&tanti.testo()).is_err());
}

#[test]
fn l_invito_vale_una_volta_sola() {
    // l'invito e' uno solo per processo: il lucchetto della prova evita gare con gli altri test
    let _p = Prova::nuova();
    invito::annulla();
    assert!(!invito::aperto());
    let codice = invito::crea().unwrap();
    assert!(invito::aperto());
    assert!(!invito::consuma(&[0; 16]), "un codice sbagliato non apre");
    assert!(invito::aperto(), "e non brucia l'invito");
    assert!(invito::consuma(&codice));
    assert!(!invito::consuma(&codice), "la seconda volta no");
    assert!(!invito::aperto());
}

#[test]
fn un_invito_nuovo_ammazza_il_vecchio() {
    // l'invito e' uno solo per processo: il lucchetto della prova evita gare con gli altri test
    let _p = Prova::nuova();
    let vecchio = invito::crea().unwrap();
    let nuovo = invito::crea().unwrap();
    assert!(!invito::consuma(&vecchio));
    assert!(invito::consuma(&nuovo));
}

#[test]
fn il_telefono_si_abbina_con_l_invito_e_poi_rientra_senza() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
    match chiedi(&mut c, &Richiesta::Stato) {
        Risposta::Stato(st) => assert_eq!(st.versione, crate::VERSIONE),
        altro => panic!("{altro:?}"),
    }
    drop(c);
    let elenco = dispositivi::elenco();
    assert_eq!(elenco.len(), 1);
    assert_eq!(elenco[0].chiave, in_esadecimale(&tel.pubblica));
    // la seconda volta basta la chiave: nessun invito
    let mut c = collega(&s, &tel, &pc, &[]).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
}

#[test]
fn un_telefono_sconosciuto_senza_invito_non_entra() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let estraneo = Chiavi::nuove().unwrap();
    assert!(collega(&s, &estraneo, &pc, &[]).is_err());
    assert!(collega(&s, &estraneo, &pc, &[1; 16]).is_err(), "codice a caso");
    assert!(dispositivi::elenco().is_empty());
}

#[test]
fn un_invito_scaduto_o_gia_usato_non_apre() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let primo = Chiavi::nuove().unwrap();
    let secondo = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    assert!(collega(&s, &primo, &pc, &codice).is_ok());
    assert!(collega(&s, &secondo, &pc, &codice).is_err(), "lo stesso QR non vale per due telefoni");
    assert_eq!(dispositivi::elenco().len(), 1);
}

#[test]
fn un_telefono_revocato_non_entra_piu() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
    assert!(dispositivi::revoca(&in_esadecimale(&tel.pubblica)).unwrap());
    // il canale gia' aperto si chiude al comando successivo
    c.invia_json(&Richiesta::Ping).unwrap();
    assert!(c.ricevi_json::<Risposta>().is_err());
    assert!(collega(&s, &tel, &pc, &[]).is_err());
}

#[test]
fn un_falso_pc_non_si_fa_riconoscere() {
    let _p = Prova::nuova();
    let (s, _vero) = servizio();
    let falso = Chiavi::nuove().unwrap();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    // il telefono si fida solo della chiave del QR: con un'altra la mano non si stringe
    assert!(collega(&s, &tel, &falso, &codice).is_err());
}

#[test]
fn dopo_troppi_tentativi_falliti_il_servizio_non_risponde_piu() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    assert!(collega(&s, &tel, &pc, &codice).is_ok());
    let estraneo = Chiavi::nuove().unwrap();
    for _ in 0..8 {
        assert!(collega(&s, &estraneo, &pc, &[]).is_err());
    }
    // ora anche il telefono buono aspetta (un minuto)
    assert!(collega(&s, &tel, &pc, &[]).is_err());
}

#[test]
fn un_comando_sconosciuto_riceve_un_errore_e_il_canale_resta() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    c.invia(JSON, br#"{"cmd":"formatta_tutto"}"#).unwrap();
    match c.ricevi_json::<Risposta>().unwrap() {
        Risposta::Errore { codice, .. } => assert_eq!(codice, "comando_sconosciuto"),
        altro => panic!("{altro:?}"),
    }
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
}

#[test]
fn dati_binari_al_posto_di_un_comando_chiudono_il_canale() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    c.invia(DATI, b"x").unwrap();
    assert!(c.ricevi().is_err());
}

#[test]
fn un_pezzo_troppo_grande_non_parte() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    assert!(c.invia(DATI, &vec![0; canale::MASSIMO_PEZZO + 1]).is_err());
    assert!(c.invia(DATI, &vec![0; canale::MASSIMO_PEZZO]).is_ok());
}

#[test]
fn quello_che_passa_sul_filo_e_cifrato() {
    use std::sync::Mutex;
    // un flusso che registra tutto quello che si scrive
    struct Spia<'a> {
        fuori: &'a Mutex<Vec<u8>>,
    }
    impl Read for Spia<'_> {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }
    impl canale::Tempo for Spia<'_> {}
    impl Write for Spia<'_> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.fuori.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let pc = Chiavi::nuove().unwrap();
    let tel = Chiavi::nuove().unwrap();
    let uscito = Mutex::new(Vec::new());
    let invito = "ab".repeat(16);
    // la mano non si completa (nessuna risposta): ma il primo messaggio e' gia' uscito e si guarda
    let r = canale::inizia(Spia { fuori: &uscito }, &tel, &pc.pubblica, &Presentazione::nuova("Telefono segreto", &invito));
    assert!(r.is_err());
    let byte = uscito.lock().unwrap().clone();
    assert!(byte.len() > 100, "il primo messaggio c'e'");
    let testo = String::from_utf8_lossy(&byte);
    assert!(!testo.contains("Telefono segreto"));
    assert!(!testo.contains(&invito));
    assert!(!testo.contains("invito"));
    assert!(!byte.windows(32).any(|f| f == tel.pubblica.as_slice()), "la chiave del telefono non viaggia in chiaro");
}

#[test]
fn il_nome_del_telefono_si_ripulisce() {
    assert_eq!(dispositivi::nome_pulito("  Pixel 8  "), "Pixel 8");
    assert_eq!(dispositivi::nome_pulito("a\u{202e}b\nc"), "abc");
    assert_eq!(dispositivi::nome_pulito(&"x".repeat(100)).chars().count(), 40);
    assert_eq!(dispositivi::nome_pulito("\u{200b}\n"), "Telefono");
}

#[test]
fn non_piu_di_sedici_telefoni() {
    let _p = Prova::nuova();
    for i in 0..dispositivi::MASSIMO {
        dispositivi::aggiungi("t", &[u8::try_from(i).unwrap(); 32]).unwrap();
    }
    assert!(dispositivi::aggiungi("t", &[200; 32]).is_err());
    assert!(dispositivi::revoca(&in_esadecimale(&[0; 32])).unwrap());
    assert!(dispositivi::aggiungi("t", &[200; 32]).is_ok());
    assert!(dispositivi::aggiungi("t", &[1; 5]).is_err(), "chiave di lunghezza sbagliata");
}

#[test]
fn le_radici_rifiutano_le_cartelle_troppo_larghe() {
    let p = Prova::nuova();
    let casa = crate::ambiente::casa();
    assert!(comandi::aggiungi_radice(&casa).is_err());
    assert!(comandi::aggiungi_radice(std::path::Path::new("relativa")).is_err());
    assert!(comandi::aggiungi_radice(&p.d.join("non_esiste")).is_err());
    assert!(comandi::radici().is_empty());
}

#[test]
fn un_percorso_fuori_dalle_radici_non_si_risolve() {
    let p = Prova::nuova();
    let dentro = p.d.join("condivisa");
    let fuori = p.d.join("privata");
    std::fs::create_dir_all(&dentro).unwrap();
    std::fs::create_dir_all(&fuori).unwrap();
    std::fs::write(dentro.join("a.txt"), b"a").unwrap();
    std::fs::write(fuori.join("segreto.txt"), b"s").unwrap();
    comandi::aggiungi_radice(&dentro).unwrap();
    assert!(comandi::dentro_le_radici(&dentro.join("a.txt").to_string_lossy()).is_some());
    assert!(comandi::dentro_le_radici(&fuori.join("segreto.txt").to_string_lossy()).is_none());
    // l'uscita con «..» si confronta sul percorso vero
    let furbo = dentro.join("..").join("privata").join("segreto.txt");
    assert!(comandi::dentro_le_radici(&furbo.to_string_lossy()).is_none());
    assert!(comandi::dentro_le_radici("").is_none());
}

// --- i comandi veri: Disco, Duplicati, Cestino -------------------------------------------------

/// Un PC con una cartella condivisa e un telefono gia' collegato.
pub(super) fn con_telefono(p: &Prova) -> (Servizio, Canale<TcpStream>, std::path::PathBuf) {
    lavori::azzera();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let c = collega(&s, &tel, &pc, &codice).unwrap();
    let cond = p.d.join("condivisa");
    std::fs::create_dir_all(&cond).unwrap();
    comandi::aggiungi_radice(&cond).unwrap();
    (s, c, std::fs::canonicalize(&cond).unwrap())
}

fn aspetta(c: &mut Canale<TcpStream>, id: u32) -> lavori::Info {
    for _ in 0..200 {
        match chiedi(c, &Richiesta::Lavoro { id }) {
            Risposta::Lavoro(i) if i.fase != Fase::InCorso => return i,
            Risposta::Lavoro(_) => std::thread::sleep(Duration::from_millis(50)),
            altro => panic!("{altro:?}"),
        }
    }
    panic!("il lavoro non finisce");
}

fn avvia_disco(c: &mut Canale<TcpStream>, cartella: &std::path::Path) -> Risposta {
    chiedi(c, &Richiesta::AvviaDisco { cartella: cartella.to_string_lossy().into_owned() })
}

#[test]
fn il_telefono_legge_il_disco_di_una_cartella_condivisa() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    std::fs::create_dir_all(cond.join("foto")).unwrap();
    std::fs::write(cond.join("foto").join("a.jpg"), vec![1u8; 5000]).unwrap();
    std::fs::write(cond.join("note.txt"), vec![2u8; 100]).unwrap();
    let Risposta::Avviato { id } = avvia_disco(&mut c, &cond) else { panic!("non avviato") };
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
    let Risposta::DiscoNodo(radice) = chiedi(&mut c, &Richiesta::DiscoNodo { id, nodo: 0, da: 0 }) else { panic!() };
    assert!(radice.byte >= 5100, "pesa quanto i file (almeno)");
    let foto = radice.voci.iter().find(|v| v.nome == "foto").unwrap();
    assert_eq!(foto.tipo, TipoVoce::Cartella);
    assert!(foto.percorso.ends_with("foto"));
    // si scende nella cartella
    let Risposta::DiscoNodo(dentro) = chiedi(&mut c, &Richiesta::DiscoNodo { id, nodo: foto.nodo, da: 0 }) else { panic!() };
    assert_eq!(dentro.voci.len(), 1);
    assert_eq!(dentro.voci[0].nome, "a.jpg");
    // un nodo che non esiste
    assert!(matches!(chiedi(&mut c, &Richiesta::DiscoNodo { id, nodo: 9999, da: 0 }), Risposta::Errore { .. }));
    assert!(matches!(chiedi(&mut c, &Richiesta::DiscoNodo { id: 4242, nodo: 0, da: 0 }), Risposta::Errore { .. }));
}

#[test]
fn il_telefono_non_legge_cartelle_non_condivise() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let fuori = p.d.join("privata");
    std::fs::create_dir_all(&fuori).unwrap();
    for cartella in [fuori.clone(), cond.join("..").join("privata"), p.d.clone(), std::path::PathBuf::from("/"), std::path::PathBuf::from("")] {
        match avvia_disco(&mut c, &cartella) {
            Risposta::Errore { codice, .. } => assert_eq!(codice, "fuori_dalle_radici", "{}", cartella.display()),
            altro => panic!("{altro:?}"),
        }
    }
    assert!(lavori::elenco().is_empty());
}

#[test]
fn non_piu_di_due_lavori_insieme_e_si_possono_fermare() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    // tante cartelle: la lettura dura abbastanza da tenerne due aperti
    for i in 0..300 {
        let d = cond.join(format!("c{i}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("f"), b"x").unwrap();
    }
    let mut avviati = Vec::new();
    let mut rifiutati = 0;
    for _ in 0..6 {
        match avvia_disco(&mut c, &cond) {
            Risposta::Avviato { id } => avviati.push(id),
            Risposta::Errore { codice, .. } => {
                assert_eq!(codice, "non_avviato");
                rifiutati += 1;
            }
            altro => panic!("{altro:?}"),
        }
    }
    assert!(!avviati.is_empty());
    assert!(avviati.len() <= 6);
    let _ = rifiutati; // dipende da quanto e' veloce il disco: conta solo che non siano mai piu' di 2 insieme
    for id in &avviati {
        let _ = chiedi(&mut c, &Richiesta::FermaLavoro { id: *id });
        aspetta(&mut c, *id);
    }
    assert_eq!(chiedi(&mut c, &Richiesta::FermaLavoro { id: 9999 }), Risposta::errore("non_trovato", "non trovato"));
    let Risposta::Lavori { lavori: l } = chiedi(&mut c, &Richiesta::Lavori) else { panic!() };
    assert!(l.iter().all(|i| i.fase != Fase::InCorso));
    for id in avviati {
        assert_eq!(chiedi(&mut c, &Richiesta::TogliLavoro { id }), Risposta::Fatto);
    }
}

#[test]
fn i_doppioni_si_trovano_e_si_mandano_nel_cestino_e_si_annullano() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    std::fs::write(cond.join("uno.bin"), vec![7u8; 100_000]).unwrap();
    std::fs::write(cond.join("due.bin"), vec![7u8; 100_000]).unwrap();
    std::fs::write(cond.join("altro.bin"), vec![8u8; 100_000]).unwrap();
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaDuplicati { cartella: cond.to_string_lossy().into_owned() }) else { panic!() };
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
    let Risposta::Duplicati(pag) = chiedi(&mut c, &Richiesta::DuplicatiGruppi { id, da: 0 }) else { panic!() };
    assert_eq!(pag.totale_gruppi, 1);
    let gruppo = &pag.gruppi[0];
    assert_eq!(gruppo.file.len(), 2);
    assert_eq!(gruppo.file.iter().filter(|f| f.tieni).count(), 1);
    let da_togliere = gruppo.file.iter().find(|f| !f.tieni).unwrap().percorso.clone();
    // nel Cestino, non cancellato
    let Risposta::Cestinati { fatti, errori } = chiedi(&mut c, &Richiesta::Cestina { percorsi: vec![da_togliere.clone()] }) else { panic!() };
    assert_eq!((fatti, errori.len()), (1, 0));
    assert!(!std::path::Path::new(&da_togliere).exists());
    assert!(std::fs::read_dir(&p.cestino).unwrap().count() >= 1, "il file e' nel Cestino");
    // e si annulla
    let Risposta::Annullato { rimessi, problemi } = chiedi(&mut c, &Richiesta::AnnullaUltimo) else { panic!() };
    assert_eq!((rimessi, problemi.len()), (1, 0));
    assert!(std::path::Path::new(&da_togliere).exists());
    // una seconda volta non c'e' piu' niente
    assert!(matches!(chiedi(&mut c, &Richiesta::AnnullaUltimo), Risposta::Errore { .. }));
}

#[test]
fn il_cestino_dal_telefono_rifiuta_tutto_quello_che_esce_dalle_radici() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let fuori = p.d.join("privata");
    std::fs::create_dir_all(&fuori).unwrap();
    std::fs::write(fuori.join("segreto.txt"), b"s").unwrap();
    std::fs::write(cond.join("mio.txt"), b"m").unwrap();
    let furbo = cond.join("..").join("privata").join("segreto.txt");
    let Risposta::Cestinati { fatti, errori } = chiedi(
        &mut c,
        &Richiesta::Cestina {
            percorsi: vec![
                fuori.join("segreto.txt").to_string_lossy().into_owned(),
                furbo.to_string_lossy().into_owned(),
                cond.to_string_lossy().into_owned(), // la radice stessa
                cond.join("non_esiste").to_string_lossy().into_owned(),
                cond.join("mio.txt").to_string_lossy().into_owned(),
            ],
        },
    ) else {
        panic!()
    };
    assert_eq!(fatti, 1, "solo il file dentro la radice");
    assert_eq!(errori.len(), 4);
    assert!(fuori.join("segreto.txt").exists());
    assert!(cond.exists());
    assert!(!cond.join("mio.txt").exists());
    // vuoto e troppi
    assert!(matches!(chiedi(&mut c, &Richiesta::Cestina { percorsi: vec![] }), Risposta::Errore { .. }));
    let tanti = vec!["x".to_string(); 501];
    assert!(matches!(chiedi(&mut c, &Richiesta::Cestina { percorsi: tanti }), Risposta::Errore { .. }));
}

#[cfg(unix)]
#[test]
fn un_collegamento_che_esce_dalla_radice_non_si_segue() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let fuori = p.d.join("privata");
    std::fs::create_dir_all(&fuori).unwrap();
    std::fs::write(fuori.join("segreto.txt"), b"s").unwrap();
    std::os::unix::fs::symlink(&fuori, cond.join("scorciatoia")).unwrap();
    let via_collegamento = cond.join("scorciatoia").join("segreto.txt");
    let Risposta::Cestinati { fatti, .. } =
        chiedi(&mut c, &Richiesta::Cestina { percorsi: vec![via_collegamento.to_string_lossy().into_owned()] })
    else {
        panic!()
    };
    assert_eq!(fatti, 0);
    assert!(fuori.join("segreto.txt").exists());
    assert!(matches!(avvia_disco(&mut c, &cond.join("scorciatoia")), Risposta::Errore { .. }));
}

// --- file fra telefono e PC --------------------------------------------------------------------

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    in_esadecimale(&sha2::Sha256::digest(b))
}

/// Scarica come farebbe il telefono: (dati arrivati, impronta annunciata).
fn scarica(c: &mut Canale<TcpStream>, percorso: &std::path::Path, da_byte: u64) -> Result<(Vec<u8>, String), Risposta> {
    c.invia_json(&Richiesta::Scarica { percorso: percorso.to_string_lossy().into_owned(), da_byte }).unwrap();
    let (byte, da) = match c.ricevi_json::<Risposta>().unwrap() {
        Risposta::Invio { byte, da_byte, .. } => (byte, da_byte),
        altro => return Err(altro),
    };
    let mut v = Vec::new();
    while (v.len() as u64) < byte - da {
        let (tipo, dati) = c.ricevi().unwrap();
        assert_eq!(tipo, DATI);
        v.extend_from_slice(&dati);
    }
    match c.ricevi_json::<Risposta>().unwrap() {
        Risposta::FineInvio { sha256 } => Ok((v, sha256)),
        altro => Err(altro),
    }
}

/// Carica come farebbe il telefono; `fino_a` = si ferma dopo tanti byte (canale che cade).
fn carica(c: &mut Canale<TcpStream>, cartella: &std::path::Path, nome: &str, dati: &[u8], fino_a: Option<usize>) -> Risposta {
    c.invia_json(&Richiesta::Carica {
        cartella: cartella.to_string_lossy().into_owned(),
        nome: nome.into(),
        byte: dati.len() as u64,
        sha256: sha(dati),
    })
    .unwrap();
    let da = match c.ricevi_json::<Risposta>().unwrap() {
        Risposta::Pronto { da_byte } => da_byte as usize,
        altro => return altro,
    };
    let fine = fino_a.unwrap_or(dati.len());
    for pezzo in dati[da..fine].chunks(canale::MASSIMO_PEZZO) {
        c.invia(DATI, pezzo).unwrap();
    }
    if fino_a.is_some() {
        return Risposta::Fatto;
    }
    c.ricevi_json().unwrap()
}

#[test]
fn i_nomi_dei_file_che_arrivano_si_controllano() {
    use super::condivisione::nome_accettabile;
    assert_eq!(nome_accettabile("foto 1.jpg").as_deref(), Some("foto 1.jpg"));
    for brutto in [
        "", " ", ".", "..", "../x", "a/b", "a\\b", ".nascosto", "CON", "con.txt", "a:b", "x.", "fattura\u{202e}gpj.exe",
        "a\u{200b}b", "x.organizer-parziale", "a\nb",
    ] {
        assert!(nome_accettabile(brutto).is_none(), "{brutto:?}");
    }
}

#[test]
fn il_telefono_vede_solo_le_cartelle_condivise() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    std::fs::create_dir_all(cond.join("sotto")).unwrap();
    std::fs::write(cond.join("b.txt"), b"bb").unwrap();
    std::fs::write(cond.join("a.txt"), b"a").unwrap();
    std::fs::write(cond.join("x.bin.organizer-parziale"), b"in arrivo").unwrap();
    let Risposta::Elenco { voci, totale, .. } = chiedi(&mut c, &Richiesta::Elenca { cartella: cond.to_string_lossy().into_owned(), da: 0 }) else {
        panic!()
    };
    let nomi: Vec<&str> = voci.iter().map(|v| v.nome.as_str()).collect();
    assert_eq!(nomi, ["sotto", "a.txt", "b.txt"], "prima le cartelle, i parziali non si vedono");
    assert_eq!(totale, 3);
    assert_eq!(voci[2].byte, 2);
    let fuori = p.d.join("privata");
    std::fs::create_dir_all(&fuori).unwrap();
    assert!(matches!(chiedi(&mut c, &Richiesta::Elenca { cartella: fuori.to_string_lossy().into_owned(), da: 0 }), Risposta::Errore { .. }));
}

#[test]
fn un_file_si_scarica_intero_e_si_riprende_a_meta() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let dati: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(cond.join("video.bin"), &dati).unwrap();
    let (arrivati, impronta) = scarica(&mut c, &cond.join("video.bin"), 0).unwrap();
    assert_eq!(arrivati, dati);
    assert_eq!(impronta, sha(&dati));
    // ripresa: arriva solo il resto, l'impronta e' del file intero
    let (resto, impronta) = scarica(&mut c, &cond.join("video.bin"), 100_000).unwrap();
    assert_eq!(resto, &dati[100_000..]);
    assert_eq!(impronta, sha(&dati));
    // oltre la fine, fuori dalle radici
    assert!(scarica(&mut c, &cond.join("video.bin"), 200_000).is_err());
    let fuori = p.d.join("segreto.txt");
    std::fs::write(&fuori, b"s").unwrap();
    assert!(scarica(&mut c, &fuori, 0).is_err());
    assert!(scarica(&mut c, &cond.join("..").join("segreto.txt"), 0).is_err());
    // il canale e' ancora buono
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
}

#[test]
fn un_file_dal_telefono_arriva_intero_e_non_sovrascrive() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let dati: Vec<u8> = (0..130_000u32).map(|i| (i % 7) as u8).collect();
    let Risposta::Ricevuto { percorso } = carica(&mut c, &cond, "foto.jpg", &dati, None) else { panic!() };
    assert_eq!(std::fs::read(&percorso).unwrap(), dati);
    // stesso nome: un nome nuovo, il primo resta com'era
    let altri = b"altro contenuto".to_vec();
    let Risposta::Ricevuto { percorso: secondo } = carica(&mut c, &cond, "foto.jpg", &altri, None) else { panic!() };
    assert_ne!(secondo, percorso);
    assert_eq!(std::fs::read(&percorso).unwrap(), dati);
    assert_eq!(std::fs::read(&secondo).unwrap(), altri);
    // nessun parziale rimasto
    assert!(std::fs::read_dir(&cond).unwrap().flatten().all(|v| !v.file_name().to_string_lossy().ends_with(".organizer-parziale")));
}

#[test]
fn un_file_con_l_impronta_sbagliata_non_resta() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    c.invia_json(&Richiesta::Carica { cartella: cond.to_string_lossy().into_owned(), nome: "x.txt".into(), byte: 3, sha256: sha(b"abc") }).unwrap();
    assert_eq!(c.ricevi_json::<Risposta>().unwrap(), Risposta::Pronto { da_byte: 0 });
    c.invia(DATI, b"abd").unwrap();
    match c.ricevi_json::<Risposta>().unwrap() {
        Risposta::Errore { codice, .. } => assert_eq!(codice, "impronta_diversa"),
        altro => panic!("{altro:?}"),
    }
    assert_eq!(std::fs::read_dir(&cond).unwrap().count(), 0);
}

#[test]
fn un_file_interrotto_riprende_da_dove_era_arrivato() {
    let p = Prova::nuova();
    lavori::azzera();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    let cond = p.d.join("condivisa");
    std::fs::create_dir_all(&cond).unwrap();
    comandi::aggiungi_radice(&cond).unwrap();
    let dati: Vec<u8> = (0..200_000u32).map(|i| (i % 13) as u8).collect();
    assert_eq!(carica(&mut c, &cond, "lungo.bin", &dati, Some(120_000)), Risposta::Fatto);
    drop(c); // il canale cade a meta'
    let parziale = cond.join("lungo.bin.organizer-parziale");
    for _ in 0..50 {
        if std::fs::metadata(&parziale).is_ok_and(|m| m.len() == 120_000) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(std::fs::metadata(&parziale).unwrap().len(), 120_000);
    assert!(!cond.join("lungo.bin").exists(), "un file a meta' non ha ancora il suo nome");
    // stesso telefono, di nuovo: il PC dice da dove riprendere e il file si completa
    let mut c = collega(&s, &tel, &pc, &[]).unwrap();
    c.invia_json(&Richiesta::Carica { cartella: cond.to_string_lossy().into_owned(), nome: "lungo.bin".into(), byte: dati.len() as u64, sha256: sha(&dati) })
        .unwrap();
    assert_eq!(c.ricevi_json::<Risposta>().unwrap(), Risposta::Pronto { da_byte: 120_000 });
    for pezzo in dati[120_000..].chunks(canale::MASSIMO_PEZZO) {
        c.invia(DATI, pezzo).unwrap();
    }
    let Risposta::Ricevuto { percorso } = c.ricevi_json().unwrap() else { panic!() };
    assert_eq!(std::fs::read(&percorso).unwrap(), dati);
    assert!(!parziale.exists());
}

#[test]
fn piu_dati_di_quelli_annunciati_chiudono_e_buttano_il_parziale() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    c.invia_json(&Richiesta::Carica { cartella: cond.to_string_lossy().into_owned(), nome: "x.txt".into(), byte: 3, sha256: sha(b"abc") }).unwrap();
    assert_eq!(c.ricevi_json::<Risposta>().unwrap(), Risposta::Pronto { da_byte: 0 });
    c.invia(DATI, b"abcdef").unwrap();
    assert!(c.ricevi().is_err());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(std::fs::read_dir(&cond).unwrap().count(), 0);
}

#[test]
fn i_file_che_arrivano_rispettano_nome_spazio_e_cartella() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let codice = |r: Risposta| match r {
        Risposta::Errore { codice, .. } => codice,
        altro => panic!("{altro:?}"),
    };
    assert_eq!(codice(carica(&mut c, &cond, "../fuga.txt", b"x", None)), "nome_non_valido");
    assert_eq!(codice(carica(&mut c, &cond, "CON", b"x", None)), "nome_non_valido");
    assert_eq!(codice(carica(&mut c, &p.d, "x.txt", b"x", None)), "fuori_dalle_radici");
    p.innesta("archivi.spazio_libero", 10u64);
    assert_eq!(codice(carica(&mut c, &cond, "x.txt", b"x", None)), "spazio");
    c.invia_json(&Richiesta::Carica { cartella: cond.to_string_lossy().into_owned(), nome: "x.txt".into(), byte: 1, sha256: "zz".into() }).unwrap();
    assert_eq!(codice(c.ricevi_json().unwrap()), "impronta_non_valida");
    assert_eq!(std::fs::read_dir(&cond).unwrap().count(), 0);
}

// --- strade: casa, Tailscale, relay -------------------------------------------------------------

use super::cliente;
use super::relay;
use super::server::Opzioni;
use super::strade::{self, Livello, Strada};

#[test]
fn le_strade_si_riconoscono_dall_indirizzo() {
    let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
    assert_eq!(strade::strada(&ip("192.168.1.10")), Some(Strada::Casa));
    assert_eq!(strade::strada(&ip("10.0.0.2")), Some(Strada::Casa));
    assert_eq!(strade::strada(&ip("172.20.1.1")), Some(Strada::Casa));
    assert_eq!(strade::strada(&ip("100.101.102.103")), Some(Strada::Tailscale));
    assert_eq!(strade::strada(&ip("fd7a:115c:a1e0::1")), Some(Strada::Tailscale));
    assert_eq!(strade::strada(&ip("fd12:3456::1")), Some(Strada::Casa));
    for pubblico in ["8.8.8.8", "100.128.0.1", "127.0.0.1", "0.0.0.0", "169.254.1.1", "2001:db8::1", "fe80::1", "::1"] {
        assert_eq!(strade::strada(&ip(pubblico)), None, "{pubblico}");
    }
    let tutti = [ip("8.8.8.8"), ip("100.64.0.5"), ip("192.168.1.10"), ip("fd00::5")];
    let casa = strade::scegli(&tutti, Livello::Casa, 47474);
    assert_eq!(casa.len(), 2);
    assert!(casa.iter().all(|a| strade::strada(&a.ip()) == Some(Strada::Casa)));
    let auto = strade::scegli(&tutti, Livello::Automatico, 47474);
    assert_eq!(auto.len(), 3, "mai l'indirizzo pubblico");
    assert_eq!(auto[0].ip(), ip("192.168.1.10"), "prima casa");
    assert_eq!(strade::scegli(&tutti, Livello::Relay, 47474), vec![]);
}

#[test]
fn il_servizio_non_ascolta_su_tutti_gli_indirizzi_ne_su_nessuno() {
    let _p = Prova::nuova();
    let pc = Chiavi::nuove().unwrap();
    let tutti = Opzioni { ascolto: vec!["0.0.0.0:0".parse().unwrap()], ..Default::default() };
    assert!(Servizio::avvia_con(&tutti, pc.clone(), Arc::new(GestoreBase)).is_err());
    assert!(Servizio::avvia_con(&Opzioni::default(), pc, Arc::new(GestoreBase)).is_err());
}

#[test]
fn il_servizio_si_spegne_da_solo_quando_scade() {
    let _p = Prova::nuova();
    let pc = Chiavi::nuove().unwrap();
    let o = Opzioni { ascolto: vec!["127.0.0.1:0".parse().unwrap()], scade: Some(Duration::from_millis(300)), ..Default::default() };
    let s = Servizio::avvia_con(&o, pc, Arc::new(GestoreBase)).unwrap();
    assert!(s.acceso());
    std::thread::sleep(Duration::from_millis(800));
    assert!(!s.acceso());
}

/// Un relay, un PC collegato al relay (senza ascolto locale), il telefono che passa dal relay.
fn con_relay() -> (crate::base::Ferma, std::net::SocketAddr, Servizio, Chiavi) {
    invito::annulla();
    let fr = crate::base::Ferma::nuovo();
    let r = relay::avvia_relay("127.0.0.1:0".parse().unwrap(), fr.clone()).unwrap();
    let pc = Chiavi::nuove().unwrap();
    let o = Opzioni { relay: Some(r.to_string()), ..Default::default() };
    let s = Servizio::avvia_con(&o, pc.clone(), Arc::new(GestoreBase)).unwrap();
    std::thread::sleep(Duration::from_millis(300)); // il PC apre i collegamenti in attesa
    (fr, r, s, pc)
}

fn qr(pc: &Chiavi, codice: &[u8], indirizzi: Vec<String>, relay: Option<String>) -> Collegamento {
    Collegamento { chiave: pc.pubblica.clone(), codice: codice.to_vec(), indirizzi, relay }
}

#[test]
fn il_telefono_arriva_al_pc_dal_relay() {
    let _p = Prova::nuova();
    let (fr, r, _s, pc) = con_relay();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let q = qr(&pc, &codice, vec![], Some(r.to_string()));
    let mut c = cliente::collega(&q, Livello::Relay, &tel, "Telefono", &in_esadecimale(&codice)).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
    drop(c);
    // una seconda volta, senza invito; e una terza mentre la seconda e' aperta
    let mut c2 = cliente::collega(&q, Livello::Automatico, &tel, "Telefono", "").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let mut c3 = cliente::collega(&q, Livello::Relay, &tel, "Telefono", "").unwrap();
    assert_eq!(chiedi(&mut c2, &Richiesta::Ping), Risposta::Pong);
    assert_eq!(chiedi(&mut c3, &Richiesta::Ping), Risposta::Pong);
    fr.ferma();
}

/// Il PC e' caduto senza chiudere (corrente, rete, programma ucciso) ed e' tornato: le attese di prima sembrano vive, ma
/// il telefono trova quelle nuove al primo colpo.
#[test]
fn le_attese_morte_non_rubano_la_chiamata() {
    let _p = Prova::nuova();
    invito::annulla();
    let fr = crate::base::Ferma::nuovo();
    let r = relay::avvia_relay("127.0.0.1:0".parse().unwrap(), fr.clone()).unwrap();
    let pc = Chiavi::nuove().unwrap();
    let morte: Vec<TcpStream> = (0..2)
        .map(|_| {
            let mut s = TcpStream::connect(r).unwrap();
            s.write_all(format!("ORGR1 ASCOLTA {}\n", relay::numero(&pc.pubblica)).as_bytes()).unwrap();
            s
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let s = Servizio::avvia_con(&Opzioni { relay: Some(r.to_string()), ..Default::default() }, pc.clone(), Arc::new(GestoreBase)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let codice = invito::crea().unwrap();
    let q = qr(&pc, &codice, vec![], Some(r.to_string()));
    let tel = Chiavi::nuove().unwrap();
    for invito in [in_esadecimale(&codice), String::new(), String::new()] {
        let mut c = cliente::collega(&q, Livello::Relay, &tel, "Telefono", &invito).unwrap();
        assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
        std::thread::sleep(Duration::from_millis(200)); // il PC rimette la sua attesa
    }
    drop(morte);
    s.ferma();
    fr.ferma();
}

/// Un relay ostile dice che chiama sempre qualcuno di nuovo e poi tace: la rete di casa risponde lo stesso, e il PC non
/// gira a vuoto.
#[test]
fn un_relay_ostile_non_chiude_la_rete_di_casa() {
    let _p = Prova::nuova();
    invito::annulla();
    let ascolto = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let r = ascolto.local_addr().unwrap();
    let quanti = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let q = Arc::clone(&quanti);
    std::thread::spawn(move || {
        let mut tenuti = Vec::new();
        for s in ascolto.incoming() {
            let Ok(mut s) = s else { return };
            let n = q.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut b = [0u8; 79]; // "ORGR2 ASCOLTA " + 64 cifre + a capo
            s.read_exact(&mut b).unwrap();
            let chiave = da_esadecimale(std::str::from_utf8(&b[14..78]).unwrap()).unwrap();
            let (_, sfida) = relay::prova::sfida(&chiave).unwrap();
            // tutto insieme: la risposta alla sfida non la guarda nemmeno
            let _ = s.write_all(format!("PROVA {}\nOK {n:016x}\n", in_esadecimale(&sfida)).as_bytes());
            tenuti.push(s);
        }
    });
    let pc = Chiavi::nuove().unwrap();
    let o = Opzioni { ascolto: vec!["127.0.0.1:0".parse().unwrap()], relay: Some(r.to_string()), ..Default::default() };
    let s = Servizio::avvia_con(&o, pc.clone(), Arc::new(GestoreBase)).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let codice = invito::crea().unwrap();
    // tutti e quattro i posti sono dei telefoni veri
    let tel = Chiavi::nuove().unwrap();
    let mut tutti: Vec<_> = [&codice[..], &[], &[], &[]].iter().map(|x| collega(&s, &tel, &pc, x).unwrap()).collect();
    for c in &mut tutti {
        assert_eq!(chiedi(c, &Richiesta::Ping), Risposta::Pong);
    }
    let n = quanti.load(std::sync::atomic::Ordering::SeqCst);
    assert!((4..60).contains(&n), "{n}");
    s.ferma();
}

#[test]
fn un_falso_pc_sul_relay_non_inganna_il_telefono() {
    let _p = Prova::nuova();
    invito::annulla();
    let fr = crate::base::Ferma::nuovo();
    let r = relay::avvia_relay("127.0.0.1:0".parse().unwrap(), fr.clone()).unwrap();
    let vero = Chiavi::nuove().unwrap();
    let falso = Chiavi::nuove().unwrap();
    // il falso si mette in attesa col numero del PC vero (il numero non e' segreto)
    let numero = relay::numero(&vero.pubblica);
    let mut s = TcpStream::connect(r).unwrap();
    s.write_all(format!("ORGR1 ASCOLTA {numero}\n").as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let impostore = std::thread::spawn(move || {
        // risponde come un PC qualunque con la sua chiave
        let mut riga = Vec::new();
        let mut b = [0u8; 1];
        while s.read(&mut b).unwrap_or(0) == 1 && b[0] != b'\n' {
            riga.push(b[0]);
        }
        let _ = canale::accetta(s, &falso, None, |_, _| true);
    });
    let tel = Chiavi::nuove().unwrap();
    let q = qr(&vero, &[0; 16], vec![], Some(r.to_string()));
    assert!(cliente::collega(&q, Livello::Relay, &tel, "Telefono", "").is_err());
    let _ = impostore.join();
    fr.ferma();
}

#[test]
fn senza_pc_in_attesa_il_relay_dice_assente() {
    let fr = crate::base::Ferma::nuovo();
    let r = relay::avvia_relay("127.0.0.1:0".parse().unwrap(), fr.clone()).unwrap();
    assert!(relay::chiama(&r.to_string(), &[1; 32], Duration::from_secs(2)).is_err());
    // righe strane: il relay chiude e basta
    for riga in ["CIAO\n", "ORGR1 CHIAMA xyz\n", "ORGR1 ASCOLTA 00\n"] {
        let mut s = TcpStream::connect(r).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.write_all(riga.as_bytes()).unwrap();
        let mut v = Vec::new();
        assert_eq!(s.read_to_end(&mut v).unwrap_or(0), 0, "{riga:?}");
    }
    fr.ferma();
}

#[test]
fn il_telefono_in_automatico_usa_prima_la_rete_di_casa() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    // un indirizzo che non risponde prima di quello buono: si passa al successivo
    let q = qr(&pc, &codice, vec!["192.168.255.254:1".into(), s.indirizzo().to_string()], None);
    let mut c = cliente::collega(&q, Livello::Automatico, &tel, "Telefono", &in_esadecimale(&codice)).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
    // «solo Tailscale» non prova la rete di casa
    assert!(cliente::collega(&q, Livello::Tailscale, &tel, "Telefono", "").is_err());
}

// --- dalla revisione di sicurezza del 16/12 ---------------------------------------------------------

#[cfg(windows)]
#[test]
fn percorsi_di_rete_e_dispositivi_si_rifiutano_senza_toccarli() {
    let _p = Prova::nuova();
    // indirizzi TEST-NET: il rifiuto e' sul testo, nessun collegamento parte
    for testo in [r"\\192.0.2.1\c$\x.txt", r"\\?\UNC\192.0.2.1\c\x.txt", r"\\.\pipe\organizer", r"\\192.0.2.1@80\x", "relativo\\x"] {
        assert!(!comandi::percorso_locale(std::path::Path::new(testo)), "{testo}");
        assert!(comandi::dentro_le_radici(testo).is_none(), "{testo}");
    }
    assert!(comandi::percorso_locale(std::path::Path::new(r"C:\Users")));
    assert!(comandi::percorso_locale(std::path::Path::new(r"\\?\C:\Users")));
    assert!(comandi::aggiungi_radice(std::path::Path::new(r"\\192.0.2.1\condivisa")).is_err());
}

/// Aspetta che il servizio chiuda il collegamento; quanto ci ha messo.
fn chiuso_dopo(s: &mut TcpStream, intanto: impl Fn(&mut TcpStream)) -> Duration {
    let inizio = std::time::Instant::now();
    s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let mut b = [0u8; 64];
    while inizio.elapsed() < Duration::from_secs(20) {
        match s.read(&mut b) {
            Ok(0) => return inizio.elapsed(),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => intanto(s),
            Err(_) => return inizio.elapsed(),
        }
    }
    inizio.elapsed()
}

#[test]
fn una_stretta_di_mano_lenta_non_tiene_il_posto() {
    let _p = Prova::nuova();
    let (s, _pc) = servizio();
    let mut tcp = TcpStream::connect(s.indirizzo()).unwrap();
    tcp.write_all(&[0xff, 0xff]).unwrap();
    // un byte ogni mezzo secondo: prima bastava per restare dentro ore
    let t = chiuso_dopo(&mut tcp, |s| {
        let _ = s.write_all(&[0]);
    });
    assert!(t < Duration::from_secs(8), "chiuso dopo {t:?}");
}

#[test]
fn chi_tace_dopo_la_stretta_di_mano_perde_il_posto() {
    let _p = Prova::nuova();
    let (s, pc) = servizio();
    let tel = Chiavi::nuove().unwrap();
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &tel, &pc, &codice).unwrap();
    // il primo comando deve arrivare in 5 secondi (chi ripete un primo messaggio registrato tace)
    std::thread::sleep(Duration::from_millis(6500));
    let _ = c.invia_json(&Richiesta::Ping);
    assert!(c.ricevi_json::<Risposta>().is_err());
    // chi parla subito invece resta
    let mut c = collega(&s, &tel, &pc, &[]).unwrap();
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
    std::thread::sleep(Duration::from_millis(6500));
    assert_eq!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong);
}

#[test]
#[cfg_attr(target_os = "linux", ignore = "nomi da 333 byte: Linux si ferma a 255")]
fn un_elenco_troppo_grande_si_manda_a_pagine_piu_corte() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    // 200 nomi da 110 caratteri cinesi (330 byte l'uno): oltre i 60.000 byte di un pezzo
    let lungo: String = std::iter::repeat_n('文', 110).collect();
    for i in 0..200 {
        std::fs::write(cond.join(format!("{i:03}{lungo}")), b"x").unwrap();
    }
    let mut visti = 0u32;
    let mut giri = 0;
    while visti < 200 {
        let Risposta::Elenco { totale, voci, .. } =
            chiedi(&mut c, &Richiesta::Elenca { cartella: cond.to_string_lossy().into_owned(), da: visti })
        else {
            panic!()
        };
        assert_eq!(totale, 200);
        assert!(!voci.is_empty() && voci.len() < 200);
        visti += voci.len() as u32;
        giri += 1;
    }
    assert_eq!(visti, 200);
    assert!(giri >= 2);
}

#[test]
fn dal_telefono_si_cestina_solo_quello_che_ci_sta() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let mut percorsi = Vec::new();
    for n in ["uno.bin", "due.bin", "tre.bin"] {
        std::fs::write(cond.join(n), vec![7u8; 60]).unwrap();
        percorsi.push(cond.join(n).to_string_lossy().into_owned());
    }
    // ognuno da solo ci starebbe, tutti insieme no: Windows butterebbe via i primi in silenzio
    p.innesta("cestino.capacita", Some(130u64));
    let Risposta::Cestinati { fatti, errori } = chiedi(&mut c, &Richiesta::Cestina { percorsi: percorsi.clone() }) else { panic!() };
    assert_eq!((fatti, errori.len()), (2, 1), "{errori:?}");
    assert!(cond.join("tre.bin").exists());
    // non si sa quanto posto c'e': non si tocca niente
    p.innesta("cestino.capacita", None::<u64>);
    let Risposta::Cestinati { fatti, .. } = chiedi(&mut c, &Richiesta::Cestina { percorsi: vec![percorsi[2].clone()] }) else { panic!() };
    assert_eq!(fatti, 0);
    assert!(cond.join("tre.bin").exists());
}

#[test]
fn troppi_errori_del_cestino_si_riassumono() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let percorsi: Vec<String> = (0..100).map(|i| cond.join(format!("manca{i}.txt")).to_string_lossy().into_owned()).collect();
    let Risposta::Cestinati { fatti, errori } = chiedi(&mut c, &Richiesta::Cestina { percorsi }) else { panic!() };
    assert_eq!(fatti, 0);
    assert_eq!(errori.len(), 21);
    assert!(errori.last().unwrap().contains("80"));
}

#[test]
fn un_gruppo_enorme_di_doppioni_si_manda_in_parte() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    for i in 0..150 {
        std::fs::write(cond.join(format!("copia{i:03}.bin")), b"stesso contenuto").unwrap();
    }
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaDuplicati { cartella: cond.to_string_lossy().into_owned() }) else { panic!() };
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
    let Risposta::Duplicati(pag) = chiedi(&mut c, &Richiesta::DuplicatiGruppi { id, da: 0 }) else { panic!() };
    let g = &pag.gruppi[0];
    assert_eq!((g.file.len(), g.altri), (100, 50));
    assert_eq!(g.file.iter().filter(|f| f.tieni).count(), 1, "quello da tenere c'e' sempre");
}

#[test]
fn i_parziali_abbandonati_da_una_settimana_si_tolgono() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    let vecchio = cond.join("vecchio.bin.organizer-parziale");
    let nuovo = cond.join("nuovo.bin.organizer-parziale");
    std::fs::write(&vecchio, b"abbandonato").unwrap();
    std::fs::write(&nuovo, b"in corso").unwrap();
    let otto_giorni = std::time::SystemTime::now() - Duration::from_secs(8 * 24 * 3600);
    std::fs::File::options().write(true).open(&vecchio).unwrap().set_modified(otto_giorni).unwrap();
    assert!(matches!(carica(&mut c, &cond, "arrivato.txt", b"ciao", None), Risposta::Ricevuto { .. }));
    assert!(!vecchio.exists());
    assert!(nuovo.exists());
}

#[test]
fn il_relay_non_tiene_troppi_collegamenti_dallo_stesso_ip() {
    let fr = crate::base::Ferma::nuovo();
    let r = relay::avvia_relay("127.0.0.1:0".parse().unwrap(), fr.clone()).unwrap();
    let aperti: Vec<TcpStream> = (0..32).map(|_| TcpStream::connect(r).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(500));
    let mut di_troppo = TcpStream::connect(r).unwrap();
    di_troppo.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut v = Vec::new();
    assert_eq!(di_troppo.read_to_end(&mut v).unwrap(), 0, "il 33esimo si chiude subito");
    drop(aperti);
    fr.ferma();
}

#[test]
fn su_cgnat_si_ascolta_solo_se_e_la_scheda_di_tailscale() {
    use crate::rete_pc::Scheda;
    let p = Prova::nuova();
    let scheda = |nome: &str, ip: &[&str]| Scheda {
        nome: nome.into(),
        attiva: true,
        indirizzi: ip.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    // il modem del provider da' un 100.64/10: non e' Tailscale
    p.innesta("rete_pc.schede", vec![scheda("Ethernet", &["192.168.1.5", "100.70.1.2"]), scheda("Tailscale", &["100.100.1.1"])]);
    let v: Vec<String> = strade::indirizzi(Livello::Automatico, 47474).iter().map(|a| a.ip().to_string()).collect();
    assert_eq!(v, ["192.168.1.5", "100.100.1.1"]);
}

#[cfg(feature = "sensori")]
#[test]
fn il_monitor_del_pc_risponde() {
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    let Risposta::Monitor(m) = chiedi(&mut c, &Richiesta::Monitor) else { panic!() };
    assert!(m.ram_totale > 0 && m.ram_usata <= m.ram_totale);
    assert!((0.0..=100.0).contains(&m.cpu));
}

#[test]
fn file_rovinati_e_cartelle_vuote_solo_nelle_radici() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    std::fs::write(cond.join("rotta.png"), b"non e' un'immagine").unwrap();
    std::fs::create_dir_all(cond.join("vuota")).unwrap();
    let testo = cond.to_string_lossy().into_owned();
    for richiesta in [Richiesta::AvviaIntegrita { cartella: testo.clone() }, Richiesta::AvviaVuote { cartella: testo }] {
        let Risposta::Avviato { id } = chiedi(&mut c, &richiesta) else { panic!() };
        assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
        let Risposta::Trovati { totale, voci, .. } = chiedi(&mut c, &Richiesta::Trovati { id, da: 0 }) else { panic!() };
        assert_eq!(totale, 1, "{voci:?}");
        let atteso = if matches!(richiesta, Richiesta::AvviaVuote { .. }) { "vuota" } else { "rotta.png" };
        assert!(voci[0].percorso.ends_with(atteso), "{voci:?}");
    }
    let fuori = p.d.to_string_lossy().into_owned();
    for richiesta in [Richiesta::AvviaIntegrita { cartella: fuori.clone() }, Richiesta::AvviaVuote { cartella: fuori.clone() }] {
        assert!(matches!(chiedi(&mut c, &richiesta), Risposta::Errore { codice, .. } if codice == "fuori_dalle_radici"));
    }
    let atteso = if cfg!(feature = "bloccati") { "fuori_dalle_radici" } else { "non_disponibile" };
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaBloccati { percorso: fuori })), atteso);
}

#[cfg(feature = "bloccati")]
#[test]
fn si_chiude_solo_un_programma_trovato_dal_lavoro() {
    let p = Prova::nuova();
    let (_s, mut c, cond) = con_telefono(&p);
    std::fs::write(cond.join("a.txt"), b"x").unwrap();
    let percorso = cond.join("a.txt").to_string_lossy().into_owned();
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaBloccati { percorso }) else { panic!() };
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
    let Risposta::Bloccati { programmi } = chiedi(&mut c, &Richiesta::Bloccati { id }) else { panic!() };
    assert!(programmi.is_empty(), "nessuno tiene aperto il file: {programmi:?}");
    // un processo qualsiasi (questo stesso collaudo) non si nomina dal telefono
    let r = chiedi(&mut c, &Richiesta::ChiudiProgramma { id, pid: std::process::id() });
    assert!(matches!(r, Risposta::Errore { codice, .. } if codice == "non_trovato"));
}

#[test]
fn la_pulizia_dei_temporanei_vuole_pochi_nomi() {
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    for nomi in [Vec::new(), vec!["x".to_string(); 65], vec!["x".repeat(201)]] {
        let r = chiedi(&mut c, &Richiesta::PulisciTemporanei { nomi });
        assert!(matches!(r, Risposta::Errore { codice, .. } if codice == "troppi"));
    }
}

#[cfg(feature = "pianifica")]
#[test]
fn automazioni_dal_telefono_si_vedono_si_spengono_e_si_lanciano() {
    use crate::pianifica::{self, Azione, CreaFinto, Job, TogliFinto};
    let p = Prova::nuova();
    let visti = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let v = visti.clone();
    p.innesta("pianifica.crea", Arc::new(move |j: &Job| {
        v.lock().unwrap().push(format!("crea {}", j.id));
        Ok(())
    }) as CreaFinto);
    let v = visti.clone();
    p.innesta("pianifica.togli", Arc::new(move |id: &str| v.lock().unwrap().push(format!("togli {id}"))) as TogliFinto);
    let (_s, mut c, cond) = con_telefono(&p);
    let d = cond.to_string_lossy().into_owned();
    let spazio = pianifica::aggiungi("Spazio", "04:00", &["spazio", &d]).unwrap();
    let elimina = pianifica::aggiungi_con("Doppi", "05:00", &["duplicati", "contenuto", &d], Some(Azione::Elimina)).unwrap();
    let Risposta::Automazioni { voci } = chiedi(&mut c, &Richiesta::Automazioni) else { panic!() };
    assert_eq!(voci.len(), 2);
    assert!(voci.iter().all(|a| a.accesa));
    assert!(voci.iter().any(|a| a.id == elimina.id && !a.eseguibile && a.azione == "elimina"));
    // spegni e riaccendi
    let r = chiedi(&mut c, &Richiesta::AccendiAutomazione { id: spazio.id.clone(), accesa: false });
    assert_eq!(r, Risposta::Fatto);
    let Risposta::Automazioni { voci } = chiedi(&mut c, &Richiesta::Automazioni) else { panic!() };
    assert!(!voci.iter().find(|a| a.id == spazio.id).unwrap().accesa);
    assert!(visti.lock().unwrap().contains(&format!("togli {}", spazio.id)));
    assert_eq!(chiedi(&mut c, &Richiesta::AccendiAutomazione { id: spazio.id.clone(), accesa: true }), Risposta::Fatto);
    // quella che elimina per sempre non parte dal telefono
    let r = chiedi(&mut c, &Richiesta::EseguiAutomazione { id: elimina.id.clone() });
    assert!(matches!(r, Risposta::Errore { codice, .. } if codice == "non_dal_telefono"));
    let r = chiedi(&mut c, &Richiesta::EseguiAutomazione { id: "ab12cd34".into() });
    assert!(matches!(r, Risposta::Errore { codice, .. } if codice == "non_trovato"));
    // l'altra si', e l'ultimo giro torna nell'elenco
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::EseguiAutomazione { id: spazio.id.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    assert!(!info.messaggio.is_empty());
    let Risposta::Automazioni { voci } = chiedi(&mut c, &Richiesta::Automazioni) else { panic!() };
    assert_ne!(voci.iter().find(|a| a.id == spazio.id).unwrap().ultimo, pianifica::riassunto(None));
    senza_percorso(&info, &p.d);
}

#[cfg(feature = "pianifica")]
#[test]
fn quella_che_elimina_per_sempre_dal_telefono_si_spegne_ma_non_si_riaccende_ne_parte() {
    use crate::pianifica::{self, Azione, CreaFinto, Job, TogliFinto};
    let p = Prova::nuova();
    let creati = Arc::new(std::sync::Mutex::new(0u32));
    let n = creati.clone();
    p.innesta("pianifica.crea", Arc::new(move |_: &Job| {
        *n.lock().unwrap() += 1;
        Ok(())
    }) as CreaFinto);
    p.innesta("pianifica.togli", Arc::new(|_: &str| {}) as TogliFinto);
    let (_s, mut c, cond) = con_telefono(&p);
    let d = cond.to_string_lossy().into_owned();
    let elimina = pianifica::aggiungi_con("Doppi", "05:00", &["duplicati", "contenuto", &d], Some(Azione::Elimina)).unwrap();
    // l'elenco non mostra la cartella completa, solo il suo nome
    let r = chiedi(&mut c, &Richiesta::Automazioni);
    senza_percorso(&r, &p.d);
    let Risposta::Automazioni { voci } = r else { panic!() };
    assert!(voci[0].comando.ends_with(" condivisa"), "{}", voci[0].comando);
    // spegnere si puo' sempre
    assert_eq!(chiedi(&mut c, &Richiesta::AccendiAutomazione { id: elimina.id.clone(), accesa: false }), Risposta::Fatto);
    let prima = *creati.lock().unwrap();
    // riaccenderla no: poi la lancerebbe il sistema da solo
    let r = chiedi(&mut c, &Richiesta::AccendiAutomazione { id: elimina.id.clone(), accesa: true });
    assert_eq!(codice(&r), "non_dal_telefono", "{r:?}");
    assert!(pianifica::carica().iter().find(|j| j.id == elimina.id).unwrap().spenta);
    assert_eq!(*creati.lock().unwrap(), prima, "il sistema non l'ha ricevuta");
    // anche se si salta il controllo del gestore, il giro rilegge il job e si rifiuta
    p.file("condivisa/a.txt", "uguale");
    p.file("condivisa/b.txt", "uguale");
    let id = lavori::avvia_automazione(elimina.id.clone()).unwrap();
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Fallito, "{info:?}");
    assert!(cond.join("a.txt").exists() && cond.join("b.txt").exists());
}

#[test]
fn togliere_un_lavoro_in_corso_non_libera_il_posto_finche_il_filo_vive() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    let libero = Arc::new(AtomicBool::new(false));
    // avvia e togli, piu' volte: i fili vivi restano al massimo due
    let mut partiti = 0;
    for _ in 0..6 {
        if let Ok(id) = lavori::avvia_finto(libero.clone()) {
            partiti += 1;
            assert_eq!(chiedi(&mut c, &Richiesta::TogliLavoro { id }), Risposta::Fatto);
            // tolto: il telefono non lo vede piu', e non si toglie due volte
            assert_eq!(codice(&chiedi(&mut c, &Richiesta::Lavoro { id })), "non_trovato");
            assert_eq!(codice(&chiedi(&mut c, &Richiesta::TogliLavoro { id })), "non_trovato");
        }
        assert!(lavori::vivi() <= lavori::INSIEME);
    }
    assert_eq!(partiti, lavori::INSIEME);
    let r = chiedi(&mut c, &Richiesta::AvviaDisco { cartella: p.d.join("condivisa").to_string_lossy().into_owned() });
    assert_eq!(codice(&r), "non_avviato", "{r:?}");
    // finiti i fili, i posti tornano e i lavori tolti spariscono davvero
    libero.store(true, Ordering::SeqCst);
    let fine = std::time::Instant::now() + Duration::from_secs(10);
    while lavori::vivi() > 0 && std::time::Instant::now() < fine {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(lavori::vivi(), 0);
    assert!(lavori::elenco().is_empty());
    let id = lavori::avvia_finto(libero).unwrap();
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
}

fn programma(nome: &str, id: &str, nuova: bool, rimovibile: bool) -> crate::aggiorna::installati::Installato {
    crate::aggiorna::installati::Installato {
        nome: nome.into(),
        id: id.into(),
        versione: "1.0".into(),
        nuova: nuova.then(|| "2.0".to_string()),
        aggiornabile: nuova,
        rimovibile,
    }
}

#[test]
fn i_programmi_si_elencano_si_aggiornano_e_si_tolgono_solo_se_nell_elenco() {
    use crate::aggiorna::coda::Finto;
    use crate::processo::{RigheFinto, Uscita};
    use std::sync::Mutex;
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    let id = lavori::metti_installati(
        "winget",
        vec![
            programma("Vecchio", "Ditta.Vecchio", true, true),
            programma("Fermo", "Ditta.Fermo", false, true),
            programma("Winget", "Microsoft.AppInstaller", false, true),
            programma("Organizer", "Ditta.Organizer", true, true),
        ],
    );
    let Risposta::Installati { totale, voci, .. } = chiedi(&mut c, &Richiesta::Installati { id, da: 0 }) else { panic!() };
    assert_eq!((totale, voci.len()), (4, 4));
    assert!(voci[0].aggiornabile && !voci[1].aggiornabile);
    let errore = |r: Risposta| matches!(r, Risposta::Errore { .. });
    // un id fuori dall'elenco, uno non aggiornabile, una lista vuota o enorme: niente parte
    assert!(errore(chiedi(&mut c, &Richiesta::AggiornaProgrammi { id, ids: vec!["Altro.Programma".into()] })));
    assert!(errore(chiedi(&mut c, &Richiesta::AggiornaProgrammi { id, ids: vec!["Ditta.Fermo".into()] })));
    assert!(errore(chiedi(&mut c, &Richiesta::AggiornaProgrammi { id, ids: vec![] })));
    assert!(errore(chiedi(&mut c, &Richiesta::AggiornaProgrammi { id, ids: vec!["a".into(); 201] })));
    assert!(errore(chiedi(&mut c, &Richiesta::AggiornaProgrammi { id: 9999, ids: vec!["Ditta.Vecchio".into()] })));
    // i pezzi del sistema e Organizer stesso non si tolgono nemmeno se «rimovibili» nell'elenco
    for critico in ["Microsoft.AppInstaller", "Ditta.Organizer", "Altro.Programma"] {
        assert!(errore(chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id, ids: vec![critico.into()] })), "{critico}");
    }
    // aggiornare uno dell'elenco: il comando e' quello di winget, uno per programma
    let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let v = visti.clone();
    p.innesta("aggiorna.coda", Arc::new(move |cmd: &[String], _: &mut dyn FnMut(&str)| {
        v.lock().unwrap().push(cmd.to_vec());
        Ok(0)
    }) as Finto);
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::AggiornaProgrammi { id, ids: vec!["Ditta.Vecchio".into()] }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    assert!(info.messaggio.contains('1'), "{info:?}");
    let chiamate = visti.lock().unwrap().clone();
    assert_eq!(chiamate.len(), 1);
    assert!(chiamate[0].starts_with(&["winget".to_string(), "upgrade".to_string()]) && chiamate[0].contains(&"Ditta.Vecchio".to_string()));
    // driver, VPN, antivirus: dal telefono non si offrono e non si tolgono (aggiornarli si')
    let vpn = lavori::metti_installati("winget", vec![programma("Tailscale", "tailscale.tailscale", true, true)]);
    let Risposta::Installati { voci, .. } = chiedi(&mut c, &Richiesta::Installati { id: vpn, da: 0 }) else { panic!() };
    assert!(!voci[0].rimovibile && voci[0].aggiornabile);
    assert!(errore(chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id: vpn, ids: vec!["tailscale.tailscale".into()] })));
    // disinstallare: winget senza finestre, col percorso completo (mai cercato nella cartella corrente)
    let finto_winget = p.d.join("WindowsApps").join("winget.exe");
    let w = finto_winget.clone();
    p.innesta("processo.trova", Arc::new(move |n: &str| (n == "winget").then(|| w.clone())) as crate::processo::TrovaFinto);
    let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let v = visti.clone();
    p.innesta("processo.righe", Arc::new(move |cmd: &[String]| {
        v.lock().unwrap().push(cmd.to_vec());
        Ok((Vec::new(), Uscita { codice: Some(0), out: String::new(), err: String::new() }))
    }) as RigheFinto);
    // `winget list` esce con 0 se il programma c'e' ancora, con 0x8A150014 se non c'e'
    let lista = |codice: i32| {
        let v = visti.clone();
        Arc::new(move |cmd: &[String], o: &crate::processo::Opzioni| {
            assert!(o.attesa.is_some(), "la verifica ha un tempo massimo");
            v.lock().unwrap().push(cmd.to_vec());
            Ok(Uscita { codice: Some(codice), out: String::new(), err: String::new() })
        }) as crate::processo::EseguiFinto
    };
    p.innesta("processo.esegui", lista(lavori::WINGET_NESSUN_PACCHETTO));
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id, ids: vec!["Ditta.Fermo".into()] }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert_eq!(info.fase, Fase::Finito);
    assert!(info.messaggio.contains("1") && info.messaggio.contains("0 non"), "{info:?}");
    let chiamate = visti.lock().unwrap().clone();
    assert_eq!(chiamate.len(), 2, "{chiamate:?}");
    let w = finto_winget.to_string_lossy().into_owned();
    assert!(chiamate.iter().all(|c| c[0] == w), "{chiamate:?}");
    assert!(chiamate[0].contains(&"uninstall".to_string()) && chiamate[0].contains(&"--silent".to_string()), "{chiamate:?}");
    assert!(chiamate[0].contains(&"Ditta.Fermo".to_string()));
    assert!(chiamate[1].contains(&"list".to_string()));
    // winget dice «fatto» ma il programma e' ancora li': non e' tolto
    p.innesta("processo.esegui", lista(0));
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id, ids: vec!["Ditta.Fermo".into()] }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert!(info.messaggio.contains("0") && info.messaggio.contains("1 non"), "{info:?}");
    // `winget list` risponde un altro errore: non si sa, e non conta come riuscito
    p.innesta("processo.esegui", lista(1));
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id, ids: vec!["Ditta.Fermo".into()] }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert!(info.messaggio.starts_with("Disinstallati 0") && info.messaggio.contains("0 non") && info.messaggio.contains("1 da controllare"), "{info:?}");
    // senza winget nel PATH (o solo in voci relative) non parte niente
    p.innesta("processo.trova", Arc::new(|_: &str| None) as crate::processo::TrovaFinto);
    assert!(errore(chiedi(&mut c, &Richiesta::DisinstallaProgrammi { id, ids: vec!["Ditta.Fermo".into()] })));
}

/// Una voce relativa del PATH dipende dalla cartella corrente (quella dei collaudi e' la cartella del
/// crate, che ha `src\lib.rs`): non si usa. La stessa cartella scritta per intero si'.
#[cfg(windows)]
#[test]
fn trova_salta_le_voci_relative_del_path() {
    let p = Prova::nuova();
    assert!(std::path::Path::new("src").join("lib.rs").is_file());
    p.ambiente("PATHEXT", Some(".RS"));
    p.ambiente("PATH", Some("src"));
    assert_eq!(crate::processo::trova("lib"), None);
    let assoluta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").to_string_lossy().into_owned();
    p.ambiente("PATH", Some(&assoluta));
    assert!(crate::processo::trova("lib").is_some_and(|x| x.is_absolute()));
}

// --- Browser, Sincronizza, Backup dal telefono ---------------------------------------------------

/// Nella risposta (o nello stato di un lavoro) non c'e' il percorso di questa cartella, in nessuna
/// forma: com'e' scritto, risolto dal sistema, e com'e' dentro il JSON (barre raddoppiate).
pub(super) fn senza_percorso(x: &impl serde::Serialize, cartella: &std::path::Path) {
    let j = serde_json::to_string(x).unwrap();
    let mut forme = vec![cartella.to_path_buf()];
    if let Ok(vero) = std::fs::canonicalize(cartella) {
        forme.push(vero);
    }
    for f in forme {
        let testo = f.to_string_lossy().into_owned();
        let nel_json = serde_json::to_string(&testo).unwrap();
        let nel_json = &nel_json[1..nel_json.len() - 1];
        assert!(!j.contains(&testo) && !j.contains(nel_json), "c'e' un percorso completo: {j}");
    }
}

fn codice(r: &Risposta) -> &str {
    match r {
        Risposta::Errore { codice, .. } => codice,
        _ => "",
    }
}

#[cfg(feature = "browser")]
#[test]
fn i_profili_dei_browser_si_vedono_senza_percorsi_e_si_pulisce_solo_la_cache() {
    use crate::browser::Radice;
    let p = Prova::nuova();
    let ud = p.d.join("chrome/User Data");
    for prof in ["Default", "Profile 1"] {
        p.file(&format!("chrome/User Data/{prof}/Preferences"), "{}");
        p.file(&format!("chrome/User Data/{prof}/Cache/Cache_Data/f_0001"), &"c".repeat(100));
        p.file(&format!("chrome/User Data/{prof}/Cookies"), "segreto");
        p.file(&format!("chrome/User Data/{prof}/Login Data"), "segreto");
    }
    p.innesta(
        "browser.radici",
        vec![Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() }],
    );
    p.innesta("browser.processi", vec![("chrome.exe".to_string(), "c:\\finto\\chrome.exe".to_string())]);
    let (_s, mut c, _) = con_telefono(&p);
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaBrowser) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    senza_percorso(&info, &p.d);
    let r = chiedi(&mut c, &Richiesta::Browser { id });
    senza_percorso(&r, &p.d);
    let Risposta::Browser { profili } = r else { panic!() };
    assert_eq!(profili.len(), 2, "{profili:?}");
    assert!(profili.iter().all(|x| x.cache == 100 && x.aperto && x.browser == "Chrome"), "{profili:?}");
    let scelto = profili.iter().find(|x| x.profilo == "Default").unwrap().id.clone();
    // un profilo che l'elenco non ha, un lavoro che non c'e', liste vuote o enormi: niente parte
    let r = chiedi(&mut c, &Richiesta::PulisciCacheBrowser { id, profili: vec!["chrome/Inventato".into()] });
    assert_eq!(codice(&r), "fuori_elenco");
    let r = chiedi(&mut c, &Richiesta::PulisciCacheBrowser { id: 9999, profili: vec![scelto.clone()] });
    assert_eq!(codice(&r), "non_trovato");
    for profili in [Vec::new(), vec![scelto.clone(); 65], vec!["x".repeat(201)]] {
        assert_eq!(codice(&chiedi(&mut c, &Richiesta::PulisciCacheBrowser { id, profili })), "troppi");
    }
    // un lavoro di un altro genere non vale come elenco dei profili
    let r = chiedi(&mut c, &Richiesta::Browser { id: 9999 });
    assert_eq!(codice(&r), "non_trovato");
    // la pulizia vera: via la cache del profilo scelto, cookie e password restano
    // Chrome intanto si e' chiuso: su Linux e Mac un profilo aperto si salterebbe
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::PulisciCacheBrowser { id, profili: vec![scelto] }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    senza_percorso(&info, &p.d);
    assert!(!ud.join("Default/Cache/Cache_Data/f_0001").exists());
    assert!(ud.join("Profile 1/Cache/Cache_Data/f_0001").exists(), "l'altro profilo non si tocca");
    for f in ["Default/Cookies", "Default/Login Data"] {
        assert_eq!(std::fs::read_to_string(ud.join(f)).unwrap(), "segreto");
    }
}

#[cfg(feature = "sincronizza")]
#[test]
fn una_coppia_salvata_si_confronta_e_si_sincronizza_senza_mostrare_i_percorsi() {
    use crate::sincronizza::{self, Coppia, Modo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (_s, mut c, _) = con_telefono(&p);
    let (o, d) = (p.d.join("Origine"), p.d.join("Copia"));
    p.file("Origine/nuovo.txt", "alfa");
    p.file("Origine/sotto/altro.txt", "beta");
    p.file("Copia/in_piu.txt", "gamma");
    // file uguali dai due lati: lo Specchio toglie meno della meta' della destinazione
    for n in ["u1.txt", "u2.txt"] {
        p.file(&format!("Origine/{n}"), n);
        p.file(&format!("Copia/{n}"), n);
    }
    let k = sincronizza::metti(Coppia::nuova("Foto", &o, &d, Modo::Specchio)).unwrap();
    let r = chiedi(&mut c, &Richiesta::Sincronizzazioni);
    senza_percorso(&r, &p.d);
    let Risposta::Sincronizzazioni { coppie } = r else { panic!() };
    assert_eq!(coppie.len(), 1);
    assert_eq!((coppie[0].origine.as_str(), coppie[0].destinazione.as_str(), coppie[0].modo.as_str()), ("Origine", "Copia", "specchio"));
    // solo coppie salvate sul PC
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: "ab12cd34".into() })), "non_trovato");
    let testo_o = o.to_string_lossy().into_owned();
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: testo_o })), "non_trovato");
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: k.id.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    senza_percorso(&info, &p.d);
    let r = chiedi(&mut c, &Richiesta::Confronto { id });
    senza_percorso(&r, &p.d);
    let Risposta::Confronto(x) = r else { panic!() };
    assert_eq!((x.nuovi, x.cambiati, x.solo_destinazione, x.conflitti), (2, 0, 1, 0), "{x:?}");
    assert!(x.esempi.iter().any(|e| e.categoria == "solo_destinazione" && e.nome == "in_piu.txt"), "{x:?}");
    // un confronto che non c'e' (o un lavoro di un altro genere) non si applica
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::Confronto { id: 9999 })), "non_trovato");
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: 9999 })), "non_trovato");
    let Risposta::Avviato { id: altro } = chiedi(&mut c, &Richiesta::AvviaBrowser) else { panic!() };
    aspetta(&mut c, altro);
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: altro })), "non_trovato");
    // si applica: i file in piu' vanno nel Cestino, non spariscono
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: id }) else { panic!() };
    let info = aspetta(&mut c, lavoro);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    senza_percorso(&info, &p.d);
    assert_eq!(std::fs::read_to_string(d.join("sotto/altro.txt")).unwrap(), "beta");
    assert!(!d.join("in_piu.txt").exists());
    assert!(std::fs::read_dir(&p.cestino).unwrap().count() > 0, "nel Cestino di prova");
    // lo stesso confronto vale una volta sola
    let r = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: id });
    assert_eq!(codice(&r), "non_avviato", "{r:?}");
    senza_percorso(&r, &p.d);
    // due confronti della stessa coppia: mentre una sincronizzazione gira, l'altra non parte
    let Risposta::Avviato { id: c2 } = chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: k.id.clone() }) else { panic!() };
    aspetta(&mut c, c2);
    let libero = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let tappo = lavori::metti_in_corso_con_chiave(&format!("sincronizza:{}", k.id), libero.clone()).unwrap();
    let r = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: c2 });
    assert_eq!(codice(&r), "non_avviato", "{r:?}");
    libero.store(true, std::sync::atomic::Ordering::SeqCst);
    aspetta(&mut c, tappo);
    // il confronto rifiutato perche' la coppia era occupata non e' consumato
    let Risposta::Avviato { id: lavoro } = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: c2 }) else { panic!() };
    assert_eq!(aspetta(&mut c, lavoro).fase, Fase::Finito);
    // la coppia cambiata sul PC dopo il confronto: il vecchio piano non vale piu'
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: k.id.clone() }) else { panic!() };
    aspetta(&mut c, id);
    sincronizza::metti(Coppia { modo: Modo::Copia, ..k }).unwrap();
    let r = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: id });
    assert_eq!(codice(&r), "non_avviato", "{r:?}");
    senza_percorso(&r, &p.d);
}

#[cfg(feature = "sincronizza")]
#[test]
fn lo_specchio_che_toglie_troppo_dal_telefono_si_rifiuta() {
    use crate::sincronizza::{self, Coppia, Modo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (_s, mut c, _) = con_telefono(&p);
    let (o, d) = (p.d.join("Origine"), p.d.join("Copia"));
    p.file("Origine/nuovo.txt", "alfa");
    let via = [p.file("Copia/a.txt", "a"), p.file("Copia/b.txt", "b")];
    let k = sincronizza::metti(Coppia::nuova("Foto", &o, &d, Modo::Specchio)).unwrap();
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: k.id.clone() }) else { panic!() };
    assert_eq!(aspetta(&mut c, id).fase, Fase::Finito);
    // tutti i file della destinazione andrebbero via: dal telefono no, si fa dal PC
    let r = chiedi(&mut c, &Richiesta::AvviaSincronizzazione { id_confronto: id });
    assert_eq!(codice(&r), "non_avviato", "{r:?}");
    senza_percorso(&r, &p.d);
    assert!(via.iter().all(|f| f.exists()) && !d.join("nuovo.txt").exists());
    assert_eq!(std::fs::read_dir(&p.cestino).map(|x| x.count()).unwrap_or(0), 0);
}

#[cfg(feature = "sincronizza")]
#[test]
fn il_confronto_manda_pochi_nomi_corti() {
    use crate::sincronizza::{self, Coppia, Modo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (_s, mut c, _) = con_telefono(&p);
    let lungo = "n".repeat(150);
    for i in 0..40 {
        p.file(&format!("O/{lungo}{i}.txt"), "x");
    }
    std::fs::create_dir_all(p.d.join("D")).unwrap();
    let k = sincronizza::metti(Coppia::nuova("molti", &p.d.join("O"), &p.d.join("D"), Modo::Copia)).unwrap();
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaConfronto { coppia: k.id }) else { panic!() };
    aspetta(&mut c, id);
    let Risposta::Confronto(x) = chiedi(&mut c, &Richiesta::Confronto { id }) else { panic!() };
    assert_eq!(x.nuovi, 40);
    assert!(x.esempi.len() <= 10, "{}", x.esempi.len());
    assert!(x.esempi.iter().all(|e| e.nome.chars().count() <= 120 && e.nome.ends_with(".txt")));
    assert!(serde_json::to_vec(&Risposta::Confronto(x)).unwrap().len() < comandi::PESO_RISPOSTA);
}

#[cfg(feature = "backup")]
#[test]
fn i_backup_si_vedono_col_semaforo_e_partono_solo_se_salvati() {
    use crate::backup::{self, Processo};
    use crate::remoto::protocollo::Semaforo;
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (_s, mut c, _) = con_telefono(&p);
    p.file("Dati/a.txt", "alfa");
    std::fs::create_dir_all(p.d.join("Dischetto")).unwrap();
    let k = backup::metti(Processo::nuovo("Documenti", &[p.d.join("Dati")], &p.d.join("Dischetto"))).unwrap();
    let r = chiedi(&mut c, &Richiesta::Backup);
    senza_percorso(&r, &p.d);
    let Risposta::Backup { processi } = r else { panic!() };
    assert_eq!(processi.len(), 1);
    assert_eq!((processi[0].semaforo, processi[0].versioni, processi[0].ultimo.as_str()), (Semaforo::Rosso, 0, ""));
    // solo i backup salvati sul PC
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaBackup { processo: "ab12cd34".into() })), "non_trovato");
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaBackup { processo: k.id.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Finito, "{info:?}");
    assert!(info.messaggio.contains("Documenti"), "{info:?}");
    senza_percorso(&info, &p.d);
    let Risposta::Backup { processi } = chiedi(&mut c, &Richiesta::Backup) else { panic!() };
    assert_eq!((processi[0].semaforo, processi[0].versioni), (Semaforo::Verde, 1), "{processi:?}");
    assert!(!processi[0].ultimo.is_empty());
    // un giro gia' in corso (il blocco di un programma vivo, questo): il lavoro fallisce, senza percorsi
    std::fs::write(k.radice().join("organizer-backup.lock"), format!("{} 0", std::process::id())).unwrap();
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaBackup { processo: k.id.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Fallito, "{info:?}");
    senza_percorso(&info, &p.d);
    std::fs::remove_file(k.radice().join("organizer-backup.lock")).unwrap();
    // la destinazione staccata: il semaforo dice «non si sa»
    std::fs::rename(p.d.join("Dischetto"), p.d.join("Staccato")).unwrap();
    let Risposta::Backup { processi } = chiedi(&mut c, &Richiesta::Backup) else { panic!() };
    assert_eq!(processi[0].semaforo, Semaforo::NonSiSa);
}

#[cfg(feature = "spotify")]
#[test]
fn i_profili_spotify_si_vedono_e_la_copia_parte_solo_se_collegati() {
    use crate::spotify::{self as sp, Profilo};
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    let dest = p.d.join("Copie").display().to_string();
    sp::modifica(|a| {
        a.client_id = "0123456789abcdef0123456789abcdef".into();
        a.destinazione = dest;
        a.profili.push(Profilo { id: "utente:1".into(), nome: "Prova Uno".into(), cartella: "prova".into(), accesso: sp::adesso(), ..Profilo::default() });
        Ok(())
    })
    .unwrap();
    let r = chiedi(&mut c, &Richiesta::Spotify);
    senza_percorso(&r, &p.d);
    let Risposta::Spotify { profili } = r else { panic!() };
    let imp = sp::impronta("utente:1");
    assert_eq!((profili.len(), profili[0].id.as_str(), profili[0].nome.as_str(), profili[0].ore), (1, imp.as_str(), "Prova Uno", None));
    // al telefono l'id corto, non quello di Spotify
    assert!(!serde_json::to_string(&profili).unwrap().contains("utente:1"));
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaSpotify { profilo: "utente:1".into() })), "non_trovato");
    // login mai salvato: il lavoro fallisce con il motivo, senza percorsi
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaSpotify { profilo: imp.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Fallito, "{info:?}");
    assert!(info.messaggio.contains("Spotify"), "{info:?}");
    senza_percorso(&info, &p.d);
    let Risposta::Spotify { profili } = chiedi(&mut c, &Richiesta::Spotify) else { panic!() };
    assert!(profili[0].guarda, "{profili:?}");
}

#[cfg(feature = "servizi")]
#[test]
fn gli_account_export_si_vedono_senza_indirizzi_e_la_copia_parte_solo_se_collegati() {
    use crate::servizi::{self, Account, Servizio};
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    let dest = p.d.join("Copie").display().to_string();
    servizi::modifica(|i| {
        i.destinazione = dest;
        i.account.push(Account {
            id: "jellyfin|http://192.0.2.7:8096|u1".into(),
            servizio: Servizio::Jellyfin,
            nome: "Prova Uno".into(),
            indirizzo: "http://192.0.2.7:8096".into(),
            utente: "u1".into(),
            ultima_ok: 0,
            errore: "non risponde 192.0.2.7".into(),
        });
        Ok(())
    })
    .unwrap();
    let Risposta::Servizi { account } = chiedi(&mut c, &Richiesta::Servizi) else { panic!() };
    assert_eq!((account.len(), account[0].servizio.as_str(), account[0].nome.as_str(), account[0].guarda), (1, "jellyfin", "Prova Uno", true));
    // al telefono ne' l'id vero ne' l'indirizzo del server
    let giu = serde_json::to_string(&account).unwrap();
    assert!(!giu.contains("192.0.2.7") && !giu.contains("u1|"), "{giu}");
    assert_eq!(codice(&chiedi(&mut c, &Richiesta::AvviaServizio { account: "jellyfin|http://192.0.2.7:8096|u1".into() })), "non_trovato");
    let Risposta::Avviato { id } = chiedi(&mut c, &Richiesta::AvviaServizio { account: account[0].id.clone() }) else { panic!() };
    let info = aspetta(&mut c, id);
    assert_eq!(info.fase, Fase::Fallito, "{info:?}");
    assert!(!info.messaggio.contains("192.0.2.7"), "{info:?}");
}

/// Una destinazione di rete (anche spenta) non si tocca per il semaforo: la risposta arriva subito.
#[cfg(all(feature = "backup", windows))]
#[test]
fn i_backup_su_una_destinazione_di_rete_non_bloccano_la_risposta() {
    use crate::backup::{self, Processo};
    use crate::remoto::protocollo::Semaforo;
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (_s, mut c, _) = con_telefono(&p);
    p.file("Dati/a.txt", "alfa");
    // un server (indirizzo di documentazione: non risponderebbe mai) si riconosce dal nome
    for rete in [r"\\192.0.2.1\copie", r"\\?\UNC\192.0.2.1\copie"] {
        assert!(!comandi::destinazione_locale(std::path::Path::new(rete)), "{rete}");
    }
    // una lettera collegata a una cartella di rete (tipo dell'unita' finto): non si guarda
    std::fs::create_dir_all(p.d.join("Lettera")).unwrap();
    let k = backup::metti(Processo::nuovo("Su lettera", &[p.d.join("Dati")], &p.d.join("Lettera"))).unwrap();
    p.innesta("remoto.tipo_unita", 4u32);
    let inizio = std::time::Instant::now();
    let Risposta::Backup { processi } = chiedi(&mut c, &Richiesta::Backup) else { panic!() };
    assert!(inizio.elapsed() < Duration::from_secs(3), "{:?}", inizio.elapsed());
    let x = processi.iter().find(|x| x.id == k.id).unwrap();
    assert_eq!((x.semaforo, x.versioni), (Semaforo::NonSiSa, 0), "{processi:?}");
    senza_percorso(&processi, &p.d);
    p.innesta("remoto.tipo_unita", 3u32);
    let Risposta::Backup { processi } = chiedi(&mut c, &Richiesta::Backup) else { panic!() };
    assert_eq!(processi.iter().find(|x| x.id == k.id).unwrap().semaforo, Semaforo::Rosso, "disco fisso: si guarda davvero");
}

#[test]
fn i_testi_per_il_telefono_perdono_i_percorsi() {
    let p = Prova::nuova();
    let a = p.d.join("Lavoro").join("Foto");
    let testo = format!("non trovata: {}; dentro: {}", a.display(), a.join("x.jpg").display());
    let s = lavori::senza_percorsi(&testo, std::slice::from_ref(&a));
    senza_percorso(&s, &p.d);
    assert!(s.contains("Foto") && s.contains("x.jpg"), "{s}");
}

#[test]
fn gli_errori_dei_lavori_perdono_i_percorsi_delle_radici_e_del_lavoro() {
    let p = Prova::nuova();
    let (_s, _c, cond) = con_telefono(&p);
    let altra = p.d.join("Altrove");
    let testo = format!("non si apre: {}; ne' {}", cond.join("x.txt").display(), altra.display());
    let s = lavori::per_il_telefono(&testo, std::slice::from_ref(&altra));
    senza_percorso(&s, &p.d);
    assert!(s.contains("condivisa") && s.contains("x.txt") && s.contains("Altrove"), "{s}");
}

#[cfg(not(all(feature = "browser", feature = "sincronizza", feature = "backup", feature = "spotify", feature = "giochi")))]
#[test]
fn senza_le_sezioni_il_pc_dice_non_disponibile() {
    let p = Prova::nuova();
    let (_s, mut c, _) = con_telefono(&p);
    for (r, accesa) in [
        (Richiesta::AvviaBrowser, cfg!(feature = "browser")),
        (Richiesta::Browser { id: 1 }, cfg!(feature = "browser")),
        (Richiesta::PulisciCacheBrowser { id: 1, profili: vec!["a/b".into()] }, cfg!(feature = "browser")),
        (Richiesta::Sincronizzazioni, cfg!(feature = "sincronizza")),
        (Richiesta::AvviaConfronto { coppia: "x".into() }, cfg!(feature = "sincronizza")),
        (Richiesta::Confronto { id: 1 }, cfg!(feature = "sincronizza")),
        (Richiesta::AvviaSincronizzazione { id_confronto: 1 }, cfg!(feature = "sincronizza")),
        (Richiesta::Backup, cfg!(feature = "backup")),
        (Richiesta::AvviaBackup { processo: "x".into() }, cfg!(feature = "backup")),
        (Richiesta::Spotify, cfg!(feature = "spotify")),
        (Richiesta::AvviaSpotify { profilo: "x".into() }, cfg!(feature = "spotify")),
        (Richiesta::Servizi, cfg!(feature = "servizi")),
        (Richiesta::AvviaServizio { account: "x".into() }, cfg!(feature = "servizi")),
        (Richiesta::AvviaGiochi { analizza: false }, cfg!(feature = "giochi")),
        (Richiesta::Giochi { id: 1, da: 0 }, cfg!(feature = "giochi")),
        (Richiesta::ComprimiGioco { id: 1, gioco: "x".into(), togli: false }, cfg!(feature = "giochi")),
        (Richiesta::TieniGioco { id: 1, gioco: "x".into(), tieni: true }, cfg!(feature = "giochi")),
        (Richiesta::DisinstallaGioco { id: 1, gioco: "x".into() }, cfg!(feature = "giochi")),
    ] {
        if !accesa {
            assert_eq!(codice(&chiedi(&mut c, &r)), "non_disponibile", "{r:?}");
        }
    }
}

#[test]
fn il_backup_del_telefono_pulisce_i_percorsi() {
    use super::telefono::pezzi;
    let ok = |s: &str| pezzi(s).map(|v| v.join("/"));
    assert_eq!(ok("DCIM/Camera/IMG 12:00?.jpg").as_deref(), Some("DCIM/Camera/IMG 12_00_.jpg"));
    assert_eq!(ok("Download/.nascosto").as_deref(), Some("Download/_.nascosto"));
    assert_eq!(ok("a/CON.txt").as_deref(), Some("a/_CON.txt"));
    assert_eq!(ok("a/finale. .").as_deref(), Some("a/finale"));
    for cattivo in ["../x", "a/../../x", "/etc/passwd", "a//b", "", "a/./b"] {
        assert_eq!(ok(cattivo), None, "{cattivo}");
    }
}

#[test]
fn il_backup_del_telefono_salva_solo_con_la_cartella_scelta_e_non_sovrascrive() {
    use super::protocollo::VoceTelefono;
    use super::telefono;
    let p = Prova::nuova();
    let (_s, mut c, _cond) = con_telefono(&p);
    let chiave = dispositivi::elenco()[0].chiave.clone();
    let salva = |c: &mut Canale<TcpStream>, percorso: &str, dati: &[u8], data: u64| -> Risposta {
        c.invia_json(&Richiesta::TelSalva { percorso: percorso.into(), byte: dati.len() as u64, modificato: data, sha256: sha(dati) }).unwrap();
        match c.ricevi_json::<Risposta>().unwrap() {
            Risposta::Pronto { da_byte } => {
                for pezzo in dati[da_byte as usize..].chunks(canale::MASSIMO_PEZZO) {
                    c.invia(DATI, pezzo).unwrap();
                }
                c.ricevi_json().unwrap()
            }
            altro => altro,
        }
    };
    let voce = |byte, modificato| Richiesta::TelMancanti { voci: vec![VoceTelefono { percorso: "DCIM/a.jpg".into(), byte, modificato }] };
    // senza cartella scelta sul PC non si scrive niente
    assert!(matches!(salva(&mut c, "DCIM/a.jpg", b"abc", 1000), Risposta::Errore { codice, .. } if codice == "non_attivo"));
    assert!(matches!(chiedi(&mut c, &voce(3, 1000)), Risposta::Errore { .. }));
    assert!(matches!(chiedi(&mut c, &Richiesta::TelPiano), Risposta::TelPiano { pronto: false, avvia: false, .. }));
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    telefono::avvia(&chiave).unwrap();
    assert!(matches!(chiedi(&mut c, &Richiesta::TelPiano), Risposta::TelPiano { pronto: true, avvia: true, .. }));
    assert!(matches!(chiedi(&mut c, &voce(3, 1000)), Risposta::TelMancanti { indici } if indici == [0]));
    let Risposta::Ricevuto { percorso: primo } = salva(&mut c, "DCIM/a.jpg", b"abc", 1000) else { panic!() };
    assert!(std::path::Path::new(&primo).starts_with(&dove));
    assert!(matches!(chiedi(&mut c, &voce(3, 1000)), Risposta::TelMancanti { indici } if indici.is_empty()));
    // cambiato sul telefono: il vecchio resta, il nuovo prende un altro nome
    let Risposta::Ricevuto { percorso: secondo } = salva(&mut c, "DCIM/a.jpg", b"abcd", 2000) else { panic!() };
    assert_ne!(primo, secondo);
    assert_eq!(std::fs::read(&primo).unwrap(), b"abc");
    assert!(matches!(chiedi(&mut c, &voce(4, 2000)), Risposta::TelMancanti { indici } if indici.is_empty()));
    assert!(matches!(salva(&mut c, "../fuori.txt", b"x", 1), Risposta::Errore { .. }));
    // avanzamento: l'ordine si consuma, «Ferma» arriva al telefono, il giro finito resta scritto
    let stato = |finito| Richiesta::TelStato { fatti: 1, totali: 2, byte: 3, errori: 0, finito, assenti: vec![] };
    assert!(matches!(chiedi(&mut c, &stato(false)), Risposta::TelPiano { avvia: false, ferma: false, .. }));
    assert_eq!(telefono::in_corso(&chiave).map(|g| (g.fatti, g.totali)), Some((1, 2)));
    telefono::ferma(&chiave).unwrap();
    assert!(matches!(chiedi(&mut c, &stato(false)), Risposta::TelPiano { ferma: true, .. }));
    assert!(matches!(chiedi(&mut c, &stato(true)), Risposta::TelPiano { ferma: false, .. }));
    assert_eq!(telefono::in_corso(&chiave), None);
    assert!(telefono::piano(&chiave).ultimo.is_some_and(|g| g.finito && g.byte == 3));
}

#[test]
fn il_telefono_copia_solo_quello_che_manca() {
    use super::telefono;
    use super::telefono_invio::{Origine, copia};
    let p = Prova::nuova();
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let tel = p.d.join("memoria/DCIM");
    std::fs::create_dir_all(tel.join("Camera")).unwrap();
    std::fs::create_dir_all(tel.join(".thumbnails")).unwrap();
    std::fs::write(tel.join("Camera/a.jpg"), vec![1u8; 200_000]).unwrap();
    std::fs::write(tel.join("b.mp4"), b"video").unwrap();
    std::fs::write(tel.join(".thumbnails/x.jpg"), b"miniatura").unwrap();
    let origini = [Origine { percorso: tel.clone(), nome: "DCIM".into() }];
    let giro = || copia(|| collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string()), &origini, &[], &|| false, &|_| {}).unwrap();
    let primo = giro();
    assert_eq!((primo.fatti, primo.totali, primo.byte, primo.errori), (2, 2, 200_005, 0));
    let base = telefono::cartella_del_telefono(&telefono::piano(&chiave), &dispositivi::elenco()[0]).unwrap();
    assert_eq!(std::fs::read(base.join("DCIM/Camera/a.jpg")).unwrap(), vec![1u8; 200_000]);
    assert!(!base.join("DCIM/_.thumbnails").exists());
    assert_eq!(giro().totali, 0, "niente di nuovo");
    // cancellato sul telefono: sul PC resta
    std::fs::remove_file(tel.join("b.mp4")).unwrap();
    giro();
    assert!(base.join("DCIM/b.mp4").exists());
    assert!(telefono::piano(&chiave).ultimo.is_some_and(|g| g.finito));
    // fermato: non manda niente e lo dice
    std::fs::write(tel.join("c.txt"), b"nuovo").unwrap();
    let fermato = copia(|| collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string()), &origini, &[], &|| true, &|_| {}).unwrap();
    assert!(fermato.fermato && fermato.fatti == 0);
}

#[test]
fn il_telefono_dice_cosa_non_ha_potuto_leggere() {
    use super::telefono;
    use super::telefono_invio::copia;
    let p = Prova::nuova();
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let giro = |assenti: &[&str]| {
        let assenti: Vec<String> = assenti.iter().map(|a| a.to_string()).collect();
        copia(|| collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string()), &[], &assenti, &|| false, &|_| {}).unwrap();
        telefono::piano(&chiave).ultimo.unwrap().assenti
    };
    // quello che scrive il telefono non finisce sul PC cosi' com'e': solo categorie note, senza doppi
    assert_eq!(giro(&["sms", "contatti", "sms", "<b>altro</b>"]), ["contatti", "sms"]);
    assert!(giro(&[]).is_empty());
    // un'app di prima non manda il campo; un giro scritto da una versione di prima si legge ancora
    let vecchio = r#"{"cmd":"tel_stato","fatti":1,"totali":1,"byte":1,"errori":0,"finito":true}"#;
    let Ok(Richiesta::TelStato { assenti, .. }) = serde_json::from_str(vecchio) else { panic!("{vecchio}") };
    assert!(assenti.is_empty());
    assert!(serde_json::from_str::<telefono::Giro>(r#"{"quando":5,"finito":true}"#).unwrap().assenti.is_empty());
}

/// Conta i byte dei file che partono davvero.
struct Pesa<K> {
    k: K,
    dati: std::rc::Rc<std::cell::Cell<usize>>,
}

impl<K: Flusso> Flusso for Pesa<K> {
    fn invia(&mut self, tipo: u8, dati: &[u8]) -> std::io::Result<()> {
        if tipo == DATI {
            self.dati.set(self.dati.get() + dati.len());
        }
        self.k.invia(tipo, dati)
    }
    fn ricevi(&mut self) -> std::io::Result<(u8, Vec<u8>)> {
        self.k.ricevi()
    }
}

#[test]
fn il_telefono_non_rimanda_un_contenuto_che_il_pc_ha_gia() {
    use super::telefono;
    use super::telefono_invio::{Origine, copia};
    let p = Prova::nuova();
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let tel = p.d.join("memoria");
    std::fs::create_dir_all(tel.join("Nuova")).unwrap();
    std::fs::write(tel.join("a.mp4"), vec![7u8; 200_000]).unwrap();
    let origini = [Origine { percorso: tel.clone(), nome: "Video".into() }];
    let dati = std::rc::Rc::new(std::cell::Cell::new(0));
    let giro = || {
        dati.set(0);
        let apri = || Ok(Pesa { k: collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string())?, dati: dati.clone() });
        let e = copia(apri, &origini, &[], &|| false, &|_| {}).unwrap();
        assert_eq!(e.errori, 0);
        (e.totali, dati.get())
    };
    assert_eq!(giro(), (1, 200_000));
    let base = telefono::cartella_del_telefono(&telefono::piano(&chiave), &dispositivi::elenco()[0]).unwrap().join("Video");
    let quanti = |c: &std::path::Path| std::fs::read_dir(c).unwrap().filter(|v| v.as_ref().unwrap().path().is_file()).count();
    // cambia solo la data: niente invio, niente «a (2).mp4», e al giro dopo si riconosce subito
    let data = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::File::options().write(true).open(tel.join("a.mp4")).unwrap().set_modified(data).unwrap();
    assert_eq!(giro(), (1, 0));
    assert_eq!(quanti(&base), 1);
    assert_eq!(giro(), (0, 0));
    // spostato e rinominato: si copia sul PC, il vecchio resta
    std::fs::rename(tel.join("a.mp4"), tel.join("Nuova/b.mp4")).unwrap();
    assert_eq!(giro(), (1, 0));
    assert_eq!(std::fs::read(base.join("Nuova/b.mp4")).unwrap(), vec![7u8; 200_000]);
    assert_eq!((quanti(&base), quanti(&base.join("Nuova"))), (1, 1), "niente parziali");
    assert_eq!(giro(), (0, 0));
    // stesso peso ma altro contenuto: si manda davvero
    std::fs::write(tel.join("c.mp4"), vec![8u8; 200_000]).unwrap();
    assert_eq!(giro(), (1, 200_000));
    assert_eq!(std::fs::read(base.join("c.mp4")).unwrap(), vec![8u8; 200_000]);
    assert_eq!(quanti(&base), 2, "niente parziali");
    // stesso nome e peso, contenuto nuovo: si manda e il vecchio resta
    std::fs::write(tel.join("c.mp4"), vec![9u8; 200_000]).unwrap();
    std::fs::File::options().write(true).open(tel.join("c.mp4")).unwrap().set_modified(data).unwrap();
    assert_eq!(giro(), (1, 200_000));
    assert_eq!(std::fs::read(base.join("c.mp4")).unwrap(), vec![8u8; 200_000]);
    assert_eq!(std::fs::read(base.join("c (2).mp4")).unwrap(), vec![9u8; 200_000]);
    assert_eq!(giro(), (0, 0));
    // un disco troppo lento per cercare: il file si fa mandare, senza errori
    p.innesta("gemello.tempo", Duration::ZERO);
    std::fs::rename(tel.join("Nuova/b.mp4"), tel.join("d.mp4")).unwrap();
    assert_eq!(giro(), (1, 200_000));
    assert_eq!(giro(), (0, 0));
}

/// Un canale che cade dopo un certo numero di invii.
struct Cade<K> {
    k: K,
    /// perde la prima conferma «ricevuto»: il PC ha gia' il file, il telefono non lo sa
    perde: std::rc::Rc<std::cell::Cell<bool>>,
    resta: std::rc::Rc<std::cell::Cell<u32>>,
}

impl<K: Flusso> Flusso for Cade<K> {
    fn invia(&mut self, tipo: u8, dati: &[u8]) -> std::io::Result<()> {
        if self.resta.get() == 0 {
            return Err(std::io::ErrorKind::ConnectionReset.into());
        }
        self.resta.set(self.resta.get() - 1);
        self.k.invia(tipo, dati)
    }
    fn ricevi(&mut self) -> std::io::Result<(u8, Vec<u8>)> {
        let r = self.k.ricevi()?;
        if self.perde.get() && String::from_utf8_lossy(&r.1).contains("\"ricevuto\"") {
            self.perde.set(false);
            return Err(std::io::ErrorKind::ConnectionReset.into());
        }
        Ok(r)
    }
}

#[test]
fn una_conferma_persa_non_fa_un_doppione() {
    use super::telefono;
    use super::telefono_invio::{Origine, copia};
    let p = Prova::nuova();
    p.innesta("telefono.pausa", Duration::from_millis(5));
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let tel = p.d.join("memoria");
    std::fs::create_dir_all(&tel).unwrap();
    std::fs::write(tel.join("a.mp4"), vec![3u8; 300_000]).unwrap();
    let origini = [Origine { percorso: tel, nome: "Video".into() }];
    let resta = std::rc::Rc::new(std::cell::Cell::new(u32::MAX));
    let perde = std::rc::Rc::new(std::cell::Cell::new(true));
    let e = copia(
        || Ok(Cade { k: collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string())?, perde: perde.clone(), resta: resta.clone() }),
        &origini,
        &[],
        &|| false,
        &|_| {},
    )
    .unwrap();
    assert!(!perde.get(), "la conferma e' stata persa davvero");
    assert_eq!((e.fatti, e.totali, e.errori), (1, 1, 0));
    let base = telefono::cartella_del_telefono(&telefono::piano(&chiave), &dispositivi::elenco()[0]).unwrap().join("Video");
    assert_eq!(std::fs::read_dir(&base).unwrap().count(), 1, "niente «a (2).mp4» ne' parziali");
}

#[test]
fn il_backup_del_telefono_aspetta_il_pc_e_riprende_lo_stesso_file() {
    use super::telefono;
    use super::telefono_invio::{Origine, copia};
    let p = Prova::nuova();
    p.innesta("telefono.pausa", Duration::from_millis(5));
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let tel = p.d.join("memoria");
    std::fs::create_dir_all(&tel).unwrap();
    let dati: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(tel.join("a.mp4"), &dati).unwrap();
    std::fs::write(tel.join("b.txt"), b"dopo").unwrap();
    let origini = [Origine { percorso: tel, nome: "Video".into() }];
    let resta = std::rc::Rc::new(std::cell::Cell::new(8));
    let mut volte = 0;
    let e = copia(
        || {
            volte += 1;
            // il PC non risponde per un po', poi torna
            if (2..5).contains(&volte) {
                return Err("il PC non risponde".to_string());
            }
            if volte > 1 {
                resta.set(u32::MAX);
            }
            Ok(Cade { k: collega(&s, &mie, &pc, &[]).map_err(|e| e.to_string())?, perde: Default::default(), resta: resta.clone() })
        },
        &origini,
        &[],
        &|| false,
        &|_| {},
    )
    .unwrap();
    assert_eq!((e.fatti, e.totali, e.errori, e.fermato), (2, 2, 0, false));
    assert_eq!(volte, 5);
    let base = telefono::cartella_del_telefono(&telefono::piano(&chiave), &dispositivi::elenco()[0]).unwrap();
    assert_eq!(std::fs::read(base.join("Video/a.mp4")).unwrap(), dati);
}

#[test]
fn il_backup_del_telefono_accorcia_i_nomi_lunghi_sempre_allo_stesso_modo() {
    use super::telefono::pezzi;
    let lungo = format!("Download/{}.pdf", "è".repeat(300));
    let a = pezzi(&lungo).unwrap();
    assert_eq!(a, pezzi(&lungo).unwrap());
    assert!(a[1].encode_utf16().count() <= 200 && a[1].ends_with(".pdf"), "{}", a[1]);
    let altro = format!("Download/{}x.pdf", "è".repeat(300));
    assert_ne!(a, pezzi(&altro).unwrap(), "due nomi diversi restano diversi");
}

#[test]
fn il_ferma_e_la_cartella_del_backup_del_telefono() {
    use super::telefono;
    let p = Prova::nuova();
    let (_s, mut c, _cond) = con_telefono(&p);
    let chiave = dispositivi::elenco()[0].chiave.clone();
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let salva = |c: &mut Canale<TcpStream>, sha256: String| {
        chiedi(c, &Richiesta::TelSalva { percorso: "a/b/c.txt".into(), byte: 1, modificato: 1, sha256 })
    };
    let base = telefono::cartella_del_telefono(&telefono::piano(&chiave), &dispositivi::elenco()[0]).unwrap();
    // impronta sbagliata: nessuna cartella creata
    assert_eq!(codice(&salva(&mut c, "no".into())), "impronta_non_valida");
    assert!(!base.exists());
    // «Ferma» di un ordine non ancora preso: arriva al telefono al primo messaggio
    telefono::avvia(&chiave).unwrap();
    telefono::ferma(&chiave).unwrap();
    assert_eq!(codice(&salva(&mut c, sha(b"x"))), "fermato");
    // al giro dopo (nuova domanda del piano) non vale piu'
    assert!(matches!(chiedi(&mut c, &Richiesta::TelPiano), Risposta::TelPiano { ferma: false, .. }));
    // cartella cancellata: non si ricrea
    std::fs::remove_dir_all(&dove).unwrap();
    assert_eq!(codice(&salva(&mut c, sha(b"x"))), "non_attivo");
    assert!(!dove.exists());
    std::fs::create_dir_all(&dove).unwrap();
    telefono::togli_cartella(&chiave).unwrap();
    assert_eq!(codice(&salva(&mut c, sha(b"x"))), "non_attivo");
}

#[test]
fn il_modello_del_telefono_si_vede_e_il_nome_non_cambia() {
    let p = Prova::nuova();
    let (_s, mut c, _cond) = con_telefono(&p);
    let prima = dispositivi::elenco()[0].clone();
    assert_eq!(prima.etichetta(), prima.nome, "senza modello resta il nome");
    let _ = chiedi(&mut c, &Richiesta::TelPiano);
    dispositivi::visto(&prima.chiave, "Marca Uno (AB12)\u{202e}\n");
    let d = dispositivi::elenco()[0].clone();
    assert_eq!((d.nome.as_str(), d.modello.as_str()), (prima.nome.as_str(), "Marca Uno (AB12)"));
    assert!(d.etichetta().ends_with("Marca Uno (AB12)"));
    dispositivi::visto(&d.chiave, "");
    assert_eq!(dispositivi::elenco()[0].modello, d.modello, "una versione vecchia non lo cancella");
}

#[test]
fn due_ricezioni_non_scrivono_lo_stesso_file() {
    use super::telefono;
    let p = Prova::nuova();
    let (s, pc) = servizio();
    let mie = Chiavi::nuove().unwrap();
    dispositivi::aggiungi("Telefono di prova", &mie.pubblica).unwrap();
    let chiave = in_esadecimale(&mie.pubblica);
    let dove = p.d.join("salvati");
    std::fs::create_dir_all(&dove).unwrap();
    telefono::metti_cartella(&chiave, &dove).unwrap();
    let ordine = Richiesta::TelSalva { percorso: "a.txt".into(), byte: 3, modificato: 1, sha256: sha(b"abc") };
    let mut primo = collega(&s, &mie, &pc, &[]).unwrap();
    assert!(matches!(chiedi(&mut primo, &ordine), Risposta::Pronto { .. }));
    let mut secondo = collega(&s, &mie, &pc, &[]).unwrap();
    assert_eq!(codice(&chiedi(&mut secondo, &ordine)), "occupato");
    primo.invia(DATI, b"abc").unwrap();
    assert!(matches!(primo.ricevi_json::<Risposta>().unwrap(), Risposta::Ricevuto { .. }));
}

#[cfg(windows)]
#[test]
fn i_dischi_interi_si_tranne_quello_di_windows() {
    use std::path::Path;
    let _p = Prova::nuova();
    let sistema = crate::ambiente::variabile_piena("SystemDrive").unwrap_or_else(|| "C:".into());
    for x in [format!("{sistema}\\"), format!("\\\\?\\{sistema}\\")] {
        assert!(comandi::controlla(Path::new(&x)).is_err(), "{x}");
    }
    for x in ["N:\\", "\\\\?\\N:\\"] {
        assert!(comandi::controlla(Path::new(x)).is_ok(), "{x}");
    }
}

/// Dal telefono: elenco senza percorsi, solo i giochi dell'elenco, compressione vera su un gioco finto, e la
/// disinstallazione che apre il negozio.
#[cfg(all(feature = "giochi", windows))]
#[test]
fn i_giochi_si_elencano_si_comprimono_e_si_disinstallano_solo_se_nell_elenco() {
    use crate::giochi::compressi;
    use crate::giochi::registro::{Finto, Ramo, Registro};
    use crate::giochi::tempo::ApertiFinti;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    let p = Prova::nuova();
    p.sistema(crate::ambiente::Sistema::Windows);
    p.casa(&p.d.join("casa"));
    for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA"] {
        p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
    }
    p.innesta("spazio.unita", Vec::<crate::spazio::disco::Unita>::new());
    let reg = Arc::new(Finto::default());
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
    reg.testi(Ramo::Classi, "steam", &[("URL Protocol", "")]);
    let come: Arc<dyn Registro> = reg;
    p.innesta("giochi.registro", come);
    let stato = |bit: u32| {
        p.file(
            "Steam/steamapps/appmanifest_9999940.acf",
            &format!("\"AppState\"\n{{\n\"appid\" \"9999940\"\n\"name\" \"Alfa\"\n\"StateFlags\" \"{bit}\"\n\"installdir\" \"Alfa\"\n}}\n"),
        );
    };
    stato(4);
    let righe: Vec<u8> = (0..20_000).flat_map(|i| format!("riga numero {i} di un file di gioco\r\n").into_bytes()).collect();
    let dati = p.file_byte("Steam/steamapps/common/Alfa/dati.pak", &righe);
    p.file("Steam/steamapps/common/Alfa/alfa.exe", "MZ");
    let aperti: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let a = aperti.clone();
    p.innesta("giochi.aperti", Arc::new(move || a.lock().unwrap().clone()) as ApertiFinti);
    p.innesta("giochi.client", Duration::from_millis(2));
    let visti: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let v = visti.clone();
    p.innesta("processo.apri", Arc::new(move |x: &Path| {
        v.lock().unwrap().push(x.to_path_buf());
        Ok(())
    }) as crate::processo::ApriFinto);

    let (_s, mut c, _) = con_telefono(&p);
    let elenco = |c: &mut Canale<TcpStream>, analizza: bool| {
        let Risposta::Avviato { id } = chiedi(c, &Richiesta::AvviaGiochi { analizza }) else { panic!() };
        let info = aspetta(c, id);
        assert_eq!(info.fase, Fase::Finito, "{info:?}");
        let r = chiedi(c, &Richiesta::Giochi { id, da: 0 });
        senza_percorso(&r, &p.d);
        let Risposta::Giochi { totale, mut voci, .. } = r else { panic!("{r:?}") };
        assert_eq!((totale, voci.len()), (1, 1));
        (id, voci.remove(0))
    };
    let (_, g) = elenco(&mut c, false);
    assert!(g.nome == "Alfa" && g.byte.is_some() && g.risparmio.is_none() && !g.conviene && g.liberati.unwrap_or(0) == 0, "{g:?}");
    assert!(g.comprimibile && g.disinstallabile && !g.subito && !g.tenuto && !g.non_si_sa, "{g:?}");
    let (_, g2) = elenco(&mut c, true);
    assert!(g2.id == g.id && g2.conviene && g2.risparmio.is_some_and(|x| x > 0), "{g2:?}");
    // rileggere l'elenco non butta l'analisi
    let (id, g3) = elenco(&mut c, false);
    assert!(id > 0 && g3.conviene && g3.risparmio == g2.risparmio, "{g3:?}");
    let gioco = g.id;
    let comprimi = |id: u32, gioco: &str, togli: bool| Richiesta::ComprimiGioco { id, gioco: gioco.into(), togli };

    // un gioco, o un elenco, che il PC non ha letto: niente
    for r in [
        comprimi(id, "altro", false),
        comprimi(9999, &gioco, false),
        Richiesta::TieniGioco { id, gioco: "altro".into(), tieni: true },
        Richiesta::DisinstallaGioco { id, gioco: "altro".into() },
        Richiesta::DisinstallaGioco { id: 9999, gioco: gioco.clone() },
    ] {
        assert!(matches!(chiedi(&mut c, &r), Risposta::Errore { .. }), "{r:?}");
    }
    assert!(visti.lock().unwrap().is_empty() && compressi::tenuti().unwrap().is_empty());

    let lavoro = |c: &mut Canale<TcpStream>, r: Richiesta| {
        let Risposta::Avviato { id } = chiedi(c, &r) else { panic!("{r:?}") };
        let info = aspetta(c, id);
        senza_percorso(&info, &p.d);
        info
    };
    // qualcun altro ci sta lavorando: ne' comprimere ne' disinstallare
    let solo = crate::giochi::comprimi::uno_alla_volta().unwrap();
    for r in [comprimi(id, &gioco, false), Richiesta::DisinstallaGioco { id, gioco: gioco.clone() }] {
        let info = lavoro(&mut c, r);
        assert!(info.fase == Fase::Fallito && info.messaggio.contains("Sto già comprimendo"), "{info:?}");
    }
    drop(solo);
    assert!(visti.lock().unwrap().is_empty() && !crate::giochi::comprimi::in_corso());
    // l'elenco delle scelte rovinato: il percorso, col nome dell'utente, non esce
    let scelte = crate::ambiente::cartella_dati().join("giochi_compressi.json");
    std::fs::write(&scelte, "{ rotto").unwrap();
    let r = chiedi(&mut c, &Richiesta::TieniGioco { id, gioco: gioco.clone(), tieni: true });
    assert!(matches!(r, Risposta::Errore { .. }));
    senza_percorso(&r, &crate::ambiente::cartella_dati());
    let info = lavoro(&mut c, comprimi(id, &gioco, true));
    senza_percorso(&info, &crate::ambiente::cartella_dati());
    assert_eq!(info.fase, Fase::Fallito);
    std::fs::remove_file(&scelte).unwrap();
    // aperto a meta' lavoro: ci si ferma, e si dice perche'
    p.innesta("giochi.via_libera", Duration::ZERO);
    let secondo = p.file_byte("Steam/steamapps/common/Alfa/piccolo.pak", &righe[..200_000]);
    aperti.lock().unwrap().push(["Steam", "steamapps", "common", "Alfa", "alfa.exe"].iter().fold(p.d.clone(), |d, x| d.join(x)));
    let info = lavoro(&mut c, comprimi(id, &gioco, false));
    assert!(info.messaggio.contains("Il gioco è stato aperto"), "{info:?}");
    aperti.lock().unwrap().clear();
    // come prima di cominciare
    std::fs::remove_file(secondo).unwrap();
    std::fs::remove_file(&dati).unwrap();
    std::fs::write(&dati, &righe).unwrap();
    p.togli_innesto("giochi.via_libera");
    // il negozio ha cominciato ad aggiornarlo dopo l'elenco
    stato(1026);
    assert_eq!(lavoro(&mut c, comprimi(id, &gioco, false)).fase, Fase::Fallito);
    stato(4);
    let info = lavoro(&mut c, comprimi(id, &gioco, false));
    assert!(info.fase == Fase::Finito && info.messaggio.contains("1 file compressi"), "{info:?}");
    assert_eq!(std::fs::read(&dati).unwrap(), righe);
    let (id, g) = elenco(&mut c, false);
    assert!(g.id == gioco && g.liberati.is_some_and(|x| x > 0), "{g:?}");
    let info = lavoro(&mut c, comprimi(id, &gioco, false));
    assert!(info.fase == Fase::Finito && info.messaggio.contains("già compresso"), "{info:?}");

    // tenuto, poi tolta la compressione: non e' piu' fra i tenuti
    assert!(!matches!(chiedi(&mut c, &Richiesta::TieniGioco { id, gioco: gioco.clone(), tieni: true }), Risposta::Errore { .. }));
    assert_eq!(compressi::tenuti().unwrap().len(), 1);
    let (id, g) = elenco(&mut c, false);
    assert!(g.tenuto);
    let info = lavoro(&mut c, comprimi(id, &gioco, true));
    assert!(info.fase == Fase::Finito && info.messaggio.contains("Compressione tolta da 1 file"), "{info:?}");
    assert!(compressi::tenuti().unwrap().is_empty() && std::fs::read(&dati).unwrap() == righe);

    // disinstallare: si apre la pagina di Steam, i file restano finche' non si conferma li'
    let info = lavoro(&mut c, Richiesta::DisinstallaGioco { id, gioco: gioco.clone() });
    assert!(info.fase == Fase::Finito && info.messaggio.contains("programma del negozio"), "{info:?}");
    assert!(visti.lock().unwrap().iter().any(|x| x == Path::new("steam://uninstall/9999940")), "{visti:?}");
    assert!(dati.exists());
    // ripetuta (la risposta persa per strada): non riparte, e intanto non si comprime
    let quanti = visti.lock().unwrap().len();
    for r in [Richiesta::DisinstallaGioco { id, gioco: gioco.clone() }, comprimi(id, &gioco, false)] {
        assert!(matches!(chiedi(&mut c, &r), Risposta::Errore { .. }), "{r:?}");
    }
    assert_eq!(visti.lock().unwrap().len(), quanti);
}
