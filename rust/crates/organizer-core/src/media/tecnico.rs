// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Informazioni tecniche di un video (`media.info_tecniche` di Python, che usava pymediainfo):
//! durata, risoluzione, formato video, tracce audio e sottotitoli.
//!
//! MP4/MOV/M4V e MKV/WebM si leggono qui in Rust (solo le intestazioni: un film da 40 GB non si
//! legge tutto); gli altri formati (AVI, WMV, TS, MPG...) con `mediainfo` o `ffprobe`, se sono
//! installati. I nomi dei formati sono quelli di MediaInfo («AVC», «HEVC», «AC-3»...), le lingue
//! a due lettere come le mostrava Python.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::base::{Errore, Esito};
use crate::lingua::t;
use crate::processo;

/// Quello che Python metteva nel dizionario di `info_tecniche`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tecniche {
    /// «1h 05m»
    pub durata: String,
    /// «1920x1080»
    pub risoluzione: String,
    /// formato del primo video («AVC»)
    pub video: String,
    /// «en AAC 2ch, it AC-3 6ch»
    pub audio: String,
    /// «it, en»
    pub sottotitoli: String,
}

/// Una traccia letta dal contenitore.
#[derive(Debug, Clone, Default)]
struct Traccia {
    tipo: Tipo,
    formato: String,
    lingua: String,
    larghezza: u64,
    altezza: u64,
    canali: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tipo {
    #[default]
    Altro,
    Video,
    Audio,
    Testo,
}

/// Tetto ai byte letti in memoria per le intestazioni (moov, Info, Tracks).
const TETTO: u64 = 64 * 1024 * 1024;
const ATTESA_STRUMENTI: Duration = Duration::from_secs(60);

/// Le informazioni tecniche del video. Errore = non si legge e mancano gli strumenti esterni.
pub fn info_tecniche(p: &Path) -> Esito<Tecniche> {
    crate::nuvola::permetti_lettura(p)?; // solo cloud: ne' lo apriamo ne' ffprobe
    let mut f = File::open(p)?;
    let mut testa = [0u8; 12];
    let letti = leggi_fino(&mut f, &mut testa)?;
    let testa = testa.get(..letti).unwrap_or_default();
    let interne = if testa.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        matroska(&mut f).ok()
    } else if testa.get(4..8).is_some_and(|x| matches!(x, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free")) {
        mp4(&mut f).ok()
    } else {
        None
    };
    if let Some((durata_ms, tracce)) = interne.filter(|(_, tr)| !tr.is_empty()) {
        return Ok(componi(durata_ms, &tracce));
    }
    if let Some(r) = con_mediainfo(p) {
        return Ok(r);
    }
    if let Some(r) = con_ffprobe(p) {
        return Ok(r);
    }
    Err(Errore::valore(t("formato non letto: serve MediaInfo o ffprobe")))
}

fn leggi_fino(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(buf.get_mut(n..).unwrap_or_default())? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Il dizionario di Python dalle tracce.
fn componi(durata_ms: u64, tracce: &[Traccia]) -> Tecniche {
    let mut d = Tecniche::default();
    if durata_ms > 0 {
        let minuti = durata_ms / 60000;
        d.durata = format!("{}h {:02}m", minuti / 60, minuti % 60);
    }
    let mut audio = Vec::new();
    let mut sub = Vec::new();
    for tr in tracce {
        let lingua = if tr.lingua.is_empty() { "?".to_string() } else { tr.lingua.clone() };
        match tr.tipo {
            Tipo::Video if d.video.is_empty() => {
                d.risoluzione =
                    if tr.larghezza > 0 { format!("{}x{}", tr.larghezza, tr.altezza) } else { String::new() };
                d.video = tr.formato.clone();
            }
            Tipo::Audio => {
                let canali = if tr.canali > 0 { format!(" {}ch", tr.canali) } else { String::new() };
                audio.push(format!("{lingua} {}{canali}", tr.formato).trim().to_string());
            }
            Tipo::Testo => sub.push(lingua),
            _ => {}
        }
    }
    d.audio = audio.join(", ");
    d.sottotitoli = sub.join(", ");
    d
}

/// ISO 639-2 (tre lettere) nelle due lettere di MediaInfo; sconosciuta = com'e', «und» = vuota.
pub fn lingua_breve(l: &str) -> String {
    let l = l.trim().to_lowercase();
    let breve = match l.as_str() {
        "" | "und" | "mis" | "mul" | "zxx" => "",
        "eng" => "en",
        "ita" => "it",
        "fre" | "fra" => "fr",
        "ger" | "deu" => "de",
        "spa" => "es",
        "por" => "pt",
        "jpn" => "ja",
        "chi" | "zho" => "zh",
        "kor" => "ko",
        "rus" => "ru",
        "dut" | "nld" => "nl",
        "pol" => "pl",
        "swe" => "sv",
        "nor" | "nob" => "no",
        "dan" => "da",
        "fin" => "fi",
        "gre" | "ell" => "el",
        "tur" => "tr",
        "ara" => "ar",
        "heb" => "he",
        "hin" => "hi",
        "hun" => "hu",
        "cze" | "ces" => "cs",
        "rum" | "ron" => "ro",
        "ukr" => "uk",
        "tha" => "th",
        "vie" => "vi",
        "ind" => "id",
        "cat" => "ca",
        _ => return l.split(['-', '_']).next().unwrap_or("").to_string(),
    };
    breve.to_string()
}

// --- MP4 / MOV ---------------------------------------------------------------------------------

fn u16_be(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 2).map_or(0, |x| u64::from(u16::from_be_bytes([x[0], x[1]])))
}

fn u32_be(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 4).map_or(0, |x| u64::from(u32::from_be_bytes([x[0], x[1], x[2], x[3]])))
}

