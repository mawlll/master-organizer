// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! PDF e fumetti (`SchedaPdf`): comprime i PDF con Ghostscript, oppure chiude ogni cartella
//! in un fumetto .cbz verificato.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::pdf_cbz::{self, Modo};
use organizer_core::lingua::segna;
use organizer_core::{nuvola, t, tf};

use super::con_cloud;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub const MODI: [&str; 2] = ["comprimi PDF", "cartelle in fumetti .cbz"];
pub const RISULTATI: [&str; 2] = ["affianca x_compressed.pdf", "sostituisci (originale al Cestino)"];

/// (elemento, esito, in evidenza)
pub type Esito1 = (PathBuf, String, bool);

pub struct Pdf {
    pub campi: Campi,
    pub tab: Tabella<PathBuf>,
    /// Ghostscript trovato all'apertura, come in Python
    pub gs: Option<PathBuf>,
    /// il modo con cui e' stata fatta l'anteprima
    pub modo_anteprima: Option<usize>,
}

impl Default for Pdf {
    fn default() -> Self {
        let qualita: Vec<&'static str> = pdf_cbz::QUALITA.iter().map(|q| q.0).collect();
        Pdf {
            campi: Campi::nuovi()
                .con_scelta("modo", &MODI)
                .con_testo("cartella", "")
                .con_scelta("qualita", &qualita)
                .con_scelta("modo_pdf", &RISULTATI)
                .con_spunta("sotto", true)
                .con_spunta("cestina", false),
            tab: Tabella::new(&["elemento", "esito"], &[640.0, 300.0]),
            gs: pdf_cbz::trova_ghostscript(),
            modo_anteprima: None,
        }
    }
}

impl Pdf {
    /// «Installa Ghostscript» / «Aggiorna Ghostscript».
    pub fn installa_ghostscript(&mut self, f: &mut Finestra) {
        crate::esterni_ui::installa::<Pdf>(
            f,
            &organizer_core::esterni::GHOSTSCRIPT,
            self.gs.is_some(),
            pdf_cbz::trova_ghostscript,
            |s| s.gs = pdf_cbz::trova_ghostscript(),
        );
    }

