// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del generatore del sito: quelli di strumenti/tests/test_lingue.py (TestSito e il
//! confronto delle lingue di TestCataloghi), con gli stessi nomi, piu' quelli dei pezzi di Rust.

use std::fs;
use std::path::{Path, PathBuf};

use organizer_core::prova::Prova;
use serde_json::Value;

use crate::genera::{IMPRONTA_CERTIFICATO_APK, PAGINE, QUALI, Quale, Sito, escape, formatta, versione_apk};
use crate::lingue_sito::{self, LINGUE, controlla};

/// sito/lingue del progetto (solo lettura): None se la cartella non c'e' (come skipUnless di Python).
fn lingue_vere() -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sito/lingue");
    p.is_dir().then_some(p)
}

/// Una cartella download finta: exe di ogni versione, e in piu' i file dati (nome, byte).
fn download_finto(p: &Prova, extra: &[(&str, u64)]) -> PathBuf {
    let d = p.t.join("download");
    fs::create_dir_all(&d).unwrap();
    let sito = Sito::carica(&p.t.join("nessuna"), &d).unwrap();
    let mut tutti: Vec<(String, u64)> =
        sito.versioni().iter().map(|v| (format!("Organizer-{}.exe", v.versione), 64_424_509)).collect();
    tutti.extend(extra.iter().map(|(n, b)| (n.to_string(), *b)));
    for (i, (nome, byte)) in tutti.iter().enumerate() {
        let f = fs::File::create(d.join(nome)).unwrap();
        f.set_len(*byte).unwrap();
        fs::write(d.join(format!("{nome}.sha256")), format!("{:064x}  {nome}\n", i + 1)).unwrap();
    }
    d
}

fn carica_vero(p: &Prova, extra: &[(&str, u64)]) -> Option<Sito> {
    let lingue = lingue_vere()?;
    let d = download_finto(p, extra);
    Some(Sito::carica(&lingue, &d).unwrap())
}

// tests/test_lingue.py::TestCataloghi
#[test]
fn test_stesse_lingue_nel_programma_e_nel_sito() {
    let programma: Vec<&str> = organizer_core::lingua::LINGUE.iter().map(|(c, _)| *c).collect();
    let sito: Vec<&str> = LINGUE.iter().map(|(c, _)| *c).collect();
    assert_eq!(programma, sito);
}

// tests/test_lingue.py::TestSito
#[test]
fn test_tutte_le_lingue_caricate() {
    let p = Prova::nuova();
    let Some(sito) = carica_vero(&p, &[]) else { return };
    assert_eq!(sito.saltate, Vec::<(String, String)>::new());
    let caricate: Vec<&str> = sito.lingue.iter().map(|l| l.codice.as_str()).collect();
    let tutte: Vec<&str> = LINGUE.iter().map(|(c, _)| *c).collect();
    assert_eq!(caricate, tutte);
}

#[test]
fn test_file_di_lingua_rovinato_salta_la_lingua() {
    let p = Prova::nuova();
    let cartella = p.t.join("lingue");
    fs::create_dir_all(&cartella).unwrap();
    let fr = cartella.join("fr.json");
    fs::write(&fr, b"\xef\xbb\xbf{\"pagina\": {}}").unwrap();
    assert_eq!(lingue_sito::leggi(&cartella, "fr").unwrap(), Some(serde_json::json!({"pagina": {}}))); // il BOM non disturba
    fs::write(&fr, "{ non json").unwrap();
    assert!(lingue_sito::leggi(&cartella, "fr").is_err());
    fs::write(&fr, b"{\"pagina\": \"\xff\"}").unwrap();
    assert!(lingue_sito::leggi(&cartella, "fr").is_err());
    // nel generatore la lingua salta, il sito si genera
    let d = download_finto(&p, &[]);
    let sito = Sito::carica(&cartella, &d).unwrap();
    let motivo = sito.saltate.iter().find(|(c, _)| c == "fr").map(|(_, m)| m.clone()).unwrap();
    assert_eq!(motivo, "lingue/fr.json non si legge (UnicodeDecodeError)");
    assert!(sito.lingua("fr").is_none());
    assert_eq!(sito.saltate.iter().find(|(c, _)| c == "de").unwrap().1, "manca lingue/de.json");
    fs::write(&fr, "{ non json").unwrap();
    let sito = Sito::carica(&cartella, &d).unwrap();
    assert_eq!(
        sito.saltate.first().unwrap(),
        &("fr".to_string(), "lingue/fr.json non si legge (JSONDecodeError)".to_string())
    );
    let uscita = p.t.join("pubblico");
    sito.genera(&uscita, &mut |_| {}).unwrap();
    assert!(uscita.join("index.html").is_file());
    assert!(uscita.join("en").join("legal.html").is_file());
    assert!(!uscita.join("fr").exists());
}

