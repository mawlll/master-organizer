// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Monitor del computer: processore, memoria, scheda video, dischi e rete, letti dal sistema senza
//! permessi di amministratore e senza driver. Quello che non si puo' sapere cosi' (per esempio la
//! temperatura del processore su Windows) resta `None`: non si inventa.

pub(crate) mod gpu;

use std::time::{Duration, Instant};

use sysinfo::{Disks, System};

pub use gpu::Gpu;

use crate::rete_pc::{self, Contatore};

/// Un volume montato.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Volume {
    pub nome: String,
    pub totale: u64,
    pub libero: u64,
    /// byte al secondo
    pub lettura: u64,
    pub scrittura: u64,
}

/// La temperatura di un disco fisico.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Caldo {
    pub nome: String,
    /// dove si vede: le lettere («C: D:») su Windows, il nome del dispositivo su Linux; vuoto se non si sa
    pub dove: String,
    pub gradi: i64,
}

/// Una lettura di tutto.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lettura {
    pub cpu_nome: String,
    /// percento
    pub cpu: f32,
    pub nuclei: Vec<f32>,
    pub mhz: u64,
    pub cpu_gradi: Option<f32>,
    pub ram_usata: u64,
    pub ram_totale: u64,
    pub swap_usata: u64,
    pub swap_totale: u64,
    pub gpu: Vec<Gpu>,
    pub volumi: Vec<Volume>,
    pub dischi: Vec<Caldo>,
    /// byte al secondo
    pub giu: f64,
    pub su: f64,
    /// secondi dall'accensione
    pub acceso: u64,
}

/// Ogni quanto si richiedono le temperature dei dischi (svegliano il disco: di rado).
const OGNI_QUANTO_I_DISCHI: Duration = Duration::from_secs(60);

/// Chi legge: tiene quello che serve fra una lettura e l'altra (le velocita' sono differenze).
pub struct Sensori {
    sistema: Option<System>,
    volumi: Option<Disks>,
    contatore: Contatore,
    video: gpu::Schede,
    dischi: Vec<Caldo>,
    scaldati: Option<Instant>,
    prima: Option<Instant>,
}

impl Default for Sensori {
    fn default() -> Self {
        Self::new()
    }
}

impl Sensori {
    // fuori da Windows la lettura video e' vuota
    #[cfg_attr(not(windows), allow(clippy::default_constructed_unit_structs))]
    pub fn new() -> Self {
        Sensori {
            sistema: None,
            volumi: None,
            contatore: Contatore::default(),
            video: gpu::Schede::default(),
            dischi: Vec::new(),
            scaldati: None,
            prima: None,
        }
    }

    /// La prima lettura ha le velocita' a zero: servono due istanti.
    pub fn leggi(&mut self) -> Lettura {
        if let Some(finta) = crate::innesto!("sensori.lettura", Lettura) {
            return finta;
        }
        let ora = Instant::now();
        let secondi = self.prima.replace(ora).map(|p| ora.duration_since(p).as_secs_f64().max(0.2));
        let mut l = Lettura::default();

        if self.sistema.is_none() {
            self.sistema = System::new().ok();
        }
        if let Some(s) = self.sistema.as_mut() {
            s.refresh_cpu_usage();
            s.refresh_memory();
            l.cpu = s.global_cpu_usage();
            l.nuclei = s.cpus().iter().map(sysinfo::Cpu::usage).collect();
            l.cpu_nome = s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
            l.mhz = s.cpus().first().map_or(0, sysinfo::Cpu::frequency);
            l.ram_totale = s.total_memory();
            l.ram_usata = s.used_memory();
            l.swap_totale = s.total_swap();
            l.swap_usata = s.used_swap();
        }
        l.acceso = System::uptime().unwrap_or(0);

        match self.volumi.as_mut() {
            Some(v) => v.refresh(true),
            None => self.volumi = Disks::new_with_refreshed_list().ok(),
        }
        for d in self.volumi.iter().flat_map(|v| v.iter()) {
            let uso = d.usage();
            let al_secondo = |byte: u64| secondi.map_or(0, |s| (byte as f64 / s) as u64);
            let nome = d.mount_point().to_string_lossy().into_owned();
            // Linux monta la stessa partizione in piu' punti, e i pacchetti «snap» sono dischi finti
            if d.total_space() == 0 || nome.starts_with("/snap/") || nome.starts_with("/var/lib/docker") {
                continue;
            }
            l.volumi.push(Volume {
                nome,
                totale: d.total_space(),
                libero: d.available_space(),
                lettura: al_secondo(uso.read_bytes),
                scrittura: al_secondo(uso.written_bytes),
            });
        }
        l.volumi.sort_by(|a, b| a.nome.cmp(&b.nome));

        if self.scaldati.is_none_or(|x| ora.duration_since(x) >= OGNI_QUANTO_I_DISCHI) {
            self.dischi = temperature_dischi();
            self.scaldati = Some(ora);
        }
        l.dischi.clone_from(&self.dischi);

        self.contatore.campione(&rete_pc::schede(), ora);
        l.giu = self.contatore.adesso.giu;
        l.su = self.contatore.adesso.su;
        l.gpu = self.video.leggi();
        l.cpu_gradi = gradi_processore();
        l
    }
}

