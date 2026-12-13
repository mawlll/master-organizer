// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Integrità (`SchedaIntegrita`): trova i file rotti o troncati; niente e' spuntato, decide
//! l'utente cosa mandare al Cestino.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::{integrita, nuvola, pulizia, t, tf};

use super::con_cloud;
use crate::campi::{Campi, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Integrita {
    pub campi: Campi,
    pub tab: Tabella<PathBuf>,
}

impl Default for Integrita {
    fn default() -> Self {
        Integrita {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_spunta("sotto", true)
                .con_testo("est", "")
                .con_spunta("a_fondo", false),
            tab: Tabella::new(&["percorso", "dimensione", "problema"], &[560.0, 90.0, 300.0]),
        }
    }
}

impl Integrita {
    pub fn controlla(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let sotto = self.campi.spunta("sotto");
        let est = lista_est(&self.campi.testo("est"));
        let fondo = self.campi.spunta("a_fondo");
        f.in_fondo::<Integrita, (Vec<(PathBuf, String)>, usize)>(
            &t("Controllo integrità"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let rotti = integrita::controlla_tutti(&c, sotto, &est, fondo, Some(ferma), Some(&g));
                Ok((rotti, nuvola::saltati()))
            },
            |s, (rotti, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                for (p, motivo) in &rotti {
                    let dim = std::fs::metadata(p).map(|m| misura(m.len() as f64)).unwrap_or_default();
                    s.tab.aggiungi(
                        p.clone(),
                        vec![p.display().to_string(), dim, motivo.clone()],
                        Come::spenta().tag(Tag::Problema),
                    );
                }
                f.stato(con_cloud(tf("{0} file rotti o troncati.", &[&rotti.len()]), cloud));
            },
        );
    }

    pub fn elimina(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        elimina_per_sempre::<Integrita>(f, "Integrità", lista, |s, f| s.controlla(f));
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if lista.is_empty() {
            return;
        }
        f.chiedi::<Integrita>(
            &t("Integrità"),
            tf("Mandare al Cestino {0} file rotti?", &[&lista.len()]),
            move |_, f| {
                f.in_fondo::<Integrita, (usize, Vec<String>)>(
                    &t("Cestino"),
                    true,
                    move |ferma, av| {
                        let g = av.come_fn();
                        Ok(pulizia::al_cestino(&lista, Some(ferma), Some(&g), None))
                    },
                    |s, (n, err), f| {
                        f.stato(stato_cestino(n, &err));
                        s.controlla(f);
                    },
                );
            },
        );
    }
}

/// «Elimina per sempre»: chiede (non si annulla, non passa dal Cestino) e cancella i percorsi.
/// `dopo` rilegge l'elenco della sezione a lavoro finito. Una sola copia per tutte le sezioni.
pub fn elimina_per_sempre<S: Scheda>(
    f: &mut Finestra,
    titolo: &'static str,
    lista: Vec<PathBuf>,
    dopo: fn(&mut S, &mut Finestra),
) {
    if lista.is_empty() {
        return;
    }
    let domanda = tf(
        "Eliminare PER SEMPRE {0} elementi?
Non vanno nel Cestino e non si possono recuperare, nemmeno dal Registro.",
        &[&lista.len()],
    );
    f.chiedi::<S>(&t(titolo), domanda, move |_, f| {
        f.in_fondo::<S, (usize, Vec<String>)>(
            &t("Elimina per sempre"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                Ok(pulizia::elimina_per_sempre(&lista, Some(ferma), Some(&g)))
            },
            move |s, (n, err), f| {
                f.stato(stato_eliminati(n, &err));
                dopo(s, f);
            },
        );
    });
    f.segna_irreversibile();
}

/// «Eliminati per sempre: {0}.» e gli errori.
pub fn stato_eliminati(n: usize, err: &[String]) -> String {
    let mut stato = tf("Eliminati per sempre: {0}.", &[&n]);
    if !err.is_empty() {
        stato.push_str(&tf(" Errori {0}.", &[&err.len()]));
    }
    stato
}

/// «Al Cestino: {0}.» e gli errori (`fine` dei giri al Cestino di Python).
pub fn stato_cestino(n: usize, err: &[String]) -> String {
    let mut stato = tf("Al Cestino: {0}.", &[&n]);
    if !err.is_empty() {
        stato.push_str(&tf(" Errori {0}.", &[&err.len()]));
    }
    stato
}

impl Scheda for Integrita {
    fn titolo(&self) -> &'static str {
        "Integrità"
    }

    fn sezione(&self) -> &'static str {
        "Integrita"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Controllo"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.campo(ui, "est", &t("solo estensioni"), 140.0);
            self.campi.casella(ui, "a_fondo", &t("a fondo (legge tutto, lento)"));
            ui.label(
                RichText::new(t("PDF, EPUB, CBZ/ZIP, MOBI/AZW, immagini. Niente è spuntato: decidi tu")).color(p.muto),
            );
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Avvia ricerca", "Cestina gli spuntati", "Elimina per sempre gli spuntati"], true) {
            Some(0) => self.controlla(f),
            Some(1) => self.esegui(f),
            Some(2) => self.elimina(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/integrita.rs"]
mod prove;
