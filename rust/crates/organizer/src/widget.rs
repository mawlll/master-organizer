// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il widget sul desktop: una finestrella senza bordi con le misure del computer. E' un processo a
//! parte (`organizer --widget`): vive solo finche' Master Organizer e' acceso. Parla con la sezione
//! «Monitor hardware» con tre file nella cartella dei dati: le scelte (`widget.json`), il blocco
//! che dice «sono aperto» e la richiesta di chiusura. Ci sono poi i widget piccoli (le targhette,
//! `organizer --widget <numero>`), ognuno col suo blocco, la sua chiusura e il suo posto. Col
//! tasto destro su una targhetta: le sue impostazioni nel programma, o nasconderla.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Sense, Ui, ViewportCommand, vec2};
use organizer_core::rete_pc::{Contatore, Passaggio};
use organizer_core::{ambiente, t};
use serde_json::{Value, json};

use crate::sezioni::monitor::{Campionatore, pannello};
use crate::sezioni::rete::Rete;
use crate::targhetta::Targhetta;
use crate::tema::{self, Palette, Tema};

/// L'argomento con cui l'eseguibile parte come widget.
pub const ARGOMENTO: &str = "--widget";

pub const LARGHEZZA: f32 = 260.0;
/// La targhetta appena nata: poi prende la misura di quello che scrive.
pub const MINI: [f32; 2] = [220.0, 30.0];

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

/// Le scelte salvate. Senza il file sono vuote; se c'e' ma non si legge e' un errore, altrimenti
/// chi riscrive perderebbe tutti i widget.
pub(crate) fn leggi_json() -> io::Result<Value> {
    let testo = match fs::read_to_string(file("widget.json")) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(e),
    };
    serde_json::from_str(&testo).ok().filter(Value::is_object).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Cambia le scelte salvate mentre nessun altro (la finestra, un widget) le tocca.
pub(crate) fn modifica_json<R>(cambia: impl FnOnce(&mut Value) -> R) -> io::Result<R> {
    let f = file("widget.json");
    organizer_core::condiviso::sotto_lucchetto(&f, || {
        let mut v = match leggi_json() {
            // rovinato: se ne tiene una copia e si riparte
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                fs::rename(&f, f.with_extension("broken"))?;
                json!({})
            }
            altro => altro?,
        };
        let r = cambia(&mut v);
        organizer_core::condiviso::scrivi(&f, &v.to_string())?;
        Ok(r)
    })?
}

impl Scelte {
    pub fn leggi() -> Scelte {
        let v = leggi_json().unwrap_or_default();
        let si = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(true);
        Scelte { cpu: si("cpu"), ram: si("ram"), gpu: si("gpu"), dischi: si("dischi"), rete: si("rete"), sopra: si("sopra") }
    }

    /// Scrive le scelte; la posizione salvata resta.
    pub fn salva(&self) -> io::Result<()> {
        modifica_json(|v| {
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
        })
    }
}

/// Dove stava l'ultima volta (numeri assurdi, per esempio di uno schermo che non c'e' piu', no).
pub fn posizione() -> Option<[f32; 2]> {
    let v = leggi_json().ok()?;
    let n = |k: &str| v.get(k).and_then(Value::as_f64).map(|n| n as f32).filter(|n| (-8000.0..16000.0).contains(n));
    Some([n("x")?, n("y")?])
}

/// I file di un widget: `None` = quello grande, `Some(numero)` = una targhetta.
fn suo(quale: Option<u32>, che: &str) -> PathBuf {
    match quale {
        None => file(&format!("widget.{che}")),
        Some(n) => file(&format!("widget-{n}.{che}")),
    }
}

/// Il blocco su un file: chi lo tiene e' aperto. `None` = lo tiene gia' un altro.
fn blocca(dove: PathBuf) -> Option<File> {
    fs::create_dir_all(ambiente::cartella_dati()).ok()?;
    let f = File::options().create(true).truncate(false).write(true).open(dove).ok()?;
    f.try_lock().ok()?;
    Some(f)
}

fn blocco(quale: Option<u32>) -> Option<File> {
    blocca(suo(quale, "blocco"))
}