#[test]
fn test_controllo_del_sito_vede_gli_errori() {
    let p = Prova::nuova();
    let sito = Sito::carica(&p.t.join("nessuna"), &p.t).unwrap();
    let rif = sito.raccogli("en");
    assert_eq!(controlla(&rif, &rif.clone()), Vec::<String>::new());
    let rotto = |cambia: &dyn Fn(&mut Value)| {
        let mut d = rif.clone();
        cambia(&mut d);
        !controlla(&rif, &d).is_empty()
    };
    let p_ = rif["pagina"].clone();
    let testo = |k: &str| p_[k].as_str().unwrap().to_string();
    let metti = |k: &'static str, v: String| move |d: &mut Value| d["pagina"][k] = Value::String(v.clone());
    assert!(rotto(&|d| {
        d["pagina"].as_object_mut().unwrap().shift_remove("h1");
    }));
    assert!(rotto(&|d| {
        d["pagina"]["schede"].as_array_mut().unwrap().pop();
    }));
    assert!(rotto(&metti("h1", String::new())));
    assert!(rotto(&metti("h1", testo("h1").replace("<em>", "<b>"))));
    assert!(rotto(&metti("h1", testo("h1") + "<script>x</script>")));
    assert!(rotto(&metti("titolo", "a < b".into())));
    // stessi tag, ordine rovesciato: «</em>x<em>»
    let storto = testo("h1").replace("</em>", "\x00").replace("<em>", "</em>").replace('\x00', "<em>");
    assert_ne!(storto, testo("h1"));
    assert!(rotto(&metti("h1", storto)));
    assert!(rotto(&metti("titolo", "a & b".into())));
    assert!(rotto(&metti("scarica", testo("scarica").replace("{v}", "{x}"))));
    assert!(rotto(&metti("scarica", testo("scarica") + " {")));
    assert!(rotto(&metti("titolo", testo("titolo") + "\u{202e}")));
    assert!(rotto(&metti("titolo", testo("titolo") + "\nx")));
    assert!(rotto(&|d| {
        let f = d["legale"]["fa_fede"].as_str().unwrap().replace("/privacy.html", "https://altrove.example/");
        d["legale"]["fa_fede"] = Value::String(f);
    }));
    assert!(rotto(&|d| d["legale"]["privacy"][0][1][0] = Value::String("senza segnaposto".into())));
}

