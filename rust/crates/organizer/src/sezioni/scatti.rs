// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scatti nei giochi: si registra mentre si gioca, e dopo si legge chi ha bloccato l'immagine (un driver,
//! il disco, un altro programma...). Il lavoro lo fa Stuttometer, scaricato solo se lo si chiede; il motore
//! sta in `organizer_core::scatti`. Va avanti anche a finestra nascosta e si ferma chiudendo il programma.

use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::ambiente;
use organizer_core::lingua::segna;
use organizer_core::scatti::{self, Evento, Presenza, Registrazione, STUTTOMETER, Scatto};
use organizer_core::scheda_pc::durata;
use organizer_core::{processo, t, tf};

use super::avviso_giochi;
use crate::campi::Campi;
use crate::scheda::{Finestra, Richiesta, Scheda};
use crate::tabella::{Come, Tabella, Tag};
use crate::tema::Palette;

const TITOLO: &str = segna("Scatti nei giochi");
/// Quante cause si spiegano sopra l'elenco.
const CAUSE: usize = 3;

pub struct Scatti {
    pub campi: Campi,
    /// `None` = non ancora guardato
    presenza: Option<Presenza>,
    /// se non si legge, perche'
    perche: String,
    /// quando la si e' riguardata, aspettando che si tolgano i file di troppo
    riguardata: Option<Instant>,
    admin: bool,
    /// i programmi con una finestra: (nome del file, titolo)
    aperti: Vec<(String, String)>,
    menu_aperto: bool,
    registrazione: Option<Registrazione>,
    /// quando e' partita; `None` = non si registra (si sta solo rileggendo l'ultima)
    da: Option<Instant>,
    pub scatti: Vec<Scatto>,
    caricamenti: usize,
    /// Windows non da' tutti gli eventi
    ridotto: bool,
    /// a che ora si e' fermata da sola, per i troppi scatti
    tetto: Option<String>,
    /// l'ultima registrazione e' gia' stata riletta
    riletta: bool,
    pub tab: Tabella<()>,
}

impl Default for Scatti {
    fn default() -> Self {
        let colonne =
            [segna("ora"), segna("gioco"), segna("cosa"), segna("durata"), segna("causa più probabile"), segna("certezza"), segna("chi")];
        let mut tab = Tabella::new(&colonne, &[75.0, 150.0, 130.0, 70.0, 270.0, 75.0, 130.0]);
        tab.senza_spunte = true;
        Scatti {
            campi: Campi::nuovi().con_testo("gioco", ""),
            presenza: None,
            perche: String::new(),
            riguardata: None,
            admin: false,
            aperti: Vec::new(),
            menu_aperto: false,
            registrazione: None,
            da: None,
            scatti: Vec::new(),
            caricamenti: 0,
            ridotto: false,
            tetto: None,
            riletta: false,
            tab,
        }
    }
}

fn ms(n: f64) -> String {
    if n > 0.0 { format!("{n:.0} ms") } else { "-".to_string() }
}

impl Scatti {
    fn guarda(&mut self) {
        self.presenza = Some(scatti::presenza());
        self.perche = if self.presenza == Some(Presenza::NonSiLegge) { scatti::perche_non_si_legge().unwrap_or_default() } else { String::new() };
        self.admin = scatti::permesso();
    }

    pub fn registra_adesso(&self) -> bool {
        self.da.is_some()
    }

    fn svuota(&mut self) {
        self.scatti.clear();
        self.tab.svuota_tenendo_firma();
        (self.caricamenti, self.ridotto, self.tetto) = (0, false, None);
    }

    pub fn avvia(&mut self, f: &mut Finestra) {
        avviso_giochi::poi(self, f, |s, f| {
            // quella di prima, se si stava ancora rileggendo
            s.registrazione = None;
            let ctx = f.ctx().clone();
            match Registrazione::avvia(&s.campi.testo("gioco"), move || ctx.request_repaint()) {
                Ok(r) => {
                    s.svuota();
                    (s.registrazione, s.da, s.riletta) = (Some(r), Some(Instant::now()), true);
                    f.stato(t("Registrazione partita: gioca, poi torna qui e premi «Ferma la registrazione»."));
                }
                Err(e) => {
                    s.guarda();
                    f.attenzione(&t(TITOLO), e);
                }
            }
        });
    }