/// Quel widget e' aperto?
pub fn aperto(quale: Option<u32>) -> bool {
    suo(quale, "blocco").exists() && blocco(quale).is_none()
}

/// Fa partire quel widget.
pub fn apri(quale: Option<u32>) -> io::Result<()> {
    let _ = fs::remove_file(suo(quale, "chiudi"));
    // nei collaudi non si lancia niente
    if cfg!(test) {
        return Ok(());
    }
    // non sempre l'exe di adesso: dentro un AppImage quello sparisce quando il programma si chiude
    let exe = organizer_core::pianifica::avvio_exe();
    let mut comando = std::process::Command::new(exe.first().ok_or(io::ErrorKind::NotFound)?);
    comando.args(exe.iter().skip(1)).arg(ARGOMENTO);
    if let Some(n) = quale {
        comando.arg(n.to_string());
    }
    comando.spawn().map(drop)
}

/// Segna che quel widget lo si vuole sul desktop (o non piu'): si ricorda anche a computer spento.
fn segna_voluto(quale: Option<u32>, si: bool) {
    let segno = suo(quale, "voluto");
    let _ = if si { fs::write(segno, b"") } else { fs::remove_file(segno) };
}

/// Riapre i widget che c'erano: al riavvio del programma, dopo un aggiornamento e all'accensione
/// del computer. Quelli chiusi da chi li usa restano chiusi.
pub fn riapri() {
    let numeri = Targhetta::leggi().unwrap_or_default().into_iter().map(|t| Some(t.id));
    for quale in std::iter::once(None).chain(numeri) {
        if aperto(quale) {
            // aperto da una versione che non lo segnava ancora
            segna_voluto(quale, true);
        } else if suo(quale, "voluto").exists()
            && let Err(e) = apri(quale)
        {
            eprintln!("Master Organizer: widget non riaperto: {e}");
        }
    }
}

/// Chiude quel widget perche' chi lo usa non lo vuole piu': non torna da solo.
pub fn togli_dal_desktop(quale: Option<u32>) {
    segna_voluto(quale, false);
    chiudi(quale);
}

/// Chiede a quel widget di chiudersi (lo fa entro un secondo). Per un aggiornamento: poi torna.
fn chiudi(quale: Option<u32>) {
    let _ = fs::write(suo(quale, "chiudi"), b"");
}

/// Chiude tutti i widget aperti; `true` se ce n'era qualcuno (l'eseguibile serve libero).
pub fn chiudi_tutti() -> bool {
    // anche i numeri che nell'elenco non ci sono: il file puo' non leggersi proprio adesso
    let mut numeri: Vec<u32> = (1..=crate::targhetta::MASSIMO as u32).chain(Targhetta::tutte().iter().map(|t| t.id)).collect();
    numeri.sort_unstable();
    numeri.dedup();
    let aperti: Vec<_> = std::iter::once(None).chain(numeri.into_iter().map(Some)).filter(|q| aperto(*q)).collect();
    for q in &aperti {
        chiudi(*q);
    }
    !aperti.is_empty()
}

/// Il blocco del programma acceso: i widget restano solo finche' qualcuno lo tiene.
pub fn programma_presente() -> Option<File> {
    let preso = PRESO.lock().unwrap_or_else(PoisonError::into_inner).take();
    preso.or_else(prendi_programma)
}

