// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dei dischi: sorgente DVD/Blu-ray, informazioni del file, Blu-ray e DVD in uscita,
//! strumenti scaricati. Programmi finti (innesti `processo.*`, `rete.scarica`).

use std::sync::{Arc, Mutex};

use super::*;
use crate::ambiente::Sistema;
use crate::processo::{EseguiFinto, RigheFinto, Uscita};
use crate::prova::Prova;

fn dopo<'a>(a: &'a [String], chiave: &str) -> Option<&'a str> {
    a.iter().position(|x| x == chiave).and_then(|i| a.get(i + 1)).map(String::as_str)
}

/// I soli file di [`disco::raggruppa`].
fn file_di(lista: Vec<PathBuf>) -> Vec<PathBuf> {
    disco::raggruppa(lista, &Ferma::nuovo()).into_iter().map(|v| v.file).collect()
}

fn grande(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::File::create(p).unwrap().set_len(disco::M2TS_MINIMO + 1).unwrap();
}

#[test]
fn dvd_e_blu_ray_come_sorgente() {
    let p = Prova::nuova();
    let ts = p.d.join("Film").join("VIDEO_TS");
    for n in ["VIDEO_TS.VOB", "VTS_01_0.VOB", "VTS_01_1.VOB", "VTS_01_2.VOB", "vts_01_3.vob", "VTS_02_1.VOB"] {
        p.file(&format!("Film/VIDEO_TS/{n}"), "x");
    }
    let mut lista = elenca(&p.d, true);
    lista.sort();
    let titoli = file_di(lista);
    let nomi: Vec<String> = titoli.iter().map(|t| t.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(nomi, ["VTS_01_1.VOB", "VTS_02_1.VOB"]);
    let primo = ts.join("VTS_01_1.VOB");
    // le parti anche col nome minuscolo, il menu (_0) mai
    let i = disco::ingresso(&primo);
    assert!(i.starts_with("concat:"), "{i}");
    assert_eq!(i.matches('|').count(), 2);
    assert!(!i.contains("_0."));
    assert_eq!(disco::ingresso(&ts.join("VTS_02_1.VOB")), ts.join("VTS_02_1.VOB").display().to_string());
    assert_eq!(disco::nome_uscita(&primo), format!("Film - {} 01", t("titolo")));
    assert_eq!(disco::cartella_arrivo(&primo), p.d);
    assert!(!disco::protetto(&primo));

    // Blu-ray: i flussi piccoli (menu) via; con AACS rifiutato
    let st = p.d.join("Serie").join("BDMV").join("STREAM");
    grande(&st.join("00001.m2ts"));
    p.file("Serie/BDMV/STREAM/00002.m2ts", "menu");
    let flussi = file_di(vec![st.join("00001.m2ts"), st.join("00002.m2ts"), p.d.join("altro.mp4")]);
    assert_eq!(flussi, [st.join("00001.m2ts"), p.d.join("altro.mp4")]);
    assert_eq!(disco::nome_uscita(&st.join("00001.m2ts")), "Serie - 00001");
    assert!(!disco::protetto(&st.join("00001.m2ts")));
    std::fs::create_dir_all(p.d.join("Serie").join("AACS")).unwrap();
    assert!(disco::protetto(&st.join("00001.m2ts")));
    let e = converti(&prog(), &st.join("00001.m2ts"), None, &Opzioni::default(), &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("AACS"), "{e}");
}

#[test]
fn titolo_dvd_unito_e_mai_al_cestino() {
    let p = Prova::nuova();
    for n in ["VTS_01_1.VOB", "VTS_01_2.VOB"] {
        p.file(&format!("Film/VIDEO_TS/{n}"), "x");
    }
    let visti = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let v = visti.clone();
    let righe: RigheFinto = Arc::new(move |c| {
        v.lock().unwrap().push(c.to_vec());
        std::fs::write(c.last().unwrap(), b"MP4").unwrap();
        Ok((vec![], Uscita { codice: Some(0), ..Default::default() }))
    });
    p.innesta("processo.righe", righe);
    let probe: EseguiFinto = Arc::new(|_, _| Ok(Uscita { codice: Some(0), out: "60.0\n".into(), err: String::new() }));
    p.innesta("processo.esegui", probe);
    let primo = p.d.join("Film").join("VIDEO_TS").join("VTS_01_1.VOB");
    let r = converti_tutti(&prog(), std::slice::from_ref(&primo), None, &Opzioni::default(), true, &Ferma::nuovo(), &|_, _| {});
    assert!(r.errori.is_empty(), "{:?}", r.errori);
    // accanto alla cartella del film, non dentro VIDEO_TS
    assert_eq!(r.fatti[0].1, p.d.join(format!("Film - {} 01.mp4", t("titolo"))));
    assert!(dopo(&visti.lock().unwrap()[0], "-i").unwrap().starts_with("concat:"));
    assert_eq!(r.cestinati, 0);
    assert!(primo.exists());
}

const PROBE: &str = r#"{"format":{"format_long_name":"Matroska / WebM","duration":"5400.0","size":"1000","bit_rate":"5000000","tags":{"title":"Il film"}},
"streams":[{"codec_type":"video","codec_name":"h264","profile":"High","width":1920,"height":800,"display_aspect_ratio":"12:5","avg_frame_rate":"25/1","pix_fmt":"yuv420p","field_order":"progressive","disposition":{"default":1}},
{"codec_type":"audio","codec_name":"eac3","channels":8,"channel_layout":"7.1","sample_rate":"48000","tags":{"language":"ita"}},
{"codec_type":"subtitle","codec_name":"subrip","display_aspect_ratio":"0:1","tags":{"language":"eng"},"disposition":{"forced":1}}],
"chapters":[{},{}]}"#;

#[test]
fn informazioni_del_file() {
    let i = info::leggi(PROBE).unwrap();
    assert_eq!(i.durata, Some(5400.0));
    assert_eq!(i.capitoli, 2);
    let v = i.video().unwrap();
    assert_eq!((v.larghezza, v.altezza, v.fps, v.bit), (1920, 800, Some(25.0), Some(8)));
    assert_eq!(v.aspetto, "12:5");
    assert_eq!(i.audio().next().unwrap().canali, Some(8));
    assert_eq!(i.tracce[2].aspetto, "");
    assert!(i.tracce[2].forzata);
    let r = info::rapporto(&i);
    for pezzo in ["1:30:00", "h264", "1920", "7.1", "ita", "Il film"] {
        assert!(r.contains(pezzo), "{pezzo} in {r}");
    }
    assert_eq!(info::frazione("24000/1001").map(|f| (f * 1000.0).round()), Some(23976.0));
    assert_eq!(info::frazione("0/0"), None);
    assert!(info::leggi("non json").is_none());
    // quello che arriva dal file non porta a-capo ne' caratteri di direzione nel rapporto
    let brutto = PROBE.replace("Il film", "a\\nb\\u202ec");
    let r = info::rapporto(&info::leggi(&brutto).unwrap());
    assert!(!r.contains('\u{202e}') && r.contains("abc") || r.contains("a b"), "{r}");
}

