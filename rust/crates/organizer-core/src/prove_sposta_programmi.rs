// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use super::*;
use crate::prova::Prova;

/// Un «programma» installato per l'utente, con un disco di destinazione finto.
fn scena() -> (Prova, Candidato, PathBuf) {
    let p = Prova::nuova();
    let locale = p.d.join("locale");
    let cartella = locale.join("Programs").join("Acme");
    fs::create_dir_all(cartella.join("dati")).unwrap();
    fs::write(cartella.join("acme.exe"), b"programma").unwrap();
    fs::write(cartella.join("dati").join("a.txt"), b"dati").unwrap();
    p.ambiente("LOCALAPPDATA", locale.to_str());
    p.ambiente("APPDATA", None);
    p.innesta("sposta_programmi.libero", u64::MAX);
    let disco = p.d.join("disco2");
    fs::create_dir_all(&disco).unwrap();
    (p, Candidato { nome: "Acme".into(), cartella, byte: 13 }, disco)
}

#[test]
fn solo_programmi_dell_utente_e_senza_cose_delicate() {
    let r = vec![PathBuf::from("/u/AppData/Local")];
    let posto = |p: &str| al_suo_posto(Path::new(p), &r);
    assert!(posto("/u/AppData/Local/Programs/Acme"));
    assert!(posto("/u/appdata/local/Acme"));
    assert!(!posto("/u/AppData/Local"));
    assert!(!posto("/u/AppData/Local/Programs"));
    assert!(!posto("/u/AppData/Local/Temp/x"));
    assert!(!posto("/u/AppData/Local/Microsoft/x"));
    assert!(!posto("/u/AppData/Local/Acme/../.."));
    assert!(!posto("/Program Files/Acme"));
    assert!(delicato("Acme VPN", "", Path::new("/x")));
    assert!(delicato("Driver", "NVIDIA Corporation", Path::new("/x")));
    assert!(!delicato("Acme Editor", "Acme", Path::new("/x/Acme")));
}

#[test]
fn cerca_scarta_quello_che_non_va() {
    let (p, c, _) = scena();
    let con_driver = c.cartella.parent().unwrap().join("Guida");
    fs::create_dir_all(&con_driver).unwrap();
    fs::write(con_driver.join("g.exe"), b"x").unwrap();
    fs::write(con_driver.join("g.sys"), b"x").unwrap();
    let senza_exe = c.cartella.parent().unwrap().join("Solo");
    fs::create_dir_all(&senza_exe).unwrap();
    let voce = |nome: &str, cartella: &Path| Registrato { nome: nome.into(), editore: String::new(), cartella: cartella.into() };
    let finti: RegistratiFinti =
        vec![voce("Acme", &c.cartella), voce("Guida", &con_driver), voce("Solo", &senza_exe), voce("Acme bis", &c.cartella)];
    p.innesta("sposta_programmi.registrati", finti);
    let trovati = cerca(&|| false, &|_, _| {});
    assert_eq!(trovati, vec![c]);
}

#[test]
fn sposta_controlla_e_rimette() {
    let (_p, c, disco) = scena();
    let esito = sposta(&c, &disco, &|| false, &|_| {}).unwrap();
    let la = disco.join(CARTELLA_DESTINAZIONE).join("Acme");
    assert!(e_collegamento(&c.cartella));
    assert_eq!(fs::read(c.cartella.join("dati").join("a.txt")).unwrap(), b"dati");
    assert_eq!(fs::read(la.join("acme.exe")).unwrap(), b"programma");
    assert!(esito.cestinato || esito.resto.is_dir(), "l'originale non si cancella mai");
    let s = spostati();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].destinazione, la);
    // quello che il programma scrive al vecchio posto finisce sul disco nuovo, e torna indietro
    fs::write(c.cartella.join("nuovo.txt"), b"n").unwrap();
    rimetti(&s[0], &|| false, &|_| {}).unwrap();
    assert!(!e_collegamento(&c.cartella));
    assert_eq!(fs::read(c.cartella.join("nuovo.txt")).unwrap(), b"n");
    assert!(spostati().is_empty());
}

