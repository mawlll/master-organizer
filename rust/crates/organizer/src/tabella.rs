// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'elenco dell'anteprima (la `Treeview` di `Scheda.tabella` di Python): una riga per elemento,
//! la spunta in prima colonna, colori per «problema», «tieni», «spento» e fasce alterne per i
//! gruppi. Sotto: conteggio, «Togli spunte», «Spunta tutto», «Esporta CSV».
//!
//! Regole come in Python: si esegue solo quello che e' spuntato; una riga «bloccata» non si
//! spunta mai; se le opzioni cambiano dopo l'anteprima, `scelti` non da' niente e chiede di
//! rifarla. Doppio clic o spazio invertono la spunta delle righe scelte.

use std::collections::BTreeSet;
use std::path::PathBuf;

use egui::{Color32, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use organizer_core::aggiorna::{coda::Passo, urgenza::Urgenza};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use crate::pulsanti::{Pulsante, stile_in_barra};
use crate::scheda::{Finestra, Firma};
use crate::tema::Palette;

pub const SI: &str = "\u{2611}";
pub const NO: &str = "\u{2610}";
/// colonne allineate a destra
pub const NUMERICHE: [&str; 4] = ["dimensione", "peso", "quanti", "traccia"];

/// Il colore di una riga (`tags` di Python).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tag {
    #[default]
    Nessuno,
    Problema,
    /// da guardare, ma non e' un guasto
    Attenzione,
    Tieni,
    Spento,
}

/// Le spiegazioni dei due colori del nome (anche nella riga di legenda delle sezioni).
pub const ROSSO: &str = segna("Rosso: aggiornamento importante (sicurezza o versione principale nuova).");
/// La spunta verde accanto al nome.
pub const AUTOMATICO: &str = segna("Spunta verde: si aggiorna da solo.");
pub const ARANCIONE: &str = segna("Arancione: non aggiornato da più di 6 mesi.");

/// Disegnata a mano: non dipende dai caratteri del sistema.
pub fn spunta_verde(ui: &mut Ui, p: &Palette) {
    let (r, risposta) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    let in_punto = |x: f32, y: f32| egui::pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let tratti = vec![in_punto(0.12, 0.55), in_punto(0.4, 0.8), in_punto(0.9, 0.22)];
    ui.painter().add(egui::Shape::line(tratti, egui::Stroke::new(2.2, p.ok)));
    risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t(AUTOMATICO)));
    risposta.on_hover_text(t(AUTOMATICO));
}

/// La barra di una riga in aggiornamento (o com'e' finita).
fn barra_passo(ui: &mut Ui, p: &Palette, passo: Passo) {
    let barra = |frazione: f32| egui::ProgressBar::new(frazione).desired_width(ui.available_width()).desired_height(16.0);
    match passo {
        Passo::InCoda => {
            ui.add(egui::Label::new(RichText::new(t("In coda")).color(p.tenue)).truncate());
        }
        Passo::Aggiorno(Some(n)) => {
            let b = barra(f32::from(n) / 100.0).fill(p.accento).text(RichText::new(format!("{n}%")).color(p.testo));
            ui.add(b);
        }
        Passo::Aggiorno(None) => {
            // il gestore non dice a che punto e': una barra piena che si muove
            let b = barra(1.0).animate(true).fill(p.selezione).text(RichText::new(t("Aggiorno...")).color(p.testo));
            ui.add(b);
        }
        Passo::Fatto => {
            ui.add(egui::Label::new(RichText::new(t("Fatto")).color(p.ok)).truncate());
        }
        Passo::Fallito(codice) => {
            // la causa in parole; il numero resta nel riquadro che compare col puntatore
            let esadecimale = format!("0x{:08X}", codice.cast_unsigned());
            let (testo, aiuto) = match organizer_core::aggiorna::coda::motivo(codice) {
                Some((breve, cosa)) => (tf("Non riuscito: {0}", &[&t(breve)]), tf("{0}\nCodice {1}.", &[&t(cosa), &esadecimale])),
                None => (tf("Non riuscito ({0})", &[&esadecimale]), tf("Codice {0}: cercalo con «winget error {0}».", &[&esadecimale])),
            };
            ui.add(egui::Label::new(RichText::new(testo).color(p.errore)).truncate()).on_hover_text(aiuto);
        }
        Passo::Fermato => {
            ui.add(egui::Label::new(RichText::new(t("Fermato")).color(p.muto)).truncate());
        }
    }
}

