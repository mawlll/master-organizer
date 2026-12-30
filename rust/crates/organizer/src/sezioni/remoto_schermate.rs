// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Schermate di gioco»: cosa mostra il telefono in partita, con l'anteprima. I dati dell'anteprima sono di esempio; i
//! blocchi sono quelli di `PannelloGioco.kt` e `Negozio.kt`, nello stesso ordine e coi colori dei temi scuri.

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use organizer_core::giochi::schermate::{self, OBIETTIVI, PANNELLO, PROFILI};
use organizer_core::remoto::protocollo::Schermata;
use organizer_core::{t, tf};

use super::{Remoto, TITOLO, vero};
use crate::pulsanti::Pulsante;
use crate::scheda::Finestra;

/// Il telefono disegnato: di traverso, come sta in partita.
const LARGO: f32 = 640.0;
const ALTO: f32 = 300.0;

pub struct Schermate {
    /// il gioco scelto ([`schermate::Profilo::chiave`])
    pub gioco: &'static str,
    pub scelta: Schermata,
    /// la pagina che l'anteprima mostra
    pub pagina: String,
    /// i blocchi che l'ultima anteprima ha disegnato
    pub disegnati: Vec<&'static str>,
    letta: bool,
}

impl Default for Schermate {
    fn default() -> Self {
        Schermate { gioco: "dota2", scelta: schermate::predefinita("dota2"), pagina: PANNELLO.to_string(), disegnati: Vec::new(), letta: false }
    }
}

impl Schermate {
    pub fn scegli(&mut self, gioco: &'static str) {
        self.gioco = gioco;
        self.pagina = PANNELLO.to_string();
        self.letta = false;
        self.leggi();
    }

    fn leggi(&mut self) {
        if !self.letta {
            self.scelta = if vero() { schermate::di(self.gioco) } else { schermate::predefinita(self.gioco) };
            self.letta = true;
        }
    }
}

fn nome_gioco(chiave: &str) -> String {
    match chiave {
        "dota2" => "Dota 2".into(),
        "cs2" => "Counter-Strike 2".into(),
        "lol" => "League of Legends".into(),
        "rocketleague" => "Rocket League".into(),
        "sc2" => "StarCraft II".into(),
        "forza" => "Forza Horizon 5".into(),
        "assetto" => "Assetto Corsa".into(),
        _ => t("Altri giochi"),
    }
}

fn nome_pagina(pagina: &str) -> String {
    match pagina {
        "build" => t("Build"),
        "negozio" => t("Negozio"),
        OBIETTIVI => t("Obiettivi"),
        _ => t("Pannello"),
    }
}

pub(super) fn nome_blocco(gioco: &str, blocco: &str) -> String {
    match blocco {
        "personaggio" => match gioco {
            "cs2" => t("Squadra, vita e armatura"),
            "lol" => t("Campione, vita e mana"),
            "sc2" => t("Razze"),
            _ => t("Eroe, vita e mana"),
        },
        "risultato" if gioco == "rocketleague" => t("Punteggio"),
        "risultato" => t("Uccisioni, morti e assist"),
        "tempo" => t("Tempo di partita"),
        "soldi" if gioco == "cs2" => t("Soldi"),
        "soldi" => t("Oro"),
        "numeri" => t("Altri numeri"),
        "riscatto" => t("Riscatto"),
        // League dice solo gli oggetti, senza tempi
        "ricariche" if gioco == "lol" => t("Oggetti"),
        "ricariche" => t("Ricariche"),
        "computer" => t("Il computer in una riga"),
        "tachimetro" => t("Velocità e marcia"),
        "contagiri" => t("Contagiri"),
        "pedali" => t("Pedali"),
        "gomme" => t("Gomme"),
        "tempi" => t("Tempi sul giro"),
        "gpu" => "GPU".into(),
        "cpu" => "CPU".into(),
        "memoria" => t("Memoria"),
        "vram" => t("Memoria video"),
        "rete" => t("Rete"),
        _ => t("Dischi"),
    }
}