/// Un widget che guarda se il programma c'e' tiene il blocco per un istante: si riprova.
fn prendi_programma() -> Option<File> {
    for _ in 0..5 {
        if let Some(f) = blocca(file("widget.programma")) {
            return Some(f);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// Master Organizer e' acceso (finestra o icona)?
fn programma_acceso() -> bool {
    blocca(file("widget.programma")).is_none()
}

/// C'e' almeno un widget che chi usa il PC vuole sul desktop?
pub fn voluti() -> bool {
    let numeri = Targhetta::leggi().unwrap_or_default().into_iter().map(|t| Some(t.id));
    std::iter::once(None).chain(numeri).any(|q| suo(q, "voluto").exists())
}

/// Il blocco preso all'avvio, prima che la finestra ci sia: lo ritira lei con [`programma_presente`].
static PRESO: Mutex<Option<File>> = Mutex::new(None);

/// Il blocco preso all'avvio si lascia a un'altra copia (quella coi permessi di amministratore).
pub fn lascia_il_posto() {
    PRESO.lock().unwrap_or_else(PoisonError::into_inner).take();
}


/// Quanto si aspetta che la finestra gia' aperta risponda.
const RISPOSTA: Duration = Duration::from_secs(6);

/// Rilanciato mentre e' gia' aperto: vero se la finestra di prima si e' fatta avanti (con quella
/// cartella, se c'e'), e qui non c'e' piu' niente da fare. Se non c'e' nessuno, o se chi c'e' e'
/// bloccato e non risponde, falso: si apre la finestra. `mostra` falso = partito da solo
/// all'accensione: quella aperta non si disturba.
pub fn gia_aperto(cartella: Option<&Path>, mostra: bool) -> bool {
    if let Some(mio) = prendi_programma() {
        *PRESO.lock().unwrap_or_else(PoisonError::into_inner) = Some(mio);
        return false;
    }
    if !mostra {
        return true;
    }
    let richiesta = file("finestra.apri");
    let testo = json!(cartella.and_then(Path::to_str).unwrap_or_default()).to_string();
    if !suo(None, "programma").exists() || organizer_core::condiviso::scrivi(&richiesta, &testo).is_err() {
        return false;
    }
    lascia_venire_avanti();
    let inizio = Instant::now();
    while inizio.elapsed() < RISPOSTA {
        std::thread::sleep(Duration::from_millis(100));
        if !richiesta.exists() {
            return true;
        }
        // si stava chiudendo: adesso non c'e' piu' nessuno
        if let Some(mio) = blocca(file("widget.programma")) {
            let _ = fs::remove_file(&richiesta);
            *PRESO.lock().unwrap_or_else(PoisonError::into_inner) = Some(mio);
            return false;
        }
    }
    let _ = fs::remove_file(&richiesta);
    false
}

/// Windows lascia venire davanti una finestra solo se chi e' davanti adesso (questo programma,
/// appena lanciato) e' d'accordo.
#[cfg(windows)]
fn lascia_venire_avanti() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: nessun puntatore; se Windows dice di no la finestra lampeggia e basta.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[cfg(not(windows))]
fn lascia_venire_avanti() {}

/// Un altro avvio ha chiesto la finestra: la cartella da aprire (o nessuna), una volta sola.
pub fn prendi_apri() -> Option<Option<PathBuf>> {
    let richiesta = file("finestra.apri");
    let testo = fs::read_to_string(&richiesta).ok()?;
    fs::remove_file(&richiesta).ok()?;
    let cartella = serde_json::from_str::<String>(&testo).unwrap_or_default();
    Some(Some(PathBuf::from(cartella)).filter(|c| c.is_absolute() && c.is_dir()))
}

/// Chiede al programma le impostazioni di quella targhetta; se non c'e' nessuno, lo avvia.
pub fn chiedi_impostazioni(id: u32) -> io::Result<()> {
    fs::create_dir_all(ambiente::cartella_dati())?;
    fs::write(file("widget.impostazioni"), id.to_string())?;
    let nessuno = blocca(file("widget.programma")).is_some();
    if nessuno && !cfg!(test) {
        std::process::Command::new(std::env::current_exe()?).spawn()?;
    }
    Ok(())
}

/// C'e' una richiesta di impostazioni ancora fresca (una vecchia di un minuto non vale piu').
pub fn impostazioni_chieste() -> bool {
    let eta = fs::metadata(file("widget.impostazioni")).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok());
    eta.is_some_and(|e| e < Duration::from_secs(60))
}

/// Prende la richiesta: il numero della targhetta, una volta sola.
pub fn prendi_impostazioni() -> Option<u32> {
    let chieste = impostazioni_chieste();
    let id = fs::read_to_string(file("widget.impostazioni")).ok()?.trim().parse().ok();
    let _ = fs::remove_file(file("widget.impostazioni"));
    id.filter(|_| chieste)
}

/// Dove stava l'ultima volta quella targhetta.
fn posto(id: u32) -> Option<[f32; 2]> {
    let v: Value = serde_json::from_str(&fs::read_to_string(suo(Some(id), "posto")).ok()?).ok()?;
    let n = |i: usize| v.get(i).and_then(Value::as_f64).map(|n| n as f32).filter(|n| (-8000.0..16000.0).contains(n));
    Some([n(0)?, n(1)?])
}

/// Una targhetta tolta non lascia il suo posto alla prossima con lo stesso numero.
pub fn dimentica_posto(id: u32) {
    let _ = fs::remove_file(suo(Some(id), "posto"));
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
        let mio = blocco(None)?;
        let _ = fs::remove_file(file("widget.chiudi"));
        segna_voluto(None, true);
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
        // chiuso il programma, il widget se ne va con lui (e torna alla prossima apertura)
        if !programma_acceso() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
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
            // per una posizione non si rifa' un file rovinato: quello lo decide chi cambia le scelte
            if let Some([x, y]) = qui.filter(|_| leggi_json().is_ok()) {
                let _ = modifica_json(|v| {
                    v["x"] = Value::from(x);
                    v["y"] = Value::from(y);
                });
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
                        segna_voluto(None, false);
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
    fn logic(&mut self, _ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::ripresa::sostituisci_widget(frame, &self._mio, None);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.disegna(ui);
        crate::ripresa::sostituisci_widget(frame, &self._mio, None); // persa mentre si disegnava
    }
}

/// Il widget piccolo: le voci scelte su uno sfondo del colore e dell'opacita' voluti.
/// Quanto vicino a un bordo basta per attaccarcisi.
const CALAMITA: f32 = 20.0;
/// Lo spazio della barra delle applicazioni, in basso.
const BARRA: f32 = 48.0;

/// Lasciato vicino a un bordo dello schermo principale, il widget ci si attacca: ai lati, in alto,
/// in fondo o appena sopra la barra delle applicazioni. Fuori da quello schermo resta dov'e'.
fn aggancia([x, y]: [f32; 2], [larga, alta]: [f32; 2], schermo: egui::Vec2) -> [f32; 2] {
    let dentro = |v: f32, lato: f32| (-CALAMITA..lato).contains(&v);
    if !dentro(x, schermo.x) || !dentro(y, schermo.y) {
        return [x, y];
    }
    let vicino = |v: f32, bordi: &[f32]| bordi.iter().copied().find(|b| (v - b).abs() <= CALAMITA).unwrap_or(v);
    [vicino(x, &[0.0, schermo.x - larga]), vicino(y, &[0.0, schermo.y - alta - BARRA, schermo.y - alta])]
}

pub struct Piccolo {
    aspetto: Targhetta,
    letture: Campionatore,
    rete: Rete,
    /// le velocita' delle reti scelte una per una
    per_rete: HashMap<String, Contatore>,
    misura: [f32; 2],
    /// il mouse lo sta attraversando (quello che la finestra sa gia')
    passa: bool,
    /// il menu del tasto destro e' aperto, e dove stava la finestra prima di allargarsi
    menu: bool,
    prima_del_menu: Option<[f32; 2]>,
    /// col menu aperto la finestra ha gia' avuto la tastiera: solo da allora perderla lo chiude
    attiva: bool,
    /// senza un posto salvato: fino a quando la si rimette in basso a destra
    a_posto: Option<Instant>,
    salvato: Option<[f32; 2]>,
    /// dov'era al giro di prima: si aggancia solo quando ha smesso di muoversi
    fermo: Option<[f32; 2]>,
    /// quanto sono alti, piu' o meno, i widget che lo precedono: il primo posto e' sopra di loro
    sotto: Vec<f32>,
    riletto: Instant,
    _mio: File,
}

impl Piccolo {
    /// `None` se quella targhetta non c'e' o e' gia' aperta.
    pub fn nuovo(ctx: &egui::Context, id: u32) -> Option<Piccolo> {
        let aspetto = Targhetta::tutte().into_iter().find(|t| t.id == id)?;
        let mio = blocco(Some(id))?;
        let _ = fs::remove_file(suo(Some(id), "chiudi"));
        segna_voluto(Some(id), true);
        crate::caratteri::installa(ctx);
        Some(Piccolo {
            aspetto,
            letture: Campionatore::default(),
            rete: Rete::default(),
            per_rete: HashMap::new(),
            misura: MINI,
            passa: false,
            menu: false,
            prima_del_menu: None,
            attiva: false,
            a_posto: posto(id).is_none().then(|| Instant::now() + Duration::from_secs(2)),
            salvato: posto(id),
            fermo: None,
            sotto: Targhetta::tutte().iter().filter(|t| t.id < id).map(Targhetta::alta).collect(),
            riletto: Instant::now(),
            _mio: mio,
        })
    }

    pub fn posto_salvato(id: u32) -> Option<[f32; 2]> {
        posto(id)
    }

    /// Una volta al secondo: richiesta di chiusura, aspetto cambiato, posto da ricordare.
    fn giro(&mut self, ctx: &egui::Context) {
        if self.riletto.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.riletto = Instant::now();
        if !programma_acceso() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let id = self.aspetto.id;
        // un attimo in cui il file non si legge non e' un widget tolto: resta com'era
        let nuovo = Targhetta::leggi().map_or_else(|_| Some(self.aspetto.clone()), |v| v.into_iter().find(|t| t.id == id));
        let Some(nuovo) = nuovo.filter(|_| !suo(Some(id), "chiudi").exists()) else {
            let _ = fs::remove_file(suo(Some(id), "chiudi"));
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };
        if nuovo.sopra != self.aspetto.sopra {
            let livello = if nuovo.sopra { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(livello));
        }
        self.aspetto = nuovo;
        // mentre la si sta mettendo al suo posto, o il menu la allarga, non c'e' niente da ricordare
        if self.menu || self.a_posto.is_some_and(|fino| Instant::now() < fino) {
            return;
        }
        let qui = ctx.input(|i| i.viewport().outer_rect).map(|r| [r.min.x.round(), r.min.y.round()]);
        let era = std::mem::replace(&mut self.fermo, qui);
        if qui.is_some() && qui != self.salvato && qui == era && !ctx.input(|i| i.pointer.any_down()) {
            let schermo = ctx.input(|i| i.viewport().monitor_size);
            let agganciato = qui.zip(schermo).map(|(q, s)| aggancia(q, self.misura, s).map(f32::round));
            if let Some(q) = agganciato.or(qui) {
                if Some(q) != qui {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(q[0], q[1])));
                }
                self.salvato = Some(q);
                let _ = fs::write(suo(Some(id), "posto"), json!(q).to_string());
            }
        }
    }

    /// «Blocca la posizione» dal menu del widget.
    fn blocca_posizione(&mut self, si: bool) {
        self.aspetto.bloccato = si;
        let esito = Targhetta::leggi().and_then(|prima| {
            let mut mio = prima.clone();
            mio.iter_mut().filter(|t| t.id == self.aspetto.id).for_each(|t| t.bloccato = si);
            Targhetta::unisci(&prima, &mio)
        });
        if let Err(e) = esito {
            eprintln!("Master Organizer widget: {e}");
        }
    }

    /// Apre o chiude il menu; chiudendolo la finestra torna dov'era.
    fn metti_menu(&mut self, ctx: &egui::Context, aperto: bool) {
        if aperto == self.menu {
            return;
        }
        self.menu = aperto;
        if aperto {
            self.prima_del_menu = ctx.input(|i| i.viewport().outer_rect).map(|r| [r.min.x, r.min.y]);
            self.attiva = false;
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        } else if let Some([x, y]) = self.prima_del_menu.take() {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        ctx.request_repaint();
    }

    pub fn disegna(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.giro(&ctx);
        if let Some(quando) = self.rete.campiona(&ctx) {
            for nome in &self.aspetto.reti {
                let sola: Vec<_> = self.rete.schede.iter().filter(|s| &s.nome == nome).cloned().collect();
                self.per_rete.entry(nome.clone()).or_default().campione(&sola, quando);
            }
        }
        if self.aspetto.vuole_sensori() {
            self.letture.campiona(&ctx);
        }
        let reti: Vec<(String, Passaggio)> = self
            .aspetto
            .reti
            .iter()
            .map(|n| (n.clone(), self.per_rete.get(n).map(|c| c.adesso).unwrap_or_default()))
            .collect();
        let voci = self.aspetto.voci(self.letture.ultima.as_ref(), self.rete.contatore.adesso, &reti);
        let tutto = ui.max_rect();
        let [r, g, b] = self.aspetto.fondo;
        // col menu aperto lo sfondo si fa leggere anche se e' stato voluto trasparente
        let velo = (u16::from(if self.menu { 95 } else { self.aspetto.opacita }) * 255 / 100) as u8;
        ui.painter().rect_filled(tutto, 8.0, Color32::from_rgba_unmultiplied(r, g, b, velo));
        let presa = ui.interact(tutto, ui.scope_id().with("trascina"), Sense::click_and_drag());
        if presa.drag_started_by(egui::PointerButton::Primary) && !self.aspetto.bloccato {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let con_tastiera = ctx.input(|i| i.viewport().focused);
        self.attiva |= self.menu && con_tastiera == Some(true);
        if presa.secondary_clicked() {
            self.metti_menu(&ctx, !self.menu);
        } else if presa.clicked() || (self.menu && self.attiva && con_tastiera == Some(false)) {
            self.metti_menu(&ctx, false);
        }
        if self.passa != self.aspetto.passante {
            self.passa = self.aspetto.passante;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(self.passa));
        }
        // la x compare passandoci sopra
        let sopra = !self.passa && ui.rect_contains_pointer(tutto);
        // largo a volonta': la misura del contenuto decide quella della finestra
        let dove = egui::Rect::from_min_size(tutto.min + vec2(10.0, 6.0), vec2(4000.0, 2000.0));
        let di_rete = self.aspetto.voci_di_rete(reti.len());
        let (mut impostazioni, mut nascondi) = (false, false);
        let mut blocca = false;
        let dentro = ui.scope_builder(egui::UiBuilder::new().max_rect(dove), |ui| {
            ui.vertical(|ui| {
                self.aspetto.disegna(ui, &voci, di_rete);
                if self.menu {
                    ui.add_space(4.0);
                    let voce = |testo: String| egui::Button::new(RichText::new(testo).color(Color32::WHITE)).frame(false);
                    impostazioni = ui.add(voce(t("Impostazioni del widget"))).clicked();
                    let scritta = if self.aspetto.bloccato { t("Sblocca la posizione") } else { t("Blocca la posizione") };
                    blocca = ui.add(voce(scritta)).clicked();
                    nascondi = ui.add(voce(t("Nascondi il widget"))).clicked();
                }
            });
        });
        let scritto = dentro.response.rect.size();
        let croce = egui::Rect::from_min_size(egui::pos2(tutto.right() - 18.0, tutto.top() + 4.0), vec2(16.0, 18.0));
        let colore = if sopra { Color32::WHITE } else { Color32::TRANSPARENT };
        let x = ui.put(croce, egui::Button::new(RichText::new("\u{00d7}").color(colore)).frame(false));
        let nome = t("Chiudi il widget");
        x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &nome));
        if blocca {
            self.blocca_posizione(!self.aspetto.bloccato);
            self.metti_menu(&ctx, false);
        }
        if x.on_hover_text(nome.clone()).clicked() || nascondi {
            segna_voluto(Some(self.aspetto.id), false);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if impostazioni {
            if let Err(e) = chiedi_impostazioni(self.aspetto.id) {
                eprintln!("Master Organizer widget: {e}");
            }
            self.metti_menu(&ctx, false);
        }
        self.adatta(&ctx, [(scritto.x + 32.0).ceil(), (scritto.y + 12.0).ceil().max(30.0)]);
    }

    /// Porta la finestra alla misura nuova, senza farla uscire dallo schermo principale. La prima
    /// volta la mette in basso a destra, sopra la barra delle applicazioni, una per piano: su Linux
    /// il gestore delle finestre la piazza dove vuole quando compare, quindi si insiste per 2 secondi.
    fn adatta(&mut self, ctx: &egui::Context, misura: [f32; 2]) {
        let [larga, alta] = misura;
        let cambiata = (larga - self.misura[0]).abs() > 1.0 || (alta - self.misura[1]).abs() > 1.0;
        let larga_prima = self.misura[0];
        if cambiata {
            self.misura = misura;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(larga, alta)));
        }
        let (schermo, qui) = ctx.input(|i| (i.viewport().monitor_size, i.viewport().outer_rect));
        let Some(schermo) = schermo else { return };
        if self.a_posto.is_some_and(|fino| Instant::now() < fino) {
            let piano: f32 = self.sotto.iter().sum();
            let dove = egui::pos2(schermo.x - larga - 12.0, (schermo.y - alta - 56.0 - piano).max(0.0));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(dove));
            ctx.request_repaint_after(Duration::from_millis(200));
        } else if cambiata
            && let Some(q) = qui
            && (0.0..schermo.x).contains(&q.min.x)
            && let attaccato_a_destra = (q.min.x + larga_prima - schermo.x).abs() <= 1.0
            && (attaccato_a_destra || q.min.x + larga > schermo.x || q.min.y + alta > schermo.y)
        {
            let x = if attaccato_a_destra { schermo.x - larga } else { q.min.x.min(schermo.x - larga) };
            let dove = egui::pos2(x, q.min.y.min(schermo.y - alta));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(dove));
        }
    }
}