#[derive(Debug, Clone)]
pub struct Riga<T> {
    pub ogg: T,
    pub valori: Vec<String>,
    pub attivo: bool,
    pub bloccato: bool,
    pub tag: Tag,
    pub fascia: bool,
    /// il nome (prima colonna) in rosso o arancione: aggiornamento da non rimandare
    pub urgenza: Option<Urgenza>,
    /// l'aggiornamento di questa riga, al posto del testo della colonna [`Tabella::colonna_passo`]
    pub passo: Option<Passo>,
    /// spunta verde accanto al nome: il programma si aggiorna da solo
    pub verde: bool,
    /// il nome scritto in verde, e cosa vuol dire
    pub nome_verde: Option<&'static str>,
}

/// Le opzioni di una riga nuova (gli argomenti con nome di `aggiungi` in Python).
#[derive(Debug, Clone, Copy)]
pub struct Come {
    pub attivo: bool,
    pub tag: Tag,
    pub bloccato: bool,
    pub fascia: bool,
}

impl Default for Come {
    fn default() -> Self {
        Come { attivo: true, tag: Tag::Nessuno, bloccato: false, fascia: false }
    }
}

impl Come {
    pub fn spenta() -> Self {
        Come { attivo: false, ..Self::default() }
    }

    pub fn tag(mut self, tag: Tag) -> Self {
        self.tag = tag;
        self
    }

    pub fn attivo(mut self, attivo: bool) -> Self {
        self.attivo = attivo;
        self
    }

    pub fn bloccato(mut self, bloccato: bool) -> Self {
        self.bloccato = bloccato;
        self
    }

    pub fn fascia(mut self, fascia: bool) -> Self {
        self.fascia = fascia;
        self
    }
}

pub struct Tabella<T> {
    /// i nomi italiani delle colonne (chiavi del catalogo)
    pub colonne: Vec<&'static str>,
    pub larghezze: Vec<f32>,
    pub righe: Vec<Riga<T>>,
    /// la firma delle opzioni con cui e' stato fatto l'elenco
    firma: Option<Firma>,
    /// righe scelte col mouse (non le spunte)
    scelte: BTreeSet<usize>,
    ancora: Option<usize>,
    /// la colonna dove compare la barra di avanzamento di una riga
    pub colonna_passo: usize,
    /// elenco di sola lettura: niente conteggio ne' «Togli spunte» / «Spunta tutto»
    pub senza_spunte: bool,
}

