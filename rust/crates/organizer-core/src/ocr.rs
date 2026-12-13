// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! PDF ricercabili: legge le scansioni con Tesseract (OCR, tutto sul computer) e mette sopra le
//! pagine uno strato di testo invisibile, da cercare e copiare. Le pagine restano identiche.
//!
//! - PDF: si leggono solo le pagine senza testo (Ghostscript le disegna, Tesseract le legge).
//! - Foto di documenti (JPG, PNG, TIFF...): diventano un PDF con sotto il testo.
//! - Sempre un file nuovo accanto (`nome_ocr.pdf`): l'originale non si tocca.
//! - I documenti non escono dal computer. In rete si va solo per scaricare una lingua di
//!   Tesseract, quando lo si chiede: da GitHub, con impronta fissa.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lopdf::Document;
use sha1::{Digest, Sha1};

use crate::base::{Avanzamento, Errore, Esito, Ferma, nome_provvisorio, radice, suffisso_minuscolo, testo};
use crate::esterni::Esterno;
use crate::lingua::{t, tf};
use crate::pdf_cbz::{self, sopra};
use crate::processo::{self, Opzioni};
use crate::rete::{self, Richiesta};
use crate::{ambiente, sicuro};

/// Tesseract.
pub static TESSERACT: Esterno = Esterno {
    nome: "Tesseract",
    id_winget: "tesseract-ocr.tesseract",
    brew: "tesseract",
    apt: "tesseract-ocr",
    pacman: "tesseract",
    rpm: "tesseract",
};

/// Le immagini che diventano un PDF.
pub const IMMAGINI: &[&str] = &[".jpg", ".jpeg", ".png", ".tif", ".tiff", ".bmp"];
/// Tempo massimo per una pagina.
const ATTESA: Duration = Duration::from_secs(300);
/// Da qui vengono i file delle lingue (versione fissa).
const FONTE: &str = "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/4.1.0";

/// Le lingue che si possono scaricare: (codice di Tesseract, impronta git del file, byte,
/// nome). L'impronta e' quella del file nella versione 4.1.0: un file diverso si butta.
pub const LINGUE: [(&str, &str, u64, &str); 27] = [
    ("bul", "1e65588d127d918ef3ba95b785b446f15827d60f", 1_675_212, "Български"),
    ("ces", "dd6fc79a62f9fcd1c7c6da06b31bb4fdb10dc173", 3_795_684, "Čeština"),
    ("chi_sim", "388bac276d033d06e5ed5ba7a7ad14ae58f97dab", 2_469_156, "简体中文"),
    ("dan", "85501b582937493f9ae6a64ccd0a6bb0a2ea33d5", 2_580_059, "Dansk"),
    ("deu", "97ed7b2b60f2771c07040660ef0f6daf596dc7bf", 1_525_436, "Deutsch"),
    ("ell", "ed98ae1a88d84414da316e6eeab3232f2c68639b", 1_419_514, "Ελληνικά"),
    ("eng", "bbef4675053b5b468cdb477053e28b1c698ba08e", 4_113_088, "English"),
    ("est", "a2b52c3388358e6dfc4eb8d64d8fc6afbb3630ea", 4_458_101, "Eesti"),
    ("fin", "73f92402f1891b9066e0e145f245145a2402105c", 7_865_732, "Suomi"),
    ("fra", "d9e2b2160be0d1ca3b8f1bf2730fae476ef3b4a6", 1_130_365, "Français"),
    ("hrv", "6dd4f8638a58eb0663e8f9a80a355c505dcf01a6", 4_103_348, "Hrvatski"),
    ("hun", "5d24fa8e922d6b57853dcb0cc490060c76643cab", 5_296_273, "Magyar"),
    ("ita", "edbffbe0e51892b240630b5eeabededa7e7c9c4f", 2_701_314, "Italiano"),
    ("lav", "71d925c8b6c73980157fd0128412b46e6e8396b5", 2_717_247, "Latviešu"),
    ("lit", "af9e2b3cd6a65650206b7d89f1b93b51683b9692", 3_154_896, "Lietuvių"),
    ("nld", "53ce95a9c2488a9a0228939944a184157373d0ae", 6_050_296, "Nederlands"),
    ("nor", "9209df2c9904c127437c07e16c287cdefd024e7c", 3_610_079, "Norsk"),
    ("pol", "2382f568f0ce0c4c0a7f4380a291255514e5e97f", 4_765_518, "Polski"),
    ("por", "e9f373e95c66b4bf557c263721ef31f78e5bc301", 1_982_756, "Português"),
    ("ron", "04cd2bc7b471431354e9446e973f3472f442e189", 2_376_323, "Română"),
    ("rus", "b146cb2263acbc6383f8e92ea0ce759537687bb8", 3_861_738, "Русский"),
    ("slk", "ca99e3e82f69a0e16b48cdfec3c4e706758269f2", 4_427_661, "Slovenčina"),
    ("slv", "835954e891897d3c8b63db48cb5c2712ef2e6b11", 3_003_829, "Slovenščina"),
    ("spa", "72e901f13ca52cfe34cf239a368b9ed3c0ddaf26", 2_294_433, "Español"),
    ("srp", "530fb4b1cb27f369bbee7eb0add89bfd73d6f15c", 2_149_931, "Српски"),
    ("swe", "684e1fa66e4a55b983febf5f9ed04f26ad946e59", 4_167_034, "Svenska"),
    ("ukr", "d02cf90b2911a3da66dac6ae380bcefb18dd7663", 3_825_102, "Українська"),
];

