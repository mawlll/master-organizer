// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Widget: i riquadri piccoli sul desktop. Se ne possono avere diversi, ognuno con le sue misure,
//! il numero di righe, i colori e la trasparenza; il disegno sta in `crate::targhetta`, la finestra
//! in `crate::widget`.

use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use super::monitor::Campionatore;
use super::rete::Rete;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::Tabella;
use crate::targhetta::{MASSIMO, Targhetta, nome_volume};
use crate::tema::Palette;
use crate::widget;

const OGNI: Duration = Duration::from_secs(1);

pub struct Desktop {
    pub elenco: Vec<Targhetta>,
    /// com'era sul disco all'ultima lettura: un'altra finestra puo' averlo cambiato
    visto: Vec<Targhetta>,
    /// falso se all'apertura il file non si leggeva: quello mostrato non e' il vero elenco
    letto: bool,
    /// quale si sta guardando
    pub scelto: usize,
    /// per sapere quali reti e quali dischi ci sono
    reti: Rete,
    letture: Campionatore,
    /// i widget risultati aperti all'ultimo controllo: quello scelto e quello grande
    aperto: bool,
    grande: bool,
    controllato: Option<Instant>,
    /// il programma parte all'accensione del computer (la stessa scelta delle Impostazioni)
    avvio: bool,
}

impl Default for Desktop {
    fn default() -> Self {
        let letto = Targhetta::leggi();
        let vero = letto.is_ok();
        let elenco = letto.unwrap_or_else(|_| vec![Targhetta::default()]);
        Desktop {
            letto: vero,
            visto: elenco.clone(),
            elenco,
            scelto: 0,
            reti: Rete::default(),
            letture: Campionatore::default(),
            aperto: false,
            grande: false,
            controllato: None,
            avvio: false,
        }
    }
}

/// Le caselle di un elenco: le spuntate restano nella lista, anche se adesso non ci sono.
fn caselle(ui: &mut Ui, p: &Palette, titolo: String, mut nomi: Vec<String>, scelti: &mut Vec<String>) {
    let spariti: Vec<String> = scelti.iter().filter(|n| !nomi.contains(n)).cloned().collect();
    nomi.extend(spariti);
    if nomi.len() < 2 && scelti.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(titolo).color(p.tenue));
        for n in nomi {
            let mut si = scelti.contains(&n);
            if ui.checkbox(&mut si, n.as_str()).changed() {
                scelti.retain(|x| x != &n);
                if si {
                    scelti.push(n);
                }
            }
        }
    });
}

impl Desktop {
    /// L'elenco letto dal disco; si continua a guardare lo stesso widget.
    fn carica(&mut self, v: Vec<Targhetta>) {
        let id = self.elenco.get(self.scelto).map(|t| t.id);
        self.scelto = v.iter().position(|t| Some(t.id) == id).unwrap_or(0);
        (self.visto, self.elenco, self.letto) = (v.clone(), v, true);
    }

    fn salva(&mut self, f: &mut Finestra) -> bool {
        if !self.letto {
            match Targhetta::leggi() {
                // adesso si legge: si mostra il vero elenco, invece di scriverci sopra
                Ok(v) => {
                    self.carica(v);
                    return true;
                }
                // rovinato: il salvataggio ne tiene una copia
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {}
                Err(e) => {
                    f.errore("Widget", e.to_string());
                    return false;
                }
            }
        }
        match Targhetta::unisci(&self.visto, &self.elenco) {
            Ok(v) => {
                self.carica(v);
                true
            }
            Err(e) => {
                f.errore("Widget", e.to_string());
                false
            }
        }
    }

    /// Il primo numero libero, e una targhetta nuova con quello.
    pub fn aggiungi(&mut self, f: &mut Finestra) {
        // un'altra finestra puo' averne appena aggiunto uno con lo stesso numero
        if let Ok(v) = Targhetta::leggi() {
            self.carica(v);
        }
        let Some(id) = (1..=MASSIMO as u32).find(|n| !self.elenco.iter().any(|t| t.id == *n)) else {
            f.stato(tf("Non si possono avere più di {0} widget.", &[&MASSIMO]));
            return;
        };
        widget::dimentica_posto(id);
        self.elenco.push(Targhetta { id, ..Targhetta::default() });
        self.scelto = self.elenco.len() - 1;
        self.controllato = None;
        self.salva(f);
    }

