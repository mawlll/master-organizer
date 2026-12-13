// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le tracce audio e i sottotitoli di un video: quali ci sono, quali si tengono, come si
//! chiamano, quale parte da sola e quali si copiano com'erano.

use std::path::Path;
use std::time::Duration;

use crate::processo;

/// Una traccia audio o sottotitolo dell'ingresso.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Flusso {
    /// 'a' = audio, 's' = sottotitoli
    pub tipo: char,
    /// il numero fra quelle del suo tipo (`0:a:N`)
    pub n: usize,
    pub codec: String,
    pub canali: Option<u32>,
    /// codice ISO 639-2 («ita»); vuoto = non si sa
    pub lingua: String,
    /// il nome che aveva gia'
    pub titolo: String,
}

/// Quello che si e' scelto per un file solo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scelta {
    /// le tracce audio da tenere (numeri `0:a:N`); None = tutte
    pub audio: Option<Vec<usize>>,
    /// i sottotitoli da tenere; None = tutti
    pub sottotitoli: Option<Vec<usize>>,
    /// la traccia audio che parte da sola (numero `0:a:N`); None = la prima nella lingua preferita
    pub predefinita: Option<usize>,
    /// il nome del file nuovo, senza estensione (episodi di una serie)
    pub nome: Option<String>,
}

/// I canali come si dicono: 8 -> «7.1», 6 -> «5.1», 2 -> «2.0».
pub fn canali_in_breve(n: u32) -> String {
    match n {
        6..=8 => format!("{}.1", n - 1),
        _ => format!("{n}.0"),
    }
}

/// Il codice a tre lettere della lingua del programma (quello che i video usano).
pub fn lingua_preferita(codice: &str) -> &'static [&'static str] {
    match codice.split(['_', '-']).next().unwrap_or_default() {
        "it" => &["ita"],
        "en" => &["eng"],
        "de" => &["deu", "ger"],
        "fr" => &["fra", "fre"],
        "es" => &["spa"],
        "pt" => &["por"],
        "nl" => &["nld", "dut"],
        "pl" => &["pol"],
        "ru" => &["rus"],
        "uk" => &["ukr"],
        "cs" => &["ces", "cze"],
        "sk" => &["slk", "slo"],
        "sv" => &["swe"],
        "da" => &["dan"],
        "no" | "nb" => &["nor", "nob"],
        "fi" => &["fin"],
        "el" => &["ell", "gre"],
        "tr" => &["tur"],
        "ro" => &["ron", "rum"],
        "hu" => &["hun"],
        "ja" => &["jpn"],
        "ko" => &["kor"],
        "zh" => &["zho", "chi"],
        "ar" => &["ara"],
        "he" => &["heb"],
        "hi" => &["hin"],
        _ => &[],
    }
}

/// Le tracce audio e i sottotitoli di `entrata`, nell'ordine di ffmpeg. `disco`: le lingue della
/// playlist di un Blu-ray per numero di traccia (PID), che i flussi non portano. Vuoto se ffprobe
/// non risponde.
pub fn flussi(ffprobe: &Path, entrata: &Path, disco: &[(u16, String)]) -> Vec<Flusso> {
    let comando = [
        ffprobe.display().to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-show_entries".to_string(),
        "stream=index,codec_name,codec_type,id,channels:stream_tags=language,title".to_string(),
        "-of".to_string(),
        "compact=p=0".to_string(),
        entrata.display().to_string(),
    ];
    let Ok(u) = processo::esegui_con(&comando, &processo::Opzioni { attesa: Some(Duration::from_secs(120)), ..Default::default() })
    else {
        return Vec::new();
    };
    let (mut audio, mut sotto) = (0usize, 0usize);
    let mut a = Vec::new();
    let mut visti = std::collections::HashSet::new();
    for riga in u.out.lines() {
        let campi: std::collections::HashMap<&str, &str> = riga.trim().split('|').filter_map(|c| c.split_once('=')).collect();
        // dei flussi MPEG ffprobe elenca le tracce due volte (nel programma e fuori)
        if !campi.get("index").is_some_and(|n| visti.insert(*n)) {
            continue;
        }
        let (tipo, n) = match campi.get("codec_type") {
            Some(&"audio") => ('a', &mut audio),
            Some(&"subtitle") => ('s', &mut sotto),
            _ => continue,
        };
        let pid = campi.get("id").and_then(|c| u16::from_str_radix(c.strip_prefix("0x")?, 16).ok());
        let testo = |k: &str| campi.get(k).map(|v| v.chars().filter(|c| !c.is_control()).take(80).collect::<String>()).unwrap_or_default();
        let dal_disco = pid.and_then(|pid| disco.iter().find(|(p, _)| *p == pid)).map(|(_, l)| l.clone());
        a.push(Flusso {
            tipo,
            n: *n,
            codec: testo("codec_name"),
            canali: campi.get("channels").and_then(|c| c.parse::<u32>().ok()).filter(|c| *c > 0),
            lingua: dal_disco.unwrap_or_else(|| testo("tag:language")),
            titolo: testo("tag:title"),
        });
        *n += 1;
    }
    a
}

