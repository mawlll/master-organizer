// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Programmi, con la finestra vera. Nessun comando vero: winget, apt,
//! dpkg e la finestra nera sono finti (innesti `processo.*`).

use std::sync::{Arc, Mutex};

use organizer_core::processo::{ConsoleFinto, EseguiFinto, Opzioni, TrovaFinto, Uscita};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

type Visti = Arc<Mutex<Vec<Vec<String>>>>;

/// Finestra nera finta: ricorda i comandi.
fn console(p: &Prova) -> Visti {
    let visti: Visti = Arc::new(Mutex::new(Vec::new()));
    let v = visti.clone();
    p.innesta(
        "processo.console",
        Arc::new(move |c: &[String]| {
            v.lock().unwrap().push(c.to_vec());
            Ok(())
        }) as ConsoleFinto,
    );
    visti
}

/// Comandi finti: `risposta(comando)` da' codice e uscita; ricorda i comandi.
fn comandi(p: &Prova, risposta: fn(&[String]) -> (i32, &'static str)) -> Visti {
    let visti: Visti = Arc::new(Mutex::new(Vec::new()));
    let v = visti.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &Opzioni| {
            v.lock().unwrap().push(c.to_vec());
            let (codice, out) = risposta(c);
            Ok(Uscita { codice: Some(codice), out: out.to_string(), err: String::new() })
        }) as EseguiFinto,
    );
    visti
}

/// La finestra con la sezione di Windows (winget), su ogni sistema: fuori da Windows la
/// sezione vera e' quella di apt/pacman/brew e si sostituisce.
fn winget(p: &Prova) -> banco::Finestra {
    p.innesta("programmi.cartella_exe", p.d.join("exe"));
    if organizer_core::ambiente::windows() {
        return banco::apri("Programmi");
    }
    let mut h = banco::apri("ProgrammiLinux");
    aspetta(&mut h); // la lettura partita da sola all'apertura (sul Mac: Homebrew)
    if banco::messaggio(&mut h).is_some() {
        banco::ok(&mut h); // il suo errore (programma che manca)
    }
    // Dopo l'apertura (i caratteri restano quelli del sistema vero): si fa finta di Linux,
    // così sul Mac i collaudi apt chiedono pkexec come su Linux.
    p.sistema(organizer_core::ambiente::Sistema::Linux);
    *banco::sezione::<Programmi>(&mut h) = Programmi::winget();
    let app = h.state_mut().app();
    let i = app.indice_di("Programmi").unwrap();
    app.scegli(i); // la sezione si mostra: legge l'elenco come all'avvio
    h.run_ok();
    h
}

#[test]
fn elenco_iniziale_accanto_all_exe() {
    let p = Prova::nuova();
    let mut h = winget(&p);
    let s = banco::sezione::<Programmi>(&mut h);
    let iniziale = p.d.join("exe/programs.json");
    assert!(iniziale.is_file());
    assert_eq!(std::fs::read(&iniziale).unwrap(), PROGRAMMI_JSON);
    // l'elenco di partenza: programmi comuni, nessuno spuntato
    assert!(s.tab.len() >= 15);
    assert!(s.tab.righe.iter().all(|r| !r.attivo));
}

