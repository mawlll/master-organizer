// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)

use std::sync::Mutex;

use ring::signature::{Ed25519KeyPair, KeyPair};

use super::*;
use crate::prova::Prova;
use crate::rete::ScaricaFinto as ReteFinta;
use crate::versione::leggi_risposta;

const SITO_PROVA: &str = "http://127.0.0.1:8099/versione.json";

/// Una coppia di chiavi fissa per i collaudi (mai quella vera).
fn chiavi() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap()
}

fn firma(versione: &str, tipo: Tipo, dati: &[u8]) -> Vec<u8> {
    let sha = esadecimale(&Sha256::digest(dati));
    chiavi().sign(messaggio(versione, tipo, &sha).as_bytes()).as_ref().to_vec()
}

/// Sito finto su questo computer, con la chiave dei collaudi.
fn sito_finto(p: &Prova) {
    p.ambiente("ORGANIZER_VERSIONE_PROVA", Some(SITO_PROVA));
    p.ambiente("ORGANIZER_CHIAVE_PROVA", Some(&esadecimale(chiavi().public_key().as_ref())));
}

/// Il lancio finto: ricorda i comandi.
fn lanci(p: &Prova) -> Arc<Mutex<Vec<Vec<String>>>> {
    let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let v = visti.clone();
    let finto: LanciaFinto = Arc::new(move |c: &[String]| {
        v.lock().unwrap().push(c.to_vec());
        Ok(())
    });
    p.innesta("aggiorna.lancia", finto);
    visti
}

#[test]
fn tipi_nomi_e_testo_firmato() {
    for t in Tipo::TUTTI {
        assert_eq!(Tipo::da_chiave(t.chiave()), Some(t));
    }
    assert_eq!(Tipo::da_chiave("windows"), None);
    assert_eq!(Tipo::WindowsSetup.nome_file("1.2.3"), "Master-Organizer-1.2.3-setup.exe");
    assert_eq!(Tipo::Deb.nome_file("1.2.3"), "organizer_1.2.3_amd64.deb");
    assert_eq!(Tipo::Arch.nome_file("1.2.3"), "organizer-1.2.3-1-x86_64.pkg.tar.zst");
    assert_eq!(Tipo::Rpm.nome_file("1.2.3"), "organizer-1.2.3-1.x86_64.rpm");
    assert_eq!(Tipo::MacX86_64.nome_file("1.2.3"), "Master-Organizer-1.2.3-macos-x86_64.dmg");
    assert_eq!(
        messaggio("1.2.3", Tipo::AppImage, "ab"),
        "organizer-aggiornamento-1\n1.2.3\nlinux-appimage\nMaster-Organizer-1.2.3-x86_64.AppImage\nab\n"
    );
    assert_eq!(da_esadecimale("00ff10"), Some(vec![0, 255, 16]));
    for cattivo in ["0", "FF", "zz", "0x"] {
        assert_eq!(da_esadecimale(cattivo), None, "{cattivo}");
    }
    assert_eq!(esadecimale(&[0, 255, 16]), "00ff10");
}

/// La chiave vera e' scritta nel programma e non e' quella dei collaudi.
#[test]
fn chiave_vera_presente() {
    let _p = Prova::nuova();
    let vera = chiave_pubblica().expect("CHIAVE_PUBBLICA mancante");
    assert_eq!(vera.len(), 32);
    assert_ne!(vera, chiavi().public_key().as_ref());
}

/// `ORGANIZER_CHIAVE_PROVA` da sola non vale: solo con il sito finto su questo computer.
#[test]
fn chiave_di_prova_solo_col_sito_locale() {
    let p = Prova::nuova();
    let prova = esadecimale(chiavi().public_key().as_ref());
    p.ambiente("ORGANIZER_CHIAVE_PROVA", Some(&prova));
    assert_ne!(chiave_pubblica().map(|c| esadecimale(&c)), Some(prova.clone()));
    p.ambiente("ORGANIZER_VERSIONE_PROVA", Some("https://altro.example/versione.json"));
    assert_ne!(chiave_pubblica().map(|c| esadecimale(&c)), Some(prova.clone()));
    p.ambiente("ORGANIZER_VERSIONE_PROVA", Some(SITO_PROVA));
    assert_eq!(chiave_pubblica().map(|c| esadecimale(&c)), Some(prova));
    // sito finto ma chiave storta: nessuna chiave, quindi nessun aggiornamento
    p.ambiente("ORGANIZER_CHIAVE_PROVA", Some("abc"));
    assert_eq!(chiave_pubblica(), None);
    assert_eq!(indirizzo_file(Tipo::Deb, "2.0.0"), "http://127.0.0.1:8099/download/organizer_2.0.0_amd64.deb");
}