#[test]
fn regole_del_blu_ray_e_del_dvd() {
    let pb = masterizza::piano_bd;
    assert_eq!((pb(Some(23.976)).altezza, pb(Some(23.976)).fps), (1080, "24000/1001"));
    assert_eq!(pb(Some(24.0)).fps, "24");
    assert!(pb(Some(25.0)).interlacciato);
    assert_eq!(pb(Some(29.97)).fps, "30000/1001");
    assert_eq!((pb(Some(50.0)).altezza, pb(Some(50.0)).interlacciato), (720, false));
    assert_eq!(pb(Some(59.94)).larghezza, 1280);
    assert_eq!(pb(None).fps, "24000/1001");
    assert_eq!(pb(Some(15.0)).fps, "24000/1001");
    let a = masterizza::argomenti_bd("in.mkv", Path::new("o.mkv"), pb(Some(25.0)), 1, Some(8), false);
    assert_eq!(dopo(&a, "-c:v"), Some("libx264"));
    assert_eq!(dopo(&a, "-level:v"), Some("4.1"));
    assert_eq!(dopo(&a, "-crf"), Some("20"));
    assert!(dopo(&a, "-x264-params").unwrap().contains("bluray-compat=1"));
    assert!(dopo(&a, "-x264-params").unwrap().contains("fake-interlaced=1"));
    assert_eq!(dopo(&a, "-ac"), Some("6"));
    let vf = dopo(&a, "-vf").unwrap();
    // pixel quadrati prima di tutto (un DVD 16:9 ha i pixel larghi), poi il riquadro
    assert!(vf.starts_with("scale='trunc(iw*sar/2)*2':ih,setsar=1,scale=1920:1080"), "{vf}");
    assert!(vf.contains(",fps=25,") && !vf.contains("bwdif"));
    assert!(dopo(&a, "-x264-params").unwrap().contains("nal-hrd=vbr"));
    assert_eq!(dopo(&a, "-map"), Some("0:V:0"));
    assert_eq!(dopo(&a, "-colorspace"), Some("bt709"));
    let a = masterizza::argomenti_bd("in.mkv", Path::new("o.mkv"), pb(Some(25.0)), 1, None, true);
    assert!(dopo(&a, "-vf").unwrap().starts_with("bwdif=mode=0,"));
    assert_eq!(a.last().map(String::as_str), Some("o.mkv"));
    let m = masterizza::meta_bd(Path::new("v.mkv"), true, Some("FILM"));
    assert!(m.starts_with("MUXOPT ") && m.contains("--blu-ray") && m.contains("--label=\"FILM\""));
    assert!(m.contains("V_MPEG4/ISO/AVC, \"v.mkv\", track=1") && m.contains("A_AC3, \"v.mkv\", track=2"));
    assert!(!masterizza::meta_bd(Path::new("v.mkv"), false, None).contains("A_AC3"));
    assert_eq!(masterizza::percento_tsmuxer("45.5% complete"), Some(0.455));
    assert_eq!(masterizza::percento_tsmuxer("Mux started"), None);

    // DVD: bitrate dalla durata, mai sotto il minimo
    assert_eq!(masterizza::kbit_dvd(None, 0), Some(8000));
    assert_eq!(masterizza::kbit_dvd(Some(5400.0), 0), Some(6023));
    assert_eq!(masterizza::kbit_dvd(Some(5400.0), 2), Some(4500));
    assert_eq!(masterizza::kbit_dvd(Some(9.0 * 3600.0), 1), None);
    let largo = |l, a, asp: &str| {
        masterizza::largo(Some(&info::Traccia { larghezza: l, altezza: a, aspetto: asp.into(), ..Default::default() }))
    };
    assert!(largo(1920, 1080, ""));
    assert!(!largo(640, 480, ""));
    // un DVD anamorfico 720x576 che dice 16:9
    assert!(largo(720, 576, "16:9"));
    assert!(!largo(720, 576, "4:3"));
    let a = masterizza::argomenti_dvd("in", Path::new("o.mpg"), false, true, 5000, Some(2), false);
    assert_eq!(dopo(&a, "-target"), Some("pal-dvd"));
    assert_eq!(dopo(&a, "-aspect"), Some("16:9"));
    assert_eq!(dopo(&a, "-b:v"), Some("5000k"));
    assert!(dopo(&a, "-vf").unwrap().contains("scale=720:576"));
    assert!(dopo(&a, "-ac").is_none());
    let a = masterizza::argomenti_dvd("in", Path::new("o.mpg"), true, false, 5000, None, true);
    assert_eq!(dopo(&a, "-target"), Some("ntsc-dvd"));
    assert!(dopo(&a, "-vf").unwrap().starts_with("bwdif=mode=0,scale='trunc(iw*sar/2)*2':ih,setsar=1,scale=640:480"));
    assert_eq!(masterizza::etichetta("Il mio film: 2ª parte!", "DVD"), "IL_MIO_FILM_2_PARTE");
    assert_eq!(masterizza::etichetta("ééé", "DVD"), "DVD");
    assert_eq!(masterizza::etichetta(&"a".repeat(50), "DVD").len(), 32);
    let c = masterizza::comando_iso(Sistema::Mac, None, Path::new("d"), Path::new("x.iso"), "FILM").unwrap();
    assert_eq!(c[..2], ["hdiutil", "makehybrid"]);
    assert_eq!(dopo(&c, "-o"), Some("x.iso"));
    assert!(masterizza::comando_iso(Sistema::Linux, None, Path::new("d"), Path::new("x.iso"), "F").is_none());
    let c = masterizza::comando_iso(Sistema::Linux, Some(Path::new("xorriso")), Path::new("d"), Path::new("x.iso"), "F").unwrap();
    assert_eq!(dopo(&c, "-as"), Some("mkisofs"));
    assert!(c.contains(&"-dvd-video".to_string()));
}

fn prog() -> Programmi {
    Programmi { ffmpeg: PathBuf::from("ffmpeg"), ffprobe: Some(PathBuf::from("ffprobe")), ..Default::default() }
}

/// ffmpeg scrive l'ultimo argomento; tsMuxer crea BDMV (o l'ISO); dvdauthor VIDEO_TS al `-T`;
/// xorriso l'ISO.
fn strumenti_finti(p: &Prova) -> Arc<Mutex<Vec<Vec<String>>>> {
    let visti = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let v = visti.clone();
    let righe: RigheFinto = Arc::new(move |c| {
        v.lock().unwrap().push(c.to_vec());
        let ultimo = PathBuf::from(c.last().unwrap());
        match c[0].as_str() {
            "tsMuxeR" if ultimo.extension().is_some_and(|e| e == "iso") => std::fs::write(&ultimo, b"ISO").unwrap(),
            "tsMuxeR" => std::fs::create_dir_all(ultimo.join("BDMV")).unwrap(),
            "dvdauthor" if c.contains(&"-T".to_string()) => {
                std::fs::create_dir_all(PathBuf::from(&c[2]).join("VIDEO_TS")).unwrap()
            }
            "dvdauthor" => {}
            "xorriso" => std::fs::write(&c[c.len() - 2], b"ISO").unwrap(),
            _ => std::fs::write(&ultimo, b"VIDEO").unwrap(),
        }
        let r = if c[0] == "tsMuxeR" { vec!["50.0% complete".to_string()] } else { vec![] };
        Ok((r, Uscita { codice: Some(0), ..Default::default() }))
    });
    p.innesta("processo.righe", righe);
    let probe: EseguiFinto = Arc::new(|_, _| Ok(Uscita { codice: Some(0), out: PROBE.into(), err: String::new() }));
    p.innesta("processo.esegui", probe);
    visti
}

