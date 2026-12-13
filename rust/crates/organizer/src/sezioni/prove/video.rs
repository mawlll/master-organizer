// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Converti video, con la finestra vera. Nessun ffmpeg, brew o rete
//! veri: innesti `processo.*`, `pacchetti_linux.brew`, rete spenta dai collaudi.

use std::sync::{Arc, Mutex};

use organizer_core::ambiente::Sistema;
use organizer_core::processo::{EseguiFinto, Opzioni, RigheFinto, TrovaFinto, Uscita};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

/// Nessun ffmpeg nel sistema, e `-version` risponde come un ffmpeg vero.
fn senza_ffmpeg(p: &Prova) {
    p.innesta("processo.trova", Arc::new(|_: &str| None) as TrovaFinto);
    // sul Mac della CI c'e' Homebrew con un ffmpeg vero: mai usarlo nei collaudi
    p.innesta("pacchetti_linux.brew", None::<String>);
    p.innesta(
        "processo.esegui",
        Arc::new(|c: &[String], _: &Opzioni| {
            let out = if c.iter().any(|a| a == "-version") { "ffmpeg version 8.0-finto Copyright\n" } else { "" };
            Ok(Uscita { codice: Some(0), out: out.into(), err: String::new() })
        }) as EseguiFinto,
    );
}

fn apri() -> banco::Finestra {
    let mut h = banco::apri("Video");
    aspetta(&mut h); // lo stato di FFmpeg letto da solo all'apertura
    h
}

fn sezione(h: &mut banco::Finestra) -> &mut Video {
    banco::sezione::<Video>(h)
}

/// Rilegge lo stato di FFmpeg (dopo aver cambiato sistema o file a mano) e aspetta.
fn rileggi(h: &mut banco::Finestra) {
    let app = h.state_mut().app();
    let i = app.indice_di("Video").unwrap();
    let s: &mut dyn std::any::Any = app.schede[i].as_mut();
    s.downcast_mut::<Video>().unwrap().leggi_stato(&mut app.finestra, false);
    aspetta(h);
}

#[test]
fn senza_ffmpeg_cerca_i_video_e_chiede_di_installarlo() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let a = p.file("a.mp4", "A");
    let b = p.file("sotto/b.avi", "B");
    p.file("nota.txt", "no");
    let mut h = apri();
    assert_eq!(sezione(&mut h).ff, Some(Stato::Mancante));
    assert!(sezione(&mut h).riga_stato().contains(&t("FFmpeg non è installato: serve per convertire i video.")));
    sezione(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = sezione(&mut h);
    assert_eq!(s.tab.righe.iter().map(|r| r.ogg.clone()).collect::<Vec<_>>(), [a, b]);
    assert!(s.tab.righe.iter().all(|r| r.attivo));
    assert_eq!(banco::stato(&mut h).trim_end(), tf("{0} video trovati.", &[&2]));
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("Prima installa FFmpeg (in cima a questa sezione)."))), "{m:?}");
    banco::ok(&mut h);
    // cambiare formato o qualita' non rende vecchio l'elenco
    sezione(&mut h).campi.metti_indice("formato", 2);
    sezione(&mut h).tab.tutti(false);
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("Niente di spuntato."))), "{m:?}");
    banco::ok(&mut h);
}

