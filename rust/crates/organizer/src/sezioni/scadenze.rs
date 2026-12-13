// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scadenze: regole come «in Download, dopo 90 giorni, nel Cestino». Si guarda prima cosa e'
//! scaduto; una regola segnata «da sola» gira una volta al giorno finche' il programma e' aperto
//! (anche nell'area di notifica). Sempre nel Cestino, annullabile dal Registro.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::scadenze::{self, GIORNI, Regola, Scaduto};
use organizer_core::{ambiente, t, tf};

use crate::campi::{Campi, lista_est};
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

/// Ogni quanto si guarda se e' ora del giro del giorno.
const OGNI: Duration = Duration::from_secs(15 * 60);

pub struct Scadenze {
    pub campi: Campi,
    pub tab: Tabella<Scaduto>,
    pub regole: Vec<Regola>,
    /// com'e' andato l'ultimo giro automatico, se c'e' qualcosa da guardare
    pub ultimo_giro: String,
    prossimo: Option<Instant>,
}

impl Default for Scadenze {
    fn default() -> Self {
        Scadenze {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("giorni", "90")
                .con_testo("est", "")
                .con_spunta("sotto", false)
                .con_spunta("da_sola", false)
                .fuori_firma(&["cartella", "giorni", "est", "sotto", "da_sola"]),
            tab: Tabella::new(&["file", "giorni", "dimensione"], &[640.0, 80.0, 110.0]),
            regole: if vero() { scadenze::carica() } else { Vec::new() },
            ultimo_giro: String::new(),
            prossimo: None,
        }
    }
}

/// I collaudi senza cartella dati di prova non toccano le regole vere.
fn vero() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

/// La regola in una riga: «Download: dopo 90 giorni (.zip, .exe), anche sottocartelle, da sola».
pub fn descrivi(r: &Regola) -> String {
    let mut s = tf("{0}: nel Cestino dopo {1} giorni", &[&r.cartella.display(), &r.giorni]);
    if !r.estensioni.is_empty() {
        s.push_str(&format!(" ({})", r.estensioni.join(", ")));
    }
    if r.sottocartelle {
        s.push_str(", ");
        s.push_str(&t("anche sottocartelle"));
    }
    if r.da_sola {
        s.push_str(", ");
        s.push_str(&t("ogni giorno da sola"));
    }
    s
}

impl Scadenze {
    fn salva(&mut self, f: &mut Finestra) -> bool {
        if let Err(e) = scadenze::salva(&self.regole) {
            f.mostra_errore(&t("Scadenze"), e);
            self.regole = scadenze::carica();
            return false;
        }
        true
    }

    pub fn aggiungi(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let Ok(giorni) = self.campi.testo("giorni").trim().parse::<u32>() else {
            f.attenzione(&t("Scadenze"), tf("I giorni sono un numero fra {0} e {1}.", &[GIORNI.start(), GIORNI.end()]));
            return;
        };
        let estensioni = scadenze::estensioni_pulite(&lista_est(&self.campi.testo("est")));
        let regola = Regola {
            cartella: c,
            giorni,
            estensioni,
            sottocartelle: self.campi.spunta("sotto"),
            da_sola: self.campi.spunta("da_sola"),
        };
        if let Err(e) = regola.controlla() {
            f.mostra_errore(&t("Scadenze"), e);
            return;
        }
        let aggiungi = |s: &mut Scadenze, regola: Regola, f: &mut Finestra| {
            s.regole.retain(|r| !(r.cartella == regola.cartella && r.estensioni == regola.estensioni));
            s.regole.push(regola);
            if s.salva(f) {
                f.stato(t("Regola salvata."));
            }
        };
        if !regola.da_sola {
            aggiungi(self, regola, f);
            return;
        }
        // una regola automatica si accetta vedendo cosa farebbe oggi
        f.in_fondo::<Scadenze, (Regola, usize, u64)>(
            &t("Scadenze"),
            true,
            move |ferma, _| {
                let v = scadenze::scaduti(&regola, ferma)?;
                let byte = v.iter().map(|s| s.byte).sum();
                Ok((regola, v.len(), byte))
            },
            move |_, (regola, quanti, byte), f| {
                let domanda = tf(
                    "{0}.\n\nOggi manderebbe nel Cestino {1} file ({2}). Da adesso lo fa una volta al giorno senza chiedere, finché Master Organizer è aperto. Si annulla dal Registro.\n\nVa bene?",
                    &[&descrivi(&regola), &quanti, &misura(byte as f64)],
                );
                f.chiedi::<Scadenze>(&t("Scadenze"), domanda, move |s, f| aggiungi(s, regola, f));
            },
        );
    }

    pub fn togli(&mut self, i: usize, f: &mut Finestra) {
        if i < self.regole.len() {
            self.regole.remove(i);
            self.tab.svuota_tenendo_firma();
            if self.salva(f) {
                f.stato(t("Regola tolta."));
            }
        }
    }