/// Le firme di versione.json: solo tipi noti e 64 byte in esadecimale.
#[test]
fn firme_lette_solo_se_in_forma() {
    let buona = "ab".repeat(64);
    let testo = format!(
        r#"{{"versione": "2.0.0", "firme": {{"windows-setup": "{buona}", "linux-deb": "AB{}", "altro": "{buona}", "mac-arm64": "abc", "linux-arch": 5}}}}"#,
        "ab".repeat(63)
    );
    let r = leggi_risposta(testo.as_bytes()).unwrap();
    assert_eq!(r.firme.keys().collect::<Vec<_>>(), ["windows-setup"]);
    assert_eq!(r.firme["windows-setup"], vec![0xab; 64]);
}

#[test]
fn tipo_di_installazione() {
    let p = Prova::nuova();
    // Windows: con il disinstallatore accanto = installatore, senno' file unico
    p.sistema(Sistema::Windows);
    let exe = p.file("Organizer/Organizer.exe", "x");
    p.innesta("aggiorna.eseguibile", exe.clone());
    assert_eq!(tipo_installazione(), Some(Tipo::WindowsPortatile));
    p.file("Organizer/unins000.exe", "x");
    assert_eq!(tipo_installazione(), Some(Tipo::WindowsSetup));
    // Mac: solo dentro una .app
    p.sistema(Sistema::Mac);
    p.innesta("versione.macchina", "arm64".to_string());
    assert_eq!(tipo_installazione(), None);
    let app = p.d.join("Master Organizer.app");
    p.innesta("aggiorna.eseguibile", app.join("Contents/MacOS/organizer"));
    assert_eq!(tipo_installazione(), Some(Tipo::MacArm64));
    p.innesta("versione.macchina", "x86_64".to_string());
    assert_eq!(tipo_installazione(), Some(Tipo::MacX86_64));
    // Linux
    p.sistema(Sistema::Linux);
    p.innesta("aggiorna.radice", p.t.join("radice"));
    p.innesta("aggiorna.eseguibile", p.d.join("bin/organizer"));
    assert_eq!(tipo_installazione(), Some(Tipo::LinuxBinario));
    // dentro Docker: niente aggiornamento da solo
    p.ambiente("ORGANIZER_DOCKER", Some("1"));
    assert_eq!(tipo_installazione(), None);
    p.ambiente("ORGANIZER_DOCKER", None);
    fs::create_dir_all(p.t.join("radice")).unwrap();
    fs::write(p.t.join("radice/.dockerenv"), "").unwrap();
    assert_eq!(tipo_installazione(), None);
    fs::remove_file(p.t.join("radice/.dockerenv")).unwrap();
    assert_eq!(tipo_installazione(), Some(Tipo::LinuxBinario));
    let immagine = p.file("Master-Organizer-1.0.0-x86_64.AppImage", "x");
    p.ambiente("APPIMAGE", Some(&immagine.to_string_lossy()));
    assert_eq!(tipo_installazione(), Some(Tipo::LinuxBinario)); // APPIMAGE ereditata senza APPDIR: non vale
    let exe_dentro = p.t.join("radice/tmp/.mount_x/usr/bin/organizer");
    p.innesta("aggiorna.eseguibile", exe_dentro);
    p.ambiente("APPDIR", Some(&p.t.join("radice/tmp/.mount_x").to_string_lossy()));
    assert_eq!(tipo_installazione(), Some(Tipo::AppImage));
    p.ambiente("APPDIR", Some(&p.t.join("radice/tmp/.mount_altro").to_string_lossy()));
    assert_eq!(tipo_installazione(), Some(Tipo::LinuxBinario));
    p.ambiente("APPDIR", None);
    p.innesta("aggiorna.eseguibile", p.d.join("bin/organizer"));
    p.ambiente("APPIMAGE", Some(&p.d.join("non-ce").to_string_lossy()));
    assert_eq!(tipo_installazione(), Some(Tipo::LinuxBinario));
    p.ambiente("APPIMAGE", None);
    p.innesta("aggiorna.eseguibile", PathBuf::from("/usr/bin/organizer"));
    assert_eq!(tipo_installazione(), None); // in /usr ma di nessun pacchetto noto
    fs::create_dir_all(p.t.join("radice/var/lib/pacman/local/organizer-tools-1.0-1")).unwrap();
    assert_eq!(tipo_installazione(), None); // un altro pacchetto che comincia uguale
    fs::create_dir_all(p.t.join("radice/var/lib/pacman/local/organizer-0.14.0-1")).unwrap();
    assert_eq!(tipo_installazione(), Some(Tipo::Arch));
    // rpm: registro del gestore e la cartella dei documenti che il pacchetto installa
    fs::remove_dir_all(p.t.join("radice/var/lib/pacman")).unwrap();
    assert_eq!(tipo_installazione(), None);
    fs::create_dir_all(p.t.join("radice/var/lib/rpm")).unwrap();
    assert_eq!(tipo_installazione(), None); // rpm c'e' ma non il nostro pacchetto
    // basta il file .desktop del pacchetto: la documentazione puo' mancare (tsflags=nodocs)
    fs::create_dir_all(p.t.join("radice/usr/share/applications")).unwrap();
    fs::write(p.t.join("radice/usr/share/applications/organizer.desktop"), "").unwrap();
    assert_eq!(tipo_installazione(), Some(Tipo::Rpm));
    // una copia messa a mano fuori da /usr/bin non e' il pacchetto
    p.innesta("aggiorna.eseguibile", PathBuf::from("/usr/local/bin/organizer"));
    assert_eq!(tipo_installazione(), None);
    p.innesta("aggiorna.eseguibile", PathBuf::from("/usr/bin/organizer"));
    fs::create_dir_all(p.t.join("radice/var/lib/pacman/local/organizer-0.14.0-1")).unwrap();
    assert_eq!(tipo_installazione(), Some(Tipo::Arch)); // l'ordine: arch prima di rpm
    fs::create_dir_all(p.t.join("radice/var/lib/dpkg/info")).unwrap();
    fs::write(p.t.join("radice/var/lib/dpkg/info/organizer.list"), "/usr/bin/organizer\n").unwrap();
    assert_eq!(tipo_installazione(), Some(Tipo::Deb));
    // previsto solo se il sito ha la firma per questo tipo
    let mut r = Risposta { versione: "2.0.0".into(), ..Default::default() };
    assert_eq!(previsto(&r), None);
    r.firme.insert("linux-deb".into(), vec![0; 64]);
    assert_eq!(previsto(&r), Some(Tipo::Deb));
}

