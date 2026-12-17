// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dei browser: profili finti (Chrome e Firefox) in una cartella di prova, con accanto i
//! file che non si toccano mai (cookie, password, cronologia, Local Storage, segnalibri) e
//! cartelle dai nomi simili a quelle di cache.

use std::sync::Mutex;

use super::*;
use crate::prova::{Prova, giunzione, togli_giunzione};

/// I due browser finti: (radice di Chrome, radice di Firefox, cache a parte di Firefox).
fn browser_finti(p: &Prova) -> (PathBuf, PathBuf, PathBuf) {
    let ud = p.d.join("chrome/User Data");
    let ff = p.d.join("firefox");
    let ffc = p.d.join("firefox_cache");
    p.file("chrome/User Data/Local State", r#"{"os_crypt":{"encrypted_key":"segreto"},"profile":{"info_cache":{"Default":{"name":"Lavoro <b>\u202e"}}}}"#);
    for prof in ["Default", "Profile 1", "System Profile"] {
        p.file(&format!("chrome/User Data/{prof}/Preferences"), "{}");
        p.file(&format!("chrome/User Data/{prof}/Cache/Cache_Data/f_0001"), &"c".repeat(100));
    }
    // cache da togliere
    p.file("chrome/User Data/Default/Code Cache/js/a1", &"c".repeat(20));
    p.file("chrome/User Data/Default/Service Worker/CacheStorage/x/b1", &"c".repeat(30));
    p.file("chrome/User Data/Default/GPUCache/data_0", &"c".repeat(5));
    // da non toccare: dati veri e nomi simili
    for (rel, n) in [
        ("Cookies", 7),
        ("Network/Cookies", 11),
        ("Login Data", 13),
        ("History", 17),
        ("Local Storage/leveldb/000003.log", 19),
        ("Service Worker/Database/keep", 23),
        ("CacheX/keep", 29),
        ("Sessions/Session_1", 31),
    ] {
        p.file(&format!("chrome/User Data/Default/{rel}"), &"x".repeat(n));
    }
    p.file("chrome/User Data/Cache/fuori_dal_profilo.bin", "x");
    p.file("altro/Cache/non_del_browser.bin", "x");
    p.file(
        "chrome/User Data/Default/Bookmarks",
        r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Barra","children":[
            {"type":"url","name":"<script>alert(1)</script>","url":"https://a.example/?x=1&y=\"2\""},
            {"type":"folder","name":"A & B","children":[{"type":"url","name":"Due","url":"https://b.example/"}]}
        ]},"other":{"type":"folder","name":"Altri","children":[]}}}"#,
    );
    // Firefox: profilo dal suo profiles.ini, cache sia dentro sia nella cartella a parte
    p.file("firefox/profiles.ini", "[General]\nStartWithLastProfile=1\n\n[Profile0]\nName=Personale\nIsRelative=1\nPath=Profiles/abc.default\n\n[Profile1]\nName=Fuga\nIsRelative=1\nPath=../../fuori\n");
    p.file("firefox/Profiles/abc.default/prefs.js", "");
    p.file("firefox/Profiles/abc.default/cache2/entries/e1", &"f".repeat(40));
    p.file("firefox/Profiles/abc.default/startupCache/s1", &"f".repeat(8));
    p.file("firefox_cache/Profiles/abc.default/cache2/entries/e2", &"f".repeat(60));
    for (rel, n) in [("cookies.sqlite", 3), ("places.sqlite", 9), ("logins.json", 4), ("key4.db", 6)] {
        p.file(&format!("firefox/Profiles/abc.default/{rel}"), &"x".repeat(n));
    }
    p.innesta(
        "browser.radici",
        vec![
            Radice { browser: "Chrome".into(), tipo: "chrome".into(), chiave: "chrome".into(), dati: ud.clone(), ..Radice::default() },
            Radice {
                browser: "Firefox".into(),
                tipo: "firefox".into(),
                chiave: "firefox".into(),
                dati: ff.clone(),
                cache: Some(ffc.clone()),
                ..Radice::default()
            },
        ],
    );
    p.innesta("browser.processi", vec![("chrome.exe".to_string(), r"c:\program files\google\chrome\application\chrome.exe".to_string())]);
    (ud, ff, ffc)
}

