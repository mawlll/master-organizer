// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi di Steam: le librerie (`libraryfolders.vdf`), i giochi (`appmanifest_*.acf`), quando si e'
//! giocato e per quanto (`localconfig.vdf`). Solo lettura; i nomi e gli id degli account non si guardano.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use super::registro::{Ramo, Registro, testo};
use super::{Gioco, Negozio, Stato, Trovati, pulito, vdf};
use crate::ambiente::{self, Sistema};

/// Pezzi che Steam installa da solo (librerie comuni, Steam Linux Runtime, Proton): non sono giochi.
const NON_GIOCHI: [u32; 7] = [228_980, 221_410, 1_070_560, 1_391_110, 1_628_350, 1_161_040, 1_826_330];

// i bit di `StateFlags`
const DA_AGGIORNARE: u32 = 2;
const INSTALLATO: u32 = 4;
const IN_SCARICO: u32 = 256 | 1024 | 1_048_576 | 2_097_152 | 4_194_304;

/// Quando non sa la data Steam scrive 86400 (il 2 gennaio 1970): prima del 2001 non e' una data vera.
fn data_vera(t: i64) -> bool {
    t >= 1_000_000_000
}

type Tempi = HashMap<u32, (i64, u64)>;

/// Le cartelle di Steam che ci sono davvero, una volta sola (su Linux tre nomi portano alla stessa).
fn radici(reg: &dyn Registro) -> Vec<PathBuf> {
    let casa = ambiente::casa();
    let candidate: Vec<PathBuf> = match ambiente::sistema() {
        Sistema::Windows => {
            let scritte = [
                (Ramo::Utente, r"Software\Valve\Steam", "SteamPath"),
                (Ramo::Macchina, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
                (Ramo::Macchina, r"SOFTWARE\Valve\Steam", "InstallPath"),
            ];
            let di_solito = ambiente::variabile_piena("ProgramFiles(x86)").map(|p| Path::new(&p).join("Steam"));
            scritte.into_iter().filter_map(|(r, k, n)| testo(reg, r, k, n)).map(PathBuf::from).chain(di_solito).collect()
        }
        Sistema::Mac => vec![casa.join("Library/Application Support/Steam")],
        _ => [
            ".local/share/Steam",
            ".steam/steam",
            ".steam/root",
            ".steam/debian-installation",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            "snap/steam/common/.local/share/Steam",
        ]
        .iter()
        .map(|c| casa.join(c))
        .collect(),
    };
    let mut viste: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    for c in candidate {
        if c.is_absolute()
            && c.join("steamapps").is_dir()
            && let Ok(vera) = std::fs::canonicalize(&c)
            && !viste.contains(&vera)
        {
            viste.push(vera);
            out.push(pulito(&c));
        }
    }
    out
}

/// Le librerie scritte da Steam, la sua cartella compresa. Un elenco che non si capisce va fra i non letti.
fn librerie(radice: &Path, non_letti: &mut Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = vec![radice.to_path_buf()];
    for cartella in ["steamapps", "config"] {
        let file = radice.join(cartella).join("libraryfolders.vdf");
        if !file.is_file() {
            continue;
        }
        let v = vdf::leggi(&file);
        let Some(gruppo) = v.as_ref().and_then(|v| v.di("libraryfolders")) else {
            non_letti.push(file);
            continue;
        };
        for (k, x) in gruppo.voci() {
            // di oggi: "1" { "path" "D:\\SteamLibrary" ... }; di una volta: "1" "D:\\SteamLibrary"
            let percorso = Path::new(match x {
                vdf::Valore::Gruppo(_) => x.testo("path"),
                vdf::Valore::Testo(s) => s,
            });
            if k.bytes().all(|b| b.is_ascii_digit()) && percorso.is_absolute() {
                out.push(pulito(percorso));
            }
        }
    }
    out
}

/// Le cartelle di Steam e tutte le librerie, per chi cerca i file di un gioco solo.
pub(super) fn cartelle(reg: &dyn Registro) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let radici = radici(reg);
    let mut librerie_tutte: Vec<PathBuf> = Vec::new();
    for l in radici.iter().flat_map(|r| librerie(r, &mut Vec::new())) {
        if !librerie_tutte.contains(&l) {
            librerie_tutte.push(l);
        }
    }
    (radici, librerie_tutte)
}

/// (ultima volta, minuti) per gioco, da tutti gli account usati su questo computer.
fn giocati(radice: &Path) -> Tempi {
    let mut out = Tempi::new();
    for utente in std::fs::read_dir(radice.join("userdata")).into_iter().flatten().flatten() {
        let v = vdf::leggi(&utente.path().join("config").join("localconfig.vdf"));
        let app = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"].iter().try_fold(v.as_ref(), |qui, passo| Some(qui?.di(passo)));
        for (id, g) in app.flatten().into_iter().flat_map(vdf::Valore::voci) {
            let Ok(id) = id.parse::<u32>() else { continue };
            let voce = out.entry(id).or_default();
            voce.0 = voce.0.max(g.testo("LastPlayed").parse().unwrap_or(0));
            voce.1 = voce.1.saturating_add(g.testo("Playtime").parse().unwrap_or(0));
        }
    }
    out
}

