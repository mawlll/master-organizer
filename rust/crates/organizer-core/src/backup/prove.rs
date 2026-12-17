// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi del backup, su cartelle di prova, col Cestino di prova e l'orologio finto.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;

use super::*;
use crate::pianifica::{CreaFinto, TogliFinto};
use crate::prova::Prova;
use crate::sicuro::CopiaFinta;

/// Il giorno `g` di marzo 2026 all'ora `h`.
fn giorno(g: u32, h: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 3, g).unwrap().and_hms_opt(h, 0, 0).unwrap()
}

/// Un file con la data di modifica fissa (`secondi` dopo un istante di base).
fn file(p: &Prova, rel: &str, testo: &str, secondi: u64) -> PathBuf {
    let f = p.file(rel, testo);
    let quando: SystemTime = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secondi);
    fs::File::options().write(true).open(&f).unwrap().set_times(fs::FileTimes::new().set_modified(quando)).unwrap();
    f
}

/// Origine «O», destinazione «D»; nessun browser vero, l'orologio al primo marzo.
fn processo(p: &Prova) -> Processo {
    p.innesta("browser.radici", Vec::<browser::Radice>::new());
    p.innesta("backup.adesso", giorno(1, 10));
    fs::create_dir_all(p.d.join("O")).unwrap();
    fs::create_dir_all(p.d.join("D")).unwrap();
    Processo::nuovo("prova", &[p.d.join("O")], &p.d.join("D"))
}

fn giro_il(p: &Prova, k: &Processo, quando: NaiveDateTime) -> Rapporto {
    p.innesta("backup.adesso", quando);
    esegui(k, Opzioni::default(), None, None).unwrap()
}

