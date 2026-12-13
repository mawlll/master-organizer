// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Trasloco PC: salva in un file l'elenco dei programmi installati e, sul computer nuovo, li
//! reinstalla con un clic dal gestore di pacchetti del sistema.

use std::collections::HashSet;

use egui::{RichText, Ui};
use organizer_core::aggiorna::installati;
use organizer_core::trasloco::{self, Elenco};
use organizer_core::{Errore, Esito, pacchetti_linux as pl, t, tf};

use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag, apri_file, salva_file};

pub struct Trasloco {
    pub tab: Tabella<String>,
    /// il gestore che ha fatto l'elenco aperto
    pub gestore: String,
    /// l'elenco a video e' quello letto da questo computer, non quello di un file
    pub di_qui: bool,
}

impl Default for Trasloco {
    fn default() -> Self {
        Trasloco {
            tab: Tabella::new(&["programma", "id", "versione di allora", "qui"], &[320.0, 320.0, 150.0, 160.0]),
            gestore: String::new(),
            di_qui: false,
        }
    }
}

/// I programmi installati adesso, col gestore di questo computer.
fn installati_ora() -> Esito<(String, Vec<installati::Installato>)> {
    let g = trasloco::gestore();
    if g.is_empty() {
        return Err(Errore::valore(t("Nessun gestore di pacchetti su questo computer (winget, apt, dnf, zypper, pacman o Homebrew).")));
    }
    let v = installati::installati(&g)?;
    Ok((g, v))
}

impl Trasloco {
    /// «Avvia ricerca»: i programmi di questo computer, spuntati quelli che si possono salvare.
    pub fn cerca(&mut self, f: &mut Finestra) {
        f.in_fondo::<Trasloco, (Elenco, Vec<String>)>(
            &t("Lettura dei programmi"),
            false,
            |_, _| installati_ora().map(|(g, v)| trasloco::prepara(&g, &v)),
            |s, (elenco, fuori), f| {
                s.gestore.clone_from(&elenco.gestore);
                s.di_qui = true;
                s.tab.svuota(f, Vec::new());
                let quanti = elenco.programmi.len() + fuori.len();
                for p in elenco.programmi {
                    let valori = vec![p.nome, p.id.clone(), p.versione, t("già installato")];
                    s.tab.aggiungi(p.id, valori, Come::default());
                }
                for nome in fuori {
                    let valori = vec![nome, String::new(), String::new(), t("da rimettere a mano")];
                    s.tab.aggiungi(String::new(), valori, Come::spenta().bloccato(true).tag(Tag::Spento));
                }
                f.stato(tf("{0} programmi installati.", &[&quanti]));
            },
        );
    }

