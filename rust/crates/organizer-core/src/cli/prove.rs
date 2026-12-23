// Collaudi della riga di comando (tests/test_cli.py e i test_cli_* degli altri file Python).
// Cestino e registro sono di prova (ORGANIZER_CESTINO_PROVA / ORGANIZER_DATI): niente di vero.

use std::fs;

use super::*;
use crate::prova::Prova;

fn esegui(argv: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let codice = esegui_con(&argv, &mut out, &mut err, &Ferma::nuovo(), false);
    (codice, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned())
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn json_di(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|e| panic!("JSON non valido ({e}): {out}"))
}

fn coppia(p: &Prova) -> (PathBuf, PathBuf) {
    let a = p.file("a/x.txt", "stesso");
    let b = p.file("b/y.txt", "stesso");
    p.file("b/z.txt", "diverso");
    (a, b)
}

#[test]
fn test_anteprima_non_tocca_niente() {
    let p = Prova::nuova();
    let (a, b) = coppia(&p);
    let (codice, out, _) = esegui(&["duplicati", "contenuto", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert!(out.contains("1 gruppi"), "{out}");
    assert!(a.exists() && b.exists());
    assert!(!p.cestino.exists());
}

#[test]
fn test_applica_manda_al_cestino_uno_solo() {
    let p = Prova::nuova();
    let (a, b) = coppia(&p);
    let (codice, _, _) = esegui(&["duplicati", "contenuto", &s(&p.d), "--applica"]);
    assert_eq!(codice, 0);
    assert_eq!(usize::from(a.exists()) + usize::from(b.exists()), 1); // ne resta uno
    assert_eq!(fs::read_dir(&p.cestino).unwrap().count(), 1);
    assert!(p.d.join("b/z.txt").exists());
}

#[test]
fn test_json_valido() {
    let p = Prova::nuova();
    coppia(&p);
    let (_, out, _) = esegui(&["--json", "duplicati", "contenuto", &s(&p.d)]);
    let d = json_di(&out);
    assert_eq!(d["gruppi_n"], 1);
    assert_eq!(d["gruppi"][0]["togli"].as_array().unwrap().len(), 1);
}

#[test]
fn test_pulizia_tieni_e_data() {
    let p = Prova::nuova();
    let t = p.file("a.pdf", "");
    let j = p.file("b.jpg", "");
    let (codice, _, _) = esegui(&["pulizia", "tieni", &s(&p.d), "--ext", "pdf"]);
    assert_eq!(codice, 0);
    assert!(j.exists()); // anteprima
    esegui(&["pulizia", "tieni", &s(&p.d), "--ext", "pdf", "--applica"]);
    assert!(t.exists());
    assert!(!j.exists());
    let (codice, _, err) = esegui(&["pulizia", "data", &s(&p.d), "--da", "2030-01-01", "--a", "2020-01-01"]);
    assert_eq!(codice, 2);
    assert!(err.contains("data iniziale"), "{err}");
    let (codice, _, err) = esegui(&["pulizia", "data", &s(&p.d), "--da", "2030-13-01", "--a", "2020-01-01"]);
    assert_eq!(codice, 2);
    assert!(err.contains("data non valida"), "{err}");
}

#[test]
fn test_pulizia_tieni_senza_estensioni_rifiutato() {
    let p = Prova::nuova();
    p.file("a.pdf", "");
    assert_eq!(esegui(&["pulizia", "tieni", &s(&p.d), "--ext", ","]).0, 2);
}

#[test]
fn test_pulizia_vuote() {
    let p = Prova::nuova();
    fs::create_dir_all(p.d.join("v/w")).unwrap();
    p.file("pieno/a.txt", "");
    esegui(&["pulizia", "vuote", &s(&p.d), "--applica"]);
    assert!(!p.d.join("v").exists());
    assert!(p.d.join("pieno/a.txt").exists());
}

#[test]
fn test_sposta_e_annulla() {
    let p = Prova::nuova();
    let a = p.file("src/uno.txt", "");
    let dest = p.t.join("dest");
    let (codice, _, _) = esegui(&["sposta", "raccogli", &s(&p.d.join("src")), &s(&dest)]);
    assert_eq!(codice, 0);
    assert!(a.exists()); // anteprima
    let (_, out, _) = esegui(&["--json", "sposta", "az", &s(&p.d.join("src")), &s(&dest), "--applica"]);
    assert!(!a.exists());
    assert!(dest.join("U/uno.txt").exists());
    let reg = json_di(&out)["registro"].as_str().unwrap().to_string();
    assert!(Path::new(&reg).starts_with(p.dati.join("history")));
    let (codice, _, _) = esegui(&["annulla", &reg]);
    assert_eq!(codice, 0);
    assert!(a.exists());
}

#[test]
fn test_sposta_copia_lascia_originale() {
    let p = Prova::nuova();
    let a = p.file("src/uno.txt", "");
    let dest = p.t.join("dest");
    esegui(&["sposta", "estensione", &s(&p.d.join("src")), &s(&dest), "--copia", "--applica"]);
    assert!(a.exists());
    assert!(dest.join("TXT/uno.txt").exists());
}

#[test]
fn test_sposta_data_solo_anteprima() {
    let p = Prova::nuova();
    let a = crate::rinomina::prove::jpg_con_data(&p, "a.jpg", Some("2022:01:02 03:04:05"));
    let (codice, out, _) = esegui(&["--json", "sposta", "data", &s(&p.d), &s(&p.t.join("o"))]);
    assert_eq!(codice, 0);
    assert!(out.contains("2022-01"), "{out}");
    assert!(a.exists());
}

#[test]
fn test_analisi_e_csv() {
    let p = Prova::nuova();
    p.file("a.txt", "1234");
    let csv = p.t.join("r.csv");
    let (codice, out, _) = esegui(&["analisi", &s(&p.d), "--csv", &s(&csv)]);
    assert_eq!(codice, 0);
    assert!(csv.exists());
    assert!(out.contains("1 file"), "{out}");
}

#[test]
fn test_uso_sbagliato() {
    let p = Prova::nuova();
    assert_eq!(esegui(&["duplicati", "contenuto", &s(&p.t.join("non_esiste"))]).0, 2);
    assert_eq!(esegui(&["non_un_comando"]).0, 2);
    assert_eq!(esegui(&[]).0, 2);
    assert_eq!(esegui(&["duplicati"]).0, 2);
    // --json va prima del comando, come in argparse
    assert_eq!(esegui(&["spazio", &s(&p.d), "--json"]).0, 2);
    let (codice, out, _) = esegui(&["--help"]);
    assert_eq!(codice, 0);
    assert!(out.contains("duplicati"), "{out}");
    // --version: serve ai pacchetti (deb, AppImage) e a chi controlla cosa ha installato
    let (codice, out, _) = esegui(&["--version"]);
    assert_eq!(codice, 0);
    assert_eq!(out.trim(), format!("organizer {}", crate::VERSIONE));
}

// tests/test_automatico.py: il parser stesso non accetta abbreviazioni
#[test]
fn test_abbreviazioni_rifiutate() {
    let p = Prova::nuova();
    for abbreviata in ["--appl", "--applic"] {
        assert!(analizza(&["integrita".to_string(), s(&p.d), abbreviata.to_string()]).is_err());
    }
    assert!(analizza(&["integrita".to_string(), s(&p.d), "--applica".to_string()]).is_ok());
}

// tests/test_automatico.py::test_cli_una_volta_avviso_e_automatico
#[test]
fn test_osserva_una_volta_avviso_e_automatico() {
    let p = Prova::nuova();
    let dest = p.t.join("ordinati");
    let stato = p.t.join("stato.json");
    let base =
        ["osserva", &s(&p.d), &s(&dest), "--una-volta", "--stabile", "0", "--stato", &s(&stato)].map(String::from);
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    p.file("gia.txt", "g");
    esegui(&base); // baseline
    let nuovo = p.file("nuovo.txt", "n");
    esegui(&base); // visto
    let (codice, out, _) = esegui(&base); // solo avviso
    assert_eq!(codice, 0);
    assert!(out.contains("da spostare"), "{out}");
    assert!(nuovo.exists());
    let mut auto = base.clone();
    auto.push("--automatico");
    esegui(&auto);
    assert!(!nuovo.exists());
    assert!(dest.join("TXT/nuovo.txt").exists());
    assert!(p.d.join("gia.txt").exists()); // il vecchio mai toccato
}

/// `annulla` da riga di comando, e poi un altro giro di `osserva --automatico`: il file resta dov'e' tornato.
#[test]
fn osserva_non_rifa_quello_che_si_e_annullato() {
    let p = Prova::nuova();
    let (dest, stato) = (p.t.join("ordinati"), p.t.join("stato.json"));
    let base =
        ["osserva", &s(&p.d), &s(&dest), "--una-volta", "--stabile", "0", "--automatico", "--stato", &s(&stato)].map(String::from);
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    let vecchio = p.file("vecchio.txt", "v");
    esegui(&base);
    let nuovo = p.file("nuovo.txt", "n");
    esegui(&base);
    esegui(&base);
    assert!(!nuovo.exists());
    let registro = sicuro::elenco_registri().remove(0);
    assert_eq!(esegui(&["annulla", registro["file"].as_str().unwrap()]).0, 0);
    p.file("vecchio.txt", "modificato");
    for _ in 0..4 {
        assert_eq!(esegui(&base).0, 0);
    }
    assert!(nuovo.is_file() && vecchio.is_file());
    // la stessa cartella scritta in un altro modo
    let storta = s(&p.d.join("sotto").join(".."));
    std::fs::create_dir(p.d.join("sotto")).unwrap();
    let base: Vec<&str> = base.iter().map(|a| if *a == s(&p.d) { storta.as_str() } else { *a }).collect();
    for _ in 0..3 {
        assert_eq!(esegui(&base).0, 0);
    }
    assert!(nuovo.is_file() && vecchio.is_file());
}

/// Lo stato vuoto della 0.27.1 su un disco a parte: i file che ci sono restano dove sono, e una volta lo si dice.
#[test]
fn osserva_dice_se_i_file_c_erano_gia() {
    let p = Prova::nuova();
    let finto: osserva::MontaggioFinto = std::sync::Arc::new(|_| "/home|1".into());
    p.innesta("osserva.montaggio", finto);
    let (dest, stato) = (p.t.join("ordinati"), p.t.join("stato.json"));
    fs::write(&stato, "{}").unwrap();
    p.file("arrivato.txt", "x");
    let base =
        ["osserva", &s(&p.d), &s(&dest), "--una-volta", "--stabile", "0", "--automatico", "--stato", &s(&stato)].map(String::from);
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    let frase = tf("{0} file c'erano già e restano dove sono: per smistarli usa Sposta.", &[&1]);
    let (codice, _, err) = esegui(&base);
    assert!(codice == 0 && err.contains(&frase), "{err}");
    let (_, _, err) = esegui(&base);
    assert!(!err.contains(&frase) && !dest.exists());
    // un altro disco nello stesso posto: i file arrivati dall'ultimo giro restano li', e non in silenzio
    let nuovo = p.file("nuovo.txt", "x");
    let finto: osserva::MontaggioFinto = std::sync::Arc::new(|_| "/home|2".into());
    p.innesta("osserva.montaggio", finto);
    let (codice, _, err) = esegui(&base);
    assert!(codice == 0 && err.contains(&frase), "{err}");
    let (_, _, err) = esegui(&base);
    assert!(!err.contains(&frase) && nuovo.is_file() && !dest.exists());
}

/// Il disco non c'e': quello che si sapeva resta, e non e' un successo. E un file che non si legge mai (`nul`,
/// su Windows) alla prima lettura non rende nuovi i vecchi.
#[test]
fn osserva_disco_che_sparisce_e_file_illeggibile() {
    let p = Prova::nuova();
    let (dest, stato) = (p.t.join("ordinati"), p.t.join("stato.json"));
    let base =
        ["osserva", &s(&p.d), &s(&dest), "--una-volta", "--stabile", "0", "--automatico", "--stato", &s(&stato)].map(String::from);
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    let vecchio = p.file("vecchio.txt", "v");
    let nul = PathBuf::from(format!(r"\\?\{}\nul", p.d.display()));
    if cfg!(windows) {
        fs::write(&nul, "x").unwrap();
    }
    for _ in 0..3 {
        assert_eq!(esegui(&base).0, 0);
    }
    let via = p.t.join("staccata");
    fs::rename(&p.d, &via).unwrap();
    let prima = fs::read_to_string(&stato).unwrap();
    assert_ne!(esegui(&base).0, 0);
    assert_eq!(fs::read_to_string(&stato).unwrap(), prima);
    // mai vista prima: non si ricorda «vuota»
    fs::remove_file(&stato).unwrap();
    esegui(&base);
    assert!(!stato.exists());
    fs::rename(&via, &p.d).unwrap();
    for _ in 0..3 {
        assert_eq!(esegui(&base).0, 0);
    }
    assert!(vecchio.is_file() && !dest.exists());
    if cfg!(windows) {
        fs::remove_file(&nul).unwrap();
    }
}

// lo stato di osserva senza --stato: nella cartella dei dati, col nome di Python
#[test]
fn test_osserva_stato_nella_cartella_dati() {
    let p = Prova::nuova();
    let f = file_stato(&p.d);
    assert!(f.starts_with(&p.dati));
    let nome = f.file_name().unwrap().to_string_lossy().into_owned();
    assert!(nome.starts_with("watch_") && nome.ends_with(".json") && nome.len() == "watch_".len() + 10 + 5);
    fs::create_dir_all(&p.dati).unwrap();
    let (codice, _, _) = esegui(&["osserva", &s(&p.d), &s(&p.t.join("o")), "--una-volta"]);
    assert_eq!(codice, 0);
    assert!(f.exists());
}

// tests/test_confronti_spazio.py
#[test]
fn test_duplicati_confronto() {
    let p = Prova::nuova();
    let a = p.d.join("A");
    let b = p.d.join("B");
    p.file("A/x.txt", "uguale");
    let b1 = p.file("B/x copia.txt", "uguale");
    p.file("B/altro.txt", "diverso");
    let (codice, _, _) = esegui(&["duplicati", "confronto", &s(&a), &s(&b)]);
    assert_eq!(codice, 0);
    assert!(b1.exists());
    esegui(&["duplicati", "confronto", &s(&a), &s(&b), "--applica"]);
    assert!(!b1.exists());
    assert!(a.join("x.txt").exists());
}

#[test]
fn test_confronta_anteprima_non_copia() {
    let p = Prova::nuova();
    p.file("A/uno.txt", "");
    fs::create_dir_all(p.d.join("B")).unwrap();
    esegui(&["confronta", &s(&p.d.join("A")), &s(&p.d.join("B")), "--copia-in-b"]);
    assert!(!p.d.join("B/uno.txt").exists());
    esegui(&["confronta", &s(&p.d.join("A")), &s(&p.d.join("B")), "--copia-in-b", "--applica"]);
    assert!(p.d.join("B/uno.txt").exists());
    // le tre copie si escludono a vicenda
    assert_eq!(esegui(&["confronta", &s(&p.d.join("A")), &s(&p.d.join("B")), "--copia-in-a", "--specchio"]).0, 2);
}

#[test]
fn test_spazio_json() {
    let p = Prova::nuova();
    p.file("a/1.bin", &"x".repeat(50));
    let (codice, out, _) = esegui(&["--json", "spazio", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert_eq!(json_di(&out)["cartelle"][0]["nome"], "a");
}

// tests/test_integrita_ebook.py
#[test]
fn test_integrita() {
    let p = Prova::nuova();
    let pdf = crate::integrita::prove::pdf_bytes();
    let buono = p.file_byte("ok.pdf", &pdf);
    let rotto = p.file_byte("rotto.pdf", &pdf[..100]);
    let (codice, out, _) = esegui(&["--json", "integrita", &s(&p.d)]);
    assert_eq!(codice, 0);
    let rotti: Vec<String> = json_di(&out)["rotti"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| Path::new(x["percorso"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(rotti, ["rotto.pdf"]);
    assert!(rotto.exists()); // anteprima
    esegui(&["integrita", &s(&p.d), "--applica"]);
    assert!(!rotto.exists());
    assert!(buono.exists());
}

#[test]
fn test_ebook() {
    let p = Prova::nuova();
    let e = p.file_byte("Dune.epub", &crate::integrita::prove::epub_bytes(b""));
    let m = p.file_byte("Dune.mobi", &crate::integrita::prove::mobi_bytes(false));
    let (codice, out, _) = esegui(&["duplicati", "ebook", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert!(out.contains("tieni"), "{out}");
    assert!(m.exists());
    esegui(&["duplicati", "ebook", &s(&p.d), "--applica"]);
    assert!(e.exists());
    assert!(!m.exists());
}

// tests/test_foto.py::test_cli_anteprima_e_applica
#[test]
fn test_foto_anteprima_e_applica() {
    use crate::foto::prove::{ridotta, salva, scena};
    let p = Prova::nuova();
    let a = scena(8, 400);
    salva(&p, "g.png", &a);
    let piccola = salva(&p, "p.png", &ridotta(&a, 100));
    let (codice, _, _) = esegui(&["duplicati", "foto", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert!(piccola.exists());
    esegui(&["duplicati", "foto", &s(&p.d), "--applica"]);
    assert!(!piccola.exists());
}

// tests/test_nuove_010.py
#[test]
fn test_impronte_crea_e_verifica() {
    let p = Prova::nuova();
    p.file("a.txt", "");
    assert_eq!(esegui(&["impronte", "crea", &s(&p.d)]).0, 0);
    let (codice, out, _) = esegui(&["--json", "impronte", "verifica", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert!(out.contains("\"controllati\": 1"), "{out}");
}

#[test]
fn test_specchio() {
    let p = Prova::nuova();
    let (a, b) = (p.d.join("A"), p.d.join("B"));
    p.file("A/uguale.txt", "stesso");
    p.file("B/uguale.txt", "stesso");
    p.file("A/sub/nuovo.txt", "nuovo");
    p.file("A/cambiato.txt", "versione di A");
    p.file("B/cambiato.txt", "B vecchia");
    p.file("B/extra.txt", "solo in B");
    let (codice, out, _) = esegui(&["confronta", &s(&a), &s(&b), "--specchio", "--togli-extra"]);
    assert_eq!(codice, 0);
    assert!(out.contains("1 da copiare, 1 da aggiornare, 1 da togliere"), "{out}");
    assert!(b.join("extra.txt").exists()); // senza --applica niente si muove
    let (codice, out, _) = esegui(&["confronta", &s(&a), &s(&b), "--specchio", "--applica"]);
    assert_eq!(codice, 0);
    assert!(out.contains("copiati: 1, aggiornati: 1, tolti: 0"), "{out}");
    assert!(b.join("extra.txt").exists());
    assert_eq!(fs::read_to_string(b.join("cambiato.txt")).unwrap(), "versione di A");
}

// tests/test_storico.py::test_cli_storico_e_annulla_solo
#[test]
fn test_storico_e_annulla_solo() {
    let p = Prova::nuova();
    let a = p.file("a.txt", "");
    let b = p.file("b.txt", "");
    pulizia::al_cestino(&[a.clone(), b.clone()], None, None, None);
    let (codice, out, _) = esegui(&["--json", "storico"]);
    assert_eq!(codice, 0);
    let reg = json_di(&out)["registri"][0].clone();
    assert_eq!((reg["tipo"].as_str(), reg["elementi"].as_u64()), (Some("cestino"), Some(2)));
    let f = reg["file"].as_str().unwrap().to_string();
    let (codice, _, _) = esegui(&["annulla", &f, "--solo", "1"]);
    assert_eq!(codice, 0);
    assert_eq!(usize::from(a.exists()) + usize::from(b.exists()), 1);
    assert_eq!(esegui(&["annulla", &f, "--solo", "x"]).0, 2);
    let (codice, out, _) = esegui(&["storico"]);
    assert_eq!(codice, 0);
    assert!(out.contains("cestino"), "{out}");
}

#[test]
fn test_nomi_e_archivi_in_anteprima() {
    let p = Prova::nuova();
    p.file("vuoto.txt", "");
    let (codice, out, _) = esegui(&["--json", "nomi", &s(&p.d), "--vuoti"]);
    assert_eq!(codice, 0);
    assert_eq!(json_di(&out)["trovati"][0]["problema"], "vuoto");
    assert!(p.d.join("vuoto.txt").exists());
    p.file("cartella/dentro.txt", "x");
    let (codice, out, _) = esegui(&["--json", "archivi", "comprimi", &s(&p.d)]);
    assert_eq!(codice, 0);
    assert_eq!(json_di(&out)["trovati"].as_array().unwrap().len(), 1);
    assert!(!p.d.join("cartella.zip").exists());
}

#[test]
fn test_immagini_qualita_fuori_misura() {
    let p = Prova::nuova();
    let (codice, out, _) = esegui(&["immagini", &s(&p.d), "--qualita", "10"]);
    assert_eq!(codice, 1);
    assert!(out.contains("--qualita"), "{out}");
}

#[test]
fn test_come_float_come_python() {
    assert_eq!(come_float(50.0), "50.0");
    assert_eq!(come_float(33.3), "33.3");
}

#[test]
fn rapporto_scadenze_e_dischi() {
    let p = Prova::nuova();
    p.casa(&p.t.join("casa"));
    p.innesta("temporanei.posti", Vec::<crate::temporanei::Posto>::new());
    p.file("film/a.mkv", "12345");
    let (codice, out, _) = esegui(&["--json", "rapporto", &s(&p.d)]);
    assert_eq!(codice, 0, "{out}");
    assert!(out.contains("in_breve") && out.contains("film"), "{out}");
    let (codice, out, _) = esegui(&["scadenze"]);
    assert_eq!(codice, 0, "{out}");
    // pianificabili, ma mai con --applica
    let comando = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    crate::pianifica::controlla_comando(&comando(&["scadenze"])).unwrap();
    assert!(crate::pianifica::controlla_comando(&comando(&["scadenze", "--applica"])).is_err());
    let disco = crate::smart::Disco { nome: "Finto".into(), sano: Some(false), ..Default::default() };
    p.innesta("smart.leggi", vec![disco]);
    let (codice, out, _) = esegui(&["dischi"]);
    assert_eq!(codice, 1);
    assert!(out.contains("Finto"), "{out}");
}

#[test]
fn recupera_elenca_filtra_e_salva_altrove() {
    use crate::recupero::disco_finto;
    let p = Prova::nuova();
    let disco = p.d.join("disco.img");
    std::fs::write(&disco, disco_finto::con_tre_file().0).unwrap();
    let (codice, out, err) = esegui(&["recupera", &s(&disco)]);
    assert_eq!(codice, 0, "{out}{err}");
    assert!(out.contains("gita.txt") && out.contains("conti.txt") && !out.contains("sparito.bin"), "{out}");
    assert!(esegui(&["recupera", &s(&disco), "--anche-persi"]).1.contains("sparito.bin"));
    let fuori = p.d.join("fuori");
    let (codice, out, err) = esegui(&["--json", "recupera", &s(&disco), "--cerca", "GITA", "--in", &s(&fuori)]);
    assert_eq!(codice, 0, "{out}{err}");
    assert_eq!((codice, json_di(&out)["salvati"].as_array().unwrap().len()), (0, 1), "{out}");
    assert_eq!(std::fs::read(fuori.join("Viaggi").join("gita.txt")).unwrap(), b"al mare");
    // un disco vero: mai su se stesso
    let vol = crate::recupero::Volume::apri(std::sync::Arc::new(disco_finto::con_tre_file().0)).unwrap();
    p.innesta("recupero.apri", vol);
    p.innesta("recupero.vietata", true);
    let (codice, _, err) = esegui(&["recupera", "d:", "--in", &s(&p.d.join("qui"))]);
    assert!(codice != 0 && !err.is_empty() && !p.d.join("qui").exists(), "{err}");
}

#[test]
fn recupera_profondo_trova_dal_contenuto() {
    use crate::recupero::disco_finto;
    let p = Prova::nuova();
    let mut d = disco_finto::con_tre_file();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(70, 70).write_to(&mut png, image::ImageFormat::Png).unwrap();
    d.scrivi(200, &png.into_inner());
    let disco = p.d.join("disco.img");
    std::fs::write(&disco, d.0).unwrap();
    assert!(!esegui(&["recupera", &s(&disco)]).1.contains(".png"));
    let (codice, out, err) = esegui(&["--json", "recupera", &s(&disco), "--profondo", "--cerca", "png", "--in", &s(&p.d.join("fuori"))]);
    assert_eq!(codice, 0, "{out}{err}");
    let j = json_di(&out);
    assert_eq!((j["salvati"].as_array().unwrap().len(), j["profondo_percento"].as_i64()), (1, Some(100)), "{out}");
}

#[test]
fn dispositivi_dice_cosa_non_va_e_copia_i_driver() {
    use crate::dispositivi::{Controller, Dispositivo};
    let p = Prova::nuova();
    let d = |nome: &str| Dispositivo { nome: nome.into(), ..Dispositivo::default() };
    let guasto = Dispositivo { problema: 28, ..d("Guasto") };
    p.innesta("dispositivi.elenco", vec![d("Mouse"), guasto, Dispositivo { controller: Some(Controller::Nvme), ..d("Disco") }]);
    let (codice, out, err) = esegui(&["dispositivi"]);
    assert_eq!(codice, 0, "{out}{err}");
    assert!(out.contains("Guasto") && out.contains("Disco") && !out.contains("Mouse"), "{out}");
    let j = json_di(&esegui(&["--json", "dispositivi", "--tutti"]).1);
    assert_eq!((j["dispositivi"].as_array().unwrap().len(), j["dispositivi"][0]["codice"].as_i64()), (3, Some(28)));
    p.file("archivio/x.inf_1/x.inf", "inf");
    p.innesta("dispositivi.pacchetti", vec![p.d.join("archivio").join("x.inf_1")]);
    let dest = p.d.join("copie");
    std::fs::create_dir(&dest).unwrap();
    let (codice, out, err) = esegui(&["--json", "dispositivi", "--copia", &s(&dest)]);
    assert_eq!(codice, 0, "{out}{err}");
    assert!(std::path::Path::new(json_di(&out)["copia"].as_str().unwrap()).join("x.inf_1").join("x.inf").is_file());
}

#[cfg(feature = "sincronizza")]
#[test]
fn sincronizza_elenco_confronta_ed_esegui() {
    use crate::sincronizza::{self as sinc, Coppia, Modo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    let (o, d) = (p.d.join("O"), p.d.join("D"));
    p.file("O/nuovo [1].txt", "nuovo");
    let extra = p.file("D/extra.txt", "solo qui");
    let (codice, out, _) = esegui(&["sincronizza", "elenco"]);
    assert_eq!(codice, 0);
    assert!(out.contains(&t("Nessuna coppia salvata.")), "{out}");
    // senza coppia salvata: --da / --a
    let (codice, out, err) = esegui(&["sincronizza", "confronta", "--da", &s(&o), "--a", &s(&d), "--json"]);
    assert_eq!(codice, 0, "{out}{err}");
    let j = json_di(&out);
    let voci = j["piano"]["voci"].as_array().unwrap();
    assert_eq!(voci.len(), 2);
    assert!(voci.iter().any(|v| v["categoria"] == "nuovo" && v["rel"] == "nuovo [1].txt"));
    assert!(voci.iter().any(|v| v["categoria"] == "solo_destinazione"));
    let k = sinc::metti(Coppia::nuova("cli", &o, &d, Modo::Copia)).unwrap();
    let (_, out, _) = esegui(&["--json", "sincronizza", "elenco"]);
    assert_eq!(json_di(&out)["coppie"][0]["id"], k.id.as_str());
    let (codice, _, err) = esegui(&["sincronizza", "esegui", "inventato", "--si"]);
    assert_eq!(codice, 2, "{err}");
    // senza --si: solo anteprima
    let (codice, out, _) = esegui(&["sincronizza", "esegui", &k.id, "--specchio"]);
    assert_eq!(codice, 0, "{out}");
    assert!(out.contains("--si") && !d.join("nuovo [1].txt").exists() && extra.exists(), "{out}");
    // l'unico file della destinazione andrebbe via: senza --consenti-molte-rimozioni no
    let (codice, out, err) = esegui(&["sincronizza", "esegui", &k.id, "--specchio", "--si"]);
    assert_ne!(codice, 0, "{out}{err}");
    assert!(out.contains("--consenti-molte-rimozioni") && extra.exists() && !d.join("nuovo [1].txt").exists(), "{out}");
    let (codice, out, _) = esegui(&["sincronizza", "esegui", &k.id, "--specchio", "--si", "--consenti-molte-rimozioni"]);
    assert_eq!(codice, 0, "{out}");
    assert_eq!(fs::read_to_string(d.join("nuovo [1].txt")).unwrap(), "nuovo");
    assert!(!extra.exists() && p.cestino.join("extra.txt").is_file());
    // la coppia salvata resta in modo Copia: --specchio vale per quella volta
    assert_eq!(sinc::trova(&k.id).unwrap().modo, Modo::Copia);
}

/// `backup svuota`: senza --si dice solo cosa c'e', con --si cancella `_da_svuotare`.
#[cfg(feature = "backup")]
#[test]
fn backup_svuota_solo_col_si() {
    use crate::backup::{self, Conserva, Processo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    p.file("O/a.txt", "alfa");
    fs::create_dir_all(p.d.join("D")).unwrap();
    let mut k = Processo::nuovo("cli", &[p.d.join("O")], &p.d.join("D"));
    k.conserva = Conserva { giornaliere: 1, settimanali: 0, mensili: 0 };
    let k = backup::metti(k).unwrap();
    backup::esegui(&k, backup::Opzioni::default(), None, None).unwrap();
    backup::esegui(&k, backup::Opzioni::default(), None, None).unwrap();
    assert_eq!(backup::da_svuotare(&k).versioni.len(), 1);
    let (codice, out, _) = esegui(&["backup", "svuota", &k.id]);
    assert_eq!(codice, 0, "{out}");
    assert!(out.contains("--si") && backup::da_svuotare(&k).versioni.len() == 1, "{out}");
    let (codice, out, _) = esegui(&["backup", "svuota", &k.id, "--si"]);
    assert_eq!(codice, 0, "{out}");
    assert!(backup::da_svuotare(&k).versioni.is_empty() && backup::versioni(&k).len() == 1);
}

#[cfg(feature = "backup")]
#[test]
fn backup_elenco_esegui_versioni_ripristina_stato() {
    use crate::backup::{self, Processo};
    let p = Prova::nuova();
    p.innesta("browser.radici", Vec::<crate::browser::Radice>::new());
    p.file("O/a [1].txt", "alfa");
    fs::create_dir_all(p.d.join("D")).unwrap();
    let (codice, out, _) = esegui(&["backup", "elenco"]);
    assert_eq!(codice, 0);
    assert!(out.contains(&t("Nessun backup salvato.")), "{out}");
    let k = backup::metti(Processo::nuovo("cli", &[p.d.join("O")], &p.d.join("D"))).unwrap();
    let (_, out, _) = esegui(&["--json", "backup", "elenco"]);
    assert_eq!(json_di(&out)["backup"][0]["id"], k.id.as_str());
    let (codice, _, err) = esegui(&["backup", "esegui", "inventato"]);
    assert_eq!(codice, 2, "{err}");
    let (codice, out, err) = esegui(&["--json", "backup", "esegui", &k.id, "--verifica-completa"]);
    assert_eq!(codice, 0, "{out}{err}");
    let j = json_di(&out);
    assert_eq!(j["rapporto"]["copiati"], 1);
    assert_eq!(j["rapporto"]["verifica"]["completa"], true);
    let versione = j["rapporto"]["versione"].as_str().unwrap().to_string();
    let (codice, out, _) = esegui(&["backup", "versioni", &k.id]);
    assert_eq!(codice, 0);
    assert!(out.contains(&versione), "{out}");
    // ripristino: senza --si solo anteprima; una cartella non vuota e' rifiutata
    let dove = p.t.join("rimessi");
    let (codice, out, _) = esegui(&["backup", "ripristina", &k.id, &versione, "--in", &s(&dove)]);
    assert_eq!(codice, 0, "{out}");
    assert!(out.contains("--si") && !dove.exists(), "{out}");
    let (codice, out, _) = esegui(&["backup", "ripristina", &k.id, &versione, "--in", &s(&dove), "--si"]);
    assert_eq!(codice, 0, "{out}");
    assert_eq!(fs::read_to_string(dove.join("O/a [1].txt")).unwrap(), "alfa");
    let (codice, _, err) = esegui(&["backup", "ripristina", &k.id, &versione, "--in", &s(&dove), "--si"]);
    assert_eq!(codice, 2, "{err}");
    let (codice, out, _) = esegui(&["--json", "backup", "stato"]);
    assert_eq!(codice, 0);
    let j = json_di(&out);
    assert_eq!(j["stato"][0]["versioni"], 1);
    assert_eq!(j["stato"][0]["ultimo"]["fine"], "riuscito");
}

#[test]
fn browser_elenco_pulizia_con_si_e_segnalibri() {
    use crate::browser::Radice;
    let p = Prova::nuova();
    let ud = p.d.join("ud");
    p.file("ud/Default/Preferences", "{}");
    let cache = p.file("ud/Default/Cache/Cache_Data/f", "1234567890");
    let cookie = p.file("ud/Default/Cookies", "segreto");
    p.file("ud/Default/Bookmarks", r#"{"roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","name":"A","url":"https://a.example/"}]}}}"#);
    let radice = Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud, ..Radice::default() };
    p.innesta("browser.radici", vec![radice]);
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let (codice, out, _) = esegui(&["browser", "elenco", "--json"]);
    assert_eq!(codice, 0, "{out}");
    let d = json_di(&out);
    assert_eq!(d["profili"][0]["id"], "chrome/Default");
    assert_eq!(d["profili"][0]["cache"], 10);
    // senza --si solo anteprima
    let (codice, out, _) = esegui(&["browser", "pulisci-cache", "--profilo", "chrome/Default"]);
    assert_eq!(codice, 0, "{out}");
    assert!(out.contains("--si") && cache.is_file(), "{out}");
    let (codice, _, err) = esegui(&["browser", "pulisci-cache", "--profilo", "inventato", "--si"]);
    assert_eq!(codice, 2, "{err}");
    let (codice, out, _) = esegui(&["browser", "pulisci-cache", "--profilo", "chrome/Default", "--si"]);
    assert_eq!(codice, 0, "{out}");
    assert!(!cache.exists() && cookie.is_file());
    let dest = p.t.join("esportati");
    fs::create_dir_all(&dest).unwrap();
    let (codice, out, err) = esegui(&["--json", "browser", "segnalibri", "--profilo", "chrome/Default", "--in", &s(&dest)]);
    assert_eq!(codice, 0, "{out}{err}");
    let d = json_di(&out);
    assert_eq!((d["segnalibri"].as_u64(), d["persi"].as_u64()), (Some(1), Some(0)));
    assert!(Path::new(d["file"].as_str().unwrap()).is_file());
}

/// Il gestore di Ctrl+C rimette il modo della console salvato da `senza_eco` e lo dimentica.
#[cfg(all(feature = "browser", windows))]
#[test]
fn eco_della_console_rimessa_dal_gestore_di_ctrl_c() {
    use windows_sys::Win32::System::Console::{GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE};
    let mut modo = 0;
    // SAFETY: legge il modo attuale (se l'ingresso e' una console) in una variabile locale.
    unsafe {
        GetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), &mut modo);
    }
    // lo stesso modo di adesso: rimetterlo non cambia la console di chi lancia i collaudi
    *eco_di_prima() = Some(modo);
    rimetti_eco();
    assert!(eco_di_prima().is_none());
    rimetti_eco(); // la seconda volta niente
}

#[test]
fn browser_copia_cifrata_e_apertura_con_la_password_fuori_dalla_riga_di_comando() {
    use crate::browser::Radice;
    use crate::browser::copia::Costo;
    let p = Prova::nuova();
    let ud = p.d.join("ud");
    p.file("ud/Default/Preferences", r#"{"homepage":"https://casa.example/"}"#);
    p.file("ud/Default/Cookies", "SENTINELLA_COOKIE");
    p.file("ud/Default/Bookmarks", r#"{"roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","name":"A","url":"https://a.example/"}]}}}"#);
    let radice = Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() };
    p.innesta("browser.radici", vec![radice]);
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    p.innesta("browser.costo", Costo { memoria_kib: 64, passi: 1, fili: 1 });
    let dest = p.t.join("copie");
    fs::create_dir_all(&dest).unwrap();
    // profilo, cartella e file si controllano prima di chiedere la password (qui non c'e')
    p.ambiente("ORGANIZER_PASSWORD", None);
    let (codice, _, err) = esegui(&["browser", "copia-cifrata", "--profilo", "inventato", "--in", &s(&dest)]);
    assert_eq!(codice, 2, "{err}");
    assert!(err.contains("inventato") && !err.contains(&t("Scrivi la password.")), "{err}");
    let (codice, _, err) = esegui(&["browser", "copia-cifrata", "--profilo", "chrome/Default", "--in", &s(&ud.join("Default"))]);
    assert_eq!(codice, 2, "{err}");
    assert!(!err.contains(&t("Scrivi la password.")), "{err}");
    let (codice, _, err) = esegui(&["browser", "apri-copia", &s(&p.t.join("non_c_e.orgsegnalibri")), "--in", &s(&dest)]);
    assert_ne!(codice, 0, "{err}");
    assert!(!err.contains(&t("Scrivi la password.")), "{err}");
    // password corta: rifiutata, niente scritto
    p.ambiente("ORGANIZER_PASSWORD", Some("corta"));
    let (codice, _, err) = esegui(&["browser", "copia-cifrata", "--profilo", "chrome/Default", "--in", &s(&dest)]);
    assert_eq!(codice, 2, "{err}");
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    p.ambiente("ORGANIZER_PASSWORD", Some("una password lunga"));
    let (codice, out, err) = esegui(&["--json", "browser", "copia-cifrata", "--profilo", "chrome/Default", "--in", &s(&dest)]);
    assert_eq!(codice, 0, "{out}{err}");
    assert!(!out.contains("una password lunga") && !err.contains("una password lunga"));
    let d = json_di(&out);
    let file = d["file"].as_str().unwrap().to_string();
    assert_eq!(d["segnalibri"], 1);
    // nella cartella del profilo: no
    let (codice, _, _) = esegui(&["browser", "apri-copia", &file, "--in", &s(&ud.join("Default"))]);
    assert_eq!(codice, 2);
    let fuori = p.t.join("aperte");
    fs::create_dir_all(&fuori).unwrap();
    p.ambiente("ORGANIZER_PASSWORD", Some("una password sbagliata"));
    let (codice, _, err) = esegui(&["browser", "apri-copia", &file, "--in", &s(&fuori)]);
    assert_eq!(codice, 2, "{err}");
    assert_eq!(fs::read_dir(&fuori).unwrap().count(), 0);
    p.ambiente("ORGANIZER_PASSWORD", Some("una password lunga"));
    let (codice, out, err) = esegui(&["--json", "browser", "apri-copia", &file, "--in", &s(&fuori)]);
    assert_eq!(codice, 0, "{out}{err}");
    let nuova = PathBuf::from(json_di(&out)["cartella"].as_str().unwrap());
    let leggimi = fs::read_to_string(nuova.join("leggimi.txt")).unwrap();
    assert!(leggimi.contains("https://casa.example/") && !leggimi.contains("SENTINELLA"));
    // la password non e' un argomento della riga di comando
    let (codice, _, _) = esegui(&["browser", "apri-copia", &file, "--in", &s(&fuori), "--password", "una password lunga"]);
    assert_eq!(codice, 2);
}

/// `spotify`: Client ID, cartella, profili, pianificazione, scollega solo col --si, giro
/// pianificato che non tocca (nessuna rete).
#[cfg(feature = "spotify")]
#[test]
fn spotify_dalla_riga_di_comando() {
    use crate::spotify::{self as sp, Profilo};
    let p = Prova::nuova();
    let crea: crate::pianifica::CreaFinto = std::sync::Arc::new(|_| Ok(()));
    p.innesta("pianifica.crea", crea);
    let togli: crate::pianifica::TogliFinto = std::sync::Arc::new(|_| {});
    p.innesta("pianifica.togli", togli);
    let (codice, out, _) = esegui(&["spotify", "profili"]);
    assert_eq!(codice, 0);
    assert!(out.contains(&t("Nessun profilo Spotify collegato.")), "{out}");
    // un Client secret o un testo a caso non si salva
    let (codice, _, _) = esegui(&["spotify", "client-id", "spak_foKe5cMikdcsA3mMDu2h9tkQGjJnsGtc"]);
    assert_ne!(codice, 0);
    let (codice, _, err) = esegui(&["spotify", "client-id", "0123456789ABCDEF0123456789abcdef"]);
    assert_eq!(codice, 0, "{err}");
    let dove = p.d.join("Copie");
    let (codice, _, err) = esegui(&["spotify", "cartella", dove.to_str().unwrap(), "--giorni", "30"]);
    assert_eq!(codice, 0, "{err}");
    let (codice, _, _) = esegui(&["spotify", "cartella", "relativa"]);
    assert_ne!(codice, 0);
    let a = sp::carica().unwrap();
    assert_eq!((a.client_id.as_str(), a.cartella_copie(), a.giorni_storico), ("0123456789abcdef0123456789abcdef", dove, 30));
    sp::modifica(|a| {
        a.profili.push(Profilo { id: "utente:1".into(), nome: "Prova".into(), accesso: sp::adesso(), ultima_ok: sp::adesso(), ..Profilo::default() });
        Ok(())
    })
    .unwrap();
    let imp = sp::impronta("utente:1");
    let (_, out, _) = esegui(&["--json", "spotify", "profili"]);
    let j = json_di(&out);
    assert_eq!(j["profili"][0]["id"], imp.as_str());
    assert!(!out.contains("utente:1"), "l'id Spotify non serve fuori: {out}");
    // cadenze sbagliate rifiutate, una buona pianificata
    for sbagliata in ["settimanale:8", "ogni:1", "mensile"] {
        let (codice, _, _) = esegui(&["spotify", "pianifica", &imp, "--ora", "03:00", "--cadenza", sbagliata]);
        assert_ne!(codice, 0, "{sbagliata}");
    }
    let (codice, _, err) = esegui(&["spotify", "pianifica", &imp, "--ora", "03:00", "--cadenza", "settimanale:2"]);
    assert_eq!(codice, 0, "{err}");
    let q = sp::per_impronta(&imp).unwrap();
    assert_eq!(q.cadenza, sp::Cadenza::Settimanale { giorno: 2 });
    let job = sp::pianificazione(&q).unwrap();
    assert_eq!(job.comando, crate::pianifica::comando_spotify(&imp));
    crate::pianifica::controlla_job(&job.comando, job.azione.as_ref()).unwrap();
    // il comando pianificato non si puo' storpiare
    let storto = vec!["spotify".to_string(), "esegui".into(), imp.clone()];
    assert!(crate::pianifica::controlla_job(&storto, job.azione.as_ref()).is_err());
    // copia appena fatta: il giro pianificato non tocca e non chiama Spotify
    let (codice, out, _) = esegui(&["--json", "spotify", "esegui", &imp, "--pianificato"]);
    assert_eq!(codice, 0, "{out}");
    assert_eq!(json_di(&out)["copiato"], false);
    // scollega: senza --si non cambia niente
    let (_, out, _) = esegui(&["spotify", "scollega", &imp]);
    assert!(out.contains("--si") && sp::per_impronta(&imp).is_some(), "{out}");
    let (codice, _, _) = esegui(&["spotify", "scollega", &imp, "--si"]);
    assert_eq!(codice, 0);
    assert!(sp::per_impronta(&imp).is_none());
    assert!(crate::pianifica::carica().iter().all(|j| j.id != job.id));
    let (codice, _, _) = esegui(&["spotify", "esegui", &imp]);
    assert_ne!(codice, 0);
}

/// Un'attivita' rimasta nel sistema non fa girare una pianificazione spenta.
#[cfg(feature = "pianifica")]
#[test]
fn una_pianificazione_spenta_non_gira() {
    let p = Prova::nuova();
    p.innesta("pianifica.crea", std::sync::Arc::new(|_: &crate::pianifica::Job| Ok(())) as crate::pianifica::CreaFinto);
    p.innesta("pianifica.togli", std::sync::Arc::new(|_: &str| {}) as crate::pianifica::TogliFinto);
    let (codice, _, err) = esegui(&["pianifica", "aggiungi", "--ora", "03:00", "--", "duplicati", "contenuto", &s(&p.d)]);
    assert_eq!(codice, 0, "{err}");
    let id = crate::pianifica::carica()[0].id.clone();
    crate::pianifica::accendi(&id, false).unwrap();
    let (codice, _, err) = esegui(&["giro", &id]);
    assert!(codice != 0 && err.contains(&t("la pianificazione è spenta")), "{codice} {err}");
    assert!(crate::pianifica::ultimo(&id).is_none(), "non ha girato");
}

/// Sempre acceso: prima il disco dove si smista manca, poi al suo posto ce n'e' un altro, vuoto. Si dicono tutti
/// e due i motivi, una volta sola.
#[test]
fn osserva_dice_anche_il_secondo_motivo() {
    let p = Prova::nuova();
    let (dentro, nas) = (p.d.join("in"), p.d.join("nas"));
    p.file("in/arrivo.txt", "x");
    fs::create_dir(&nas).unwrap();
    let posto = s(&nas);
    let quale = std::sync::Arc::new(std::sync::Mutex::new(format!("{posto}|2")));
    let (q, n) = (quale.clone(), nas.clone());
    let finto: osserva::MontaggioFinto = std::sync::Arc::new(move |c| if c.starts_with(&n) { q.lock().unwrap().clone() } else { "/|1".into() });
    p.innesta("osserva.montaggio", finto);
    let stato = p.t.join("stato.json");
    fs::write(&stato, json!({ "verso": format!("{posto}|2"), "disco": "/|1", "letto": 1.0 }).to_string()).unwrap();
    let argomenti = ["osserva", &s(&dentro), &posto, "--ogni", "0.2", "--stabile", "0", "--automatico", "--stato", &s(&stato)].map(String::from);
    *quale.lock().unwrap() = format!("{}|1", s(&p.d));
    let ferma = Ferma::nuovo();
    let f = ferma.clone();
    let filo = std::thread::spawn(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        esegui_con(&argomenti, &mut out, &mut err, &f, false);
        String::from_utf8_lossy(&err).into_owned()
    });
    std::thread::sleep(Duration::from_millis(1500));
    *quale.lock().unwrap() = format!("{posto}|3");
    std::thread::sleep(Duration::from_millis(1500));
    ferma.ferma();
    let err = filo.join().unwrap();
    let volte = |frase: &str| err.matches(frase).count();
    assert_eq!((volte("non raggiungibile"), volte("è cambiato")), (1, 1), "{err}");
    assert!(dentro.join("arrivo.txt").is_file());
}

/// Solo avvisi, sempre acceso: i primi già detti non tolgono il posto agli altri.
#[test]
fn osserva_avvisa_di_tutti_anche_oltre_il_massimo() {
    let p = Prova::nuova();
    for n in ["a", "b", "c", "d", "e"] {
        p.file(&format!("in/{n}.txt"), n);
    }
    let stato = p.t.join("stato.json");
    fs::write(&stato, json!({ "letto": 1.0 }).to_string()).unwrap();
    let argomenti = [
        "osserva", &s(&p.d.join("in")), &s(&p.d.join("fuori")), "--ogni", "0.2", "--stabile", "0", "--massimo", "2", "--stato", &s(&stato),
    ]
    .map(String::from);
    let ferma = Ferma::nuovo();
    let f = ferma.clone();
    let filo = std::thread::spawn(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        esegui_con(&argomenti, &mut out, &mut err, &f, false);
        String::from_utf8_lossy(&out).into_owned()
    });
    std::thread::sleep(Duration::from_millis(2500));
    ferma.ferma();
    let out = filo.join().unwrap();
    for n in ["a", "b", "c", "d", "e"] {
        assert_eq!(out.matches(&s(&p.d.join("in").join(format!("{n}.txt")))).count(), 1, "{n}: {out}");
    }
}

/// Chi non ha un posto non ferma gli altri, nemmeno se da solo riempie il gruppo.
#[test]
fn osserva_chi_non_ha_un_posto_non_ferma_gli_altri() {
    let p = Prova::nuova();
    let finto: crate::sposta::DataImpossibile = std::sync::Arc::new(|q: &Path| crate::base::nome(q).starts_with("storto"));
    p.innesta("sposta.data_impossibile", finto);
    let (dentro, dest, stato) = (p.d.join("in"), p.d.join("fuori"), p.t.join("stato.json"));
    for n in ["in/storto1.txt", "in/storto2.txt", "in/zeta.txt"] {
        p.file(n, n);
    }
    fs::write(&stato, json!({ "letto": 1.0 }).to_string()).unwrap();
    let base = [
        "osserva", &s(&dentro), &s(&dest), "--una-volta", "--stabile", "0", "--regola", "data", "--massimo", "1", "--automatico", "--stato",
        &s(&stato),
    ]
    .map(String::from);
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    esegui(&base);
    esegui(&base);
    assert!(!dentro.join("zeta.txt").exists() && dentro.join("storto1.txt").is_file());
}

/// Un file detto, portato via, e poi un altro con lo stesso nome: si dice anche quello.
#[test]
fn osserva_dice_anche_quello_nuovo_con_lo_stesso_nome() {
    let p = Prova::nuova();
    let f = p.file("in/scan.pdf", "uno");
    let stato = p.t.join("stato.json");
    fs::write(&stato, json!({ "letto": 1.0 }).to_string()).unwrap();
    let argomenti =
        ["osserva", &s(&p.d.join("in")), &s(&p.d.join("fuori")), "--ogni", "0.2", "--stabile", "0", "--stato", &s(&stato)].map(String::from);
    let ferma = Ferma::nuovo();
    let ferma_filo = ferma.clone();
    let filo = std::thread::spawn(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        esegui_con(&argomenti, &mut out, &mut err, &ferma_filo, false);
        String::from_utf8_lossy(&out).into_owned()
    });
    std::thread::sleep(Duration::from_millis(1200));
    fs::remove_file(&f).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    p.file("in/scan.pdf", "un altro");
    std::thread::sleep(Duration::from_millis(1200));
    ferma.ferma();
    let out = filo.join().unwrap();
    assert_eq!(out.matches("da spostare").count(), 2, "{out}");
}
