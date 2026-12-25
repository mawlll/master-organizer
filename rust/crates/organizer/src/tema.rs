// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Tema chiaro e scuro della finestra, con la stessa palette del sito (master-organizer.multiutility.space):
//! accento menta come i neon del sito. Porta di `strumenti/tema.py`.
//!
//! Scelta del tema come in Python: l'impostazione salvata «tema» («chiaro»/«scuro» in
//! `settings.json`), altrimenti quello del sistema (registro su Windows, aspetto del Mac,
//! GNOME/GTK su Linux); nel dubbio chiaro.

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use organizer_core::{ambiente, processo};

/// I due temi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tema {
    Chiaro,
    Scuro,
}

impl Tema {
    /// Il nome salvato nelle impostazioni («chiaro», «scuro»).
    pub fn nome(self) -> &'static str {
        match self {
            Tema::Chiaro => "chiaro",
            Tema::Scuro => "scuro",
        }
    }

    /// Il tema da un nome salvato; `None` se non e' uno dei due (`t in PALETTE`).
    pub fn da_nome(nome: &str) -> Option<Tema> {
        match nome {
            "chiaro" => Some(Tema::Chiaro),
            "scuro" => Some(Tema::Scuro),
            _ => None,
        }
    }

    /// L'altro tema (pulsante «Tema chiaro» / «Tema scuro»).
    pub fn altro(self) -> Tema {
        match self {
            Tema::Chiaro => Tema::Scuro,
            Tema::Scuro => Tema::Chiaro,
        }
    }

    /// I colori: quelli dell'aspetto scelto, nella versione chiara o scura.
    pub fn palette(self) -> &'static Palette {
        match (aspetto(), self) {
            (Aspetto::Standard, Tema::Chiaro) => &CHIARO,
            (Aspetto::Standard, Tema::Scuro) => &SCURO,
            (Aspetto::Vetro, Tema::Chiaro) => &VETRO_CHIARO,
            (Aspetto::Vetro, Tema::Scuro) => &VETRO_SCURO,
            (Aspetto::Oceano, Tema::Chiaro) => &OCEANO_CHIARO,
            (Aspetto::Oceano, Tema::Scuro) => &OCEANO_SCURO,
            (Aspetto::Tramonto, Tema::Chiaro) => &TRAMONTO_CHIARO,
            (Aspetto::Tramonto, Tema::Scuro) => &TRAMONTO_SCURO,
            (Aspetto::Bosco, Tema::Chiaro) => &BOSCO_CHIARO,
            (Aspetto::Bosco, Tema::Scuro) => &BOSCO_SCURO,
            (Aspetto::Lavanda, Tema::Chiaro) => &LAVANDA_CHIARO,
            (Aspetto::Lavanda, Tema::Scuro) => &LAVANDA_SCURO,
            (Aspetto::Contrasto, Tema::Chiaro) => &CONTRASTO_CHIARO,
            (Aspetto::Contrasto, Tema::Scuro) => &CONTRASTO_SCURO,
        }
    }
}

/// L'aspetto (la grafica) della finestra, a parte chiaro/scuro: colori e, per il vetro, sfondo
/// sfumato con pannelli semitrasparenti. Si sceglie nelle Impostazioni.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aspetto {
    Standard,
    Vetro,
    Oceano,
    Tramonto,
    Bosco,
    Lavanda,
    /// bianco e nero pieni, accento forte: per chi vede poco
    Contrasto,
}

impl Aspetto {
    pub const TUTTI: [Aspetto; 7] = [
        Aspetto::Vetro,
        Aspetto::Standard,
        Aspetto::Oceano,
        Aspetto::Tramonto,
        Aspetto::Bosco,
        Aspetto::Lavanda,
        Aspetto::Contrasto,
    ];

