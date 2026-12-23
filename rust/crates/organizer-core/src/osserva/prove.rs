// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use std::sync::Arc;

use super::*;
use crate::prova::Prova;
use crate::sposta::DataImpossibile;

const TUTTE: &[&str] = &[];
const PDF: &[&str] = &["pdf"];

fn giro(d: &Path, stato: &mut Stato, adesso: f64, stabile: f64) -> Vec<PathBuf> {
    passo(d, stato, Some(adesso), stabile, false, TUTTE)
}

// tests/test_automatico.py::TestOsserva
#[test]
fn test_baseline_poi_nuovo_e_stabile() {
    let p = Prova::nuova();
    p.file("vecchio.pdf", "x");
    let mut stato = Stato::default();
    assert!(passo(&p.d, &mut stato, Some(100.0), 10.0, true, TUTTE).is_empty());
    assert!(giro(&p.d, &mut stato, 200.0, 10.0).is_empty()); // il vecchio non conta mai
    let nuovo = p.file("nuovo.pdf", "x");
    assert!(giro(&p.d, &mut stato, 300.0, 10.0).is_empty()); // appena visto
    assert!(giro(&p.d, &mut stato, 305.0, 10.0).is_empty()); // fermo da 5 s: presto
    assert_eq!(giro(&p.d, &mut stato, 311.0, 10.0), [nuovo]); // fermo da 11 s
}

/// Il disco sparisce per un giro e torna: quello che c'era prima non diventa nuovo.
#[test]
fn cartella_che_sparisce_e_torna_non_dimentica() {
    let p = Prova::nuova();
    let cartella = p.d.join("arrivi");
    std::fs::create_dir(&cartella).unwrap();
    std::fs::write(cartella.join("vecchio.pdf"), "x").unwrap();
    let mut stato = Stato::default();
    passo(&cartella, &mut stato, Some(0.0), 10.0, true, TUTTE);
    let via = p.d.join("staccata");
    std::fs::rename(&cartella, &via).unwrap();
    assert!(giro(&cartella, &mut stato, 100.0, 10.0).is_empty());
    std::fs::rename(&via, &cartella).unwrap();
    assert!(giro(&cartella, &mut stato, 200.0, 10.0).is_empty());
    assert!(giro(&cartella, &mut stato, 300.0, 10.0).is_empty(), "il vecchio non e' un arrivo");
    // e lo si puo' sapere: una lettura non riuscita non e' una cartella vuota
    std::fs::rename(&cartella, &via).unwrap();
    assert_eq!(leggi(&cartella, &mut stato, Some(400.0), 10.0, false, TUTTE), None);
    assert_eq!(stato.file.len(), 1);
    let mut nuovo = Stato::default();
    assert_eq!(leggi(&cartella, &mut nuovo, Some(400.0), 10.0, true, TUTTE), None);
    std::fs::rename(&via, &cartella).unwrap();
    assert_eq!(leggi(&cartella, &mut nuovo, Some(500.0), 10.0, true, TUTTE), Some(Vec::new()));
    assert!(nuovo.file.values().all(|v| v.gia) && nuovo.file.len() == 1);
}

/// Un file chiamato `nul` (lo lascia Git Bash con `> nul`): Windows lo mostra ma non lo legge mai.
#[cfg(windows)]
fn file_nul(d: &Path) -> PathBuf {
    let vero = PathBuf::from(format!(r"\\?\{}\nul", d.display()));
    std::fs::write(&vero, "x").unwrap();
    assert!(std::fs::metadata(d.join("nul")).is_err(), "qui si legge: la prova non prova niente");
    vero
}

#[cfg(windows)]
#[test]
fn un_file_che_non_si_legge_non_rende_nuovi_gli_altri() {
    let p = Prova::nuova();
    p.file("vecchio.pdf", "x");
    let nul = file_nul(&p.d);
    let mut stato = Stato::default();
    assert_eq!(leggi(&p.d, &mut stato, Some(0.0), 10.0, true, TUTTE), Some(Vec::new()));
    assert!(stato.file.len() == 2 && stato.file.values().all(|v| v.gia));
    assert!(giro(&p.d, &mut stato, 100.0, 10.0).is_empty());
    let nuovo = p.file("nuovo.pdf", "x");
    giro(&p.d, &mut stato, 200.0, 10.0);
    assert_eq!(giro(&p.d, &mut stato, 300.0, 10.0), [nuovo]);
    std::fs::remove_file(nul).unwrap();
}

