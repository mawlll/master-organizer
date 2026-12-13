// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di `info_tecniche`: contenitori costruiti a mano, strumenti esterni finti.

use std::sync::Arc;

use super::*;
use crate::prova::Prova;

fn scatola(tipo: &[u8; 4], contenuto: &[u8]) -> Vec<u8> {
    let mut v = ((contenuto.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(tipo);
    v.extend_from_slice(contenuto);
    v
}

fn trak(gestore: &[u8; 4], lingua: &str, voce: Vec<u8>, w: u32, h: u32) -> Vec<u8> {
    let mut tkhd = vec![0u8; 84];
    tkhd[76..80].copy_from_slice(&(w << 16).to_be_bytes());
    tkhd[80..84].copy_from_slice(&(h << 16).to_be_bytes());
    let mut mdhd = vec![0u8; 24];
    let l: Vec<u16> = lingua.bytes().map(|c| u16::from(c - 0x60)).collect();
    mdhd[20..22].copy_from_slice(&((l[0] << 10) | (l[1] << 5) | l[2]).to_be_bytes());
    let mut hdlr = vec![0u8; 24];
    hdlr[8..12].copy_from_slice(gestore);
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(voce);
    let stbl = scatola(b"stbl", &scatola(b"stsd", &stsd));
    let minf = scatola(b"minf", &stbl);
    let mdia = scatola(b"mdia", &[scatola(b"mdhd", &mdhd), scatola(b"hdlr", &hdlr), minf].concat());
    scatola(b"trak", &[scatola(b"tkhd", &tkhd), mdia].concat())
}

fn mp4_finto() -> Vec<u8> {
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&3_930_000u32.to_be_bytes()); // 65 minuti e mezzo
    let mut audio = vec![0u8; 28];
    audio[16..18].copy_from_slice(&2u16.to_be_bytes());
    let moov = [
        scatola(b"mvhd", &mvhd),
        trak(b"vide", "und", scatola(b"avc1", &[0u8; 78]), 1920, 1080),
        trak(b"soun", "ita", scatola(b"mp4a", &audio), 0, 0),
        trak(b"sbtl", "eng", scatola(b"tx3g", &[0u8; 8]), 0, 0),
    ]
    .concat();
    [scatola(b"ftyp", b"isom\0\0\0\0isom"), scatola(b"mdat", &[7u8; 64]), scatola(b"moov", &moov)].concat()
}

/// Un elemento EBML con la lunghezza sempre su 8 byte.
fn el(id: &[u8], contenuto: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.push(0x01);
    v.extend_from_slice(&(contenuto.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(contenuto);
    v
}

fn mkv_finto() -> Vec<u8> {
    let info = el(
        &[0x15, 0x49, 0xA9, 0x66],
        &[el(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]), el(&[0x44, 0x89], &5_400_000f64.to_be_bytes())].concat(),
    );
    let video = el(
        &[0xAE],
        &[
            el(&[0x83], &[1]),
            el(&[0x86], b"V_MPEGH/ISO/HEVC"),
            el(&[0xE0], &[el(&[0xB0], &[0x0F, 0x00]), el(&[0xBA], &[0x08, 0x70])].concat()),
        ]
        .concat(),
    );
    let audio = el(
        &[0xAE],
        &[el(&[0x83], &[2]), el(&[0x86], b"A_EAC3"), el(&[0x22, 0xB5, 0x9C], b"ita"), el(&[0xE1], &el(&[0x9F], &[6]))]
            .concat(),
    );
    let audio2 = el(&[0xAE], &[el(&[0x83], &[2]), el(&[0x86], b"A_AAC/MPEG4/LC")].concat()); // lingua predefinita: eng
    let sub =
        el(&[0xAE], &[el(&[0x83], &[17]), el(&[0x86], b"S_TEXT/UTF8"), el(&[0x22, 0xB5, 0x9D], b"fr-CA")].concat());
    let tracce = el(&[0x16, 0x54, 0xAE, 0x6B], &[video, audio, audio2, sub].concat());
    let cluster = el(&[0x1F, 0x43, 0xB6, 0x75], &[0u8; 32]);
    // segmento di lunghezza sconosciuta, come lo scrivono i registratori
    let mut segmento = vec![0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    segmento.extend([el(&[0x11, 0x4D, 0x9B, 0x74], &[0u8; 10]), info, tracce, cluster].concat());
    [el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska")), segmento].concat()
}

#[test]
fn test_mp4_letto_in_rust() {
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    let f = p.file_byte("film.mp4", &mp4_finto());
    let d = info_tecniche(&f).unwrap();
    assert_eq!(
        d,
        Tecniche {
            durata: "1h 05m".into(),
            risoluzione: "1920x1080".into(),
            video: "AVC".into(),
            audio: "it AAC 2ch".into(),
            sottotitoli: "en".into(),
        }
    );
}

#[test]
fn test_mkv_letto_in_rust() {
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    let f = p.file_byte("film.mkv", &mkv_finto());
    let d = info_tecniche(&f).unwrap();
    assert_eq!(d.durata, "1h 30m");
    assert_eq!(d.risoluzione, "3840x2160");
    assert_eq!(d.video, "HEVC");
    assert_eq!(d.audio, "it E-AC-3 6ch, en AAC");
    assert_eq!(d.sottotitoli, "fr");
}

#[test]
fn test_altri_formati_con_ffprobe_o_errore() {
    let p = Prova::nuova();
    let f = p.file_byte("vecchio.avi", b"RIFF\0\0\0\0AVI LIST");
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    assert!(info_tecniche(&f).is_err());
    // solo ffprobe installato
    p.innesta(
        "processo.trova",
        Arc::new(|n: &str| (n == "ffprobe").then(|| std::path::PathBuf::from("ffprobe"))) as processo::TrovaFinto,
    );
    let json = r#"{"streams":[{"codec_type":"video","codec_name":"mpeg4","width":720,"height":576},
        {"codec_type":"audio","codec_name":"mp3","channels":2,"tags":{"language":"ita"}},
        {"codec_type":"audio","codec_name":"ac3","channels":6}],
        "format":{"duration":"5999.9"}}"#;
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &processo::Opzioni| {
            assert!(c.iter().any(|x| x == "-show_streams"));
            Ok(processo::Uscita { codice: Some(0), out: json.to_string(), err: String::new() })
        }) as processo::EseguiFinto,
    );
    let d = info_tecniche(&f).unwrap();
    assert_eq!((d.durata.as_str(), d.risoluzione.as_str(), d.video.as_str()), ("1h 39m", "720x576", "MPEG-4 Visual"));
    assert_eq!(d.audio, "it MPEG Audio 2ch, ? AC-3 6ch");
    assert_eq!(d.sottotitoli, "");
}

