// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Nomi problematici (`SchedaNomi`): nomi che Windows non sa usare. Sistema = rinomina (mai
//! sopra un altro file); i file vuoti vanno nel Cestino.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::nomi::{self, Voce};
use organizer_core::{t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Nomi {
    pub campi: Campi,
    pub tab: Tabella<Voce>,
}

impl Default for Nomi {
    fn default() -> Self {
        Nomi {
            campi: Campi::nuovi().con_testo("cartella", "").con_spunta("sotto", true).con_spunta("vuoti", true),
            tab: Tabella::new(&["percorso", "problema", "diventa"], &[560.0, 250.0, 230.0]),
        }
    }
}

fn da_rinominare(v: &Voce) -> bool {
    nomi::RINOMINA.contains(&v.problema)
}

impl Nomi {
    pub fn cerca(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let (sotto, vuoti) = (self.campi.spunta("sotto"), self.campi.spunta("vuoti"));
        let c2 = c.clone();
        f.in_fondo::<Nomi, Vec<Voce>>(
            &t("Nomi"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                Ok(nomi::cerca(&c2, sotto, vuoti, Some(ferma), Some(&g)))
            },
            move |s, voci, f| {
                s.tab.svuota(f, s.campi.firma());
                let n = voci.len();
                for v in voci {
                    let corto = PathBuf::from(nomi::corto(&v.percorso));
                    let percorso = corto.strip_prefix(&c).unwrap_or(&corto).display().to_string();
                    let rinomina = da_rinominare(&v);
                    let si_sistema = rinomina || v.problema == "vuoto";
                    let diventa = if rinomina {
                        v.nuovo.clone()
                    } else if v.problema == "vuoto" {
                        t("nel Cestino")
                    } else {
                        String::new()
                    };
                    let come = Come::default().attivo(rinomina).bloccato(!si_sistema).tag(if si_sistema {
                        Tag::Nessuno
                    } else {
                        Tag::Problema
                    });
                    let problema = nomi::descrizione(v.problema);
                    s.tab.aggiungi(v, vec![percorso, problema, diventa], come);
                }
                f.stato(if n > 0 { tf("{0} trovati.", &[&n]) } else { t("Nessun nome problematico.") });
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Voce> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let rin = scelti.iter().filter(|v| da_rinominare(v)).count();
        let vuoti = scelti.len() - rin;
        let mut righe = Vec::new();
        if rin > 0 {
            righe.push(tf("{0} nomi da cambiare (mai sopra un altro file)", &[&rin]));
        }
        if vuoti > 0 {
            righe.push(tf("{0} file vuoti nel Cestino", &[&vuoti]));
        }
        let domanda = t("Sistemare?\n\n") + &righe.join("\n");
        f.chiedi::<Nomi>(&t("Nomi problematici"), domanda, move |_, f| {
            f.in_fondo::<Nomi, nomi::Esito>(
                &t("Nomi"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(nomi::sistema(&scelti, Some(ferma), Some(&g)))
                },
                |s, r, f| {
                    let mut stato = tf("Nomi: {0} rinominati, {1} nel Cestino.", &[&r.rinominati.len(), &r.cestinati]);
                    if !r.errori.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                    }
                    f.stato(stato);
                    if !r.errori.is_empty() {
                        let primi: Vec<&str> = r.errori.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Nomi problematici"), primi.join("\n"));
                    }
                    s.cerca(f);
                },
            );
        });
    }
}

impl Scheda for Nomi {
    fn titolo(&self) -> &'static str {
        "Nomi problematici"
    }

    fn sezione(&self) -> &'static str {
        "Nomi"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Cerca"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.casella(ui, "vuoti", &t("anche i file vuoti (0 byte)"));
            ui.label(
                RichText::new(t(
                    "Nomi che Windows non sa usare e che gli altri strumenti saltano. Sistema = rinomina; i file vuoti vanno nel Cestino.",
                ))
                .color(p.muto),
            );
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia ricerca", "Sistema gli spuntati"], true) {
            Some(0) => self.cerca(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/nomi.rs"]
mod prove;