/// Alla prima lettura non si leggeva, poi si': c'era gia', non e' un arrivo.
#[test]
fn chi_c_era_gia_resta_tale_anche_se_si_legge_dopo() {
    let p = Prova::nuova();
    let f = p.file("vecchio.pdf", "x");
    let mut stato = Stato { file: HashMap::from([(f.display().to_string(), Visto::nuovo(SENZA_FIRMA, 0.0, true))]), ..Default::default() };
    assert!(giro(&p.d, &mut stato, 100.0, 10.0).is_empty());
    assert!(giro(&p.d, &mut stato, 200.0, 10.0).is_empty());
    assert!(stato.file[&f.display().to_string()].gia);
}

#[test]
fn test_file_che_cambia_riparte_l_attesa() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 10.0, true, TUTTE);
    let f = p.file("in_scarico.zip", "a");
    giro(&p.d, &mut stato, 100.0, 10.0);
    p.file("in_scarico.zip", "piu' grande"); // sta ancora arrivando
    assert!(giro(&p.d, &mut stato, 111.0, 10.0).is_empty());
    assert_eq!(giro(&p.d, &mut stato, 122.0, 10.0), [f]);
}

#[test]
fn test_temporanei_e_nascosti_mai() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    for n in ["a.crdownload", "b.part", "~$c.docx", ".nascosto", "d.tmp"] {
        p.file(n, "x");
    }
    let ok = p.file("e.txt", "x");
    giro(&p.d, &mut stato, 10.0, 0.0);
    assert_eq!(giro(&p.d, &mut stato, 20.0, 0.0), [ok]);
}

#[test]
fn test_cartelle_e_filtro_estensioni() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, PDF);
    p.file("sotto/x.pdf", "x");
    p.file("a.txt", "x");
    let b = p.file("b.pdf", "x");
    passo(&p.d, &mut stato, Some(10.0), 0.0, false, PDF);
    assert_eq!(passo(&p.d, &mut stato, Some(20.0), 0.0, false, PDF), [b]);
}

#[test]
fn test_file_sparito_si_dimentica() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    let f = p.file("a.txt", "x");
    giro(&p.d, &mut stato, 1.0, 0.0);
    fs::remove_file(f).unwrap();
    giro(&p.d, &mut stato, 2.0, 0.0);
    assert!(stato.file.is_empty());
}

#[test]
fn test_piano_regole_senza_sovrascrivere() {
    let p = Prova::nuova();
    let a = p.file("Foto.JPG", "x");
    let b = p.file("zeta.pdf", "x");
    let dest = p.t.join("ordinati");
    fs::create_dir_all(dest.join("PDF")).unwrap();
    fs::write(dest.join("PDF/zeta.pdf"), "").unwrap(); // c'e' gia': nome (2)
    let mosse: HashMap<PathBuf, PathBuf> =
        piano(&[a.clone(), b.clone()], "estensione", &dest).unwrap().into_iter().collect();
    assert_eq!(mosse[&a], dest.join("JPG").join("Foto.JPG"));
    assert_eq!(nome(&mosse[&b]), "zeta (2).pdf");
    assert_eq!(piano(std::slice::from_ref(&b), "az", &dest).unwrap()[0].1, dest.join("Z").join("zeta.pdf"));
    assert_eq!(piano(std::slice::from_ref(&b), "raccogli", &dest).unwrap()[0].1, dest.join("zeta.pdf"));
    assert!(matches!(piano(&[a], "boh", &dest), Err(Errore::Valore(_))));
}

