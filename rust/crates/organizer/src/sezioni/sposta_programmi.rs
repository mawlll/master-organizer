// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sposta programmi: porta su un altro disco, senza reinstallarli, i programmi che lo permettono
//! senza rischi, e li rimette dov'erano. Le regole e la copia controllata stanno in
//! `organizer_core::sposta_programmi`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{RichText, Ui};
use organizer_core::aggiorna::coda::{Passo, Stati};
use organizer_core::analisi::misura;
use organizer_core::lingua::segna;
use organizer_core::sposta_programmi::{self as sp, Candidato, Esito, Spostato};
use organizer_core::{ambiente, t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

/// Cosa c'e' su una riga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Voce {
    DaSpostare(Candidato),
    Spostato(Spostato),
}

impl Voce {
    fn cartella(&self) -> &Path {
        match self {
            Voce::DaSpostare(c) => &c.cartella,
            Voce::Spostato(s) => &s.origine,
        }
    }

    fn chiave(&self) -> String {
        self.cartella().display().to_string()
    }

    fn byte(&self) -> u64 {
        match self {
            Voce::DaSpostare(c) => c.byte,
            Voce::Spostato(s) => s.byte,
        }
    }
}

pub struct SpostaProgrammi {
    pub tab: Tabella<Voce>,
    /// i dischi di destinazione possibili e quello scelto
    pub dischi: Vec<String>,
    pub disco: String,
    stati: Stati,
}

impl Default for SpostaProgrammi {
    fn default() -> Self {
        let mut tab = Tabella::new(&["programma", "cartella", "dimensione", "stato"], &[260.0, 420.0, 100.0, 220.0]);
        tab.colonna_passo = 3;
        SpostaProgrammi { tab, dischi: Vec::new(), disco: String::new(), stati: Stati::default() }
    }
}

/// Gli errori di uno spostamento e le copie vecchie rimaste (non andate nel Cestino).
#[derive(Default)]
struct Bilancio {
    fatti: usize,
    errori: Vec<String>,
    rimaste: Vec<PathBuf>,
}

impl SpostaProgrammi {
    pub fn cerca(&mut self, f: &mut Finestra) {
        type Trovati = (Vec<String>, Vec<Candidato>, Vec<Spostato>, Vec<String>);
        f.in_fondo::<SpostaProgrammi, Trovati>(
            &t("Sposta programmi"),
            true,
            |ferma, av| {
                let avvisi = sp::ripara();
                let trovati = sp::cerca(&|| ferma.richiesto(), &|i, n| av.av(i, n));
                Ok((avvisi, trovati, sp::spostati(), sp::dischi()))
            },
            |s, (avvisi, trovati, spostati, dischi), f| {
                if !avvisi.is_empty() {
                    f.attenzione(&t("Sposta programmi"), avvisi.join("\n\n"));
                }
                s.stati.lock().unwrap_or_else(PoisonError::into_inner).clear();
                if !dischi.contains(&s.disco) {
                    s.disco = dischi.first().cloned().unwrap_or_default();
                }
                s.dischi = dischi;
                s.tab.svuota(f, Vec::new());
                let (quanti, gia) = (trovati.len(), spostati.len());
                for v in spostati.into_iter().map(Voce::Spostato).chain(trovati.into_iter().map(Voce::DaSpostare)) {
                    let (nome, stato, tag) = match &v {
                        Voce::DaSpostare(c) => (c.nome.clone(), t("si può spostare"), Tag::Nessuno),
                        Voce::Spostato(x) => {
                            (x.nome.clone(), tf("spostato su {0}", &[&x.destinazione.display()]), Tag::Tieni)
                        }
                    };
                    let valori = vec![nome, v.chiave(), misura(v.byte() as f64), stato];
                    s.tab.aggiungi(v, valori, Come::spenta().tag(tag));
                }
                f.stato(tf("{0} programmi si possono spostare, {1} già spostati.", &[&quanti, &gia]));
            },
        );
    }

    fn spuntati(&self, f: &mut Finestra) -> Vec<Voce> {
        self.tab.scelti(f, &Vec::new()).into_iter().cloned().collect()
    }

    /// «Sposta gli spuntati».
    pub fn sposta(&mut self, f: &mut Finestra) {
        let voci: Vec<Voce> = self.spuntati(f).into_iter().filter(|v| matches!(v, Voce::DaSpostare(_))).collect();
        if voci.is_empty() {
            f.avviso(&t("Sposta programmi"), t("Niente di spuntato."));
            return;
        }
        if self.disco.is_empty() {
            f.avviso(&t("Sposta programmi"), t("Non c'è un altro disco fisso NTFS su cui spostare."));
            return;
        }
        let totale: u64 = voci.iter().map(Voce::byte).sum();
        let domanda = tf(
            "Spostare {0} programmi ({1}) su {2}?\n\nChiudi prima quei programmi. Ogni file viene copiato e ricontrollato; al vecchio posto resta un collegamento e l'originale va nel Cestino. Prova il programma prima di svuotare il Cestino.",
            &[&voci.len(), &misura(totale as f64), &self.disco],
        );
        let disco = PathBuf::from(&self.disco);
        f.chiedi::<SpostaProgrammi>(&t("Sposta programmi"), domanda, move |s, f| s.lavora(f, voci, disco));
    }