/// I file che restano sempre.
fn intoccabili(p: &Prova) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "Cookies",
        "Network/Cookies",
        "Login Data",
        "History",
        "Local Storage/leveldb/000003.log",
        "Service Worker/Database/keep",
        "CacheX/keep",
        "Sessions/Session_1",
        "Bookmarks",
        "Preferences",
        // la Cache API dei siti (dati offline delle app web): non e' cache del browser
        "Service Worker/CacheStorage/x/b1",
    ]
    .iter()
    .map(|r| p.d.join("chrome/User Data/Default").join(r))
    .collect();
    v.push(p.d.join("chrome/User Data/Local State"));
    v.push(p.d.join("chrome/User Data/Cache/fuori_dal_profilo.bin"));
    v.push(p.d.join("altro/Cache/non_del_browser.bin"));
    v.push(p.d.join("chrome/User Data/Profile 1/Cache/Cache_Data/f_0001"));
    for r in ["cookies.sqlite", "places.sqlite", "logins.json", "key4.db", "prefs.js"] {
        v.push(p.d.join("firefox/Profiles/abc.default").join(r));
    }
    v
}

#[test]
fn rileva_i_profili_con_nomi_pesi_e_browser_aperti() {
    let p = Prova::nuova();
    browser_finti(&p);
    let v = rileva(&Ferma::nuovo(), None).unwrap();
    let ids: Vec<&str> = v.iter().map(|x| x.id.as_str()).collect();
    // «System Profile» non e' dell'utente; il profilo di Firefox che esce dalla radice non vale
    assert_eq!(ids, ["chrome/Default", "chrome/Profile 1", "firefox/Profiles/abc.default"]);
    let d = &v[0];
    assert_eq!(d.nome, "Lavoro <b>"); // dal Local State, senza il carattere di direzione
    assert_eq!(v[1].nome, "Profile 1");
    assert_eq!((d.cache, d.file_cache), (125, 3));
    assert_eq!(d.cookie, 7 + 11 + 31);
    assert_eq!(d.cronologia, 17);
    assert!(d.segnalibri > 0);
    assert!(d.in_esecuzione && v[1].in_esecuzione);
    let f = &v[2];
    assert_eq!((f.nome.as_str(), f.cache, f.file_cache), ("Personale", 108, 3));
    assert_eq!((f.cookie, f.cronologia), (3, 9));
    assert!(!f.in_esecuzione);
}

#[test]
fn la_pulizia_toglie_solo_la_cache_dei_profili_scelti() {
    let p = Prova::nuova();
    browser_finti(&p);
    // Chrome chiuso: la pulizia deve toccarlo su ogni sistema
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let scelti = ["chrome/Default".to_string(), "firefox/Profiles/abc.default".to_string(), "inventato".to_string()];
    let r = pulisci_cache(&scelti, &Ferma::nuovo(), None);
    assert_eq!(r, Pulito { byte: 125 + 108, file: 6, saltati: 0, aperti: 0 });
    for f in intoccabili(&p) {
        assert!(f.is_file(), "toccato: {}", f.display());
    }
    let d = p.d.join("chrome/User Data/Default");
    // le cartelle di cache restano, vuote
    assert!(d.join("Cache").is_dir() && !d.join("Cache/Cache_Data").exists());
    assert!(!d.join("Code Cache/js/a1").exists());
    assert_eq!(fs::read_to_string(d.join("Service Worker/CacheStorage/x/b1")).unwrap(), "c".repeat(30));
    assert!(!p.d.join("firefox_cache/Profiles/abc.default/cache2/entries/e2").exists());
    assert!(!p.d.join("firefox/Profiles/abc.default/startupCache/s1").exists());
}

