// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione Programmi installati, con la finestra vera. Nessun comando vero:
//! winget, apt, dpkg, pkexec e la finestra nera sono finti (innesti `processo.*`).

use std::sync::{Arc, Mutex};

use organizer_core::processo::{ConsoleFinto, EseguiFinto, Opzioni, TrovaFinto, Uscita};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, aspetta, premi};

type Visti = Arc<Mutex<Vec<Vec<String>>>>;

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

fn comandi(p: &Prova, risposta: fn(&[String]) -> (i32, String)) -> Visti {
    let visti: Visti = Arc::new(Mutex::new(Vec::new()));
    let v = visti.clone();
    p.innesta(
        "processo.esegui",
        Arc::new(move |c: &[String], _: &Opzioni| {
            v.lock().unwrap().push(c.to_vec());
            let (codice, out) = risposta(c);
            Ok(Uscita { codice: Some(codice), out, err: String::new() })
        }) as EseguiFinto,
    );
    visti
}

/// Una tabella di winget allineata come la scrive lui.
fn tabella(righe: &[[&str; 5]]) -> String {
    let riga = |r: [&str; 5]| format!("{:<20}{:<20}{:<10}{:<12}{}", r[0], r[1], r[2], r[3], r[4]).trim_end().to_string();
    let mut s = riga(["Nome", "ID", "Versione", "Disponibile", "Origine"]) + "\n" + &"-".repeat(70) + "\n";
    for r in righe {
        s.push_str(&riga(*r));
        s.push('\n');
    }
    s
}

fn winget_finto(c: &[String]) -> (i32, String) {
    match c.get(1).map(String::as_str) {
        Some("list") => (
            0,
            tabella(&[
                ["Git", "Git.Git", "2.40", "2.41", "winget"],
                ["7-Zip", "7zip.7zip", "26.03", "26.06", "winget"],
                ["VLC", "VideoLAN.VLC", "3.0.21", "", "winget"],
            ]),
        ),
        Some("upgrade") => (
            0,
            tabella(&[["Git", "Git.Git", "2.40", "2.41", "winget"], ["7-Zip", "7zip.7zip", "26.03", "26.06", "winget"]]),
        ),
        _ => (0, String::new()),
    }
}

/// La finestra sulla sezione, con la famiglia scelta, e l'elenco gia' letto.
fn apri(fam: Option<&'static str>) -> banco::Finestra {
    let mut h = banco::apri("Installati");
    aspetta(&mut h);
    // aprire la sezione non cerca niente
    assert!(banco::sezione::<Installati>(&mut h).voci.is_empty());
    *banco::sezione::<Installati>(&mut h) = Installati::con(fam);
    if fam.is_some() {
        premi(&mut h, &t("Avvia ricerca"));
        aspetta(&mut h);
    }
    h
}

