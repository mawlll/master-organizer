// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Confronto (`SchedaConfronto`): due cartelle per percorso relativo; copia i mancanti
//! nell'altra cartella o rende B uguale ad A (specchio), solo per le righe spuntate.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::confronto::{self as co, Scelto};
use organizer_core::{nuvola, sposta, t, tf};

use super::con_cloud;
use crate::campi::{Campi, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

/// Una riga dell'elenco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Riga {
    SoloA { file: PathBuf, rel: String },
    SoloB { file: PathBuf, rel: String },
    Diverso { a: PathBuf, b: PathBuf },
}

pub struct Confronto {
    pub campi: Campi,
    pub tab: Tabella<Riga>,
    /// le due cartelle dell'ultimo confronto
    pub risultato: Option<(PathBuf, PathBuf)>,
    pub incompleto: bool,
}

impl Default for Confronto {
    fn default() -> Self {
        Confronto {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("cartella2", "")
                .con_testo("est", "")
                .con_spunta("a_fondo", false),
            tab: Tabella::new(&["stato", "percorso", "dimensione A", "dimensione B"], &[120.0, 560.0, 110.0, 110.0]),
            risultato: None,
            incompleto: false,
        }
    }
}

impl Confronto {
    pub fn confronta(&mut self, f: &mut Finestra) {
        let a = self.campi.cartella_valida("cartella", f, "cartella A");
        let b = a.as_ref().and_then(|_| self.campi.cartella_valida("cartella2", f, "cartella B"));
        let (Some(a), Some(b)) = (a, b) else { return };
        let est = lista_est(&self.campi.testo("est"));
        let fondo = self.campi.spunta("a_fondo");
        let (a2, b2) = (a.clone(), b.clone());
        f.in_fondo::<Confronto, (co::Risultato, usize)>(
            &t("Confronto"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let r = co::confronta(&a2, &b2, &est, fondo, Some(ferma), Some(&g))?;
                Ok((r, nuvola::saltati()))
            },
            move |s, (r, cloud), f| {
                s.risultato = Some((a, b));
                s.incompleto = r.incompleto;
                s.tab.svuota(f, s.campi.firma());
                for v in &r.solo_a {
                    s.tab.aggiungi(
                        Riga::SoloA { file: v.percorso.clone(), rel: v.rel.clone() },
                        vec![t("solo in A"), v.rel.clone(), misura(v.byte as f64), String::new()],
                        Come::spenta(),
                    );
                }
                for v in &r.solo_b {
                    s.tab.aggiungi(
                        Riga::SoloB { file: v.percorso.clone(), rel: v.rel.clone() },
                        vec![t("solo in B"), v.rel.clone(), String::new(), misura(v.byte as f64)],
                        Come::spenta(),
                    );
                }
                for d in &r.diversi {
                    s.tab.aggiungi(
                        Riga::Diverso { a: d.a.clone(), b: d.b.clone() },
                        vec![t("diverso"), d.rel.clone(), misura(d.byte_a as f64), misura(d.byte_b as f64)],
                        Come::spenta().tag(Tag::Problema),
                    );
                }
                let mut stato = tf(
                    "{0}% in comune ({1} uguali), {2} solo in A, {3} solo in B, {4} diversi.",
                    &[&come_float(r.percentuale), &r.uguali, &r.solo_a.len(), &r.solo_b.len(), &r.diversi.len()],
                );
                if r.incompleto {
                    stato.push_str(&t(" Confronto incompleto (fermato o cartelle non lette)."));
                }
                f.stato(con_cloud(stato, cloud));
            },
        );
    }

