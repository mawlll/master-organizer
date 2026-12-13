// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Duplicati (`SchedaDuplicati`): contenuto identico, nome simile, cartelle uguali, ebook con
//! lo stesso titolo, doppioni fra due cartelle, foto simili. In verde il file da tenere; gli
//! spuntati vanno al Cestino.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::duplicati::{self, Compressa, Criterio, Gruppo, Modo};
use organizer_core::{ebook, foto, nuvola, t, tf};

use super::con_cloud;
use crate::campi::{Campi, lista_est};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub const MODI: [&str; 6] = [
    "contenuto identico (sicuro)",
    "nome simile: x (1), x_compressed",
    "cartelle uguali fra due percorsi",
    "ebook: stesso titolo, formati diversi",
    "doppioni della seconda cartella già nella prima",
    "foto simili (stessa foto, risoluzione diversa)",
];
pub const CRITERI: [&str; 5] =
    ["il più vecchio", "il più recente", "percorso più corto", "il più piccolo", "il più grande"];
/// solo per «nome simile»: chi resta fra originale e versione compressa
pub const COMPRESSA: [&str; 2] = ["l'originale", "la versione compressa"];

/// Lato delle miniature e quante se ne affiancano, come in Python.
const LATO: u32 = 300;
const MASSIMO_FOTO: usize = 6;

/// Una foto del gruppo da guardare: pixel RGBA (o None = non si legge) e la didascalia.
pub struct Foto {
    pub pixel: Option<(u32, u32, Vec<u8>)>,
    pub testo: String,
    trama: Option<egui::TextureHandle>,
}

/// La finestra delle foto affiancate.
pub struct Affiancate {
    pub titolo: String,
    pub foto: Vec<Foto>,
    pub altre: usize,
    pub aperta: bool,
}

pub struct Duplicati {
    pub campi: Campi,
    /// (gruppo, file)
    pub tab: Tabella<(usize, PathBuf)>,
    pub gruppi: Vec<Gruppo>,
    pub affiancate: Option<Affiancate>,
}

impl Default for Duplicati {
    fn default() -> Self {
        let preferiti = ebook::PREFERITI.join(", ");
        Duplicati {
            campi: Campi::nuovi()
                .con_scelta("modo", &MODI)
                .con_scelta("criterio", &CRITERI)
                .con_scelta("compressa", &COMPRESSA)
                .con_testo("cartella", "")
                .con_testo("cartella2", "")
                .con_spunta("sotto", true)
                .con_testo("est", "")
                .con_testo("formati", &preferiti)
                .con_spunta("fra_cartelle", false)
                .con_spunta("a_fondo", false)
                .con_testo("soglia", &foto::SOGLIA.to_string()),
            tab: Tabella::new(&["gruppo", "file", "dimensione", "nota"], &[120.0, 560.0, 90.0, 140.0]),
            gruppi: Vec::new(),
            affiancate: None,
        }
    }
}

fn criterio(i: usize) -> Criterio {
    [Criterio::PiuVecchio, Criterio::PiuRecente, Criterio::PercorsoCorto, Criterio::PiuPiccolo, Criterio::PiuGrande]
        .get(i)
        .copied()
        .unwrap_or(Criterio::PiuVecchio)
}