    /// Cambio modo = l'anteprima vecchia non vale piu' (cartelle trattate come PDF e viceversa).
    pub fn cambio_modo(&mut self, f: &mut Finestra) {
        let c_era = !self.tab.is_empty();
        self.tab.svuota(f, self.campi.firma());
        self.modo_anteprima = None;
        if c_era {
            f.stato(t("Modo cambiato: rifai l'anteprima."));
        }
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let modo = self.campi.indice("modo");
        let pdf = modo == 0;
        self.modo_anteprima = Some(modo);
        let sotto = self.campi.spunta("sotto");
        f.in_fondo::<Pdf, (Vec<PathBuf>, usize)>(
            &t("Anteprima"),
            false,
            move |_, _| {
                let lista = if pdf { pdf_cbz::piano_pdf(&c, sotto) } else { pdf_cbz::piano_cbz(&c) };
                Ok((lista, nuvola::saltati()))
            },
            move |s, (lista, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let n = lista.len();
                for p in lista {
                    // sparito fra la ricerca e l'elenco
                    let Ok(m) = std::fs::metadata(&p) else { continue };
                    let dim = if pdf { misura(m.len() as f64) } else { t("cartella") };
                    let testo = p.display().to_string();
                    s.tab.aggiungi(p, vec![testo, dim], Come::default());
                }
                let testo = if pdf { tf("{0} PDF.", &[&n]) } else { tf("{0} cartelle.", &[&n]) };
                f.stato(con_cloud(testo, cloud));
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if lista.is_empty() {
            return;
        }
        let modo = self.campi.indice("modo");
        if self.modo_anteprima != Some(modo) {
            f.avviso(&t("PDF e fumetti"), t("Rifai l'anteprima: il modo è cambiato."));
            return;
        }
        let pdf = modo == 0;
        let gs = self.gs.clone();
        if pdf && gs.is_none() {
            f.attenzione("PDF", tf("Serve Ghostscript: {0}", &[&pdf_cbz::come_installare_ghostscript()]));
            return;
        }
        let sostituisci = self.campi.indice("modo_pdf") == 1;
        let cestina = self.campi.spunta("cestina");
        let cosa = if pdf {
            tf("Comprimere {0} PDF?\n", &[&lista.len()])
                + &if sostituisci {
                    t("L'originale va al Cestino e la copia compressa prende il suo nome.")
                } else {
                    t("La copia compressa va accanto, l'originale resta.")
                }
        } else {
            tf("Creare {0} archivi .cbz?", &[&lista.len()])
                + &if cestina { t("\nOgni cartella archiviata va poi al Cestino.") } else { String::new() }
        };
        let qualita = pdf_cbz::QUALITA.get(self.campi.indice("qualita")).map_or("ebook", |q| q.1);
        let modo_pdf = if sostituisci { Modo::Sostituisci } else { Modo::Affianca };
        f.chiedi::<Pdf>(&t("Esegui"), cosa, move |_, f| {
            f.in_fondo::<Pdf, (Vec<Esito1>, usize)>(
                &t("PDF e fumetti"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    let mut esiti = Vec::new();
                    for (i, p) in lista.iter().enumerate() {
                        if ferma.richiesto() {
                            break;
                        }
                        let esito = match (&gs, pdf) {
                            (Some(gs), true) => pdf_cbz::comprimi_uno(gs, p, qualita, modo_pdf, pdf_cbz::ATTESA).map(
                                |(e, prima, dopo)| {
                                    let testo = if dopo > 0 {
                                        format!("{e}: {} -> {}", misura(prima as f64), misura(dopo as f64))
                                    } else {
                                        e.testo.clone()
                                    };
                                    (testo, e.avviso)
                                },
                            ),
                            _ => pdf_cbz::crea_cbz(p, cestina).map(|(e, dest)| {
                                let nome =
                                    dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                (format!("{nome} ({e})"), e.avviso)
                            }),
                        };
                        esiti.push(match esito {
                            Ok((testo, avviso)) => (p.clone(), testo, avviso),
                            Err(e) => (p.clone(), tf("errore: {0}", &[&e]), true),
                        });
                        g(i + 1, lista.len());
                    }
                    Ok((esiti, nuvola::saltati()))
                },
                |s, (esiti, cloud), f| {
                    s.tab.svuota(f, s.campi.firma());
                    let n = esiti.len();
                    for (p, e, problema) in esiti {
                        let tag = if problema { Tag::Problema } else { Tag::Nessuno };
                        let testo = p.display().to_string();
                        s.tab.aggiungi(p, vec![testo, e], Come::spenta().tag(tag));
                    }
                    f.stato(con_cloud(tf("Fatto: {0} elementi.", &[&n]), cloud));
                },
            );
        });
    }
}

impl Scheda for Pdf {
    fn titolo(&self) -> &'static str {
        "PDF e fumetti"
    }

    fn sezione(&self) -> &'static str {
        "Pdf"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let mut cambiato = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Modo"));
            cambiato = self.campi.tendina(ui, "modo", "", 200.0);
            match &self.gs {
                Some(gs) => ui.label(RichText::new(tf("Ghostscript: {0}", &[&gs.display()])).color(p.ok)),
                None => ui.label(RichText::new(t("Ghostscript non trovato: serve per i PDF.")).color(p.errore)),
            };
        });
        // installa o aggiorna con il gestore di pacchetti del sistema (winget, Homebrew, apt, pacman)
        let voce = if self.gs.is_some() { segna("Aggiorna Ghostscript") } else { segna("Installa Ghostscript") };
        if Tabella::<()>::pulsanti(ui, p, &[voce], !f.occupato()) == Some(0) {
            self.installa_ghostscript(f);
        }
        if cambiato {
            self.cambio_modo(f);
        }
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label("PDF");
            self.campi.tendina(ui, "qualita", &t("qualita'"), 130.0);
            self.campi.tendina(ui, "modo_pdf", &t("risultato"), 240.0);
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("CBZ"));
            self.campi.casella(ui, "cestina", &t("cartella al Cestino dopo l'archivio verificato"));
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
#[path = "prove/pdf.rs"]
mod prove;