impl Remoto {
    /// Cambia la schermata del gioco scelto: si salva subito, il telefono la vede alla lettura dopo.
    fn metti_schermata(&mut self, s: Schermata, f: &mut Finestra) {
        let v = &mut self.schermate;
        v.scelta = schermate::sistema(v.gioco, &s);
        if !v.scelta.pagine.contains(&v.pagina) {
            v.pagina = PANNELLO.to_string();
        }
        if vero()
            && let Err(e) = schermate::salva(v.gioco, &v.scelta)
        {
            f.mostra_errore(&t(TITOLO), e);
        }
    }

    pub(super) fn disegna_schermate(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.schermate.leggi();
        ui.label(RichText::new(t("Scegli cosa mostra il telefono durante la partita: le pagine, in che ordine si scorrono col dito e i blocchi del pannello. Vale subito, anche a partita aperta. Sul telefono serve Master Organizer aggiornato: uno di prima mostra tutto come al solito.")).color(p.muto));
        ui.horizontal_wrapped(|ui| {
            for x in &PROFILI {
                if ui.selectable_label(self.schermate.gioco == x.chiave, nome_gioco(x.chiave)).clicked() {
                    self.schermate.scegli(x.chiave);
                }
            }
        });
        let gioco = self.schermate.gioco;
        let profilo = schermate::profilo(gioco);
        let mut nuova = None;
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.set_width(290.0);
                let s = &self.schermate.scelta;
                if profilo.pagine.len() > 1 {
                    ui.label(RichText::new(t("Pagine, da sinistra a destra")).strong().color(p.testo));
                    // quelle accese nel loro ordine, poi quelle spente
                    let spente = profilo.pagine.iter().filter(|x| !s.pagine.iter().any(|y| y == *x)).map(ToString::to_string);
                    for (i, pagina) in s.pagine.iter().cloned().chain(spente).enumerate() {
                        let accesa = i < s.pagine.len();
                        ui.horizontal(|ui| {
                            let mut si = accesa;
                            if ui.add_enabled(pagina != PANNELLO, egui::Checkbox::new(&mut si, nome_pagina(&pagina))).changed() {
                                let mut n = s.clone();
                                if si {
                                    n.pagine.push(pagina.clone());
                                } else {
                                    n.pagine.retain(|x| *x != pagina);
                                }
                                nuova = Some(n);
                            }
                            if accesa {
                                for (testo, di, si) in [(t("Più a sinistra"), i.wrapping_sub(1), i > 0), (t("Più a destra"), i + 1, i + 1 < s.pagine.len())] {
                                    if ui.add_enabled(si, egui::Button::new(testo).small()).clicked() {
                                        let mut n = s.clone();
                                        n.pagine.swap(i, di);
                                        nuova = Some(n);
                                    }
                                }
                            }
                        });
                    }
                    ui.label(RichText::new(t("Il pannello c’è sempre, ed è la pagina da cui si parte.")).color(p.muto));
                }
                ui.label(RichText::new(t("Blocchi del pannello")).strong().color(p.testo));
                for b in profilo.blocchi {
                    let mut si = !s.nascosti.iter().any(|x| x == b);
                    if ui.checkbox(&mut si, nome_blocco(gioco, b)).changed() {
                        let mut n = s.clone();
                        if si {
                            n.nascosti.retain(|x| x != b);
                        } else {
                            n.nascosti.push((*b).to_string());
                        }
                        nuova = Some(n);
                    }
                }
                if ui.add_enabled(*s != schermate::predefinita(gioco), Pulsante::new(t("Torna com’era"), p)).clicked() {
                    nuova = Some(schermate::predefinita(gioco));
                }
            });
            ui.vertical(|ui| {
                let scala = (ui.available_width() / LARGO).clamp(0.6, 1.0);
                let (r, pittore) = ui.allocate_painter(vec2(LARGO * scala, ALTO * scala), Sense::hover());
                let v = &self.schermate;
                let disegnati = anteprima(&pittore, r.rect.min, scala, v.gioco, &v.scelta, &v.pagina);
                self.schermate.disegnati = disegnati;
                if self.schermate.scelta.pagine.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("Anteprima della pagina")).color(p.muto));
                        for x in self.schermate.scelta.pagine.clone() {
                            if ui.selectable_label(self.schermate.pagina == x, nome_pagina(&x)).clicked() {
                                self.schermate.pagina = x;
                            }
                        }
                    });
                }
                ui.set_max_width(LARGO * scala);
                ui.label(RichText::new(t("Anteprima con dati di esempio, non di una partita vera. Build, Negozio e Obiettivi compaiono sul telefono solo quando il gioco li dà.")).strong().color(p.testo));
                if self.schermate.gioco != "altri" {
                    ui.label(RichText::new(t("Finché la partita non arriva, il telefono mostra i numeri del computer interi.")).color(p.muto));
                }
            });
        });
        if let Some(n) = nuova {
            self.metti_schermata(n, f);
        }
    }
}