#[test]
fn dal_file_al_blu_ray() {
    let p = Prova::nuova();
    let visti = strumenti_finti(&p);
    let film = p.file("Il film.mkv", "F");
    let o = Opzioni { formato: Formato::BluRay, ..Default::default() };
    // senza tsMuxer: si dice subito, prima di codificare
    let e = converti(&prog(), &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("tsMuxer"), "{e}");
    assert!(visti.lock().unwrap().is_empty());
    let pr = Programmi { tsmuxer: Some(PathBuf::from("tsMuxeR")), ..prog() };
    let parti = Arc::new(Mutex::new(Vec::new()));
    let pp = parti.clone();
    let u = converti(&pr, &film, None, &o, &Ferma::nuovo(), &move |x| pp.lock().unwrap().push(x)).unwrap();
    assert_eq!(u, p.d.join("Il film"));
    assert!(u.join("BDMV").is_dir());
    assert!(parti.lock().unwrap().iter().any(|x| (x - 0.925).abs() < 1e-9), "{:?}", parti.lock().unwrap());
    {
        let v = visti.lock().unwrap();
        assert_eq!(dopo(&v[0], "-c:a"), Some("ac3"));
        assert_eq!(v[1][0], "tsMuxeR");
    }
    // la seconda volta un nome libero; ISO col nome del volume
    let u = converti(&pr, &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap();
    assert_ne!(u, p.d.join("Il film"));
    let iso = converti(&pr, &film, None, &Opzioni { formato: Formato::BluRayIso, ..o }, &Ferma::nuovo(), &|_| {}).unwrap();
    assert_eq!(iso, p.d.join("Il film.iso"));
    let meta = visti.lock().unwrap().last().unwrap()[1].clone();
    assert!(!Path::new(&meta).exists(), "la cartella provvisoria resta");
    // niente cartelle provvisorie lasciate in giro
    assert!(p.nomi(None).iter().all(|n| !n.starts_with(".orgtmp_")), "{:?}", p.nomi(None));
}

#[test]
fn dal_file_al_dvd() {
    let p = Prova::nuova();
    let visti = strumenti_finti(&p);
    let film = p.file("Film.mp4", "F");
    let o = Opzioni { formato: Formato::Dvd, ntsc: true, ..Default::default() };
    p.sistema(Sistema::Windows);
    let e = converti(&prog(), &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("Windows"), "{e}");
    p.sistema(Sistema::Linux);
    let pr = Programmi { dvdauthor: Some(PathBuf::from("dvdauthor")), ..prog() };
    let u = converti(&pr, &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap();
    assert!(u.join("VIDEO_TS").is_dir());
    {
        let v = visti.lock().unwrap();
        assert_eq!(dopo(&v[0], "-target"), Some("ntsc-dvd"));
        // 1920x800 e' largo: 16:9; 7.1 diventa 5.1
        assert_eq!(dopo(&v[0], "-aspect"), Some("16:9"));
        assert_eq!(dopo(&v[0], "-ac"), Some("6"));
        assert_eq!(v[1][0], "dvdauthor");
        assert!(v[1].contains(&"-t".to_string()) && v[2].contains(&"-T".to_string()));
    }
    // ISO su Linux: serve xorriso, chiesto prima di codificare
    let oi = Opzioni { formato: Formato::DvdIso, ..o };
    let n = visti.lock().unwrap().len();
    let e = converti(&pr, &film, None, &oi, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("xorriso"), "{e}");
    assert_eq!(visti.lock().unwrap().len(), n);
    let pr = Programmi { xorriso: Some(PathBuf::from("xorriso")), ..pr };
    let iso = converti(&pr, &film, None, &oi, &Ferma::nuovo(), &|_| {}).unwrap();
    assert_eq!(iso, p.d.join("Film.iso"));
    assert!(p.nomi(None).iter().all(|n| !n.starts_with(".orgtmp_")), "{:?}", p.nomi(None));
}

#[test]
fn errore_dello_strumento_e_pulizia() {
    let p = Prova::nuova();
    let righe: RigheFinto = Arc::new(|c| {
        if c[0] == "tsMuxeR" {
            return Ok((vec![], Uscita { codice: Some(1), err: "Error: bad stream\n".into(), ..Default::default() }));
        }
        std::fs::write(c.last().unwrap(), b"V").unwrap();
        Ok((vec![], Uscita { codice: Some(0), ..Default::default() }))
    });
    p.innesta("processo.righe", righe);
    let probe: EseguiFinto = Arc::new(|_, _| Ok(Uscita { codice: Some(0), out: PROBE.into(), err: String::new() }));
    p.innesta("processo.esegui", probe);
    let film = p.file("f.mkv", "F");
    let pr = Programmi { tsmuxer: Some(PathBuf::from("tsMuxeR")), ..prog() };
    let e = converti(&pr, &film, None, &Opzioni { formato: Formato::BluRay, ..Default::default() }, &Ferma::nuovo(), &|_| {})
        .unwrap_err();
    assert_eq!(e, "tsMuxeR: Error: bad stream");
    assert_eq!(p.nomi(None), ["f.mkv"]);
}

#[test]
fn strumenti_scaricati() {
    let p = Prova::nuova();
    // dallo zip solo il file giusto, in qualunque cartella
    let mut buf = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let op = zip::write::SimpleFileOptions::default();
        z.start_file("cartella/tsMuxeR.exe", op).unwrap();
        std::io::Write::write_all(&mut z, b"EXE").unwrap();
        z.finish().unwrap();
    }
    assert_eq!(strumento::dallo_zip(&buf, "tsMuxeR.exe").unwrap(), b"EXE");
    assert!(strumento::dallo_zip(&buf, "altro.exe").is_err());
    assert!(strumento::dallo_zip(b"non zip", "x").is_err());
    // impronta sbagliata: niente installato
    p.innesta("ffmpeg.arch", "x86_64");
    p.sistema(Sistema::Windows);
    let finto: crate::rete::ScaricaFinto = Arc::new(|_| Ok(b"falso".to_vec()));
    p.innesta("rete.scarica", finto);
    let s = strumento::TSMUXER;
    assert!(s.pronto().is_some());
    assert_eq!(s.installa(&Ferma::nuovo(), &|_, _| {}).unwrap_err(), t("il file scaricato non corrisponde all'impronta: non installato"));
    assert!(matches!(s.stato(), strumento::Stato::Mancante | strumento::Stato::Sistema(_)));
    // quello che non ha messo Master Organizer non si toglie
    assert!(s.togli().is_err());
    // dvdauthor non ha un file pronto: su Windows non si installa
    assert!(!strumento::DVDAUTHOR.installabile());
    p.sistema(Sistema::Mac);
    p.innesta("ffmpeg.arch", "aarch64");
    assert!(strumento::TSMUXER.pronto().is_some());
    p.innesta("ffmpeg.arch", "x86_64");
    assert!(strumento::TSMUXER.pronto().is_none());
}

/// Prova a mano coi programmi veri: `ORG_FFMPEG=... ORG_TSMUXER=... ORG_VIDEO=... cargo test -- --ignored dal_vero_dischi`.
#[test]
#[ignore = "programmi veri"]
fn dal_vero_dischi() {
    let ff = PathBuf::from(crate::ambiente::variabile("ORG_FFMPEG").unwrap());
    let probe = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let video = PathBuf::from(crate::ambiente::variabile("ORG_VIDEO").unwrap());
    let arrivo = video.parent().unwrap().join("fuori_dischi");
    let pr = Programmi {
        ffmpeg: ff.clone(),
        ffprobe: Some(probe.clone()),
        tsmuxer: crate::ambiente::variabile("ORG_TSMUXER").map(PathBuf::from),
        ..Default::default()
    };
    for f in [Formato::BluRay, Formato::BluRayIso] {
        let o = Opzioni { formato: f, qualita: 2, ..Default::default() };
        let r = converti(&pr, &video, Some(&arrivo), &o, &Ferma::nuovo(), &|_| {});
        println!("{f:?} -> {r:?}");
        let r = r.unwrap();
        if f == Formato::BluRay {
            let st = r.join("BDMV").join("STREAM");
            let m2ts = std::fs::read_dir(&st).unwrap().flatten().next().unwrap().path();
            let i = info::leggi_file(&probe, &m2ts.display().to_string()).unwrap();
            println!("{}", info::rapporto(&i));
            // e di nuovo indietro: dal Blu-ray al file
            let back = converti(&pr, &m2ts, Some(&arrivo), &Opzioni::default(), &Ferma::nuovo(), &|_| {});
            println!("BD -> mp4 {back:?}");
        }
    }
    // un titolo DVD in due VOB (MPEG-2 PAL vero tagliato in due)
    let ts = arrivo.join("DVDPROVA").join("VIDEO_TS");
    std::fs::create_dir_all(&ts).unwrap();
    let vob = arrivo.join("t.vob");
    let u = processo::esegui_con(
        &[ff.display().to_string(), "-y".into(), "-v".into(), "error".into(), "-i".into(), video.display().to_string(), "-t".into(), "20".into(),
          "-target".into(), "pal-dvd".into(), vob.display().to_string()],
        &processo::Opzioni::default(),
    ).unwrap();
    assert!(u.riuscito(), "{}", u.err);
    let dati = std::fs::read(&vob).unwrap();
    let meta = dati.len() / 2048 / 2 * 2048;
    std::fs::write(ts.join("VTS_01_1.VOB"), &dati[..meta]).unwrap();
    std::fs::write(ts.join("VTS_01_2.VOB"), &dati[meta..]).unwrap();
    let titolo = ts.join("VTS_01_1.VOB");
    let r = converti(&pr, &titolo, None, &Opzioni { formato: Formato::MkvH264, qualita: 2, ..Default::default() }, &Ferma::nuovo(), &|_| {});
    println!("DVD -> mkv {r:?}");
    let r = r.unwrap();
    let i = info::leggi_file(&probe, &r.display().to_string()).unwrap();
    println!("durata {:?}", i.durata);
    let atteso = durata(&probe, &video).unwrap().min(20.0);
    assert!((i.durata.unwrap() - atteso).abs() < 1.0, "{atteso}");
}

#[test]
fn cd_audio_importa_prepara_masterizza() {
    use super::cd;
    assert!(cd::unita_valida(Sistema::Windows, "D:"));
    assert!(cd::unita_valida(Sistema::Windows, " e: "));
    assert!(!cd::unita_valida(Sistema::Windows, "D:\\"));
    assert!(!cd::unita_valida(Sistema::Windows, "-o"));
    assert!(cd::unita_valida(Sistema::Linux, "/dev/sr0"));
    assert!(!cd::unita_valida(Sistema::Linux, "/dev/../etc/passwd"));
    assert!(!cd::unita_valida(Sistema::Linux, "/dev/sr0 ; rm"));
    assert!(cd::unita_valida(Sistema::Linux, "/dev/cdrom"));
    assert!(!cd::unita_valida(Sistema::Linux, "/dev/sda"));
    assert!(!cd::unita_valida(Sistema::Linux, "/dev/nvme0n1"));
    assert!(!cd::unita_valida(Sistema::Linux, "--help"));
    let c = cd::comando_importa(Path::new("cyanrip"), "D:", Formato::Flac, false);
    assert_eq!(dopo(&c, "-d"), Some("D:"));
    assert_eq!(dopo(&c, "-o"), Some("flac"));
    assert!(c.contains(&"-N".to_string()) && c.contains(&"-A".to_string()) && c.contains(&"-U".to_string()));
    let c = cd::comando_importa(Path::new("cyanrip"), "D:", Formato::Mp3, true);
    assert!(!c.contains(&"-N".to_string()));
    assert_eq!(dopo(&c, "-o"), Some("mp3"));
    assert_eq!(cd::percento("Ripping track 3 - 45.5%"), Some(0.455));
    assert_eq!(cd::percento("niente"), None);
    assert_eq!(cd::percento("999%"), None);
    let cue = cd::foglio_cue(&["01 - a.wav".into(), "02 - b\"c.wav".into()]);
    assert!(cue.contains("FILE \"01 - a.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00"));
    assert!(cue.contains("TRACK 02") && cue.contains("b'c.wav"));
    assert_eq!(cd::nome_traccia(3, Path::new("x/Can?zone: uno.mp3")), "03 - Can_zone_ uno.wav");

    let p = Prova::nuova();
    // importa: lettore sbagliato rifiutato prima di lanciare cyanrip
    p.sistema(Sistema::Windows);
    let e = cd::importa(Path::new("cyanrip"), r"C:\Windows", &p.d, Formato::Flac, false, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains(r"C:\Windows"), "{e}");
    let visti = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let v = visti.clone();
    let righe: RigheFinto = Arc::new(move |c| {
        v.lock().unwrap().push(c.to_vec());
        if c[0] == "ffmpeg" {
            std::fs::write(c.last().unwrap(), b"WAV").unwrap();
        }
        if c.contains(&"E:".to_string()) {
            // il messaggio vero di cyanrip col lettore vuoto
            let err = "++ WARN: Error: win32_ioctl.c (read_toc_win32ioctl)\nInvalid number of tracks: 255!\n";
            return Ok((vec![], Uscita { codice: Some(1), err: err.into(), ..Default::default() }));
        }
        Ok((vec!["50.0%".into()], Uscita { codice: Some(0), ..Default::default() }))
    });
    p.innesta("processo.righe", righe);
    cd::importa(Path::new("cyanrip"), "D:", &p.d.join("cd"), Formato::Flac, false, &Ferma::nuovo(), &|_| {}).unwrap();
    assert_eq!(visti.lock().unwrap()[0][0], "cyanrip");
    let e = cd::importa(Path::new("cyanrip"), "E:", &p.d.join("cd"), Formato::Flac, false, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert_eq!(e, tf("Nessun CD audio leggibile nel lettore {0}.", &[&"E:"]));

    // prepara: durata totale oltre 80 minuti rifiutata
    let lunga: EseguiFinto = Arc::new(|_, _| Ok(Uscita { codice: Some(0), out: "3000.0\n".into(), err: String::new() }));
    p.innesta("processo.esegui", lunga);
    let a = p.file("a.mp3", "A");
    let b = p.file("b.flac", "B");
    let e = cd::prepara(Path::new("ffmpeg"), Some(Path::new("ffprobe")), &[a.clone(), b.clone()], &p.d, &Ferma::nuovo(), &|_| {})
        .unwrap_err();
    assert!(e.contains("100"), "{e}");
    let corta: EseguiFinto = Arc::new(|_, _| Ok(Uscita { codice: Some(0), out: "200.0\n".into(), err: String::new() }));
    p.innesta("processo.esegui", corta);
    let dir = cd::prepara(Path::new("ffmpeg"), Some(Path::new("ffprobe")), &[b, a], &p.d, &Ferma::nuovo(), &|_| {}).unwrap();
    assert_eq!(p.nomi(Some(&dir)), ["01 - b.wav", "02 - a.wav", "CD.cue"]);
    let ultimo = visti.lock().unwrap().last().unwrap().clone();
    assert_eq!(dopo(&ultimo, "-ar"), Some("44100"));
    assert_eq!(dopo(&ultimo, "-c:a"), Some("pcm_s16le"));

    // masterizza
    assert_eq!(cd::comando_iso(Sistema::Windows, Path::new("x.iso"), "E:", None).unwrap(), ["isoburn.exe", "/Q", "E:", "x.iso"]);
    assert_eq!(cd::comando_iso(Sistema::Mac, Path::new("x.iso"), "", None).unwrap()[..2], ["hdiutil", "burn"]);
    assert!(cd::comando_iso(Sistema::Linux, Path::new("x.iso"), "/dev/sr0", None).is_none());
    assert!(cd::comando_audio(Sistema::Windows, &dir, "D:", None).is_none());
    let w = cd::comando_audio(Sistema::Linux, &dir, "/dev/sr0", Some(Path::new("wodim"))).unwrap();
    assert!(w.contains(&"-audio".to_string()) && w.contains(&"dev=/dev/sr0".to_string()));
    assert_eq!(w.iter().filter(|x| x.ends_with(".wav")).count(), 2);
    assert!(w.iter().position(|x| x.ends_with("01 - b.wav")) < w.iter().position(|x| x.ends_with("02 - a.wav")));
    let e = cd::masterizza(&dir, "D:", None, None, &Ferma::nuovo()).unwrap_err();
    assert!(e.contains("CD.cue"), "{e}");
}

/// Prova a mano: `ORG_FFMPEG=... ORG_DIR=<cartella con audio> cargo test -- --ignored dal_vero_cd`.
#[test]
#[ignore = "programmi veri"]
fn dal_vero_cd() {
    let ff = PathBuf::from(crate::ambiente::variabile("ORG_FFMPEG").unwrap());
    let probe = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let dir = PathBuf::from(crate::ambiente::variabile("ORG_DIR").unwrap());
    let lista = elenca_audio(&dir, false);
    let dur: f64 = lista.iter().filter_map(|f| durata(&probe, f)).sum();
    println!("{} file, {dur:.0} s", lista.len());
    let r = cd::prepara(&ff, Some(&probe), &lista, &dir.join("fuori_cd"), &Ferma::nuovo(), &|_| {});
    println!("{r:?}");
    let c = r.unwrap();
    println!("{}", std::fs::read_to_string(c.join("CD.cue")).unwrap());
    for w in std::fs::read_dir(&c).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "wav")) {
        let i = info::leggi_file(&probe, &w.path().display().to_string()).unwrap();
        let a = i.audio().next().unwrap();
        println!("{:?} {:?} {:?} {:?}", w.file_name(), a.codec, a.frequenza, a.canali);
        assert_eq!((a.codec.as_str(), a.frequenza, a.canali), ("pcm_s16le", Some(44100), Some(2)));
    }
}

