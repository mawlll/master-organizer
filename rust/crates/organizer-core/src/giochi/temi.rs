// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Lo stile del pannello sul telefono: il PC dice solo quale tema e quale gioco di Steam (per la copertina); colori e
//! disposizione stanno nella tabella del telefono (`Temi.kt`).

use super::{Gioco, Negozio, partita};

/// (tema, numero del gioco su Steam o vuoto). `obiettivi` = il gioco ha obiettivi di Steam; `client` = e' aperto il
/// client di League senza partita.
pub fn di(g: Option<&Gioco>, obiettivi: bool, client: bool) -> (String, String) {
    let Some(g) = g else { return (if client { "lol" } else { "" }.into(), String::new()) };
    let arte = if g.negozio == Negozio::Steam && !g.id.is_empty() && g.id.len() <= 10 && g.id.bytes().all(|b| b.is_ascii_digit()) {
        g.id.clone()
    } else {
        String::new()
    };
    let riot = |prodotto: &str| g.negozio == Negozio::Riot && g.id.starts_with(prodotto);
    let tema = match partita::chiave_di(g) {
        "altri" if riot("valorant") => "valorant",
        "altri" if riot("bacon") => "lor",
        "altri" if riot("lion") => "2xko",
        "altri" if obiettivi => "steam",
        "altri" => "altro",
        chiave => chiave,
    };
    (tema.into(), arte)
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn ogni_gioco_ha_il_suo_tema() {
        let g = |negozio, id: &str| Gioco { negozio, id: id.into(), ..Gioco::default() };
        let t = |x: &Gioco, obiettivi| di(Some(x), obiettivi, false);
        for (id, tema) in [("570", "dota2"), ("730", "cs2"), ("252950", "rocketleague"), ("1551360", "forza"), ("244210", "assetto")] {
            assert_eq!(t(&g(Negozio::Steam, id), true), (tema.to_string(), id.to_string()));
        }
        for (negozio, id, tema) in [
            (Negozio::Riot, "league_of_legends.live", "lol"),
            (Negozio::Riot, "valorant.live", "valorant"),
            (Negozio::Riot, "bacon.live", "lor"),
            (Negozio::Riot, "lion.live", "2xko"),
            (Negozio::Battlenet, "s2", "sc2"),
            (Negozio::Epic, "Sugar", "rocketleague"),
            (Negozio::Epic, "altro", "altro"),
        ] {
            assert_eq!(t(&g(negozio, id), false), (tema.to_string(), String::new()), "{id}");
        }
        assert_eq!(t(&g(Negozio::Steam, "440"), true).0, "steam");
        assert_eq!(t(&g(Negozio::Steam, "440"), false).0, "altro");
        assert_eq!(t(&g(Negozio::Steam, "../1"), false).1, "");
        assert_eq!(di(None, false, true).0, "lol");
        assert_eq!(di(None, false, false), (String::new(), String::new()));
    }
}
