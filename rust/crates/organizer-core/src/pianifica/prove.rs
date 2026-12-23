// Collaudi della pianificazione (tests/test_automatico.py::TestPianifica, test_mac.py::TestLaunchd,
// test_nuove_010.py, test_revisione_d.py). Il sistema vero non si tocca mai: registrazione finta.

use std::sync::Mutex;

use super::*;
use crate::prova::Prova;

/// Registrazione finta: ricorda i giri di crea/togli.
fn finto(p: &Prova) -> Arc<Mutex<Vec<String>>> {
    let visti = Arc::new(Mutex::new(Vec::new()));
    let v = visti.clone();
    p.innesta(
        "pianifica.crea",
        Arc::new(move |j: &Job| {
            v.lock().unwrap().push(format!("crea {}", j.id));
            Ok(())
        }) as CreaFinto,
    );
    let v = visti.clone();
    p.innesta("pianifica.togli", Arc::new(move |id: &str| v.lock().unwrap().push(format!("togli {id}"))) as TogliFinto);
    visti
}

fn job(id: &str, ora: &str) -> Job {
    Job { id: id.into(), nome: "x".into(), ora: ora.into(), comando: vec!["spazio".into(), "x".into()], azione: None, spenta: false }
}

fn v(pezzi: &[&str]) -> Vec<String> {
    pezzi.iter().map(|s| s.to_string()).collect()
}

#[test]
fn test_solo_comandi_di_lettura() {
    for cmd in [
        v(&["pulizia", "tieni", "x"]),
        v(&["sposta", "az", "a", "b"]),
        v(&["duplicati", "contenuto", "x", "--applica"]),
        v(&["duplicati"]),
        v(&[]),
        v(&["osserva", "x", "y"]),
        v(&["integrita", "x", "--automatico"]),
        v(&["confronta", "a", "b", "--copia-in-b"]),
        v(&["spazio", "x", "--json"]),
        v(&["impronte", "crea", "x"]),
        v(&["archivi", "estrai", "x", "--applica"]),
        v(&["confronta", "a", "b", "--specchio", "--applica"]),
    ] {
        assert!(matches!(controlla_comando(&cmd), Err(Errore::Valore(_))), "{cmd:?}");
    }
    for cmd in [
        v(&["duplicati", "foto", "x"]),
        v(&["integrita", "x", "--a-fondo"]),
        v(&["spazio", "x"]),
        v(&["analisi", "x"]),
        v(&["confronta", "a", "b"]),
        v(&["impronte", "verifica", "x"]),
        v(&["archivi", "estrai", "x"]),
        v(&["immagini", "x", "--dati", "gps"]),
        v(&["nomi", "x"]),
        v(&["confronta", "a", "b", "--specchio"]),
    ] {
        assert!(controlla_comando(&cmd).is_ok(), "{cmd:?}");
    }
}

#[test]
fn test_abbreviazioni_e_csv_non_aggirano_il_divieto() {
    for cmd in [
        v(&["integrita", "x", "--appl"]),
        v(&["duplicati", "contenuto", "x", "--applic"]),
        v(&["confronta", "a", "b", "--copia-in-"]),
        v(&["analisi", "x", "--csv", "f.csv"]),
        v(&["analisi", "x", "--cs=f.csv"]),
        v(&["spazio", "x", "--applica=1"]),
    ] {
        assert!(controlla_comando(&cmd).is_err(), "{cmd:?}");
    }
}

#[test]
fn spegnere_toglie_dal_sistema_e_riaccendere_rimette() {
    let p = Prova::nuova();
    let visti = finto(&p);
    let d = p.d.display().to_string();
    let j = aggiungi("Spazio", "04:00", &["spazio", &d]).unwrap();
    assert!(accendi(&j.id, false).unwrap());
    assert!(carica()[0].spenta);
    assert!(accendi(&j.id, false).unwrap()); // gia' spenta: niente di nuovo al sistema
    assert!(accendi(&j.id, true).unwrap());
    assert!(!carica()[0].spenta);
    let attesi = [format!("crea {}", j.id), format!("togli {}", j.id), format!("crea {}", j.id)];
    assert_eq!(*visti.lock().unwrap(), attesi);
    assert!(!accendi("ab12cd34", true).unwrap()); // non c'e'
    assert!(accendi("../x", true).is_err());
    // il JSON di chi non l'ha mai spenta resta quello di prima (niente campo «spenta»)
    assert!(!serde_json::to_string(&carica()[0]).unwrap().contains("spenta"));
}

