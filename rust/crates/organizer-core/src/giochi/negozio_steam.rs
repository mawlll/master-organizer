// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le immagini di Steam per il telefono: copertine dalla cache che Steam ha gia' sul PC (`appcache/librarycache`, solo
//! lettura) e icone degli obiettivi dal CDN ufficiale di Steam, tenute in `steam_obiettivi/` nella cartella dei dati.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{Icone, leggi_file, lol};
use crate::ambiente;
use crate::giochi::{registro, steam};
use crate::rete::{self, ErroreRete, Richiesta, Rimandi};

const CDN: &str = "https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps";
const COPERTINA: u64 = 4 * 1024 * 1024;
const ICONA: usize = 200 * 1024;

fn numero(s: &str) -> bool {
    !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit())
}

fn jpeg_o_png(d: &[u8]) -> bool {
    d.starts_with(b"\x89PNG\r\n\x1a\n") || d.starts_with(b"\xff\xd8\xff")
}

/// Il primo dei `nomi` nella cartella del gioco, in una sua sottocartella (le versioni nuove di Steam le mettono li'),
/// o col nome piatto di prima.
fn in_cache(cache: &Path, app: &str, nomi: &[&str]) -> Option<PathBuf> {
    let suo = cache.join(app);
    let sotto: Vec<PathBuf> =
        std::fs::read_dir(&suo).into_iter().flatten().flatten().take(64).map(|v| v.path()).filter(|p| p.is_dir()).collect();
    nomi.iter().find_map(|n| {
        std::iter::once(suo.join(n))
            .chain(sotto.iter().map(|c| c.join(n)))
            .chain(std::iter::once(cache.join(format!("{app}_{n}"))))
            .find(|p| p.is_file())
    })
}

/// `<numero>` = l'immagine larga, `<numero>_c` = la copertina verticale.
pub(super) fn copertine() -> Icone {
    let cache: Vec<PathBuf> =
        steam::cartelle(&*registro::registro()).0.iter().map(|r| r.join("appcache").join("librarycache")).collect();
    Box::new(move |id| {
        let (app, verticale) = id.strip_suffix("_c").map_or((id, false), |a| (a, true));
        if !numero(app) {
            return None;
        }
        let nomi: &[&str] = if verticale {
            &["library_600x900.jpg", "library_capsule.jpg"]
        } else {
            &["library_hero.jpg", "header.jpg", "library_header.jpg"]
        };
        let file = cache.iter().find_map(|c| in_cache(c, app, nomi))?;
        lol::rimpicciolita(leggi_file(&file, COPERTINA).filter(|d| jpeg_o_png(d))?)
    })
}

/// `<numero del gioco>_<impronta>`: l'icona di un obiettivo.
pub(super) fn obiettivi() -> Icone {
    let mut rete_giu = false;
    Box::new(move |id| {
        let (app, impronta) = id.split_once('_')?;
        if !numero(app) || impronta.len() != 40 || !impronta.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return None;
        }
        let cartella = ambiente::cartella_dati().join("steam_obiettivi");
        let f = cartella.join(format!("{id}.jpg"));
        if let Some(d) = leggi_file(&f, ICONA as u64).filter(|d| jpeg_o_png(d)) {
            return Some(d);
        }
        if rete_giu {
            return None;
        }
        let r = Richiesta::get(&format!("{CDN}/{app}/{impronta}.jpg")).tempo(Duration::from_secs(10)).tetto(ICONA).rimandi(Rimandi::Nessuno);
        let d = rete::scarica(&r);
        rete_giu = matches!(d, Err(ErroreRete::NonRaggiungibile | ErroreRete::SenzaRete));
        let d = lol::rimpicciolita(d.ok().filter(|d| jpeg_o_png(d))?)?;
        if std::fs::create_dir_all(&cartella).is_ok() {
            let _ = std::fs::write(&f, &d);
        }
        Some(d)
    })
}
