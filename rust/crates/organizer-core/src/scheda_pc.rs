// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Scheda del PC: processore, memoria, scheda madre, scheda video, sistema e dischi, da copiare in
//! una richiesta di aiuto. Solo lettura, niente rete.
//!
//! Regola: niente che riconosca la persona o il computer. Fuori nome utente, nome del computer,
//! numeri di serie e indirizzi di rete: la scheda finisce spesso in un forum pubblico.

#[cfg(not(windows))]
use std::fs;
#[cfg(not(windows))]
use std::time::Duration;

use sysinfo::System;

use crate::analisi::misura;
use crate::lingua::{t, tf};
#[cfg(not(windows))]
use crate::processo;
use crate::{ambiente, spazio};

/// Un gruppo della scheda: titolo e voci (etichetta, valore), gia' nella lingua scelta.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gruppo {
    pub titolo: String,
    pub voci: Vec<(String, String)>,
}

impl Gruppo {
    fn nuovo(titolo: String) -> Self {
        Gruppo { titolo, voci: Vec::new() }
    }

    /// Aggiunge la voce se il valore non e' vuoto: una riga «sconosciuto» non aiuta nessuno.
    fn metti(&mut self, etichetta: String, valore: impl Into<String>) {
        let valore = pulito(&valore.into());
        if !valore.is_empty() {
            self.voci.push((etichetta, valore));
        }
    }
}

/// Le parole che i produttori lasciano nel BIOS quando non compilano il campo.
const VUOTE: [&str; 9] = [
    "to be filled by o.e.m.",
    "default string",
    "system product name",
    "system manufacturer",
    "not applicable",
    "none",
    "o.e.m.",
    "unknown",
    "system version",
];

/// Spazi ripetuti via, caratteri di controllo via, campi mai compilati = vuoto.
fn pulito(s: &str) -> String {
    let s = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if VUOTE.contains(&s.to_lowercase().as_str()) { String::new() } else { s }
}

/// «3 g 4 h 12 min» da secondi.
pub fn durata(secondi: u64) -> String {
    let (g, h, m) = (secondi / 86_400, secondi % 86_400 / 3600, secondi % 3600 / 60);
    if g > 0 { tf("{0} g {1} h {2} min", &[&g, &h, &m]) } else { tf("{0} h {1} min", &[&h, &m]) }
}

/// Legge tutta la scheda. Un dato che manca non c'e' e basta: mai un errore.
pub fn leggi() -> Vec<Gruppo> {
    if let Some(finta) = crate::innesto!("scheda_pc.leggi", Vec<Gruppo>) {
        return finta;
    }
    let mut tutti = vec![sistema()];
    if let Ok(mut s) = System::new() {
        s.refresh_memory();
        s.refresh_cpu_all();
        tutti.extend([processore(&s), memoria(&s)]);
    }
    tutti.extend([macchina(), video(), dischi()]);
    tutti
        .into_iter()
        .filter(|g| !g.voci.is_empty())
        .collect()
}

fn sistema() -> Gruppo {
    let mut g = Gruppo::nuovo(t("Sistema"));
    g.metti(t("sistema operativo"), System::long_os_version().unwrap_or_default());
    g.metti(t("versione del kernel"), System::kernel_version().unwrap_or_default());
    g.metti(t("architettura"), System::cpu_arch());
    if let Ok(s) = System::uptime() {
        g.metti(t("acceso da"), durata(s));
    }
    if ambiente::linux() {
        g.metti(t("ambiente grafico"), ambiente::variabile_piena("XDG_CURRENT_DESKTOP").unwrap_or_default());
        g.metti(t("sessione"), ambiente::variabile_piena("XDG_SESSION_TYPE").unwrap_or_default());
    }
    g.metti("Master Organizer".into(), crate::VERSIONE);
    g
}

fn processore(s: &System) -> Gruppo {
    let mut g = Gruppo::nuovo(t("Processore"));
    if let Some(c) = s.cpus().first() {
        g.metti(t("modello"), c.brand());
        if c.frequency() > 0 {
            g.metti(t("frequenza"), format!("{:.2} GHz", c.frequency() as f64 / 1000.0));
        }
    }
    let logici = s.cpus().len();
    match System::physical_core_count() {
        Ok(n) if n > 0 => g.metti(t("core"), tf("{0} core, {1} thread", &[&n, &logici])),
        _ if logici > 0 => g.metti(t("core"), logici.to_string()),
        _ => {}
    }
    g
}

fn memoria(s: &System) -> Gruppo {
    let mut g = Gruppo::nuovo(t("Memoria"));
    if s.total_memory() > 0 {
        g.metti("RAM".into(), misura(s.total_memory() as f64));
        g.metti(t("RAM libera"), misura(s.available_memory() as f64));
    }
    if s.total_swap() > 0 {
        g.metti(t("memoria di scambio"), misura(s.total_swap() as f64));
    }
    g
}