#[test]
fn winget_elenco_filtro_e_aggiornamenti_in_un_clic() {
    let p = Prova::nuova();
    let nere = console(&p);
    let _ = comandi(&p, winget_finto);
    let mut h = apri(Some("winget"));
    assert_eq!(banco::stato(&mut h).trim_end(), tf("{0} programmi installati, {1} da aggiornare.", &[&3, &2]));
    let s = banco::sezione::<Installati>(&mut h);
    let righe: Vec<(&str, &str, bool)> =
        s.tab.righe.iter().map(|r| (r.valori[0].as_str(), r.valori[3].as_str(), r.bloccato)).collect();
    // prima quelli da aggiornare; VLC e' aggiornato ma si spunta lo stesso (per disinstallarlo)
    assert_eq!(righe, [("7-Zip", "26.06", false), ("Git", "2.41", false), ("VLC", "", false)]);
    assert_eq!(s.tab.spuntati(), 0);
    // niente di spuntato
    premi(&mut h, &t("Aggiorna gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Niente di spuntato.")));
    banco::ok(&mut h);
    // la spunta resta anche filtrando
    banco::sezione::<Installati>(&mut h).tab.inverti(1);
    banco::sezione::<Installati>(&mut h).campi.metti_testo("cerca", "GIT");
    h.run_ok();
    let s = banco::sezione::<Installati>(&mut h);
    assert_eq!(s.tab.len(), 1);
    assert_eq!(s.tab.spuntati(), 1);
    // un filtro che la nasconde non la perde
    s.campi.metti_testo("cerca", "zip");
    h.run_ok();
    assert_eq!(banco::sezione::<Installati>(&mut h).tab.spuntati(), 0);
    let s = banco::sezione::<Installati>(&mut h);
    s.campi.metti_testo("cerca", "");
    s.campi.metti_spunta("solo_nuovi", true);
    h.run_ok();
    let s = banco::sezione::<Installati>(&mut h);
    assert_eq!(s.tab.len(), 2);
    assert_eq!(s.tab.spuntati(), 1);
    // Git e 7-Zip sono programmi esposti: nome in rosso
    let s = banco::sezione::<Installati>(&mut h);
    assert!(s.tab.righe.iter().all(|r| r.urgenza == Some(Urgenza::Importante)));
    // aggiornamento senza finestre, un programma alla volta
    let corsi: Arc<Mutex<Vec<String>>> = Arc::default();
    let c = corsi.clone();
    let finto: organizer_core::aggiorna::coda::Finto = Arc::new(move |cmd, pezzo| {
        c.lock().unwrap().push(cmd.join(" "));
        pezzo("\u{2588}\u{2592} 1 MB / 2 MB");
        Ok(0)
    });
    p.innesta("aggiorna.coda", finto);
    premi(&mut h, &t("Aggiorna gli spuntati"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), tf("Aggiornare {0} programmi?", &[&1]));
    banco::si(&mut h);
    aspetta(&mut h); // la coda
    aspetta(&mut h); // l'elenco riletto
    assert!(banco::stato(&mut h).starts_with(&tf("Aggiornati {0} su {1}.", &[&1, &1])));
    assert_eq!(banco::sezione::<Installati>(&mut h).tab.righe[1].passo, Some(Passo::Fatto));
    {
        let corsi = corsi.lock().unwrap();
        assert_eq!(corsi.len(), 1);
        assert!(corsi[0].starts_with("winget upgrade --id Git.Git --exact"));
    }
    premi(&mut h, &t("Aggiorna tutto"));
    assert_eq!(banco::messaggio(&mut h).unwrap(), tf("Aggiornare {0} programmi?", &[&2]));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    let corsi = corsi.lock().unwrap();
    assert_eq!(corsi.len(), 3);
    assert!(corsi[1].contains("--id 7zip.7zip") && corsi[2].contains("--id Git.Git"));
    let nere = nere.lock().unwrap();
    assert!(nere.is_empty(), "nessuna finestra nera: {nere:?}");
}

/// Un aggiornamento non riuscito dice il perche'; chi chiede i permessi si riprova da
/// amministratore; winget caduto a installazione fatta risulta «Fatto» dopo la rilettura.
#[test]
fn winget_non_riuscito_spiegato_e_riprovato_con_permesso() {
    use organizer_core::aggiorna::coda;
    let p = Prova::nuova();
    let _nere = console(&p);
    let _ = comandi(&p, winget_finto);
    let mut h = apri(Some("winget"));
    // Git: servono i permessi; 7-Zip: winget cade, ma l'elenco riletto lo propone ancora
    let finto: coda::Finto = Arc::new(|cmd, _| Ok(if cmd[3] == "Git.Git" { 0x8007_3D28u32.cast_signed() } else { 0xC000_0005u32.cast_signed() }));
    p.innesta("aggiorna.coda", finto);
    premi(&mut h, &t("Aggiorna tutto"));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    let stato = banco::stato(&mut h);
    assert!(stato.contains(&tf("{0} servono i permessi di amministratore: premi «Riprova come amministratore».", &[&1])), "{stato}");
    assert!(stato.contains(&tf("{0} non riusciti: il perché è nella colonna «disponibile».", &[&1])), "{stato}");
    assert_eq!(banco::sezione::<Installati>(&mut h).da_riprovare(), ["Git.Git"], "solo chi chiede i permessi");
    let chiesti: Arc<Mutex<Vec<String>>> = Arc::default();
    let c = chiesti.clone();
    let permesso: coda::FintoPermesso = Arc::new(move |ids| {
        c.lock().unwrap().extend(ids.iter().cloned());
        "Git.Git=0".to_string()
    });
    p.innesta("aggiorna.permesso", permesso);
    premi(&mut h, &tf("Riprova come amministratore ({0})", &[&1]));
    assert!(banco::messaggio(&mut h).unwrap().contains("Git"));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    assert_eq!(*chiesti.lock().unwrap(), ["Git.Git"]);
    let s = banco::sezione::<Installati>(&mut h);
    let passo = |s: &Installati, id: &str| s.stati.lock().unwrap().get(id).copied();
    assert_eq!(passo(s, "Git.Git"), Some(Passo::Fatto));
    assert!(matches!(passo(s, "7zip.7zip"), Some(Passo::Fallito(_))), "ancora da aggiornare: resta non riuscito");
    assert!(s.da_riprovare().is_empty());
    // consenso non dato: resta tutto com'era, con l'avviso
    s.stati.lock().unwrap().insert("Git.Git".into(), Passo::Fallito(0x8007_3D28u32.cast_signed()));
    let niente: coda::FintoPermesso = Arc::new(|_| String::new());
    p.innesta("aggiorna.permesso", niente);
    h.run_ok();
    premi(&mut h, &tf("Riprova come amministratore ({0})", &[&1]));
    banco::si(&mut h);
    aspetta(&mut h);
    assert_eq!(banco::messaggio(&mut h).unwrap(), t("Permesso di amministratore non dato: niente aggiornato."));
    banco::ok(&mut h);
}