#[test]
fn test_stato_nello_stesso_json_di_python() {
    let v: Stato =
        serde_json::from_str(r#"{"C:\\x\\a.pdf": {"firma": [12, 1700000000000000000], "visto": 5.5, "gia": true}}"#)
            .unwrap();
    assert_eq!(v.file.values().next(), Some(&Visto::nuovo((12, 1_700_000_000_000_000_000), 5.5, true)));
    assert!(serde_json::to_string(&v).unwrap().contains(r#""firma":[12,1700000000000000000]"#));
}

// tests/test_debug_091.py e test_revisione_d.py
#[test]
fn test_osserva_cartella_scritta_in_due_modi_non_rinomina() {
    let p = Prova::nuova();
    let f = p.file("new.txt", "x");
    let prima = std::env::current_dir().unwrap();
    std::env::set_current_dir(&p.d).unwrap();
    let mosse = piano(&[PathBuf::from("new.txt")], "raccogli", &p.d);
    std::env::set_current_dir(prima).unwrap();
    assert_eq!(mosse.unwrap(), vec![]);
    assert!(f.exists());
}

#[test]
fn test_osserva_una_data_impossibile_non_ferma_gli_altri() {
    let p = Prova::nuova();
    let buono = p.file("in/buono.txt", "x");
    let storto = p.file("in/storto.txt", "x");
    let finto: DataImpossibile = Arc::new(|q: &Path| nome(q) == "storto.txt");
    p.innesta("sposta.data_impossibile", finto);
    let mosse = piano(&[buono, storto], "data", &p.d.join("fuori")).unwrap();
    assert_eq!(mosse.iter().map(|(da, _)| nome(da)).collect::<Vec<_>>(), ["buono.txt"]);
}

/// Un programma che salva: riscrive sul posto (e per un attimo il file e' vuoto), oppure toglie il
/// vecchio e ne mette uno nuovo. Il file c'era gia' e resta dov'e'.
#[test]
fn chi_c_era_gia_si_modifica_e_resta_tale() {
    let p = Prova::nuova();
    let f = p.file("tesi.docx", "uno");
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    for (i, testo) in ["uno e due", "", "tre", "tre e quattro"].into_iter().enumerate() {
        fs::write(&f, testo).unwrap();
        for j in 0..3 {
            let ora = 100.0 * (i + 1) as f64 + 10.0 * f64::from(j);
            assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty(), "{testo:?} al giro {j}");
        }
    }
    // tolto e rimesso: a un controllo non c'era
    fs::remove_file(&f).unwrap();
    assert!(giro(&p.d, &mut stato, 430.0, 0.0).is_empty());
    fs::write(&f, "salvato di nuovo").unwrap();
    for ora in [440.0, 450.0, 460.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty());
    }
    // anche se si controlla di rado: conta da quando manca, non da quando si e' visto
    fs::remove_file(&f).unwrap();
    giro(&p.d, &mut stato, 5000.0, 0.0);
    fs::write(&f, "salvato piano").unwrap();
    for ora in [6000.0, 7000.0, 8000.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty());
    }
    // tolto da un pezzo: quello che arriva col suo nome e' un file nuovo, anche se il segnaposto vuoto
    // dello scarico e' arrivato subito
    fs::remove_file(&f).unwrap();
    giro(&p.d, &mut stato, 9000.0, 0.0);
    fs::write(&f, "").unwrap();
    giro(&p.d, &mut stato, 9005.0, 0.0);
    giro(&p.d, &mut stato, 9011.0, 0.0);
    assert!(stato.file.values().all(|v| v.sparito));
    fs::write(&f, "un altro").unwrap();
    giro(&p.d, &mut stato, 9020.0, 0.0);
    assert_eq!(giro(&p.d, &mut stato, 9030.0, 0.0), [f]);
}

/// Tolto per ore e rimesso tale e quale (il Cestino del sistema, un disco dietro la cartella che va e
/// viene): c'era gia'. Uno solo o tutti insieme; dopo mesi non ce ne si ricorda piu'.
#[test]
fn chi_c_era_gia_e_torna_uguale_non_e_un_arrivo() {
    let p = Prova::nuova();
    let da = p.t.join("da_parte");
    fs::create_dir(&da).unwrap();
    let nomi: Vec<String> = (0..60).map(|i| format!("{i}.txt")).collect();
    for n in &nomi {
        p.file(n, &format!("testo di {n}"));
    }
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    let sposta = |da: &Path, a: &Path| nomi.iter().for_each(|n| fs::rename(da.join(n), a.join(n)).unwrap());
    sposta(&p.d, &da);
    for ora in [100.0, 200.0, 300.0] {
        giro(&p.d, &mut stato, ora, 0.0);
    }
    assert!(stato.gia_presenti().is_empty() && stato.file.len() == 60);
    // salvato e riletto, come fa la riga di comando
    stato = serde_json::from_str(&serde_json::to_string(&stato).unwrap()).unwrap();
    sposta(&da, &p.d);
    for ora in [4000.0, 4100.0, 4200.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty());
    }
    assert_eq!(stato.gia_presenti().len(), 60);
    sposta(&p.d, &da);
    giro(&p.d, &mut stato, 5000.0, 0.0);
    giro(&p.d, &mut stato, 5000.0 + RICORDO_S, 0.0);
    assert!(stato.file.is_empty());
}

/// L'orologio del computer torna indietro: i file nuovi si smistano lo stesso.
#[test]
fn l_orologio_torna_indietro() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(100_000.0), 10.0, true, TUTTE);
    let f = p.file("nuovo.txt", "x");
    giro(&p.d, &mut stato, 100_100.0, 10.0);
    assert!(giro(&p.d, &mut stato, 500.0, 10.0).is_empty());
    assert_eq!(giro(&p.d, &mut stato, 511.0, 10.0), [f]);
    assert!(stato.letto == 511.0 && stato.acceso == 500.0);
}

