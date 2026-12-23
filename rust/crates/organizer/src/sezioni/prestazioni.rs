// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Prestazioni nei giochi: le poche cose che contano davvero. Quelle di Windows che si cambiano senza
//! permessi si accendono, si spengono e si rimettono com'erano; la frequenza dello schermo si prova e torna
//! indietro da sola se non si conferma; il resto si legge, con una spiegazione e senza promesse.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{Color32, RichText, Ui};
use organizer_core::giochi::prestazioni::{self as prest, Interruttore, Stato};
use organizer_core::giochi::schermi::{self, Cambio, InProva, Schermo};
use organizer_core::giochi::stato_pc::{self, Giudizio, Riga};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use super::avviso_giochi;
use crate::campi::Campi;
use crate::ripresa::InCorso;
use crate::scheda::{Finestra, Scheda};
use crate::tema::Palette;

const TITOLO: &str = segna("Prestazioni nei giochi");
/// Quanto si aspetta una risposta prima di rimettere lo schermo com'era.
const ATTESA: Duration = Duration::from_secs(15);
const GAMEMODE: &str = "gamemoderun %command%";

#[derive(Default)]
pub struct Prestazioni {
    campi: Campi,
    letto: bool,
    pub interruttori: Vec<(Interruttore, Stato)>,
    piano: Option<String>,
    pub schermi: Vec<Schermo>,
    pub righe: Vec<Riga>,
    pub in_prova: Option<InProva>,
    /// la risposta a una prova sta andando a Windows: (si tiene, com'e' finita)
    risposta: Option<(bool, Receiver<Result<(), String>>)>,
}

/// Cosa si e' premuto in una riga.
enum Premuto {
    Imposta(Interruttore, bool),
    Rimetti(Interruttore),
}

fn spiegazione(ui: &mut Ui, p: &Palette, testo: &str) {
    ui.add(egui::Label::new(RichText::new(testo).color(p.muto)).wrap());
    ui.add_space(6.0);
}

impl Prestazioni {
    pub fn leggi(&mut self) {
        self.letto = true;
        self.interruttori = Interruttore::TUTTI.into_iter().filter_map(|i| Some((i, prest::stato(i)?))).collect();
        self.piano = prest::nome_piano();
        self.schermi = schermi::elenco();
        self.righe = stato_pc::leggi();
    }

    pub fn imposta(&mut self, i: Interruttore, acceso: bool, f: &mut Finestra) {
        match prest::imposta(i, acceso) {
            Ok(()) => f.stato(tf("{0}: fatto. «Rimetti com'era» torna indietro.", &[&t(i.nome())])),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
        self.leggi();
    }

    pub fn rimetti(&mut self, i: Interruttore, f: &mut Finestra) {
        match prest::rimetti(i) {
            Ok(()) => f.stato(tf("{0}: rimessa com'era.", &[&t(i.nome())])),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
        self.leggi();
    }

    /// Prova una frequenza: fuori dalla finestra, perche' lo schermo puo' restare nero un paio di secondi.
    pub fn prova(&mut self, schermo: &Schermo, hz: u32, f: &mut Finestra) {
        let (schermo, ctx) = (schermo.clone(), f.ctx().clone());
        // finche' la prova e' aperta il programma non riparte da solo: nessuno rimetterebbe lo schermo com'era
        let conto = InCorso::nuovo();
        let sveglia = move || {
            ctx.request_repaint();
            drop(conto);
        };
        f.in_fondo::<Prestazioni, InProva>(
            &t("Frequenza dello schermo"),
            false,
            move |_, _| Ok(InProva::avvia(Cambio::prova(&schermo, hz)?, ATTESA, sveglia)),
            |s, prova, _| s.in_prova = Some(prova),
        );
    }

    /// Risponde alla prova in corso. Arrivata tardi: lo schermo e' gia' tornato com'era, e lo dice
    /// [`Scheda::tic`]. In un filo suo: intanto un altro lavoro puo' tenere occupata la finestra.
    pub fn rispondi(&mut self, tieni: bool, f: &mut Finestra) {
        let Some(cambio) = self.in_prova.as_ref().and_then(InProva::risposta) else { return };
        self.in_prova = None;
        let (manda, arriva) = channel();
        self.risposta = Some((tieni, arriva));
        let (ctx, conto) = (f.ctx().clone(), InCorso::nuovo());
        std::thread::spawn(move || {
            let esito = if tieni { cambio.tieni() } else { cambio.annulla() };
            let _ = manda.send(esito.map_err(|e| e.to_string()));
            drop(conto);
            ctx.request_repaint();
        });
    }

    fn arrivata(&mut self, f: &mut Finestra) {
        let Some((tieni, arriva)) = &self.risposta else { return };
        match arriva.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(())) if *tieni => f.stato(t("Frequenza tenuta.")),
            Ok(Ok(())) => f.stato(t("Schermo riportato com'era.")),
            Ok(Err(e)) => f.attenzione(&t(TITOLO), e),
            Err(TryRecvError::Disconnected) => {}
        }
        self.risposta = None;
        self.leggi();
    }