#[test]
fn se_qualcosa_non_va_resta_tutto_com_era() {
    let (p, c, disco) = scena();
    // fermato a meta' copia
    let e = sposta(&c, &disco, &|| true, &|_| {}).unwrap_err();
    assert_eq!(e, t("fermato dall'utente"));
    assert!(!e_collegamento(&c.cartella) && c.cartella.join("acme.exe").is_file());
    assert!(!disco.join(CARTELLA_DESTINAZIONE).join("Acme").exists());
    assert!(!accanto(&c.cartella, DA_PARTE).exists());
    // destinazione gia' occupata: non si tocca
    let la = disco.join(CARTELLA_DESTINAZIONE).join("Acme");
    fs::create_dir_all(&la).unwrap();
    fs::write(la.join("mio.txt"), b"m").unwrap();
    assert!(sposta(&c, &disco, &|| false, &|_| {}).is_err());
    assert!(la.join("mio.txt").is_file() && c.cartella.join("acme.exe").is_file());
    // poco spazio
    fs::remove_dir_all(&la).unwrap();
    p.innesta("sposta_programmi.libero", 1u64);
    assert!(sposta(&c, &disco, &|| false, &|_| {}).is_err());
    assert!(c.cartella.join("acme.exe").is_file());
}

/// La voce che scriverebbe lo spostamento di `c` sul disco finto.
fn di(c: &Candidato, disco: &Path) -> Spostato {
    let destinazione = disco.join(CARTELLA_DESTINAZIONE).join("Acme");
    Spostato { nome: "Acme".into(), origine: c.cartella.clone(), destinazione, byte: 13 }
}

fn intero(c: &Candidato) -> bool {
    !e_collegamento(&c.cartella) && fs::read(c.cartella.join("acme.exe")).is_ok_and(|b| b == b"programma")
}

#[test]
fn andata_interrotta_in_ogni_punto_si_ripara() {
    // 0: rinominata; 1: copia a meta'; 2: cartella vuota al posto del collegamento non ancora fatto
    for punto in 0..3 {
        let (_p, c, disco) = scena();
        let s = di(&c, &disco);
        annota(&s, "in_corso").unwrap();
        fs::rename(&c.cartella, accanto(&c.cartella, DA_PARTE)).unwrap();
        if punto > 0 {
            fs::create_dir_all(&s.destinazione).unwrap();
            fs::write(s.destinazione.join("acme.exe"), b"pro").unwrap();
        }
        if punto == 2 {
            fs::create_dir(&c.cartella).unwrap();
        }
        assert!(ripara().is_empty(), "{punto}");
        assert!(intero(&c), "{punto}");
        assert!(!s.destinazione.exists() && leggi_registro().unwrap().is_empty(), "{punto}");
    }
}

#[test]
fn cartella_ricreata_e_scritta_non_si_tocca() {
    let (_p, c, disco) = scena();
    annota(&di(&c, &disco), "in_corso").unwrap();
    let da_parte = accanto(&c.cartella, DA_PARTE);
    fs::rename(&c.cartella, &da_parte).unwrap();
    fs::create_dir(&c.cartella).unwrap();
    fs::write(c.cartella.join("di_altri.txt"), b"x").unwrap();
    assert_eq!(ripara().len(), 1);
    assert!(c.cartella.join("di_altri.txt").is_file() && da_parte.join("acme.exe").is_file());
    assert_eq!(leggi_registro().unwrap().len(), 1);
}

#[test]
fn ritorno_interrotto_si_ripara() {
    for finita in [false, true] {
        let (_p, c, disco) = scena();
        sposta(&c, &disco, &|| false, &|_| {}).unwrap();
        let s = spostati().remove(0);
        let vecchia = accanto(&s.destinazione, DA_PARTE);
        let arrivo = accanto(&s.origine, IN_ARRIVO);
        fs::rename(&s.destinazione, &vecchia).unwrap();
        fs::create_dir(&arrivo).unwrap();
        fs::write(arrivo.join("acme.exe"), if finita { &b"programma"[..] } else { b"pro" }).unwrap();
        annota(&s, if finita { "torna_scambio" } else { "torna_copia" }).unwrap();
        if finita {
            togli_collegamento(&s.origine).unwrap();
        }
        assert!(ripara().is_empty());
        if finita {
            assert!(intero(&c) && spostati().is_empty());
        } else {
            assert!(punta_a(&s.origine, &s.destinazione) && !arrivo.exists());
            assert_eq!(spostati().len(), 1);
        }
    }
}

