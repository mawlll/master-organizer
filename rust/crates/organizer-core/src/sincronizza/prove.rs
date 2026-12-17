// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di Sincronizza, su cartelle di prova e col Cestino di prova.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::prova::Prova;
use crate::sicuro::CopiaFinta;

/// Un istante fisso: le date dei file si mettono a partire da qui.
fn base() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

/// Mette al file la data di modifica `base + secondi`.
fn data(p: &Path, secondi: u64) {
    let f = fs::File::options().write(true).open(p).unwrap();
    f.set_times(fs::FileTimes::new().set_modified(base() + Duration::from_secs(secondi))).unwrap();
}

fn file(p: &Prova, rel: &str, testo: &str, secondi: u64) -> PathBuf {
    let f = p.file(rel, testo);
    data(&f, secondi);
    f
}

/// Origine «O» e destinazione «D» dentro la cartella di prova; nessun browser vero.
fn coppia(p: &Prova, modo: Modo) -> Coppia {
    p.innesta("browser.radici", Vec::<browser::Radice>::new());
    fs::create_dir_all(p.d.join("O")).unwrap();
    fs::create_dir_all(p.d.join("D")).unwrap();
    Coppia::nuova("prova", &p.d.join("O"), &p.d.join("D"), modo)
}

fn categoria(piano: &Piano, rel: &str) -> Option<Categoria> {
    piano.voci.iter().find(|v| v.rel == rel).map(|v| v.categoria)
}

/// I file provvisori rimasti sotto la cartella.
fn provvisori(c: &Path) -> Vec<PathBuf> {
    sicuro::tutti(c, true, None).filter(|p| crate::base::nome(p).starts_with(".orgtmp_")).collect()
}