    fn riga_interruttore(&self, ui: &mut Ui, p: &Palette, i: Interruttore, s: &Stato) -> Option<Premuto> {
        let mut premuto = None;
        let bene = i.consigliato().is_none_or(|c| s.acceso.is_none_or(|a| a == c));
        let stato = match (i, s.acceso) {
            (Interruttore::Piano, _) => self.piano.clone().unwrap_or_default(),
            (_, Some(true)) => t("accesa"),
            (_, Some(false)) => t("spenta"),
            (_, None) => t("decide Windows"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t(i.nome())).strong());
            ui.label(RichText::new(stato).color(if bene { p.ok } else { p.avviso() }));
            // un nome suo per chi usa un lettore di schermo: «Accendi» da solo non dice cosa
            let mut pulsante = |testo: &str| {
                let r = ui.button(t(testo));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {}", t(testo), t(i.nome()))));
                r.clicked()
            };
            match (i, s.acceso) {
                (Interruttore::Piano, Some(false)) if pulsante(segna("Passa a Bilanciato")) => premuto = Some(Premuto::Imposta(i, true)),
                (Interruttore::Piano, _) => {}
                (_, Some(true)) if pulsante(segna("Spegni")) => premuto = Some(Premuto::Imposta(i, false)),
                (_, Some(false) | None) if pulsante(segna("Accendi")) => premuto = Some(Premuto::Imposta(i, true)),
                _ => {}
            }
            if s.nostra && pulsante(segna("Rimetti com'era")) {
                premuto = Some(Premuto::Rimetti(i));
            }
        });
        spiegazione(ui, p, &t(i.spiega()));
        premuto
    }

    /// La frequenza scelta in uno dei menu, se se n'e' scelta una.
    fn righe_schermi(&self, ui: &mut Ui, p: &Palette, libero: bool) -> Option<(Schermo, u32)> {
        let mut scelta = None;
        for (n, s) in self.schermi.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tf("Schermo {0}", &[&(n + 1)])).strong());
                let (testo, colore) = match s.meglio() {
                    Some(m) => (tf("{0} x {1} a {2} Hz: può arrivare a {3}", &[&s.largo, &s.alto, &s.hz, &m]), p.avviso()),
                    None => (tf("{0} x {1} a {2} Hz: è il massimo", &[&s.largo, &s.alto, &s.hz]), p.ok),
                };
                ui.label(RichText::new(testo).color(colore));
                let nome = tf("Frequenza dello schermo {0}", &[&(n + 1)]);
                let menu = ui.add_enabled_ui(libero, |ui| {
                    let menu = egui::ComboBox::from_id_salt(("prestazioni_hz", n)).selected_text(format!("{} Hz", s.hz)).show_ui(ui, |ui| {
                        s.possibili.iter().find(|hz| ui.selectable_label(**hz == s.hz, format!("{hz} Hz")).clicked()).copied()
                    });
                    menu.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, libero, nome.clone()));
                    menu.inner.flatten()
                });
                if let Some(hz) = menu.inner.filter(|hz| *hz != s.hz) {
                    scelta = Some((s.clone(), hz));
                }
            });
        }
        if !self.schermi.is_empty() {
            spiegazione(
                ui,
                p,
                &t("Più Hz vuol dire più immagini al secondo, se il gioco le regge: controlla anche il limite dentro il gioco. Il cambio è una prova di 15 secondi: se non lo confermi, lo schermo torna com'era da solo."),
            );
        }
        scelta
    }

    fn riga_prova(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) {
        let Some(prova) = &self.in_prova else { return };
        let mut risposta = None;
        ui.horizontal_wrapped(|ui| {
            let testo = tf("Ora lo schermo va a {0} Hz. Si vede bene? Fra {1} secondi torna com'era.", &[&prova.hz, &(prova.resta().as_secs() + 1)]);
            ui.label(RichText::new(testo).strong().color(p.avviso()));
            if ui.button(t("Tieni questa frequenza")).clicked() {
                risposta = Some(true);
            }
            if ui.button(t("Torna com'era")).clicked() {
                risposta = Some(false);
            }
        });
        ui.add_space(6.0);
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        if let Some(tieni) = risposta {
            self.rispondi(tieni, f);
        }
    }

    fn righe_da_sapere(&self, ui: &mut Ui, p: &Palette) {
        for r in &self.righe {
            let colore: Color32 = match r.giudizio {
                Giudizio::Bene => p.ok,
                Giudizio::Nota => p.testo,
                Giudizio::Avviso => p.avviso(),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t(r.cosa)).strong());
                ui.label(RichText::new(&r.valore).color(colore));
                if r.spiega.contains(GAMEMODE) && ui.button(t("Copia la riga")).clicked() {
                    ui.ctx().copy_text(GAMEMODE.to_string());
                }
            });
            spiegazione(ui, p, &r.spiega);
        }
    }
}