fn u64_be(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8).map_or(0, |x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]))
}

/// Le scatole figlie di un pezzo gia' in memoria: (tipo, contenuto).
fn scatole(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= b.len() {
        let mut lung = u32_be(b, i) as usize;
        let tipo = [b[i + 4], b[i + 5], b[i + 6], b[i + 7]];
        let mut testa = 8;
        if lung == 1 {
            lung = u64_be(b, i + 8) as usize;
            testa = 16;
        } else if lung == 0 {
            lung = b.len() - i;
        }
        // una lunghezza enorme (file rovinato) non deve far fare il giro al conto
        if lung < testa || lung > b.len() - i {
            break;
        }
        out.push((tipo, &b[i + testa..i + lung]));
        i += lung;
    }
    out
}

fn figlia<'a>(b: &'a [u8], tipo: &[u8; 4]) -> Option<&'a [u8]> {
    scatole(b).into_iter().find(|(t, _)| t == tipo).map(|(_, c)| c)
}

/// (durata in ms, tracce) di un MP4: cerca «moov» al primo livello e lo legge.
fn mp4(f: &mut File) -> io::Result<(u64, Vec<Traccia>)> {
    let fine = f.metadata()?.len();
    let mut pos = 0u64;
    while pos + 8 <= fine {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 16];
        let n = leggi_fino(f, &mut h)?;
        if n < 8 {
            break;
        }
        let mut lung = u32_be(&h, 0);
        let mut testa = 8u64;
        if lung == 1 {
            lung = u64_be(&h, 8);
            testa = 16;
        } else if lung == 0 {
            lung = fine - pos;
        }
        // una lunghezza oltre la fine del file (rovinato): senza questo il conto fa il giro
        if lung < testa || lung > fine - pos {
            break;
        }
        if h.get(4..8) == Some(b"moov") {
            let quanti = lung - testa;
            if quanti > TETTO {
                return Err(io::Error::other("moov troppo grande"));
            }
            f.seek(SeekFrom::Start(pos + testa))?;
            let mut moov = vec![0u8; quanti as usize];
            f.read_exact(&mut moov)?;
            return Ok(leggi_moov(&moov));
        }
        pos += lung;
    }
    Err(io::Error::other("moov non trovato"))
}