/// La lingua di Tesseract per la lingua del programma («it» = «ita»).
pub fn lingua_di(codice: &str) -> &'static str {
    match codice {
        "bg" => "bul",
        "cs" => "ces",
        "zh" => "chi_sim",
        "da" => "dan",
        "de" => "deu",
        "el" => "ell",
        "et" => "est",
        "fi" => "fin",
        "fr" => "fra",
        "hr" => "hrv",
        "hu" => "hun",
        "it" => "ita",
        "lv" => "lav",
        "lt" => "lit",
        "nl" => "nld",
        "no" => "nor",
        "pl" => "pol",
        "pt" => "por",
        "ro" => "ron",
        "ru" => "rus",
        "sk" => "slk",
        "sl" => "slv",
        "es" => "spa",
        "sr" => "srp",
        "sv" => "swe",
        "uk" => "ukr",
        _ => "eng",
    }
}

/// Tesseract: nel PATH, nelle cartelle di sistema e su Windows dove lo mette il suo installatore.
pub fn trova_tesseract() -> Option<PathBuf> {
    if let Some(p) = processo::trova_o_sistema("tesseract") {
        return Some(p);
    }
    if !ambiente::windows() {
        return None;
    }
    [("ProgramFiles", "Tesseract-OCR"), ("LOCALAPPDATA", "Programs/Tesseract-OCR"), ("ProgramFiles(x86)", "Tesseract-OCR")]
        .iter()
        .filter_map(|(v, c)| Some(PathBuf::from(ambiente::variabile_piena(v)?).join(c).join("tesseract.exe")))
        .find(|p| p.is_file())
}

/// Dove stanno le lingue scaricate da qui.
fn cartella_lingue() -> PathBuf {
    ambiente::cartella_dati().join("tessdata")
}

/// Le lingue pronte: (codice, file). Quelle del programma e quelle scaricate da qui (vincono).
pub fn lingue_pronte(tesseract: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for c in [Some(cartella_lingue()), tessdata(tesseract)].into_iter().flatten() {
        for f in fs::read_dir(&c).into_iter().flatten().flatten().map(|v| v.path()) {
            let codice = radice(&f);
            let vera = suffisso_minuscolo(&f) == ".traineddata" && codice != "osd" && codice != "equ";
            if vera && !out.iter().any(|(x, _)| *x == codice) {
                out.push((codice, f));
            }
        }
    }
    out.sort();
    out
}