fn leggi(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn nel_cestino(p: &Prova) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(&p.cestino)
        .map(|r| r.flatten().map(|x| x.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn modifica(p: &Path) -> SystemTime {
    fs::metadata(p).unwrap().modified().unwrap()
}

/// Ogni caso in un colpo: nuovo, cambiato, uguale, uguale con un'altra data, conflitto, solo in
/// destinazione, cartella vuota.
fn tutti_i_casi(p: &Prova) {
    file(p, "O/nuovo.txt", "nuovo", 100);
    file(p, "O/cambiato.txt", "versione nuova", 200);
    file(p, "D/cambiato.txt", "vecchia", 100);
    file(p, "O/uguale.txt", "stesso", 100);
    file(p, "D/uguale.txt", "stesso", 100);
    file(p, "O/altra data.txt", "identico", 500);
    file(p, "D/altra data.txt", "identico", 100);
    file(p, "O/conflitto.txt", "origine", 100);
    file(p, "D/conflitto.txt", "destinazione più nuova", 900);
    file(p, "D/solo qui.txt", "solo", 100);
    fs::create_dir_all(p.d.join("O/vuota/dentro")).unwrap();
}

#[test]
fn ogni_categoria() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    tutti_i_casi(&p);
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(categoria(&piano, "nuovo.txt"), Some(Categoria::Nuovo));
    assert_eq!(categoria(&piano, "cambiato.txt"), Some(Categoria::Cambiato));
    assert_eq!(categoria(&piano, "uguale.txt"), Some(Categoria::Uguale));
    assert_eq!(categoria(&piano, "altra data.txt"), Some(Categoria::Uguale)); // identico: letto e uguale
    assert_eq!(categoria(&piano, "conflitto.txt"), Some(Categoria::Conflitto));
    assert_eq!(categoria(&piano, "solo qui.txt"), Some(Categoria::SoloDestinazione));
    assert_eq!(piano.cartelle, ["vuota", "vuota/dentro"]);
    assert_eq!(piano.quanti(Categoria::Uguale), 2);
    assert!(piano.illeggibili.is_empty() && piano.saltati.is_empty() && !piano.incompleto);
    // il confronto non tocca niente
    assert!(!p.d.join("D/nuovo.txt").exists() && !p.cestino.exists());
}

#[test]
fn tolleranza_di_due_secondi() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    // stessa dimensione, data a meno di 2 s: uguale senza leggere (FAT ed exFAT)
    file(&p, "O/vicino.txt", "AAAA", 101);
    file(&p, "D/vicino.txt", "BBBB", 100);
    // 3 s: si legge il contenuto, diverso e la destinazione e' piu' vecchia = cambiato
    file(&p, "O/lontano.txt", "AAAA", 103);
    file(&p, "D/lontano.txt", "BBBB", 100);
    // destinazione piu' nuova di 2 s esatti: non e' ancora un conflitto
    file(&p, "O/pari.txt", "uno", 100);
    file(&p, "D/pari.txt", "due!", 102);
    // destinazione piu' nuova di 3 s, contenuto diverso: conflitto
    file(&p, "O/dopo.txt", "uno", 100);
    file(&p, "D/dopo.txt", "due!", 103);
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(categoria(&piano, "vicino.txt"), Some(Categoria::Uguale));
    assert_eq!(categoria(&piano, "lontano.txt"), Some(Categoria::Cambiato));
    assert_eq!(categoria(&piano, "pari.txt"), Some(Categoria::Cambiato));
    assert_eq!(categoria(&piano, "dopo.txt"), Some(Categoria::Conflitto));
}

#[test]
fn copia_aggiorna_e_non_toglie_niente() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    tutti_i_casi(&p);
    let piano = confronta(&c, None, None).unwrap();
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.copiati, r.aggiornati, r.conflitti_saltati, r.al_cestino, r.cartelle), (1, 1, 1, 0, 2));
    assert!(r.non_riusciti.is_empty() && !r.fermato, "{:?}", r.non_riusciti);
    let d = p.d.join("D");
    assert_eq!(leggi(&d.join("nuovo.txt")), "nuovo");
    assert_eq!(leggi(&d.join("cambiato.txt")), "versione nuova");
    // la data dell'origine resta sui file copiati
    assert_eq!(modifica(&d.join("nuovo.txt")), modifica(&p.d.join("O/nuovo.txt")));
    assert_eq!(modifica(&d.join("cambiato.txt")), modifica(&p.d.join("O/cambiato.txt")));
    // la versione vecchia e' nel Cestino, recuperabile
    assert_eq!(nel_cestino(&p), ["cambiato.txt"]);
    assert_eq!(leggi(&p.cestino.join("cambiato.txt")), "vecchia");
    // conflitto saltato, «solo qui» resta, cartelle vuote create
    assert_eq!(leggi(&d.join("conflitto.txt")), "destinazione più nuova");
    assert!(d.join("solo qui.txt").is_file() && d.join("vuota/dentro").is_dir());
    assert!(provvisori(&d).is_empty());
    // di nuovo: niente da fare
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(piano.quanti(Categoria::Nuovo) + piano.quanti(Categoria::Cambiato), 0);
    assert!(piano.cartelle.is_empty());
}

#[test]
fn conflitto_con_le_tre_scelte() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    for n in ["salta", "entrambi", "origine"] {
        file(&p, &format!("O/{n}.txt"), "da origine", 100);
        file(&p, &format!("D/{n}.txt"), "da destinazione", 900);
    }
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(piano.quanti(Categoria::Conflitto), 3);
    let scelte: Scelte = [
        ("salta.txt".to_string(), Scelta::Salta),
        ("entrambi.txt".to_string(), Scelta::TieniEntrambi),
        ("origine.txt".to_string(), Scelta::UsaOrigine),
    ]
    .into_iter()
    .collect();
    assert_eq!(piano.byte_da_copiare(&scelte), 2 * "da origine".len() as u64);
    let r = applica(&piano, &scelte, None, None).unwrap();
    assert_eq!((r.conflitti_saltati, r.tenuti_entrambi, r.aggiornati), (1, 1, 1), "{:?}", r.non_riusciti);
    let d = p.d.join("D");
    assert_eq!(leggi(&d.join("salta.txt")), "da destinazione");
    assert_eq!(leggi(&d.join("entrambi.txt")), "da destinazione");
    assert_eq!(leggi(&d.join("entrambi (2).txt")), "da origine");
    assert_eq!(leggi(&d.join("origine.txt")), "da origine");
    assert_eq!(nel_cestino(&p), ["origine.txt"]);
    assert_eq!(leggi(&p.cestino.join("origine.txt")), "da destinazione");
}