#[test]
fn mac_installa_controlla_aggiorna_e_toglie_con_homebrew() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let mut h = apri();
    // dopo l'apertura (i caratteri restano quelli del sistema vero)
    p.sistema(Sistema::Mac);
    p.innesta("pacchetti_linux.brew", Some("/opt/homebrew/bin/brew".to_string()));
    let installato = Arc::new(Mutex::new(false));
    let i = installato.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &Opzioni| {
            let su = *i.lock().unwrap();
            let (codice, out) = match c.get(1).map(String::as_str) {
                Some("list") if su => (0, "ffmpeg 8.0_1\n"),
                Some("list") => (1, ""),
                Some("outdated") => (0, "ffmpeg (8.0_1) < 8.0.1\n"),
                _ => (0, ""),
            };
            Ok(Uscita { codice: Some(codice), out: out.into(), err: String::new() })
        }) as EseguiFinto,
    );
    let lanciati = Arc::new(Mutex::new(Vec::new()));
    let (l, i) = (lanciati.clone(), installato.clone());
    p.innesta(
        "processo.righe",
        Arc::new(move |c: &[String]| {
            l.lock().unwrap().push(c.get(1).cloned().unwrap_or_default());
            *i.lock().unwrap() = c.get(1).map(String::as_str) != Some("uninstall");
            Ok((vec![], Uscita { codice: Some(0), ..Default::default() }))
        }) as RigheFinto,
    );
    rileggi(&mut h);
    aspetta(&mut h);
    assert_eq!(sezione(&mut h).ff, Some(Stato::Mancante));
    premi(&mut h, &t("Installa FFmpeg"));
    banco::si(&mut h);
    aspetta(&mut h);
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&tf("FFmpeg installato: {0}.", &[&"8.0_1"]))), "{m:?}");
    banco::ok(&mut h);
    aspetta(&mut h);
    assert_eq!(sezione(&mut h).ff, Some(Stato::Brew { versione: "8.0_1".into() }));
    premi(&mut h, &t("Controlla aggiornamenti"));
    aspetta(&mut h);
    assert_eq!(sezione(&mut h).agg, Aggiornamento::Nuova("8.0.1".into()));
    premi(&mut h, &t("Aggiorna FFmpeg"));
    banco::si(&mut h);
    aspetta(&mut h);
    banco::ok(&mut h);
    aspetta(&mut h);
    premi(&mut h, &t("Togli FFmpeg"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(sezione(&mut h).ff, Some(Stato::Mancante));
    assert_eq!(*lanciati.lock().unwrap(), ["install", "upgrade", "uninstall"]);
}

#[test]
fn senza_rete_non_installa_e_dice_che_non_ha_potuto_controllare() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let mut h = apri();
    p.sistema(Sistema::Windows);
    p.innesta("ffmpeg.arch", "x86_64");
    premi(&mut h, &t("Installa FFmpeg"));
    banco::si(&mut h);
    aspetta(&mut h);
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("GitHub non raggiungibile: controlla la connessione"))), "{m:?}");
    banco::ok(&mut h);
    aspetta(&mut h);
    assert!(!ffmpeg::cartella().join("ffmpeg.exe").exists());
    // una build gestita gia' installata: il controllo senza rete lo dice, mai «aggiornato»
    let c = ffmpeg::cartella();
    std::fs::create_dir_all(&c).unwrap();
    std::fs::write(c.join("ffmpeg.exe"), "x").unwrap();
    let stato = serde_json::json!({"ramo": "8.0", "data": "2026-12-10", "sha256": "a".repeat(64), "file": "f.zip"});
    std::fs::write(c.join("state.json"), stato.to_string()).unwrap();
    rileggi(&mut h);
    aspetta(&mut h);
    assert!(matches!(sezione(&mut h).ff, Some(Stato::Gestito { .. })));
    premi(&mut h, &t("Controlla aggiornamenti"));
    aspetta(&mut h);
    assert!(matches!(sezione(&mut h).agg, Aggiornamento::Errore(_)));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("GitHub non raggiungibile: controlla la connessione"))), "{m:?}");
    banco::ok(&mut h);
    premi(&mut h, &t("Togli FFmpeg"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(!c.exists());
}

/// ffmpeg del sistema (finto): scrive il file d'uscita, l'ultimo argomento.
fn ffmpeg_del_sistema(p: &Prova) -> Arc<Mutex<Vec<Vec<String>>>> {
    let finto = p.file("bin/ffmpeg", "");
    p.innesta(
        "processo.trova",
        Arc::new(move |n: &str| (n == "ffmpeg").then(|| finto.clone())) as TrovaFinto,
    );
    let visti = Arc::new(Mutex::new(Vec::new()));
    let v = visti.clone();
    p.innesta(
        "processo.righe",
        Arc::new(move |c: &[String]| {
            v.lock().unwrap().push(c.to_vec());
            std::fs::write(c.last().unwrap(), b"NUOVO").unwrap();
            Ok((vec!["out_time_us=1000000".into()], Uscita { codice: Some(0), ..Default::default() }))
        }) as RigheFinto,
    );
    visti
}

#[test]
fn converte_e_tiene_o_cestina_gli_originali() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let visti = ffmpeg_del_sistema(&p);
    let video = p.d.join("video");
    let a = p.file("video/a.mp4", "A");
    let b = p.file("video/b.mov", "B");
    let mut h = apri();
    assert!(matches!(sezione(&mut h).ff, Some(Stato::Sistema { .. })));
    sezione(&mut h).campi.metti_testo("cartella", &video.display().to_string());
    sezione(&mut h).campi.metti_spunta("sotto", false);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&tf("Convertire {0} video? Gli originali restano dove sono.", &[&2]))), "{m:?}");
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(a.exists() && b.exists());
    assert_eq!(std::fs::read(video.join("a (2).mp4")).unwrap(), b"NUOVO");
    assert_eq!(std::fs::read(video.join("b.mp4")).unwrap(), b"NUOVO");
    assert_eq!(banco::stato(&mut h).trim_end(), tf("Convertiti: {0}.", &[&2]));
    let s = sezione(&mut h);
    assert_eq!(s.tab.righe[0].valori[2], tf("fatto: {0}", &[&"a (2).mp4"]));
    assert!(s.tab.righe.iter().all(|r| !r.attivo));
    assert_eq!(visti.lock().unwrap().len(), 2);
    // WebM 720p in un'altra cartella, con gli originali al Cestino
    let arrivo = p.d.join("arrivo");
    let webm = FORMATI.iter().position(|(f, _)| *f == Formato::Webm).unwrap();
    sezione(&mut h).campi.metti_indice("formato", webm);
    sezione(&mut h).campi.metti_indice("risoluzione", 3);
    sezione(&mut h).campi.metti_testo("arrivo", &arrivo.display().to_string());
    sezione(&mut h).campi.metti_spunta("elimina", true);
    sezione(&mut h).tab.tutti(false);
    sezione(&mut h).tab.inverti(1);
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(
        m.as_deref().is_some_and(|m| m.contains(&tf("Convertire {0} video? Gli originali convertiti bene andranno nel Cestino.", &[&1]))),
        "{m:?}"
    );
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(std::fs::read(arrivo.join("b.webm")).unwrap(), b"NUOVO");
    assert!(!b.exists());
    assert!(a.exists());
    let ultimo = visti.lock().unwrap().last().cloned().unwrap();
    assert!(ultimo.contains(&"libvpx-vp9".to_string()));
    assert!(ultimo.iter().any(|x| x.contains("min(ih,720)")));
    assert!(banco::stato(&mut h).contains(&tf("Al Cestino: {0}.", &[&1])));
    // MP3 dal video con «elimina» spuntato: il video resta, e la domanda non promette il Cestino
    let mp3 = FORMATI.iter().position(|(f, _)| *f == Formato::Mp3).unwrap();
    sezione(&mut h).campi.metti_indice("formato", mp3);
    sezione(&mut h).campi.metti_testo("arrivo", "");
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&tf("Convertire {0} video? Gli originali restano dove sono.", &[&3]))), "{m:?}");
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(a.exists());
    assert!(video.join("a.mp3").exists());
}