#[test]
fn test_pagine_di_ogni_lingua() {
    let p = Prova::nuova();
    let Some(sito) = carica_vero(&p, &[]) else { return };
    for (codice, (nome, attr)) in LINGUE {
        let l = sito.lingua(codice).unwrap();
        let pg = sito.pagina(l).unwrap();
        assert!(pg.contains(&format!("<html lang=\"{attr}\">")), "{codice}");
        assert_eq!(pg.matches("rel=\"alternate\" hreflang=").count(), 28); // 27 lingue + x-default
        assert_eq!(pg.matches("<li><a href=\"/").count(), 27); // il menu delle lingue
        assert!(pg.contains(&format!("aria-current=\"page\">{nome}</a>")));
        // il codice sorgente, nel piede di ogni lingua
        assert!(pg.contains("<a href=\"https://github.com/mawlll/master-organizer\" rel=\"noopener\">GitHub</a>"), "{codice}");
        for resto in ["{v}", "{p}", "{f}", "[[", "None"] {
            assert!(!pg.contains(resto), "{codice}: {resto}");
        }
        // la documentazione: dal menu laterale, dalla carta in pagina principale e dal piede
        assert_eq!(pg.matches(&format!("href=\"{}docs.html\"", l.casa)).count(), 3, "{codice}");
        // ogni pagina e' raggiungibile dal menu e dalla principale, e il menu dice dove si e'
        for file in PAGINE {
            assert!(pg.matches(&format!("href=\"{}{file}\"", l.casa)).count() >= 2, "{codice} {file}");
            let ps = sito.pagina_sezione(l, file).unwrap();
            assert!(ps.contains("<details class=\"menu\">"), "{codice} {file}");
            assert!(ps.contains(&format!("href=\"{}{file}\" aria-current=\"page\"", l.casa)), "{codice} {file}");
            assert_eq!(ps.matches("<li><a href=\"/").count(), 27, "{codice} {file}");
            for resto in ["{v}", "{p}", "{f}", "{a}", "[[", "None"] {
                assert!(!ps.contains(resto), "{codice} {file}: {resto}");
            }
        }
        // schermate: ognuna con la sua didascalia; download: anche la via di GitHub
        let ps = sito.pagina_sezione(l, "screenshots.html").unwrap();
        assert_eq!(ps.matches("<figcaption>").count(), 41, "{codice}");
        // una schermata per ogni sezione, e ogni file c'e' davvero
        let img = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../sito/pubblico/img");
        for nome in ps.split("src=\"/img/").skip(1).filter_map(|x| x.split('"').next()) {
            assert!(img.join(nome).is_file(), "{codice}: manca {nome}");
        }
        // collaudi: ogni voce ha il suo stato scritto a parole, e le lingue senza lista leggono l'inglese
        let pc = sito.pagina_sezione(l, "tests.html").unwrap();
        assert!(pc.contains("<ul class=\"collaudi\">"), "{codice}");
        for stato in [&l.pagina.tst_fatto, &l.pagina.tst_parziale, &l.pagina.tst_da_fare] {
            assert!(pc.contains(&format!("<span class=\"stato\">{}</span>", escape(stato))), "{codice}");
        }
        // quello che non e' ancora uscito sta a parte, prima di quello che si puo' scaricare
        let (nuovo, uscito) = (pc.find("id=\"in-arrivo\"").unwrap(), pc.find("id=\"usciti\"").unwrap());
        let parte = &pc[nuovo..uscito];
        // dopo un rilascio puo' restarci anche solo qualcosa da fare
        assert!(["fatto", "parziale", "da-fare"].iter().any(|c| parte.contains(&format!("<li class=\"{c}\">"))), "{codice}");
        if *codice != "it" {
            assert!(pc.contains(&l.pagina.tst_lingue), "{codice}");
        }
        let pd_ = sito.pagina_sezione(l, "download.html").unwrap();
        assert!(pd_.contains("/releases/latest\" rel=\"noopener\">"), "{codice}");
        let pd = sito.pagina_doc(l).unwrap();
        assert!(pd.contains(&format!("<html lang=\"{attr}\">")), "{codice}");
        assert_eq!(pd.matches("<li><a href=\"/").count(), 27);
        assert!(pd.contains("/docs.html\" hreflang="), "{codice}");
        let voci = l.doc.sezioni.len();
        assert!(voci >= 5, "{codice}");
        assert_eq!(pd.matches("<li><a href=\"#s").count(), voci, "{codice}");
        assert!(pd.contains(&format!("<h2 id=\"s{voci}\">")), "{codice}");
        for quale in QUALI {
            let pl = sito.pagina_legale(l, quale).unwrap();
            assert!(!pl.contains("[["));
            assert!(pl.contains(sito.titolare()));
            assert_eq!(pl.matches("<li><a href=\"/").count(), 27);
            if *codice != "it" {
                // la traduzione rimanda alla stessa pagina in italiano
                let file_it = sito.lingua("it").unwrap().legale.nome(quale).0;
                assert!(pl.contains(&format!("href=\"/{file_it}\"")), "{codice}");
            }
        }
    }
    let vj = sito.versione_json().unwrap();
    // con le novita' resta ben sotto il tetto (16384, versione::TETTO del programma) dei programmi gia' installati
    assert!(vj.len() < 16384 / 2, "{}", vj.len());
    let letto: Value = serde_json::from_str(&vj).unwrap();
    assert_eq!(letto["versione"], sito.versioni()[0].versione.as_str());
    assert!(letto["sha256"].get("windows").is_some());
}

// ---- Rust: parita' del sito generato ----

