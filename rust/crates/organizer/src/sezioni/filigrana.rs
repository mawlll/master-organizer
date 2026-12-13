// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Filigrana: un testo o un logo su tante foto e PDF insieme. I file nuovi vanno nella
//! sottocartella «con filigrana», gli originali non si toccano.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::filigrana::{self, Posizione, Scelte, Segno};
use organizer_core::{nuvola, processo, t, tf};
use serde_json::{Map, Value};

use super::con_cloud;
use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Firma, Scheda};
use crate::tabella::{Come, Tabella, apri_file};

pub const SEGNI: [&str; 2] = ["un testo", "un logo (immagine)"];
pub const POSIZIONI: [&str; 6] = [
    "in basso a destra",
    "in basso a sinistra",
    "in alto a destra",
    "in alto a sinistra",
    "al centro",
    "ripetuta dappertutto",
];

pub struct Filigrana {
    pub campi: Campi,
    pub tab: Tabella<PathBuf>,
    pub colore: [u8; 3],
}

impl Default for Filigrana {
    fn default() -> Self {
        Filigrana {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_spunta("sotto", false)
                .con_scelta("segno", &SEGNI)
                .con_testo("testo", "")
                .con_testo("logo", "")
                .con_scelta("posizione", &POSIZIONI)
                .con_testo("opacita", "50")
                .con_testo("grandezza", "30")
                .con_spunta("obliqua", false)
                // cambiare il segno non cambia l'elenco dei file
                .fuori_firma(&["segno", "testo", "logo", "posizione", "opacita", "grandezza", "obliqua"]),
            tab: Tabella::new(&["file", "dimensione"], &[680.0, 110.0]),
            colore: [255, 255, 255],
        }
    }
}

/// Il carattere di riserva, quello della finestra, se il sistema non ne ha uno adatto.
fn riserva() -> Vec<u8> {
    let f = egui::FontDefinitions::default();
    let primo = f.families.get(&egui::FontFamily::Proportional).and_then(|v| v.first());
    primo.and_then(|n| f.font_data.get(n)).map(|d| (*d.font).as_ref().to_vec()).unwrap_or_default()
}

impl Filigrana {
    /// Le scelte, controllate.
    pub fn scelte(&self) -> Result<Scelte, String> {
        let numero = |nome: &str| self.campi.testo(nome).trim().trim_end_matches('%').trim().parse::<u8>().unwrap_or(0);
        let segno = if self.campi.indice("segno") == 1 {
            Segno::Logo(PathBuf::from(self.campi.testo("logo").trim().trim_matches('"')))
        } else {
            Segno::Testo(self.campi.testo("testo"))
        };
        let s = Scelte {
            segno,
            posizione: Posizione::TUTTE.get(self.campi.indice("posizione")).copied().unwrap_or_default(),
            opacita: numero("opacita"),
            grandezza: numero("grandezza"),
            colore: self.colore,
            obliqua: self.campi.spunta("obliqua"),
        };
        s.controlla().map_err(|e| e.to_string())?;
        Ok(s)
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let sotto = self.campi.spunta("sotto");
        f.in_fondo::<Filigrana, (Vec<(PathBuf, u64)>, usize)>(
            &t("Filigrana"),
            false,
            move |_, _| {
                let v = filigrana::elenco(&c, sotto);
                let v = v.into_iter().map(|p| { let n = p.metadata().map_or(0, |m| m.len()); (p, n) }).collect();
                Ok((v, nuvola::saltati()))
            },
            |s, (v, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                f.stato(con_cloud(tf("{0} foto e PDF.", &[&v.len()]), cloud));
                for (p, n) in v {
                    let valori = vec![p.display().to_string(), misura(n as f64)];
                    s.tab.aggiungi(p, valori, Come::default());
                }
            },
        );
    }

