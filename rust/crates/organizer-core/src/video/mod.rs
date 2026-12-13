// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Convertitore video con ffmpeg: formati, qualita', risoluzione.
//!
//! Regole: l'originale non si tocca mai durante la conversione; ffmpeg scrive un file
//! provvisorio `.orgtmp_...` nella cartella di arrivo e solo a lavoro riuscito diventa il nome
//! vero, scelto libero (mai sopra un file che c'e'). Gli originali vanno al Cestino solo se chi
//! usa il programma lo chiede, e solo quelli convertiti bene.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::base::{Ferma, nome_provvisorio};
use crate::{processo, pulizia, rinomina, sicuro, t, tf};
use crate::lingua::segna;

pub mod abav1;
pub mod anteprima;
pub mod cd;
pub mod disco;
pub mod info;
pub mod masterizza;
pub mod mkvmerge;
pub mod scheda;
pub mod strumento;
pub mod tracce;
pub mod volume;

pub use scheda::{Acceleratore, Codec};
pub use tracce::{Flusso, Scelta};

/// Le estensioni dei video che si cercano.
pub const ESTENSIONI: &[&str] = &[
    ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v", ".mpg", ".mpeg", ".ts", ".m2ts", ".mts",
    ".3gp", ".ogv", ".vob", ".asf", ".divx",
];

/// Il formato di arrivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Formato {
    #[default]
    Mp4H264,
    Mp4H265,
    Mp4Av1,
    Webm,
    MkvH264,
    MkvCopia,
    Mp3,
    M4a,
    Gif,
    Opus,
    Ogg,
    Flac,
    Wav,
    /// cartella Blu-ray (BDMV), da tsMuxer
    BluRay,
    /// immagine ISO del Blu-ray
    BluRayIso,
    /// cartella DVD-Video (VIDEO_TS), da dvdauthor
    Dvd,
    /// immagine ISO del DVD-Video
    DvdIso,
}

/// Le estensioni dei file audio che si cercano (Converti audio).
pub const ESTENSIONI_AUDIO: &[&str] = &[
    ".mp3", ".m4a", ".m4b", ".aac", ".flac", ".wav", ".ogg", ".oga", ".opus", ".wma", ".aiff", ".aif", ".ape",
    ".wv", ".alac", ".ac3", ".dts", ".mka", ".amr",
];

/// I formati audio nell'ordine del menu di «Converti audio».
pub const FORMATI_AUDIO: [(Formato, &str); 6] = [
    (Formato::Mp3, segna("MP3: si apre ovunque")),
    (Formato::M4a, segna("M4A (AAC): telefoni e Apple")),
    (Formato::Opus, segna("Opus: il più piccolo a parità di qualità")),
    (Formato::Ogg, segna("OGG (Vorbis)")),
    (Formato::Flac, segna("FLAC: senza perdita, compresso")),
    (Formato::Wav, segna("WAV: senza perdita, non compresso (16 bit)")),
];

/// I formati nell'ordine del menu, con la voce italiana (si traduce a video).
pub const FORMATI: [(Formato, &str); 13] = [
    (Formato::Mp4H264, segna("MP4 (H.264): si apre ovunque")),
    (Formato::Mp4H265, segna("MP4 (H.265/HEVC): metà spazio, più lento")),
    (Formato::Mp4Av1, segna("MP4 (AV1): il più piccolo, per lettori recenti")),
    (Formato::Webm, segna("WebM (VP9 + Opus): per il web")),
    (Formato::MkvH264, segna("MKV (H.264)")),
    (Formato::MkvCopia, segna("MKV senza ricodificare (veloce, stessa qualità)")),
    // anche qui, oltre che in «Converti audio»: l'audio del video (il video non va mai al Cestino)
    (Formato::Mp3, segna("MP3: solo l'audio")),
    (Formato::M4a, segna("M4A (AAC): solo l'audio")),
    (Formato::Gif, segna("GIF animata")),
    (Formato::BluRay, segna("Blu-ray: cartella BDMV")),
    (Formato::BluRayIso, segna("Blu-ray: immagine ISO")),
    (Formato::Dvd, segna("DVD-Video: cartella VIDEO_TS")),
    (Formato::DvdIso, segna("DVD-Video: immagine ISO")),
];

/// Le qualita' nell'ordine del menu.
pub const QUALITA: [&str; 3] = [segna("Alta"), segna("Media"), segna("Bassa (file piccolo)")];
/// Le risoluzioni nell'ordine del menu: l'altezza massima (None = quella dell'originale).
pub const RISOLUZIONI: [(Option<u32>, &str); 5] =
    [(None, segna("Originale")), (Some(2160), segna("2160p (4K)")), (Some(1080), segna("1080p")), (Some(720), segna("720p")), (Some(480), segna("480p"))];

impl Formato {
    pub fn estensione(self) -> &'static str {
        match self {
            Formato::Mp4H264 | Formato::Mp4H265 | Formato::Mp4Av1 => "mp4",
            Formato::Webm => "webm",
            Formato::MkvH264 | Formato::MkvCopia => "mkv",
            Formato::Mp3 => "mp3",
            Formato::M4a => "m4a",
            Formato::Gif => "gif",
            Formato::Opus => "opus",
            Formato::Ogg => "ogg",
            Formato::Flac => "flac",
            Formato::Wav => "wav",
            Formato::BluRayIso | Formato::DvdIso => "iso",
            // una cartella: nessuna estensione
            Formato::BluRay | Formato::Dvd => "",
        }
    }

    /// True se esce un disco (cartella o immagine ISO) invece di un file.
    pub fn disco(self) -> bool {
        matches!(self, Formato::BluRay | Formato::BluRayIso | Formato::Dvd | Formato::DvdIso)
    }

    /// True se esce un'immagine ISO.
    pub fn iso(self) -> bool {
        matches!(self, Formato::BluRayIso | Formato::DvdIso)
    }

    /// True se e' un DVD (cartella o ISO).
    pub fn dvd(self) -> bool {
        matches!(self, Formato::Dvd | Formato::DvdIso)
    }

    /// True se la qualita' conta (non per la copia senza ricodificare ne' per i senza perdita).
    pub fn ricodifica(self) -> bool {
        !matches!(self, Formato::MkvCopia | Formato::Flac | Formato::Wav)
    }

    /// True se esce solo l'audio (la risoluzione non conta).
    pub fn solo_audio(self) -> bool {
        matches!(self, Formato::Mp3 | Formato::M4a | Formato::Opus | Formato::Ogg | Formato::Flac | Formato::Wav)
    }

    /// Il codec video che la scheda video puo' fare al posto del processore; None = nessuno.
    pub fn codec(self) -> Option<Codec> {
        match self {
            Formato::Mp4H264 | Formato::MkvH264 => Some(Codec::H264),
            Formato::Mp4H265 => Some(Codec::Hevc),
            Formato::Mp4Av1 => Some(Codec::Av1),
            _ => None,
        }
    }

    /// Il codificatore e il preset del processore, per la ricerca del CRF di ab-av1.
    pub fn codificatore_cpu(self) -> Option<(&'static str, &'static str)> {
        match self {
            Formato::Mp4H264 | Formato::MkvH264 => Some(("libx264", "medium")),
            Formato::Mp4H265 => Some(("libx265", "medium")),
            Formato::Mp4Av1 => Some(("libsvtav1", "6")),
            Formato::Webm => Some(("libvpx-vp9", "2")),
            _ => None,
        }
    }

    /// True se si puo' chiedere una dimensione massima: i video H.264, H.265 e AV1 e l'audio con
    /// perdita (il bitrate si calcola dalla durata).
    pub fn limite_possibile(self) -> bool {
        self.codec().is_some() || matches!(self, Formato::Mp3 | Formato::M4a | Formato::Opus | Formato::Ogg)
    }

    /// True se il volume si puo' uniformare (serve ricodificare l'audio).
    pub fn volume_possibile(self) -> bool {
        !matches!(self, Formato::MkvCopia | Formato::Gif) && !self.disco()
    }
}