/// La cartella `tessdata` di Tesseract: la dice lui; se no, i posti soliti.
fn tessdata(tesseract: &Path) -> Option<PathBuf> {
    let u = processo::esegui(&[&testo(tesseract), "--list-langs"], Some(Duration::from_secs(20))).ok();
    let detta = u.and_then(|u| {
        let tutto = format!("{}\n{}", u.out, u.err);
        tutto.lines().find_map(|r| r.split('"').nth(1).map(PathBuf::from))
    });
    let mut posti: Vec<PathBuf> = detta.into_iter().collect();
    let vero = fs::canonicalize(tesseract).unwrap_or_else(|_| tesseract.to_path_buf());
    if let Some(c) = vero.parent() {
        posti.push(c.join("tessdata"));
        posti.push(c.join("../share/tessdata"));
        posti.push(c.join("../share/tesseract/tessdata"));
        posti.push(c.join("../share/tesseract-ocr/5/tessdata"));
        posti.push(c.join("../share/tesseract-ocr/4.00/tessdata"));
    }
    posti.into_iter().find(|p| p.is_dir())
}

/// Scarica una lingua dell'elenco e la controlla con l'impronta.
pub fn scarica_lingua(codice: &str, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<()> {
    let Some((codice, impronta, byte, _)) = LINGUE.iter().find(|l| l.0 == codice) else {
        return Err(Errore::valore(tf("lingua sconosciuta: {0}", &[&codice])));
    };
    let c = cartella_lingue();
    fs::create_dir_all(&c)?;
    let r = Richiesta::get(&format!("{FONTE}/{codice}.traineddata"))
        .tetto(usize::try_from(*byte).unwrap_or(usize::MAX))
        .rimandi(rete::Rimandi::Nessuno);
    let mut dati = Vec::new();
    rete::scarica_su(&r, &mut dati, &mut |fatti, _| {
        av(fatti, *byte);
        !ferma.richiesto()
    })
    .map_err(|e| match e {
        rete::ErroreRete::Fermato => Errore::Annullato,
        altro => Errore::valore(tf("lingua non scaricata: {0}", &[&altro])),
    })?;
    if impronta_git(&dati) != *impronta {
        return Err(Errore::valore(t("il file scaricato non è quello giusto: non lo uso")));
    }
    let tmp = nome_provvisorio(&c, ".tmp");
    fs::write(&tmp, &dati)?;
    fs::rename(&tmp, c.join(format!("{codice}.traineddata"))).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(())
}

/// L'impronta che git da' a un file: SHA-1 di «blob <byte>\0» e del contenuto.
fn impronta_git(dati: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", dati.len()).as_bytes());
    h.update(dati);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Un file da rendere ricercabile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    pub file: PathBuf,
    /// pagine in tutto (1 per un'immagine)
    pub pagine: usize,
    /// pagine da leggere, da 1; vuota = niente da fare
    pub da_leggere: Vec<u32>,
    /// perche' non si puo' fare («» = si puo')
    pub problema: String,
}

/// I PDF e le immagini della cartella con quante pagine non hanno testo. `immagini`: anche le foto.
pub fn piano(
    cartella: &Path,
    sottocartelle: bool,
    immagini: bool,
    ferma: &Ferma,
    avanzamento: Avanzamento,
) -> Esito<Vec<Voce>> {
    let mut file: Vec<PathBuf> = sicuro::tutti(cartella, sottocartelle, None)
        .filter(|p| {
            let e = suffisso_minuscolo(p);
            (e == ".pdf" && !radice(p).ends_with("_ocr")) || (immagini && IMMAGINI.contains(&e.as_str()))
        })
        .filter(|p| p.is_file() && !crate::nuvola::da_saltare(p))
        .collect();
    crate::base::ordina_percorsi(&mut file);
    let quanti = file.len();
    let mut out = Vec::new();
    for (i, f) in file.into_iter().enumerate() {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        out.push(if suffisso_minuscolo(&f) == ".pdf" {
            match sopra::carica(&f) {
                Ok(d) => {
                    let pagine = d.get_pages().len();
                    let da_leggere = (1..=u32::try_from(pagine).unwrap_or(0)).filter(|n| !ha_testo(&d, *n)).collect();
                    Voce { file: f, pagine, da_leggere, problema: String::new() }
                }
                Err(e) => Voce { file: f, pagine: 0, da_leggere: vec![], problema: e.to_string() },
            }
        } else {
            Voce { file: f, pagine: 1, da_leggere: vec![1], problema: String::new() }
        });
        if let Some(a) = avanzamento {
            a(i + 1, quanti);
        }
    }
    Ok(out)
}

/// La pagina ha gia' del testo vero? Un numero di pagina da solo non conta.
fn ha_testo(d: &Document, n: u32) -> bool {
    d.extract_text(&[n]).is_ok_and(|s| s.chars().filter(|c| c.is_alphanumeric()).count() >= 12)
}

/// Gli attrezzi: i due programmi e le lingue da usare.
#[derive(Debug, Clone)]
pub struct Attrezzi {
    pub tesseract: PathBuf,
    /// serve solo per i PDF
    pub ghostscript: Option<PathBuf>,
    /// codici di Tesseract, la principale prima
    pub lingue: Vec<String>,
}

/// La cartella di lavoro, tolta alla fine. Nomi semplici e percorsi relativi: Tesseract su Windows
/// non apre i nomi fuori dalla codifica del sistema (un utente «Łukasz» non potrebbe usarlo).
struct Lavoro(PathBuf);

impl Lavoro {
    fn nuovo(a: &Attrezzi) -> Esito<Lavoro> {
        let c = nome_provvisorio(&std::env::temp_dir(), "");
        // dentro passano le pagine dei documenti: su Linux /tmp e' di tutti
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut nuova = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut nuova, 0o700);
        nuova.create(&c)?;
        let l = Lavoro(c);
        let dati = l.0.join("tessdata");
        fs::create_dir(&dati)?;
        let pronte = lingue_pronte(&a.tesseract);
        for x in &a.lingue {
            let Some((_, f)) = pronte.iter().find(|(c, _)| c == x) else {
                return Err(Errore::valore(tf("manca la lingua {0}: scaricala con il pulsante", &[x])));
            };
            fs::copy(f, dati.join(format!("{x}.traineddata")))?;
        }
        // il carattere invisibile dello strato di testo sta accanto alle lingue di Tesseract
        if let Some(f) = tessdata(&a.tesseract).map(|c| c.join("pdf.ttf")).filter(|f| f.is_file()) {
            fs::copy(f, dati.join("pdf.ttf"))?;
        }
        Ok(l)
    }

    fn esegui(&self, comando: &[String]) -> Esito<()> {
        let o = Opzioni {
            attesa: Some(ATTESA),
            cartella: Some(self.0.clone()),
            // un filo per pagina: con piu' fili Tesseract e' spesso piu' lento, e blocca il computer
            ambiente: vec![("OMP_THREAD_LIMIT".into(), Some("2".into()))],
            ingresso: None,
        };
        let u = processo::esegui_con(comando, &o)?;
        if u.riuscito() {
            return Ok(());
        }
        let nome = radice(Path::new(comando.first().map(String::as_str).unwrap_or_default()));
        let riga = u.err.lines().rev().find(|r| !r.trim().is_empty()).unwrap_or("").trim().to_string();
        Err(Errore::esecuzione(format!("{nome}: {}", riga.chars().take(200).collect::<String>())))
    }

    /// Legge un'immagine della cartella di lavoro e scrive `<uscita>.pdf`.
    fn leggi(&self, a: &Attrezzi, immagine: &str, uscita: &str, dpi: Option<u32>, solo_testo: bool) -> Esito<PathBuf> {
        let mut c: Vec<String> = vec![testo(&a.tesseract), immagine.into(), uscita.into()];
        c.extend(["--tessdata-dir", "tessdata", "-l"].map(String::from));
        c.push(a.lingue.join("+"));
        if let Some(d) = dpi {
            c.extend(["--dpi".to_string(), d.to_string()]);
        }
        c.extend(["-c", "tessedit_create_pdf=1"].map(String::from));
        if solo_testo {
            c.extend(["-c", "textonly_pdf=1"].map(String::from));
        }
        self.esegui(&c)?;
        let f = self.0.join(format!("{uscita}.pdf"));
        if f.is_file() { Ok(f) } else { Err(Errore::esecuzione(t("Tesseract non ha scritto il risultato"))) }
    }
}