#[test]
fn il_vecchio_elenco_vuoto_riceve_quello_di_partenza_e_uno_toccato_resta() {
    let p = Prova::nuova();
    p.file("exe/programs.json", "{\r\n  \"programmi\": [\r\n  ]\r\n}\r\n");
    let mut h = winget(&p);
    assert!(banco::sezione::<Programmi>(&mut h).tab.len() >= 15);
    let mut mio: Value = serde_json::from_str(r#"{"programmi": [], "nota": "mia"}"#).unwrap();
    assert!(!mai_toccato(&p.file("mio.json", &mio.to_string())));
    let voce = |id: &str| trasloco::Programma { nome: id.into(), id: id.into(), versione: "1".into() };
    let programmi = [voce("Git.Git"), voce("9NBLGGH4NNS1")];
    assert_eq!(unisci(&mut mio, "winget", &programmi), Some(2));
    assert_eq!(unisci(&mut mio, "winget", &programmi), Some(0));
    assert_eq!(mio["programmi"][1]["fonte"], "msstore");
    assert_eq!(unisci(&mut serde_json::json!({"programma": []}), "winget", &programmi), None);
    assert_eq!(mio["nota"], "mia");
}

#[test]
fn winget_prova_e_installa_nella_finestra_nera() {
    let p = Prova::nuova();
    let visti = console(&p);
    let mut h = winget(&p);
    let lista = p.file(
        "lista.json",
        r#"{"programmi": [{"id": "Git.Git", "nome": "Git"}, {"nome": "senza id"}, {"id": "VideoLAN.VLC"}]}"#,
    );
    banco::sezione::<Programmi>(&mut h).campi.metti_testo("elenco", &lista.display().to_string());
    premi(&mut h, &t("Avvia ricerca"));
    let s = banco::sezione::<Programmi>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert_eq!(s.tab.righe[0].valori, ["Git", "Git.Git", "winget"]);
    assert_eq!(s.tab.righe[1].valori[0], "VideoLAN.VLC"); // senza nome: l'id
    s.tab.tutti(false);
    premi(&mut h, &t("Installa gli spuntati"));
    let m = banco::messaggio(&mut h);
    assert!(
        m.as_deref().is_some_and(|m| m.contains(&t("Niente di spuntato."))),
        "messaggio {m:?}, stato {:?}",
        banco::stato(&mut h)
    );
    banco::ok(&mut h);
    banco::sezione::<Programmi>(&mut h).tab.inverti(0);
    premi(&mut h, &t("Prova (non installa)"));
    premi(&mut h, &t("Installa gli spuntati"));
    banco::si(&mut h);
    let visti = visti.lock().unwrap();
    assert_eq!(visti.len(), 2);
    let ps1 = organizer_core::ambiente::cartella_dati().join("organizer.ps1");
    assert_eq!(std::fs::read(&ps1).unwrap(), ORGANIZER_PS1);
    let atteso = |prova: bool| {
        let mut c: Vec<String> = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        c.extend([ps1.display().to_string(), "-Elenco".into(), lista.display().to_string()]);
        c.extend(["-Solo".into(), "Git.Git".into(), "-Pausa".into()]);
        if prova {
            c.push("-Prova".into());
        }
        c
    };
    assert_eq!(visti[0], atteso(true));
    assert_eq!(visti[1], atteso(false));
    assert_eq!(banco::stato(&mut h).trim_end(), t("Installazione avviata nella finestra nera."));
}

#[test]
fn winget_cerca_e_aggiorna_gli_spuntati() {
    let p = Prova::nuova();
    let nere = console(&p);
    let _ = comandi(&p, |_| (0, "-----------\nGit Git.Git 2.40 2.41 winget\n"));
    let mut h = winget(&p);
    premi(&mut h, &t("Aggiorna gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Premi prima 'Cerca aggiornamenti'.")));
    banco::ok(&mut h);
    premi(&mut h, &t("Cerca aggiornamenti"));
    aspetta(&mut h);
    let s = banco::sezione::<Programmi>(&mut h);
    assert_eq!(s.vista, Vista::Aggiornamenti);
    assert_eq!(s.tab.righe.len(), 1);
    assert_eq!(s.tab.righe[0].valori[2], "2.40 \u{2192} 2.41");
    assert_eq!(s.tab.spuntati(), 0); // niente spuntato: decide l'utente
    s.tab.inverti(0);
    let corsi: Arc<Mutex<Vec<String>>> = Arc::default();
    let c = corsi.clone();
    let finto: organizer_core::aggiorna::coda::Finto = Arc::new(move |cmd, _| {
        c.lock().unwrap().push(cmd.join(" "));
        Ok(1)
    });
    p.innesta("aggiorna.coda", finto);
    premi(&mut h, &t("Aggiorna gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h); // la coda
    aspetta(&mut h); // gli aggiornamenti riletti
    assert_eq!(corsi.lock().unwrap().len(), 1);
    assert!(corsi.lock().unwrap()[0].starts_with("winget upgrade --id Git.Git --exact"));
    // non riuscito: resta in elenco, e lo dice sulla sua riga
    let s = banco::sezione::<Programmi>(&mut h);
    assert_eq!(s.tab.righe[0].passo, Some(organizer_core::aggiorna::coda::Passo::Fallito(1)));
    assert!(nere.lock().unwrap().is_empty());
    // «Installa» da una vista di aggiornamenti torna all'elenco
    premi(&mut h, &t("Installa gli spuntati"));
    assert_eq!(banco::sezione::<Programmi>(&mut h).vista, Vista::Elenco);
}

/// La sezione dei sistemi con apt, al posto di quella di Windows.
fn apt(h: &mut banco::Finestra) {
    *banco::sezione::<Programmi>(h) = Programmi::pacchetti(Some("apt"), "Debian 12".into());
}

#[test]
fn apt_controlla_installa_e_dice_cosa_manca() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    p.innesta("processo.trova", Arc::new(|n: &str| (n == "pkexec").then(|| "/usr/bin/pkexec".into())) as TrovaFinto);
    let visti = comandi(&p, |c| match c.first().map(String::as_str) {
        Some("dpkg-query") if c.last().is_some_and(|n| n == "git") => (0, "install ok installed"),
        Some("dpkg-query") => (1, ""),
        _ => (0, ""),
    });
    std::fs::create_dir_all(organizer_core::ambiente::cartella_dati()).unwrap();
    std::fs::write(
        organizer_core::ambiente::cartella_dati().join("programs_linux.json"),
        r#"{"programmi": [{"nome": "Git", "apt": "git"}, {"nome": "VLC", "apt": "vlc"}, {"nome": "Rotto", "apt": "a;b"}]}"#,
    )
    .unwrap();
    let mut h = winget(&p);
    apt(&mut h);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    let s = banco::sezione::<Programmi>(&mut h);
    assert_eq!(s.tab.len(), 3);
    let r: Vec<(&str, bool, bool)> = s.tab.righe.iter().map(|r| (r.valori[2].as_str(), r.attivo, r.bloccato)).collect();
    let (gia, da_fare, saltato) = (t("già presente"), t("da installare"), t("saltato"));
    assert_eq!(r, [(gia.as_str(), false, true), (da_fare.as_str(), true, false), (saltato.as_str(), false, true)]);
    assert_eq!(s.tab.righe[2].valori[1], tf("nessun nome valido per {0}", &[&"apt"]));
    // la prova mostra il comando, non lo esegue
    premi(&mut h, &t("Prova (non installa)"));
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.contains("pkexec /bin/sh -c") && m.contains("apt-get install -y -- vlc"), "{m}");
    banco::ok(&mut h);
    premi(&mut h, &t("Installa gli spuntati"));
    banco::si(&mut h);
    aspetta(&mut h); // installazione, poi l'elenco ricaricato
    aspetta(&mut h);
    assert!(visti.lock().unwrap().iter().any(|c| c.first().is_some_and(|x| x == "pkexec")));
    // vlc risulta ancora non installato: lo dice
    let m = banco::messaggio(&mut h).unwrap();
    assert!(m.starts_with(&t("Non installati: ")) && m.contains("vlc"), "{m}");
    banco::ok(&mut h);
}

