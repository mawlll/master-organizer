// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le partite salvate (League e Dota 2): elenco e, di quella scelta, tutti i numeri.

use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::giochi::storico;
use organizer_core::remoto::protocollo::{Riepilogo, VoceStorico};
use organizer_core::{t, tf};

#[derive(Default)]
pub struct Partite {
    voci: Vec<VoceStorico>,
    letto: Option<Instant>,
    aperta: Option<(String, Riepilogo)>,
}

fn quando(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default()
}

fn esito(e: &str) -> String {
    match e {
        "vinta" => t("Vittoria"),
        "persa" => t("Sconfitta"),
        _ => t("Esito non letto"),
    }
}

fn durata(s: Option<i64>) -> String {
    s.map(|s| format!("{}:{:02}", s / 60, s % 60)).unwrap_or_default()
}

/// Le sigle del gioco, uguali in tutte le lingue: sono intestazioni di colonna.
fn nome(cosa: &str) -> &str {
    match cosa {
        "livello" => "Lv",
        "kill" => "K",
        "morti" => "D",
        "assist" => "A",
        "cs" => "CS",
        "visione" => "Vision",
        "valore" => "Item gold",
        "oro" => "Gold",
        "danni_campioni" => "Dmg champ",
        "danni_totali" => "Dmg total",
        "danni_subiti" => "Dmg taken",
        "mitigati" => "Dmg mitigated",
        "danni_torri" => "Dmg turrets",
        "danni_obiettivi" => "Dmg obj",
        "cure" => "Heal",
        "ward_messi" => "Wards",
        "ward_tolti" => "Wards killed",
        "torri_distrutte" => "Turrets",
        "serie" => "Spree",
        "multi" => "Multikill",
        "doppie" => "x2",
        "triple" => "x3",
        "quadruple" => "x4",
        "penta" => "x5",
        "primo_sangue" => "First blood",
        "torri" => "Turrets",
        "inibitori" => "Inhibitors",
        "draghi" => "Dragons",
        "baroni" => "Barons",
        "vita_max" => "HP",
        "ad" => "AD",
        "ap" => "AP",
        "armatura" => "Armor",
        "resistenza" => "MR",
        "velocita_attacco" => "AS×100",
        "movimento" => "MS",
        "celerita" => "AH",
        altro => altro,
    }
}

impl Partite {
    pub fn disegna(&mut self, ui: &mut Ui) {
        if self.letto.is_none_or(|x| x.elapsed() > Duration::from_secs(10)) {
            self.letto = Some(Instant::now());
            self.voci = storico::elenco();
        }
        ui.label(tf("Salvate solo su questo PC, in {0}: al massimo {1} partite, per {2} giorni.", &[&storico::cartella().display(), &storico::QUANTE, &storico::GIORNI]));
        if self.voci.is_empty() {
            ui.label(t("Ancora nessuna partita. Si salvano col Remoto acceso."));
        }
        egui::ScrollArea::vertical().id_salt("partite").max_height(180.0).show(ui, |ui| {
            for v in &self.voci {
                let kda = v.kda.map(|k| format!("{} / {} / {}", k[0], k[1], k[2])).unwrap_or_default();
                let riga = format!("{}  ·  {}  ·  {}  ·  {}  ·  {}  ·  {}", quando(v.quando), v.gioco, v.personaggio, esito(&v.esito), durata(v.durata), kda);
                let scelta = self.aperta.as_ref().is_some_and(|a| a.0 == v.id);
                if ui.selectable_label(scelta, riga).clicked() {
                    self.aperta = if scelta { None } else { storico::leggi(&v.id).map(|r| (v.id.clone(), r)) };
                }
            }
        });
        if let Some((id, r)) = &self.aperta {
            dettaglio(ui, r);
            if r.partita.gioco == "dota2"
                && let Some(siti) = r.partita.id_partita.as_deref().and_then(storico::siti_dota)
            {
                ui.horizontal(|ui| {
                    for (sito, dove) in siti {
                        ui.hyperlink_to(tf("Apri su {0}", &[&sito]), dove);
                    }
                });
            }
            if ui.button(t("Elimina questa partita")).clicked() {
                storico::elimina(id);
                self.aperta = None;
                self.letto = None;
            }
        }
    }
}

fn dettaglio(ui: &mut Ui, r: &Riepilogo) {
    ui.separator();
    ui.label(RichText::new(format!("{}  ·  {}", esito(&r.esito), durata(r.partita.orologio))).strong());
    let Some(tab) = &r.tabella else {
        if let Some(k) = r.partita.kda {
            ui.label(format!("{}  {} / {} / {}", r.partita.personaggio.clone().unwrap_or_default(), k[0], k[1], k[2]));
        }
        for v in &r.partita.voci {
            ui.label(format!("{}: {}", nome(&v.cosa), v.valore));
        }
        return;
    };
    let squadre: Vec<String> = tab.squadre.iter().map(|(c, a, b)| format!("{} {a} – {b}", nome(c))).collect();
    ui.label(squadre.join("   ·   "));
    // le colonne che almeno uno ha
    let mut colonne: Vec<&str> = Vec::new();
    for (c, _) in tab.giocatori.iter().flat_map(|g| &g.stat) {
        if !colonne.contains(&c.as_str()) {
            colonne.push(c);
        }
    }
    egui::ScrollArea::horizontal().id_salt("tabella").show(ui, |ui| {
        egui::Grid::new("giocatori").striped(true).show(ui, |ui| {
            ui.label(t("Campione"));
            for c in &colonne {
                ui.label(RichText::new(nome(c)).small());
            }
            ui.end_row();
            let mut righe: Vec<_> = tab.giocatori.iter().collect();
            righe.sort_by_key(|g| !g.nostro);
            for g in righe {
                let squadra = if g.nostro { t("noi") } else { t("loro") };
                let chi = RichText::new(format!("{} ({squadra})", g.campione));
                ui.label(if g.io { chi.strong() } else { chi });
                for c in &colonne {
                    ui.label(g.stat.iter().find(|x| x.0 == *c).map(|x| x.1.to_string()).unwrap_or_default());
                }
                ui.end_row();
            }
        });
    });
    if !tab.campione.is_empty() {
        let mie: Vec<String> = tab.campione.iter().map(|(c, v)| format!("{} {v}", nome(c))).collect();
        ui.label(mie.join("   ·   "));
    }
    if !tab.dal_client {
        ui.label(t("Danni, oro totale e cure non sono stati letti dal client: restano i numeri visti in partita."));
    }
}