    /// Il nome salvato in `settings.json`.
    pub fn nome(self) -> &'static str {
        match self {
            Aspetto::Standard => "standard",
            Aspetto::Vetro => "vetro",
            Aspetto::Oceano => "oceano",
            Aspetto::Tramonto => "tramonto",
            Aspetto::Bosco => "bosco",
            Aspetto::Lavanda => "lavanda",
            Aspetto::Contrasto => "contrasto",
        }
    }

    /// Il testo da mostrare (chiave del catalogo, si traduce con `t`).
    pub fn etichetta(self) -> &'static str {
        match self {
            Aspetto::Standard => "Classico",
            Aspetto::Vetro => "Vetro liquido",
            Aspetto::Oceano => "Oceano",
            Aspetto::Tramonto => "Tramonto",
            Aspetto::Bosco => "Bosco",
            Aspetto::Lavanda => "Lavanda",
            Aspetto::Contrasto => "Contrasto alto",
        }
    }

    pub fn da_nome(nome: &str) -> Option<Aspetto> {
        Aspetto::TUTTI.into_iter().find(|a| a.nome() == nome)
    }
}

// le etichette si traducono a video: segnate per chi controlla i cataloghi
const _ASPETTI: [&str; 7] = [
    organizer_core::lingua::segna("Contrasto alto"),
    organizer_core::lingua::segna("Classico"),
    organizer_core::lingua::segna("Vetro liquido"),
    organizer_core::lingua::segna("Oceano"),
    organizer_core::lingua::segna("Tramonto"),
    organizer_core::lingua::segna("Bosco"),
    organizer_core::lingua::segna("Lavanda"),
];

// 0 = il primo di `Aspetto::TUTTI`: il vetro, quello di chi non ha ancora scelto
static ASPETTO: AtomicU8 = AtomicU8::new(0);

/// L'aspetto in uso (uno solo per tutta la finestra).
pub fn aspetto() -> Aspetto {
    Aspetto::TUTTI.get(ASPETTO.load(Ordering::Relaxed) as usize).copied().unwrap_or(Aspetto::Standard)
}

pub fn metti_aspetto(a: Aspetto) {
    let i = Aspetto::TUTTI.iter().position(|x| *x == a).unwrap_or(1);
    ASPETTO.store(i as u8, Ordering::Relaxed);
}

/// Le dimensioni dell'interfaccia che si possono scegliere (zoom di egui).
pub const SCALE: [f32; 7] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75];

/// «125%».
pub fn testo_scala(z: f32) -> String {
    format!("{}%", (z * 100.0).round())
}

/// La dimensione salvata (`scala` in `settings.json`), una di [`SCALE`]; altrimenti 100%.
pub fn leggi_scala(cartella: &Path) -> f32 {
    leggi_valore(cartella, "scala")
        .parse::<f32>()
        .ok()
        .and_then(|z| SCALE.into_iter().find(|s| (s - z).abs() < 0.001))
        .unwrap_or(1.0)
}

/// Vero con l'aspetto «vetro»: sfondo sfumato e pannelli semitrasparenti.
pub fn vetro() -> bool {
    aspetto() == Aspetto::Vetro
}

/// L'aspetto salvato (`aspetto` in `settings.json`); se manca o non e' valido, il vetro.
pub fn leggi_aspetto(cartella: &Path) -> Aspetto {
    Aspetto::da_nome(&leggi_valore(cartella, "aspetto")).unwrap_or(Aspetto::Vetro)
}

/// I colori di un tema: stessi nomi e stessi valori di `PALETTE` in tema.py.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub fondo: Color32,
    pub carta: Color32,
    pub campo: Color32,
    pub testo: Color32,
    pub tenue: Color32,
    pub muto: Color32,
    pub linea: Color32,
    pub accento: Color32,
    pub accento_testo: Color32,
    pub accento_su: Color32,
    pub selezione: Color32,
    pub premuto: Color32,
    pub errore: Color32,
    pub ok: Color32,
    // contrasto: bordi dei campi, cursori delle barre, pulsanti, intestazioni
    pub bordo: Color32,
    pub barra: Color32,
    pub barra_su: Color32,
    pub pulsante: Color32,
    pub testata: Color32,
    pub fascia: Color32,
}

impl Palette {
    /// L'arancione degli avvisi: chiaro sui fondi scuri, scuro su quelli chiari (si legge in tutti i temi).
    pub fn avviso(&self) -> Color32 {
        let f = self.fondo;
        if u16::from(f.r()) + u16::from(f.g()) + u16::from(f.b()) < 384 {
            Color32::from_rgb(0xff, 0xa9, 0x40)
        } else {
            Color32::from_rgb(0xa8, 0x50, 0x00)
        }
    }