/// La sezione Converti audio (stesso tipo di Converti video: si cerca per chiave).
fn audio(h: &mut banco::Finestra) -> &mut Video {
    let app = h.state_mut().app();
    let i = app.indice_di("Audio").unwrap();
    let s: &mut dyn std::any::Any = app.schede[i].as_mut();
    s.downcast_mut::<Video>().unwrap()
}

#[test]
fn audio_separato_dal_video_e_i_video_non_vanno_al_cestino() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let visti = ffmpeg_del_sistema(&p);
    let brano = p.file("musica/brano.flac", "BRANO");
    let film = p.file("musica/film.mkv", "FILM");
    p.file("musica/testo.txt", "no");
    let mut h = banco::apri("Audio");
    aspetta(&mut h);
    let a = audio(&mut h);
    assert!(a.audio);
    assert_eq!(a.titolo(), "Converti audio");
    assert!(matches!(a.ff, Some(Stato::Sistema { .. })));
    // i menu sono separati: qui solo formati audio, la risoluzione non c'e'
    assert!(a.opzioni().formato.solo_audio());
    assert_eq!(a.opzioni().altezza, None);
    assert!(!sezione(&mut h).audio);
    let a = audio(&mut h);
    a.campi.metti_testo("cartella", &p.d.join("musica").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    assert_eq!(audio(&mut h).tab.righe.iter().map(|r| r.ogg.clone()).collect::<Vec<_>>(), std::slice::from_ref(&brano));
    assert_eq!(banco::stato(&mut h).trim_end(), tf("{0} file trovati.", &[&1]));
    // «anche l'audio dei video»: il film entra nell'elenco
    audio(&mut h).campi.metti_spunta("dai_video", true);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    assert_eq!(audio(&mut h).tab.righe.len(), 2);
    // FLAC -> MP3 con gli originali al Cestino: il brano si, il film mai
    audio(&mut h).campi.metti_spunta("elimina", true);
    premi(&mut h, &t("Converti gli spuntati"));
    let m = banco::messaggio(&mut h);
    let attesa = tf(
        "Convertire {0} file? Gli originali audio convertiti bene andranno nel Cestino; i video restano.",
        &[&2],
    );
    assert!(m.as_deref().is_some_and(|m| m.contains(&attesa)), "{m:?}");
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(film.exists());
    assert!(!brano.exists());
    assert!(p.d.join("musica/brano.mp3").exists() && p.d.join("musica/film.mp3").exists());
    let v = visti.lock().unwrap();
    assert!(v.iter().all(|c| c.contains(&"libmp3lame".to_string())));
    assert!(banco::stato(&mut h).contains(&tf("Al Cestino: {0}.", &[&1])));
}

