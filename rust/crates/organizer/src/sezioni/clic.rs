// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Clic e macro: clic automatici a intervalli, e macro di mouse e tastiera da registrare e ripetere.
//! Parte tutto solo a mano, dopo tre secondi per andare sulla finestra giusta, e F8 ferma da
//! qualunque finestra. Il motore sta in `organizer_core::clic`.

use std::collections::BTreeMap;

use egui::{DragValue, RichText, Ui};
use organizer_core::base::{Errore, Ferma};
use organizer_core::clic::{self, Archivio, Autoclick, Macro, Mani, Passo, TASTO_FERMA};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use super::avviso_giochi;
use crate::scheda::{Avanza, Finestra, Scheda};
use crate::tabella::Tabella;
use crate::tema::Palette;

/// I secondi per andare sulla finestra giusta.
const ATTESA: u32 = if cfg!(test) { 0 } else { 3 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Faccia {
    Autoclick,
    Macro,
}

pub struct Clic {
    pub archivio: Archivio,
    /// com'era sul disco all'ultima lettura: un'altra finestra puo' averlo cambiato
    visto: Archivio,
    /// il file c'e' ma non si legge: non si riscrive, altrimenti si perderebbero le macro
    guasto: Option<String>,
    da_salvare: bool,
    pub faccia: Faccia,
    pub scelta: usize,
    /// registra anche il percorso del mouse, non solo dove si clicca
    pub percorso: bool,
    pub volte: u32,
    pub velocita: u32,
    /// per i tasti rapidi: le mani aperte, com'erano F6 e F7, e se non si possono aprire
    mani: Option<Box<dyn Mani>>,
    giu: [bool; 2],
    senza_mani: bool,
    /// i nomi dei tasti gia' cercati
    nomi: BTreeMap<u16, String>,
}

impl Default for Clic {
    fn default() -> Self {
        let mut s = Clic {
            archivio: Archivio::default(),
            visto: Archivio::default(),
            guasto: None,
            da_salvare: false,
            faccia: Faccia::Autoclick,
            scelta: 0,
            percorso: false,
            volte: 1,
            velocita: 100,
            nomi: BTreeMap::new(),
            mani: None,
            giu: [false; 2],
            senza_mani: false,
        };
        if !cfg!(test) || organizer_core::ambiente::variabile_piena("ORGANIZER_DATI").is_some() {
            s.rileggi();
        }
        s
    }
}

fn nome_bottone(n: u8) -> String {
    match n {
        1 => t("centrale"),
        2 => t("destro"),
        _ => t("sinistro"),
    }
}

/// Le mani, dopo il conto alla rovescia; `None` se nel frattempo si e' fermato.
fn pronte(secondi: u32, ferma: &Ferma, avanza: &Avanza) -> Result<Option<Box<dyn Mani>>, Errore> {
    let mut mani = clic::apri().map_err(Errore::valore)?;
    let si = clic::conto(mani.as_mut(), secondi, ferma, &|s| avanza.testo(tf("Si comincia tra {0}... ({1} ferma)", &[&s, &TASTO_FERMA])));
    Ok(si.then_some(mani))
}

impl Clic {
    fn rileggi(&mut self) {
        match Archivio::leggi() {
            Ok(a) => {
                self.guasto = None;
                self.carica(a);
            }
            Err(e) => self.guasto = Some(e.to_string()),
        }
    }

    /// L'archivio letto dal disco; si continua a guardare la stessa macro, anche se ha cambiato posto,
    /// nome o passi in un'altra finestra: «Esegui» non deve far partire quella accanto.
    fn carica(&mut self, a: Archivio) {
        let guardata = self.archivio.macro_.get(self.scelta).cloned();
        (self.visto, self.archivio) = (a.clone(), a);
        let dove = |si: &dyn Fn(&Macro) -> bool| self.archivio.macro_.iter().position(si);
        self.scelta = guardata
            .and_then(|m| dove(&|x| *x == m).or_else(|| dove(&|x| x.passi == m.passi)).or_else(|| dove(&|x| x.nome == m.nome)))
            .or_else(|| dove(&|x| x.nome == self.archivio.scelta))
            .unwrap_or(0);
    }

    fn salva(&mut self, f: &mut Finestra) {
        self.da_salvare = false;
        if self.guasto.is_some() {
            return;
        }
        self.archivio.scelta = self.archivio.macro_.get(self.scelta).map(|m| m.nome.clone()).unwrap_or_default();
        match self.archivio.unisci(&self.visto) {
            Ok(a) => self.carica(a),
            Err(e) => f.mostra_errore(&t("Clic e macro"), e),
        }
    }

    pub fn avvia_autoclick(&mut self, secondi: u32, f: &mut Finestra) {
        let a = self.archivio.autoclick.clone();
        self.salva(f);
        f.in_fondo::<Clic, u32>(
            &t("Autoclick"),
            true,
            move |ferma, av| {
                let Some(mut mani) = pronte(secondi, ferma, av)? else { return Ok(0) };
                clic::autoclick(mani.as_mut(), &a, ferma, &|n| av.testo(tf("Clic fatti: {0} ({1} ferma)", &[&n, &TASTO_FERMA]))).map_err(Errore::valore)
            },
            |_, n, f| f.stato(tf("Clic fatti: {0}.", &[&n])),
        );
    }

    fn prendi_punto(&mut self, f: &mut Finestra) {
        f.in_fondo::<Clic, Option<(i32, i32)>>(
            &t("Autoclick"),
            true,
            |ferma, av| {
                let Some(mut mani) = pronte(ATTESA, ferma, av)? else { return Ok(None) };
                mani.posizione().map(Some).map_err(Errore::valore)
            },
            |s, punto, f| {
                if let Some(p) = punto {
                    s.archivio.autoclick.punto = p;
                    s.archivio.autoclick.fisso = true;
                    s.salva(f);
                    f.stato(tf("Punto preso: {0}, {1}.", &[&p.0, &p.1]));
                }
            },
        );
    }

    fn registra(&mut self, f: &mut Finestra) {
        let testo = tf(
            "Tra 3 secondi si registrano mouse e tastiera, in qualunque finestra, finché non premi {0}. Tutto quello che scrivi, password comprese, resta in chiaro nella macro su questo computer: non scrivere password. Cominciare?",
            &[&TASTO_FERMA],
        );
        f.chiedi::<Clic>(&t("Registra una macro"), testo, |s, f| {
            let percorso = s.percorso;
            f.in_fondo::<Clic, Vec<Passo>>(
                &t("Registra una macro"),
                true,
                move |ferma, av| {
                    let Some(mut mani) = pronte(ATTESA, ferma, av)? else { return Ok(Vec::new()) };
                    av.testo(tf("Sto registrando... ({0} finisce)", &[&TASTO_FERMA]));
                    clic::registra(mani.as_mut(), percorso, ferma, &|n| av.testo(tf("Sto registrando: {0} passi ({1} finisce)", &[&n, &TASTO_FERMA]))).map_err(Errore::valore)
                },
                |s, passi, f| {
                    if passi.is_empty() {
                        f.stato(t("Non è stato registrato niente."));
                        return;
                    }
                    let n = passi.len();
                    // si salva subito: il nome si cambia dopo, senza rischiare di perderla
                    let nome = s.archivio.nome_libero(&t("Macro"));
                    s.archivio.macro_.push(Macro { nome: nome.clone(), sistema: clic::questo_sistema().to_string(), passi });
                    s.scelta = s.archivio.macro_.len() - 1;
                    s.salva(f);
                    f.stato(tf("«{0}»: {1} passi registrati.", &[&nome, &n]));
                },
            );
        });
    }

    pub fn esegui(&mut self, secondi: u32, f: &mut Finestra) {
        let Some(m) = self.archivio.macro_.get(self.scelta) else { return };
        if m.sistema != clic::questo_sistema() {
            f.attenzione(&t("Clic e macro"), t("Questa macro è stata registrata su un altro sistema: i tasti non corrispondono."));
            return;
        }
        let (passi, volte, velocita) = (m.passi.clone(), self.volte, self.velocita);
        f.in_fondo::<Clic, u32>(
            &m.nome,
            true,
            move |ferma, av| {
                let Some(mut mani) = pronte(secondi, ferma, av)? else { return Ok(0) };
                clic::esegui(mani.as_mut(), &passi, volte, velocita, ferma, &|n| av.testo(tf("Macro in corso, volta {0} ({1} ferma)", &[&n, &TASTO_FERMA]))).map_err(Errore::valore)
            },
            |_, n, f| f.stato(tf("Esecuzioni complete: {0}.", &[&n])),
        );
    }

    fn rinomina(&mut self, f: &mut Finestra) {
        let Some(nome) = self.archivio.macro_.get(self.scelta).map(|m| m.nome.clone()) else { return };
        f.chiedi_testo::<Clic>(&t("Rinomina"), t("Nome della macro:"), &nome.clone(), move |s, nuovo, f| {
            let nuovo: String = nuovo.trim().chars().filter(|c| !c.is_control()).take(60).collect();
            if nuovo.is_empty() || nuovo == nome {
                return;
            }
            let nuovo = s.archivio.nome_libero(&nuovo);
            if let Some(m) = s.archivio.macro_.iter_mut().find(|m| m.nome == nome) {
                m.nome = nuovo;
                s.salva(f);
            }
        });
    }

    fn togli(&mut self, f: &mut Finestra) {
        let Some(nome) = self.archivio.macro_.get(self.scelta).map(|m| m.nome.clone()) else { return };
        f.chiedi::<Clic>(&t("Clic e macro"), tf("Eliminare la macro «{0}»? Non si può recuperare.", &[&nome]), move |s, f| {
            s.archivio.macro_.retain(|m| m.nome != nome);
            s.scelta = 0;
            s.salva(f);
        });
    }

    fn esporta(&mut self, f: &mut Finestra) {
        let Some(m) = self.archivio.macro_.get(self.scelta) else { return };
        let nome: String = m.nome.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
        let Some(dove) = crate::tabella::salva_file(&format!("{nome}.json"), "JSON", "json") else { return };
        match std::fs::write(&dove, m.a_testo()) {
            Ok(()) => f.stato(tf("Salvato: {0}", &[&dove.display()])),
            Err(e) => f.mostra_errore(&t("Clic e macro"), e),
        }
    }

    fn importa(&mut self, f: &mut Finestra) {
        let Some(da) = crate::tabella::apri_file("JSON", &["json"]) else { return };
        let letta = std::fs::metadata(&da)
            .ok()
            .filter(|m| m.len() <= clic::MASSIMO_FILE)
            .and_then(|_| std::fs::read_to_string(&da).ok())
            .and_then(|testo| Macro::da_testo(&testo));
        let Some(macro_) = letta else {
            f.attenzione(&t("Clic e macro"), t("Questo file non è una macro."));
            return;
        };
        let domanda = tf(
            "Una macro preme tasti e clicca al posto tuo: importa solo quelle di cui ti fidi, e guarda i passi prima di eseguirla. Importare «{0}» ({1} passi)?",
            &[&macro_.nome, &macro_.passi.len()],
        );
        f.chiedi::<Clic>(&t("Clic e macro"), domanda, move |s, f| {
            let nome = s.archivio.nome_libero(&macro_.nome);
            s.archivio.macro_.push(Macro { nome, ..macro_ });
            s.scelta = s.archivio.macro_.len() - 1;
            s.salva(f);
        });
    }

    fn nome_tasto(nomi: &mut BTreeMap<u16, String>, codice: u16) -> String {
        nomi.get(&codice).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| codice.to_string())
    }

    /// Cerca una volta sola i nomi dei tasti della macro guardata.
    fn cerca_nomi(&mut self) {
        let Some(m) = self.archivio.macro_.get(self.scelta).filter(|m| m.sistema == clic::questo_sistema()) else { return };
        let mancano: Vec<u16> = m.passi.iter().filter_map(|p| if let Passo::Tasto(c, _) = p { Some(*c) } else { None }).filter(|c| !self.nomi.contains_key(c)).collect();
        if mancano.is_empty() {
            return;
        }
        let mut mani = clic::apri().ok();
        for c in mancano {
            let nome = mani.as_mut().map(|m| m.nome(c)).unwrap_or_default();
            self.nomi.insert(c, nome);
        }
    }

    fn faccia_autoclick(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) {
        let voci = [segna("Prendi il punto tra 3 secondi"), segna("Avvia tra 3 secondi")];
        let scelto = Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato());
        ui.add_space(8.0);
        let prima = self.archivio.autoclick.clone();
        let a = &mut self.archivio.autoclick;
        ui.horizontal_wrapped(|ui| {
            let detto = ui.label(RichText::new(t("Un clic ogni")).color(p.tenue));
            ui.add(DragValue::new(&mut a.ogni).range(clic::OGNI_MINIMO..=clic::OGNI_MASSIMO).speed(10).suffix(" ms")).labelled_by(detto.id);
            ui.label(RichText::new(t("(1000 ms = 1 secondo)")).color(p.muto));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Tasto del mouse:")).color(p.tenue));
            for n in [0u8, 1, 2] {
                ui.radio_value(&mut a.bottone, n, nome_bottone(n));
            }
            ui.checkbox(&mut a.doppio, t("doppio clic"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Dove:")).color(p.tenue));
            ui.radio_value(&mut a.fisso, false, t("dove sta il puntatore"));
            ui.radio_value(&mut a.fisso, true, t("sempre in questo punto"));
            ui.add_enabled(a.fisso, DragValue::new(&mut a.punto.0).prefix("x "));
            ui.add_enabled(a.fisso, DragValue::new(&mut a.punto.1).prefix("y "));
        });
        ui.horizontal_wrapped(|ui| {
            let detto = ui.label(RichText::new(t("Quanti clic")).color(p.tenue));
            ui.add(DragValue::new(&mut a.quanti).speed(1)).labelled_by(detto.id);
            ui.label(RichText::new(t("(0 = senza fine)")).color(p.muto));
        });
        if ui.button(t("Valori di partenza")).clicked() {
            *a = Autoclick::default();
        }
        self.da_salvare |= *a != prima;
        match scelto {
            Some(1) => avviso_giochi::poi(self, f, |s, f| s.avvia_autoclick(ATTESA, f)),
            Some(0) => self.prendi_punto(f),
            _ => {}
        }
    }

    fn faccia_macro(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) {
        let voci = [segna("Elimina"), segna("Rinomina"), segna("Registra una macro"), segna("Esegui tra 3 secondi"), segna("Importa"), segna("Esporta")];
        let scelto = Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato());
        let c_e = self.scelta < self.archivio.macro_.len();
        match scelto {
            Some(4) => self.importa(f),
            // legge mouse e tastiera in ogni finestra, anche dentro un gioco
            Some(2) => avviso_giochi::poi(self, f, |s, f| s.registra(f)),
            Some(_) if !c_e => f.stato(t("Prima registra una macro.")),
            Some(5) => self.esporta(f),
            Some(3) => avviso_giochi::poi(self, f, |s, f| s.esegui(ATTESA, f)),
            Some(1) => self.rinomina(f),
            Some(0) => self.togli(f),
            _ => {}
        }
        ui.add_space(8.0);
        ui.checkbox(&mut self.percorso, t("Registra anche il percorso del mouse, non solo dove clicchi"));
        ui.horizontal_wrapped(|ui| {
            let detto = ui.label(RichText::new(t("Quante volte")).color(p.tenue));
            ui.add(DragValue::new(&mut self.volte).speed(1)).labelled_by(detto.id);
            ui.label(RichText::new(t("(0 = senza fine)")).color(p.muto));
            ui.add_space(10.0);
            let detto = ui.label(RichText::new(t("Velocità")).color(p.tenue));
            ui.add(DragValue::new(&mut self.velocita).range(10..=1000).suffix("%")).labelled_by(detto.id);
        });
        ui.add_space(6.0);
        if self.archivio.macro_.is_empty() {
            ui.label(RichText::new(t("Nessuna macro registrata.")).color(p.muto));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, m) in self.archivio.macro_.iter().enumerate() {
                if ui.selectable_label(i == self.scelta, &m.nome).clicked() {
                    self.scelta = i;
                    self.da_salvare = true;
                }
            }
        });
        ui.add_space(6.0);
        self.cerca_nomi();
        self.passi(ui, p, !f.occupato());
    }

    /// I passi della macro guardata: le attese si cambiano, ogni passo si puo' togliere.
    fn passi(&mut self, ui: &mut Ui, p: &Palette, libero: bool) {
        let Some(m) = self.archivio.macro_.get_mut(self.scelta) else { return };
        ui.label(RichText::new(tf("Passi: {0}", &[&m.passi.len()])).color(p.tenue));
        let (mut via, mut cambiato) = (None, false);
        let alto = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().id_salt("clic_passi").auto_shrink([false, false]).show_rows(ui, alto, m.passi.len(), |ui, righe| {
            for i in righe {
                let Some(passo) = m.passi.get_mut(i) else { continue };
                ui.horizontal(|ui| {
                    if ui.add_enabled(libero, egui::Button::new("×").small()).on_hover_text(t("Togli")).clicked() {
                        via = Some(i);
                    }
                    ui.label(RichText::new(format!("{}.", i + 1)).color(p.muto));
                    let testo = match passo {
                        Passo::Aspetta(ms) => {
                            ui.label(RichText::new(t("aspetta")).color(p.testo));
                            cambiato |= ui.add_enabled(libero, DragValue::new(ms).range(0..=600_000).suffix(" ms")).changed();
                            return;
                        }
                        Passo::Muovi(x, y) => tf("mouse in {0}, {1}", &[x, y]),
                        Passo::Bottone(n, true) => tf("premi il tasto {0} del mouse", &[&nome_bottone(*n)]),
                        Passo::Bottone(n, false) => tf("lascia il tasto {0} del mouse", &[&nome_bottone(*n)]),
                        Passo::Tasto(c, true) => tf("premi {0}", &[&Self::nome_tasto(&mut self.nomi, *c)]),
                        Passo::Tasto(c, false) => tf("lascia {0}", &[&Self::nome_tasto(&mut self.nomi, *c)]),
                    };
                    ui.label(RichText::new(testo).color(p.testo));
                });
            }
        });
        if let Some(i) = via {
            m.passi.remove(i);
            cambiato = true;
        }
        self.da_salvare |= cambiato;
    }
}