fn leggi(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn nomi_in(c: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(c)
        .map(|r| r.flatten().map(|x| x.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn nel_cestino(p: &Prova) -> Vec<String> {
    nomi_in(&p.cestino)
}

/// Le versioni messe da parte (potate o interrotte).
fn da_parte(k: &Processo) -> Vec<String> {
    nomi_in(&k.radice().join(DA_SVUOTARE))
}

/// Lo stesso file sul disco (hard link)? Il secondo nome non si conta di nuovo.
fn stesso_file(a: &Path, b: &Path) -> bool {
    let visti = crate::spazio::disco::Visti::default();
    let ma = fs::metadata(a).unwrap();
    let mb = fs::metadata(b).unwrap();
    crate::spazio::disco::su_disco(a, &ma, &visti, false).is_some()
        && crate::spazio::disco::su_disco(b, &mb, &visti, false).is_none()
}

#[test]
fn prima_copia_poi_hard_link_poi_file_cambiato() {
    let p = Prova::nuova();
    let k = processo(&p);
    let a = file(&p, "O/a.txt", "alfa", 100);
    file(&p, "O/sotto/b.txt", "beta", 100);
    fs::create_dir_all(p.d.join("O/vuota")).unwrap();
    let r = giro_il(&p, &k, giorno(1, 10));
    assert_eq!(r.fine, Fine::Riuscito, "{r:?}");
    assert_eq!((r.copiati, r.collegati, r.file), (2, 0, 2));
    assert_eq!(r.versione.as_deref(), Some("2026-03-01_100000"));
    let v1 = k.radice().join("2026-03-01_100000");
    assert_eq!(leggi(&v1.join("O/a.txt")), "alfa");
    assert_eq!(leggi(&v1.join("O/sotto/b.txt")), "beta");
    assert!(v1.join("O/vuota").is_dir() && v1.join(MANIFEST).is_file());
    // la data dell'origine resta sulla copia
    assert_eq!(
        fs::metadata(v1.join("O/a.txt")).unwrap().modified().unwrap(),
        fs::metadata(&a).unwrap().modified().unwrap()
    );
    let m = leggi_manifest(&v1).unwrap();
    assert_eq!(m.file.len(), 2);
    assert!(m.file.iter().all(|f| f.copiato && f.hash.is_some()));
    // niente provvisori, niente blocco, nessuna versione a meta'
    assert!(sicuro::tutti(&k.radice(), true, None).all(|x| !crate::base::nome(&x).starts_with(".orgtmp_")));
    assert!(!k.radice().join(BLOCCO).exists() && interrotte(&k.radice()).is_empty());
    // seconda copia: tutto invariato = hard link alla prima
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!((r.copiati, r.collegati), (0, 2), "{r:?}");
    assert!(r.hard_link);
    let v2 = k.radice().join("2026-03-02_100000");
    assert!(stesso_file(&v1.join("O/a.txt"), &v2.join("O/a.txt")));
    assert!(leggi_manifest(&v2).unwrap().file.iter().all(|f| !f.copiato && f.hash.is_some()));
    // un file cambiato si copia di nuovo, la versione vecchia resta com'era
    file(&p, "O/a.txt", "alfa nuova", 500);
    let r = giro_il(&p, &k, giorno(3, 10));
    assert_eq!((r.copiati, r.collegati), (1, 1), "{r:?}");
    let v3 = k.radice().join("2026-03-03_100000");
    assert_eq!(leggi(&v3.join("O/a.txt")), "alfa nuova");
    assert_eq!(leggi(&v2.join("O/a.txt")), "alfa");
    assert!(!stesso_file(&v2.join("O/a.txt"), &v3.join("O/a.txt")));
    // lo spazio occupato conta gli hard link una volta sola
    let s = stato(&k, true);
    assert_eq!(s.versioni, 3);
    let elenchi: u64 = [&v1, &v2, &v3].iter().map(|v| fs::metadata(v.join(MANIFEST)).unwrap().len()).sum();
    assert_eq!(s.occupato, Some(("alfa".len() + "beta".len() + "alfa nuova".len()) as u64 + elenchi));
}

#[test]
fn volume_senza_hard_link_copia_piena() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "alfa", 100);
    p.innesta("backup.senza_hard_link", true);
    let a = anteprima(&k, None).unwrap();
    assert!(!a.hard_link);
    giro_il(&p, &k, giorno(1, 10));
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!((r.copiati, r.collegati), (1, 0));
    assert!(!r.hard_link && !r.avvisi.is_empty(), "{r:?}");
    // con gli hard link l'anteprima conta quelli da collegare e non li mette nello spazio da copiare
    p.togli_innesto("backup.senza_hard_link");
    let a = anteprima(&k, None).unwrap();
    assert!(a.hard_link);
    assert_eq!((a.da_copiare, a.da_collegare, a.byte_da_copiare), (0, 1, 0));
}

#[test]
fn fermato_non_conta_e_va_da_parte_al_giro_dopo() {
    let p = Prova::nuova();
    let k = processo(&p);
    for n in ["a", "b", "c"] {
        file(&p, &format!("O/{n}.txt"), n, 100);
    }
    let ferma = Ferma::nuovo();
    let f2 = ferma.clone();
    let finta: CopiaFinta = Arc::new(move |da: &Path, tmp: &Path| {
        f2.ferma();
        fs::copy(da, tmp).map(|_| ())
    });
    p.innesta("sicuro.copy2", finta);
    let r = esegui(&k, Opzioni::default(), Some(&ferma), None).unwrap();
    assert_eq!((r.fine, r.versione.clone()), (Fine::Fermato, None));
    assert!(versioni(&k).is_empty());
    assert_eq!(interrotte(&k.radice()).len(), 1);
    assert_eq!(ultimo_giro(&k.id).unwrap().fine, Fine::Fermato);
    // il giro dopo la mette in «_da_svuotare» (non nel Cestino) e fa una versione completa
    p.togli_innesto("sicuro.copy2");
    let r = giro_il(&p, &k, giorno(1, 11));
    assert_eq!(r.interrotte, ["2026-03-01_100000.in_corso"]);
    assert_eq!(da_parte(&k), ["2026-03-01_100000.in_corso"]);
    assert!(nel_cestino(&p).is_empty());
    assert_eq!(versioni(&k).len(), 1);
    assert_eq!(r.copiati, 3);
}

/// Il Cestino di sistema non serve piu' al backup: senza Cestino (o troppo piccolo) la potatura
/// funziona lo stesso, e niente finisce nel Cestino.
#[test]
fn potatura_senza_cestino_di_sistema() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    file(&p, "O/a.txt", "a", 100);
    giro_il(&p, &k, giorno(1, 10));
    p.innesta("sicuro.senza_cestino", true);
    p.innesta("cestino.capacita", Some(0u64));
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!(r.fine, Fine::Riuscito, "{r:?}");
    assert_eq!(r.potate, ["2026-03-01_100000"]);
    assert_eq!(da_parte(&k), ["2026-03-01_100000"]);
    assert!(nel_cestino(&p).is_empty());
    assert_eq!(versioni(&k).len(), 1);
}

/// ALTA 2: una versione vuota o dimezzata (disco dell'origine staccato, cartella svuotata) non
/// pota; la misura e' l'ultima versione completa, non l'ultima e basta.
#[test]
fn versione_vuota_o_dimezzata_non_pota() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    let tutti: Vec<PathBuf> =
        (0..4).map(|i| file(&p, &format!("O/f{i}.txt"), &format!("contenuto {i}"), 100)).collect();
    assert_eq!(giro_il(&p, &k, giorno(1, 10)).fine, Fine::Riuscito);
    // l'origine perde tre file su quattro: versione fatta, ma «con errori» e nessuna potatura
    for f in &tutti[1..] {
        fs::remove_file(f).unwrap();
    }
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!(r.fine, Fine::ConErrori, "{r:?}");
    assert!(r.potate.is_empty() && !r.messaggio.is_empty(), "{r:?}");
    assert_eq!(ultimo_giro(&k.id).unwrap().fine, Fine::ConErrori);
    // l'origine e' vuota: versione vuota, ancora niente potato
    fs::remove_file(&tutti[0]).unwrap();
    let r = giro_il(&p, &k, giorno(3, 10));
    assert_eq!((r.fine, r.file), (Fine::ConErrori, 0), "{r:?}");
    assert!(r.potate.is_empty());
    assert_eq!(versioni(&k).len(), 3);
    // un file: la misura resta la prima (4 file), non quella vuota: ancora «con errori»
    file(&p, "O/f0.txt", "contenuto 0", 100);
    let r = giro_il(&p, &k, giorno(4, 10));
    assert_eq!(r.fine, Fine::ConErrori, "{r:?}");
    assert!(versioni(&k).iter().any(|v| v.nome == "2026-03-01_100000"));
    // tornano tutti: riuscito, e solo adesso si pota
    for (i, f) in tutti.iter().enumerate() {
        fs::write(f, format!("contenuto {i}")).unwrap();
    }
    let r = giro_il(&p, &k, giorno(5, 10));
    assert_eq!(r.fine, Fine::Riuscito, "{r:?}");
    assert_eq!(r.potate.len(), 4);
    assert_eq!(versioni(&k).len(), 1);
    assert!(nel_cestino(&p).is_empty());
}

