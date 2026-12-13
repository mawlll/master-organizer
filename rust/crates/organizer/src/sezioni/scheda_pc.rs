// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scheda del PC: che computer e', in una pagina, da copiare quando si chiede aiuto. Senza nome
//! del computer, numeri di serie e indirizzi.

use egui::{RichText, Ui};
use organizer_core::scheda_pc::{self, Gruppo};
use organizer_core::{Errore, t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Tabella, salva_file};

#[derive(Default)]
pub struct SchedaPc {
    pub gruppi: Vec<Gruppo>,
    letta: bool,
}

/// Etichetta e valore su due colonne, il valore selezionabile.
pub fn voci(ui: &mut Ui, p: &crate::tema::Palette, id: &str, voci: &[(String, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
        for (etichetta, valore) in voci {
            ui.label(RichText::new(etichetta).color(p.tenue));
            ui.add(egui::Label::new(RichText::new(valore).color(p.testo)).wrap());
            ui.end_row();
        }
    });
}

impl SchedaPc {
    pub fn leggi(&mut self, f: &mut Finestra) {
        self.letta = true;
        f.in_fondo::<SchedaPc, Vec<Gruppo>>(
            &t("Scheda del PC"),
            false,
            |_, _| Ok(scheda_pc::leggi()),
            |s, gruppi, f| {
                s.gruppi = gruppi;
                f.stato(t("Pronto"));
            },
        );
    }

    pub fn copia(&mut self, f: &mut Finestra) {
        if !self.gruppi.is_empty() {
            f.ctx().copy_text(scheda_pc::testo(&self.gruppi));
            f.stato(t("Scheda copiata: incollala dove ti serve."));
        }
    }

    pub fn salva(&mut self, f: &mut Finestra) {
        if self.gruppi.is_empty() {
            return;
        }
        let Some(file) = salva_file("scheda-pc.txt", &t("Testo"), "txt") else { return };
        match std::fs::write(&file, scheda_pc::testo(&self.gruppi)) {
            Ok(()) => f.stato(tf("Salvato: {0}", &[&file.display()])),
            Err(e) => f.mostra_errore(&t("Scheda del PC"), Errore::Io(e)),
        }
    }
}

impl Scheda for SchedaPc {
    fn titolo(&self) -> &'static str {
        "Scheda del PC"
    }

    fn sezione(&self) -> &'static str {
        "SchedaPc"
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        if !self.letta && !f.occupato() {
            self.leggi(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        match Tabella::<()>::pulsanti(ui, p, &["Rileggi", "Salva in un file...", "Copia tutto"], true) {
            Some(0) => self.leggi(f),
            Some(1) => self.salva(f),
            Some(2) => self.copia(f),
            _ => {}
        }
        ui.label(RichText::new(t("Non contiene il nome del computer, numeri di serie né indirizzi.")).color(p.muto));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for g in &self.gruppi {
                ui.label(RichText::new(&g.titolo).size(15.0).strong().color(p.testo));
                ui.add_space(4.0);
                voci(ui, p, &g.titolo, &g.voci);
                ui.add_space(14.0);
            }
        });
    }
}

#[cfg(test)]
#[path = "prove/scheda_pc.rs"]
mod prove;