/// True se `p` e' un file audio (per lui la copertina e i tag passano nel file nuovo).
pub fn e_audio(p: &Path) -> bool {
    let est = p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
    ESTENSIONI_AUDIO.contains(&est.as_str())
}

/// Solo la prima traccia audio, coi tag. Da un file audio passa anche la copertina dove il
/// formato la tiene (MP3, M4A, FLAC); da un video no (la sua «immagine» e' il film intero).
fn solo_audio_args(entrata: &Path, copertina: bool, a: &mut Vec<String>) {
    a.extend(s(&["-map", "0:a:0", "-map_metadata", "0"]));
    if copertina && e_audio(entrata) {
        a.extend(s(&["-map", "0:v:0?", "-c:v", "copy", "-disposition:v:0", "attached_pic"]));
    } else {
        a.push("-vn".to_string());
    }
    a.push("-sn".to_string());
}

/// Come convertire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Opzioni {
    pub formato: Formato,
    /// 0 = alta, 1 = media, 2 = bassa
    pub qualita: usize,
    /// altezza massima; None = quella dell'originale
    pub altezza: Option<u32>,
    /// usare la scheda video se ce n'e' una che funziona (si prova prima del giro)
    pub scheda: bool,
    /// volume uniforme (EBU R128, due passaggi)
    pub volume: bool,
    /// qualita' automatica: il CRF lo sceglie ab-av1 col VMAF (solo col processore)
    pub vmaf: bool,
    /// DVD in NTSC (America, Giappone) invece di PAL (Europa)
    pub ntsc: bool,
    /// dimensione massima del file nuovo (None = nessun limite)
    pub limite: Option<Limite>,
    /// l'audio com'era dove il contenitore lo tiene, invece di ricodificarlo
    pub audio_originale: bool,
    /// i video HDR diventano SDR (altrimenti i colori escono sbiaditi)
    pub sdr: bool,
}

/// La dimensione massima del file nuovo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limite {
    /// percento dell'originale
    Percento(u8),
    /// byte, uguale per ogni file (es. 3 GB)
    Byte(u64),
}

impl Limite {
    /// Il limite in percento di un originale di `byte`: da 1 a 100 (un traguardo piu' grande del
    /// file non lo fa crescere).
    pub fn percento(self, byte: u64) -> u8 {
        match self {
            Limite::Percento(p) => p.clamp(1, 100),
            Limite::Byte(_) if byte == 0 => 100,
            Limite::Byte(b) => (b as f64 * 100.0 / byte as f64).floor().clamp(1.0, 100.0) as u8,
        }
    }
}

/// Un GB come lo mostrano Esplora file e il Finder dei dischi: 1024^3 byte.
pub const GB: u64 = 1 << 30;

/// Le dimensioni massime nell'ordine del menu (None = nessun limite). `Byte(0)` = la dimensione
/// scritta a mano, in GB.
pub const LIMITI: [(Option<Limite>, &str); 8] = [
    (None, segna("nessun limite")),
    (Some(Limite::Percento(70)), segna("70% dell'originale")),
    (Some(Limite::Percento(50)), segna("50% dell'originale")),
    (Some(Limite::Percento(40)), segna("40% dell'originale")),
    (Some(Limite::Percento(30)), segna("30% dell'originale")),
    (Some(Limite::Percento(25)), segna("25% dell'originale")),
    (Some(Limite::Percento(20)), segna("20% dell'originale")),
    (Some(Limite::Byte(0)), segna("dimensione scelta, in GB")),
];

/// I GB scritti a mano («3», «2,5», «0.7») in byte; None se non e' un numero positivo sensato.
pub fn leggi_gb(testo: &str) -> Option<u64> {
    let gb: f64 = testo.trim().replace(',', ".").parse().ok()?;
    (gb.is_finite() && gb > 0.0 && gb <= 100_000.0).then_some((gb * GB as f64) as u64).filter(|b| *b > 0)
}

/// Il bitrate audio (kbit/s) per qualita' nei video MP4/MKV.
const AUDIO_VIDEO: [u32; 3] = [192, 160, 128];

/// Quello che si decide file per file, oltre alle opzioni.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extra {
    /// la scheda video da usare (gia' provata)
    pub scheda: Option<Acceleratore>,
    /// il filtro audio del volume uniforme (loudnorm misurato + ritorno alla frequenza)
    pub volume: Option<String>,
    /// il CRF trovato da ab-av1, al posto di quello della qualita'
    pub crf: Option<f32>,
    /// bitrate video (kbit/s) calcolato dalla dimensione massima, al posto del CRF
    pub bitrate: Option<u32>,
    /// bitrate audio (kbit/s) calcolato dalla dimensione massima
    pub audio: Option<u32>,
    /// H.264 in due passaggi: (1 o 2, file del registro del primo passaggio)
    pub passo: Option<(u8, PathBuf)>,
    /// titolo di un Blu-ray: il file coi capitoli della playlist (metadati di ffmpeg)
    pub capitoli: Option<PathBuf>,
    /// lingue, nomi, traccia predefinita e codec di audio e sottotitoli
    pub lingue: Vec<String>,
    /// le tracce `0:a:N` e `0:s:N` scelte; None = tutte
    pub mappa_audio: Option<Vec<usize>>,
    pub mappa_sotto: Option<Vec<usize>>,
    /// l'originale e' HDR e va portato in SDR
    pub hdr: bool,
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Il filtro che rimpicciolisce (mai ingrandisce) all'altezza scelta; larghezza e altezza
/// sempre pari, perche' yuv420p con x264/x265 rifiuta i lati dispari (1366x767 non partirebbe).
/// Senza altezza scelta arrotonda solo i lati dispari dell'originale.
fn scala(altezza: Option<u32>) -> String {
    match altezza {
        Some(h) => format!("scale=-2:'trunc(min(ih,{h})/2)*2':flags=lanczos"),
        None => "scale='trunc(iw/2)*2':'trunc(ih/2)*2'".to_string(),
    }
}

