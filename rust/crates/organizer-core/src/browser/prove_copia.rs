// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della copia cifrata dei segnalibri: profilo finto con accanto i file che non devono
//! mai entrare nella copia (cookie, password, Local State, cronologia), ognuno con una
//! stringa-sentinella da cercare nella copia decifrata.

use super::*;
use crate::browser::Radice;
use crate::prova::Prova;

const PASSWORD: &str = "una password lunga";

/// Le sentinelle: se una compare nella copia, e' entrato qualcosa che non doveva.
const SENTINELLE: &[(&str, &str)] = &[
    ("Cookies", "SENTINELLA_COOKIE"),
    ("Network/Cookies", "SENTINELLA_COOKIE_RETE"),
    ("Login Data", "SENTINELLA_PASSWORD"),
    ("Web Data", "SENTINELLA_WEBDATA"),
    ("History", "SENTINELLA_CRONOLOGIA"),
    ("Sessions/Session_1", "SENTINELLA_SESSIONE"),
    ("Local Storage/leveldb/000003.log", "SENTINELLA_LOCALSTORAGE"),
];

/// Un Chrome finto con un profilo `Default`; restituisce la cartella dei profili.
fn profilo_finto(p: &Prova) -> PathBuf {
    let ud = p.d.join("chrome/User Data");
    p.file(
        "chrome/User Data/Local State",
        r#"{"os_crypt":{"encrypted_key":"SENTINELLA_LOCALSTATE"},"profile":{"info_cache":{"Default":{"name":"Lavoro"}}}}"#,
    );
    p.file(
        "chrome/User Data/Default/Preferences",
        r#"{"homepage":"https://casa.example/","homepage_is_newtabpage":false,"browser":{"show_home_button":true},
            "session":{"restore_on_startup":4,"startup_urls":["https://uno.example/","https://due.example/"]},
            "default_search_provider_data":{"template_url_data":{"short_name":"DuckDuckGo","keyword":"d","url":"https://duckduckgo.com/?q={searchTerms}","sync_guid":"SENTINELLA_GUID"}},
            "intl":{"accept_languages":"it-IT,it,en"},
            "protection":{"macs":{"homepage":"SENTINELLA_MAC"}},
            "account_info":[{"email":"SENTINELLA_EMAIL","gaia":"SENTINELLA_GAIA"}],
            "google":{"services":{"signin":"SENTINELLA_ACCOUNT"}},
            "download":{"default_directory":"SENTINELLA_CARTELLA"},
            "sync":{"cache_guid":"SENTINELLA_SYNC"}}"#,
    );
    p.file(
        "chrome/User Data/Default/Bookmarks",
        r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Barra","children":[
            {"type":"url","name":"Uno & <due>","url":"https://a.example/?x=1"},
            {"type":"folder","name":"Cartella","children":[{"type":"url","name":"Tre","url":"https://b.example/"}]}
        ]}},"sync_metadata":"SENTINELLA_SYNC_SEGNALIBRI"}"#,
    );
    p.file("chrome/User Data/Default/Extensions/abc/1.2_0/manifest.json", r#"{"name":"Blocca tutto","version":"1.2"}"#);
    for (rel, s) in SENTINELLE {
        p.file(&format!("chrome/User Data/Default/{rel}"), s);
    }
    p.file("firefox/profiles.ini", "[Profile0]\nName=Personale\nIsRelative=1\nPath=Profiles/abc.default\n");
    p.file("firefox/Profiles/abc.default/prefs.js", "");
    p.innesta(
        "browser.radici",
        vec![
            Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() },
            Radice { browser: "Firefox".into(), tipo: "firefox".into(), chiave: "firefox".into(), dati: p.d.join("firefox"), ..Radice::default() },
        ],
    );
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    ud
}

/// La derivazione della chiave leggera, per collaudi veloci (il costo vero ha il suo collaudo).
fn costo_leggero(p: &Prova) {
    p.innesta("browser.costo", Costo { memoria_kib: 64, passi: 1, fili: 1 });
}

