// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Filigrana e timbro in blocco su foto e PDF: un testo o un logo, dove si vuole, quanto
//! trasparente si vuole.
//!
//! - Il risultato e' sempre un file nuovo nella sottocartella «con filigrana»: gli originali non
//!   si toccano.
//! - Nelle foto nuove non passano i dati nascosti (posizione, modello del telefono): di solito si
//!   mette la filigrana per pubblicarle. L'orientamento si applica ai pixel.
//! - Nei PDF il contenuto delle pagine resta com'e': la filigrana e' un'immagine sopra.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, ScaleFont};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Rgba, RgbaImage};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::base::{Avanzamento, Errore, Esito, Ferma, nome, nome_provvisorio, radice, suffisso_minuscolo};
use crate::lingua::{t, tf};
use crate::pdf_cbz::sopra::{self, Matrice};
use crate::{ambiente, sicuro};

/// Le foto accettate.
pub const FOTO: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".bmp", ".tif", ".tiff"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segno {
    /// puo' avere {data}, {nome}, {pagina}, {pagine}
    Testo(String),
    Logo(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Posizione {
    #[default]
    BassoDestra,
    BassoSinistra,
    AltoDestra,
    AltoSinistra,
    Centro,
    /// ripetuta su tutta l'immagine
    Ovunque,
}

impl Posizione {
    pub const TUTTE: [Posizione; 6] = [
        Posizione::BassoDestra,
        Posizione::BassoSinistra,
        Posizione::AltoDestra,
        Posizione::AltoSinistra,
        Posizione::Centro,
        Posizione::Ovunque,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scelte {
    pub segno: Segno,
    pub posizione: Posizione,
    /// 5-100
    pub opacita: u8,
    /// larghezza in percento di quella dell'immagine, 5-100
    pub grandezza: u8,
    /// solo per il testo
    pub colore: [u8; 3],
    /// in diagonale (45 gradi)
    pub obliqua: bool,
}

impl Scelte {
    pub fn controlla(&self) -> Esito<()> {
        match &self.segno {
            Segno::Testo(s) if s.trim().is_empty() => return Err(Errore::valore(t("Scrivi il testo della filigrana."))),
            Segno::Testo(s) if s.chars().count() > 200 => {
                return Err(Errore::valore(t("Testo troppo lungo: al massimo 200 caratteri.")));
            }
            Segno::Logo(p) if !p.is_file() => return Err(Errore::valore(t("Scegli un'immagine per il logo."))),
            _ => {}
        }
        if !(5..=100).contains(&self.opacita) || !(5..=100).contains(&self.grandezza) {
            return Err(Errore::valore(t("Opacità e grandezza: numeri fra 5 e 100.")));
        }
        Ok(())
    }
}

/// La sottocartella dei risultati.
pub fn cartella_risultati(cartella: &Path) -> PathBuf {
    cartella.join(t("con filigrana"))
}

/// Foto e PDF della cartella (senza i risultati di prima).
pub fn elenco(cartella: &Path, sottocartelle: bool) -> Vec<PathBuf> {
    let risultati = cartella_risultati(cartella);
    let mut v: Vec<PathBuf> = sicuro::tutti(cartella, sottocartelle, None)
        .filter(|p| {
            let e = suffisso_minuscolo(p);
            (e == ".pdf" || FOTO.contains(&e.as_str())) && !p.starts_with(&risultati)
        })
        .filter(|p| p.is_file() && !nome(p).starts_with('.') && !crate::nuvola::da_saltare(p))
        .collect();
    crate::base::ordina_percorsi(&mut v);
    v
}

// --- il segno come immagine ------------------------------------------------------------------------

/// Altezza a cui si disegna il testo: poi si rimpicciolisce, quindi resta nitido.
const ALTEZZA: f32 = 160.0;

/// Caratteri del sistema da provare, il primo che ha tutte le lettere del testo.
fn candidati() -> Vec<PathBuf> {
    if ambiente::windows() {
        let c = PathBuf::from(ambiente::variabile_piena("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
        return ["segoeuib.ttf", "arialbd.ttf", "arial.ttf", "msyhbd.ttc", "msyh.ttc", "malgun.ttf", "YuGothB.ttc", "seguisym.ttf"]
            .iter()
            .map(|n| c.join(n))
            .collect();
    }
    if ambiente::mac() {
        let c = Path::new("/System/Library/Fonts");
        return ["Supplemental/Arial Bold.ttf", "Helvetica.ttc", "Supplemental/Arial Unicode.ttf", "PingFang.ttc", "Hiragino Sans GB.ttc"]
            .iter()
            .map(|n| c.join(n))
            .collect();
    }
    // Linux: ogni distribuzione li mette dove vuole; prima quelli senza grazie in grassetto
    let posti = [PathBuf::from("/usr/share/fonts"), PathBuf::from("/usr/local/share/fonts"), ambiente::casa().join(".local/share/fonts")];
    let mut v: Vec<PathBuf> = posti
        .iter()
        .filter(|c| c.is_dir())
        .flat_map(|c| sicuro::tutti(c, true, None))
        .filter(|p| [".ttf", ".otf", ".ttc"].contains(&suffisso_minuscolo(p).as_str()))
        .collect();
    let voto = |p: &PathBuf| {
        let n = nome(p).to_lowercase();
        let buono = ["dejavusans-bold.", "notosans-bold.", "liberationsans-bold.", "dejavusans.", "notosans-regular.", "liberationsans-regular."]
            .iter()
            .position(|x| n.starts_with(x));
        (buono.unwrap_or(if n.contains("sans") { 10 } else { 20 }), n)
    };
    v.sort_by_cached_key(voto);
    v.truncate(400);
    v
}

/// Un carattere che ha tutte le lettere del testo. `riserva`: quello della finestra, se nel sistema
/// non c'e' niente.
fn carattere(testo: &str, riserva: &[u8]) -> Esito<FontVec> {
    let completo = |f: &FontVec| testo.chars().filter(|c| !c.is_whitespace()).all(|c| f.glyph_id(c).0 != 0);
    for p in candidati() {
        let Some(f) = fs::read(&p).ok().and_then(|d| FontVec::try_from_vec_and_index(d, 0).ok()) else { continue };
        if completo(&f) {
            return Ok(f);
        }
    }
    FontVec::try_from_vec(riserva.to_vec())
        .ok()
        .filter(completo)
        .ok_or_else(|| Errore::valore(t("nessun carattere del sistema ha tutte le lettere di questo testo")))
}

/// Il testo disegnato, ritagliato giusto.
fn disegna_testo(testo: &str, colore: [u8; 3], f: &FontVec) -> RgbaImage {
    let f = f.as_scaled(ALTEZZA);
    let mut x = 0.0f32;
    let mut prima = None;
    let mut contorni = Vec::new();
    for c in testo.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prima {
            x += f.kern(p, id);
        }
        let g = id.with_scale_and_position(ALTEZZA, ab_glyph::point(x, f.ascent()));
        if let Some(o) = f.outline_glyph(g) {
            contorni.push(o);
        }
        x += f.h_advance(id);
        prima = Some(id);
    }
    let (w, h) = (x.ceil().clamp(1.0, 30_000.0) as u32, (f.ascent() - f.descent()).ceil().max(1.0) as u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([colore[0], colore[1], colore[2], 0]));
    for o in contorni {
        let r = o.px_bounds();
        o.draw(|dx, dy, quanto| {
            let (px, py) = (r.min.x as i64 + i64::from(dx), r.min.y as i64 + i64::from(dy));
            if let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py))
                && px < w
                && py < h
            {
                let p = img.get_pixel_mut(px, py);
                p.0[3] = p.0[3].max((quanto.clamp(0.0, 1.0) * 255.0) as u8);
            }
        });
    }
    img
}

/// Gira di 45 gradi (verso l'alto a destra), su un quadro abbastanza grande.
fn obliqua(img: &RgbaImage) -> RgbaImage {
    let (w, h) = (f64::from(img.width()), f64::from(img.height()));
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let lato = ((w + h) * k).ceil().max(1.0);
    let vuoto = img.get_pixel_checked(0, 0).map_or([0; 4], |p| [p.0[0], p.0[1], p.0[2], 0]);
    RgbaImage::from_fn(lato as u32, lato as u32, |x, y| {
        let (dx, dy) = (f64::from(x) + 0.5 - lato / 2.0, f64::from(y) + 0.5 - lato / 2.0);
        let (sx, sy) = (dx * k - dy * k + w / 2.0 - 0.5, dx * k + dy * k + h / 2.0 - 0.5);
        if sx < 0.0 || sy < 0.0 || sx > w - 1.0 || sy > h - 1.0 {
            return Rgba(vuoto);
        }
        image::imageops::interpolate_bilinear(img, sx as f32, sy as f32).unwrap_or(Rgba(vuoto))
    })
}

/// Le parole fra graffe sostituite.
fn testo_vero(modello: &str, file: &Path, pagina: usize, pagine: usize) -> String {
    modello
        .replace("{data}", &chrono::Local::now().format("%d/%m/%Y").to_string())
        .replace("{nome}", &radice(file))
        .replace("{pagina}", &pagina.to_string())
        .replace("{pagine}", &pagine.to_string())
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Il segno pronto (con la sua trasparenza), a misura piena.
fn prepara(s: &Scelte, file: &Path, pagina: usize, pagine: usize, riserva: &[u8]) -> Esito<RgbaImage> {
    let mut img = match &s.segno {
        Segno::Testo(m) => {
            let testo = testo_vero(m, file, pagina, pagine);
            disegna_testo(&testo, s.colore, &carattere(&testo, riserva)?)
        }
        Segno::Logo(p) => {
            crate::nuvola::permetti_lettura(p)?;
            let logo = ImageReader::open(p)?.with_guessed_format()?.decode().map_err(illeggibile)?;
            let grande = logo.width().max(logo.height()) > 2000;
            (if grande { logo.resize(2000, 2000, image::imageops::FilterType::Lanczos3) } else { logo }).to_rgba8()
        }
    };
    if s.obliqua {
        img = obliqua(&img);
    }
    for p in img.pixels_mut() {
        p.0[3] = (u32::from(p.0[3]) * u32::from(s.opacita) / 100) as u8;
    }
    Ok(img)
}

fn illeggibile(e: image::ImageError) -> Errore {
    Errore::valore(tf("immagine non leggibile: {0}", &[&e]))
}

/// Dove va il segno su un foglio `w` x `h`: (x, y, larghezza, altezza) con l'origine in alto.
fn posti(s: &Scelte, w: f32, h: f32, forma: f32) -> Vec<[f32; 4]> {
    let mut lw = (w * f32::from(s.grandezza) / 100.0).max(1.0);
    let mut lh = lw * forma;
    let margine = w.min(h) * 0.03;
    // mai fuori dal foglio in altezza
    let massimo = (h - 2.0 * margine).max(1.0);
    if lh > massimo {
        (lw, lh) = (massimo / forma, massimo);
    }
    let (destra, basso) = (w - lw - margine, h - lh - margine);
    let dove = match s.posizione {
        Posizione::BassoDestra => vec![(destra, basso)],
        Posizione::BassoSinistra => vec![(margine, basso)],
        Posizione::AltoDestra => vec![(destra, margine)],
        Posizione::AltoSinistra => vec![(margine, margine)],
        Posizione::Centro => vec![((w - lw) / 2.0, (h - lh) / 2.0)],
        Posizione::Ovunque => {
            let (passo_x, passo_y) = (lw * 1.35, lh * if s.obliqua { 1.1 } else { 3.0 });
            let mut v = Vec::new();
            let mut y = margine;
            let mut riga = 0u32;
            while y < h && v.len() < 400 {
                let mut x = if riga.is_multiple_of(2) { 0.0 } else { -passo_x / 2.0 };
                while x < w && v.len() < 400 {
                    v.push((x, y));
                    x += passo_x;
                }
                y += passo_y;
                riga += 1;
            }
            v
        }
    };
    // a destra in una pagina piu' stretta del segno: si parte dal bordo
    let sporge = s.posizione == Posizione::Ovunque;
    dove.into_iter().map(|(x, y)| [if sporge { x } else { x.max(0.0) }, y.max(0.0), lw, lh]).collect()
}

// --- le foto ----------------------------------------------------------------------------------------

fn una_foto(file: &Path, s: &Scelte, riserva: &[u8]) -> Esito<Vec<u8>> {
    let dati = fs::read(file)?;
    let mut lettore = ImageReader::new(Cursor::new(&dati)).with_guessed_format()?.into_decoder().map_err(illeggibile)?;
    let giro = lettore.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let colori = lettore.icc_profile().ok().flatten();
    let mut img = DynamicImage::from_decoder(lettore).map_err(illeggibile)?;
    img.apply_orientation(giro);
    let segno = prepara(s, file, 1, 1, riserva)?;
    let trasparente = img.color().has_alpha();
    let mut tela = img.to_rgba8();
    drop(img);
    let forma = segno.height() as f32 / segno.width().max(1) as f32;
    let posti = posti(s, tela.width() as f32, tela.height() as f32, forma);
    if let Some([_, _, w, h]) = posti.first().copied() {
        let piccolo = image::imageops::resize(
            &segno,
            (w.round() as u32).max(1),
            (h.round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        );
        for [x, y, _, _] in posti {
            image::imageops::overlay(&mut tela, &piccolo, x.round() as i64, y.round() as i64);
        }
    }
    codifica(&tela, trasparente, &suffisso_minuscolo(file), colori)
}

/// Nello stesso formato di partenza, col profilo dei colori di prima.
fn codifica(tela: &RgbaImage, trasparente: bool, est: &str, colori: Option<Vec<u8>>) -> Esito<Vec<u8>> {
    let mut out = Vec::new();
    let (w, h) = tela.dimensions();
    let rgb = DynamicImage::ImageRgba8(tela.clone());
    match est {
        ".jpg" | ".jpeg" => {
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 93);
            if let Some(c) = colori {
                let _ = e.set_icc_profile(c);
            }
            e.write_image(rgb.to_rgb8().as_raw(), w, h, image::ExtendedColorType::Rgb8).map_err(illeggibile)?;
        }
        ".png" => {
            let mut e = image::codecs::png::PngEncoder::new(&mut out);
            if let Some(c) = colori {
                let _ = e.set_icc_profile(c);
            }
            if trasparente {
                e.write_image(tela.as_raw(), w, h, image::ExtendedColorType::Rgba8).map_err(illeggibile)?;
            } else {
                e.write_image(rgb.to_rgb8().as_raw(), w, h, image::ExtendedColorType::Rgb8).map_err(illeggibile)?;
            }
        }
        _ => {
            let formato = match est {
                ".webp" => image::ImageFormat::WebP,
                ".bmp" => image::ImageFormat::Bmp,
                _ => image::ImageFormat::Tiff,
            };
            let img = if trasparente && est != ".bmp" { rgb } else { DynamicImage::ImageRgb8(rgb.to_rgb8()) };
            img.write_to(&mut Cursor::new(&mut out), formato).map_err(illeggibile)?;
        }
    }
    Ok(out)
}

// --- i PDF -------------------------------------------------------------------------------------------

fn comprimi(dati: &[u8]) -> Esito<Vec<u8>> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(dati)?;
    Ok(z.finish()?)
}

/// Il segno come immagine del PDF, con la trasparenza a parte (SMask).
fn immagine_pdf(doc: &mut Document, img: &RgbaImage) -> Esito<ObjectId> {
    let mut d = Dictionary::new();
    d.set("Type", "XObject");
    d.set("Subtype", "Image");
    d.set("Width", i64::from(img.width()));
    d.set("Height", i64::from(img.height()));
    d.set("BitsPerComponent", 8);
    d.set("Filter", "FlateDecode");
    let mut maschera = d.clone();
    maschera.set("ColorSpace", "DeviceGray");
    let alfa: Vec<u8> = img.pixels().map(|p| p.0[3]).collect();
    let maschera = doc.add_object(Stream::new(maschera, comprimi(&alfa)?).with_compression(false));
    d.set("ColorSpace", "DeviceRGB");
    d.set("SMask", Object::Reference(maschera));
    let colori: Vec<u8> = img.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2]]).collect();
    Ok(doc.add_object(Stream::new(d, comprimi(&colori)?).with_compression(false)))
}