    pub fn copia(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Riga> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        let Some((a, b)) = self.risultato.clone() else { return };
        if scelti.is_empty() {
            return;
        }
        let mut piano = Vec::new();
        for s in &scelti {
            let (file, rel, verso) = match s {
                Riga::SoloA { file, rel } => (file, rel, &b),
                Riga::SoloB { file, rel } => (file, rel, &a),
                Riga::Diverso { .. } => continue,
            };
            let dest = sposta::unisci(verso, rel);
            if dest.exists() {
                continue;
            }
            // una copia uscirebbe dalla cartella: non parte niente
            if let Err(e) = co::dentro(&dest, Some(verso)) {
                f.mostra_errore(&t("Confronto"), e);
                return;
            }
            piano.push((file.clone(), dest));
        }
        if piano.is_empty() {
            return;
        }
        let domanda =
            tf("Copiare {0} file nell'altra cartella?\nNiente viene sovrascritto o cancellato.", &[&piano.len()]);
        f.chiedi::<Confronto>(&t("Confronto"), domanda, move |_s, f| {
            f.in_fondo::<Confronto, sposta::Esiti>(
                &t("Copia"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(sposta::esegui(&piano, true, None, Some(ferma), Some(&g)))
                },
                |s, r, f| {
                    let mut stato = tf("Copiati: {0}.", &[&r.fatti]);
                    if !r.errori.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                        f.attenzione(&t("Confronto"), primi(&r.errori));
                    }
                    f.stato(stato);
                    s.confronta(f);
                },
            );
        });
    }

    /// Solo le righe spuntate: mancanti copiati in B, diversi aggiornati (la versione di B va
    /// nel Cestino), i «solo in B» nel Cestino.
    pub fn specchio(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Scelto> = self
            .tab
            .scelti(f, &firma)
            .into_iter()
            .map(|r| match r {
                Riga::SoloA { file, rel } => Scelto::SoloA { file: file.clone(), rel: rel.clone() },
                Riga::SoloB { file, .. } => Scelto::SoloB { file: file.clone() },
                Riga::Diverso { a, b } => Scelto::Diverso { a: a.clone(), b: b.clone() },
            })
            .collect();
        let Some((_, b)) = self.risultato.clone() else { return };
        if scelti.is_empty() {
            return;
        }
        let azioni = co::azioni_specchio(&scelti, &b);
        let conta = |f: fn(&co::Azione) -> bool| azioni.iter().filter(|x| f(x)).count();
        let copie = conta(|x| matches!(x, co::Azione::Copia { .. }));
        let aggiorna = conta(|x| matches!(x, co::Azione::Aggiorna { .. }));
        let togli = conta(|x| matches!(x, co::Azione::Togli { .. }));
        if togli > 0 && self.incompleto {
            f.attenzione(
                &t("Specchio"),
                t("Confronto incompleto (fermato o cartelle non lette):\nun file «solo in B» potrebbe esserci anche in A.\nRifai il confronto, oppure togli la spunta dai «solo in B»."),
            );
            return;
        }
        if azioni.is_empty() {
            return;
        }
        let mut righe = vec![tf("Rendere B uguale ad A?\n\nB = {0}\n", &[&b.display()])];
        if copie > 0 {
            righe.push(tf("{0} file copiati in B", &[&copie]));
        }
        if aggiorna > 0 {
            righe.push(tf("{0} file di B aggiornati: la versione di B va nel Cestino", &[&aggiorna]));
        }
        if togli > 0 {
            righe.push(tf("{0} file tolti da B (nel Cestino): in A non ci sono", &[&togli]));
        }
        let domanda = righe.join("\n") + &t("\n\nA non viene toccata.");
        f.chiedi::<Confronto>(&t("Specchio"), domanda, move |_s, f| {
            f.in_fondo::<Confronto, co::Specchio>(
                &t("Specchio"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(co::esegui_specchio(&azioni, Some(ferma), Some(&g), Some(&b)))
                },
                |s, r, f| {
                    let mut stato =
                        tf("Specchio: copiati {0}, aggiornati {1}, tolti {2}.", &[&r.copiati, &r.aggiornati, &r.tolti]);
                    if !r.errori.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                        f.attenzione(&t("Specchio"), primi(&r.errori));
                    }
                    f.stato(stato);
                    s.confronta(f);
                },
            );
        });
    }
}

/// I primi 20 errori, uno per riga (`"\n".join(err[:20])`).
pub fn primi(errori: &[String]) -> String {
    errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
}

/// `str(float)` di Python: 50.0 resta «50.0».
pub fn come_float(x: f64) -> String {
    if x.is_finite() && x.fract() == 0.0 { format!("{x:.1}") } else { format!("{x}") }
}

impl Scheda for Confronto {
    fn titolo(&self) -> &'static str {
        "Confronto"
    }

    fn sezione(&self) -> &'static str {
        "Confronto"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella A"));
        self.campi.cartella(ui, p, "cartella2", &t("Cartella B"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Confronto"));
            self.campi.campo(ui, "est", &t("solo estensioni"), 140.0);
            self.campi.casella(ui, "a_fondo", &t("a fondo (legge tutto, lento)"));
            ui.label(
                RichText::new(t("Per percorso: stessa posizione, stesso contenuto. Copia i mancanti, non cancella"))
                    .color(p.muto),
            );
        });
        ui.add_space(6.0);
        let voci = ["Avvia ricerca", "Copia gli spuntati nell'altra cartella", "Specchio: rendi B uguale ad A (spuntati)"];
        match Tabella::<Riga>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.confronta(f),
            Some(1) => self.copia(f),
            Some(2) => self.specchio(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/confronto.rs"]
mod prove;
