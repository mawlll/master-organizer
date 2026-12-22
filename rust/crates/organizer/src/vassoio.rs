// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'icona nell'area di notifica: con la finestra nascosta il programma resta acceso, e le
//! automazioni (Osserva) vanno avanti. Un clic sull'icona (o «Apri») riporta la finestra, «Esci»
//! chiude davvero. Windows e Mac con `tray-icon`; Linux con StatusNotifierItem (D-Bus: KDE, XFCE,
//! Cinnamon; su GNOME serve l'estensione AppIndicator). Su Linux nascondere una finestra si puo'
//! solo con X11 (anche XWayland): senza, o se nessuno raccoglie l'icona, la finestra resta visibile.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use organizer_core::ambiente;
use organizer_core::lingua::t;

/// Quello che l'utente chiede dall'icona.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comando {
    Apri,
    Esci,
}

/// L'area di notifica si puo' usare su questo sistema?
pub fn disponibile() -> bool {
    cfg!(any(windows, target_os = "macos")) || (cfg!(target_os = "linux") && ambiente::variabile_piena("DISPLAY").is_some())
}

/// Su Linux: la finestra e' stata aperta con X11, quindi si puo' nascondere (su Wayland no).
static NASCONDIBILE: AtomicBool = AtomicBool::new(false);

/// Lo dice chi apre la finestra, prima di aprirla.
pub fn imposta_nascondibile(si: bool) {
    NASCONDIBILE.store(si, Ordering::SeqCst);
}

/// La finestra di adesso si puo' nascondere (su Linux solo se aperta con X11).
pub fn nascondibile() -> bool {
    !cfg!(target_os = "linux") || NASCONDIBILE.load(Ordering::SeqCst)
}

pub struct Vassoio {
    ricevi: Receiver<Comando>,
    #[cfg(any(windows, target_os = "macos"))]
    _icona: tray_icon::TrayIcon,
    #[cfg(target_os = "linux")]
    icona: ksni::blocking::Handle<Voce>,
}

#[cfg(target_os = "linux")]
struct Voce {
    manda: mpsc::Sender<Comando>,
    ctx: egui::Context,
    disegno: ksni::Icon,
}

#[cfg(target_os = "linux")]
impl Voce {
    fn di(&self, c: Comando) {
        let _ = self.manda.send(c);
        self.ctx.request_repaint();
    }
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Voce {
    fn id(&self) -> String {
        "organizer".into()
    }
    fn title(&self) -> String {
        "Master Organizer".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.disegno.clone()]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.di(Comando::Apri);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: t("Apri Master Organizer"),
                activate: Box::new(|v: &mut Self| v.di(Comando::Apri)),
                ..Default::default()
            }
            .into(),
            StandardItem { label: t("Esci"), activate: Box::new(|v: &mut Self| v.di(Comando::Esci)), ..Default::default() }
                .into(),
        ]
    }
    fn watcher_offline(&self, _motivo: ksni::OfflineReason) -> bool {
        self.di(Comando::Apri); // la barra se n'e' andata: la finestra non deve restare nascosta
        true
    }
}

#[cfg(target_os = "linux")]
impl Drop for Vassoio {
    fn drop(&mut self) {
        let _ = self.icona.shutdown();
    }
}

/// A finestra nascosta il sistema non chiede piu' disegni da solo: un filo li chiede, cosi' le
/// automazioni (e i comandi dell'icona) girano. Il filo muore con il programma.
fn tieni_sveglio(ctx: &egui::Context) {
    static AVVIATO: AtomicBool = AtomicBool::new(false);
    if AVVIATO.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("organizer: vassoio".into()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            ctx.request_repaint();
        }
    });
}

impl Vassoio {
    /// Mette l'icona. `None` = non si e' potuta mettere (il chiamante tiene la finestra visibile).
    #[cfg(any(windows, target_os = "macos"))]
    pub fn nuovo(ctx: &egui::Context) -> Option<Vassoio> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let apri = MenuItem::new(t("Apri Master Organizer"), true, None);
        let esci = MenuItem::new(t("Esci"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&apri, &esci]).ok()?;
        let png = image::load_from_memory_with_format(include_bytes!("../risorse/icona.png"), image::ImageFormat::Png)
            .ok()?
            .to_rgba8();
        let icona = tray_icon::Icon::from_rgba(png.to_vec(), png.width(), png.height()).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("Master Organizer")
            .with_icon(icona)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        // i gestori si tengono per sempre (una volta sola): si mettono solo a icona creata
        let (manda, ricevi) = mpsc::channel();
        let (id_apri, id_esci) = (apri.id().clone(), esci.id().clone());
        let (m1, c1) = (manda.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let comando = if e.id == id_apri {
                Comando::Apri
            } else if e.id == id_esci {
                Comando::Esci
            } else {
                return;
            };
            let _ = m1.send(comando);
            c1.request_repaint();
        })));
        let c2 = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
            | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = e
            {
                let _ = manda.send(Comando::Apri);
                c2.request_repaint();
            }
        }));
        tieni_sveglio(ctx);
        Some(Vassoio { ricevi, _icona: tray })
    }

    #[cfg(target_os = "linux")]
    pub fn nuovo(ctx: &egui::Context) -> Option<Vassoio> {
        use ksni::blocking::TrayMethods;

        if !NASCONDIBILE.load(Ordering::SeqCst) {
            return None;
        }
        let png = image::load_from_memory_with_format(include_bytes!("../risorse/icona.png"), image::ImageFormat::Png)
            .ok()?
            .thumbnail(64, 64)
            .to_rgba8();
        // D-Bus vuole ARGB
        let data = png.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        let disegno = ksni::Icon { width: png.width() as i32, height: png.height() as i32, data };
        let (manda, ricevi) = mpsc::channel();
        // errore = nessuno raccoglie l'icona (GNOME senza estensione, niente D-Bus)
        let icona = Voce { manda, ctx: ctx.clone(), disegno }.spawn().ok()?;
        tieni_sveglio(ctx);
        Some(Vassoio { ricevi, icona })
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    pub fn nuovo(_ctx: &egui::Context) -> Option<Vassoio> {
        let _ = (mpsc::channel::<Comando>, t("Esci"));
        None
    }

    /// I comandi arrivati dall'icona dall'ultima volta.
    pub fn comandi(&self) -> Vec<Comando> {
        self.ricevi.try_iter().collect()
    }
}