    pub fn guarda(&mut self, f: &mut Finestra) {
        if self.regole.is_empty() {
            f.avviso(&t("Scadenze"), t("Prima aggiungi una regola."));
            return;
        }
        let regole = self.regole.clone();
        f.in_fondo::<Scadenze, (Vec<Scaduto>, Vec<String>)>(
            &t("Scadenze"),
            true,
            move |ferma, _| {
                let (mut v, mut problemi): (Vec<Scaduto>, Vec<String>) = Default::default();
                for r in &regole {
                    match scadenze::scaduti(r, ferma) {
                        // due regole sulla stessa cartella possono prendere lo stesso file
                        Ok(altri) => {
                            let visti: std::collections::HashSet<PathBuf> = v.iter().map(|s| s.file.clone()).collect();
                            v.extend(altri.into_iter().filter(|s| !visti.contains(&s.file)));
                        }
                        Err(organizer_core::Errore::Annullato) => return Err(organizer_core::Errore::Annullato),
                        Err(e) => problemi.push(format!("{}: {e}", r.cartella.display())),
                    }
                }
                Ok((v, problemi))
            },
            |s, (v, problemi), f| {
                s.tab.svuota(f, s.campi.firma());
                let byte: u64 = v.iter().map(|x| x.byte).sum();
                f.stato(tf("{0} file scaduti, {1}.", &[&v.len(), &misura(byte as f64)]));
                for x in v {
                    let valori = vec![x.file.display().to_string(), x.giorni.to_string(), misura(x.byte as f64)];
                    s.tab.aggiungi(x, valori, Come::default());
                }
                if !problemi.is_empty() {
                    f.attenzione(&t("Scadenze"), problemi.join("\n"));
                }
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let scelti: Vec<Scaduto> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let domanda = tf("Mandare nel Cestino {0} file?", &[&scelti.len()]);
        f.chiedi::<Scadenze>(&t("Scadenze"), domanda, move |_, f| {
            f.in_fondo::<Scadenze, (usize, Vec<String>)>(
                &t("Scadenze"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(scadenze::esegui(&scelti, Some(ferma), Some(&g)))
                },
                |s, (fatti, errori), f| {
                    s.tab.svuota(f, s.campi.firma());
                    f.stato(tf("{0} file nel Cestino.", &[&fatti]));
                    if !errori.is_empty() {
                        f.attenzione(&t("Scadenze"), errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
                    }
                },
            );
        });
    }

    /// Il giro del giorno delle regole «da sole». I problemi si scrivono nella sezione e in un avviso
    /// del sistema: una finestra di dialogo, a programma nascosto, fermerebbe i giri dei giorni dopo.
    pub fn giro(&mut self, f: &mut Finestra) {
        f.in_fondo::<Scadenze, (usize, Vec<String>)>(
            &t("Scadenze"),
            true,
            |ferma, _| scadenze::giro_automatico(ferma),
            |s, (fatti, righe), f| {
                s.tab.svuota_tenendo_firma();
                f.stato(tf("Scadenze: {0} file nel Cestino.", &[&fatti]));
                s.ultimo_giro = righe.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
                if !righe.is_empty() && !cfg!(test) {
                    organizer_core::notifica::manda(&t("Scadenze"), &s.ultimo_giro);
                }
            },
        );
    }
}

impl Scheda for Scadenze {
    fn titolo(&self) -> &'static str {
        "Scadenze"
    }

    fn sezione(&self) -> &'static str {
        "Scadenze"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn automazione_attiva(&self) -> bool {
        self.regole.iter().any(|r| r.da_sola)
    }

    fn tic(&mut self, f: &mut Finestra) {
        if !self.automazione_attiva() || !vero() {
            return;
        }
        let ora = Instant::now();
        // il primo giro un minuto dopo l'apertura: prima si lascia partire il computer
        let quando = *self.prossimo.get_or_insert(ora + Duration::from_secs(60));
        if ora < quando {
            f.ctx().request_repaint_after(quando - ora);
            return;
        }
        // occupata o con una domanda aperta: si riprova fra poco
        let libera = !f.occupato() && f.dialogo().is_none();
        self.prossimo = Some(ora + if libera { OGNI } else { Duration::from_secs(60) });
        f.ctx().request_repaint_after(Duration::from_secs(60));
        if libera && scadenze::da_fare() {
            self.giro(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "giorni", &t("Nel Cestino dopo giorni"), 50.0);
            self.campi.campo(ui, "est", &t("solo estensioni (vuoto = tutti i file)"), 150.0);
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.casella(ui, "da_sola", &t("ogni giorno da sola"));
            if ui.add(Pulsante::new(t("Aggiungi la regola"), p)).clicked() {
                self.aggiungi(f);
            }
        });
        ui.add_space(6.0);
        let mut via = None;
        if self.regole.is_empty() {
            ui.label(RichText::new(t("Nessuna regola. Esempio: la cartella Download, dopo 90 giorni.")).color(p.muto));
        }
        egui::ScrollArea::vertical().id_salt("regole").max_height(130.0).auto_shrink([false, true]).show(ui, |ui| {
            for (i, r) in self.regole.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.add(Pulsante::new(t("Togli"), p)).clicked() {
                        via = Some(i);
                    }
                    ui.add(egui::Label::new(RichText::new(descrivi(r)).color(p.testo)).truncate());
                });
            }
        });
        if let Some(i) = via {
            self.togli(i, f);
        }
        if !self.ultimo_giro.is_empty() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&self.ultimo_giro).color(p.testo)).wrap());
        }
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &["Guarda cosa è scaduto", "Cestina gli spuntati"], true) {
            Some(0) => self.guarda(f),
            Some(1) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/scadenze.rs"]
mod prove;