fn un_pdf(file: &Path, s: &Scelte, riserva: &[u8], ferma: Option<&Ferma>) -> Esito<Vec<u8>> {
    let mut doc = sopra::carica(file)?;
    let pagine = sopra::pagine_visibili(&doc);
    // un segno solo per tutte le pagine, a meno che il testo cambi da una all'altra
    let cambia = matches!(&s.segno, Segno::Testo(m) if m.contains("{pagina}"));
    let mut pronto: Option<(ObjectId, f32)> = None;
    for (i, p) in pagine.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let (x, forma) = match pronto.filter(|_| !cambia) {
            Some(v) => v,
            None => {
                let img = prepara(s, file, i + 1, pagine.len(), riserva)?;
                (immagine_pdf(&mut doc, &img)?, img.height() as f32 / img.width().max(1) as f32)
            }
        };
        pronto = Some((x, forma));
        let (w, h) = p.misure();
        // nel PDF l'origine e' in basso, e un'immagine e' un quadrato di lato 1
        let matrici: Vec<Matrice> =
            posti(s, w, h, forma).into_iter().map(|[px, py, lw, lh]| [lw, 0.0, 0.0, lh, px, h - py - lh]).collect();
        sopra::disegna(&mut doc, p, x, &matrici)?;
    }
    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Mette la filigrana su un file: ritorna quello nuovo. `base`: la cartella da cui si e' partiti.