fn cartella(p: &Prova, nome: &str) -> PathBuf {
    let c = p.t.join(nome);
    fs::create_dir_all(&c).unwrap();
    c
}

fn vuota(c: &Path) -> bool {
    fs::read_dir(c).unwrap().next().is_none()
}

#[test]
fn andata_e_ritorno_col_costo_vero_e_niente_dati_sensibili() {
    let p = Prova::nuova();
    profilo_finto(&p);
    let dest = cartella(&p, "copie");
    let (f, n) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    assert_eq!(n, 2);
    assert!(crate::base::nome(&f).ends_with(".orgsegnalibri"), "{}", f.display());
    let grezzo = fs::read(&f).unwrap();
    // intestazione col costo vero (64 MiB, 3 passi, 1 filo) e niente in chiaro
    assert_eq!(&grezzo[..9], b"ORGSEGNA\x01");
    assert_eq!(&grezzo[9..21], [65536u32.to_le_bytes(), 3u32.to_le_bytes(), 1u32.to_le_bytes()].concat());
    let testo_grezzo = String::from_utf8_lossy(&grezzo);
    assert!(!testo_grezzo.contains("a.example") && !testo_grezzo.contains("Blocca"));
    // decifrata: c'e' quello che serve, non c'e' niente dei file sensibili
    let c = leggi_copia(&f, PASSWORD).unwrap();
    let chiaro = String::from_utf8(decifra(&grezzo, PASSWORD).unwrap().to_vec()).unwrap();
    assert!(!chiaro.contains("SENTINELLA"), "{chiaro}");
    assert_eq!((c.browser.as_str(), c.profilo.as_str()), ("Chrome", "Lavoro"));
    let chiavi: Vec<&str> = c.impostazioni.iter().map(|i| i.chiave.as_str()).collect();
    assert_eq!(
        chiavi,
        [
            "homepage",
            "homepage_is_newtabpage",
            "browser.show_home_button",
            "session.restore_on_startup",
            "session.startup_urls",
            "default_search_provider_data.template_url_data.short_name",
            "default_search_provider_data.template_url_data.keyword",
            "default_search_provider_data.template_url_data.url",
            "intl.accept_languages",
        ]
    );
    assert_eq!(c.estensioni, [Estensione { id: "abc".into(), nome: "Blocca tutto".into(), versione: "1.2".into() }]);
    // apertura: cartella nuova con l'HTML e il leggimi
    let fuori = cartella(&p, "aperte");
    let (nuova, n) = apri_copia(&f, &fuori, PASSWORD).unwrap();
    assert_eq!(n, 2);
    assert_eq!(nuova.parent().unwrap(), fuori);
    let mut nomi: Vec<String> = fs::read_dir(&nuova).unwrap().flatten().map(|x| crate::base::nome(&x.path())).collect();
    nomi.sort();
    assert_eq!(nomi, ["Segnalibri Chrome Lavoro.html", "leggimi.txt"]);
    let html = fs::read_to_string(nuova.join("Segnalibri Chrome Lavoro.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>"));
    assert!(html.contains(r#"<A HREF="https://a.example/?x=1">Uno &amp; &lt;due&gt;</A>"#) && html.contains("<H3>Cartella</H3>"));
    let leggimi = fs::read_to_string(nuova.join("leggimi.txt")).unwrap();
    for atteso in ["https://casa.example/", "DuckDuckGo", "https://due.example/", "it-IT,it,en", "Blocca tutto", "abc", "Segnalibri Chrome Lavoro.html"] {
        assert!(leggimi.contains(atteso), "manca {atteso}: {leggimi}");
    }
    assert!(!leggimi.contains("SENTINELLA") && !leggimi.contains(PASSWORD));
    // la password non c'e' da nessuna parte
    for x in [&f, &nuova.join("leggimi.txt")] {
        assert!(!String::from_utf8_lossy(&fs::read(x).unwrap()).contains(PASSWORD));
    }
}

#[test]
fn password_sbagliata_o_corta_niente_scritto() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    // corta: rifiutata prima di fare qualunque cosa
    assert!(matches!(copia_cifrata("chrome/Default", &dest, "corta"), Err(Errore::Valore(_))));
    assert!(vuota(&dest));
    assert!(password_buona("abcdefghij", "abcdefghij").is_ok());
    assert!(password_buona("abcdefghi", "abcdefghi").is_err() && password_buona("abcdefghij", "abcdefghiJ").is_err());
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let fuori = cartella(&p, "aperte");
    let e = apri_copia(&f, &fuori, "una password lunghissima").unwrap_err();
    assert!(e.to_string().contains(&t("Password sbagliata, oppure il file è stato cambiato o è rovinato.")), "{e}");
    assert!(vuota(&fuori));
}

#[test]
fn un_byte_cambiato_ovunque_e_il_file_e_rifiutato() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let buono = fs::read(&f).unwrap();
    let fuori = cartella(&p, "aperte");
    let ultimo = buono.len() - 1;
    // magico, versione, costo, sale, nonce, testo cifrato, sigillo
    for i in [0, 8, 10, 22, 40, 70, ultimo / 2, ultimo] {
        let mut x = buono.clone();
        x[i] ^= 0x01;
        let rotto = p.file_byte(&format!("rotto_{i}.orgsegnalibri"), &x);
        assert!(apri_copia(&rotto, &fuori, PASSWORD).is_err(), "byte {i} cambiato ma accettato");
    }
    // tagliato a meta' o vuoto
    for (n, d) in [("meta", &buono[..buono.len() / 2]), ("corto", &buono[..30]), ("vuoto", &buono[..0])] {
        let rotto = p.file_byte(&format!("{n}.orgsegnalibri"), d);
        assert!(apri_copia(&rotto, &fuori, PASSWORD).is_err(), "{n}");
    }
    assert!(vuota(&fuori));
    // il buono si apre ancora
    assert!(apri_copia(&f, &fuori, PASSWORD).is_ok());
}