#[test]
fn sito_generato_con_tutti_i_sistemi() {
    let p = Prova::nuova();
    let attuale = Sito::carica(&p.t.join("nessuna"), &p.t.join("vuota")).unwrap().versioni()[0].versione.clone();
    let v = attuale.as_str();
    let extra = [
        (format!("Organizer-{v}-setup.exe"), 26_893_857),
        (format!("Organizer-{v}-x86_64.AppImage"), 50_366_968),
        (format!("organizer_{v}_amd64.deb"), 1_048_576),
        (format!("Organizer-{v}-linux-x86_64"), 28_242_528),
        (format!("Organizer-{v}-macos-arm64.dmg"), 30_000_000),
        (format!("Organizer-{v}-macos-x86_64.dmg"), 31_000_000),
    ];
    let extra: Vec<(&str, u64)> = extra.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    let Some(sito) = carica_vero(&p, &extra) else { return };
    let uscita = p.t.join("pubblico");
    let mut scritti = Vec::new();
    let fatti = sito.genera(&uscita, &mut |f| scritti.push(f.to_path_buf())).unwrap();
    assert_eq!(fatti.len(), 1 + 27 * 13);
    assert_eq!(scritti, fatti);
    for (codice, _) in LINGUE {
        let dir = if *codice == "it" { uscita.clone() } else { uscita.join(codice) };
        let pg = fs::read_to_string(dir.join("index.html")).unwrap();
        // pulsante della principale: porta alla pagina dei download; anima.js mostra la nota del sistema
        let casa = &sito.lingua(codice).unwrap().casa;
        assert!(pg.contains(&format!("<a class=\"bottone\" href=\"{casa}download.html\">")), "{codice}");
        assert!(pg.contains("data-os=\"win\""));
        assert!(pg.contains("data-os=\"linux\" hidden"));
        assert!(pg.contains("data-os=\"mac\" hidden"));
        let sc = fs::read_to_string(dir.join("download.html")).unwrap();
        assert!(sc.contains("id=\"windows\"") && sc.contains(&format!("href=\"/download/Organizer-{v}.exe\" download>")), "{codice}");
        assert!(sc.contains("id=\"linux\"") && sc.contains("id=\"macos\""));
        assert!(sc.contains(&format!("sudo apt install ./organizer_{v}_amd64.deb")));
        assert!(sc.contains(&format!("Organizer-{v}-setup.exe")));
        // link fra lingue: ogni altra lingua, e dalla pagina legale la stessa pagina legale
        for (altro, _) in LINGUE {
            let dir_altro = if *altro == "it" { String::new() } else { format!("{altro}/") };
            assert!(pg.contains(&format!("href=\"https://master-organizer.multiutility.space/{dir_altro}\"")));
            assert!(pg.contains(&format!("<li><a href=\"/{dir_altro}\"")));
        }
        let l = sito.lingua(codice).unwrap();
        for q in QUALI {
            assert!(dir.join(l.legale.nome(q).0).is_file());
        }
    }
    let vj: Value = serde_json::from_str(&fs::read_to_string(uscita.join("versione.json")).unwrap()).unwrap();
    let chiavi: Vec<&String> = vj["sha256"].as_object().unwrap().keys().collect();
    assert_eq!(chiavi, ["windows", "linux", "mac-arm64", "mac-x86_64"]);
    assert_eq!(vj["versione"], v);
}