/// File solo cloud saltati: la versione non e' completa, niente potatura.
#[test]
fn solo_cloud_con_errori_e_niente_potatura() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    file(&p, "O/a.txt", "a", 100);
    let nuvola = file(&p, "O/nuvola.txt", "in rete", 100);
    giro_il(&p, &k, giorno(1, 10));
    p.innesta("nuvola.solo_cloud", vec![nuvola]);
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!(r.fine, Fine::ConErrori, "{r:?}");
    assert!(r.potate.is_empty());
    assert_eq!(versioni(&k).len(), 2);
}

/// `_da_svuotare`: si misura, si svuota per sempre solo con `svuota`, anche coi file in sola
/// lettura; le versioni tenute (che condividono i file con hard link) restano intatte.
#[test]
fn svuota_cancella_solo_da_svuotare() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    file(&p, "O/uguale.txt", "sempre uguale", 100);
    file(&p, "O/cambia.txt", "prima", 100);
    giro_il(&p, &k, giorno(1, 10));
    file(&p, "O/cambia.txt", "dopo!", 200);
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!(r.potate, ["2026-03-01_100000"]);
    let tenuta = k.radice().join("2026-03-02_100000");
    // i file della versione sono in sola lettura
    assert!(fs::metadata(tenuta.join("O/uguale.txt")).unwrap().permissions().readonly());
    // si libera solo cio' che non ha un nome anche nella versione tenuta (il file cambiato e
    // l'elenco della versione vecchia)
    let atteso = "prima".len() as u64
        + fs::metadata(k.radice().join(DA_SVUOTARE).join("2026-03-01_100000").join(MANIFEST)).unwrap().len();
    let d = da_svuotare(&k);
    assert_eq!(d.versioni, ["2026-03-01_100000"]);
    assert_eq!(d.byte, atteso, "{d:?}");
    let s = stato(&k, true);
    assert_eq!((s.da_svuotare, s.byte_da_svuotare), (1, Some(atteso)));
    let r = svuota(&k).unwrap();
    assert_eq!((r.versioni.len(), r.non_riusciti.len()), (1, 0), "{r:?}");
    assert!(da_parte(&k).is_empty());
    assert_eq!(leggi(&tenuta.join("O/uguale.txt")), "sempre uguale");
    assert!(fs::metadata(tenuta.join("O/uguale.txt")).unwrap().permissions().readonly());
    assert_eq!(verifica(&k, "2026-03-02_100000", true, None, None).unwrap().rovinati.len(), 0);
}

/// Il ripristino toglie la sola lettura ai file rimessi.
#[test]
fn ripristino_scrivibile() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "alfa", 100);
    let nome = giro_il(&p, &k, giorno(1, 10)).versione.unwrap();
    let dove = p.t.join("rimessi");
    let a = anteprima_ripristino(&k, &nome, None, &dove).unwrap();
    ripristina(&a, None, None).unwrap();
    assert!(!fs::metadata(dove.join("O/a.txt")).unwrap().permissions().readonly());
    fs::write(dove.join("O/a.txt"), "si scrive").unwrap();
}