fn apt_finto(c: &[String]) -> (i32, String) {
    match c.first().map(String::as_str) {
        Some("apt-mark") => (0, "vlc\ngit\n".into()),
        Some("dpkg-query") => (0, "ii \tvlc\t3.0.16-1\nii \tgit\t2.39\n".into()),
        Some("apt") => (0, "vlc/stable 3.0.20-1 amd64 [upgradable from: 3.0.16-1]\n".into()),
        // la prova a vuoto della disinstallazione: se ne va anche un pacchetto che dipende da vlc
        Some("apt-get") => (0, "Remv vlc-plugin-extra [3.0.16-1]\nRemv vlc [3.0.16-1]\n".into()),
        // pkexec: la password non data
        Some("pkexec") => (126, String::new()),
        _ => (0, String::new()),
    }
}

#[test]
fn apt_aggiorna_tutto_con_pkexec_e_password_non_data() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    p.innesta("processo.trova", Arc::new(|n: &str| (n == "pkexec").then(|| "/usr/bin/pkexec".into())) as TrovaFinto);
    let visti = comandi(&p, apt_finto);
    let mut h = apri(Some("apt"));
    assert_eq!(banco::sezione::<Installati>(&mut h).tab.len(), 2);
    premi(&mut h, &t("Aggiorna tutto"));
    banco::si(&mut h);
    aspetta(&mut h); // aggiornamento
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Password non data: niente aggiornato.")));
    banco::ok(&mut h);
    aspetta(&mut h); // l'elenco riletto
    let visti = visti.lock().unwrap();
    let pk = visti.iter().find(|c| c[0] == "pkexec").unwrap();
    assert!(pk[3].contains("apt-get upgrade -y"));
}