#[test]
fn specchio_manda_al_cestino_e_si_annulla() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    file(&p, "O/a.txt", "a", 100);
    let via = file(&p, "D/vecchio/extra.txt", "solo qui", 100);
    let mut piano = confronta(&c, None, None).unwrap();
    assert!(piano.toglie());
    // l'unico file della destinazione andrebbe via: serve il si' esplicito
    assert!(piano.molte_rimozioni());
    assert!(matches!(applica(&piano, &Scelte::new(), None, None), Err(Errore::Valore(_))));
    assert!(via.exists() && !p.d.join("D/a.txt").exists());
    piano.consenti_molte_rimozioni = true;
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.copiati, r.al_cestino), (1, 1));
    assert!(!via.exists());
    assert_eq!(nel_cestino(&p), ["extra.txt"]);
    // un registro «cestino» col nome della coppia: dal Registro torna dov'era
    let registri = sicuro::elenco_registri();
    let reg = registri.iter().find(|d| d.get("tipo").and_then(Value::as_str) == Some("cestino")).unwrap();
    assert!(reg["descrizione"].as_str().unwrap().contains("prova"));
    let (rimessi, problemi) = sicuro::annulla_registro(Path::new(reg["file"].as_str().unwrap())).unwrap();
    assert_eq!((rimessi, problemi.len()), (1, 0));
    assert_eq!(leggi(&via), "solo qui");
}

#[test]
fn specchio_incompleto_non_toglie() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    let resta = file(&p, "D/extra.txt", "x", 100);
    let mut piano = confronta(&c, None, None).unwrap();
    piano.incompleto = true; // una cartella dell'origine non letta
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!(r.al_cestino, 0);
    assert_eq!(r.avvisi.len(), 1);
    assert!(resta.exists());
}

#[test]
fn cartelle_rifiutate() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    let dentro = Coppia { destinazione: p.d.join("O/sotto"), ..c.clone() };
    fs::create_dir_all(&dentro.destinazione).unwrap();
    assert!(matches!(dentro.controlla(), Err(Errore::Valore(_))));
    let sopra = Coppia { origine: p.d.join("D/giu"), ..c.clone() };
    fs::create_dir_all(&sopra.origine).unwrap();
    assert!(matches!(sopra.controlla(), Err(Errore::Valore(_))));
    let stessa = Coppia { destinazione: p.d.join("O"), ..c.clone() };
    assert!(stessa.controlla().is_err());
    let manca = Coppia { destinazione: p.d.join("non c'è"), ..c.clone() };
    assert!(manca.controlla().is_err());
    let senza_nome = Coppia { nome: "  ".into(), ..c.clone() };
    assert!(senza_nome.controlla().is_err());
    assert!(metti(dentro).is_err() && carica().is_empty());
    // dentro i profili di un browser: ne' origine ne' destinazione
    let ud = p.d.join("D/ud");
    fs::create_dir_all(ud.join("Default")).unwrap();
    p.innesta(
        "browser.radici",
        vec![browser::Radice {
            browser: "Chrome".into(),
            tipo: "chrome".into(),
            chiave: "chrome".into(),
            dati: ud,
            ..browser::Radice::default()
        }],
    );
    assert!(c.controlla().is_err()); // D contiene i profili
    assert!(confronta(&c, None, None).is_err());
}

