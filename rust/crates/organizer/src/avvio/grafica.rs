// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La grafica della finestra, robusta su ogni PC: anche Windows appena installato senza driver
//! video, macchine virtuali, desktop remoto.
//!
//! Si prova prima wgpu (DirectX 12 / Vulkan / Metal, con l'adattatore software ammesso: su
//! Windows c'e' sempre WARP, «Microsoft Basic Render Driver»), poi glow (OpenGL). La variabile
//! `ORGANIZER_GRAFICA=wgpu|glow` ne forza uno. Se nessuno parte, un messaggio chiaro (finestra
//! del sistema e stderr), mai un arresto muto. Un errore DOPO che la finestra e' partita non fa
//! riprovare con l'altra grafica: si dice e basta. La scheda video che si interrompe a finestra
//! aperta e' un caso a parte: `ripresa`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui_wgpu::{self, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;
#[cfg(target_os = "linux")]
use organizer_core::impostazioni;
use organizer_core::{ambiente, tf};

use crate::app::{self, App};
use crate::scheda::testo_panico;
use crate::{ripresa, sezioni};

/// Le due grafiche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motore {
    Wgpu,
    Glow,
}

impl Motore {
    pub fn nome(self) -> &'static str {
        match self {
            Motore::Wgpu => "wgpu",
            Motore::Glow => "glow",
        }
    }
}

/// L'ordine in cui provare le grafiche; `forzata` = valore di ORGANIZER_GRAFICA.
/// Un valore che non conosciamo vale come «automatico».
pub fn ordine(forzata: Option<&str>) -> Vec<Motore> {
    match forzata.map(|f| f.trim().to_lowercase()).as_deref() {
        Some("wgpu") => vec![Motore::Wgpu],
        Some("glow" | "gl" | "opengl") => vec![Motore::Glow],
        _ => vec![Motore::Wgpu, Motore::Glow],
    }
}

/// Quanto e' preferibile un adattatore (piu' basso = meglio): prima le schede vere (integrata,
/// che consuma meno, poi dedicata), poi quelle virtuali, per ultimo il software. A parita', le
/// interfacce native prima di OpenGL.
pub fn rango(tipo: wgpu::DeviceType, backend: wgpu::Backend) -> (u8, u8) {
    let t = match tipo {
        wgpu::DeviceType::IntegratedGpu => 0,
        wgpu::DeviceType::DiscreteGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    };
    let b = match backend {
        wgpu::Backend::Dx12 | wgpu::Backend::Vulkan | wgpu::Backend::Metal => 0,
        wgpu::Backend::Gl => 1,
        _ => 2,
    };
    (t, b)
}

/// Sceglie l'adattatore fra quelli che sanno disegnare sulla finestra (software compreso).
fn scegli_adattatore(
    adattatori: &[wgpu::Adapter],
    superficie: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let mut buoni: Vec<&wgpu::Adapter> =
        adattatori.iter().filter(|a| superficie.is_none_or(|s| a.is_surface_supported(s))).collect();
    buoni.sort_by_key(|a| {
        let info = a.get_info();
        rango(info.device_type, info.backend)
    });
    buoni.first().map(|a| (*a).clone()).ok_or_else(|| {
        let tutti: Vec<String> = adattatori.iter().map(|a| egui_wgpu::adapter_info_summary(&a.get_info())).collect();
        format!("nessun adattatore grafico disegna sulla finestra (trovati: {})", tutti.join("; "))
    })
}

/// L'icona della finestra (la stessa del sito e di Linux).
fn icona() -> Option<egui::IconData> {
    let immagine =
        image::load_from_memory_with_format(include_bytes!("../../risorse/icona.png"), image::ImageFormat::Png).ok()?;
    let rgba = immagine.to_rgba8();
    Some(egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() })
}