fn suffisso(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

impl Duplicati {
    pub fn cerca(&mut self, f: &mut Finestra) {
        let modo = self.campi.indice("modo");
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let c2 = if modo == 2 || modo == 4 {
            match self.campi.cartella_valida("cartella2", f, "seconda cartella") {
                Some(c2) => Some(c2),
                None => return,
            }
        } else {
            None
        };
        let formati = lista_est(&self.campi.testo("formati"));
        if modo == 3 && formati.is_empty() {
            f.attenzione("Master Organizer", t("Indica almeno un formato."));
            return;
        }
        let (fra, a_fondo) = (self.campi.spunta("fra_cartelle"), self.campi.spunta("a_fondo"));
        let testo_soglia = self.campi.testo("soglia");
        let soglia = if testo_soglia.is_empty() {
            foto::SOGLIA
        } else {
            match testo_soglia.parse::<i64>() {
                Ok(n) => n.clamp(0, i64::from(u32::MAX)) as u32,
                Err(_) => {
                    f.attenzione("Master Organizer", t("La somiglianza è un numero da 0 a 12."));
                    return;
                }
            }
        };
        let crit = criterio(self.campi.indice("criterio"));
        let (sotto, est) = (self.campi.spunta("sotto"), lista_est(&self.campi.testo("est")));
        let comp = if self.campi.indice("compressa") == 1 { Compressa::Compressa } else { Compressa::Originale };
        f.in_fondo::<Duplicati, (Vec<Gruppo>, usize)>(
            &t("Ricerca duplicati"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let mb = |fatto: usize, totale: usize, unita: &str| av.con_unita(fatto, totale, unita);
                let altra = c2.clone().unwrap_or_default();
                let gruppi = match modo {
                    0 => Ok(duplicati::per_contenuto(&c, sotto, &est, crit, Some(ferma), Some(&mb))),
                    1 => Ok(duplicati::per_nome(&c, sotto, &est, crit, Some(ferma), Some(&g), comp)),
                    3 => ebook::per_titolo(&c, sotto, &formati, !fra, a_fondo, Some(ferma), Some(&g)),
                    4 => duplicati::fra_cartelle(&c, &altra, sotto, &est, Some(ferma), Some(&mb)),
                    5 => Ok(foto::simili(&c, sotto, &est, soglia, Some(ferma), Some(&g))),
                    _ => duplicati::cartelle_doppie(&c, &altra, true, Some(ferma), Some(&g)),
                }?;
                // i file solo cloud non si leggono: restano fuori dai gruppi, contati
                Ok((gruppi, nuvola::saltati()))
            },
            |s, (gruppi, cloud), f| {
                s.gruppi = gruppi;
                s.tab.svuota(f, s.campi.firma());
                s.mostra();
                let peso: u64 = s
                    .gruppi
                    .iter()
                    .flat_map(|g| g.da_togliere().into_iter().map(|p| g.dimensioni.get(&p).copied().unwrap_or(0)))
                    .sum();
                let doppioni: usize = s.gruppi.iter().map(|g| g.da_togliere().len()).sum();
                f.stato(con_cloud(
                    tf("{0} gruppi, {1} doppioni, {2} da liberare.", &[&s.gruppi.len(), &doppioni, &misura(peso as f64)]),
                    cloud,
                ));
            },
        );
    }

    /// Riempie l'elenco dai gruppi (la firma resta quella della ricerca).
    pub fn mostra(&mut self) {
        self.tab.svuota_tenendo_firma();
        for (gi, g) in self.gruppi.iter().enumerate() {
            let n = gi + 1;
            let mut elementi: Vec<&PathBuf> = g.elementi.iter().collect();
            elementi.sort_by_key(|p| **p != g.tieni);
            for p in elementi {
                let tieni = *p == g.tieni;
                // stesso nome, contenuto diverso
                let diverso = !tieni && g.diversi.contains(p);
                let nota_sua = g.note.get(p).cloned().unwrap_or_default();
                let nota = if g.modo == Modo::Foto {
                    if tieni { t("da tenere, ") + &nota_sua } else { nota_sua }
                } else if tieni {
                    t("da tenere")
                } else if diverso {
                    if g.modo == Modo::Ebook { t("stesso formato: non toccato") } else { t("contenuto diverso") }
                } else {
                    nota_sua
                };
                let tag = if tieni {
                    Tag::Tieni
                } else if diverso {
                    Tag::Problema
                } else {
                    Tag::Nessuno
                };
                let come = Come::default().attivo(!tieni && !diverso).fascia(n % 2 == 0).tag(tag).bloccato(tieni);
                let peso = misura(g.dimensioni.get(p).copied().unwrap_or(0) as f64);
                self.tab.aggiungi((gi, p.clone()), vec![n.to_string(), p.display().to_string(), peso, nota], come);
            }
        }
    }

    pub fn tieni_questo(&mut self, f: &mut Finestra) {
        let sel = self.tab.selezionate();
        let [i] = sel.as_slice() else {
            f.avviso("Master Organizer", t("Seleziona una riga sola: il file da tenere del suo gruppo."));
            return;
        };
        let Some((gi, p)) = self.tab.righe.get(*i).map(|r| r.ogg.clone()) else { return };
        let Some(g) = self.gruppi.get_mut(gi) else { return };
        if g.modo == Modo::Confronto {
            f.avviso(&t("Duplicati"), t("In questo modo si tiene sempre il file della prima cartella."));
            return;
        }
        if g.diversi.contains(&p) {
            f.avviso(&t("Duplicati"), t("Questo file non è una copia identica: non può essere quello da tenere."));
            return;
        }
        if g.modo == Modo::Ebook && g.note.contains_key(&p) {
            f.avviso(&t("Duplicati"), t("Questo file è rotto: non può essere quello da tenere."));
            return;
        }
        if g.modo == Modo::Ebook {
            // lo stesso formato del nuovo tenuto non si tocca
            let suo = suffisso(&p);
            g.diversi = g.elementi.iter().filter(|q| **q != p && suffisso(q) == suo).cloned().collect();
        }
        g.tieni = p;
        self.mostra();
    }

    /// Le foto del gruppo selezionato, affiancate, con risoluzione e peso.
    pub fn vedi_foto(&mut self, f: &mut Finestra) {
        let sel = self.tab.selezionate();
        let gruppo = match sel.as_slice() {
            [i] => self.tab.righe.get(*i).map(|r| r.ogg.0),
            _ => None,
        };
        let Some(g) = gruppo.and_then(|gi| self.gruppi.get(gi)) else {
            f.avviso("Master Organizer", t("Seleziona una riga del gruppo da guardare."));
            return;
        };
        if g.modo != Modo::Foto {
            f.avviso("Master Organizer", t("Serve solo per le foto simili."));
            return;
        }
        let titolo = tf("Foto simili: gruppo {0}", &[&g.chiave]);
        let altre = g.elementi.len().saturating_sub(MASSIMO_FOTO);
        let voci: Vec<(PathBuf, String)> = g
            .elementi
            .iter()
            .take(MASSIMO_FOTO)
            .map(|p| {
                let nome = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let testa = if *p == g.tieni { t("DA TENERE\n") } else { String::new() };
                let nota = g.note.get(p).cloned().unwrap_or_default();
                let peso = misura(g.dimensioni.get(p).copied().unwrap_or(0) as f64);
                (p.clone(), format!("{testa}{nota}  {peso}\n{nome}"))
            })
            .collect();
        f.in_fondo::<Duplicati, Vec<Foto>>(
            &t("Vedi le foto del gruppo"),
            false,
            move |_, _| {
                Ok(voci
                    .into_iter()
                    .map(|(p, testo)| Foto { pixel: foto::miniatura(&p, LATO).ok(), testo, trama: None })
                    .collect())
            },
            move |s, foto, _| {
                s.affiancate = Some(Affiancate { titolo, foto, altre, aperta: true });
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        self.togli_doppioni(f, false);
    }

    /// «Elimina per sempre gli spuntati»: gli stessi doppioni, cancellati e non nel Cestino.
    pub fn elimina(&mut self, f: &mut Finestra) {
        self.togli_doppioni(f, true);
    }

    fn togli_doppioni(&mut self, f: &mut Finestra, per_sempre: bool) {
        let firma = self.campi.firma();
        let scelti: Vec<(usize, PathBuf)> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let tenuti: HashSet<&PathBuf> =
            scelti.iter().filter_map(|(gi, _)| self.gruppi.get(*gi)).map(|g| &g.tieni).collect();
        let da_togliere: HashSet<PathBuf> =
            scelti.iter().map(|(_, p)| p).filter(|p| !tenuti.contains(p)).cloned().collect();
        // un gruppo per volta, solo gli spuntati: togli() non tocca mai g.tieni
        let esclusi: HashSet<PathBuf> =
            self.gruppi.iter().flat_map(Gruppo::da_togliere).filter(|p| !da_togliere.contains(p)).collect();
        let gruppi = self.gruppi.clone();
        let domanda = if per_sempre {
            tf(
                "Eliminare PER SEMPRE {0} doppioni?\nPer ogni gruppo resta il file in verde. Gli altri non vanno nel Cestino e non si possono recuperare.",
                &[&da_togliere.len()],
            )
        } else {
            tf("Mandare al Cestino {0} doppioni?\nPer ogni gruppo resta il file in verde.", &[&da_togliere.len()])
        };
        f.chiedi::<Duplicati>(&t("Duplicati"), domanda, move |_, f| {
            f.in_fondo::<Duplicati, (usize, Vec<String>)>(
                &t(if per_sempre { "Elimina per sempre" } else { "Cestino" }),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(duplicati::togli_con(&gruppi, &esclusi, Some(ferma), Some(&g), per_sempre))
                },
                move |s, (n, err), f| {
                    let mut stato =
                        if per_sempre { tf("Eliminati per sempre: {0}.", &[&n]) } else { tf("Al Cestino: {0}.", &[&n]) };
                    if !err.is_empty() {
                        stato.push_str(&tf(" Errori: {0}", &[&err.len()]));
                    }
                    f.stato(stato);
                    if !err.is_empty() {
                        let primi: Vec<&str> = err.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Duplicati"), primi.join("\n"));
                    }
                    s.cerca(f);
                },
            );
        });
        if per_sempre {
            f.segna_irreversibile();
        }
    }

    fn disegna_affiancate(&mut self, ui: &mut Ui, f: &Finestra) {
        let Some(a) = &mut self.affiancate else { return };
        let p = f.palette();
        let ctx = ui.ctx().clone();
        let mut aperta = a.aperta;
        egui::Window::new(&a.titolo).open(&mut aperta).collapsible(false).show(&ctx, |ui| {
            ui.horizontal_top(|ui| {
                for (i, foto) in a.foto.iter_mut().enumerate() {
                    ui.vertical(|ui| {
                        ui.set_width(LATO as f32);
                        match &foto.pixel {
                            Some((w, h, px)) => {
                                let trama = foto.trama.get_or_insert_with(|| {
                                    let img = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], px);
                                    ctx.load_texture(format!("foto_affiancata_{i}"), img, Default::default())
                                });
                                ui.image((trama.id(), egui::vec2(*w as f32, *h as f32)));
                            }
                            None => {
                                ui.label(RichText::new(t("non si legge")).color(p.errore));
                            }
                        }
                        ui.label(&foto.testo);
                    });
                }
            });
            if a.altre > 0 {
                ui.label(tf("... e altre {0} foto", &[&a.altre]));
            }
        });
        a.aperta = aperta;
        if !aperta {
            self.affiancate = None;
        }
    }
}