#[cfg(windows)]
#[test]
fn giunzione_saltata_e_mai_toccata() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    fs::write(fuori.join("f.txt"), "fuori").unwrap();
    if !crate::prova::giunzione(&p.d.join("O/link"), &fuori) {
        return;
    }
    // nella destinazione, dietro lo stesso nome, un file vero: non si toglie
    let dietro = file(&p, "D/link/f.txt", "dietro", 100);
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(piano.saltati.len(), 1);
    assert!(piano.voci.is_empty(), "{:?}", piano.voci);
    applica(&piano, &Scelte::new(), None, None).unwrap();
    assert!(dietro.exists() && fuori.join("f.txt").exists());
    crate::prova::togli_giunzione(&p.d.join("O/link"));
}

#[test]
fn fermato_a_meta_senza_file_rovinati() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    for n in ["a", "b", "c"] {
        file(&p, &format!("O/{n}.txt"), &format!("contenuto {n}"), 100);
    }
    let piano = confronta(&c, None, None).unwrap();
    let ferma = Ferma::nuovo();
    let f2 = ferma.clone();
    // la copia di «b» si interrompe a meta' (disco staccato) e chi usa il programma preme Ferma
    let finta: CopiaFinta = Arc::new(move |da: &Path, tmp: &Path| {
        if crate::base::nome(da) == "b.txt" {
            fs::write(tmp, "cont")?;
            f2.ferma();
            return Err(io::Error::other("staccato"));
        }
        fs::copy(da, tmp).map(|_| ())
    });
    p.innesta("sicuro.copy2", finta);
    let r = applica(&piano, &Scelte::new(), Some(&ferma), None).unwrap();
    assert!(r.fermato);
    assert_eq!((r.copiati, r.non_riusciti.len()), (1, 1));
    let d = p.d.join("D");
    assert_eq!(leggi(&d.join("a.txt")), "contenuto a");
    assert!(!d.join("b.txt").exists() && !d.join("c.txt").exists());
    assert!(provvisori(&d).is_empty());
}

#[test]
fn confronto_fermato_e_annullato() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    file(&p, "O/a.txt", "a", 100);
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(matches!(confronta(&c, Some(&ferma), None), Err(Errore::Annullato)));
}

#[test]
fn nomi_strani() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    let nomi = [
        "[a] b.txt",
        "due  spazi.txt",
        "àccènti è ù.txt",
        "\u{65e5}\u{672c}.txt",
        "faccina \u{1f600}.txt",
        "sotto [x]/y [1].txt",
    ];
    for (i, n) in nomi.iter().enumerate() {
        file(&p, &format!("O/{n}"), &format!("n{i}"), 100);
    }
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(piano.quanti(Categoria::Nuovo), nomi.len());
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!(r.copiati, nomi.len(), "{:?}", r.non_riusciti);
    for (i, n) in nomi.iter().enumerate() {
        assert_eq!(leggi(&p.d.join("D").join(n)), format!("n{i}"));
    }
    assert_eq!(confronta(&c, None, None).unwrap().quanti(Categoria::Uguale), nomi.len());
}

#[test]
fn file_solo_cloud_saltati_e_contati() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    let nuvola = file(&p, "O/nuvola.txt", "in rete", 100);
    let gemello_o = file(&p, "O/gemello.txt", "in rete", 900);
    let gemello_d = file(&p, "D/gemello.txt", "vecchio!", 100);
    p.innesta("nuvola.solo_cloud", vec![nuvola, gemello_o]);
    let piano = confronta(&c, None, None).unwrap();
    assert_eq!(piano.solo_cloud.len(), 2);
    assert!(piano.voci.is_empty(), "{:?}", piano.voci); // il gemello in destinazione non e' «solo qui»
    applica(&piano, &Scelte::new(), None, None).unwrap();
    assert!(!p.d.join("D/nuvola.txt").exists());
    assert_eq!(leggi(&gemello_d), "vecchio!");
}