impl Drop for Lavoro {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0); // solo la nostra cartella provvisoria
    }
}

/// Rende ricercabile un file. Ritorna il PDF nuovo.
pub fn rendi_ricercabile(v: &Voce, a: &Attrezzi, ferma: &Ferma, avanzamento: Avanzamento) -> Esito<PathBuf> {
    if a.lingue.is_empty() || a.lingue.iter().any(|l| !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return Err(Errore::valore(t("Scegli almeno una lingua.")));
    }
    crate::nuvola::permetti_lettura(&v.file)?;
    let l = Lavoro::nuovo(a)?;
    let cartella = v.file.parent().unwrap_or(Path::new(""));
    let finito = if suffisso_minuscolo(&v.file) == ".pdf" {
        un_pdf(v, a, &l, ferma, avanzamento)?
    } else {
        let copia = format!("pagina{}", suffisso_minuscolo(&v.file));
        fs::copy(&v.file, l.0.join(&copia))?;
        l.leggi(a, &copia, "uscita", None, false)?
    };
    // accanto all'originale con un nome provvisorio, poi quello vero: mai un file a meta'
    let tmp = nome_provvisorio(cartella, ".pdf");
    let copia = fs::copy(&finito, &tmp);
    #[cfg(unix)]
    let copia = copia.and_then(|n| {
        // gli stessi permessi dell'originale: un documento privato resta privato
        fs::set_permissions(&tmp, fs::metadata(&v.file)?.permissions()).map(|()| n)
    });
    if let Err(e) = copia {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    let voluto = cartella.join(format!("{}_ocr.pdf", radice(&v.file)));
    sicuro::metti_senza_sovrascrivere(&tmp, &voluto).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.into()
    })
}