fn leggi_moov(moov: &[u8]) -> (u64, Vec<Traccia>) {
    let mut durata = 0;
    if let Some(mvhd) = figlia(moov, b"mvhd") {
        let (scala, quanto) = if mvhd.first() == Some(&1) {
            (u32_be(mvhd, 20), u64_be(mvhd, 24))
        } else {
            (u32_be(mvhd, 12), u32_be(mvhd, 16))
        };
        durata = quanto.saturating_mul(1000).checked_div(scala).unwrap_or(0);
    }
    let mut tracce = Vec::new();
    for (tipo, trak) in scatole(moov) {
        if &tipo != b"trak" {
            continue;
        }
        let mut tr = Traccia::default();
        if let Some(tkhd) = figlia(trak, b"tkhd") {
            // larghezza e altezza (16.16) sono gli ultimi 8 byte
            let n = tkhd.len();
            if n >= 8 {
                tr.larghezza = u32_be(tkhd, n - 8) >> 16;
                tr.altezza = u32_be(tkhd, n - 4) >> 16;
            }
        }
        let Some(mdia) = figlia(trak, b"mdia") else { continue };
        if let Some(mdhd) = figlia(mdia, b"mdhd") {
            let i = if mdhd.first() == Some(&1) { 32 } else { 20 };
            let codice = u16_be(mdhd, i);
            if codice < 0x400 {
                // vecchio QuickTime: codice di lingua Macintosh (0 = inglese), come ffmpeg e MediaInfo
                tr.lingua = lingua_mac(codice).to_string();
            } else {
                let lettere: String = [(codice >> 10) & 31, (codice >> 5) & 31, codice & 31]
                    .iter()
                    .map(|c| char::from((c + 0x60) as u8))
                    .collect();
                if lettere.chars().all(|c| c.is_ascii_lowercase()) {
                    tr.lingua = lingua_breve(&lettere);
                }
            }
        }
        let gestore = figlia(mdia, b"hdlr").and_then(|h| h.get(8..12)).unwrap_or_default();
        tr.tipo = match gestore {
            b"vide" => Tipo::Video,
            b"soun" => Tipo::Audio,
            b"sbtl" | b"text" | b"subt" | b"clcp" => Tipo::Testo,
            _ => Tipo::Altro,
        };
        let voce = figlia(mdia, b"minf")
            .and_then(|m| figlia(m, b"stbl"))
            .and_then(|s| figlia(s, b"stsd"))
            .and_then(|s| s.get(8..))
            .and_then(|s| scatole(s).into_iter().next());
        if let Some((codice, contenuto)) = voce {
            tr.formato = formato_mp4(&codice);
            if tr.tipo == Tipo::Audio {
                tr.canali = u16_be(contenuto, 16);
                if &codice == b"ac-3" || &codice == b"ec-3" {
                    tr.canali = 0; // il numero vero sta nel dac3/dec3: meglio niente che 2 sbagliato
                }
            }
            if tr.tipo == Tipo::Video && tr.larghezza == 0 {
                tr.larghezza = u16_be(contenuto, 24);
                tr.altezza = u16_be(contenuto, 26);
            }
        }
        tracce.push(tr);
    }
    (durata, tracce)
}

/// I codici di lingua Macintosh dei QuickTime vecchi (solo i piu' comuni; gli altri = vuota).
fn lingua_mac(codice: u64) -> &'static str {
    const MAC: [&str; 34] = [
        "en", "fr", "de", "it", "nl", "sv", "es", "da", "pt", "no", "he", "ja", "ar", "fi", "el", "is", "mt", "tr",
        "hr", "zh", "ur", "hi", "th", "ko", "lt", "pl", "hu", "et", "lv", "", "", "", "ru", "zh",
    ];
    usize::try_from(codice).ok().and_then(|i| MAC.get(i)).copied().unwrap_or("")
}