#[test]
fn apt_senza_pkexec_e_sistema_non_supportato() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    p.innesta("processo.trova", Arc::new(|_: &str| None) as TrovaFinto);
    let _ = comandi(&p, |_| (1, ""));
    std::fs::create_dir_all(organizer_core::ambiente::cartella_dati()).unwrap();
    std::fs::write(
        organizer_core::ambiente::cartella_dati().join("programs_linux.json"),
        r#"{"programmi": [{"nome": "VLC", "apt": "vlc"}]}"#,
    )
    .unwrap();
    let mut h = winget(&p);
    apt(&mut h);
    premi(&mut h, &t("Avvia ricerca"));
    aspetta(&mut h);
    premi(&mut h, &t("Installa gli spuntati"));
    assert!(
        banco::messaggio(&mut h)
            .unwrap()
            .contains(&t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."))
    );
    banco::ok(&mut h);
    *banco::sezione::<Programmi>(&mut h) = Programmi::pacchetti(None, "Gentoo".into());
    premi(&mut h, &t("Avvia ricerca"));
    assert_eq!(banco::stato(&mut h).trim_end(), t("Sistema non supportato: servono apt, dnf, zypper o pacman."));
    premi(&mut h, &t("Cerca aggiornamenti"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Sistema non supportato.")));
    banco::ok(&mut h);
}
