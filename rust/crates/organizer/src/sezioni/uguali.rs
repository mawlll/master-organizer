// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Lo spostamento che prima guarda se a destinazione ci sono gia' file identici: se ce ne sono
//! chiede se sostituirli, affiancarli o annullare.

use std::path::PathBuf;

use organizer_core::sposta::{self, Esiti, Mossa, Uguali};
use organizer_core::{t, tf};

use crate::scheda::{Finestra, Scheda};

/// Sposta (o copia) il piano; `fine` riceve l'esito. Con «Annulla» non si sposta niente.
pub fn esegui<S: Scheda>(
    f: &mut Finestra,
    lavoro: &str,
    piano: Vec<Mossa>,
    copia: bool,
    vuote: Option<PathBuf>,
    fine: impl FnOnce(&mut S, Esiti, &mut Finestra) + 'static,
) {
    let nome = lavoro.to_string();
    f.in_fondo::<S, (Vec<Mossa>, Vec<usize>, bool)>(
        lavoro,
        true,
        move |ferma, _| {
            let uguali = sposta::identici(&piano, Some(ferma));
            Ok((piano, uguali, ferma.richiesto()))
        },
        move |_, (piano, uguali, fermato), f| {
            // confronto interrotto: non si sa quali siano identici, quindi non si sposta niente
            if fermato {
                f.stato(t("Fermato."));
                return;
            }
            if uguali.is_empty() {
                muovi(f, &nome, piano, uguali, Uguali::Affianca, copia, vuote, fine);
                return;
            }
            let testo = tf(
                "{0} file sono identici (byte per byte) a file già presenti a destinazione.\nSostituisci: la copia vecchia va nel Cestino. Affianca: restano tutti e due, il nuovo prende ' (2)'.",
                &[&uguali.len()],
            );
            f.scegli::<S>(&t("File identici"), testo, vec![t("Sostituisci"), t("Affianca")], move |_, i, f| {
                let scelta = if i == 0 { Uguali::Sostituisci } else { Uguali::Affianca };
                muovi(f, &nome, piano, uguali, scelta, copia, vuote, fine);
            });
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn muovi<S: Scheda>(
    f: &mut Finestra,
    lavoro: &str,
    piano: Vec<Mossa>,
    uguali: Vec<usize>,
    scelta: Uguali,
    copia: bool,
    vuote: Option<PathBuf>,
    fine: impl FnOnce(&mut S, Esiti, &mut Finestra) + 'static,
) {
    let (piano, sostituire) = sposta::con_uguali(piano, &uguali, scelta);
    f.in_fondo::<S, Esiti>(
        lavoro,
        true,
        move |ferma, av| {
            let g = av.come_fn();
            Ok(sposta::esegui_sostituendo(&piano, &sostituire, copia, vuote.as_deref(), Some(ferma), Some(&g)))
        },
        fine,
    );
}
