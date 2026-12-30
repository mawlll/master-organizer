// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! League: la fine della partita. Due cose, solo col Remoto acceso:
//!
//! 1. un filo che legge da se' la partita (l'API di gioco resta accesa pochi secondi dopo la fine: se si aspetta che
//!    chieda il telefono l'esito si perde). Costo: un elenco dei processi ogni 5 secondi; in partita in piu' una
//!    richiesta a 127.0.0.1:2999 ogni 2 secondi;
//! 2. finita la partita, i numeri che stanno solo nella schermata finale del client (danni, oro, cure...), chiesti
//!    all'interfaccia locale del client con una sola GET. La parola d'ordine sta nel suo `lockfile`: resta in memoria
//!    il tempo della richiesta e non si scrive, non si registra, non si manda da nessuna parte fuori da 127.0.0.1.
//!
//! Degli altri giocatori restano campione, squadra e numeri: **mai i nomi**.

use std::time::{Duration, Instant};

use serde_json::Value;

use super::{negozio, partita, riepilogo};
use crate::base::Ferma;
use crate::remoto::protocollo::{GiocatoreLol, TabellaLol};

const IN_GIOCO: Duration = Duration::from_secs(2);
const FUORI: Duration = Duration::from_secs(5);
const GIOCO: &str = "League of Legends.exe";

/// Dal nome di Riot di una statistica al nostro.
const STATISTICHE: [(&str, &str); 22] = [
    ("LEVEL", "livello"),
    ("CHAMPIONS_KILLED", "kill"),
    ("NUM_DEATHS", "morti"),
    ("ASSISTS", "assist"),
    ("GOLD_EARNED", "oro"),
    ("TOTAL_DAMAGE_DEALT_TO_CHAMPIONS", "danni_campioni"),
    ("TOTAL_DAMAGE_DEALT", "danni_totali"),
    ("TOTAL_DAMAGE_TAKEN", "danni_subiti"),
    ("TOTAL_DAMAGE_SELF_MITIGATED", "mitigati"),
    ("TOTAL_DAMAGE_DEALT_TO_TURRETS", "danni_torri"),
    ("TOTAL_DAMAGE_DEALT_TO_OBJECTIVES", "danni_obiettivi"),
    ("TOTAL_HEAL", "cure"),
    ("VISION_SCORE", "visione"),
    ("WARD_PLACED", "ward_messi"),
    ("WARD_KILLED", "ward_tolti"),
    ("TURRETS_KILLED", "torri_distrutte"),
    ("LARGEST_KILLING_SPREE", "serie"),
    ("LARGEST_MULTI_KILL", "multi"),
    ("DOUBLE_KILLS", "doppie"),
    ("TRIPLE_KILLS", "triple"),
    ("QUADRA_KILLS", "quadruple"),
    ("PENTA_KILLS", "penta"),
];

/// Quello che la schermata finale del client aggiunge.
pub(super) struct Finale {
    pub tabella: TabellaLol,
    pub durata: i64,
    pub esito: &'static str,
}