impl eframe::App for Piccolo {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, _ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::ripresa::sostituisci_widget(frame, &self._mio, Some(self.aspetto.id));
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.disegna(ui);
        crate::ripresa::sostituisci_widget(frame, &self._mio, Some(self.aspetto.id)); // persa mentre si disegnava
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn vicino_a_un_bordo_si_attacca() {
        let schermo = vec2(1000.0, 800.0);
        let m = [200.0, 50.0];
        assert_eq!(aggancia([12.0, 9.0], m, schermo), [0.0, 0.0]);
        assert_eq!(aggancia([790.0, 690.0], m, schermo), [800.0, 702.0], "a destra, sopra la barra");
        assert_eq!(aggancia([400.0, 745.0], m, schermo), [400.0, 750.0], "in fondo");
        assert_eq!(aggancia([400.0, 300.0], m, schermo), [400.0, 300.0]);
        assert_eq!(aggancia([1500.0, 5.0], m, schermo), [1500.0, 5.0], "su un altro schermo resta");
    }

    /// Un fotogramma col mouse sul widget: il tasto destro `giu` (premuto, lasciato o fermo).
    fn giro(ctx: &egui::Context, w: &mut Piccolo, attiva: bool, giu: Option<bool>) {
        let qui = egui::pos2(30.0, 12.0);
        let mut dentro = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 80.0))),
            events: vec![egui::Event::PointerMoved(qui)],
            ..Default::default()
        };
        if let Some(pressed) = giu {
            let button = egui::PointerButton::Secondary;
            dentro.events.push(egui::Event::PointerButton { pos: qui, button, pressed, modifiers: Default::default() });
        }
        dentro.viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(attiva);
        let mut uscita = ctx.run_ui(dentro, |ui| w.disegna(ui));
        uscita.textures_delta.clear();
    }

    #[test]
    fn tornano_solo_i_widget_che_si_volevano() {
        let _p = organizer_core::prova::Prova::nuova();
        Targhetta::salva_tutte(&[1, 2].map(|id| Targhetta { id, ..Targhetta::default() })).unwrap();
        for q in [None, Some(1), Some(2)] {
            segna_voluto(q, true);
        }
        // aggiornamento: si chiudono ma si vogliono ancora; la × invece vale per sempre
        chiudi(Some(1));
        togli_dal_desktop(Some(2));
        assert!(suo(Some(1), "chiudi").exists() && suo(Some(2), "chiudi").exists());
        riapri();
        assert!(!suo(Some(1), "chiudi").exists() && suo(Some(1), "voluto").exists(), "riaperto");
        assert!(suo(Some(2), "chiudi").exists() && !suo(Some(2), "voluto").exists(), "resta chiuso");
        // uno gia' aperto da una versione vecchia si segna
        segna_voluto(None, false);
        let aperto = blocco(None).unwrap();
        riapri();
        assert!(suo(None, "voluto").exists());
        drop(aperto);
    }

    #[test]
    fn rilanciato_si_fa_avanti_quello_gia_aperto() {
        let p = organizer_core::prova::Prova::nuova();
        assert!(!gia_aperto(None, true), "non c'era nessuno");
        let aperto = programma_presente().expect("il blocco preso all'avvio");
        assert!(gia_aperto(None, false), "partito da solo: quello aperto non si disturba");
        assert!(!file("finestra.apri").exists());
        // la finestra aperta, che ogni tanto guarda le richieste
        let risponde = std::thread::spawn(|| {
            for _ in 0..200 {
                if let Some(c) = prendi_apri() {
                    return c;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("nessuna richiesta");
        });
        assert!(gia_aperto(Some(&p.d), true));
        assert_eq!(risponde.join().unwrap(), Some(p.d.clone()));
        // si chiude mentre si aspetta: allora si apre qui
        let chiude = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(aperto);
        });
        assert!(!gia_aperto(None, true));
        chiude.join().unwrap();
        assert!(programma_presente().is_some() && !file("finestra.apri").exists());
    }

    #[test]
    fn un_file_rovinato_non_cancella_i_widget() {
        let _p = organizer_core::prova::Prova::nuova();
        fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        fs::write(file("widget.json"), "{\"targhette\": [").unwrap();
        assert!(Targhetta::leggi().is_err());
        modifica_json(|v| v["x"] = Value::from(1)).unwrap();
        assert_eq!(fs::read_to_string(file("widget.broken")).unwrap(), "{\"targhette\": [");
        assert_eq!(leggi_json().unwrap()["x"], 1);
    }

    #[test]
    fn il_file_rovinato_a_programma_aperto_non_toglie_gli_altri_widget() {
        let _p = organizer_core::prova::Prova::nuova();
        let prima = [1, 2, 3].map(|id| Targhetta { id, cpu: true, ..Targhetta::default() });
        Targhetta::salva_tutte(&prima).unwrap();
        fs::write(file("widget.json"), "{").unwrap();
        let mut mio = prima.clone();
        mio[1].ram = !mio[1].ram;
        assert_eq!(Targhetta::unisci(&prima, &mio).unwrap(), mio);
        assert_eq!(Targhetta::tutte(), mio);
    }

    #[test]
    fn il_widget_sa_se_il_programma_e_acceso_e_il_programma_se_ne_vogliono() {
        let _p = organizer_core::prova::Prova::nuova();
        assert!(!programma_acceso());
        let mio = programma_presente();
        assert!(mio.is_some() && programma_acceso());
        drop(mio);
        assert!(!programma_acceso());
        assert!(!voluti());
        segna_voluto(None, true);
        assert!(voluti());
    }

    #[test]
    fn due_finestre_non_si_tolgono_i_widget() {
        let _p = organizer_core::prova::Prova::nuova();
        let prima = Targhetta::tutte();
        let due = Targhetta { id: 2, ..Targhetta::default() };
        Targhetta::unisci(&prima, &[prima.clone(), vec![due.clone()]].concat()).unwrap();
        let mut mio = prima.clone();
        mio[0].cpu = !mio[0].cpu;
        assert_eq!(Targhetta::unisci(&prima, &mio).unwrap(), [mio[0].clone(), due]);
    }

    #[test]
    fn il_menu_del_tasto_destro_resta_finche_la_finestra_non_perde_la_tastiera() {
        let p = organizer_core::prova::Prova::nuova();
        p.innesta("rete_pc.schede", Vec::<organizer_core::rete_pc::Scheda>::new());
        Targhetta::salva_tutte(&[Targhetta::default()]).unwrap();
        let ctx = egui::Context::default();
        let mut w = Piccolo::nuovo(&ctx, 1).unwrap();
        giro(&ctx, &mut w, false, None);
        giro(&ctx, &mut w, false, Some(true));
        giro(&ctx, &mut w, false, Some(false));
        // il clic arriva prima che il sistema dia la tastiera alla finestra
        giro(&ctx, &mut w, false, None);
        assert!(w.menu);
        giro(&ctx, &mut w, true, None);
        assert!(w.menu);
        giro(&ctx, &mut w, false, None);
        assert!(!w.menu);
    }
}
