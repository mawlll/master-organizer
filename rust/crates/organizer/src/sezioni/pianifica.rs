// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pianifica (`SchedaPianifica`): controlli che il sistema lancia ogni giorno a un'ora fissa.
//! Solo anteprima: la pianificazione non cancella e non sposta mai; il risultato dell'ultimo
//! giro si guarda qui e per agire si apre la sezione e si conferma.

use std::path::Path;

use egui::{RichText, Ui};
use organizer_core::pianifica::{self, Job};
use organizer_core::{t, tf};
use serde_json::{Map, Value};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

/// Le scelte del menu «Controllo» e il comando di ognuna (senza la cartella).
pub const TIPI: [(&str, &[&str]); 6] = [
    ("doppioni per contenuto", &["duplicati", "contenuto"]),
    ("foto simili", &["duplicati", "foto"]),
    ("file rotti (controllo veloce)", &["integrita"]),
    ("peso delle cartelle", &["spazio"]),
    ("analisi per estensione", &["analisi"]),
    ("rapporto dello spazio", &["rapporto"]),
];

/// Il testo massimo mostrato dell'ultimo risultato (`[:200000]` di Python).
const MASSIMO: usize = 200_000;

/// La finestra «Vedi l'ultimo risultato».
struct Vista {
    titolo: String,
    riassunto: String,
    testo: String,
    aperta: bool,
}

pub struct Pianifica {
    pub campi: Campi,
    pub tab: Tabella<Job>,
    vista: Option<Vista>,
}

impl Default for Pianifica {
    fn default() -> Self {
        let tipi: Vec<&str> = TIPI.iter().map(|x| x.0).collect();
        let mut s = Pianifica {
            campi: Campi::nuovi().con_scelta("tipo", &tipi).con_testo("cartella", "").con_testo("ora", "03:00"),
            tab: Tabella::new(&["nome", "comando", "ora", "ultimo giro"], &[220.0, 330.0, 60.0, 330.0]),
            vista: None,
        };
        s.riempi();
        s
    }
}

impl Pianifica {
    fn riempi(&mut self) {
        self.tab.svuota_tenendo_firma();
        for j in pianifica::carica() {
            let ultimo = pianifica::riassunto(pianifica::ultimo(&j.id).as_ref());
            let valori = vec![j.nome.clone(), j.comando.join(" "), j.ora.clone(), ultimo];
            self.tab.aggiungi(j, valori, Come::default().bloccato(true));
        }
    }

    /// Rilegge le pianificazioni dal disco (`aggiorna` di Python).
    pub fn aggiorna(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, self.campi.firma());
        self.riempi();
    }

    fn selezionata(&self, f: &mut Finestra) -> Option<Job> {
        let sel = self.tab.selezionate();
        match sel.as_slice() {
            [i] => self.tab.righe.get(*i).map(|r| r.ogg.clone()),
            _ => {
                f.avviso("Master Organizer", t("Seleziona una riga sola."));
                None
            }
        }
    }

    /// «Aggiungi».
    pub fn aggiungi(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let (tipo, cmd) = TIPI.get(self.campi.indice("tipo")).copied().unwrap_or(TIPI[0]);
        let mut comando: Vec<String> = cmd.iter().map(|x| (*x).to_string()).collect();
        comando.push(c.display().to_string());
        let nome_c = c.file_name().map_or_else(|| c.display().to_string(), |n| n.to_string_lossy().into_owned());
        let ora = self.campi.testo("ora");
        match pianifica::aggiungi(&format!("{tipo}: {nome_c}"), ora.trim(), &comando) {
            Ok(j) => {
                self.aggiorna(f);
                f.stato(tf("Pianificata: {0} alle {1}.", &[&j.nome, &j.ora]));
            }
            Err(e) => f.mostra_errore(&t("Pianifica"), e),
        }
    }

    /// «Esegui ora»: un giro subito, solo anteprima.
    pub fn esegui_ora(&mut self, f: &mut Finestra) {
        let Some(j) = self.selezionata(f) else { return };
        f.in_fondo::<Pianifica, Map<String, Value>>(
            &t("Controllo pianificato"),
            false,
            move |_, _| pianifica::giro(&j.id, &pianifica::esegui_cli),
            |s, d, f| {
                s.aggiorna(f);
                f.stato(pianifica::riassunto(Some(&d)));
            },
        );
    }

    /// «Vedi l'ultimo risultato».
    pub fn vedi(&mut self, f: &mut Finestra) {
        let Some(j) = self.selezionata(f) else { return };
        let Some(d) = pianifica::ultimo(&j.id) else {
            f.avviso(&t("Pianifica"), t("Non è ancora stata eseguita."));
            return;
        };
        let risultato = d.get("risultato").cloned().unwrap_or(Value::Null);
        let testo = serde_json::to_string_pretty(&risultato).unwrap_or_default();
        self.vista = Some(Vista {
            titolo: j.nome,
            riassunto: pianifica::riassunto(Some(&d)) + &t("  -  per agire apri la scheda e rifai l'anteprima."),
            testo: testo.chars().take(MASSIMO).collect(),
            aperta: true,
        });
    }

    /// «Togli», dopo la conferma.
    pub fn togli(&mut self, f: &mut Finestra) {
        let Some(j) = self.selezionata(f) else { return };
        f.chiedi::<Pianifica>(&t("Pianifica"), tf("Togliere «{0}»?", &[&j.nome]), move |s, f| {
            if let Err(e) = pianifica::togli(&j.id) {
                f.mostra_errore(&t("Pianifica"), e);
            }
            s.aggiorna(f);
        });
    }

    fn disegna_vista(&mut self, ui: &mut Ui, f: &Finestra) {
        let Some(v) = &mut self.vista else { return };
        let p = f.palette();
        let mut aperta = v.aperta;
        egui::Window::new(&v.titolo).open(&mut aperta).default_size([900.0, 520.0]).show(ui.ctx(), |ui| {
            ui.label(RichText::new(&v.riassunto).color(p.testo));
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&v.testo).monospace().color(p.testo)).extend());
            });
        });
        v.aperta = aperta;
        if !aperta {
            self.vista = None;
        }
    }
}

impl Scheda for Pianifica {
    fn titolo(&self) -> &'static str {
        "Pianifica"
    }

    fn sezione(&self) -> &'static str {
        "Pianifica"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        self.aggiorna(f); // l'ultimo giro puo' averlo fatto il sistema mentre si guardava altro
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Controllo"));
            self.campi.tendina(ui, "tipo", "", 230.0);
        });
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Quando"));
            self.campi.campo(ui, "ora", &t("ogni giorno alle"), 50.0);
            ui.label(
                RichText::new(t(
                    "Solo anteprima: la pianificazione non cancella e non sposta mai. Per agire apri la scheda e conferma.",
                ))
                .color(p.tenue),
            );
        });
        ui.add_space(6.0);
        let voci = ["Aggiungi", "Esegui ora", "Vedi l'ultimo risultato", "Togli"];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.aggiungi(f),
            Some(1) => self.esegui_ora(f),
            Some(2) => self.vedi(f),
            Some(3) => self.togli(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
        self.disegna_vista(ui, f);
    }
}

#[cfg(test)]
#[path = "prove/pianifica.rs"]
mod prove;