/// L'APK ha una versione sua (da rust/android/versione.properties), una scheda propria nei
/// download con l'impronta del certificato, e non entra mai in versione.json (il programma per
/// PC lo leggerebbe come un suo aggiornamento). Senza il file, niente scheda e niente link.
#[test]
fn android_con_e_senza_apk() {
    let va = versione_apk().unwrap();
    let props = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../android/versione.properties")).unwrap();
    assert!(props.lines().any(|r| r.trim() == format!("nome={va}")));
    let p = Prova::nuova();
    let v = Sito::carica(&p.t.join("nessuna"), &p.t.join("vuota")).unwrap().versioni()[0].versione.clone();
    assert_ne!(va, v, "la versione dell'APK non e' quella del programma");
    let apk = format!("Organizer-{va}.apk");
    // senza APK: niente scheda, niente link, niente impronta del certificato
    let Some(sito) = carica_vero(&p, &[]) else { return };
    assert!(sito.file_android().unwrap().is_empty());
    for l in &sito.lingue {
        let sc = sito.pagina_sezione(l, "download.html").unwrap();
        assert!(!sc.contains("id=\"android\"") && !sc.contains(IMPRONTA_CERTIFICATO_APK), "{}", l.codice);
        assert!(!sito.pagina(l).unwrap().contains("download.html#android"), "{}", l.codice);
    }
    // con l'APK (e una .firma accanto, che non deve contare); una Prova per volta (lucchetto)
    drop(sito);
    drop(p);
    let p = Prova::nuova();
    let Some(sito) = carica_vero(&p, &[(apk.as_str(), 25_000_000)]) else { return };
    fs::write(sito.download.join(format!("{apk}.firma")), "a".repeat(128)).unwrap();
    let fa = sito.file_android().unwrap();
    assert_eq!(fa.len(), 1);
    assert_eq!(fa[0].1, apk);
    for l in &sito.lingue {
        let c = &l.codice;
        let sc = sito.pagina_sezione(l, "download.html").unwrap();
        assert!(sc.contains("<article class=\"os-scheda\" id=\"android\">"), "{c}");
        assert!(sc.contains(&format!("href=\"/download/{apk}\" download>")), "{c}");
        assert!(sc.contains("<use href=\"#os-android\"/>") && sc.contains("<symbol id=\"os-android\""), "{c}");
        assert!(sc.contains(&format!("<code class=\"impronta\">{IMPRONTA_CERTIFICATO_APK}</code>")), "{c}");
        assert!(sc.contains(&format!("apksigner verify --print-certs {apk}")), "{c}");
        // download_finto: l'impronta finta e' il numero del file (gli exe di ogni versione, poi l'APK)
        let n = sito.versioni().len() + 1;
        assert!(sc.contains(&format!("<code class=\"impronta\">{n:064x}</code>")), "{c}: impronta del file");
        for resto in ["{c}", "{f}"] {
            assert!(!sc.contains(resto), "{c}: {resto}");
        }
        let pg = sito.pagina(l).unwrap();
        assert!(pg.contains(&format!("<a href=\"{}download.html#android\">Android</a>", l.casa)), "{c}");
    }
    let vj = sito.versione_json().unwrap();
    let letto: Value = serde_json::from_str(&vj).unwrap();
    // l'APK mai fra i file che il programma per PC prende per se' (le novita' possono nominarlo)
    let file = format!("{}{}", letto["sha256"], letto.get("firme").map(Value::to_string).unwrap_or_default());
    assert!(!file.contains("apk") && !file.contains("android") && letto.get("firme").is_none(), "{vj}");
    assert_eq!(letto["versione"], v.as_str());
}

#[test]
fn linux_vecchio_e_niente_mac() {
    let p = Prova::nuova();
    let Some(sito) = carica_vero(&p, &[("Organizer-0.9.0-linux-x86_64", 19_819_344)]) else { return };
    let l = sito.lingua("it").unwrap();
    let pg = sito.pagina(l).unwrap();
    let sc = sito.pagina_sezione(l, "download.html").unwrap();
    assert!(sc.contains("Per Linux è disponibile la versione 0.9.0: la scheda Media arriverà in seguito."));
    assert!(!sc.contains("id=\"macos\"") && !pg.contains("nota anche"));
    assert!(pg.contains("<span class=\"nota\" data-os=\"win\">Windows 10 e 11 a 64 bit · 61,4 MB ·"));
    let mut vj: Value = serde_json::from_str(&sito.versione_json().unwrap()).unwrap();
    let ultima = &sito.versioni()[0];
    let novita = vj.as_object_mut().unwrap().remove("novita").unwrap();
    assert_eq!(vj, serde_json::json!({"versione": ultima.versione, "sha256": {"windows": format!("{:064x}", 1)}}));
    // le prime novita' nelle due lingue, e quante sono in tutto
    for (codice, voci) in [("it", &ultima.it), ("en", &ultima.en)] {
        let n = voci.len().min(crate::genera::NOVITA_NELL_AVVISO);
        assert_eq!(novita[codice]["voci"], serde_json::json!(voci[..n]), "{codice}");
        assert_eq!(novita[codice]["totale"], voci.len(), "{codice}");
    }
}