fn formato_mp4(c: &[u8; 4]) -> String {
    match c {
        b"avc1" | b"avc2" | b"avc3" | b"avc4" => "AVC",
        b"hvc1" | b"hev1" => "HEVC",
        b"av01" => "AV1",
        b"vp09" => "VP9",
        b"vp08" => "VP8",
        b"mp4v" => "MPEG-4 Visual",
        b"mp4a" => "AAC",
        b"ac-3" => "AC-3",
        b"ec-3" => "E-AC-3",
        b"Opus" => "Opus",
        b"fLaC" => "FLAC",
        b".mp3" => "MPEG Audio",
        b"alac" => "ALAC",
        b"tx3g" => "Timed Text",
        b"wvtt" => "WebVTT",
        _ => return String::from_utf8_lossy(c).trim().to_string(),
    }
    .to_string()
}

// --- Matroska / WebM ---------------------------------------------------------------------------

/// Un numero EBML a lunghezza variabile; `tieni_segno` = tiene il bit di lunghezza (gli ID).
fn vint(b: &[u8], i: usize, tieni_segno: bool) -> Option<(u64, usize)> {
    let primo = *b.get(i)?;
    let lung = primo.leading_zeros() as usize + 1;
    if lung > 8 {
        return None;
    }
    let mut v = if tieni_segno { u64::from(primo) } else { u64::from(primo) & ((1u64 << (8 - lung)) - 1) };
    for k in 1..lung {
        v = (v << 8) | u64::from(*b.get(i + k)?);
    }
    Some((v, lung))
}

/// Gli elementi di un pezzo in memoria: (id, contenuto).
fn elementi(b: &[u8]) -> Vec<(u64, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some((id, a)) = vint(b, i, true) {
        let Some((lung, c)) = vint(b, i + a, false) else { break };
        let inizio = i + a + c;
        let fine = (inizio as u64).saturating_add(lung).min(b.len() as u64) as usize;
        out.push((id, b.get(inizio..fine).unwrap_or_default()));
        if fine <= i {
            break;
        }
        i = fine;
    }
    out
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |v, x| (v << 8) | u64::from(*x))
}

fn virgola(b: &[u8]) -> f64 {
    match b.len() {
        4 => f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        8 => f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        _ => 0.0,
    }
}

fn testo(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string()
}

const ID_SEGMENTO: u64 = 0x1853_8067;
const ID_INFO: u64 = 0x1549_A966;
const ID_TRACCE: u64 = 0x1654_AE6B;
const ID_CLUSTER: u64 = 0x1F43_B675;

/// (durata in ms, tracce) di un MKV/WebM: legge solo Info e Tracks del segmento.
fn matroska(f: &mut File) -> io::Result<(u64, Vec<Traccia>)> {
    let fine = f.metadata()?.len();
    let mut pos = 0u64;
    let mut durata = None;
    let mut tracce = None;
    // il primo livello: intestazione EBML, poi il segmento (di cui si entra subito)
    while pos < fine && (durata.is_none() || tracce.is_none()) {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 16];
        let n = leggi_fino(f, &mut h)?;
        let h = h.get(..n).unwrap_or_default();
        let (Some((id, a)), Some((lung, c))) = (vint(h, 0, true), vint(h, vint(h, 0, true).map_or(0, |x| x.1), false))
        else {
            break;
        };
        let testa = (a + c) as u64;
        // lunghezza «sconosciuta» (tutti 1): il segmento arriva alla fine
        let ignota = lung == (1u64 << (7 * c)) - 1;
        if id == ID_SEGMENTO {
            pos += testa;
            continue;
        }
        // i dati veri: Info e Tracks stanno prima, oltre non si cerca
        if id == ID_CLUSTER {
            break;
        }
        if id == ID_INFO || id == ID_TRACCE {
            if ignota || lung > TETTO {
                break;
            }
            let mut b = vec![0u8; lung as usize];
            f.seek(SeekFrom::Start(pos + testa))?;
            f.read_exact(&mut b)?;
            if id == ID_INFO {
                durata = Some(info_mkv(&b));
            } else {
                tracce = Some(tracce_mkv(&b));
            }
        }
        if ignota {
            break;
        }
        pos = pos.saturating_add(testa).saturating_add(lung);
    }
    match tracce {
        Some(tr) => Ok((durata.unwrap_or(0), tr)),
        None => Err(io::Error::other("Tracks non trovato")),
    }
}