fn macchina() -> Gruppo {
    let mut g = Gruppo::nuovo(t("Computer"));
    let d = scheda_madre();
    g.metti(t("produttore"), d.produttore);
    g.metti(t("modello"), d.modello);
    g.metti(t("scheda madre"), d.scheda);
    g.metti("BIOS".into(), d.bios);
    g
}

#[derive(Default)]
struct Macchina {
    produttore: String,
    modello: String,
    scheda: String,
    bios: String,
}

/// Chi ha fatto il computer e chi la scheda madre.
#[cfg(feature = "dispositivi")]
pub(crate) fn chi_lo_ha_fatto() -> (String, String) {
    let d = scheda_madre();
    (format!("{} {}", d.produttore, d.modello), d.scheda)
}

#[cfg(windows)]
fn scheda_madre() -> Macchina {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS") else {
        return Macchina::default();
    };
    let v = |n: &str| pulito(&k.get_value::<String, _>(n).unwrap_or_default());
    Macchina {
        produttore: v("SystemManufacturer"),
        modello: v("SystemProductName"),
        scheda: format!("{} {}", v("BaseBoardManufacturer"), v("BaseBoardProduct")),
        bios: format!("{} {} {}", v("BIOSVendor"), v("BIOSVersion"), v("BIOSReleaseDate")),
    }
}

#[cfg(not(windows))]
fn scheda_madre() -> Macchina {
    if cfg!(target_os = "macos") {
        let modello = processo::esegui(&["/usr/sbin/sysctl", "-n", "hw.model"], Some(Duration::from_secs(5)));
        return Macchina {
            produttore: "Apple".into(),
            modello: modello.map(|u| u.out).unwrap_or_default(),
            ..Macchina::default()
        };
    }
    let v = |n: &str| pulito(&fs::read_to_string(format!("/sys/class/dmi/id/{n}")).unwrap_or_default());
    let mut d = Macchina {
        produttore: v("sys_vendor"),
        modello: v("product_name"),
        scheda: format!("{} {}", v("board_vendor"), v("board_name")),
        bios: format!("{} {} {}", v("bios_vendor"), v("bios_version"), v("bios_date")),
    };
    if d.modello.is_empty() {
        // schede ARM (Raspberry Pi e simili): niente DMI, il modello sta nel device tree
        d.modello = fs::read_to_string("/proc/device-tree/model").unwrap_or_default().replace('\0', "");
    }
    d
}

fn video() -> Gruppo {
    let mut g = Gruppo::nuovo(t("Scheda video"));
    for (nome, memoria) in schede_video() {
        let testo = if memoria > 0 { format!("{} ({})", pulito(&nome), misura(memoria as f64)) } else { nome };
        g.metti(t("modello"), testo);
    }
    g
}

/// (nome, memoria in byte; 0 = non si sa).
#[cfg(windows)]
fn schede_video() -> Vec<(String, u64)> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    const CLASSE: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(classe) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(CLASSE) else { return Vec::new() };
    let mut out: Vec<(String, u64)> = Vec::new();
    for nome in classe.enum_keys().flatten().filter(|n| n.len() == 4 && n.chars().all(|c| c.is_ascii_digit())) {
        let Ok(k) = classe.open_subkey(&nome) else { continue };
        let Ok(descrizione) = k.get_value::<String, _>("DriverDesc") else { continue };
        let memoria = k.get_value::<u64, _>("HardwareInformation.qwMemorySize").unwrap_or(0);
        if !out.iter().any(|(n, _)| *n == descrizione) {
            out.push((descrizione, memoria));
        }
    }
    out
}

#[cfg(not(windows))]
fn schede_video() -> Vec<(String, u64)> {
    let attesa = Some(Duration::from_secs(15));
    if cfg!(target_os = "macos") {
        let Ok(u) = processo::esegui(&["/usr/sbin/system_profiler", "SPDisplaysDataType", "-json"], attesa) else {
            return Vec::new();
        };
        return analizza_system_profiler(&u.out).into_iter().map(|n| (n, 0)).collect();
    }
    let Some(lspci) = processo::trova_o_sistema("lspci") else { return Vec::new() };
    let Ok(u) = processo::esegui(&[&lspci.display().to_string(), "-mm"], attesa) else { return Vec::new() };
    analizza_lspci(&u.out).into_iter().map(|n| (n, 0)).collect()
}

/// Le schede video di `lspci -mm`: campi fra virgolette (indirizzo "classe" "marca" "modello" ...).
#[cfg_attr(windows, allow(dead_code))]
fn analizza_lspci(testo: &str) -> Vec<String> {
    testo
        .lines()
        .filter_map(|r| {
            let c: Vec<&str> = r.split('"').collect();
            let classe = c.get(1)?.to_lowercase();
            if !(classe.contains("vga") || classe.contains("3d") || classe.contains("display")) {
                return None;
            }
            Some(format!("{} {}", c.get(3)?, c.get(5)?))
        })
        .collect()
}