/// Il nome di una cartella e basta: un file di un negozio non deve portare fuori dalla sua.
pub(super) fn nome_solo(s: &str) -> Option<&str> {
    let mut pezzi = Path::new(s).components();
    let solo = matches!((pezzi.next(), pezzi.next()), (Some(Component::Normal(_)), None));
    (solo && !s.contains(['/', '\\'])).then_some(s)
}

fn e_uno_strumento(id: u32, nome: &str, cartella: &Path) -> bool {
    let proton = |r: &str| r.starts_with(|c: char| c.is_ascii_digit()) || r == "Experimental" || r == "Hotfix";
    NON_GIOCHI.contains(&id)
        || nome.starts_with("Steam Linux Runtime")
        || nome.strip_prefix("Proton ").is_some_and(proton)
        || cartella.join("toolmanifest.vdf").is_file()
}

/// `None` = il manifesto non si capisce; `Some(None)` = non e' un gioco.
fn gioco(manifesto: &vdf::Valore, libreria: &Path, tempi: &Tempi) -> Option<Option<Gioco>> {
    let a = manifesto.di("AppState")?;
    let id: u32 = a.testo("appid").parse().ok()?;
    let cartella = nome_solo(a.testo("installdir"))?;
    let nome = if a.testo("name").trim().is_empty() { cartella } else { a.testo("name").trim() };
    let cartella = libreria.join("steamapps").join("common").join(cartella);
    if e_uno_strumento(id, nome, &cartella) {
        return Some(None);
    }
    let bit = a.testo("StateFlags").parse::<u32>().unwrap_or(0);
    let stato = if bit & INSTALLATO == 0 || bit & IN_SCARICO != 0 {
        Stato::InScarico
    } else if !cartella.is_dir() {
        Stato::Manca
    } else if bit & DA_AGGIORNARE != 0 {
        Stato::DaAggiornare
    } else {
        Stato::Pronto
    };
    // la data scritta nel manifesto cambia anche installando: vicino a un aggiornamento non dice niente
    let data = |k: &str| a.testo(k).parse::<i64>().unwrap_or(0);
    let scritta = Some(data("LastPlayed")).filter(|t| t.saturating_sub(data("LastUpdated")).saturating_abs() > 900);
    let tempo = tempi.get(&id);
    Some(Some(Gioco {
        nome: nome.to_string(),
        negozio: Negozio::Steam,
        id: id.to_string(),
        cartella,
        byte: a.testo("SizeOnDisk").parse().ok().filter(|n| *n > 0),
        ultima: tempo.map(|t| t.0).filter(|t| data_vera(*t)).or(scritta).filter(|t| data_vera(*t)),
        minuti: tempo.map(|t| t.1),
        stato,
        avvia: Some(format!("steam://rungameid/{id}")),
        verifica: Some(format!("steam://validate/{id}")),
        togli: Some(format!("steam://uninstall/{id}")),
        ..Gioco::default()
    }))
}

fn e_un_manifesto(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let numero = n.strip_prefix("appmanifest_").and_then(|n| n.strip_suffix(".acf"));
    numero.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn trova(reg: &dyn Registro, out: &mut Trovati) {
    let mut viste: Vec<PathBuf> = Vec::new();
    let radici = radici(reg);
    // Steam sta su un disco che adesso non c'e': non si sa nemmeno quali librerie aveva
    if radici.is_empty()
        && ambiente::sistema() == Sistema::Windows
        && let Some(r) = testo(reg, Ramo::Utente, r"Software\Valve\Steam", "SteamPath").map(|r| super::pulito(Path::new(&r)))
        && r.is_absolute()
        && !r.ancestors().last().is_some_and(Path::is_dir)
    {
        out.scollegate.push(r);
    }
    for radice in radici {
        let tempi = giocati(&radice);
        for libreria in librerie(&radice, &mut out.non_letti) {
            let app = libreria.join("steamapps");
            let Ok(vera) = std::fs::canonicalize(&app) else {
                if !out.scollegate.contains(&libreria) {
                    out.scollegate.push(libreria);
                }
                continue;
            };
            if viste.contains(&vera) {
                continue;
            }
            viste.push(vera);
            let Ok(voci) = std::fs::read_dir(&app) else {
                out.non_letti.push(app);
                continue;
            };
            let mut file: Vec<PathBuf> = voci.flatten().map(|v| v.path()).filter(|p| e_un_manifesto(p)).collect();
            file.sort();
            for f in file {
                match vdf::leggi(&f).and_then(|v| gioco(&v, &libreria, &tempi)) {
                    Some(g) => out.giochi.extend(g),
                    None => out.non_letti.push(f),
                }
            }
        }
    }
}