    fn apri_o_chiudi(&mut self, f: &mut Finestra) {
        let Some(id) = self.elenco.get(self.scelto).map(|t| t.id) else { return };
        if self.aperto {
            widget::togli_dal_desktop(Some(id));
            self.aperto = false;
        } else if self.salva(f) {
            match widget::apri(Some(id)) {
                Ok(()) => {
                    self.aperto = true;
                    f.stato(t("Widget sul desktop: trascinalo dove vuoi; si chiude dalla sua ×."));
                }
                Err(e) => f.errore("Widget", e.to_string()),
            }
        }
        // il widget impiega un attimo a partire o a chiudersi: non si ricontrolla subito
        self.controllato = Some(Instant::now() + Duration::from_secs(3));
    }

    fn togli(&mut self, f: &mut Finestra) {
        let Some(id) = self.elenco.get(self.scelto).map(|t| t.id) else { return };
        f.chiedi::<Desktop>("Widget", tf("Togliere il widget {0} con le sue scelte?", &[&id]), move |s, f| {
            widget::togli_dal_desktop(Some(id));
            widget::dimentica_posto(id);
            s.elenco.retain(|t| t.id != id);
            s.scelto = 0;
            s.controllato = None;
            s.salva(f);
        });
    }

    fn grande_apri_o_chiudi(&mut self, f: &mut Finestra) {
        if self.grande {
            widget::togli_dal_desktop(None);
            self.grande = false;
        } else {
            match widget::apri(None) {
                Ok(()) => self.grande = true,
                Err(e) => f.errore("Widget", e.to_string()),
            }
        }
        self.controllato = Some(Instant::now() + Duration::from_secs(3));
    }

    /// Chiamata dal tasto destro di un widget: si guarda quello.
    fn da_widget(&mut self) {
        let Some(id) = widget::prendi_impostazioni() else { return };
        // il widget puo' essere di un elenco cambiato da un'altra parte
        if let Ok(v) = Targhetta::leggi() {
            self.carica(v);
        }
        if let Some(i) = self.elenco.iter().position(|t| t.id == id) {
            self.scelto = i;
            self.controllato = None;
        }
    }

    /// Riaprirli all'accensione: il programma parte col computer, li rimette e se non serve altro se ne va.
    fn cambia_avvio(&mut self, f: &mut Finestra) {
        use organizer_core::{avvio_sistema, impostazioni};
        let esito = if cfg!(test) { Ok(()) } else { avvio_sistema::imposta(self.avvio) };
        let esito = esito.and_then(|()| impostazioni::metti_generale("avvio_sistema", self.avvio.into()));
        if let Err(e) = esito {
            self.avvio = !self.avvio;
            f.mostra_errore("Widget", e);
        }
    }