#[test]
fn videocamera_hdr_e_senza_ffprobe() {
    let p = Prova::nuova();
    // le clip corte della videocamera restano (non sono menu)
    let clip = p.file("Cam/PRIVATE/AVCHD/BDMV/STREAM/00000.MTS", "corta");
    assert_eq!(file_di(vec![clip.clone()]), [clip]);
    // HDR rifiutato prima di codificare; senza ffprobe niente disco
    let hdr = PROBE.replace("\"pix_fmt\":\"yuv420p\"", "\"pix_fmt\":\"yuv420p10le\",\"color_transfer\":\"smpte2084\"");
    let probe: EseguiFinto = Arc::new(move |_, _| Ok(Uscita { codice: Some(0), out: hdr.clone(), err: String::new() }));
    p.innesta("processo.esegui", probe);
    let righe: RigheFinto = Arc::new(|_| panic!("non deve codificare"));
    p.innesta("processo.righe", righe);
    let film = p.file("f.mkv", "F");
    let pr = Programmi { tsmuxer: Some(PathBuf::from("tsMuxeR")), ..prog() };
    let o = Opzioni { formato: Formato::BluRay, ..Default::default() };
    let e = converti(&pr, &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("HDR"), "{e}");
    let e = converti(&Programmi { ffprobe: None, ..pr }, &film, None, &o, &Ferma::nuovo(), &|_| {}).unwrap_err();
    assert!(e.contains("ffprobe"), "{e}");
    assert_eq!(p.nomi(None), ["f.mkv"]);
}