impl<T> Tabella<T> {
    pub fn new(colonne: &[&'static str], larghezze: &[f32]) -> Self {
        Tabella {
            colonne: colonne.to_vec(),
            larghezze: larghezze.to_vec(),
            righe: Vec::new(),
            firma: None,
            scelte: BTreeSet::new(),
            ancora: None,
            colonna_passo: 0,
            senza_spunte: false,
        }
    }

    /// Mette su ogni riga il colore del nome e lo stato dell'aggiornamento.
    pub fn segna(&mut self, mut di: impl FnMut(&T) -> (Option<Urgenza>, Option<Passo>)) {
        for r in &mut self.righe {
            (r.urgenza, r.passo) = di(&r.ogg);
        }
    }

    /// La spunta verde sulle righe per cui `di` dice si'.
    pub fn verdi(&mut self, di: impl Fn(&T) -> bool) {
        for r in &mut self.righe {
            r.verde = di(&r.ogg);
        }
    }

    /// Il nome in verde sulle righe per cui `di` dice cosa vuol dire (una chiave del catalogo).
    pub fn nomi_verdi(&mut self, di: impl Fn(&T) -> Option<&'static str>) {
        for r in &mut self.righe {
            r.nome_verde = di(&r.ogg);
        }
    }

    /// Cambia le colonne (sezioni con piu' modi, come Media).
    pub fn colonne(&mut self, colonne: &[&'static str], larghezze: &[f32]) {
        self.colonne = colonne.to_vec();
        self.larghezze = larghezze.to_vec();
    }

    /// Svuota l'elenco e ricorda con che opzioni lo si riempie (`svuota` di Python): quelle al
    /// via del lavoro, se c'e', altrimenti quelle di adesso.
    pub fn svuota(&mut self, f: &Finestra, firma_ora: Firma) {
        self.righe.clear();
        self.scelte.clear();
        self.ancora = None;
        let al_via = f.firma_al_via(f.attiva()).map(<[(String, String)]>::to_vec);
        self.firma = Some(al_via.unwrap_or(firma_ora));
    }

    /// Svuota per ridisegnare lo STESSO elenco (Duplicati, «Tieni il selezionato»): vale ancora
    /// la firma della ricerca, non quella di adesso.
    pub fn svuota_tenendo_firma(&mut self) {
        self.righe.clear();
        self.scelte.clear();
        self.ancora = None;
    }

    /// L'elenco si riempie da solo (Osserva): vale con le opzioni di adesso.
    pub fn metti_firma(&mut self, firma: Firma) {
        self.firma = Some(firma);
    }

    /// Toglie le righe per cui `via` dice si'; le righe scelte col mouse si azzerano.
    pub fn togli(&mut self, mut via: impl FnMut(&T) -> bool) {
        self.righe.retain(|r| !via(&r.ogg));
        self.scelte.clear();
        self.ancora = None;
    }

    /// Le righe scelte col mouse (non le spunte), in ordine.
    pub fn selezionate(&self) -> Vec<usize> {
        self.scelte.iter().copied().collect()
    }

    /// Sceglie una riga sola, come un clic.
    pub fn seleziona(&mut self, i: usize) {
        self.scelte.clear();
        if i < self.righe.len() {
            self.scelte.insert(i);
            self.ancora = Some(i);
        }
    }

    pub fn aggiungi(&mut self, ogg: T, valori: Vec<String>, come: Come) -> usize {
        self.righe.push(Riga {
            ogg,
            valori,
            attivo: come.attivo && !come.bloccato,
            bloccato: come.bloccato,
            tag: come.tag,
            fascia: come.fascia,
            urgenza: None,
            passo: None,
            verde: false,
            nome_verde: None,
        });
        self.righe.len() - 1
    }

    pub fn len(&self) -> usize {
        self.righe.len()
    }

    pub fn is_empty(&self) -> bool {
        self.righe.is_empty()
    }

    pub fn spuntati(&self) -> usize {
        self.righe.iter().filter(|r| r.attivo).count()
    }

    pub fn inverti(&mut self, i: usize) {
        if let Some(r) = self.righe.get_mut(i)
            && !r.bloccato
        {
            r.attivo = !r.attivo;
        }
    }

    pub fn tutti(&mut self, si: bool) {
        for r in self.righe.iter_mut().filter(|r| !r.bloccato) {
            r.attivo = si;
        }
    }

    pub fn conteggio(&self) -> String {
        tf("{0} spuntati su {1}", &[&self.spuntati(), &self.righe.len()])
    }

    /// Gli spuntati, solo se le opzioni sono ancora quelle dell'anteprima.
    pub fn scelti(&self, f: &mut Finestra, firma_ora: &Firma) -> Vec<&T> {
        if !self.righe.is_empty() && self.firma.as_ref() != Some(firma_ora) {
            f.avviso("Master Organizer", t("Hai cambiato le opzioni dopo l'anteprima: rifalla prima di eseguire."));
            return Vec::new();
        }
        self.righe.iter().filter(|r| r.attivo).map(|r| &r.ogg).collect()
    }

    /// Gli indici degli spuntati (stessa regola di `scelti`).
    pub fn indici_scelti(&self, f: &mut Finestra, firma_ora: &Firma) -> Vec<usize> {
        if !self.righe.is_empty() && self.firma.as_ref() != Some(firma_ora) {
            f.avviso("Master Organizer", t("Hai cambiato le opzioni dopo l'anteprima: rifalla prima di eseguire."));
            return Vec::new();
        }
        self.righe.iter().enumerate().filter(|(_, r)| r.attivo).map(|(i, _)| i).collect()
    }

    /// La barra dei pulsanti sopra l'elenco: l'ultimo (se piu' d'uno) e' quello d'accento, le
    /// azioni che cestinano in rosso tenue. Restituisce il pulsante premuto (posizione).
    pub fn pulsanti(ui: &mut Ui, p: &Palette, voci: &[&str], attivi: bool) -> Option<usize> {
        let mut premuto = None;
        ui.horizontal_wrapped(|ui| {
            for (i, voce) in voci.iter().enumerate() {
                let stile = stile_in_barra(voce, i, voci.len());
                if ui.add(Pulsante::new(t(voce), p).stile(stile).attivo(attivi)).clicked() {
                    premuto = Some(i);
                }
            }
        });
        premuto
    }

    /// Disegna l'elenco nello spazio che resta, con la barra sotto. `testo(riga)` da' i valori.
    pub fn disegna(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) {
        let alto_barra = 34.0;
        let alto = (ui.available_height() - alto_barra).max(80.0);
        let colori = |tag: Tag| -> Color32 {
            match tag {
                Tag::Nessuno => p.testo,
                Tag::Problema => p.errore,
                Tag::Attenzione => p.avviso(),
                Tag::Tieni => p.ok,
                Tag::Spento => p.muto,
            }
        };
        let mut doppio: Option<usize> = None;
        let mut clic: Option<(usize, egui::Modifiers)> = None;
        let mut spunta: Option<usize> = None;
        ui.push_id("tabella", |ui| {
            ui.set_height(alto);
            let mut tb = TableBuilder::new(ui)
                .striped(false)
                .resizable(true)
                .auto_shrink([false, false])
                .max_scroll_height(alto)
                .sense(egui::Sense::click())
                .column(Column::exact(30.0));
            let quante = self.colonne.len();
            for (i, w) in self.larghezze.iter().enumerate() {
                tb = if i + 1 == quante {
                    tb.column(Column::remainder().at_least(60.0).clip(true))
                } else {
                    tb.column(Column::initial(*w).at_least(30.0).clip(true))
                };
            }
            let colonne = self.colonne.clone();
            let scelte = &self.scelte;
            let righe = &self.righe;
            tb.header(22.0, |mut h| {
                h.col(|_| {});
                for c in &colonne {
                    h.col(|ui| {
                        ui.label(RichText::new(t(c)).strong().color(p.tenue));
                    });
                }
            })
            .body(|corpo| {
                corpo.rows(22.0, righe.len(), |mut riga| {
                    let i = riga.index();
                    let Some(r) = righe.get(i) else { return };
                    riga.set_selected(scelte.contains(&i));
                    let colore = colori(r.tag);
                    let segno = if r.bloccato {
                        ""
                    } else if r.attivo {
                        SI
                    } else {
                        NO
                    };
                    let (_, risposta) = riga.col(|ui| {
                        if r.fascia {
                            ui.painter().rect_filled(ui.max_rect(), 0.0, p.fascia);
                        }
                        let s =
                            ui.add(egui::Label::new(RichText::new(segno).color(colore)).sense(egui::Sense::click()));
                        if s.clicked() {
                            spunta = Some(i);
                        }
                    });
                    let mut risposte = vec![risposta];
                    let barra_in = self.colonna_passo;
                    for (k, c) in colonne.iter().enumerate() {
                        let v = r.valori.get(k).map(String::as_str).unwrap_or("");
                        let (_, risposta) = riga.col(|ui| {
                            if r.fascia {
                                ui.painter().rect_filled(ui.max_rect(), 0.0, p.fascia);
                            }
                            if let Some(passo) = r.passo.filter(|_| k == barra_in) {
                                barra_passo(ui, p, passo);
                                return;
                            }
                            let testo = RichText::new(v).color(colore);
                            let nome = |ui: &mut Ui, testo: RichText| {
                                let (tinta, perche) = match (r.urgenza, r.nome_verde) {
                                    (Some(Urgenza::Importante), _) => (p.errore, ROSSO),
                                    (Some(Urgenza::Vecchio), _) => (p.avviso(), ARANCIONE),
                                    (None, Some(perche)) => (p.verde(), perche),
                                    (None, None) => return ui.add(egui::Label::new(testo).truncate()),
                                };
                                ui.add(egui::Label::new(testo.color(tinta).strong()).truncate()).on_hover_text(t(perche))
                            };
                            if k == 0 && r.verde {
                                // il nome si taglia prima: la spunta gli resta a fianco, sulla stessa riga
                                ui.horizontal(|ui| {
                                    let posto = ui.available_width() - 14.0 - ui.spacing().item_spacing.x;
                                    ui.scope(|ui| {
                                        ui.set_max_width(posto.max(0.0));
                                        nome(ui, testo);
                                    });
                                    spunta_verde(ui, p);
                                });
                            } else if k == 0 && (r.urgenza.is_some() || !NUMERICHE.contains(c)) {
                                nome(ui, testo);
                            } else if NUMERICHE.contains(c) {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add(egui::Label::new(testo).truncate());
                                });
                            } else {
                                ui.add(egui::Label::new(testo).truncate());
                            }
                        });
                        risposte.push(risposta);
                    }
                    let tutta = riga.response();
                    for r in risposte.iter().chain(std::iter::once(&tutta)) {
                        if r.double_clicked() {
                            doppio = Some(i);
                        } else if r.clicked() {
                            clic = Some((i, r.ctx.input(|x| x.modifiers)));
                        }
                    }
                });
            });
        });
        if let Some(i) = spunta {
            self.inverti(i);
        } else if let Some(i) = doppio {
            self.inverti(i);
        } else if let Some((i, m)) = clic {
            self.scegli(i, m);
        }
        let spazio = ui.input(|x| x.key_pressed(egui::Key::Space)) && ui.ctx().memory(|m| m.focused().is_none());
        if spazio {
            for i in self.scelte.clone() {
                self.inverti(i);
            }
        }
        ui.horizontal(|ui| {
            if !self.senza_spunte {
                ui.label(RichText::new(self.conteggio()).color(p.muto));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(Pulsante::new(t("Esporta CSV"), p)).clicked() {
                    self.esporta_csv(f);
                }
                if !self.senza_spunte {
                    if ui.add(Pulsante::new(t("Spunta tutto"), p)).clicked() {
                        self.tutti(true);
                    }
                    if ui.add(Pulsante::new(t("Togli spunte"), p)).clicked() {
                        self.tutti(false);
                    }
                }
            });
        });
    }

    fn scegli(&mut self, i: usize, m: egui::Modifiers) {
        if m.shift
            && let Some(a) = self.ancora
        {
            let (da, a) = if a <= i { (a, i) } else { (i, a) };
            if !m.command {
                self.scelte.clear();
            }
            self.scelte.extend(da..=a);
            return;
        }
        if m.command {
            if !self.scelte.remove(&i) {
                self.scelte.insert(i);
            }
        } else {
            self.scelte.clear();
            self.scelte.insert(i);
        }
        self.ancora = Some(i);
    }

    /// L'elenco che si vede, com'e', in un file CSV.
    pub fn esporta_csv(&self, f: &mut Finestra) {
        if self.righe.is_empty() {
            f.avviso("Master Organizer", t("L'elenco è vuoto: niente da esportare."));
            return;
        }
        let Some(file) = salva_file("organizer.csv", "CSV", "csv") else { return };
        let intestazioni: Vec<String> = self.colonne.iter().map(|c| t(c)).collect();
        let intestazioni: Vec<&str> = intestazioni.iter().map(String::as_str).collect();
        let righe = self.righe.iter().map(|r| r.valori.iter().map(String::as_str));
        match organizer_core::esporta::scrivi_csv(&file, &intestazioni, righe) {
            Ok(n) => f.stato(tf("{0} righe esportate in {1}", &[&n, &file.display()])),
            Err(e) => f.mostra_errore(&t("Esporta CSV"), e),
        }
    }
}

/// La finestra «salva con nome» del sistema; `None` = annullata.
/// Nei collaudi mai la finestra vera: `p.innesta("finestra.salva_file", Some(percorso))`.
pub fn salva_file(nome: &str, tipo: &str, estensione: &str) -> Option<PathBuf> {
    if let Some(finta) = organizer_core::innesto!("finestra.salva_file", Option<PathBuf>) {
        return finta;
    }
    if cfg!(test) {
        return None;
    }
    rfd::FileDialog::new().set_file_name(nome).add_filter(tipo, &[estensione]).save_file()
}

/// La finestra «apri file» del sistema; `None` = annullata. Senza estensioni si vede ogni file.
pub fn apri_file(tipo: &str, estensioni: &[&str]) -> Option<PathBuf> {
    if let Some(finta) = organizer_core::innesto!("finestra.apri_file", Option<PathBuf>) {
        return finta;
    }
    if cfg!(test) {
        return None;
    }
    let d = rfd::FileDialog::new();
    if estensioni.is_empty() { d.pick_file() } else { d.add_filter(tipo, estensioni).pick_file() }
}

#[cfg(test)]
#[path = "prove/tabella.rs"]
mod prove;