/// Cambiare nome a un file che c'era gia' non ne fa un arrivo; uno solo per ognuno che sparisce.
#[test]
fn chi_c_era_gia_e_cambia_nome_resta_dov_e() {
    let p = Prova::nuova();
    let f = p.file("tesi.docx", "tesi");
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    let nuova = p.d.join("tesi finale.docx");
    fs::rename(&f, &nuova).unwrap();
    // una copia con la stessa data arriva insieme
    let copia = p.d.join("un'altra.docx");
    crate::sicuro::copia2(&nuova, &copia).unwrap();
    for ora in [100.0, 200.0] {
        giro(&p.d, &mut stato, ora, 0.0);
    }
    assert_eq!(giro(&p.d, &mut stato, 300.0, 0.0).len(), 1, "una delle due e' in piu'");
    // il nome di prima torna (un programma che tiene la copia di riserva): c'era gia' anche lui
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    fs::rename(&nuova, p.d.join("tesi finale.bak")).unwrap();
    giro(&p.d, &mut stato, 100.0, 0.0);
    fs::write(&nuova, "tesi riscritta").unwrap();
    for ora in [102.0, 200.0, 300.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty());
    }
}

#[test]
fn uno_lasciato_dov_e_torna_nuovo_quando_cambia() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    let f = p.file("export.csv", "A");
    giro(&p.d, &mut stato, 100.0, 0.0);
    assert_eq!(giro(&p.d, &mut stato, 200.0, 0.0), std::slice::from_ref(&f));
    stato.file.get_mut(&f.display().to_string()).unwrap().lasciato = true;
    assert!(giro(&p.d, &mut stato, 300.0, 0.0).is_empty());
    p.file("export.csv", "B, di domani");
    assert!(giro(&p.d, &mut stato, 400.0, 0.0).is_empty());
    assert_eq!(giro(&p.d, &mut stato, 500.0, 0.0), [f]);
}

/// Lo stesso stato con altre estensioni, o con la cartella scritta in un altro modo (riga di comando).
#[test]
fn altre_estensioni_e_altro_modo_di_scrivere_la_cartella() {
    let p = Prova::nuova();
    p.file("vecchia.jpg", "x");
    p.file("vecchio.pdf", "x");
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, PDF);
    for ora in [100.0, 200.0, 300.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty(), "la foto c'era gia'");
    }
    let altra = p.d.join("sotto").join("..");
    fs::create_dir(p.d.join("sotto")).unwrap();
    stato.riporta(&altra);
    for ora in [400.0, 500.0, 600.0] {
        assert!(giro(&altra, &mut stato, ora, 0.0).is_empty());
    }
    let nuovo = p.file("nuova.jpg", "n");
    giro(&altra, &mut stato, 700.0, 0.0);
    assert_eq!(giro(&altra, &mut stato, 800.0, 0.0), [altra.join(nuovo.file_name().unwrap())]);
}

/// Cambiano le estensioni: un arrivo di quelle di prima che aspettava resta un arrivo, chi non si guardava
/// no. E un file che non si guardava, rinominato in una di quelle, c'era gia'.
#[test]
fn le_estensioni_decidono_file_per_file() {
    let p = Prova::nuova();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, PDF);
    let bozza = p.file("bozza.doc", "arrivata e non guardata");
    let conto = p.file("conto.pdf", "arrivato");
    for ora in [100.0, 110.0] {
        passo(&p.d, &mut stato, Some(ora), 50.0, false, PDF);
    }
    assert!(!stato.file[&bozza.display().to_string()].gia);
    let anche_doc = &["pdf", "doc"];
    let pronti = |stato: &mut Stato, ora: f64| passo(&p.d, stato, Some(ora), 0.0, false, anche_doc);
    assert_eq!(pronti(&mut stato, 120.0), std::slice::from_ref(&conto));
    assert_eq!(stato.gia_presenti(), std::slice::from_ref(&bozza));
    fs::rename(&bozza, p.d.join("bozza finale.pdf")).unwrap();
    for ora in [200.0, 300.0, 400.0] {
        assert_eq!(pronti(&mut stato, ora), std::slice::from_ref(&conto));
    }
    // uno stato della 0.27.1: di quelli fuori dalle estensioni non c'e' traccia, e nemmeno di quali fossero
    p.file("vecchia.jpg", "v");
    stato.estensioni = None;
    giro(&p.d, &mut stato, 500.0, 0.0);
    assert!(stato.gia_presenti().len() == 1, "guardandole tutte non si sa: e' un arrivo come prima");
}