impl Scheda for Prestazioni {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Prestazioni"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.leggi();
    }

    fn tic(&mut self, f: &mut Finestra) {
        self.arrivata(f);
        if let Some(ritorno) = self.in_prova.as_ref().and_then(InProva::finita) {
            self.in_prova = None;
            match ritorno {
                Ok(()) => f.stato(t("Nessuna risposta: schermo riportato com'era.")),
                Err(e) => f.attenzione(&t(TITOLO), format!("{}\n{e}", t("Lo schermo non è tornato com'era: scegli tu la frequenza qui sotto, o nelle impostazioni dello schermo di Windows."))),
            }
            self.leggi();
        }
    }

    fn alla_chiusura(&mut self) {
        self.in_prova = None; // torna subito com'era
        // una risposta appena data finisce prima di uscire
        if let Some((_, arriva)) = self.risposta.take() {
            let _ = arriva.recv_timeout(Duration::from_secs(5));
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if !self.letto {
            self.leggi();
        }
        avviso_giochi::riga(ui, f);
        ui.add_space(4.0);
        spiegazione(ui, p, &t("Qui trovi solo quello che può aiutare davvero, e nessuno può promettere quanto. Le protezioni del computer non si spengono, e i file dei giochi non si toccano."));
        self.riga_prova(ui, p, f);
        let libero = !f.occupato() && self.in_prova.is_none() && self.risposta.is_none();
        let (mut premuto, mut scelta) = (None, None);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            scelta = self.righe_schermi(ui, p, libero);
            for (i, s) in &self.interruttori {
                premuto = self.riga_interruttore(ui, p, *i, s).or(premuto.take());
            }
            self.righe_da_sapere(ui, p);
            if ui.button(t("Rileggi")).clicked() {
                self.leggi();
            }
        });
        match premuto {
            Some(Premuto::Imposta(i, acceso)) => self.imposta(i, acceso, f),
            Some(Premuto::Rimetti(i)) => self.rimetti(i, f),
            None => {}
        }
        if let Some((schermo, hz)) = scelta {
            self.prova(&schermo, hz, f);
        }
    }
}

#[cfg(test)]
#[path = "prove/prestazioni.rs"]
mod prove;