// --- l'anteprima ---------------------------------------------------------------------------------

const SFONDO: Color32 = Color32::from_rgb(0x10, 0x14, 0x18);
const TESTO: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEB);
const TENUE: Color32 = Color32::from_rgb(0x9A, 0xA2, 0xAC);
const RIGA: Color32 = Color32::from_rgb(0x39, 0x41, 0x4B);
// le tinte dei temi scuri dell'app (`SU_SCURO`)
const VERDE: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
const ARANCIO: Color32 = Color32::from_rgb(0xFF, 0xA9, 0x4D);
const BLU: Color32 = Color32::from_rgb(0x6C, 0xB6, 0xFF);
const CIANO: Color32 = Color32::from_rgb(0x4F, 0xD8, 0xEB);
const VIOLA: Color32 = Color32::from_rgb(0xC4, 0x9B, 0xFF);
const ORO: Color32 = Color32::from_rgb(0xFF, 0xD2, 0x4A);
const ROSA: Color32 = Color32::from_rgb(0xFF, 0x8F, 0xC7);

/// Il foglio dello schermo, in punti di un telefono 640×300.
struct Foglio<'a> {
    p: &'a Painter,
    o: Pos2,
    s: f32,
}

impl Foglio<'_> {
    fn r(&self, x: f32, y: f32, l: f32, a: f32) -> Rect {
        Rect::from_min_size(self.o + vec2(x, y) * self.s, vec2(l, a) * self.s)
    }

    /// Un testo che non esce dalla sua larghezza.
    fn testo(&self, x: f32, y: f32, l: f32, testo: impl ToString, punti: f32, colore: Color32) {
        let p = self.p.with_clip_rect(self.r(x, y - 2.0, l, punti * 1.6 + 4.0).intersect(self.p.clip_rect()));
        p.text(self.o + vec2(x, y) * self.s, Align2::LEFT_TOP, testo, FontId::proportional(punti * self.s), colore);
    }

    fn pieno(&self, x: f32, y: f32, l: f32, a: f32, colore: Color32) {
        self.p.rect_filled(self.r(x, y, l, a), CornerRadius::same(2), colore);
    }

    fn bordo(&self, x: f32, y: f32, l: f32, a: f32, colore: Color32) {
        self.p.rect_stroke(self.r(x, y, l, a), CornerRadius::same(6), Stroke::new(1.0, colore), StrokeKind::Inside);
    }

    fn barra(&self, x: f32, y: f32, l: f32, quota: f32, colore: Color32) {
        self.pieno(x, y, l, 4.0, RIGA);
        self.pieno(x, y, l * quota, 4.0, colore);
    }

    fn grafico(&self, x: f32, y: f32, l: f32, a: f32, colore: Color32) {
        for v in [0.0, 0.5, 1.0] {
            self.pieno(x, y + a * v, l, 1.0, RIGA);
        }
        let punti = [0.55, 0.6, 0.42, 0.48, 0.3, 0.38, 0.25, 0.4, 0.33, 0.28];
        let linea: Vec<Pos2> = punti.iter().enumerate().map(|(i, v)| self.o + vec2(x + l * i as f32 / 9.0, y + a * v) * self.s).collect();
        self.p.add(egui::Shape::line(linea, Stroke::new(2.0 * self.s, colore)));
    }
}