#[test]
fn disco_pieno_non_comincia() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    file(&p, "O/grande.bin", "0123456789", 100);
    let piano = confronta(&c, None, None).unwrap();
    p.innesta("archivi.spazio_libero", 5u64);
    assert!(matches!(applica(&piano, &Scelte::new(), None, None), Err(Errore::Valore(_))));
    assert!(!p.d.join("D/grande.bin").exists());
}

#[test]
fn senza_cestino_la_vecchia_resta() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    file(&p, "O/x.txt", "nuova", 200);
    let vecchia = file(&p, "D/x.txt", "vecchia", 100);
    let piano = confronta(&c, None, None).unwrap();
    p.innesta("sicuro.senza_cestino", true);
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.aggiornati, r.non_riusciti.len()), (0, 1));
    assert_eq!(leggi(&vecchia), "vecchia");
    assert!(provvisori(&p.d.join("D")).is_empty());
}

/// Origine e destinazione con file uguali, piu' quelli dati: lo Specchio toglie poco.
fn con_uguali(p: &Prova, n: usize) {
    for i in 0..n {
        file(p, &format!("O/u{i}.txt"), "uguale", 100);
        file(p, &format!("D/u{i}.txt"), "uguale", 100);
    }
}

/// ALTA 1: tutto cio' che va nel Cestino in un giro deve starci insieme; se non ci sta (o non si
/// sa), i cambiati non si aggiornano e niente si toglie, coi motivi; i nuovi si copiano lo stesso.
#[test]
fn cestino_troppo_piccolo_niente_nel_cestino() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    con_uguali(&p, 4);
    file(&p, "O/nuovo.txt", "nuovo", 100);
    file(&p, "O/x.txt", "nuova versione", 200);
    let vecchia = file(&p, "D/x.txt", "vecchia", 100);
    let extra = file(&p, "D/extra.txt", "in piu'", 100);
    let piano = confronta(&c, None, None).unwrap();
    assert!(!piano.molte_rimozioni());
    let byte = ("vecchia".len() + "in piu'".len()) as u64;
    for capacita in [Some(byte - 1), None] {
        p.innesta("cestino.capacita", capacita);
        let r = applica(&piano, &Scelte::new(), None, None).unwrap();
        assert_eq!((r.aggiornati, r.al_cestino, r.non_riusciti.len()), (0, 0, 2), "{capacita:?} {r:?}");
        assert!(!r.avvisi.is_empty());
        assert_eq!((leggi(&vecchia), leggi(&extra)), ("vecchia".to_string(), "in piu'".to_string()));
        assert!(nel_cestino(&p).is_empty());
        fs::remove_file(p.d.join("D/nuovo.txt")).unwrap(); // il nuovo si e' copiato: via per il giro dopo
    }
    // ci sta giusto: tutto fatto
    p.innesta("cestino.capacita", Some(byte));
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.copiati, r.aggiornati, r.al_cestino, r.non_riusciti.len()), (1, 1, 1, 0), "{r:?}");
}

/// Un percorso troppo lungo per il Cestino: non ci si manda, contato col motivo.
#[test]
fn percorso_lungo_non_va_nel_cestino() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    con_uguali(&p, 4);
    let lungo = file(&p, "D/un nome molto molto lungo da togliere.txt", "x", 100);
    let corto = file(&p, "D/c.txt", "y", 100);
    let piano = confronta(&c, None, None).unwrap();
    let limite = sicuro::assoluto(&corto).to_string_lossy().encode_utf16().count() + 5;
    p.innesta("cestino.lunghezza_massima", limite);
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.al_cestino, r.non_riusciti.len()), (1, 1), "{r:?}");
    assert!(lungo.exists() && !corto.exists());
}

