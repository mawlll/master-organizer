// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Per i collaudi: un finto Stuttometer, che e' lo stesso programma dei collaudi rilanciato con un
//! collaudo solo ([`fai`]). Scrive il file della sessione come quello vero e si ferma con Ctrl+Interr.

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;

use super::ComandoFinto;
use crate::prova::Prova;

const ARGOMENTI: &str = "ORGANIZER_SCATTI_ARGOMENTI";
const MODO: &str = "ORGANIZER_SCATTI_MODO";

/// Un rapporto come quelli di Stuttometer 0.16 (i campi che si leggono, e qualcuno in piu').
pub fn rapporto(ipotesi: &str, ms: f64, origine: &str, contesto: &str) -> String {
    json!({"type": "report", "report": {
        "schema_version": "1.6", "timestamp_utc": "2026-12-23T20:04:35.123Z",
        "trigger": {"source": origine, "reason": "RELATIVE_SPIKE", "target_pid": 1001, "target_process": "gioco.exe", "duration_ms": ms, "glitch_count": 0},
        "attribution": {"tag": "EXTERNAL_CONTENTION", "pid": 1002, "process": "copiatore.exe"},
        "diagnoses": [
            {"rank": 1, "hypothesis": ipotesi, "confidence": 0.87, "summary": "Driver nvlddmkm.sys executed a single DPC", "factors": {},
             "evidence": [{"event_type": "DPC", "driver_module": "nvlddmkm.sys", "duration_us": 9000, "cpu_core": 2, "pid": 0}]},
            {"rank": 2, "hypothesis": "insufficient_evidence", "confidence": 0.1, "summary": "", "evidence": []}],
        "frame_timeline": [{"frame_index": 1, "duration_ms": 6.9}],
        "event_context": {"classification": contesto, "confidence": 0.5}
    }})
    .to_string()
}

/// Da qui in poi [`super::Registrazione::avvia`] lancia il finto; `collaudo` = il nome intero del collaudo
/// `#[ignore]` che chiama [`fai`]. `modo`: vuoto, `sordo` (non si ferma), `rotto` (esce con un errore),
/// `pieno` (arrivato al tetto, finisce da solo).
pub fn innesta(p: &Prova, collaudo: &'static str, modo: &'static str) {
    let finto: ComandoFinto = Arc::new(move |argomenti: &[String]| {
        let mut c = Command::new(std::env::current_exe().unwrap_or_default());
        c.args(["--exact", collaudo, "--ignored", "--nocapture"]);
        c.env(ARGOMENTI, json!(argomenti).to_string()).env(MODO, modo);
        c
    });
    p.innesta("scatti.comando", finto);
    p.innesta("scatti.admin", true);
}

static BASTA: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn basta(_evento: u32) -> i32 {
    BASTA.store(true, Ordering::SeqCst);
    1
}

/// Il finto programma. Lanciato per sbaglio con gli altri collaudi non fa niente.
#[allow(clippy::unwrap_used)]
pub fn fai() {
    let Some(argomenti) = crate::ambiente::variabile_piena(ARGOMENTI) else { return };
    let argomenti: Vec<String> = serde_json::from_str(&argomenti).unwrap();
    let modo = crate::ambiente::variabile_piena(MODO).unwrap_or_default();
    let dato = |nome: &str| argomenti.iter().find_map(|a| a.strip_prefix(nome).map(str::to_string));
    if modo == "rotto" {
        eprintln!("warn: [STUTTOMETER] qualcosa\nerror: [STUTTOMETER] Failed to start ETW sessions. (Kernel: access denied)");
        std::process::exit(1);
    }
    #[cfg(windows)]
    // SAFETY: il gestore e' una funzione che vive quanto il programma
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(basta), 1);
    }
    let mut f = std::fs::File::create(PathBuf::from(dato("--session-file=").unwrap())).unwrap();
    writeln!(f, "{}", json!({"type": "header", "bundle_schema": "1.0", "argomenti": argomenti})).unwrap();
    eprintln!("warn: [STUTTOMETER] Running in DEGRADED USER-ONLY mode (Kernel ETW session unavailable).");
    for r in [
        rapporto("dpc_isr_spike", 48.25, "DXGI_PRESENT_STUTTER", "GAMEPLAY"),
        rapporto("disk_io_stall", 210.0, "DXGI_PRESENT_STUTTER", "LOADING_SCREEN"),
        rapporto("dpc_isr_spike", 31.0, "KERNEL_FRAME_STALL", "UNCLASSIFIED"),
    ] {
        writeln!(f, "{r}").unwrap();
    }
    let da = std::time::Instant::now();
    while modo != "pieno" && (modo == "sordo" || !BASTA.load(Ordering::SeqCst)) && da.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(20));
    }
    writeln!(f, "{}", rapporto("context_switch_interference", 0.0, "AUDIO_GLITCH", "")).unwrap();
    writeln!(f, "{}", json!({"type": "summary", "reports_total": 4, "duration_ms": 1.0})).unwrap();
}
