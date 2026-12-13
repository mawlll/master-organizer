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