    fn rileggi(&mut self, f: &Finestra) {
        self.riletta = true;
        let ctx = f.ctx().clone();
        self.registrazione = Registrazione::rileggi(move || ctx.request_repaint());
    }

    pub fn ferma(&mut self) {
        if let Some(r) = &self.registrazione {
            r.ferma();
        }
    }

    fn aggiungi(&mut self, s: Scatto) {
        let chi = if s.chi.is_empty() { "-".to_string() } else { s.chi.clone() };
        let cosa = if s.caricamento { segna("caricamento") } else { s.genere.testo() };
        let valori = vec![
            s.ora.clone(),
            s.gioco.clone(),
            t(cosa),
            ms(s.ms),
            t(scatti::causa(&s.causa).nome),
            format!("{:.0}%", s.certezza * 100.0),
            chi,
        ];
        let tag = if s.caricamento { Tag::Spento } else { Tag::Nessuno };
        self.tab.aggiungi((), valori, Come::default().bloccato(true).tag(tag));
        self.caricamenti += usize::from(s.caricamento);
        self.scatti.push(s);
    }

    /// Quanti scatti veri, senza i caricamenti.
    pub fn quanti(&self) -> usize {
        self.scatti.len() - self.caricamenti
    }

    fn finita(&mut self, esito: Result<(), String>, f: &mut Finestra) {
        let registrava = self.da.take().is_some();
        self.registrazione = None;
        match esito {
            Err(e) => {
                f.attenzione(&t(TITOLO), tf("{0} si è fermato: {1}", &[&STUTTOMETER.nome, &e]));
                // non ha registrato niente: torna in vista quella di prima
                if registrava && self.scatti.is_empty() {
                    self.rileggi(f);
                }
            }
            Ok(()) if registrava => f.stato(tf("Registrazione finita: {0} scatti, {1} caricamenti.", &[&self.quanti(), &self.caricamenti])),
            Ok(()) => {}
        }
    }

    fn installa(&mut self, f: &mut Finestra) {
        let domanda = tf("Scaricare {0} da GitHub, controllarne l'impronta SHA-256 e installarlo per Master Organizer?", &[&STUTTOMETER.nome]);
        let domanda = format!(
            "{domanda}\n\n{}",
            t("È un programma gratuito e aperto (GPL-3.0) di un altro autore, senza firma digitale: gira come amministratore solo mentre registri. Master Organizer controlla a ogni avvio che sia proprio quella versione.")
        );
        f.chiedi::<Scatti>(STUTTOMETER.nome, domanda, |_, f| {
            f.in_fondo::<Scatti, Result<(), String>>(
                &tf("Installazione di {0}", &[&STUTTOMETER.nome]),
                true,
                |ferma, av| {
                    Ok(STUTTOMETER.installa(ferma, &|fatti, totale| {
                        let kb = |b: u64| usize::try_from(b / 1024).unwrap_or(usize::MAX);
                        av.con_unita(kb(fatti), kb(totale), "KB");
                    }))
                },
                |s, esito, f| {
                    match esito {
                        Ok(()) => f.avviso(STUTTOMETER.nome, tf("{0} installato.", &[&STUTTOMETER.nome])),
                        Err(e) => f.attenzione(STUTTOMETER.nome, tf("Installazione non riuscita: {0}", &[&e])),
                    }
                    s.guarda();
                },
            );
        });
    }

    fn togli(&mut self, f: &mut Finestra) {
        f.chiedi::<Scatti>(STUTTOMETER.nome, tf("Togliere {0} installato da Master Organizer?", &[&STUTTOMETER.nome]), |s, f| {
            if let Err(e) = STUTTOMETER.togli() {
                f.attenzione(STUTTOMETER.nome, tf("Rimozione non riuscita: {0}", &[&e]));
            }
            s.guarda();
        });
    }

