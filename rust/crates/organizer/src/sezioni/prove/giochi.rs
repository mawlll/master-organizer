// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «Giochi installati», con la finestra vera e uno Steam finto in una cartella di prova.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use organizer_core::ambiente::Sistema;
use organizer_core::giochi::registro::{Finto, Ramo, Registro};
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, messaggio, premi, si, usa};

fn gioco(p: &Prova, id: u32, nome: &str, bit: u32, altro: &str) {
    p.file(
        &format!("Steam/steamapps/appmanifest_{id}.acf"),
        &format!("\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{nome}\"\n\"StateFlags\" \"{bit}\"\n\"installdir\" \"{nome}\"\n{altro}\n}}\n"),
    );
}

/// Tre giochi: uno fermo da anni, uno online con l'anti-cheat, uno sparito. E gli indirizzi aperti.
fn steam(p: &Prova) -> Arc<Mutex<Vec<PathBuf>>> {
    p.sistema(Sistema::Windows);
    p.casa(&p.d.join("casa"));
    for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA"] {
        p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
    }
    p.innesta("spazio.unita", Vec::<organizer_core::spazio::disco::Unita>::new());
    let reg = Arc::new(Finto::default());
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
    reg.testi(Ramo::Classi, "steam", &[("URL Protocol", "")]);
    let come: Arc<dyn Registro> = reg;
    p.innesta("giochi.registro", come);
    gioco(p, 9_999_910, "Vecchio", 4, "\"LastPlayed\" \"1500000000\"");
    gioco(p, 9_999_911, "Online", 4, "");
    gioco(p, 9_999_912, "Sparito", 4, "");
    let righe: String = (0..20_000).map(|i| format!("riga numero {i} di un file di gioco qualunque\r\n")).collect();
    p.file("Steam/steamapps/common/Vecchio/dati.pak", &righe);
    p.file("Steam/steamapps/common/Online/EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe", "MZ");
    let lista = Arc::new(Mutex::new(Vec::new()));
    let l = lista.clone();
    let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
        l.lock().unwrap().push(x.to_path_buf());
        Ok(())
    });
    p.innesta("processo.apri", finto);
    lista
}

fn nomi(h: &mut banco::Finestra) -> Vec<String> {
    banco::sezione::<Giochi>(h).tab.righe.iter().map(|r| r.valori[0].clone()).collect()
}

fn scegli(h: &mut banco::Finestra, nome: &str) {
    usa::<Giochi, _>(h, |s, _| {
        let i = s.tab.righe.iter().position(|r| r.valori[0] == nome).unwrap();
        s.tab.seleziona(i);
    });
}

fn mostra(h: &mut banco::Finestra, vista: usize) -> Vec<String> {
    usa::<Giochi, _>(h, |s, f| {
        s.campi.metti_indice("vista", vista);
        s.elenca(f);
    });
    nomi(h)
}

#[test]
fn l_elenco_si_legge_da_solo_e_si_filtra() {
    let p = Prova::nuova();
    let aperti = steam(&p);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    assert_eq!(nomi(&mut h), ["Online", "Sparito", "Vecchio"]);
    let righe = &banco::sezione::<Giochi>(&mut h).tab.righe;
    assert!(righe[0].valori[5 + COLONNA].contains("Easy"), "{:?}", righe[0].valori);
    assert_eq!((righe[1].tag, &righe[1].valori[7 + COLONNA]), (Tag::Problema, &t("la cartella non c'è")));
    assert_eq!(righe[2].valori[5 + COLONNA], t("non riconosciuto"));
    assert_eq!(mostra(&mut h, 1), ["Online"]);
    assert_eq!(mostra(&mut h, 2), ["Vecchio"]);
    assert_eq!(mostra(&mut h, 3), ["Sparito"]);
    mostra(&mut h, 0);
    // si avvia dal negozio; disinstallare chiede prima, e con «No» non parte niente
    scegli(&mut h, "Vecchio");
    premi(&mut h, &t("Avvia"));
    premi(&mut h, &t("Disinstalla dal negozio"));
    assert!(messaggio(&mut h).unwrap().contains("Vecchio"));
    premi(&mut h, &t("No"));
    let visti = || aperti.lock().unwrap().iter().map(|x| x.display().to_string()).collect::<Vec<_>>();
    assert_eq!(visti(), ["steam://rungameid/9999910"]);
    premi(&mut h, &t("Disinstalla dal negozio"));
    si(&mut h);
    assert_eq!(visti(), ["steam://rungameid/9999910", "steam://uninstall/9999910"]);
    assert!(p.d.join("Steam/steamapps/common/Vecchio/dati.pak").exists(), "i file li toglie il negozio");
}