#[cfg(windows)]
fn temperature_dischi() -> Vec<Caldo> {
    let lettere = crate::smart::ioctl::lettere();
    let dove = |n: u32| lettere.iter().filter(|(_, disco)| *disco == n).map(|(l, _)| format!("{l}:")).collect::<Vec<_>>().join(" ");
    crate::smart::ioctl::dischi().into_iter().filter_map(|d| Some(Caldo { gradi: d.gradi?, dove: dove(d.numero), nome: d.nome })).collect()
}

/// Linux: i sensori `hwmon` di un certo tipo, con la prima temperatura di ognuno.
#[cfg(target_os = "linux")]
fn hwmon(nomi: &[&str]) -> Vec<(String, f32, String)> {
    let Ok(cartella) = std::fs::read_dir("/sys/class/hwmon") else { return Vec::new() };
    cartella
        .flatten()
        .filter_map(|d| {
            let testo = |f: &str| std::fs::read_to_string(d.path().join(f)).ok().map(|s| s.trim().to_string());
            let nome = testo("name").filter(|n| nomi.contains(&n.as_str()))?;
            let gradi = testo("temp1_input")?.parse::<f32>().ok()? / 1000.0;
            // il dispositivo del disco: sda (drivetemp) o nvme0
            let blocco = std::fs::read_dir(d.path().join("device/block")).ok().and_then(|mut v| v.next()?.ok()).map(|v| v.file_name());
            let dispositivo = blocco.or_else(|| std::fs::read_link(d.path().join("device")).ok()?.file_name().map(Into::into));
            let dove = dispositivo.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Some((testo("device/model").unwrap_or(nome), gradi, dove))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn temperature_dischi() -> Vec<Caldo> {
    hwmon(&["nvme", "drivetemp"]).into_iter().map(|(nome, g, dove)| Caldo { nome, dove, gradi: g as i64 }).collect()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn temperature_dischi() -> Vec<Caldo> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn gradi_processore() -> Option<f32> {
    hwmon(&["coretemp", "k10temp", "zenpower", "cpu_thermal"]).first().map(|x| x.1)
}

/// Senza un driver nel sistema la temperatura del processore non si legge.
#[cfg(not(target_os = "linux"))]
fn gradi_processore() -> Option<f32> {
    None
}

#[cfg(test)]
mod prove {
    use super::*;

    /// Sul computer vero: `cargo test -p organizer-core --lib sensori -- --ignored --nocapture`.
    #[test]
    #[ignore = "legge il computer vero"]
    fn lettura_vera() {
        let mut s = Sensori::new();
        s.leggi();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let l = s.leggi();
        println!("{l:#?}");
        assert!(l.ram_totale > 0 && !l.nuclei.is_empty() && !l.volumi.is_empty());
    }
}