#[cfg_attr(windows, allow(dead_code))]
fn analizza_system_profiler(testo: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(testo).unwrap_or_default();
    v.get("SPDisplaysDataType")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
        .filter_map(|x| x.get("sppci_model").and_then(|n| n.as_str()).map(str::to_string))
        .collect()
}

fn personale(p: &std::path::Path) -> bool {
    ["/media/", "/run/media/", "/Volumes/", "/home/", "/Users/"].iter().any(|c| p.starts_with(c) && p != std::path::Path::new(c))
}

fn dischi() -> Gruppo {
    let mut g = Gruppo::nuovo(t("Dischi"));
    let mut esterni = 0;
    for u in spazio::disco::unita() {
        // «/run/media/mario.rossi/CHIAVETTA»: il nome dell'utente e quello dato al disco restano fuori
        let nome = if personale(&u.percorso) {
            esterni += 1;
            tf("disco esterno {0}", &[&esterni])
        } else {
            u.percorso.display().to_string()
        };
        g.metti(
            nome,
            tf("{0} liberi di {1}", &[&misura(u.libero as f64), &misura(u.totale as f64)]),
        );
    }
    g
}

/// La scheda come testo, da incollare in un messaggio.
pub fn testo(gruppi: &[Gruppo]) -> String {
    let mut righe = Vec::new();
    for g in gruppi {
        if !righe.is_empty() {
            righe.push(String::new());
        }
        righe.push(format!("[{}]", g.titolo));
        righe.extend(g.voci.iter().map(|(e, v)| format!("{e}: {v}")));
    }
    righe.join("\n") + "\n"
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn legge_questo_computer_senza_dati_personali() {
        let _p = Prova::nuova();
        let g = leggi();
        let testo = testo(&g);
        assert!(g.iter().any(|x| x.titolo == t("Processore") && !x.voci.is_empty()), "{testo}");
        assert!(g.iter().any(|x| x.titolo == t("Memoria")), "{testo}");
        assert!(testo.contains(crate::VERSIONE));
        // niente nome del computer: la scheda si incolla nei forum
        if let Ok(nome) = System::host_name()
            && nome.len() > 4
        {
            assert!(!testo.to_lowercase().contains(&nome.to_lowercase()), "c'e' il nome del computer");
        }
    }

    #[test]
    fn i_dischi_esterni_non_dicono_chi_sei() {
        assert!(personale("/run/media/mario/CHIAVETTA".as_ref()) && personale("/Volumes/Foto di Anna".as_ref()));
        assert!(!personale("/".as_ref()) && !personale("/home".as_ref()) && !personale("D:\\".as_ref()));
    }

    #[test]
    fn i_campi_mai_compilati_del_bios_non_si_mostrano() {
        assert_eq!(pulito("To Be Filled By O.E.M."), "");
        assert_eq!(pulito("Default string"), "");
        assert_eq!(pulito("  B550M   PRO\u{0}\n"), "B550M PRO");
        let mut g = Gruppo::nuovo("x".into());
        g.metti("a".into(), "None");
        g.metti("b".into(), "si");
        assert_eq!(g.voci, vec![("b".to_string(), "si".to_string())]);
    }

    #[test]
    fn legge_lspci_e_system_profiler() {
        let l = "00:02.0 \"VGA compatible controller\" \"Intel Corporation\" \"HD Graphics 620\" -r02 \"Acer\" \"x\"\n\
                 00:1f.3 \"Audio device\" \"Intel Corporation\" \"Sunrise Point\" \"Acer\" \"y\"\n\
                 01:00.0 \"3D controller\" \"NVIDIA Corporation\" \"GM108M\" -ra2 \"\" \"\"\nrotta\n";
        assert_eq!(analizza_lspci(l), vec!["Intel Corporation HD Graphics 620", "NVIDIA Corporation GM108M"]);
        assert_eq!(
            analizza_system_profiler(r#"{"SPDisplaysDataType":[{"sppci_model":"Apple M2"},{"altro":1}]}"#),
            vec!["Apple M2"]
        );
        assert!(analizza_system_profiler("non json").is_empty());
    }

    #[test]
    fn durata_e_testo() {
        let _p = Prova::nuova();
        assert_eq!(durata(3 * 86_400 + 4 * 3600 + 12 * 60 + 5), tf("{0} g {1} h {2} min", &[&3, &4, &12]));
        assert_eq!(durata(59), tf("{0} h {1} min", &[&0, &0]));
        let g = vec![
            Gruppo { titolo: "A".into(), voci: vec![("x".into(), "1".into())] },
            Gruppo { titolo: "B".into(), voci: vec![("y".into(), "2".into())] },
        ];
        assert_eq!(testo(&g), "[A]\nx: 1\n\n[B]\ny: 2\n");
    }
}
