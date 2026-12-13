// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Mettere qualcosa SOPRA le pagine di un PDF senza toccare quello che c'e': lo strato di testo
//! invisibile dell'OCR, la filigrana. Il contenuto della pagina resta byte per byte: si aggiunge un
//! oggetto e due righe che lo disegnano.
//!
//! Chi chiama ragiona con la pagina come si VEDE (origine in basso a sinistra, punti): la
//! rotazione della pagina e i margini che non partono da zero li sistema [`Pagina::matrice`].

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::base::{Errore, Esito};

/// Una matrice del PDF: x' = a x + c y + e, y' = b x + d y + f.
pub type Matrice = [f32; 6];

/// `prima` e poi `dopo`.
pub fn componi(prima: Matrice, dopo: Matrice) -> Matrice {
    let [a, b, c, d, e, f] = prima;
    let [g, h, i, l, m, n] = dopo;
    [a * g + b * i, a * h + b * l, c * g + d * i, c * h + d * l, e * g + f * i + m, e * h + f * l + n]
}

pub fn errore(e: lopdf::Error) -> Errore {
    Errore::valore(crate::tf("PDF non leggibile: {0}", &[&e]))
}

/// Dove sta una pagina e come si vede.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pagina {
    pub id: ObjectId,
    riquadro: [f32; 4],
    giro: i64,
}

impl Pagina {
    /// (larghezza, altezza) come si vede, in punti.
    pub fn misure(&self) -> (f32, f32) {
        let [x0, y0, x1, y1] = self.riquadro;
        if self.giro % 180 == 0 { (x1 - x0, y1 - y0) } else { (y1 - y0, x1 - x0) }
    }

    /// Dalla pagina come si vede alle coordinate vere del PDF.
    pub fn matrice(&self) -> Matrice {
        let [x0, y0, x1, y1] = self.riquadro;
        match self.giro {
            90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            270 => [0.0, -1.0, 1.0, 0.0, x0, y1],
            _ => [1.0, 0.0, 0.0, 1.0, x0, y0],
        }
    }
}

/// Un valore della pagina, anche ereditato dai nodi sopra.
fn ereditato(doc: &Document, pagina: ObjectId, chiave: &[u8]) -> Option<Object> {
    let mut id = pagina;
    for _ in 0..64 {
        let d = doc.get_dictionary(id).ok()?;
        if let Ok(v) = d.get(chiave) {
            return doc.dereference(v).ok().map(|(_, o)| o.clone());
        }
        id = d.get(b"Parent").and_then(Object::as_reference).ok()?;
    }
    None
}

/// Un riquadro della pagina (`MediaBox`, `CropBox`), messo dritto.
fn riquadro(doc: &Document, id: ObjectId, chiave: &[u8]) -> Option<[f32; 4]> {
    let numeri: Vec<f32> = ereditato(doc, id, chiave)
        .and_then(|o| o.as_array().ok().cloned())
        .into_iter()
        .flatten()
        .filter_map(|o| doc.dereference(&o).ok().and_then(|(_, o)| o.as_float().ok()))
        .collect();
    let [a, b, c, d] = numeri[..] else { return None };
    ((a - c).abs() > 1.0 && (b - d).abs() > 1.0).then(|| [a.min(c), b.min(d), a.max(c), b.max(d)])
}

/// Le pagine del documento, in ordine, con il foglio intero.
pub fn pagine(doc: &Document) -> Vec<Pagina> {
    elenco(doc, false)
}

/// Le pagine con la sola parte che i lettori mostrano (`CropBox`): un PDF ritagliato ha margini che
/// nessuno vede.
pub fn pagine_visibili(doc: &Document) -> Vec<Pagina> {
    elenco(doc, true)
}

fn elenco(doc: &Document, solo_visibile: bool) -> Vec<Pagina> {
    doc.get_pages()
        .into_values()
        .map(|id| {
            let mut r = riquadro(doc, id, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
            if let Some([a, b, c, d]) = riquadro(doc, id, b"CropBox").filter(|_| solo_visibile) {
                let v = [a.max(r[0]), b.max(r[1]), c.min(r[2]), d.min(r[3])];
                if v[2] - v[0] > 1.0 && v[3] - v[1] > 1.0 {
                    r = v;
                }
            }
            let giro = ereditato(doc, id, b"Rotate").and_then(|o| o.as_i64().ok()).unwrap_or(0).rem_euclid(360);
            Pagina { id, riquadro: r, giro }
        })
        .collect()
}

/// Copia della voce di un dizionario, seguendo i riferimenti.
fn dizionario(doc: &Document, o: Option<&Object>) -> Dictionary {
    o.and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_dict().ok().cloned()).unwrap_or_default()
}