fn info_mkv(b: &[u8]) -> u64 {
    let mut scala = 1_000_000u64;
    let mut durata = 0.0;
    for (id, c) in elementi(b) {
        match id {
            0x2A_D7B1 => scala = uint(c),
            0x4489 => durata = virgola(c),
            _ => {}
        }
    }
    let ms = durata * scala as f64 / 1_000_000.0;
    if ms.is_finite() && ms > 0.0 { ms as u64 } else { 0 }
}

fn tracce_mkv(b: &[u8]) -> Vec<Traccia> {
    let mut out = Vec::new();
    for (id, voce) in elementi(b) {
        if id != 0xAE {
            continue;
        }
        let mut tr = Traccia::default();
        let mut lingua = "eng".to_string(); // il valore predefinito di Matroska
        let mut ietf = String::new();
        for (id, c) in elementi(voce) {
            match id {
                0x83 => {
                    tr.tipo = match uint(c) {
                        1 => Tipo::Video,
                        2 => Tipo::Audio,
                        17 => Tipo::Testo,
                        _ => Tipo::Altro,
                    }
                }
                0x86 => tr.formato = formato_mkv(&testo(c)),
                0x22_B59C => lingua = testo(c),
                0x22_B59D => ietf = testo(c),
                0xE0 => {
                    for (id, v) in elementi(c) {
                        match id {
                            0xB0 => tr.larghezza = uint(v),
                            0xBA => tr.altezza = uint(v),
                            _ => {}
                        }
                    }
                }
                0xE1 => {
                    for (id, v) in elementi(c) {
                        if id == 0x9F {
                            tr.canali = uint(v);
                        }
                    }
                }
                _ => {}
            }
        }
        tr.lingua = lingua_breve(if ietf.is_empty() { &lingua } else { &ietf });
        if tr.tipo == Tipo::Testo {
            tr.formato.clear();
        }
        out.push(tr);
    }
    out
}

fn formato_mkv(codec: &str) -> String {
    let c = codec.to_ascii_uppercase();
    let nome = match c.as_str() {
        "V_MPEG4/ISO/AVC" => "AVC",
        "V_MPEGH/ISO/HEVC" => "HEVC",
        "V_AV1" => "AV1",
        "V_VP9" => "VP9",
        "V_VP8" => "VP8",
        "V_MPEG2" => "MPEG Video",
        "V_MS/VFW/FOURCC" => "VfW",
        "A_AC3" => "AC-3",
        "A_EAC3" => "E-AC-3",
        "A_FLAC" => "FLAC",
        "A_OPUS" => "Opus",
        "A_VORBIS" => "Vorbis",
        "A_TRUEHD" => "MLP FBA",
        "A_MPEG/L3" => "MPEG Audio",
        "A_MPEG/L2" => "MPEG Audio",
        _ if c.starts_with("V_MPEG4/ISO/") => "MPEG-4 Visual",
        _ if c.starts_with("A_AAC") => "AAC",
        _ if c.starts_with("A_DTS") => "DTS",
        _ if c.starts_with("A_PCM") => "PCM",
        _ => return codec.to_string(),
    };
    nome.to_string()
}

// --- strumenti esterni -------------------------------------------------------------------------

