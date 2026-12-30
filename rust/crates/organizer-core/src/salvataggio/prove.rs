// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi: file finti e guasti simulati, tutto nella cartella temporanea.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::prova::{Prova, giunzione};

/// Ogni percorso su «un disco suo»: l'origine sul disco 0, il resto sul disco 1.
fn due_dischi(p: &Prova) {
    let origine = chiave(&p.d);
    p.innesta("salvataggio.dischi", Arc::new(move |x: &Path| {
        Some(vec![if sotto(&chiave(x), &origine) { "0" } else { "1" }.to_string()])
    }) as dischi::DischiFinti);
}

fn guasto(p: &Prova, f: impl Fn(&str, &Path, u64) -> Option<io::Error> + Send + Sync + 'static) {
    p.innesta("salvataggio.guasto", Arc::new(f) as Guasto);
}

fn rotto() -> io::Error {
    // ERROR_CRC: il settore non si legge
    io::Error::from_raw_os_error(23)
}

fn nome(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

/// Percorso, dimensione, data di modifica e di creazione, sola lettura.
type Foto = (PathBuf, u64, Option<SystemTime>, Option<SystemTime>, bool);

/// Tutto ciò che c'è nell'origine, con dimensioni e date: non deve cambiare niente.
fn fotografia(radice: &Path) -> Vec<Foto> {
    let mut out = Vec::new();
    for v in fs::read_dir(radice).unwrap().flatten() {
        // non quella dell'elenco: per le cartelle può essere in ritardo
        let m = fs::symlink_metadata(v.path()).unwrap();
        out.push((v.path(), m.len(), m.modified().ok(), m.created().ok(), m.permissions().readonly()));
        if m.is_dir() && !m.file_type().is_symlink() {
            out.extend(fotografia(&v.path()));
        }
    }
    out.sort();
    out
}

fn tutti(radice: &Path) -> Vec<String> {
    let mut out: Vec<String> =
        fotografia(radice).into_iter().filter(|x| x.0.is_file()).map(|x| chiave(x.0.strip_prefix(radice).unwrap())).collect();
    out.sort();
    out
}

fn vecchio(p: &Path) {
    let quando = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    File::options().write(true).open(p).unwrap().set_times(FileTimes::new().set_modified(quando)).unwrap();
}

/// I nomi dei file nella destinazione, senza il rapporto.
fn copiati(dest: &Path) -> Vec<String> {
    tutti(dest).into_iter().filter(|n| !n.starts_with("rapporto ")).collect()
}

fn giro(p: &Prova, opzioni: &Opzioni, ferma: Option<&Ferma>) -> (Elenco, Rapporto) {
    let elenco = analizza(std::slice::from_ref(&p.d), opzioni, None, None).unwrap();
    let r = copia(&elenco, &p.t.join("dest"), opzioni, ferma, None).unwrap();
    (elenco, r)
}

#[test]
fn copia_in_ordine_senza_toccare_l_origine_e_riprende() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("grande.bin", &"x".repeat(5000));
    p.file("piccolo.txt", "a");
    p.file("foto/mare.jpg", &"m".repeat(9000));
    p.file("$RECYCLE.BIN/buttato.txt", "no");
    p.file("System Volume Information/x.dat", "no");
    fs::create_dir_all(p.d.join("vuota")).unwrap();
    vecchio(&p.d.join("piccolo.txt"));
    let prima = fotografia(&p.d);
    let opzioni = Opzioni { priorita: vec!["foto".into()], ..Opzioni::default() };

    let ordine: Arc<Mutex<Vec<String>>> = Arc::default();
    let visti = ordine.clone();
    guasto(&p, move |op, f, pos| {
        if op == "apri" && pos == 0 {
            visti.lock().unwrap().push(nome(f));
        }
        None
    });
    let (elenco, r) = giro(&p, &opzioni, None);
    assert_eq!(*ordine.lock().unwrap(), ["mare.jpg", "piccolo.txt", "grande.bin"]);
    assert_eq!((r.copiati, r.gia, r.falliti.len(), r.rimasti, r.arresto), (3, 0, 0, 0, None));
    assert_eq!(elenco.saltati.len(), 2);
    let dest = p.t.join("dest").join("lavoro");
    assert_eq!(copiati(&dest), ["foto/mare.jpg", "grande.bin", "piccolo.txt"]);
    assert!(dest.join("vuota").is_dir());
    let data = |x: &Path| fs::metadata(x).unwrap().modified().unwrap();
    assert!(stessa_data(Some(data(&dest.join("piccolo.txt"))), Some(data(&p.d.join("piccolo.txt")))));
    assert!(fs::read_to_string(&r.file).unwrap().contains("copiato"));
    assert_eq!(fotografia(&p.d), prima);

    // di nuovo: tutto già copiato; un file diverso già presente non si tocca
    let (_, r) = giro(&p, &opzioni, None);
    assert_eq!((r.copiati, r.gia), (0, 3));
    fs::write(dest.join("piccolo.txt"), "un altro file").unwrap();
    let (_, r) = giro(&p, &opzioni, None);
    assert_eq!((r.copiati, r.gia), (1, 2));
    assert_eq!(fs::read_to_string(dest.join("piccolo.txt")).unwrap(), "un altro file");
    assert_eq!(fs::read_to_string(dest.join("piccolo (2).txt")).unwrap(), "a");
    let (_, r) = giro(&p, &opzioni, None);
    assert_eq!((r.copiati, r.gia), (0, 3));
}