/// Disegna l'oggetto `x` (un'immagine o un Form XObject) sulla pagina, una volta per matrice
/// (coordinate della pagina come si vede).
pub fn disegna(doc: &mut Document, p: &Pagina, x: ObjectId, matrici: &[Matrice]) -> Esito<()> {
    // le risorse possono essere ereditate o in comune con altre pagine: se ne fa una copia sua
    let risorse = ereditato(doc, p.id, b"Resources");
    let mut risorse = risorse.and_then(|o| o.as_dict().ok().cloned()).unwrap_or_default();
    let mut oggetti = dizionario(doc, risorse.get(b"XObject").ok());
    let nome = (0..).map(|i| format!("Organizer{i}")).find(|n| !oggetti.has(n.as_bytes())).unwrap_or_default();
    oggetti.set(nome.as_bytes().to_vec(), Object::Reference(x));
    risorse.set("XObject", oggetti);

    let mut comandi = String::from("\nQ\n");
    for m in matrici {
        let [a, b, c, d, e, f] = componi(*m, p.matrice());
        comandi.push_str(&format!("q {a:.5} {b:.5} {c:.5} {d:.5} {e:.3} {f:.3} cm /{nome} Do Q\n"));
    }
    // il contenuto di prima fra q e Q: se lascia la matrice cambiata, il nostro non si sposta
    let apre = doc.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
    let chiude = doc.add_object(Stream::new(Dictionary::new(), comandi.into_bytes()));
    let pagina = doc.get_dictionary(p.id).map_err(errore)?;
    let prima: Vec<Object> = match pagina.get(b"Contents").ok() {
        Some(Object::Array(v)) => v.clone(),
        Some(Object::Reference(r)) => match doc.get_object(*r) {
            Ok(Object::Array(v)) => v.clone(),
            _ => vec![Object::Reference(*r)],
        },
        _ => Vec::new(),
    };
    let mut contenuti = vec![Object::Reference(apre)];
    contenuti.extend(prima);
    contenuti.push(Object::Reference(chiude));
    let pagina = doc.get_object_mut(p.id).and_then(Object::as_dict_mut).map_err(errore)?;
    pagina.set("Contents", contenuti);
    pagina.set("Resources", risorse);
    Ok(())
}

/// Porta la prima pagina di `altro` dentro `doc` come oggetto da disegnare. Ritorna l'oggetto e le
/// misure (punti) della pagina portata.
pub fn importa_pagina(doc: &mut Document, mut altro: Document) -> Esito<(ObjectId, f32, f32)> {
    altro.renumber_objects_with(doc.max_id + 1);
    let Some(p) = pagine(&altro).first().copied() else {
        return Err(Errore::valore(crate::t("PDF senza pagine")));
    };
    let risorse = ereditato(&altro, p.id, b"Resources").unwrap_or_else(|| Dictionary::new().into());
    let contenuto = altro.get_page_content(p.id);
    let (w, h) = p.misure();
    let mut d = Dictionary::new();
    d.set("Type", "XObject");
    d.set("Subtype", "Form");
    d.set("BBox", p.riquadro.iter().map(|n| Object::Real(f64::from(*n))).collect::<Vec<_>>());
    d.set("Resources", risorse);
    let mut flusso = Stream::new(d, contenuto);
    let _ = flusso.compress(); // se non conviene resta com'e'
    doc.max_id = altro.max_id.max(doc.max_id);
    doc.objects.extend(altro.objects);
    Ok((doc.add_object(flusso), w, h))
}

/// Carica un PDF da modificare: cifrato o illeggibile = errore.
pub fn carica(p: &std::path::Path) -> Esito<Document> {
    crate::nuvola::permetti_lettura(p)?;
    let opzioni = lopdf::LoadOptions { strict: false, ..Default::default() };
    let doc = Document::load_with_options(p, opzioni).map_err(errore)?;
    if doc.is_encrypted() {
        return Err(Errore::valore(crate::t("PDF con password: toglila prima")));
    }
    Ok(doc)
}

#[cfg(test)]
pub(crate) mod prove {
    use super::*;