#[test]
fn winget_disinstalla_solo_gli_spuntati_nella_finestra_nera() {
    let p = Prova::nuova();
    let nere = console(&p);
    let _ = comandi(&p, winget_finto);
    let mut h = apri(Some("winget"));
    premi(&mut h, &t("Disinstalla gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Niente di spuntato.")));
    banco::ok(&mut h);
    let s = banco::sezione::<Installati>(&mut h);
    let vlc = s.tab.righe.iter().position(|r| r.valori[0] == "VLC").unwrap();
    s.tab.inverti(vlc);
    premi(&mut h, &t("Aggiorna gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Nessuno degli spuntati ha un aggiornamento.")));
    banco::ok(&mut h);
    premi(&mut h, &t("Disinstalla gli spuntati"));
    let domanda = banco::messaggio(&mut h).unwrap();
    assert!(domanda.starts_with(&tf("Disinstallare {0} programmi?", &[&1])) && domanda.contains("• VLC"), "{domanda}");
    premi(&mut h, &t("No"));
    h.run_ok();
    assert!(nere.lock().unwrap().is_empty());
    premi(&mut h, &t("Disinstalla gli spuntati"));
    banco::si(&mut h);
    let nere = nere.lock().unwrap();
    assert_eq!(nere.len(), 1);
    assert!(nere[0][2].starts_with("winget uninstall --id VideoLAN.VLC --exact"), "{:?}", nere[0]);
    assert!(!nere[0][2].contains("Git") && !nere[0][2].contains("--silent"));
    assert_eq!(banco::stato(&mut h).trim_end(), t("Disinstallazione avviata nella finestra nera."));
    // azione confermata: le spunte si tolgono, la prossima domanda non le ritrova
    assert_eq!(banco::sezione::<Installati>(&mut h).tab.spuntati(), 0);
    drop(nere);
    premi(&mut h, &t("Disinstalla gli spuntati"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Niente di spuntato.")));
}

#[test]
fn apt_disinstalla_dicendo_anche_le_dipendenze() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    p.innesta("processo.trova", Arc::new(|n: &str| (n == "pkexec").then(|| "/usr/bin/pkexec".into())) as TrovaFinto);
    let visti = comandi(&p, apt_finto);
    let mut h = apri(Some("apt"));
    let s = banco::sezione::<Installati>(&mut h);
    let vlc = s.tab.righe.iter().position(|r| r.valori[0] == "vlc").unwrap();
    s.tab.inverti(vlc);
    premi(&mut h, &t("Disinstalla gli spuntati"));
    aspetta(&mut h); // la prova a vuoto
    let domanda = banco::messaggio(&mut h).unwrap();
    let attenzione = tf("ATTENZIONE: apt toglie anche {0} pacchetti che ne hanno bisogno:", &[&1]);
    assert!(domanda.contains(&attenzione), "{domanda}");
    assert!(domanda.contains("• vlc-plugin-extra"), "{domanda}");
    banco::si(&mut h);
    aspetta(&mut h);
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Password non data: niente disinstallato.")));
    banco::ok(&mut h);
    aspetta(&mut h);
    let visti = visti.lock().unwrap();
    let prova = visti.iter().find(|c| c[0] == "apt-get").unwrap();
    assert_eq!(prova[..], ["apt-get", "-s", "remove", "--", "vlc"]);
    let pk = visti.iter().find(|c| c[0] == "pkexec").unwrap();
    assert_eq!(pk[3], "export DEBIAN_FRONTEND=noninteractive; apt-get remove -y -- vlc");
}