    /// C'e' il programma? Vero = si puo' registrare.
    fn riga_programma(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) -> bool {
        let presenza = self.presenza.unwrap_or(Presenza::NonQui);
        let nome = STUTTOMETER.nome;
        let (testo, voce) = match presenza {
            Presenza::NonQui if ambiente::windows() => (tf("{0} non c'è per questo sistema. {1}", &[&nome, &""]), None),
            Presenza::NonQui => (t("Questa sezione funziona solo su Windows: gli eventi che servono li dà solo lui."), None),
            Presenza::Mancante => (tf("{0} non è installato. {1}", &[&nome, &t("Serve per registrare gli scatti.")]), Some(segna("Installa"))),
            Presenza::Diverso => (tf("{0} non è più quello scaricato: toglilo e installalo di nuovo.", &[&nome]), Some(segna("Togli"))),
            Presenza::Accanto => (scatti::testo_accanto(), Some(segna("Apri la cartella"))),
            Presenza::NonSiLegge => (self.perche.clone(), Some(segna("Apri la cartella"))),
            Presenza::Pronto => (tf("{0} installato da Master Organizer.", &[&nome]), Some(segna("Togli"))),
        };
        let libero = !f.occupato() && self.registrazione.is_none();
        let mut premuto = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(testo.trim_end()).color(p.tenue));
            if let Some(v) = voce {
                premuto = ui.add_enabled(libero, egui::Button::new(t(v))).clicked();
            }
        });
        let da_sistemare = matches!(presenza, Presenza::Accanto | Presenza::NonSiLegge);
        if da_sistemare && self.registrazione.is_none() {
            // chi ha tolto i file di troppo, o sbloccato l'antivirus, torna qui: si riguarda ogni tanto
            let ora = Instant::now();
            if self.riguardata.is_none_or(|r| ora.duration_since(r) > Duration::from_secs(2)) {
                self.riguardata = Some(ora);
                self.guarda();
            }
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
        match presenza {
            _ if !premuto => {}
            Presenza::Mancante => self.installa(f),
            Presenza::Accanto | Presenza::NonSiLegge => {
                if let Err(e) = processo::apri(&scatti::cartella()) {
                    f.attenzione(&t(TITOLO), e.to_string());
                }
            }
            _ => self.togli(f),
        }
        if presenza == Presenza::Pronto && !self.admin {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Per registrare servono i permessi di amministratore.")).color(p.avviso()));
                if ui.button(t("Avvia come amministratore")).clicked() {
                    f.chiedi::<Scatti>(
                        &t("Avvia come amministratore"),
                        t(super::home::DOMANDA_ADMIN),
                        |_, f| f.all_app(Richiesta::RiavviaAdmin),
                    );
                }
            });
        }
        presenza == Presenza::Pronto && self.admin
    }

    fn riga_gioco(&mut self, ui: &mut Ui, p: &Palette) {
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "gioco", &t("Gioco"), 220.0);
            let menu = egui::ComboBox::from_id_salt("scatti_aperti").selected_text(t("Programmi aperti")).width(180.0).show_ui(ui, |ui| {
                self.aperti
                    .iter()
                    .find(|(nome, titolo)| ui.selectable_label(false, format!("{titolo} ({nome})")).clicked())
                    .map(|(nome, _)| nome.clone())
            });
            menu.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, t("Programmi aperti")));
            // si guarda chi c'e' quando il menu si apre
            let aperto = menu.inner.is_some();
            if aperto && !self.menu_aperto {
                self.aperti = scatti::programmi_aperti();
            }
            self.menu_aperto = aperto;
            if let Some(nome) = menu.inner.flatten() {
                self.campi.metti_testo("gioco", &nome);
            }
            ui.label(RichText::new(t("vuoto = tutti; se il gioco non è ancora aperto, lo aspetta")).color(p.muto));
        });
    }

    fn cause(&self, ui: &mut Ui, p: &Palette) {
        for (c, volte, totale) in scatti::piu_frequenti(self.scatti.iter()).into_iter().take(CAUSE) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{volte}x")).strong().color(p.accento));
                ui.label(RichText::new(t(c.nome)).strong());
                if totale > 0.0 {
                    ui.label(RichText::new(tf("{0} in tutto", &[&ms(totale)])).color(p.muto));
                }
            });
            ui.add(egui::Label::new(RichText::new(t(c.consiglio)).color(p.tenue)).wrap());
        }
    }
}