#[test]
fn i_collegamenti_nella_cache_non_si_seguono() {
    let p = Prova::nuova();
    browser_finti(&p);
    let prezioso = p.file("fuori/prezioso.txt", "non toccare");
    let fuori = prezioso.parent().unwrap().to_path_buf();
    p.file("fuori2/CacheStorage/anche.txt", "non toccare");
    let d = p.d.join("chrome/User Data/Default");
    // un collegamento dentro la cache, la cartella «Code Cache» stessa e «Service Worker» come collegamenti
    let link = d.join("Cache/Cache_Data/link");
    fs::remove_dir_all(d.join("Code Cache")).unwrap();
    fs::remove_dir_all(d.join("Service Worker")).unwrap();
    let fatti = [
        (link.clone(), giunzione(&link, &fuori)),
        (d.join("Code Cache"), giunzione(&d.join("Code Cache"), &fuori)),
        (d.join("Service Worker"), giunzione(&d.join("Service Worker"), &p.d.join("fuori2"))),
    ];
    if fatti.iter().any(|(_, ok)| !ok) {
        // il sistema non lascia creare collegamenti: questa parte si salta
        for (l, ok) in &fatti {
            if *ok {
                togli_giunzione(l);
            }
        }
        return;
    }
    // Chrome chiuso: la pulizia deve toccarlo su ogni sistema
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let profili = rileva(&Ferma::nuovo(), None).unwrap();
    let cartelle = cartelle_cache(&profili[0]);
    assert!(!cartelle.iter().any(|c| c.ends_with("Code Cache") || c.ends_with("CacheStorage")), "{cartelle:?}");
    let r = pulisci_cache(&["chrome/Default".to_string()], &Ferma::nuovo(), None);
    assert_eq!(r.file, 2); // Cache_Data/f_0001 e GPUCache/data_0
    assert!(prezioso.is_file() && p.d.join("fuori2/CacheStorage/anche.txt").is_file());
    assert!(fs::symlink_metadata(&link).is_ok());
    for (l, _) in &fatti {
        togli_giunzione(l);
    }
}

#[cfg(windows)]
#[test]
fn un_file_di_cache_in_uso_si_salta_e_si_conta() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Prova::nuova();
    browser_finti(&p);
    let f = p.d.join("chrome/User Data/Default/GPUCache/data_0");
    let _tenuto = fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
    let r = pulisci_cache(&["chrome/Default".to_string()], &Ferma::nuovo(), None);
    assert_eq!((r.file, r.saltati), (2, 1));
    assert!(f.is_file());
}