/// Un hard link rifiutato per un file solo (troppi nomi): copia piena di quel file, gli altri
/// restano collegati.
#[test]
fn hard_link_rifiutato_per_un_file_solo() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "alfa", 100);
    file(&p, "O/b.txt", "beta", 100);
    giro_il(&p, &k, giorno(1, 10));
    p.innesta("backup.link_rifiutato", vec!["a.txt".to_string()]);
    let r = giro_il(&p, &k, giorno(2, 10));
    assert_eq!((r.copiati, r.collegati), (1, 1), "{r:?}");
    assert!(r.hard_link, "{r:?}");
    assert_eq!(r.fine, Fine::Riuscito);
    // senza spazio per la copia piena: quel file non riesce, col motivo
    p.innesta("archivi.spazio_libero", 1u64);
    let r = giro_il(&p, &k, giorno(3, 10));
    assert_eq!((r.copiati, r.collegati, r.non_riusciti.len()), (0, 1, 1), "{r:?}");
}

/// Versioni da tenere: in tutto al massimo 500 (un file ha un nome per versione).
#[test]
fn tetto_alle_versioni() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 300, settimanali: 150, mensili: 51 };
    assert!(matches!(k.controlla(), Err(Errore::Valore(_))));
    k.conserva.mensili = 50;
    k.controlla().unwrap();
}

/// Versioni legate al processo: un altro processo nella stessa cartella non le vede ne' le pota,
/// e la cartella col file di riconoscimento di un altro si rifiuta.
#[test]
fn versioni_legate_al_processo() {
    let p = Prova::nuova();
    let k = metti(processo(&p)).unwrap();
    file(&p, "O/a.txt", "a", 100);
    giro_il(&p, &k, giorno(1, 10));
    assert_eq!(fs::read_to_string(k.radice().join(RICONOSCIMENTO)).unwrap(), k.id);
    // un processo diverso che punta alla stessa cartella (a mano): non vede le versioni, e non parte
    let estraneo = Processo { id: "abcdef01".into(), cartella: k.cartella.clone(), ..k.clone() };
    assert!(versioni(&estraneo).is_empty());
    assert!(esegui(&estraneo, Opzioni::default(), None, None).is_err());
    assert_eq!(ultimo_giro(&estraneo.id).unwrap().fine, Fine::Fallito);
    assert!(metti(estraneo).is_err());
    // un processo nuovo, stessa destinazione scritta in un altro modo (maiuscole, barra finale):
    // un'altra cartella
    let d = p.d.join("D").display().to_string();
    let altra = if cfg!(windows) { format!("{}\\", d.to_uppercase()) } else { format!("{d}/") };
    let nuovo =
        metti(Processo { id: String::new(), cartella: String::new(), destinazione: PathBuf::from(altra), ..k.clone() })
            .unwrap();
    assert_eq!(nuovo.cartella, "prova (2)");
    // la cartella del processo tolto dall'elenco resta sua: un processo nuovo non la prende
    assert!(togli(&k.id).unwrap());
    let terzo = metti(Processo { id: String::new(), cartella: String::new(), ..k.clone() }).unwrap();
    assert_ne!(terzo.cartella, "prova");
}

/// Una versione con la data nel futuro non fa da precedente, non conta per il semaforo e non si
/// pota; lo stato lo dice.
#[test]
fn versione_nel_futuro_ignorata() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    file(&p, "O/a.txt", "a", 100);
    giro_il(&p, &k, giorno(9, 10));
    // l'orologio torna indietro: la versione del 9 e' «nel futuro»
    p.innesta("backup.adesso", giorno(1, 10));
    let a = anteprima(&k, None).unwrap();
    assert_eq!((a.precedente.clone(), a.future.clone()), (None, vec!["2026-03-09_100000".to_string()]));
    let s = stato(&k, false);
    assert_eq!((s.semaforo, s.avvisi.len()), (Semaforo::Rosso, 1), "{s:?}");
    let r = giro_il(&p, &k, giorno(1, 10));
    assert_eq!(r.fine, Fine::Riuscito, "{r:?}");
    assert!(r.potate.is_empty());
    assert_eq!(versioni(&k).len(), 2);
}

/// Un blocco vuoto appena scritto e' di un giro che sta partendo: non si toglie.
#[test]
fn blocco_vuoto_recente_e_vivo() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "a", 100);
    fs::create_dir_all(k.radice()).unwrap();
    fs::write(k.radice().join(BLOCCO), "").unwrap();
    assert!(esegui(&k, Opzioni::default(), None, None).is_err());
    assert!(k.radice().join(BLOCCO).exists() && versioni(&k).is_empty());
    // «gia' in corso» non sovrascrive l'esito dell'altro giro
    assert!(ultimo_giro(&k.id).is_none());
}

/// Un elenco enorme (rovinato) non si legge.
#[test]
fn elenco_troppo_grande_rifiutato() {
    let p = Prova::nuova();
    let c = p.d.join("grande");
    fs::create_dir_all(&c).unwrap();
    let f = fs::File::create(c.join(MANIFEST)).unwrap();
    f.set_len(TETTO_LETTURA + 1).unwrap();
    drop(f);
    assert!(leggi_manifest(&c).is_err());
}