    fn pronte(&mut self, f: &mut Finestra) -> Option<(Vec<PathBuf>, PathBuf, Scelte)> {
        let firma = self.campi.firma();
        let scelti: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            return None;
        }
        let c = self.campi.cartella_valida("cartella", f, "cartella")?;
        match self.scelte() {
            Ok(s) => Some((scelti, c, s)),
            Err(e) => {
                f.attenzione(&t("Filigrana"), e);
                None
            }
        }
    }

    /// «Prova sul primo»: fa solo il primo spuntato e lo apre.
    pub fn prova(&mut self, f: &mut Finestra) {
        let Some((scelti, c, s)) = self.pronte(f) else { return };
        let Some(primo) = scelti.into_iter().next() else { return };
        f.in_fondo::<Filigrana, PathBuf>(
            &t("Filigrana"),
            true,
            move |ferma, _| filigrana::uno(&primo, &c, &s, &riserva(), Some(ferma)),
            |_, nuovo, f| {
                f.stato(tf("Prova fatta: {0}", &[&nuovo.display()]));
                if !cfg!(test)
                    && let Err(e) = processo::apri(&nuovo)
                {
                    f.attenzione(&t("Filigrana"), tf("Non riesco ad aprire {0}: {1}", &[&nuovo.display(), &e]));
                }
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let Some((scelti, c, s)) = self.pronte(f) else { return };
        let dove = filigrana::cartella_risultati(&c);
        let domanda = tf("Mettere la filigrana su {0} file?\nI file nuovi vanno in {1}; gli originali restano come sono.", &[
            &scelti.len(),
            &dove.display(),
        ]);
        f.chiedi::<Filigrana>(&t("Filigrana"), domanda, move |_, f| {
            f.in_fondo::<Filigrana, (Vec<PathBuf>, Vec<String>)>(
                &t("Filigrana"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    filigrana::esegui(&scelti, &c, &s, &riserva(), ferma, Some(&g))
                },
                |_, (fatti, errori), f| {
                    f.stato(tf("Filigrana messa su {0} file.", &[&fatti.len()]));
                    if !errori.is_empty() {
                        f.attenzione(&t("Filigrana"), errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
                    }
                },
            );
        });
    }
}

impl Scheda for Filigrana {
    fn titolo(&self) -> &'static str {
        "Filigrana"
    }

    fn sezione(&self) -> &'static str {
        "Filigrana"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    // come `usa_campi!`, piu' il colore
    fn valori(&self, ricordo: bool) -> Map<String, Value> {
        let mut m = self.campi.valori(ricordo);
        let [r, g, b] = self.colore;
        m.insert("colore".into(), Value::String(format!("{r:02x}{g:02x}{b:02x}")));
        m
    }

    fn metti_valori(&mut self, d: &Map<String, Value>, ricordo: bool) {
        self.campi.metti_valori(d, ricordo);
        let colore = d.get("colore").and_then(Value::as_str).filter(|s| s.len() == 6);
        if let Some(n) = colore.and_then(|s| u32::from_str_radix(s, 16).ok()) {
            let [_, r, g, b] = n.to_be_bytes();
            self.colore = [r, g, b];
        }
    }

    fn firma(&self) -> Firma {
        self.campi.firma()
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            self.campi.tendina(ui, "segno", &t("Metti"), 170.0);
            if self.campi.indice("segno") == 1 {
                self.campi.campo(ui, "logo", "", 330.0);
                if ui.add(Pulsante::new(t("Scegli un file..."), p)).clicked()
                    && let Some(file) = apri_file(&t("Immagini"), &["png", "jpg", "jpeg", "webp", "bmp"])
                {
                    self.campi.metti_testo("logo", &file.display().to_string());
                }
            } else {
                self.campi.campo(ui, "testo", "", 330.0);
                ui.label(t("colore"));
                ui.color_edit_button_srgb(&mut self.colore);
            }
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
        });
        ui.horizontal_wrapped(|ui| {
            self.campi.tendina(ui, "posizione", &t("Dove"), 190.0);
            self.campi.campo(ui, "opacita", &t("opacità %"), 36.0);
            self.campi.campo(ui, "grandezza", &t("larga % dell'immagine"), 36.0);
            self.campi.casella(ui, "obliqua", &t("in diagonale"));
        });
        let aiuto = if self.campi.indice("segno") == 0 {
            t("Nel testo {data}, {nome}, {pagina} e {pagine} si sostituiscono da soli. ")
        } else {
            t("Un PNG con lo sfondo trasparente viene meglio. ")
        };
        ui.label(RichText::new(aiuto + &t("Nelle foto nuove non passano posizione e altri dati nascosti.")).color(p.muto));
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Elenca i file", "Prova sul primo", "Esegui sugli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.prova(f),
            Some(2) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/filigrana.rs"]
mod prove;