fn un_pdf(v: &Voce, a: &Attrezzi, l: &Lavoro, ferma: &Ferma, avanzamento: Avanzamento) -> Esito<PathBuf> {
    let Some(gs) = &a.ghostscript else {
        return Err(Errore::valore(tf("manca {0}", &[&"Ghostscript"])));
    };
    let mut doc = sopra::carica(&v.file)?;
    let pagine = sopra::pagine(&doc);
    let quante = v.da_leggere.len();
    for (i, n) in v.da_leggere.iter().enumerate() {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        let Some(p) = pagine.get((*n as usize).saturating_sub(1)) else { continue };
        let (w, h) = p.misure();
        // 300 punti per pollice; un manifesto a 300 non starebbe nella memoria di Tesseract
        let dpi = (10_000.0 * 72.0 / w.max(h)).clamp(50.0, 300.0) as u32;
        let immagine = format!("p{n}.png");
        l.esegui(&[
            testo(gs),
            "-sDEVICE=pnggray".into(),
            format!("-r{dpi}"),
            format!("-dFirstPage={n}"),
            format!("-dLastPage={n}"),
            "-dTextAlphaBits=4".into(),
            "-dGraphicsAlphaBits=4".into(),
            "-dNOPAUSE".into(),
            "-dQUIET".into(),
            "-dBATCH".into(),
            "-dSAFER".into(),
            format!("-sOutputFile={immagine}"),
            testo(&sicuro::assoluto(&v.file)),
        ])?;
        let strato = l.leggi(a, &immagine, &format!("t{n}"), Some(dpi), true)?;
        let _ = fs::remove_file(l.0.join(&immagine));
        let (x, tw, th) = sopra::importa_pagina(&mut doc, sopra::carica(&strato)?)?;
        sopra::disegna(&mut doc, p, x, &[[w / tw.max(1.0), 0.0, 0.0, h / th.max(1.0), 0.0, 0.0]])?;
        if let Some(av) = avanzamento {
            av(i + 1, quante);
        }
    }
    doc.prune_objects();
    let f = l.0.join("finito.pdf");
    doc.save(&f)?;
    if pdf_cbz::pagine(&f) != Some(pagine.len()) {
        return Err(Errore::esecuzione(t("il PDF nuovo non supera il controllo: non lo tengo")));
    }
    Ok(f)
}

