// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della sezione «DLSS e FSR», con la finestra vera, giochi finti e niente rete.

use std::sync::{Arc, Mutex};

use egui_kittest::kittest::Queryable;
use organizer_core::ambiente::Sistema;
use organizer_core::giochi::a_mano;
use organizer_core::giochi::registro::{Finto, Registro};
use organizer_core::giochi::upscaler::finto;
use organizer_core::prova::Prova;

use super::*;
use crate::banco::{self, messaggio, ok, premi, si, usa};

/// Quattro giochi aggiunti a mano: con DLSS, Unity senza niente, con l'anti-cheat, senza niente.
fn giochi_finti(p: &Prova, sistema: Sistema) {
    p.sistema(sistema);
    p.casa(&p.d.join("casa"));
    for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME"] {
        p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
    }
    p.innesta("spazio.unita", Vec::<organizer_core::spazio::disco::Unita>::new());
    let reg: Arc<dyn Registro> = Arc::new(Finto::default());
    p.innesta("giochi.registro", reg);
    p.innesta("giochi.nvidia", false);
    finto::scaricati();
    let exe = |n: &str| a_mano::proposta(&p.file_byte(&format!("Giochi/{n}/{n}.exe"), &finto::a_64_bit()));
    a_mano::aggiungi(["Conlui", "Unito", "Vietato", "Zero"].map(exe).to_vec()).unwrap();
    p.file("Giochi/Conlui/nvngx_dlss.dll", "di NVIDIA");
    p.file_byte("Giochi/Unito/UnityPlayer.dll", &finto::programma(0x8664, 2022));
    p.file("Giochi/Vietato/libxess.dll", "");
    p.file("Giochi/Vietato/EasyAntiCheat/x.txt", "");
}

fn apri_letta(p: &Prova, sistema: Sistema) -> banco::Finestra {
    giochi_finti(p, sistema);
    let mut h = banco::apri("Upscaler");
    banco::aspetta(&mut h);
    h
}

fn righe(h: &mut banco::Finestra) -> Vec<[String; 3]> {
    banco::sezione::<Upscaler>(h).tab.righe.iter().map(|r| [0, 1, 2].map(|i| r.valori[i].clone())).collect()
}

fn scegli(h: &mut banco::Finestra, nome: &str) {
    usa::<Upscaler, _>(h, |s, _| {
        let i = s.tab.righe.iter().position(|r| r.valori[0] == nome).unwrap();
        s.tab.seleziona(i);
    });
}

fn mostra(h: &mut banco::Finestra, vista: usize) -> Vec<String> {
    usa::<Upscaler, _>(h, |s, f| {
        s.campi.metti_indice("vista", vista);
        s.elenca(f);
    });
    righe(h).into_iter().map(|r| r[0].clone()).collect()
}

#[test]
fn l_elenco_dice_dove_si_puo() {
    let p = Prova::nuova();
    let mut h = apri_letta(&p, Sistema::Windows);
    let voluti = [
        ["Conlui".into(), "DLSS".into(), t("si può mettere")],
        ["Unito".into(), t("non si vede"), t("si può, con l'aggiunta per Unity")],
        ["Vietato".into(), "XeSS".into(), t("no")],
        ["Zero".into(), t("non si vede"), t("forse")],
    ];
    assert_eq!(righe(&mut h), voluti);
    assert_eq!(mostra(&mut h, 1), ["Conlui", "Unito", "Zero"]);
    assert!(mostra(&mut h, 2).is_empty());
    // con un anti-cheat non si mette, e si dice perche'
    mostra(&mut h, 0);
    scegli(&mut h, "Vietato");
    usa::<Upscaler, _>(&mut h, Upscaler::metti);
    assert!(messaggio(&mut h).unwrap().contains("Easy Anti-Cheat"));
    ok(&mut h);
}