/// I dischi finti: cosa risponde il sistema per la cartella `nas` e per tutto il resto.
fn monta(p: &Prova, nas: &Path, disco: &str) {
    let (nas, disco) = (nas.to_path_buf(), disco.to_string());
    let finto: MontaggioFinto = Arc::new(move |c| if c.starts_with(&nas) { disco.clone() } else { "/|1".into() });
    p.innesta("osserva.montaggio", finto);
}

/// Il punto di montaggio di un disco di rete: senza il disco e' una cartella vuota che si legge bene.
/// `/mnt/nas` = il disco; `/` = la cartella del computer che sta sotto.
#[test]
fn un_disco_che_si_monta_dopo_non_e_una_pioggia_di_file_nuovi() {
    let p = Prova::nuova();
    let nas = p.d.join("nas");
    let staccato = p.d.join("staccato");
    fs::create_dir(&nas).unwrap();
    let c_e = |si: bool, disco: &str| {
        if si {
            fs::remove_dir_all(&nas).unwrap();
            fs::rename(&staccato, &nas).unwrap();
        } else {
            fs::rename(&nas, &staccato).unwrap();
            fs::create_dir(&nas).unwrap();
        }
        monta(&p, &nas, disco);
    };
    p.file("staccato/vecchio.pdf", "v");
    p.file("staccato/altro.pdf", "a");
    monta(&p, &nas, "/|1");
    // accesa mentre il disco non c'e'
    let mut stato = Stato::default();
    assert_eq!(leggi(&nas, &mut stato, Some(1.0), 0.0, true, TUTTE), Some(vec![]));
    c_e(true, "/mnt/nas|2");
    for ora in [100.0, 200.0, 300.0] {
        assert!(giro(&nas, &mut stato, ora, 0.0).is_empty());
    }
    assert!(stato.file.len() == 2 && stato.file.values().all(|v| v.gia));
    // il disco se ne va: quello che si sa resta, anche se intanto un programma scrive li' sotto
    c_e(false, "/|1");
    let prima = Stato { vuota: "/|1".into(), ..stato.clone() };
    assert_eq!(leggi(&nas, &mut stato, Some(400.0), 0.0, false, TUTTE), None);
    assert_eq!(stato, prima);
    let sotto = nas.join("scritto_sotto.txt");
    fs::write(&sotto, "da un programma, col disco staccato").unwrap();
    // chi quella cartella non l'aveva mai vista non sa da quando c'e'; chi l'aveva vista vuota si'
    let mut mai_vista = Stato { altro: None, vuota: String::new(), ..stato.clone() };
    for (i, ora) in [500.0, 520.0, 540.0].into_iter().enumerate() {
        assert_eq!(leggi(&nas, &mut mai_vista, Some(ora), 0.0, false, TUTTE), Some(vec![]));
        let pronti = if i == 0 { vec![] } else { vec![sotto.clone()] };
        assert_eq!(leggi(&nas, &mut stato, Some(ora), 0.0, false, TUTTE), Some(pronti));
    }
    // e torna: chi e' arrivato intanto e' nuovo, gli altri no
    let arrivato = p.file("staccato/arrivato.pdf", "n");
    c_e(true, "/mnt/nas|2");
    giro(&nas, &mut stato, 600.0, 0.0);
    assert_eq!(giro(&nas, &mut stato, 700.0, 0.0), [nas.join(arrivato.file_name().unwrap())]);
    // riaccesa sapendo dov'era: senza il disco si aspetta
    c_e(false, "/|1");
    let mut nuovo = Stato { disco: stato.disco.clone(), ..Default::default() };
    assert_eq!(leggi(&nas, &mut nuovo, Some(800.0), 0.0, true, TUTTE), None);
    assert_eq!(nuovo, Stato { disco: "/mnt/nas|2".into(), vuota: "/|1".into(), ..Default::default() });
    // se li' sotto c'e' qualcosa si prende per buono, e c'era gia'
    p.file("nas/scritto_sotto.txt", "s");
    let mut con_altro = nuovo.clone();
    for (i, ora) in [810.0, 820.0, 830.0].into_iter().enumerate() {
        assert_eq!(leggi(&nas, &mut con_altro, Some(ora), 0.0, i == 0, TUTTE), Some(vec![]));
    }
    assert_eq!((con_altro.disco.as_str(), con_altro.gia_presenti().len()), ("/|1", 1));
    // il disco non c'e' piu' davvero, i file sono stati portati qui: ognuno resta quello che era
    fs::remove_file(&sotto).unwrap();
    for n in ["arrivato.pdf", "vecchio.pdf"] {
        crate::sicuro::copia2(&staccato.join(n), &nas.join(n)).unwrap();
    }
    for ora in [900.0, 910.0, 920.0] {
        assert_eq!(leggi(&nas, &mut stato, Some(ora), 0.0, false, TUTTE), Some(vec![nas.join("arrivato.pdf")]));
    }
    assert_eq!(stato.disco, "/|1");
}

