// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Linux: i driver stanno nel kernel e si aggiornano col sistema. Qui si dice quale driver usa ogni
//! pezzo e a che velocita' lavora, da `/sys` e dall'elenco dei nomi `pci.ids`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Controller, Dispositivo, Pcie, Usb, VelocitaUsb};

fn leggi(p: &Path) -> Option<String> {
    Some(fs::read_to_string(p).ok()?.trim().to_string()).filter(|s| !s.is_empty())
}

fn esa(p: &Path) -> Option<u32> {
    u32::from_str_radix(leggi(p)?.trim_start_matches("0x"), 16).ok()
}

/// «8.0 GT/s PCIe» = generazione 3.
fn generazione(s: &str) -> Option<u32> {
    Some(match s.split_whitespace().next()? {
        "2.5" => 1,
        "5.0" | "5" => 2,
        "8.0" | "8" => 3,
        "16.0" | "16" => 4,
        "32.0" | "32" => 5,
        "64.0" | "64" => 6,
        _ => return None,
    })
}

/// I nomi scritti in `pci.ids`: (produttore, Some(pezzo)) e (produttore, None).
pub(super) fn nomi(testo: &str) -> HashMap<(u32, Option<u32>), String> {
    let mut m = HashMap::new();
    let mut chi = None;
    for r in testo.lines() {
        // in fondo ci sono le classi («C 01»), che qui non servono
        if r.starts_with("C ") {
            break;
        }
        let Some((codice, nome)) = r.trim_start().split_once("  ") else { continue };
        let Ok(n) = u32::from_str_radix(codice, 16) else { continue };
        if !r.starts_with('\t') {
            chi = Some(n);
            m.insert((n, None), nome.to_string());
        } else if let Some(c) = chi.filter(|_| !r.starts_with("\t\t")) {
            m.insert((c, Some(n)), nome.to_string());
        }
    }
    m
}

fn dentro(p: &Path) -> Vec<PathBuf> {
    fs::read_dir(p).map(|v| v.flatten().map(|x| x.path()).collect()).unwrap_or_default()
}

fn driver(p: &Path) -> String {
    fs::canonicalize(p.join("driver")).map(|d| crate::base::nome(&d)).unwrap_or_default()
}

pub fn elenco(sys: &Path) -> Vec<Dispositivo> {
    let ids = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"].iter().find_map(|p| fs::read(p).ok()).unwrap_or_default();
    let nomi = nomi(&String::from_utf8_lossy(&ids));
    let mut v = Vec::new();
    for p in dentro(&sys.join("bus/pci/devices")) {
        let (Some(chi), Some(cosa)) = (esa(&p.join("vendor")), esa(&p.join("device"))) else { continue };
        let classe = esa(&p.join("class")).unwrap_or(0);
        let linea = |g: &str, l: &str| Some((generazione(&leggi(&p.join(g))?)?, leggi(&p.join(l))?.parse().ok().filter(|n| *n > 0)?));
        let pcie = linea("current_link_speed", "current_link_width").zip(linea("max_link_speed", "max_link_width"));
        let produttore = nomi.get(&(chi, None)).cloned().unwrap_or_default();
        let pezzo = nomi.get(&(chi, Some(cosa))).cloned().unwrap_or_else(|| format!("{chi:04x}:{cosa:04x}"));
        v.push(Dispositivo {
            id: crate::base::nome(&p),
            nome: format!("{produttore} {pezzo}").trim().to_string(),
            classe: "PCI".into(),
            produttore,
            fornitore: driver(&p),
            versione: leggi(&p.join("driver/module/version")).unwrap_or_default(),
            hardware: vec![format!("PCI\\VEN_{chi:04X}&DEV_{cosa:04X}")],
            controller: Controller::da_classe(classe >> 16, (classe >> 8) & 0xff),
            pcie: pcie.map(|(ora, massimo)| Pcie { ora, massimo }),
            ..Dispositivo::default()
        });
    }
    for p in dentro(&sys.join("bus/usb/devices")) {
        let (Some(chi), Some(cosa)) = (esa(&p.join("idVendor")), esa(&p.join("idProduct"))) else { continue };
        let ora = match leggi(&p.join("speed")).as_deref() {
            Some("1.5") => Some(VelocitaUsb::Bassa),
            Some("12") => Some(VelocitaUsb::Piena),
            Some("480") => Some(VelocitaUsb::Alta),
            Some("5000") => Some(VelocitaUsb::Super),
            Some("10000" | "20000" | "40000") => Some(VelocitaUsb::SuperPiu),
            _ => None,
        };
        v.push(Dispositivo {
            id: crate::base::nome(&p),
            nome: leggi(&p.join("product")).unwrap_or_else(|| format!("{chi:04x}:{cosa:04x}")),
            classe: "USB".into(),
            produttore: leggi(&p.join("manufacturer")).unwrap_or_default(),
            fornitore: driver(&p),
            hardware: vec![format!("USB\\VID_{chi:04X}&PID_{cosa:04X}")],
            usb: ora.map(|ora| Usb { ora, puo_di_piu: false }),
            ..Dispositivo::default()
        });
    }
    v
}