impl Scheda for Clic {
    fn titolo(&self) -> &'static str {
        segna("Clic e macro")
    }

    fn sezione(&self) -> &'static str {
        "Clic"
    }

    /// I tasti rapidi: si guardano solo se accesi, e scatta chi e' appena stato premuto.
    fn tic(&mut self, f: &mut Finestra) {
        if !self.archivio.rapidi || self.guasto.is_some() || self.senza_mani {
            self.mani = None;
            return;
        }
        if self.mani.is_none() {
            match clic::apri() {
                Ok(m) => self.mani = Some(m),
                Err(e) => {
                    self.senza_mani = true;
                    f.attenzione(&t("Clic e macro"), e);
                    return;
                }
            }
        }
        f.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        let Some(m) = self.mani.as_mut() else { return };
        let adesso = [m.funzione(clic::RAPIDO_AUTOCLICK), m.funzione(clic::RAPIDO_MACRO)];
        let premuti = [adesso[0] && !self.giu[0], adesso[1] && !self.giu[1]];
        self.giu = adesso;
        if f.occupato() || f.dialogo().is_some() {
            return;
        }
        // chi preme il tasto puo' essere dentro un gioco: senza l'avviso accettato non parte niente, e
        // non gli si apre una domanda sopra (si fa tornando qui)
        if (premuti[0] || premuti[1]) && !avviso_giochi::accettato() {
            f.stato(t("F6 e F7 aspettano: apri «Clic e macro» e leggi l'avviso sui giochi online."));
            return;
        }
        // chi preme il tasto e' gia' sulla finestra giusta: niente conto alla rovescia
        if premuti[0] {
            self.avvia_autoclick(0, f);
        } else if premuti[1] {
            self.esegui(0, f);
        }
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        // un cambio non ancora scritto, o che non si e' riusciti a scrivere, non si perde
        if self.archivio != self.visto {
            self.salva(f);
        } else if !f.occupato() {
            self.rileggi();
        }
        if self.archivio.rapidi && self.guasto.is_none() && f.dialogo().is_none() {
            avviso_giochi::poi::<Clic>(self, f, |_, _| {});
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if let Some(e) = &self.guasto {
            ui.label(RichText::new(tf("Le macro salvate non si leggono, e non si toccano: {0}", &[e])).color(p.errore));
            return;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.faccia, Faccia::Autoclick, t("Autoclick"));
            ui.selectable_value(&mut self.faccia, Faccia::Macro, t("Macro"));
        });
        if cfg!(windows) && !organizer_core::admin::e_admin() {
            ui.label(RichText::new(t("Windows non lascia cliccare né scrivere nelle finestre aperte come amministratore, se Master Organizer non lo è.")).color(p.muto));
        }
        avviso_giochi::riga_macro(ui, self, f);
        let rapidi = t("F6 avvia l'autoclick e F7 la macro scelta, anche da un'altra finestra, finché il programma è aperto");
        if ui.checkbox(&mut self.archivio.rapidi, rapidi).changed() {
            self.senza_mani = false;
            self.da_salvare = true;
            if self.archivio.rapidi && !avviso_giochi::accettato() {
                self.archivio.rapidi = false; // si accendono col «si'»
                avviso_giochi::poi(self, f, |s, _| (s.archivio.rapidi, s.da_salvare) = (true, true));
            }
        }
        if cfg!(target_os = "macos") && self.archivio.rapidi {
            ui.label(RichText::new(t("Sul Mac premi Fn insieme al tasto.")).color(p.muto));
        }
        ui.add_space(6.0);
        match self.faccia {
            Faccia::Autoclick => self.faccia_autoclick(ui, p, f),
            Faccia::Macro => self.faccia_macro(ui, p, f),
        }
        // si scrive quando il mouse si lascia: trascinando un numero cambia a ogni passaggio
        if self.da_salvare && !ui.input(|i| i.pointer.any_down()) {
            self.salva(f);
        }
    }
}

#[cfg(test)]
#[path = "prove/clic.rs"]
mod prove;