#[cfg(windows)]
#[test]
fn si_comprime_solo_dopo_i_due_si() {
    let p = Prova::nuova();
    steam(&p);
    let dati = p.d.join("Steam/steamapps/common/Vecchio/dati.pak");
    let prima = std::fs::read(&dati).unwrap();
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    scegli(&mut h, "Vecchio");
    premi(&mut h, &t("Comprimi la cartella"));
    premi(&mut h, &t("No"));
    assert!(!avviso_giochi::accettato() && !h.state_mut().app().finestra.occupato());
    premi(&mut h, &t("Comprimi la cartella"));
    si(&mut h);
    banco::aspetta(&mut h);
    // la stima, e il secondo si'
    let domanda = messaggio(&mut h).unwrap();
    assert!(domanda.contains("Vecchio") && domanda.contains(&t("Non ho riconosciuto un anti-cheat, ma potrebbe esserci: se è un gioco online, meglio di no.")));
    premi(&mut h, &t("No"));
    assert!(messaggio(&mut h).is_none());
    premi(&mut h, &t("Comprimi la cartella"));
    banco::aspetta(&mut h);
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Togli la compressione")));
    banco::ok(&mut h);
    assert!(std::fs::read(&dati).unwrap() == prima, "chi legge vede lo stesso file");
    // una seconda volta non c'e' altro da guadagnare
    premi(&mut h, &t("Comprimi la cartella"));
    banco::aspetta(&mut h);
    assert_eq!(messaggio(&mut h).unwrap(), tf("«{0}» è già compresso: non c'è altro da guadagnare.", &[&"Vecchio"]));
    banco::ok(&mut h);
    // la colonna: prima, vero dopo la compressione, stimato dopo averla tolta
    let colonne = |h: &mut banco::Finestra, nome: &str| {
        let r = banco::sezione::<Giochi>(h).tab.righe.iter().find(|r| r.valori[0] == nome).unwrap().valori.clone();
        (r[2].clone(), r[COMPRESSO].clone())
    };
    let (spazio, compresso) = colonne(&mut h, "Vecchio");
    assert!(!compresso.is_empty() && compresso != spazio && !compresso.starts_with("circa"), "{spazio} {compresso}");
    premi(&mut h, &t("Analizza la compressione"));
    banco::aspetta(&mut h);
    assert_eq!(colonne(&mut h, "Vecchio"), (spazio.clone(), compresso.clone()), "la stessa cosa, contata o guardata");
    assert_eq!((colonne(&mut h, "Online").1, colonne(&mut h, "Sparito").1), (t("non conviene"), String::new()));
    let verdi = |h: &mut banco::Finestra| banco::sezione::<Giochi>(h).tab.righe.iter().filter(|r| r.nome_verde.is_some()).map(|r| r.valori[0].clone()).collect::<Vec<_>>();
    assert_eq!(verdi(&mut h), ["Vecchio"]);
    assert_eq!((mostra(&mut h, 5), mostra(&mut h, 6).len()), (vec!["Vecchio".to_string()], 0));
    mostra(&mut h, 0);
    usa::<Giochi, _>(&mut h, Giochi::leggi);
    banco::aspetta(&mut h);
    assert_eq!(colonne(&mut h, "Vecchio"), (spazio.clone(), compresso), "riletto l'elenco si vede ancora");
    assert_eq!(colonne(&mut h, "Online").1, t("non conviene"));
    // chiuso e riaperto si sa ancora, e chiedere di comprimerlo risponde senza rileggerlo
    drop(h);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    assert_eq!(colonne(&mut h, "Online").1, t("non conviene"));
    premi(&mut h, &t("Analizza la compressione"));
    banco::aspetta(&mut h);
    let detto = h.state_mut().app().finestra.testo_stato().to_string();
    assert!(detto.ends_with(&analizzati::non_riguardati(2).unwrap()), "{detto}");
    scegli(&mut h, "Vecchio");
    premi(&mut h, &t("Togli la compressione"));
    banco::aspetta(&mut h);
    banco::ok(&mut h);
    let (prima_, circa) = colonne(&mut h, "Vecchio");
    assert!(verdi(&mut h).is_empty(), "tolta la compressione torna del colore di prima");
    assert!(prima_ == spazio && circa.starts_with("circa"), "{circa}");
    assert_eq!(mostra(&mut h, 6), ["Vecchio"]);
    mostra(&mut h, 0);
    scegli(&mut h, "Vecchio");
    premi(&mut h, &t("Togli la compressione"));
    banco::aspetta(&mut h);
    assert_eq!(messaggio(&mut h).unwrap(), t("In questa cartella non c'è niente di compresso."));
    assert!(std::fs::read(&dati).unwrap() == prima);
}

