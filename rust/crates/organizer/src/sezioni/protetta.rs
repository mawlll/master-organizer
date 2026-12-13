// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cartella protetta: chiude una cartella in un file con la password (zip AES-256) e la riapre.
//! La password non si salva e non si ricorda da nessuna parte: persa quella, persi i file.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::protetta;
use organizer_core::{Errore, t, tf};

use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::apri_file;

pub struct Protetta {
    pub campi: Campi,
}

impl Default for Protetta {
    fn default() -> Self {
        Protetta {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("password", "")
                .con_testo("ripeti", "")
                .con_spunta("nomi", true)
                .con_spunta("cestina", false)
                .con_testo("archivio", "")
                .con_testo("password_apri", "")
                .segreti(&["password", "ripeti", "password_apri"]),
        }
    }
}

impl Protetta {
    fn dimentica(&mut self) {
        for c in ["password", "ripeti", "password_apri"] {
            self.campi.metti_testo(c, "");
        }
    }

    pub fn proteggi(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        // `grezzo`: gli spazi in una password contano
        let (pw, ripetuta) = (self.campi.grezzo("password"), self.campi.grezzo("ripeti"));
        if let Err(e) = protetta::password_buona(&pw, &ripetuta) {
            f.mostra_errore(&t("Cartella protetta"), e);
            return;
        }
        let (nomi, cestina) = (self.campi.spunta("nomi"), self.campi.spunta("cestina"));
        let mut domanda = t("Se dimentichi la password nessuno può riaprire i file: non c'è modo di recuperarla.");
        domanda.push_str("\n\n");
        domanda.push_str(&if cestina {
            t("La cartella di partenza va nel Cestino dopo il controllo del file protetto. Finché il Cestino non si svuota, i file si possono ancora leggere da lì.")
        } else {
            t("La cartella di partenza resta dov'è, leggibile da tutti: se il file protetto va bene, toglila tu.")
        });
        domanda.push_str("\n\n");
        domanda.push_str(&t("Continuare?"));
        f.chiedi::<Protetta>(&t("Cartella protetta"), domanda, move |_, f| {
            f.in_fondo::<Protetta, (PathBuf, usize)>(
                &t("Cartella protetta"),
                true,
                move |ferma, _| protetta::proteggi(&c, &pw, nomi, cestina, Some(ferma)),
                |s, (zip, quanti), f| {
                    s.dimentica();
                    f.stato(tf("{0} file protetti in {1}", &[&quanti, &zip.display()]));
                    s.campi.metti_testo("archivio", &zip.display().to_string());
                },
            );
        });
    }

    pub fn apri(&mut self, f: &mut Finestra) {
        let testo = self.campi.testo("archivio");
        let file = PathBuf::from(testo.trim().trim_matches('"'));
        let pw = self.campi.grezzo("password_apri");
        if !file.is_file() {
            f.attenzione(&t("Cartella protetta"), t("Scegli il file protetto da aprire."));
            return;
        }
        if pw.is_empty() {
            f.mostra_errore(&t("Cartella protetta"), Errore::valore(t("Scrivi la password.")));
            return;
        }
        f.in_fondo::<Protetta, (PathBuf, usize)>(
            &t("Cartella protetta"),
            true,
            move |ferma, _| protetta::apri(&file, &pw, Some(ferma)),
            |s, (cartella, quanti), f| {
                s.dimentica();
                f.stato(tf("{0} file riaperti in {1}", &[&quanti, &cartella.display()]));
            },
        );
    }
}

impl Scheda for Protetta {
    fn titolo(&self) -> &'static str {
        "Cartella protetta"
    }

    fn sezione(&self) -> &'static str {
        "Protetta"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let titolo = |ui: &mut Ui, s: String| {
                ui.label(RichText::new(s).size(15.0).strong().color(p.testo));
                ui.add_space(4.0);
            };
            titolo(ui, t("Proteggi una cartella"));
            self.campi.cartella(ui, p, "cartella", &t("Cartella"));
            ui.horizontal_wrapped(|ui| {
                self.campi.segreto(ui, "password", &t("Password"), 200.0);
                self.campi.segreto(ui, "ripeti", &t("ripetila"), 200.0);
            });
            self.campi.casella(ui, "nomi", &t("nascondi anche i nomi dei file"));
            self.campi.casella(ui, "cestina", &t("alla fine manda la cartella di partenza nel Cestino"));
            ui.add_space(6.0);
            if ui.add(Pulsante::new(t("Proteggi"), p).stile(Stile::Accento)).clicked() {
                self.proteggi(f);
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tf("Cifratura AES-256, password di almeno {0} caratteri. Il file è un normale zip: si apre anche con 7-Zip, senza Master Organizer.", &[&protetta::MINIMO])).color(p.muto),
                )
                .wrap(),
            );
            ui.add_space(18.0);
            ui.separator();
            ui.add_space(6.0);
            titolo(ui, t("Riapri una cartella protetta"));
            ui.horizontal_wrapped(|ui| {
                self.campi.campo(ui, "archivio", &t("File protetto"), 460.0);
                if ui.add(Pulsante::new(t("Scegli un file..."), p)).clicked()
                    && let Some(file) = apri_file(&t("Cartella protetta"), &["zip"])
                {
                    self.campi.metti_testo("archivio", &file.display().to_string());
                }
            });
            ui.horizontal_wrapped(|ui| {
                self.campi.segreto(ui, "password_apri", &t("Password"), 200.0);
                if ui.add(Pulsante::new(t("Riapri"), p)).clicked() {
                    self.apri(f);
                }
            });
        });
    }
}

#[cfg(test)]
#[path = "prove/protetta.rs"]
mod prove;
