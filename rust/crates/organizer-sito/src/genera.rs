// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Genera pubblico/index.html (italiano) e pubblico/<codice>/index.html (le altre lingue) da un solo
//! modello (sito/genera.py e sito/legale.py).
//! Italiano e inglese sono scritti in `testi.json` (dentro il programma); le altre lingue stanno in
//! lingue/<codice>.json (traduzioni dell'inglese, vedi `lingue_sito`) e si usano solo se passano il
//! controllo. Scrive anche pubblico/versione.json, che il programma legge per l'avviso di versione nuova.
//! Versione nuova: aggiungere una voce in cima a «versioni» di `testi.json` (peso e SHA-256 letti dal
//! .sha256 in pubblico/download), poi: organizer-sito && docker compose up -d --build
//!
//! I testi legali (informativa privacy e cookie, note legali) non sono un parere legale: se il sito
//! diventa commerciale vanno rifatti. Progetto anonimo: «titolare» e «contatto» sono lo pseudonimo e GitHub, mai dati personali.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::lingue_sito::{self, LINGUE, PUNTO_DECIMALE, SEGNA_CONTATTO, SEGNA_TITOLARE};

pub const SITO: &str = "https://master-organizer.multiutility.space";
/// Il codice sorgente, nel piede di ogni pagina.
pub const REPO_GITHUB: &str = "https://github.com/mawlll/master-organizer";
/// Quante novita' dell'ultima versione entrano in versione.json (il resto e' su GitHub).
pub const NOVITA_NELL_AVVISO: usize = 3;

/// I testi scritti nel programma: italiano, inglese, versioni, dati legali.
const TESTI: &str = include_str!("testi.json");

const RIGHE: &[(&str, &str)] = &[
    ("IMG_20260712_101530.JPG", "Vacanze 2026 001.jpg"),
    ("IMG_20260712_114402.JPG", "Vacanze 2026 002.jpg"),
    ("DSC_0042 copia.jpg", "Vacanze 2026 003.jpg"),
    ("foto mare (1).jpg", "Vacanze 2026 004.jpg"),
    ("Foto_Mare.jpeg", "Vacanze 2026 005.jpeg"),
    ("WhatsApp Image 2026-07-15.jpeg", "Vacanze 2026 006.jpeg"),
];

const LUNA: &str = concat!(
    r#"<svg class="luna" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" "#,
    r#"stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 14.5A8.5 8.5 0 0 1 9.5 3.5 "#,
    r#"8.5 8.5 0 1 0 20.5 14.5z"/></svg>"#
);
const SOLE: &str = concat!(
    r#"<svg class="sole" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" "#,
    r#"stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 "#,
    r#"1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>"#
);

// ---------------------------------------------------------------------------------------------
// Testi
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct PerMac {
    pub arm: String,
    pub intel: String,
}

/// Le due forme per Windows: l'exe portatile e l'installatore.
#[derive(Debug, Clone, Deserialize)]
pub struct PerWindows {
    pub exe: String,
    pub setup: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PerLinux {
    pub appimage: String,
    pub deb: String,
    pub arch: String,
    pub rpm: String,
    pub bin: String,
}

/// I componenti che il programma scarica solo a richiesta (stessi di `THIRD_PARTY.md`): nome, pagina ufficiale,
/// licenza ("" = nessuna) e la prima versione che li usa.
const EXTRA: [(&str, &str, &str, &str); 15] = [
    ("FFmpeg", "https://ffmpeg.org", "LGPL-2.1+ / GPL-2.0+", "0.1.0"),
    ("Ghostscript", "https://ghostscript.com", "AGPL-3.0", "0.1.0"),
    ("7-Zip", "https://www.7-zip.org", "LGPL-2.1 + unRAR", "0.1.0"),
    ("WinRAR / UnRAR", "https://www.rarlab.com", "proprietary", "0.1.0"),
    ("MKVToolNix", "https://mkvtoolnix.download", "GPL-2.0", "0.1.0"),
    ("ab-av1", "https://github.com/alexheretic/ab-av1", "MIT", "0.1.0"),
    ("tsMuxeR", "https://github.com/justdan96/tsMuxer", "Apache-2.0", "0.1.0"),
    ("cyanrip", "https://github.com/cyanreg/cyanrip", "LGPL-2.1", "0.1.0"),
    ("FLAC", "https://xiph.org/flac", "BSD-3-Clause / GPL-2.0", "0.1.0"),
    ("MediaInfo", "https://mediaarea.net/MediaInfo", "BSD-2-Clause", "0.1.0"),
    ("Stuttometer", "https://github.com/xdr0p/stuttometer", "GPL-3.0", "0.1.0"),
    ("OptiScaler", "https://github.com/optiscaler/OptiScaler", "GPL-3.0 (fakenvapi, AMD FidelityFX: MIT)", "0.1.0"),
    ("UnityUpscalerBridge", "https://github.com/cdozdil/UnityUpscalerBridge", "GPL-3.0", "0.1.0"),
    ("Speedtest CLI (Ookla)", "https://www.speedtest.net/apps/cli", "proprietary", "0.1.0"),
    ("Apex Neural Rendering (ANR)", "https://github.com/apex-compute/ANR", "", "0.32.0"),
];

/// I testi della pagina principale di una lingua (genera.T senza le chiavi tecniche).
#[derive(Debug, Clone, Deserialize)]
pub struct Pagina {
    pub titolo: String,
    pub descr: String,
    pub nav: (String, String, String),
    pub tema: String,
    pub h1: String,
    pub intro: String,
    pub scarica: String,
    pub nota: String,
    pub nota_linux: String,
    pub nota_mac: String,
    pub anche: String,
    pub fin_titolo: String,
    pub fin_schede: (String, String, String),
    pub col: (String, String),
    pub fin_piede: String,
    pub fin_bottone: String,
    pub fin_alt: String,
    pub f_h2: String,
    pub f_sotto: String,
    pub prog: (String, String),
    /// l'elenco dei componenti extra ([`EXTRA`]): titolo, spiegazione, a che serve ognuno (nello stesso ordine), e
    /// le due licenze che si traducono (proprietaria, nessuna)
    pub extra_h2: String,
    pub extra_sotto: String,
    pub extra_usi: Vec<String>,
    pub extra_lic: (String, String),
    pub schede: Vec<(String, String)>,
    pub s_h2: String,
    pub s_sotto: String,
    pub regole: Vec<(String, String)>,
    pub v_h2: String,
    pub v_sotto: String,
    pub v_alt: String,
    pub sezioni: String,
    pub d_h2: String,
    pub d_sotto: String,
    pub d_col: Vec<String>,
    pub d_attuale: String,
    pub l_h3: String,
    pub l_sotto: String,
    pub l_col: Vec<String>,
    pub m_sotto: String,
    pub m_per: PerMac,
    pub m_req: String,
    pub m_avv_t: String,
    pub m_avv: String,
    pub d_per: PerWindows,
    pub l_per: PerLinux,
    pub l_cmd_t: String,
    pub l_req: String,
    pub req: String,
    pub avv_t: String,
    pub avv: String,
    pub u_h2: String,
    pub u_sotto: String,
    pub passi: Vec<String>,
    pub u_dopo: String,
    pub n_h2: String,
    pub piede: String,
    pub os_h2: String,
    pub os_nav: String,
    /// pagina delle donazioni: titolo, presentazione, avvertenza, «Copia», «Copiato»
    pub don_nav: String,
    pub don_sotto: String,
    pub don_avv: String,
    pub don_copia: String,
    pub don_copiato: String,
    /// pagina dei collaudi: titolo, presentazione, le tre etichette dello stato, «aggiornato il», nota sulle lingue
    pub tst_nav: String,
    pub tst_sotto: String,
    pub tst_fatto: String,
    pub tst_parziale: String,
    pub tst_da_fare: String,
    pub tst_agg: String,
    pub tst_lingue: String,
    pub os_p: Vec<String>,
    pub l_vecchia: String,
    pub d_github: String,
    /// dopo il numero dei download
    pub d_conto: String,
    /// una riga per pagina, nell'ordine di [`PAGINE`] piu' la documentazione
    pub carte: Vec<String>,
    /// didascalie: Rinomina, Disco, Inizio (con `{a}` = aspetto)
    pub cap: Vec<String>,
    /// i sette aspetti del programma, nell'ordine di [`ASPETTI`]
    pub aspetti: Vec<String>,
    /// «sezione: cosa fa» nell'ordine di [`FOTO_SEZIONI`]
    pub sezioni_cap: Vec<String>,
    /// scheda Android dei download: frase breve, riga del file, nota (origini sconosciute),
    /// titolo e testo dell'avviso sulla firma (`{c}` = impronta del certificato, `{f}` = file)
    pub a_sotto: String,
    pub a_per: String,
    pub a_req: String,
    pub a_avv_t: String,
    pub a_avv: String,
}

/// Un pezzo di una sezione legale: un paragrafo o un elenco puntato.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Parte {
    Testo(String),
    Elenco(Vec<String>),
}

/// [(titolo, [paragrafi o liste])]
pub type Sezioni = Vec<(String, Vec<Parte>)>;

/// I testi legali di una lingua (legale.NOMI, AVVISO_PIEDE, ETICHETTA_AGGIORNATO, FA_FEDE, PRIVACY, NOTE).
#[derive(Debug, Clone)]
pub struct Legale {
    pub privacy_file: String,
    pub privacy_titolo: String,
    pub note_file: String,
    pub note_titolo: String,
    pub avviso_piede: String,
    pub aggiornato: String,
    /// la data dell'ultimo aggiornamento come la scrive la lingua (le tradotte: ISO)
    pub quando: String,
    pub fa_fede: String,
    pub privacy: Sezioni,
    pub note: Sezioni,
}

