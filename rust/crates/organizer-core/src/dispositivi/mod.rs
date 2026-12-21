// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Driver e controller: i dispositivi del computer, il driver di ognuno (versione, data, firma),
//! che cosa non va, i controller di dischi e USB e la velocita' a cui lavorano PCIe e USB.
//!
//! Legge e basta, senza permessi e senza driver propri. I driver nuovi si cercano solo da fonti
//! ufficiali: la pagina del produttore, Windows Update, il catalogo di Microsoft. Mai raccolte di
//! terzi, mai BIOS o firmware.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::base::{Avanzamento, Ferma};
use crate::lingua::{t, tf};
use crate::{Errore, Esito, sicuro};

#[cfg(any(target_os = "linux", test))]
mod linux;
mod pagine;
#[cfg(windows)]
mod windows;

pub use pagine::{Pagina, pagina_catalogo, pagina_computer, pagina_produttore};

/// Chi garantisce il driver.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Firma {
    /// il nome di chi ha firmato
    Valida(String),
    NonValida,
    #[default]
    NonSiSa,
}

/// Il collegamento PCIe: generazione (1 = 2,5 GT/s ...) e numero di linee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pcie {
    pub ora: (u32, u32),
    pub massimo: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VelocitaUsb {
    Bassa,
    Piena,
    Alta,
    Super,
    SuperPiu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usb {
    pub ora: VelocitaUsb,
    /// il dispositivo sa andare piu' veloce di cosi' (porta, hub o cavo lento)
    pub puo_di_piu: bool,
}

/// I dispositivi che fanno da tramite verso dischi e porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    Nvme,
    Sata,
    Raid,
    Dischi,
    Usb,
}

impl Controller {
    /// Dalla classe PCI (base, sotto).
    pub fn da_classe(base: u32, sotto: u32) -> Option<Self> {
        Some(match (base, sotto) {
            (1, 8) => Controller::Nvme,
            (1, 6) => Controller::Sata,
            (1, 4) => Controller::Raid,
            (1, _) => Controller::Dischi,
            (0xC, 3) => Controller::Usb,
            _ => return None,
        })
    }