#[cfg(test)]
mod prove {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::prova::Prova;

    fn attrezzi_finti(p: &Prova) -> (Attrezzi, Arc<Mutex<Vec<Vec<String>>>>) {
        let t = p.file("tess/tesseract.exe", "");
        for x in ["ita", "eng", "osd"] {
            p.file(&format!("tess/tessdata/{x}.traineddata"), "dati");
        }
        p.file("tess/tessdata/pdf.ttf", "carattere");
        let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let v2 = visti.clone();
        p.innesta::<processo::EseguiFinto>(
            "processo.esegui",
            Arc::new(move |c: &[String], o: &Opzioni| {
                v2.lock().unwrap().push(c.to_vec());
                if let Some(d) = &o.cartella {
                    if c[0].ends_with("tesseract.exe") {
                        assert!(d.join("tessdata/ita.traineddata").is_file() && d.join("tessdata/pdf.ttf").is_file());
                        sopra::prove::pdf(1, "Parole lette dalla scansione", 0).save(d.join(format!("{}.pdf", c[2]))).unwrap();
                    } else {
                        fs::write(d.join(c.iter().find_map(|x| x.strip_prefix("-sOutputFile=")).unwrap()), "png").unwrap();
                    }
                }
                Ok(processo::Uscita { codice: Some(0), ..Default::default() })
            }),
        );
        let a = Attrezzi { tesseract: t, ghostscript: Some("gs".into()), lingue: vec!["ita".into(), "eng".into()] };
        (a, visti)
    }

    #[test]
    fn legge_solo_le_pagine_senza_testo() {
        let p = Prova::nuova();
        let (a, visti) = attrezzi_finti(&p);
        let mut d = sopra::prove::pdf(2, "Questa pagina ha il suo testo", 0);
        let seconda = d.get_pages()[&2];
        let c = d.get_dictionary(seconda).unwrap().get(b"Contents").unwrap().as_reference().unwrap();
        d.objects.insert(c, lopdf::Stream::new(lopdf::Dictionary::new(), b"0 0 10 10 re f".to_vec()).into());
        d.save(p.d.join("scansione.pdf")).unwrap();
        p.file("rotto.pdf", "non un pdf");
        p.file("foto.jpg", "x");
        let v = piano(&p.d, false, false, &Ferma::nuovo(), None).unwrap();
        assert_eq!(v.len(), 2);
        assert!(!v[0].problema.is_empty());
        assert_eq!((v[1].pagine, v[1].da_leggere.clone()), (2, vec![2]));
        let f = rendi_ricercabile(&v[1], &a, &Ferma::nuovo(), None).unwrap();
        assert_eq!(crate::base::nome(&f), "scansione_ocr.pdf");
        let d = sopra::carica(&f).unwrap();
        assert!(d.extract_text(&[1]).unwrap().contains("suo testo"));
        let c = String::from_utf8(d.get_page_content(d.get_pages()[&2])).unwrap();
        assert!(c.contains("0 0 10 10 re f") && c.contains("Organizer0 Do"), "{c}");
        let v = visti.lock().unwrap();
        assert_eq!(v.iter().filter(|c| c.iter().any(|x| x == "-dFirstPage=2")).count(), 1);
        assert!(v.iter().any(|c| c.iter().any(|x| x == "ita+eng") && c.iter().any(|x| x == "textonly_pdf=1")));
        assert!(p.d.join("scansione.pdf").is_file());
    }