impl Scheda for Duplicati {
    fn titolo(&self) -> &'static str {
        "Duplicati"
    }

    fn sezione(&self) -> &'static str {
        "Duplicati"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Modo"));
            self.campi.tendina(ui, "modo", "", 300.0);
            self.campi.tendina(ui, "criterio", &t("tieni"), 150.0);
            self.campi.tendina(ui, "compressa", &t("con x_compressed tieni"), 180.0);
        });
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        self.campi.cartella(ui, p, "cartella2", &t("Seconda cartella"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("File"));
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            self.campi.campo(ui, "est", &t("solo estensioni"), 140.0);
            ui.label(
                RichText::new(t("Gli spuntati vanno al Cestino (o si eliminano per sempre), in verde il file da tenere"))
                    .color(p.muto),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Ebook"));
            self.campi.campo(ui, "formati", &t("formati, il preferito per primo"), 220.0);
            self.campi.casella(ui, "fra_cartelle", &t("anche fra cartelle diverse"));
            self.campi.casella(ui, "a_fondo", &t("controllo a fondo (lento)"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Foto"));
            self.campi.campo(ui, "soglia", &t("somiglianza 0-12 (più alto = più larga)"), 35.0);
            ui.label(RichText::new(t("Guarda le foto affiancate prima di cestinare")).color(p.muto));
        });
        ui.add_space(6.0);
        let voci = [
            "Avvia ricerca",
            "Tieni il selezionato",
            "Vedi le foto del gruppo",
            "Cestina gli spuntati",
            "Elimina per sempre gli spuntati",
        ];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.cerca(f),
            Some(1) => self.tieni_questo(f),
            Some(2) => self.vedi_foto(f),
            Some(3) => self.esegui(f),
            Some(4) => self.elimina(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
        self.disegna_affiancate(ui, f);
    }
}

#[cfg(test)]
#[path = "prove/duplicati.rs"]
mod prove;