/// Disegna il telefono con la pagina scelta; torna i blocchi disegnati.
fn anteprima(p: &Painter, o: Pos2, s: f32, gioco: &str, scelta: &Schermata, pagina: &str) -> Vec<&'static str> {
    let telefono = Rect::from_min_size(o, vec2(LARGO, ALTO) * s);
    p.rect_filled(telefono, CornerRadius::same(24), Color32::BLACK);
    p.rect_stroke(telefono, CornerRadius::same(24), Stroke::new(1.5, TENUE), StrokeKind::Inside);
    p.rect_filled(telefono.shrink(8.0 * s), CornerRadius::same(16), SFONDO);
    let f = Foglio { p, o: o + vec2(24.0, 14.0) * s, s };
    // la testata: indietro, gioco, tasti, ora
    f.testo(0.0, 2.0, 20.0, "←", 18.0, TESTO);
    f.testo(30.0, 0.0, 250.0, nome_gioco(gioco), 16.0, TESTO);
    f.testo(30.0, 19.0, 250.0, tf("Si gioca da {0}", &[&"12 min"]), 10.0, TENUE);
    let mut x = 530.0;
    for altra in scelta.pagine.iter().rev().filter(|x| *x != PANNELLO) {
        x -= 96.0;
        f.bordo(x, 3.0, 88.0, 26.0, if altra == pagina { BLU } else { RIGA });
        f.testo(x + 14.0, 9.0, 70.0, nome_pagina(altra), 11.0, TESTO);
    }
    f.testo(544.0, 6.0, 50.0, "21:47", 16.0, TESTO);
    let mut disegnati = Vec::new();
    match pagina {
        "negozio" => negozio(&f, &mut disegnati),
        "build" => build(&f, gioco, &mut disegnati),
        OBIETTIVI => obiettivi(&f, &mut disegnati),
        _ if gioco == "forza" || gioco == "assetto" => guida(&f, gioco, scelta, &mut disegnati),
        _ if gioco == "altri" => numeri(&f, scelta, &mut disegnati),
        _ => partita(&f, gioco, scelta, &mut disegnati),
    }
    let quante = scelta.pagine.len();
    if quante > 1 {
        for (i, x) in scelta.pagine.iter().enumerate() {
            let c = f.o + vec2(296.0 + (i as f32 - (quante - 1) as f32 / 2.0) * 14.0, 268.0) * s;
            p.circle_filled(c, 3.5 * s, if x == pagina { TESTO } else { RIGA });
        }
    }
    disegnati
}

