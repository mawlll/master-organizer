// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi di OptiScaler con giochi, archivi e rete finti: niente si scarica e niente parte davvero.

use std::sync::{Arc, Mutex};

use super::*;
use crate::ambiente::Sistema;
use crate::giochi::Negozio;
use crate::prova::Prova;
use crate::rete::{ErroreRete, ScaricaFinto};

fn pronto(p: &Prova) {
    p.sistema(Sistema::Windows);
    p.casa(&p.d.join("casa"));
    p.innesta("giochi.nvidia", false);
}

fn gioco(p: &Prova, nome: &str) -> Gioco {
    Gioco { nome: nome.into(), cartella: p.d.join("Giochi").join(nome), ..Default::default() }
}

/// Tutto quello che c'e' in una cartella: percorso e contenuto.
fn foto(d: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    for passo in crate::sicuro::cammina(d, false, None) {
        let qui = |f: &Path| f.strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/");
        v.extend(passo.file.iter().map(|f| (qui(&passo.cartella.join(f)), fs::read(passo.cartella.join(f)).unwrap())));
        v.push((format!("{}/", qui(&passo.cartella)), Vec::new()));
    }
    v.sort();
    v
}

fn nomi(d: &Path) -> Vec<String> {
    foto(d).into_iter().map(|(n, _)| n).collect()
}

fn metti_senza_avanzare(sa: &Sa, unity: bool) -> Esito<()> {
    metti(&Gioco { nome: "Prova".into(), ..Default::default() }, sa, unity, &Ferma::nuovo(), &|_, _| {})
}

fn guarda_adesso(g: &Gioco) -> Sa {
    guarda(g, &Ferma::nuovo())
}

/// Un gioco DirectX 12 con DLSS.
fn con_dlss(p: &Prova) -> Gioco {
    p.file_byte("Giochi/Drago/bin/x64/drago.exe", &finto::a_64_bit());
    p.file("Giochi/Drago/bin/x64/nvngx_dlss.dll", "di NVIDIA");
    gioco(p, "Drago")
}

#[test]
fn cosa_sa_fare_un_gioco() {
    let p = Prova::nuova();
    pronto(&p);
    let sa = guarda_adesso(&con_dlss(&p));
    assert_eq!((sa.elenco(), sa.unity, sa.messo), (vec!["DLSS"], false, Messo::No));
    assert!(sa.programma.unwrap().ends_with("bin/x64/drago.exe"));
    // Unreal: il programma vero sta in fondo, e quello del motore non e' il gioco
    p.file_byte("Giochi/Nave/Nave.exe", &finto::a_64_bit());
    p.file_byte("Giochi/Nave/Engine/Binaries/Win64/Altro-Win64-Shipping.exe", &finto::a_64_bit());
    p.file_byte("Giochi/Nave/Progetto/Binaries/Win64/Progetto-Win64-Shipping.exe", &finto::a_64_bit());
    p.file("Giochi/Nave/Engine/Plugins/DLSS/Win64/nvngx_dlssg.DLL", "");
    p.file("Giochi/Nave/Progetto/Binaries/Win64/ffx_fsr2_api_x64.dll", "");
    p.file("Giochi/Nave/Progetto/Binaries/Win64/libxess.dll", "");
    let sa = guarda_adesso(&gioco(&p, "Nave"));
    assert_eq!(sa.elenco(), ["DLSS Frame Generation", "FSR", "XeSS"]);
    assert!(sa.programma.unwrap().ends_with("Progetto-Win64-Shipping.exe"));
    // Unity: dal 2019 in poi
    for (nome, anno) in [("Vecchio", 2018), ("Nuovo", 2021)] {
        p.file_byte(&format!("Giochi/{nome}/{nome}.exe"), &finto::a_64_bit());
        p.file_byte(&format!("Giochi/{nome}/UnityPlayer.dll"), &finto::programma(0x8664, anno));
        let sa = guarda_adesso(&gioco(&p, nome));
        assert_eq!((sa.unity, sa.qualcosa()), (anno == 2021, false), "{nome}");
    }
    // uno che non c'e' piu'
    assert_eq!(guarda_adesso(&Gioco { stato: Stato::Manca, ..con_dlss(&p) }), Sa::default());
}