/// Dove finiscono le tracce, per l'audio copiato com'era.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contenitore {
    Mp4,
    Mkv,
    Altro,
}

/// Cosa serve sapere per scrivere gli argomenti delle tracce.
#[derive(Debug, Clone, Copy)]
pub struct Regole<'a> {
    pub arrivo: Contenitore,
    /// scrivere lingua e nome di ogni traccia (titoli dei Blu-ray)
    pub nomi: bool,
    /// le lingue da far partire da sole, in ordine di preferenza
    pub preferite: &'a [&'a str],
    /// l'audio com'era, dove il contenitore lo tiene (se no si ricodifica)
    pub originale: bool,
    /// la prima traccia audio passa da un filtro (volume): non si puo' copiare
    pub filtro_sulla_prima: bool,
    /// il video si copia senza ricodificare: l'audio pure, tranne quello che il Matroska non tiene
    pub copia_tutto: bool,
}

/// L'MKV tiene tutto tranne l'LPCM dei dischi; l'MP4 pochi formati.
fn si_copia(arrivo: Contenitore, codec: &str) -> bool {
    match arrivo {
        Contenitore::Mkv => !matches!(codec, "pcm_bluray" | "pcm_dvd"),
        Contenitore::Mp4 => matches!(codec, "aac" | "ac3" | "eac3" | "mp3" | "alac"),
        Contenitore::Altro => false,
    }
}

/// Le mappe e gli argomenti per le tracce di un file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tracce {
    /// le `0:a:N` da prendere; None = tutte
    pub audio: Option<Vec<usize>>,
    pub sottotitoli: Option<Vec<usize>>,
    /// nomi, lingue, traccia predefinita, codec: vanno dopo le opzioni generali
    pub argomenti: Vec<String>,
}

/// Gli argomenti per le tracce di `flussi` secondo la scelta e le regole.
pub fn argomenti(flussi: &[Flusso], scelta: &Scelta, r: &Regole) -> Tracce {
    let tenute = |tipo: char, quali: &Option<Vec<usize>>| -> Vec<&Flusso> {
        flussi.iter().filter(|f| f.tipo == tipo && quali.as_ref().is_none_or(|q| q.contains(&f.n))).collect()
    };
    // ffprobe muto: non si sa niente, valgono i numeri scelti (mai un file senza audio)
    if flussi.is_empty() {
        return Tracce { audio: scelta.audio.clone(), sottotitoli: scelta.sottotitoli.clone(), argomenti: Vec::new() };
    }
    let mut audio = tenute('a', &scelta.audio);
    // nessuna delle scelte c'e' piu' (file cambiato): si tengono tutte, il video non resta muto
    let tutte_audio = audio.is_empty() && flussi.iter().any(|f| f.tipo == 'a');
    if tutte_audio {
        audio = tenute('a', &None);
    }
    let sotto = tenute('s', &scelta.sottotitoli);
    let mut a: Vec<String> = Vec::new();
    for (lettera, elenco) in [('a', &audio), ('s', &sotto)] {
        for (i, f) in elenco.iter().enumerate() {
            if !r.nomi {
                continue;
            }
            let mut nome = Vec::new();
            if !f.lingua.is_empty() {
                a.extend([format!("-metadata:s:{lettera}:{i}"), format!("language={}", f.lingua)]);
                nome.push(f.lingua.to_uppercase());
            }
            if lettera == 'a'
                && let Some(c) = f.canali
            {
                nome.push(canali_in_breve(c));
            }
            if !nome.is_empty() {
                a.extend([format!("-metadata:s:{lettera}:{i}"), format!("title={}", nome.join(" "))]);
            }
        }
    }
    // la traccia che parte: quella scelta, altrimenti la prima nella lingua preferita
    let predefinita = scelta
        .predefinita
        .and_then(|n| audio.iter().position(|f| f.n == n))
        .or_else(|| r.preferite.iter().find_map(|l| audio.iter().position(|f| f.lingua == *l)));
    if let Some(i) = predefinita
        && audio.len() > 1
    {
        a.extend(["-disposition:a".to_string(), "0".to_string(), format!("-disposition:a:{i}"), "default".to_string()]);
    }
    for (i, f) in audio.iter().enumerate() {
        let filtrata = i == 0 && r.filtro_sulla_prima;
        let codec = if r.copia_tutto {
            (!si_copia(Contenitore::Mkv, &f.codec)).then_some("flac")
        } else {
            (r.originale && !filtrata && si_copia(r.arrivo, &f.codec)).then_some("copy")
        };
        if let Some(c) = codec {
            a.extend([format!("-c:a:{i}"), c.to_string()]);
        }
    }
    let numeri = |scelte: &Option<Vec<usize>>, elenco: &[&Flusso]| scelte.as_ref().map(|_| elenco.iter().map(|f| f.n).collect());
    Tracce { audio: if tutte_audio { None } else { numeri(&scelta.audio, &audio) }, sottotitoli: numeri(&scelta.sottotitoli, &sotto), argomenti: a }
}
