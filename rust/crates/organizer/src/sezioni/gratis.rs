// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Giochi gratis: quelli che adesso si riscattano senza pagare, negozio per negozio, con la pagina dove
//! farlo. Il programma non riscatta niente: apre la pagina, e il resto lo fa chi lo usa col suo account.

use egui::{RichText, Ui};
use organizer_core::giochi::gratis::{self, GAMERPOWER, Offerta, PRIME, Raccolta, Tipo};
use organizer_core::lingua::segna;
use organizer_core::{processo, t, tf};

use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

const TITOLO: &str = segna("Giochi gratis");
const VISTE: [&str; 4] = [segna("Giochi interi"), segna("Aggiunte per un gioco"), segna("Prove e beta"), segna("Tutto")];

pub struct Gratis {
    campi: Campi,
    /// il numero dell'offerta in `letti.offerte`
    pub tab: Tabella<usize>,
    pub letti: Option<Raccolta>,
    /// a che ora
    letto: Option<i64>,
    /// le cominciate e le scadute quando si e' scritta la tabella: cambiano col passare del tempo
    contate: (usize, usize),
}

impl Default for Gratis {
    fn default() -> Self {
        let colonne = [segna("gioco"), segna("dove"), segna("tipo"), segna("costava"), segna("fino a"), segna("pagina per riscattarlo")];
        let mut tab = Tabella::new(&colonne, &[240.0, 140.0, 75.0, 70.0, 130.0, 420.0]);
        tab.senza_spunte = true;
        let campi = Campi::nuovi().con_testo("cerca", "").con_scelta("vista", &VISTE).con_spunta("da_sola", false);
        Gratis { campi: campi.non_ricordare(&["cerca"]).fuori_firma(&["cerca", "vista", "da_sola"]), tab, letti: None, letto: None, contate: (0, 0) }
    }
}

fn quando(s: i64, con_l_ora: bool) -> String {
    let Some(d) = chrono::DateTime::from_timestamp(s, 0) else { return String::new() };
    // senza un fuso si scrive il giorno come lo dice la fonte
    if con_l_ora { d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string() } else { d.format("%d/%m/%Y").to_string() }
}

fn adesso() -> i64 {
    chrono::Utc::now().timestamp()
}

fn scadenza(o: &Offerta) -> String {
    match (o.comincia(adesso()), o.fino) {
        (Some(dal), _) => tf("dal {0}", &[&quando(dal, true)]),
        (None, Some(fino)) => quando(fino, o.ora_certa),
        (None, None) => t("non detto"),
    }
}

fn tipo(x: Tipo) -> String {
    match x {
        Tipo::Gioco => t("gioco"),
        Tipo::Contenuto => t("aggiunta"),
        Tipo::Prova => t("prova"),
        Tipo::Altro => t("altro"),
    }
}

impl Gratis {
    pub fn cerca(&mut self, f: &mut Finestra) {
        f.in_fondo::<Gratis, Raccolta>(
            &t(TITOLO),
            true,
            |ferma, _| gratis::cerca(ferma),
            |s, r, f| {
                let interi = r.offerte.iter().filter(|o| o.tipo == Tipo::Gioco && o.dal.is_none()).count();
                f.stato(tf("{0} giochi interi gratis adesso, {1} offerte in tutto.", &[&interi, &r.offerte.len()]));
                (s.letti, s.letto) = (Some(r), Some(adesso()));
                s.elenca(f);
            },
        );
    }

    /// Quante devono ancora cominciare, e quante sono scadute.
    fn conta(&self, ora: i64) -> (usize, usize) {
        let offerte = self.letti.iter().flat_map(|r| &r.offerte);
        offerte.fold((0, 0), |(dopo, via), o| (dopo + usize::from(o.comincia(ora).is_some()), via + usize::from(o.scaduta(ora))))
    }

