// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le build dei campioni di League: i set di oggetti che stanno nella cartella d'installazione
//! (`Config/Champions/<nome>/Recommended/*.json` e `Config/ItemSets.json`). **Sola lettura**, solo i campi scritti qui
//! sotto: in `ItemSets.json` c'e' anche il numero dell'account, che non si legge. Niente client di Riot (LCU).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Deserialize;

use crate::remoto::protocollo::{FaseBuild, OggettoBuild, SerieBuild};

use super::{leggi_file, pulito};

/// Le mappe che interessano: la Landa e ARAM.
const MAPPE: [u32; 2] = [11, 12];
const FILE: u64 = 256 * 1024;
const TUTTI: u64 = 4 * 1024 * 1024;
/// File e set letti, al massimo.
const QUANTI: usize = 2000;
/// Set, fasi e oggetti di una risposta: deve stare in un pezzo del canale.
const SERIE: usize = 8;
const FASI: usize = 12;
const OGGETTI: usize = 300;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Set {
    title: String,
    associated_champions: Vec<i64>,
    associated_maps: Vec<i64>,
    blocks: Vec<Blocco>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Blocco {
    #[serde(rename = "type")]
    nome: String,
    items: Vec<Voce>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Voce {
    id: String,
}

#[derive(Deserialize)]
struct Insieme {
    #[serde(rename = "itemSets")]
    set: Vec<serde_json::Value>,
}

impl Set {
    /// Le mappe che ci interessano; un set senza mappe vale per tutte.
    fn mappe(&self) -> Vec<u32> {
        MAPPE.into_iter().filter(|m| self.associated_maps.is_empty() || self.associated_maps.contains(&i64::from(*m))).collect()
    }
}

/// Tutti i set che dicono di quale campione sono. `interni` serve per un file che non lo dice: vale la sua cartella.
pub(super) fn leggi(league: &Path, interni: &[(u32, String)]) -> Vec<Set> {
    let config = league.join("Config");
    let mut out = Vec::new();
    for cartella in std::fs::read_dir(config.join("Champions")).into_iter().flatten().flatten().take(QUANTI) {
        let nome = cartella.file_name().to_string_lossy().into_owned();
        let numero = interni.iter().find(|x| x.1.eq_ignore_ascii_case(&nome)).map(|x| i64::from(x.0));
        for f in std::fs::read_dir(cartella.path().join("Recommended")).into_iter().flatten().flatten().take(20) {
            if out.len() >= QUANTI {
                break;
            }
            let p = f.path();
            if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
                continue;
            }
            let Some(mut s) = leggi_file(&p, FILE).and_then(|b| serde_json::from_slice::<Set>(&b).ok()) else { continue };
            if s.associated_champions.is_empty() {
                s.associated_champions.extend(numero);
            }
            out.push(s);
        }
    }
    let insieme = leggi_file(&config.join("ItemSets.json"), TUTTI).and_then(|b| serde_json::from_slice::<Insieme>(&b).ok());
    // uno rotto non fa buttare gli altri
    out.extend(insieme.into_iter().flat_map(|i| i.set).take(QUANTI).filter_map(|v| serde_json::from_value::<Set>(v).ok()));
    out
}

/// Per ogni campione, le mappe per cui ha almeno un set con degli oggetti.
pub(super) fn mappe(set: &[Set]) -> HashMap<u32, BTreeSet<u32>> {
    let mut out: HashMap<u32, BTreeSet<u32>> = HashMap::new();
    for s in set.iter().filter(|s| s.blocks.iter().any(|b| !b.items.is_empty())) {
        for c in s.associated_champions.iter().filter_map(|c| u32::try_from(*c).ok()) {
            let m = s.mappe();
            if !m.is_empty() {
                out.entry(c).or_default().extend(m);
            }
        }
    }
    out
}

/// I set del campione, prima quelli della Landa; lo stesso set scritto in due posti vale una volta.
pub(super) fn del_campione(set: &[Set], campione: u32, nomi: &HashMap<u32, (String, u32)>) -> Vec<SerieBuild> {
    let mut viste: BTreeMap<(Vec<u32>, String, String), SerieBuild> = BTreeMap::new();
    for s in set.iter().filter(|s| s.associated_champions.contains(&i64::from(campione))) {
        let mappe = s.mappe();
        if mappe.is_empty() {
            continue;
        }
        let fasi: Vec<FaseBuild> = s
            .blocks
            .iter()
            .take(FASI)
            .map(|b| FaseBuild {
                nome: pulito(&b.nome, 60),
                oggetti: b
                    .items
                    .iter()
                    .take(24)
                    .filter_map(|v| {
                        let n = v.id.parse::<u32>().ok()?;
                        let (nome, costo) = nomi.get(&n)?;
                        Some(OggettoBuild { id: n.to_string(), nome: nome.clone(), costo: *costo, ricetta: false })
                    })
                    .collect(),
            })
            .filter(|f| !f.oggetti.is_empty())
            .collect();
        if fasi.is_empty() {
            continue;
        }
        let titolo = pulito(&s.title, 80);
        let uguale = format!("{fasi:?}");
        viste.entry((mappe.clone(), titolo.clone(), uguale)).or_insert(SerieBuild { titolo, mappe, fasi });
    }
    let mut restano = OGGETTI;
    viste
        .into_values()
        .take(SERIE)
        .filter(|s| {
            let quanti: usize = s.fasi.iter().map(|f| f.oggetti.len()).sum();
            let sta = quanti <= restano;
            if sta {
                restano -= quanti;
            }
            sta
        })
        .collect()
}