/// Dal vero: i titoli di un Blu-ray sul disco. `ORGANIZER_PROVA_BDMV` = la cartella `BDMV`.
#[test]
#[ignore = "serve un Blu-ray vero: ORGANIZER_PROVA_BDMV=<cartella BDMV>"]
fn dal_vero_titoli_blu_ray() {
    let Some(bdmv) = crate::ambiente::variabile("ORGANIZER_PROVA_BDMV") else { return };
    let titoli = disco::titoli(Path::new(&bdmv));
    assert!(!titoli.is_empty());
    let film = disco::principale(&titoli).unwrap();
    for t in &titoli {
        let nomi: Vec<String> = t.flussi.iter().map(|f| crate::base::nome(f)).collect();
        println!(
            "{} {:>8.1} s {:>7.2} GB {}{}",
            crate::base::nome(&t.playlist),
            t.secondi,
            disco::peso(&t.playlist) as f64 / 1e9,
            nomi.join("+"),
            if t == film { "  <- film" } else { "" }
        );
    }
    println!("ingresso: {}", disco::ingresso(&film.playlist));
    println!("capitoli {}: {:?}", film.capitoli.len(), film.capitoli.iter().map(|c| c.round() as u64).collect::<Vec<_>>());
    println!("lingue: {:?}", film.lingue.iter().map(|(p, l)| format!("{p:#x}={l}")).collect::<Vec<_>>());
}

/// Una playlist finta: per ogni pezzo (numero del flusso, secondi).
fn mpls(pezzi: &[(&str, u32)]) -> Vec<u8> {
    mpls_con(pezzi, &[])
}

/// Come [`mpls`], coi segni dei capitoli: (pezzo, secondi dall'inizio del pezzo).
fn mpls_con(pezzi: &[(&str, u32)], segni: &[(u16, u32)]) -> Vec<u8> {
    let mut b = b"MPLS0200".to_vec();
    b.extend_from_slice(&40u32.to_be_bytes()); // dove comincia l'elenco
    b.extend_from_slice(&[0u8; 28]);
    b.extend_from_slice(&[0u8; 6]); // lunghezza e riservati dell'elenco
    b.extend_from_slice(&(pezzi.len() as u16).to_be_bytes());
    b.extend_from_slice(&0u16.to_be_bytes());
    for (id, secondi) in pezzi {
        b.extend_from_slice(&20u16.to_be_bytes());
        b.extend_from_slice(id.as_bytes());
        b.extend_from_slice(b"M2TS");
        b.extend_from_slice(&[0, 1, 0]);
        b.extend_from_slice(&1000u32.to_be_bytes());
        b.extend_from_slice(&(1000 + secondi * 45000).to_be_bytes());
    }
    let dove = (b.len() as u32).to_be_bytes();
    b[12..16].copy_from_slice(&dove);
    b.extend_from_slice(&[0u8; 4]);
    b.extend_from_slice(&(segni.len() as u16).to_be_bytes());
    for (pezzo, secondi) in segni {
        b.extend_from_slice(&[0, 1]);
        b.extend_from_slice(&pezzo.to_be_bytes());
        b.extend_from_slice(&(1000 + secondi * 45000).to_be_bytes());
        b.extend_from_slice(&[0xff, 0xff, 0, 0, 0, 0]);
    }
    b
}