/// Le opzioni della finestra per una grafica.
pub fn opzioni(motore: Motore, nascosta: bool) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(app::titolo_finestra())
        .with_inner_size(app::DIMENSIONI)
        .with_min_inner_size(app::DIMENSIONI_MINIME)
        .with_visible(!nascosta)
        .with_app_id("organizer"); // Linux: lega la finestra alla voce di menu (className di Tk)
    if let Some(i) = icona() {
        viewport = viewport.with_icon(Arc::new(i));
    }
    let mut o = eframe::NativeOptions {
        viewport,
        renderer: match motore {
            Motore::Wgpu => eframe::Renderer::Wgpu,
            Motore::Glow => eframe::Renderer::Glow,
        },
        persist_window: false,
        // i caratteri di ripiego li cerca `caratteri` (senza librerie C)
        system_font_fallback: false,
        ..Default::default()
    };
    // Linux: per andare nell'area di notifica la finestra deve potersi nascondere, e su Wayland non
    // si puo': chi ha acceso l'opzione (o parte all'accensione) la apre con X11 (XWayland)
    #[cfg(target_os = "linux")]
    {
        let voluta = nascosta || impostazioni::generale_si_no("vassoio") || impostazioni::generale_testo("chiusura") == "vassoio";
        let x11 = voluta && ambiente::variabile_piena("DISPLAY").is_some();
        if x11 {
            o.event_loop_builder = Some(Box::new(|b| {
                use winit::platform::x11::EventLoopBuilderExtX11;
                b.with_x11();
            }));
        }
        crate::vassoio::imposta_nascondibile(x11 || ambiente::variabile_piena("WAYLAND_DISPLAY").is_none());
    }
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.native_adapter_selector = Some(Arc::new(scegli_adattatore));
    o.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
    o
}

/// Apre la finestra provando le grafiche in ordine; il codice di uscita del programma.
pub fn apri(cartella: Option<PathBuf>, sistema: bool) -> ExitCode {
    crate::diario::avvia();
    let prima = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        prima(p);
        ripresa::dal_panico(p);
    }));
    let forzata = ambiente::variabile_piena("ORGANIZER_GRAFICA");
    let mut problemi: Vec<String> = Vec::new();
    let ripreso = ripresa::prendi();
    let mut motori = ordine(forzata.as_deref());
    if ripresa::cambia_grafica() {
        motori.reverse();
    }
    for motore in motori {
        let partita = Arc::new(AtomicBool::new(false));
        let segno = Arc::clone(&partita);
        let cartella = cartella.clone();
        let ripreso = ripreso.clone();
        let esito = catch_unwind(AssertUnwindSafe(|| {
            eframe::run_native(
                "Master Organizer",
                opzioni(motore, sistema),
                Box::new(move |cc| {
                    segno.store(true, Ordering::SeqCst);
                    ripresa::sorveglia(cc);
                    if cfg!(feature = "diagnostica") {
                        eprintln!("grafica: {}", descrivi(motore, cc));
                    }
                    let mut app = App::nuova(&cc.egui_ctx, sezioni::tutte(), cartella.as_deref());
                    if sistema {
                        app.da_sistema(&cc.egui_ctx);
                    }
                    if let Some(r) = &ripreso {
                        app.riprendi(r);
                    }
                    Ok(Box::new(app))
                }),
            )
        }));
        let (problema, panico) = match esito {
            Ok(Ok(())) => return ExitCode::SUCCESS,
            Ok(Err(e)) => (e.to_string(), false),
            Err(p) => (format!("panic: {}", testo_panico(p.as_ref())), true),
        };
        eprintln!("Master Organizer: grafica {} - {problema}", motore.nome());
        if partita.load(Ordering::SeqCst) {
            if motore == Motore::Glow && !panico {
                // OpenGL non ha altro modo di dire che la scheda si e' interrotta
                crate::diario::annota(&format!("graphics: {problema}"));
                ripresa::finisci_e_riparti();
                return ExitCode::SUCCESS;
            }
            // la finestra era aperta: non si riapre con l'altra grafica (si perderebbe il lavoro)
            avvisa(&format!("Master Organizer: {problema}"));
            // i lavori in corso sono nei loro fili: si lasciano finire
            ripresa::aspetta_lavori();
            return ExitCode::FAILURE;
        }
        problemi.push(format!("{}: {problema}", motore.nome()));
    }
    avvisa(&tf(
        "Master Organizer non riesce ad aprire la finestra: la grafica di questo computer non risponde.\n\n{0}",
        &[&problemi.join("\n")],
    ));
    ExitCode::FAILURE
}

