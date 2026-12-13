// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salute dei dischi: cosa dicono di se' i dischi (SMART), con un giudizio in parole semplici.
//! Legge e basta.

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::smart::{self, Disco, Giudizio, SMARTMONTOOLS};
use organizer_core::{t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Salute {
    pub tab: Tabella<()>,
}

impl Default for Salute {
    fn default() -> Self {
        Salute {
            tab: Tabella::new(
                &["disco", "tipo", "misura", "giudizio", "temperatura", "usura", "ore acceso", "errori", "perché"],
                &[230.0, 50.0, 80.0, 110.0, 90.0, 60.0, 90.0, 60.0, 280.0],
            ),
        }
    }
}

pub fn giudizio(g: Giudizio) -> (String, Tag) {
    match g {
        Giudizio::Buono => (t("sta bene"), Tag::Tieni),
        Giudizio::NonSiSa => (t("non si sa"), Tag::Spento),
        Giudizio::Attenzione => (t("da tenere d'occhio"), Tag::Nessuno),
        Giudizio::Pericolo => (t("IN PERICOLO"), Tag::Problema),
    }
}

impl Salute {
    /// `dettagli`: col permesso dell'amministratore, per temperatura, usura e ore.
    pub fn controlla(&mut self, dettagli: bool, f: &mut Finestra) {
        if smart::manca_smartctl() {
            f.avviso(&t("Salute dei dischi"), tf("Serve {0}: premi «Installa».", &[&SMARTMONTOOLS.nome]));
            return;
        }
        f.in_fondo::<Salute, Vec<Disco>>(
            &t("Salute dei dischi"),
            false,
            move |_, _| smart::leggi(dettagli),
            |s, dischi, f| {
                s.tab.svuota(f, Vec::new());
                let mut malati = Vec::new();
                for d in &dischi {
                    let (g, motivi) = d.giudizio();
                    let (nome, tag) = giudizio(g);
                    if g == Giudizio::Pericolo {
                        malati.push(d.nome.clone());
                    }
                    let numero = |n: Option<String>| n.unwrap_or_else(|| "-".into());
                    let valori = vec![
                        d.nome.clone(),
                        d.tipo.clone(),
                        misura(d.byte as f64),
                        nome,
                        numero(d.gradi.map(|g| format!("{g} °C"))),
                        numero(d.usura.map(|u| format!("{u}%"))),
                        numero(d.ore.map(|o| o.to_string())),
                        numero(d.errori.map(|e| e.to_string())),
                        motivi.join("; "),
                    ];
                    s.tab.aggiungi((), valori, Come::default().bloccato(true).tag(tag));
                }
                f.stato(tf("{0} dischi controllati.", &[&dischi.len()]));
                if !malati.is_empty() {
                    let testo = tf("Copia subito altrove i file importanti: questi dischi possono rompersi.\n{0}", &[&malati.join("\n")]);
                    f.attenzione(&t("Salute dei dischi"), testo);
                }
            },
        );
    }
}

impl Scheda for Salute {
    fn titolo(&self) -> &'static str {
        "Salute dei dischi"
    }

    fn sezione(&self) -> &'static str {
        "Salute"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("Per temperatura, usura e ore serve il permesso dell'amministratore: il sistema lo chiede. Un disco che sta bene oggi può rompersi domani: tieni sempre una copia.")).color(p.muto),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        if smart::manca_smartctl() {
            ui.horizontal(|ui| {
                ui.label(tf("Per leggere i dischi serve {0}.", &[&SMARTMONTOOLS.nome]));
                if ui.add(crate::pulsanti::Pulsante::new(t("Installa"), p)).clicked() {
                    crate::esterni_ui::installa::<Salute>(f, &SMARTMONTOOLS, false, smart::smartctl, |_| {});
                }
            });
        }
        match Tabella::<()>::pulsanti(ui, p, &["Controllo veloce", "Controllo completo"], true) {
            Some(0) => self.controlla(false, f),
            Some(1) => self.controlla(true, f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/salute.rs"]
mod prove;
