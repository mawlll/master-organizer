// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Icone a linea su griglia 24x24, le stesse di `ICONE` in interfaccia.py, disegnate come vettori
//! (nitide a ogni scala dello schermo, senza immagini).

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, pos2};

/// Un pezzo di icona, in coordinate della griglia 24x24.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Forma {
    /// Linea spezzata con gli estremi tondi («l»).
    Linea(&'static [(f32, f32)]),
    /// Rettangolo arrotondato: x0, y0, x1, y1, raggio («r»).
    Rettangolo(f32, f32, f32, f32, f32),
    /// Cerchio: centro x, centro y, raggio («c»).
    Cerchio(f32, f32, f32),
}

use Forma::{Cerchio as C, Linea as L, Rettangolo as R};

/// `ICONE` di interfaccia.py, nello stesso ordine e con gli stessi numeri.
pub const ICONE: &[(&str, &[Forma])] = &[
    ("ren", &[L(&[(4., 7.), (20., 7.)]), L(&[(4., 12.), (14., 12.)]), L(&[(4., 17.), (10., 17.)])]),
    (
        "dup",
        &[
            R(8., 8., 20., 20., 2.),
            L(&[(16., 8.), (16., 6.), (14., 4.), (6., 4.), (4., 6.), (4., 14.), (6., 16.), (8., 16.)]),
        ],
    ),
    (
        "mov",
        &[L(&[
            (3., 7.),
            (5., 5.),
            (9., 5.),
            (11., 7.),
            (19., 7.),
            (21., 9.),
            (21., 17.),
            (19., 19.),
            (5., 19.),
            (3., 17.),
            (3., 7.),
        ])],
    ),
    (
        "cln",
        &[
            L(&[(4., 7.), (20., 7.)]),
            L(&[(10., 11.), (10., 17.)]),
            L(&[(14., 11.), (14., 17.)]),
            L(&[(6., 7.), (7., 19.), (17., 19.), (18., 7.)]),
            L(&[(9., 7.), (9., 4.), (15., 4.), (15., 7.)]),
        ],
    ),
    (
        "int",
        &[
            L(&[(12., 3.), (20., 6.), (20., 12.), (17., 17.), (12., 21.), (7., 17.), (4., 12.), (4., 6.), (12., 3.)]),
            L(&[(9., 12.), (11., 14.), (15., 10.)]),
        ],
    ),
    (
        "imp",
        &[
            L(&[(7., 11.), (7., 8.), (9., 5.), (12., 4.), (15., 5.), (17., 8.), (17., 12.)]),
            L(&[(10., 20.), (10., 9.), (12., 7.), (14., 9.), (14., 13.)]),
            L(&[(4., 16.), (4., 12.)]),
            L(&[(20., 16.), (20., 13.)]),
            L(&[(14., 17.), (14., 20.)]),
            L(&[(7., 15.), (7., 19.)]),
            L(&[(17., 16.), (17., 19.)]),
        ],
    ),
    (
        "cmp",
        &[
            L(&[(8., 3.), (8., 21.)]),
            L(&[(16., 3.), (16., 21.)]),
            L(&[(3., 8.), (8., 8.)]),
            L(&[(16., 16.), (21., 16.)]),
        ],
    ),
    ("spc", &[R(3., 3., 11., 13., 1.), R(13., 3., 21., 9., 1.), R(13., 11., 21., 21., 1.), R(3., 15., 11., 21., 1.)]),
    (
        "ana",
        &[
            L(&[(4., 20.), (4., 10.)]),
            L(&[(10., 20.), (10., 4.)]),
            L(&[(16., 20.), (16., 12.)]),
            L(&[(2., 20.), (22., 20.)]),
        ],
    ),
    (
        "eye",
        &[
            L(&[(2., 12.), (6., 7.), (12., 5.), (18., 7.), (22., 12.), (18., 17.), (12., 19.), (6., 17.), (2., 12.)]),
            C(12., 12., 3.),
        ],
    ),
    ("clk", &[C(12., 12., 9.), L(&[(12., 7.), (12., 12.), (15., 14.)])]),
    (
        "set",
        &[
            L(&[(4., 7.), (20., 7.)]),
            L(&[(4., 12.), (20., 12.)]),
            L(&[(4., 17.), (20., 17.)]),
            C(9., 7., 2.),
            C(15., 12., 2.),
            C(8., 17., 2.),
        ],
    ),
    (
        "arc",
        &[R(4., 4., 20., 20., 2.), L(&[(12., 4.), (12., 7.)]), L(&[(12., 9.), (12., 11.)]), R(10., 13., 14., 17., 1.)],
    ),
    ("nom", &[L(&[(12., 4.), (21., 20.), (3., 20.), (12., 4.)]), L(&[(12., 10.), (12., 15.)]), C(12., 17.5, 0.6)]),
    (
        "img",
        &[R(3., 5., 21., 19., 2.), C(8.5, 10., 1.5), L(&[(4., 18.), (10., 13.), (13., 16.), (16., 12.), (20., 17.)])],
    ),
    ("med", &[R(3., 5., 21., 19., 2.), L(&[(10., 9.), (15., 12.), (10., 15.), (10., 9.)])]),
    ("tag", &[L(&[(3., 12.), (3., 4.), (11., 4.), (21., 14.), (13., 22.), (3., 12.)]), C(7.5, 8.5, 1.2)]),
    (
        "pdf",
        &[L(&[(6., 3.), (14., 3.), (19., 8.), (19., 21.), (6., 21.), (6., 3.)]), L(&[(14., 3.), (14., 8.), (19., 8.)])],
    ),
    ("app", &[R(3., 3., 10., 10., 1.), R(14., 3., 21., 10., 1.), R(3., 14., 10., 21., 1.), R(14., 14., 21., 21., 1.)]),
    (
        "reg",
        &[
            L(&[
                (3., 12.),
                (4., 8.),
                (7., 5.),
                (12., 3.),
                (17., 4.),
                (21., 8.),
                (21., 14.),
                (18., 19.),
                (12., 21.),
                (7., 20.),
                (4., 17.),
                (3., 12.),
            ]),
            L(&[(12., 8.), (12., 12.), (15., 14.)]),
        ],
    ),
    // solo in Rust (dopo quelle di interfaccia.py): «Programmi installati», freccia nel vassoio
    (
        "upd",
        &[
            L(&[(4., 14.), (4., 20.), (20., 20.), (20., 14.)]),
            L(&[(12., 3.), (12., 15.)]),
            L(&[(7., 10.), (12., 15.), (17., 10.)]),
        ],
    ),
    // solo in Rust: «Converti video», schermo con il triangolo di play
    ("vid", &[R(3., 5., 21., 19., 2.), L(&[(10., 9.), (10., 15.), (15., 12.), (10., 9.)])]),
    ("aud", &[L(&[(9., 18.), (9., 5.), (19., 3.), (19., 16.)]), C(6.5, 18., 2.5), C(16.5, 16., 2.5)]),
    ("hom", &[L(&[(3., 11.), (12., 4.), (21., 11.)]), L(&[(5., 10.), (5., 20.), (19., 20.), (19., 10.)]), L(&[(10., 20.), (10., 14.), (14., 14.), (14., 20.)])]),
    // un disco fisso: il corpo, la fessura e la spia
    ("dsk", &[R(3., 6., 21., 18., 2.), L(&[(6., 14.), (14., 14.)]), C(17.5, 14., 1.)]),
    // chiave: l'anello, il gambo e i denti
    ("key", &[C(8., 15., 4.5), L(&[(11.5, 11.5), (20., 3.)]), L(&[(16., 7.), (19., 10.)])]),
    // foglio con le righe e una freccia che sale
    ("rep", &[R(4., 3., 20., 21., 2.), L(&[(8., 16.), (11., 12.), (13., 14.), (16., 9.)]), L(&[(13., 9.), (16., 9.), (16., 12.)])]),
    // clessidra
    ("hrg", &[L(&[(6., 3.), (18., 3.)]), L(&[(6., 21.), (18., 21.)]), L(&[(7., 3.), (7., 7.), (12., 12.), (17., 7.), (17., 3.)]), L(&[(7., 21.), (7., 17.), (12., 12.), (17., 17.), (17., 21.)])]),
    // foglio dentro gli angoli di uno scanner
    ("ocr", &[L(&[(3., 8.), (3., 3.), (8., 3.)]), L(&[(16., 3.), (21., 3.), (21., 8.)]), L(&[(21., 16.), (21., 21.), (16., 21.)]), L(&[(8., 21.), (3., 21.), (3., 16.)]), L(&[(8., 9.), (16., 9.)]), L(&[(8., 13.), (16., 13.)]), L(&[(8., 17.), (13., 17.)])]),
    // goccia
    ("wat", &[L(&[(12., 3.), (17., 9.), (19., 14.), (17., 19.), (12., 21.), (7., 19.), (5., 14.), (7., 9.), (12., 3.)]), L(&[(9., 15.), (12., 18.)])]),
    // disco in vinile
    ("mus", &[C(12., 12., 9.), C(12., 12., 3.), L(&[(12., 6.), (15., 7.), (17., 9.)])]),
    // schermo col piede
    ("pcs", &[R(3., 4., 21., 16., 2.), L(&[(12., 16.), (12., 20.)]), L(&[(8., 20.), (16., 20.)])]),
    // freccia giu' e freccia su
    ("net", &[L(&[(8., 4.), (8., 19.)]), L(&[(4., 15.), (8., 19.), (12., 15.)]), L(&[(16., 20.), (16., 5.)]), L(&[(12., 9.), (16., 5.), (20., 9.)])]),
    // battito
    ("hrt", &[L(&[(2., 12.), (7., 12.), (10., 5.), (14., 19.), (17., 12.), (22., 12.)])]),
    // scopa
    ("brm", &[L(&[(20., 3.), (12., 11.)]), L(&[(9., 9.), (15., 15.), (10., 21.), (3., 14.), (9., 9.)]), L(&[(7., 17.), (10., 14.)])]),
    // accensione
    ("pwr", &[L(&[(12., 3.), (12., 11.)]), L(&[(7., 6.), (4., 10.), (4., 15.), (7., 19.), (12., 21.), (17., 19.), (20., 15.), (20., 10.), (17., 6.)])]),
    // lucchetto
    ("lck", &[R(5., 11., 19., 21., 2.), L(&[(8., 11.), (8., 7.), (10., 4.), (14., 4.), (16., 7.), (16., 11.)]), C(12., 16., 1.)]),
    // scatola
    ("box", &[L(&[(3., 8.), (12., 3.), (21., 8.), (21., 17.), (12., 22.), (3., 17.), (3., 8.)]), L(&[(3., 8.), (12., 13.), (21., 8.)]), L(&[(12., 13.), (12., 22.)])]),
    ("inf", &[C(12., 12., 9.), L(&[(12., 11.), (12., 16.)]), L(&[(12., 8.), (12., 8.2)])]),
    // globo: il bordo, l'equatore e due meridiani
    ("web", &[C(12., 12., 9.), L(&[(3., 12.), (21., 12.)]), L(&[(12., 3.), (8., 8.), (8., 16.), (12., 21.)]), L(&[(12., 3.), (16., 8.), (16., 16.), (12., 21.)])]),
    // due frecce in cerchio: sincronizza
    (
        "syn",
        &[
            L(&[(4., 11.), (5., 7.), (8., 4.), (12., 3.), (16., 4.), (19., 7.)]),
            L(&[(15., 7.), (19., 7.), (19., 3.)]),
            L(&[(20., 13.), (19., 17.), (16., 20.), (12., 21.), (8., 20.), (5., 17.)]),
            L(&[(9., 17.), (5., 17.), (5., 21.)]),
        ],
    ),
    // tre dischi impilati: le versioni del backup
    ("bak", &[R(4., 3., 20., 8., 2.), R(4., 10., 20., 15., 2.), R(4., 17., 20., 22., 2.), L(&[(7., 5.5), (8., 5.5)]), L(&[(7., 12.5), (8., 12.5)]), L(&[(7., 19.5), (8., 19.5)])]),
];

