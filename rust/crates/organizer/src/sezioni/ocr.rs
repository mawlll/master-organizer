// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! PDF ricercabili: le scansioni (e le foto di documenti) diventano PDF in cui si puo' cercare e
//! copiare il testo. Il riconoscimento gira tutto sul computer, con Tesseract.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::ocr::{self, Attrezzi, LINGUE, TESSERACT, Voce};
use organizer_core::esterni::GHOSTSCRIPT;
use organizer_core::{Errore, lingua, nuvola, pdf_cbz, t, tf};

use super::con_cloud;
use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Ocr {
    pub campi: Campi,
    pub tab: Tabella<Option<Voce>>,
    /// dove stanno i due programmi; `None` = non ci sono. Si rileggono aprendo la sezione.
    pub tesseract: Option<PathBuf>,
    pub ghostscript: Option<PathBuf>,
}

impl Default for Ocr {
    fn default() -> Self {
        let nomi: Vec<&'static str> = LINGUE.iter().map(|l| l.3).collect();
        let mut campi = Campi::nuovi()
            .con_testo("cartella", "")
            .con_spunta("sotto", false)
            .con_spunta("immagini", false)
            .con_scelta("lingua", &nomi)
            .fuori_firma(&["lingua"]);
        let mia = ocr::lingua_di(lingua::attuale());
        campi.metti_indice("lingua", LINGUE.iter().position(|l| l.0 == mia).unwrap_or(0));
        Ocr {
            campi,
            tab: Tabella::new(&["file", "pagine", "da leggere", "stato"], &[520.0, 70.0, 90.0, 320.0]),
            tesseract: None,
            ghostscript: None,
        }
    }
}

impl Ocr {
    pub fn rileggi(&mut self) {
        self.tesseract = ocr::trova_tesseract();
        self.ghostscript = pdf_cbz::trova_ghostscript();
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let (sotto, immagini) = (self.campi.spunta("sotto"), self.campi.spunta("immagini"));
        let base = c.clone();
        f.in_fondo::<Ocr, (Vec<Voce>, usize)>(
            &t("PDF ricercabili"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let v = ocr::piano(&c, sotto, immagini, ferma, Some(&g))?;
                Ok((v, nuvola::saltati()))
            },
            move |s, (v, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let da_fare = v.iter().filter(|x| x.problema.is_empty() && !x.da_leggere.is_empty()).count();
                f.stato(con_cloud(tf("{0} file, {1} da rendere ricercabili.", &[&v.len(), &da_fare]), cloud));
                for x in v {
                    let nome = x.file.strip_prefix(&base).unwrap_or(&x.file).display().to_string();
                    let stato = if !x.problema.is_empty() {
                        x.problema.clone()
                    } else if x.da_leggere.is_empty() {
                        t("si può già cercare")
                    } else {
                        t("da leggere")
                    };
                    let pronta = x.problema.is_empty() && !x.da_leggere.is_empty();
                    let valori = vec![nome, x.pagine.to_string(), x.da_leggere.len().to_string(), stato];
                    let come = if pronta { Come::default() } else { Come::spenta().bloccato(true).tag(Tag::Spento) };
                    s.tab.aggiungi(pronta.then_some(x), valori, come);
                }
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Voce> = self.tab.scelti(f, &firma).into_iter().flatten().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        self.rileggi();
        let Some(tesseract) = self.tesseract.clone() else {
            f.attenzione(&t("PDF ricercabili"), tf("Serve {0}: premi «Installa».", &[&TESSERACT.nome]));
            return;
        };
        let ghostscript = self.ghostscript.clone();
        if ghostscript.is_none() && scelti.iter().any(|v| v.file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))) {
            f.attenzione(&t("PDF ricercabili"), tf("Serve {0}: premi «Installa».", &[&GHOSTSCRIPT.nome]));
            return;
        }
        let Some((codice, _, byte, nome)) = LINGUE.get(self.campi.indice("lingua")).copied() else { return };
        let cerca = tesseract.clone();
        f.in_fondo::<Ocr, bool>(
            &t("PDF ricercabili"),
            false,
            // Tesseract dice le lingue che ha: al primo avvio puo' metterci secondi
            move |_, _| Ok(!ocr::lingue_pronte(&cerca).iter().any(|(c, _)| c == codice)),
            move |_, manca, f| Self::chiedi_e_leggi(f, scelti, (tesseract, ghostscript), (codice, byte, nome), manca),
        );
    }

