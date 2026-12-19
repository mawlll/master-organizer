// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pianifica (`SchedaPianifica`): controlli che il sistema lancia ogni giorno a un'ora fissa.
//! Di norma solo anteprima. Sui doppioni per contenuto si puo' scegliere un'azione automatica
//! (Cestino, spostamento, eliminazione), confermata una volta quando si aggiunge.

use std::path::Path;

use egui::{RichText, Ui};
use organizer_core::pianifica::{self, Azione, Job};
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

/// Le scelte del menu «Azione», nell'ordine usato da `azione_scelta`.
pub const AZIONI: [&str; 4] = ["solo anteprima", "manda al Cestino", "sposta in cartella", "elimina per sempre"];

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
            campi: Campi::nuovi()
                .con_scelta("tipo", &tipi)
                .con_testo("cartella", "")
                .con_testo("ora", "03:00")
                .con_scelta("azione", &AZIONI)
                .con_testo("destinazione", ""),
            tab: Tabella::new(&["nome", "comando", "ora", "ultimo giro", "azione"], &[220.0, 330.0, 60.0, 330.0, 140.0]),
            vista: None,
        };
        s.riempi();
        s
    }
}

/// Cosa fara' da sola la pianificazione, in parole: cartella, azione e ora.
fn regola(azione: &Azione, ora: &str, dove: &str) -> String {
    match azione {
        Azione::Cestino => tf(
            "Ogni giorno alle {0}, senza chiedere altro, i doppioni esatti in «{1}» andranno al Cestino. Per ogni gruppo resta il file più vecchio. Confermi?",
            &[&ora, &dove],
        ),
        Azione::Sposta { cartella } => tf(
            "Ogni giorno alle {0}, senza chiedere altro, i doppioni esatti in «{1}» saranno spostati in «{2}». Per ogni gruppo resta il file più vecchio. Confermi?",
            &[&ora, &dove, cartella],
        ),
        Azione::Elimina => tf(
            "Ogni giorno alle {0}, senza chiedere altro, i doppioni esatti in «{1}» saranno eliminati PER SEMPRE: non si possono recuperare. Per ogni gruppo resta il file più vecchio. Confermi?",
            &[&ora, &dove],
        ),
        Azione::Backup { id } => tf(
            "Ogni giorno alle {0} parte da solo il backup {1}: una versione nuova nella destinazione, quelle in più vanno nel Cestino. Confermi?",
            &[&ora, id],
        ),
        Azione::Spotify { .. } => tf("Ogni giorno alle {0} si controlla se tocca la copia Spotify. Confermi?", &[&ora]),
    }
}

impl Pianifica {
    fn riempi(&mut self) {
        self.tab.svuota_tenendo_firma();
        for j in pianifica::carica() {
            let ultimo = pianifica::riassunto(pianifica::ultimo(&j.id).as_ref());
            let quale = match &j.azione {
                None => 0,
                Some(Azione::Cestino) => 1,
                Some(Azione::Sposta { .. }) => 2,
                Some(Azione::Elimina) => 3,
                Some(Azione::Backup { .. }) => AZIONI.len(),
                Some(Azione::Spotify { .. }) => AZIONI.len() + 1,
            };
            let azione = match AZIONI.get(quale) {
                Some(a) => t(a),
                None if quale == AZIONI.len() => t("Backup"),
                None => t("Spotify"),
            };
            // spenta dal telefono (Remoto): resta in elenco, il sistema non la lancia
            let ora = if j.spenta { tf("{0} (spenta)", &[&j.ora]) } else { j.ora.clone() };
            let valori = vec![j.nome.clone(), j.comando.join(" "), ora, ultimo, azione];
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
        let ora = self.campi.testo("ora").trim().to_string();
        let nome = format!("{tipo}: {nome_c}");
        let azione = match (self.campi.indice("tipo"), self.campi.indice("azione")) {
            (0, 1) => Some(Azione::Cestino),
            (0, 2) => {
                let Some(d) = self.campi.cartella_valida("destinazione", f, "destinazione") else { return };
                Some(Azione::Sposta { cartella: d.display().to_string() })
            }
            (0, 3) => Some(Azione::Elimina),
            _ => None,
        };
        let Some(azione) = azione else {
            self.registra(f, &nome, &ora, &comando, None);
            return;
        };
        if let Err(e) = pianifica::controlla_azione(&comando, &azione) {
            f.mostra_errore(&t("Pianifica"), e);
            return;
        }
        let domanda = regola(&azione, &ora, &c.display().to_string());
        let per_sempre = azione == Azione::Elimina;
        f.chiedi::<Pianifica>(&t("Pianifica"), domanda, move |s, f| {
            s.registra(f, &nome, &ora, &comando, Some(azione));
        });
        if per_sempre {
            f.segna_irreversibile();
        }
    }

    fn registra(&mut self, f: &mut Finestra, nome: &str, ora: &str, comando: &[String], azione: Option<Azione>) {
        match pianifica::aggiungi_con(nome, ora, comando, azione) {
            Ok(j) => {
                self.aggiorna(f);
                f.stato(tf("Pianificata: {0} alle {1}.", &[&j.nome, &j.ora]));
            }
            Err(e) => f.mostra_errore(&t("Pianifica"), e),
        }
    }

    /// «Esegui ora»: un giro subito, con l'eventuale azione (dopo la conferma).
    pub fn esegui_ora(&mut self, f: &mut Finestra) {
        let Some(riga) = self.selezionata(f) else { return };
        // si decide su cio' che gira davvero, cioe' quello scritto adesso sul disco
        let Some(j) = pianifica::carica().into_iter().find(|j| j.id == riga.id) else {
            self.aggiorna(f);
            return;
        };
        if j.azione.is_none() {
            Self::gira(f, j.id);
            return;
        }
        let per_sempre = j.azione == Some(Azione::Elimina);
        let mut domanda = tf("Eseguire adesso «{0}»? Agisce subito sui doppioni trovati.", &[&j.nome]);
        if let Some(a) = &j.azione {
            domanda = format!("{domanda}\n\n{}", regola(a, &j.ora, j.comando.get(2).map_or("", String::as_str)));
        }
        f.chiedi::<Pianifica>(&t("Pianifica"), domanda, move |_, f| Self::gira(f, j.id));
        if per_sempre {
            f.segna_irreversibile();
        }
    }

    fn gira(f: &mut Finestra, id: String) {
        f.in_fondo::<Pianifica, Map<String, Value>>(
            &t("Controllo pianificato"),
            false,
            move |_, _| pianifica::giro(&id, &pianifica::esegui_cli),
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
            self.campi.campo(ui, "ora", &t("ogni giorno alle"), 70.0);
        });
        let doppioni = self.campi.indice("tipo") == 0;
        if doppioni {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Azione"));
                self.campi.tendina(ui, "azione", "", 230.0);
            });
        }
        let azione = if doppioni { self.campi.indice("azione") } else { 0 };
        if azione == 2 {
            self.campi.cartella(ui, p, "destinazione", &t("Destinazione"));
        }
        let nota = if azione == 0 {
            "Solo anteprima: non cancella e non sposta niente. Per agire apri la scheda e conferma."
        } else {
            "Agisce da sola ogni giorno: solo doppioni esatti, di ogni gruppo resta il file più vecchio."
        };
        ui.label(RichText::new(t(nota)).color(p.tenue));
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
