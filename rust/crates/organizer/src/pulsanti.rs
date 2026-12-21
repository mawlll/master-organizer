// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pulsante arrotondato nei tre stili di interfaccia.py (`Pulsante`): normale, accento (l'azione
//! che si fa di solito, l'ultima di una barra) e pericolo (azione che toglie: rosso tenue, mai il
//! colore che invita). Si preme col mouse, con Invio o Spazio quando ha il fuoco; il fuoco si vede.

use egui::{CornerRadius, Response, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, WidgetText};

use crate::tema::Palette;

/// Lo stile di un pulsante (`STILI` di interfaccia.py).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stile {
    #[default]
    Normale,
    Accento,
    Pericolo,
}

/// Le scritte dei pulsanti che tolgono (`PERICOLO` di organizer_file.pyw): in rosso tenue.
pub const PERICOLO: [&str; 3] =
    ["Cestina gli spuntati", "Cestina i file spuntati", "Elimina per sempre gli spuntati"];

/// Lo stile di un pulsante in una barra (`Scheda.tabella` di Python): l'ultimo di piu' pulsanti
/// e' l'accento (e «Avvia ricerca» ovunque stia), quelli che cestinano sono «pericolo». `testo` e' la scritta italiana.
pub fn stile_in_barra(testo: &str, posizione: usize, quanti: usize) -> Stile {
    if PERICOLO.contains(&testo) {
        Stile::Pericolo
    } else if testo == "Avvia ricerca" || (quanti > 1 && posizione + 1 == quanti) {
        Stile::Accento
    } else {
        Stile::Normale
    }
}

/// I colori (riempimento, bordo, testo) di `_colori()` in interfaccia.py.
pub fn colori(
    p: &Palette,
    stile: Stile,
    attivo: bool,
    sopra: bool,
    premuto: bool,
) -> (egui::Color32, egui::Color32, egui::Color32) {
    if !attivo {
        return (p.pulsante, p.linea, p.muto);
    }
    match stile {
        Stile::Accento => (if sopra { p.accento_su } else { p.accento }, p.accento, p.accento_testo),
        Stile::Pericolo => (if sopra { p.premuto } else { p.fondo }, p.errore, p.errore),
        Stile::Normale => (if sopra || premuto { p.premuto } else { p.pulsante }, p.bordo, p.testo),
    }
}

/// Il pulsante: `ui.add(Pulsante::new(&t("Sfoglia..."), &palette))`.
pub struct Pulsante<'a> {
    testo: String,
    stile: Stile,
    attivo: bool,
    palette: &'a Palette,
}

impl<'a> Pulsante<'a> {
    pub fn new(testo: impl Into<String>, palette: &'a Palette) -> Self {
        Pulsante { testo: testo.into(), stile: Stile::Normale, attivo: true, palette }
    }

    pub fn stile(mut self, stile: Stile) -> Self {
        self.stile = stile;
        self
    }

    /// `state="disabled"`: resta un pulsante (stesso fondo), solo il testo si attenua.
    pub fn attivo(mut self, attivo: bool) -> Self {
        self.attivo = attivo;
        self
    }
}

impl Widget for Pulsante<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Pulsante { testo, stile, attivo, palette } = self;
        let carattere = egui::TextStyle::Button.resolve(ui.style());
        let galleria = WidgetText::from(testo.as_str()).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            carattere,
        );
        // misure di Python: testo + 29 px di larghezza, riga + 14 di altezza, almeno 64 px
        let larg = (galleria.size().x + 29.0).max(64.0);
        let alt = galleria.size().y + 14.0;
        let senso = if attivo { Sense::click() } else { Sense::hover() };
        let (rect, risposta) = ui.allocate_exact_size(egui::vec2(larg, alt), senso);
        risposta.widget_info(|| WidgetInfo::labeled(egui::Role::Button, attivo, &testo));
        if attivo {
            risposta.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(rect) {
            let sopra = attivo && risposta.hovered();
            let premuto = attivo && risposta.is_pointer_button_down_on();
            let (riempi, mut bordo, colore_testo) = colori(palette, stile, attivo, sopra, premuto);
            let fuoco = attivo && risposta.has_focus();
            if fuoco {
                bordo = palette.accento;
            }
            let painter = ui.painter();
            painter.rect(
                rect.shrink(0.5),
                CornerRadius::same(10),
                riempi,
                Stroke::new(if fuoco { 2.0 } else { 1.0 }, bordo),
                StrokeKind::Inside,
            );
            let mut pos = rect.center() - galleria.size() / 2.0;
            if premuto {
                pos.y += 1.0;
            }
            painter.galley(pos, galleria, colore_testo);
        }
        if attivo && risposta.clicked() {
            crate::diario::annota(&format!("click: {testo}"));
        }
        risposta
    }
}

#[cfg(test)]
#[path = "prove/pulsanti.rs"]
mod prove;
