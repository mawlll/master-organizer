// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Immagini (`SchedaImmagini`): cambia formato, riduce il lato lungo, toglie i dati nascosti.
//! Anteprima prima; file nuovo accanto o originale nel Cestino dopo la rilettura.

use std::path::Path;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::immagini::{self, Dati, Esiti, Formato, Voce};
use organizer_core::{nuvola, t, tf};

use super::con_cloud;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub const FORMATI: [&str; 4] = ["stesso formato", "JPG", "PNG", "WebP"];
pub const DATI: [&str; 3] = ["tieni i dati della foto", "togli la posizione (GPS)", "togli tutti i dati nascosti"];
pub const RISULTATO: [&str; 2] = ["file nuovo accanto all'originale", "sostituisci (originale nel Cestino)"];

/// Le scelte lette dai campi: (formato, lato, dati, sostituisci, qualita').
pub type Scelte = (Option<Formato>, u32, Dati, bool, u8);

pub struct Immagini {
    pub campi: Campi,
    pub tab: Tabella<Option<Voce>>,
}

impl Default for Immagini {
    fn default() -> Self {
        Immagini {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_scelta("formato", &FORMATI)
                .con_testo("lato", "")
                .con_testo("qualita", "90")
                .con_scelta("dati", &DATI)
                .con_scelta("risultato_", &RISULTATO)
                .con_spunta("sotto", true),
            tab: Tabella::new(&["immagine", "misura", "diventa", "cosa cambia"], &[440.0, 110.0, 250.0, 240.0]),
        }
    }
}

fn cifre(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

impl Immagini {
    /// Come `_scelte` di Python: un errore e' il testo da mostrare.
    pub fn scelte(&self) -> Result<Scelte, String> {
        let lato = self.campi.testo("lato");
        let lato = if lato.is_empty() {
            0
        } else if cifre(&lato) {
            lato.parse::<u32>().map_err(|_| t("Lato lungo: un numero di pixel, oppure vuoto."))?
        } else {
            return Err(t("Lato lungo: un numero di pixel, oppure vuoto."));
        };
        let q = self.campi.testo("qualita");
        let qualita = match q.parse::<u8>() {
            Ok(n) if cifre(&q) && (30..=100).contains(&n) => n,
            _ => return Err(t("Qualita': un numero fra 30 e 100.")),
        };
        let formato = match self.campi.indice("formato") {
            0 => None,
            i => Formato::TUTTI.get(i - 1).copied(),
        };
        let dati = Dati::TUTTI.get(self.campi.indice("dati")).copied().unwrap_or(Dati::Tieni);
        Ok((formato, lato, dati, self.campi.indice("risultato_") == 1, qualita))
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let (formato, lato, dati, sostituisci, _q) = match self.scelte() {
            Ok(s) => s,
            Err(e) => {
                f.attenzione(&t("Immagini"), e);
                return;
            }
        };
        let sotto = self.campi.spunta("sotto");
        let c2 = c.clone();
        f.in_fondo::<Immagini, (Vec<Voce>, usize)>(
            &t("Immagini"),
            false,
            move |_, _| {
                let voci = immagini::piano(&c2, sotto, formato, lato, dati, sostituisci)?;
                Ok((voci, nuvola::saltati()))
            },
            move |s, (voci, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let totale = voci.len();
                let mut pronte = 0usize;
                for v in voci {
                    let rel = v.p.strip_prefix(&c).unwrap_or(&v.p).display().to_string();
                    let quanto = if v.w > 0 { format!("{}\u{d7}{}", v.w, v.h) } else { String::new() };
                    if v.salta.is_empty() {
                        pronte += 1;
                        let dest = v
                            .dest
                            .as_ref()
                            .and_then(|d| d.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let cosa = v.cosa.clone();
                        s.tab.aggiungi(Some(v), vec![rel, quanto, dest, cosa], Come::default());
                    } else {
                        let motivo = v.salta.clone();
                        s.tab.aggiungi(
                            None,
                            vec![rel, quanto, String::new(), motivo],
                            Come::spenta().bloccato(true).tag(Tag::Spento),
                        );
                    }
                }
                f.stato(con_cloud(tf("{0} immagini da fare, {1} saltate.", &[&pronte, &(totale - pronte)]), cloud));
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Voce> = self.tab.scelti(f, &firma).into_iter().flatten().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let (_f, _l, dati, sostituisci, qualita) = match self.scelte() {
            Ok(s) => s,
            Err(e) => {
                f.attenzione(&t("Immagini"), e);
                return;
            }
        };
        let mut domanda = tf("Fare {0} immagini?\n\n", &[&scelti.len()]);
        domanda.push_str(&if sostituisci {
            t("Ogni originale va nel Cestino dopo che il file nuovo e' scritto e riletto.")
        } else {
            t("Gli originali restano: i file nuovi nascono accanto.")
        });
        f.chiedi::<Immagini>(&t("Immagini"), domanda, move |_, f| {
            f.in_fondo::<Immagini, Esiti>(
                &t("Immagini"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(immagini::esegui(&scelti, dati, qualita, sostituisci, Some(ferma), Some(&g)))
                },
                |s, r, f| {
                    let mut stato = tf(
                        "Immagini: {0} fatte, da {1} a {2}.",
                        &[&r.fatti.len(), &misura(r.prima as f64), &misura(r.dopo as f64)],
                    );
                    if !r.errori.is_empty() {
                        stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
                    }
                    f.stato(stato);
                    if !r.errori.is_empty() {
                        let primi: Vec<&str> = r.errori.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Immagini"), primi.join("\n"));
                    }
                    s.tab.svuota(f, s.campi.firma());
                },
            );
        });
    }
}

impl Scheda for Immagini {
    fn titolo(&self) -> &'static str {
        "Immagini"
    }

    fn sezione(&self) -> &'static str {
        "Immagini"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Cambia"));
            self.campi.tendina(ui, "formato", &t("formato"), 130.0);
            self.campi.campo(ui, "lato", &t("lato lungo massimo (pixel, vuoto = non ridurre)"), 60.0);
            self.campi.campo(ui, "qualita", &t("qualita'"), 40.0);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Dati"));
            self.campi.tendina(ui, "dati", "", 220.0);
            self.campi.tendina(ui, "risultato_", &t("risultato"), 260.0);
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
        });
        let heic = if immagini::legge_heic() { t("Legge anche HEIC.") } else { t("HEIC non disponibile.") };
        ui.label(
            RichText::new(t("Togliere i dati da un JPG non lo ricomprime: l'immagine resta identica. ") + &heic)
                .color(p.muto),
        );
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Anteprima", "Esegui sugli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/immagini.rs"]
mod prove;