/// In Download ci stanno anche i file degli altri: si guarda solo accanto al programma, e non lo si indovina.
#[test]
fn di_una_cartella_con_dentro_altro_si_guarda_solo_il_programma() {
    let p = Prova::nuova();
    pronto(&p);
    let exe = p.file_byte("Giochi/Download/uno.exe", &finto::a_64_bit());
    p.file("Giochi/Download/altro/nvngx_dlss.dll", "");
    p.file("Giochi/Download/libxess.dll", "");
    let g = Gioco { mista: true, programma: Some(exe.clone()), negozio: Negozio::AMano, ..gioco(&p, "Download") };
    let sa = guarda_adesso(&g);
    assert_eq!((sa.elenco(), sa.programma), (vec!["XeSS"], Some(exe)));
    assert_eq!(guarda_adesso(&Gioco { programma: None, ..g }).programma, None);
}

#[test]
fn si_mette_e_si_toglie_senza_lasciare_traccia() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    let prima = foto(&g.cartella);
    let sa = guarda_adesso(&g);
    assert_eq!(perche_no(&[], &sa), None);
    metti_senza_avanzare(&sa, false).unwrap();
    let d = g.cartella.join("bin").join("x64");
    let voluti = ["OptiScaler.ini", "OptiScaler.organizer.json", "amd_fidelityfx_dx12.dll", "drago.exe", "dxgi.dll", "fakenvapi.dll", "fakenvapi.ini", "nvngx_dlss.dll"];
    let mut visti: Vec<String> = fs::read_dir(&d).unwrap().map(|v| v.unwrap().file_name().to_string_lossy().into_owned()).collect();
    visti.sort();
    assert_eq!(visti, voluti);
    let ini = fs::read_to_string(d.join(INI)).unwrap();
    let mut volute = finto::IMPOSTAZIONI.to_string();
    for (chiave, valore) in [("\nDx12Upscaler=", "fsr31"), ("FsrAgilitySDKUpgrade=", "false"), ("CheckForUpdate=", "false")] {
        volute = volute.replace(&format!("{chiave}auto"), &format!("{chiave}{valore}"));
    }
    assert_eq!(ini, volute);
    // quello che si e' messo non fa sembrare che il gioco sappia usare FSR
    let sa = guarda_adesso(&g);
    assert_eq!((sa.elenco(), sa.messo), (vec!["DLSS"], Messo::DaQui));
    assert!(perche_no(&[], &sa).is_some() && metti_senza_avanzare(&sa, false).is_err());
    // giocando OptiScaler riscrive le impostazioni e lascia un diario
    fs::write(d.join(INI), "[Upscalers]\nDx12Upscaler=fsr22\n").unwrap();
    fs::write(d.join("OptiScaler.log"), "x").unwrap();
    assert!(togli(&d).unwrap().is_empty());
    assert_eq!(foto(&g.cartella), prima);
    // un'altra copia del programma l'ha gia' tolto: non e' un errore
    assert!(messi().unwrap().is_empty() && togli(&d).unwrap().is_empty());
}

/// Il disco cambia lettera, o la libreria si sposta: il segno accanto al gioco dice ancora che e' nostro.
#[test]
fn se_il_percorso_cambia_si_toglie_lo_stesso() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    let prima = foto(&g.cartella);
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    let vecchia = messi().unwrap()[0].cartella.clone();
    fs::rename(p.d.join("Giochi"), p.d.join("Altrove")).unwrap();
    let g = Gioco { cartella: p.d.join("Altrove").join("Drago"), ..g };
    let sa = guarda_adesso(&g);
    assert_eq!((sa.elenco(), sa.messo), (vec!["DLSS"], Messo::DaQui));
    let d = g.cartella.join("bin").join("x64");
    assert_eq!(messo_quando_era_in(&d).as_deref(), Some(vecchia.as_path()));
    assert!(togli(&d).unwrap().is_empty());
    assert_eq!(foto(&g.cartella), prima);
    assert!(messi().unwrap().is_empty(), "e la voce di prima non resta appesa");
    // un segno scritto da altri non fa toccare niente che non mettiamo noi
    let furbo = |n: &str| format!("{{\"cartella\":\"x\",\"versione\":\"1\",\"file\":[[\"{n}\",\"{}\"]]}}", sha256(b"di NVIDIA"));
    for n in ["nvngx_dlss.dll", "../../nvngx_dlss.dll", "C:/x"] {
        fs::write(d.join(SEGNO), furbo(n)).unwrap();
        assert_eq!(guarda_adesso(&g).messo, Messo::No, "{n}");
        assert!(togli(&d).unwrap().is_empty() && d.join("nvngx_dlss.dll").exists());
    }
}

