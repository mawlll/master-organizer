// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Monitor hardware: processore, memoria, scheda video, dischi e rete dal vivo, e il widget da
//! tenere sul desktop (una finestrella a parte, `crate::widget`). Si avvia solo col pulsante.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Ui, pos2, vec2};
use organizer_core::lingua::segna;
use organizer_core::rete_pc::in_bit;
use organizer_core::scheda_pc::durata;
use organizer_core::sensori::{Lettura, Sensori};
use organizer_core::analisi::misura;
use organizer_core::{t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::Tabella;
use crate::tema::Palette;
use crate::widget::{self, Scelte};

const OGNI: Duration = Duration::from_secs(1);
/// Due minuti di storia.
const CAMPIONI: usize = 120;

#[derive(Default)]
pub struct Storia {
    pub cpu: VecDeque<f32>,
    pub ram: VecDeque<f32>,
    pub gpu: VecDeque<f32>,
}

fn aggiungi(s: &mut VecDeque<f32>, v: f32) {
    s.push_back(v);
    while s.len() > CAMPIONI {
        s.pop_front();
    }
}

/// Chiede una lettura al secondo, in un altro filo: alcune passano da programmi o dischi lenti.
#[derive(Default)]
pub struct Campionatore {
    sensori: Arc<Mutex<Sensori>>,
    arriva: Option<Receiver<Lettura>>,
    chiesto: Option<Instant>,
    pub ultima: Option<Lettura>,
    pub storia: Storia,
}

impl Campionatore {
    pub fn campiona(&mut self, ctx: &egui::Context) {
        match self.arriva.as_ref().map(Receiver::try_recv) {
            Some(Ok(l)) => {
                aggiungi(&mut self.storia.cpu, l.cpu / 100.0);
                aggiungi(&mut self.storia.ram, frazione(l.ram_usata, l.ram_totale));
                if let Some(u) = l.gpu.first().and_then(|g| g.uso) {
                    aggiungi(&mut self.storia.gpu, u / 100.0);
                }
                self.ultima = Some(l);
                self.arriva = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.arriva = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        if self.arriva.is_none() && self.chiesto.is_none_or(|q| q.elapsed() >= OGNI) {
            self.chiesto = Some(Instant::now());
            let (manda, ricevi) = channel();
            let (sensori, ctx) = (Arc::clone(&self.sensori), ctx.clone());
            let filo = std::thread::Builder::new().name("organizer: sensori".into()).spawn(move || {
                let l = sensori.lock().unwrap_or_else(PoisonError::into_inner).leggi();
                let _ = manda.send(l);
                ctx.request_repaint();
            });
            if filo.is_ok() {
                self.arriva = Some(ricevi);
            }
        }
        ctx.request_repaint_after(OGNI);
    }
}

fn frazione(parte: u64, tutto: u64) -> f32 {
    if tutto == 0 { 0.0 } else { (parte as f64 / tutto as f64) as f32 }
}

fn barra(ui: &mut Ui, p: &Palette, quanto: f32, alta: f32) {
    let (r, risposta) = ui.allocate_exact_size(vec2(ui.available_width(), alta), Sense::hover());
    let quanto = quanto.clamp(0.0, 1.0);
    let percento = format!("{:.0}%", quanto * 100.0);
    risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &percento));
    let raggio = CornerRadius::same(3);
    ui.painter().rect_filled(r, raggio, p.campo);
    let mut pieno = r;
    pieno.set_width(r.width() * quanto);
    let colore = if quanto >= 0.9 { p.errore } else { p.accento };
    ui.painter().rect_filled(pieno, raggio, colore);
}

/// La linea degli ultimi due minuti (valori da 0 a 1).
fn linea(ui: &mut Ui, p: &Palette, valori: &VecDeque<f32>, alta: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), alta), Sense::hover());
    let pennello = ui.painter().with_clip_rect(r);
    pennello.rect_filled(r, CornerRadius::same(6), p.carta);
    let dentro = r.shrink(3.0);
    let punti: Vec<_> = valori
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let da_destra = (valori.len() - 1 - i) as f32 / (CAMPIONI - 1) as f32;
            pos2(dentro.right() - dentro.width() * da_destra, dentro.bottom() - dentro.height() * v.clamp(0.0, 1.0))
        })
        .collect();
    pennello.add(egui::Shape::line(punti, Stroke::new(1.5, p.accento)));
}