/// Specchio con l'origine vuota (disco staccato) e la destinazione piena: rifiutato.
#[test]
fn specchio_con_origine_vuota_rifiutato() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    let f = file(&p, "D/caro.txt", "dati veri", 100);
    let mut piano = confronta(&c, None, None).unwrap();
    assert!(piano.origine_vuota());
    piano.consenti_molte_rimozioni = true; // nemmeno col si'
    assert!(matches!(applica(&piano, &Scelte::new(), None, None), Err(Errore::Valore(_))));
    assert!(f.exists());
}

/// Molte rimozioni: piu' della meta' dei file della destinazione serve il si'.
#[test]
fn specchio_molte_rimozioni() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    con_uguali(&p, 2);
    for n in ["a", "b", "c"] {
        file(&p, &format!("D/{n}.txt"), n, 100);
    }
    let piano = confronta(&c, None, None).unwrap();
    assert!(piano.molte_rimozioni()); // 3 su 5
    assert!(applica(&piano, &Scelte::new(), None, None).is_err());
    assert_eq!(nel_cestino(&p).len(), 0);
    file(&p, "O/a.txt", "a", 100);
    file(&p, "O/b.txt", "b", 100);
    let piano = confronta(&c, None, None).unwrap();
    assert!(!piano.molte_rimozioni()); // 1 su 5
    assert_eq!(applica(&piano, &Scelte::new(), None, None).unwrap().al_cestino, 1);
}

/// Sovrapposizioni: due Specchi nella stessa cartella, una destinazione che e' (o contiene) un
/// backup.
#[test]
fn destinazioni_sovrapposte_rifiutate() {
    let p = Prova::nuova();
    let c = metti(coppia(&p, Modo::Specchio)).unwrap();
    fs::create_dir_all(p.d.join("O2")).unwrap();
    fs::create_dir_all(p.d.join("D/sotto")).unwrap();
    // un altro Specchio nella stessa destinazione o dentro: no; una Copia: si'
    assert!(metti(Coppia::nuova("due", &p.d.join("O2"), &p.d.join("D"), Modo::Specchio)).is_err());
    assert!(metti(Coppia::nuova("tre", &p.d.join("O2"), &p.d.join("D/sotto"), Modo::Specchio)).is_err());
    metti(Coppia::nuova("copia", &p.d.join("O2"), &p.d.join("D/sotto"), Modo::Copia)).unwrap();
    // la stessa coppia si risalva
    metti(c.clone()).unwrap();
    // dentro un backup (il suo file sopra) o con un backup dentro
    let b = p.d.join("B/processo");
    fs::create_dir_all(b.join("2026-03-01_100000")).unwrap();
    fs::write(b.join(FILE_DEL_BACKUP[2]), "abc").unwrap();
    assert!(Coppia::nuova("x", &p.d.join("O2"), &b.join("2026-03-01_100000"), Modo::Copia).controlla().is_err());
    let sopra = Coppia::nuova("y", &p.d.join("O2"), &p.d.join("B"), Modo::Copia);
    sopra.controlla().unwrap();
    assert!(matches!(confronta(&sopra, None, None), Err(Errore::Valore(_))));
}

/// Un file nuovo che non si copia perche' il nome c'e' gia' con maiuscole diverse: il file della
/// destinazione con quel nome non si toglie nello stesso giro.
#[cfg(windows)]
#[test]
fn maiuscole_il_file_rifiutato_non_si_toglie() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    con_uguali(&p, 4);
    file(&p, "O/Foto.txt", "origine", 100);
    let resta = file(&p, "D/foto.txt", "destinazione", 100);
    let mut piano = confronta(&c, None, None).unwrap();
    // come su un disco che distingue le maiuscole nel confronto ma non nei nomi
    piano.voci.retain(|v| v.categoria == Categoria::Uguale);
    let o = p.d.join("O/Foto.txt");
    let md_o = fs::metadata(&o).unwrap();
    let md_d = fs::metadata(&resta).unwrap();
    piano.voci.push(Voce {
        rel: "Foto.txt".into(),
        categoria: Categoria::Nuovo,
        origine: Some(o),
        destinazione: p.d.join("D/Foto.txt"),
        byte_origine: md_o.len(),
        byte_destinazione: 0,
        data_origine: secondi(&md_o),
        data_destinazione: None,
    });
    piano.voci.push(Voce {
        rel: "foto.txt".into(),
        categoria: Categoria::SoloDestinazione,
        origine: None,
        destinazione: resta.clone(),
        byte_origine: 0,
        byte_destinazione: md_d.len(),
        data_origine: None,
        data_destinazione: secondi(&md_d),
    });
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.copiati, r.al_cestino, r.non_riusciti.len()), (0, 0, 2), "{r:?}");
    assert_eq!(leggi(&resta), "destinazione");
}