#[test]
fn test_aggiungi_giro_ultimo_togli() {
    let p = Prova::nuova();
    let visti = finto(&p);
    p.file("a.txt", "stesso");
    p.file("b.txt", "stesso");
    let d = p.d.display().to_string();
    let j = aggiungi("Doppioni", "03:30", &["duplicati", "contenuto", &d]).unwrap();
    assert_eq!(*visti.lock().unwrap(), [format!("crea {}", j.id)]);
    assert_eq!(carica().len(), 1);
    assert!(ultimo(&j.id).is_none());
    let r = giro(&j.id, &esegui_cli).unwrap();
    assert_eq!(r["risultato"]["gruppi_n"], 1);
    assert!(p.d.join("a.txt").exists() && p.d.join("b.txt").exists()); // solo anteprima
    assert!(riassunto(ultimo(&j.id).as_ref()).contains("1 gruppi"));
    assert!(togli(&j.id).unwrap());
    assert_eq!(visti.lock().unwrap().last().unwrap(), &format!("togli {}", j.id));
    assert!(carica().is_empty());
    assert!(ultimo(&j.id).is_none());
    assert!(!togli(&j.id).unwrap());
}

#[test]
fn test_ora_sbagliata_e_sistema_che_fallisce() {
    let p = Prova::nuova();
    finto(&p);
    let d = p.d.display().to_string();
    for ora in ["25:00", "3:30", "03:60", "", "ab:cd"] {
        assert!(matches!(aggiungi("x", ora, &["spazio", &d]), Err(Errore::Valore(_))), "{ora}");
    }
    p.innesta("pianifica.crea", Arc::new(|_: &Job| Err(Errore::Io(io::Error::other("niente systemd")))) as CreaFinto);
    assert!(matches!(aggiungi("x", "03:00", &["spazio", &d]), Err(Errore::Io(_))));
    assert!(carica().is_empty()); // niente a meta'
}

#[test]
fn test_file_manomesso_non_agisce() {
    let p = Prova::nuova();
    finto(&p);
    let d = p.d.display().to_string();
    let j = aggiungi("x", "03:00", &["spazio", &d]).unwrap();
    let mut jobs = carica();
    jobs[0].comando = v(&["pulizia", "tieni", &d, "--ext", "pdf", "--applica"]);
    fs::write(file(), serde_json::to_string(&jobs).unwrap()).unwrap();
    assert!(matches!(giro(&j.id, &esegui_cli), Err(Errore::Valore(_))));
}

#[test]
fn test_identificativo_non_valido() {
    let _p = Prova::nuova();
    assert!(matches!(togli("../../x"), Err(Errore::Valore(_))));
    assert!(matches!(giro("zz", &esegui_cli), Err(Errore::Valore(_))));
    assert!(ultimo("../x").is_none());
}

// tests/test_revisione_d.py::test_pianificazione_senza_campi_non_entra
#[test]
fn test_pianificazione_senza_campi_non_entra() {
    let _p = Prova::nuova();
    let f = file();
    fs::create_dir_all(f.parent().unwrap()).unwrap();
    let buona = json!({"id": "abcdef12", "nome": "giro", "ora": "07:30", "comando": ["integrita", "C:/x"]});
    let mut rotte = vec![json!({"id": "abcdef13"})];
    for (id, campo, valore) in [
        ("abcdef14", "ora", json!("25:00")),
        ("abcdef15", "comando", json!("integrita")),
        ("abcdef16", "nome", json!(5)),
        ("abcdef17", "comando", json!([])),
    ] {
        let mut r = buona.clone();
        r["id"] = json!(id);
        r[campo] = valore;
        rotte.push(r);
    }
    rotte.push(json!("testo"));
    let mut tutte = vec![buona.clone()];
    tutte.extend(rotte);
    fs::write(&f, serde_json::to_string(&tutte).unwrap()).unwrap();
    let attesa: Job = serde_json::from_value(buona).unwrap();
    assert_eq!(carica(), [attesa]);
    assert!(matches!(giro("abcdef13", &esegui_cli), Err(Errore::Valore(_))));
    fs::write(&f, "[".repeat(200_000)).unwrap();
    assert!(carica().is_empty());
}

