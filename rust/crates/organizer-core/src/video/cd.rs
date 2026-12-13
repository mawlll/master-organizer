// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! CD audio e masterizzazione.
//!
//! - Importa: le tracce del CD in file, con cyanrip (Windows e Linux; lettura sicura con
//!   paranoia, controllo AccurateRip e nomi da MusicBrainz solo se chi usa il programma lo
//!   vuole: sono richieste in rete). Sul Mac il CD audio si apre gia' come cartella di file AIFF
//!   in `/Volumes`: basta convertirli.
//! - Prepara un CD audio: i file scelti diventano WAV 44,1 kHz 16 bit stereo numerati, con il
//!   foglio CUE, al massimo 80 minuti.
//! - Masterizza: un'immagine ISO (Windows: il masterizzatore del sistema; Mac: hdiutil;
//!   Linux: xorriso) o la cartella del CD audio (Mac: drutil; Linux: wodim).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Formato, durata, esegui_ffmpeg, s};
use crate::ambiente::{self, Sistema};
use crate::base::{Ferma, nome_provvisorio};
use crate::{processo, sicuro, t, tf};

/// La durata massima di un CD audio (80 minuti).
pub const CD_SECONDI: f64 = 80.0 * 60.0;

/// Il formato d'uscita di cyanrip per il formato scelto.
pub fn formato_cyanrip(f: Formato) -> &'static str {
    match f {
        Formato::Mp3 => "mp3",
        Formato::M4a => "aac_mp4",
        Formato::Opus => "opus",
        Formato::Ogg => "vorbis",
        Formato::Wav => "wav",
        _ => "flac",
    }
}

/// True se `unita` e' un lettore valido: «D:» su Windows, `/dev/...` altrove.
pub fn unita_valida(sistema: Sistema, unita: &str) -> bool {
    let u = unita.trim();
    match sistema {
        Sistema::Windows => {
            let b = u.as_bytes();
            b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
        }
        // solo i lettori ottici, mai un disco fisso (/dev/sda, /dev/nvme0n1)
        _ => {
            let Some(nome) = u.strip_prefix("/dev/") else { return false };
            ["sr", "cdrom", "dvd", "cdrw", "dvdrw", "scd"].iter().any(|p| {
                nome.strip_prefix(p).is_some_and(|resto| resto.chars().all(|c| c.is_ascii_digit()))
            }) || (nome.starts_with("disk") && nome[4..].chars().all(|c| c.is_ascii_digit()) && nome.len() > 4)
        }
    }
}

/// Il lettore proposto: «D:» su Windows, `/dev/sr0` su Linux, `/dev/disk2` sul Mac (non usato).
pub fn unita_predefinita() -> &'static str {
    match ambiente::sistema() {
        Sistema::Windows => "D:",
        Sistema::Mac => "/dev/disk2",
        Sistema::Linux => "/dev/sr0",
    }
}

/// Il comando di cyanrip. Senza `in_rete` niente MusicBrainz, AccurateRip ne' copertine.
pub fn comando_importa(cyanrip: &Path, unita: &str, f: Formato, in_rete: bool) -> Vec<String> {
    let mut c = vec![cyanrip.display().to_string(), "-d".into(), unita.trim().to_string(), "-o".into(), formato_cyanrip(f).into()];
    if !in_rete {
        c.extend(s(&["-N", "-A", "-U"]));
    }
    // nomi di file sicuri su ogni sistema
    c.extend(s(&["-T", "os_unicode"]));
    c
}

/// La percentuale in una riga di cyanrip («... 45.12%»), se c'e'.
pub fn percento(riga: &str) -> Option<f64> {
    let fine = riga.rfind('%')?;
    // il carattere prima delle cifre puo' essere di piu' byte (un titolo non latino)
    let prima = riga[..fine].char_indices().rev().find(|(_, c)| !(c.is_ascii_digit() || *c == '.'));
    let inizio = prima.map_or(0, |(i, c)| i + c.len_utf8());
    riga[inizio..fine].parse::<f64>().ok().filter(|p| (0.0..=100.0).contains(p)).map(|p| p / 100.0)
}