#[test]
fn un_file_che_non_si_legge_non_ferma_il_lavoro() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("a.txt", "a");
    p.file("male.txt", "bb");
    p.file("z.txt", "zzz");
    let volte = Arc::new(AtomicUsize::new(0));
    let v = volte.clone();
    guasto(&p, move |op, f, _| {
        (op == "leggi" && nome(f) == "male.txt").then(|| {
            v.fetch_add(1, Ordering::SeqCst);
            rotto()
        })
    });
    let (_, r) = giro(&p, &Opzioni::default(), None);
    assert_eq!((r.copiati, r.falliti.len(), r.arresto), (2, 1, None));
    assert!(r.falliti[0].percorso.ends_with("male.txt"));
    assert_eq!(volte.load(Ordering::SeqCst), TENTATIVI);
    assert_eq!(copiati(&p.t.join("dest/lavoro")), ["a.txt", "z.txt"]);
    assert!(fs::read_to_string(&r.file).unwrap().contains("non riuscito"));
}

#[test]
fn secondo_giro_a_blocchi_zeri_solo_se_chiesti() {
    for zeri in [false, true] {
        let p = Prova::nuova();
        due_dischi(&p);
        let dati: Vec<u8> = (0..200 * 1024).map(|i| (i % 251) as u8 + 1).collect();
        p.file_byte("video.mp4", &dati);
        let inizi = Arc::new(AtomicUsize::new(0));
        guasto(&p, move |op, _, pos| {
            if op != "leggi" {
                return None;
            }
            // al primo giro il pezzo grande non passa; a blocchi è rovinato solo il secondo
            let primo_giro = pos == 0 && inizi.fetch_add(1, Ordering::SeqCst) < TENTATIVI;
            (primo_giro || pos == BLOCCO as u64).then(rotto)
        });
        let opzioni = Opzioni { secondo_giro: true, zeri, ..Opzioni::default() };
        let (_, r) = giro(&p, &opzioni, None);
        let dest = p.t.join("dest/lavoro");
        if zeri {
            assert_eq!((r.copiati, r.incompleti.len(), r.falliti.len()), (0, 1, 0));
            assert_eq!(copiati(&dest), ["video (incompleto).mp4"]);
            let scritto = fs::read(dest.join("video (incompleto).mp4")).unwrap();
            assert_eq!(scritto.len(), dati.len());
            assert_eq!(scritto[..BLOCCO], dati[..BLOCCO]);
            assert!(scritto[BLOCCO..2 * BLOCCO].iter().all(|b| *b == 0));
            assert_eq!(scritto[2 * BLOCCO..], dati[2 * BLOCCO..]);
        } else {
            assert_eq!((r.copiati, r.incompleti.len(), r.falliti.len()), (0, 0, 1));
            assert!(copiati(&dest).is_empty());
        }
    }
}

#[test]
fn il_secondo_giro_recupera_chi_al_primo_non_passava() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("a.txt", "contenuto");
    let n = AtomicUsize::new(0);
    guasto(&p, move |op, _, _| (op == "leggi" && n.fetch_add(1, Ordering::SeqCst) < TENTATIVI).then(rotto));
    let (_, r) = giro(&p, &Opzioni { secondo_giro: true, ..Opzioni::default() }, None);
    assert_eq!((r.copiati, r.falliti.len()), (1, 0));
}

#[test]
fn una_lettura_appesa_si_abbandona() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("a.txt", "a");
    p.file("appeso.txt", "bb");
    p.file("z.txt", "zzz");
    guasto(&p, |op, f, _| {
        if op == "leggi" && nome(f) == "appeso.txt" {
            std::thread::sleep(Duration::from_secs(20));
        }
        None
    });
    let via = Instant::now();
    let (_, r) = giro(&p, &Opzioni { attesa: Duration::from_millis(300), ..Opzioni::default() }, None);
    assert!(via.elapsed() < Duration::from_secs(10));
    assert_eq!((r.copiati, r.falliti.len(), r.arresto), (2, 1, None));
    assert_eq!(copiati(&p.t.join("dest/lavoro")), ["a.txt", "z.txt"]);
}