/// Il disco non c'e', la cartella che sta sotto e' stata vista vuota: quello che ci arriva dopo e' nuovo.
#[test]
fn un_file_salvato_a_disco_staccato_e_un_arrivo() {
    let p = Prova::nuova();
    let nas = p.d.join("nas");
    fs::create_dir(&nas).unwrap();
    monta(&p, &nas, "/|1");
    let mut stato = Stato { disco: "/mnt/nas|2".into(), ..Default::default() };
    assert_eq!(leggi(&nas, &mut stato, Some(1.0), 0.0, true, TUTTE), None);
    let f = p.file("nas/salvato.pdf", "s");
    let mut non_vista = Stato { vuota: String::new(), ..stato.clone() };
    giro(&nas, &mut stato, 100.0, 0.0);
    assert_eq!(giro(&nas, &mut stato, 110.0, 0.0), [f]);
    giro(&nas, &mut non_vista, 100.0, 0.0);
    assert!(giro(&nas, &mut non_vista, 110.0, 0.0).is_empty());
}

/// In un contenitore partito prima del NAS il posto e' lo stesso: cambia cosa c'e' sotto.
#[test]
fn lo_stesso_posto_con_sotto_un_altra_cosa() {
    let p = Prova::nuova();
    let nas = p.d.join("nas");
    p.file("nas/vecchio.pdf", "v");
    monta(&p, &nas, "/dati|2");
    let mut stato = Stato::default();
    passo(&nas, &mut stato, Some(1.0), 0.0, true, TUTTE);
    let via = p.d.join("staccato");
    for giro_n in 0..2 {
        let ora = 1000.0 * f64::from(giro_n);
        fs::rename(&nas, &via).unwrap();
        fs::create_dir(&nas).unwrap();
        monta(&p, &nas, "/dati|3");
        for i in 1..4 {
            assert!(giro(&nas, &mut stato, ora + 100.0 * f64::from(i), 0.0).is_empty());
        }
        fs::remove_dir(&nas).unwrap();
        fs::rename(&via, &nas).unwrap();
        monta(&p, &nas, "/dati|2");
        for i in 4..7 {
            assert!(giro(&nas, &mut stato, ora + 100.0 * f64::from(i), 0.0).is_empty());
        }
    }
    // uno stato svuotato dalla 0.27.1 col disco staccato: al primo giro non si sposta niente
    let mut stato: Stato = serde_json::from_str("{}").unwrap();
    for ora in [1.0, 100.0, 200.0] {
        assert!(giro(&nas, &mut stato, ora, 0.0).is_empty());
    }
}