#[test]
fn scarica_controlla_la_firma() {
    let p = Prova::nuova();
    sito_finto(&p);
    let dati = b"programma nuovo".to_vec();
    let mut r = Risposta { versione: "9.0.0".into(), ..Default::default() };
    r.firme.insert("windows-portatile".into(), firma("9.0.0", Tipo::WindowsPortatile, &dati));
    let vista: Arc<Mutex<Option<Richiesta>>> = Arc::default();
    let corpo = Arc::new(Mutex::new(dati.clone()));
    let (v, c) = (vista.clone(), corpo.clone());
    let finta: ReteFinta = Arc::new(move |q: &Richiesta| {
        *v.lock().unwrap() = Some(q.clone());
        Ok(c.lock().unwrap().clone())
    });
    p.innesta("rete.scarica", finta);
    let mut passi = 0;
    let (file, sha) = scarica(&r, Tipo::WindowsPortatile, &mut |_, _| {
        passi += 1;
        true
    })
    .unwrap();
    assert!(passi > 0);
    assert_eq!(file, cartella().join("Master-Organizer-9.0.0-portable.exe"));
    assert_eq!(fs::read(&file).unwrap(), dati);
    assert_eq!(sha.len(), 64);
    let q = vista.lock().unwrap().clone().unwrap();
    assert_eq!(q.url, "http://127.0.0.1:8099/download/Master-Organizer-9.0.0-portable.exe");
    assert_eq!(q.tetto, TETTO_FILE);
    assert!(matches!(q.rimandi, Rimandi::Nessuno));
    // un byte cambiato: firma che non torna, e nessun file resta
    corpo.lock().unwrap()[0] ^= 1;
    assert_eq!(scarica(&r, Tipo::WindowsPortatile, &mut |_, _| true), Err(Problema::Firma));
    assert_eq!(fs::read_dir(cartella()).unwrap().count(), 0);
    // la firma di un altro tipo non vale per questo file
    *corpo.lock().unwrap() = dati.clone();
    r.firme.insert("windows-setup".into(), firma("9.0.0", Tipo::WindowsPortatile, &dati));
    assert_eq!(scarica(&r, Tipo::WindowsSetup, &mut |_, _| true), Err(Problema::Firma));
    // ne' quella di un'altra versione
    r.firme.insert("windows-portatile".into(), firma("8.0.0", Tipo::WindowsPortatile, &dati));
    assert_eq!(scarica(&r, Tipo::WindowsPortatile, &mut |_, _| true), Err(Problema::Firma));
    // tipo senza firma sul sito
    assert_eq!(scarica(&r, Tipo::Deb, &mut |_, _| true), Err(Problema::NonPrevisto));
    // fermato a meta'
    r.firme.insert("windows-portatile".into(), firma("9.0.0", Tipo::WindowsPortatile, &dati));
    assert_eq!(scarica(&r, Tipo::WindowsPortatile, &mut |_, _| false), Err(Problema::Fermato));
    assert_eq!(fs::read_dir(cartella()).unwrap().count(), 0);
    // senza sito finto la chiave e' quella vera: la firma dei collaudi non vale
    p.ambiente("ORGANIZER_VERSIONE_PROVA", None);
    assert_eq!(scarica(&r, Tipo::WindowsPortatile, &mut |_, _| true), Err(Problema::Firma));
}

