// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Analisi (`SchedaAnalisi`): spazio per estensione e file piu' grandi, con esportazione CSV.

use std::path::Path;

use egui::Ui;
use organizer_core::analisi as an;
use organizer_core::{t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag, salva_file};

pub struct Analisi {
    pub campi: Campi,
    pub tab: Tabella<()>,
    pub risultato: Option<an::Analisi>,
}

impl Default for Analisi {
    fn default() -> Self {
        Analisi {
            campi: Campi::nuovi().con_testo("cartella", ""),
            tab: Tabella::new(&["estensione / file", "quanti", "peso"], &[640.0, 90.0, 110.0]),
            risultato: None,
        }
    }
}

impl Analisi {
    pub fn analizza(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        f.in_fondo::<Analisi, an::Analisi>(
            &t("Analisi"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                Ok(an::analizza(&c, Some(ferma), Some(&g), 50))
            },
            |s, r, f| {
                s.tab.svuota(f, s.campi.firma());
                let blocco = Come::default().bloccato(true);
                for (e, n, b) in &r.estensioni {
                    s.tab.aggiungi((), vec![e.clone(), n.to_string(), an::misura(*b as f64)], blocco);
                }
                s.tab.aggiungi(
                    (),
                    vec![t("--- file più grandi ---"), String::new(), String::new()],
                    blocco.tag(Tag::Spento),
                );
                for (b, p) in &r.grandi {
                    s.tab.aggiungi((), vec![p.display().to_string(), String::new(), an::misura(*b as f64)], blocco);
                }
                f.stato(tf("{0} file, {1}.", &[&r.file, &an::misura(r.byte as f64)]));
                s.risultato = Some(r);
            },
        );
    }

    pub fn esporta(&mut self, f: &mut Finestra) {
        let Some(r) = &self.risultato else { return };
        let nome = format!("analysis_{}.csv", chrono::Local::now().format("%Y%m%d"));
        let Some(file) = salva_file(&nome, "CSV", "csv") else { return };
        match an::esporta_csv(r, &file) {
            Ok(_) => f.stato(tf("Salvato: {0}", &[&file.display()])),
            Err(e) => f.mostra_errore(&t("Esporta CSV"), e),
        }
    }
}

impl Scheda for Analisi {
    fn titolo(&self) -> &'static str {
        "Analisi"
    }

    fn sezione(&self) -> &'static str {
        "Analisi"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia ricerca", "Esporta CSV"], true) {
            Some(0) => self.analizza(f),
            Some(1) => self.esporta(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/analisi.rs"]
mod prove;