#[test]
fn scheda_volume_anteprima_e_apri() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    ffmpeg_del_sistema(&p);
    // ffmpeg finto che per l'anteprima scrive un PNG 2x2 vero
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 10, 10, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &Opzioni| {
            if c.iter().any(|a| a == "-frames:v") && c.last().is_some_and(|u| u.ends_with(".png")) {
                std::fs::write(c.last().unwrap(), &png).unwrap();
            }
            let out = if c.iter().any(|a| a == "-version") { "ffmpeg version 8.0-finto Copyright\n" } else { "" };
            Ok(Uscita { codice: Some(0), out: out.into(), err: String::new() })
        }) as EseguiFinto,
    );
    let aperti = Arc::new(Mutex::new(Vec::new()));
    let ap = aperti.clone();
    p.innesta(
        "processo.apri",
        Arc::new(move |x: &std::path::Path| {
            ap.lock().unwrap().push(x.to_path_buf());
            Ok(())
        }) as organizer_core::processo::ApriFinto,
    );
    let film = p.file("v/film.mkv", "F");
    let mut h = apri();
    // opzioni: la scheda solo dove serve, la qualita' automatica mai insieme alla scheda
    let s = sezione(&mut h);
    s.campi.metti_spunta("scheda", true);
    s.campi.metti_spunta("vmaf", true);
    s.campi.metti_spunta("volume", true);
    let o = s.opzioni();
    assert!(o.scheda && !o.vmaf && o.volume);
    let gif = FORMATI.iter().position(|(f, _)| *f == Formato::Gif).unwrap();
    s.campi.metti_indice("formato", gif);
    let o = s.opzioni();
    assert!(!o.scheda && !o.vmaf && !o.volume);
    let webm = FORMATI.iter().position(|(f, _)| *f == Formato::Webm).unwrap();
    s.campi.metti_indice("formato", webm);
    let o = s.opzioni();
    assert!(!o.scheda && o.vmaf);
    // note del giro
    let r = Rapporto { senza_scheda: true, volume: 2, con_vmaf: 1, senza_abav1: false, ..Default::default() };
    let n = note_rapporto(&r);
    assert_eq!(n.len(), 3);
    assert!(n[0].contains(&t("Nessuna scheda video adatta: convertiti col processore.")));
    // anteprima e apri: prima serve una riga scelta
    sezione(&mut h).campi.metti_testo("cartella", &p.d.join("v").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    premi(&mut h, &t("Anteprima"));
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("Scegli prima un file nell'elenco (clic sulla riga)."))), "{m:?}");
    banco::ok(&mut h);
    sezione(&mut h).tab.seleziona(0);
    premi(&mut h, &t("Anteprima"));
    aspetta(&mut h);
    let a = sezione(&mut h).anteprima.as_ref().unwrap();
    assert_eq!(a.nome, "film.mkv");
    assert_eq!(a.pixel.as_ref().map(|(w, h, px)| (*w, *h, px.len())), Some((2, 2, 16)));
    premi(&mut h, &t("Apri"));
    assert_eq!(*aperti.lock().unwrap(), [film]);
}

