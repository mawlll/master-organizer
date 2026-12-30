// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salute dei dischi: cosa dicono di se' i dischi (SMART), con un giudizio in parole semplici.
//! Legge e basta.

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::lingua::segna;
use organizer_core::pianifica;
use organizer_core::smart::{self, Disco, Giudizio, SMARTMONTOOLS};
use organizer_core::{t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Salute {
    pub tab: Tabella<()>,
    /// gli errori del sistema qui non si leggono: il giudizio viene solo da SMART
    pub senza_registro: bool,
    /// la pianificazione quotidiana con l'avviso, se attiva
    pub avviso: Option<String>,
}

impl Default for Salute {
    fn default() -> Self {
        let mut tab = Tabella::new(
            &["disco", "tipo", "misura", "giudizio", "temperatura", "usura", "ore acceso", "errori", "perché"],
            &[230.0, 50.0, 80.0, 110.0, 90.0, 60.0, 90.0, 60.0, 280.0],
        );
        // i dischi si leggono e basta: spunte e conteggio non servono
        tab.senza_spunte = true;
        Salute { avviso: None, tab, senza_registro: false }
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

/// L'avviso per i dischi che danno errori veri. Senza numeri di serie: finisce anche nelle notifiche.
fn testo_in_errore(nomi: &[String]) -> String {
    tf(
        "Questi dischi sono in errore, anche se SMART o Windows li dicono sani. Non scriverci, niente chkdsk, copia subito quello che conta (sezione «Salva da un disco»). Se fanno rumori meccanici ripetitivi, spegnili.\n{0}",
        &[&nomi.join("\n")],
    )
}

/// La pianificazione che guarda i dischi ogni giorno, se c'e'.
fn avviso_pianificato() -> Option<String> {
    pianifica::carica().into_iter().find(|j| j.comando == COMANDO).map(|j| j.id)
}

const COMANDO: [&str; 2] = ["dischi", "--avvisa"];

impl Salute {
    /// «Avvisami se un disco peggiora»: un controllo al giorno del sistema, anche a finestra chiusa.
    pub fn attiva_avviso(&mut self, f: &mut Finestra) {
        let mut domanda = t("Controllare tutti i dischi del computer ogni giorno alle 12:00 e avvisarti se uno peggiora?");
        if organizer_core::ambiente::windows() {
            domanda = format!("{domanda}\n{}", t("Senza permessi di amministratore Windows dice solo se un disco sta bene o no."));
        }
        f.chiedi::<Salute>(&t("Salute dei dischi"), domanda, |_, f| {
            f.in_fondo::<Salute, Result<(), String>>(
                &t("Salute dei dischi"),
                false,
                |_, _| {
                    Ok(pianifica::aggiungi(&t("Salute dei dischi"), "12:00", &COMANDO).map(|_| ()).map_err(|e| e.to_string()))
                },
                |s, esito, f| {
                    match esito {
                        Ok(()) => f.stato(t("Ogni giorno alle 12:00 controllo i dischi.")),
                        Err(e) => f.attenzione(&t("Salute dei dischi"), e),
                    }
                    s.avviso = avviso_pianificato();
                },
            );
        });
    }

    /// «Non avvisarmi più».
    pub fn togli_avviso(&mut self, f: &mut Finestra) {
        let Some(id) = self.avviso.clone() else { return };
        f.in_fondo::<Salute, Result<(), String>>(
            &t("Salute dei dischi"),
            false,
            move |_, _| Ok(pianifica::togli(&id).map(|_| ()).map_err(|e| e.to_string())),
            |s, esito, f| {
                if let Err(e) = esito {
                    f.attenzione(&t("Salute dei dischi"), e);
                }
                s.avviso = avviso_pianificato();
            },
        );
    }

    /// `dettagli`: col permesso dell'amministratore, per temperatura, usura e ore.
    pub fn controlla(&mut self, dettagli: bool, f: &mut Finestra) {
        if smart::manca_smartctl() {
            f.avviso(&t("Salute dei dischi"), tf("Serve {0}: premi «Installa».", &[&SMARTMONTOOLS.nome]));
            return;
        }
        f.in_fondo::<Salute, (Vec<Disco>, bool)>(
            &t("Salute dei dischi"),
            false,
            move |_, _| Ok((smart::leggi(dettagli)?, smart::eventi::leggibile())),
            |s, (dischi, registro), f| {
                s.senza_registro = !registro;
                s.tab.svuota(f, Vec::new());
                let mut malati = Vec::new();
                let mut in_errore = Vec::new();
                for d in &dischi {
                    let (g, motivi) = d.giudizio();
                    let (mut nome, tag) = giudizio(g);
                    if d.in_errore() {
                        nome = t("IN ERRORE");
                        in_errore.push(d.nome.clone());
                    } else if g == Giudizio::Pericolo {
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
                if !in_errore.is_empty() {
                    f.attenzione(&t("Salute dei dischi"), testo_in_errore(&in_errore));
                }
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

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.avviso = avviso_pianificato();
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
        if smart::consigliato_smartctl() {
            ui.horizontal(|ui| {
                ui.label(tf("Per leggere anche i dischi USB serve {0}: installalo, poi premi «Controllo completo».", &[&SMARTMONTOOLS.nome]));
                if ui.add(crate::pulsanti::Pulsante::new(t("Installa"), p)).clicked() {
                    crate::esterni_ui::installa::<Salute>(f, &SMARTMONTOOLS, false, smart::smartctl_windows, |_| {});
                }
            });
        }
        match Tabella::<()>::pulsanti(ui, p, &["Controllo veloce", "Controllo completo"], true) {
            Some(0) => self.controlla(false, f),
            Some(1) => self.controlla(true, f),
            _ => {}
        }
        if self.avviso.is_some() {
            ui.label(RichText::new(t("Avviso attivo: ogni giorno alle 12:00 controllo tutti i dischi del computer.")).color(p.ok));
        }
        let voce = if self.avviso.is_some() { segna("Non avvisarmi più") } else { segna("Avvisami se un disco peggiora") };
        if Tabella::<()>::pulsanti(ui, p, &[voce], !f.occupato()) == Some(0) {
            if self.avviso.is_some() { self.togli_avviso(f) } else { self.attiva_avviso(f) }
        }
        if self.senza_registro {
            ui.label(RichText::new(t("Gli errori registrati dal sistema qui non si possono controllare: il giudizio viene solo da SMART.")).color(p.muto));
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/salute.rs"]
mod prove;
