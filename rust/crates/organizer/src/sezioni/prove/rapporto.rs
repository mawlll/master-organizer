// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Rapporto mensile», con la finestra vera e il sistema finto.

use organizer_core::prova::Prova;
use organizer_core::temporanei::Posto;

use super::*;
use crate::banco::{self, aspetta, premi};

#[test]
fn fa_il_rapporto_e_lo_salva() {
    let p = Prova::nuova();
    p.casa(&p.t.join("casa"));
    p.innesta("temporanei.posti", Vec::<Posto>::new());
    p.file("film/a.mkv", &"x".repeat(3000));
    let file = p.t.join("rapporto.txt");
    p.innesta("finestra.salva_file", Some(file.clone()));
    let mut h = banco::apri("Rapporto");
    premi(&mut h, &t("Salva in un file..."));
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Prima fai il rapporto."));
    banco::ok(&mut h);
    banco::sezione::<RapportoMensile>(&mut h).campi.metti_testo("cartella", &p.d.display().to_string());
    premi(&mut h, &t("Fai il rapporto"));
    aspetta(&mut h);
    assert_eq!(banco::sezione::<RapportoMensile>(&mut h).rapporto.as_ref().unwrap().adesso.totale, 3000);
    premi(&mut h, &t("Salva in un file..."));
    assert!(std::fs::read_to_string(file).unwrap().contains("film"));
}
