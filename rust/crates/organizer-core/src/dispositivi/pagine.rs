// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le pagine ufficiali da cui prendere i driver: solo siti dei produttori e catalogo di Microsoft.

use super::Dispositivo;

/// Una pagina ufficiale da cui prendere i driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pagina {
    pub di: String,
    pub url: String,
}

/// Nome, parole che lo fanno riconoscere, codici PCI o USB, pagina ufficiale dei driver.
pub(super) struct Marca {
    nome: &'static str,
    parole: &'static [&'static str],
    codici: &'static [&'static str],
    pub(super) url: &'static str,
}

const fn m(nome: &'static str, parole: &'static [&'static str], codici: &'static [&'static str], url: &'static str) -> Marca {
    Marca { nome, parole, codici, url }
}

impl Marca {
    fn pagina(&self) -> Pagina {
        Pagina { di: self.nome.to_string(), url: self.url.to_string() }
    }
}

/// Produttori che danno da soli i driver dei loro pezzi.
pub(super) const MARCHE: &[Marca] = &[
    m("TP-Link", &["tp-link"], &["2357"], "https://www.tp-link.com/en/support/download/"),
    m("AMD", &["amd", "radeon"], &["1002", "1022"], "https://www.amd.com/en/support/download/drivers.html"),
    m("NVIDIA", &["nvidia", "geforce"], &["10DE"], "https://www.nvidia.com/en-us/drivers/"),
    m("Intel", &["intel"], &["8086", "8087"], "https://www.intel.com/content/www/us/en/support/detect.html"),
    m("Realtek", &["realtek"], &["10EC", "0BDA"], "https://www.realtek.com/Download/Index"),
    m("Broadcom", &["broadcom"], &["14E4", "1000"], "https://www.broadcom.com/support/download-search"),
    m("Samsung", &["samsung"], &["144D"], "https://semiconductor.samsung.com/consumer-storage/support/tools/"),
    m("Western Digital", &["western digital", "sandisk", "wd"], &["15B7", "1058", "0781"], "https://support-en.wd.com/"),
    m("Crucial", &["crucial"], &["C0A9", "1344"], "https://www.crucial.com/support"),
    m("Kingston", &["kingston"], &["2646", "0951"], "https://www.kingston.com/en/support"),
    m("Seagate", &["seagate"], &["1BB1", "0BC2"], "https://www.seagate.com/support/downloads/"),
    m("Logitech", &["logitech"], &["046D"], "https://support.logi.com/"),
    m("Razer", &["razer"], &["1532"], "https://www.razer.com/synapse-4"),
    m("Corsair", &["corsair"], &["1B1C"], "https://www.corsair.com/us/en/s/downloads"),
    m("Creative", &["creative", "sound blaster"], &["041E", "1102"], "https://support.creative.com/"),
    m("Focusrite", &["focusrite", "scarlett"], &["1235"], "https://focusrite.com/downloads"),
    m("Brother", &["brother"], &["04F9"], "https://support.brother.com/"),
    m("Epson", &["epson"], &["04B8"], "https://epson.com/Support/sl/s"),
    m("Canon", &["canon"], &["04A9"], "https://www.canon-europe.com/support/"),
    m("HP", &["hp"], &["03F0"], "https://support.hp.com/drivers"),
];

/// Produttori di computer e schede madri.
pub(super) const COMPUTER: &[Marca] = &[
    m("ASUS", &["asustek", "asus"], &[], "https://www.asus.com/support/download-center/"),
    m("MSI", &["micro-star", "msi"], &[], "https://www.msi.com/support/download"),
    m("Gigabyte", &["gigabyte"], &[], "https://www.gigabyte.com/Support"),
    m("ASRock", &["asrock"], &[], "https://www.asrock.com/support/index.asp"),
    m("Biostar", &["biostar"], &[], "https://www.biostar.com.tw/app/en/support/download.php"),
    m("Lenovo", &["lenovo"], &[], "https://pcsupport.lenovo.com/"),
    m("HP", &["hewlett-packard", "hp"], &[], "https://support.hp.com/drivers"),
    m("Dell", &["dell", "alienware"], &[], "https://www.dell.com/support/home/?app=drivers"),
    m("Acer", &["acer"], &[], "https://www.acer.com/"),
    m("Huawei", &["huawei"], &[], "https://consumer.huawei.com/en/support/"),
    m("Samsung", &["samsung"], &[], "https://www.samsung.com/us/support/downloads/"),
    m("Microsoft Surface", &["surface"], &[], "https://support.microsoft.com/surface"),
];

/// Le parole cercate devono stare da sole nel testo: «hp» non e' dentro «graphplus».
fn marca(tabella: &[Marca], testo: &str) -> Option<Pagina> {
    let testo = format!(" {} ", testo.to_lowercase().replace(|c: char| !c.is_alphanumeric() && c != '-', " "));
    tabella.iter().find(|m| m.parole.iter().any(|p| testo.contains(&format!(" {p} ")))).map(Marca::pagina)
}

/// Il produttore nel codice hardware: `VEN_` per PCI, `VID_` per USB.
fn codice_produttore(d: &Dispositivo) -> Option<String> {
    let h = d.hardware.first().unwrap_or(&d.id).to_uppercase();
    let da = h.find("VEN_").or_else(|| h.find("VID_"))? + 4;
    let c = h.get(da..da + 4)?;
    c.chars().all(|x| x.is_ascii_hexdigit()).then(|| c.to_string())
}

/// La pagina dei driver di chi ha fatto il pezzo: prima la marca scritta nel nome (una scheda
/// TP-Link con un chip di altri ha i driver da TP-Link), poi il codice del produttore.
pub fn pagina_produttore(d: &Dispositivo) -> Option<Pagina> {
    marca(MARCHE, &d.nome).or_else(|| {
        let codice = codice_produttore(d)?;
        MARCHE.iter().find(|m| m.codici.contains(&codice.as_str())).map(Marca::pagina)
    })
}

/// La pagina dei driver di chi ha fatto il computer (o la scheda madre, se e' assemblato).
pub fn pagina_computer() -> Option<Pagina> {
    let (computer, scheda) = crate::innesto!("dispositivi.computer", (String, String)).unwrap_or_else(crate::scheda_pc::chi_lo_ha_fatto);
    marca(COMPUTER, &computer).or_else(|| marca(COMPUTER, &scheda))
}

/// La ricerca di questo pezzo nel catalogo di Microsoft, dove stanno i driver firmati dei
/// produttori. Porta con se' solo produttore e modello del pezzo.
pub fn pagina_catalogo(d: &Dispositivo) -> Option<Pagina> {
    let h = d.hardware.iter().find(|h| h.contains("VEN_") || h.contains("VID_"))?;
    let corto: Vec<&str> = h.split('&').take(2).collect();
    let mut url = String::from("https://www.catalog.update.microsoft.com/Search.aspx?q=");
    for b in corto.join("&").bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Some(Pagina { di: "Microsoft".into(), url })
}