    /// «Rimetti dov'era».
    pub fn rimetti(&mut self, f: &mut Finestra) {
        let voci: Vec<Voce> = self.spuntati(f).into_iter().filter(|v| matches!(v, Voce::Spostato(_))).collect();
        if voci.is_empty() {
            f.avviso(&t("Sposta programmi"), t("Spunta un programma già spostato."));
            return;
        }
        let domanda = tf("Rimettere {0} programmi nella cartella di prima?\n\nChiudi prima quei programmi.", &[&voci.len()]);
        f.chiedi::<SpostaProgrammi>(&t("Sposta programmi"), domanda, move |s, f| s.lavora(f, voci, PathBuf::new()));
    }

    fn lavora(&mut self, f: &mut Finestra, voci: Vec<Voce>, disco: PathBuf) {
        let stati = self.stati.clone();
        {
            let mut s = stati.lock().unwrap_or_else(PoisonError::into_inner);
            s.clear();
            for v in &voci {
                s.insert(v.chiave(), Passo::InCoda);
            }
        }
        let ctx = f.ctx().clone();
        let bilancio: Arc<Mutex<Bilancio>> = Arc::default();
        let b = bilancio.clone();
        f.in_fondo::<SpostaProgrammi, ()>(
            &t("Sposta programmi"),
            true,
            move |ferma, av| {
                let metti = |chiave: &str, p: Passo| {
                    stati.lock().unwrap_or_else(PoisonError::into_inner).insert(chiave.to_string(), p);
                    ctx.request_repaint();
                };
                for (i, v) in voci.iter().enumerate() {
                    let chiave = v.chiave();
                    if ferma.richiesto() {
                        metti(&chiave, Passo::Fermato);
                        continue;
                    }
                    av.av(i, voci.len());
                    metti(&chiave, Passo::Aggiorno(None));
                    let byte = v.byte().max(1);
                    let avanza = |fatti: u64| {
                        let parte = (fatti.saturating_mul(100) / byte).min(99);
                        metti(&chiave, Passo::Aggiorno(Some(parte as u8)));
                    };
                    let fermato = || ferma.richiesto();
                    let esito: Result<Esito, String> = match v {
                        Voce::DaSpostare(c) => sp::sposta(c, &disco, &fermato, &avanza),
                        Voce::Spostato(s) => sp::rimetti(s, &fermato, &avanza),
                    };
                    let mut b = b.lock().unwrap_or_else(PoisonError::into_inner);
                    match esito {
                        Ok(e) => {
                            b.fatti += 1;
                            if !e.cestinato {
                                b.rimaste.push(e.resto);
                            }
                            metti(&chiave, Passo::Fatto);
                        }
                        Err(e) => {
                            b.errori.push(format!("{}: {e}", v.cartella().display()));
                            metti(&chiave, if ferma.richiesto() { Passo::Fermato } else { Passo::Fallito(1) });
                        }
                    }
                }
                Ok(())
            },
            move |s, (), f| {
                let b = std::mem::take(&mut *bilancio.lock().unwrap_or_else(PoisonError::into_inner));
                let mut avvisi = b.errori;
                for r in &b.rimaste {
                    avvisi.push(tf(
                        "La copia vecchia non è andata nel Cestino ed è rimasta in {0}: cancellala tu quando hai provato il programma.",
                        &[&r.display()],
                    ));
                }
                if !avvisi.is_empty() {
                    f.attenzione(&t("Sposta programmi"), avvisi.join("\n\n"));
                }
                let fatto = tf("Spostati {0} programmi.", &[&b.fatti]);
                f.stato(fatto);
                s.cerca(f);
            },
        );
    }
}

impl Scheda for SpostaProgrammi {
    fn titolo(&self) -> &'static str {
        "Sposta programmi"
    }

    fn sezione(&self) -> &'static str {
        "SpostaProgrammi"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let windows = ambiente::windows();
        let nota = if windows {
            t("Solo programmi installati per il tuo utente, senza servizi né driver. Esclusi antivirus, VPN, anti-cheat, sincronizzazione cloud e componenti di Windows. Dopo un aggiornamento un programma può tornare sul disco di prima.")
        } else {
            t("Spostare i programmi funziona solo su Windows.")
        };
        ui.add(egui::Label::new(RichText::new(nota).color(p.tenue)).wrap());
        ui.horizontal(|ui| {
            let etichetta = ui.label(t("Sposta su"));
            egui::ComboBox::from_id_salt("disco_programmi")
                .selected_text(self.disco.clone())
                .show_ui(ui, |ui| {
                    for d in &self.dischi {
                        ui.selectable_value(&mut self.disco, d.clone(), d.as_str());
                    }
                })
                .response
                .labelled_by(etichetta.id);
        });
        ui.add_space(6.0);
        let voci = [segna("Avvia ricerca"), segna("Sposta gli spuntati"), segna("Rimetti dov'era")];
        match Tabella::<()>::pulsanti(ui, p, &voci, windows && !f.occupato()) {
            Some(0) => self.cerca(f),
            Some(1) => self.sposta(f),
            Some(2) => self.rimetti(f),
            _ => {}
        }
        {
            let stati = self.stati.lock().unwrap_or_else(PoisonError::into_inner);
            self.tab.segna(|v| (None, stati.get(&v.chiave()).copied()));
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/sposta_programmi.rs"]
mod prove;
