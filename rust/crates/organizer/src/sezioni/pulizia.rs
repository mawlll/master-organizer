// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pulizia (`SchedaPulizia`): tieni solo certe estensioni, file fra due date o cartelle vuote.
//! Tutto va nel Cestino, niente cancellato per sempre.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::{pulizia, t, tf};

use crate::campi::{Campi, data_it, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::sezioni::integrita::{elimina_per_sempre, stato_cestino};
use crate::tabella::{Come, Tabella};

pub const MODI: [&str; 3] = ["tieni solo queste estensioni", "file modificati fra due date", "cartelle vuote"];

pub struct Pulizia {
    pub campi: Campi,
    pub tab: Tabella<PathBuf>,
}

impl Default for Pulizia {
    fn default() -> Self {
        let oggi = chrono::Local::now().format("%d/%m/%Y").to_string();
        Pulizia {
            campi: Campi::nuovi()
                .con_scelta("modo", &MODI)
                .con_testo("cartella", "")
                .con_testo("est", "pdf, epub")
                .con_testo("da", "")
                .con_testo("a", &oggi)
                .con_spunta("sotto", true)
                // preimpostazioni e profili la tengono, la chiusura no
                .non_ricordare(&["a"]),
            tab: Tabella::new(&["percorso", "dimensione", "modificato"], &[640.0, 90.0, 140.0]),
        }
    }
}

impl Pulizia {
    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let (modo, est, sotto) =
            (self.campi.indice("modo"), lista_est(&self.campi.testo("est")), self.campi.spunta("sotto"));
        let date = if modo == 1 {
            match (data_it(&self.campi.testo("da")), data_it(&self.campi.testo("a"))) {
                (Ok(da), Ok(a)) => Some((da, a)),
                (Err(e), _) | (_, Err(e)) => {
                    f.attenzione("Master Organizer", e.to_string());
                    return;
                }
            }
        } else {
            None
        };
        f.in_fondo::<Pulizia, Vec<PathBuf>>(
            &t("Anteprima pulizia"),
            false,
            move |_, _| match (modo, date) {
                (0, _) => pulizia::piano_tieni_solo(&c, &est, sotto),
                (_, Some((da, a))) => pulizia::piano_per_data(&c, da, a, &est, sotto),
                _ => Ok(pulizia::piano_cartelle_vuote(&c)),
            },
            |s, lista, f| {
                s.tab.svuota(f, s.campi.firma());
                let mut spariti = 0usize;
                let totale = lista.len();
                for p in lista {
                    // sparito fra la ricerca e l'elenco: non si propone
                    let Ok(m) = std::fs::metadata(&p) else {
                        spariti += 1;
                        continue;
                    };
                    let dim = if m.is_dir() { String::new() } else { misura(m.len() as f64) };
                    let quando = m
                        .modified()
                        .map(|x| chrono::DateTime::<chrono::Local>::from(x).format("%d/%m/%Y %H:%M").to_string())
                        .unwrap_or_default();
                    let testo = p.display().to_string();
                    s.tab.aggiungi(p, vec![testo, dim, quando], Come::default());
                }
                let mut stato = tf("{0} elementi da mandare al Cestino.", &[&(totale - spariti)]);
                if spariti > 0 {
                    stato.push_str(&tf(" {0} spariti nel frattempo.", &[&spariti]));
                }
                f.stato(stato);
            },
        );
    }

    pub fn elimina(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        elimina_per_sempre::<Pulizia>(f, "Pulizia", lista, |s, f| s.anteprima(f));
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if lista.is_empty() {
            return;
        }
        f.chiedi::<Pulizia>(&t("Pulizia"), tf("Mandare al Cestino {0} elementi?", &[&lista.len()]), move |_, f| {
            f.in_fondo::<Pulizia, (usize, Vec<String>)>(
                &t("Cestino"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(pulizia::al_cestino(&lista, Some(ferma), Some(&g), None))
                },
                |s, (n, err), f| {
                    f.stato(stato_cestino(n, &err));
                    s.anteprima(f);
                },
            );
        });
    }
}

impl Scheda for Pulizia {
    fn titolo(&self) -> &'static str {
        "Pulizia"
    }

    fn sezione(&self) -> &'static str {
        "Pulizia"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Modo"));
            self.campi.tendina(ui, "modo", "", 250.0);
            ui.label(RichText::new(t("Di solito tutto va nel Cestino; «Elimina per sempre» non si può annullare")).color(p.muto));
        });
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Filtri"));
            self.campi.campo(ui, "est", &t("estensioni"), 150.0);
            self.campi.campo(ui, "da", &t("dal"), 90.0);
            self.campi.campo(ui, "a", &t("al"), 90.0);
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia ricerca", "Cestina gli spuntati", "Elimina per sempre gli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.esegui(f),
            Some(2) => self.elimina(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/pulizia.rs"]
mod prove;