#[test]
fn se_tutto_resta_appeso_ci_si_ferma() {
    let p = Prova::nuova();
    due_dischi(&p);
    for i in 0..12 {
        p.file(&format!("f{i:02}.txt"), "x");
    }
    guasto(&p, |op, _, _| {
        if op == "leggi" {
            std::thread::sleep(Duration::from_secs(20));
        }
        None
    });
    let (_, r) = giro(&p, &Opzioni { attesa: Duration::from_millis(100), ..Opzioni::default() }, None);
    assert_eq!((r.copiati, r.falliti.len(), r.arresto), (0, APPESI_MASSIMI - 1, Some(Arresto::Appeso)));
    assert_eq!(r.rimasti, 12 - (APPESI_MASSIMI - 1));
    assert!(copiati(&p.t.join("dest/lavoro")).is_empty());
}

#[test]
fn il_disco_sparisce_e_poi_si_riprende() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("1.txt", "1");
    p.file("2.txt", "22");
    p.file("3.txt", "333");
    let sparito = Arc::new(AtomicBool::new(false));
    let s = sparito.clone();
    guasto(&p, move |op, f, _| {
        if op == "leggi" && nome(f) == "2.txt" {
            s.store(true, Ordering::SeqCst);
        }
        // ERROR_DEVICE_NOT_CONNECTED
        s.load(Ordering::SeqCst).then(|| io::Error::from_raw_os_error(1167))
    });
    let elenco = analizza(std::slice::from_ref(&p.d), &Opzioni::default(), None, None).unwrap();
    let dest = p.t.join("dest");
    let r = copia(&elenco, &dest, &Opzioni::default(), None, None).unwrap();
    assert_eq!((r.copiati, r.falliti.len(), r.rimasti, r.arresto), (1, 0, 2, Some(Arresto::Sparito)));
    assert_eq!(copiati(&dest.join("lavoro")), ["1.txt"]);

    p.togli_innesto("salvataggio.guasto");
    let r = copia(&elenco, &dest, &Opzioni::default(), None, None).unwrap();
    assert_eq!((r.copiati, r.gia, r.arresto), (2, 1, None));
}

#[cfg(windows)]
#[test]
fn un_disco_non_pronto_ferma_tutto_e_non_si_insiste() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("1.txt", "1");
    p.file("2.txt", "22");
    p.file("3.txt", "333");
    let letture = Arc::new(AtomicUsize::new(0));
    let n = letture.clone();
    // ERROR_NOT_READY solo sui file: l'elenco della radice risponde ancora, come sul disco vero
    guasto(&p, move |op, f, _| {
        (op != "radice" && op != "elenca" && nome(f) != "1.txt").then(|| {
            n.fetch_add(1, Ordering::SeqCst);
            io::Error::from_raw_os_error(21)
        })
    });
    let elenco = analizza(std::slice::from_ref(&p.d), &Opzioni::default(), None, None).unwrap();
    let opzioni = Opzioni { secondo_giro: true, zeri: true, ..Opzioni::default() };
    let r = copia(&elenco, &p.t.join("dest"), &opzioni, None, None).unwrap();
    assert_eq!((r.copiati, r.rimasti, r.arresto), (1, 2, Some(Arresto::NonPronto)));
    assert_eq!(letture.load(Ordering::SeqCst), 1);
}

#[test]
fn ferma_non_lascia_file_a_meta() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("1.txt", "1");
    p.file("2.txt", "22");
    p.file("3.txt", "333");
    let ferma = Ferma::nuovo();
    let f2 = ferma.clone();
    guasto(&p, move |op, f, _| {
        if op == "leggi" && nome(f) == "2.txt" {
            f2.ferma();
        }
        None
    });
    let (_, r) = giro(&p, &Opzioni::default(), Some(&ferma));
    assert_eq!(r.arresto, Some(Arresto::Utente));
    assert!(r.rimasti >= 1);
    assert!(copiati(&p.t.join("dest/lavoro")).iter().all(|n| !n.ends_with(PARZIALE) && n != "3.txt"));
}

#[test]
fn spazio_prima_e_durante() {
    let p = Prova::nuova();
    due_dischi(&p);
    p.file("1.txt", "1");
    p.file("2.txt", "22");
    let elenco = analizza(std::slice::from_ref(&p.d), &Opzioni::default(), None, None).unwrap();
    let dest = p.t.join("dest");
    p.innesta("archivi.spazio_libero", MARGINE);
    assert!(copia(&elenco, &dest, &Opzioni::default(), None, None).is_err());
    assert!(!dest.exists());

    // c'è posto all'inizio, finisce mentre si copia
    p.innesta("archivi.spazio_libero", 1u64 << 40);
    guasto(&p, |op, f, _| {
        if op == "leggi" && nome(f) == "1.txt" {
            crate::ambiente::innesti::metti("archivi.spazio_libero", 0u64);
        }
        None
    });
    let r = copia(&elenco, &dest, &Opzioni::default(), None, None).unwrap();
    assert_eq!((r.copiati, r.rimasti, r.arresto), (1, 1, Some(Arresto::Destinazione)));
}