/// Il filtro video: se l'originale e' HDR e si vuole SDR prima si passa in luce lineare, curva
/// «hable», poi BT.709 a 8 bit; alla fine la scala.
fn filtro_video(hdr: bool, altezza: Option<u32>) -> String {
    const SDR: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p";
    let scala = scala(altezza);
    if hdr { format!("{SDR},{scala}") } else { scala }
}

/// I sottotitoli per un MKV: tutti, piu' gli allegati (i caratteri dei sottotitoli). Da un
/// MP4/MOV i sottotitoli sono mov_text, che il Matroska non accetta: si riscrivono in SRT.
/// Le `-map` di un tipo di traccia: tutte, o solo quelle scelte.
fn mappa(a: &mut Vec<String>, tipo: char, quali: &Option<Vec<usize>>) {
    match quali {
        None => a.extend(["-map".to_string(), format!("0:{tipo}?")]),
        Some(n) => a.extend(n.iter().flat_map(|n| ["-map".to_string(), format!("0:{tipo}:{n}?")])),
    }
}

fn sottotitoli_mkv(entrata: &Path, quali: &Option<Vec<usize>>, a: &mut Vec<String>) {
    let est = entrata.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mov = matches!(est.as_str(), "mp4" | "m4v" | "mov" | "3gp");
    mappa(a, 's', quali);
    a.extend(s(&["-c:s", if mov { "srt" } else { "copy" }]));
    if !mov {
        a.extend(s(&["-map", "0:t?", "-c:t", "copy"]));
    }
}

/// Gli argomenti di ffmpeg (senza il programma) per convertire `entrata` in `uscita`.
/// `-progress pipe:1` da' l'avanzamento sull'uscita, una chiave per riga.
pub fn argomenti(entrata: &Path, uscita: &Path, o: &Opzioni) -> Vec<String> {
    argomenti_con(entrata, uscita, o, &Extra::default())
}