    #[test]
    fn una_foto_diventa_pdf_e_le_lingue_storte_non_passano() {
        let p = Prova::nuova();
        let (mut a, _) = attrezzi_finti(&p);
        p.file("foto.jpg", "x");
        let v = piano(&p.d, false, true, &Ferma::nuovo(), None).unwrap();
        assert_eq!(v.len(), 1);
        let f = rendi_ricercabile(&v[0], &a, &Ferma::nuovo(), None).unwrap();
        assert_eq!(crate::base::nome(&f), "foto_ocr.pdf");
        assert_eq!(lingue_pronte(&a.tesseract).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["eng", "ita"]);
        for l in ["../x", "ita -c x", ""] {
            a.lingue = vec![l.into()];
            assert!(l.is_empty() || rendi_ricercabile(&v[0], &a, &Ferma::nuovo(), None).is_err(), "{l}");
        }
        a.lingue = vec!["deu".into()];
        assert!(rendi_ricercabile(&v[0], &a, &Ferma::nuovo(), None).unwrap_err().to_string().contains("deu"));
    }

    #[test]
    fn la_lingua_si_scarica_solo_con_l_impronta_giusta() {
        let p = Prova::nuova();
        assert_eq!(impronta_git(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a"); // git hash-object
        p.innesta::<rete::ScaricaFinto>("rete.scarica", Arc::new(|r: &Richiesta| {
            assert!(r.url.starts_with(FONTE));
            Ok(b"altro".to_vec())
        }));
        assert!(scarica_lingua("ita", &Ferma::nuovo(), &|_, _| {}).is_err());
        assert!(scarica_lingua("../x", &Ferma::nuovo(), &|_, _| {}).is_err());
        assert!(!cartella_lingue().join("ita.traineddata").exists());
        for c in crate::lingua::LINGUE.iter().map(|l| l.0) {
            assert!(LINGUE.iter().any(|l| l.0 == lingua_di(c)), "{c}");
        }
        assert_eq!(LINGUE.iter().filter(|l| lingua_di("it") == l.0).count(), 1);
    }

    /// Con Tesseract, Ghostscript e rete veri.
    #[test]
    #[ignore = "usa Tesseract, Ghostscript e la rete veri"]
    fn ocr_vero() {
        let tesseract = trova_tesseract().expect("manca Tesseract");
        let gs = pdf_cbz::trova_ghostscript().expect("manca Ghostscript");
        let p = Prova::nuova();
        p.ambiente("ORGANIZER_SENZA_RETE", None);
        scarica_lingua("ita", &Ferma::nuovo(), &|_, _| {}).unwrap();
        for giro in [0, 90] {
            // una pagina con scritte, disegnata come immagine: una scansione vera
            let testo_pagina = sopra::prove::pdf(1, "Fattura numero 1234 pagata", giro);
            let con_testo = p.d.join("testo.pdf");
            { let mut d = testo_pagina; d.save(&con_testo).unwrap(); }
            let scansione = p.d.join(format!("scansione{giro}.pdf"));
            processo::esegui(&[&testo(&gs), "-sDEVICE=pdfimage24", "-r200", "-dNOPAUSE", "-dQUIET", "-dBATCH",
                &format!("-sOutputFile={}", testo(&scansione)), &testo(&con_testo)], None).unwrap();
            fs::remove_file(&con_testo).unwrap();
            let v = piano(&p.d, false, false, &Ferma::nuovo(), None).unwrap();
            let v = v.into_iter().find(|v| v.file == scansione).unwrap();
            assert_eq!(v.da_leggere, vec![1]);
            let a = Attrezzi { tesseract: tesseract.clone(), ghostscript: Some(gs.clone()), lingue: vec!["ita".into()] };
            let f = rendi_ricercabile(&v, &a, &Ferma::nuovo(), None).unwrap();
            let u = processo::esegui(&[&testo(&gs), "-sDEVICE=txtwrite", "-dNOPAUSE", "-dQUIET", "-dBATCH", "-sOutputFile=-", &testo(&f)], None).unwrap();
            println!("giro {giro}: {}", u.out.trim());
            assert!(u.out.contains("1234"), "{}", u.out);
        }
    }
}