/// Le forme di un'icona; vuoto se il nome non c'e' (come `ICONE.get(nome, [])`).
pub fn forme(nome: &str) -> &'static [Forma] {
    ICONE.iter().find(|(n, _)| *n == nome).map(|(_, f)| *f).unwrap_or(&[])
}

/// Spessore della linea: 1,7 unita' della griglia (`larg = round(1.7 * u)` di Python).
pub fn spessore(lato: f32) -> f32 {
    (1.7 * lato / 24.0).max(1.0)
}

/// Disegna l'icona `nome` nel quadrato `rect` (si usa il lato minore, centrata).
pub fn disegna(painter: &Painter, rect: Rect, nome: &str, colore: Color32) {
    let lato = rect.width().min(rect.height());
    if lato <= 0.0 {
        return;
    }
    let u = lato / 24.0;
    let origine = rect.center() - egui::vec2(lato, lato) / 2.0;
    let punto = |x: f32, y: f32| -> Pos2 { pos2(origine.x + x * u, origine.y + y * u) };
    let larg = spessore(lato);
    let tratto = Stroke::new(larg, colore);
    for forma in forme(nome) {
        match *forma {
            Forma::Linea(punti) => {
                let pts: Vec<Pos2> = punti.iter().map(|&(x, y)| punto(x, y)).collect();
                painter.add(egui::Shape::line(pts.clone(), tratto));
                // estremi e giunture tonde («joint=curve» di Pillow)
                for p in &pts {
                    painter.circle_filled(*p, larg / 2.0, colore);
                }
            }
            Forma::Rettangolo(x0, y0, x1, y1, r) => {
                let rr = Rect::from_min_max(punto(x0, y0), punto(x1, y1));
                let raggio = CornerRadius::same((r * u).round().clamp(0.0, 255.0) as u8);
                painter.rect_stroke(rr, raggio, tratto, StrokeKind::Middle);
            }
            Forma::Cerchio(cx, cy, r) => {
                if r * u <= larg {
                    // un puntino (il «!» di «nom»): pieno, come esce da Pillow
                    painter.circle_filled(punto(cx, cy), (r * u).max(larg / 2.0), colore);
                } else {
                    painter.circle_stroke(punto(cx, cy), r * u, tratto);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "prove/icone.rs"]
mod prove;
