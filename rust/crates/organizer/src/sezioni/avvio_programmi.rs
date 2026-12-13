// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi all'avvio: cosa parte da solo col computer, da accendere e spegnere. Spegnere non
//! toglie niente: la voce resta, si riaccende da qui o dalle impostazioni del sistema.

use egui::{RichText, Ui};
use organizer_core::avvio_programmi::{self as avvio, Voce};
use organizer_core::{t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct AvvioProgrammi {
    pub tab: Tabella<Voce>,
    letto: bool,
}

impl Default for AvvioProgrammi {
    fn default() -> Self {
        AvvioProgrammi {
            tab: Tabella::new(&["programma", "stato", "da dove parte", "comando"], &[240.0, 90.0, 230.0, 420.0]),
            letto: false,
        }
    }
}

impl AvvioProgrammi {
    pub fn leggi(&mut self, f: &mut Finestra) {
        self.letto = true;
        f.in_fondo::<AvvioProgrammi, Vec<Voce>>(
            &t("Programmi all'avvio"),
            false,
            |_, _| Ok(avvio::elenco()),
            |s, voci, f| {
                let accese = voci.iter().filter(|v| v.accesa).count();
                s.tab.svuota(f, Vec::new());
                f.stato(tf("{0} programmi partono col computer, {1} spenti.", &[&accese, &(voci.len() - accese)]));
                for v in voci {
                    let stato = if v.accesa { t("acceso") } else { t("spento") };
                    let mut dove = v.dove.clone();
                    if !v.modificabile {
                        dove = format!("{dove} - {}", t("solo l'amministratore"));
                    }
                    let mut come = Come::default().attivo(false).bloccato(!v.modificabile);
                    if !v.accesa {
                        come = come.tag(Tag::Spento);
                    }
                    let valori = vec![v.nome.clone(), stato, dove, v.comando.clone()];
                    s.tab.aggiungi(v, valori, come);
                }
            },
        );
    }

    pub fn cambia(&mut self, accendi: bool, f: &mut Finestra) {
        let scelti: Vec<Voce> =
            self.tab.scelti(f, &Vec::new()).into_iter().filter(|v| v.accesa != accendi).cloned().collect();
        if scelti.is_empty() {
            return;
        }
        f.in_fondo::<AvvioProgrammi, Vec<String>>(
            &t("Programmi all'avvio"),
            false,
            move |_, _| {
                Ok(scelti.iter().filter_map(|v| avvio::cambia(v, accendi).err().map(|e| format!("{}: {e}", v.nome))).collect())
            },
            |s, errori, f| {
                if !errori.is_empty() {
                    f.attenzione(&t("Programmi all'avvio"), errori.join("\n"));
                }
                s.leggi(f);
            },
        );
    }
}

impl Scheda for AvvioProgrammi {
    fn titolo(&self) -> &'static str {
        "Programmi all'avvio"
    }

    fn sezione(&self) -> &'static str {
        "AvvioProgrammi"
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        if !self.letto && !f.occupato() {
            self.leggi(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.label(RichText::new(t("Spegnere non disinstalla niente: la voce resta e si riaccende quando vuoi.")).color(p.muto));
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Rileggi", "Accendi gli spuntati", "Spegni gli spuntati"], true) {
            Some(0) => self.leggi(f),
            Some(1) => self.cambia(true, f),
            Some(2) => self.cambia(false, f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/avvio_programmi.rs"]
mod prove;