fn partita(f: &Foglio, gioco: &str, scelta: &Schermata, disegnati: &mut Vec<&'static str>) {
    let visti: Vec<&'static str> = schermate::profilo(gioco).blocchi.iter().copied().filter(|b| !scelta.nascosti.iter().any(|x| x == b)).collect();
    disegnati.extend(&visti);
    let c = |b: &str| visti.contains(&b);
    let in_alto: Vec<&str> = ["personaggio", "risultato", "tempo", "soldi"].into_iter().filter(|b| c(b)).collect();
    let largo = 592.0 / in_alto.len().max(1) as f32;
    for (i, b) in in_alto.iter().enumerate() {
        let x = largo * i as f32;
        let l = largo - 20.0;
        let (tinta, titolo) = match *b {
            "personaggio" => (BLU, None),
            "risultato" if gioco == "rocketleague" => (VERDE, Some(t("Punteggio"))),
            "risultato" => (VERDE, Some(t("Uccisioni / morti / assist"))),
            "tempo" => (BLU, Some(t("Tempo"))),
            _ => (ORO, Some(nome_blocco(gioco, "soldi"))),
        };
        f.pieno(x, 42.0, 3.0, 66.0, tinta);
        let x = x + 10.0;
        match titolo {
            Some(titolo) => {
                f.testo(x, 42.0, l, titolo, 10.0, tinta);
                let valore = match *b {
                    "risultato" if gioco == "rocketleague" => "2 – 1",
                    "risultato" => "7 / 2 / 11",
                    "tempo" => "3:42",
                    _ => "2,450",
                };
                f.testo(x, 56.0, l, valore, 28.0, tinta);
                if *b == "risultato" && gioco != "rocketleague" {
                    f.testo(x, 92.0, l, format!("{} · 18:24", tf("Noi {0}, loro {1}", &[&12, &9])), 10.0, TENUE);
                }
            }
            None if gioco == "sc2" => f.testo(x, 44.0, l, "Terran – Zerg", 16.0, TESTO),
            None => {
                let (chi, seconda) = match gioco {
                    "cs2" => ("CT", t("Armatura")),
                    "lol" => ("18 · Ahri", t("Mana")),
                    _ => ("18 · Axe", t("Mana")),
                };
                f.testo(x, 42.0, l, chi, 16.0, TESTO);
                // in Counter-Strike vita e armatura arrivano a 100
                let (vita, resto) = if gioco == "cs2" { ("87 / 100", "55 / 100") } else { ("1240 / 1800", "310 / 600") };
                f.testo(x, 66.0, l, format!("{}  {vita}", t("Vita")), 10.0, VERDE);
                f.barra(x, 80.0, l, 0.69, VERDE);
                f.testo(x, 88.0, l, format!("{seconda}  {resto}"), 10.0, BLU);
                f.barra(x, 102.0, l, 0.52, BLU);
            }
        }
    }
    let mut caselle: Vec<(String, &str, Color32)> = Vec::new();
    if c("numeri") {
        let voci: Vec<(String, &str, Color32)> = match gioco {
            "dota2" => vec![(t("Last hit"), "142", VERDE), (t("Deny"), "9", ROSA), (t("Oro al minuto"), "512", ORO), (t("Esperienza al minuto"), "603", VIOLA)],
            "cs2" => vec![(t("Round"), "14", BLU), (t("Arma"), "ak47", CIANO), (t("Colpi"), "24", CIANO), (t("Uccisioni nel round"), "2", VERDE), (t("MVP"), "3", ORO)],
            "lol" => vec![(t("Last hit"), "142", VERDE)],
            _ => vec![(t("Gol"), "2", BLU), (t("Assist"), "1", BLU), (t("Parate"), "3", BLU), (t("Tiri"), "5", BLU), (t("Punteggio"), "420", BLU)],
        };
        caselle.extend(voci);
    }
    if c("riscatto") {
        caselle.push((t("Riscatto"), "1,980", ORO));
    }
    for (i, (nome, valore, tinta)) in caselle.iter().enumerate() {
        let x = 99.0 * (i % 6) as f32;
        f.pieno(x, 120.0, 3.0, 32.0, *tinta);
        f.testo(x + 9.0, 120.0, 84.0, nome, 10.0, *tinta);
        f.testo(x + 9.0, 135.0, 84.0, *valore, 14.0, *tinta);
    }
    if c("ricariche") {
        let voci: &[(&str, Color32)] = if gioco == "lol" { &[("Doran’s Blade", TENUE), ("Health Potion ×2", TENUE)] } else { &[("Berserker’s Call", VERDE), ("Blink 7 s", ARANCIO), ("Culling Blade 42 s", ARANCIO)] };
        for (i, (nome, tinta)) in voci.iter().enumerate() {
            f.testo(150.0 * i as f32, 168.0, 140.0, *nome, 12.0, *tinta);
        }
    }
    if c("computer") {
        for (i, (testo, tinta)) in [("GPU 63% 71 °C", VIOLA), ("CPU 38% 58 °C", BLU), ("RAM 11 GB", CIANO), ("VRAM 6 GB", ROSA)].into_iter().enumerate() {
            f.testo(120.0 * i as f32, 236.0, 115.0, testo, 11.0, tinta);
        }
    }
}