/// Il gioco si cancella e si rimette nello stesso posto: OptiScaler non c'e' piu', e si puo' rimettere.
#[test]
fn il_gioco_reinstallato_riparte_da_capo() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    fs::remove_dir_all(&g.cartella).unwrap();
    con_dlss(&p);
    let sa = guarda_adesso(&g);
    assert_eq!((sa.messo, perche_no(&[], &sa)), (Messo::No, None));
    metti_senza_avanzare(&sa, false).unwrap();
    let v = messi().unwrap();
    assert_eq!((v.len(), v[0].nome.as_str(), v[0].programma.as_str()), (1, "Prova", "drago.exe"));
    // e se non torna piu', dal registro si puo' togliere
    fs::remove_dir_all(&g.cartella).unwrap();
    assert!(togli(&v[0].cartella).is_err());
    dimentica(&v[0].cartella).unwrap();
    assert!(messi().unwrap().is_empty());
}

/// Interrotti mentre si scrive: il pezzo a meta' non ha ancora il nome vero, e «togli» lo leva.
#[test]
fn un_file_scritto_a_meta_non_resta() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    let prima = foto(&g.cartella);
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    let d = g.cartella.join("bin").join("x64");
    fs::remove_file(d.join(ENTRATA)).unwrap();
    fs::write(a_meta(&d.join(ENTRATA)), "MZ").unwrap();
    assert!(togli(&d).unwrap().is_empty());
    assert_eq!(foto(&g.cartella), prima);
}

/// Un gioco Unreal col programma vero chiamato come il lanciatore: conta dove sta.
#[test]
fn unreal_col_programma_chiamato_in_un_altro_modo() {
    let p = Prova::nuova();
    pronto(&p);
    p.file_byte("Giochi/Mago/Mago.exe", &finto::a_64_bit());
    p.file("Giochi/Mago/Engine/x.txt", "");
    let g = gioco(&p, "Mago");
    let sa = guarda_adesso(&g);
    assert!(sa.programma.as_ref().unwrap().ends_with("Mago/Mago.exe"));
    assert!(perche_no(&[], &sa).unwrap().contains("Binaries"), "accanto al lanciatore non serve");
    p.file_byte("Giochi/Mago/Fenice/Binaries/Win64/Mago.exe", &finto::a_64_bit());
    p.file_byte("Giochi/Mago/Fenice/Binaries/Win64/CrashReport.exe", &[finto::a_64_bit(), vec![0; 900]].concat());
    p.file_byte("Giochi/Mago/Engine/Binaries/Win64/Grosso.exe", &[finto::a_64_bit(), vec![0; 900]].concat());
    let sa = guarda_adesso(&g);
    assert!(sa.programma.as_ref().unwrap().ends_with("Fenice/Binaries/Win64/Mago.exe"));
    assert_eq!(perche_no(&[], &sa), None);
}

#[test]
fn quello_che_non_e_piu_nostro_resta() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    let d = g.cartella.join("bin").join("x64");
    // un aggiornamento del gioco porta il suo FSR
    fs::write(d.join(FSR_DLL), "di AMD, col gioco").unwrap();
    assert_eq!(togli(&d).unwrap(), [d.join(FSR_DLL)]);
    assert_eq!(fs::read_to_string(d.join(FSR_DLL)).unwrap(), "di AMD, col gioco");
    assert!(!d.join(ENTRATA).exists());
    // adesso FSR e' del gioco: si rimette tutto il resto, e quello non si tocca
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    assert_eq!(fs::read_to_string(d.join(FSR_DLL)).unwrap(), "di AMD, col gioco");
    assert!(togli(&d).unwrap().is_empty() && d.join(FSR_DLL).exists());
}