/// La schermata finale del client, tradotta. `None` = non e' quella che ci si aspetta.
/// Scritto sulla forma nota di `eog-stats-block`, **mai provato su una risposta vera**: quello che manca non si mostra.
fn interpreta(v: &Value, campione: impl Fn(u32) -> (String, String)) -> Option<Finale> {
    let durata = v.get("gameLength").and_then(Value::as_i64)?;
    let mio = v.pointer("/localPlayer/puuid").and_then(Value::as_str).filter(|x| !x.is_empty());
    let mut giocatori = Vec::new();
    let mut esito = "";
    for squadra in v.get("teams").and_then(Value::as_array)?.iter().take(4) {
        let nostra = squadra.get("isPlayerTeam").and_then(Value::as_bool).unwrap_or(false);
        if nostra && let Some(vinta) = squadra.get("isWinningTeam").and_then(Value::as_bool) {
            esito = if vinta { "vinta" } else { "persa" };
        }
        for g in squadra.get("players").and_then(Value::as_array).into_iter().flatten().take(8) {
            let stat = |nome: &str| g.pointer(&format!("/stats/{nome}")).and_then(Value::as_f64).filter(|x| *x >= 0.0).map(|x| x.round() as i64);
            let mut voci: Vec<(String, i64)> = STATISTICHE.iter().filter_map(|(loro, nostro)| Some(((*nostro).to_string(), stat(loro)?))).collect();
            let minioni = [stat("MINIONS_KILLED"), stat("NEUTRAL_MINIONS_KILLED")];
            if minioni.iter().any(Option::is_some) {
                voci.push(("cs".into(), minioni.iter().flatten().sum()));
            }
            let numero = g.get("championId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            let (nome, eroe) = campione(numero);
            giocatori.push(GiocatoreLol {
                nostro: nostra,
                io: g.get("isLocalPlayer").and_then(Value::as_bool).unwrap_or(false)
                    || mio.is_some_and(|m| g.get("puuid").and_then(Value::as_str) == Some(m)),
                campione: nome,
                eroe,
                stat: voci,
                oggetti: g
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                    .filter(|n| (1..1_000_000).contains(n))
                    .take(8)
                    .map(|n| n.to_string())
                    .collect(),
                ..GiocatoreLol::default()
            });
        }
    }
    (!giocatori.is_empty()).then(|| Finale {
        tabella: TabellaLol { giocatori, dal_client: true, partita: v.get("gameId").and_then(Value::as_u64), ..TabellaLol::default() },
        durata,
        esito,
    })
}

/// (porta, parola d'ordine) dal `lockfile` del client: «nome:pid:porta:parola:https».
fn serratura() -> Option<(u16, String)> {
    let f = super::negozi::cartella_lol()?.join("lockfile");
    std::fs::metadata(&f).ok().filter(|m| m.is_file() && m.len() <= 512)?;
    let testo = std::fs::read_to_string(f).ok()?;
    let parti: Vec<&str> = testo.trim().split(':').collect();
    let [_, _, porta, parola, "https"] = parti.as_slice() else { return None };
    let porta = porta.parse().ok().filter(|p| *p > 0)?;
    (!parola.is_empty() && parola.len() <= 200 && parola.bytes().all(|b| b.is_ascii_graphic())).then(|| (porta, (*parola).to_string()))
}

/// Una GET sola, solo verso 127.0.0.1. Di un errore non si dice niente.
fn dal_client() -> Option<Value> {
    let (porta, parola) = serratura()?;
    // nei collaudi il server finto parla in chiaro
    let schema = crate::innesto!("giochi.lcu", String).unwrap_or_else(|| "https".into());
    let dove = format!("{schema}://127.0.0.1:{porta}/lol-end-of-game/v1/eog-stats-block");
    let chi = format!("Basic {}", negozio::base64(format!("riot:{parola}").as_bytes()));
    serde_json::from_slice(&partita::chiedi_al_client(&dove, Some(&chi))?).ok()
}

/// Se c'e' un riepilogo di League appena finito e ancora senza i numeri del client, li chiede.
fn completa() {
    let Some((id, orologio)) = riepilogo::da_completare(Instant::now()) else { return };
    let Some(v) = dal_client() else { return };
    let campioni = negozio::campioni_per_numero();
    let Some(f) = interpreta(&v, |n| campioni.get(&n).cloned().unwrap_or_default()) else { return };
    // il client puo' avere ancora quella della partita prima
    if f.durata + 30 >= orologio && f.durata <= orologio + 90 {
        riepilogo::completa(id, f);
    }
}

fn aspetta(ferma: &Ferma, quanto: Duration) {
    let fine = Instant::now() + quanto;
    while !ferma.richiesto() && Instant::now() < fine {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Il filo del Remoto: finche' non lo si ferma.
pub fn sorveglia(ferma: &Ferma) {
    while !ferma.richiesto() {
        let mut pausa = FUORI;
        if partita::accesa() {
            if !crate::processo::per_nome(&[GIOCO]).is_empty() {
                pausa = IN_GIOCO;
                riepilogo::letta_dal_filo(partita::di_league().as_ref());
            } else {
                // Dota manda da se'; senza niente di fresco il filo serve a salvare quella chiusa di colpo
                riepilogo::letta_dal_filo(partita::ultima_dota().as_ref());
            }
            completa();
        }
        aspetta(ferma, pausa);
    }
}

#[cfg(test)]
#[path = "finale_prove.rs"]
mod prove;