    /// Un PDF di `n` pagine A5 con una scritta, per i collaudi (anche di altri moduli).
    pub(crate) fn pdf(n: usize, testo: &str, giro: i64) -> Document {
        let mut d = Document::with_version("1.5");
        let pagine = d.new_object_id();
        let carattere = d.add_object(lopdf::dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let risorse = d.add_object(lopdf::dictionary! { "Font" => lopdf::dictionary! { "F1" => carattere } });
        let mut figli: Vec<Object> = Vec::new();
        for _ in 0..n {
            let c = format!("BT /F1 24 Tf 40 300 Td ({testo}) Tj ET");
            let c = d.add_object(Stream::new(Dictionary::new(), c.into_bytes()));
            let p = d.add_object(lopdf::dictionary! { "Type" => "Page", "Parent" => pagine, "Contents" => c, "Rotate" => giro });
            figli.push(p.into());
        }
        d.objects.insert(
            pagine,
            lopdf::dictionary! { "Type" => "Pages", "Kids" => figli, "Count" => n as i64, "Resources" => risorse,
                "MediaBox" => vec![10.into(), 20.into(), 430.into(), 615.into()] }
            .into(),
        );
        let catalogo = d.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pagine });
        d.trailer.set("Root", catalogo);
        d
    }

    #[test]
    fn la_matrice_segue_la_rotazione() {
        let punto = |m: Matrice, x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        for (giro, misure, origine, opposto) in [
            (0, (420.0, 595.0), (10.0, 20.0), (430.0, 615.0)),
            (90, (595.0, 420.0), (430.0, 20.0), (10.0, 615.0)),
            (180, (420.0, 595.0), (430.0, 615.0), (10.0, 20.0)),
            (270, (595.0, 420.0), (10.0, 615.0), (430.0, 20.0)),
            (-90, (595.0, 420.0), (10.0, 615.0), (430.0, 20.0)),
        ] {
            let d = pdf(1, "x", giro);
            let p = pagine(&d)[0];
            assert_eq!(p.misure(), misure, "{giro}");
            assert_eq!(punto(p.matrice(), 0.0, 0.0), origine, "{giro}");
            assert_eq!(punto(p.matrice(), misure.0, misure.1), opposto, "{giro}");
        }
        assert_eq!(componi([2.0, 0.0, 0.0, 2.0, 5.0, 6.0], [1.0, 0.0, 0.0, 1.0, 10.0, 20.0]), [2.0, 0.0, 0.0, 2.0, 15.0, 26.0]);
    }

    #[test]
    fn la_parte_visibile_e_il_ritaglio() {
        let mut d = pdf(1, "x", 0);
        assert_eq!(pagine_visibili(&d), pagine(&d));
        let id = pagine(&d)[0].id;
        d.get_dictionary_mut(id).unwrap().set("CropBox", vec![110.into(), 120.into(), 900.into(), 320.into()]);
        assert_eq!(pagine(&d)[0].misure(), (420.0, 595.0));
        let p = pagine_visibili(&d)[0];
        assert_eq!((p.misure(), p.matrice()[4], p.matrice()[5]), ((320.0, 200.0), 110.0, 120.0));
    }

    #[test]
    fn il_testo_di_prima_resta_e_quello_nuovo_si_trova() {
        let mut d = pdf(2, "Prima", 0);
        let (x, w, _) = importa_pagina(&mut d, pdf(1, "Nuovo", 0)).unwrap();
        assert_eq!(w, 420.0);
        let p = pagine(&d);
        disegna(&mut d, &p[1], x, &[[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]]).unwrap();
        disegna(&mut d, &p[1], x, &[[1.0, 0.0, 0.0, 1.0, 0.0, 50.0]]).unwrap(); // due volte: nomi diversi
        let cartella = tempfile::tempdir().unwrap();
        let f = cartella.path().join("x.pdf");
        d.prune_objects();
        d.save(&f).unwrap();
        let d = carica(&f).unwrap();
        assert_eq!(d.get_pages().len(), 2);
        assert!(d.extract_text(&[1]).unwrap().contains("Prima"));
        let c = String::from_utf8(d.get_page_content(pagine(&d)[1].id)).unwrap();
        assert!(c.contains("(Prima)") && c.contains("/Organizer0 Do") && c.contains("/Organizer1 Do"), "{c}");
        assert!(!String::from_utf8(d.get_page_content(pagine(&d)[0].id)).unwrap().contains("Organizer"));
    }
}