fn testata(ui: &mut Ui, p: &Palette, nome: &str, valore: String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(nome).strong().color(p.testo));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(valore).strong().color(p.testo));
        });
    });
}

fn piccolo(ui: &mut Ui, colore: Color32, testo: String) {
    ui.add(egui::Label::new(RichText::new(testo).size(11.5).color(colore)).truncate());
}

fn al_secondo(byte: u64) -> String {
    format!("{}/s", misura(byte as f64))
}

/// Le misure scelte, una sotto l'altra: la stessa vista per la sezione (con i grafici e i
/// dettagli) e per il widget (`stretto`).
pub fn pannello(ui: &mut Ui, p: &Palette, l: &Lettura, storia: &Storia, scelte: &Scelte, stretto: bool) {
    let grafico = if stretto { 22.0 } else { 56.0 };
    let aria = if stretto { 6.0 } else { 14.0 };
    if scelte.cpu {
        let gradi = l.cpu_gradi.map(|g| format!("  {g:.0} °C")).unwrap_or_default();
        testata(ui, p, "CPU", format!("{:.0}%{gradi}", l.cpu));
        linea(ui, p, &storia.cpu, grafico);
        if !stretto {
            piccolo(ui, p.tenue, l.cpu_nome.clone());
            // un trattino per nucleo logico
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            let largo = r.width() / l.nuclei.len().max(1) as f32;
            for (i, n) in l.nuclei.iter().enumerate() {
                let x = r.left() + largo * i as f32;
                let tutto = egui::Rect::from_min_max(pos2(x, r.top()), pos2(x + (largo - 2.0).max(1.0), r.bottom()));
                ui.painter().rect_filled(tutto, CornerRadius::same(2), p.campo);
                let mut pieno = tutto;
                pieno.set_top(r.bottom() - r.height() * (n / 100.0).clamp(0.0, 1.0));
                ui.painter().rect_filled(pieno, CornerRadius::same(2), p.accento);
            }
        }
        ui.add_space(aria);
    }
    if scelte.ram {
        testata(ui, p, "RAM", format!("{} / {}", misura(l.ram_usata as f64), misura(l.ram_totale as f64)));
        barra(ui, p, frazione(l.ram_usata, l.ram_totale), 8.0);
        if !stretto {
            linea(ui, p, &storia.ram, grafico);
            if l.swap_totale > 0 {
                let swap = [&misura(l.swap_usata as f64), &misura(l.swap_totale as f64)];
                piccolo(ui, p.tenue, tf("Memoria di scambio: {0} su {1}", &[swap[0], swap[1]]));
            }
        }
        ui.add_space(aria);
    }
    if scelte.gpu {
        for g in &l.gpu {
            let gradi = g.gradi.map(|g| format!("  {g:.0} °C")).unwrap_or_default();
            let uso = g.uso.map_or_else(|| "-".to_string(), |u| format!("{u:.0}%"));
            testata(ui, p, "GPU", format!("{uso}{gradi}"));
            barra(ui, p, g.uso.unwrap_or(0.0) / 100.0, 8.0);
            let mut sotto = g.nome.clone();
            if let (Some(u), Some(tot)) = (g.mem_usata, g.mem_totale) {
                sotto = format!("{sotto}  -  VRAM {} / {}", misura(u as f64), misura(tot as f64));
            }
            if let Some(v) = g.ventola {
                sotto = format!("{sotto}  -  {v} rpm");
            }
            piccolo(ui, p.tenue, sotto);
            ui.add_space(aria);
        }
        if !stretto && !storia.gpu.is_empty() {
            linea(ui, p, &storia.gpu, grafico);
            ui.add_space(aria);
        }
    }
    if scelte.dischi {
        ui.label(RichText::new(t("Dischi")).strong().color(p.testo));
        for v in &l.volumi {
            let usato = v.totale.saturating_sub(v.libero);
            piccolo(ui, p.testo, tf("{0}  -  liberi {1} di {2}", &[&v.nome, &misura(v.libero as f64), &misura(v.totale as f64)]));
            barra(ui, p, frazione(usato, v.totale), 5.0);
            if !stretto {
                let velocita = [al_secondo(v.lettura), al_secondo(v.scrittura)];
                piccolo(ui, p.tenue, tf("lettura {0}, scrittura {1}", &[&velocita[0], &velocita[1]]));
            }
        }
        for d in &l.dischi {
            piccolo(ui, p.tenue, format!("{}  {}  {} °C", d.dove, d.nome, d.gradi).trim_start().to_string());
        }
        ui.add_space(aria);
    }
    if scelte.rete {
        testata(ui, p, &t("Rete"), String::new());
        if stretto {
            // nel widget le parole intere non ci stanno
            piccolo(ui, p.testo, format!("\u{2193} {}     \u{2191} {}", in_bit(l.giu), in_bit(l.su)));
        } else {
            piccolo(ui, p.testo, tf("Scaricamento {0}, caricamento {1}", &[&in_bit(l.giu), &in_bit(l.su)]));
        }
        ui.add_space(aria);
    }
    piccolo(ui, p.muto, tf("Acceso da {0}", &[&durata(l.acceso)]));
}