    /// Le scelte del widget guardato.
    fn scelte(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(w) = self.elenco.get_mut(self.scelto) else { return };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Mostra:")).color(p.tenue));
            ui.checkbox(&mut w.rete, t("Rete"));
            ui.checkbox(&mut w.cpu, "CPU");
            ui.checkbox(&mut w.ram, "RAM");
            ui.checkbox(&mut w.gpu, "GPU");
            ui.checkbox(&mut w.dischi, t("Dischi"));
            ui.checkbox(&mut w.temperature, t("Temperature"));
        });
        if w.rete {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Velocità in:")).color(p.tenue));
                ui.radio_value(&mut w.byte, false, "Mbit/s");
                ui.radio_value(&mut w.byte, true, "MB/s");
            });
            // le schede con del traffico
            let nomi = self.reti.schede.iter().filter(|s| s.attiva && s.ricevuti.saturating_add(s.inviati) > 0);
            let nomi = nomi.map(|s| s.nome.clone()).collect();
            caselle(ui, p, t("Reti separate (nessuna spunta: il totale):"), nomi, &mut w.reti);
        }
        if w.temperature && cfg!(windows) {
            ui.label(RichText::new(t("La temperatura del processore qui non si può leggere senza un driver di sistema.")).color(p.muto));
        }
        if w.dischi {
            let nomi = self.letture.ultima.iter().flat_map(|l| l.volumi.iter());
            let nomi = nomi.map(|v| nome_volume(&v.nome).to_string()).collect();
            caselle(ui, p, t("Solo questi dischi (nessuna spunta: tutti):"), nomi, &mut w.volumi);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (nome, valore, da, a) in [(t("Righe"), &mut w.righe, 1, 12), (t("Grandezza dei caratteri"), &mut w.corpo, 9, 28)] {
                let detto = ui.label(RichText::new(nome).color(p.tenue));
                ui.add(egui::Slider::new(valore, da..=a)).labelled_by(detto.id);
                ui.add_space(10.0);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (nome, colore) in [
                (t("Sfondo"), &mut w.fondo),
                (t("Scritte"), &mut w.testo),
                (t("Etichette"), &mut w.etichette),
                (format!("\u{2193} {}", t("Scaricamento")), &mut w.giu),
                (format!("\u{2191} {}", t("Caricamento")), &mut w.su),
            ] {
                let detto = ui.label(RichText::new(nome).color(p.tenue));
                ui.color_edit_button_srgb(colore).labelled_by(detto.id);
                ui.add_space(10.0);
            }
            let detto = ui.label(RichText::new(t("Opacità dello sfondo")).color(p.tenue));
            ui.add(egui::Slider::new(&mut w.opacita, 0..=100).suffix("%")).labelled_by(detto.id);
        });
        ui.checkbox(&mut w.sopra, t("Widget sempre in primo piano"));
        ui.checkbox(&mut w.bloccato, t("Posizione bloccata (non si trascina)"));
        ui.checkbox(&mut w.passante, t("Non cliccabile: i clic passano a quello che sta sotto (si toglie da qui)"));
        if ui.button(t("Colori di partenza")).clicked() {
            let d = Targhetta::default();
            (w.fondo, w.testo, w.etichette, w.opacita) = (d.fondo, d.testo, d.etichette, d.opacita);
            (w.giu, w.su) = (d.giu, d.su);
        }
        ui.add_space(6.0);
        ui.label(RichText::new(t("Sul widget: tasto destro per le impostazioni o per nasconderlo.")).color(p.muto));
    }
}

impl Scheda for Desktop {
    fn titolo(&self) -> &'static str {
        segna("Widget")
    }

    fn sezione(&self) -> &'static str {
        "Widget"
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        // la voce vera sta nel sistema (mai nei collaudi)
        self.avvio = if cfg!(test) { organizer_core::impostazioni::generale_si_no("avvio_sistema") } else { organizer_core::avvio_sistema::attivo() };
        if self.elenco != self.visto {
            self.salva(f);
        } else if let Ok(v) = Targhetta::leggi() {
            // un'altra finestra puo' averli cambiati
            self.carica(v);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.da_widget();
        self.scelto = self.scelto.min(self.elenco.len().saturating_sub(1));
        if self.controllato.is_none_or(|q| q.elapsed() >= OGNI) {
            self.controllato = Some(Instant::now());
            self.aperto = self.elenco.get(self.scelto).is_some_and(|t| widget::aperto(Some(t.id)));
            self.grande = widget::aperto(None);
        }
        self.reti.campiona(f.ctx());
        if self.elenco.get(self.scelto).is_some_and(|t| t.dischi) {
            self.letture.campiona(f.ctx());
        }
        let voci = [
            segna("Nuovo widget"),
            segna("Togli questo widget"),
            if self.grande { segna("Chiudi il widget completo") } else { segna("Widget completo del computer") },
            if self.aperto { segna("Chiudi il widget") } else { segna("Widget sul desktop") },
        ];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(3) => self.apri_o_chiudi(f),
            Some(0) => self.aggiungi(f),
            Some(1) if self.elenco.len() > 1 => self.togli(f),
            Some(1) => f.stato(t("Deve restare almeno un widget.")),
            Some(2) => self.grande_apri_o_chiudi(f),
            _ => {}
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (i, w) in self.elenco.iter().enumerate() {
                if ui.selectable_label(i == self.scelto, tf("Widget {0}", &[&w.id])).clicked() {
                    self.scelto = i;
                    self.controllato = None;
                }
            }
        });
        if ui.checkbox(&mut self.avvio, t("Riapri i widget all'accensione del computer (parte anche Master Organizer)")).changed() {
            self.cambia_avvio(f);
        }
        ui.add_space(8.0);
        let prima = self.elenco.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.scelte(ui, p));
        // ogni cambio si salva: il widget aperto lo rilegge da solo
        if self.elenco != prima {
            self.salva(f);
        }
    }
}

#[cfg(test)]
#[path = "prove/desktop.rs"]
mod prove;