pub fn uno(file: &Path, base: &Path, s: &Scelte, riserva: &[u8], ferma: Option<&Ferma>) -> Esito<PathBuf> {
    s.controlla()?;
    crate::nuvola::permetti_lettura(file)?;
    let dati =
        if suffisso_minuscolo(file) == ".pdf" { un_pdf(file, s, riserva, ferma)? } else { una_foto(file, s, riserva)? };
    // stesse sottocartelle dell'originale: due foto con lo stesso nome non si mescolano
    let dentro = file.parent().and_then(|c| c.strip_prefix(base).ok()).unwrap_or(Path::new(""));
    let cartella = cartella_risultati(base).join(dentro);
    fs::create_dir_all(&cartella)?;
    let tmp = nome_provvisorio(&cartella, &suffisso_minuscolo(file));
    let esito = fs::write(&tmp, dati).and_then(|()| sicuro::metti_senza_sovrascrivere(&tmp, &cartella.join(nome(file))));
    esito.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.into()
    })
}

/// Tutti i file scelti: (fatti, errori).
pub fn esegui(
    file: &[PathBuf],
    base: &Path,
    s: &Scelte,
    riserva: &[u8],
    ferma: &Ferma,
    avanzamento: Avanzamento,
) -> Esito<(Vec<PathBuf>, Vec<String>)> {
    s.controlla()?;
    let (mut fatti, mut errori) = (Vec::new(), Vec::new());
    for (i, f) in file.iter().enumerate() {
        if ferma.richiesto() {
            break;
        }
        match uno(f, base, s, riserva, Some(ferma)) {
            Ok(p) => fatti.push(p),
            Err(Errore::Annullato) => break,
            Err(e) => errori.push(format!("{}: {e}", nome(f))),
        }
        if let Some(a) = avanzamento {
            a(i + 1, file.len());
        }
    }
    Ok((fatti, errori))
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    fn scelte(p: &Prova) -> Scelte {
        let logo = p.d.join("logo.png");
        RgbaImage::from_pixel(20, 10, Rgba([255, 0, 0, 255])).save(&logo).unwrap();
        Scelte {
            segno: Segno::Logo(logo),
            posizione: Posizione::BassoDestra,
            opacita: 100,
            grandezza: 20,
            colore: [255, 255, 255],
            obliqua: false,
        }
    }

    fn foto(p: &Prova, nome: &str) -> PathBuf {
        let f = p.d.join("foto").join(nome);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        image::RgbImage::from_pixel(200, 100, image::Rgb([0, 0, 255])).save(&f).unwrap();
        f
    }

    #[test]
    fn il_logo_va_nell_angolo_e_l_originale_resta() {
        let p = Prova::nuova();
        let mut s = scelte(&p);
        let base = p.d.join("foto");
        for nome_file in ["a.png", "b.jpg", "sotto/c.webp"] {
            let f = foto(&p, nome_file);
            let prima = fs::read(&f).unwrap();
            let nuovo = uno(&f, &base, &s, &[], None).unwrap();
            assert_eq!(nuovo, cartella_risultati(&base).join(nome_file.replace('/', std::path::MAIN_SEPARATOR_STR)));
            assert_eq!(fs::read(&f).unwrap(), prima);
            let img = image::open(&nuovo).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (200, 100));
            let (dentro, fuori) = (img.get_pixel(180, 88), img.get_pixel(20, 20));
            assert!(dentro.0[0] > 200 && dentro.0[2] < 60, "{nome_file} {dentro:?}");
            assert!(fuori.0[2] > 200 && fuori.0[0] < 60, "{nome_file} {fuori:?}");
        }
        s.opacita = 50;
        s.posizione = Posizione::AltoSinistra;
        let nuovo = uno(&base.join("a.png"), &base, &s, &[], None).unwrap();
        assert_eq!(nome(&nuovo), "a (2).png");
        let px = *image::open(&nuovo).unwrap().to_rgb8().get_pixel(15, 10);
        assert!((100..160).contains(&px.0[0]) && (100..160).contains(&px.0[2]), "{px:?}");
        // i risultati non rientrano nell'elenco
        assert_eq!(elenco(&base, true).len(), 3);
    }

    #[test]
    fn la_posizione_gps_non_passa_e_l_orientamento_si_applica() {
        let p = Prova::nuova();
        let f = foto(&p, "gps.jpg");
        // un EXIF con orientamento 6 (girata) e un testo riconoscibile
        let mut exif = crate::exif::solo_orientamento(6);
        exif.extend(b"SEGRETO");
        let dati = crate::immagini::jpeg_senza_dati(&fs::read(&f).unwrap(), &exif, false).unwrap();
        fs::write(&f, dati).unwrap();
        let nuovo = uno(&f, &p.d.join("foto"), &scelte(&p), &[], None).unwrap();
        let dati = fs::read(nuovo).unwrap();
        assert!(!dati.windows(7).any(|w| w == b"SEGRETO"));
        assert_eq!(image::load_from_memory(&dati).unwrap().to_rgb8().dimensions(), (100, 200));
    }

    #[test]
    fn i_posti_stanno_nel_foglio() {
        let p = Prova::nuova();
        let mut s = scelte(&p);
        for posizione in Posizione::TUTTE {
            s.posizione = posizione;
            for (w, h, forma) in [(800.0, 600.0, 0.1), (100.0, 900.0, 4.0), (900.0, 100.0, 1.0)] {
                s.grandezza = 90;
                let v = posti(&s, w, h, forma);
                assert!(!v.is_empty() && v.len() <= 400);
                if posizione != Posizione::Ovunque {
                    let [x, y, lw, lh] = v[0];
                    assert!(x >= 0.0 && y >= 0.0 && x + lw <= w + 0.5 && y + lh <= h + 0.5, "{posizione:?} {v:?}");
                }
            }
        }
    }

    #[test]
    fn il_testo_si_disegna_e_si_gira() {
        let _p = Prova::nuova();
        // senza caratteri di sistema (container minimo) il testo non si puo' provare
        let Ok(f) = carattere("Bozza è Жук", &[]) else { return };
        let img = disegna_testo("Bozza", [10, 20, 30], &f);
        assert!(img.width() > img.height());
        let pieni = img.pixels().filter(|p| p.0[3] > 200).count();
        assert!(pieni > 1000);
        assert!(img.pixels().all(|p| p.0[..3] == [10, 20, 30]));
        let g = obliqua(&img);
        assert!(g.width() == g.height() && g.pixels().filter(|p| p.0[3] > 200).count() > pieni / 2);
        assert!(carattere("\u{10FFFF}", b"non un carattere").is_err());
        assert_eq!(testo_vero("{nome} {pagina}/{pagine}\n", Path::new("x/atto.pdf"), 2, 9), "atto 2/9");
    }

    #[test]
    fn il_pdf_tiene_il_testo_e_prende_la_filigrana() {
        let p = Prova::nuova();
        let f = p.d.join("atto.pdf");
        sopra::prove::pdf(3, "Contratto", 90).save(&f).unwrap();
        let mut s = scelte(&p);
        s.posizione = Posizione::Ovunque;
        let nuovo = uno(&f, &p.d, &s, &[], None).unwrap();
        let d = sopra::carica(&nuovo).unwrap();
        assert_eq!(d.get_pages().len(), 3);
        assert!(d.extract_text(&[1, 2, 3]).unwrap().contains("Contratto"));
        for p in sopra::pagine(&d) {
            assert!(String::from_utf8(d.get_page_content(p.id)).unwrap().contains("/Organizer0 Do"));
        }
        // una sola immagine (con la sua maschera) per tutte le pagine
        let immagini = d.objects.values().filter(|o| o.as_stream().is_ok_and(|s| s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Image"))).count();
        assert_eq!(immagini, 2);
    }

    #[test]
    fn scelte_sbagliate() {
        let p = Prova::nuova();
        let s = scelte(&p);
        assert!(Scelte { opacita: 4, ..s.clone() }.controlla().is_err());
        assert!(Scelte { segno: Segno::Testo("  ".into()), ..s.clone() }.controlla().is_err());
        assert!(Scelte { segno: Segno::Logo(p.d.join("manca.png")), ..s.clone() }.controlla().is_err());
        let rotta = p.file("foto/rotta.jpg", "no");
        let (fatti, errori) = esegui(&[rotta], &p.d.join("foto"), &s, &[], &Ferma::nuovo(), None).unwrap();
        assert_eq!((fatti.len(), errori.len()), (0, 1));
    }
}
