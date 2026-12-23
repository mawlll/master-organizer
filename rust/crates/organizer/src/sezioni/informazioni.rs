// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La scheda «Informazioni»: cos'e' il programma, sito e sorgenti, licenza, programmi di terzi
//! e donazioni, con le scorciatoie e i comandi del sistema su cui si gira.

use egui::{FontId, RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::versione::PAGINA;
use organizer_core::{ambiente, scorciatoie, t, tf};

use super::impostazioni::donazioni;
use organizer_core::VERSIONE;
use crate::app::{APRI_RICERCA, INFORMAZIONI, INFORMAZIONI_GIOCHI, INFORMAZIONI_GRATIS, INFORMAZIONI_RETE};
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
            ui.hyperlink_to(t("Segnalazioni su GitHub (pubbliche)"), crate::segnalazione::SEGNALAZIONI);
            ui.add_space(10.0);
            ui.separator();
            scorciatoie_e_comandi(ui, f);
            ui.add_space(10.0);
            ui.separator();
            ui.label(RichText::new(tf(INFORMAZIONI, &[&VERSIONE])).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_RETE)).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_GRATIS)).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_GIOCHI)).color(p.testo));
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

/// Le scorciatoie (un clic le attiva) e i comandi da terminale (un clic li copia) di questo sistema.
fn scorciatoie_e_comandi(ui: &mut Ui, f: &mut Finestra) {
    let p = f.palette();
    let sistema = ambiente::sistema();
    let nome = match sistema {
        ambiente::Sistema::Windows => "Windows",
        ambiente::Sistema::Mac => "macOS",
        ambiente::Sistema::Linux => "Linux",
    };
    ui.label(RichText::new(tf("Scorciatoie e comandi di {0}", &[&nome])).font(FontId::new(15.0, crate::caratteri::forte())));
    let aiuto = t("Clic su una scorciatoia: si attiva. Clic su un comando: si copia, da incollare nel terminale.");
    ui.label(RichText::new(aiuto).color(p.tenue));
    ui.add_space(4.0);
    let riga = |ui: &mut Ui, tasto: RichText, cosa: &str| {
        let premuto = ui.button(tasto.color(p.testo)).clicked();
        ui.label(RichText::new(t(cosa)).color(p.tenue));
        ui.end_row();
        premuto
    };
    egui::Grid::new("informazioni.scorciatoie").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
        let cerca = if ambiente::mac() { "Cmd+K" } else { "Ctrl+K" };
        if riga(ui, RichText::new(cerca), segna("Cerca una sezione")) {
            f.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(APRI_RICERCA), true));
            f.ctx().request_repaint();
        }
        for s in scorciatoie::elenco(sistema) {
            if !riga(ui, RichText::new(s.tasti), s.cosa) {
                continue;
            }
            let esito = |e: Result<(), String>, f: &mut Finestra| {
                if let Err(e) = e {
                    f.attenzione(&t(s.cosa), tf("Non riesco ad attivare {0}: {1}", &[&s.tasti, &e]));
                }
            };
            if scorciatoie::immediata(s) {
                esito(scorciatoie::attiva(s), f);
            } else {
                f.in_fondo::<Informazioni, _>(&t(s.cosa), false, move |_, _| Ok(scorciatoie::attiva(s)), move |_, e, f| esito(e, f));
            }
        }
    });
    ui.add_space(8.0);
    egui::Grid::new("informazioni.comandi").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
        for (comando, cosa) in scorciatoie::comandi(sistema) {
            if riga(ui, RichText::new(*comando).monospace(), cosa) {
                f.ctx().copy_text(comando.to_string());
                f.stato(tf("Copiato: {0}", &[comando]));
            }
        }
    });
}

#[cfg(test)]
#[path = "prove/informazioni.rs"]
mod prove;