/// Gli argomenti video per il formato: la scheda se c'e' e sa farlo, altrimenti il processore
/// col CRF della qualita' (o quello trovato da ab-av1).
fn codifica_video(o: &Opzioni, x: &Extra, a: &mut Vec<String>) {
    let q = o.qualita.min(2);
    let tre = |v: [&'static str; 3]| v.get(q).copied().unwrap_or(v[1]).to_string();
    let Some(codec) = o.formato.codec() else { return };
    if let Some(acc) = x.scheda.filter(|acc| acc.sa_fare(codec)) {
        a.extend(scheda::argomenti(acc, codec, q));
        return;
    }
    let enc = o.formato.codificatore_cpu().map_or("", |(e, _)| e);
    if let Some(b) = x.bitrate {
        // dimensione massima: bitrate fisso calcolato dalla durata
        let b = format!("{b}k");
        match codec {
            Codec::H264 => {
                a.extend(s(&["-c:v", "libx264", "-preset", "medium", "-b:v", &b]));
                if let Some((n, log)) = &x.passo {
                    a.extend(["-pass".to_string(), n.to_string(), "-passlogfile".to_string(), log.display().to_string()]);
                }
                a.extend(s(&["-pix_fmt", "yuv420p"]));
            }
            Codec::Hevc => a.extend(s(&["-c:v", "libx265", "-preset", "medium", "-b:v", &b, "-pix_fmt", "yuv420p", "-tag:v", "hvc1"])),
            Codec::Av1 => a.extend(s(&["-c:v", "libsvtav1", "-preset", "6", "-b:v", &b, "-pix_fmt", "yuv420p"])),
        }
        return;
    }
    let crf = |v: [&'static str; 3]| x.crf.map_or_else(|| tre(v), |c| abav1::crf_per(enc, c));
    match codec {
        Codec::H264 => {
            a.extend(s(&["-c:v", "libx264", "-preset", "medium"]));
            a.extend(["-crf".to_string(), crf(["18", "23", "28"]), "-pix_fmt".to_string(), "yuv420p".to_string()]);
        }
        Codec::Hevc => {
            a.extend(s(&["-c:v", "libx265", "-preset", "medium"]));
            a.extend(["-crf".to_string(), crf(["20", "26", "30"])]);
            a.extend(s(&["-pix_fmt", "yuv420p", "-tag:v", "hvc1"]));
        }
        Codec::Av1 => {
            a.extend(s(&["-c:v", "libsvtav1", "-preset", "6"]));
            a.extend(["-crf".to_string(), crf(["28", "34", "40"]), "-pix_fmt".to_string(), "yuv420p".to_string()]);
        }
    }
}

/// I filtri audio in un'unica catena (volume, poi disposizione dei canali per Opus).
/// `tutte_le_tracce` (formati video, `-map 0:a?`): il volume e' misurato sulla prima traccia
/// e si applica solo a lei (`-filter:a:0`); le altre (lingue, commento) restano come sono.
fn filtri_audio(x: &Extra, aformat: bool, tutte_le_tracce: bool, a: &mut Vec<String>) {
    // libopus rifiuta il 5.1(side) dell'AC3 dei film: si porta a una disposizione che accetta
    const CANALI: &str = "aformat=channel_layouts=7.1|5.1|stereo|mono";
    let mut f: Vec<String> = x.volume.iter().cloned().collect();
    if aformat {
        f.push(CANALI.to_string());
    }
    if tutte_le_tracce && x.volume.is_some() {
        if aformat {
            a.extend(["-af".to_string(), CANALI.to_string()]);
        }
        a.extend(["-filter:a:0".to_string(), f.join(",")]);
    } else if !f.is_empty() {
        a.extend(["-af".to_string(), f.join(",")]);
    }
}

/// Come [`argomenti`], con scheda video, volume e CRF decisi per questo file.
pub fn argomenti_con(entrata: &Path, uscita: &Path, o: &Opzioni, x: &Extra) -> Vec<String> {
    let q = o.qualita.min(2);
    let mut a = s(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]);
    if o.formato == Formato::MkvCopia {
        // AVI, VOB e DivX vecchi spesso non hanno i tempi: senza, la copia si ferma
        a.extend(s(&["-fflags", "+genpts"]));
    }
    a.push("-i".to_string());
    a.push(entrata.display().to_string());
    if let Some(c) = &x.capitoli {
        // secondo ingresso: solo i capitoli (i flussi del disco non li hanno, stanno nella playlist)
        a.extend(s(&["-f", "ffmetadata", "-i"]));
        a.push(c.display().to_string());
    }
    let tre = |v: [&'static str; 3]| v.get(q).copied().unwrap_or(v[1]);
    // il bitrate audio della qualita', o quello calcolato dalla dimensione massima
    let ba = |v: [&'static str; 3]| x.audio.map_or_else(|| tre(v).to_string(), |k| format!("{k}k"));
    let video_scala = |a: &mut Vec<String>| a.extend(["-vf".to_string(), filtro_video(x.hdr, o.altezza)]);
    match o.formato {
        Formato::Mp4H264 | Formato::MkvH264 | Formato::Mp4H265 | Formato::Mp4Av1 => {
            a.extend(s(&["-map", "0:v:0"]));
            mappa(&mut a, 'a', &x.mappa_audio);
            if o.formato == Formato::MkvH264 {
                sottotitoli_mkv(entrata, &x.mappa_sotto, &mut a);
            } else {
                a.push("-sn".to_string());
            }
            codifica_video(o, x, &mut a);
            video_scala(&mut a);
            filtri_audio(x, false, true, &mut a);
            a.extend(["-c:a".to_string(), "aac".to_string(), "-b:a".to_string(), ba(["192k", "160k", "128k"])]);
            if o.formato != Formato::MkvH264 {
                a.extend(s(&["-movflags", "+faststart"]));
            }
        }
        Formato::Webm => {
            a.extend(s(&["-map", "0:v:0"]));
            mappa(&mut a, 'a', &x.mappa_audio);
            a.extend(s(&["-sn", "-c:v", "libvpx-vp9", "-b:v", "0"]));
            let crf = x.crf.map_or_else(|| tre(["24", "32", "40"]).to_string(), |c| abav1::crf_per("libvpx-vp9", c));
            a.extend(["-crf".to_string(), crf]);
            a.extend(s(&["-row-mt", "1", "-deadline", "good", "-cpu-used", "2"]));
            video_scala(&mut a);
            filtri_audio(x, true, true, &mut a);
            a.extend(s(&["-c:a", "libopus", "-b:a", tre(["160k", "128k", "96k"])]));
        }
        Formato::MkvCopia => {
            a.extend(s(&["-map", "0:v"]));
            mappa(&mut a, 'a', &x.mappa_audio);
            sottotitoli_mkv(entrata, &x.mappa_sotto, &mut a);
            a.extend(s(&["-dn", "-c:v", "copy", "-c:a", "copy"]));
        }
        Formato::Mp3 => {
            solo_audio_args(entrata, true, &mut a);
            filtri_audio(x, false, false, &mut a);
            // ID3 v2.3: i tag li legge anche Esplora file di Windows
            match x.audio {
                Some(k) => a.extend(["-c:a".to_string(), "libmp3lame".to_string(), "-b:a".to_string(), format!("{k}k")]),
                None => a.extend(s(&["-c:a", "libmp3lame", "-q:a", tre(["0", "2", "5"])])),
            }
            a.extend(s(&["-id3v2_version", "3"]));
        }
        Formato::M4a => {
            solo_audio_args(entrata, true, &mut a);
            filtri_audio(x, false, false, &mut a);
            a.extend(["-c:a".to_string(), "aac".to_string(), "-b:a".to_string(), ba(["256k", "192k", "128k"])]);
        }
        Formato::Opus => {
            solo_audio_args(entrata, false, &mut a);
            filtri_audio(x, true, false, &mut a);
            a.extend(["-c:a".to_string(), "libopus".to_string(), "-b:a".to_string(), ba(["192k", "128k", "96k"])]);
        }
        Formato::Ogg => {
            solo_audio_args(entrata, false, &mut a);
            filtri_audio(x, false, false, &mut a);
            match x.audio {
                Some(k) => a.extend(["-c:a".to_string(), "libvorbis".to_string(), "-b:a".to_string(), format!("{k}k")]),
                None => a.extend(s(&["-c:a", "libvorbis", "-q:a", tre(["8", "5", "3"])])),
            }
        }
        Formato::Flac => {
            solo_audio_args(entrata, true, &mut a);
            filtri_audio(x, false, false, &mut a);
            a.extend(s(&["-c:a", "flac", "-compression_level", "8"]));
        }
        Formato::Wav => {
            solo_audio_args(entrata, false, &mut a);
            filtri_audio(x, false, false, &mut a);
            a.extend(s(&["-c:a", "pcm_s16le"]));
        }
        Formato::Gif => {
            let fps = tre(["15", "12", "10"]);
            let dim = match o.altezza {
                Some(h) => format!("scale=-2:'min(ih,{h})':flags=lanczos"),
                None => format!("scale='min(iw,{})':-2:flags=lanczos", tre(["640", "480", "320"])),
            };
            a.extend([
                "-filter_complex".to_string(),
                format!("[0:v:0]fps={fps},{dim},split[a][b];[a]palettegen[p];[b][p]paletteuse"),
            ]);
            a.extend(s(&["-an", "-sn", "-loop", "0"]));
        }
        // i dischi hanno i loro argomenti (masterizza.rs)
        Formato::BluRay | Formato::BluRayIso | Formato::Dvd | Formato::DvdIso => {}
    }
    if matches!(x.passo, Some((1, _))) {
        // primo passaggio di H.264: serve solo il registro, niente audio e niente file
        a.extend(s(&["-an", "-f", "null", if crate::ambiente::windows() { "NUL" } else { "/dev/null" }]));
        return a;
    }
    if x.capitoli.is_some() {
        a.extend(s(&["-map_chapters", "1"]));
    }
    let con_sottotitoli = matches!(o.formato, Formato::MkvH264 | Formato::MkvCopia);
    if !o.formato.solo_audio() {
        // le lingue dei sottotitoli solo dove i sottotitoli passano (MKV)
        a.extend(x.lingue.chunks(2).filter(|c| con_sottotitoli || !c[0].starts_with("-metadata:s:s:")).flatten().cloned());
    }
    a.push(uscita.display().to_string());
    a
}

/// Toglie il file dei capitoli quando la conversione finisce, comunque finisca.
struct Provvisorio(Option<PathBuf>);

impl Drop for Provvisorio {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

/// Il bitrate (kbit/s) per stare in `percento` dell'originale di `byte` lungo `secondi`, con un
/// po' di margine per il contenitore. None se i dati non bastano.
pub fn bitrate_per(byte: u64, percento: u8, secondi: f64) -> Option<u32> {
    if byte == 0 || !secondi.is_finite() || secondi <= 0.0 {
        return None;
    }
    let k = byte as f64 * 8.0 * f64::from(percento) / 100.0 / secondi / 1000.0 * 0.97;
    // un risultato minuscolo resta (0): lo rifiuta dividi_bitrate col messaggio giusto
    k.is_finite().then(|| k.clamp(0.0, f64::from(u32::MAX)) as u32)
}

/// Divide il bitrate totale fra video e audio (`tracce` tracce audio). L'audio scende da quello
/// della qualita' fino a 96 kbit/s se il video resterebbe sotto i 300; Err se nemmeno cosi' il
/// video arriva a 100 kbit/s (limite troppo piccolo per quel file).
pub fn dividi_bitrate(totale: u32, tracce: u32, q: usize) -> Result<(u32, Option<u32>), String> {
    let solito = AUDIO_VIDEO.get(q).copied().unwrap_or(AUDIO_VIDEO[1]);
    for (audio, cambiato) in [(solito, false), (96, true)] {
        let video = totale.saturating_sub(audio * tracce);
        if video >= 300 || (cambiato && video >= 100) {
            return Ok((video, cambiato.then_some(audio)));
        }
    }
    Err(t("Dimensione massima troppo piccola per questo file: scegli una percentuale più alta."))
}

/// Toglie i registri del primo passaggio di x264 (`<log>-0.log` e simili) anche se il giro si
/// rompe a meta'.
struct Registri(Option<PathBuf>);

impl Drop for Registri {
    fn drop(&mut self) {
        let Some(log) = &self.0 else { return };
        let (Some(dir), Some(nome)) = (log.parent(), log.file_name().map(|n| n.to_string_lossy().into_owned())) else { return };
        for voce in fs::read_dir(dir).into_iter().flatten().flatten() {
            if voce.file_name().to_string_lossy().starts_with(&nome) {
                let _ = fs::remove_file(voce.path());
            }
        }
    }
}

/// La durata in secondi letta da ffprobe; None se non si sa.
pub fn durata(ffprobe: &Path, video: &Path) -> Option<f64> {
    let comando = [
        ffprobe.display().to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-show_entries".to_string(),
        "format=duration".to_string(),
        "-of".to_string(),
        "default=noprint_wrappers=1:nokey=1".to_string(),
        video.display().to_string(),
    ];
    let u = processo::esegui_con(&comando, &processo::Opzioni { attesa: Some(Duration::from_secs(60)), ..Default::default() })
        .ok()?;
    let d: f64 = u.out.lines().next()?.trim().parse().ok()?;
    (d.is_finite() && d > 0.0).then_some(d)
}

/// Dalla riga di `-progress` i secondi gia' fatti (`out_time_us`/`out_time_ms`, entrambi in
/// microsecondi in ffmpeg); None per le altre righe.
pub fn secondi_da_riga(riga: &str) -> Option<f64> {
    let (k, v) = riga.trim().split_once('=')?;
    if k != "out_time_us" && k != "out_time_ms" {
        return None;
    }
    let us: i64 = v.trim().parse().ok()?;
    (us >= 0).then_some(us as f64 / 1_000_000.0)
}

/// I programmi da usare (ffmpeg, ffprobe).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Programmi {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
    /// ab-av1 per la qualita' automatica, se c'e'
    pub abav1: Option<PathBuf>,
    /// mkvmerge per «MKV senza ricodificare», se c'e'
    pub mkvmerge: Option<PathBuf>,
    /// tsMuxer per il Blu-ray
    pub tsmuxer: Option<PathBuf>,
    /// dvdauthor per il DVD-Video
    pub dvdauthor: Option<PathBuf>,
    /// xorriso per l'immagine ISO (Linux; sul Mac c'e' hdiutil)
    pub xorriso: Option<PathBuf>,
}

/// Com'e' andato un file, oltre al file creato.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Esito {
    pub file: PathBuf,
    /// la scheda video non ce l'ha fatta: rifatto col processore
    pub ripiego: bool,
    /// il CRF scelto da ab-av1
    pub crf: Option<f32>,
    /// la qualita' automatica non ha trovato un CRF: usato quello solito
    pub vmaf_mancato: bool,
    /// volume uniformato
    pub volume: bool,
    /// copiato da mkvmerge (non da ffmpeg)
    pub mkvmerge: bool,
    /// dimensione massima rispettata col bitrate calcolato: la qualita' non e' stata misurata
    /// (ab-av1 assente, o nessun CRF senza perdita visibile stava nel limite)
    pub limite_forzato: bool,
    /// il file finito pesa piu' della dimensione massima (CRF misurato su spezzoni, bitrate medio)
    pub limite_superato: bool,
}

/// Quante tracce audio ha il file secondo ffprobe; None = non si sa.
pub fn tracce_audio(ffprobe: &Path, file: &Path) -> Option<usize> {
    let comando = [
        ffprobe.display().to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-select_streams".to_string(),
        "a".to_string(),
        "-show_entries".to_string(),
        "stream=index".to_string(),
        "-of".to_string(),
        "csv=p=0".to_string(),
        file.display().to_string(),
    ];
    let u = processo::esegui_con(&comando, &processo::Opzioni { attesa: Some(Duration::from_secs(60)), ..Default::default() })
        .ok()?;
    // dei flussi MPEG (m2ts, ts) ffprobe elenca le tracce due volte: contano i numeri diversi
    let numeri: std::collections::HashSet<&str> =
        u.out.lines().map(|r| r.trim().trim_end_matches(',')).filter(|r| !r.is_empty()).collect();
    u.riuscito().then_some(numeri.len())
}

/// Converte un video. `parte(0..=1)` durante il lavoro (se la durata si sa). Ok = il file
/// creato. L'originale non si tocca. Senza scheda video (quella si prova per il giro intero
/// in [`converti_tutti`]).
pub fn converti(
    p: &Programmi,
    entrata: &Path,
    cartella_arrivo: Option<&Path>,
    o: &Opzioni,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<PathBuf, String> {
    converti_con(p, entrata, cartella_arrivo, o, None, &Scelta::default(), ferma, parte).map(|e| e.file)
}

/// La riga di ffmpeg da mostrare: l'ultima che dice qualcosa. Le frasi di chiusura
/// («Nothing was written into output file…», «Conversion failed!») nascondono la causa, che sta
/// nelle righe prima.
fn riga_errore(err: &str) -> String {
    const CHIUSURE: [&str; 4] = [
        "Nothing was written into output file",
        "Conversion failed!",
        "Terminating thread with return code",
        "Task finished with error code",
    ];
    let righe = || err.lines().rev().filter(|r| !r.trim().is_empty());
    let riga = righe().find(|r| !CHIUSURE.iter().any(|c| r.contains(c))).or_else(|| righe().next()).unwrap_or_default();
    riga.chars().filter(|c| !c.is_control()).take(300).collect()
}

/// Lancia ffmpeg e porta il file provvisorio al suo nome; ogni errore toglie il provvisorio.
fn esegui_ffmpeg(
    comando: &[String],
    provvisorio: &Path,
    durata: Option<f64>,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<(), String> {
    let esito = processo::esegui_a_righe(comando, &|| ferma.richiesto(), &mut |riga| {
        if let (Some(fatti), Some(tot)) = (secondi_da_riga(riga), durata) {
            parte((fatti / tot).clamp(0.0, 1.0));
        }
    });
    let togli = || {
        let _ = fs::remove_file(provvisorio);
    };
    let u = match esito {
        Ok(u) => u,
        Err(e) if e.kind() == io::ErrorKind::Interrupted => {
            togli();
            return Err(t("fermato dall'utente"));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            togli();
            return Err(t("ffmpeg non trovato"));
        }
        Err(e) => {
            togli();
            return Err(e.to_string());
        }
    };
    if !u.riuscito() {
        togli();
        let riga = riga_errore(&u.err);
        return Err(if riga.is_empty() { t("ffmpeg non è riuscito") } else { riga });
    }
    Ok(())
}

/// True se l'errore di ffmpeg viene dalla scheda video (e col processore vale la pena
/// riprovare): non un file rotto, un disco pieno o ffmpeg che manca.
pub fn errore_della_scheda(e: &str) -> bool {
    let e = e.to_lowercase();
    if e.contains("no space") || e.contains("spazio") || e == t("ffmpeg non trovato").to_lowercase() {
        return false;
    }
    [
        "nvenc", "cuda", "cuvid", "qsv", "mfx", "vpl", "amf", "videotoolbox", "vt_", "encoder", "encoding", "device",
        "hardware", "driver", "not supported", "unsupported", "pixel format", "openencodesession", "initialize",
    ]
    .iter()
    .any(|k| e.contains(k))
}

/// Come [`converti`], con la scheda video gia' provata. Se la scheda fallisce su questo file
/// (formato dei pixel o dimensioni che non accetta) il file si rifa' col processore.
#[allow(clippy::too_many_arguments)]
pub fn converti_con(
    p: &Programmi,
    entrata: &Path,
    cartella_arrivo: Option<&Path>,
    o: &Opzioni,
    scheda: Option<Acceleratore>,
    scelta: &Scelta,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<Esito, String> {
    let originale = entrata;
    if !originale.is_file() {
        return Err(tf("non trovato: {0}", &[&originale.display()]));
    }
    if disco::protetto(originale) {
        return Err(t("Disco protetto (AACS): Master Organizer non toglie le protezioni."));
    }
    // un titolo DVD in piu' parti e' un ingresso `concat:` di ffmpeg
    let ingresso = disco::ingresso(originale);
    let unito = ingresso.starts_with("concat:");
    let entrata = Path::new(&ingresso);
    let cartella = match cartella_arrivo {
        Some(c) => c.to_path_buf(),
        // dal disco (sola lettura) mai accanto agli originali: nella cartella sopra il disco
        None if disco::da_disco(originale) => disco::cartella_arrivo(originale),
        None => originale.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    if o.formato.disco() {
        return masterizza::crea(p, originale, entrata, &cartella, o, ferma, parte);
    }
    if disco::da_disco(originale) {
        fs::create_dir_all(&cartella).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&cartella).map_err(|e| e.to_string())?;
    let ext = o.formato.estensione();
    if o.formato.solo_audio() && p.ffprobe.as_deref().and_then(|f| tracce_audio(f, entrata)) == Some(0) {
        return Err(t("il file non ha audio"));
    }
    let durata = disco::durata_unita(originale).or_else(|| p.ffprobe.as_deref().and_then(|f| durata(f, entrata)));
    let mut esito = Esito::default();
    // la dimensione massima diventa un percento di QUESTO originale
    // un titolo DVD in piu' parti pesa quanto tutte le parti, non solo la prima
    let byte_originale = disco::peso(originale);
    let limite = o.limite.filter(|_| o.formato.limite_possibile()).map(|l| l.percento(byte_originale));
    // con la dimensione massima conta la precisione: sempre il processore
    let mut x =
        Extra { scheda: scheda.filter(|_| o.formato.codec().is_some() && limite.is_none()), ..Extra::default() };
    // titolo di un Blu-ray: capitoli e lingue stanno nella playlist, non nei flussi
    let titolo = disco::titolo_di(originale).filter(|_| !o.formato.solo_audio() && o.formato != Formato::Gif);
    let mut _capitoli = Provvisorio(None);
    if let Some(tit) = &titolo
        && !tit.capitoli.is_empty()
    {
        let file = nome_provvisorio(&cartella, ".txt");
        // prima di scrivere: anche un file rimasto a meta' (disco pieno) va tolto
        _capitoli = Provvisorio(Some(file.clone()));
        if fs::write(&file, disco::metadati_capitoli(tit)).is_ok() {
            x.capitoli = Some(file);
        }
    }
    // le tracce: nomi (dischi), scelta di chi converte, lingua che parte, audio com'era
    let con_video = !o.formato.solo_audio() && o.formato != Formato::Gif;
    if con_video {
        // senza ffprobe la scelta vale lo stesso: i numeri delle tracce si sanno gia'
        x.mappa_audio = scelta.audio.clone().filter(|a| !a.is_empty());
        x.mappa_sotto.clone_from(&scelta.sottotitoli);
    }
    if con_video && let Some(probe) = p.ffprobe.as_deref() {
        let lingue = titolo.as_ref().map(|t| t.lingue.as_slice()).unwrap_or_default();
        let regole = tracce::Regole {
            arrivo: match o.formato {
                Formato::MkvH264 | Formato::MkvCopia => tracce::Contenitore::Mkv,
                Formato::Mp4H264 | Formato::Mp4H265 | Formato::Mp4Av1 => tracce::Contenitore::Mp4,
                _ => tracce::Contenitore::Altro,
            },
            nomi: titolo.is_some(),
            preferite: tracce::lingua_preferita(crate::lingua::attuale()),
            // con la dimensione massima l'audio si ricodifica: se no il conto non torna
            originale: o.audio_originale && limite.is_none(),
            filtro_sulla_prima: o.volume,
            copia_tutto: o.formato == Formato::MkvCopia && titolo.is_some(),
        };
        let tracce = tracce::argomenti(&tracce::flussi(probe, entrata, lingue), scelta, &regole);
        (x.mappa_audio, x.mappa_sotto, x.lingue) = (tracce.audio, tracce.sottotitoli, tracce.argomenti);
        if o.sdr && o.formato.ricodifica() {
            x.hdr = info::leggi_file(probe, &entrata.display().to_string()).is_ok_and(|i| i.video().is_some_and(|v| !v.hdr.is_empty()));
        }
    }
    // le fasi prima della conversione prendono un pezzo della barra
    let mut inizio = 0.0;
    if o.volume && o.formato.volume_possibile() {
        // si misura la traccia a cui poi si applica: la prima di quelle tenute
        let prima = x.mappa_audio.as_ref().and_then(|a| a.first().copied()).unwrap_or(0);
        let misura = volume::misura(&p.ffmpeg, entrata, prima, durata, ferma, &|f| parte(f * 0.3))?;
        if let Some(m) = misura {
            let originale = p.ffprobe.as_deref().and_then(|f| volume::frequenza(f, entrata));
            let con_perdita = !matches!(o.formato, Formato::Flac | Formato::Wav);
            let opus = matches!(o.formato, Formato::Opus | Formato::Webm);
            // senza perdita e frequenza ignota: niente volume, piuttosto che ricampionare di nascosto
            if con_perdita || originale.is_some() {
                x.volume = Some(volume::filtro(&m, volume::frequenza_arrivo(originale, con_perdita, opus)));
                esito.volume = true;
            }
        }
        inizio = 0.3;
    }
    if (o.vmaf || limite.is_some())
        && x.scheda.is_none()
        && !unito
        && let (Some(ab), Some((enc, preset))) = (p.abav1.as_deref(), o.formato.codificatore_cpu())
    {
        // ab-av1 non dice quanti spezzoni provera': la barra avanza a passi che si accorciano
        let fatti = std::cell::Cell::new(0u32);
        let base = inizio;
        let campione = || {
            fatti.set(fatti.get() + 1);
            let k = f64::from(fatti.get());
            parte(base + 0.3 * (k / (k + 4.0)));
        };
        // con la dimensione massima: il CRF senza perdita visibile che ci sta dentro
        x.crf = abav1::cerca_crf(ab, &p.ffmpeg, entrata, enc, preset, &filtro_video(x.hdr, o.altezza), o.qualita.min(2), limite, ferma, &campione)?;
        esito.crf = x.crf;
        esito.vmaf_mancato = x.crf.is_none() && limite.is_none();
        inizio += 0.3;
    }
    // dimensione massima senza un CRF trovato: bitrate calcolato dalla durata
    if let Some(percento) = limite
        && x.crf.is_none()
    {
        let Some(totale) = durata.and_then(|d| bitrate_per(byte_originale, percento, d)) else {
            return Err(t("Per la dimensione massima serve la durata del file (ffprobe)."));
        };
        if o.formato.solo_audio() {
            x.audio = Some(totale.clamp(32, 320));
        } else {
            let tutte = || p.ffprobe.as_deref().and_then(|f| tracce_audio(f, entrata)).unwrap_or(1);
            let tracce = x.mappa_audio.as_ref().map_or_else(tutte, Vec::len) as u32;
            let (video, audio) = dividi_bitrate(totale, tracce, o.qualita.min(2))?;
            x.bitrate = Some(video);
            x.audio = audio;
        }
        esito.limite_forzato = true;
    }
    // H.264 a bitrate fisso: primo passaggio (solo il registro), poi il file vero
    let _registri;
    if x.bitrate.is_some() && o.formato.codec() == Some(Codec::H264) {
        let log = nome_provvisorio(&std::env::temp_dir(), "-x264");
        _registri = Registri(Some(log.clone()));
        x.passo = Some((1, log.clone()));
        let mut comando = vec![p.ffmpeg.display().to_string()];
        comando.extend(argomenti_con(entrata, Path::new(""), o, &x));
        let base = inizio;
        // il «provvisorio» e' il nome del registro: esegui_ffmpeg non tocca mai /dev/null
        esegui_ffmpeg(&comando, &log, durata, ferma, &|f| parte(base + f * (1.0 - base) * 0.5))?;
        inizio += (1.0 - inizio) * 0.5;
        x.passo = Some((2, log));
    }
    // la barra non torna mai indietro (un secondo tentativo riparte da zero)
    let massimo = std::cell::Cell::new(inizio);
    let resto = |f: f64| {
        let v = (inizio + f * (1.0 - inizio)).max(massimo.get());
        massimo.set(v);
        parte(v);
    };
    let provvisorio = nome_provvisorio(&cartella, &format!(".{ext}"));
    let con_ffmpeg = |x: &Extra| {
        let mut comando = vec![p.ffmpeg.display().to_string()];
        comando.extend(argomenti_con(entrata, &provvisorio, o, x));
        esegui_ffmpeg(&comando, &provvisorio, durata, ferma, &resto)
    };
    // un titolo di Blu-ray passa da ffmpeg: capitoli e lingue vengono dalla playlist
    if o.formato == Formato::MkvCopia
        && !unito
        && titolo.is_none()
        && *scelta == Scelta::default()
        && let Some(mkv) = p.mkvmerge.as_deref()
    {
        match mkvmerge::copia(mkv, entrata, &provvisorio, ferma, &resto) {
            Ok(()) => esito.mkvmerge = true,
            Err(e) => {
                let _ = fs::remove_file(&provvisorio);
                if ferma.richiesto() {
                    return Err(e);
                }
                // formati che mkvmerge non legge (ASF/WMV, certi TS): ci prova ffmpeg
                con_ffmpeg(&x).map_err(|e2| format!("{e} / FFmpeg: {e2}"))?;
            }
        }
    } else {
        match con_ffmpeg(&x) {
            Err(e) if x.scheda.is_some() && !ferma.richiesto() && errore_della_scheda(&e) => {
                x.scheda = None;
                esito.ripiego = true;
                // se fallisce anche col processore serve pure il primo errore
                con_ffmpeg(&x).map_err(|e2| format!("{e} / {e2}"))?;
            }
            // un DVD che ffmpeg non legge e' quasi sempre protetto (CSS)
            Err(e) if disco::in_dvd(originale) && !ferma.richiesto() => {
                return Err(format!("{e} / {}", t("Se il DVD è protetto (CSS) Master Organizer non lo legge: non toglie le protezioni.")));
            }
            altro => altro?,
        }
    }
    let togli = || {
        let _ = fs::remove_file(&provvisorio);
    };
    let scritti = fs::metadata(&provvisorio).map(|m| m.len()).unwrap_or(0);
    if scritti == 0 {
        togli();
        return Err(t("ffmpeg non ha scritto niente"));
    }
    // il limite si controlla sul file vero: la stima puo' sforare di qualche punto
    esito.limite_superato = limite.is_some_and(|pc| u128::from(scritti) * 100 > u128::from(byte_originale) * u128::from(pc));
    let nome = scelta.nome.clone().unwrap_or_else(|| disco::nome_uscita(originale));
    let finale = sicuro::nome_libero(&cartella.join(format!("{nome}.{ext}")), None);
    fs::rename(&provvisorio, &finale).map_err(|e| {
        togli();
        e.to_string()
    })?;
    parte(1.0);
    esito.file = finale;
    Ok(esito)
}
/// Com'e' andato un giro di conversioni.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rapporto {
    /// (originale, convertito)
    pub fatti: Vec<(PathBuf, PathBuf)>,
    /// (originale, errore)
    pub errori: Vec<(PathBuf, String)>,
    /// originali mandati al Cestino
    pub cestinati: usize,
    pub errori_cestino: Vec<String>,
    pub fermato: bool,
    /// la scheda video usata nel giro
    pub scheda: Option<Acceleratore>,
    /// chiesta la scheda video, ma nessuna funziona con questo formato: col processore
    pub senza_scheda: bool,
    /// file che la scheda non ha saputo fare, rifatti col processore
    pub ripieghi: usize,
    /// file col CRF scelto da ab-av1
    pub con_vmaf: usize,
    /// file dove ab-av1 non ha trovato un CRF (usato quello solito)
    pub vmaf_mancati: usize,
    /// chiesta la qualita' automatica senza ab-av1 installato
    pub senza_abav1: bool,
    /// file col volume uniformato
    pub volume: usize,
    /// copia fatta con mkvmerge
    pub con_mkvmerge: bool,
    /// file stretti nella dimensione massima col bitrate calcolato (qualita' non misurata)
    pub limite_forzati: usize,
    /// file finiti sopra la dimensione massima
    pub limite_superati: usize,
}

/// La scheda video da usare per il giro, se chiesta e se una funziona davvero.
pub fn scheda_per(p: &Programmi, o: &Opzioni) -> Option<Acceleratore> {
    if !o.scheda {
        return None;
    }
    scheda::trova(&p.ffmpeg, o.formato.codec()?)
}

/// Converte la lista, uno alla volta. `av(fatto, totale)` in millesimi del giro intero.
/// `elimina_originali`: a giro finito, gli originali convertiti BENE vanno al Cestino.
pub fn converti_tutti(
    p: &Programmi,
    lista: &[PathBuf],
    cartella_arrivo: Option<&Path>,
    o: &Opzioni,
    elimina_originali: bool,
    ferma: &Ferma,
    av: &(dyn Fn(usize, usize) + Sync),
) -> Rapporto {
    converti_scelti(p, lista, &HashMap::new(), cartella_arrivo, o, elimina_originali, ferma, av)
}

/// Come [`converti_tutti`], con le tracce e il nome scelti per i singoli file.
#[allow(clippy::too_many_arguments)]
pub fn converti_scelti(
    p: &Programmi,
    lista: &[PathBuf],
    scelte: &HashMap<PathBuf, Scelta>,
    cartella_arrivo: Option<&Path>,
    o: &Opzioni,
    elimina_originali: bool,
    ferma: &Ferma,
    av: &(dyn Fn(usize, usize) + Sync),
) -> Rapporto {
    let mut r = Rapporto::default();
    let n = lista.len();
    let totale = n.saturating_mul(1000).max(1);
    let scheda = if lista.is_empty() { None } else { scheda_per(p, o) };
    r.scheda = scheda;
    r.senza_scheda = o.scheda && o.formato.codec().is_some() && scheda.is_none() && !lista.is_empty();
    r.senza_abav1 = (o.vmaf || o.limite.is_some()) && p.abav1.is_none() && o.formato.codificatore_cpu().is_some() && scheda.is_none();
    if o.formato == Formato::Mp4Av1 && scheda.is_none() && !lista.is_empty() {
        // un ffmpeg vecchio o ridotto non ha SVT-AV1: meglio dirlo chiaro che «Encoder not found»
        let elenco = scheda::codificatori(&p.ffmpeg);
        if !elenco.trim().is_empty() && !scheda::compilato(&elenco, "libsvtav1") {
            let e = t("Questo FFmpeg non ha SVT-AV1 (il codificatore AV1): installa FFmpeg da questa sezione o scegli un altro formato.");
            r.errori = lista.iter().map(|v| (v.clone(), e.clone())).collect();
            av(totale, totale);
            return r;
        }
    }
    for (i, v) in lista.iter().enumerate() {
        if ferma.richiesto() {
            r.fermato = true;
            break;
        }
        let base = i.saturating_mul(1000);
        av(base, totale);
        let parte = |x: f64| av(base + (x * 1000.0) as usize, totale);
        let nessuna = Scelta::default();
        match converti_con(p, v, cartella_arrivo, o, scheda, scelte.get(v).unwrap_or(&nessuna), ferma, &parte) {
            Ok(e) => {
                r.ripieghi += usize::from(e.ripiego);
                r.con_vmaf += usize::from(e.crf.is_some());
                r.vmaf_mancati += usize::from(e.vmaf_mancato);
                r.volume += usize::from(e.volume);
                r.con_mkvmerge |= e.mkvmerge;
                r.limite_forzati += usize::from(e.limite_forzato);
                r.limite_superati += usize::from(e.limite_superato);
                r.fatti.push((v.clone(), e.file));
            }
            Err(e) => {
                if ferma.richiesto() {
                    r.fermato = true;
                    break;
                }
                r.errori.push((v.clone(), e));
            }
        }
    }
    av(totale, totale);
    // l'audio tolto da un video non sostituisce il video: quello non va mai al Cestino; e
    // nemmeno i pezzi di un disco (un VOB solo non e' il titolo, e il disco e' un insieme)
    let originali: Vec<PathBuf> = r
        .fatti
        .iter()
        .map(|(v, _)| v.clone())
        .filter(|v| !o.formato.solo_audio() || e_audio(v))
        .filter(|v| !disco::da_disco(v))
        .collect();
    if elimina_originali && !originali.is_empty() {
        let descrizione = if o.formato.solo_audio() { t("Converti audio") } else { t("Converti video") };
        let (c, e) = pulizia::al_cestino(&originali, None, None, Some(&descrizione));
        r.cestinati = c;
        r.errori_cestino = e;
    }
    r
}

/// I video della cartella (anche sottocartelle se `sotto`), in ordine di nome.
pub fn elenca(cartella: &Path, sotto: bool) -> Vec<PathBuf> {
    rinomina::elenca(cartella, sotto, ESTENSIONI, "nome")
}

/// I file audio di `cartella` (e sottocartelle se `sotto`), in ordine di nome.
pub fn elenca_audio(cartella: &Path, sotto: bool) -> Vec<PathBuf> {
    rinomina::elenca(cartella, sotto, ESTENSIONI_AUDIO, "nome")
}

#[cfg(test)]
mod prove;

#[cfg(test)]
mod prove_disco;