#[test]
fn unity_con_la_sua_aggiunta() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    p.innesta("giochi.nvidia", true);
    for con_cartella in [false, true] {
        let nome = if con_cartella { "Uno" } else { "Due" };
        p.file_byte(&format!("Giochi/{nome}/{nome}.exe"), &finto::a_64_bit());
        p.file_byte(&format!("Giochi/{nome}/UnityPlayer.dll"), &finto::programma(0x8664, 2022));
        if con_cartella {
            fs::create_dir(p.d.join("Giochi").join(nome).join("plugins")).unwrap();
        }
        let g = gioco(&p, nome);
        let prima = foto(&g.cartella);
        metti_senza_avanzare(&guarda_adesso(&g), true).unwrap();
        let v = nomi(&g.cartella);
        assert!(v.contains(&"plugins/UnityUpscalerBridge.asi".to_string()) && v.contains(&"plugins/UnityUpscalerBridge.ini".to_string()));
        assert!(!v.iter().any(|n| n.contains("fakenvapi")), "con una scheda NVIDIA non ci vuole");
        assert!(fs::read_to_string(g.cartella.join(INI)).unwrap().contains("LoadAsiPlugins=true"));
        assert!(togli(&g.cartella).unwrap().is_empty());
        assert_eq!(foto(&g.cartella), prima, "una cartella che c'era resta");
    }
}

#[test]
fn dove_non_si_mette() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let no = |sa: &Sa| {
        let prima = foto(&p.d.join("Giochi"));
        let perche = perche_no(&[], sa).unwrap();
        assert_eq!(metti_senza_avanzare(sa, false).unwrap_err().to_string(), perche);
        assert_eq!(foto(&p.d.join("Giochi")), prima);
        perche
    };
    assert!(no(&Sa::default()).contains(&t("Scegli il programma...")));
    p.file_byte("Giochi/Trentadue/g.exe", &finto::programma(0x14c, 1));
    assert_eq!(no(&guarda_adesso(&gioco(&p, "Trentadue"))), t("Il gioco non è a 64 bit: OptiScaler non funziona."));
    let testo = p.file("Giochi/g.txt", "non e' un programma");
    assert_eq!(no(&Sa { programma: Some(testo), ..Default::default() }), t("Questo file non è un programma per Windows."));
    // un anti-cheat: riconosciuto dall'elenco, accanto al programma, o in cima alla cartella di un gioco Unreal
    let g = con_dlss(&p);
    let sa = guarda_adesso(&g);
    let ban = |quale: &str| tf("Questo gioco ha un anti-cheat ({0}): qui non lo metto, rischieresti il ban.", &[&quale]);
    assert_eq!(perche_no(&["VAC".into()], &sa), Some(ban("VAC")));
    assert!(metti(&Gioco { anticheat: vec!["VAC".into()], ..g.clone() }, &sa, false, &Ferma::nuovo(), &|_, _| {}).is_err());
    // arrivato dopo, con un aggiornamento: si dice di togliere OptiScaler
    assert!(perche_no(&["VAC".into()], &Sa { messo: Messo::DaQui, ..sa.clone() }).unwrap().contains(&t("Adesso questo gioco ha un anti-cheat ({0}): prima di giocare togli OptiScaler, rischi il ban.").replace("{0}", "VAC")));
    fs::create_dir(g.cartella.join("EasyAntiCheat")).unwrap();
    assert_eq!(no(&sa), ban("Easy Anti-Cheat"));
    fs::remove_dir(g.cartella.join("EasyAntiCheat")).unwrap();
    let qui = g.cartella.join("bin").join("x64");
    fs::write(qui.join("MioAntiCheat.dll"), "").unwrap();
    assert_eq!(no(&sa), ban("Anti-cheat"));
    fs::remove_file(qui.join("MioAntiCheat.dll")).unwrap();
    // un altro programma ha gia' preso il posto, o OptiScaler l'ha messo qualcun altro
    fs::write(qui.join(ENTRATA), "ReShade").unwrap();
    assert!(no(&sa).contains(ENTRATA));
    fs::write(qui.join(INI), "").unwrap();
    assert_eq!(guarda_adesso(&g).messo, Messo::DaAltri);
    assert!(togli(&qui).is_err() && qui.join(ENTRATA).exists());
    fs::remove_file(qui.join(ENTRATA)).unwrap();
    fs::remove_file(qui.join(INI)).unwrap();
    // un altro dei nomi c'e' gia'
    fs::write(qui.join("fakenvapi.dll"), "di un altro").unwrap();
    assert!(metti_senza_avanzare(&sa, false).unwrap_err().to_string().contains("fakenvapi.dll"));
    assert!(!qui.join(ENTRATA).exists() && messi().unwrap().is_empty());
    p.sistema(Sistema::Mac);
    assert!(perche_no(&[], &sa).is_some());
}