impl Legale {
    /// (file, titolo) della pagina legale `quale` («privacy» o «note»).
    pub fn nome(&self, quale: Quale) -> (&str, &str) {
        match quale {
            Quale::Privacy => (&self.privacy_file, &self.privacy_titolo),
            Quale::Note => (&self.note_file, &self.note_titolo),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quale {
    Privacy,
    Note,
}

pub const QUALI: [Quale; 2] = [Quale::Privacy, Quale::Note];

/// Il file della documentazione, uguale in ogni lingua.
pub const FILE_DOC: &str = "docs.html";

/// Coda di `stile.css` e `anima.js`: cambia quando cambiano, cosi' la cache davanti al sito
/// (Cloudflare tiene i vecchi per un'ora) non li accoppia con pagine nuove.
/// La lista dei collaudi della pagina «Collaudi»: si aggiorna a mano a ogni rilascio.
const COLLAUDI: &str = include_str!("collaudi.json");

const VERSIONE_STILE: usize = include_bytes!("../../../../sito/pubblico/stile.css").len()
    + include_bytes!("../../../../sito/pubblico/anima.js").len();

/// Le pagine del sito oltre alla principale, alla documentazione e alle legali.
pub const PAGINE: [&str; 9] = [
    "features.html",
    "security.html",
    "screenshots.html",
    "download.html",
    "howto.html",
    "news.html",
    "opensource.html",
    "donations.html",
    "tests.html",
];

/// I nomi nei file delle schermate delle sezioni, nell'ordine del menu (Rinomina e Disco a parte).
const FOTO_SEZIONI: [&str; 32] = [
    "duplicati", "sposta", "pulizia", "integrita", "impronte", "archivi", "nomi", "protetta", "confronto", "spazio",
    "analisi", "rapporto", "osserva", "scadenze", "pianifica", "media", "tag", "immagini", "video", "audio",
    "musica", "pdf", "ocr", "filigrana", "programmi", "installati", "bloccati", "trasloco", "spostaprogrammi", "monitor", "registro", "impostazioni",
];

/// La versione dell'app Android: e' sua, diversa da quella del programma per PC, e si legge da
/// `rust/android/versione.properties` (riga `nome=`), lo stesso file che usa Gradle.
const VERSIONE_APK_PROPERTIES: &str = include_str!("../../../android/versione.properties");

/// L'impronta SHA-256 del certificato con cui e' firmato l'APK (come la stampa
/// `apksigner verify --print-certs`): la chiave dell'APK, separata da quella degli aggiornamenti del PC.
pub const IMPRONTA_CERTIFICATO_APK: &str = "5d59d0214ad665ff0c3941ceeb07be0271e411d6d81cd1d682634bac9fbeb88a";

/// La versione dell'APK scritta in `versione.properties` (`nome=0.2.1`).
pub fn versione_apk() -> Esito<&'static str> {
    VERSIONE_APK_PROPERTIES
        .lines()
        .filter_map(|r| r.trim().strip_prefix("nome="))
        .map(str::trim)
        .find(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
        .ok_or_else(|| "rust/android/versione.properties: manca la riga nome=<versione>".to_string())
}

/// I nomi nei file delle schermate della pagina principale del programma, uno per aspetto.
const ASPETTI: [&str; 7] = ["vetro", "standard", "oceano", "tramonto", "bosco", "lavanda", "contrasto"];

/// La documentazione di una lingua: titolo, introduzione, titolo dell'indice e le sezioni.
#[derive(Debug, Clone, Deserialize)]
pub struct Doc {
    pub titolo: String,
    pub intro: String,
    pub indice: String,
    pub sezioni: Sezioni,
}

/// Quale pagina di una lingua: per il menu delle lingue, che porta alla stessa pagina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dove {
    Casa,
    Legale(Quale),
    Doc,
    /// una delle [`PAGINE`]
    Pagina(&'static str),
}

/// Una lingua del sito pronta per le pagine.
#[derive(Debug, Clone)]
pub struct Lingua {
    pub codice: String,
    /// la cartella nel sito («» per l'italiano, «en/» ...)
    pub dir: String,
    pub casa: String,
    pub punto_decimale: bool,
    pub pagina: Pagina,
    /// {versione: [righe]}
    pub novita: HashMap<String, Vec<String>>,
    pub legale: Legale,
    pub doc: Doc,
}

impl Lingua {
    /// peso_fmt: «61,4 MB» o «61.4 MB».
    pub fn peso(&self, mb: f64) -> String {
        let n = format!("{mb:.1}");
        if self.punto_decimale { format!("{n} MB") } else { format!("{} MB", n.replace('.', ",")) }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Versione {
    pub versione: String,
    pub data: String,
    pub it: Vec<String>,
    pub en: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct LegaleScritto {
    privacy_file: String,
    note_file: String,
    data_aggiornamento: String,
    privacy_titolo: String,
    note_titolo: String,
    avviso_piede: String,
    aggiornato: String,
    fa_fede: String,
    privacy: Value,
    note: Value,
}

#[derive(Debug, Clone, Deserialize)]
struct LinguaScritta {
    pagina: Value,
    legale: LegaleScritto,
    doc: Value,
}

#[derive(Debug, Clone, Deserialize)]
struct Testi {
    titolare: String,
    contatto: String,
    aggiornato_iso: String,
    mesi: HashMap<String, Vec<String>>,
    versioni: Vec<Versione>,
    lingue: LingueScritte,
}

/// it ed en
#[derive(Debug, Clone, Deserialize)]
struct LingueScritte {
    it: LinguaScritta,
    en: LinguaScritta,
}

fn da_valore<T: for<'de> Deserialize<'de>>(v: &Value, cosa: &str) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("{cosa}: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Il sito: lingue caricate (genera.T, NOVITA, SALTATE) e cartella dei file da scaricare
// ---------------------------------------------------------------------------------------------

pub struct Sito {
    testi: Testi,
    /// le lingue usate, nell'ordine di genera.T (en, it, poi quelle tradotte nell'ordine di LINGUE)
    pub lingue: Vec<Lingua>,
    /// {codice: motivo} delle lingue senza file o con un file sbagliato
    pub saltate: Vec<(String, String)>,
    /// pubblico/download: pesi e impronte dei file
    pub download: PathBuf,
}

/// Errore del generatore: un messaggio (file mancante, impronta illeggibile).
pub type Esito<T> = Result<T, String>;

impl Sito {
    /// Carica italiano e inglese dal programma e aggiunge le lingue tradotte di `cartella_lingue`:
    /// solo i file presenti e senza errori (carica_lingue).
    pub fn carica(cartella_lingue: &Path, download: &Path) -> Esito<Sito> {
        let testi: Testi = serde_json::from_str(TESTI).map_err(|e| format!("testi.json: {e}"))?;
        let mut sito = Sito { testi, lingue: Vec::new(), saltate: Vec::new(), download: download.to_path_buf() };
        for codice in ["en", "it"] {
            let l = sito.lingua_scritta(codice)?;
            sito.lingue.push(l);
        }
        let rif = sito.raccogli("en");
        for (codice, _) in LINGUE {
            if sito.lingue.iter().any(|l| l.codice == *codice) {
                continue;
            }
            let d = match lingue_sito::leggi(cartella_lingue, codice) {
                Ok(Some(d)) => d,
                // file rovinato: la lingua salta, il sito si genera
                Err(e) => {
                    sito.saltate.push((codice.to_string(), format!("lingue/{codice}.json non si legge ({})", e.0)));
                    continue;
                }
                Ok(None) => {
                    sito.saltate.push((codice.to_string(), format!("manca lingue/{codice}.json")));
                    continue;
                }
            };
            let errori = lingue_sito::controlla(&rif, &d);
            if let Some(primo) = errori.first() {
                sito.saltate.push((codice.to_string(), format!("{} errori, il primo: {primo}", errori.len())));
                continue;
            }
            match sito.lingua_tradotta(codice, &d) {
                Ok(l) => sito.lingue.push(l),
                Err(e) => sito.saltate.push((codice.to_string(), e)),
            }
        }
        Ok(sito)
    }

    pub fn versioni(&self) -> &[Versione] {
        &self.testi.versioni
    }

    pub fn titolare(&self) -> &str {
        &self.testi.titolare
    }

    pub fn lingua(&self, codice: &str) -> Option<&Lingua> {
        self.lingue.iter().find(|l| l.codice == codice)
    }

    fn scritta(&self, codice: &str) -> Option<&LinguaScritta> {
        match codice {
            "it" => Some(&self.testi.lingue.it),
            "en" => Some(&self.testi.lingue.en),
            _ => None,
        }
    }

    /// I segnaposto del titolare e del contatto diventano i dati veri.
    fn titolare_in(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(
                s.replace(SEGNA_TITOLARE, &self.testi.titolare).replace(SEGNA_CONTATTO, &self.testi.contatto),
            ),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.titolare_in(x)).collect()),
            altro => altro.clone(),
        }
    }

    fn lingua_scritta(&self, codice: &str) -> Esito<Lingua> {
        let s = self.scritta(codice).ok_or_else(|| format!("{codice}: lingua non scritta nel programma"))?;
        let g = &s.legale;
        let novita = self
            .testi
            .versioni
            .iter()
            .map(|v| (v.versione.clone(), if codice == "it" { v.it.clone() } else { v.en.clone() }))
            .collect();
        Ok(Lingua {
            codice: codice.to_string(),
            dir: if codice == "it" { String::new() } else { format!("{codice}/") },
            casa: if codice == "it" { "/".to_string() } else { format!("/{codice}/") },
            punto_decimale: codice != "it",
            pagina: da_valore(&s.pagina, codice)?,
            novita,
            legale: Legale {
                privacy_file: g.privacy_file.clone(),
                privacy_titolo: g.privacy_titolo.clone(),
                note_file: g.note_file.clone(),
                note_titolo: g.note_titolo.clone(),
                avviso_piede: g.avviso_piede.clone(),
                aggiornato: g.aggiornato.clone(),
                quando: g.data_aggiornamento.clone(),
                fa_fede: g.fa_fede.clone(),
                privacy: da_valore(&self.titolare_in(&g.privacy), codice)?,
                note: da_valore(&self.titolare_in(&g.note), codice)?,
            },
            doc: da_valore(&s.doc, codice)?,
        })
    }

    fn lingua_tradotta(&self, codice: &str, d: &Value) -> Esito<Lingua> {
        let vuoto = Value::Null;
        let g = d.get("legale").unwrap_or(&vuoto);
        let testo = |k: &str| g.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Ok(Lingua {
            codice: codice.to_string(),
            dir: format!("{codice}/"),
            casa: format!("/{codice}/"),
            punto_decimale: PUNTO_DECIMALE.contains(&codice),
            pagina: da_valore(d.get("pagina").unwrap_or(&vuoto), codice)?,
            novita: da_valore(d.get("novita").unwrap_or(&vuoto), codice)?,
            legale: Legale {
                privacy_file: "privacy.html".to_string(),
                privacy_titolo: testo("privacy_titolo"),
                note_file: "legal.html".to_string(),
                note_titolo: testo("note_titolo"),
                avviso_piede: testo("avviso_piede"),
                aggiornato: testo("aggiornato"),
                quando: self.testi.aggiornato_iso.clone(),
                fa_fede: testo("fa_fede"),
                privacy: da_valore(&self.titolare_in(g.get("privacy").unwrap_or(&vuoto)), codice)?,
                note: da_valore(&self.titolare_in(g.get("note").unwrap_or(&vuoto)), codice)?,
            },
            doc: da_valore(d.get("doc").unwrap_or(&vuoto), codice)?,
        })
    }

    /// Tutti i testi di una lingua scritta nel programma (it, en), nella forma dei file
    /// (lingue_sito.raccogli). `fa_fede` e' sempre quello inglese: e' il testo da tradurre.
    pub fn raccogli(&self, codice: &str) -> Value {
        let Some(s) = self.scritta(codice) else {
            return Value::Null;
        };
        let novita: Map<String, Value> = self
            .testi
            .versioni
            .iter()
            .map(|v| (v.versione.clone(), json!(if codice == "it" { &v.it } else { &v.en })))
            .collect();
        let g = &s.legale;
        json!({
            "pagina": s.pagina,
            "novita": novita,
            "legale": {
                "privacy_titolo": g.privacy_titolo,
                "note_titolo": g.note_titolo,
                "avviso_piede": g.avviso_piede,
                "aggiornato": g.aggiornato,
                "fa_fede": self.testi.lingue.en.legale.fa_fede,
                "privacy": g.privacy,
                "note": g.note,
            },
            "doc": s.doc,
        })
    }

    // ---- file da scaricare ----

    fn file(&self, nome: &str) -> PathBuf {
        self.download.join(nome)
    }

    /// Il nome del file portatile di Windows: `Master-Organizer-<v>-portable.exe`; la 0.13.0, uscita
    /// prima del cambio di nome, ha ancora `Organizer-<v>.exe`.
    fn nome_portatile(&self, v: &str) -> String {
        self.nome_file(v, "-portable.exe", ".exe")
    }

    /// Il nome di un file della versione: `Master-Organizer-<v><resto>`; se non c'e' ma c'e' quello
    /// col nome di prima (`Organizer-<v><vecchio_resto>`, uscito con la 0.13.0) si usa quello.
    fn nome_file(&self, v: &str, resto: &str, vecchio_resto: &str) -> String {
        let nuovo = format!("Master-Organizer-{v}{resto}");
        let vecchio = format!("Organizer-{v}{vecchio_resto}");
        if !self.file(&nuovo).exists() && self.file(&vecchio).exists() { vecchio } else { nuovo }
    }

    /// (nome, MB, sha) dell'exe di Windows della versione: il file deve esserci.
    pub fn dati_file(&self, v: &str) -> Esito<(String, f64, String)> {
        let nome = self.nome_portatile(v);
        let sha = leggi_sha(&self.file(&format!("{nome}.sha256")))?;
        let mb = megabyte(&self.file(&nome))?;
        Ok((nome, mb, sha))
    }

    /// (tipo, nome, MB, sha) dei file presenti fra quelli dati.
    fn presenti(&self, voci: &[(&'static str, String)]) -> Esito<Vec<(&'static str, String, f64, String)>> {
        let mut out = Vec::new();
        for (tipo, nome) in voci {
            if self.file(nome).exists() {
                let sha = leggi_sha(&self.file(&format!("{nome}.sha256")))?;
                out.push((*tipo, nome.clone(), megabyte(&self.file(nome))?, sha));
            }
        }
        Ok(out)
    }

    /// (tipo, nome, MB, sha) dei file Linux della versione, solo quelli presenti in download/.
    pub fn file_linux(&self, v: &str) -> Esito<Vec<(&'static str, String, f64, String)>> {
        self.presenti(&[
            ("appimage", self.nome_file(v, "-x86_64.AppImage", "-x86_64.AppImage")),
            ("deb", format!("organizer_{v}_amd64.deb")),
            ("arch", format!("organizer-{v}-1-x86_64.pkg.tar.zst")),
            ("rpm", format!("organizer-{v}-1.x86_64.rpm")),
            ("bin", self.nome_file(v, "-linux-x86_64", "-linux-x86_64")),
        ])
    }

    /// (tipo, nome, MB, sha) dei .dmg della versione, solo quelli presenti in download/.
    pub fn file_mac(&self, v: &str) -> Esito<Vec<(&'static str, String, f64, String)>> {
        self.presenti(&[
            ("arm", self.nome_file(v, "-macos-arm64.dmg", "-macos-arm64.dmg")),
            ("intel", self.nome_file(v, "-macos-x86_64.dmg", "-macos-x86_64.dmg")),
        ])
    }

    /// (tipo, nome, MB, sha) dell'APK della versione di [`versione_apk`], se c'e' in download/.
    /// Non entra in versione.json: il programma per PC non lo deve mai prendere per se'.
    pub fn file_android(&self) -> Esito<Vec<(&'static str, String, f64, String)>> {
        self.presenti(&[("apk", format!("Organizer-{}.apk", versione_apk()?))])
    }

    /// `apk.json`: quello che l'app Android legge per aggiornarsi da sola (versione, codice intero,
    /// impronta del file e del certificato di firma). Separato da versione.json: il PC non lo legge.
    /// `None` se l'APK della versione non e' in download/.
    pub fn apk_json(&self) -> Esito<Option<String>> {
        let Some((_, nome, _, sha)) = self.file_android()?.into_iter().next() else { return Ok(None) };
        let codice: u64 = VERSIONE_APK_PROPERTIES
            .lines()
            .filter_map(|r| r.trim().strip_prefix("codice="))
            .find_map(|c| c.trim().parse().ok())
            .ok_or_else(|| "rust/android/versione.properties: manca la riga codice=<numero>".to_string())?;
        let dati = json!({"versione": versione_apk()?, "codice": codice, "file": nome, "sha256": sha, "certificato": IMPRONTA_CERTIFICATO_APK});
        Ok(Some(serde_json::to_string_pretty(&dati).map_err(|e| e.to_string())? + "\n"))
    }

    fn versione_attuale(&self) -> Esito<&str> {
        self.testi.versioni.first().map(|v| v.versione.as_str()).ok_or_else(|| "nessuna versione".to_string())
    }

    // ---- pezzi di pagina ----

    /// Riga della tabella di Windows per l'installatore, se c'e' il file della versione:
    /// sta sotto quella dell'exe portatile (owner 11/12/2026: tutte e due, scritto quale e' quale).
    fn riga_setup(&self, l: &Lingua, v: &str) -> Esito<Option<String>> {
        let nome = self.nome_file(v, "-setup.exe", "-setup.exe");
        let f = self.file(&nome);
        if !f.exists() {
            return Ok(None);
        }
        let sha = leggi_sha(&self.file(&format!("{nome}.sha256")))?;
        Ok(Some(self.voce(l, &nome, &l.pagina.d_per.setup, megabyte(&f)?, &sha)))
    }

    /// Una riga della griglia dei download: cosa e', nome del file e peso, pulsante, impronta a richiesta.
    /// Sopra il pulsante il logo del sistema, preso da [`LOGHI_OS`] (owner 12/12).
    fn voce(&self, l: &Lingua, nome: &str, per: &str, mb: f64, sha: &str) -> String {
        let os = if nome.ends_with(".exe") {
            "windows"
        } else if nome.ends_with(".dmg") {
            "apple"
        } else if nome.ends_with(".apk") {
            "android"
        } else {
            "linux"
        };
        format!(
            "          <li class=\"voce\"><div class=\"v-info\"><strong>{per}</strong><span class=\"file\">{nome}</span><span class=\"v-peso\">{}</span></div><div class=\"v-azione\"><svg class=\"v-os\" aria-hidden=\"true\"><use href=\"#os-{os}\"/></svg><a class=\"bottone\" href=\"/download/{nome}\" download>{}</a></div><details class=\"v-sha\"><summary>SHA-256</summary><code class=\"impronta\">{sha}</code></details></li>\n",
            l.peso(mb),
            l.pagina.d_h2
        )
    }

    /// Scheda di un sistema nella griglia: titolo, frase breve e righe dei file.
    fn scheda_os(id: &str, titolo: &str, sotto: &str, voci: &str) -> String {
        format!(
            "        <article class=\"os-scheda\" id=\"{id}\">\n          <h3>{titolo}</h3>\n          <p class=\"sotto\">{sotto}</p>\n          <ul class=\"voci\">\n{voci}          </ul>\n        </article>\n"
        )
    }

    /// Scheda macOS della griglia + note sotto la griglia (vuote se non ci sono .dmg).
    fn blocco_mac(&self, l: &Lingua, v: &str) -> Esito<(String, String)> {
        let fm = self.file_mac(v)?;
        let Some(primo) = fm.first() else {
            return Ok((String::new(), String::new()));
        };
        let t = &l.pagina;
        let righe: String = fm
            .iter()
            .map(|(tipo, n, mb, sha)| {
                let per = if *tipo == "arm" { &t.m_per.arm } else { &t.m_per.intel };
                self.voce(l, n, per, *mb, sha)
            })
            .collect();
        let m_req = &t.m_req;
        let m_avv_t = &t.m_avv_t;
        let m_avv = formatta(&t.m_avv, &[("f", &primo.1)]);
        let scheda = Self::scheda_os("macos", "macOS", &t.m_sotto, &righe);
        let note = format!(
            r#"      <p class="requisiti">{m_req}</p>
      <div class="avviso">
        <strong>{m_avv_t}</strong>
        {m_avv}
      </div>
"#
        );
        Ok((scheda, note))
    }

    /// Scheda Android della griglia + note sotto la griglia (vuote se non c'e' l'APK): come si
    /// installa (origini sconosciute) e l'impronta del certificato per controllare la firma.
    fn blocco_android(&self, l: &Lingua) -> Esito<(String, String)> {
        let fa = self.file_android()?;
        let Some(primo) = fa.first() else {
            return Ok((String::new(), String::new()));
        };
        let t = &l.pagina;
        let righe: String = fa.iter().map(|(_, n, mb, sha)| self.voce(l, n, &t.a_per, *mb, sha)).collect();
        let a_req = &t.a_req;
        let a_avv_t = &t.a_avv_t;
        let a_avv = formatta(&t.a_avv, &[("c", IMPRONTA_CERTIFICATO_APK), ("f", &primo.1)]);
        let scheda = Self::scheda_os("android", "Android", &t.a_sotto, &righe);
        let note = format!(
            r#"      <p class="requisiti">{a_req}</p>
      <div class="avviso">
        <strong>{a_avv_t}</strong>
        {a_avv}
      </div>
"#
        );
        Ok((scheda, note))
    }

    /// Pulsante di download: porta alla sezione «Download», dove si sceglie il file (mai un download
    /// diretto: owner 12/12). anima.js mostra sotto la nota del sistema di chi visita.
    fn azioni(&self, l: &Lingua, v: &str, peso: &str) -> Esito<String> {
        let t = &l.pagina;
        let fl = self.file_linux(v)?;
        let fm = self.file_mac(v)?;
        let mut note =
            vec![format!("<span class=\"nota\" data-os=\"win\">{}</span>", formatta(&t.nota, &[("p", peso)]))];
        let mut altri: Vec<String> = Vec::new();
        if let Some((_, _, mb, _)) = fl.iter().find(|(tipo, ..)| *tipo == "appimage") {
            note.push(format!(
                "<span class=\"nota\" data-os=\"linux\" hidden>{}</span>",
                formatta(&t.nota_linux, &[("p", &l.peso(*mb))])
            ));
            altri.push(format!("<a href=\"{}download.html#linux\">Linux</a>", l.casa));
        }
        if !fm.is_empty() {
            note.push(format!("<span class=\"nota\" data-os=\"mac\" hidden>{}</span>", t.nota_mac));
            altri.push(format!("<a href=\"{}download.html#macos\">macOS</a>", l.casa));
        }
        if !self.file_android()?.is_empty() {
            altri.push(format!("<a href=\"{}download.html#android\">Android</a>", l.casa));
        }
        if !altri.is_empty() {
            note.push(format!("<span class=\"nota anche\">{} {}</span>", t.anche, altri.join(" · ")));
        }
        let righe: Vec<String> = note.iter().map(|x| format!("          {x}")).collect();
        Ok(format!(
            "<a class=\"bottone\" href=\"{}download.html\">{}</a>\n{}",
            l.casa,
            formatta(&t.scarica, &[("v", v)]),
            righe.join("\n")
        ))
    }

    /// Scheda Linux della griglia + note sotto la griglia (comandi, requisiti).
    fn blocco_linux(&self, l: &Lingua, v: &str) -> Esito<(String, String)> {
        // l'ultima versione che ha i file Linux: Windows puo' essere piu' avanti
        let mut trovata = None;
        for x in &self.testi.versioni {
            let fl = self.file_linux(&x.versione)?;
            if !fl.is_empty() {
                trovata = Some((x.versione.as_str(), fl));
                break;
            }
        }
        let Some((vl, fl)) = trovata else {
            return Ok((String::new(), String::new()));
        };
        let t = &l.pagina;
        let vecchia = if vl != v {
            format!("      <p class=\"requisiti\">{}</p>\n", formatta(&t.l_vecchia, &[("v", vl)]))
        } else {
            String::new()
        };
        let righe: String = fl
            .iter()
            .map(|(tipo, n, mb, sha)| {
                let per = match *tipo {
                    "appimage" => &t.l_per.appimage,
                    "deb" => &t.l_per.deb,
                    "arch" => &t.l_per.arch,
                    "rpm" => &t.l_per.rpm,
                    _ => &t.l_per.bin,
                };
                self.voce(l, n, per, *mb, sha)
            })
            .collect();
        let nome = |quale: &str| fl.iter().find(|(tipo, ..)| *tipo == quale).map(|(_, n, ..)| n.as_str());
        let mut cmd = Vec::new();
        if let Some(n) = nome("appimage") {
            cmd.push(format!("chmod +x {n} &amp;&amp; ./{n}"));
        }
        if let Some(n) = nome("deb") {
            cmd.push(format!("sudo apt install ./{n}"));
        }
        if let Some(n) = nome("arch") {
            cmd.push(format!("sudo pacman -U {n}"));
        }
        if let Some(n) = nome("rpm") {
            cmd.push(format!("sudo dnf install ./{n}"));
        }
        if let Some(n) = nome("bin") {
            cmd.push(format!("chmod +x {n} &amp;&amp; ./{n}"));
        }
        let comandi: String = cmd.iter().map(|c| format!("        <li><code>{c}</code></li>\n")).collect();
        let l_cmd_t = &t.l_cmd_t;
        let l_req = &t.l_req;
        let (copia, copiato) = (escape(&t.don_copia), escape(&t.don_copiato));
        let scheda = Self::scheda_os("linux", &t.l_h3, &t.l_sotto, &righe);
        let note = format!(
            r#"{vecchia}      <p class="requisiti">{l_cmd_t}</p>
      <ul class="comandi" data-copia="{copia}" data-copiato="{copiato}">
{comandi}      </ul>
      <p class="requisiti">{l_req}</p>
"#
        );
        Ok((scheda, note))
    }

    /// La data di una versione: per esteso in italiano e inglese, ISO nelle lingue tradotte.
    pub fn data(&self, iso: &str, lingua: &str) -> String {
        let Some(mesi) = self.testi.mesi.get(lingua) else {
            return iso.to_string();
        };
        let parti: Vec<&str> = iso.split('-').collect();
        let [a, m, g] = parti.as_slice() else {
            return iso.to_string();
        };
        let (Ok(m), Ok(g)) = (m.parse::<usize>(), g.parse::<u32>()) else {
            return iso.to_string();
        };
        match m.checked_sub(1).and_then(|i| mesi.get(i)) {
            Some(mese) => format!("{g} {mese} {a}"),
            None => iso.to_string(),
        }
    }

    /// Menu delle lingue senza JavaScript (<details>): ogni voce porta alla pagina `dove` della lingua.
    pub fn menu_lingue(&self, lingua: &Lingua, dove: Dove) -> String {
        let mut voci = Vec::new();
        for c in &self.lingue {
            let (nome, attr) = lingue_sito::lingua(&c.codice).unwrap_or(("", ""));
            let file = match dove {
                Dove::Casa => "",
                Dove::Legale(q) => c.legale.nome(q).0,
                Dove::Doc => FILE_DOC,
                Dove::Pagina(f) => f,
            };
            let href = format!("/{}{file}", c.dir);
            let qui = if c.codice == lingua.codice { " aria-current=\"page\"" } else { "" };
            voci.push(format!(
                "          <li><a href=\"{href}\" hreflang=\"{attr}\" lang=\"{attr}\"{qui}>{nome}</a></li>"
            ));
        }
        let (nome, attr) = lingue_sito::lingua(&lingua.codice).unwrap_or(("", ""));
        format!(
            "<details class=\"lingue\">\n        <summary lang=\"{attr}\">{nome}</summary>\n        <ul>\n{}\n        </ul>\n      </details>",
            voci.join("\n")
        )
    }

    fn piede(&self, l: &Lingua, v: &str) -> String {
        let base = format!("/{}", l.dir);
        let mut legali = vec![format!("<a href=\"{base}{FILE_DOC}\">{}</a>", escape(&l.doc.titolo))];
        legali.extend(QUALI.iter().map(|q| l.legale.nome(*q)).map(|(f, n)| format!("<a href=\"{base}{f}\">{n}</a>")));
        // il codice sorgente: nome proprio, uguale in ogni lingua
        legali.push(format!("<a href=\"{REPO_GITHUB}\" rel=\"noopener\">GitHub</a>"));
        [
            "<footer>".to_string(),
            format!("  <div class=\"giro\">{}", formatta(&l.pagina.piede, &[("v", v)])),
            format!("    <p>{}</p>", l.legale.avviso_piede),
            format!("    <p>{}</p>", legali.join(" · ")),
            "  </div>".to_string(),
            "</footer>".to_string(),
        ]
        .join("\n")
    }

    /// I nomi delle pagine nel menu laterale e nella pagina principale: (file, titolo).
    fn voci_menu(l: &Lingua) -> Vec<(&'static str, &str)> {
        let t = &l.pagina;
        let titoli = [&t.nav.0, &t.nav.1, &t.v_h2, &t.nav.2, &t.u_h2, &t.n_h2, &t.os_nav, &t.don_nav, &t.tst_nav];
        PAGINE.iter().copied().zip(titoli.map(String::as_str)).chain([(FILE_DOC, l.doc.titolo.as_str())]).collect()
    }

    /// Il guscio di ogni pagina: testata con il menu laterale (`<details>`, anche senza JavaScript),
    /// corpo e piede. `titolo` e `extra` (righe del `<head>`) sono gia' HTML.
    fn guscio(&self, l: &Lingua, dove: Dove, titolo: &str, extra: &str, corpo: &str) -> Esito<String> {
        let t = &l.pagina;
        let lang = lingue_sito::lingua(&l.codice).map_or("", |x| x.1);
        let casa = &l.casa;
        let qui = match dove {
            Dove::Casa => "",
            Dove::Legale(q) => l.legale.nome(q).0,
            Dove::Doc => FILE_DOC,
            Dove::Pagina(f) => f,
        };
        let voci = std::iter::once(("", "Master Organizer"))
            .chain(Self::voci_menu(l))
            .map(|(file, nome)| {
                let attuale = if file == qui { " aria-current=\"page\"" } else { "" };
                format!("        <a href=\"{casa}{file}\"{attuale}>{}</a>", escape(nome))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let menu = self.menu_lingue(l, dove);
        let tema = escape(&t.tema);
        let sezioni = escape(&t.sezioni);
        let piede = self.piede(l, self.versione_attuale()?);
        Ok(format!(
            r#"<!DOCTYPE html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{titolo}</title>
<link rel="stylesheet" href="/stile.css?v={VERSIONE_STILE}">
<script src="/anima.js?v={VERSIONE_STILE}"></script>
<link rel="icon" href="/favicon.ico" sizes="any">
{extra}</head>
<body>

<header>
  <div class="giro">
    <details class="menu">
      <summary aria-label="{sezioni}" title="{sezioni}"><span></span></summary>
      <nav class="cassetto" aria-label="{sezioni}">
{voci}
      </nav>
    </details>
    <a class="marchio" href="{casa}"><img src="/icona.png" alt="" width="24" height="24">Master Organizer</a>
    <nav>
      {menu}
      <button class="tema" type="button" hidden aria-label="{tema}" title="{tema}">{LUNA}{SOLE}</button>
    </nav>
  </div>
</header>

<main>
{corpo}
</main>

{piede}
</body>
</html>
"#
        ))
    }

    /// La pagina legale `quale` di una lingua.
    pub fn pagina_legale(&self, l: &Lingua, quale: Quale) -> Esito<String> {
        let (_, titolo) = l.legale.nome(quale);
        let mut corpo = Vec::new();
        let sezioni = if quale == Quale::Privacy { &l.legale.privacy } else { &l.legale.note };
        for (h, parti) in sezioni {
            corpo.push(format!("      <h2>{h}</h2>"));
            for p in parti {
                corpo.push(match p {
                    Parte::Elenco(x) => {
                        format!("      <ul>{}</ul>", x.iter().map(|x| format!("<li>{x}</li>")).collect::<String>())
                    }
                    Parte::Testo(p) => format!("      <p>{p}</p>"),
                });
            }
        }
        let agg = &l.legale.aggiornato;
        let quando = &l.legale.quando;
        // la pagina tradotta rimanda alla stessa pagina in italiano, non sempre alla privacy
        let file_it = match quale {
            Quale::Privacy => &self.testi.lingue.it.legale.privacy_file,
            Quale::Note => &self.testi.lingue.it.legale.note_file,
        };
        let fede = l.legale.fa_fede.replace("\"/privacy.html\"", &format!("\"/{file_it}\""));
        let fede = if fede.is_empty() { String::new() } else { format!("\n      <p class=\"requisiti\">{fede}</p>") };
        let corpo = corpo.join("\n");
        let corpo = format!(
            r#"  <article class="giro legale">
      <h1>{titolo}</h1>
      <p class="requisiti">{agg} {quando}</p>{fede}
{corpo}
  </article>"#
        );
        self.guscio(l, Dove::Legale(quale), &format!("{} · Master Organizer", escape(titolo)), "", &corpo)
    }

    /// La documentazione di una lingua: indice in alto, poi una sezione per voce. I testi sono
    /// nostri (testi.json e le traduzioni controllate): l'HTML ammesso passa com'e', come nelle legali.
    pub fn pagina_doc(&self, l: &Lingua) -> Esito<String> {
        let d = &l.doc;
        let mut indice = Vec::new();
        let mut corpo = Vec::new();
        for (i, (h, parti)) in d.sezioni.iter().enumerate() {
            let id = format!("s{}", i + 1);
            indice.push(format!("        <li><a href=\"#{id}\">{h}</a></li>"));
            corpo.push(format!("      <h2 id=\"{id}\">{h}</h2>"));
            for p in parti {
                corpo.push(match p {
                    Parte::Elenco(x) => {
                        format!("      <ul>{}</ul>", x.iter().map(|x| format!("<li>{x}</li>")).collect::<String>())
                    }
                    Parte::Testo(p) => format!("      <p>{p}</p>"),
                });
            }
        }
        let titolo = &d.titolo;
        let intro = &d.intro;
        let nome_indice = &d.indice;
        let indice = indice.join("\n");
        let corpo = corpo.join("\n");
        let corpo = format!(
            r#"  <article class="giro legale doc">
      <h1>{titolo}</h1>
      <p class="requisiti">{intro}</p>
      <nav class="indice" aria-label="{nome_indice}">
        <h2>{nome_indice}</h2>
        <ol>
{indice}
        </ol>
      </nav>
{corpo}
  </article>"#
        );
        self.guscio(l, Dove::Doc, &format!("{} · Master Organizer", escape(titolo)), "", &corpo)
    }

    /// I collegamenti alla stessa pagina nelle altre lingue, per i motori di ricerca.
    fn alternate(&self, file: &str) -> String {
        let mut righe: Vec<String> = self
            .lingue
            .iter()
            .map(|c| {
                let attr = lingue_sito::lingua(&c.codice).map_or("", |x| x.1);
                format!("<link rel=\"alternate\" hreflang=\"{attr}\" href=\"{SITO}/{}{file}\">", c.dir)
            })
            .collect();
        righe.push(format!("<link rel=\"alternate\" hreflang=\"x-default\" href=\"{SITO}/{file}\">"));
        righe.join("\n") + "\n"
    }

    /// La pagina principale di una lingua: presentazione e collegamenti alle altre pagine.
    pub fn pagina(&self, l: &Lingua) -> Esito<String> {
        let t = &l.pagina;
        let v = self.versione_attuale()?;
        let (_, mb, _) = self.dati_file(v)?;
        let peso = l.peso(mb);
        let righe = RIGHE
            .iter()
            .map(|(a, b)| {
                format!(
                    "              <tr><td><span class=\"spunta\"></span></td><td><span class=\"file\">{}</span></td><td><span class=\"file nuovo\">{}</span></td></tr>",
                    escape(a),
                    escape(b)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let carte = Self::voci_menu(l)
            .iter()
            .zip(&t.carte)
            .map(|((file, nome), testo)| {
                format!(
                    "        <a class=\"scheda\" href=\"{}{file}\">\n          <h3>{}</h3>\n          <p>{testo}</p>\n        </a>",
                    l.casa,
                    escape(nome)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let titolo = escape(&t.titolo);
        let descr = escape(&t.descr);
        let h1 = &t.h1;
        let intro = &t.intro;
        let azioni = self.azioni(l, v, &peso)?;
        let fin_alt = escape(&t.fin_alt);
        let fin_titolo = &t.fin_titolo;
        let (fs0, fs1, fs2) = (&t.fin_schede.0, &t.fin_schede.1, &t.fin_schede.2);
        let (c0, c1) = (&t.col.0, &t.col.1);
        let fin_piede = &t.fin_piede;
        let fin_bottone = &t.fin_bottone;
        let extra = format!(
            "<meta name=\"description\" content=\"{descr}\">\n<meta name=\"theme-color\" content=\"#f4f6f7\" media=\"(prefers-color-scheme: light)\">\n<meta name=\"theme-color\" content=\"#0e1114\" media=\"(prefers-color-scheme: dark)\">\n<link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\n{}",
            self.alternate("")
        );
        let corpo = format!(
            r#"  <div class="giro">
    <div class="apertura">
      <div>
        <h1>{h1}</h1>
        <p>{intro}</p>
        <div class="azioni">
          {azioni}
        </div>
      </div>
      <div class="anteprima" role="img" aria-label="{fin_alt}">
        <div class="finestra">
          <div class="barra-titolo"><img src="/icona.png" alt="" width="16" height="16">Master Organizer {v} · {fin_titolo}
            <span class="schede-finte"><span>{fs0}</span><span class="attiva">{fs1}</span><span>{fs2}</span></span>
          </div>
          <table>
            <thead><tr><th></th><th>{c0}</th><th>{c1}</th></tr></thead>
            <tbody>
{righe}
            </tbody>
          </table>
          <div class="piede-finestra"><span>{fin_piede}</span><span class="finto-bottone">{fin_bottone}</span></div>
        </div>
      </div>
    </div>
  </div>

  <section>
    <div class="giro">
      <div class="schede carte">
{carte}
      </div>
    </div>
  </section>"#
        );
        self.guscio(l, Dove::Casa, &titolo, &extra, &corpo)
    }

    /// Una delle [`PAGINE`] di una lingua.
    pub fn pagina_sezione(&self, l: &Lingua, file: &'static str) -> Esito<String> {
        let t = &l.pagina;
        let (titolo, corpo) = match file {
            "features.html" => (&t.nav.0, self.sezione_funzioni(l)),
            "security.html" => (&t.nav.1, Self::sezione_sicurezza(l)),
            "screenshots.html" => (&t.v_h2, Self::sezione_finestra(l)),
            "download.html" => (&t.nav.2, self.sezione_download(l)?),
            "howto.html" => (&t.u_h2, self.sezione_uso(l)?),
            "news.html" => (&t.n_h2, self.sezione_novita(l)),
            "opensource.html" => (&t.os_nav, Self::sezione_sorgente(l)),
            "donations.html" => (&t.don_nav, Self::sezione_donazioni(l)),
            "tests.html" => (&t.tst_nav, Self::sezione_collaudi(l)?),
            _ => return Err(format!("pagina sconosciuta: {file}")),
        };
        let titolo = format!("{} · Master Organizer", escape(titolo));
        self.guscio(l, Dove::Pagina(file), &titolo, &self.alternate(file), &corpo)
    }

    /// Una scheda per componente. Quelli arrivati dopo l'ultima versione pubblicata non si mostrano: l'elenco si
    /// allunga da solo col rilascio.
    fn schede_extra(t: &Pagina, versione: &str) -> String {
        let numeri = |v: &str| v.split('.').map(|x| x.parse().unwrap_or(0)).collect::<Vec<u32>>();
        EXTRA
            .iter()
            .zip(&t.extra_usi)
            .filter(|((_, _, _, da), _)| numeri(versione) >= numeri(da))
            .map(|((nome, sito, licenza, _), uso)| {
                let licenza = match *licenza {
                    "proprietary" => t.extra_lic.0.as_str(),
                    "" => t.extra_lic.1.as_str(),
                    x => x,
                };
                format!("        <div class=\"scheda\">\n          <h3><a href=\"{sito}\">{}</a></h3>\n          <p>{uso}</p>\n          <p>{licenza}</p>\n        </div>", escape(nome))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn sezione_funzioni(&self, l: &Lingua) -> String {
        let t = &l.pagina;
        let schede = t
            .schede
            .iter()
            .map(|(h, p)| format!("        <div class=\"scheda\">\n          <h3>{h}</h3>\n          <p>{p}</p>\n        </div>"))
            .collect::<Vec<_>>()
            .join("\n");
        let f_h2 = &t.f_h2;
        let f_sotto = &t.f_sotto;
        let (p0, p1) = (&t.prog.0, &t.prog.1);
        let (e_h2, e_sotto) = (&t.extra_h2, &t.extra_sotto);
        let extra = Self::schede_extra(t, self.versione_attuale().unwrap_or_default());
        format!(
            r#"  <section id="funzioni">
    <div class="giro">
      <h2>{f_h2}</h2>
      <p class="sotto">{f_sotto}</p>
      <div class="schede">
        <div class="scheda larga">
          <div>
            <h3>{p0}</h3>
            <p>{p1}</p>
          </div>
<pre class="codice">{{ <span class="chiave">"programmi"</span>: [
  {{ <span class="chiave">"id"</span>: <span class="valore">"7zip.7zip"</span> }},
  {{ <span class="chiave">"id"</span>: <span class="valore">"VideoLAN.VLC"</span> }},
  {{ <span class="chiave">"id"</span>: <span class="valore">"Mozilla.Firefox"</span> }}
] }}</pre>
        </div>
{schede}
      </div>
    </div>
  </section>

  <section id="extra">
    <div class="giro">
      <h2>{e_h2}</h2>
      <p class="sotto">{e_sotto}</p>
      <div class="schede">
{extra}
      </div>
    </div>
  </section>"#
        )
    }

    fn sezione_sicurezza(l: &Lingua) -> String {
        let t = &l.pagina;
        let regole = t
            .regole
            .iter()
            .map(|(h, p)| format!("        <li><strong>{h}</strong><span>{p}</span></li>"))
            .collect::<Vec<_>>()
            .join("\n");
        let s_h2 = &t.s_h2;
        let s_sotto = &t.s_sotto;
        format!(
            r#"  <section id="sicurezza">
    <div class="giro">
      <h2>{s_h2}</h2>
      <p class="sotto">{s_sotto}</p>
      <ul class="regole">
{regole}
      </ul>
    </div>
  </section>"#
        )
    }

    /// Le schermate vere (`/img/<nome>-chiaro.webp` e `-scuro`), ognuna con la sua didascalia.
    fn sezione_finestra(l: &Lingua) -> String {
        let t = &l.pagina;
        let figura = |nome: &str, didascalia: &str| {
            let alt = escape(didascalia);
            let immagine = |tema: &str, classe: &str| {
                format!(
                    "<a class=\"{classe}\" href=\"/img/{nome}-{tema}.webp\"><img src=\"/img/{nome}-{tema}.webp\" width=\"1200\" height=\"760\" alt=\"{alt}\" loading=\"lazy\"></a>"
                )
            };
            format!(
                "        <figure>\n          {}\n          {}\n          <figcaption>{didascalia}</figcaption>\n        </figure>",
                immagine("chiaro", "solo-chiaro"),
                immagine("scuro", "solo-scuro")
            )
        };
        let mut figure = Vec::new();
        let rinomina = t.cap.first().map(String::as_str).unwrap_or_default();
        figure.push(figura("rinomina-vetro", rinomina));
        let inizio = |nome: &str, aspetto: &str| {
            t.cap.get(2).map(|modello| figura(&format!("home-{nome}"), &formatta(modello, &[("a", aspetto)])))
        };
        let mut aspetti = ASPETTI.iter().zip(&t.aspetti);
        figure.extend(aspetti.next().and_then(|(nome, aspetto)| inizio(nome, aspetto)));
        for (nome, testo) in FOTO_SEZIONI.iter().zip(&t.sezioni_cap) {
            figure.push(figura(&format!("{nome}-vetro"), testo));
            // la mappa del disco sta nel menu fra Spazio e Analisi
            if *nome == "spazio" {
                figure.extend(t.cap.get(1).map(|testo| figura("disco-vetro", testo)));
            }
        }
        figure.extend(aspetti.filter_map(|(nome, aspetto)| inizio(nome, aspetto)));
        let figure = figure.join("\n");
        let v_h2 = &t.v_h2;
        let v_sotto = &t.v_sotto;
        format!(
            r#"  <section id="finestra">
    <div class="giro">
      <h2>{v_h2}</h2>
      <p class="sotto">{v_sotto}</p>
      <div class="galleria">
{figure}
      </div>
    </div>
  </section>"#
        )
    }

    fn sezione_download(&self, l: &Lingua) -> Esito<String> {
        let t = &l.pagina;
        let v = self.versione_attuale()?;
        // sul sito si scarica solo l'ultima versione (owner 11/12/2026): le novita' delle vecchie restano sotto.
        // Windows: installatore e portatile, in griglia come le altre schede (owner 12/12).
        let (fn_, mbv, sha) = self.dati_file(v)?;
        let mut voci_win = String::new();
        if let Some(riga) = self.riga_setup(l, v)? {
            voci_win.push_str(&riga);
        }
        voci_win.push_str(&self.voce(l, &fn_, &t.d_per.exe, mbv, &sha));
        let scheda_win = Self::scheda_os("windows", "Windows", &t.d_sotto, &voci_win);
        let (scheda_linux, note_linux) = self.blocco_linux(l, v)?;
        let (scheda_mac, note_mac) = self.blocco_mac(l, v)?;
        let (scheda_android, note_android) = self.blocco_android(l)?;
        let d_h2 = &t.d_h2;
        let d_github = &t.d_github;
        let d_conto = &t.d_conto;
        let req = &t.req;
        let avv_t = &t.avv_t;
        let avv = formatta(&t.avv, &[("f", &fn_)]);
        Ok(format!(
            r#"  <section id="download">
    <div class="giro">
      {LOGHI_OS}
      <h2>{d_h2}</h2>
      <p class="sotto conto" data-conto hidden><strong></strong> {d_conto}</p>
      <div class="griglia-os">
{scheda_win}{scheda_linux}{scheda_mac}{scheda_android}      </div>
      <p class="altro"><a href="{REPO_GITHUB}/releases/latest" rel="noopener">{d_github}</a></p>
      <p class="requisiti">{req}</p>
      <div class="avviso">
        <strong>{avv_t}</strong>
        {avv}
      </div>
{note_linux}{note_mac}{note_android}    </div>
  </section>"#
        ))
    }

    /// Gli indirizzi di [`organizer_core::DONAZIONI`]; il pulsante «Copia» compare solo con
    /// JavaScript (lo accende anima.js), l'indirizzo si puo' sempre selezionare a mano.
    fn sezione_donazioni(l: &Lingua) -> String {
        let t = &l.pagina;
        let copia = escape(&t.don_copia);
        let copiato = escape(&t.don_copiato);
        let righe: String = organizer_core::DONAZIONI
            .iter()
            .map(|(moneta, rete, indirizzo)| {
                format!(
                    "        <li class=\"dono\"><strong>{moneta} · {rete}</strong><code>{indirizzo}</code><button class=\"bottone\" type=\"button\" hidden data-copia=\"{indirizzo}\" data-copiato=\"{copiato}\">{copia}</button></li>\n"
                )
            })
            .collect();
        format!(
            r#"  <section id="donazioni">
    <div class="giro">
      <h2>{}</h2>
      <p class="sotto">{}</p>
      <ul class="doni">
{righe}      </ul>
      <div class="avviso">{}</div>
    </div>
  </section>"#,
            t.don_nav, t.don_sotto, t.don_avv
        )
    }

    /// La lista dei collaudi (`collaudi.json`): tre stati, scritti a parole e con un segno, mai col
    /// solo colore. Le voci sono in italiano e in inglese; le altre lingue leggono l'inglese.
    fn sezione_collaudi(l: &Lingua) -> Esito<String> {
        let t = &l.pagina;
        let dati: serde_json::Value = serde_json::from_str(COLLAUDI).map_err(|e| format!("collaudi.json: {e}"))?;
        let lingua = if l.codice == "it" { "it" } else { "en" };
        let testo = |v: &serde_json::Value| escape(v[lingua].as_str().unwrap_or_default());
        let etichetta = |s: &str| match s {
            "f" => ("fatto", "\u{2611}", &t.tst_fatto),
            "p" => ("parziale", "\u{25D0}", &t.tst_parziale),
            _ => ("da-fare", "\u{2610}", &t.tst_da_fare),
        };
        let gruppi = |v: &serde_json::Value| v["gruppi"].as_array().cloned().unwrap_or_default();
        let voci = |g: &serde_json::Value| g["voci"].as_array().cloned().unwrap_or_default();
        let riepilogo = |gruppi: &[serde_json::Value]| {
            let conto = |s: &str| gruppi.iter().flat_map(voci).filter(|v| v["s"] == s).count();
            format!(
                "{} {} \u{b7} {} {} \u{b7} {} {}",
                conto("f"),
                escape(&t.tst_fatto),
                conto("p"),
                escape(&t.tst_parziale),
                conto("d"),
                escape(&t.tst_da_fare)
            )
        };
        // `quota`: quanti fatti su quanti (non serve dove il gruppo e' gia' diviso per stato)
        let elenco = |gruppi: &[serde_json::Value], quota: bool| {
            let mut corpo = String::new();
            for g in gruppi {
                let voci = voci(g);
                let fatte = voci.iter().filter(|x| x["s"] == "f").count();
                let conta = if quota { format!("{fatte}/{}", voci.len()) } else { voci.len().to_string() };
                corpo.push_str(&format!("      <h3>{} <span class=\"conta\">{conta}</span></h3>\n      <ul class=\"collaudi\">\n", testo(&g["titolo"])));
                for v in &voci {
                    let (classe, segno, nome) = etichetta(v["s"].as_str().unwrap_or("d"));
                    corpo.push_str(&format!(
                        "        <li class=\"{classe}\"><span class=\"segno\" aria-hidden=\"true\">{segno}</span><span class=\"stato\">{}</span><span class=\"voce\">{}</span></li>\n",
                        escape(nome),
                        testo(v)
                    ));
                }
                corpo.push_str("      </ul>\n");
            }
            corpo
        };
        let arrivo = &dati["in_arrivo"];
        let (usciti, nuovi) = (gruppi(&dati), gruppi(arrivo));
        let in_arrivo = if nuovi.is_empty() {
            String::new()
        } else {
            format!(
                "      <h2 id=\"in-arrivo\">{}</h2>\n      <p class=\"sotto\">{}</p>\n      <p class=\"riepilogo-collaudi\"><strong>{}</strong></p>\n{}      <h2 id=\"usciti\">{}</h2>\n",
                testo(&arrivo["titolo"]),
                testo(&arrivo["sotto"]),
                riepilogo(&nuovi),
                elenco(&nuovi, false),
                testo(&arrivo["uscito"])
            )
        };
        let (riepilogo, corpo) = (riepilogo(&usciti), elenco(&usciti, true));
        let agg = dati["aggiornato"].as_str().unwrap_or_default();
        let nota_lingue = if lingua == "it" { String::new() } else { format!("      <p class=\"requisiti\">{}</p>\n", t.tst_lingue) };
        Ok(format!(
            r#"  <section id="collaudi">
    <div class="giro">
      <h2>{}</h2>
      <p class="sotto">{}</p>
      <p class="riepilogo-collaudi">{} {agg}</p>
{nota_lingue}{in_arrivo}      <p class="riepilogo-collaudi"><strong>{riepilogo}</strong></p>
{corpo}    </div>
  </section>"#,
            t.tst_nav, t.tst_sotto, t.tst_agg
        ))
    }

    fn sezione_uso(&self, l: &Lingua) -> Esito<String> {
        let t = &l.pagina;
        let (f, ..) = self.dati_file(self.versione_attuale()?)?;
        let passi = t
            .passi
            .iter()
            .map(|p| format!("        <li>{}</li>", formatta(p, &[("f", &f)])))
            .collect::<Vec<_>>()
            .join("\n");
        let u_h2 = &t.u_h2;
        let u_sotto = &t.u_sotto;
        let u_dopo = &t.u_dopo;
        Ok(format!(
            r#"  <section id="uso">
    <div class="giro">
      <h2>{u_h2}</h2>
      <p class="sotto">{u_sotto}</p>
      <ol class="passi">
{passi}
      </ol>
      <p class="sotto dopo">{u_dopo}</p>
    </div>
  </section>"#
        ))
    }

    fn sezione_novita(&self, l: &Lingua) -> String {
        let mut novita = Vec::new();
        for ver in &self.testi.versioni {
            let righe = l.novita.get(&ver.versione).map(Vec::as_slice).unwrap_or(&[]);
            let voci: Vec<String> = righe.iter().map(|x| format!("        <li>{}</li>", escape(x))).collect();
            let aperta = if ver.versione == self.testi.versioni[0].versione { " open" } else { "" };
            novita.push(format!(
                "      <details class=\"ver\"{aperta}><summary><h3>{} · {}</h3></summary>\n      <ul>\n{}\n      </ul></details>",
                ver.versione,
                self.data(&ver.data, &l.codice),
                voci.join("\n")
            ));
        }
        let novita = novita.join("\n");
        let n_h2 = &l.pagina.n_h2;
        format!(
            r#"  <section id="novita" class="novita">
    <div class="giro">
      <h2>{n_h2}</h2>
{novita}
    </div>
  </section>"#
        )
    }

    fn sezione_sorgente(l: &Lingua) -> String {
        let os_h2 = &l.pagina.os_h2;
        let os_p: String = l.pagina.os_p.iter().map(|x| format!("<p class=\"sotto\">{x}</p>")).collect();
        format!(
            r#"  <section id="opensource">
    <div class="giro">
      <h2>{os_h2}</h2>
      {os_p}
    </div>
  </section>"#
        )
    }

    /// Quello che il programma legge per l'avviso: l'ultima versione e le impronte dei file da scaricare.
    pub fn versione_json(&self) -> Esito<String> {
        let v = self.versione_attuale()?;
        let mut sha = Map::new();
        sha.insert("windows".into(), Value::String(self.dati_file(v)?.2));
        for (tipo, _, _, s) in self.file_linux(v)? {
            if tipo == "bin" {
                sha.insert("linux".into(), Value::String(s));
            }
        }
        for (tipo, _, _, s) in self.file_mac(v)? {
            let chiave = if tipo == "arm" { "mac-arm64" } else { "mac-x86_64" };
            sha.insert(chiave.into(), Value::String(s));
        }
        let firme = self.firme(v)?;
        let mut dati = if firme.is_empty() {
            json!({"versione": v, "sha256": sha})
        } else {
            json!({"versione": v, "sha256": sha, "firme": firme})
        };
        // le prime novita' della versione (owner 19/12/2026): il programma le mostra nell'avviso,
        // e se sono di piu' mette il link alla pagina della versione su GitHub
        if let (Some(n), Some(d)) = (self.testi.versioni.first(), dati.as_object_mut()) {
            let parte = |voci: &[String]| json!({"voci": voci.iter().take(NOVITA_NELL_AVVISO).collect::<Vec<_>>(), "totale": voci.len()});
            d.insert("novita".into(), json!({"it": parte(&n.it), "en": parte(&n.en)}));
        }
        // json.dumps(indent=1) con ensure_ascii: le impronte sono gia' ASCII (lette come tali)
        let testo = lingue_sito::json_python(&dati);
        Ok(testo.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{:04x}", c as u32) }).collect())
    }

    /// Le firme Ed25519 dei file per l'aggiornamento dal programma {tipo: firma in esadecimale}:
    /// ogni `<file>.firma` accanto al file (lo scrive `xtask firma file`). Un file senza firma
    /// non compare: quel tipo di installazione non si aggiorna da solo, si apre la pagina.
    pub fn firme(&self, v: &str) -> Esito<Map<String, Value>> {
        let tipi = [
            ("windows-setup", self.nome_file(v, "-setup.exe", "-setup.exe")),
            ("windows-portatile", self.nome_portatile(v)),
            ("linux-appimage", self.nome_file(v, "-x86_64.AppImage", "-x86_64.AppImage")),
            ("linux-binario", self.nome_file(v, "-linux-x86_64", "-linux-x86_64")),
            ("linux-deb", format!("organizer_{v}_amd64.deb")),
            ("linux-arch", format!("organizer-{v}-1-x86_64.pkg.tar.zst")),
            ("linux-rpm", format!("organizer-{v}-1.x86_64.rpm")),
            ("mac-arm64", self.nome_file(v, "-macos-arm64.dmg", "-macos-arm64.dmg")),
            ("mac-x86_64", self.nome_file(v, "-macos-x86_64.dmg", "-macos-x86_64.dmg")),
        ];
        let mut out = Map::new();
        for (tipo, nome) in tipi {
            let f = self.file(&format!("{nome}.firma"));
            if !f.exists() || !self.file(&nome).exists() {
                continue;
            }
            let firma = leggi_sha(&f)?;
            if firma.len() != 128 || !firma.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(format!("{}: firma non valida", f.display()));
            }
            out.insert(tipo.into(), Value::String(firma));
        }
        Ok(out)
    }

    /// Scrive versione.json, e per ogni lingua index.html e le due pagine legali, sotto `uscita`.
    /// `scritto(percorso)` e' chiamato dopo ogni file. Ritorna l'elenco dei file scritti.
    pub fn genera(&self, uscita: &Path, scritto: &mut dyn FnMut(&Path)) -> Esito<Vec<PathBuf>> {
        let mut fatti = Vec::new();
        fs::create_dir_all(uscita).map_err(|e| format!("{}: {e}", uscita.display()))?;
        let mut metti = |p: PathBuf, testo: &str, fatti: &mut Vec<PathBuf>| -> Esito<()> {
            scrivi_file(&p, testo.as_bytes()).map_err(|e| format!("{}: {e}", p.display()))?;
            scritto(&p);
            fatti.push(p);
            Ok(())
        };
        metti(uscita.join("versione.json"), &self.versione_json()?, &mut fatti)?;
        if let Some(apk) = self.apk_json()? {
            metti(uscita.join("apk.json"), &apk, &mut fatti)?;
        }
        for l in &self.lingue {
            let cartella =
                if l.dir.is_empty() { uscita.to_path_buf() } else { uscita.join(l.dir.trim_end_matches('/')) };
            fs::create_dir_all(&cartella).map_err(|e| format!("{}: {e}", cartella.display()))?;
            metti(cartella.join("index.html"), &self.pagina(l)?, &mut fatti)?;
            for q in QUALI {
                metti(cartella.join(l.legale.nome(q).0), &self.pagina_legale(l, q)?, &mut fatti)?;
            }
            metti(cartella.join(FILE_DOC), &self.pagina_doc(l)?, &mut fatti)?;
            for file in PAGINE {
                metti(cartella.join(file), &self.pagina_sezione(l, file)?, &mut fatti)?;
            }
        }
        Ok(fatti)
    }
}

// ---------------------------------------------------------------------------------------------
// Attrezzi
// ---------------------------------------------------------------------------------------------

/// `html.escape(s)` di Python (anche le virgolette).
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// I loghi dei sistemi per le righe dei download, scritti una volta sola nella pagina.
/// Linux e Apple: Simple Icons (CC0); Windows: quattro quadrati; Android: un telefono qualunque
/// (forma nostra, nessun marchio).
const LOGHI_OS: &str = r##"<svg width="0" height="0" class="loghi-os" aria-hidden="true"><symbol id="os-android" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M7.5 1h9A2.5 2.5 0 0 1 19 3.5v17a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 5 20.5v-17A2.5 2.5 0 0 1 7.5 1zM7 4v14h10V4zm5 15.2a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4z"/></symbol><symbol id="os-windows" viewBox="0 0 24 24"><path d="M0 0h11.4v11.4H0zm12.6 0H24v11.4H12.6zM0 12.6h11.4V24H0zm12.6 0H24V24H12.6z"/></symbol><symbol id="os-linux" viewBox="0 0 24 24"><path d="M12.504 0c-.155 0-.315.008-.48.021-4.226.333-3.105 4.807-3.17 6.298-.076 1.092-.3 1.953-1.05 3.02-.885 1.051-2.127 2.75-2.716 4.521-.278.832-.41 1.684-.287 2.489a.424.424 0 00-.11.135c-.26.268-.45.6-.663.839-.199.199-.485.267-.797.4-.313.136-.658.269-.864.68-.09.189-.136.394-.132.602 0 .199.027.4.055.536.058.399.116.728.04.97-.249.68-.28 1.145-.106 1.484.174.334.535.47.94.601.81.2 1.91.135 2.774.6.926.466 1.866.67 2.616.47.526-.116.97-.464 1.208-.946.587-.003 1.23-.269 2.26-.334.699-.058 1.574.267 2.577.2.025.134.063.198.114.333l.003.003c.391.778 1.113 1.132 1.884 1.071.771-.06 1.592-.536 2.257-1.306.631-.765 1.683-1.084 2.378-1.503.348-.199.629-.469.649-.853.023-.4-.2-.811-.714-1.376v-.097l-.003-.003c-.17-.2-.25-.535-.338-.926-.085-.401-.182-.786-.492-1.046h-.003c-.059-.054-.123-.067-.188-.135a.357.357 0 00-.19-.064c.431-1.278.264-2.55-.173-3.694-.533-1.41-1.465-2.638-2.175-3.483-.796-1.005-1.576-1.957-1.56-3.368.026-2.152.236-6.133-3.544-6.139zm.529 3.405h.013c.213 0 .396.062.584.198.19.135.33.332.438.533.105.259.158.459.166.724 0-.02.006-.04.006-.06v.105a.086.086 0 01-.004-.021l-.004-.024a1.807 1.807 0 01-.15.706.953.953 0 01-.213.335.71.71 0 00-.088-.042c-.104-.045-.198-.064-.284-.133a1.312 1.312 0 00-.22-.066c.05-.06.146-.133.183-.198.053-.128.082-.264.088-.402v-.02a1.21 1.21 0 00-.061-.4c-.045-.134-.101-.2-.183-.333-.084-.066-.167-.132-.267-.132h-.016c-.093 0-.176.03-.262.132a.8.8 0 00-.205.334 1.18 1.18 0 00-.09.4v.019c.002.089.008.179.02.267-.193-.067-.438-.135-.607-.202a1.635 1.635 0 01-.018-.2v-.02a1.772 1.772 0 01.15-.768c.082-.22.232-.406.43-.533a.985.985 0 01.594-.2zm-2.962.059h.036c.142 0 .27.048.399.135.146.129.264.288.344.465.09.199.14.4.153.667v.004c.007.134.006.2-.002.266v.08c-.03.007-.056.018-.083.024-.152.055-.274.135-.393.2.012-.09.013-.18.003-.267v-.015c-.012-.133-.04-.2-.082-.333a.613.613 0 00-.166-.267.248.248 0 00-.183-.064h-.021c-.071.006-.13.04-.186.132a.552.552 0 00-.12.27.944.944 0 00-.023.33v.015c.012.135.037.2.08.334.046.134.098.2.166.268.01.009.02.018.034.024-.07.057-.117.07-.176.136a.304.304 0 01-.131.068 2.62 2.62 0 01-.275-.402 1.772 1.772 0 01-.155-.667 1.759 1.759 0 01.08-.668 1.43 1.43 0 01.283-.535c.128-.133.26-.2.418-.2zm1.37 1.706c.332 0 .733.065 1.216.399.293.2.523.269 1.052.468h.003c.255.136.405.266.478.399v-.131a.571.571 0 01.016.47c-.123.31-.516.643-1.063.842v.002c-.268.135-.501.333-.775.465-.276.135-.588.292-1.012.267a1.139 1.139 0 01-.448-.067 3.566 3.566 0 01-.322-.198c-.195-.135-.363-.332-.612-.465v-.005h-.005c-.4-.246-.616-.512-.686-.71-.07-.268-.005-.47.193-.6.224-.135.38-.271.483-.336.104-.074.143-.102.176-.131h.002v-.003c.169-.202.436-.47.839-.601.139-.036.294-.065.466-.065zm2.8 2.142c.358 1.417 1.196 3.475 1.735 4.473.286.534.855 1.659 1.102 3.024.156-.005.33.018.513.064.646-1.671-.546-3.467-1.089-3.966-.22-.2-.232-.335-.123-.335.59.534 1.365 1.572 1.646 2.757.13.535.16 1.104.021 1.67.067.028.135.06.205.067 1.032.534 1.413.938 1.23 1.537v-.043c-.06-.003-.12 0-.18 0h-.016c.151-.467-.182-.825-1.065-1.224-.915-.4-1.646-.336-1.77.465-.008.043-.013.066-.018.135-.068.023-.139.053-.209.064-.43.268-.662.669-.793 1.187-.13.533-.17 1.156-.205 1.869v.003c-.02.334-.17.838-.319 1.35-1.5 1.072-3.58 1.538-5.348.334a2.645 2.645 0 00-.402-.533 1.45 1.45 0 00-.275-.333c.182 0 .338-.03.465-.067a.615.615 0 00.314-.334c.108-.267 0-.697-.345-1.163-.345-.467-.931-.995-1.788-1.521-.63-.4-.986-.87-1.15-1.396-.165-.534-.143-1.085-.015-1.645.245-1.07.873-2.11 1.274-2.763.107-.065.037.135-.408.974-.396.751-1.14 2.497-.122 3.854a8.123 8.123 0 01.647-2.876c.564-1.278 1.743-3.504 1.836-5.268.048.036.217.135.289.202.218.133.38.333.59.465.21.201.477.335.876.335.039.003.075.006.11.006.412 0 .73-.134.997-.268.29-.134.52-.334.74-.4h.005c.467-.135.835-.402 1.044-.7zm2.185 8.958c.037.6.343 1.245.882 1.377.588.134 1.434-.333 1.791-.765l.211-.01c.315-.007.577.01.847.268l.003.003c.208.199.305.53.391.876.085.4.154.78.409 1.066.486.527.645.906.636 1.14l.003-.007v.018l-.003-.012c-.015.262-.185.396-.498.595-.63.401-1.746.712-2.457 1.57-.618.737-1.37 1.14-2.036 1.191-.664.053-1.237-.2-1.574-.898l-.005-.003c-.21-.4-.12-1.025.056-1.69.176-.668.428-1.344.463-1.897.037-.714.076-1.335.195-1.814.12-.465.308-.797.641-.984l.045-.022zm-10.814.049h.01c.053 0 .105.005.157.014.376.055.706.333 1.023.752l.91 1.664.003.003c.243.533.754 1.064 1.189 1.637.434.598.77 1.131.729 1.57v.006c-.057.744-.48 1.148-1.125 1.294-.645.135-1.52.002-2.395-.464-.968-.536-2.118-.469-2.857-.602-.369-.066-.61-.2-.723-.4-.11-.2-.113-.602.123-1.23v-.004l.002-.003c.117-.334.03-.752-.027-1.118-.055-.401-.083-.71.043-.94.16-.334.396-.4.69-.533.294-.135.64-.202.915-.47h.002v-.002c.256-.268.445-.601.668-.838.19-.201.38-.336.663-.336zm7.159-9.074c-.435.201-.945.535-1.488.535-.542 0-.97-.267-1.28-.466-.154-.134-.28-.268-.373-.335-.164-.134-.144-.333-.074-.333.109.016.129.134.199.2.096.066.215.2.36.333.292.2.68.467 1.167.467.485 0 1.053-.267 1.398-.466.195-.135.445-.334.648-.467.156-.136.149-.267.279-.267.128.016.034.134-.147.332a8.097 8.097 0 01-.69.468zm-1.082-1.583V5.64c-.006-.02.013-.042.029-.05.074-.043.18-.027.26.004.063 0 .16.067.15.135-.006.049-.085.066-.135.066-.055 0-.092-.043-.141-.068-.052-.018-.146-.008-.163-.065zm-.551 0c-.02.058-.113.049-.166.066-.047.025-.086.068-.14.068-.05 0-.13-.02-.136-.068-.01-.066.088-.133.15-.133.08-.031.184-.047.259-.005.019.009.036.03.03.05v.02h.003z"/></symbol><symbol id="os-apple" viewBox="0 0 24 24"><path d="M12.152 6.896c-.948 0-2.415-1.078-3.96-1.04-2.04.027-3.91 1.183-4.961 3.014-2.117 3.675-.546 9.103 1.519 12.09 1.013 1.454 2.208 3.09 3.792 3.039 1.52-.065 2.09-.987 3.935-.987 1.831 0 2.35.987 3.96.948 1.637-.026 2.676-1.48 3.676-2.948 1.156-1.688 1.636-3.325 1.662-3.415-.039-.013-3.182-1.221-3.22-4.857-.026-3.04 2.48-4.494 2.597-4.559-1.429-2.09-3.623-2.324-4.39-2.376-2-.156-3.675 1.09-4.61 1.09zM15.53 3.83c.843-1.012 1.4-2.427 1.245-3.83-1.207.052-2.662.805-3.532 1.818-.78.896-1.454 2.338-1.273 3.714 1.338.104 2.715-.688 3.559-1.701"/></symbol></svg>"##;

/// `testo.format(nome=valore, ...)` per i segnaposto «{x}» dei testi (gli unici ammessi dal controllo).
pub fn formatta(testo: &str, valori: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(testo.len());
    let mut resto = testo;
    while let Some(i) = resto.find('{') {
        out.push_str(resto.get(..i).unwrap_or(""));
        let dopo = resto.get(i..).unwrap_or("");
        let chiave = dopo.get(1..).and_then(|r| r.find('}').map(|j| r.get(..j).unwrap_or("")));
        match chiave.and_then(|k| valori.iter().find(|(n, _)| *n == k).map(|(_, v)| (k, *v))) {
            Some((k, v)) => {
                out.push_str(v);
                resto = dopo.get(k.len() + 2..).unwrap_or("");
            }
            None => {
                out.push('{');
                resto = dopo.get(1..).unwrap_or("");
            }
        }
    }
    out.push_str(resto);
    out
}

/// La prima parola del file .sha256 (letto come ASCII).
fn leggi_sha(f: &Path) -> Esito<String> {
    let byte = fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
    if !byte.is_ascii() {
        return Err(format!("{}: non e' testo ASCII", f.display()));
    }
    let testo = String::from_utf8_lossy(&byte);
    testo
        .split(lingue_sito::spazio_py)
        .find(|p| !p.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{}: impronta vuota", f.display()))
}

fn megabyte(f: &Path) -> Esito<f64> {
    let m = fs::metadata(f).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(m.len() as f64 / 1_048_576.0)
}

/// Scrive un file NOSTRO del sito (pagine, versione.json, cataloghi da tradurre): file temporaneo
/// accanto e sostituzione, cosi' chi legge non vede mai una pagina a meta'.
pub fn scrivi_file(p: &Path, dati: &[u8]) -> std::io::Result<()> {
    let nome = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = p.with_file_name(format!(".{nome}.{}.tmp", std::process::id()));
    let esito = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(dati)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, p)
    })();
    if esito.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    esito
}

#[cfg(test)]
mod prove_extra {
    use super::*;

    /// ANR compare fra i componenti extra solo da quando c'e' una versione pubblicata che lo usa.
    #[test]
    fn i_componenti_nuovi_compaiono_col_rilascio() {
        let sito = Sito::carica(Path::new("nessuna"), Path::new("vuota")).unwrap();
        for codice in ["it", "en"] {
            let pagina = &sito.lingua(codice).unwrap().pagina;
            assert_eq!(pagina.extra_usi.len(), EXTRA.len(), "{codice}");
            let prima = Sito::schede_extra(pagina, "0.31.0");
            assert!(prima.contains("OptiScaler") && !prima.contains("apex-compute"), "{codice}");
            assert!(Sito::schede_extra(pagina, "0.32.0").contains("apex-compute"), "{codice}");
        }
    }
}
