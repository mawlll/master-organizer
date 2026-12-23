// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use super::finto::{self, rapporto};
use super::*;
use crate::prova::Prova;

#[test]
fn una_riga_diventa_uno_scatto() {
    let _p = Prova::nuova();
    let s = leggi_riga(rapporto("dpc_isr_spike", 48.25, "DXGI_PRESENT_STUTTER", "GAMEPLAY").as_bytes()).unwrap();
    assert_eq!((s.gioco.as_str(), s.genere, s.ms, s.certezza), ("gioco.exe", Genere::Fermo, 48.25, 0.87));
    assert_eq!((s.chi.as_str(), s.caricamento), ("nvlddmkm.sys", false), "la colpa e' del driver");
    assert!(s.ora.len() == 8 && s.ora.ends_with(":04:35"), "{}", s.ora);
    assert_eq!(causa(&s.causa).nome, "Un driver ha tenuto occupato il processore");
    let s = leggi_riga(rapporto("context_switch_interference", 0.0, "AUDIO_GLITCH", "LOADING_SCREEN").as_bytes()).unwrap();
    assert_eq!((s.chi.as_str(), s.genere, s.caricamento), ("copiatore.exe", Genere::Audio, true));
    // quello che non e' uno scatto, o non e' scritto bene, si salta
    for riga in ["", "{", r#"{"type":"header"}"#, r#"{"type":"summary","reports_total":3}"#, r#"{"type":"report"}"#, "[1]"] {
        assert_eq!(leggi_riga(riga.as_bytes()), None, "{riga}");
    }
    // campi mancanti o nulli: si tiene quello che c'e'
    let s = leggi_riga(br#"{"type":"report","report":{"trigger":{"duration_ms":null},"diagnoses":[]}}"#).unwrap();
    assert_eq!((s.ms, causa(&s.causa).nome), (0.0, "Causa non trovata"));
}

/// I nomi li sceglie chi scrive il programma o il driver: niente a-capo ne' caratteri che girano il testo.
#[test]
fn i_testi_degli_altri_si_ripuliscono() {
    let _p = Prova::nuova();
    let mut v: serde_json::Value = serde_json::from_str(&rapporto("dpc_isr_spike", 1.0, "X", "")).unwrap();
    let gira = char::from_u32(0x202E).unwrap();
    v["report"]["trigger"]["target_process"] = serde_json::json!(format!("gi{gira}oco\n.exe\0"));
    v["report"]["diagnoses"][0]["summary"] = serde_json::json!("a".repeat(5000));
    let s = leggi_riga(v.to_string().as_bytes()).unwrap();
    assert_eq!((s.gioco.as_str(), s.dettaglio.len()), ("gioco.exe", 600));
}

#[test]
fn le_cause_piu_frequenti_senza_i_caricamenti() {
    let _p = Prova::nuova();
    let righe = [
        rapporto("disk_io_stall", 300.0, "X", "GAMEPLAY"),
        rapporto("boh_nuova", 5.0, "X", ""),
        rapporto("insufficient_evidence", 5.0, "X", ""),
        rapporto("dpc_isr_spike", 10.0, "X", ""),
        rapporto("dpc_isr_spike", 10.0, "X", ""),
        rapporto("dpc_isr_spike", 10.0, "X", ""),
        rapporto("gpu_pipeline_stall", 900.0, "X", "STATE_TRANSITION"),
    ];
    let scatti: Vec<Scatto> = righe.iter().filter_map(|r| leggi_riga(r.as_bytes())).collect();
    let conti = piu_frequenti(scatti.iter());
    assert_eq!(conti, [(causa("dpc_isr_spike"), 3, 30.0), (causa(""), 2, 10.0), (causa("disk_io_stall"), 1, 300.0)]);
}

#[test]
fn il_nome_del_gioco() {
    let _p = Prova::nuova();
    assert_eq!(nome_valido("  Gioco Bello.exe ").unwrap(), "Gioco Bello.exe");
    assert_eq!(nome_valido("").unwrap(), "");
    #[cfg(windows)]
    assert_eq!(nome_valido(r#""C:\Giochi\g.exe""#).unwrap(), "g.exe");
    assert!(nome_valido("a\nb").is_err() && nome_valido("a*").is_err() && nome_valido(&"x".repeat(300)).is_err());
}

/// Il file si legge mentre l'altro lo scrive: una riga a meta' aspetta il resto.
#[test]
fn si_legge_un_file_che_cresce() {
    let p = Prova::nuova();
    let f = p.d.join("s.jsonl");
    let mut l = Lettore::nuovo(f.clone());
    let mut out = Vec::new();
    assert!(!l.nuovi(&mut out) && out.is_empty(), "non c'e' ancora");
    let riga = rapporto("disk_io_stall", 1.0, "X", "") + "\n";
    let (a, b) = riga.split_at(50);
    fs::write(&f, format!("{riga}{a}")).unwrap();
    l.nuovi(&mut out);
    assert_eq!(out.len(), 1);
    fs::write(&f, format!("{riga}{a}{b}{riga}")).unwrap();
    l.nuovi(&mut out);
    assert_eq!(out.len(), 3);
}

/// Parte come amministratore: solo quel file, da solo nella sua cartella, e nessuno lo cambia intanto.
#[test]
fn si_avvia_solo_quello_scaricato() {
    let p = Prova::nuova();
    let exe = p.file("Stuttometer/stuttometer.exe", "il programma");
    let exe = exe.parent().unwrap().join("stuttometer.exe");
    let giusta = Sha256::digest(b"il programma").iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (tenuto, vero) = controlla(&exe, &giusta).unwrap();
    assert_eq!(fs::canonicalize(&vero).unwrap(), fs::canonicalize(&exe).unwrap());
    assert!(!vero.display().to_string().starts_with(r"\\?\"), "{}", vero.display());
    #[cfg(windows)]
    {
        assert!(fs::write(&exe, "un altro").is_err(), "si poteva cambiare");
        assert!(fs::remove_file(&exe).is_err(), "si poteva togliere");
    }
    drop(tenuto);
    let libreria = p.file("Stuttometer/version.dll", "x");
    assert_eq!(controlla(&exe, &giusta).unwrap_err(), No::Accanto);
    fs::remove_file(libreria).unwrap();
    fs::write(&exe, "un altro").unwrap();
    assert_eq!(controlla(&exe, &giusta).unwrap_err(), No::Diverso);
    assert!(controlla(&p.d.join("Stuttometer").join("manca.exe"), &giusta).is_err());
}

#[test]
fn com_e_messo() {
    let p = Prova::nuova();
    p.innesta("scatti.admin", false);
    let atteso = if cfg!(all(windows, target_arch = "x86_64")) { Presenza::Mancante } else { Presenza::NonQui };
    assert_eq!(presenza(), atteso);
    assert!(Registrazione::avvia("", || {}).is_err(), "senza permessi");
    p.innesta("scatti.admin", true);
    assert!(Registrazione::avvia("", || {}).is_err(), "non c'e'");
    assert!(!file_sessione().exists() && Registrazione::rileggi(|| {}).is_none());
    if atteso == Presenza::Mancante {
        fs::create_dir_all(STUTTOMETER.cartella()).unwrap();
        fs::write(eseguibile(), "un altro").unwrap();
        assert_eq!(presenza(), Presenza::Diverso);
        assert!(Registrazione::avvia("", || {}).is_err_and(|e| e.contains("installalo di nuovo")));
    }
}

/// Il finto Stuttometer, lanciato dagli altri collaudi come programma a parte.
#[test]
#[ignore = "non e' un collaudo: e' il finto programma"]
fn finto_programma() {
    finto::fai();
}

#[cfg(windows)]
mod col_finto {
    use super::*;

    const QUI: &str = "scatti::prove::finto_programma";

    /// Gli eventi fino alla fine, o fino a `basta`.
    fn aspetta(r: &Registrazione, basta: impl Fn(&[Scatto], bool) -> bool) -> (Vec<Scatto>, bool, Option<Result<(), String>>) {
        let (mut scatti, mut ridotto) = (Vec::new(), false);
        loop {
            match r.arriva.recv_timeout(Duration::from_secs(30)).expect("non arriva niente") {
                Evento::Scatti(s) => scatti.extend(s),
                Evento::Ridotto => ridotto = true,
                Evento::Tetto => scatti.push(Scatto { gioco: "TETTO".into(), ..leggi_riga(finto::rapporto("x", 1.0, "", "").as_bytes()).unwrap() }),
                Evento::Fine(f) => return (scatti, ridotto, Some(f)),
            }
            if basta(&scatti, ridotto) {
                return (scatti, ridotto, None);
            }
        }
    }

    #[test]
    fn registra_si_ferma_con_garbo_e_si_rilegge() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "");
        assert_eq!(presenza(), Presenza::Pronto);
        let r = Registrazione::avvia("gioco.exe", || {}).unwrap();
        let (scatti, ridotto, fine) = aspetta(&r, |s, ridotto| s.len() == 3 && ridotto);
        assert!(scatti.len() == 3 && ridotto && fine.is_none());
        let da = Instant::now();
        r.ferma();
        assert!(r.in_chiusura());
        let (ultimi, _, fine) = aspetta(&r, |_, _| false);
        // quello scritto dopo Ctrl+Interr: ha potuto finire il suo lavoro
        assert_eq!((ultimi.len(), fine), (1, Some(Ok(()))));
        assert!(da.elapsed() < CHIUSURA, "non ha sentito Ctrl+Interr");
        drop(r);
        let scritto = fs::read_to_string(file_sessione()).unwrap();
        assert!(scritto.contains("--target-process=gioco.exe") && scritto.lines().last().unwrap().contains("summary"));
        let (tutti, _, fine) = aspetta(&Registrazione::rileggi(|| {}).unwrap(), |_, _| false);
        assert_eq!((tutti.len(), fine), (4, Some(Ok(()))));
        assert!(!precedente().exists());
        // una nuova che non parte non butta via questa
        finto::innesta(&p, QUI, "rotto");
        let (_, _, fine) = aspetta(&Registrazione::avvia("", || {}).unwrap(), |_, _| false);
        assert!(fine.unwrap().is_err());
        assert_eq!(fs::read_to_string(file_sessione()).unwrap(), scritto);
        let mancante: ComandoFinto = Arc::new(|_: &[String]| Command::new("programma-che-non-c-e.exe"));
        p.innesta("scatti.comando", mancante);
        assert!(Registrazione::avvia("", || {}).is_err());
        assert_eq!(fs::read_to_string(file_sessione()).unwrap(), scritto);
        assert!(!precedente().exists());
    }

    /// Ucciso mentre registrava: di registrazioni ne restano due.
    #[test]
    fn dopo_un_interruzione_non_si_perde_quella_buona() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "pieno");
        aspetta(&Registrazione::avvia("", || {}).unwrap(), |_, _| false);
        let buona = fs::read_to_string(file_sessione()).unwrap();
        let intestazione = "{\"type\":\"header\"}\n";
        // la nuova non aveva preso niente: vale quella di prima, riaprendo e registrando di nuovo
        for riapre in [true, false] {
            fs::rename(file_sessione(), precedente()).unwrap();
            fs::write(file_sessione(), intestazione).unwrap();
            if riapre {
                let (tutti, ..) = aspetta(&Registrazione::rileggi(|| {}).unwrap(), |_, _| false);
                assert!(!tutti.is_empty());
            } else {
                finto::innesta(&p, QUI, "rotto");
                aspetta(&Registrazione::avvia("", || {}).unwrap(), |_, _| false);
            }
            assert_eq!(fs::read_to_string(file_sessione()).unwrap(), buona);
            assert!(!precedente().exists());
        }
        // la nuova qualcosa aveva preso: vale lei
        fs::write(precedente(), "vecchia").unwrap();
        aspetta(&Registrazione::rileggi(|| {}).unwrap(), |_, _| false);
        assert_eq!(fs::read_to_string(file_sessione()).unwrap(), buona);
        assert!(!precedente().exists());
    }

    /// Il programma si interrompe senza passare dalla finestra: la registrazione si chiude con garbo.
    #[test]
    fn si_ferma_anche_senza_averla_in_mano() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "");
        let r = Registrazione::avvia("", || {}).unwrap();
        aspetta(&r, |s, _| s.len() == 3);
        ferma_e_aspetta();
        assert!(fs::read_to_string(file_sessione()).unwrap().lines().last().unwrap().contains("summary"), "ha finito il suo lavoro");
        let da = Instant::now();
        ferma_e_aspetta();
        assert!(da.elapsed() < Duration::from_secs(1), "gia' ferma");
    }

    /// Troppi scatti: si ferma da solo e lo si dice, perche' il resto della partita non c'e'.
    #[test]
    fn arrivata_al_tetto_lo_dice() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "pieno");
        let r = Registrazione::avvia("", || {}).unwrap();
        let (scatti, _, fine) = aspetta(&r, |_, _| false);
        assert_eq!((scatti.len(), scatti.last().unwrap().gioco.as_str(), fine), (5, "TETTO", Some(Ok(()))));
    }

    #[test]
    fn se_non_parte_si_dice_perche() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "rotto");
        let r = Registrazione::avvia("", || {}).unwrap();
        let (_, _, fine) = aspetta(&r, |_, _| false);
        assert_eq!(fine, Some(Err("Failed to start ETW sessions. (Kernel: access denied)".into())));
    }

    /// Chiudendo Organizer si chiude anche lui, pure se non ascolta.
    #[test]
    fn lasciata_cadere_non_resta_acceso() {
        let p = Prova::nuova();
        finto::innesta(&p, QUI, "sordo");
        let r = Registrazione::avvia("", || {}).unwrap();
        aspetta(&r, |s, _| s.len() == 3);
        let da = Instant::now();
        drop(r);
        assert!(da.elapsed() >= CHIUSURA && da.elapsed() < CHIUSURA + Duration::from_secs(30));
        fs::remove_file(file_sessione()).expect("qualcuno lo tiene ancora aperto");
    }

    #[test]
    fn i_programmi_aperti_non_si_ripetono() {
        let _p = Prova::nuova();
        let aperti = programmi_aperti();
        let mut nomi: Vec<_> = aperti.iter().map(|(n, _)| n.to_lowercase()).collect();
        nomi.sort();
        let quanti = nomi.len();
        nomi.dedup();
        assert!(quanti == nomi.len() && !nomi.contains(&"explorer.exe".to_string()));
        assert!(aperti.iter().all(|(n, t)| !n.is_empty() && !t.is_empty()));
    }
}