#[test]
fn intestazione_sconosciuta_rifiutata() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let mut x = fs::read(&f).unwrap();
    x[8] = 2;
    let futuro = p.file_byte("futuro.orgsegnalibri", &x);
    let e = leggi_copia(&futuro, PASSWORD).unwrap_err().to_string();
    assert!(e.contains(&t("Questa copia cifrata è di un tipo che questa versione di Master Organizer non conosce: aggiornalo e riprova.")), "{e}");
    let altro = p.file("altro.orgsegnalibri", "PK\u{3}\u{4} non sono una copia");
    let e = leggi_copia(&altro, PASSWORD).unwrap_err().to_string();
    assert!(e.contains(&t("Questo file non è una copia cifrata dei segnalibri di Master Organizer.")), "{e}");
    // un costo enorme scritto nel file: rifiutato prima di riempire la memoria
    let mut x = fs::read(&f).unwrap();
    x[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    let enorme = p.file_byte("enorme.orgsegnalibri", &x);
    assert!(leggi_copia(&enorme, PASSWORD).is_err());
    // appena oltre i tetti (256 MiB, 8 passi, 4 fili): rifiutato come rovinato, senza provarci
    for (da, valore) in [(9, 256 * 1024 + 1), (13, 9), (17, 5)] {
        let mut x = fs::read(&f).unwrap();
        x[da..da + 4].copy_from_slice(&u32::to_le_bytes(valore));
        let oltre = p.file_byte(&format!("oltre_{da}.orgsegnalibri"), &x);
        let e = leggi_copia(&oltre, PASSWORD).unwrap_err().to_string();
        assert!(e.contains(&t("La copia cifrata è rovinata o non è completa.")), "{da}: {e}");
    }
}