/// Un Blu-ray finto: film in due flussi, un extra, un menu corto, un menu che gira in tondo,
/// un doppione del film, una playlist con un flusso che manca, una rovinata.
fn blu_ray(p: &Prova) -> PathBuf {
    let bdmv = p.d.join("Film").join("BDMV");
    for n in ["00001", "00002", "00003", "00004"] {
        p.file(&format!("Film/BDMV/STREAM/{n}.m2ts"), &"x".repeat(n.parse::<usize>().unwrap() * 10));
    }
    for (nome, dati) in [
        ("00000.mpls", mpls(&[("00004", 5)])),
        ("00001.mpls", mpls(&[("00003", 300)])),
        ("00002.mpls", mpls(&[("00004", 30), ("00004", 30), ("00004", 30)])),
        ("00100.mpls", mpls_con(&[("00001", 3000), ("00002", 2500)], &[(0, 0), (0, 1500), (1, 0), (1, 1000), (1, 2499)])),
        ("00101.mpls", mpls(&[("00001", 3000), ("00002", 2500)])),
        ("00200.mpls", mpls(&[("00009", 4000)])),
        ("00300.mpls", b"MPLS0200\xff\xff\xff\xff".to_vec()),
        ("00301.mpls", mpls(&[("00001", 3000)])[..50].to_vec()),
    ] {
        p.file_byte(&format!("Film/BDMV/PLAYLIST/{nome}"), &dati);
    }
    bdmv
}

#[test]
fn blu_ray_per_titoli_come_handbrake() {
    let p = Prova::nuova();
    let bdmv = blu_ray(&p);
    let (pl, st) = (bdmv.join("PLAYLIST"), bdmv.join("STREAM"));
    let titoli = disco::titoli(&bdmv);
    let nomi: Vec<String> = titoli.iter().map(|t| crate::base::nome(&t.playlist)).collect();
    assert_eq!(nomi, ["00001.mpls", "00100.mpls"]);
    let film = disco::principale(&titoli).unwrap();
    assert_eq!(film.playlist, pl.join("00100.mpls"));
    assert_eq!(film.flussi, [st.join("00001.m2ts"), st.join("00002.m2ts")]);
    assert!((film.secondi - 5500.0).abs() < 0.01);
    // i capitoli contano dall'inizio del titolo (il secondo flusso comincia a 3000 s); quello
    // attaccato alla fine non conta
    assert_eq!(film.capitoli, [0.0, 1500.0, 3000.0, 4000.0]);
    let meta = disco::metadati_capitoli(film);
    assert!(meta.starts_with(";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500000\ntitle=01\n"), "{meta}");
    assert!(meta.ends_with("START=4000000\nEND=5500000\ntitle=04\n"), "{meta}");
    // nella lista: i titoli al posto dei flussi, il film per primo; gli altri file restano
    let mut lista = elenca(&p.d, true);
    lista.push(p.d.join("altro.mp4"));
    assert_eq!(file_di(lista.clone()), [pl.join("00100.mpls"), pl.join("00001.mpls"), p.d.join("altro.mp4")]);
    let voci = disco::raggruppa(lista.clone(), &Ferma::nuovo());
    assert_eq!(voci.iter().map(|v| (v.byte, v.extra)).collect::<Vec<_>>(), [(30, false), (30, true), (0, false)]);
    // un flusso grosso che nessun titolo usa non sparisce: piu' grosso del film, parte spuntato
    grande(&st.join("00007.m2ts"));
    lista.push(st.join("00007.m2ts"));
    let voci = disco::raggruppa(lista, &Ferma::nuovo());
    assert!(voci.iter().any(|v| v.file == st.join("00007.m2ts") && !v.extra));
    // stessi flussi: resta la playlist piu' lunga (non il primo tratto per nome)
    p.file_byte("Film/BDMV/PLAYLIST/00002.mpls", &mpls(&[("00003", 900)]));
    let titoli = disco::titoli(&bdmv);
    assert_eq!(titoli.iter().find(|t| t.flussi == [st.join("00003.m2ts")]).unwrap().secondi, 900.0);
    // la durata di piu' flussi uniti viene dalla playlist
    assert_eq!(disco::durata_unita(&pl.join("00100.mpls")), Some(5500.0));
    assert_eq!(disco::durata_unita(&pl.join("00001.mpls")), None);
    // il film: due flussi letti di fila; l'extra: il suo flusso
    assert_eq!(
        disco::ingresso(&pl.join("00100.mpls")),
        format!("concat:{}|{}", st.join("00001.m2ts").display(), st.join("00002.m2ts").display())
    );
    assert_eq!(disco::ingresso(&pl.join("00001.mpls")), st.join("00003.m2ts").display().to_string());
    assert_eq!(disco::peso(&pl.join("00100.mpls")), 30);
    assert_eq!(disco::nome_uscita(&pl.join("00100.mpls")), "Film - 00100");
    assert_eq!(disco::cartella_arrivo(&pl.join("00100.mpls")), p.d);
    assert!(disco::da_disco(&pl.join("00100.mpls")));
    std::fs::create_dir_all(p.d.join("Film").join("AACS")).unwrap();
    assert!(disco::protetto(&pl.join("00100.mpls")));
}