/// Solo l'ultima versione in download/: la tabella ha una riga sola, le novita' restano tutte.
#[test]
fn solo_l_ultima_versione_scaricabile() {
    let p = Prova::nuova();
    let d = p.t.join("download");
    fs::create_dir_all(&d).unwrap();
    let vuoto = Sito::carica(&p.t.join("nessuna"), &d).unwrap();
    let v = vuoto.versioni()[0].versione.clone();
    let vecchia = vuoto.versioni()[1].versione.clone();
    let nome = format!("Organizer-{v}.exe");
    fs::File::create(d.join(&nome)).unwrap().set_len(1_048_576).unwrap();
    fs::write(d.join(format!("{nome}.sha256")), format!("{:064x}  {nome}\n", 7)).unwrap();
    let Some(lingue) = lingue_vere() else { return };
    let sito = Sito::carica(&lingue, &d).unwrap();
    for (codice, _) in LINGUE {
        let l = sito.lingua(codice).unwrap();
        let pg = sito.pagina_sezione(l, "download.html").unwrap();
        assert!(pg.contains(&format!("href=\"/download/{nome}\" download>")), "{codice}");
        assert!(!pg.contains(&format!("Organizer-{vecchia}.exe")), "{codice}: versione vecchia ancora scaricabile");
        let nv = sito.pagina_sezione(l, "news.html").unwrap();
        assert!(nv.contains(&format!("<h3>{vecchia} · ")), "{codice}: le novita' della versione vecchia restano");
    }
}

#[test]
fn manca_l_exe_e_un_errore() {
    let p = Prova::nuova();
    let sito = Sito::carica(&p.t.join("nessuna"), &p.t.join("vuota")).unwrap();
    let l = sito.lingua("en").unwrap();
    assert!(sito.pagina(l).is_err());
    assert!(sito.versione_json().is_err());
    assert!(sito.genera(&p.t.join("out"), &mut |_| {}).is_err());
}

#[test]
fn esporta_uguale_ai_file_del_progetto() {
    let p = Prova::nuova();
    let Some(vere) = lingue_vere() else { return };
    let sito = Sito::carica(&p.t.join("nessuna"), &p.t).unwrap();
    for l in ["it", "en"] {
        let atteso = fs::read_to_string(vere.join(format!("_{l}.json"))).unwrap();
        assert_eq!(lingue_sito::json_python(&sito.raccogli(l)), atteso, "{l}");
    }
}

#[test]
fn pezzi_di_python() {
    assert_eq!(escape("a&b<c>\"d'"), "a&amp;b&lt;c&gt;&quot;d&#x27;");
    assert_eq!(formatta("x {v} y {p} {z} {", &[("v", "1"), ("p", "{v}")]), "x 1 y {v} {z} {");
    let p = Prova::nuova();
    let sito = Sito::carica(&p.t.join("nessuna"), &p.t).unwrap();
    let it = sito.lingua("it").unwrap();
    let en = sito.lingua("en").unwrap();
    // f"{mb:.1f}": arrotondamento del valore binario esatto, pari sui casi a meta'
    assert_eq!(it.peso(0.25), "0,2 MB");
    assert_eq!(en.peso(0.75), "0.8 MB");
    assert_eq!(en.peso(34.17), "34.2 MB");
    assert_eq!(sito.data("2026-12-03", "it"), "3 dicembre 2026");
    assert_eq!(sito.data("2026-12-03", "en"), "3 December 2026");
    assert_eq!(sito.data("2026-12-03", "fr"), "2026-12-03");
    assert_eq!(it.legale.nome(Quale::Note), ("note-legali.html", "Note legali"));
    assert_eq!(en.legale.nome(Quale::Note), ("legal.html", "Legal notice"));
}