    /// Da richiedere: e' passata un'ora, o da allora e' cominciata o scaduta un'offerta.
    fn vecchio(&self) -> bool {
        let ora = adesso();
        self.letto.is_none_or(|q| ora - q >= 3600 || self.conta(q) != self.conta(ora))
    }

    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let ora = adesso();
        self.contate = self.conta(ora);
        let Some(letti) = &self.letti else { return };
        let cerca = self.campi.testo("cerca").trim().to_lowercase();
        let vista = self.campi.indice("vista");
        for (i, o) in letti.offerte.iter().enumerate() {
            let vale = match vista {
                0 => o.tipo == Tipo::Gioco,
                1 => o.tipo == Tipo::Contenuto,
                2 => o.tipo == Tipo::Prova,
                _ => true,
            };
            if !vale || o.scaduta(ora) || !(o.nome.to_lowercase().contains(&cerca) || o.dove.to_lowercase().contains(&cerca)) {
                continue;
            }
            let valori = vec![o.nome.clone(), o.dove.clone(), tipo(o.tipo), o.valore.clone(), scadenza(o), o.link.clone()];
            // non ancora riscattabile: in grigio
            let tag = if o.comincia(ora).is_some() { Tag::Spento } else { Tag::Nessuno };
            self.tab.aggiungi(i, valori, Come::default().bloccato(true).tag(tag));
        }
    }

    /// L'offerta della riga scelta.
    fn scelta(&self) -> Option<&Offerta> {
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i))?;
        self.letti.as_ref()?.offerte.get(riga.ogg)
    }

    fn apri(indirizzo: &str, f: &mut Finestra) {
        match processo::apri_indirizzo(indirizzo) {
            // se poi il browser si e' aperto davvero non lo dice nessuno
            Ok(()) => f.stato(tf("Ho chiesto al browser di aprire {0}: riscattalo lì, col tuo account.", &[&indirizzo])),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
    }

    fn come_si_fa(o: &Offerta, f: &mut Finestra) {
        let mut testo = match (o.fonte, o.tipo) {
            ("Epic Games", Tipo::Contenuto) => t("Apri la pagina, entra col tuo account Epic e premi «Ottieni»: il prezzo dev'essere zero. È un'aggiunta: per usarla serve il gioco a cui appartiene."),
            ("Epic Games", _) => t("Apri la pagina, entra col tuo account Epic e premi «Ottieni»: il prezzo dev'essere zero. Il gioco resta tuo anche dopo la scadenza."),
            ("Steam", Tipo::Gioco) => t("Apri la pagina, entra col tuo account Steam e premi «Aggiungi all'account». Il gioco resta tuo anche dopo la scadenza."),
            ("Steam", Tipo::Contenuto) => t("Apri la pagina, entra col tuo account Steam e premi «Aggiungi all'account». È un'aggiunta: per usarla serve il gioco a cui appartiene."),
            _ => t("Apri la pagina, entra col tuo account e segui quello che chiede il sito."),
        };
        if !o.come.is_empty() {
            testo = format!("{testo}\n\n{}\n{}", t("Le istruzioni di GamerPower (in inglese):"), o.come);
        }
        testo.push_str("\n\n");
        testo.push_str(&t("Se un sito chiede una carta, la password di un altro account o di scaricare un programma sconosciuto, lascia perdere."));
        f.avviso(&o.nome, testo);
    }

    fn pulsanti(&self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let o = self.scelta().cloned();
        let gia = o.as_ref().is_some_and(|o| o.comincia(adesso()).is_none() && !o.scaduta(adesso()));
        ui.horizontal_wrapped(|ui| {
            let mut premuto = |testo: &str, attivo: bool| ui.add(Pulsante::new(t(testo), p).attivo(attivo)).clicked();
            let vai = premuto(segna("Vai a riscattarlo"), gia);
            let copia = premuto(segna("Copia l'indirizzo"), o.is_some());
            let come = premuto(segna("Come si riscatta"), o.is_some());
            if let Some(o) = &o {
                if vai {
                    Self::apri(&o.link, f);
                }
                if copia {
                    f.ctx().copy_text(o.link.clone());
                    f.stato(t("Indirizzo copiato."));
                }
                if come {
                    Self::come_si_fa(o, f);
                }
            }
            if premuto(segna("Giochi di Amazon Prime"), true) {
                Self::apri(PRIME, f);
            }
        });
        // la pagina della riga scelta, da premere: nella tabella l'indirizzo e' solo scritto
        if let Some(o) = &o {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&o.nome).strong());
                ui.hyperlink(&o.link);
            });
        }
    }
}

impl Scheda for Gratis {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Gratis"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        // va in rete: da solo solo se chi usa il programma l'ha chiesto con la spunta
        if self.campi.spunta("da_sola") && !f.occupato() && self.vecchio() {
            self.cerca(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let mut cambiato = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Cerca i giochi gratis"), p).stile(Stile::Accento).attivo(!f.occupato())).clicked() {
                self.cerca(f);
            }
            cambiato |= self.campi.campo(ui, "cerca", &t("Nome o negozio"), 200.0).changed();
            cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 210.0);
            self.campi.casella(ui, "da_sola", &t("Cerca da solo quando apro questa pagina"));
        });
        if cambiato || self.contate != self.conta(adesso()) {
            self.elenca(f);
        }
        ui.horizontal_wrapped(|ui| {
            let da_dove = t("L'elenco viene da Epic Games, Steam, IndieGala e GamerPower, che ricevono il tuo indirizzo IP. I giochi di Amazon Prime vogliono l'abbonamento e si vedono solo sul loro sito.");
            ui.label(RichText::new(da_dove).color(p.muto));
            ui.hyperlink_to("gamerpower.com", GAMERPOWER);
        });
        if let Some(r) = &self.letti
            && !r.mute.is_empty()
        {
            ui.label(RichText::new(tf("Non hanno risposto, e le loro offerte mancano: {0}.", &[&r.mute.join(", ")])).color(p.avviso()));
        }
        if self.letti.is_some() {
            if let Some(q) = self.letto {
                ui.label(RichText::new(tf("Elenco letto il {0}.", &[&quando(q, true)])).color(p.muto));
            }
            self.pulsanti(ui, f);
        }
        ui.add_space(4.0);
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/gratis.rs"]
mod prove;
