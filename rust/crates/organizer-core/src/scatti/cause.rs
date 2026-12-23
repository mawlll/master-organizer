// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le cause che Stuttometer sa riconoscere, in parole semplici.

use std::collections::HashMap;

use super::{Genere, Scatto};
use crate::lingua::segna;

/// Una causa: come si chiama e cosa si puo' fare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Causa {
    pub nome: &'static str,
    pub consiglio: &'static str,
}

impl Genere {
    pub fn testo(self) -> &'static str {
        match self {
            Genere::Fermo => segna("immagine ferma"),
            Genere::Irregolare => segna("fotogrammi irregolari"),
            Genere::Desktop => segna("ritardo del desktop"),
            Genere::Audio => segna("salto dell'audio"),
        }
    }
}

const NON_TROVATA: Causa = Causa {
    nome: segna("Causa non trovata"),
    consiglio: segna("Uno scatto solo dice poco: registra una partita intera e guarda la causa che torna più spesso."),
};

/// La causa con quella chiave (le ipotesi di Stuttometer 0.16); una che non si conosce = non trovata.
pub fn causa(chiave: &str) -> Causa {
    let (nome, consiglio) = match chiave {
        "dpc_isr_spike" => (
            segna("Un driver ha tenuto occupato il processore"),
            segna("Aggiorna il driver indicato (scheda video, rete, audio). Se è cominciato dopo un aggiornamento, torna alla versione di prima."),
        ),
        "disk_io_stall" => (
            segna("Il disco ha risposto in ritardo"),
            segna("Metti il gioco su un SSD e chiudi copie e scaricamenti in corso. In «Salute dei dischi» guarda se il disco sta bene."),
        ),
        "context_switch_interference" => (
            segna("Un altro programma ha preso il posto del gioco sul processore"),
            segna("Chiudi i programmi che lavorano in sottofondo, a cominciare da quello indicato."),
        ),
        "gpu_pipeline_stall" => (
            segna("La scheda video non ha finito in tempo"),
            segna("Abbassa risoluzione, ombre o ray tracing e aggiorna il driver della scheda video."),
        ),
        "dwm_compositor_stall" => (
            segna("Il desktop di Windows ha ritardato l'immagine"),
            segna("Prova il gioco a schermo intero e spegni sovrimpressioni e registrazioni dello schermo."),
        ),
        "page_fault_stall" => (
            segna("Dati ripresi dal disco invece che dalla memoria"),
            segna("La memoria è quasi piena o il disco è lento: chiudi altri programmi e metti il gioco su un SSD."),
        ),
        "thermal_throttle" => (
            segna("Il processore ha rallentato per il caldo"),
            segna("Pulisci ventole e filtri e guarda le temperature in «Monitor hardware»."),
        ),
        "antimalware_interference" => (
            segna("L'antivirus stava controllando dei file"),
            segna("Non spegnerlo. Se gira un controllo completo, aspetta che finisca o spostalo a un'ora in cui non giochi."),
        ),
        "d3d12_shader_pso_compilation_stall" => (
            segna("Il gioco stava preparando gli effetti grafici (shader)"),
            segna("Di solito passa dopo qualche partita. Se il gioco può preparare gli shader all'avvio, lascialo finire."),
        ),
        "vram_exhaustion_paging_stall" => (
            segna("La memoria della scheda video è piena"),
            segna("Abbassa la qualità delle texture o la risoluzione e chiudi browser e altri programmi che usano la scheda video."),
        ),
        "virtual_memory_allocation_stall" => (
            segna("Il gioco ha chiesto molta memoria in una volta"),
            segna("Chiudi altri programmi. Se capita sempre nello stesso punto, è il gioco."),
        ),
        "low_memory_working_set_trim_stall" => (
            segna("La memoria del computer è quasi finita"),
            segna("Chiudi altri programmi, il browser per primo, o aggiungi memoria."),
        ),
        "physical_memory_allocation_latency" => (
            segna("Windows ci ha messo troppo a trovare memoria libera"),
            segna("Riavvia il computer prima di giocare e chiudi altri programmi."),
        ),
        "frame_pacing_judder" => (
            segna("I fotogrammi arrivano a intervalli irregolari"),
            segna("Accendi G-Sync o FreeSync, o limita i fotogrammi al secondo a un numero che il computer regge sempre."),
        ),
        "unprofiled_hardware_or_smi_stall" => (
            segna("Un blocco dell'hardware o del BIOS"),
            segna("Aggiorna BIOS e driver dal sito del produttore e togli l'overclock, se c'è."),
        ),
        _ => return NON_TROVATA,
    };
    Causa { nome, consiglio }
}

/// Quante volte ogni causa e quanti millisecondi in tutto, dalla piu' frequente. I caricamenti non
/// contano; le cause che non si conoscono sono una sola.
pub fn piu_frequenti<'a>(scatti: impl Iterator<Item = &'a Scatto>) -> Vec<(Causa, usize, f64)> {
    let mut conti: HashMap<&'static str, (Causa, usize, f64)> = HashMap::new();
    for s in scatti.filter(|s| !s.caricamento) {
        let c = causa(&s.causa);
        let voce = conti.entry(c.nome).or_insert((c, 0, 0.0));
        (voce.1, voce.2) = (voce.1 + 1, voce.2 + s.ms);
    }
    let mut out: Vec<_> = conti.into_values().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.total_cmp(&a.2)).then(a.0.nome.cmp(b.0.nome)));
    out
}
