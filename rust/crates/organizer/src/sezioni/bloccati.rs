// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File bloccati: «il file e' in uso da un altro programma», e quale. A un programma si puo'
//! chiedere di chiudersi, mai con la forza.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::bloccati::{self, Programma};
use organizer_core::{t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag, apri_file};

pub struct Bloccati {
    pub campi: Campi,
    pub tab: Tabella<Programma>,
}

impl Default for Bloccati {
    fn default() -> Self {
        Bloccati {
            campi: Campi::nuovi().con_testo("cosa", ""),
            tab: Tabella::new(&["programma", "numero", "cosa tiene aperto"], &[260.0, 80.0, 560.0]),
        }
    }
}

impl Bloccati {
    pub fn cerca(&mut self, f: &mut Finestra) {
        let testo = self.campi.testo("cosa");
        let cosa = PathBuf::from(testo.trim().trim_matches('"'));
        if testo.trim().is_empty() || !cosa.exists() {
            f.attenzione(&t("File bloccati"), t("Scegli un file o una cartella che esiste."));
            return;
        }
        f.in_fondo::<Bloccati, Vec<Programma>>(
            &t("File bloccati"),
            true,
            move |ferma, _| bloccati::chi_usa(&cosa, ferma),
            |s, v, f| {
                s.tab.svuota(f, s.campi.firma());
                f.stato(if v.is_empty() {
                    t("Nessun programma lo tiene aperto.")
                } else {
                    tf("{0} programmi lo tengono aperto.", &[&v.len()])
                });
                for p in v {
                    let mut file =
                        p.file.iter().take(5).map(|x| x.display().to_string()).collect::<Vec<_>>().join(", ");
                    if p.file.len() > 5 {
                        file.push_str(", ...");
                    }
                    let nome = if p.sistema { format!("{} ({})", p.nome, t("del sistema")) } else { p.nome.clone() };
                    let mut come = Come::default().attivo(false).bloccato(p.sistema);
                    if p.sistema {
                        come = come.tag(Tag::Spento);
                    }
                    let valori = vec![nome, p.pid.to_string(), file];
                    s.tab.aggiungi(p, valori, come);
                }
            },
        );
    }

    pub fn chiudi(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Programma> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let nomi = scelti.iter().map(|p| p.nome.as_str()).collect::<Vec<_>>().join("\n");
        let domanda = if cfg!(windows) {
            tf("Chiedere a questi programmi di chiudersi?\n{0}\n\nSe hanno lavoro non salvato te lo chiedono loro.", &[&nomi])
        } else {
            tf("Chiudere questi programmi?\n{0}\n\nPrima salva il tuo lavoro: si chiudono subito, senza chiedere.", &[&nomi])
        };
        f.chiedi::<Bloccati>(&t("File bloccati"), domanda, move |_, f| {
            f.in_fondo::<Bloccati, Vec<String>>(
                &t("File bloccati"),
                false,
                move |_, _| {
                    let errori = scelti
                        .iter()
                        .filter_map(|p| bloccati::chiedi_chiusura(p).err().map(|e| format!("{}: {e}", p.nome)))
                        .collect();
                    // il tempo di chiudersi, prima di riguardare
                    std::thread::sleep(std::time::Duration::from_millis(if cfg!(test) { 0 } else { 2000 }));
                    Ok(errori)
                },
                |s, errori, f| {
                    if !errori.is_empty() {
                        f.attenzione(&t("File bloccati"), errori.join("\n"));
                    }
                    s.cerca(f);
                },
            );
        });
        if !cfg!(windows) {
            // qui si chiudono subito, senza chiedere di salvare: la domanda parte da «No»
            f.segna_irreversibile();
        }
    }
}

impl Scheda for Bloccati {
    fn titolo(&self) -> &'static str {
        "File bloccati"
    }

    fn sezione(&self) -> &'static str {
        "Bloccati"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cosa", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cosa", &t("File o cartella"));
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Scegli un file..."), p)).clicked()
                && let Some(file) = apri_file(&t("Tutti i file"), &["*"])
            {
                self.campi.metti_testo("cosa", &file.display().to_string());
            }
            ui.label(
                RichText::new(t("I programmi degli altri utenti e del sistema si vedono solo da amministratore.")).color(p.muto),
            );
        });
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Chiedi di chiudersi", "Chi lo usa?"], true) {
            Some(0) => self.chiudi(f),
            Some(1) => self.cerca(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/bloccati.rs"]
mod prove;
