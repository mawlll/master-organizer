// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Dal file al disco (il contrario di HandBrake): Blu-ray (cartella `BDMV` o ISO) con ffmpeg +
//! tsMuxer, DVD-Video (cartella `VIDEO_TS` o ISO) con ffmpeg + dvdauthor (+ xorriso o hdiutil
//! per l'ISO). Il disco si prepara in una cartella provvisoria nella cartella di arrivo e solo
//! a lavoro riuscito prende il suo nome, scelto libero.
//!
//! Le regole dei lettori da tavolo: Blu-ray H.264 High 4.1 con `bluray-compat`, 1080 solo a
//! 23,976/24 fotogrammi progressivi o 25/29,97 «interlacciati» (finti: x264 `fake-interlaced`),
//! 720p a 50/59,94; audio AC-3 48 kHz. DVD con `-target pal-dvd`/`ntsc-dvd` di ffmpeg,
//! anamorfico 16:9 o 4:3, bitrate scelto dalla durata per stare in un DVD da 4,7 GB.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Esito, Opzioni, Programmi, esegui_ffmpeg, info, s};
use crate::ambiente::{self, Sistema};
use crate::base::{Ferma, nome_provvisorio};
use crate::{processo, sicuro, t, tf};

/// I byte utili di un DVD da 4,7 GB, con un margine.
const DVD_BYTE: f64 = 4_370_000_000.0 * 0.96;
/// Il bitrate dell'audio AC-3 del DVD, in kbit/s.
const DVD_AUDIO_K: u32 = 192;
/// Sotto questo bitrate video il DVD si vede troppo male: il film e' troppo lungo.
const DVD_MINIMO_K: u32 = 1000;

/// Come esce il video del Blu-ray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PianoBd {
    pub larghezza: u32,
    pub altezza: u32,
    /// fotogrammi al secondo per ffmpeg (es. «24000/1001»)
    pub fps: &'static str,
    /// 1080 a 25 o 29,97: x264 lo segna interlacciato (i fotogrammi restano interi)
    pub interlacciato: bool,
    /// un fotogramma chiave al secondo
    pub keyint: u32,
}

/// Il formato Blu-ray piu' vicino ai fotogrammi dell'originale (None = non si sa: 23,976).
pub fn piano_bd(fps: Option<f64>) -> PianoBd {
    // stretto: 23,976 e 24 distano solo 0,024
    let vicino = |x: f64| fps.is_some_and(|f| (f - x).abs() < 0.01);
    let p = |larghezza, altezza, fps, interlacciato, keyint| PianoBd { larghezza, altezza, fps, interlacciato, keyint };
    if vicino(24.0) {
        p(1920, 1080, "24", false, 24)
    } else if vicino(25.0) {
        p(1920, 1080, "25", true, 25)
    } else if vicino(30000.0 / 1001.0) || vicino(30.0) {
        p(1920, 1080, "30000/1001", true, 30)
    } else if vicino(50.0) {
        p(1280, 720, "50", false, 50)
    } else if vicino(60000.0 / 1001.0) || vicino(60.0) {
        p(1280, 720, "60000/1001", false, 60)
    } else {
        // 23,976 e tutto il resto
        p(1920, 1080, "24000/1001", false, 24)
    }
}

/// Ridimensiona dentro `l`x`a` senza deformare, con le bande nere. Prima i pixel diventano
/// quadrati (un DVD 16:9 e' 720x576 a pixel larghi: senza, uscirebbe schiacciato) e
/// l'interlacciato si toglie (scalare i due semiquadri insieme lascia le righe a pettine).
fn riquadro(l: u32, a: u32, interlacciato: bool) -> String {
    let dei = if interlacciato { "bwdif=mode=0," } else { "" };
    format!(
        "{dei}scale='trunc(iw*sar/2)*2':ih,setsar=1,scale={l}:{a}:force_original_aspect_ratio=decrease,pad={l}:{a}:(ow-iw)/2:(oh-ih)/2"
    )
}

/// L'audio AC-3 al massimo 5.1 (il codificatore di ffmpeg non va oltre).
fn canali_ac3(canali: Option<u32>, a: &mut Vec<String>) {
    if canali.is_some_and(|c| c > 6) {
        a.extend(s(&["-ac", "6"]));
    }
}

