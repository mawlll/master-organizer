// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il negozio oggetti e le build preimpostate, da guardare sul telefono: **sola vista**. Niente acquisti, niente comandi
//! al gioco, niente memoria del gioco: per Dota 2 si leggono i suoi file installati ([`dota`]), per League of Legends il
//! catalogo ufficiale Data Dragon ([`lol`]). Riot non da' build consigliate, e i consigli Dota Plus non stanno in
//! nessun file: per quelli si mostra la base di Valve, detta per quello che e'.
//!
//! I file (guide del Workshop, VPK, risposte dalla rete) non sono fidati: tetti di dimensione, nomi controllati prima
//! di farne un percorso, testi ripuliti. L'id dell'account Steam (il nome di una cartella) non esce e non si scrive.

use std::io::Read;
use std::path::Path;

use crate::remoto::protocollo::{BuildCampione, BuildEroe, IconaNegozio, OggettoNegozio, PaginaNegozio};

#[path = "negozio_dota.rs"]
mod dota;
#[path = "negozio_lol.rs"]
mod lol;
#[path = "negozio_steam.rs"]
mod da_steam;
#[path = "negozio_lol_build.rs"]
mod lol_build;
#[cfg(test)]
#[path = "negozio_prove.rs"]
mod prove;

/// Da un `id` al PNG dell'icona.
type Icone = Box<dyn FnMut(&str) -> Option<Vec<u8>>>;

/// Oggetti per pagina.
const PAGINA: usize = 100;
/// Icone chieste in una volta, al massimo.
const ICONE: usize = 24;
/// Il base64 di tutte le icone di una risposta: il messaggio intero deve stare in un pezzo del canale.
const PESO_ICONE: usize = 58_000;

/// Il nome interno di un eroe o di un oggetto: entra nei percorsi, quindi solo lettere minuscole, cifre e «_».
pub(super) fn nome_interno(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Un testo che arriva da un file: niente comandi ne' caratteri invisibili o che girano la scrittura, e non troppo lungo.
fn pulito(t: &str, quanto: usize) -> String {
    let invisibile = |c: char| {
        matches!(c, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    let t: String = t.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !invisibile(*c)).collect();
    t.trim().chars().take(quanto).collect::<String>().trim_end().to_string()
}

/// Un file intero, se e' un file e non supera il tetto.
fn leggi_file(p: &Path, tetto: u64) -> Option<Vec<u8>> {
    let m = std::fs::metadata(p).ok().filter(|m| m.is_file() && m.len() <= tetto)?;
    let mut out = Vec::with_capacity(usize::try_from(m.len()).unwrap_or(0));
    std::fs::File::open(p).ok()?.take(tetto).read_to_end(&mut out).ok()?;
    Some(out)
}

pub(super) fn base64(dati: &[u8]) -> String {
    const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(dati.len().div_ceil(3) * 4);
    for tre in dati.chunks(3) {
        let n = tre.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= tre.len() {
                out.push(char::from(ALFABETO.get((n >> (18 - 6 * i)) as usize & 63).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn pagina(versione: String, categorie: Vec<crate::remoto::protocollo::CategoriaNegozio>, oggetti: &[OggettoNegozio], da: u32) -> PaginaNegozio {
    PaginaNegozio {
        stato: "dati".into(),
        versione,
        totale: u32::try_from(oggetti.len()).unwrap_or(u32::MAX),
        da,
        categorie: if da == 0 { categorie } else { Vec::new() },
        oggetti: oggetti.iter().skip(da as usize).take(PAGINA).cloned().collect(),
        avviso: String::new(),
    }
}

fn senza(stato: &str) -> PaginaNegozio {
    PaginaNegozio { stato: stato.into(), ..PaginaNegozio::default() }
}

/// Una pagina del negozio di `gioco` («dota2», «lol», o i campioni di League: «lol_campioni»), dal `da`-esimo oggetto.
pub fn catalogo(gioco: &str, lingua: &str, da: u32) -> PaginaNegozio {
    match gioco {
        "dota2" => dota::catalogo(lingua, da).unwrap_or_else(|| senza("manca")),
        "lol" => lol::catalogo(lingua, da).unwrap_or_else(|| senza("rete")),
        "lol_campioni" => lol::campioni(lingua, da).unwrap_or_else(|| senza("rete")),
        _ => senza("nessuno"),
    }
}

/// Le icone che stanno in una risposta, nell'ordine chiesto: si smette alla prima che non ci sta.
pub fn icone(gioco: &str, ids: &[String]) -> Vec<IconaNegozio> {
    let mut leggi: Icone = match gioco {
        "dota2" => dota::icone(),
        "lol" => lol::icone(),
        "lol_campioni" => lol::icone_campioni(),
        "lol_abilita" => lol::icone_abilita(),
        "lol_ritratti" => lol::ritratti(),
        "steam_arte" => da_steam::copertine(),
        "steam_obiettivi" => da_steam::obiettivi(),
        _ => Box::new(|_| None),
    };
    let mut out = Vec::new();
    let mut peso = 0;
    for id in ids.iter().take(ICONE).filter(|id| nome_interno(id)) {
        let mut png = leggi(id).map(|d| base64(&d)).unwrap_or_default();
        // una che da sola non sta in nessun messaggio non si richiede all'infinito
        if png.len() > PESO_ICONE {
            png.clear();
        }
        peso += png.len() + id.len() + 24;
        if peso > PESO_ICONE && !out.is_empty() {
            break;
        }
        out.push(IconaNegozio { id: id.clone(), png });
    }
    out
}

/// Numero del campione -> (nome, nome interno minuscolo).
pub(super) fn campioni_per_numero() -> std::collections::HashMap<u32, (String, String)> {
    lol::interni().into_iter().map(|(n, interno)| (n, (interno.clone(), interno.to_ascii_lowercase()))).collect()
}

/// Le build di un campione di League (`campione` = il suo numero).
pub fn build_campione(campione: &str, lingua: &str) -> BuildCampione {
    let vuota = |stato: &str| BuildCampione { stato: stato.into(), campione: campione.chars().take(8).collect(), serie: Vec::new() };
    let Some(n) = campione.parse::<u32>().ok().filter(|_| campione.len() <= 6) else { return vuota("manca") };
    let Some(cartella) = super::negozi::cartella_lol() else { return vuota("cartella") };
    let Some(nomi) = lol::nomi_oggetti(lingua) else { return vuota("rete") };
    let serie = lol_build::del_campione(&lol_build::leggi(&cartella, &lol::interni()), n, &nomi);
    let stato = if serie.is_empty() { "manca" } else { "dati" };
    BuildCampione { serie, ..vuota(stato) }
}

/// La build preimpostata dell'eroe (solo Dota 2).
pub fn build(eroe: &str, lingua: &str) -> BuildEroe {
    let manca = || BuildEroe { stato: "manca".into(), ..BuildEroe::default() };
    if !nome_interno(eroe) {
        return manca();
    }
    dota::build(eroe, lingua).unwrap_or_else(manca)
}