#[test]
fn titolo_blu_ray_convertito_in_un_file_solo() {
    let p = Prova::nuova();
    let bdmv = blu_ray(&p);
    let visti = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let v = visti.clone();
    let righe: RigheFinto = Arc::new(move |c| {
        v.lock().unwrap().push(c.to_vec());
        std::fs::write(c.last().unwrap(), b"MP4").unwrap();
        Ok((vec![], Uscita { codice: Some(0), ..Default::default() }))
    });
    p.innesta("processo.righe", righe);
    // ffprobe finto: la durata, e l'elenco delle tracce quando si chiedono i numeri (PID)
    let probe: EseguiFinto = Arc::new(|c, _| {
        let out = if c.iter().any(|x| x == "stream=index,codec_name,codec_type,id,channels:stream_tags=language,title") {
            "index=0|codec_name=h264|codec_type=video|id=0x1011\nindex=1|codec_name=truehd|codec_type=audio|id=0x1100|channels=8\nindex=2|codec_name=ac3|codec_type=audio|id=0x1100|channels=6\nindex=3|codec_name=pcm_bluray|codec_type=audio|id=0x1101|channels=2\nindex=4|codec_name=hdmv_pgs_subtitle|codec_type=subtitle|id=0x1200\n\nindex=0|codec_name=h264|codec_type=video|id=0x1011\nindex=1|codec_name=truehd|codec_type=audio|id=0x1100|channels=8\n"
        } else {
            "60.0\n"
        };
        Ok(Uscita { codice: Some(0), out: out.into(), err: String::new() })
    });
    p.innesta("processo.esegui", probe);
    let film = bdmv.join("PLAYLIST").join("00100.mpls");
    // le lingue: per numero di traccia, nell'ordine in cui ffmpeg vede le tracce
    let lingue = [(0x1100, "eng".to_string()), (0x1101, "ita".to_string()), (0x1200, "fra".to_string())];
    use super::tracce::{Contenitore, Regole, argomenti as tracce, flussi};
    let elenco = flussi(Path::new("ffprobe"), Path::new("x.m2ts"), &lingue);
    let regole = Regole { arrivo: Contenitore::Mp4, nomi: true, preferite: &["ita"], originale: false, filtro_sulla_prima: false, copia_tutto: false };
    let tutte = tracce(&elenco, &Scelta::default(), &regole);
    assert_eq!((&tutte.audio, &tutte.sottotitoli), (&None, &None));
    assert_eq!(
        tutte.argomenti,
        [
            "-metadata:s:a:0", "language=eng", "-metadata:s:a:0", "title=ENG 7.1",
            "-metadata:s:a:1", "language=eng", "-metadata:s:a:1", "title=ENG 5.1",
            "-metadata:s:a:2", "language=ita", "-metadata:s:a:2", "title=ITA 2.0",
            "-metadata:s:s:0", "language=fra", "-metadata:s:s:0", "title=FRA",
            // l'italiano parte da solo
            "-disposition:a", "0", "-disposition:a:2", "default",
        ]
    );
    // senza ricodificare: l'LPCM del disco diventa FLAC, il resto resta com'e'
    let copia = tracce(&elenco, &Scelta::default(), &Regole { arrivo: Contenitore::Mkv, copia_tutto: true, ..regole });
    assert_eq!(dopo(&copia.argomenti, "-c:a:2"), Some("flac"));
    assert!(!copia.argomenti.iter().any(|x| x == "-c:a:0" || x == "-c:a:1"));
    // audio originale in MP4: l'AC3 si copia, TrueHD e LPCM si ricodificano; col volume la prima no
    let orig = tracce(&elenco, &Scelta::default(), &Regole { originale: true, ..regole });
    assert_eq!(dopo(&orig.argomenti, "-c:a:1"), Some("copy"));
    assert!(!orig.argomenti.iter().any(|x| x == "-c:a:0" || x == "-c:a:2"));
    let filtrata = tracce(&elenco, &Scelta::default(), &Regole { originale: true, arrivo: Contenitore::Mkv, filtro_sulla_prima: true, ..regole });
    assert!(!filtrata.argomenti.iter().any(|x| x == "-c:a:0"));
    assert_eq!(dopo(&filtrata.argomenti, "-c:a:1"), Some("copy"));
    // scelta di chi converte: solo ITA e la seconda inglese, parte l'inglese, niente sottotitoli
    let scelta = Scelta { audio: Some(vec![1, 2]), sottotitoli: Some(vec![]), predefinita: Some(1), nome: None };
    let scelte = tracce(&elenco, &scelta, &regole);
    assert_eq!((scelte.audio, scelte.sottotitoli), (Some(vec![1, 2]), Some(vec![])));
    assert_eq!(dopo(&scelte.argomenti, "-metadata:s:a:0"), Some("language=eng"));
    assert_eq!(dopo(&scelte.argomenti, "-disposition:a:0"), Some("default"));
    let r = converti_tutti(&prog(), std::slice::from_ref(&film), None, &Opzioni::default(), true, &Ferma::nuovo(), &|_, _| {});
    assert!(r.errori.is_empty(), "{:?}", r.errori);
    assert_eq!(r.fatti[0].1, p.d.join("Film - 00100.mp4"));
    let ingresso = dopo(&visti.lock().unwrap()[0], "-i").unwrap().to_string();
    assert!(ingresso.starts_with("concat:") && ingresso.contains("00001.m2ts|") && ingresso.ends_with("00002.m2ts"), "{ingresso}");
    // i capitoli della playlist entrano come secondo ingresso; il file provvisorio poi sparisce
    let comando = visti.lock().unwrap()[0].clone();
    assert_eq!(dopo(&comando, "-map_chapters"), Some("1"));
    assert_eq!(dopo(&comando, "-f"), Some("ffmetadata"));
    assert!(!p.nomi(None).iter().any(|n| n.contains(".orgtmp_")), "{:?}", p.nomi(None));
    // il disco e' un insieme: niente al Cestino
    assert_eq!(r.cestinati, 0);
    assert!(film.exists() && bdmv.join("STREAM").join("00001.m2ts").exists());
}

/// Dal vero, scrivendo: converte in `ORGANIZER_PROVA_ARRIVO` (programmi veri, `ORG_FFMPEG`)
/// un extra del disco `ORGANIZER_PROVA_BDMV`; un disco finto fatto coi due extra piu' corti
/// uniti in un titolo solo con tre capitoli; il primo minuto del film con capitoli, tutte le
/// tracce e le lingue. Tutto senza ricodificare (MKV copia).
#[test]
#[ignore = "serve un Blu-ray vero: ORGANIZER_PROVA_BDMV, ORGANIZER_PROVA_ARRIVO, ORG_FFMPEG"]
fn dal_vero_blu_ray_convertito() {
    let v = crate::ambiente::variabile;
    let (Some(bdmv), Some(arrivo), Some(ff)) = (v("ORGANIZER_PROVA_BDMV"), v("ORGANIZER_PROVA_ARRIVO"), v("ORG_FFMPEG")) else { return };
    let (arrivo, ff) = (PathBuf::from(arrivo), PathBuf::from(ff));
    let probe = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let pr = Programmi { ffmpeg: ff.clone(), ffprobe: Some(probe.clone()), ..Default::default() };
    let o = Opzioni { formato: Formato::MkvCopia, ..Opzioni::default() };
    std::fs::create_dir_all(&arrivo).unwrap();
    let titoli = disco::titoli(Path::new(&bdmv));
    let film = disco::principale(&titoli).unwrap().clone();
    let mut extra: Vec<&disco::Titolo> = titoli.iter().filter(|t| t.secondi >= 100.0 && **t != film).collect();
    extra.sort_by(|a, b| a.secondi.total_cmp(&b.secondi));
    let (primo, secondo) = (extra[0], extra[1]);

    // 1) un extra vero
    let r = converti_tutti(&pr, std::slice::from_ref(&primo.playlist), Some(&arrivo), &o, false, &Ferma::nuovo(), &|_, _| {});
    println!("1) extra: {:?} errori {:?} durata {:?} (playlist {:.1})", r.fatti, r.errori, r.fatti.first().and_then(|f| durata(&probe, &f.1)), primo.secondi);

    // 2) disco finto: due flussi veri in un titolo solo
    let finto = arrivo.join("Disco finto").join("BDMV");
    std::fs::create_dir_all(finto.join("STREAM")).unwrap();
    std::fs::create_dir_all(finto.join("PLAYLIST")).unwrap();
    for (t, nome) in [(primo, "00001.m2ts"), (secondo, "00002.m2ts")] {
        std::fs::copy(&t.flussi[0], finto.join("STREAM").join(nome)).unwrap();
    }
    let (s1, s2) = (primo.secondi.floor() as u32, secondo.secondi.floor() as u32);
    let lista = mpls_con(&[("00001", s1), ("00002", s2)], &[(0, 0), (1, 0), (1, s2 / 2)]);
    std::fs::write(finto.join("PLAYLIST").join("00001.mpls"), lista).unwrap();
    let titolo = finto.join("PLAYLIST").join("00001.mpls");
    let r = converti_tutti(&pr, std::slice::from_ref(&titolo), Some(&arrivo), &o, false, &Ferma::nuovo(), &|_, _| {});
    println!("2) unito: {:?} errori {:?} durata {:?} (attesa {})", r.fatti, r.errori, r.fatti.first().and_then(|f| durata(&probe, &f.1)), s1 + s2);
    std::fs::remove_dir_all(arrivo.join("Disco finto")).unwrap();

    // 3) il primo minuto del film, con gli argomenti di Organizer
    let entrata = disco::ingresso(&film.playlist);
    let meta = arrivo.join("capitoli.txt");
    std::fs::write(&meta, disco::metadati_capitoli(&film)).unwrap();
    let x = Extra { capitoli: Some(meta.clone()), lingue: super::tracce::argomenti(
        &super::tracce::flussi(&probe, Path::new(&entrata), &film.lingue),
        &Scelta::default(),
        &super::tracce::Regole { arrivo: super::tracce::Contenitore::Mkv, nomi: true, preferite: &["ita"], originale: false, filtro_sulla_prima: false, copia_tutto: true },
    )
    .argomenti, ..Extra::default() };
    let uscita = arrivo.join("film - primo minuto.mkv");
    let mut a = argomenti_con(Path::new(&entrata), &uscita, &o, &x);
    let fine = a.len() - 1;
    a.splice(fine..fine, ["-t".to_string(), "60".to_string()]);
    let esito = std::process::Command::new(&ff).args(&a).output().unwrap();
    println!("3) film: {} {}", esito.status, String::from_utf8_lossy(&esito.stderr).lines().take(5).collect::<Vec<_>>().join(" | "));
    std::fs::remove_file(&meta).unwrap();
}

