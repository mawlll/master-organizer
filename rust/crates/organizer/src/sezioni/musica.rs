// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Libreria musicale: i brani a cui manca qualcosa (artista, album, titolo, traccia, anno,
//! copertina), come completarli, e l'ordine in cartelle Artista/Album.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::media::{self, Spostamento};
use organizer_core::musica::{self, Brano};
use organizer_core::tag::{self, Modifica};
use organizer_core::{nuvola, raccolte, t, tf};

use super::con_cloud;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Musica {
    pub campi: Campi,
    pub tab: Tabella<Option<Modifica>>,
}

impl Default for Musica {
    fn default() -> Self {
        Musica {
            campi: Campi::nuovi().con_testo("cartella", "").con_spunta("rete", true),
            tab: Tabella::new(&["brano", "cosa manca", "si completa con"], &[430.0, 230.0, 400.0]),
        }
    }
}

/// «Artista: Mina; Titolo: Città vuota; Copertina».
pub fn descrivi(m: &Modifica) -> String {
    let mut v: Vec<String> =
        m.cambi.iter().map(|(k, x)| format!("{}: {}", tag::etichetta(k), x.as_deref().unwrap_or(""))).collect();
    if m.copertina.is_some() {
        v.push(t("Copertina"));
    }
    v.join("; ")
}

impl Musica {
    pub fn controlla(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let rete = self.campi.spunta("rete");
        let base = c.clone();
        f.in_fondo::<Musica, (usize, Vec<Brano>, Vec<String>, usize)>(
            &t("Libreria musicale"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let (quanti, v, problemi) = musica::controlla(&c, rete, ferma, Some(&g))?;
                Ok((quanti, v, problemi, nuvola::saltati()))
            },
            move |s, (quanti, v, problemi, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                f.stato(con_cloud(tf("{0} brani, {1} incompleti.", &[&quanti, &v.len()]), cloud));
                for b in v {
                    let nome = b.file.strip_prefix(&base).unwrap_or(&b.file).display().to_string();
                    let (cosa, come) = match &b.proposta {
                        Some(m) => (descrivi(m), Come::default()),
                        None => (t("non si è trovato niente: usa la sezione Tag"), Come::spenta().bloccato(true).tag(Tag::Spento)),
                    };
                    s.tab.aggiungi(b.proposta, vec![nome, b.manca.join(", "), cosa], come);
                }
                if !problemi.is_empty() {
                    f.attenzione(&t("Libreria musicale"), tf("Ricerca in rete non riuscita: {0}", &[&problemi.join("; ")]));
                }
            },
        );
    }

    pub fn completa(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        let piano: Vec<Modifica> = self.tab.scelti(f, &firma).into_iter().flatten().cloned().collect();
        if piano.is_empty() {
            return;
        }
        let domanda = tf("Scrivere i dati mancanti in {0} brani?\nSi riempiono solo i campi vuoti; si annulla dal Registro.", &[&piano.len()]);
        f.chiedi::<Musica>(&t("Libreria musicale"), domanda, move |_, f| {
            f.in_fondo::<Musica, (usize, Vec<String>, Option<PathBuf>)>(
                &t("Libreria musicale"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    tag::applica(&piano, Some(ferma), Some(&g))
                },
                |s, (fatti, errori, _), f| {
                    s.tab.svuota(f, s.campi.firma());
                    f.stato(tf("{0} brani completati.", &[&fatti]));
                    if !errori.is_empty() {
                        f.attenzione(&t("Libreria musicale"), errori.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
                    }
                },
            );
        });
    }

    pub fn ordina(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        f.in_fondo::<Musica, Vec<Spostamento>>(
            &t("Libreria musicale"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                Ok(raccolte::piano_riordino(&c, "musica", None, Some(ferma), Some(&g)))
            },
            |s, piano, f| {
                let da_fare: Vec<&Spostamento> = piano.iter().filter(|x| x.nota.is_empty() && x.da != x.a).collect();
                let saltati = piano.iter().filter(|x| !x.nota.is_empty()).count();
                if da_fare.is_empty() {
                    f.avviso(&t("Libreria musicale"), tf("Niente da spostare ({0} saltati).", &[&saltati]));
                    return;
                }
                let base = PathBuf::from(s.campi.testo("cartella").trim().trim_matches('"'));
                let breve = |p: &Path| p.strip_prefix(&base).unwrap_or(p).display().to_string();
                let esempi: Vec<String> = da_fare.iter().take(8).map(|x| breve(&x.a)).collect();
                let mut domanda = tf("Spostare {0} brani nelle cartelle Artista/Album?", &[&da_fare.len()]);
                domanda.push_str(&format!("\n\n{}", esempi.join("\n")));
                if da_fare.len() > esempi.len() {
                    domanda.push_str("\n...");
                }
                if saltati > 0 {
                    domanda.push_str("\n\n");
                    domanda.push_str(&tf("{0} restano dove sono (dati mancanti o posto già occupato).", &[&saltati]));
                }
                domanda.push_str("\n\n");
                domanda.push_str(&t("Si annulla dal Registro."));
                f.chiedi::<Musica>(&t("Libreria musicale"), domanda, move |_, f| {
                    f.in_fondo::<Musica, usize>(
                        &t("Libreria musicale"),
                        true,
                        move |ferma, av| {
                            let g = av.come_fn();
                            media::esegui_riordino(&piano, Some(ferma), Some(&g))
                        },
                        |s, fatti, f| {
                            s.tab.svuota(f, s.campi.firma());
                            f.stato(tf("Spostati {0} file.", &[&fatti]));
                        },
                    );
                });
            },
        );
    }
}

impl Scheda for Musica {
    fn titolo(&self) -> &'static str {
        "Libreria musicale"
    }

    fn sezione(&self) -> &'static str {
        "Musica"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        self.campi.casella(ui, "rete", &t("cerca anno e copertina in rete (MusicBrainz e Cover Art Archive)"));
        ui.label(RichText::new(t("La ricerca manda solo artista e album. Si riempiono solo i campi vuoti, mai quelli già scritti.")).color(p.muto));
        ui.add_space(6.0);
        let voci = ["Riordina per artista e album...", "Controlla i brani", "Completa gli spuntati"];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.ordina(f),
            Some(1) => self.controlla(f),
            Some(2) => self.completa(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/musica.rs"]
mod prove;