#[test]
fn controllo_come_le_regex_di_python() {
    let rif = serde_json::json!({"a": "Scarica {v} [[TITOLARE]] <em>x</em> &amp; &lt;"});
    let ok = |t: &str| controlla(&rif, &serde_json::json!({"a": t}));
    assert!(ok("Télécharger {v} [[TITOLARE]] <em>x</em> et &lt;").is_empty());
    assert_eq!(ok(" Scarica {v} [[TITOLARE]] <em>x</em> &lt;"), [".a: spazi in testa o in coda"]);
    assert_eq!(ok("Scarica\u{1c}"), [".a: spazi in testa o in coda"]);
    assert_eq!(ok("x [[TITOLARE]] <em>x</em> &lt;"), [".a: segnaposto diversi (['[[TITOLARE]]', '{v}'])"]);
    assert_eq!(ok("{v} [[TITOLARE]] <em>x</em> &lt; &gt;"), [".a: «&» o entità diverse dal riferimento"]);
    assert_eq!(ok("{v} [[TITOLARE]] <em>x</em> &lt; & b"), [".a: «&» o entità diverse dal riferimento"]);
    assert_eq!(ok("{v} [[TITOLARE]] <em>x</em> &lt; {{"), [".a: graffe fuori da un segnaposto"]);
    assert_eq!(ok("{v} [[TITOLARE]] <em>x</em> &lt; >"), [".a: «<» o «>» fuori da un tag"]);
    assert_eq!(ok("{v} [[TITOLARE]] </em>x<em> &lt;"), [".a: tag HTML chiusi nell'ordine sbagliato"]);
    assert_eq!(controlla(&rif, &serde_json::json!({"a": 3})), [".a: non è un testo"]);
    assert_eq!(controlla(&rif, &serde_json::json!({"b": "x"})), [": chiavi diverse dal riferimento"]);
    let l = serde_json::json!({"a": ["x", "<br>y<img src=\"a\"/>"]});
    assert!(controlla(&l, &serde_json::json!({"a": ["z", "<img src=\"a\"/>w<br>"]})).is_empty());
    assert_eq!(controlla(&l, &serde_json::json!({"a": ["z"]})), [".a: elenco di lunghezza diversa dal riferimento"]);
}

#[test]
fn argomenti() {
    use crate::leggi_argomenti;
    let a = |v: &[&str]| leggi_argomenti(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let o = a(&["--sorgente", "s", "--uscita", "u", "--rilascio", "r"]).unwrap();
    assert_eq!(
        (o.comando.as_str(), o.sorgente, o.uscita, o.rilascio),
        ("genera", "s".into(), Some("u".into()), Some("r".into()))
    );
    assert_eq!(a(&["controlla", "fr", "de"]).unwrap().codici, ["fr", "de"]);
    assert_eq!(a(&["esporta"]).unwrap().comando, "esporta");
    assert!(a(&["--boh"]).is_err());
    assert!(a(&["--uscita"]).is_err());
    assert!(a(&["genera", "fr"]).is_err());
}

#[test]
fn i_file_si_chiamano_master_organizer_e_il_nome_vecchio_resta_valido() {
    let p = Prova::nuova();
    let d = p.t.join("download");
    fs::create_dir_all(&d).unwrap();
    let sito = Sito::carica(&p.t.join("nessuna"), &d).unwrap();
    let v = sito.versioni()[0].versione.clone();
    let scrivi = |nome: &str, n: u128| {
        fs::File::create(d.join(nome)).unwrap().set_len(1_048_576).unwrap();
        fs::write(d.join(format!("{nome}.sha256")), format!("{n:064x}  {nome}
")).unwrap();
    };
    // solo i nomi di prima (0.13.0 gia' pubblicata): si usano quelli
    scrivi(&format!("Organizer-{v}.exe"), 1);
    scrivi(&format!("Organizer-{v}-macos-arm64.dmg"), 2);
    assert_eq!(sito.dati_file(&v).unwrap().0, format!("Organizer-{v}.exe"));
    assert_eq!(sito.file_mac(&v).unwrap()[0].1, format!("Organizer-{v}-macos-arm64.dmg"));
    // arrivano i nomi nuovi: vincono
    scrivi(&format!("Master-Organizer-{v}-portable.exe"), 3);
    scrivi(&format!("Master-Organizer-{v}-macos-arm64.dmg"), 4);
    scrivi(&format!("Master-Organizer-{v}-setup.exe"), 5);
    assert_eq!(sito.dati_file(&v).unwrap().0, format!("Master-Organizer-{v}-portable.exe"));
    assert_eq!(sito.file_mac(&v).unwrap()[0].1, format!("Master-Organizer-{v}-macos-arm64.dmg"));
    let pg = sito.pagina_sezione(sito.lingua("en").unwrap(), "download.html").unwrap();
    assert!(pg.contains(&format!("Master-Organizer-{v}-setup.exe")));
}
