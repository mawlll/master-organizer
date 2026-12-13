// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La scheda «Informazioni»: cos'e' il programma, sito e sorgenti, licenza, programmi di terzi
//! e donazioni.

use egui::{FontId, RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::versione::PAGINA;
use organizer_core::{t, tf};

use super::impostazioni::donazioni;
use organizer_core::VERSIONE;
use crate::app::{INFORMAZIONI, INFORMAZIONI_RETE};
use crate::scheda::{Finestra, Scheda};

/// Il codice sorgente.
pub const SORGENTI: &str = "https://github.com/mawlll/master-organizer";

#[derive(Default)]
pub struct Informazioni;

impl Scheda for Informazioni {
    fn titolo(&self) -> &'static str {
        segna("Informazioni")
    }

    fn sezione(&self) -> &'static str {
        "Informazioni"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let grande = |testo: String| RichText::new(testo).font(FontId::new(15.0, crate::caratteri::forte()));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(grande(format!("Master Organizer {VERSIONE}")));
            ui.label(RichText::new(t("Ogni sezione mostra prima cosa farà: si esegue solo quello che lasci spuntato. Quello che sposti o rinomini si annulla dal Registro.")).color(p.testo));
            ui.add_space(6.0);
            ui.hyperlink_to(t("Sito del programma"), PAGINA);
            ui.hyperlink_to(t("Codice sorgente su GitHub"), SORGENTI);
            ui.hyperlink_to(t("Segnala un problema"), crate::segnalazione::SEGNALAZIONI);
            ui.add_space(10.0);
            ui.separator();
            ui.label(RichText::new(tf(INFORMAZIONI, &[&VERSIONE])).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_RETE)).color(p.testo));
            ui.add_space(10.0);
            ui.separator();
            ui.label(grande(t("Programmi di terzi e licenze")));
            ui.label(RichText::new(t("Non inclusi: Organizer li trova sul sistema o li installa quando lo chiedi. Ognuno ha la sua licenza.")).color(p.tenue));
            egui::Grid::new("informazioni.terzi").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                for (nome, licenza, sito) in crate::terzi::PROGRAMMI {
                    ui.hyperlink_to(*nome, *sito);
                    ui.label(RichText::new(*licenza).color(p.tenue));
                    ui.end_row();
                }
            });
            ui.hyperlink_to(t("Elenco completo, librerie comprese"), crate::terzi::ELENCO);
            ui.add_space(10.0);
            ui.separator();
            donazioni(ui, f);
        });
    }
}

#[cfg(test)]
#[path = "prove/informazioni.rs"]
mod prove;
