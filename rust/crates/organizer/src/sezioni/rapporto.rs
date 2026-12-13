// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rapporto mensile: quanto spazio e' occupato, cosa e' cresciuto dall'ultima volta, cosa si puo'
//! liberare. Legge e basta; per liberare ci sono le altre sezioni.

use std::path::Path;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::rapporto::{self, Rapporto};
use organizer_core::{Errore, ambiente, t, tf};

use super::scheda_pc::voci;
use crate::campi::Campi;
use crate::scheda::{Finestra, Richiesta, Scheda};
use crate::tabella::{Tabella, salva_file};

pub struct RapportoMensile {
    pub campi: Campi,
    pub rapporto: Option<Rapporto>,
}

impl Default for RapportoMensile {
    fn default() -> Self {
        RapportoMensile {
            campi: Campi::nuovi().con_testo("cartella", &ambiente::casa().display().to_string()),
            rapporto: None,
        }
    }
}

impl RapportoMensile {
    pub fn fai(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        f.in_fondo::<RapportoMensile, Rapporto>(
            &t("Rapporto mensile"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                rapporto::fai(&c, ferma, Some(&g))
            },
            |s, r, f| {
                f.stato(rapporto::in_breve(&r));
                s.rapporto = Some(r);
            },
        );
    }

    pub fn salva(&mut self, f: &mut Finestra) {
        let Some(r) = &self.rapporto else {
            f.avviso(&t("Rapporto mensile"), t("Prima fai il rapporto."));
            return;
        };
        let Some(file) = salva_file(&rapporto::nome_file(r), &t("Testo"), "txt") else { return };
        match std::fs::write(&file, rapporto::in_testo(r)) {
            Ok(()) => f.stato(tf("Salvato: {0}", &[&file.display()])),
            Err(e) => f.mostra_errore(&t("Rapporto mensile"), Errore::Io(e)),
        }
    }
}

impl Scheda for RapportoMensile {
    fn titolo(&self) -> &'static str {
        "Rapporto mensile"
    }

    fn sezione(&self) -> &'static str {
        "Rapporto"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.add(
            egui::Label::new(
                RichText::new(t("Ogni rapporto ricorda i pesi di oggi: il prossimo dice cosa è cresciuto. Per farlo da solo ogni giorno usa Pianifica, «rapporto dello spazio».")).color(p.muto),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Salva in un file...", "Fai il rapporto"], true) {
            Some(0) => self.salva(f),
            Some(1) => self.fai(f),
            _ => {}
        }
        ui.add_space(6.0);
        let Some(r) = &self.rapporto else { return };
        let mut vai = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let titolo = |ui: &mut Ui, s: String| {
                ui.add_space(10.0);
                ui.label(RichText::new(s).size(15.0).strong().color(p.testo));
                ui.add_space(4.0);
            };
            let mut testa = format!("{}: {}", r.adesso.cartella, misura(r.adesso.totale as f64));
            if let Some(prima) = &r.prima {
                let d = r.adesso.totale as i64 - prima.totale as i64;
                testa.push_str(&format!("  ({})", tf("dal {0}: {1}", &[&prima.giorno, &rapporto::differenza(d)])));
            }
            ui.label(RichText::new(testa).size(17.0).strong().color(p.accento));
            if r.prima.is_none() {
                ui.label(RichText::new(t("È il primo rapporto di questa cartella: il confronto arriva dal prossimo.")).color(p.muto));
            }
            titolo(ui, t("Dischi"));
            for u in &r.dischi {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(u.percorso.display().to_string()).color(p.tenue));
                    let pieno = if u.totale == 0 { 0.0 } else { 1.0 - u.libero as f32 / u.totale as f32 };
                    let colore = if pieno > 0.9 { p.errore } else { p.accento };
                    ui.add(egui::ProgressBar::new(pieno).desired_width(220.0).desired_height(10.0).fill(colore));
                    ui.label(tf("{0} liberi di {1}", &[&misura(u.libero as f64), &misura(u.totale as f64)]));
                });
            }
            titolo(ui, if r.prima.is_some() { t("Cosa è cresciuto di più") } else { t("Cosa pesa di più") });
            let righe: Vec<(String, String)> = r
                .cambi
                .iter()
                .take(12)
                .map(|(n, b, d)| {
                    let coda = if r.prima.is_some() { format!("   {}", rapporto::differenza(*d)) } else { String::new() };
                    (rapporto::nome_mostrato(n), misura(*b as f64) + &coda)
                })
                .collect();
            voci(ui, p, "cambi", &righe);
            titolo(ui, t("Cosa si può liberare"));
            for (nome, quanto, dove) in [
                (t("File temporanei e cache"), misura(r.liberabile as f64), "Temporanei e cache"),
                (
                    tf("{0} file scaricati più di 90 giorni fa", &[&r.vecchi.0]),
                    misura(r.vecchi.1 as f64),
                    "Scadenze",
                ),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(nome).color(p.tenue));
                    ui.label(RichText::new(quanto).color(p.testo));
                    if ui.link(tf("apri {0}", &[&t(dove)])).clicked() {
                        vai = Some(dove);
                    }
                });
            }
            if !r.grandi.is_empty() {
                titolo(ui, t("I file più grandi"));
                let righe: Vec<(String, String)> =
                    r.grandi.iter().map(|(file, b)| (misura(*b as f64), file.display().to_string())).collect();
                voci(ui, p, "grandi", &righe);
            }
        });
        if let Some(dove) = vai {
            f.all_app(Richiesta::Vai(dove.to_string()));
        }
    }
}

#[cfg(test)]
#[path = "prove/rapporto.rs"]
mod prove;