#[test]
fn registro_illeggibile_blocca_e_resta() {
    let (_p, c, disco) = scena();
    scrivi_registro(&[]).unwrap();
    fs::write(file_registro(), b"").unwrap();
    assert!(sposta(&c, &disco, &|| false, &|_| {}).is_err());
    assert_eq!(ripara().len(), 1);
    assert!(intero(&c) && fs::read(file_registro()).unwrap().is_empty());
}

#[test]
fn un_solo_spostamento_per_volta() {
    let (_p, c, disco) = scena();
    let tenuto = blocco().unwrap();
    assert!(sposta(&c, &disco, &|| false, &|_| {}).is_err());
    assert!(intero(&c));
    drop(tenuto);
}

#[test]
fn collegamento_cambiato_o_registro_manomesso_non_si_toccano() {
    let (p, c, disco) = scena();
    sposta(&c, &disco, &|| false, &|_| {}).unwrap();
    let s = spostati().remove(0);
    let altrove = p.d.join("altrove");
    fs::create_dir_all(&altrove).unwrap();
    togli_collegamento(&s.origine).unwrap();
    sistema::giunzione(&s.origine, &altrove).unwrap();
    assert!(rimetti(&s, &|| false, &|_| {}).is_err());
    assert!(spostati().is_empty() && s.destinazione.join("acme.exe").is_file());
    let storto = Spostato { destinazione: altrove.clone(), ..s };
    assert!(!voce_valida(&storto));
    assert!(rimetti(&storto, &|| false, &|_| {}).is_err());
}

#[test]
fn aggiornatori_collegamenti_fisici_e_contenitori_si_scartano() {
    let (p, c, _) = scena();
    assert!(peso_se_spostabile(&c.cartella).is_some());
    let agg = c.cartella.join("Update.exe");
    fs::write(&agg, b"u").unwrap();
    assert_eq!(peso_se_spostabile(&c.cartella), None);
    fs::remove_file(&agg).unwrap();
    fs::hard_link(c.cartella.join("acme.exe"), c.cartella.join("bis.exe")).unwrap();
    assert_eq!(peso_se_spostabile(&c.cartella), None);
    fs::remove_file(c.cartella.join("bis.exe")).unwrap();
    let dentro = c.cartella.join("dati");
    let voce = |cartella: &Path| Registrato { nome: "Acme".into(), editore: String::new(), cartella: cartella.into() };
    p.innesta("sposta_programmi.registrati", vec![voce(&c.cartella), voce(&dentro)]);
    assert!(cerca(&|| false, &|_, _| {}).is_empty());
}

#[cfg(windows)]
#[test]
fn permessi_messi_apposta_non_si_spostano_e_la_copia_non_eredita_dal_disco() {
    let (_p, c, disco) = scena();
    sposta(&c, &disco, &|| false, &|_| {}).unwrap();
    let la = disco.join(CARTELLA_DESTINAZIONE).join("Acme");
    assert!(sistema::permessi_propri(&la).unwrap(), "DACL protetta sulla destinazione");
    assert!(!sistema::permessi_propri(&la.join("acme.exe")).unwrap());
    let s = spostati().remove(0);
    rimetti(&s, &|| false, &|_| {}).unwrap();
    assert!(intero(&c) && !sistema::permessi_propri(&c.cartella).unwrap());
    let fatto = std::process::Command::new("icacls")
        .arg(c.cartella.join("acme.exe"))
        .args(["/grant", "*S-1-5-32-545:(R)"])
        .output()
        .unwrap();
    assert!(fatto.status.success());
    assert_eq!(peso_se_spostabile(&c.cartella), None);
}

#[test]
fn ritorno_annullato_con_copia_cancellata_a_meta_non_si_installa() {
    let (_p, c, disco) = scena();
    sposta(&c, &disco, &|| false, &|_| {}).unwrap();
    let s = spostati().remove(0);
    let arrivo = accanto(&s.origine, IN_ARRIVO);
    fs::create_dir(&arrivo).unwrap();
    fs::write(arrivo.join("acme.exe"), b"pro").unwrap();
    annota(&s, "torna_scambio").unwrap();
    assert!(ripara().is_empty());
    assert!(punta_a(&s.origine, &s.destinazione) && !arrivo.exists());
    assert_eq!(fs::read(c.cartella.join("acme.exe")).unwrap(), b"programma");
}
