// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La schermata che si puo' allegare a una segnalazione: si prende solo se la si chiede, si guarda
//! prima, si coprono di nero le parti da non mandare trascinandoci sopra il mouse.

use egui::{Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, Ui, Vec2};

/// Oltre questi la schermata si rimpicciolisce.
const LARGA: usize = 1600;
/// Il sito rifiuta un file piu' grosso.
pub const MASSIMO: usize = 2 * 1024 * 1024;

pub struct Schermata {
    /// com'era appena presa, per ricominciare
    presa: ColorImage,
    pub immagine: ColorImage,
    texture: Option<TextureHandle>,
    da: Option<Pos2>,
    /// appena presa: il modulo scorre fino a lei
    nuova: bool,
}

/// Una ogni `passo` in larghezza e in altezza.
fn ridotta(im: &ColorImage, passo: usize) -> ColorImage {
    if passo <= 1 {
        return im.clone();
    }
    let [w, h] = im.resolution();
    let (lw, lh) = (w / passo, h / passo);
    let pixel = (0..lh).flat_map(|y| (0..lw).map(move |x| (x, y))).map(|(x, y)| im.pixels()[y * passo * w + x * passo]).collect();
    ColorImage::new([lw, lh], pixel)
}

impl Schermata {
    pub fn nuova(im: &ColorImage) -> Schermata {
        let immagine = ridotta(im, im.resolution()[0].div_ceil(LARGA).max(1));
        Schermata { presa: immagine.clone(), immagine, texture: None, da: None, nuova: true }
    }

    /// Copre di nero il rettangolo fra due punti dell'immagine (in pixel).
    pub fn copri(&mut self, a: Pos2, b: Pos2) {
        let [w, h] = self.immagine.resolution();
        let r = Rect::from_two_pos(a, b);
        let stringi = |v: f32, massimo: usize| (v.max(0.0) as usize).min(massimo);
        for y in stringi(r.min.y, h)..stringi(r.max.y.ceil(), h) {
            for x in stringi(r.min.x, w)..stringi(r.max.x.ceil(), w) {
                self.immagine.pixels_mut()[y * w + x] = Color32::BLACK;
            }
        }
        self.texture = None;
    }

    pub fn ricomincia(&mut self) {
        self.immagine = self.presa.clone();
        self.texture = None;
    }

    /// Il PNG da mandare, rimpicciolito finche' sta nel limite.
    pub fn png(&self) -> Option<Vec<u8>> {
        for passo in 1..=4 {
            let im = ridotta(&self.immagine, passo);
            let [w, h] = im.resolution();
            let byte: Vec<u8> = im.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
            let im = image::RgbImage::from_raw(u32::try_from(w).ok()?, u32::try_from(h).ok()?, byte)?;
            let mut out = std::io::Cursor::new(Vec::new());
            im.write_to(&mut out, image::ImageFormat::Png).ok()?;
            let out = out.into_inner();
            if out.len() <= MASSIMO {
                return Some(out);
            }
        }
        None
    }

    /// L'anteprima, larga quanto lo spazio: trascinando si copre.
    pub fn disegna(&mut self, ui: &mut Ui, nome: &str) {
        let [w, h] = self.immagine.resolution();
        if w == 0 || h == 0 {
            return;
        }
        let texture = self.texture.get_or_insert_with(|| ui.ctx().load_texture("schermata", self.immagine.clone(), egui::TextureOptions::LINEAR));
        let larga = ui.available_width().min(w as f32);
        let scala = larga / w as f32;
        let (rect, risposta) = ui.allocate_exact_size(Vec2::new(larga, h as f32 * scala), Sense::drag());
        if std::mem::take(&mut self.nuova) {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
        }
        risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, nome));
        let intera = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(texture.id(), rect, intera, Color32::WHITE);
        if risposta.drag_started() {
            self.da = risposta.interact_pointer_pos();
        }
        let adesso = risposta.interact_pointer_pos();
        if let Some((a, b)) = self.da.zip(adesso) {
            ui.painter().rect_filled(Rect::from_two_pos(a, b).intersect(rect), 0.0, Color32::from_black_alpha(160));
        }
        if risposta.drag_stopped()
            && let Some((a, b)) = self.da.take().zip(adesso)
        {
            let pixel = |p: Pos2| ((p - rect.min) / scala).to_pos2();
            self.copri(pixel(a), pixel(b));
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn si_copre_si_ricomincia_e_il_png_sta_nel_limite() {
        let grande = ColorImage::new([3200, 20], vec![Color32::WHITE; 3200 * 20]);
        let mut s = Schermata::nuova(&grande);
        assert_eq!(s.immagine.resolution(), [1600, 10]);
        s.copri(Pos2::new(5.0, 2.0), Pos2::new(1.0, -40.0));
        assert_eq!((s.immagine.pixels()[1601], s.immagine.pixels()[1600 * 2 + 1]), (Color32::BLACK, Color32::WHITE));
        let png = s.png().unwrap();
        assert!(png.starts_with(b"\x89PNG") && png.len() <= MASSIMO);
        s.ricomincia();
        assert_eq!(s.immagine.pixels()[1601], Color32::WHITE);
    }
}