#[test]
fn password_scritte_in_forme_unicode_diverse_aprono_la_stessa_copia() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    // «è» come «e» + accento (NFD) alla creazione, come un carattere solo (NFC) all'apertura
    let (f, _) = copia_cifrata("chrome/Default", &dest, "perche\u{300} si apre").unwrap();
    assert!(leggi_copia(&f, "perch\u{e8} si apre").is_ok());
    assert!(leggi_copia(&f, "perche\u{300} si apre").is_ok());
    assert!(leggi_copia(&f, "perche si apre").is_err());
}

#[test]
fn copia_e_apertura_fermate_prima_di_scrivere() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    let fermo = Ferma::nuovo();
    fermo.ferma();
    assert!(matches!(copia_cifrata_con("chrome/Default", &dest, PASSWORD, &fermo), Err(Errore::Annullato)));
    assert!(vuota(&dest));
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let fuori = cartella(&p, "aperte");
    assert!(matches!(apri_copia_con(&f, &fuori, PASSWORD, &fermo), Err(Errore::Annullato)));
    assert!(vuota(&fuori));
}

#[test]
fn una_copia_che_e_un_collegamento_lo_dice() {
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let link = p.t.join("link.orgsegnalibri");
    #[cfg(windows)]
    let fatto = std::os::windows::fs::symlink_file(&f, &link).is_ok();
    #[cfg(unix)]
    let fatto = std::os::unix::fs::symlink(&f, &link).is_ok();
    if !fatto {
        return; // il sistema non lascia creare collegamenti
    }
    let e = leggi_copia(&link, PASSWORD).unwrap_err().to_string();
    assert!(e.contains(&t("Questo file è un collegamento: scegli il file vero della copia cifrata.")), "{e}");
    assert!(file_buono(&f).is_ok() && file_buono(&link).is_err());
}

#[cfg(unix)]
#[test]
fn su_unix_file_e_cartelle_in_chiaro_solo_per_chi_li_crea() {
    use std::os::unix::fs::PermissionsExt;
    let p = Prova::nuova();
    profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    let fuori = cartella(&p, "aperte");
    let (nuova, _) = apri_copia(&f, &fuori, PASSWORD).unwrap();
    assert_eq!(fs::metadata(&nuova).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(nuova.join("leggimi.txt")).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn mai_dentro_i_profili_e_mai_sopra_un_file() {
    let p = Prova::nuova();
    let ud = profilo_finto(&p);
    costo_leggero(&p);
    let dest = cartella(&p, "copie");
    for vietata in [ud.join("Default"), ud.clone()] {
        assert!(copia_cifrata("chrome/Default", &vietata, PASSWORD).is_err());
    }
    let (f, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    let primo = fs::read(&f).unwrap();
    let (g, _) = copia_cifrata("chrome/Default", &dest, PASSWORD).unwrap();
    assert_ne!(f, g);
    assert!(crate::base::nome(&g).ends_with(" (2).orgsegnalibri"), "{}", g.display());
    assert_eq!(fs::read(&f).unwrap(), primo);
    // aprire dentro il profilo: no, e niente scritto li'
    let prima: usize = fs::read_dir(ud.join("Default")).unwrap().count();
    assert!(apri_copia(&f, &ud.join("Default"), PASSWORD).is_err());
    assert_eq!(fs::read_dir(ud.join("Default")).unwrap().count(), prima);
    // due aperture: due cartelle nuove, la prima com'era
    let fuori = cartella(&p, "aperte");
    let (a, _) = apri_copia(&f, &fuori, PASSWORD).unwrap();
    fs::write(a.join("leggimi.txt"), "cambiato da me").unwrap();
    let (b, _) = apri_copia(&f, &fuori, PASSWORD).unwrap();
    assert_ne!(a, b);
    assert_eq!(fs::read_to_string(a.join("leggimi.txt")).unwrap(), "cambiato da me");
    // Firefox: i segnalibri non si leggono da qui
    assert!(matches!(copia_cifrata("firefox/Profiles/abc.default", &dest, PASSWORD), Err(Errore::Valore(_))));
    assert!(copia_cifrata("nessuno", &dest, PASSWORD).is_err());
}