    pub fn salva(&mut self, f: &mut Finestra) {
        // dopo «Avvia ricerca» si salvano solo gli spuntati
        let scelti: Option<HashSet<String>> =
            self.di_qui.then(|| self.tab.scelti(f, &Vec::new()).into_iter().cloned().collect());
        f.in_fondo::<Trasloco, (Elenco, Vec<String>)>(
            &t("Lettura dei programmi"),
            false,
            move |_, _| {
                let (g, v) = installati_ora()?;
                let (mut elenco, fuori) = trasloco::prepara(&g, &v);
                if let Some(scelti) = &scelti {
                    elenco.programmi.retain(|p| scelti.contains(&p.id));
                }
                Ok((elenco, fuori))
            },
            |_, (elenco, fuori), f| {
                if elenco.programmi.is_empty() {
                    f.avviso(&t("Trasloco PC"), t("Nessun programma da salvare."));
                    return;
                }
                let Some(file) = salva_file("programmi.organizer.json", &t("Elenco dei programmi"), "json") else { return };
                match trasloco::salva(&elenco, &file) {
                    Ok(()) => {
                        f.stato(tf("{0} programmi salvati in {1}", &[&elenco.programmi.len(), &file.display()]));
                        if !fuori.is_empty() {
                            let mut testo = tf("Questi {0} programmi non si possono reinstallare da soli: rimettili a mano.", &[&fuori.len()]);
                            testo.push_str("\n\n");
                            testo.push_str(&fuori.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
                            if fuori.len() > 25 {
                                testo.push_str("\n...");
                            }
                            f.avviso(&t("Trasloco PC"), testo);
                        }
                    }
                    Err(e) => f.mostra_errore(&t("Trasloco PC"), e),
                }
            },
        );
    }

    pub fn apri(&mut self, f: &mut Finestra) {
        let Some(file) = apri_file(&t("Elenco dei programmi"), &["json"]) else { return };
        f.in_fondo::<Trasloco, (Elenco, usize, HashSet<String>)>(
            &t("Lettura dei programmi"),
            false,
            move |_, _| {
                let (e, scartati) = trasloco::leggi(&file)?;
                let (_, v) = installati_ora()?;
                Ok((e, scartati, v.into_iter().map(|i| i.id.to_lowercase()).collect()))
            },
            |s, (e, scartati, qui), f| {
                s.gestore.clone_from(&e.gestore);
                s.di_qui = false;
                s.tab.svuota(f, Vec::new());
                let mut mancano = 0;
                for p in e.programmi {
                    let presente = qui.contains(&p.id.to_lowercase());
                    let (stato, come) = if presente {
                        (t("già installato"), Come::spenta().bloccato(true).tag(Tag::Spento))
                    } else {
                        mancano += 1;
                        (t("da installare"), Come::default())
                    };
                    let valori = vec![p.nome, p.id.clone(), p.versione, stato];
                    s.tab.aggiungi(p.id, valori, come);
                }
                f.stato(tf("{0} programmi da installare.", &[&mancano]));
                if scartati > 0 {
                    f.attenzione(&t("Trasloco PC"), tf("{0} voci dell'elenco non sono valide: saltate.", &[&scartati]));
                }
            },
        );
    }

    pub fn installa(&mut self, f: &mut Finestra) {
        if self.di_qui {
            f.avviso(&t("Trasloco PC"), t("Questi programmi sono già su questo computer: salva l'elenco e aprilo sul computer nuovo."));
            return;
        }
        let ids: Vec<String> = self.tab.scelti(f, &Vec::new()).into_iter().cloned().collect();
        if ids.is_empty() {
            return;
        }
        let comandi = match trasloco::comandi(&self.gestore, &ids) {
            Ok(c) => c,
            Err(e) => return f.mostra_errore(&t("Trasloco PC"), e),
        };
        if comandi.iter().any(|c| c.first().is_some_and(|x| x == "pkexec")) && pl::manca_pkexec() {
            f.attenzione(&t("Trasloco PC"), t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."));
            return;
        }
        let domanda = tf(
            "Installare {0} programmi con {1}?\nSi scaricano le versioni di oggi; alcuni chiedono il permesso.",
            &[&ids.len(), &self.gestore],
        );
        f.chiedi::<Trasloco>(&t("Trasloco PC"), domanda, move |_, f| {
            f.in_fondo::<Trasloco, (usize, Vec<String>)>(
                &t("Installazione dei programmi"),
                true,
                move |ferma, av| {
                    let (mut fatti, mut errori) = (0, Vec::new());
                    let quanti = comandi.len();
                    for (i, c) in comandi.iter().enumerate() {
                        if ferma.richiesto() {
                            break;
                        }
                        av.av(i, quanti);
                        let (codice, coda) = super::programmi::esegui(c);
                        if codice == 0 {
                            // un comando per programma (winget), oppure uno per tutti
                            fatti += if quanti == ids.len() { 1 } else { ids.len() };
                        } else if let Some(no) = trasloco::non_riusciti(&coda) {
                            fatti += ids.len().saturating_sub(no.len());
                            errori.extend(no);
                        } else {
                            let chi = if quanti == ids.len() { ids.get(i).cloned().unwrap_or_default() } else { String::new() };
                            let ultima = coda.lines().rev().find(|r| !r.trim().is_empty()).unwrap_or("").trim().to_string();
                            errori.push(format!("{chi} ({codice}) {ultima}").trim().to_string());
                        }
                    }
                    Ok((fatti, errori))
                },
                |s, (fatti, errori), f| {
                    s.tab.svuota(f, Vec::new());
                    f.stato(tf("{0} programmi installati.", &[&fatti]));
                    if !errori.is_empty() {
                        let primi = errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
                        f.attenzione(&t("Trasloco PC"), tf("Non riusciti:\n{0}", &[&primi]));
                    }
                },
            );
        });
    }
}

impl Scheda for Trasloco {
    fn titolo(&self) -> &'static str {
        "Trasloco PC"
    }

    fn sezione(&self) -> &'static str {
        "Trasloco"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("1. Sul computer vecchio salva l'elenco e copialo su una chiavetta. 2. Su quello nuovo aprilo e installa gli spuntati. L'elenco contiene solo i nomi dei programmi, non i loro dati.")).color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let voci = ["Avvia ricerca", "Salva l'elenco dei programmi...", "Apri un elenco...", "Installa gli spuntati"];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.cerca(f),
            Some(1) => self.salva(f),
            Some(2) => self.apri(f),
            Some(3) => self.installa(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/trasloco.rs"]
mod prove;