    /// Verde in tutti i temi: `ok` in qualcuno e' blu, arancione o viola.
    pub fn verde(&self) -> Color32 {
        let f = self.fondo;
        if u16::from(f.r()) + u16::from(f.g()) + u16::from(f.b()) < 384 {
            Color32::from_rgb(0x5a, 0xe0, 0x7a)
        } else {
            Color32::from_rgb(0x0b, 0x6e, 0x2d)
        }
    }

    /// I colori per nome, nell'ordine di tema.py (collaudi e sezioni che li scelgono per nome).
    pub fn voci(&self) -> [(&'static str, Color32); 20] {
        [
            ("fondo", self.fondo),
            ("carta", self.carta),
            ("campo", self.campo),
            ("testo", self.testo),
            ("tenue", self.tenue),
            ("muto", self.muto),
            ("linea", self.linea),
            ("accento", self.accento),
            ("accento_testo", self.accento_testo),
            ("accento_su", self.accento_su),
            ("selezione", self.selezione),
            ("premuto", self.premuto),
            ("errore", self.errore),
            ("ok", self.ok),
            ("bordo", self.bordo),
            ("barra", self.barra),
            ("barra_su", self.barra_su),
            ("pulsante", self.pulsante),
            ("testata", self.testata),
            ("fascia", self.fascia),
        ]
    }
}

/// Una cifra esadecimale (0 se non lo e': le costanti qui sotto sono tutte valide).
const fn cifra(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

/// «#rrggbb» in un colore (anche nelle costanti, cosi' i valori restano scritti come in tema.py).
pub const fn esa(testo: &str) -> Color32 {
    let b = testo.as_bytes();
    if b.len() != 7 {
        return Color32::MAGENTA;
    }
    Color32::from_rgb(cifra(b[1]) * 16 + cifra(b[2]), cifra(b[3]) * 16 + cifra(b[4]), cifra(b[5]) * 16 + cifra(b[6]))
}

pub const CHIARO: Palette = Palette {
    fondo: esa("#f4f6f7"),
    carta: esa("#ffffff"),
    campo: esa("#ffffff"),
    testo: esa("#1b2025"),
    tenue: esa("#59636c"),
    muto: esa("#646d75"),
    linea: esa("#c6ced5"),
    accento: esa("#0b7a5e"),
    accento_testo: esa("#ffffff"),
    accento_su: esa("#08664f"),
    selezione: esa("#cdeee3"),
    premuto: esa("#d2d9df"),
    errore: esa("#b42318"),
    ok: esa("#0f7a5e"),
    bordo: esa("#8f99a3"),
    barra: esa("#9aa4ad"),
    barra_su: esa("#6f7a85"),
    pulsante: esa("#e2e7eb"),
    testata: esa("#e8ecef"),
    fascia: esa("#eef2f4"),
};

pub const SCURO: Palette = Palette {
    fondo: esa("#0e1114"),
    carta: esa("#161a1f"),
    campo: esa("#1b2026"),
    testo: esa("#e6eaed"),
    tenue: esa("#a1aab2"),
    muto: esa("#8a939b"),
    linea: esa("#363e47"),
    accento: esa("#2ee6a6"),
    accento_testo: esa("#06140f"),
    accento_su: esa("#62f0c0"),
    selezione: esa("#1b4a3c"),
    premuto: esa("#2c333b"),
    errore: esa("#ff7b72"),
    ok: esa("#2ee6a6"),
    bordo: esa("#56606b"),
    barra: esa("#4f5964"),
    barra_su: esa("#717c88"),
    pulsante: esa("#232a31"),
    testata: esa("#1e2329"),
    fascia: esa("#20262d"),
};

/// «#rrggbb» con trasparenza (alfa 0-255), per i pannelli di vetro.
pub const fn esa_a(testo: &str, alfa: u8) -> Color32 {
    let c = esa(testo);
    let a = alfa as u16;
    Color32::from_rgba_premultiplied(
        (c.r() as u16 * a / 255) as u8,
        (c.g() as u16 * a / 255) as u8,
        (c.b() as u16 * a / 255) as u8,
        alfa,
    )
}

pub const VETRO_CHIARO: Palette = Palette {
    fondo: esa("#e6edf8"),
    carta: esa_a("#ffffff", 150),
    campo: esa_a("#ffffff", 190),
    testo: esa("#14202e"),
    tenue: esa("#4a5766"),
    muto: esa("#566272"),
    linea: esa_a("#ffffff", 210),
    accento: esa("#0a63e0"),
    accento_testo: esa("#ffffff"),
    accento_su: esa("#0850b8"),
    selezione: esa_a("#0a63e0", 52),
    premuto: esa_a("#ffffff", 235),
    errore: esa("#b42318"),
    ok: esa("#0f7a5e"),
    bordo: esa_a("#5a6b82", 110),
    barra: esa_a("#5a6b82", 110),
    barra_su: esa_a("#3d4d63", 170),
    pulsante: esa_a("#ffffff", 170),
    testata: esa_a("#ffffff", 120),
    fascia: esa_a("#ffffff", 95),
};

pub const VETRO_SCURO: Palette = Palette {
    fondo: esa("#0a1020"),
    carta: esa_a("#1c2440", 150),
    campo: esa_a("#262f50", 170),
    testo: esa("#e9eefc"),
    tenue: esa("#a9b4d0"),
    muto: esa("#939fbf"),
    linea: esa_a("#ffffff", 40),
    accento: esa("#7aa8ff"),
    accento_testo: esa("#06122b"),
    accento_su: esa("#a3c2ff"),
    selezione: esa_a("#7aa8ff", 70),
    premuto: esa_a("#ffffff", 40),
    errore: esa("#ff8a80"),
    ok: esa("#5ee6b0"),
    bordo: esa_a("#ffffff", 70),
    barra: esa_a("#ffffff", 60),
    barra_su: esa_a("#ffffff", 110),
    pulsante: esa_a("#ffffff", 26),
    testata: esa_a("#ffffff", 20),
    fascia: esa_a("#ffffff", 14),
};

pub const CONTRASTO_CHIARO: Palette = Palette {
    fondo: esa("#ffffff"),
    carta: esa("#ffffff"),
    campo: esa("#ffffff"),
    testo: esa("#000000"),
    tenue: esa("#1f1f1f"),
    muto: esa("#2b2b2b"),
    linea: esa("#000000"),
    accento: esa("#0030c0"),
    accento_testo: esa("#ffffff"),
    accento_su: esa("#00208a"),
    selezione: esa("#ffe600"),
    premuto: esa("#d0d0d0"),
    errore: esa("#a00000"),
    ok: esa("#005a00"),
    bordo: esa("#000000"),
    barra: esa("#000000"),
    barra_su: esa("#000000"),
    pulsante: esa("#e6e6e6"),
    testata: esa("#e6e6e6"),
    fascia: esa("#f0f0f0"),
};

pub const CONTRASTO_SCURO: Palette = Palette {
    fondo: esa("#000000"),
    carta: esa("#000000"),
    campo: esa("#000000"),
    testo: esa("#ffffff"),
    tenue: esa("#e6e6e6"),
    muto: esa("#d4d4d4"),
    linea: esa("#ffffff"),
    accento: esa("#ffe600"),
    accento_testo: esa("#000000"),
    accento_su: esa("#fff27a"),
    selezione: esa("#3a3a00"),
    premuto: esa("#333333"),
    errore: esa("#ff8080"),
    ok: esa("#7dff7d"),
    bordo: esa("#ffffff"),
    barra: esa("#ffffff"),
    barra_su: esa("#ffffff"),
    pulsante: esa("#1a1a1a"),
    testata: esa("#1a1a1a"),
    fascia: esa("#141414"),
};

pub const OCEANO_CHIARO: Palette = Palette {
    fondo: esa("#f1f6fa"),
    accento: esa("#0a6aa8"),
    accento_su: esa("#085489"),
    selezione: esa("#d3e8f6"),
    ok: esa("#0a6aa8"),
    ..CHIARO
};

pub const OCEANO_SCURO: Palette = Palette {
    fondo: esa("#0b1218"),
    carta: esa("#121a22"),
    campo: esa("#17212b"),
    accento: esa("#4cc2ff"),
    accento_testo: esa("#04141f"),
    accento_su: esa("#8ad8ff"),
    selezione: esa("#17405a"),
    ok: esa("#4cc2ff"),
    ..SCURO
};

pub const TRAMONTO_CHIARO: Palette = Palette {
    fondo: esa("#faf5f1"),
    accento: esa("#b8461a"),
    accento_su: esa("#983a15"),
    selezione: esa("#fbe0d2"),
    ok: esa("#b8461a"),
    ..CHIARO
};

pub const TRAMONTO_SCURO: Palette = Palette {
    fondo: esa("#14100e"),
    carta: esa("#1c1612"),
    campo: esa("#241c17"),
    accento: esa("#ff9a62"),
    accento_testo: esa("#1a0b04"),
    accento_su: esa("#ffb386"),
    selezione: esa("#5a2c16"),
    ok: esa("#ff9a62"),
    ..SCURO
};

pub const BOSCO_CHIARO: Palette = Palette {
    fondo: esa("#f4f6f1"),
    accento: esa("#3d7a1f"),
    accento_su: esa("#2f6317"),
    selezione: esa("#dcebd0"),
    ok: esa("#3d7a1f"),
    ..CHIARO
};

pub const BOSCO_SCURO: Palette = Palette {
    fondo: esa("#0f130d"),
    carta: esa("#161b13"),
    campo: esa("#1c2218"),
    accento: esa("#9ad968"),
    accento_testo: esa("#0b1705"),
    accento_su: esa("#b4e88a"),
    selezione: esa("#2f4a1b"),
    ok: esa("#9ad968"),
    ..SCURO
};

pub const LAVANDA_CHIARO: Palette = Palette {
    fondo: esa("#f6f4fa"),
    accento: esa("#6a4bc4"),
    accento_su: esa("#5638a6"),
    selezione: esa("#e4dcf8"),
    ok: esa("#6a4bc4"),
    ..CHIARO
};

pub const LAVANDA_SCURO: Palette = Palette {
    fondo: esa("#100e16"),
    carta: esa("#181521"),
    campo: esa("#1f1b2b"),
    accento: esa("#b69cff"),
    accento_testo: esa("#120a24"),
    accento_su: esa("#cdbaff"),
    selezione: esa("#3b2c6b"),
    ok: esa("#b69cff"),
    ..SCURO
};

// --- tema del sistema -------------------------------------------------------------------------

/// Tema del sistema: registro su Windows, aspetto del Mac, GNOME/GTK su Linux. Nel dubbio chiaro.
pub fn tema_di_sistema() -> Tema {
    if ambiente::mac() {
        return tema_mac();
    }
    if !ambiente::windows() {
        return tema_linux();
    }
    match apps_use_light_theme() {
        Some(0) => Tema::Scuro,
        _ => Tema::Chiaro,
    }
}

/// `AppsUseLightTheme` di `HKCU\...\Themes\Personalize`; `None` se non si legge.
/// Nei collaudi: `p.innesta("tema.registro", Some(0u32))`, mai il registro vero.
fn apps_use_light_theme() -> Option<u32> {
    if let Some(finto) = organizer_core::innesto!("tema.registro", Option<u32>) {
        return finto;
    }
    if cfg!(test) {
        return None;
    }
    registro_vero()
}

#[cfg(windows)]
fn registro_vero() -> Option<u32> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let chiave = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()?;
    chiave.get_value::<u32, _>("AppsUseLightTheme").ok()
}

#[cfg(not(windows))]
fn registro_vero() -> Option<u32> {
    None
}

/// AppleInterfaceStyle vale «Dark» solo con l'aspetto scuro; col chiaro la chiave non c'e'.
fn tema_mac() -> Tema {
    match processo::esegui(&["defaults", "read", "-g", "AppleInterfaceStyle"], Some(Duration::from_secs(5))) {
        Ok(u) if u.codice == Some(0) && u.out.trim().to_lowercase() == "dark" => Tema::Scuro,
        _ => Tema::Chiaro,
    }
}

fn tema_linux() -> Tema {
    if ambiente::variabile("GTK_THEME").unwrap_or_default().to_lowercase().contains("dark") {
        return Tema::Scuro;
    }
    for chiave in ["color-scheme", "gtk-theme"] {
        match processo::esegui(
            &["gsettings", "get", "org.gnome.desktop.interface", chiave],
            Some(Duration::from_secs(3)),
        ) {
            Ok(u) if u.out.to_lowercase().contains("dark") => return Tema::Scuro,
            Ok(_) => {}
            Err(_) => break, // gsettings che non c'e' o non risponde: inutile chiedere la seconda chiave
        }
    }
    Tema::Chiaro
}

// --- settings.json --------------------------------------------------------------------------

/// Il testo di `settings.json` (punto d'innesto dei collaudi: «file occupato»).
fn leggi_testo(f: &Path) -> std::io::Result<String> {
    if let Some(finto) = organizer_core::innesto!("tema.leggi_testo", std::io::ErrorKind) {
        return Err(std::io::Error::from(finto));
    }
    std::fs::read_to_string(f)
}

fn leggi_impostazioni(cartella: &Path) -> Option<serde_json::Value> {
    let testo = leggi_testo(&cartella.join("settings.json")).ok()?;
    serde_json::from_str(&testo).ok()
}

/// Il tema scelto: quello salvato se e' valido, altrimenti quello del sistema.
pub fn leggi_scelta(cartella: &Path) -> Tema {
    leggi_impostazioni(cartella)
        .as_ref()
        .and_then(|d| d.get("tema"))
        .and_then(|t| t.as_str())
        .and_then(Tema::da_nome)
        .unwrap_or_else(tema_di_sistema)
}

/// Un valore delle impostazioni come testo ("" se manca, e' vuoto o il file non si legge),
/// come `str(... .get(chiave) or "")` di Python.
pub fn leggi_valore(cartella: &Path, chiave: &str) -> String {
    let Some(d) = leggi_impostazioni(cartella) else {
        return String::new();
    };
    match d.get(chiave) {
        None | Some(serde_json::Value::Null) | Some(serde_json::Value::Bool(false)) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(true)) => "True".to_string(),
        Some(serde_json::Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
        Some(serde_json::Value::Array(a)) if a.is_empty() => String::new(),
        Some(serde_json::Value::Object(o)) if o.is_empty() => String::new(),
        Some(altro) => altro.to_string(),
    }
}

pub fn salva_scelta(cartella: &Path, tema: Tema) -> std::io::Result<()> {
    salva_valore(cartella, "tema", tema.nome())
}

/// Scrive una chiave in `settings.json` senza perdere le altre (chiave TMDB e altro).
/// File rotto: se ne tiene una copia (`settings.broken`) e si riparte; file che non si legge
/// per altri motivi (occupato): errore, mai sovrascrivere. Scrittura atomica (file temporaneo +
/// sostituzione, come `os.replace`): un file nostro, mai uno di chi usa il programma.
pub fn salva_valore(cartella: &Path, chiave: &str, valore: &str) -> std::io::Result<()> {
    let f = cartella.join("settings.json");
    let mut dati = match leggi_testo(&f) {
        Ok(testo) => match serde_json::from_str::<serde_json::Value>(&testo) {
            Ok(serde_json::Value::Object(d)) => d,
            Ok(_) => serde_json::Map::new(),
            Err(_) => {
                std::fs::rename(&f, f.with_extension("broken"))?;
                serde_json::Map::new()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            // non e' UTF-8: per Python e' un ValueError, quindi un file rotto
            std::fs::rename(&f, f.with_extension("broken"))?;
            serde_json::Map::new()
        }
        Err(e) => return Err(e),
    };
    dati.insert(chiave.to_string(), serde_json::Value::String(valore.to_string()));
    let testo = serde_json::to_string(&serde_json::Value::Object(dati)).map_err(std::io::Error::other)?;
    let tmp = cartella.join(format!("impostazioni.{}.tmp", std::process::id()));
    std::fs::write(&tmp, testo)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // c'e' la chiave TMDB dell'utente
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &f)
}

// --- aspetto della finestra ---------------------------------------------------------------------

/// Dimensione del testo normale in punti: Segoe UI 10 su Windows (13,3 px a 96 dpi), 13 sul Mac
/// («sul Mac 10 punti sono minuscoli»), 10 punti anche su Linux.
pub fn dimensione_testo() -> f32 {
    if ambiente::mac() { 13.0 } else { 13.5 }
}

/// Il titolo della sezione («Titolo.TLabel»: 15 punti in grassetto).
pub fn carattere_titolo() -> FontId {
    FontId::new(20.0, crate::caratteri::forte())
}

/// Applica il tema a egui (il `ttk.Style` di Python): colori, bordi, fuoco visibile.
pub fn applica(ctx: &egui::Context, tema: Tema) {
    let p = tema.palette();
    let egui_tema = match tema {
        Tema::Chiaro => egui::Theme::Light,
        Tema::Scuro => egui::Theme::Dark,
    };
    ctx.set_theme(egui_tema);
    ctx.style_mut_of(egui_tema, |s| stile(s, p, tema == Tema::Scuro));
}

/// `c` (anche semitrasparente) disteso su `base`: il colore pieno che si vede.
pub fn sopra(c: Color32, base: Color32) -> Color32 {
    let a = c.a() as u16;
    // c e' premoltiplicato: x e' gia' moltiplicato per a
    let mix_pre = |x: u8, y: u8| (x as u16 + y as u16 * (255 - a) / 255).min(255) as u8;
    Color32::from_rgb(mix_pre(c.r(), base.r()), mix_pre(c.g(), base.g()), mix_pre(c.b(), base.b()))
}

/// Lo stile di egui con i colori della palette.
pub fn stile(s: &mut egui::Style, p: &Palette, scuro: bool) {
    let corpo = dimensione_testo();
    s.text_styles = [
        (TextStyle::Small, FontId::new(corpo - 1.5, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(corpo, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(corpo, FontFamily::Proportional)),
        (TextStyle::Heading, carattere_titolo()),
        (TextStyle::Monospace, FontId::new(corpo - 0.5, FontFamily::Monospace)),
    ]
    .into();
    s.spacing.button_padding = egui::vec2(12.0, 4.0);
    s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    s.spacing.interact_size.y = corpo + 12.0;

    let v = &mut s.visuals;
    v.dark_mode = scuro;
    v.override_text_color = None;
    v.weak_text_color = Some(p.tenue);
    v.hyperlink_color = p.accento;
    v.faint_bg_color = p.fascia;
    v.extreme_bg_color = p.campo;
    v.text_edit_bg_color = Some(p.campo);
    v.error_fg_color = p.errore;
    v.warn_fg_color = p.errore;
    v.panel_fill = p.fondo;
    v.window_fill = if vetro() { sopra(p.carta, p.fondo) } else { p.carta };
    v.window_stroke = Stroke::new(1.0, p.linea);
    v.window_corner_radius = CornerRadius::same(if vetro() { 16 } else { 10 });
    v.menu_corner_radius = CornerRadius::same(8);
    v.selection.bg_fill = p.selezione;
    v.selection.stroke = Stroke::new(1.5, p.accento); // campo col fuoco: bordo accento
    v.text_cursor.stroke = Stroke::new(1.5, p.testo);

    let raggio = CornerRadius::same(if vetro() { 10 } else { 6 });
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.fondo;
    w.noninteractive.weak_bg_fill = p.fondo;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.linea);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.testo);
    w.noninteractive.corner_radius = raggio;

    w.inactive.bg_fill = p.campo;
    w.inactive.weak_bg_fill = p.pulsante;
    w.inactive.bg_stroke = Stroke::new(1.0, p.bordo);
    w.inactive.fg_stroke = Stroke::new(1.0, p.testo);
    w.inactive.corner_radius = raggio;

    w.hovered.bg_fill = p.premuto;
    w.hovered.weak_bg_fill = p.premuto;
    w.hovered.bg_stroke = Stroke::new(1.0, p.tenue);
    w.hovered.fg_stroke = Stroke::new(1.0, p.testo);
    w.hovered.corner_radius = raggio;
    w.hovered.expansion = 0.0;

    // egui usa «active» anche per il widget che ha il fuoco: bordo accento, il fuoco si vede
    w.active.bg_fill = p.premuto;
    w.active.weak_bg_fill = p.premuto;
    w.active.bg_stroke = Stroke::new(1.5, p.accento);
    w.active.fg_stroke = Stroke::new(1.0, p.testo);
    w.active.corner_radius = raggio;
    w.active.expansion = 0.0;

    w.open.bg_fill = if vetro() { sopra(p.carta, p.fondo) } else { p.carta };
    w.open.weak_bg_fill = p.premuto;
    w.open.bg_stroke = Stroke::new(1.0, p.accento);
    w.open.fg_stroke = Stroke::new(1.0, p.testo);
    w.open.corner_radius = raggio;
}

/// Barra del titolo di Windows 10/11 scura o chiara: winit lo fa con
/// DWMWA_USE_IMMERSIVE_DARK_MODE. Su Linux la barra la disegna il gestore delle finestre e
/// Python non la tocca nemmeno sul Mac: niente da fare.
pub fn barra_titolo(ctx: &egui::Context, tema: Tema) {
    if !ambiente::windows() {
        return;
    }
    let sistema = match tema {
        Tema::Chiaro => egui::SystemTheme::Light,
        Tema::Scuro => egui::SystemTheme::Dark,
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sistema));
}

