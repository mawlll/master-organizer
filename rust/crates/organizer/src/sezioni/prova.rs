// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sezione di PROVA, solo per collaudi e prove vere (feature «diagnostica», ORGANIZER_PROVA=1):
//! usa tutto quello che la finestra da' alle sezioni (pulsanti nei tre stili, icone, campo
//! cartella, lavoro con avanzamento e «Ferma», errori, panic, domande) e mostra i nomi di tutte
//! le lingue (greco, cirillico, cinese: niente quadratini). I testi qui non si traducono.

use std::path::Path;
use std::time::Duration;

use egui::{RichText, Ui};
use organizer_core::{Errore, lingua};

use crate::icone;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{self, Finestra, Scheda};

pub struct Prova {
    pub cartella: String,
    /// Quello che e' successo (collaudi).
    pub risultati: Vec<String>,
    /// Il prossimo disegno si rompe (panic) apposta.
    pub rompi: bool,
    /// Passi del lavoro di prova e pausa fra l'uno e l'altro.
    pub passi: usize,
    pub pausa: Duration,
    pub colorata: usize,
    /// `ORGANIZER_PROVA_LAVORO=<secondi>`: il lavoro di prova parte da solo, una volta.
    pub da_solo: Option<u64>,
}

impl Default for Prova {
    fn default() -> Self {
        Prova {
            cartella: String::new(),
            risultati: Vec::new(),
            rompi: false,
            passi: 40,
            pausa: Duration::from_millis(40),
            colorata: 0,
            da_solo: organizer_core::ambiente::variabile_piena("ORGANIZER_PROVA_LAVORO").and_then(|s| s.parse().ok()),
        }
    }
}

impl Prova {
    fn lavoro(&mut self, f: &mut Finestra) {
        let (passi, pausa) = (self.passi, self.pausa);
        f.in_fondo::<Prova, usize>(
            "Lavoro di prova",
            true,
            move |ferma, av| {
                let mut fatti = 0;
                for i in 0..passi {
                    if ferma.richiesto() {
                        break;
                    }
                    std::thread::sleep(pausa);
                    fatti = i + 1;
                    av.con_unita(fatti, passi, "file");
                }
                Ok(fatti)
            },
            |s, n, f| {
                s.risultati.push(format!("fatto {n}"));
                f.stato(format!("{n} passi"));
            },
        );
    }
}

impl Scheda for Prova {
    fn titolo(&self) -> &'static str {
        "Prova"
    }

    fn sezione(&self) -> &'static str {
        "Prova"
    }

    fn icona(&self) -> &'static str {
        "set"
    }

    fn gruppo(&self) -> Option<&'static str> {
        Some("Prova")
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.cartella = organizer_core::base::testo(cartella);
    }

    fn colora(&mut self, _p: &crate::tema::Palette) {
        self.colorata += 1;
    }

    fn valori(&self, _ricordo: bool) -> serde_json::Map<String, serde_json::Value> {
        let mut m = serde_json::Map::new();
        m.insert("cartella".to_string(), serde_json::Value::String(self.cartella.clone()));
        m
    }

    fn metti_valori(&mut self, d: &serde_json::Map<String, serde_json::Value>, _ricordo: bool) {
        // valore in forma sbagliata: si lascia com'era
        if let Some(serde_json::Value::String(c)) = d.get("cartella") {
            self.cartella = c.clone();
        }
    }

    fn firma(&self) -> Vec<(String, String)> {
        vec![("cartella".to_string(), self.cartella.clone())]
    }

    fn tic(&mut self, f: &mut Finestra) {
        if let Some(secondi) = self.da_solo.take() {
            (self.passi, self.pausa) = (secondi as usize * 10, Duration::from_millis(100));
            self.lavoro(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        if self.rompi {
            self.rompi = false;
            #[allow(clippy::panic)] // apposta: la finestra deve raccoglierlo e restare aperta
            {
                panic!("sezione rotta apposta");
            }
        }
        let p = f.palette();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let lingue: Vec<&str> = lingua::LINGUE.iter().map(|(_, nome)| *nome).collect();
            ui.label(lingue.join(" · "));
            ui.label(RichText::new("Ελληνικά Русский 简体中文 文件夹 ☑ ☐").color(p.tenue));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (nome, _) in icone::ICONE {
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                    icone::disegna(ui.painter(), rect, nome, p.accento);
                    r.on_hover_text(*nome);
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(Pulsante::new("Normale", p));
                ui.add(Pulsante::new("Accento", p).stile(Stile::Accento));
                ui.add(Pulsante::new("Pericolo", p).stile(Stile::Pericolo));
                ui.add(Pulsante::new("Spento", p).attivo(false));
            });
            if scheda::campo_cartella(ui, p, "Cartella", &mut self.cartella) {
                self.risultati.push("cartella cambiata".to_string());
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(Pulsante::new("Lavoro", p).stile(Stile::Accento)).clicked() {
                    self.lavoro(f);
                }
                if ui.add(Pulsante::new("Errore", p)).clicked() {
                    f.in_fondo::<Prova, ()>(
                        "Errore di prova",
                        false,
                        |_, _| Err(Errore::valore("scelta sbagliata")),
                        |s, (), _| s.risultati.push("non doveva arrivare".to_string()),
                    );
                }
                if ui.add(Pulsante::new("Panic nel lavoro", p).stile(Stile::Pericolo)).clicked() {
                    f.in_fondo::<Prova, ()>(
                        "Panic di prova",
                        false,
                        |_, _| {
                            #[allow(clippy::panic)] // apposta: il lavoro rotto non chiude la finestra
                            {
                                panic!("lavoro rotto apposta")
                            }
                        },
                        |_, (), _| {},
                    );
                }
                if ui.add(Pulsante::new("Panic nel disegno", p).stile(Stile::Pericolo)).clicked() {
                    self.rompi = true;
                }
                if ui.add(Pulsante::new("Domanda", p)).clicked() {
                    f.chiedi::<Prova>("Prova", "Va bene?", |s, f| {
                        s.risultati.push("sì".to_string());
                        f.stato("risposto sì");
                    });
                }
                if ui.add(Pulsante::new("Avviso", p)).clicked() {
                    f.avviso("Prova", "Solo un avviso.");
                }
            });
            ui.add_space(6.0);
            for r in self.risultati.iter().rev().take(8) {
                ui.label(RichText::new(r).color(p.muto));
            }
        });
    }
}