#[test]
fn si_mette_dopo_i_due_si_e_si_toglie() {
    let p = Prova::nuova();
    let mut h = apri_letta(&p, Sistema::Windows);
    let dxgi = p.d.join("Giochi/Conlui").join(ups::ENTRATA);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Metti OptiScaler"));
    premi(&mut h, &t("No")); // l'avviso sui giochi online
    premi(&mut h, &t("Metti OptiScaler"));
    si(&mut h);
    let domanda = messaggio(&mut h).unwrap();
    assert!(domanda.contains("Conlui.exe") && domanda.contains("DLSS") && domanda.contains("ATTENZIONE"), "{domanda}");
    assert!(!domanda.contains("GitHub"), "i file ci sono gia'");
    premi(&mut h, &t("No"));
    assert!(!dxgi.exists());
    premi(&mut h, &t("Metti OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Togli OptiScaler")));
    ok(&mut h);
    assert!(dxgi.exists());
    assert_eq!(righe(&mut h)[0], ["Conlui".to_string(), "DLSS".into(), t("messo da qui")]);
    assert_eq!(mostra(&mut h, 2), ["Conlui"]);
    // un'altra lettura dice lo stesso; il gioco tolto dall'elenco non si porta via il modo di togliere OptiScaler
    a_mano::togli(&a_mano::proposta(&p.d.join("Giochi/Conlui/Conlui.exe")).programma).unwrap();
    premi(&mut h, &t("Cerca i giochi"));
    banco::aspetta(&mut h);
    assert_eq!(righe(&mut h), [["Conlui".to_string(), t("non si vede"), t("messo da qui")]]);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Togli OptiScaler"));
    premi(&mut h, &t("No"));
    assert!(dxgi.exists());
    premi(&mut h, &t("Togli OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).is_none() && !dxgi.exists());
    let restano: Vec<_> = std::fs::read_dir(p.d.join("Giochi/Conlui")).unwrap().map(|v| v.unwrap().file_name()).collect();
    assert_eq!(restano.len(), 2, "{restano:?}");
}

/// Un gioco Unity: anche l'aggiunta. Su Linux si dice cosa scrivere, e dove: la riga di Steam vale solo per Steam.
#[test]
fn unity_su_linux() {
    let p = Prova::nuova();
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = apri_letta(&p, Sistema::Linux);
    scegli(&mut h, "Unito");
    premi(&mut h, &t("Metti OptiScaler"));
    assert!(messaggio(&mut h).unwrap().contains(&t("Il gioco non ha né DLSS né FSR, ma è fatto con Unity: metto anche UnityUpscalerBridge, che glieli aggiunge. È giovane, e in molti giochi migliora l'immagine senza renderli più veloci.")));
    si(&mut h);
    banco::aspetta(&mut h);
    let testo = messaggio(&mut h).unwrap();
    assert!(testo.contains("WINEDLLOVERRIDES") && !testo.contains("%command%"), "{testo}");
    ok(&mut h);
    let di_steam = Gioco { negozio: Negozio::Steam, ..Default::default() };
    assert!(messo(&di_steam).join("\n").contains(ups::RIGA_STEAM));
    assert!(p.d.join("Giochi/Unito/plugins/UnityUpscalerBridge.asi").exists());
    premi(&mut h, &t("Copia la riga per Steam"));
}

#[test]
fn il_programma_si_sceglie_a_mano() {
    let p = Prova::nuova();
    let mut h = apri_letta(&p, Sistema::Windows);
    let altro = p.file_byte("Giochi/Zero/dx12/vero.exe", &finto::a_64_bit());
    scegli(&mut h, "Zero");
    p.innesta("finestra.apri_file", Some(p.d.join("Giochi/Conlui/Conlui.exe")));
    premi(&mut h, &t("Scegli il programma..."));
    assert!(messaggio(&mut h).is_some(), "di un altro gioco");
    ok(&mut h);
    p.innesta("finestra.apri_file", Some(altro.clone()));
    premi(&mut h, &t("Scegli il programma..."));
    banco::aspetta(&mut h);
    let riga = banco::sezione::<Upscaler>(&mut h).tab.righe[3].valori.clone();
    assert_eq!(PathBuf::from(&riga[5]), altro.components().collect::<PathBuf>());
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    premi(&mut h, &t("Metti OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    ok(&mut h);
    assert!(altro.with_file_name(ups::ENTRATA).exists() && !p.d.join("Giochi/Zero").join(ups::ENTRATA).exists());
    // riletto tutto, il programma scelto resta quello: una riga sola, da cui si toglie
    premi(&mut h, &t("Cerca i giochi"));
    banco::aspetta(&mut h);
    let v = righe(&mut h);
    assert_eq!((v.len(), &v[3]), (4, &["Zero".to_string(), t("non si vede"), t("messo da qui")]));
}

/// Il gioco e' stato aggiornato e adesso ha un anti-cheat: si dice di togliere OptiScaler, anche se e' gia' messo.
#[test]
fn un_anticheat_arrivato_dopo_si_dice() {
    let p = Prova::nuova();
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = apri_letta(&p, Sistema::Windows);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Metti OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    ok(&mut h);
    p.file("Giochi/Conlui/BattlEye/x.txt", "");
    premi(&mut h, &t("Cerca i giochi"));
    banco::aspetta(&mut h);
    assert_eq!(righe(&mut h)[0][2], t("da togliere"));
    scegli(&mut h, "Conlui");
    h.run();
    h.get_by_label(&tf("Adesso questo gioco ha un anti-cheat ({0}): prima di giocare togli OptiScaler, rischi il ban.", &[&"BattlEye"]));
    premi(&mut h, &t("Togli OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(!p.d.join("Giochi/Conlui").join(ups::ENTRATA).exists());
}

/// Il gioco e' stato cancellato: la sua riga si puo' togliere, e di un disco staccato si dice di ricollegarlo.
#[test]
fn un_gioco_cancellato_si_dimentica() {
    let p = Prova::nuova();
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let mut h = apri_letta(&p, Sistema::Windows);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Metti OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    ok(&mut h);
    a_mano::togli(&a_mano::proposta(&p.d.join("Giochi/Conlui/Conlui.exe")).programma).unwrap();
    std::fs::rename(p.d.join("Giochi/Conlui"), p.d.join("staccato")).unwrap();
    premi(&mut h, &t("Cerca i giochi"));
    banco::aspetta(&mut h);
    assert_eq!(mostra(&mut h, 2), ["Conlui"]);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Togli OptiScaler"));
    premi(&mut h, &t("No"));
    assert_eq!(ups::messi().unwrap().len(), 1);
    premi(&mut h, &t("Togli OptiScaler"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(ups::messi().unwrap().is_empty() && mostra(&mut h, 2).is_empty());
}

/// Con una scheda NVIDIA si dice che il DLSS del gioco di solito basta.
#[test]
fn con_nvidia_si_dice_che_c_e_dlss() {
    let p = Prova::nuova();
    giochi_finti(&p, Sistema::Windows);
    let consiglio = t("Hai una scheda NVIDIA: se è una RTX il gioco può già usare il suo DLSS, che di solito si vede meglio, e questo non ti serve.");
    let sa = Sa { dlss: true, ..Default::default() };
    assert!(!domanda(&Gioco::default(), &sa, false).contains(&consiglio));
    p.innesta("giochi.nvidia", true);
    assert!(domanda(&Gioco::default(), &sa, false).contains(&consiglio));
    assert!(!domanda(&Gioco::default(), &Sa { fsr: true, ..Default::default() }, false).contains(&consiglio));
}

/// ANR: si spiega che non e' libero, si mette dopo il si' (dal deposito, niente rete) e si toglie.
#[test]
fn anr_si_mette_dopo_il_si_e_si_toglie() {
    let p = Prova::nuova();
    organizer_core::impostazioni::metti_generale("avviso_giochi", "1".into()).unwrap();
    let aperti: organizer_core::giochi::tempo::ApertiFinti = Arc::new(Vec::new);
    p.innesta("giochi.aperti", aperti);
    // ANR vuole una scheda NVIDIA: si mette prima che l'elenco si legga di nuovo
    giochi_finti(&p, Sistema::Windows);
    p.innesta("giochi.nvidia", true);
    let mut h = banco::apri("Upscaler");
    banco::aspetta(&mut h);
    p.innesta("giochi.impronte", finto::anr_scaricato());
    let dll = p.d.join("Giochi/Conlui").join(anr::ENTRATA);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Metti ANR"));
    let domanda = messaggio(&mut h).unwrap();
    assert!(domanda.contains("NON è software libero") || domanda.contains(&t("ANR di Apex Compute è gratis ma NON è software libero: non ha nessuna licenza pubblicata. Master Organizer non lo ha controllato dentro e non l'ha mai provato in un gioco vero.")), "{domanda}");
    premi(&mut h, &t("No"));
    assert!(!dll.exists());
    premi(&mut h, &t("Metti ANR"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).unwrap().contains(&t("Togli ANR")));
    ok(&mut h);
    assert!(dll.exists());
    let riga = banco::sezione::<Upscaler>(&mut h).tab.righe[0].valori.clone();
    assert_eq!((riga[2].clone(), riga[3].clone()), (t("no"), t("messo da qui")));
    assert_eq!(mostra(&mut h, 2), ["Conlui"]);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Togli ANR"));
    si(&mut h);
    banco::aspetta(&mut h);
    assert!(messaggio(&mut h).is_none() && !dll.exists());
}

/// La cartella si apre col programma del sistema.
#[test]
fn si_apre_la_cartella_del_programma() {
    let p = Prova::nuova();
    let aperte = Arc::new(Mutex::new(Vec::new()));
    let a = aperte.clone();
    let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
        a.lock().unwrap().push(x.to_path_buf());
        Ok(())
    });
    p.innesta("processo.apri", finto);
    let mut h = apri_letta(&p, Sistema::Windows);
    scegli(&mut h, "Conlui");
    premi(&mut h, &t("Apri la cartella"));
    assert_eq!(*aperte.lock().unwrap(), [p.d.join("Giochi").join("Conlui")]);
}