/// La cartella dei backup dentro la destinazione di uno Specchio: rifiutata.
#[test]
fn destinazione_dentro_uno_specchio_rifiutata() {
    use crate::sincronizza::{Coppia, Modo};
    let p = Prova::nuova();
    let k = processo(&p);
    fs::create_dir_all(p.d.join("S")).unwrap();
    crate::sincronizza::metti(Coppia::nuova("specchio", &p.d.join("S"), &p.d.join("D"), Modo::Specchio)).unwrap();
    assert!(matches!(k.controlla(), Err(Errore::Valore(_))));
}

#[test]
fn nomi_dei_file_del_backup_uguali_a_quelli_di_sincronizza() {
    assert_eq!(crate::sincronizza::FILE_DEL_BACKUP, [MANIFEST, BLOCCO, RICONOSCIMENTO]);
}

#[test]
fn rotazione_tiene_giorni_settimane_mesi() {
    // tre al giorno 1 marzo, una al giorno per altri giorni, piu' mesi indietro
    let date = vec![
        NaiveDate::from_ymd_opt(2025, 12, 15).unwrap().and_hms_opt(9, 0, 0).unwrap(),
        NaiveDate::from_ymd_opt(2026, 1, 10).unwrap().and_hms_opt(9, 0, 0).unwrap(),
        NaiveDate::from_ymd_opt(2026, 1, 20).unwrap().and_hms_opt(9, 0, 0).unwrap(),
        giorno(1, 8),
        giorno(1, 9),
        giorno(1, 10),
        giorno(2, 10),
        giorno(9, 10),
    ];
    // solo l'ultima: anche con tutto a zero resta
    let zero = Conserva { giornaliere: 0, settimanali: 0, mensili: 0 };
    assert_eq!(da_potare(&date, &zero), (0..7).collect::<Vec<_>>());
    // 2 giorni: il 9 e il 2 marzo
    let due = Conserva { giornaliere: 2, settimanali: 0, mensili: 0 };
    assert_eq!(da_potare(&date, &due), [0, 1, 2, 3, 4, 5]);
    // 3 giorni: anche l'ultima del primo marzo (le 10), non quelle prima
    let tre = Conserva { giornaliere: 3, settimanali: 0, mensili: 0 };
    assert_eq!(da_potare(&date, &tre), [0, 1, 2, 3, 4]);
    // 3 mesi: marzo (il 9), gennaio (il 20), dicembre
    let mesi = Conserva { giornaliere: 0, settimanali: 0, mensili: 3 };
    assert_eq!(da_potare(&date, &mesi), [1, 3, 4, 5, 6]);
    // 2 settimane ISO: quella del 9 marzo e quella del 2 (lunedi'); l'1 marzo e' domenica, nella
    // settimana prima, e non ci sta piu'
    let sett = Conserva { giornaliere: 0, settimanali: 2, mensili: 0 };
    assert_eq!(da_potare(&date, &sett), [0, 1, 2, 3, 4, 5]);
    assert!(da_potare(&[], &zero).is_empty());
}

#[test]
fn rotazione_da_parte_e_mai_la_piu_recente() {
    let p = Prova::nuova();
    let mut k = processo(&p);
    k.conserva = Conserva { giornaliere: 2, settimanali: 0, mensili: 0 };
    file(&p, "O/a.txt", "a", 100);
    for g in 1..=4 {
        giro_il(&p, &k, giorno(g, 10));
    }
    let nomi: Vec<String> = versioni(&k).into_iter().map(|v| v.nome).collect();
    assert_eq!(nomi, ["2026-03-03_100000", "2026-03-04_100000"]);
    // in «_da_svuotare», non nel Cestino di sistema (Windows butterebbe via i piu' vecchi)
    assert_eq!(da_parte(&k), ["2026-03-01_100000", "2026-03-02_100000"]);
    assert!(nel_cestino(&p).is_empty());
    // tutto a zero: resta solo la nuova, anche se l'orologio torna indietro
    k.conserva = Conserva { giornaliere: 0, settimanali: 0, mensili: 0 };
    let r = giro_il(&p, &k, giorno(5, 10));
    assert_eq!(r.potate.len(), 2);
    assert_eq!(versioni(&k).len(), 1);
    let r = giro_il(&p, &k, giorno(1, 12));
    assert_eq!(r.versione.as_deref(), Some("2026-03-01_120000"));
    let nomi: Vec<String> = versioni(&k).into_iter().map(|v| v.nome).collect();
    assert!(
        nomi.contains(&"2026-03-01_120000".to_string()) && nomi.contains(&"2026-03-05_100000".to_string()),
        "{nomi:?}"
    );
}

