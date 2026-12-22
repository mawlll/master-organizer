// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Aggiornamenti automatici: una lista a parte di programmi che si aggiornano da soli, ogni 24 ore
//! o ogni 7 giorni, finche' il programma e' aperto (anche nell'area di notifica). Si mettono in
//! lista da «Programmi installati». Un programma alla volta, senza finestre; quello che non e' in
//! lista non si tocca mai. Se mancano i permessi di amministratore lo dice, non insiste.

use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::aggiorna::automatico::{self, Impostazione, Riepilogo};
use organizer_core::{ambiente, pacchetti_linux as pl, t, tf};

use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};

/// Ogni quanto si guarda se e' ora del giro.
const OGNI: Duration = Duration::from_secs(15 * 60);

pub struct AggiornamentiAuto {
    /// winget o brew; `None` = questo sistema non si aggiorna da solo
    fam: Option<&'static str>,
    pub imp: Impostazione,
    pub ultimo_esito: String,
    pub ultimo: u64,
    /// «resta nell'area di notifica quando chiudo la finestra» (la stessa scelta di Impostazioni)
    vassoio: bool,
    prossimo: Option<Instant>,
}

impl Default for AggiornamentiAuto {
    fn default() -> Self {
        let fam = if ambiente::windows() { Some("winget") } else { pl::famiglia(None).filter(|f| *f == "brew") };
        let vero = !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some();
        AggiornamentiAuto {
            fam,
            imp: if vero { automatico::carica() } else { Impostazione::default() },
            ultimo_esito: if vero { automatico::ultimo_esito() } else { String::new() },
            ultimo: if vero { automatico::ultimo() } else { 0 },
            vassoio: vero && resta_alla_chiusura(),
            prossimo: None,
        }
    }
}

impl AggiornamentiAuto {
    fn salva(&mut self, f: &mut Finestra) {
        if let Err(e) = automatico::salva(&self.imp) {
            f.mostra_errore(&t("Aggiornamenti automatici"), e);
            self.imp = automatico::carica();
        }
    }

    /// Rilegge la lista (anche se «Programmi installati» ha aggiunto qualcosa).
    pub fn rileggi(&mut self) {
        self.imp = automatico::carica();
        self.ultimo_esito = automatico::ultimo_esito();
        self.ultimo = automatico::ultimo();
        self.vassoio = resta_alla_chiusura();
    }

    /// Il giro: legge cosa c'e' di nuovo, aggiorna quelli in lista, dice com'e' andata. `a_mano` =
    /// premuto il pulsante: la notifica del sistema e' solo per i giri da soli.
    pub fn giro(&mut self, f: &mut Finestra, a_mano: bool) {
        let Some(fam) = self.fam else { return };
        let ctx = f.ctx().clone();
        f.in_fondo::<AggiornamentiAuto, Riepilogo>(
            &t("Aggiornamenti automatici"),
            true,
            move |ferma, av| {
                let r = automatico::giro(fam, ferma, &|i, n| av.av(i, n));
                ctx.request_repaint();
                r
            },
            move |s, r, f| {
                s.rileggi();
                f.stato(r.testo());
                // i giri da soli non aprono finestre (a programma nascosto fermerebbero i giorni dopo)
                if !a_mano && r.da_dire() && !cfg!(test) {
                    organizer_core::notifica::manda(&t("Aggiornamenti automatici"), &r.testo());
                }
            },
        );
    }
}

