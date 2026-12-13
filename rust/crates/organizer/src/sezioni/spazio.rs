// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Spazio (`SchedaSpazio`): peso di ogni sottocartella in riquadri (treemap) e file piu' grandi;
//! doppio clic su un riquadro per entrare, i file spuntati vanno al Cestino.

use std::path::{Path, PathBuf};

use egui::{Pos2, Rect, Sense, Stroke, Ui, vec2};
use organizer_core::analisi::misura;
use organizer_core::spazio as sp;
use organizer_core::{pulizia, t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Spazio {
    pub campi: Campi,
    pub tab: Tabella<Option<PathBuf>>,
    pub risultato: Option<sp::Spazio>,
    pub radice: Option<PathBuf>,
}

impl Default for Spazio {
    fn default() -> Self {
        Spazio {
            campi: Campi::nuovi().con_testo("cartella", ""),
            tab: Tabella::new(&["percorso", "file", "peso"], &[620.0, 90.0, 110.0]),
            risultato: None,
            radice: None,
        }
    }
}

impl Spazio {
    pub fn misura(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let c2 = c.clone();
        f.in_fondo::<Spazio, sp::Spazio>(
            &t("Misura spazio"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                Ok(sp::cartelle(&c2, Some(ferma), Some(&g), 100))
            },
            move |s, r, f| {
                s.tab.svuota(f, s.campi.firma());
                let blocco = Come::default().bloccato(true);
                for (n, b, q) in &r.voci {
                    s.tab.aggiungi(None, vec![n.clone(), q.to_string(), misura(*b as f64)], blocco);
                }
                s.tab.aggiungi(
                    None,
                    vec![t("--- file più grandi ---"), String::new(), String::new()],
                    blocco.tag(Tag::Spento),
                );
                for (b, p) in &r.grandi {
                    s.tab.aggiungi(
                        Some(p.clone()),
                        vec![p.display().to_string(), String::new(), misura(*b as f64)],
                        Come::spenta(),
                    );
                }
                f.stato(tf(
                    "{0} file, {1}. Doppio clic su un riquadro per entrare.",
                    &[&r.file, &misura(r.byte as f64)],
                ));
                s.risultato = Some(r);
                s.radice = Some(c);
            },
        );
    }

    pub fn su(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let assoluta = organizer_core::sicuro::assoluto(&c);
        if let Some(sopra) = assoluta.parent() {
            self.campi.metti_testo("cartella", &sopra.display().to_string());
            self.misura(f);
        }
    }

    /// Doppio clic sul riquadro `nome`: si entra nella sottocartella.
    pub fn entra(&mut self, nome: &str, f: &mut Finestra) {
        let Some(radice) = &self.radice else { return };
        if nome == t("(file qui)") {
            return;
        }
        let nuova = radice.join(nome);
        if nuova.is_dir() {
            self.campi.metti_testo("cartella", &nuova.display().to_string());
            self.misura(f);
        }
    }

    pub fn elimina(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().flatten().cloned().collect();
        crate::sezioni::integrita::elimina_per_sempre::<Spazio>(f, "Spazio", lista, |s, f| s.misura(f));
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().flatten().cloned().collect();
        if lista.is_empty() {
            return;
        }
        f.chiedi::<Spazio>(&t("Spazio"), tf("Mandare al Cestino {0} file?", &[&lista.len()]), move |_, f| {
            f.in_fondo::<Spazio, (usize, Vec<String>)>(
                &t("Cestino"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(pulizia::al_cestino(&lista, Some(ferma), Some(&g), None))
                },
                |s, (n, err), f| {
                    let mut stato = tf("Al Cestino: {0}.", &[&n]);
                    if !err.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&err.len()]));
                    }
                    f.stato(stato);
                    s.misura(f);
                },
            );
        });
    }

    /// I riquadri: il piu' pesante col colore d'accento, gli altri a turno.
    fn disegna_riquadri(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let larghezza = ui.available_width();
        let (spazio, risposta) = ui.allocate_exact_size(vec2(larghezza, 230.0), Sense::click());
        let pittore = ui.painter_at(spazio);
        pittore.rect_filled(spazio, 0.0, p.campo);
        pittore.rect_stroke(spazio, 0.0, Stroke::new(1.0, p.bordo), egui::StrokeKind::Inside);
        let Some(r) = &self.risultato else { return };
        let pesi: Vec<f64> = r.voci.iter().map(|v| v.1 as f64).collect();
        let colori = [p.accento, p.barra, p.pulsante, p.fascia];
        let mut dentro: Option<String> = None;
        let clic = risposta.double_clicked().then(|| risposta.interact_pointer_pos()).flatten();
        for q in sp::treemap(&pesi, f64::from(spazio.width() - 2.0), f64::from(spazio.height() - 2.0)) {
            let Some((nome, byte, _)) = r.voci.get(q.indice) else { continue };
            let colore = if q.indice == 0 { colori[0] } else { colori[1 + q.indice % 3] };
            let rett = Rect::from_min_max(
                Pos2::new(spazio.min.x + q.x as f32 + 1.0, spazio.min.y + q.y as f32 + 1.0),
                Pos2::new(spazio.min.x + (q.x + q.w) as f32, spazio.min.y + (q.y + q.h) as f32),
            );
            pittore.rect_filled(rett, 0.0, colore);
            pittore.rect_stroke(rett, 0.0, Stroke::new(1.0, p.bordo), egui::StrokeKind::Inside);
            if q.w > 70.0 && q.h > 30.0 {
                let testo = if q.indice == 0 { p.accento_testo } else { p.testo };
                let galleria = pittore.layout(
                    format!("{nome}\n{}", misura(*byte as f64)),
                    egui::FontId::proportional(13.0),
                    testo,
                    (rett.width() - 10.0).max(10.0),
                );
                pittore.with_clip_rect(rett).galley(rett.min + vec2(6.0, 5.0), galleria, testo);
            }
            if clic.is_some_and(|c| rett.contains(c)) {
                dentro = Some(nome.clone());
            }
        }
        if let Some(nome) = dentro {
            self.entra(&nome, f);
        }
    }
}

impl Scheda for Spazio {
    fn titolo(&self) -> &'static str {
        "Spazio"
    }

    fn sezione(&self) -> &'static str {
        "Spazio"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.add_space(6.0);
        self.disegna_riquadri(ui, f);
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(
            ui,
            p,
            &["Avvia ricerca", "Cartella superiore", "Cestina i file spuntati", "Elimina per sempre gli spuntati"],
            true,
        ) {
            Some(0) => self.misura(f),
            Some(1) => self.su(f),
            Some(2) => self.esegui(f),
            Some(3) => self.elimina(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/spazio.rs"]
mod prove;
