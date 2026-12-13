// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Programmi all'avvio», con la finestra vera e il sistema finto.

use std::sync::{Arc, Mutex};

use organizer_core::avvio_programmi::CambiaFinto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn spegne_solo_gli_spuntati_accesi() {
    let p = Prova::nuova();
    let voce = |nome: &str, accesa, modificabile| Voce { nome: nome.into(), accesa, modificabile, ..Voce::default() };
    p.innesta("avvio_programmi.elenco", vec![voce("Uno", true, true), voce("Due", false, true), voce("Tre", true, false)]);
    let visti: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
    let v = visti.clone();
    p.innesta(
        "avvio_programmi.cambia",
        Arc::new(move |x: &Voce, si| {
            v.lock().unwrap().push((x.nome.clone(), si));
            Ok(())
        }) as CambiaFinto,
    );
    let mut h = banco::apri("AvvioProgrammi");
    aspetta(&mut h);
    // aprire la sezione non legge niente
    assert_eq!(banco::sezione::<AvvioProgrammi>(&mut h).tab.len(), 0);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<AvvioProgrammi>(&mut h);
    assert_eq!(s.tab.len(), 3);
    assert!(s.tab.righe.iter().all(|r| !r.attivo && r.bloccato == (r.ogg.nome == "Tre")));
    s.tab.tutti(true);
    premi(&mut h, &t("Spegni gli spuntati"));
    aspetta(&mut h);
    aspetta(&mut h);
    assert_eq!(*visti.lock().unwrap(), vec![("Uno".to_string(), false)]);
}