/// I numeri del computer, come per un gioco che non racconta la partita.
fn numeri(f: &Foglio, scelta: &Schermata, disegnati: &mut Vec<&'static str>) {
    let visti: Vec<&'static str> = schermate::profilo("altri").blocchi.iter().copied().filter(|b| !scelta.nascosti.iter().any(|x| x == b)).collect();
    disegnati.extend(&visti);
    let grandi: Vec<_> = [("gpu", "63%", "71 °C", VIOLA), ("cpu", "38%", "58 °C", BLU)].into_iter().filter(|x| visti.contains(&x.0)).collect();
    let largo = 592.0 / grandi.len().max(1) as f32;
    for (i, (nome, uso, gradi, tinta)) in grandi.iter().enumerate() {
        let x = largo * i as f32;
        f.pieno(x, 42.0, 3.0, 150.0, *tinta);
        f.testo(x + 10.0, 42.0, 100.0, nome.to_uppercase(), 11.0, *tinta);
        f.testo(x + 10.0, 56.0, 120.0, *uso, 48.0, VERDE);
        f.testo(x + 130.0, 82.0, 80.0, *gradi, 18.0, VERDE);
        f.grafico(x + 10.0, 122.0, largo - 32.0, 66.0, *tinta);
    }
    let piccole: Vec<_> = [
        ("memoria", t("Memoria"), "11 GB", "/ 32 GB", CIANO),
        ("vram", t("Memoria video"), "6 GB", "/ 12 GB", ROSA),
        ("rete", t("Rete"), "↓ 4 MB/s", "↑ 1 MB/s", VERDE),
        ("dischi", t("Dischi"), "R 20 MB/s", "W 3 MB/s", ORO),
    ]
    .into_iter()
    .filter(|x| visti.contains(&x.0))
    .collect();
    for (i, (_, titolo, valore, sotto, tinta)) in piccole.iter().enumerate() {
        let x = 148.0 * i as f32;
        f.pieno(x, 206.0, 3.0, 46.0, *tinta);
        f.testo(x + 10.0, 206.0, 134.0, titolo, 10.0, *tinta);
        f.testo(x + 10.0, 220.0, 134.0, *valore, 14.0, TESTO);
        f.testo(x + 10.0, 238.0, 134.0, *sotto, 11.0, TENUE);
    }
}

/// Un oggetto del negozio; quello comprabile ha il bordo verde.
fn voce(f: &Foglio, x: f32, y: f32, n: usize, costo: &str, comprabile: bool) {
    f.bordo(x, y, 140.0, 40.0, if comprabile { VERDE } else { RIGA });
    f.pieno(x + 6.0, y + 8.0, 32.0, 24.0, RIGA);
    f.testo(x + 44.0, y + 6.0, 92.0, tf("Oggetto {0}", &[&n]), 11.0, TESTO);
    f.testo(x + 44.0, y + 23.0, 92.0, costo, 10.0, if comprabile { VERDE } else { TENUE });
}

fn negozio(f: &Foglio, disegnati: &mut Vec<&'static str>) {
    disegnati.push("negozio");
    f.bordo(0.0, 42.0, 190.0, 30.0, RIGA);
    f.testo(10.0, 50.0, 175.0, t("Cerca un oggetto"), 11.0, TENUE);
    f.testo(204.0, 49.0, 110.0, format!("{}: 2,450", t("Oro")), 13.0, TESTO);
    f.bordo(330.0, 44.0, 64.0, 26.0, BLU);
    f.testo(340.0, 50.0, 50.0, t("Tutti"), 11.0, TESTO);
    for (i, (costo, comprabile)) in [("500", true), ("1,400", true), ("2,300", true), ("4,200", false)].into_iter().cycle().take(12).enumerate() {
        voce(f, 148.0 * (i % 4) as f32, 82.0 + 46.0 * (i / 4) as f32, i + 1, costo, comprabile);
    }
    f.testo(0.0, 236.0, 590.0, t("Solo da guardare: il telefono non compra niente."), 9.0, TENUE);
}

fn build(f: &Foglio, gioco: &str, disegnati: &mut Vec<&'static str>) {
    disegnati.push("build");
    f.testo(0.0, 42.0, 590.0, t("Build di base"), 13.0, BLU);
    let lol = gioco == "lol";
    f.testo(0.0, 62.0, 590.0, if lol { "Ahri" } else { "Axe" }, 18.0, TESTO);
    for (fase, y) in [(t("Oggetti iniziali"), 90.0), (t("Oggetti principali"), 158.0)] {
        f.testo(0.0, y, 590.0, fase, 11.0, TESTO);
        for i in 0..4 {
            voce(f, 148.0 * i as f32, y + 18.0, i + 1, if y < 100.0 { "500" } else { "2,300" }, y < 100.0);
        }
    }
    // in League i set di oggetti non dicono l'ordine delle abilita'
    if !lol {
        f.testo(0.0, 232.0, 590.0, format!("{}: 1. Berserker’s Call   2. Counter Helix", t("Ordine delle abilità")), 11.0, TENUE);
    }
}