/// Non si riesce a scrivere tutto: si toglie quello che si era messo. Interrotti a meta': «togli» sa cosa togliere.
/// L'elenco della finestra e' di prima: intanto Steam ha detto che il gioco ha il VAC, che nella cartella non si vede.
#[test]
fn l_anticheat_saputo_dopo_ferma_tutto() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = Gioco { id: "9999930".into(), ..con_dlss(&p) };
    let sa = guarda_adesso(&g);
    let prima = foto(&g.cartella);
    fs::create_dir_all(ambiente::cartella_dati()).unwrap();
    fs::write(ambiente::cartella_dati().join("giochi_online.json"), r#"{"per_id":{"9999930":{"gioca":"Contro","vac":true}}}"#).unwrap();
    let no = metti(&g, &sa, false, &Ferma::nuovo(), &|_, _| {}).unwrap_err().to_string();
    assert!(no.contains("VAC"), "{no}");
    assert_eq!(foto(&g.cartella), prima);
}

#[test]
fn a_meta_si_torna_indietro() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    p.file_byte("Giochi/Uno/Uno.exe", &finto::a_64_bit());
    p.file("Giochi/Uno/plugins", "un file dove servirebbe una cartella");
    let g = gioco(&p, "Uno");
    let prima = foto(&g.cartella);
    let sa = guarda_adesso(&g);
    assert!(metti_senza_avanzare(&sa, true).is_err());
    assert_eq!(foto(&g.cartella), prima);
    assert!(messi().unwrap().is_empty());
    metti_senza_avanzare(&sa, false).unwrap();
    fs::remove_file(g.cartella.join(ENTRATA)).unwrap(); // l'ultimo che si mette
    assert_eq!(guarda_adesso(&g).messo, Messo::DaQui);
    assert!(togli(&g.cartella).unwrap().is_empty());
    assert_eq!(foto(&g.cartella), prima);
}

#[test]
fn col_disco_staccato_o_l_elenco_rovinato_non_si_dimentica_niente() {
    let p = Prova::nuova();
    pronto(&p);
    finto::scaricati();
    let g = con_dlss(&p);
    metti_senza_avanzare(&guarda_adesso(&g), false).unwrap();
    let d = messi().unwrap()[0].cartella.clone();
    fs::rename(p.d.join("Giochi"), p.d.join("staccato")).unwrap();
    assert!(togli(&d).is_err());
    assert_eq!(messi().unwrap().len(), 1);
    fs::rename(p.d.join("staccato"), p.d.join("Giochi")).unwrap();
    let buono = fs::read(registro()).unwrap();
    fs::write(registro(), "[{").unwrap();
    assert!(togli(&d).is_err() && messi().is_err());
    p.file_byte("Giochi/Altro/altro.exe", &finto::a_64_bit());
    assert!(metti_senza_avanzare(&guarda_adesso(&gioco(&p, "Altro")), false).is_err());
    assert_eq!(fs::read(registro()).unwrap(), b"[{");
    assert!(!p.d.join("Giochi/Altro").join(ENTRATA).exists());
    fs::write(registro(), buono).unwrap();
    assert!(togli(&d).unwrap().is_empty());
}