#[test]
fn test_comandi_di_sistema() {
    let j = job("abcd1234", "03:30");
    let c = comando_schtasks(&j, &v(&[r"C:\\Program Files\\Organizer.exe"]));
    assert_eq!(c[..2], ["schtasks", "/Create"]);
    let st = c.iter().position(|x| x == "/ST").unwrap();
    assert_eq!(c[st + 1], "03:30");
    let tr = c.iter().position(|x| x == "/TR").unwrap();
    assert!(c[tr + 1].contains(r#""C:\\Program Files\\Organizer.exe" giro abcd1234"#), "{}", c[tr + 1]);
    let (servizio, timer) = testo_unita_systemd(&j, &v(&["/usr/bin/organizer"]));
    assert!(servizio.contains(r#"ExecStart="/usr/bin/organizer" giro abcd1234"#));
    assert!(timer.contains("OnCalendar=*-*-* 03:30:00"));
    // apostrofo, virgolette, % e $ nel percorso: l'unita' resta valida
    let (servizio, _) = testo_unita_systemd(&j, &v(&["/home/dell'orto/a\"b%c$d/organizer"]));
    assert!(servizio.contains(r#"ExecStart="/home/dell'orto/a\"b%%c$$d/organizer" giro abcd1234"#), "{servizio}");
}

// tests/test_mac.py::TestLaunchd
#[test]
fn test_plist_ogni_giorno_senza_shell() {
    let exe = v(&["/Applications/Organizer.app/Contents/MacOS/Organizer"]);
    let x = testo_plist_launchd(&job("ab12cd34", "07:05"), &exe);
    assert!(x.contains("<key>Label</key>\n\t<string>space.multiutility.organizer.ab12cd34</string>"));
    assert!(x.contains(
        "<array>\n\t\t<string>/Applications/Organizer.app/Contents/MacOS/Organizer</string>\n\t\t<string>giro</string>\n\t\t<string>ab12cd34</string>\n\t</array>"
    ));
    assert!(x.contains("<key>Hour</key>\n\t\t<integer>7</integer>\n\t\t<key>Minute</key>\n\t\t<integer>5</integer>"));
    let x = testo_plist_launchd(&job("00000000", "23:59"), &v(&["/Users/dell'orto/<a & b>/Organizer"]));
    assert!(x.contains("<string>/Users/dell'orto/&lt;a &amp; b&gt;/Organizer</string>"));
}

#[test]
fn test_crea_e_togli_nel_mac() {
    let p = Prova::nuova();
    p.sistema(Sistema::Mac);
    p.casa(&p.t);
    p.innesta("pianifica.avvio", v(&["/A/Organizer"]));
    p.innesta("pianifica.uid", 501u32);
    let chiamate = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let c = chiamate.clone();
    let codice = Arc::new(Mutex::new(0));
    let k = codice.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |cmd: &[String], _: &processo::Opzioni| {
            c.lock().unwrap().push(cmd.to_vec());
            let codice = *k.lock().unwrap();
            Ok(processo::Uscita { codice: Some(codice), out: String::new(), err: "Input/output error".into() })
        }) as processo::EseguiFinto,
    );
    let j = Job { id: "ab12cd34".into(), nome: "x".into(), ora: "06:00".into(), comando: v(&["analisi", "/x"]), azione: None, spenta: false };
    sistema_crea(&j).unwrap();
    let f = p.t.join("Library/LaunchAgents/space.multiutility.organizer.ab12cd34.plist");
    assert!(f.exists());
    assert_eq!(chiamate.lock().unwrap().last().unwrap()[..3], ["launchctl", "bootstrap", "gui/501"]);
    sistema_togli("ab12cd34").unwrap();
    assert!(!f.exists());
    assert_eq!(
        *chiamate.lock().unwrap().last().unwrap(),
        ["launchctl", "bootout", "gui/501/space.multiutility.organizer.ab12cd34"]
    );
    // launchctl che rifiuta: niente file lasciato
    *codice.lock().unwrap() = 5;
    assert!(matches!(sistema_crea(&j), Err(Errore::Io(_))));
    assert!(!f.exists());
}

// tests/test_automatico.py::test_schtasks_che_fallisce_e_un_errore_pulito
#[test]
fn test_schtasks_che_fallisce_e_un_errore_pulito() {
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    p.innesta("pianifica.avvio", v(&["x.exe"]));
    p.innesta(
        "processo.esegui",
        Arc::new(|_: &[String], _: &processo::Opzioni| {
            Ok(processo::Uscita { codice: Some(1), out: String::new(), err: "troppo lungo".into() })
        }) as processo::EseguiFinto,
    );
    let e = sistema_crea(&job("abcd1234", "03:00")).unwrap_err();
    assert!(matches!(e, Errore::Io(_)));
    assert!(e.to_string().contains("troppo lungo"));
}

/// Windows che non toglie l'attivita' (creata da amministratore): il lavoro non risulta ne' spento ne'
/// tolto, perche' continua a girare. Se invece non c'era gia' piu', va bene.
#[test]
fn attivita_che_windows_non_toglie_non_risulta_spenta() {
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    let c_e = Arc::new(Mutex::new(true));
    let c = c_e.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |cmd: &[String], _: &processo::Opzioni| {
            let riuscito = cmd[1] == "/Query" && *c.lock().unwrap();
            Ok(processo::Uscita { codice: Some(i32::from(!riuscito)), out: String::new(), err: "Accesso negato.".into() })
        }) as processo::EseguiFinto,
    );
    salva(&[job("abcd1234", "03:00")]).unwrap();
    assert!(accendi("abcd1234", false).is_err());
    assert!(!carica()[0].spenta);
    assert!(togli("abcd1234").is_err());
    assert_eq!(carica().len(), 1);
    *c_e.lock().unwrap() = false;
    assert!(accendi("abcd1234", false).unwrap() && carica()[0].spenta);
    assert!(togli("abcd1234").unwrap() && carica().is_empty());
}

#[test]
fn test_linux_senza_systemd() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    p.innesta("pianifica.avvio", v(&["/usr/bin/organizer"]));
    p.innesta("processo.trova", Arc::new(|_: &str| None) as processo::TrovaFinto);
    let e = sistema_crea(&job("abcd1234", "03:00")).unwrap_err();
    assert!(e.to_string().contains("organizer giro abcd1234"));
}

#[test]
fn test_linux_scrive_le_unita() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    p.casa(&p.t);
    p.ambiente("XDG_CONFIG_HOME", None);
    p.innesta("pianifica.avvio", v(&["/usr/bin/organizer"]));
    p.innesta(
        "processo.trova",
        Arc::new(|n: &str| Some(PathBuf::from(format!("/usr/bin/{n}")))) as processo::TrovaFinto,
    );
    let chiamate = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let c = chiamate.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |cmd: &[String], _: &processo::Opzioni| {
            c.lock().unwrap().push(cmd.to_vec());
            Ok(processo::Uscita { codice: Some(0), out: String::new(), err: String::new() })
        }) as processo::EseguiFinto,
    );
    sistema_crea(&job("abcd1234", "03:00")).unwrap();
    let d = p.t.join(".config/systemd/user");
    assert!(d.join("organizer-abcd1234.service").exists() && d.join("organizer-abcd1234.timer").exists());
    assert_eq!(chiamate.lock().unwrap().last().unwrap()[2..], ["enable", "--now", "organizer-abcd1234.timer"]);
    sistema_togli("abcd1234").unwrap();
    assert!(!d.join("organizer-abcd1234.service").exists());
}