fn obiettivi(f: &Foglio, disegnati: &mut Vec<&'static str>) {
    disegnati.push(OBIETTIVI);
    f.testo(0.0, 42.0, 300.0, tf("Sbloccati {0} di {1}", &[&12, &40]), 13.0, ORO);
    f.bordo(330.0, 40.0, 190.0, 26.0, RIGA);
    f.testo(340.0, 46.0, 175.0, t("Cerca un obiettivo"), 11.0, TENUE);
    for i in 0..4usize {
        let y = 76.0 + 40.0 * i as f32;
        let fatto = i < 2;
        f.bordo(0.0, y, 590.0, 36.0, if i == 0 { ORO } else { RIGA });
        f.testo(10.0, y + 4.0, 440.0, tf("Obiettivo {0}", &[&(i + 1)]), 12.0, TESTO);
        f.testo(10.0, y + 20.0, 440.0, t("Che cosa bisogna fare"), 10.0, TENUE);
        let come = match i {
            0 => t("Fissato in cima"),
            _ if fatto => t("Sbloccato"),
            _ => t("Da sbloccare"),
        };
        f.testo(470.0, y + 12.0, 115.0, come, 11.0, if fatto { VERDE } else { TENUE });
    }
}

/// Il cruscotto dei giochi di guida.
fn guida(f: &Foglio, gioco: &str, scelta: &Schermata, disegnati: &mut Vec<&'static str>) {
    let visti: Vec<&'static str> = schermate::profilo(gioco).blocchi.iter().copied().filter(|b| !scelta.nascosti.iter().any(|x| x == b)).collect();
    disegnati.extend(&visti);
    let c = |b: &str| visti.contains(&b);
    if c("contagiri") {
        f.barra(0.0, 44.0, 592.0, 0.78, ARANCIO);
        f.testo(0.0, 52.0, 300.0, "6,240 / 8,000", 11.0, TENUE);
    }
    if c("tachimetro") {
        f.testo(0.0, 70.0, 220.0, "214", 72.0, TESTO);
        f.testo(0.0, 150.0, 220.0, "km/h", 14.0, TENUE);
        f.testo(240.0, 70.0, 80.0, "4", 72.0, ORO);
    }
    if c("pedali") {
        for (i, (nome, quota, tinta)) in [(t("Acceleratore"), 0.9, VERDE), (t("Freno"), 0.2, ARANCIO)].into_iter().enumerate() {
            let y = 80.0 + 30.0 * i as f32;
            f.testo(330.0, y, 120.0, nome, 10.0, tinta);
            f.barra(330.0, y + 16.0, 120.0, quota, tinta);
        }
    }
    if c("gomme") {
        for (i, gradi) in ["82 °C", "85 °C", "78 °C", "80 °C"].into_iter().enumerate() {
            f.testo(480.0 + 56.0 * (i % 2) as f32, 80.0 + 24.0 * (i / 2) as f32, 54.0, gradi, 12.0, CIANO);
        }
    }
    if c("tempi") {
        for (i, (nome, tempo)) in [(t("Giro"), "0:42.310"), (t("Ultimo"), "1:31.204"), (t("Migliore"), "1:29.877")].into_iter().enumerate() {
            let x = 198.0 * i as f32;
            f.testo(x, 180.0, 180.0, nome, 10.0, BLU);
            f.testo(x, 196.0, 180.0, tempo, 20.0, TESTO);
        }
    }
    if c("computer") {
        for (i, (testo, tinta)) in [("GPU 63% 71 °C", VIOLA), ("CPU 38% 58 °C", BLU), ("RAM 11 GB", CIANO), ("VRAM 6 GB", ROSA)].into_iter().enumerate() {
            f.testo(120.0 * i as f32, 236.0, 115.0, testo, 11.0, tinta);
        }
    }
}