#[test]
fn verifica_trova_il_file_rovinato() {
    let p = Prova::nuova();
    let k = processo(&p);
    for i in 0..30 {
        file(&p, &format!("O/f{i}.txt"), &format!("contenuto {i:02}"), 100);
    }
    let r = giro_il(&p, &k, giorno(1, 10));
    let v = r.verifica.unwrap();
    assert!(!v.completa && v.controllati == 20 && v.rovinati.is_empty(), "{v:?}");
    let nome = r.versione.unwrap();
    let cartella = k.radice().join(&nome);
    // stessa dimensione, contenuto diverso (un disco che rovina i dati): la versione e' in sola
    // lettura, il guasto la scavalca
    for f in ["O/f7.txt", "O/f9.txt"] {
        let x = cartella.join(f);
        let perm = fs::metadata(&x).unwrap().permissions();
        assert!(perm.readonly());
        fs::set_permissions(&x, sicuro::scrivibile(perm)).unwrap();
    }
    assert!(fs::write(cartella.join("O/f8.txt"), "contenuto XX").is_err());
    fs::write(cartella.join("O/f7.txt"), "contenuto XX").unwrap();
    fs::remove_file(cartella.join("O/f9.txt")).unwrap();
    let v = verifica(&k, &nome, true, None, None).unwrap();
    assert_eq!(v.controllati, 30);
    assert_eq!(v.rovinati.len(), 2, "{v:?}");
    assert!(
        v.rovinati.iter().any(|x| x.starts_with("O/f7.txt")) && v.rovinati.iter().any(|x| x.starts_with("O/f9.txt"))
    );
    assert!(verifica(&k, "../fuori", true, None, None).is_err());
}

#[test]
fn ripristino_in_cartella_nuova_e_rifiuto_se_non_vuota() {
    let p = Prova::nuova();
    let k = processo(&p);
    let a = file(&p, "O/a.txt", "alfa", 100);
    file(&p, "O/foto [1]/\u{65e5}\u{672c}.txt", "giappone", 100);
    fs::create_dir_all(p.d.join("O/vuota")).unwrap();
    let nome = giro_il(&p, &k, giorno(1, 10)).versione.unwrap();
    // l'originale cambia: il ripristino non lo tocca mai
    file(&p, "O/a.txt", "rovinato", 900);
    let dove = p.t.join("rimessi");
    let ant = anteprima_ripristino(&k, &nome, None, &dove).unwrap();
    assert_eq!((ant.file, ant.byte), (2, ("alfa".len() + "giappone".len()) as u64));
    assert!(!dove.exists()); // l'anteprima non crea niente
    let r = ripristina(&ant, None, None).unwrap();
    assert_eq!((r.copiati, r.non_riusciti.len()), (2, 0));
    assert_eq!(leggi(&dove.join("O/a.txt")), "alfa");
    assert_eq!(leggi(&dove.join("O/foto [1]/\u{65e5}\u{672c}.txt")), "giappone");
    assert!(dove.join("O/vuota").is_dir());
    assert_eq!(leggi(&a), "rovinato");
    // la cartella ora non e' vuota: rifiutata
    assert!(anteprima_ripristino(&k, &nome, None, &dove).is_err());
    // una sottocartella sola, in un'altra cartella vuota che c'e' gia'
    let altra = p.t.join("solo foto");
    fs::create_dir_all(&altra).unwrap();
    let ant = anteprima_ripristino(&k, &nome, Some("O/foto [1]"), &altra).unwrap();
    assert_eq!(ant.file, 1);
    ripristina(&ant, None, None).unwrap();
    assert_eq!(leggi(&altra.join("\u{65e5}\u{672c}.txt")), "giappone");
    assert!(anteprima_ripristino(&k, &nome, Some("O/non c'è"), &p.t.join("x")).is_err());
    assert!(anteprima_ripristino(&k, &nome, Some("../.."), &p.t.join("y")).is_err());
    assert!(anteprima_ripristino(&k, "2020-01-01_000000", None, &p.t.join("z")).is_err());
}

#[test]
fn blocco_doppio_e_blocco_vecchio() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "a", 100);
    let radice = k.radice();
    fs::create_dir_all(&radice).unwrap();
    // un giro di questo programma (vivo) in corso: rifiutato senza toccare niente
    let mio = std::process::id();
    fs::write(radice.join(BLOCCO), format!("{mio} {}", nato(mio).unwrap_or(0))).unwrap();
    assert!(matches!(esegui(&k, Opzioni::default(), None, None), Err(Errore::Valore(_))));
    assert!(versioni(&k).is_empty() && radice.join(BLOCCO).exists());
    // il blocco di un programma che non c'e' piu': tolto, il giro parte
    fs::write(radice.join(BLOCCO), "4294967290 12345").unwrap();
    let r = esegui(&k, Opzioni::default(), None, None).unwrap();
    assert_eq!(r.fine, Fine::Riuscito);
    assert!(!radice.join(BLOCCO).exists());
}