#[test]
fn destinazione_rifiutata() {
    let p = Prova::nuova();
    p.file("a.txt", "a");
    let origini = std::slice::from_ref(&p.d);
    let fuori = p.t.join("dest");
    // il controllo vero: la cartella temporanea sta sullo stesso disco dell'origine
    #[cfg(windows)]
    {
        assert!(dischi_di(&p.d).is_some_and(|d| !d.is_empty()));
        let e = controlla_destinazione(origini, &fuori).unwrap_err().to_string();
        assert!(e.contains("stesso disco fisico"), "{e}");
    }
    due_dischi(&p);
    controlla_destinazione(origini, &fuori).unwrap();
    let e = controlla_destinazione(origini, &p.d.join("dentro")).unwrap_err().to_string();
    assert!(e.contains("dentro l'origine"), "{e}");
    // una giunzione che porta dentro l'origine non inganna
    let porta = p.t.join("porta");
    if giunzione(&porta, &p.d) {
        assert!(controlla_destinazione(origini, &porta.join("x")).is_err());
    }
    assert!(controlla_destinazione(origini, Path::new("relativa")).is_err());
    // quello che non si sa vale un no
    p.innesta("salvataggio.dischi", Arc::new(|_: &Path| None) as dischi::DischiFinti);
    assert!(controlla_destinazione(origini, &fuori).is_err());
}

#[test]
fn giunzioni_mai_seguite_nomi_lunghi_e_due_origini() {
    let p = Prova::nuova();
    due_dischi(&p);
    let fuori = p.t.join("segreti");
    fs::create_dir_all(&fuori).unwrap();
    fs::write(fuori.join("non_copiare.txt"), "x").unwrap();
    let fatta = giunzione(&p.d.join("a/link"), &fuori) || {
        fs::create_dir_all(p.d.join("a")).unwrap();
        giunzione(&p.d.join("a/link"), &fuori)
    };
    let lungo = format!("b/{}/{}/fine.txt", "l".repeat(150), "m".repeat(150));
    let sorgente = largo(&p.d.join(lungo.replace('/', std::path::MAIN_SEPARATOR_STR)));
    fs::create_dir_all(sorgente.parent().unwrap()).unwrap();
    fs::write(&sorgente, "lungo").unwrap();
    p.file("a/uno.txt", "1");
    // un nome che finisce col punto (scritto da un altro sistema) resta quello che è
    if cfg!(windows) {
        fs::write(largo(&p.d.join("a")).join("punto."), "p").unwrap();
    }
    // due origini: ognuna nella sua cartella, una dentro l'altra conta una volta
    let origini = vec![p.d.join("a"), p.d.join("b"), p.d.join("b").join("l".repeat(150))];
    let elenco = analizza(&origini, &Opzioni::default(), None, None).unwrap();
    assert_eq!(elenco.origini.len(), 2);
    assert_eq!(elenco.saltati.len(), usize::from(fatta));
    let quanti = 2 + usize::from(cfg!(windows));
    assert_eq!(elenco.file.len(), quanti);
    let dest = p.t.join("dest");
    let r = copia(&elenco, &dest, &Opzioni::default(), None, None).unwrap();
    assert_eq!((r.copiati, r.falliti.len()), (quanti, 0), "{:?}", r.falliti);
    assert!(elenco.file.iter().all(|v| largo(&dest.join(&v.rel)).is_file()));
    assert!(elenco.file.iter().all(|v| !v.rel.to_string_lossy().contains("non_copiare")));
    // la cartella temporanea lunga la toglie solo chi usa i percorsi lunghi
    fs::remove_dir_all(largo(&p.t.join("dest"))).unwrap();
    fs::remove_dir_all(largo(&p.d.join("b"))).unwrap();
    fs::remove_dir_all(largo(&p.d.join("a"))).unwrap();
}

#[test]
fn etichette_senza_lettera_se_non_serve() {
    let una = if cfg!(windows) { r"F:\" } else { "/" };
    assert_eq!(etichette(&[PathBuf::from(una)]), [PathBuf::new()]);
    if cfg!(windows) {
        let due = etichette(&[PathBuf::from(r"F:\Foto"), PathBuf::from(r"G:\Foto")]);
        assert_eq!(due, [PathBuf::from(r"F\Foto"), PathBuf::from(r"G\Foto")]);
        assert_eq!(etichette(&[PathBuf::from(r"F:\Foto")]), [PathBuf::from("Foto")]);
    }
}