    pub fn parola(self) -> String {
        match self {
            Controller::Nvme => "NVMe".into(),
            Controller::Sata => "SATA".into(),
            Controller::Raid => "RAID".into(),
            Controller::Dischi => t("dischi"),
            Controller::Usb => "USB".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dispositivo {
    /// come lo chiama il sistema (unico)
    pub id: String,
    pub nome: String,
    pub classe: String,
    pub produttore: String,
    /// chi ha scritto il driver
    pub fornitore: String,
    pub versione: String,
    /// AAAA-MM-GG
    pub data: String,
    /// il file che descrive il driver (`oem12.inf`)
    pub inf: String,
    pub firma: Firma,
    /// il codice di errore di Gestione dispositivi; 0 = funziona
    pub problema: u32,
    /// `PCI\VEN_1002&DEV_73FF&...`, dal piu' preciso
    pub hardware: Vec<String>,
    pub controller: Option<Controller>,
    pub pcie: Option<Pcie>,
    pub usb: Option<Usb>,
}

/// «PCIe 3.0 x4».
fn pcie_a_parole((generazione, linee): (u32, u32)) -> String {
    format!("PCIe {generazione}.0 x{linee}")
}

impl Dispositivo {
    /// A che velocita' e' collegato; vuoto se non si sa.
    pub fn velocita(&self) -> String {
        if let Some(p) = self.pcie {
            let ora = pcie_a_parole(p.ora);
            return if p.ora == p.massimo { ora } else { tf("{0} (arriva a {1})", &[&ora, &pcie_a_parole(p.massimo)]) };
        }
        let Some(u) = self.usb else { return String::new() };
        let ora = match u.ora {
            VelocitaUsb::Bassa => "USB 1 (1,5 Mbit/s)",
            VelocitaUsb::Piena => "USB 1 (12 Mbit/s)",
            VelocitaUsb::Alta => "USB 2 (480 Mbit/s)",
            VelocitaUsb::Super => "USB 3 (5 Gbit/s)",
            VelocitaUsb::SuperPiu => "USB 3 (10 Gbit/s+)",
        };
        ora.to_string()
    }

    /// Che cosa non va, in parole semplici; `None` = tutto a posto.
    pub fn perche(&self) -> Option<String> {
        match self.problema {
            0 => {}
            1 | 18 | 28 => return Some(t("manca il driver")),
            10 => return Some(t("non parte")),
            14 => return Some(t("serve riavviare il computer")),
            22 => return Some(t("disattivato")),
            31 | 37 | 39 | 41 => return Some(t("il driver non si carica")),
            43 => return Some(t("fermato perché ha dato errori")),
            48 => return Some(t("driver bloccato da Windows")),
            52 => return Some(t("firma del driver non valida")),
            n => return Some(tf("errore {0} di Gestione dispositivi", &[&n])),
        }
        if self.firma == Firma::NonValida {
            return Some(t("firma del driver non valida"));
        }
        self.usb
            .is_some_and(|u| u.puo_di_piu)
            .then(|| t("va più piano di quanto può: prova un'altra porta o un altro cavo"))
    }
}

/// Un driver offerto da Windows Update e non installato; puo' essere per un pezzo ora staccato.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Nuovo {
    #[serde(default)]
    pub titolo: String,
    #[serde(default)]
    pub produttore: String,
    #[serde(default)]
    pub modello: String,
    /// AAAA-MM-GG
    #[serde(default)]
    pub data: String,
    #[serde(default)]
    pub hardware: String,
}

impl Nuovo {
    pub fn vale_per(&self, d: &Dispositivo) -> bool {
        !self.hardware.is_empty() && d.hardware.iter().any(|h| h.eq_ignore_ascii_case(&self.hardware))
    }
}

/// La risposta finta dei collaudi.
pub type NuoviFinti = std::sync::Arc<dyn Fn() -> Esito<String> + Send + Sync>;

/// Chiede a Windows Update i driver nuovi per questo computer. Cerca e basta: si installano da
/// Windows Update, che controlla firma e computer e tiene il driver di prima.
pub fn cerca_nuovi() -> Esito<Vec<Nuovo>> {
    let testo = if let Some(finto) = crate::innesto!("dispositivi.nuovi", NuoviFinti) { finto()? } else { chiedi_a_windows_update()? };
    let testo = testo.trim().trim_start_matches('\u{feff}');
    if testo.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(testo).map_err(|e| Errore::valore(format!("Windows Update: {e}")))
}

#[cfg(windows)]
fn chiedi_a_windows_update() -> Esito<String> {
    use crate::processo;
    const DOMANDA: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference='Stop'; \
        $s=(New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher(); \
        $r=@($s.Search(\"IsInstalled=0 and Type='Driver'\").Updates | ForEach-Object { @{titolo=[string]$_.Title; \
        produttore=[string]$_.DriverManufacturer; modello=[string]$_.DriverModel; hardware=[string]$_.DriverHardwareID; \
        data=$_.DriverVerDate.ToString('yyyy-MM-dd')} }); ConvertTo-Json -InputObject $r -Compress";
    let mut cmd = vec![processo::powershell().to_string_lossy().into_owned()];
    cmd.extend(["-NoProfile", "-NonInteractive", "-Command", DOMANDA].map(String::from));
    let opz = processo::Opzioni { attesa: Some(std::time::Duration::from_secs(300)), ..Default::default() };
    let u = processo::esegui_con(&cmd, &opz).map_err(Errore::Io)?;
    if !u.riuscito() {
        let riga = u.err.lines().map(str::trim).find(|r| !r.is_empty()).unwrap_or_default().chars().take(300).collect::<String>();
        return Err(Errore::esecuzione(tf("Windows Update non risponde: {0}", &[&riga])));
    }
    Ok(u.out)
}

#[cfg(not(windows))]
fn chiedi_a_windows_update() -> Esito<String> {
    Err(Errore::valore(t("Windows Update c'è solo su Windows")))
}

/// Apre la pagina di Windows con gli aggiornamenti facoltativi, dove stanno i driver.
pub fn apri_windows_update() -> std::io::Result<()> {
    if let Some(finto) = crate::innesto!("processo.apri", crate::processo::ApriFinto) {
        return finto(Path::new("ms-settings:windowsupdate-optionalupdates"));
    }
    #[cfg(windows)]
    {
        windows::apri_impostazioni()
    }
    #[cfg(not(windows))]
    {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// I dispositivi collegati: prima quelli con un problema, poi i controller, poi gli altri per nome.
pub fn elenco() -> Esito<Vec<Dispositivo>> {
    let mut v = if let Some(finti) = crate::innesto!("dispositivi.elenco", Vec<Dispositivo>) { finti } else { veri()? };
    v.sort_by_cached_key(|d| (d.perche().is_none(), d.controller.is_none(), d.classe.to_lowercase(), d.nome.to_lowercase(), d.id.clone()));
    Ok(v)
}

fn veri() -> Esito<Vec<Dispositivo>> {
    #[cfg(windows)]
    {
        windows::elenco()
    }
    #[cfg(target_os = "linux")]
    {
        Ok(linux::elenco(Path::new("/sys")))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(Errore::valore(t("su questo sistema i driver li gestisce il sistema stesso")))
    }
}

/// Com'e' andata la copia dei driver.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copia {
    pub dove: PathBuf,
    pub pacchetti: usize,
    pub byte: u64,
    pub errori: Vec<String>,
}

/// Copia in una cartella nuova dentro `dest` i pacchetti dei driver aggiunti a Windows (quelli che
/// una reinstallazione fa perdere). Legge l'archivio dei driver di Windows: non servono permessi.
pub fn copia_driver(dest: &Path, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Copia> {
    let pacchetti = match crate::innesto!("dispositivi.pacchetti", Vec<PathBuf>) {
        Some(finti) => finti,
        #[cfg(windows)]
        None => windows::pacchetti()?,
        #[cfg(not(windows))]
        None => return Err(Errore::valore(t("la copia dei driver c'è solo su Windows"))),
    };
    if pacchetti.is_empty() {
        return Err(Errore::valore(t("non c'è nessun driver da copiare: ci sono solo quelli di Windows")));
    }
    let serve: u64 = pacchetti.iter().map(|p| peso(p)).sum();
    if serve.saturating_add(100 << 20) > crate::archivi::spazio_libero(dest)? {
        return Err(Errore::valore(tf("non c'è abbastanza spazio in {0}", &[&dest.display()])));
    }
    let nome = format!("driver {}", chrono::Local::now().format("%Y-%m-%d"));
    let dove = sicuro::nome_libero(&dest.join(nome), None);
    fs::create_dir(&dove)?;
    let mut c = Copia { dove, ..Copia::default() };
    for (i, p) in pacchetti.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            return Err(Errore::Annullato);
        }
        let nome = crate::base::nome(p);
        match copia_cartella(p, &c.dove.join(&nome)) {
            Ok(byte) => {
                c.pacchetti += 1;
                c.byte += byte;
            }
            Err(e) => c.errori.push(format!("{nome}: {e}")),
        }
        if let Some(av) = avanzamento {
            av(i + 1, pacchetti.len());
        }
    }
    let come = t("Per rimettere i driver: apri il Terminale come amministratore in questa cartella e scrivi");
    fs::write(c.dove.join("LEGGIMI.txt"), format!("{come}\r\n\r\npnputil /add-driver *.inf /subdirs /install\r\n"))?;
    Ok(c)
}

/// Quanto occupa una cartella; cio' che non si legge non conta.
fn peso(cartella: &Path) -> u64 {
    let Ok(voci) = fs::read_dir(cartella) else { return 0 };
    voci.flatten()
        .map(|v| match v.metadata() {
            Ok(m) if m.is_dir() => peso(&v.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Copia file e sottocartelle; i collegamenti non si seguono.
fn copia_cartella(da: &Path, a: &Path) -> std::io::Result<u64> {
    let voci = fs::read_dir(da)?;
    fs::create_dir(a)?;
    let mut byte = 0;
    for v in voci {
        let v = v?;
        let (tipo, dove) = (v.file_type()?, a.join(v.file_name()));
        if tipo.is_dir() {
            byte += copia_cartella(&v.path(), &dove)?;
        } else if tipo.is_file() {
            byte += fs::copy(v.path(), dove)?;
        }
    }
    Ok(byte)
}

#[cfg(test)]
mod prove;
