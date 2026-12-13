// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Temporanei e cache: quanto occupano i file che i programmi si rifanno da soli, e la pulizia di
//! quelli spuntati.

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::temporanei::{self, Posto, Pulito};
use organizer_core::{t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

pub struct Temporanei {
    /// nome del posto e peso
    pub tab: Tabella<(String, u64)>,
}

impl Default for Temporanei {
    fn default() -> Self {
        Temporanei { tab: Tabella::new(&["cosa", "dimensione", "file", "cosa succede a toglierlo"], &[300.0, 100.0, 80.0, 460.0]) }
    }
}

impl Temporanei {
    pub fn misura(&mut self, f: &mut Finestra) {
        f.in_fondo::<Temporanei, Vec<Posto>>(
            &t("Temporanei e cache"),
            true,
            |ferma, av| {
                let g = av.come_fn();
                temporanei::misura(ferma, Some(&g))
            },
            |s, posti, f| {
                s.tab.svuota(f, Vec::new());
                let totale: u64 = posti.iter().map(|p| p.byte).sum();
                for p in posti {
                    let valori = vec![p.nome.clone(), misura(p.byte as f64), p.file.to_string(), p.effetto];
                    s.tab.aggiungi((p.nome, p.byte), valori, Come::default().attivo(p.consigliato));
                }
                f.stato(tf("Si possono liberare fino a {0}.", &[&misura(totale as f64)]));
            },
        );
    }

    pub fn pulisci(&mut self, f: &mut Finestra) {
        let scelti: Vec<(String, u64)> = self.tab.scelti(f, &Vec::new()).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let totale: u64 = scelti.iter().map(|s| s.1).sum();
        let nomi: Vec<String> = scelti.into_iter().map(|s| s.0).collect();
        let domanda = tf(
            "Togliere per sempre questi file (circa {0})?\n{1}\n\nNon passano dal Cestino. Chiudi prima i programmi interessati.",
            &[&misura(totale as f64), &nomi.join("\n")],
        );
        f.chiedi::<Temporanei>(&t("Temporanei e cache"), domanda, move |_, f| {
            f.in_fondo::<Temporanei, Pulito>(
                &t("Temporanei e cache"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(temporanei::pulisci(&nomi, ferma, Some(&g)))
                },
                |s, r, f| {
                    s.tab.svuota(f, Vec::new());
                    f.stato(tf("Liberati {0}: {1} file tolti, {2} in uso e rimasti.", &[&misura(r.byte as f64), &r.file, &r.saltati]));
                },
            );
        });
        f.segna_irreversibile();
    }
}

impl Scheda for Temporanei {
    fn titolo(&self) -> &'static str {
        "Temporanei e cache"
    }

    fn sezione(&self) -> &'static str {
        "Temporanei"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("Solo file che i programmi si rifanno da soli. Documenti, password, cronologia e preferiti non si toccano.")).color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia ricerca", "Pulisci gli spuntati"], true) {
            Some(0) => self.misura(f),
            Some(1) => self.pulisci(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/temporanei.rs"]
mod prove;
