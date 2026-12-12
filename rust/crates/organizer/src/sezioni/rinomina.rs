// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rinomina (`SchedaRinomina`): modello, trova e sostituisci, pulizia, prefissi, numerazione.
//! Anteprima prima; si annulla dalla scheda Registro.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::rinomina::{self, Regole, Voce};
use organizer_core::{nuvola, t, tf};

use super::con_cloud;
use crate::campi::{Campi, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub const ORDINI: [&str; 3] = ["nome", "data", "dimensione"];
pub const TRATTINI: [&str; 3] = ["_ invariati", "_ diventano spazi", "spazi diventano _"];
pub const CASI: [&str; 5] = ["invariate", "minuscole", "maiuscole", "iniziali", "frase"];
pub const ESTENSIONI: [&str; 3] = ["invariata", "minuscola", ".txt"];
pub const NUMERA: [&str; 3] = ["no", "prefisso", "suffisso"];

pub struct Rinomina {
    pub campi: Campi,
    pub tab: Tabella<Voce>,
}

impl Default for Rinomina {
    fn default() -> Self {
        Rinomina {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_spunta("sotto", false)
                .con_testo("est", "")
                .con_scelta("ordine", &ORDINI)
                .con_testo("modello", "{nome}")
                .con_testo("trova", "")
                .con_testo("sost", "")
                .con_spunta("regex", false)
                .con_spunta("distingui", false)
                .con_spunta("accenti", false)
                .con_spunta("spazi", false)
                .con_scelta("trattini", &TRATTINI)
                .con_testo("togli", "")
                .con_scelta("caso", &CASI)
                .con_testo("pre", "")
                .con_testo("suf", "")
                .con_libera("ext", &ESTENSIONI, "invariata")
                .con_scelta("numera", &NUMERA)
                .con_testo("n_da", "1")
                .con_testo("n_passo", "1")
                .con_testo("n_cifre", "3")
                .con_testo("n_sep", " ")
                .con_spunta("n_cart", false),
            tab: Tabella::new(&["nome attuale", "nome nuovo", "cartella", "nota"], &[260.0, 300.0, 220.0, 160.0]),
        }
    }
}

impl Rinomina {
    /// Le regole dai campi; un numero sbagliato nella numerazione = None.
    pub fn regole(&self) -> Option<Regole> {
        let num = |nome: &str, d: i64| -> Option<i64> {
            let s = self.campi.testo(nome);
            if s.is_empty() { Some(d) } else { s.parse().ok() }
        };
        let modello = self.campi.grezzo("modello");
        let ext = self.campi.testo("ext");
        let trattini = match self.campi.indice("trattini") {
            1 => "a_spazi",
            2 => "a_trattini_bassi",
            _ => "",
        };
        let caso = self.campi.scelta("caso");
        let numera = self.campi.scelta("numera");
        Some(Regole {
            modello: if modello.is_empty() { "{nome}".into() } else { modello },
            trova: self.campi.grezzo("trova"),
            sostituisci: self.campi.grezzo("sost"),
            regex: self.campi.spunta("regex"),
            maiuscole_trova: self.campi.spunta("distingui"),
            togli_accenti: self.campi.spunta("accenti"),
            spazi_puliti: self.campi.spunta("spazi"),
            trattini_bassi: trattini.into(),
            togli_caratteri: self.campi.grezzo("togli"),
            caso: if caso == "invariate" { String::new() } else { caso.into() },
            prefisso: self.campi.grezzo("pre"),
            suffisso: self.campi.grezzo("suf"),
            numera: if numera == "no" { String::new() } else { numera.into() },
            numera_da: num("n_da", 1)?,
            numera_passo: num("n_passo", 1)?,
            // come zfill di Python: meno di zero = nessuno zero davanti
            numera_cifre: num("n_cifre", 3)?.max(0) as usize,
            numera_separatore: self.campi.grezzo("n_sep"),
            numera_per_cartella: self.campi.spunta("n_cart"),
            estensione: if ext == "invariata" { String::new() } else { ext },
        })
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let Some(r) = self.regole() else {
            f.attenzione("Master Organizer", t("Numerazione: da, passo e cifre devono essere numeri."));
            return;
        };
        let (sotto, est, ordine) =
            (self.campi.spunta("sotto"), lista_est(&self.campi.testo("est")), self.campi.scelta("ordine"));
        f.in_fondo::<Rinomina, (Vec<Voce>, usize)>(
            &t("Anteprima rinomina"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let files: Vec<PathBuf> = rinomina::elenca(&c, sotto, &est, ordine);
                let voci = rinomina::anteprima(&files, &r, Some(ferma), Some(&g))?;
                Ok((voci, nuvola::saltati()))
            },
            |s, (voci, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let totale = voci.len();
                let cambiano = voci.iter().filter(|v| v.attivo).count();
                for v in voci {
                    let cambia = v.cambia();
                    let tag = if v.problema.is_some() {
                        Tag::Problema
                    } else if cambia {
                        Tag::Nessuno
                    } else {
                        Tag::Spento
                    };
                    let nota = match &v.problema {
                        Some(p) => p.clone(),
                        None if cambia => String::new(),
                        None => t("invariato"),
                    };
                    let nome = v.vecchio.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let sopra = v.vecchio.parent().map(|x| x.display().to_string()).unwrap_or_default();
                    let come = Come::default().attivo(v.attivo).tag(tag).bloccato(v.problema.is_some() || !cambia);
                    let valori = vec![nome, v.nuovo.clone(), sopra, nota];
                    s.tab.aggiungi(v, valori, come);
                }
                f.stato(con_cloud(tf("Anteprima: {0} file, {1} da rinominare.", &[&totale, &cambiano]), cloud));
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        if self.tab.spuntati() == 0 {
            f.avviso("Master Organizer", t("Niente di spuntato: fai prima l'anteprima."));
            return;
        }
        let firma = self.campi.firma();
        let mut voci: Vec<Voce> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if voci.is_empty() {
            return;
        }
        for v in &mut voci {
            v.attivo = true;
        }
        let domanda = tf("Rinominare {0} file?\nSi può annullare dalla scheda Registro.", &[&voci.len()]);
        f.chiedi::<Rinomina>(&t("Rinomina"), domanda, move |_, f| {
            f.in_fondo::<Rinomina, (usize, Option<PathBuf>)>(
                &t("Rinomina"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    rinomina::esegui(&voci, Some(ferma), Some(&g))
                },
                |s, (n, _registro), f| {
                    f.stato(tf("Rinominati {0} file. Annullabile dalla scheda Registro.", &[&n]));
                    s.anteprima(f);
                },
            );
        });
    }
}

impl Scheda for Rinomina {
    fn titolo(&self) -> &'static str {
        "Rinomina"
    }

    fn sezione(&self) -> &'static str {
        "Rinomina"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        // prove vere: la schermata della sezione con un'anteprima gia' fatta
        if cfg!(feature = "diagnostica")
            && self.tab.is_empty()
            && !f.occupato()
            && let Some(c) = organizer_core::ambiente::variabile_piena("ORGANIZER_SCHERMATA_CARTELLA")
        {
            self.campi.metti_testo("cartella", &c);
            self.campi.metti_testo("modello", "{cartella}");
            self.campi.metti_indice("numera", 2); // suffisso
            self.campi.metti_testo("n_cifre", "3");
            self.anteprima(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("File"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.campo(ui, "est", &t("solo estensioni"), 140.0);
            self.campi.tendina(ui, "ordine", &t("ordine"), 100.0);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Modello"));
            self.campi.campo(ui, "modello", "", 300.0);
            ui.label(
                RichText::new(t(
                    "{nome} {n} {cartella} {data:%Y-%m-%d} {artista} {titolo} {album} {traccia:2} {anno} {autore}",
                ))
                .color(p.muto),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Trova"));
            self.campi.campo(ui, "trova", "", 180.0);
            self.campi.campo(ui, "sost", &t("sostituisci con"), 180.0);
            self.campi.casella(ui, "regex", &t("regex"));
            self.campi.casella(ui, "distingui", &t("distingui maiuscole"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Pulisci"));
            self.campi.casella(ui, "accenti", &t("togli accenti"));
            self.campi.casella(ui, "spazi", &t("spazi doppi"));
            self.campi.tendina(ui, "trattini", "", 160.0);
            self.campi.campo(ui, "togli", &t("togli caratteri"), 80.0);
            self.campi.tendina(ui, "caso", &t("maiuscole"), 100.0);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Aggiungi"));
            self.campi.campo(ui, "pre", &t("prefisso"), 110.0);
            self.campi.campo(ui, "suf", &t("suffisso"), 110.0);
            self.campi.tendina(ui, "ext", &t("estensione"), 100.0);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Numera"));
            self.campi.tendina(ui, "numera", "", 90.0);
            self.campi.campo(ui, "n_da", &t("da"), 45.0);
            self.campi.campo(ui, "n_passo", &t("passo"), 35.0);
            self.campi.campo(ui, "n_cifre", &t("cifre"), 35.0);
            self.campi.campo(ui, "n_sep", &t("separatore"), 35.0);
            self.campi.casella(ui, "n_cart", &t("ricomincia in ogni cartella"));
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Anteprima", "Rinomina gli spuntati"], true) {
            Some(0) => self.anteprima(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/rinomina.rs"]
mod prove;