fn inizio(entrata: &str) -> Vec<String> {
    let mut a = s(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1", "-i"]);
    a.push(entrata.to_string());
    // `V` maiuscola: mai la copertina di un file come video
    a.extend(s(&["-map", "0:V:0", "-map", "0:a:0?", "-sn", "-dn"]));
    a
}

/// Gli argomenti di ffmpeg per il video del Blu-ray (un MKV che poi legge tsMuxer).
pub fn argomenti_bd(
    entrata: &str,
    uscita: &Path,
    piano: PianoBd,
    qualita: usize,
    canali: Option<u32>,
    interlacciato: bool,
) -> Vec<String> {
    let mut a = inizio(entrata);
    let vf = format!(
        "{},fps={},setsar=1,format=yuv420p",
        riquadro(piano.larghezza, piano.altezza, interlacciato),
        piano.fps
    );
    a.extend(["-vf".to_string(), vf]);
    let crf = ["18", "20", "23"][qualita.min(2)];
    a.extend(s(&["-c:v", "libx264", "-preset", "medium", "-crf", crf, "-profile:v", "high", "-level:v", "4.1"]));
    // colori BT.709 dichiarati: il Blu-ray non conosce altro
    a.extend(s(&["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709"]));
    let mut x264 = format!(
        "bluray-compat=1:nal-hrd=vbr:vbv-maxrate=40000:vbv-bufsize=30000:keyint={}:min-keyint=1:slices=4",
        piano.keyint
    );
    if piano.interlacciato {
        x264.push_str(":fake-interlaced=1:pic-struct=1");
    }
    a.extend(["-x264-params".to_string(), x264]);
    a.extend(s(&["-c:a", "ac3", "-b:a", "640k", "-ar", "48000"]));
    canali_ac3(canali, &mut a);
    a.extend(s(&["-f", "matroska"]));
    a.push(uscita.display().to_string());
    a
}

/// Il file di comandi di tsMuxer: video e (se c'e') audio dal MKV, capitoli ogni 5 minuti.
pub fn meta_bd(mkv: &Path, audio: bool, etichetta: Option<&str>) -> String {
    let mut m = String::from("MUXOPT --no-pcr-on-video-pid --new-audio-pes --blu-ray --vbr --auto-chapters=5 --vbv-len=500");
    if let Some(e) = etichetta {
        m.push_str(&format!(" --label=\"{e}\""));
    }
    m.push('\n');
    let f = mkv.display();
    m.push_str(&format!("V_MPEG4/ISO/AVC, \"{f}\", track=1\n"));
    if audio {
        m.push_str(&format!("A_AC3, \"{f}\", track=2\n"));
    }
    m
}

/// True se il video e' largo (16:9) piuttosto che 4:3; non si sa = largo.
pub fn largo(v: Option<&info::Traccia>) -> bool {
    let Some(v) = v else { return true };
    let dal_testo = v.aspetto.split_once(':').and_then(|(a, b)| {
        let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
        (a > 0.0 && b > 0.0).then_some(a / b)
    });
    let rapporto = dal_testo.or_else(|| (v.altezza > 0).then(|| f64::from(v.larghezza) / f64::from(v.altezza)));
    rapporto.is_none_or(|r| r >= 1.5)
}

/// Il bitrate video del DVD in kbit/s: il massimo della qualita', o meno se il film e' lungo.
/// None = il film non sta in un DVD.
pub fn kbit_dvd(durata: Option<f64>, qualita: usize) -> Option<u32> {
    let massimo = [8000u32, 6000, 4500][qualita.min(2)];
    let Some(d) = durata.filter(|d| *d > 0.0) else { return Some(massimo) };
    let totale = DVD_BYTE * 8.0 / d / 1000.0;
    let video = totale - f64::from(DVD_AUDIO_K);
    if video < f64::from(DVD_MINIMO_K) {
        return None;
    }
    Some((video as u32).min(massimo))
}

/// Gli argomenti di ffmpeg per il video del DVD (MPEG-2 in un .mpg).
pub fn argomenti_dvd(
    entrata: &str,
    uscita: &Path,
    ntsc: bool,
    largo: bool,
    kbit: u32,
    canali: Option<u32>,
    interlacciato: bool,
) -> Vec<String> {
    let mut a = inizio(entrata);
    let alto = if ntsc { 480 } else { 576 };
    // prima nel rapporto giusto a pixel quadrati, poi stretto in 720 (anamorfico)
    let largo_q = match (largo, ntsc) {
        (true, false) => 1024,
        (true, true) => 854,
        (false, false) => 768,
        (false, true) => 640,
    };
    a.extend(s(&["-target", if ntsc { "ntsc-dvd" } else { "pal-dvd" }]));
    a.extend(["-vf".to_string(), format!("{},scale=720:{alto},setsar=1", riquadro(largo_q, alto, interlacciato))]);
    a.extend(s(&["-aspect", if largo { "16:9" } else { "4:3" }]));
    a.extend(["-b:v".to_string(), format!("{kbit}k")]);
    a.extend(s(&["-c:a", "ac3", "-ar", "48000"]));
    a.extend(["-b:a".to_string(), format!("{DVD_AUDIO_K}k")]);
    canali_ac3(canali, &mut a);
    a.push(uscita.display().to_string());
    a
}

/// Il nome del volume del disco: lettere e cifre ASCII maiuscole, al massimo 32.
pub fn etichetta(nome: &str, predefinita: &str) -> String {
    let e: String = nome
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
        .collect::<String>()
        .split('_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("_")
        .chars()
        .take(32)
        .collect();
    if e.is_empty() { predefinita.to_string() } else { e }
}

/// Il comando che fa l'ISO di un DVD-Video da una cartella (con `VIDEO_TS` dentro).
pub fn comando_iso(sistema: Sistema, xorriso: Option<&Path>, cartella: &Path, iso: &Path, nome: &str) -> Option<Vec<String>> {
    let c = cartella.display().to_string();
    let i = iso.display().to_string();
    let n = nome.to_string();
    match sistema {
        Sistema::Mac => Some(vec![
            // UDF 1.02: quella dei DVD-Video (i lettori da tavolo non leggono le piu' nuove)
            "hdiutil".into(), "makehybrid".into(), "-iso".into(), "-udf".into(), "-udf-version".into(), "1.02".into(),
            "-udf-volume-name".into(), n.clone(),
            "-default-volume-name".into(), n, "-o".into(), i, c,
        ]),
        _ => {
            let x = xorriso?.display().to_string();
            Some(vec![x, "-as".into(), "mkisofs".into(), "-dvd-video".into(), "-V".into(), n, "-o".into(), i, c])
        }
    }
}

/// La percentuale di una riga di tsMuxer («12.3% complete»).
pub fn percento_tsmuxer(riga: &str) -> Option<f64> {
    riga.trim().strip_suffix("% complete")?.trim().parse::<f64>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0))
}