/// Su Windows un disco che non c'e' non ha nessuna cartella.
#[cfg(windows)]
#[test]
fn su_windows_un_disco_che_manca_si_vede() {
    let p = Prova::nuova();
    assert!(disco_c_e(&p.d.join("nuova/ancora")).is_ok());
    assert!(disco_c_e(Path::new(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\ordinati")).is_err());
}

/// Il disco dove si smista e' staccato: i file non finiscono nella cartella che sta sotto.
#[test]
fn non_si_smista_su_un_disco_che_non_c_e() {
    let p = Prova::nuova();
    let nas = p.d.join("nas");
    let dest = nas.join("ordinati");
    fs::create_dir_all(&dest).unwrap();
    let posto = nas.display().to_string();
    monta(&p, &nas, &format!("{posto}|2"));
    let mut verso = String::new();
    assert!(si_arriva_a(&mut verso, &dest).is_ok() && si_arriva_a(&mut verso, &nas).is_ok());
    let buono = verso.clone();
    fs::remove_dir(&dest).unwrap();
    let sotto = format!("{}|1", p.d.display());
    monta(&p, &nas, &sotto);
    assert!(si_arriva_a(&mut verso, &dest).is_err());
    assert!(si_arriva_a(&mut verso, &nas).is_err(), "il posto di montaggio, vuoto");
    assert_eq!(verso, buono);
    // l'ha rifatta uno spostamento a disco staccato: il posto e' ancora quello del disco
    fs::create_dir(&dest).unwrap();
    p.file("nas/ordinati/PDF/finito_sotto.pdf", "x");
    assert!(si_arriva_a(&mut verso, &dest).is_err() && verso == buono);
    // un'altra destinazione, che col disco non c'entra
    assert!(si_arriva_a(&mut verso, &p.d.join("altrove")).is_ok());
    assert_eq!(verso, "/|1");
    // un contenitore partito prima del NAS: stesso posto, sotto un'altra cosa. Vuota si aspetta, piena no
    let mut verso = buono.clone();
    fs::remove_dir_all(&dest).unwrap();
    monta(&p, &nas, &format!("{posto}|3"));
    assert!(si_arriva_a(&mut verso, &dest).is_err() && si_arriva_a(&mut verso, &nas).is_err() && verso == buono);
    p.file("nas/ordinati/PDF/altro.pdf", "x");
    assert!(si_arriva_a(&mut verso, &dest).is_ok() && verso == format!("{posto}|3"));
    // e la seconda volta lo si dice com'e': il disco c'e', ma non e' quello
    let mut verso = buono.clone();
    fs::remove_dir_all(&dest).unwrap();
    assert!(si_arriva_a(&mut verso, &dest).unwrap_err().contains("cambiato"));
    // sparita anche la cartella di montaggio (chiavette su Linux, dischi di rete sul Mac)
    fs::remove_dir(&nas).unwrap();
    let tutta: MontaggioFinto = {
        let base = sotto.clone();
        Arc::new(move |_| base.clone())
    };
    p.innesta("osserva.montaggio", tutta);
    assert!(si_arriva_a(&mut verso, &dest).unwrap_err().contains("ordinati") && verso == buono);
    // mai saputo dov'era: si va
    assert!(si_arriva_a(&mut String::new(), &nas.join("nuova")).is_ok());
}

#[test]
fn cosa_e_successo_al_disco() {
    for (prima, ora, atteso) in [
        ("", "/", Cambio::Nessuno),
        ("/mnt/nas", "", Cambio::Nessuno),
        ("/mnt/nas", "/mnt/nas", Cambio::Nessuno),
        ("/mnt/nas", "/", Cambio::Via),
        ("/", "/mnt/nas", Cambio::Altro),
        ("/mnt/nas", "/mnt/nas/dentro", Cambio::Altro),
        ("/mnt/nas", "/mnt/nas2", Cambio::Altro),
        ("/mnt/nas|1", "/|2", Cambio::Via),
        ("/mnt/nas|1", "/mnt/nas|1", Cambio::Nessuno),
        ("/mnt/nas|1", "/mnt/nas|2", Cambio::Altro),
    ] {
        assert_eq!(cambio(prima, ora), atteso, "{prima:?} {ora:?}");
    }
}

#[test]
fn un_file_rimesso_dal_cestino_non_e_un_arrivo() {
    let p = Prova::nuova();
    let f = p.file("foto.jpg", "x");
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(0.0), 0.0, true, TUTTE);
    {
        let _giro = crate::sicuro::GiroCestino::nuovo("prova");
        crate::sicuro::cestino(&f, true).unwrap();
    }
    giro(&p.d, &mut stato, 100.0, 0.0);
    giro(&p.d, &mut stato, 120.0, 0.0);
    assert!(stato.file.values().all(|v| v.sparito));
    stato.file.clear(); // non ce ne si ricorda piu': resta solo quello che ha scritto l'annullamento
    let registro = crate::sicuro::elenco_registri().remove(0);
    let registro = PathBuf::from(registro["file"].as_str().unwrap());
    assert_eq!(crate::sicuro::annulla_registro(&registro).unwrap(), (1, vec![]));
    assert!(f.is_file());
    for ora in [200.0, 300.0, 400.0] {
        assert!(giro(&p.d, &mut stato, ora, 0.0).is_empty());
    }
}

/// Un file arrivato, spostato e rimesso fra una lettura e l'altra: chi sorveglia non l'ha mai visto mancare.
#[test]
fn rimesso_fra_una_lettura_e_l_altra() {
    let p = Prova::nuova();
    let ora = adesso_s();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(ora - 100.0), 0.0, true, TUTTE);
    let (uguale, cambiato) = (p.file("uguale.txt", "u"), p.file("cambiato.txt", "c"));
    giro(&p.d, &mut stato, ora - 50.0, 10.0);
    let via = [(uguale.clone(), p.t.join("u.txt")), (cambiato.clone(), p.t.join("c.txt"))];
    let registro = crate::sposta::esegui(&via, false, None, None, None).registro.unwrap();
    assert_eq!(crate::sicuro::annulla_registro(&registro).unwrap().0, 2);
    p.file("cambiato.txt", "aperto e salvato subito");
    for i in 1..4 {
        assert!(giro(&p.d, &mut stato, ora + 100.0 * f64::from(i), 0.0).is_empty());
    }
    assert!(stato.file.values().all(|v| v.gia));
}

/// Rimesso, modificato prima che chi sorveglia lo veda: resta. Rimesso, cancellato, e riaccesa la
/// sorveglianza: lo stesso file ricopiato e' un arrivo.
#[test]
fn quando_un_file_rimesso_torna_a_essere_un_arrivo() {
    let p = Prova::nuova();
    let ora = adesso_s();
    let mut stato = Stato::default();
    passo(&p.d, &mut stato, Some(ora - 5.0), 0.0, true, TUTTE);
    let f = p.file("foto.jpg", "x");
    let copia = p.t.join("scheda.jpg");
    crate::sicuro::copia2(&f, &copia).unwrap();
    let registro = crate::sposta::esegui(&[(f.clone(), p.t.join("foto.jpg"))], false, None, None, None).registro.unwrap();
    giro(&p.d, &mut stato, ora, 0.0);
    crate::sicuro::annulla_registro(&registro).unwrap();
    let mut altro = stato.clone();
    p.file("foto.jpg", "ritoccata");
    for i in 1..4 {
        assert!(giro(&p.d, &mut stato, ora + 5.0 * f64::from(i), 0.0).is_empty());
    }
    fs::remove_file(&f).unwrap();
    passo(&p.d, &mut altro, Some(ora + 3600.0), 0.0, true, TUTTE);
    crate::sicuro::copia2(&copia, &f).unwrap();
    giro(&p.d, &mut altro, ora + 3700.0, 0.0);
    assert_eq!(giro(&p.d, &mut altro, ora + 3800.0, 0.0), [f]);
}

#[test]
fn stati_di_prima_e_di_adesso_si_leggono() {
    let mut stato = Stato { disco: "/mnt/nas".into(), letto: 5.5, estensioni: Some(vec![".pdf".into()]), ..Default::default() };
    stato.file.insert("/mnt/nas/a.pdf".into(), Visto::nuovo((1, 2), 3.0, true));
    stato.altro = Some(Box::new(("/|1".into(), stato.file.clone())));
    let testo = serde_json::to_string(&stato).unwrap();
    assert_eq!(serde_json::from_str::<Stato>(&testo).unwrap(), stato);
    assert_eq!(serde_json::from_str::<Stato>("{}").unwrap(), Stato::default());
}

/// Annullare tanti file grossi fra due dischi dura ore: ognuno si segna quando tocca a lui, e di nuovo
/// quando e' arrivato, se no chi si accende a meta' prende gli ultimi per arrivi.
#[test]
fn un_annullamento_lento_segna_ogni_file_quando_arriva() {
    let p = Prova::nuova();
    let mosse = ["a.txt", "b.txt"].map(|n| (p.file(n, n), p.t.join(n)));
    let registro = crate::sposta::esegui(&mosse, false, None, None, None).registro.unwrap();
    p.innesta("sicuro.stesso_disco", false);
    assert_eq!(crate::sicuro::annulla_registro(&registro).unwrap(), (2, vec![]));
    let righe = fs::read_to_string(crate::ambiente::cartella_dati().join("rimessi.jsonl")).unwrap();
    let nomi: Vec<char> = righe.lines().filter_map(|r| r.find(".txt").and_then(|i| r[..i].chars().last())).collect();
    assert!(nomi == ['b', 'b', 'a', 'a'] || nomi == ['a', 'a', 'b', 'b'], "{nomi:?}");
}

/// Lo stesso nome sul disco e nella cartella che sta sotto: quello arrivato sul disco mentre era staccato e' un
/// arrivo, anche se sotto un altro file con quel nome c'era gia'.
#[test]
fn lo_stesso_nome_sotto_non_nasconde_un_arrivo() {
    let p = Prova::nuova();
    let (nas, staccato, sotto) = (p.d.join("nas"), p.d.join("staccato"), p.d.join("sotto"));
    p.file("nas/vecchio.pdf", "v");
    p.file("sotto/scan.pdf", "quello del computer");
    monta(&p, &nas, "/mnt/nas|2");
    let mut stato = Stato::default();
    leggi(&nas, &mut stato, Some(1.0), 0.0, true, TUTTE).unwrap();
    fs::rename(&nas, &staccato).unwrap();
    fs::rename(&sotto, &nas).unwrap();
    monta(&p, &nas, "/|1");
    assert!(giro(&nas, &mut stato, 100.0, 0.0).is_empty());
    assert!(giro(&nas, &mut stato, 105.0, 0.0).is_empty(), "c'era gia'");
    p.file("staccato/scan.pdf", "arrivato sul NAS");
    fs::rename(&nas, &sotto).unwrap();
    fs::rename(&staccato, &nas).unwrap();
    monta(&p, &nas, "/mnt/nas|2");
    giro(&nas, &mut stato, 107.0, 0.0);
    assert_eq!(giro(&nas, &mut stato, 200.0, 0.0), [nas.join("scan.pdf")]);
}
