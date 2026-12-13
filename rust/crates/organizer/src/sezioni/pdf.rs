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

pub const MODI: [&str; 3] = ["comprimi PDF", "cartelle in fumetti .cbz", segna("unisci, dividi, ruota, password")];
/// Cosa fa il terzo modo, nell'ordine del menu.
pub const OPERAZIONI: [&str; 5] = [
    segna("unisci gli spuntati in un PDF"),
    segna("dividi: pagine scelte, o un file per pagina"),
    segna("ruota le pagine"),
    segna("metti la password"),
    segna("togli la password"),
];
/// Gli angoli, in senso orario.
pub const ANGOLI: [(i64, &str); 3] = [(90, segna("90° a destra")), (180, "180°"), (270, segna("90° a sinistra"))];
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
                .con_spunta("cestina", false)
                .con_scelta("operazione", &OPERAZIONI)
                .con_scelta("angolo", &ANGOLI.map(|a| a.1))
                .con_testo("pagine", "")
                // la password non si salva e non si ricorda da nessuna parte
                .con_testo("password", "")
                .con_testo("password2", "")
                .segreti(&["password", "password2"])
                .fuori_firma(&["operazione", "angolo", "pagine", "password", "password2"]),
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
        let pdf = modo != 1;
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
        if modo == 2 {
            self.strumenti_pdf(f, lista);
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

    /// Unisci, dividi, ruota, password: file nuovi accanto, gli originali restano.
    fn strumenti_pdf(&mut self, f: &mut Finestra, lista: Vec<PathBuf>) {
        let operazione = self.campi.indice("operazione");
        let pagine = self.campi.testo("pagine");
        let password = self.campi.grezzo("password");
        let gradi = ANGOLI.get(self.campi.indice("angolo")).map_or(90, |a| a.0);
        if operazione == 0 && lista.len() < 2 {
            f.avviso(&t("PDF e fumetti"), t("Per unire servono almeno due PDF."));
            return;
        }
        if operazione >= 3 && password.is_empty() {
            f.avviso(&t("PDF e fumetti"), t("Scrivi la password."));
            return;
        }
        // un refuso nel mettere la password chiude il PDF per sempre: si scrive due volte
        if operazione == 3 && password != self.campi.grezzo("password2") {
            f.avviso(&t("PDF e fumetti"), t("Le due password non coincidono."));
            return;
        }
        let mut domanda = tf("{0}: {1} PDF. Gli originali restano, i file nuovi nascono accanto.", &[
            &t(OPERAZIONI.get(operazione).copied().unwrap_or(OPERAZIONI[0])),
            &lista.len(),
        ]);
        let nota = match operazione {
            0 => Some(t("L'unione tiene le pagine: segnalibri e moduli compilabili non passano.")),
            3 => Some(t("L'originale resta accanto, senza password.")),
            _ => None,
        };
        if let Some(n) = nota {
            domanda = format!("{domanda}\n{n}");
        }
        f.chiedi::<Pdf>(&t("Esegui"), domanda, move |_, f| {
            f.in_fondo::<Pdf, Vec<Esito1>>(
                &t("PDF e fumetti"),
                true,
                move |ferma, av| {
                    use pdf_cbz::strumenti;
                    let nome = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let esito = |p: &PathBuf, r: Result<String, String>| match r {
                        Ok(testo) => (p.clone(), testo, false),
                        Err(e) => (p.clone(), tf("errore: {0}", &[&e]), true),
                    };
                    if operazione == 0 {
                        let r = strumenti::unisci(&lista).map(|u| nome(&u));
                        return Ok(lista.iter().map(|p| esito(p, r.clone())).collect());
                    }
                    let mut esiti = Vec::new();
                    for (i, p) in lista.iter().enumerate() {
                        if ferma.richiesto() {
                            break;
                        }
                        let r = match operazione {
                            1 => strumenti::dividi(p, &pagine).map(|v| match v.as_slice() {
                                [solo] => nome(solo),
                                molti => tf("{0} file", &[&molti.len()]),
                            }),
                            2 => strumenti::ruota(p, gradi, &pagine).map(|u| nome(&u)),
                            3 => strumenti::proteggi(p, &password).map(|u| nome(&u)),
                            _ => strumenti::sblocca(p, &password).map(|u| nome(&u)),
                        };
                        esiti.push(esito(p, r));
                        av.av(i + 1, lista.len());
                    }
                    Ok(esiti)
                },
                |s, esiti, f| {
                    s.tab.svuota(f, s.campi.firma());
                    let n = esiti.len();
                    for (p, e, problema) in esiti {
                        let tag = if problema { Tag::Problema } else { Tag::Nessuno };
                        let testo = p.display().to_string();
                        s.tab.aggiungi(p, vec![testo, e], Come::spenta().tag(tag));
                    }
                    f.stato(tf("Fatto: {0} elementi.", &[&n]));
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
        if self.campi.indice("modo") == 2 {
            ui.horizontal_wrapped(|ui| {
                self.campi.tendina(ui, "operazione", &t("Operazione"), 320.0);
                let operazione = self.campi.indice("operazione");
                if operazione == 2 {
                    self.campi.tendina(ui, "angolo", &t("Angolo"), 130.0);
                }
                if operazione == 1 || operazione == 2 {
                    self.campi.campo(ui, "pagine", &t("Pagine (es. 1-3, 5; vuoto = tutte)"), 140.0);
                }
                if operazione >= 3 {
                    self.campi.segreto(ui, "password", &t("Password"), 180.0);
                }
                if operazione == 3 {
                    self.campi.segreto(ui, "password2", &t("Ripeti la password"), 180.0);
                }
            });
        }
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