#[test]
fn solo_cloud_saltati_e_contati() {
    let p = Prova::nuova();
    let k = processo(&p);
    let nuvola = file(&p, "O/nuvola.txt", "in rete", 100);
    file(&p, "O/qui.txt", "qui", 100);
    p.innesta("nuvola.solo_cloud", vec![nuvola]);
    let r = giro_il(&p, &k, giorno(1, 10));
    assert_eq!((r.solo_cloud.len(), r.copiati), (1, 1));
    assert!(!k.radice().join(r.versione.unwrap()).join("O/nuvola.txt").exists());
}

#[cfg(windows)]
#[test]
fn giunzione_saltata() {
    let p = Prova::nuova();
    let k = processo(&p);
    let fuori = p.t.join("fuori");
    fs::create_dir_all(&fuori).unwrap();
    fs::write(fuori.join("f.txt"), "fuori").unwrap();
    file(&p, "O/a.txt", "a", 100);
    if !crate::prova::giunzione(&p.d.join("O/link"), &fuori) {
        return;
    }
    let r = giro_il(&p, &k, giorno(1, 10));
    assert_eq!((r.saltati.len(), r.copiati), (1, 1));
    crate::prova::togli_giunzione(&p.d.join("O/link"));
}

#[test]
fn nomi_strani_e_origini_con_lo_stesso_nome() {
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<browser::Radice>::new());
    p.innesta("backup.adesso", giorno(1, 10));
    let nomi = ["[a] b.txt", "àccènti è ù.txt", "faccina \u{1f600}.txt", "sotto [x]/y [1].txt"];
    for (i, n) in nomi.iter().enumerate() {
        file(&p, &format!("A/Foto/{n}"), &format!("a{i}"), 100);
        file(&p, &format!("B/Foto/{n}"), &format!("b{i}"), 100);
    }
    fs::create_dir_all(p.d.join("D")).unwrap();
    let k = Processo::nuovo("strani [1]", &[p.d.join("A/Foto"), p.d.join("B/Foto")], &p.d.join("D"));
    let r = esegui(&k, Opzioni::default(), None, None).unwrap();
    assert_eq!(r.copiati, 2 * nomi.len(), "{r:?}");
    let v = k.radice().join(r.versione.unwrap());
    for (i, n) in nomi.iter().enumerate() {
        assert_eq!(leggi(&v.join("Foto").join(n)), format!("a{i}"));
        assert_eq!(leggi(&v.join("Foto (2)").join(n)), format!("b{i}"));
    }
    assert_eq!(crate::base::nome(&k.radice()), "strani [1]");
}

#[test]
fn cartelle_rifiutate() {
    let p = Prova::nuova();
    let k = processo(&p);
    fs::create_dir_all(p.d.join("O/sotto")).unwrap();
    fs::create_dir_all(p.d.join("D/giu")).unwrap();
    let rifiuta = |x: Processo| assert!(matches!(x.controlla(), Err(Errore::Valore(_))), "{x:?}");
    rifiuta(Processo { destinazione: p.d.join("O/sotto"), ..k.clone() }); // destinazione dentro l'origine
    rifiuta(Processo { origini: vec![p.d.join("D/giu")], ..k.clone() }); // origine dentro la destinazione
    rifiuta(Processo { origini: vec![p.d.join("O"), p.d.join("O/sotto")], ..k.clone() }); // una dentro l'altra
    rifiuta(Processo { origini: Vec::new(), ..k.clone() });
    rifiuta(Processo { destinazione: p.d.join("non c'è"), ..k.clone() });
    rifiuta(Processo { nome: "  ".into(), ..k.clone() });
    rifiuta(Processo { cartella: "..".into(), ..k.clone() });
    assert!(metti(Processo { destinazione: p.d.join("O/sotto"), ..k.clone() }).is_err() && carica().is_empty());
    // i profili di un browser dentro l'origine
    let ud = p.d.join("O/ud");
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
    assert!(k.controlla().is_err());
    assert!(esegui(&k, Opzioni::default(), None, None).is_err());
}