fn lancia(programma: &str, argomenti: &[&str], p: &Path) -> Option<Value> {
    let exe = processo::trova(programma)?;
    let mut comando = vec![exe.display().to_string()];
    comando.extend(argomenti.iter().map(|s| s.to_string()));
    comando.push(p.display().to_string());
    let opzioni = processo::Opzioni { attesa: Some(ATTESA_STRUMENTI), ..processo::Opzioni::default() };
    let u = processo::esegui_con(&comando, &opzioni).ok()?;
    if !u.riuscito() {
        return None;
    }
    serde_json::from_str(&u.out).ok()
}

fn testo_json(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn numero_json(v: &Value, k: &str) -> u64 {
    testo_json(v, k).split_whitespace().next().and_then(|s| s.parse::<f64>().ok()).map_or(0, |x| x.max(0.0) as u64)
}

fn con_mediainfo(p: &Path) -> Option<Tecniche> {
    let v = lancia("mediainfo", &["--Output=JSON"], p)?;
    let mut durata = 0;
    let mut tracce = Vec::new();
    for tr in v.get("media")?.get("track")?.as_array()? {
        let tipo = testo_json(tr, "@type");
        if tipo == "General" {
            let s = testo_json(tr, "Duration").parse::<f64>().unwrap_or(0.0);
            durata = (s * 1000.0).max(0.0) as u64;
            continue;
        }
        tracce.push(Traccia {
            tipo: match tipo.as_str() {
                "Video" => Tipo::Video,
                "Audio" => Tipo::Audio,
                "Text" => Tipo::Testo,
                _ => Tipo::Altro,
            },
            formato: testo_json(tr, "Format"),
            lingua: testo_json(tr, "Language"),
            larghezza: numero_json(tr, "Width"),
            altezza: numero_json(tr, "Height"),
            canali: numero_json(tr, "Channels"),
        });
    }
    Some(componi(durata, &tracce))
}

fn formato_ffprobe(codec: &str) -> String {
    match codec {
        "h264" => "AVC",
        "hevc" => "HEVC",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg4" => "MPEG-4 Visual",
        "mpeg2video" | "mpeg1video" => "MPEG Video",
        "msmpeg4v3" | "msmpeg4v2" => "MPEG-4 Visual",
        "wmv3" | "wmv2" | "wmv1" => "VC-1",
        "vc1" => "VC-1",
        "aac" => "AAC",
        "ac3" => "AC-3",
        "eac3" => "E-AC-3",
        "dts" => "DTS",
        "flac" => "FLAC",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "mp3" | "mp2" => "MPEG Audio",
        "truehd" => "MLP FBA",
        "wmav2" | "wmav1" | "wmapro" => "WMA",
        _ => return codec.to_uppercase(),
    }
    .to_string()
}

fn con_ffprobe(p: &Path) -> Option<Tecniche> {
    let v = lancia("ffprobe", &["-v", "error", "-print_format", "json", "-show_format", "-show_streams"], p)?;
    let s = v.get("format").map(|f| testo_json(f, "duration")).unwrap_or_default();
    let durata = (s.parse::<f64>().unwrap_or(0.0) * 1000.0).max(0.0) as u64;
    let mut tracce = Vec::new();
    for st in v.get("streams")?.as_array()? {
        let lingua = st.get("tags").map(|t| testo_json(t, "language")).unwrap_or_default();
        tracce.push(Traccia {
            tipo: match testo_json(st, "codec_type").as_str() {
                "video" => Tipo::Video,
                "audio" => Tipo::Audio,
                "subtitle" => Tipo::Testo,
                _ => Tipo::Altro,
            },
            formato: formato_ffprobe(&testo_json(st, "codec_name")),
            lingua: lingua_breve(&lingua),
            larghezza: numero_json(st, "width"),
            altezza: numero_json(st, "height"),
            canali: numero_json(st, "channels"),
        });
    }
    Some(componi(durata, &tracce))
}

#[cfg(test)]
#[path = "prove_tecnico.rs"]
mod prove;
