// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sposta e smista (`SchedaSposta`): raccoglie in una cartella o smista per lettera,
//! estensione o data di scatto. Anteprima prima; lo spostamento si annulla dal Registro.

use std::path::{Path, PathBuf};

use egui::Ui;
use organizer_core::sposta::{self, Mossa};
use organizer_core::{nuvola, t, tf};

use super::{con_cloud, uguali};
use crate::campi::{Campi, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub const MODI: [&str; 4] =
    ["raccogli in una cartella", "smista A-Z (#)", "smista per estensione", "smista per data di scatto (Anno/Mese)"];

pub struct Sposta {
    pub campi: Campi,
    pub tab: Tabella<Mossa>,
}

impl Default for Sposta {
    fn default() -> Self {
        Sposta {
            campi: Campi::nuovi()
                .con_scelta("modo", &MODI)
                .con_spunta("copia", false)
                .con_spunta("vuote", false)
                .con_testo("sorg", "")
                .con_testo("dest", "")
                .con_spunta("sotto", true)
                .con_testo("est", ""),
            tab: Tabella::new(&["file", "va in", "da"], &[280.0, 420.0, 320.0]),
        }
    }
}

fn nome(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Sposta {
    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(s) = self.campi.cartella_valida("sorg", f, "cartella di partenza") else { return };
        let dest = self.campi.testo("dest");
        if dest.is_empty() {
            f.attenzione("Master Organizer", t("Scegli la cartella di destinazione."));
            return;
        }
        let d = PathBuf::from(dest.trim_matches('"'));
        let (modo, est, sotto) =
            (self.campi.indice("modo"), lista_est(&self.campi.testo("est")), self.campi.spunta("sotto"));
        f.in_fondo::<Sposta, (Vec<Mossa>, usize)>(
            &t("Anteprima"),
            false,
            move |_, _| {
                let piano = match modo {
                    0 => sposta::piano_raccogli(&s, &d, &est, sotto),
                    1 => sposta::piano_smista_az(&s, &d, &est, sotto),
                    2 => sposta::piano_smista_estensione(&s, &d, &est, sotto),
                    _ => sposta::piano_smista_data(&s, &d, &est, sotto),
                };
                Ok((piano, nuvola::saltati()))
            },
            |s, (piano, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let n = piano.len();
                for (da, a) in piano {
                    let rinominato = nome(&a) != nome(&da);
                    let come = if rinominato { Come::default().tag(Tag::Problema) } else { Come::default() };
                    let sopra = da.parent().map(|x| x.display().to_string()).unwrap_or_default();
                    let valori = vec![nome(&da), a.display().to_string(), sopra];
                    s.tab.aggiungi((da, a), valori, come);
                }
                f.stato(con_cloud(tf("{0} file. In rosso: nome già preso, avranno ' (2)'.", &[&n]), cloud));
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let piano: Vec<Mossa> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if piano.is_empty() {
            return;
        }
        let copia = self.campi.spunta("copia");
        let domanda =
            if copia { tf("Copiare {0} file?", &[&piano.len()]) } else { tf("Spostare {0} file?", &[&piano.len()]) };
        let vuote = self.campi.spunta("vuote").then(|| PathBuf::from(self.campi.testo("sorg").trim_matches('"')));
        f.chiedi::<Sposta>(&t("Sposta"), domanda, move |_, f| {
            uguali::esegui::<Sposta>(
                f,
                &t("Spostamento"),
                piano,
                copia,
                vuote,
                move |s, r, f| {
                    let mut stato = tf("Fatti {0}.", &[&r.fatti]);
                    if !r.errori.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                    }
                    if !copia {
                        stato.push_str(&t(" Annullabile dal Registro."));
                    }
                    f.stato(stato);
                    if !r.errori.is_empty() {
                        let primi: Vec<&str> = r.errori.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Sposta"), primi.join("\n"));
                    }
                    s.anteprima(f);
                },
            );
        });
    }
}

impl Scheda for Sposta {
    fn titolo(&self) -> &'static str {
        "Sposta e smista"
    }

    fn sezione(&self) -> &'static str {
        "Sposta"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("sorg", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Modo"));
            self.campi.tendina(ui, "modo", "", 230.0);
            self.campi.casella(ui, "copia", &t("copia invece di spostare"));
            self.campi.casella(ui, "vuote", &t("togli cartelle rimaste vuote"));
        });
        self.campi.cartella(ui, p, "sorg", &t("Da"));
        self.campi.cartella(ui, p, "dest", &t("A"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("File"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.campo(ui, "est", &t("solo estensioni (es. pdf, epub)"), 180.0);
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Anteprima", "Esegui gli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/sposta.rs"]
mod prove;