impl Scheda for AggiornamentiAuto {
    fn titolo(&self) -> &'static str {
        "Aggiornamenti automatici"
    }

    fn sezione(&self) -> &'static str {
        "AggiornamentiAuto"
    }

    fn automazione_attiva(&self) -> bool {
        self.fam.is_some() && !self.imp.voci.is_empty()
    }

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.rileggi();
    }

    fn tic(&mut self, f: &mut Finestra) {
        if !self.automazione_attiva() || (cfg!(test) && ambiente::variabile_piena("ORGANIZER_DATI").is_none()) {
            return;
        }
        let ora = Instant::now();
        // il primo giro cinque minuti dopo l'apertura: prima si lascia partire il computer
        let quando = *self.prossimo.get_or_insert(ora + Duration::from_secs(300));
        if ora < quando {
            f.ctx().request_repaint_after(quando - ora);
            return;
        }
        // occupata o con una domanda aperta: si riprova fra poco
        let libera = !f.occupato() && f.dialogo().is_none();
        self.prossimo = Some(ora + if libera { OGNI } else { Duration::from_secs(60) });
        f.ctx().request_repaint_after(Duration::from_secs(60));
        if libera && automatico::da_fare() {
            self.giro(f, false);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if self.fam.is_none() {
            ui.label(RichText::new(t("Questo sistema non si aggiorna da solo: serve una password a ogni giro.")).color(p.errore));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Controlla e aggiorna")).color(p.testo));
            let prima = self.imp.giorni;
            ui.radio_value(&mut self.imp.giorni, 1, t("ogni 24 ore"));
            ui.radio_value(&mut self.imp.giorni, 7, t("ogni 7 giorni"));
            if self.imp.giorni != prima {
                self.salva(f);
            }
        });
        ui.label(
            RichText::new(t("Solo i programmi di questa lista, uno alla volta e senza finestre, finché Master Organizer è aperto. Per metterne uno: «Programmi installati», spunta e premi «Metti nell'aggiornamento automatico»."))
                .color(p.tenue),
        );
        if crate::vassoio::disponibile() {
            ui.add_space(4.0);
            if ui.checkbox(&mut self.vassoio, t("chiudendo la finestra, resta nell'area di notifica (accanto all'orologio)")).changed()
                && let Err(e) = organizer_core::impostazioni::metti_generale("vassoio", serde_json::Value::from(self.vassoio)).and_then(|_| {
                    let chiusura = if self.vassoio { "vassoio" } else { "chiedi" };
                    organizer_core::impostazioni::metti_generale("chiusura", serde_json::Value::from(chiusura))
                })
            {
                f.mostra_errore(&t("Aggiornamenti automatici"), e);
            }
            if !self.vassoio && !self.imp.voci.is_empty() {
                ui.label(RichText::new(t("Senza l'area di notifica, chiudendo la finestra il programma si ferma e gli aggiornamenti non partono.")).color(p.errore));
            }
        }
        ui.add_space(6.0);
        let mut via = None;
        if self.imp.voci.is_empty() {
            ui.label(RichText::new(t("Nessun programma in lista.")).color(p.muto));
        }
        egui::ScrollArea::vertical().id_salt("auto_lista").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            for v in &self.imp.voci {
                ui.horizontal(|ui| {
                    if ui.add(Pulsante::new(t("Togli"), p)).clicked() {
                        via = Some(v.id.clone());
                    }
                    let nome = if v.nome.is_empty() { v.id.clone() } else { format!("{} ({})", v.nome, v.id) };
                    ui.add(egui::Label::new(RichText::new(nome).color(p.testo)).truncate());
                });
            }
        });
        if let Some(id) = via {
            match automatico::togli(&id) {
                Ok(()) => self.rileggi(),
                Err(e) => f.mostra_errore(&t("Aggiornamenti automatici"), e),
            }
        }
        ui.add_space(6.0);
        let quando = if self.ultimo == 0 {
            t("Mai controllato.")
        } else {
            let d = chrono::DateTime::from_timestamp(i64::try_from(self.ultimo).unwrap_or(0), 0)
                .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
                .unwrap_or_default();
            tf("Ultimo controllo: {0}.", &[&d])
        };
        ui.label(RichText::new(quando).color(p.testo));
        if !self.ultimo_esito.is_empty() {
            ui.add(egui::Label::new(RichText::new(&self.ultimo_esito).color(p.tenue)).wrap());
        }
        ui.add_space(6.0);
        let pronto = !f.occupato() && !self.imp.voci.is_empty();
        if ui.add(Pulsante::new(t("Controlla e aggiorna adesso"), p).attivo(pronto)).clicked() {
            self.giro(f, true);
        }
    }
}

#[cfg(test)]
#[path = "prove/aggiornamenti_auto.rs"]
mod prove;

/// La X della finestra lascia il programma acceso come icona?
fn resta_alla_chiusura() -> bool {
    match organizer_core::impostazioni::generale_testo("chiusura").as_str() {
        "vassoio" => true,
        "chiudi" => false,
        _ => organizer_core::impostazioni::generale_si_no("vassoio"),
    }
}