const PROBE: &str = r#"{"format":{"format_long_name":"MPEG-PS","duration":"60.0"},"streams":[{"codec_type":"video","codec_name":"mpeg2video","width":720,"height":576,"display_aspect_ratio":"16:9","avg_frame_rate":"25/1"}]}"#;

#[test]
fn dischi_info_cd_e_masterizza() {
    let p = Prova::nuova();
    senza_ffmpeg(&p);
    let visti = ffmpeg_del_sistema(&p);
    let (ff, fp, ts) = (p.file("bin/ffmpeg", ""), p.file("bin/ffprobe", ""), p.file("bin/tsMuxeR", ""));
    p.innesta(
        "processo.trova",
        Arc::new(move |n: &str| match n {
            "ffmpeg" => Some(ff.clone()),
            "ffprobe" => Some(fp.clone()),
            "tsMuxeR" => Some(ts.clone()),
            _ => None,
        }) as TrovaFinto,
    );
    p.innesta(
        "processo.esegui",
        Arc::new(|c: &[String], _: &Opzioni| {
            let out = if c.iter().any(|a| a == "-version") {
                "ffmpeg version 8.0-finto Copyright\n"
            } else if c.iter().any(|a| a == "-show_streams") {
                PROBE
            } else {
                ""
            };
            Ok(Uscita { codice: Some(0), out: out.into(), err: String::new() })
        }) as EseguiFinto,
    );
    for n in ["VIDEO_TS.VOB", "VTS_01_0.VOB", "VTS_01_1.VOB", "VTS_01_2.VOB"] {
        p.file(&format!("d/Film/VIDEO_TS/{n}"), "x");
    }
    let mut h = apri();
    // Windows forzato DOPO l'apertura: prima la finestra cercherebbe i caratteri di Windows
    p.sistema(Sistema::Windows);
    rileggi(&mut h);
    // il Blu-ray chiede tsMuxer: qui c'e' gia' nel sistema
    let s = sezione(&mut h);
    let bd = FORMATI.iter().position(|(f, _)| *f == Formato::BluRay).unwrap();
    s.campi.metti_indice("formato", bd);
    assert_eq!(s.strumenti_utili().iter().map(|(x, _)| x.nome).collect::<Vec<_>>(), ["tsMuxer"]);
    assert!(s.programma_disco(&strumento::TSMUXER).is_some());
    // il DVD su Windows: dvdauthor non c'e' e non si installa
    let dvd = FORMATI.iter().position(|(f, _)| *f == Formato::Dvd).unwrap();
    s.campi.metti_indice("formato", dvd);
    s.campi.metti_spunta("ntsc", true);
    assert!(s.opzioni().ntsc);
    assert!(!strumento::DVDAUTHOR.installabile());
    h.run_ok();
    // dal DVD: un titolo solo per i quattro VOB
    sezione(&mut h).campi.metti_indice("formato", 0);
    sezione(&mut h).campi.metti_testo("cartella", &p.d.join("d").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let righe: Vec<String> = sezione(&mut h).tab.righe.iter().map(|r| r.ogg.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(righe, ["VTS_01_1.VOB"]);
    // dal Blu-ray: i titoli (le playlist), il film per primo e il solo spuntato
    let mpls = |flusso: &str, secondi: u32| {
        let mut b = b"MPLS0200".to_vec();
        b.extend_from_slice(&40u32.to_be_bytes());
        b.extend_from_slice(&[0u8; 34]);
        b.extend_from_slice(&[0, 1, 0, 0, 0, 20]);
        b.extend_from_slice(flusso.as_bytes());
        b.extend_from_slice(b"M2TS\x00\x01\x00\x00\x00\x00\x00");
        b.extend_from_slice(&(secondi * 45000).to_be_bytes());
        b
    };
    for n in ["00001", "00002", "00003"] {
        p.file(&format!("bd/Film/BDMV/STREAM/{n}.m2ts"), "x");
    }
    p.file_byte("bd/Film/BDMV/PLAYLIST/00010.mpls", &mpls("00002", 120));
    p.file_byte("bd/Film/BDMV/PLAYLIST/00800.mpls", &mpls("00001", 6000));
    sezione(&mut h).campi.metti_testo("cartella", &p.d.join("bd").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let righe: Vec<(String, bool)> =
        sezione(&mut h).tab.righe.iter().map(|r| (r.ogg.file_name().unwrap().to_string_lossy().into_owned(), r.attivo)).collect();
    assert_eq!(righe, [("00800.mpls".to_string(), true), ("00010.mpls".to_string(), false)]);
    sezione(&mut h).campi.metti_testo("cartella", &p.d.join("d").display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    // Info del titolo
    sezione(&mut h).tab.seleziona(0);
    premi(&mut h, &t("Info"));
    aspetta(&mut h);
    let (nome, testo) = sezione(&mut h).info.clone().unwrap();
    assert_eq!(nome, "VTS_01_1.VOB");
    assert!(testo.contains("mpeg2video") && testo.contains("16:9"), "{testo}");
    h.run_ok();
    sezione(&mut h).info = None;
    h.run_ok();
    // convertito accanto alla cartella del film, mai al Cestino
    sezione(&mut h).tab.righe[0].attivo = true;
    sezione(&mut h).campi.metti_spunta("elimina", true);
    premi(&mut h, &t("Converti gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(p.d.join("d").join(format!("Film - {} 01.mp4", t("titolo"))).is_file());
    assert!(p.d.join("d/Film/VIDEO_TS/VTS_01_1.VOB").is_file());
    assert!(visti.lock().unwrap().iter().any(|c| c.iter().any(|a| a.starts_with("concat:"))));
    // masterizza: senza un disco valido si spiega cosa serve
    let app = h.state_mut().app();
    let i = app.indice_di("Video").unwrap();
    let s: &mut dyn std::any::Any = app.schede[i].as_mut();
    s.downcast_mut::<Video>().unwrap().masterizza(&mut app.finestra);
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains(&t("Masterizza")) || m.contains(".iso")), "{m:?}");
    h.run_ok();
    banco::ok(&mut h);
    // CD audio su Windows senza cyanrip: si dice di installarlo
    let app = h.state_mut().app();
    let i = app.indice_di("Audio").unwrap();
    let s: &mut dyn std::any::Any = app.schede[i].as_mut();
    let a = s.downcast_mut::<Video>().unwrap();
    assert_eq!(a.strumenti_utili().iter().map(|(x, _)| x.nome).collect::<Vec<_>>(), ["cyanrip"]);
    a.importa_cd(&mut app.finestra);
    let m = banco::messaggio(&mut h);
    assert!(m.as_deref().is_some_and(|m| m.contains("cyanrip")), "{m:?}");
}

#[test]
fn dimensione_massima_in_percento_o_in_gb() {
    use organizer_core::video::GB;
    let _p = Prova::nuova();
    let mut v = Video::default();
    assert_eq!(v.opzioni().limite, None);
    v.campi.metti_spunta("scheda", true);
    v.campi.metti_indice("limite", 3);
    // con la dimensione massima sempre il processore
    assert_eq!((v.opzioni().limite, v.opzioni().scheda), (Some(Limite::Percento(40)), false));
    v.campi.metti_indice("limite", LIMITI.len() - 1);
    v.campi.metti_testo("limite_gb", "2,5");
    assert_eq!(v.opzioni().limite, Some(Limite::Byte(5 * GB / 2)));
    v.campi.metti_testo("limite_gb", "tre");
    assert_eq!(v.opzioni().limite, None);
    // la copia senza ricodificare non ha dimensione massima
    v.campi.metti_testo("limite_gb", "3");
    v.campi.metti_indice("formato", FORMATI.iter().position(|(f, _)| *f == Formato::MkvCopia).unwrap());
    assert_eq!(v.opzioni().limite, None);
}

#[test]
fn serie_dal_disco_numera_gli_episodi() {
    let mut s = Video::default();
    let dischi: Vec<PathBuf> = ["00001", "00002"].iter().map(|n| PathBuf::from(format!("/x/Telefilm/BDMV/PLAYLIST/{n}.mpls"))).collect();
    let mut lista = vec![PathBuf::from("/x/sciolto.mkv")];
    lista.extend(dischi.clone());
    assert!(s.scelte_del_giro(&lista).is_empty()); // senza «serie» niente nomi
    s.campi.metti_spunta("serie", true);
    s.campi.metti_testo("stagione", "2");
    s.campi.metti_testo("episodio", "5");
    let scelte = s.scelte_del_giro(&lista);
    assert_eq!(scelte.len(), 2);
    assert_eq!(scelte[&dischi[0]].nome.as_deref(), Some("Telefilm S02E05"));
    assert_eq!(scelte[&dischi[1]].nome.as_deref(), Some("Telefilm S02E06"));
}

#[test]
fn le_tracce_spuntate_si_ricordano_per_il_file() {
    let mut s = Video::default();
    let flusso = |tipo, n| Flusso { tipo, n, ..Flusso::default() };
    let file = PathBuf::from("/x/a.mkv");
    let apri = |tieni: Vec<bool>| SceltaTracce {
        file: PathBuf::from("/x/a.mkv"),
        elenco: vec![flusso('a', 0), flusso('a', 1), flusso('s', 0)],
        tieni,
        predefinita: Some(1),
    };
    s.tracce = Some(apri(vec![false, true, true]));
    s.conferma_tracce();
    assert_eq!((s.scelte[&file].audio.clone(), s.scelte[&file].sottotitoli.clone()), (Some(vec![1]), None));
    s.tracce = Some(apri(vec![true, true, false]));
    s.conferma_tracce();
    assert_eq!((s.scelte[&file].audio.clone(), s.scelte[&file].sottotitoli.clone()), (None, Some(vec![])));
    assert_eq!(s.scelte[&file].predefinita, Some(1));
}