pub struct Monitor {
    pub campi: Campi,
    pub acceso: bool,
    pub letture: Campionatore,
    /// il widget risultava aperto all'ultimo controllo
    widget: bool,
    controllato: Option<Instant>,
}

impl Default for Monitor {
    fn default() -> Self {
        let s = Scelte::leggi();
        Monitor {
            campi: Campi::nuovi()
                .con_spunta("cpu", s.cpu)
                .con_spunta("ram", s.ram)
                .con_spunta("gpu", s.gpu)
                .con_spunta("dischi", s.dischi)
                .con_spunta("rete", s.rete)
                .con_spunta("sopra", s.sopra),
            acceso: false,
            letture: Campionatore::default(),
            widget: false,
            controllato: None,
        }
    }
}

impl Monitor {
    pub fn scelte(&self) -> Scelte {
        Scelte {
            cpu: self.campi.spunta("cpu"),
            ram: self.campi.spunta("ram"),
            gpu: self.campi.spunta("gpu"),
            dischi: self.campi.spunta("dischi"),
            rete: self.campi.spunta("rete"),
            sopra: self.campi.spunta("sopra"),
        }
    }

    pub fn apri_widget(&mut self, f: &mut Finestra) {
        let esito = self.scelte().salva().and_then(|()| widget::apri(None));
        match esito {
            Ok(()) => {
                self.widget = true;
                // il widget impiega un attimo a partire: non si ricontrolla subito
                self.controllato = Some(Instant::now() + Duration::from_secs(3));
                f.stato(t("Widget sul desktop: trascinalo dove vuoi; si chiude dalla sua ×."));
            }
            Err(e) => f.errore(&t("Monitor hardware"), e.to_string()),
        }
    }
}

impl Scheda for Monitor {
    fn titolo(&self) -> &'static str {
        "Monitor hardware"
    }

    fn sezione(&self) -> &'static str {
        "Monitor"
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if self.controllato.is_none_or(|q| q.elapsed() >= OGNI) {
            self.controllato = Some(Instant::now());
            self.widget = widget::aperto(None);
        }
        let voci = [
            if self.acceso { segna("Ferma monitor") } else { segna("Avvia monitor") },
            if self.widget { segna("Chiudi il widget") } else { segna("Widget sul desktop") },
        ];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.acceso = !self.acceso,
            Some(1) if self.widget => {
                widget::togli_dal_desktop(None);
                self.widget = false;
            }
            Some(1) => self.apri_widget(f),
            _ => {}
        }
        let prima = self.scelte();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Mostra:")).color(p.tenue));
            self.campi.casella(ui, "cpu", "CPU");
            self.campi.casella(ui, "ram", "RAM");
            self.campi.casella(ui, "gpu", "GPU");
            self.campi.casella(ui, "dischi", &t("Dischi"));
            self.campi.casella(ui, "rete", &t("Rete"));
            self.campi.casella(ui, "sopra", &t("Widget sempre in primo piano"));
        });
        let ora = self.scelte();
        // il widget aperto rilegge le scelte da solo
        if ora != prima && let Err(e) = ora.salva() {
            f.errore(&t("Monitor hardware"), e.to_string());
        }
        ui.add_space(6.0);
        if !self.acceso {
            ui.label(RichText::new(t("Premi «Avvia monitor» per vedere i dati dal vivo.")).color(p.tenue));
            return;
        }
        self.letture.campiona(f.ctx());
        let Some(l) = &self.letture.ultima else {
            ui.spinner();
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            pannello(ui, p, l, &self.letture.storia, &ora, false);
            if l.cpu_gradi.is_none() {
                ui.add_space(8.0);
                piccolo(ui, p.muto, t("La temperatura del processore qui non si può leggere senza un driver di sistema."));
            }
        });
    }
}

#[cfg(test)]
#[path = "prove/monitor.rs"]
mod prove;