#[test]
fn sostituisce_il_programma() {
    let p = Prova::nuova();
    let exe = p.file("prog/Organizer.exe", "vecchio");
    let nuovo = p.file("scaricato.exe", "nuovo");
    sostituisci(&nuovo, &exe).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "nuovo");
    assert_eq!(p.nomi(Some(&p.d.join("prog"))), ["Organizer.exe"]);
    // cartella che non c'e': errore, niente toccato
    assert!(matches!(sostituisci(&nuovo, &p.d.join("manca/Organizer.exe")), Err(Problema::File(_))));
    assert_eq!(fs::read_to_string(&exe).unwrap(), "nuovo");
}

const SHA: &str = "0123456789abcdef";

/// Il comando che ci si aspetta per i pacchetti: un solo `pkexec sh -c` che copia, controlla
/// l'impronta e installa.
fn pkexec_con(file: &str, gestore: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = ["pkexec", "sh", "-c", SCRIPT_ROOT, "sh", file, SHA].iter().map(|x| x.to_string()).collect();
    v.extend(gestore.iter().map(|x| x.to_string()));
    v
}

#[test]
fn installa_per_tipo() {
    let p = Prova::nuova();
    let visti = lanci(&p);
    let exe = p.file("prog/Organizer.exe", "vecchio");
    p.innesta("aggiorna.eseguibile", exe.clone());
    let file = p.file("scaricato", "nuovo");
    // file unico: sostituito e riaperto
    installa(Tipo::WindowsPortatile, &file, SHA).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "nuovo");
    assert_eq!(visti.lock().unwrap().pop().unwrap(), [exe.to_string_lossy()]);
    // installatore: silenzioso, riapre lui il programma
    installa(Tipo::WindowsSetup, &file, SHA).unwrap();
    let f = file.to_string_lossy().into_owned();
    assert_eq!(visti.lock().unwrap().pop().unwrap(), [f.as_str(), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RIAVVIA=1"]);
    // AppImage: si sostituisce il file dell'AppImage, non il programma montato
    let immagine = p.file("Organizer.AppImage", "vecchia");
    p.ambiente("APPIMAGE", Some(&immagine.to_string_lossy()));
    p.innesta("aggiorna.eseguibile", p.d.join("mnt/usr/bin/organizer"));
    p.ambiente("APPDIR", Some(&p.d.join("mnt").to_string_lossy()));
    installa(Tipo::AppImage, &file, SHA).unwrap();
    p.ambiente("APPDIR", None);
    p.innesta("aggiorna.eseguibile", exe.clone());
    assert_eq!(fs::read_to_string(&immagine).unwrap(), "nuovo");
    assert_eq!(visti.lock().unwrap().pop().unwrap(), [immagine.to_string_lossy()]);
    // pacchetti: pkexec col gestore del sistema, poi riaperto
    let comandi: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let codice = Arc::new(Mutex::new(0));
    let (c, k) = (comandi.clone(), codice.clone());
    let esegui_finto: processo::EseguiFinto = Arc::new(move |cmd: &[String], _o: &Opzioni| {
        c.lock().unwrap().push(cmd.to_vec());
        Ok(processo::Uscita { codice: Some(*k.lock().unwrap()), out: String::new(), err: "rifiutato\n".into() })
    });
    p.innesta("processo.esegui", esegui_finto);
    let trova: processo::TrovaFinto = Arc::new(|n: &str| (n == "pkexec").then(|| PathBuf::from("/usr/bin/pkexec")));
    p.innesta("processo.trova", trova);
    installa(Tipo::Deb, &file, SHA).unwrap();
    assert_eq!(comandi.lock().unwrap().pop().unwrap(), pkexec_con(&f, &["apt-get", "install", "-y"]));
    assert_eq!(visti.lock().unwrap().pop().unwrap(), [exe.to_string_lossy()]);
    installa(Tipo::Arch, &file, SHA).unwrap();
    assert_eq!(comandi.lock().unwrap().pop().unwrap(), pkexec_con(&f, &["pacman", "-U", "--noconfirm"]));
    installa(Tipo::Rpm, &file, SHA).unwrap();
    assert_eq!(comandi.lock().unwrap().pop().unwrap(), pkexec_con(&f, &["dnf", "install", "-y"]));
    // openSUSE non ha dnf: zypper (la firma del pacchetto l'abbiamo gia' controllata noi)
    let suse: processo::TrovaFinto = Arc::new(|n: &str| matches!(n, "pkexec" | "zypper").then(|| PathBuf::from("/usr/bin").join(n)));
    p.innesta("processo.trova", suse);
    installa(Tipo::Rpm, &file, SHA).unwrap();
    assert_eq!(
        comandi.lock().unwrap().pop().unwrap(),
        pkexec_con(&f, &["zypper", "--non-interactive", "install", "--allow-unsigned-rpm"])
    );
    // password non data: fermato, niente riaperto
    *codice.lock().unwrap() = 126;
    let prima = visti.lock().unwrap().len();
    assert_eq!(installa(Tipo::Deb, &file, SHA), Err(Problema::Fermato));
    *codice.lock().unwrap() = 100;
    assert_eq!(installa(Tipo::Deb, &file, SHA), Err(Problema::Installazione("rifiutato".into())));
    assert_eq!(visti.lock().unwrap().len(), prima);
    // senza pkexec: niente da fare
    let nessuno: processo::TrovaFinto = Arc::new(|_n: &str| None);
    p.innesta("processo.trova", nessuno);
    assert_eq!(installa(Tipo::Arch, &file, SHA), Err(Problema::Installazione("pkexec".into())));
}

#[test]
fn installa_sul_mac() {
    let p = Prova::nuova();
    let visti = lanci(&p);
    let app = p.d.join("Applications/Master Organizer.app");
    let exe = p.file("Applications/Master Organizer.app/Contents/MacOS/organizer", "vecchio");
    p.innesta("aggiorna.eseguibile", exe.clone());
    // il .dmg «montato»: la cartella che hdiutil riempirebbe
    fs::create_dir_all(cartella().join("montato/Master Organizer.app")).unwrap();
    let comandi: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let c = comandi.clone();
    let esegui_finto: processo::EseguiFinto = Arc::new(move |cmd: &[String], _o: &Opzioni| {
        c.lock().unwrap().push(cmd.to_vec());
        if cmd[0] == "ditto" {
            fs::create_dir_all(Path::new(&cmd[2]).join("Contents/MacOS"))?;
            fs::write(Path::new(&cmd[2]).join("Contents/MacOS/organizer"), "nuovo")?;
        }
        Ok(processo::Uscita { codice: Some(0), out: String::new(), err: String::new() })
    });
    p.innesta("processo.esegui", esegui_finto);
    let dmg = p.file("nuovo.dmg", "dmg");
    installa(Tipo::MacArm64, &dmg, SHA).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "nuovo");
    let nomi: Vec<String> =
        fs::read_dir(p.d.join("Applications")).unwrap().flatten().map(|v| v.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(nomi, ["Master Organizer.app"]); // niente .nuovo né .old rimasti
    let fatti: Vec<String> = comandi.lock().unwrap().iter().map(|c| format!("{} {}", c[0], c[1])).collect();
    let montato = cartella().join("montato");
    assert_eq!(fatti[0], "hdiutil attach");
    assert_eq!(fatti[2], "hdiutil detach");
    assert_eq!(comandi.lock().unwrap()[1], [
        "ditto".to_string(),
        montato.join("Master Organizer.app").to_string_lossy().into_owned(),
        app.with_file_name("Master Organizer.app.nuovo").to_string_lossy().into_owned()
    ]);
    assert_eq!(visti.lock().unwrap().pop().unwrap(), ["open".to_string(), "-n".into(), app.to_string_lossy().into_owned()]);
}

#[test]
fn pulisci_toglie_gli_avanzi() {
    let p = Prova::nuova();
    let exe = p.file("prog/Organizer.exe", "x");
    p.file("prog/Organizer.exe.old", "x");
    p.innesta("aggiorna.eseguibile", exe);
    fs::create_dir_all(cartella()).unwrap();
    fs::write(cartella().join("vecchio.exe"), "x").unwrap();
    pulisci();
    assert_eq!(p.nomi(Some(&p.d.join("prog"))), ["Organizer.exe"]);
    assert!(!cartella().exists());
}
