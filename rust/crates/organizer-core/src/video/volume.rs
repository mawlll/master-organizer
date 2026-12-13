// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Volume uniforme (EBU R128, il filtro `loudnorm` di ffmpeg) in due passaggi: prima si
//! misura il file intero, poi si converte coi valori misurati (`linear=true`: il volume si
//! sposta tutto insieme, senza comprimere la dinamica). `loudnorm` lavora a 192 kHz: dopo si
//! torna alla frequenza dell'originale (48 kHz al massimo per i formati con perdita, sempre 48
//! kHz per Opus).

use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::base::Ferma;
use crate::{processo, t};

/// Il livello voluto: -16 LUFS integrati (musica e podcast), picco -1,5 dBTP.
pub const OBIETTIVO: &str = "I=-16:TP=-1.5:LRA=11";

/// I valori misurati dal primo passaggio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Misura {
    pub i: f64,
    pub tp: f64,
    pub lra: f64,
    pub soglia: f64,
    pub scarto: f64,
}

/// Il comando del primo passaggio: misura la traccia audio `traccia` (`0:a:N`), non scrive niente.
pub fn comando_misura(ffmpeg: &Path, entrata: &Path, traccia: usize) -> Vec<String> {
    [
        ffmpeg.display().to_string(),
        "-hide_banner".to_string(),
        "-nostdin".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-i".to_string(),
        entrata.display().to_string(),
        "-map".to_string(),
        format!("0:a:{traccia}"),
        "-vn".to_string(),
        "-sn".to_string(),
        "-af".to_string(),
        format!("loudnorm={OBIETTIVO}:print_format=json"),
        "-f".to_string(),
        "null".to_string(),
        "-".to_string(),
    ]
    .to_vec()
}

/// Dal testo di ffmpeg l'ultimo blocco JSON di `loudnorm`; None se manca o non ha senso
/// (silenzio: `-inf`).
pub fn leggi(testo: &str) -> Option<Misura> {
    let inizio = testo.rfind('{')?;
    let fine = inizio + testo.get(inizio..)?.find('}')?;
    let v: Value = serde_json::from_str(testo.get(inizio..=fine)?).ok()?;
    let n = |k: &str| -> Option<f64> {
        let x: f64 = v.get(k)?.as_str()?.trim().parse().ok()?;
        (x.is_finite() && x.abs() < 1000.0).then_some(x)
    };
    Some(Misura {
        i: n("input_i")?,
        tp: n("input_tp")?,
        lra: n("input_lra")?,
        soglia: n("input_thresh")?,
        scarto: n("target_offset")?,
    })
}

/// Il filtro del secondo passaggio, gia' con il ritorno a `frequenza`.
pub fn filtro(m: &Misura, frequenza: u32) -> String {
    format!(
        "loudnorm={OBIETTIVO}:measured_I={:.2}:measured_TP={:.2}:measured_LRA={:.2}:measured_thresh={:.2}:offset={:.2}:linear=true,aresample={frequenza}",
        m.i, m.tp, m.lra, m.soglia, m.scarto
    )
}

/// La frequenza del primo audio letta da ffprobe; None se non si sa.
pub fn frequenza(ffprobe: &Path, entrata: &Path) -> Option<u32> {
    let comando = [
        ffprobe.display().to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-select_streams".to_string(),
        "a:0".to_string(),
        "-show_entries".to_string(),
        "stream=sample_rate".to_string(),
        "-of".to_string(),
        "default=noprint_wrappers=1:nokey=1".to_string(),
        entrata.display().to_string(),
    ];
    let u = processo::esegui_con(&comando, &processo::Opzioni { attesa: Some(Duration::from_secs(60)), ..Default::default() })
        .ok()?;
    let f: u32 = u.out.lines().next()?.trim().parse().ok()?;
    (8000..=384_000).contains(&f).then_some(f)
}

/// La frequenza di arrivo: quella dell'originale (48 kHz se non si sa), al massimo 48 kHz se
/// `con_perdita` (MP3 e AAC non vanno oltre), sempre 48 kHz se `opus`.
pub fn frequenza_arrivo(originale: Option<u32>, con_perdita: bool, opus: bool) -> u32 {
    if opus {
        return 48_000;
    }
    let f = originale.unwrap_or(48_000);
    if con_perdita { f.min(48_000) } else { f }
}

/// Primo passaggio. Ok(None) = niente audio o silenzio (si converte senza toccare il volume);
/// Err solo se chi usa il programma ferma. `parte(0..=1)` se la durata si sa.
pub fn misura(
    ffmpeg: &Path,
    entrata: &Path,
    traccia: usize,
    durata: Option<f64>,
    ferma: &Ferma,
    parte: &dyn Fn(f64),
) -> Result<Option<Misura>, String> {
    let esito = processo::esegui_a_righe(&comando_misura(ffmpeg, entrata, traccia), &|| ferma.richiesto(), &mut |riga| {
        if let (Some(fatti), Some(tot)) = (super::secondi_da_riga(riga), durata) {
            parte((fatti / tot).clamp(0.0, 1.0));
        }
    });
    match esito {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(t("fermato dall'utente")),
        Err(_) => Ok(None),
        Ok(u) if !u.riuscito() => Ok(None),
        Ok(u) => Ok(leggi(&u.err)),
    }
}