#[test]
fn apt_senza_pkexec_non_parte() {
    let p = Prova::nuova();
    p.innesta("pacchetti_linux.root", false);
    p.innesta("processo.trova", Arc::new(|_: &str| None) as TrovaFinto);
    let visti = comandi(&p, apt_finto);
    let mut h = apri(Some("apt"));
    // Dopo l'apertura (i caratteri restano quelli del sistema vero): sul Mac pkexec non serve mai.
    p.sistema(organizer_core::ambiente::Sistema::Linux);
    premi(&mut h, &t("Aggiorna tutto"));
    assert!(
        banco::messaggio(&mut h)
            .unwrap()
            .contains(&t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."))
    );
    banco::ok(&mut h);
    assert!(!visti.lock().unwrap().iter().any(|c| c[0] == "pkexec"));
}

#[test]
fn niente_da_aggiornare_e_sistema_non_supportato() {
    let p = Prova::nuova();
    let _ = comandi(&p, |c| match c.get(1).map(String::as_str) {
        Some("list") => (0, tabella(&[["VLC", "VideoLAN.VLC", "3.0.21", "", "winget"]])),
        _ => (0, String::new()),
    });
    let mut h = apri(Some("winget"));
    premi(&mut h, &t("Aggiorna tutto"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Nessun aggiornamento disponibile.")));
    banco::ok(&mut h);
    *banco::sezione::<Installati>(&mut h) = Installati::con(None);
    premi(&mut h, &t("Avvia ricerca"));
    let atteso =
        if ambiente::mac() { t("Serve Homebrew (brew.sh).") } else { t("Sistema non supportato: servono apt, dnf, zypper o pacman.") };
    assert_eq!(banco::stato(&mut h).trim_end(), atteso);
    premi(&mut h, &t("Aggiorna tutto"));
    assert!(banco::messaggio(&mut h).unwrap().contains(&t("Sistema non supportato.")));
    banco::ok(&mut h);
}

#[test]
fn winget_che_manca_e_un_errore_detto() {
    let p = Prova::nuova();
    p.innesta(
        "processo.esegui",
        Arc::new(|_: &[String], _: &Opzioni| Err(std::io::Error::from(std::io::ErrorKind::NotFound))) as EseguiFinto,
    );
    let mut h = apri(Some("winget"));
    assert!(banco::messaggio(&mut h).is_some());
    banco::ok(&mut h);
    assert!(banco::sezione::<Installati>(&mut h).tab.is_empty());
}

#[test]
fn i_programmi_in_automatico_hanno_la_spunta_verde() {
    let _p = organizer_core::prova::Prova::nuova();
    organizer_core::aggiorna::automatico::aggiungi(&[organizer_core::aggiorna::automatico::Voce { id: "Git.Git".into(), nome: "Git".into() }]).unwrap();
    let mut h = crate::banco::apri("Installati");
    let s = crate::banco::sezione::<Installati>(&mut h);
    s.tab.aggiungi("Git.Git".to_string(), vec!["Git".to_string()], crate::tabella::Come::default());
    s.tab.aggiungi("7zip.7zip".to_string(), vec!["7-Zip".to_string()], crate::tabella::Come::default());
    h.step();
    let s = crate::banco::sezione::<Installati>(&mut h);
    assert_eq!(s.tab.righe.iter().map(|r| r.verde).collect::<Vec<_>>(), [true, false]);
    // il nome e la spunta: tutti e due, uno a fianco all'altra sulla stessa riga, anche col nome troppo lungo
    use egui_kittest::kittest::Queryable as _;
    let detta = t(crate::tabella::AUTOMATICO);
    for nome in ["Git", "Un programma col nome cosi' lungo che nella sua colonna non ci sta per intero in nessun modo"] {
        let s = crate::banco::sezione::<Installati>(&mut h);
        s.tab.righe[0].valori[0] = nome.to_string();
        h.run_ok();
        // una sta nella legenda sopra la tabella
        let spunte = h.get_all_by_role_and_label(egui::Role::Image, &detta).map(|n| n.rect());
        let spunta = spunte.max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
        let scritta = h.get_by_role_and_label(egui::Role::Label, nome).rect();
        let sotto = h.get_by_role_and_label(egui::Role::Label, "7-Zip").rect();
        assert!(scritta.width() > 10.0 && scritta.right() <= spunta.left(), "{scritta:?} {spunta:?}");
        assert!((scritta.center().y - spunta.center().y).abs() < 4.0 && spunta.bottom() <= sotto.top() + 2.0, "{scritta:?} {spunta:?} {sotto:?}");
        assert!((scritta.left() - sotto.left()).abs() < 1.0, "allineato agli altri nomi");
    }
}

/// winget propone la versione nuova ma risponde «nessun aggiornamento adatto» (WinRAR): non e'
/// «Fatto», si conta fra i non riusciti.
#[test]
fn winget_senza_installer_adatto_non_dice_fatto() {
    use organizer_core::aggiorna::coda;
    let p = Prova::nuova();
    let _nere = console(&p);
    let _ = comandi(&p, winget_finto);
    let mut h = apri(Some("winget"));
    let finto: coda::Finto = Arc::new(|_, _| Ok(coda::GIA_AGGIORNATO));
    p.innesta("aggiorna.coda", finto);
    premi(&mut h, &t("Aggiorna tutto"));
    banco::si(&mut h);
    aspetta(&mut h);
    aspetta(&mut h);
    let stato = banco::stato(&mut h);
    assert!(stato.starts_with(&tf("Aggiornati {0} su {1}.", &[&0, &2])), "{stato}");
    let s = banco::sezione::<Installati>(&mut h);
    assert!(s.stati.lock().unwrap().values().all(|p| *p == Passo::Fallito(coda::GIA_AGGIORNATO)));
    assert!(s.da_riprovare().is_empty(), "i permessi non cambiano niente");
}
