// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il widget sul desktop: una finestrella senza bordi con le misure del computer. E' un processo a
//! parte (`organizer --widget`): resta anche se Master Organizer si chiude. Parla con la sezione
//! «Monitor hardware» con tre file nella cartella dei dati: le scelte (`widget.json`), il blocco
//! che dice «sono aperto» e la richiesta di chiusura.

use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{RichText, Sense, Ui, ViewportCommand, vec2};
use organizer_core::{ambiente, t};
use serde_json::{Value, json};

use crate::sezioni::monitor::{Campionatore, pannello};
use crate::tema::{self, Palette, Tema};

/// L'argomento con cui l'eseguibile parte come widget.
pub const ARGOMENTO: &str = "--widget";

pub const LARGHEZZA: f32 = 260.0;

/// Che cosa mostra il widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scelte {
    pub cpu: bool,
    pub ram: bool,
    pub gpu: bool,
    pub dischi: bool,
    pub rete: bool,
    /// sempre in primo piano
    pub sopra: bool,
}

impl Default for Scelte {
    fn default() -> Self {
        Scelte { cpu: true, ram: true, gpu: true, dischi: true, rete: true, sopra: true }
    }
}

fn file(nome: &str) -> PathBuf {
    ambiente::cartella_dati().join(nome)
}

fn leggi_json() -> Value {
    fs::read_to_string(file("widget.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn scrivi_json(v: &Value) -> io::Result<()> {
    fs::create_dir_all(ambiente::cartella_dati())?;
    let nuovo = file("widget.json.nuovo");
    fs::write(&nuovo, v.to_string())?;
    fs::rename(nuovo, file("widget.json"))
}

impl Scelte {
    pub fn leggi() -> Scelte {
        let v = leggi_json();
        let si = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(true);
        Scelte { cpu: si("cpu"), ram: si("ram"), gpu: si("gpu"), dischi: si("dischi"), rete: si("rete"), sopra: si("sopra") }
    }

    /// Scrive le scelte; la posizione salvata resta.
    pub fn salva(&self) -> io::Result<()> {
        let mut v = leggi_json();
        for (chiave, si) in [
            ("cpu", self.cpu),
            ("ram", self.ram),
            ("gpu", self.gpu),
            ("dischi", self.dischi),
            ("rete", self.rete),
            ("sopra", self.sopra),
        ] {
            v[chiave] = Value::from(si);
        }
        scrivi_json(&v)
    }
}

/// Dove stava l'ultima volta (numeri assurdi, per esempio di uno schermo che non c'e' piu', no).
pub fn posizione() -> Option<[f32; 2]> {
    let v = leggi_json();
    let n = |k: &str| v.get(k).and_then(Value::as_f64).map(|n| n as f32).filter(|n| (-8000.0..16000.0).contains(n));
    Some([n("x")?, n("y")?])
}

/// Il blocco del widget: chi lo tiene e' il widget aperto. `None` = lo tiene gia' un altro.
fn blocco() -> Option<File> {
    fs::create_dir_all(ambiente::cartella_dati()).ok()?;
    let f = File::options().create(true).truncate(false).write(true).open(file("widget.blocco")).ok()?;
    f.try_lock().ok()?;
    Some(f)
}

/// C'e' un widget aperto?
pub fn aperto() -> bool {
    file("widget.blocco").exists() && blocco().is_none()
}

/// Fa partire il widget.
pub fn apri() -> io::Result<()> {
    let _ = fs::remove_file(file("widget.chiudi"));
    // nei collaudi non si lancia niente
    if cfg!(test) {
        return Ok(());
    }
    std::process::Command::new(std::env::current_exe()?).arg(ARGOMENTO).spawn().map(drop)
}

/// Chiede al widget aperto di chiudersi (lo fa entro un secondo).
pub fn chiudi() {
    let _ = fs::write(file("widget.chiudi"), b"");
}

pub struct Widget {
    letture: Campionatore,
    scelte: Scelte,
    tema: Tema,
    riletto: Instant,
    altezza: f32,
    salvata: Option<[f32; 2]>,
    /// il blocco «sono aperto», tenuto finche' vive il widget
    _mio: File,
}

impl Widget {
    /// `None` se un widget e' gia' aperto.
    pub fn nuovo(ctx: &egui::Context) -> Option<Widget> {
        let mio = blocco()?;
        let _ = fs::remove_file(file("widget.chiudi"));
        crate::caratteri::installa(ctx);
        let dati = ambiente::cartella_dati();
        tema::metti_aspetto(tema::leggi_aspetto(&dati));
        let tema = tema::leggi_scelta(&dati);
        tema::applica(ctx, tema);
        Some(Widget {
            letture: Campionatore::default(),
            scelte: Scelte::leggi(),
            tema,
            riletto: Instant::now(),
            altezza: 0.0,
            salvata: posizione(),
            _mio: mio,
        })
    }

    /// Una volta al secondo: richiesta di chiusura, scelte cambiate, posizione da ricordare.
    fn giro(&mut self, ctx: &egui::Context) {
        if self.riletto.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.riletto = Instant::now();
        if file("widget.chiudi").exists() {
            let _ = fs::remove_file(file("widget.chiudi"));
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let nuove = Scelte::leggi();
        if nuove.sopra != self.scelte.sopra {
            let livello = if nuove.sopra { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(livello));
        }
        self.scelte = nuove;
        let qui = ctx.input(|i| i.viewport().outer_rect).map(|r| [r.min.x.round(), r.min.y.round()]);
        if qui.is_some() && qui != self.salvata && !ctx.input(|i| i.pointer.any_down()) {
            self.salvata = qui;
            if let Some([x, y]) = qui {
                let mut v = leggi_json();
                v["x"] = Value::from(x);
                v["y"] = Value::from(y);
                let _ = scrivi_json(&v);
            }
        }
    }

    pub fn disegna(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.giro(&ctx);
        self.letture.campiona(&ctx);
        let p: &'static Palette = self.tema.palette();
        let tutto = ui.max_rect();
        ui.painter().rect_filled(tutto, 0.0, p.fondo);
        // si trascina da qualunque punto
        if ui.interact(tutto, ui.scope_id().with("trascina"), Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let dentro = ui.scope_builder(egui::UiBuilder::new().max_rect(tutto.shrink(10.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Master Organizer").size(11.5).color(p.muto));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let x = ui.add(egui::Button::new(RichText::new("×").color(p.tenue)).frame(false));
                    let nome = t("Chiudi il widget");
                    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &nome));
                    if x.on_hover_text(nome.clone()).clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });
            match &self.letture.ultima {
                Some(l) => pannello(ui, p, l, &self.letture.storia, &self.scelte, true),
                None => {
                    ui.spinner();
                }
            }
        });
        // la finestra e' alta quanto quello che contiene
        let alta = (dentro.response.rect.height() + 20.0).ceil();
        if (alta - self.altezza).abs() > 1.0 {
            self.altezza = alta;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(LARGHEZZA, alta)));
        }
    }
}

impl eframe::App for Widget {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.disegna(ui);
    }
}
