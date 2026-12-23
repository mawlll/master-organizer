// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'avviso delle sezioni sui videogiochi: nei giochi online un anti-cheat puo' prendere male anche un
//! programma innocuo, e l'account si perde. Una riga che si vede sempre, e il testo intero da accettare
//! una volta sola, prima della prima azione.

use egui::{RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::{impostazioni, t};

use crate::scheda::{Finestra, Scheda};

const CHIAVE: &str = "avviso_giochi";
/// Cambia quando cambia il senso del testo intero: chi aveva accettato quello di prima lo rilegge.
const VERSIONE: &str = "1";
pub const TITOLO: &str = segna("Giochi online e anti-cheat");

const NEI_GIOCHI: &str = segna(
    "Giochi online: clic automatici, macro e file del gioco sostituiti possono costarti l'espulsione o il ban. Prima leggi le regole del gioco.",
);
const CON_LE_MACRO: &str =
    segna("Nei giochi online clic automatici e macro sono spesso vietati: rischi l'espulsione o il ban dell'account.");

const INTERO: &str = segna(
    "I giochi online hanno regole proprie e spesso un anti-cheat, che può controllare i programmi aperti e i file del gioco. Clic automatici, macro e file sostituiti possono portare all'espulsione o al ban dell'account, anche permanente.\n\nMisurare gli scatti, comprimere o spostare un gioco non ne cambia i contenuti, ma nessuno può garantire come reagirà un anti-cheat. Nel dubbio leggi le regole del gioco e chiudi Master Organizer prima di giocare online.\n\nIl rischio è tuo: Master Organizer è senza garanzie e non può annullare un ban.",
);

pub fn accettato() -> bool {
    impostazioni::generale_testo(CHIAVE) == VERSIONE
}

/// La riga sempre in vista, col pulsante per leggere il resto.
pub fn riga(ui: &mut Ui, f: &mut Finestra) {
    if riga_con(ui, f, NEI_GIOCHI) {
        f.attenzione(&t(TITOLO), t(INTERO));
    }
}

/// La stessa per le macro. Dove c'e' qualcosa che aspetta l'accettazione (F6 e F7), leggerlo la chiede.
pub fn riga_macro<S: Scheda>(ui: &mut Ui, s: &mut S, f: &mut Finestra) {
    if !riga_con(ui, f, CON_LE_MACRO) {
        return;
    }
    if accettato() {
        f.attenzione(&t(TITOLO), t(INTERO));
    } else {
        poi(s, f, |_, _| {});
    }
}

/// Vero = si vuole leggere tutto.
fn riga_con(ui: &mut Ui, f: &Finestra, testo: &str) -> bool {
    let p = f.palette();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(t(testo)).color(p.avviso()));
        ui.button(t("Leggi l'avviso")).clicked()
    })
    .inner
}

/// Fa `azione`, dopo che l'avviso intero e' stato accettato una volta su questo computer.
pub fn poi<S: Scheda>(s: &mut S, f: &mut Finestra, azione: impl FnOnce(&mut S, &mut Finestra) + 'static) {
    if accettato() {
        azione(s, f);
        return;
    }
    let domanda = format!("{}\n\n{}", t(INTERO), t("Hai letto e vuoi continuare? Non te lo chiedo più."));
    f.chiedi::<S>(&t(TITOLO), domanda, |s, f| {
        // non si riesce a ricordarlo: si va avanti lo stesso, e la prossima volta si richiede
        let _ = impostazioni::metti_generale(CHIAVE, VERSIONE.into());
        azione(s, f);
    });
}