/// Lancia uno strumento del disco; l'errore e' la sua ultima riga.
fn lancia(
    comando: &[String],
    ambiente: &[(String, Option<String>)],
    ferma: &Ferma,
    riga: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let nome = Path::new(comando.first().map_or("", String::as_str))
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // l'uscita arriva riga per riga e non resta in `out`: l'ultima riga piena si tiene qui
    let mut ultima = String::new();
    let esito = processo::esegui_a_righe_con(comando, ambiente, &|| ferma.richiesto(), &mut |r| {
        if !r.trim().is_empty() {
            r.clone_into(&mut ultima);
        }
        riga(r);
    });
    match esito {
        Ok(u) if u.riuscito() => Ok(()),
        Ok(u) => {
            let testo = if u.err.trim().is_empty() { &ultima } else { &u.err };
            let r = testo.lines().rev().find(|r| !r.trim().is_empty()).unwrap_or_default();
            let r: String = r.chars().filter(|c| !c.is_control()).take(300).collect();
            Err(if r.is_empty() { tf("{0} non è riuscito", &[&nome]) } else { format!("{nome}: {r}") })
        }
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(t("fermato dall'utente")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(tf("{0} non trovato", &[&nome])),
        Err(e) => Err(e.to_string()),
    }
}

/// Crea il disco da `entrata` (il percorso per ffmpeg; `originale` da' il nome) nella
/// `cartella`. Restituisce la cartella o l'ISO creati.
pub fn crea(
    p: &Programmi,
    originale: &Path,
    entrata: &Path,
    cartella: &Path,
    o: &Opzioni,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<Esito, String> {
    let dvd = o.formato.dvd();
    // prima gli strumenti: niente ore di codifica per poi scoprire che manca il pezzo finale
    let (strumento, nome_strumento) = if dvd { (p.dvdauthor.as_deref(), "dvdauthor") } else { (p.tsmuxer.as_deref(), "tsMuxer") };
    let Some(strumento) = strumento else {
        if dvd && ambiente::sistema() == Sistema::Windows {
            return Err(t("Il DVD-Video su Windows non si può fare (dvdauthor non esiste per Windows): scegli il Blu-ray o usa Linux o Mac."));
        }
        return Err(tf("Serve {0}: installalo da questa sezione.", &[&nome_strumento]));
    };
    if o.formato.iso() && dvd && ambiente::sistema() != Sistema::Mac && p.xorriso.is_none() {
        return Err(tf("Serve {0}: installalo da questa sezione.", &[&"xorriso"]));
    }
    if !dvd && cartella.display().to_string().contains('"') {
        return Err(t("Il percorso della cartella contiene le virgolette: tsMuxer non lo legge."));
    }
    let ingresso = entrata.display().to_string();
    // senza sapere com'e' fatto il file (audio, durata, fotogrammi) il disco verrebbe sbagliato
    let ffprobe = p.ffprobe.as_deref().ok_or_else(|| t("Per creare un disco serve ffprobe, che viene con FFmpeg: reinstalla FFmpeg da questa sezione."))?;
    let scheda = info::leggi_file(ffprobe, &ingresso)?;
    let video = scheda.video().ok_or_else(|| t("il file non ha video"))?;
    if !video.hdr.is_empty() {
        return Err(t("Video HDR: il Blu-ray e il DVD vogliono un video normale (SDR), e Master Organizer non converte l'HDR."));
    }
    // di piu' flussi uniti la durata la sa la playlist, non ffprobe
    let durata = super::disco::durata_unita(originale).or(scheda.durata);
    let canali = scheda.audio().next().and_then(|a| a.canali);
    let audio = scheda.audio().next().is_some();
    let kbit = if dvd {
        let d = durata.ok_or_else(|| t("Non so quanto dura il video: senza, il DVD potrebbe non starci."))?;
        Some(kbit_dvd(Some(d), o.qualita).ok_or_else(|| t("Il video è troppo lungo per un DVD (al massimo circa 7 ore)."))?)
    } else {
        None
    };
    let video = Some(video);
    fs::create_dir_all(cartella).map_err(|e| e.to_string())?;
    let lavoro = nome_provvisorio(cartella, "-disco");
    fs::create_dir(&lavoro).map_err(|e| e.to_string())?;
    let risultato = (|| {
        let nome = super::disco::nome_uscita(originale);
        let et = etichetta(&nome, if dvd { "DVD" } else { "BLURAY" });
        let fuori = lavoro.join(if o.formato.iso() { "disco.iso" } else { "disco" });
        let codifica = |p_: f64| parte(p_ * 0.85);
        if dvd {
            let mpg = lavoro.join("video.mpg");
            let mut c = vec![p.ffmpeg.display().to_string()];
            let inter = video.is_some_and(|v| v.interlacciato);
            c.extend(argomenti_dvd(&ingresso, &mpg, o.ntsc, largo(video), kbit.unwrap_or(DVD_MINIMO_K), canali, inter));
            esegui_ffmpeg(&c, &mpg, durata, ferma, &codifica)?;
            let cartella_dvd = if o.formato.iso() { lavoro.join("dvd") } else { fuori.clone() };
            let dir = cartella_dvd.display().to_string();
            let amb = [("VIDEO_FORMAT".to_string(), Some(if o.ntsc { "NTSC" } else { "PAL" }.to_string()))];
            let prog = strumento.display().to_string();
            let primo = [prog.clone(), "-o".into(), dir.clone(), "-t".into(), "-f".into(), mpg.display().to_string()];
            lancia(&primo, &amb, ferma, &mut |_| {})?;
            parte(0.92);
            lancia(&[prog, "-o".into(), dir, "-T".into()], &amb, ferma, &mut |_| {})?;
            let _ = fs::remove_file(&mpg);
            if o.formato.iso() {
                let c = comando_iso(ambiente::sistema(), p.xorriso.as_deref(), &cartella_dvd, &fuori, &et)
                    .ok_or_else(|| tf("Serve {0}: installalo da questa sezione.", &[&"xorriso"]))?;
                lancia(&c, &[], ferma, &mut |_| {})?;
            }
        } else {
            let mkv = lavoro.join("video.mkv");
            let mut c = vec![p.ffmpeg.display().to_string()];
            let inter = video.is_some_and(|v| v.interlacciato);
            c.extend(argomenti_bd(&ingresso, &mkv, piano_bd(video.and_then(|v| v.fps)), o.qualita, canali, inter));
            esegui_ffmpeg(&c, &mkv, durata, ferma, &codifica)?;
            let meta = lavoro.join("disco.meta");
            fs::write(&meta, meta_bd(&mkv, audio, o.formato.iso().then_some(et.as_str()))).map_err(|e| e.to_string())?;
            let c = [strumento.display().to_string(), meta.display().to_string(), fuori.display().to_string()];
            lancia(&c, &[], ferma, &mut |r| {
                if let Some(x) = percento_tsmuxer(r) {
                    parte(0.85 + x * 0.15);
                }
            })?;
        }
        let pieno = if o.formato.iso() {
            fs::metadata(&fuori).map(|m| m.len() > 0).unwrap_or(false)
        } else {
            fuori.join(if dvd { "VIDEO_TS" } else { "BDMV" }).is_dir()
        };
        if !pieno {
            return Err(tf("{0} non ha scritto niente", &[&nome_strumento]));
        }
        let ext = o.formato.estensione();
        let voluto = if ext.is_empty() { cartella.join(&nome) } else { cartella.join(format!("{nome}.{ext}")) };
        let finale: PathBuf = sicuro::nome_libero(&voluto, None);
        fs::rename(&fuori, &finale).map_err(|e| e.to_string())?;
        Ok(finale)
    })();
    let _ = fs::remove_dir_all(&lavoro);
    let finale = risultato?;
    parte(1.0);
    Ok(Esito { file: finale, ..Default::default() })
}
