// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Menu laterale a gruppi (`Navigazione` di interfaccia.py): titolo, intestazioni dei gruppi in
//! maiuscolo, una voce per sezione con icona a linea e testo. La voce scelta ha il fondo
//! «selezione», l'icona accento e il testo in grassetto; quella sotto il mouse il fondo
//! «pulsante»; quella col fuoco (tastiera) il bordo accento. Frecce su e giu' passano alla voce
//! vicina (in giro, come `vicina`), Invio e Spazio la scelgono; la rotella scorre il menu.
//! Ogni intestazione di gruppo si clicca (o Invio/Spazio col fuoco) per chiudere o riaprire il
//! gruppo: chiuso, mostra solo la voce scelta se e' sua, e le frecce saltano le voci nascoste.

use std::collections::BTreeSet;

use egui::{CornerRadius, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

use crate::tema::Palette;
use crate::{caratteri, icone};

/// Larghezza del menu (214 px in Python).
pub const LARGHEZZA: f32 = 214.0;
/// Altezza di una voce (29 px in Python).
pub const ALTEZZA_VOCE: f32 = 29.0;
/// Altezza di un'intestazione di gruppo (cliccabile).
pub const ALTEZZA_GRUPPO: f32 = 20.0;

/// Una voce: la sezione (indice nell'elenco delle sezioni), il testo a video, l'icona.
#[derive(Debug, Clone, PartialEq)]
pub struct Voce {
    pub chiave: usize,
    pub testo: String,
    pub icona: &'static str,
}

/// Il menu: `gruppi = [(titolo, [voci])]` come in Python, gia' tradotti.
#[derive(Debug, Clone)]
pub struct Navigazione {
    pub titolo: String,
    pub gruppi: Vec<(String, Vec<Voce>)>,
    pub corrente: Option<usize>,
    /// i gruppi chiusi (posizione in `gruppi`)
    pub chiusi: BTreeSet<usize>,
}

impl Navigazione {
    pub fn new(titolo: impl Into<String>, gruppi: Vec<(String, Vec<Voce>)>) -> Self {
        Navigazione { titolo: titolo.into(), gruppi, corrente: None, chiusi: BTreeSet::new() }
    }

    /// Le chiavi delle voci nell'ordine del menu.
    pub fn chiavi(&self) -> Vec<usize> {
        self.gruppi.iter().flat_map(|(_, voci)| voci.iter().map(|v| v.chiave)).collect()
    }

    /// Le voci che si vedono: tutte quelle dei gruppi aperti, dei chiusi solo la voce scelta.
    pub fn visibili(&self) -> Vec<usize> {
        self.gruppi
            .iter()
            .enumerate()
            .flat_map(|(g, (_, voci))| {
                let chiuso = self.chiusi.contains(&g);
                voci.iter().filter(move |v| !chiuso || self.corrente == Some(v.chiave)).map(|v| v.chiave)
            })
            .collect()
    }

    /// Chiude il gruppo aperto, riapre quello chiuso.
    pub fn alterna(&mut self, gruppo: usize) {
        if gruppo < self.gruppi.len() && !self.chiusi.remove(&gruppo) {
            self.chiusi.insert(gruppo);
        }
    }

    /// I gruppi chiusi come testo da salvare («0,4,5»).
    pub fn chiusi_in_testo(&self) -> String {
        self.chiusi.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
    }

    /// Rilegge i gruppi chiusi salvati; numeri rovinati o di gruppi che non ci sono si ignorano.
    pub fn metti_chiusi(&mut self, testo: &str) {
        self.chiusi =
            testo.split(',').filter_map(|x| x.trim().parse::<usize>().ok()).filter(|g| *g < self.gruppi.len()).collect();
    }

    /// L'id egui dell'intestazione di un gruppo.
    pub fn id_gruppo(gruppo: usize) -> Id {
        Id::unique(("organizer.menu.gruppo", gruppo))
    }

    /// L'id egui della voce (per il fuoco).
    pub fn id_voce(chiave: usize) -> Id {
        Id::unique(("organizer.menu.voce", chiave))
    }

    /// La voce visibile vicina a `chiave` (passo -1 o +1), in giro (`vicina` di Python).
    pub fn vicina(&self, chiave: usize, passo: isize) -> Option<usize> {
        let chiavi = self.visibili();
        let i = chiavi.iter().position(|c| *c == chiave)?;
        let n = chiavi.len() as isize;
        let j = (i as isize + passo).rem_euclid(n);
        chiavi.get(j as usize).copied()
    }

    /// Disegna il menu; restituisce la voce scelta in questo passaggio (mouse o tastiera).
    pub fn disegna(&mut self, ui: &mut Ui, p: &Palette) -> Option<usize> {
        let mut scelta = None;
        let corpo = ui.style().text_styles.get(&egui::TextStyle::Body).map(|f| f.size).unwrap_or(13.5);
        let normale = FontId::proportional(corpo);
        let forte = FontId::new(corpo, caratteri::forte());
        let piccolo = FontId::proportional((corpo - 1.5).max(8.0));
        egui::ScrollArea::vertical().id_salt("organizer.menu").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(egui::RichText::new(&self.titolo).font(forte.clone()).color(p.testo));
            });
            ui.add_space(2.0);
            let gruppi = self.gruppi.clone();
            for (g, (titolo, voci)) in gruppi.iter().enumerate() {
                ui.add_space(6.0);
                if self.intestazione(ui, p, g, titolo, &piccolo) {
                    self.alterna(g);
                }
                let chiuso = self.chiusi.contains(&g);
                for voce in voci.iter().filter(|v| !chiuso || self.corrente == Some(v.chiave)) {
                    if self.voce(ui, p, voce, &normale, &forte) {
                        scelta = Some(voce.chiave);
                    }
                }
            }
            ui.add_space(8.0);
        });
        if let Some(c) = scelta {
            self.corrente = Some(c);
        }
        scelta
    }

    /// L'intestazione di un gruppo, con la freccia aperto/chiuso; vero se cliccata.
    fn intestazione(&self, ui: &mut Ui, p: &Palette, g: usize, titolo: &str, piccolo: &FontId) -> bool {
        let larghezza = ui.available_width();
        let (riga, _) = ui.allocate_exact_size(vec2(larghezza, ALTEZZA_GRUPPO), Sense::hover());
        let rect = Rect::from_min_max(pos2(riga.min.x + 8.0, riga.min.y), pos2(riga.max.x - 8.0, riga.max.y));
        let r = ui.interact(rect, Self::id_gruppo(g), Sense::click());
        let maiuscolo = titolo.to_uppercase();
        let chiuso = self.chiusi.contains(&g);
        r.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, !chiuso, &maiuscolo));
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if r.has_focus() {
                painter.rect_stroke(rect.shrink(1.0), CornerRadius::same(6), Stroke::new(1.5, p.accento), StrokeKind::Inside);
            }
            let colore = if r.hovered() { p.tenue } else { p.muto };
            let galleria = painter.layout_no_wrap(maiuscolo, piccolo.clone(), colore);
            let y = rect.center().y - galleria.size().y / 2.0;
            painter.with_clip_rect(rect).galley(pos2(rect.min.x + 10.0, y), galleria, colore);
            // freccia a destra: «v» aperto, «>» chiuso
            let c = pos2(rect.max.x - 14.0, rect.center().y);
            let d = 3.5;
            let punti = if chiuso {
                [pos2(c.x - d / 2.0, c.y - d), pos2(c.x + d / 2.0, c.y), pos2(c.x - d / 2.0, c.y + d)]
            } else {
                [pos2(c.x - d, c.y - d / 2.0), pos2(c.x, c.y + d / 2.0), pos2(c.x + d, c.y - d / 2.0)]
            };
            let tratto = Stroke::new(1.5, colore);
            painter.line_segment([punti[0], punti[1]], tratto);
            painter.line_segment([punti[1], punti[2]], tratto);
        }
        r.clicked()
    }

    fn voce(&self, ui: &mut Ui, p: &Palette, voce: &Voce, normale: &FontId, forte: &FontId) -> bool {
        ui.add_space(1.0);
        let larghezza = ui.available_width();
        let (riga, _) = ui.allocate_exact_size(vec2(larghezza, ALTEZZA_VOCE), Sense::hover());
        let rect = Rect::from_min_max(pos2(riga.min.x + 8.0, riga.min.y), pos2(riga.max.x - 8.0, riga.max.y));
        let id = Self::id_voce(voce.chiave);
        let r = ui.interact(rect, id, Sense::click());
        ui.add_space(1.0);
        let attiva = self.corrente == Some(voce.chiave);
        r.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, attiva, &voce.testo));
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);

        let scelta = r.clicked();
        if r.has_focus() {
            // le frecce su/giu' le gestiamo noi (in giro); Tab resta a egui
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() })
            });
            // consumate: la voce che prende il fuoco in questo stesso passaggio non le rilegge
            let (su, giu) = ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                )
            });
            let passo = if su {
                -1
            } else if giu {
                1
            } else {
                0
            };
            if passo != 0
                && let Some(altra) = self.vicina(voce.chiave, passo)
            {
                ui.memory_mut(|m| m.request_focus(Self::id_voce(altra)));
            }
        }
        if r.gained_focus() {
            r.scroll_to_me(None); // porta in vista la voce col fuoco (`mostra` di Python)
        }
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let raggio = CornerRadius::same(9);
            if attiva || r.hovered() {
                painter.rect_filled(rect.shrink(1.0), raggio, if attiva { p.selezione } else { p.pulsante });
            }
            if r.has_focus() {
                // da tastiera: si vede dove si e'
                painter.rect_stroke(rect.shrink(1.0), raggio, Stroke::new(1.5, p.accento), StrokeKind::Inside);
            }
            let lato = 18.0;
            let icona = Rect::from_min_size(pos2(rect.min.x + 14.0, rect.center().y - lato / 2.0), vec2(lato, lato));
            icone::disegna(painter, icona, voce.icona, if attiva { p.accento } else { p.tenue });
            let carattere = if attiva { forte.clone() } else { normale.clone() };
            let colore = if attiva { p.testo } else { p.tenue };
            let x = icona.max.x + 11.0;
            let galleria = painter.layout_no_wrap(voce.testo.clone(), carattere, colore);
            let y = rect.center().y - galleria.size().y / 2.0;
            painter.with_clip_rect(rect).galley(pos2(x, y), galleria, colore);
        }
        scelta
    }
}

#[cfg(test)]
#[path = "prove/navigazione.rs"]
mod prove;