#[test]
fn segnalibri_in_html_con_escape_e_mai_sopra_un_file() {
    let p = Prova::nuova();
    let (ud, _, _) = browser_finti(&p);
    let dest = p.d.join("esportati");
    fs::create_dir_all(&dest).unwrap();
    let (f, n, persi) = esporta_segnalibri("chrome/Default", &dest).unwrap();
    assert_eq!((n, persi), (2, 0));
    let testo = fs::read_to_string(&f).unwrap();
    assert!(testo.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>"));
    assert!(testo.contains("&lt;script&gt;alert(1)&lt;/script&gt;") && !testo.contains("<script>"));
    assert!(testo.contains("<H3>A &amp; B</H3>"));
    assert!(testo.contains(r#"HREF="https://a.example/?x=1&amp;y=&quot;2&quot;""#));
    assert!(!testo.contains("Altri preferiti")); // cartella senza link: niente
    // la seconda volta un nome nuovo; il primo file resta com'era
    let (g, _, _) = esporta_segnalibri("chrome/Default", &dest).unwrap();
    assert_ne!(f, g);
    assert!(crate::base::nome(&g).ends_with(" (2).html"), "{}", g.display());
    assert_eq!(fs::read_to_string(&f).unwrap(), testo);
    // dentro il profilo o nelle cartelle del browser: no
    assert!(esporta_segnalibri("chrome/Default", &ud.join("Default")).is_err());
    assert!(esporta_segnalibri("chrome/Default", &ud).is_err());
    assert_eq!(fs::read_dir(ud.join("Default")).unwrap().flatten().filter(|x| crate::base::nome(&x.path()).ends_with(".html")).count(), 0);
    // Firefox: non si legge il suo database
    assert!(matches!(segnalibri("firefox/Profiles/abc.default"), Err(Errore::Valore(_))));
    assert!(esporta_segnalibri("nessuno", &dest).is_err());
}

#[test]
fn estensioni_con_nomi_tradotti_e_ultima_versione() {
    let p = Prova::nuova();
    browser_finti(&p);
    let e = "chrome/User Data/Default/Extensions";
    p.file(&format!("{e}/aaa/1.0_0/manifest.json"), r#"{"name":"Vecchia","version":"1.0"}"#);
    p.file(&format!("{e}/aaa/2.0_0/manifest.json"), r#"{"name":"Nuova","version":"2.0"}"#);
    p.file(&format!("{e}/bbb/3_0/manifest.json"), r#"{"name":"__MSG_appName__","version":"3","default_locale":"it"}"#);
    p.file(&format!("{e}/bbb/3_0/_locales/it/messages.json"), r#"{"APPNAME":{"message":"Blocca pubblicità"}}"#);
    p.file(&format!("{e}/ccc/1/manifest.json"), r#"{"name":"__MSG_manca__","version":"1","default_locale":"../.."}"#);
    let v = estensioni("chrome/Default").unwrap();
    let righe: Vec<(&str, &str, &str)> = v.iter().map(|x| (x.nome.as_str(), x.id.as_str(), x.versione.as_str())).collect();
    assert_eq!(righe, [("Blocca pubblicità", "bbb", "3"), ("ccc", "ccc", "1"), ("Nuova", "aaa", "2.0")]);
    p.file(
        "firefox/Profiles/abc.default/extensions.json",
        r#"{"addons":[{"id":"ub@o","type":"extension","version":"1.5","location":"app-profile","defaultLocale":{"name":"uBlock"}},
            {"id":"sys@m","type":"extension","version":"1","location":"app-builtin","defaultLocale":{"name":"Sistema"}},
            {"id":"tema@m","type":"theme","version":"1","location":"app-profile"}]}"#,
    );
    let v = estensioni("firefox/Profiles/abc.default").unwrap();
    assert_eq!(v, [Estensione { id: "ub@o".into(), nome: "uBlock".into(), versione: "1.5".into() }]);
}

#[test]
fn le_impostazioni_si_aprono_col_programma_del_browser() {
    let p = Prova::nuova();
    browser_finti(&p);
    type Lanci = Vec<(PathBuf, Vec<String>)>;
    let lanciati: Arc<Mutex<Lanci>> = Arc::default();
    let l = Arc::clone(&lanciati);
    let avvia: AvviaFinto = Arc::new(move |prog: &Path, a: &[String]| {
        l.lock().unwrap().push((prog.to_path_buf(), a.to_vec()));
        Ok(())
    });
    p.innesta("browser.avvia", avvia);
    let trova_finto: ProgrammaFinto = Arc::new(|tipo: &str| (tipo == "chrome").then(|| PathBuf::from("chrome-finto")));
    p.innesta("browser.programma", trova_finto);
    apri_impostazioni("chrome/Profile 1").unwrap();
    assert_eq!(
        lanciati.lock().unwrap().as_slice(),
        [(PathBuf::from("chrome-finto"), vec!["--profile-directory=Profile 1".to_string(), "chrome://settings/clearBrowserData".to_string()])]
    );
    // il programma di Firefox non c'e': un avviso, niente lanciato
    assert!(matches!(apri_impostazioni("firefox/Profiles/abc.default"), Err(Errore::Valore(_))));
    assert_eq!(lanciati.lock().unwrap().len(), 1);
    assert_eq!(pagina_dati("firefox"), "about:preferences#privacy");
    assert_eq!(pagina_dati("edge"), "edge://settings/clearBrowserData");
}

#[test]
fn processi_dei_browser() {
    assert!(gira("chrome", "chrome.exe", r"c:\program files\google\chrome\application\chrome.exe"));
    assert!(!gira("chrome", "chrome", "/usr/lib/chromium/chrome"));
    assert!(gira("chromium", "chrome", "/usr/lib/chromium/chrome"));
    assert!(gira("opera_gx", "opera.exe", r"c:\users\x\appdata\local\programs\opera gx\opera.exe"));
    assert!(!gira("opera", "opera.exe", r"c:\users\x\appdata\local\programs\opera gx\opera.exe"));
    assert!(gira("firefox", "firefox", "/snap/firefox/123/usr/lib/firefox/firefox"));
    assert!(!gira("firefox", "opera_autoupdate.exe", ""));
}

#[test]
fn testi_scritti_da_altri_ripuliti() {
    assert_eq!(html("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&#39;");
    assert_eq!(pulito("ab\u{202e}c\n\u{2066}d", 100), "abcd");
    assert_eq!(nome_file("a/b:c?.."), "a_b_c_");
    assert_eq!(nome_file(" .. "), "segnalibri");
    assert!(!relativa_buona("../x") && !relativa_buona("") && relativa_buona("Profiles/a.default"));
}

#[test]
fn profili_fuori_dai_posti_noti_vietati_anche_dal_contenuto() {
    let p = Prova::nuova();
    let (ud, ff, _) = browser_finti(&p);
    // un profilo di Firefox fuori dalla sua cartella (assoluto in profiles.ini), con prefs.js
    let lontano = p.d.join("altrove/ff_lontano");
    p.file("altrove/ff_lontano/prefs.js", "");
    p.file("altrove/ff_lontano/cookies.sqlite", "x");
    // uno che dice di essere un profilo ma non ha prefs.js: non vale
    p.file("altrove/finto/qualcosa.txt", "x");
    let ini = format!(
        "[Profile0]\nName=Personale\nIsRelative=1\nPath=Profiles/abc.default\n\n[Profile1]\nName=Lontano\nIsRelative=0\nPath={}\n\n[Profile2]\nName=Finto\nIsRelative=0\nPath={}\n",
        lontano.display(),
        p.d.join("altrove/finto").display()
    );
    fs::write(ff.join("profiles.ini"), ini).unwrap();
    let ids: Vec<String> = profili_grezzi().into_iter().map(|(_, x)| x.id).collect();
    assert!(ids.contains(&"firefox/ff_lontano".to_string()) && !ids.iter().any(|i| i.ends_with("finto")), "{ids:?}");
    assert!(destinazione_vietata(&lontano) && tocca_profili(&lontano));
    // un profilo portatile riconosciuto dal contenuto, in una cartella qualunque
    p.file("chiavetta/Portatili/Chrome/Dati/Profilo/Preferences", "{}");
    p.file("chiavetta/Portatili/Chrome/Dati/Profilo/Network/Cookies", "x");
    let portatile = p.d.join("chiavetta/Portatili/Chrome/Dati/Profilo");
    assert!(sembra_profilo(&portatile));
    assert!(tocca_profili(&p.d.join("chiavetta")) && tocca_profili(&portatile));
    let dentro = portatile.join("Sotto");
    fs::create_dir_all(&dentro).unwrap();
    assert!(destinazione_vietata(&dentro));
    // un posto di un altro programma (es. Thunderbird) dato dall'elenco
    let tb = p.d.join("thunderbird");
    fs::create_dir_all(tb.join("x")).unwrap();
    p.innesta("browser.altre", vec![tb.clone()]);
    assert!(destinazione_vietata(&tb.join("x")) && tocca_profili(&p.d.join("thunderbird")));
    // cartelle normali: vanno bene; Preferences da solo o prefs.js da solo non fanno un profilo
    p.file("normale/doc.txt", "x");
    p.file("normale/app/Preferences", "{}");
    p.file("normale/altra/prefs.js", "");
    assert!(!tocca_profili(&p.d.join("normale")) && !destinazione_vietata(&p.d.join("normale")));
    assert!(tocca_profili(&ud) && tocca_profili(&ud.join("Default")));
}

#[test]
fn su_linux_e_mac_il_profilo_di_un_browser_aperto_si_salta() {
    let p = Prova::nuova();
    browser_finti(&p);
    p.sistema(crate::ambiente::Sistema::Linux);
    assert!(salta_gli_aperti());
    // Chrome e' aperto (browser_finti), Firefox no
    // su Linux e Mac il suo profilo si salta
    p.sistema(crate::ambiente::Sistema::Linux);
    p.innesta("browser.processi", vec![("chrome.exe".to_string(), String::new())]);
    let r = pulisci_cache(&["chrome/Default".to_string(), "firefox/Profiles/abc.default".to_string()], &Ferma::nuovo(), None);
    assert_eq!(r, Pulito { byte: 108, file: 3, saltati: 0, aperti: 1 });
    assert!(p.d.join("chrome/User Data/Default/Cache/Cache_Data/f_0001").is_file());
    assert!(esito_pulizia(&r).contains(&tf("{0} profili saltati perché il loro browser è aperto.", &[&1])));
    p.sistema(crate::ambiente::Sistema::Windows);
    assert!(!salta_gli_aperti());
}

#[cfg(windows)]
#[test]
fn un_file_fuori_dalla_cache_non_si_toglie_nemmeno_chiedendolo() {
    let p = Prova::nuova();
    let cache = p.d.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let fuori = p.file("fuori/prezioso.txt", "non toccare");
    let dentro = p.file("cache/x.bin", "via");
    let reale = fs::canonicalize(&cache).unwrap();
    assert!(!togli_file(&fuori, &reale).unwrap());
    assert!(fuori.is_file());
    assert!(togli_file(&dentro, &reale).unwrap());
    assert!(!dentro.exists());
}

#[test]
fn pesi_e_pulizia_non_scendono_oltre_64_livelli() {
    let p = Prova::nuova();
    browser_finti(&p);
    let base = "chrome/User Data/Default/GPUCache";
    let fondo: String = (0..PROFONDITA_MASSIMA + 2).map(|_| "a/").collect();
    let profondo = p.file(&format!("{base}/{fondo}f"), "123");
    let vicino = p.file(&format!("{base}/a/a/g"), "4567");
    // Chrome chiuso: la pulizia deve toccarlo su ogni sistema
    p.innesta("browser.processi", Vec::<(String, String)>::new());
    let (byte, file) = peso(&p.d.join(base), &Ferma::nuovo());
    assert_eq!((byte, file), (5 + 4, 2)); // data_0 e il vicino, non il profondo
    pulisci_cache(&["chrome/Default".to_string()], &Ferma::nuovo(), None);
    assert!(profondo.is_file() && !vicino.exists());
}

#[test]
fn firefox_apre_il_profilo_scelto() {
    let p = Prova::nuova();
    browser_finti(&p);
    type Lanci = Vec<Vec<String>>;
    let lanciati: Arc<Mutex<Lanci>> = Arc::default();
    let l = Arc::clone(&lanciati);
    let avvia: AvviaFinto = Arc::new(move |_: &Path, a: &[String]| {
        l.lock().unwrap().push(a.to_vec());
        Ok(())
    });
    p.innesta("browser.avvia", avvia);
    let trova_finto: ProgrammaFinto = Arc::new(|_: &str| Some(PathBuf::from("firefox-finto")));
    p.innesta("browser.programma", trova_finto);
    apri_impostazioni("firefox/Profiles/abc.default").unwrap();
    let profilo = p.d.join("firefox").join("Profiles/abc.default").to_string_lossy().into_owned();
    assert_eq!(lanciati.lock().unwrap()[0], ["--profile".to_string(), profilo, "about:preferences#privacy".to_string()]);
}

#[test]
fn segnalibri_troppo_in_fondo_si_contano() {
    let p = Prova::nuova();
    let (ud, _, _) = browser_finti(&p);
    // LIVELLI_SEGNALIBRI + 3 cartelle una dentro l'altra, con due link in fondo
    let mut nodo = r#"{"type":"url","name":"giu","url":"https://giu.example/"},{"type":"url","name":"giu2","url":"https://giu2.example/"}"#.to_string();
    for _ in 0..LIVELLI_SEGNALIBRI + 3 {
        nodo = format!(r#"{{"type":"folder","name":"c","children":[{nodo}]}}"#);
    }
    let testo = format!(
        r#"{{"roots":{{"bookmark_bar":{{"type":"folder","children":[{{"type":"url","name":"su","url":"https://su.example/"}},{nodo}]}}}}}}"#
    );
    fs::write(ud.join("Default/Bookmarks"), testo).unwrap();
    let (v, persi) = segnalibri_contati("chrome/Default").unwrap();
    assert_eq!((v.iter().map(Segnalibro::link).sum::<usize>(), persi), (1, 2));
    let dest = p.d.join("esportati");
    fs::create_dir_all(&dest).unwrap();
    let (_, n, persi) = esporta_segnalibri("chrome/Default", &dest).unwrap();
    assert_eq!((n, persi), (1, 2));
    assert!(avviso_persi(persi).unwrap().contains('2') && avviso_persi(0).is_none());
    // oltre quello che il lettore JSON regge: un errore che lo dice, non «nessun segnalibro»
    let mut nodo = r#"{"type":"url","name":"x","url":"https://x.example/"}"#.to_string();
    for _ in 0..80 {
        nodo = format!(r#"{{"type":"folder","children":[{nodo}]}}"#);
    }
    fs::write(ud.join("Default/Bookmarks"), format!(r#"{{"roots":{{"bookmark_bar":{nodo}}}}}"#)).unwrap();
    let e = segnalibri("chrome/Default").unwrap_err().to_string();
    assert!(e.contains(&t("Il file dei segnalibri di questo profilo non si legge: è rovinato, troppo grande o ha cartelle annidate troppo in fondo.")), "{e}");
}

#[test]
fn versioni_delle_estensioni_confrontate_come_numeri() {
    let p = Prova::nuova();
    browser_finti(&p);
    let e = "chrome/User Data/Default/Extensions";
    p.file(&format!("{e}/aaa/9.0_0/manifest.json"), r#"{"name":"Nove","version":"9.0"}"#);
    p.file(&format!("{e}/aaa/10.0_0/manifest.json"), r#"{"name":"Dieci","version":"10.0"}"#);
    p.file(&format!("{e}/aaa/10.0.1_0/x.txt"), "senza manifest");
    let v = estensioni("chrome/Default").unwrap();
    assert_eq!((v[0].nome.as_str(), v[0].versione.as_str()), ("Dieci", "10.0"));
    assert!(pezzi_versione("1.10.2_0") > pezzi_versione("1.9.9_0"));
}

#[test]
fn nomi_di_cartella_con_caratteri_di_controllo_scartati() {
    let p = Prova::nuova();
    let (ud, _, _) = browser_finti(&p);
    // \u{202e} gira il testo a video: un profilo cosi' non entra nell'elenco ne' negli id
    let strano = ud.join("Profilo \u{202e}2");
    if fs::create_dir_all(&strano).is_err() {
        return; // il sistema non lo permette: niente da provare
    }
    fs::write(strano.join("Preferences"), "{}").unwrap();
    let ext = ud.join("Default/Extensions/id\u{202e}x/1.0_0");
    fs::create_dir_all(&ext).unwrap();
    fs::write(ext.join("manifest.json"), r#"{"name":"Strana","version":"1"}"#).unwrap();
    let ids: Vec<String> = profili_grezzi().into_iter().map(|(_, x)| x.id).collect();
    assert!(!ids.iter().any(|i| i.contains('\u{202e}')), "{ids:?}");
    assert!(estensioni("chrome/Default").unwrap().iter().all(|e| e.nome != "Strana"));
    assert!(nome_buono("Default") && !nome_buono("a\nb") && !nome_buono(""));
}