#[test]
fn test_file_troncati_non_bloccano() {
    let p = Prova::nuova();
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    let intero = mkv_finto();
    for taglio in [5, 20, 60, intero.len() / 2] {
        let f = p.file_byte(&format!("rotto{taglio}.mkv"), &intero[..taglio]);
        let _ = info_tecniche(&f); // niente panico, qualunque esito
    }
    let intero = mp4_finto();
    for taglio in [10, 40, intero.len() - 30] {
        let f = p.file_byte(&format!("rotto{taglio}.mp4"), &intero[..taglio]);
        let _ = info_tecniche(&f);
    }
    assert_eq!(lingua_breve("und"), "");
    assert_eq!(lingua_breve("pt-BR"), "pt");
}

// QuickTime vecchio: lingua 0 nel mdhd = inglese (codici Macintosh), visto su un .mp4 vero
#[test]
fn test_lingua_macintosh() {
    assert_eq!((lingua_mac(0), lingua_mac(3), lingua_mac(32), lingua_mac(500)), ("en", "it", "ru", ""));
}

// file solo cloud: ne' aperto ne' ffprobe (lo scaricherebbero)
#[test]
fn solo_cloud_non_si_legge() {
    let p = Prova::nuova();
    let f = p.file("a.mp4", "non e' un video");
    p.innesta("nuvola.solo_cloud", vec![f.clone()]);
    crate::nuvola::azzera_saltati();
    assert!(info_tecniche(&f).is_err());
    assert_eq!(crate::nuvola::saltati(), 1);
}

// file rovinato: una scatola che dichiara una lunghezza enorme non blocca e non fa cadere
#[test]
fn scatola_con_lunghezza_enorme_non_gira_a_vuoto() {
    let p = Prova::nuova();
    let mut dati = vec![0, 0, 0, 1];
    dati.extend_from_slice(b"free");
    dati.extend_from_slice(&u64::MAX.to_be_bytes());
    dati.extend_from_slice(&[0u8; 32]);
    assert!(scatole(&dati).is_empty());
    let f = p.d.join("rotto.mp4");
    std::fs::write(&f, &dati).unwrap();
    assert!(mp4(&mut File::open(&f).unwrap()).is_err());
}