/// Un file «solo in destinazione» finito dietro una giunzione dopo il confronto: non si tocca.
#[cfg(windows)]
#[test]
fn solo_destinazione_dietro_una_giunzione_non_si_toglie() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    con_uguali(&p, 4);
    file(&p, "D/sotto/x.txt", "x", 100);
    let piano = confronta(&c, None, None).unwrap();
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    let altrove = fuori.join("x.txt");
    fs::write(&altrove, "x").unwrap();
    data(&altrove, 100);
    fs::rename(p.d.join("D/sotto"), p.d.join("D/sotto_vera")).unwrap();
    if !crate::prova::giunzione(&p.d.join("D/sotto"), &fuori) {
        return;
    }
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!((r.al_cestino, r.non_riusciti.len()), (0, 1), "{r:?}");
    assert!(altrove.exists());
    crate::prova::togli_giunzione(&p.d.join("D/sotto"));
}

#[test]
fn cambiato_dopo_il_confronto_non_si_tocca() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Specchio);
    file(&p, "O/x.txt", "nuova", 200);
    let x = file(&p, "D/x.txt", "vecchia", 100);
    let extra = file(&p, "D/extra.txt", "e", 100);
    let piano = confronta(&c, None, None).unwrap();
    file(&p, "D/x.txt", "scritta adesso", 300);
    file(&p, "D/extra.txt", "anche questa", 300);
    let r = applica(&piano, &Scelte::new(), None, None).unwrap();
    assert_eq!(r.non_riusciti.len(), 2);
    assert_eq!((leggi(&x), leggi(&extra)), ("scritta adesso".to_string(), "anche questa".to_string()));
    assert!(nel_cestino(&p).is_empty());
}

#[test]
fn elenco_salvato_con_id_stabile() {
    let p = Prova::nuova();
    let c = coppia(&p, Modo::Copia);
    let salvata = metti(c.clone()).unwrap();
    assert_eq!(salvata.id, c.id);
    let altra = metti(Coppia { id: String::new(), nome: "  seconda   coppia ".into(), ..c.clone() }).unwrap();
    assert_eq!(altra.nome, "seconda coppia");
    assert!(!altra.id.is_empty() && altra.id != c.id);
    // modificata: stesso id, stesso posto
    metti(Coppia { modo: Modo::Specchio, ..salvata.clone() }).unwrap();
    let tutte = carica();
    assert_eq!(tutte.len(), 2);
    assert_eq!((tutte[0].id.as_str(), tutte[0].modo), (c.id.as_str(), Modo::Specchio));
    assert_eq!(trova(&altra.id).unwrap().nome, "seconda coppia");
    // togliere la coppia non tocca i file
    let f = file(&p, "O/resta.txt", "r", 100);
    assert!(togli(&c.id).unwrap());
    assert!(!togli(&c.id).unwrap());
    assert_eq!(carica().len(), 1);
    assert!(f.exists());
    // una voce rovinata nel file non porta via le altre
    let mut v = carica();
    v.push(Coppia::default());
    let mut grezze = json!(v);
    grezze.as_array_mut().unwrap().push(json!("rotta"));
    impostazioni::metti(CHIAVE, grezze).unwrap();
    assert_eq!(carica().len(), 1);
}