/// Il negozio comincia un aggiornamento dopo che l'elenco e' stato fatto: non si comprime.
#[cfg(windows)]
#[test]
fn un_gioco_che_si_sta_aggiornando_non_si_comprime() {
    let p = Prova::nuova();
    steam(&p);
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    scegli(&mut h, "Vecchio");
    gioco(&p, 9_999_910, "Vecchio", 1026, "");
    premi(&mut h, &t("Comprimi la cartella"));
    banco::aspetta(&mut h);
    let non_pronto = t("Il gioco non è pronto: lascia che il negozio finisca di scaricarlo o aggiornarlo, poi riprova.");
    assert!(messaggio(&mut h).unwrap().contains(&non_pronto));
    banco::ok(&mut h);
    // la compressione non si toglie mentre il negozio ci scrive
    premi(&mut h, &t("Togli la compressione"));
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Il negozio sta scaricando o aggiornando questo gioco: lascialo finire, poi riprova.")));
    banco::ok(&mut h);
    // comincia mentre la domanda e' aperta: il si' arriva tardi
    gioco(&p, 9_999_910, "Vecchio", 4, "");
    premi(&mut h, &t("Comprimi la cartella"));
    banco::aspetta(&mut h);
    let dati = p.d.join("Steam/steamapps/common/Vecchio");
    assert!(messaggio(&mut h).unwrap().contains(&dati.components().collect::<std::path::PathBuf>().display().to_string()), "si dice quale cartella");
    gioco(&p, 9_999_910, "Vecchio", 1026, "");
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&non_pronto));
}

/// Un gioco aggiunto a mano in Heroic puo' stare in Download: la sua cartella non si tocca.
#[test]
fn la_cartella_di_un_gioco_aggiunto_a_mano_non_si_tocca() {
    let p = Prova::nuova();
    steam(&p);
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let exe = p.file("Download/gioco.exe", "MZ").display().to_string().replace('\\', "\\\\");
    p.file("vuota/heroic/sideload_apps/library.json", &format!("{{\"games\":[{{\"app_name\":\"m1\",\"title\":\"A mano\",\"install\":{{\"executable\":\"{exe}\"}}}}]}}"));
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    scegli(&mut h, "A mano");
    for tocca in [Giochi::comprimi, Giochi::decomprimi] {
        usa::<Giochi, _>(&mut h, tocca);
        assert!(!h.state_mut().app().finestra.occupato());
        assert!(messaggio(&mut h).unwrap().contains("A mano"));
        banco::ok(&mut h);
    }
}

fn campo(h: &mut banco::Finestra, nome: &str) -> String {
    banco::sezione::<Giochi>(h).campi.testo(nome)
}