#[test]
fn test_riassunto() {
    assert_eq!(riassunto(None), "mai eseguita");
    let d = json!({"quando": "2026-12-11 03:00:00", "codice": 1, "risultato": {"rotti": [1, 2]}});
    assert_eq!(riassunto(d.as_object()), "2026-12-11 03:00:00: 2 file rotti (codice 1)");
    let d = json!({"quando": "q", "codice": 0, "risultato": {"file": 3, "byte": 10}});
    assert_eq!(riassunto(d.as_object()), "q: 3 file, 10 byte");
}

// tests/test_automatico.py::TestPianifica::test_cli
#[test]
fn test_cli() {
    let p = Prova::nuova();
    finto(&p);
    p.file("a.bin", &"x".repeat(10));
    let esegui = |argv: &[&str]| {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let c = esegui_cli(&argv, &mut out, &mut err);
        (c, String::from_utf8_lossy(&out).into_owned())
    };
    let d = p.d.display().to_string();
    let (codice, out) = esegui(&["--json", "pianifica", "aggiungi", "--ora", "04:00", "--", "spazio", &d]);
    assert_eq!(codice, 0, "{out}");
    let id = serde_json::from_str::<Value>(&out).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(esegui(&["giro", &id]).0, 0);
    let (_, out) = esegui(&["--json", "pianifica", "elenco"]);
    let elenco: Value = serde_json::from_str(&out).unwrap();
    assert!(elenco["pianificazioni"][0]["ultimo"].as_str().unwrap().contains("1 file"), "{out}");
    assert_eq!(esegui(&["pianifica", "aggiungi", "--ora", "04:00", "--", "pulizia", "vuote", &d]).0, 2);
    assert_eq!(esegui(&["pianifica", "togli", &id]).0, 0);
    assert!(carica().is_empty());
}