    fn chiedi_e_leggi(
        f: &mut Finestra,
        scelti: Vec<Voce>,
        (tesseract, ghostscript): (PathBuf, Option<PathBuf>),
        (codice, byte, nome): (&'static str, u64, &'static str),
        manca: bool,
    ) {
        let pagine: usize = scelti.iter().map(|v| v.da_leggere.len()).sum();
        let mut domanda = tf(
            "Leggere il testo di {0} pagine in {1} file?\nNasce un PDF nuovo accanto a ognuno; gli originali restano. Qualche secondo a pagina.",
            &[&pagine, &scelti.len()],
        );
        if manca {
            domanda.push_str("\n\n");
            domanda.push_str(&tf(
                "La prima volta scarica la lingua {0} da GitHub ({1}).",
                &[&nome, &organizer_core::analisi::misura(byte as f64)],
            ));
        }
        f.chiedi::<Ocr>(&t("PDF ricercabili"), domanda, move |_, f| {
            f.in_fondo::<Ocr, (usize, Vec<String>)>(
                &t("PDF ricercabili"),
                true,
                move |ferma, av| {
                    if manca {
                        let scarico = |fatti: u64, totale: u64| av.con_unita((fatti / 1024) as usize, (totale / 1024) as usize, "KB");
                        ocr::scarica_lingua(codice, ferma, &scarico)?;
                    }
                    let a = Attrezzi { tesseract, ghostscript, lingue: vec![codice.to_string()] };
                    let (mut fatti, mut errori) = (0, Vec::new());
                    for (i, v) in scelti.iter().enumerate() {
                        if ferma.richiesto() {
                            break;
                        }
                        av.con_unita(i, scelti.len(), "file");
                        match ocr::rendi_ricercabile(v, &a, ferma, None) {
                            Ok(_) => fatti += 1,
                            Err(Errore::Annullato) => break,
                            Err(e) => errori.push(format!("{}: {e}", v.file.display())),
                        }
                    }
                    Ok((fatti, errori))
                },
                |s, (fatti, errori), f| {
                    s.tab.svuota(f, s.campi.firma());
                    f.stato(tf("{0} PDF ricercabili fatti.", &[&fatti]));
                    if !errori.is_empty() {
                        f.attenzione(&t("PDF ricercabili"), errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
                    }
                },
            );
        });
    }
}

impl Scheda for Ocr {
    fn titolo(&self) -> &'static str {
        "PDF ricercabili"
    }

    fn sezione(&self) -> &'static str {
        "Ocr"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.rileggi();
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            self.campi.tendina(ui, "lingua", &t("Lingua dei documenti"), 170.0);
            self.campi.casella(ui, "immagini", &t("anche le foto (JPG, PNG, TIFF)"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
        });
        for (e, manca) in [(&TESSERACT, self.tesseract.is_none()), (&GHOSTSCRIPT, self.ghostscript.is_none())] {
            if manca {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tf("Manca {0}.", &[&e.nome])).color(p.errore));
                    if ui.add(Pulsante::new(tf("Installa {0}", &[&e.nome]), p)).clicked() {
                        let trova: fn() -> Option<PathBuf> =
                            if e.nome == TESSERACT.nome { ocr::trova_tesseract } else { pdf_cbz::trova_ghostscript };
                        crate::esterni_ui::installa::<Ocr>(f, e, false, trova, Ocr::rileggi);
                    }
                });
            }
        }
        ui.label(RichText::new(t("Il testo si legge qui sul computer: i documenti non vanno da nessuna parte.")).color(p.muto));
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Anteprima", "Rendi ricercabili gli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/ocr.rs"]
mod prove;