/// Importa il CD nella `cartella` (cyanrip ci crea la cartella dell'album).
pub fn importa(
    cyanrip: &Path,
    unita: &str,
    cartella: &Path,
    f: Formato,
    in_rete: bool,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<(), String> {
    if !unita_valida(ambiente::sistema(), unita) {
        return Err(tf("Lettore non valido: {0}", &[&unita.chars().filter(|c| !c.is_control()).take(40).collect::<String>()]));
    }
    fs::create_dir_all(cartella).map_err(|e| e.to_string())?;
    let c = comando_importa(cyanrip, unita, f, in_rete);
    let esito = processo::esegui_a_righe_in(&c, &[], Some(cartella), &|| ferma.richiesto(), &mut |r| {
        if let Some(p) = percento(r) {
            parte(p);
        }
    });
    match esito {
        Ok(u) if u.riuscito() => Ok(()),
        Ok(u) => {
            let testo = format!("{}\n{}", u.out, u.err);
            // lettore vuoto, inesistente o disco che non e' un CD audio: cyanrip legge un indice assurdo
            if testo.contains("Invalid number of tracks") || testo.contains("read_toc") {
                return Err(tf("Nessun CD audio leggibile nel lettore {0}.", &[&unita.trim()]));
            }
            let r = testo.lines().rev().find(|r| !r.trim().is_empty()).unwrap_or_default();
            Err(format!("cyanrip: {}", r.chars().filter(|c| !c.is_control()).take(300).collect::<String>()))
        }
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(t("fermato dall'utente")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(tf("{0} non trovato", &[&"cyanrip"])),
        Err(e) => Err(e.to_string()),
    }
}

/// Il foglio CUE del CD audio: una traccia per file WAV.
pub fn foglio_cue(file: &[String]) -> String {
    let mut c = String::from("PERFORMER \"Master Organizer\"\nTITLE \"CD audio\"\n");
    for (i, f) in file.iter().enumerate() {
        let f = f.replace('"', "'");
        c.push_str(&format!("FILE \"{f}\" WAVE\n  TRACK {:02} AUDIO\n    INDEX 01 00:00:00\n", i + 1));
    }
    c
}

/// Il nome di una traccia del CD: «01 - nome.wav» (solo caratteri che vanno bene ovunque).
pub fn nome_traccia(n: usize, originale: &Path) -> String {
    let base = originale.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let pulito: String = base
        .chars()
        .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .take(80)
        .collect();
    format!("{n:02} - {}.wav", pulito.trim())
}

/// Prepara la cartella del CD audio (WAV + CUE) da `lista`, nell'ordine dato.
pub fn prepara(
    ffmpeg: &Path,
    ffprobe: Option<&Path>,
    lista: &[PathBuf],
    cartella: &Path,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<PathBuf, String> {
    if lista.is_empty() {
        return Err(t("Niente di spuntato."));
    }
    if lista.len() > 99 {
        return Err(t("Un CD audio ha al massimo 99 tracce."));
    }
    let durate: Vec<Option<f64>> = lista.iter().map(|f| ffprobe.and_then(|p| durata(p, f))).collect();
    let totale: f64 = durate.iter().flatten().sum();
    if totale > CD_SECONDI {
        return Err(tf("Troppa musica per un CD: {0} minuti su 80.", &[&((totale / 60.0).ceil() as u64)]));
    }
    fs::create_dir_all(cartella).map_err(|e| e.to_string())?;
    let lavoro = nome_provvisorio(cartella, "-cd");
    fs::create_dir(&lavoro).map_err(|e| e.to_string())?;
    let risultato = (|| -> Result<PathBuf, String> {
        let mut nomi = Vec::new();
        let n = lista.len() as f64;
        for (i, f) in lista.iter().enumerate() {
            let nome = nome_traccia(i + 1, f);
            let uscita = lavoro.join(&nome);
            let mut c = vec![ffmpeg.display().to_string()];
            c.extend(s(&["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1", "-i"]));
            c.push(f.display().to_string());
            c.extend(s(&["-map", "0:a:0", "-vn", "-sn", "-ar", "44100", "-ac", "2", "-c:a", "pcm_s16le"]));
            c.push(uscita.display().to_string());
            let k = i as f64;
            esegui_ffmpeg(&c, &uscita, durate[i], ferma, &|x| parte((k + x) / n)).map_err(|e| {
                format!("{}: {e}", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            })?;
            nomi.push(nome);
        }
        // con il BOM i programmi di Windows leggono bene anche i nomi accentati
        fs::write(lavoro.join("CD.cue"), format!("\u{feff}{}", foglio_cue(&nomi))).map_err(|e| e.to_string())?;
        let finale = sicuro::nome_libero(&cartella.join(t("CD audio")), None);
        fs::rename(&lavoro, &finale).map_err(|e| e.to_string())?;
        Ok(finale)
    })();
    if risultato.is_err() {
        let _ = fs::remove_dir_all(&lavoro);
    }
    let finale = risultato?;
    parte(1.0);
    Ok(finale)
}

/// Il comando che masterizza un'immagine ISO.
pub fn comando_iso(sistema: Sistema, iso: &Path, unita: &str, xorriso: Option<&Path>) -> Option<Vec<String>> {
    let i = iso.display().to_string();
    let u = unita.trim().to_string();
    match sistema {
        // il masterizzatore di Windows: si apre e parte da solo (/Q)
        Sistema::Windows => Some(vec!["isoburn.exe".into(), "/Q".into(), u, i]),
        Sistema::Mac => Some(vec!["hdiutil".into(), "burn".into(), i]),
        Sistema::Linux => {
            Some(vec![xorriso?.display().to_string(), "-as".into(), "cdrecord".into(), "-v".into(), format!("dev={u}"), "-eject".into(), i])
        }
    }
}

/// Il comando che masterizza la cartella di un CD audio (i WAV, nell'ordine dei nomi).
/// None su Windows: il sistema non ha un comando per i CD audio.
pub fn comando_audio(sistema: Sistema, cartella: &Path, unita: &str, wodim: Option<&Path>) -> Option<Vec<String>> {
    match sistema {
        Sistema::Windows => None,
        Sistema::Mac => Some(vec!["drutil".into(), "burn".into(), "-audio".into(), cartella.display().to_string()]),
        Sistema::Linux => {
            let mut wav: Vec<PathBuf> = fs::read_dir(cartella)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")))
                .collect();
            wav.sort();
            let mut c = vec![wodim?.display().to_string(), "-v".into(), format!("dev={}", unita.trim()), "-audio".into(), "-pad".into(), "-eject".into()];
            c.extend(wav.iter().map(|p| p.display().to_string()));
            Some(c)
        }
    }
}

/// Masterizza `cosa`: un'immagine ISO o la cartella di un CD audio.
pub fn masterizza(
    cosa: &Path,
    unita: &str,
    xorriso: Option<&Path>,
    wodim: Option<&Path>,
    ferma: &Ferma,
) -> Result<(), String> {
    let sistema = ambiente::sistema();
    if sistema != Sistema::Mac && !unita_valida(sistema, unita) {
        return Err(tf("Lettore non valido: {0}", &[&unita.chars().filter(|c| !c.is_control()).take(40).collect::<String>()]));
    }
    let comando = if cosa.is_dir() {
        comando_audio(sistema, cosa, unita, wodim).ok_or_else(|| {
            if sistema == Sistema::Windows {
                t("Windows non sa masterizzare un CD audio da solo: apri il file CD.cue con un programma di masterizzazione.")
            } else {
                tf("Serve {0}: installalo da questa sezione.", &[&"wodim"])
            }
        })?
    } else {
        comando_iso(sistema, cosa, unita, xorriso).ok_or_else(|| tf("Serve {0}: installalo da questa sezione.", &[&"xorriso"]))?
    };
    match processo::esegui_a_righe(&comando, &|| ferma.richiesto(), &mut |_| {}) {
        Ok(u) if u.riuscito() => Ok(()),
        Ok(u) => {
            let testo = format!("{}\n{}", u.out, u.err);
            let r = testo.lines().rev().find(|r| !r.trim().is_empty()).unwrap_or_default();
            Err(r.chars().filter(|c| !c.is_control()).take(300).collect())
        }
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(t("fermato dall'utente")),
        Err(e) => Err(e.to_string()),
    }
}