/// La finestrella di un widget: senza bordi, fuori dalla barra delle applicazioni. `quale` = il
/// numero del widget piccolo, `None` = quello con tutte le misure. Se e' gia' aperto si esce senza
/// dire niente.
pub fn apri_widget(quale: Option<u32>) -> ExitCode {
    let forzata = ambiente::variabile_piena("ORGANIZER_GRAFICA");
    let mut motori = ordine(forzata.as_deref());
    let (sopra, posto, [larga, alta]) = match quale {
        None => (crate::widget::Scelte::leggi().sopra, crate::widget::posizione(), [crate::widget::LARGHEZZA, 320.0]),
        Some(id) => {
            // la finestra trasparente su Windows la disegna solo OpenGL: si prova prima
            motori.sort_by_key(|m| *m != Motore::Glow);
            let sopra = crate::targhetta::Targhetta::tutte().iter().any(|t| t.id == id && t.sopra);
            (sopra, crate::widget::Piccolo::posto_salvato(id), crate::widget::MINI)
        }
    };
    for motore in motori {
        let mut o = opzioni(motore, false);
        let titolo = quale.map_or_else(|| "Master Organizer - widget".into(), |n| format!("Master Organizer - widget {n}"));
        let mut finestra = o
            .viewport
            .with_title(titolo)
            .with_inner_size([larga, alta])
            .with_min_inner_size([larga, alta.min(60.0)])
            .with_transparent(quale.is_some())
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false);
        if sopra {
            finestra = finestra.with_always_on_top();
        }
        if let Some(p) = posto {
            finestra = finestra.with_position(p);
        }
        o.viewport = finestra;
        // Linux: Wayland non lascia scegliere il posto ne' tenere una finestra sopra le altre
        #[cfg(target_os = "linux")]
        if ambiente::variabile_piena("DISPLAY").is_some() {
            o.event_loop_builder = Some(Box::new(|b| {
                use winit::platform::x11::EventLoopBuilderExtX11;
                b.with_x11();
            }));
        }
        let esito = catch_unwind(AssertUnwindSafe(|| {
            eframe::run_native(
                "Master Organizer widget",
                o,
                Box::new(move |cc| {
                    ripresa::sorveglia(cc);
                    let app = match quale {
                        None => crate::widget::Widget::nuovo(&cc.egui_ctx).map(|w| Box::new(w) as Box<dyn eframe::App>),
                        Some(id) => crate::widget::Piccolo::nuovo(&cc.egui_ctx, id).map(|w| Box::new(w) as Box<dyn eframe::App>),
                    };
                    app.ok_or_else(|| "widget gia' aperto".into())
                }),
            )
        }));
        match esito {
            Ok(Ok(())) | Ok(Err(eframe::Error::AppCreation(_))) => return ExitCode::SUCCESS,
            Ok(Err(e)) => eprintln!("Master Organizer widget: grafica {} - {e}", motore.nome()),
            Err(p) => eprintln!("Master Organizer widget: {}", testo_panico(p.as_ref())),
        }
    }
    ExitCode::FAILURE
}

/// Quale grafica e' partita, con quale adattatore (prove vere).
fn descrivi(motore: Motore, cc: &eframe::CreationContext<'_>) -> String {
    match (&cc.wgpu_render_state, &cc.gl) {
        (Some(r), _) => format!("{} - {}", motore.nome(), egui_wgpu::adapter_info_summary(&r.adapter.get_info())),
        (None, Some(_)) => format!("{} - OpenGL", motore.nome()),
        _ => motore.nome().to_string(),
    }
}

/// Un messaggio d'errore fuori dalla finestra: stderr e finestra del sistema.
pub(crate) fn avvisa(testo: &str) {
    eprintln!("{testo}");
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Master Organizer")
        .set_description(testo)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
#[path = "../prove/grafica.rs"]
mod prove;