/// Due doppioni in «in»: il giro con un'azione ne lascia uno solo.
fn con_azione(azione: impl FnOnce(&Prova) -> Azione) -> (Prova, Map<String, Value>) {
    let p = Prova::nuova();
    let _visti = finto(&p);
    p.file("in/a.txt", "stesso");
    p.file("in/b.txt", "stesso");
    let cmd = v(&["duplicati", "contenuto", &p.d.join("in").display().to_string()]);
    let azione = azione(&p);
    let j = aggiungi_con("x", "03:00", &cmd, Some(azione)).unwrap();
    assert_eq!(carica(), std::slice::from_ref(&j));
    let d = giro(&j.id, &esegui_cli).unwrap();
    (p, d)
}

fn rimasti(p: &Prova) -> usize {
    ["in/a.txt", "in/b.txt"].iter().filter(|n| p.d.join(n).exists()).count()
}

#[test]
fn test_giro_con_azione_cestino_elimina_sposta() {
    for azione in [Azione::Cestino, Azione::Elimina] {
        let (p, d) = con_azione(|_| azione);
        assert_eq!(d["risultato"]["fatti"], 1, "{d:?}");
        assert_eq!(d["codice"], 0);
        assert_eq!(rimasti(&p), 1);
    }
    let (p, d) = con_azione(|p| {
        p.file("fuori/segno.bin", "altro");
        Azione::Sposta { cartella: p.d.join("fuori").display().to_string() }
    });
    assert_eq!(d["risultato"]["fatti"], 1, "{d:?}");
    assert_eq!(rimasti(&p), 1);
    assert_eq!(fs::read_dir(p.d.join("fuori")).unwrap().count(), 2);
    assert_eq!(crate::sicuro::elenco_registri().len(), 1);
}

#[test]
fn test_azione_salta_i_riservati_e_tiene_il_diario() {
    let (p, d) = con_azione(|p| {
        p.file("in/.git/a.txt", "stesso");
        p.file("in/node_modules/a.txt", "stesso");
        p.file("in/Foto.photoslibrary/a.txt", "stesso");
        Azione::Elimina
    });
    assert_eq!(d["risultato"]["fatti"], 1, "{d:?}");
    assert_eq!(rimasti(&p), 1);
    for r in ["in/.git/a.txt", "in/node_modules/a.txt", "in/Foto.photoslibrary/a.txt"] {
        assert!(p.d.join(r).exists(), "{r}");
    }
    let diario = fs::read_to_string(crate::ambiente::cartella_dati().join("automatic_actions.log")).unwrap();
    assert_eq!(diario.lines().count(), 1, "{diario}");
}

#[test]
fn test_azione_rifiutata_in_rete() {
    assert!(di_rete(Path::new(r"\\?\UNC\localhost\Users")));
    assert!(di_rete(Path::new(r"\\server\dati")));
    assert!(!di_rete(Path::new(r"\\?\C:\Users")));
}

#[test]
fn test_azione_rifiutata_dove_non_si_puo() {
    let p = Prova::nuova();
    p.file("in/sotto/a.txt", "x");
    let dentro = p.d.join("in");
    let cartella = dentro.display().to_string();
    let buono = v(&["duplicati", "contenuto", &cartella]);
    let casa = crate::ambiente::casa().display().to_string();
    let radice = dentro.ancestors().last().unwrap().display().to_string();
    for cmd in [
        v(&["duplicati", "foto", &cartella]),
        v(&["spazio", &cartella]),
        v(&["duplicati", "contenuto", &radice]),
        v(&["duplicati", "contenuto", &casa]),
        v(&["duplicati", "contenuto", "relativa"]),
        v(&["duplicati", "contenuto", &cartella, "--ext", "txt"]),
    ] {
        assert!(controlla_azione(&cmd, &Azione::Elimina).is_err(), "{cmd:?}");
    }
    for verso in [dentro.join("sotto"), p.d.clone(), p.d.join("non-esiste")] {
        let azione = Azione::Sposta { cartella: verso.display().to_string() };
        assert!(controlla_azione(&buono, &azione).is_err(), "{verso:?}");
    }
    assert!(controlla_azione(&buono, &Azione::Cestino).is_ok());
}