#[test]
fn elenco_salvato_con_id_e_cartella_stabili() {
    let p = Prova::nuova();
    let k = processo(&p);
    let salvato = metti(k.clone()).unwrap();
    assert_eq!((salvato.id.as_str(), salvato.cartella.as_str()), (k.id.as_str(), "prova"));
    // un altro processo con lo stesso nome e la stessa destinazione: un'altra cartella
    let altro = metti(Processo { id: String::new(), cartella: String::new(), ..k.clone() }).unwrap();
    assert_eq!(altro.cartella, "prova (2)");
    // rinominato: la cartella delle versioni resta
    let rinominato = metti(Processo { nome: "nuovo nome".into(), cartella: String::new(), ..salvato.clone() }).unwrap();
    assert_eq!(rinominato.cartella, "prova");
    assert_eq!(trova(&k.id).unwrap().nome, "nuovo nome");
    // togliere il processo non tocca i backup
    file(&p, "O/a.txt", "a", 100);
    let r = esegui(&rinominato, Opzioni::default(), None, None).unwrap();
    assert!(togli(&k.id).unwrap() && !togli(&k.id).unwrap());
    assert!(p.d.join("D/prova").join(r.versione.unwrap()).join("O/a.txt").is_file());
    // una voce rovinata non porta via le altre
    let mut grezze = json!(carica());
    grezze.as_array_mut().unwrap().push(json!("rotta"));
    grezze.as_array_mut().unwrap().push(json!({"nome": "senza destinazione"}));
    impostazioni::metti(CHIAVE, grezze).unwrap();
    assert_eq!(carica().len(), 1);
}

#[test]
fn stato_e_semaforo() {
    let p = Prova::nuova();
    let k = processo(&p);
    file(&p, "O/a.txt", "alfa", 100);
    let s = stato(&k, false);
    assert_eq!((s.semaforo, s.versioni), (Semaforo::Rosso, 0));
    giro_il(&p, &k, giorno(1, 10));
    let s = stato(&k, false);
    assert_eq!(s.semaforo, Semaforo::Verde, "{s:?}");
    assert_eq!(s.ultima.as_deref(), Some("2026-03-01_100000"));
    assert!(s.libero.is_some() && s.raggiungibile);
    p.innesta("backup.adesso", giorno(4, 10));
    assert_eq!(stato(&k, false).semaforo, Semaforo::Arancione);
    p.innesta("backup.adesso", giorno(9, 10));
    assert_eq!(stato(&k, false).semaforo, Semaforo::Rosso);
    // disco pieno: il giro non parte, l'esito salvato dice «fallito» e il semaforo e' rosso
    p.innesta("backup.adesso", giorno(1, 12));
    file(&p, "O/nuovo.txt", "0123456789", 100);
    p.innesta("archivi.spazio_libero", 5u64);
    assert!(esegui(&k, Opzioni::default(), None, None).is_err());
    assert_eq!(versioni(&k).len(), 1);
    assert_eq!(ultimo_giro(&k.id).unwrap().fine, Fine::Fallito);
    assert_eq!(stato(&k, false).semaforo, Semaforo::Rosso);
}

#[test]
fn pianificazione_col_sistema_finto() {
    let p = Prova::nuova();
    let k = metti(processo(&p)).unwrap();
    file(&p, "O/a.txt", "alfa", 100);
    let fatti = Arc::new(Mutex::new(Vec::<String>::new()));
    let f = fatti.clone();
    p.innesta(
        "pianifica.crea",
        Arc::new(move |j: &Job| {
            f.lock().unwrap().push(format!("crea {}", j.id));
            Ok(())
        }) as CreaFinto,
    );
    let f = fatti.clone();
    p.innesta("pianifica.togli", Arc::new(move |id: &str| f.lock().unwrap().push(format!("togli {id}"))) as TogliFinto);
    let j = pianifica(&k.id, "03:00").unwrap();
    assert_eq!(j.comando, ["backup", "esegui", k.id.as_str()]);
    assert_eq!(j.azione, Some(Azione::Backup { id: k.id.clone() }));
    assert_eq!(pianificazione(&k.id).unwrap().id, j.id);
    assert!(pianifica(&k.id, "04:00").is_err()); // una sola per processo
    assert!(pianifica("inventato", "04:00").is_err());
    // un comando del backup a mano dalla riga di comando non passa
    assert!(pianifica::aggiungi("x", "03:00", &["backup", "esegui", &k.id]).is_err());
    // il giro del sistema: la riga di comando vera, che fa il backup
    let d = pianifica::giro(&j.id, &pianifica::esegui_cli).unwrap();
    assert_eq!(d["codice"], 0, "{d:?}");
    assert_eq!(versioni(&k).len(), 1);
    assert!(pianifica::riassunto(Some(&d)).contains("prova"), "{}", pianifica::riassunto(Some(&d)));
    // spenta e riaccesa (come dal telefono)
    assert!(pianifica::accendi(&j.id, false).unwrap() && pianifica::accendi(&j.id, true).unwrap());
    // togliere il processo toglie anche la pianificazione, non i backup
    assert!(togli(&k.id).unwrap());
    assert!(pianificazione(&k.id).is_none() && versioni(&k).len() == 1);
    let v = fatti.lock().unwrap().clone();
    assert_eq!(v.iter().filter(|x| x.starts_with("togli")).count(), 2, "{v:?}");
}