impl Scheda for Scatti {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Scatti"
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        self.guarda();
        if !self.riletta && self.registrazione.is_none() {
            self.rileggi(f);
        }
    }

    fn tic(&mut self, f: &mut Finestra) {
        while let Some(r) = &self.registrazione {
            match r.arriva.try_recv() {
                Ok(Evento::Scatti(nuovi)) => nuovi.into_iter().for_each(|s| self.aggiungi(s)),
                Ok(Evento::Ridotto) => self.ridotto = true,
                Ok(Evento::Tetto) => self.tetto = Some(chrono::Local::now().format("%H:%M").to_string()),
                Ok(Evento::Fine(esito)) => self.finita(esito, f),
                Err(TryRecvError::Empty) => break,
                // il filo se n'e' andato senza dirlo: un errore di programmazione, ma non si resta appesi
                Err(TryRecvError::Disconnected) => self.finita(Err(t("si è chiuso da solo")), f),
            }
        }
    }

    /// Si registra mentre si gioca: chiudere la finestra non deve fermarla.
    fn automazione_attiva(&self) -> bool {
        self.registra_adesso()
    }

    /// Una copia nuova del programma non puo' riprenderla.
    fn si_perde_ripartendo(&self) -> bool {
        self.registra_adesso()
    }

    fn alla_chiusura(&mut self) {
        self.registrazione = None; // si ferma, e aspetta che le sessioni di Windows siano chiuse
        self.da = None;
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        avviso_giochi::riga(ui, f);
        ui.add_space(6.0);
        let pronto = self.riga_programma(ui, p, f);
        ui.add_space(4.0);
        ui.add_enabled_ui(pronto && self.da.is_none(), |ui| self.riga_gioco(ui, p));
        ui.add_space(6.0);
        let in_chiusura = self.registrazione.as_ref().is_some_and(Registrazione::in_chiusura);
        if let Some(da) = self.da {
            ui.horizontal_wrapped(|ui| {
                if Tabella::<()>::pulsanti(ui, p, &[segna("Ferma la registrazione")], !in_chiusura).is_some() {
                    self.ferma();
                }
                let testo = if in_chiusura {
                    t("Chiudo la registrazione...")
                } else {
                    tf("Registro da {0}: {1} scatti, {2} caricamenti.", &[&durata(da.elapsed().as_secs()), &self.quanti(), &self.caricamenti])
                };
                ui.label(RichText::new(testo).color(p.testo));
            });
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        } else if Tabella::<()>::pulsanti(ui, p, &[segna("Registra mentre gioco")], pronto).is_some() {
            self.avvia(f);
        }
        ui.label(RichText::new(t("Si tiene solo l'ultima registrazione.")).color(p.muto));
        if let Some(ora) = &self.tetto {
            let testo = tf("Registrazione fermata alle {0}: troppi scatti. Il resto della partita non c'è.", &[ora]);
            ui.add(egui::Label::new(RichText::new(testo).color(p.avviso())).wrap());
        }
        if self.ridotto {
            ui.label(RichText::new(t("Windows non dà tutti gli eventi (forse li sta usando un altro programma di misura): alcune cause non si vedranno.")).color(p.avviso()));
        }
        ui.add_space(6.0);
        self.cause(ui, p);
        if let Some(s) = self.tab.selezionate().first().and_then(|i| self.scatti.get(*i))
            && !s.dettaglio.is_empty()
        {
            ui.add(egui::Label::new(RichText::new(tf("Dettaglio (in inglese): {0}", &[&s.dettaglio])).color(p.muto)).wrap());
        }
        ui.add_space(4.0);
        self.tab.disegna(ui, p, f);
    }

    crate::usa_campi!();
}

#[cfg(test)]
#[path = "prove/scatti.rs"]
mod prove;