/// Dal vero, il giro intero della sezione: cerca nella cartella del disco `ORGANIZER_PROVA_DISCO`,
/// prende le sole voci spuntate (il film) e le converte in `ORGANIZER_PROVA_ARRIVO` come MKV
/// H.264 con la scheda video, qualita' alta.
#[test]
#[ignore = "serve un Blu-ray vero: ORGANIZER_PROVA_DISCO, ORGANIZER_PROVA_ARRIVO, ORG_FFMPEG"]
fn dal_vero_film_intero() {
    let v = crate::ambiente::variabile;
    let (Some(disco), Some(arrivo), Some(ff)) = (v("ORGANIZER_PROVA_DISCO"), v("ORGANIZER_PROVA_ARRIVO"), v("ORG_FFMPEG")) else { return };
    let ff = PathBuf::from(ff);
    let probe = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let pr = Programmi { ffmpeg: ff, ffprobe: Some(probe), ..Default::default() };
    let voci = disco::raggruppa(elenca(Path::new(&disco), true), &Ferma::nuovo());
    for voce in &voci {
        println!("{} {:>7.2} GB {}", if voce.extra { "[ ]" } else { "[x]" }, voce.byte as f64 / 1e9, crate::base::nome(&voce.file));
    }
    let scelti: Vec<PathBuf> = voci.into_iter().filter(|x| !x.extra).map(|x| x.file).collect();
    let o = Opzioni { formato: Formato::MkvH264, qualita: 0, scheda: true, ..Opzioni::default() };
    let r = converti_tutti(&pr, &scelti, Some(Path::new(&arrivo)), &o, false, &Ferma::nuovo(), &|_, _| {});
    println!("fatti {:?} errori {:?} scheda {:?} ripieghi {}", r.fatti, r.errori, r.scheda, r.ripieghi);
    assert!(r.errori.is_empty());
}

#[test]
fn errore_di_ffmpeg_senza_le_frasi_di_chiusura() {
    let err = "[aac] causa vera\n[out#0/matroska] Nothing was written into output file, because\nConversion failed!\n\n";
    assert_eq!(super::riga_errore(err), "[aac] causa vera");
    assert_eq!(super::riga_errore("Conversion failed!\n"), "Conversion failed!");
    let memoria = "Error encoding a frame: Cannot allocate memory\nTask finished with error code: -12\nTerminating thread with return code -12\n";
    assert_eq!(super::riga_errore(memoria), "Error encoding a frame: Cannot allocate memory");
    assert_eq!(super::riga_errore(""), "");
}

#[test]
fn episodi_di_una_serie() {
    use super::disco::episodi;
    // «riproduci tutto», quattro episodi, un extra corto, un titolo senza durata
    let durate = [Some(10000.0), Some(2500.0), Some(2460.0), Some(2600.0), Some(120.0), Some(2480.0), None];
    assert_eq!(episodi(&durate), [1, 2, 3, 5]);
    assert!(episodi(&[Some(6000.0), Some(2500.0)]).is_empty()); // un film con un extra
    assert!(episodi(&[]).is_empty());
}

/// Con ffmpeg vero: tracce scelte, lingua predefinita, audio com'e', HDR in SDR.
#[test]
#[ignore = "serve ORG_FFMPEG"]
fn dal_vero_tracce_audio_originale_e_hdr() {
    let Some(ff) = crate::ambiente::variabile("ORG_FFMPEG").map(PathBuf::from) else { return };
    let probe = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let p = Prova::nuova();
    let entrata = p.d.join("in.mkv");
    let gira = |args: &[&str]| {
        let mut c = vec![ff.display().to_string()];
        c.extend(args.iter().map(|a| a.to_string()));
        let u = crate::processo::esegui_con(&c, &Default::default()).unwrap();
        assert!(u.riuscito(), "{}", u.err);
    };
    let file = entrata.display().to_string();
    gira(&[
        "-v", "error", "-f", "lavfi", "-i", "testsrc=d=2:s=320x240", "-f", "lavfi", "-i", "sine=d=2", "-f", "lavfi", "-i", "sine=f=800:d=2",
        "-map", "0", "-map", "1", "-map", "2", "-c:v", "libx265", "-pix_fmt", "yuv420p10le",
        "-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc",
        "-c:a:0", "ac3", "-c:a:1", "dca", "-strict", "-2", "-ac:a", "2",
        "-metadata:s:a:0", "language=eng", "-metadata:s:a:1", "language=ita", &file,
    ]);
    let pr = Programmi { ffmpeg: ff.clone(), ffprobe: Some(probe.clone()), ..Default::default() };
    let o = Opzioni { formato: Formato::Mp4H264, audio_originale: true, sdr: true, ..Opzioni::default() };
    crate::lingua::imposta(Some("it"));
    let fatto = converti_con(&pr, &entrata, None, &o, None, &Scelta::default(), &Ferma::nuovo(), &|_| {}).unwrap().file;
    let i = info::leggi_file(&probe, &fatto.display().to_string()).unwrap();
    let audio: Vec<(String, String, bool)> = i.audio().map(|a| (a.codec.clone(), a.lingua.clone(), a.predefinita)).collect();
    // l'AC3 resta com'e', il DTS in MP4 si ricodifica; parte l'italiano
    assert_eq!(audio, [("ac3".into(), "eng".into(), false), ("aac".into(), "ita".into(), true)]);
    let v = i.video().unwrap();
    assert!(v.hdr.is_empty() && v.pixel == "yuv420p", "{v:?}");
    let solo = Scelta { audio: Some(vec![1]), nome: Some("Serie S01E01".into()), ..Scelta::default() };
    let o = Opzioni { formato: Formato::MkvH264, audio_originale: true, ..Opzioni::default() };
    let fatto = converti_con(&pr, &entrata, None, &o, None, &solo, &Ferma::nuovo(), &|_| {}).unwrap().file;
    assert_eq!(fatto, p.d.join("Serie S01E01.mkv"));
    let i = info::leggi_file(&probe, &fatto.display().to_string()).unwrap();
    assert_eq!(i.audio().map(|a| a.codec.clone()).collect::<Vec<_>>(), ["dts"]);
}
