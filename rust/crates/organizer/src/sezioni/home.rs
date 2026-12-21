// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La pagina di partenza: un saluto, e una tessera per ogni sezione con le sue due righe di
//! aiuto. Un clic sulla tessera apre la sezione.

use std::sync::Arc;

use egui::{Align2, CornerRadius, Frame, Galley, Margin, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use organizer_core::{t, tf};

use crate::app::GRUPPI_MENU;
use crate::guide::{self, guida_di};
use crate::icone;
use crate::scheda::{Finestra, Richiesta, Scheda};
use crate::tema;

/// Il titolo della pagina (anche voce del menu).
pub const TITOLO: &str = "Inizio";

const LARGHEZZA_MINIMA: f32 = 290.0;
const ALTEZZA_TESSERA: f32 = 104.0;
const SPAZIO: f32 = 12.0;

#[derive(Default)]
pub struct Home;

impl Scheda for Home {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Home"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // la fascia di benvenuto
            Frame::NONE
                .fill(p.carta)
                .stroke(Stroke::new(1.0, p.linea))
                .corner_radius(CornerRadius::same(if tema::vetro() { 22 } else { 14 }))
                .inner_margin(Margin::symmetric(24, 20))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(t("Cosa vuoi sistemare oggi?")).size(28.0).color(p.testo));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(t("Rinomina, ripulisci, trova doppioni, converti: scegli una sezione per cominciare."))
                            .size(15.0)
                            .color(p.tenue),
                    );
                    ui.add_space(6.0);
                    let tasti = if organizer_core::ambiente::mac() { "Cmd+K" } else { "Ctrl+K" };
                    ui.label(RichText::new(tf("Cerca una sezione: {0}", &[&tasti])).size(13.0).color(p.muto));
                    if organizer_core::ambiente::windows() && organizer_core::admin::e_admin() {
                        ui.add_space(10.0);
                        if ui.button(t("Torna senza permessi admin")).clicked() {
                            f.chiedi::<Home>(
                                &t("Torna senza permessi admin"),
                                t("Il programma si chiude e riparte senza permessi di amministratore, e da ora si apre sempre così. Continuare?"),
                                |_, f| f.all_app(Richiesta::SenzaAdmin),
                            );
                        }
                    }
                    if organizer_core::ambiente::windows() && !organizer_core::admin::e_admin() {
                        ui.add_space(10.0);
                        if ui.button(t("Avvia come amministratore")).clicked() {
                            f.chiedi::<Home>(
                                &t("Avvia come amministratore"),
                                t("Il programma si chiude e riparte con i permessi di amministratore: Windows chiede la conferma. Da ora, ogni volta che lo apri, parte così e Windows chiede la conferma (anche all'avvio col computer). Continuare?"),
                                |_, f| f.all_app(Richiesta::RiavviaAdmin),
                            );
                        }
                    }
                });
            ui.add_space(14.0);
            for (gruppo, voci) in GRUPPI_MENU {
                let voci: Vec<_> = voci.iter().filter(|(titolo, _)| *titolo != TITOLO).collect();
                if voci.is_empty() {
                    continue;
                }
                ui.label(RichText::new(t(gruppo)).size(15.0).strong().color(p.testo));
                ui.add_space(6.0);
                // tante colonne quante ne stanno, tessere larghe uguali a riempire la riga
                let libero = ui.available_width();
                let colonne = (((libero + SPAZIO) / (LARGHEZZA_MINIMA + SPAZIO)).floor() as usize).max(1);
                let larghezza = (libero - SPAZIO * (colonne - 1) as f32) / colonne as f32;
                ui.spacing_mut().item_spacing = vec2(SPAZIO, SPAZIO);
                for riga in voci.chunks(colonne) {
                    // la riga e' alta quanto il suo aiuto piu' lungo: con certe lingue o finestre
                    // strette le righe di testo sono piu' di due e non si devono tagliare
                    let altezza = riga
                        .iter()
                        .filter_map(|(titolo, _)| guida_di(titolo))
                        .map(|g| 44.0 + aiuto(ui, f, g, larghezza).size().y + 10.0)
                        .fold(ALTEZZA_TESSERA, f32::max);
                    ui.horizontal(|ui| {
                        for (titolo, icona) in riga {
                            if tessera(ui, f, titolo, icona, vec2(larghezza, altezza)) {
                                f.all_app(Richiesta::Vai((*titolo).to_string()));
                            }
                        }
                    });
                }
                ui.add_space(14.0);
            }
        });
    }
}

/// Il testo di aiuto impaginato alla larghezza della tessera.
fn aiuto(ui: &Ui, f: &Finestra, guida: &str, larghezza: f32) -> Arc<Galley> {
    ui.painter().layout(guide::testo(guida), egui::FontId::proportional(12.5), f.palette().tenue, larghezza - 28.0)
}

/// Una tessera: icona, titolo e aiuto. Vero se e' stata cliccata.
fn tessera(ui: &mut Ui, f: &Finestra, titolo: &str, icona: &str, misure: Vec2) -> bool {
    let p = f.palette();
    let (rect, risposta) = ui.allocate_exact_size(misure, Sense::click());
    let risposta = risposta.on_hover_cursor(egui::CursorIcon::PointingHand);
    // nome per i lettori di schermo: titolo e aiuto (diverso da quello della voce nel menu)
    let nome = match guida_di(titolo) {
        Some(g) => format!("{}: {}", t(titolo), guide::testo(g)),
        None => t(titolo),
    };
    risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &nome));
    let sopra = risposta.hovered() || risposta.has_focus();
    let raggio = CornerRadius::same(if tema::vetro() { 18 } else { 12 });
    let painter = ui.painter();
    painter.rect_filled(rect, raggio, if sopra { p.premuto } else { p.carta });
    painter.rect_stroke(rect, raggio, Stroke::new(if sopra { 1.5 } else { 1.0 }, if sopra { p.accento } else { p.linea }), StrokeKind::Inside);
    let area_icona = egui::Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 14.0), vec2(26.0, 26.0));
    icone::disegna(painter, area_icona, icona, p.accento);
    painter.text(
        pos2(rect.left() + 50.0, rect.top() + 14.0),
        Align2::LEFT_TOP,
        t(titolo),
        egui::FontId::proportional(15.0),
        p.testo,
    );
    if let Some(g) = guida_di(titolo) {
        let galley = aiuto(ui, f, g, misure.x);
        let in_alto = pos2(rect.left() + 14.0, rect.top() + 44.0);
        let ritaglio = egui::Rect::from_min_max(in_alto, pos2(rect.right() - 10.0, rect.bottom() - 6.0));
        painter.with_clip_rect(ritaglio).galley(in_alto, galley, p.tenue);
    }
    risposta.clicked()
}
