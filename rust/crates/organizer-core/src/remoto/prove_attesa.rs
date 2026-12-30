// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del Remoto che resta acceso: il telefono che aspetta un gioco, i posti che non si consumano, il PC che
//! cambia indirizzo.

use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::prova::Prova;

use super::chiavi::Chiavi;
use super::comandi::GestoreBase;
use super::invito;
use super::protocollo::{Richiesta, Risposta};
use super::prove::{chiedi, collega};
use super::server::{IndirizziFinti, Opzioni, Servizio};
use super::strade::{Livello, Scelte};

/// Aspetta che diventi vero, al massimo dieci secondi.
fn finche(cosa: &str, mut vero: impl FnMut() -> bool) {
    let limite = Instant::now() + Duration::from_secs(10);
    while !vero() {
        assert!(Instant::now() < limite, "mai: {cosa}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn sempre_acceso_non_ha_scadenza_e_le_scelte_di_prima_si_leggono_ancora() {
    let _p = Prova::nuova();
    let di_prima: Scelte = serde_json::from_str(r#"{"livello":"casa","relay":"","porta":47474,"minuti":30}"#).unwrap();
    assert!(!di_prima.sempre);
    assert_eq!(di_prima.opzioni().scade, Some(Duration::from_secs(30 * 60)));
    let o = Scelte { sempre: true, ..di_prima }.opzioni();
    assert!(o.scade.is_none() && o.sempre);
    assert_eq!(o.segui, Some((Livello::Casa, 47474)));
}

/// Senza rete si accende lo stesso, ascolta appena c'e' un indirizzo, e passa a quello nuovo quando cambia.
#[test]
fn il_servizio_segue_gli_indirizzi_del_pc() {
    let p = Prova::nuova();
    // due porte libere adesso: 127.0.0.2 sul Mac non c'e'
    let libere = [(); 2].map(|()| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    let [uno, due] = libere.each_ref().map(|l| l.local_addr().unwrap());
    drop(libere);
    let porta = uno.port();
    let adesso: Arc<Mutex<Vec<SocketAddr>>> = Arc::default();
    let a = adesso.clone();
    p.innesta("remoto.indirizzi", Arc::new(move || a.lock().unwrap().clone()) as IndirizziFinti);
    p.innesta("remoto.rete", Duration::from_millis(30));
    let o = Opzioni { segui: Some((Livello::Casa, porta)), sempre: true, ..Default::default() };
    let pc = Chiavi::nuove().unwrap();
    invito::annulla();
    let s = Servizio::avvia_con(&o, pc.clone(), Arc::new(GestoreBase)).unwrap();
    assert!(s.acceso() && s.indirizzi().is_empty());

    *adesso.lock().unwrap() = vec![uno];
    finche("ascolta sul primo", || s.indirizzi() == [uno]);
    let codice = invito::crea().unwrap();
    let mut c = collega(&s, &Chiavi::nuove().unwrap(), &pc, &codice).unwrap();
    assert!(matches!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong));

    // «0.0.0.0» non si ascolta mai, nemmeno da qui
    *adesso.lock().unwrap() = vec![due, SocketAddr::from(([0, 0, 0, 0], porta))];
    finche("ascolta sul secondo", || s.indirizzi() == [due]);
    assert!(TcpStream::connect(due).is_ok());
    assert!(TcpStream::connect(uno).is_err(), "quello di prima e' lasciato");
    // chi era gia' collegato resta collegato
    assert!(matches!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong));
    adesso.lock().unwrap().clear();
    finche("la rete e' andata via", || s.indirizzi().is_empty());
    assert!(s.acceso());
    s.ferma();
}

/// La porta presa da un altro programma si dice subito, anche a chi vuole restare acceso; col relay si resta accesi.
#[test]
fn la_porta_presa_da_un_altro_si_dice() {
    let p = Prova::nuova();
    let altro = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dove = altro.local_addr().unwrap();
    let o = Opzioni { ascolto: vec![dove], segui: Some((Livello::Casa, dove.port())), sempre: true, ..Default::default() };
    let detto = |e: &str| e.contains(&dove.port().to_string());
    let errore = Servizio::avvia_con(&o, Chiavi::nuove().unwrap(), Arc::new(GestoreBase)).err().unwrap().to_string();
    assert!(detto(&errore), "{errore}");
    p.innesta("remoto.indirizzi", Arc::new(move || vec![dove]) as IndirizziFinti);
    p.innesta("remoto.rete", Duration::from_millis(30));
    let relay = Opzioni { relay: Some("127.0.0.1:9".into()), ..o.clone() };
    let s = Servizio::avvia_con(&relay, Chiavi::nuove().unwrap(), Arc::new(GestoreBase)).unwrap();
    assert!(s.acceso() && s.indirizzi().is_empty() && s.guasto().is_some_and(|e| detto(&e)));
    s.ferma();
    // la rete arriva dopo l'accensione, e la porta li' e' di un altro: si dice, e quando si libera si ascolta
    let s = Servizio::avvia_con(&Opzioni { ascolto: vec![], ..o }, Chiavi::nuove().unwrap(), Arc::new(GestoreBase)).unwrap();
    finche("la porta e' presa", || s.guasto().is_some_and(|e| detto(&e)));
    drop(altro);
    finche("ascolta", || s.indirizzi() == [dove] && s.guasto().is_none());
    s.ferma();
}

/// Col relay e senza «sempre»: acceso prima che ci sia la rete, la segue lo stesso.
#[test]
fn col_relay_si_ascolta_anche_sulla_rete_che_arriva_dopo() {
    let p = Prova::nuova();
    let dopo = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    p.innesta("remoto.indirizzi", Arc::new(move || vec![dopo]) as IndirizziFinti);
    p.innesta("remoto.rete", Duration::from_millis(30));
    let o = Opzioni { relay: Some("127.0.0.1:9".into()), segui: Some((Livello::Automatico, dopo.port())), ..Default::default() };
    let s = Servizio::avvia_con(&o, Chiavi::nuove().unwrap(), Arc::new(GestoreBase)).unwrap();
    finche("ascolta", || s.indirizzi() == [dopo]);
    s.ferma();
}

#[cfg(feature = "giochi")]
mod giochi {
    use std::path::PathBuf;

    use super::super::canale::Canale;
    use super::super::protocollo::{GiocoAperto, Partita};
    use super::super::prove::{con_telefono, senza_percorso, servizio};
    use super::super::{dispositivi, in_esadecimale};
    use super::*;
    use crate::giochi::tempo::ApertiFinti;
    use crate::giochi::{a_mano, adesso, partita};

    type Aperti = Arc<Mutex<Vec<PathBuf>>>;

    /// Un gioco aggiunto a mano, e i programmi aperti decisi dal collaudo.
    fn con_un_gioco(p: &Prova) -> (Aperti, PathBuf) {
        adesso::azzera();
        p.casa(&p.d.join("casa"));
        p.innesta("giochi.adesso", Duration::from_millis(5));
        p.innesta("remoto.revoca", Duration::from_millis(50));
        let programma = p.file("Alfa/alfa.exe", "x");
        let g = a_mano::AMano { nome: "Alfa".into(), cartella: p.d.join("Alfa"), programma: programma.clone(), sua: true, ultima: None };
        a_mano::aggiungi(vec![g]).unwrap();
        let aperti = Aperti::default();
        let a = aperti.clone();
        p.innesta("giochi.aperti", Arc::new(move || a.lock().unwrap().clone()) as ApertiFinti);
        (aperti, programma)
    }

    fn gioco(c: &mut Canale<TcpStream>, noto: &str, attendi: u32) -> GiocoAperto {
        match chiedi(c, &Richiesta::GiocoAperto { noto: noto.into(), attendi }) {
            Risposta::GiocoAperto(g) => *g,
            altro => panic!("{altro:?}"),
        }
    }

    #[test]
    fn il_telefono_aspetta_e_sa_subito_quando_un_gioco_parte_e_quando_finisce() {
        let p = Prova::nuova();
        let (aperti, exe) = con_un_gioco(&p);
        let (s, mut c, _) = con_telefono(&p);
        let fermo = gioco(&mut c, "", 60);
        assert!(fermo.gioco.is_none() && !fermo.sempre);
        assert_eq!(fermo.indirizzi, [s.indirizzo().to_string()]);
        // niente di nuovo: risponde alla fine dell'attesa, con lo stesso segno
        let da = Instant::now();
        assert_eq!(gioco(&mut c, &fermo.segno, 1).segno, fermo.segno);
        assert!(da.elapsed() >= Duration::from_millis(900), "{:?}", da.elapsed());

        let a = aperti.clone();
        let parte = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            a.lock().unwrap().push(exe);
        });
        let da = Instant::now();
        let partito = gioco(&mut c, &fermo.segno, 4);
        parte.join().unwrap();
        assert!(da.elapsed() < Duration::from_secs(3), "{:?}", da.elapsed());
        let g = partito.gioco.clone().unwrap();
        assert_eq!((g.nome.as_str(), partito.segno != fermo.segno), ("Alfa", true));
        senza_percorso(&partito, &p.d);
        // un telefono che arriva a gioco aperto lo sa subito
        assert_eq!(gioco(&mut c, "", 60).gioco.unwrap().id, g.id);
        // e anche chi ha un segno di un altro avvio del programma
        assert_eq!(gioco(&mut c, "0-1", 60).segno, partito.segno);

        aperti.lock().unwrap().clear();
        let finito = gioco(&mut c, &partito.segno, 4);
        assert!(finito.gioco.is_none() && finito.segno != partito.segno);
        s.ferma();
        adesso::azzera();
    }

    /// Un telefono che cambia rete si ricollega senza che il PC sappia del collegamento caduto: le attese di prima
    /// se ne vanno, e i posti restano liberi.
    #[test]
    fn le_attese_abbandonate_non_consumano_i_posti() {
        let p = Prova::nuova();
        let _g = con_un_gioco(&p);
        let (s, pc) = servizio();
        let codice = invito::crea().unwrap();
        let mut c = collega(&s, &Chiavi::nuove().unwrap(), &pc, &codice).unwrap();
        let segno = gioco(&mut c, "", 0).segno;
        // lo stesso telefono, dieci volte
        let (tel, codice) = (Chiavi::nuove().unwrap(), invito::crea().unwrap());
        let mut vecchi = Vec::new();
        for i in 0..10 {
            let mut k = collega(&s, &tel, &pc, if i == 0 { &codice } else { &[] }).unwrap();
            k.invia_json(&Richiesta::GiocoAperto { noto: segno.clone(), attendi: 60 }).unwrap();
            vecchi.push(k);
        }
        // tutti chiusi tranne l'ultimo
        let mut ultimo = vecchi.pop().unwrap();
        // chiusi dal PC: la lettura del collaudo, che scade dopo cinque secondi, non c'entra
        let da = Instant::now();
        for (i, mut k) in vecchi.into_iter().enumerate() {
            assert!(k.ricevi_json::<Risposta>().is_err(), "il collegamento {i} doveva chiudersi");
        }
        assert!(da.elapsed() < Duration::from_secs(3), "{:?}", da.elapsed());
        // gli altri telefoni entrano, e chi c'era gia' continua
        for _ in 0..3 {
            let codice = invito::crea().unwrap();
            let mut k = collega(&s, &Chiavi::nuove().unwrap(), &pc, &codice).unwrap();
            assert!(matches!(chiedi(&mut k, &Richiesta::Ping), Risposta::Pong));
        }
        assert!(matches!(chiedi(&mut c, &Richiesta::Ping), Risposta::Pong));
        // l'ultima attesa e' ancora viva: revocato il telefono, si chiude senza dire niente
        let io = in_esadecimale(&tel.pubblica);
        assert!(dispositivi::elenco().iter().any(|d| d.chiave == io && !d.revocato));
        dispositivi::revoca(&io).unwrap();
        let da = Instant::now();
        assert!(ultimo.ricevi_json::<Risposta>().is_err());
        assert!(da.elapsed() < Duration::from_secs(3), "{:?}", da.elapsed());
        s.ferma();
        adesso::azzera();
    }

    /// Un gioco che parte subito dopo la revoca non si racconta, anche se il controllo di ogni tanto non e' ancora passato.
    #[test]
    fn revocato_mentre_aspetta_non_sa_piu_niente() {
        let p = Prova::nuova();
        let (aperti, exe) = con_un_gioco(&p);
        p.innesta("remoto.revoca", Duration::from_secs(600));
        let (s, pc) = servizio();
        let (tel, codice) = (Chiavi::nuove().unwrap(), invito::crea().unwrap());
        let mut c = collega(&s, &tel, &pc, &codice).unwrap();
        let segno = gioco(&mut c, "", 0).segno;
        c.invia_json(&Richiesta::GiocoAperto { noto: segno, attendi: 60 }).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        dispositivi::revoca(&in_esadecimale(&tel.pubblica)).unwrap();
        aperti.lock().unwrap().push(exe);
        let da = Instant::now();
        assert!(c.ricevi_json::<Risposta>().is_err());
        assert!(da.elapsed() < Duration::from_secs(3), "{:?}", da.elapsed());
        s.ferma();
        adesso::azzera();
    }

    /// La partita arriva solo se il gioco aperto la racconta, e solo se sul PC lo si e' chiesto.
    #[test]
    fn il_telefono_chiede_la_partita() {
        use std::io::{Read, Write};
        fn chiedila(c: &mut Canale<TcpStream>) -> (String, Option<Partita>) {
            match chiedi(c, &Richiesta::Partita) {
                Risposta::Partita { stato, partita, .. } => (stato, partita.map(|p| *p)),
                altro => panic!("{altro:?}"),
            }
        }
        let p = Prova::nuova();
        let (aperti, alfa) = con_un_gioco(&p);
        p.sistema(crate::ambiente::Sistema::Linux);
        p.casa(&p.d);
        let steam = ".local/share/Steam/steamapps";
        p.file(&format!("{steam}/appmanifest_570.acf"), "\"AppState\"\n{\n\"appid\" \"570\"\n\"name\" \"Dota 2\"\n\"StateFlags\" \"4\"\n\"installdir\" \"dota\"\n}\n");
        p.file(&format!("{steam}/common/dota/game/dota/cfg/config.cfg"), "suo");
        let dota = p.file(&format!("{steam}/common/dota/game/bin/linuxsteamrt64/dota2"), "x");
        let porta = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        p.innesta("giochi.partita", porta);
        let ferma = crate::base::Ferma::nuovo();
        let f = ferma.clone();
        let filo = std::thread::spawn(move || partita::ricevi(&f));
        let (s, mut c, _) = con_telefono(&p);

        assert_eq!(chiedila(&mut c), ("nessuno".into(), None));
        *aperti.lock().unwrap() = vec![alfa];
        finche("il gioco senza partita", || gioco(&mut c, "", 0).gioco.is_some());
        assert_eq!(chiedila(&mut c).0, "nessuno");
        *aperti.lock().unwrap() = vec![dota];
        finche("Dota", || gioco(&mut c, "", 0).gioco.is_some_and(|g| g.nome == "Dota 2"));
        assert_eq!(chiedila(&mut c).0, "spento");
        partita::accendi().unwrap();
        finche("ascolta", || TcpStream::connect(("127.0.0.1", porta)).is_ok());
        assert_eq!(chiedila(&mut c).0, "attesa");

        let cfg = std::fs::read_to_string(p.d.join(steam).join("common/dota/game/dota/cfg/gamestate_integration/gamestate_integration_organizer.cfg")).unwrap();
        let chiave = cfg.split("\"token\" \"").nth(1).unwrap().split('"').next().unwrap();
        let corpo = format!(
            r#"{{"provider":{{"appid":570}},"map":{{"name":"dota","matchid":"77","clock_time":5}},"player":{{"steamid":"7656","name":"Segreto","gold":600}},"auth":{{"token":"{chiave}"}}}}"#
        );
        let mut k = TcpStream::connect(("127.0.0.1", porta)).unwrap();
        write!(k, "POST /partita HTTP/1.1\r\nContent-Length: {}\r\n\r\n{corpo}", corpo.len()).unwrap();
        k.read_to_end(&mut Vec::new()).unwrap();
        finche("i dati", || chiedila(&mut c).0 == "dati");
        let dati = chiedila(&mut c).1.unwrap();
        assert_eq!((dati.gioco.as_str(), dati.soldi, dati.orologio), ("dota2", Some(600), Some(5)));
        // con la partita arriva come si vuole la schermata di quel gioco, riletta a ogni domanda
        let schermata = |c: &mut Canale<TcpStream>| match chiedi(c, &Richiesta::Partita) {
            Risposta::Partita { schermata, .. } => schermata,
            altro => panic!("{altro:?}"),
        };
        assert_eq!(schermata(&mut c), Some(crate::giochi::schermate::predefinita("dota2")));
        let mia = crate::remoto::protocollo::Schermata { pagine: vec!["negozio".into(), "pannello".into()], nascosti: vec!["soldi".into()] };
        crate::giochi::schermate::salva("dota2", &mia).unwrap();
        assert_eq!(schermata(&mut c), Some(mia));
        let tutto = serde_json::to_string(&dati).unwrap();
        assert!(!tutto.contains("Segreto") && !tutto.contains("7656") && !tutto.contains(chiave), "{tutto}");
        // spenta da un altro processo: i dati gia' arrivati non escono piu'
        let f = p.dati.join("partita.json");
        let scelta = std::fs::read_to_string(&f).unwrap();
        std::fs::write(&f, scelta.replace("true", "false")).unwrap();
        assert_eq!(chiedila(&mut c), ("spento".into(), None));
        std::fs::write(&f, scelta).unwrap();
        // chiuso il gioco, la partita non si racconta piu'
        aperti.lock().unwrap().clear();
        finche("chiuso", || chiedila(&mut c) == ("nessuno".into(), None));

        partita::spegni().unwrap();
        ferma.ferma();
        filo.join().unwrap();
        s.ferma();
        adesso::azzera();
    }

    #[test]
    fn spento_il_remoto_chi_aspetta_se_ne_va() {
        let p = Prova::nuova();
        let _g = con_un_gioco(&p);
        let (s, pc) = servizio();
        let codice = invito::crea().unwrap();
        let mut c = collega(&s, &Chiavi::nuove().unwrap(), &pc, &codice).unwrap();
        let segno = gioco(&mut c, "", 0).segno;
        c.invia_json(&Richiesta::GiocoAperto { noto: segno, attendi: 60 }).unwrap();
        // un altro collegamento aperto, che non sta chiedendo niente
        let codice = invito::crea().unwrap();
        let mut zitto = collega(&s, &Chiavi::nuove().unwrap(), &pc, &codice).unwrap();
        assert!(matches!(chiedi(&mut zitto, &Richiesta::Ping), Risposta::Pong));
        let da = Instant::now();
        s.ferma();
        zitto.invia_json(&Richiesta::Ping).unwrap();
        assert!(zitto.ricevi_json::<Risposta>().is_err(), "spento vuol dire spento anche per chi era gia' dentro");
        assert!(c.ricevi_json::<Risposta>().is_err());
        assert!(da.elapsed() < Duration::from_secs(3), "{:?}", da.elapsed());
        adesso::azzera();
    }
}