/// Un gioco senza negozio: si sceglie il programma, si conferma, parte da qui e si toglie dall'elenco.
#[test]
fn un_gioco_senza_negozio_si_aggiunge_parte_e_si_toglie() {
    let p = Prova::nuova();
    let aperti = steam(&p);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    let exe = p.file("Roba/Perla/bin/perla.exe", "MZ");
    p.innesta("finestra.apri_file", None::<PathBuf>);
    premi(&mut h, &t("Aggiungi un gioco..."));
    assert!(banco::sezione::<Giochi>(&mut h).nuovo.is_none(), "annullato");
    p.innesta("finestra.apri_file", Some(exe.clone()));
    premi(&mut h, &t("Aggiungi un gioco..."));
    assert_eq!((campo(&mut h, "nome"), PathBuf::from(campo(&mut h, "cartella"))), ("Perla".into(), p.d.join("Roba").join("Perla")));
    // senza nome, o con una cartella che non lo contiene, non si aggiunge
    for (nome, cartella) in [("", p.d.join("Roba")), ("Perla", p.d.join("Steam"))] {
        usa::<Giochi, _>(&mut h, |s, _| {
            s.campi.metti_testo("nome", nome);
            s.campi.metti_testo("cartella", &cartella.display().to_string());
        });
        premi(&mut h, &t("Aggiungi"));
        assert!(messaggio(&mut h).is_some());
        banco::ok(&mut h);
        assert_eq!(nomi(&mut h).len(), 3);
    }
    usa::<Giochi, _>(&mut h, |s, _| {
        s.campi.metti_testo("nome", "Perla nera");
        s.campi.metti_testo("cartella", &p.d.join("Roba").join("Perla").display().to_string());
    });
    premi(&mut h, &t("Aggiungi"));
    banco::aspetta(&mut h);
    assert_eq!(nomi(&mut h), ["Online", "Perla nera", "Sparito", "Vecchio"]);
    scegli(&mut h, "Perla nera");
    let riga = |h: &mut banco::Finestra| banco::sezione::<Giochi>(h).tab.righe[1].valori.clone();
    assert_eq!((riga(&mut h)[1].clone(), riga(&mut h)[ULTIMA].clone()), (t("aggiunto a mano"), String::new()));
    premi(&mut h, &t("Avvia"));
    banco::aspetta(&mut h);
    assert_eq!(*aperti.lock().unwrap(), [exe.components().collect::<PathBuf>()]);
    assert_eq!(riga(&mut h)[ULTIMA], giorno(Some(chrono::Utc::now().timestamp())));
    // lo stesso programma due volte
    p.innesta("finestra.apri_file", Some(exe.components().collect::<PathBuf>()));
    premi(&mut h, &t("Aggiungi un gioco..."));
    assert_eq!(messaggio(&mut h).unwrap(), tf("«{0}» è già nell'elenco.", &[&"Perla nera"]));
    banco::ok(&mut h);
    // si toglie dall'elenco, non dal computer; un gioco di un negozio invece non si toglie
    scegli(&mut h, "Perla nera");
    premi(&mut h, &t("Togli dall'elenco"));
    premi(&mut h, &t("No"));
    premi(&mut h, &t("Togli dall'elenco"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert_eq!(nomi(&mut h), ["Online", "Sparito", "Vecchio"]);
    assert!(exe.exists());
    scegli(&mut h, "Vecchio");
    usa::<Giochi, _>(&mut h, Giochi::togli_dall_elenco);
    assert!(messaggio(&mut h).is_none());
}

/// Con chi si gioca lo dice Steam, dopo il si'; i giochi con un anti-cheat si vedono, e si dice cosa vuol dire.
#[test]
fn quali_si_giocano_online() {
    use organizer_core::rete::{ErroreRete, Richiesta, ScaricaFinto};
    let p = Prova::nuova();
    steam(&p);
    let chiesti = Arc::new(Mutex::new(Vec::new()));
    let c = chiesti.clone();
    let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
        c.lock().unwrap().push(r.url.clone());
        if !r.url.contains("GetItems") {
            return Err(ErroreRete::Http(500));
        }
        let voce = |id: u32, quali: &str| format!("{{\"appid\":{id},\"success\":1,\"categories\":{{\"supported_player_categoryids\":[{quali}]}}}}");
        Ok(format!("{{\"response\":{{\"store_items\":[{},{}]}}}}", voce(9_999_910, "2,1,36"), voce(9_999_911, "1")).into_bytes())
    });
    p.innesta("rete.scarica", finto);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    let righe = |h: &mut banco::Finestra| -> Vec<(String, String, Tag)> {
        banco::sezione::<Giochi>(h).tab.righe.iter().map(|r| (r.valori[0].clone(), r.valori[6 + COLONNA].clone(), r.tag)).collect()
    };
    let non_si_sa = t("non si sa");
    assert!(righe(&mut h).iter().all(|r| r.1 == non_si_sa));
    assert_eq!(righe(&mut h)[0].2, Tag::Attenzione, "«Online» ha Easy Anti-Cheat");
    premi(&mut h, &t("Controlla online"));
    premi(&mut h, &t("No"));
    assert!(chiesti.lock().unwrap().is_empty());
    premi(&mut h, &t("Controlla online"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains("GitHub"), "l'elenco non e' arrivato, e si dice");
    banco::ok(&mut h);
    banco::aspetta(&mut h);
    let voluti = [("Online", t("sì"), Tag::Attenzione), ("Sparito", non_si_sa, Tag::Problema), ("Vecchio", t("contro altri"), Tag::Nessuno)];
    assert_eq!(righe(&mut h), voluti.map(|(a, b, c)| (a.to_string(), b, c)));
    usa::<Giochi, _>(&mut h, |s, f| {
        s.campi.metti_indice("vista", 4);
        s.elenca(f);
    });
    assert_eq!(nomi(&mut h), ["Online", "Vecchio"]);
    // chi Steam non conosce si vede se ha un anti-cheat
    usa::<Giochi, _>(&mut h, |s, f| {
        s.letti.as_mut().unwrap().giochi.iter_mut().for_each(|g| g.online = None);
        s.elenca(f);
    });
    assert_eq!(nomi(&mut h), ["Online"]);
    usa::<Giochi, _>(&mut h, |s, f| {
        s.letti = Some(giochi::trova());
        s.letti.as_mut().unwrap().giochi.iter_mut().for_each(|g| giochi::completa(g, &organizer_core::base::Ferma::nuovo()));
        s.elenca(f);
    });
    let nota = |h: &mut banco::Finestra, nome: &str| {
        scegli(h, nome);
        nota_anticheat(banco::sezione::<Giochi>(h).scelto().unwrap()).unwrap()
    };
    assert!(nota(&mut h, "Online").contains("Easy Anti-Cheat"));
    assert_eq!(nota(&mut h, "Vecchio"), t("Si gioca online: un anti-cheat può esserci anche se qui non lo riconosco. Non usare macro, mod o file cambiati."));
}

/// Il programma sparito di una mod non blocca il gioco di Steam che la contiene, e si dice cosa manca davvero.
#[test]
fn una_mod_tolta_non_blocca_il_gioco() {
    let p = Prova::nuova();
    steam(&p);
    let exe = p.file("Steam/steamapps/common/Vecchio/mod.exe", "MZ");
    organizer_core::giochi::a_mano::aggiungi(vec![organizer_core::giochi::a_mano::proposta(&exe)]).unwrap();
    std::fs::remove_file(&exe).unwrap();
    let v = giochi::trova().giochi;
    let del_negozio = v.iter().find(|g| g.nome == "Vecchio" && g.negozio == Negozio::Steam).unwrap();
    assert!(organizer_core::giochi::comprimi::si_puo_comprimere(&del_negozio.cartella).is_ok());
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    let stati: Vec<String> = banco::sezione::<Giochi>(&mut h).tab.righe.iter().filter(|r| r.valori[0] == "Vecchio").map(|r| r.valori[7 + COLONNA].clone()).collect();
    assert!(stati.contains(&t("il programma non c'è più")) && !stati.contains(&t("la cartella non c'è")), "{stati:?}");
}

#[test]
fn i_giochi_di_una_cartella_si_aggiungono_dopo_il_si() {
    let p = Prova::nuova();
    steam(&p);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    p.innesta("finestra.scegli_cartella", Some(p.d.join("Roba")));
    p.file("Roba/Musica/brano.mp3", "x");
    premi(&mut h, &t("Cerca in una cartella..."));
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Aggiungi un gioco...")));
    banco::ok(&mut h);
    p.file("Roba/Alfa/alfa.exe", "MZ");
    p.file("Roba/Beta/beta.exe", "MZ");
    premi(&mut h, &t("Cerca in una cartella..."));
    banco::aspetta(&mut h);
    let domanda = messaggio(&mut h).unwrap();
    assert!(domanda.contains("Alfa: alfa.exe") && domanda.contains("Beta: beta.exe"), "{domanda}");
    premi(&mut h, &t("No"));
    assert_eq!(nomi(&mut h).len(), 3);
    premi(&mut h, &t("Cerca in una cartella..."));
    banco::aspetta(&mut h);
    si(&mut h);
    banco::aspetta(&mut h);
    assert_eq!(nomi(&mut h), ["Alfa", "Beta", "Online", "Sparito", "Vecchio"]);
}

#[test]
fn le_ore_si_scrivono_a_mano_e_poi_si_contano() {
    let p = Prova::nuova();
    steam(&p);
    let exe = p.file("Steam/steamapps/common/Vecchio/vecchio.exe", "x");
    let finti: tempo::ApertiFinti = Arc::new(move || vec![exe.clone()]);
    p.innesta("giochi.aperti", finti);
    p.innesta("giochi.ogni", std::time::Duration::from_millis(1_050));
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    let riga = |h: &mut banco::Finestra| banco::sezione::<Giochi>(h).tab.righe.iter().find(|r| r.valori[0] == "Vecchio").unwrap().valori.clone();
    assert_eq!(riga(&mut h)[TEMPO], "");
    // i minuti oltre 59 non passano; le ore vuote valgono zero
    scegli(&mut h, "Vecchio");
    premi(&mut h, &t("Scrivi le ore..."));
    let scrivi = |h: &mut banco::Finestra, ore: &str, minuti: &str| {
        usa::<Giochi, _>(h, |s, _| {
            s.campi.metti_testo("ore", ore);
            s.campi.metti_testo("minuti", minuti);
        });
        premi(h, &t("Salva"));
    };
    scrivi(&mut h, "12", "75");
    assert!(messaggio(&mut h).is_some());
    banco::ok(&mut h);
    scrivi(&mut h, "12", "30");
    assert!(messaggio(&mut h).is_none() && banco::sezione::<Giochi>(&mut h).ore.is_none());
    assert_eq!(riga(&mut h)[TEMPO], tf("{0} h {1} min", &[&12, &30]));
    // si conta solo dopo il si'
    usa::<Giochi, _>(&mut h, |s, f| s.conta_ore(true, f));
    premi(&mut h, &t("No"));
    assert!(tempo::scelta().unwrap().is_none() && !banco::sezione::<Giochi>(&mut h).automazione_attiva());
    usa::<Giochi, _>(&mut h, |s, f| s.conta_ore(true, f));
    si(&mut h);
    assert!(tempo::scelta().unwrap() == Some(true) && banco::sezione::<Giochi>(&mut h).automazione_attiva());
    let oggi = giorno(Some(chrono::Utc::now().timestamp()));
    let limite = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while riga(&mut h)[ULTIMA] != oggi && std::time::Instant::now() < limite {
        std::thread::sleep(std::time::Duration::from_millis(100));
        h.run_ok();
    }
    assert_eq!(riga(&mut h)[ULTIMA], oggi, "la tabella si aggiorna da sola");
    usa::<Giochi, _>(&mut h, |s, f| s.conta_ore(false, f));
    assert!(!banco::sezione::<Giochi>(&mut h).automazione_attiva());
    // una finestra nuova riprende la scelta scritta
    tempo::conta(true).unwrap();
    drop(h);
    let mut h = banco::apri("Giochi");
    assert!(banco::sezione::<Giochi>(&mut h).automazione_attiva());
}

/// Chi non ha scelto niente viene contato, e con un gioco da contare la finestra chiusa resta accanto all'orologio.
#[test]
fn le_ore_si_contano_da_sole() {
    let p = Prova::nuova();
    p.innesta("giochi.ogni", std::time::Duration::from_millis(200));
    steam(&p);
    let (qui, via) = (p.d.join("Steam/steamapps"), p.d.join("Steam/via"));
    std::fs::rename(&qui, &via).unwrap();
    let aspetta = |h: &mut banco::Finestra| {
        let limite = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while !banco::sezione::<Giochi>(h).automazione_attiva() && std::time::Instant::now() < limite {
            std::thread::sleep(std::time::Duration::from_millis(50));
            h.run_ok();
        }
        banco::sezione::<Giochi>(h).automazione_attiva()
    };
    let da_sola = |h: &mut banco::Finestra| {
        usa::<Giochi, _>(h, |s, _| {
            (s.di_base, s.conta, s.contatore) = (true, None, None);
            s.segui_ore();
        });
    };
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    da_sola(&mut h);
    assert!(!aspetta(&mut h), "senza giochi non resta aperto");
    assert!(banco::sezione::<Giochi>(&mut h).contatore.is_some());
    std::fs::rename(&via, &qui).unwrap();
    da_sola(&mut h);
    assert!(aspetta(&mut h));
    // all'accensione del computer si sa gia', prima di aver cercato
    da_sola(&mut h);
    assert!(banco::sezione::<Giochi>(&mut h).automazione_attiva() && tempo::scelta().unwrap().is_none());
    usa::<Giochi, _>(&mut h, |s, f| s.conta_ore(false, f));
    da_sola(&mut h);
    let s = banco::sezione::<Giochi>(&mut h);
    assert!(!s.automazione_attiva() && s.contatore.is_none(), "spento dall'utente resta spento");
}

/// La spunta: si chiede, si ricorda, e chi toglie la compressione non la ritrova al prossimo aggiornamento.
#[cfg(windows)]
#[test]
fn la_spunta_per_tenerlo_compresso() {
    let p = Prova::nuova();
    steam(&p);
    p.innesta("giochi.aperti", Arc::new(Vec::new) as tempo::ApertiFinti);
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    scegli(&mut h, "Vecchio");
    let quanti = || compressi::tenuti().unwrap().len();
    usa::<Giochi, _>(&mut h, |s, f| s.tieni_compresso(true, f));
    si(&mut h); // l'avviso sui giochi online
    premi(&mut h, &t("No"));
    assert_eq!(quanti(), 0);
    usa::<Giochi, _>(&mut h, |s, f| {
        s.tieni_compresso(true, f);
        // un avviso rimasto aperto (la scheda video persa) non ferma il lavoro
        f.avviso("Avviso", "nessuno lo chiude");
    });
    si(&mut h);
    assert!(quanti() == 1 && banco::sezione::<Giochi>(&mut h).automazione_attiva(), "chiusa la finestra si resta aperti");
    let pak = p.d.join("Steam/steamapps/common/Vecchio");
    let limite = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while comprimi::esamina(&pak, &organizer_core::base::Ferma::nuovo()).unwrap().gia == 0 && std::time::Instant::now() < limite {
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.run_ok();
    }
    banco::aspetta(&mut h);
    assert_eq!(comprimi::esamina(&pak, &organizer_core::base::Ferma::nuovo()).unwrap().gia, 1, "si comprime da solo");
    usa::<Giochi, _>(&mut h, |_, f| f.rispondi(true));
    usa::<Giochi, _>(&mut h, Giochi::decomprimi);
    banco::aspetta(&mut h);
    assert!(quanti() == 0 && !banco::sezione::<Giochi>(&mut h).automazione_attiva());
}

/// Il file con le ore rovinato: non si tocca, e all'accensione del computer si dice invece di chiudersi zitti.
#[test]
fn le_ore_che_non_si_leggono_si_dicono() {
    let p = Prova::nuova();
    steam(&p);
    tempo::conta(true).unwrap();
    let f = ambiente::cartella_dati().join("giochi_tempo.json");
    std::fs::write(&f, "{ rotto").unwrap();
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    let s = banco::sezione::<Giochi>(&mut h);
    assert!(s.conta.is_none() && !s.automazione_attiva() && s.non_conto.is_some() && s.letti.as_ref().unwrap().ore.is_some());
    usa::<Giochi, _>(&mut h, |s, f| s.riaccendi_da_sistema(f));
    assert!(messaggio(&mut h).unwrap().contains("giochi_tempo.json"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ rotto");
    // tornato buono, si riprende
    std::fs::write(&f, "{\"conta\": true}").unwrap();
    usa::<Giochi, _>(&mut h, |s, _| {
        s.riprova = None;
        s.segui_ore();
    });
    assert!(banco::sezione::<Giochi>(&mut h).automazione_attiva());
}

#[test]
fn scskiller_si_propone_e_prima_si_dice_cos_e() {
    let p = Prova::nuova();
    steam(&p);
    p.ambiente("LOCALAPPDATA", Some(&p.d.join("vuota").display().to_string()));
    let mut h = banco::apri("Giochi");
    banco::aspetta(&mut h);
    if !organizer_core::giochi::scskiller::disponibile() {
        // solo per processori a 64 bit di Intel e AMD (mai sul Mac): altrove non si propone
        use egui_kittest::kittest::Queryable;
        assert!(h.query_by_role_and_label(egui::Role::Button, &t("Scarica SCSKiller")).is_none());
        return;
    }
    premi(&mut h, &t("Scarica SCSKiller"));
    let d = messaggio(&mut h).unwrap();
    assert!(d.contains("GitHub") && d.contains("120 MB") && d.contains("ban"), "{d}");
    premi(&mut h, &t("No"));
    assert!(messaggio(&mut h).is_none());
}
