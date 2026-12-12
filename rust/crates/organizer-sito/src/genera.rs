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
    pub os_p: Vec<String>,
    pub l_vecchia: String,
    pub d_github: String,
    /// una riga per pagina, nell'ordine di [`PAGINE`] piu' la documentazione
    pub carte: Vec<String>,
    /// didascalie: Rinomina, Disco, Inizio (con `{a}` = aspetto)
    pub cap: Vec<String>,
    /// i sette aspetti del programma, nell'ordine di [`ASPETTI`]
    pub aspetti: Vec<String>,
    /// «sezione: cosa fa» nell'ordine di [`FOTO_SEZIONI`]
    pub sezioni_cap: Vec<String>,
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
const VERSIONE_STILE: usize = include_bytes!("../../../../sito/pubblico/stile.css").len()
    + include_bytes!("../../../../sito/pubblico/anima.js").len();

/// Le pagine del sito oltre alla principale, alla documentazione e alle legali.
pub const PAGINE: [&str; 7] = [
    "features.html",
    "security.html",
    "screenshots.html",
    "download.html",
    "howto.html",
    "news.html",
    "opensource.html",
];

/// I nomi nei file delle schermate delle sezioni, nell'ordine del menu (Rinomina e Disco a parte).
const FOTO_SEZIONI: [&str; 22] = [
    "duplicati", "sposta", "pulizia", "integrita", "impronte", "archivi", "nomi", "confronto", "spazio", "analisi", "osserva",
    "pianifica", "media", "tag", "immagini", "video", "audio", "pdf", "programmi", "installati", "registro", "impostazioni",
];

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
    fn voce(&self, l: &Lingua, nome: &str, per: &str, mb: f64, sha: &str) -> String {
        format!(
            "          <li class=\"voce\"><div class=\"v-info\"><strong>{per}</strong><span class=\"file\">{nome}</span><span class=\"v-peso\">{}</span></div><a class=\"bottone\" href=\"/download/{nome}\" download>{}</a><details class=\"v-sha\"><summary>SHA-256</summary><code class=\"impronta\">{sha}</code></details></li>\n",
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
        let scheda = Self::scheda_os("linux", &t.l_h3, &t.l_sotto, &righe);
        let note = format!(
            r#"{vecchia}      <p class="requisiti">{l_cmd_t}</p>
      <ul class="comandi">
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
        let titoli = [&t.nav.0, &t.nav.1, &t.v_h2, &t.nav.2, &t.u_h2, &t.n_h2, &t.os_nav];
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
            _ => return Err(format!("pagina sconosciuta: {file}")),
        };
        let titolo = format!("{} · Master Organizer", escape(titolo));
        self.guscio(l, Dove::Pagina(file), &titolo, &self.alternate(file), &corpo)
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
        let d_h2 = &t.d_h2;
        let d_github = &t.d_github;
        let req = &t.req;
        let avv_t = &t.avv_t;
        let avv = formatta(&t.avv, &[("f", &fn_)]);
        Ok(format!(
            r#"  <section id="download">
    <div class="giro">
      <h2>{d_h2}</h2>
      <div class="griglia-os">
{scheda_win}{scheda_linux}{scheda_mac}      </div>
      <p class="altro"><a href="{REPO_GITHUB}/releases/latest" rel="noopener">{d_github}</a></p>
      <p class="requisiti">{req}</p>
      <div class="avviso">
        <strong>{avv_t}</strong>
        {avv}
      </div>
{note_linux}{note_mac}    </div>
  </section>"#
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
        let dati = if firme.is_empty() {
            json!({"versione": v, "sha256": sha})
        } else {
            json!({"versione": v, "sha256": sha, "firme": firme})
        };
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