/// Un archivio 7z come quello vero: dentro c'e' anche roba chiusa, che deve restare dov'e'.
fn archivio() -> Vec<u8> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let mut w = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for n in ["!! EXTRACT ALL FILES TO GAME FOLDER !!", "libxess.dll", "OptiScaler.dll", "D3D12_Optiscaler/D3D12Core.dll", "OptiScaler.ini", "amd_fidelityfx_dx12.dll", "fakenvapi.dll", "fakenvapi.ini", "setup_windows.bat"] {
        let dati = if n == INI { finto::IMPOSTAZIONI.to_string() } else { format!("dall'archivio {n}") };
        w.push_archive_entry(ArchiveEntry::new_file(n), Some(Cursor::new(dati.into_bytes()))).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn zip_unity() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for n in UNITY_FILE {
        z.start_file(format!("cartella/{n}"), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(format!("dallo zip {n}").as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// La rete finta: chi ha chiesto cosa.
fn rete(p: &Prova) -> Arc<Mutex<Vec<String>>> {
    let chiesti = Arc::new(Mutex::new(Vec::new()));
    let c = chiesti.clone();
    let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
        c.lock().unwrap().push(r.url.rsplit('/').next().unwrap().to_string());
        match r.url.as_str() {
            u if u == OPTISCALER.url => Ok(archivio()),
            u if u == FSR.url => Ok(b"FSR 3.1".to_vec()),
            u if u == UNITY.url => Ok(zip_unity()),
            _ => Err(ErroreRete::Http(404)),
        }
    });
    p.innesta("rete.scarica", finto);
    chiesti
}

#[test]
fn si_scarica_una_volta_e_si_prendono_solo_i_file_liberi() {
    let p = Prova::nuova();
    pronto(&p);
    let chiesti = rete(&p);
    let finte: HashMap<&'static str, String> =
        [(OPTISCALER.url, sha256(&archivio())), (FSR.url, sha256(b"FSR 3.1")), (UNITY.url, sha256(&zip_unity()))].into();
    p.innesta("giochi.impronte", finte);
    assert_eq!(da_scaricare(true), 70_418_897 + 6_675_664 + 306_726);
    let g = con_dlss(&p);
    metti_senza_avanzare(&guarda_adesso(&g), true).unwrap();
    let d = g.cartella.join("bin").join("x64");
    let v = nomi(&g.cartella);
    assert!(!v.iter().any(|n| n.contains("xess") || n.contains("D3D12") || n.contains(".bat")), "{v:?}");
    assert_eq!(fs::read_to_string(d.join(ENTRATA)).unwrap(), "dall'archivio OptiScaler.dll");
    assert_eq!(fs::read_to_string(d.join(FSR_DLL)).unwrap(), "FSR 3.1", "non quello dell'archivio, che non ha il sorgente");
    assert_eq!(fs::read_to_string(d.join("plugins/UnityUpscalerBridge.asi")).unwrap(), "dallo zip UnityUpscalerBridge.asi");
    assert_eq!(chiesti.lock().unwrap().len(), 3);
    // la seconda volta c'e' gia' tutto; un file rovinato nel deposito si riscarica
    assert_eq!(da_scaricare(true), 0);
    togli(&d).unwrap();
    metti_senza_avanzare(&guarda_adesso(&g), true).unwrap();
    assert_eq!(chiesti.lock().unwrap().len(), 3);
    togli(&d).unwrap();
    fs::write(deposito().join(FSR_DLL), "rovinato").unwrap();
    metti_senza_avanzare(&guarda_adesso(&g), true).unwrap();
    assert_eq!(chiesti.lock().unwrap().last().unwrap(), FSR_DLL);
    assert_eq!(fs::read_to_string(d.join(FSR_DLL)).unwrap(), "FSR 3.1");
}

#[test]
fn un_file_con_un_altra_impronta_non_si_mette() {
    let p = Prova::nuova();
    pronto(&p);
    rete(&p); // le impronte sono quelle vere: i file finti non vanno bene
    let g = con_dlss(&p);
    let prima = foto(&g.cartella);
    let e = metti_senza_avanzare(&guarda_adesso(&g), false).unwrap_err().to_string();
    assert_eq!(e, t("il file scaricato non corrisponde all'impronta: non installato"));
    assert!(foto(&g.cartella) == prima && messi().unwrap().is_empty() && !deposito().exists());
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(matches!(metti(&g, &guarda_adesso(&g), false, &ferma, &|_, _| {}), Err(Errore::Annullato)));
    assert_eq!(foto(&g.cartella), prima);
}

#[test]
fn le_impronte_di_git() {
    // `printf 'hello\n' | git hash-object --stdin`
    assert!(Impronta::Git("ce013625030ba8dba906f756967f9e9ca394464a").e_di(b"hello\n"));
    assert!(!Impronta::Git("ce013625030ba8dba906f756967f9e9ca394464a").e_di(b"hello"));
}

#[test]
fn le_impostazioni_si_cambiano_nella_loro_sezione() {
    let ini = "[Uno]\nA=1\n; A=2\n[Due]\r\n a = 3 \r\nA=4";
    assert_eq!(imposta(ini, "due", "A", "x").unwrap(), "[Uno]\nA=1\n; A=2\n[Due]\r\nA=x\r\nA=4");
    assert_eq!(imposta(ini, "Uno", "A", "x").unwrap(), "[Uno]\nA=x\n; A=2\n[Due]\r\n a = 3 \r\nA=4");
    assert_eq!(imposta(ini, "Uno", "B", "x"), None);
    assert_eq!(imposta(ini, "Tre", "A", "x"), None);
}