#[cfg(test)]
#[path = "prove/tema.rs"]
mod prove;

/// Lo sfondo dell'aspetto «vetro»: un fondo sfumato con tre macchie di colore morbide, che i
/// pannelli semitrasparenti lasciano intravedere.
pub fn disegna_sfondo_vetro(painter: &egui::Painter, area: egui::Rect, scuro: bool) {
    use egui::{Mesh, Shape, pos2};
    // (x, y, raggio rispetto al lato lungo, colore): posizioni in frazione dell'area
    type Macchia = (f32, f32, f32, Color32);
    let (alto, basso, macchie): (Color32, Color32, [Macchia; 3]) = if scuro {
        (
            esa("#0b1124"),
            esa("#06091a"),
            [
                (0.12, 0.10, 0.60, esa_a("#2f5cff", 120)),
                (0.92, 0.35, 0.55, esa_a("#9b3dff", 95)),
                (0.45, 1.00, 0.65, esa_a("#00b3b3", 85)),
            ],
        )
    } else {
        (
            esa("#eef3fb"),
            esa("#dfe8f6"),
            [
                (0.10, 0.08, 0.60, esa_a("#7fb2ff", 150)),
                (0.95, 0.30, 0.55, esa_a("#ffb3e1", 140)),
                (0.50, 1.00, 0.65, esa_a("#a6f0d2", 150)),
            ],
        )
    };
    // fondo: sfumatura verticale
    let mut m = Mesh::default();
    m.colored_vertex(area.left_top(), alto);
    m.colored_vertex(area.right_top(), alto);
    m.colored_vertex(area.right_bottom(), basso);
    m.colored_vertex(area.left_bottom(), basso);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(m));
    // macchie: centro colorato, bordo trasparente
    let lato = area.width().max(area.height());
    for (x, y, raggio, colore) in macchie {
        let centro = pos2(area.left() + area.width() * x, area.top() + area.height() * y);
        let r = lato * raggio;
        let mut m = Mesh::default();
        m.colored_vertex(centro, colore);
        const PUNTI: u32 = 40;
        for i in 0..PUNTI {
            let ang = i as f32 / PUNTI as f32 * std::f32::consts::TAU;
            m.colored_vertex(pos2(centro.x + r * ang.cos(), centro.y + r * ang.sin()), Color32::TRANSPARENT);
        }
        for i in 0..PUNTI {
            m.add_triangle(0, 1 + i, 1 + (i + 1) % PUNTI);
        }
        painter.with_clip_rect(area).add(Shape::mesh(m));
    }
}
