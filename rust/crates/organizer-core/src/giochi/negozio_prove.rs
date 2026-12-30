// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un Dota finto (VPK, KeyValues, VBKV) e un Data Dragon finto: niente del computer vero, niente rete.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::dota::vpk;
use super::*;
use crate::ambiente::Sistema;
use crate::giochi::registro::{Dato, Finto, Ramo, Registro};
use crate::prova::Prova;
use crate::remoto::protocollo::PaginaNegozio;
use crate::rete::{ErroreRete, ScaricaFinto};

/// Un VPK versione 2 con i file dentro l'indice stesso (archivio 0x7fff).
fn vpk_finto(file: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut albero = Vec::new();
    let mut dati = Vec::new();
    let testo = |a: &mut Vec<u8>, t: &str| {
        a.extend_from_slice(t.as_bytes());
        a.push(0);
    };
    for (nome, contenuto) in file {
        let (cartella, nome) = nome.rsplit_once('/').unwrap();
        let (nome, tipo) = nome.rsplit_once('.').unwrap();
        testo(&mut albero, tipo);
        testo(&mut albero, cartella);
        testo(&mut albero, nome);
        albero.extend_from_slice(&0u32.to_le_bytes());
        albero.extend_from_slice(&0u16.to_le_bytes());
        albero.extend_from_slice(&0x7fffu16.to_le_bytes());
        albero.extend_from_slice(&u32::try_from(dati.len()).unwrap().to_le_bytes());
        albero.extend_from_slice(&u32::try_from(contenuto.len()).unwrap().to_le_bytes());
        albero.extend_from_slice(&0xffffu16.to_le_bytes());
        albero.extend_from_slice(&[0, 0]); // fine dei nomi, fine delle cartelle
        dati.extend_from_slice(contenuto);
    }
    albero.push(0);
    let mut out = Vec::new();
    for n in [0x55aa_1234, 2, u32::try_from(albero.len()).unwrap(), 0, 0, 0, 0] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend(albero);
    out.extend(dati);
    out
}

/// Una `.vtex_c` minima: testata della risorsa, blocco DATA, punti in fondo.
fn vtex(largo: u16, alto: u16, formato: u8, punti: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 40];
    data[20..22].copy_from_slice(&largo.to_le_bytes());
    data[22..24].copy_from_slice(&alto.to_le_bytes());
    data[26] = formato;
    let testata = 16 + 12 + data.len() + extra.len();
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(testata).unwrap().to_le_bytes());
    out.extend_from_slice(&[12, 0, 1, 0]);
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(b"DATA");
    out.extend_from_slice(&8u32.to_le_bytes()); // 4 byte per questo numero, 4 per la misura
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend(data);
    out.extend_from_slice(extra);
    out.extend_from_slice(punti);
    out
}

/// `herobuilds.cfg` come lo scrive il gioco.
fn herobuilds(scelte: &[(&str, &str)]) -> Vec<u8> {
    let testo = |a: &mut Vec<u8>, t: &str| {
        a.extend_from_slice(t.as_bytes());
        a.push(0);
    };
    let mut r = vec![0];
    testo(&mut r, "HeroBuildConfig");
    r.push(2); // un numero da saltare
    testo(&mut r, "version");
    r.extend_from_slice(&3u32.to_le_bytes());
    r.push(0);
    testo(&mut r, "HeroBuilds");
    for (eroe, fonte) in scelte {
        r.push(1);
        testo(&mut r, eroe);
        testo(&mut r, fonte);
    }
    r.extend_from_slice(&[8, 8, 8]);
    let mut out = b"VBKV".to_vec();
    out.extend_from_slice(&crc32fast::hash(&r).to_le_bytes());
    out.extend(r);
    out
}

fn gettoni(voci: &[(&str, &str)]) -> Vec<u8> {
    let v: String = voci.iter().map(|(k, t)| format!("\"{k}\" \"{t}\"\n")).collect();
    format!("\u{feff}\"lang\" {{ \"Language\" \"x\" \"Tokens\" {{\n{v}}} }}").into_bytes()
}

fn guida(radice: &str, titolo: &str, oggetto: &str) -> String {
    format!(
        "\"{radice}\" {{ \"Hero\" \"antimage\" \"Title\" \"{titolo}\" \"GameplayVersion\" \"7.39e\" \"ItemBuild\" {{ \"Items\" {{ \
         \"#DOTA_Item_Build_Starting_Items\" {{ \"item\" \"item_tango\" \"item\" \"item_tango\" \"item\" \"item_inventato\" }} \
         \"mia fase\u{202e}\" {{ \"item\" \"{oggetto}\" }} }} }} \
         \"AbilityBuild\" {{ \"AbilityOrder\" {{ \"2\" \"special_bonus_unique_x\" \"1\" \"antimage_blink\" \"3\" \"ignota\" \"99\" \"antimage_blink\" }} }} }}"
    )
}

/// Un Dota finto in una libreria di Steam finta.
fn dota_finto(p: &Prova) -> PathBuf {
    p.sistema(Sistema::Windows);
    p.casa(&p.d.join("casa"));
    p.ambiente("ProgramFiles(x86)", Some(&p.d.join("pf86").display().to_string()));
    let reg = Arc::new(Finto::default());
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
    let come_registro: Arc<dyn Registro> = reg;
    p.innesta("giochi.registro", come_registro);
    p.file("Steam/steamapps/appmanifest_570.acf", "\"AppState\" { \"appid\" \"570\" \"installdir\" \"dota 2 beta\" }");
    let items = "\"DOTAAbilities\" { \
        \"item_tango\" { \"ItemCost\" \"90\" } \
        \"item_broadsword\" { \"ItemCost\" \"1000\" } \
        \"item_bfury\" { \"ItemCost\" \"2400\" } \
        \"item_recipe_bfury\" { \"ItemCost\" \"400\" \"ItemRecipe\" \"1\" \"ItemResult\" \"item_bfury\" \"ItemRequirements\" { \"01\" \"item_broadsword;item_broadsword*;item_manca\" } } \
        \"item_nascosto\" { \"ItemCost\" \"1\" \"ItemPurchasable\" \"0\" } }";
    let shops = "\"dota_shops\" { \
        \"consumables\" { \"item\" \"item_tango\" \"item\" \"item_nascosto\" \"item\" \"item_boh\" } \
        \"secretshop\" { \"item\" \"item_broadsword\" } \
        \"weapons\" { \"item\" \"item_bfury\" \"item\" \"item_broadsword\" } \
        \"pregame\" { \"item\" \"item_tango\" } }";
    let giallo = vtex(8, 4, 28, &[0, 200, 255, 255].repeat(32), &[]);
    let vpk = vpk_finto(&[
        ("scripts/shops.txt", shops.into()),
        ("scripts/npc/items.txt", items.into()),
        (
            "resource/localization/abilities_english.txt",
            gettoni(&[
                ("DOTA_Tooltip_Ability_item_tango", "Tango"),
                ("DOTA_Tooltip_Ability_item_broadsword", "Broadsword"),
                ("DOTA_Tooltip_Ability_item_bfury", "Battle Fury"),
                ("DOTA_Tooltip_ability_antimage_blink", "Blink"),
            ]),
        ),
        ("resource/localization/abilities_italian.txt", gettoni(&[("DOTA_Tooltip_ability_item_bfury", "Furia")])),
        (
            "resource/localization/dota_italian.txt",
            gettoni(&[
                ("DOTA_Item_Build_Starting_Items", "Oggetti di partenza"),
                ("DOTA_Shop_Category_7", "ARMI"),
                ("DOTA_Shop_Category_Upgrades", "MIGLIORAM."),
            ]),
        ),
        ("panorama/images/items/tango_png.vtex_c", giallo),
        ("materials/altro.vmat_c", vec![0; 10]),
    ]);
    p.file_byte("Steam/steamapps/common/dota 2 beta/game/dota/pak01_dir.vpk", &vpk);
    p.file("Steam/steamapps/common/dota 2 beta/game/dota/steam.inf", "ClientVersion=7052\r\n");
    p.file("Steam/steamapps/common/dota 2 beta/game/dota/itembuilds/default_antimage.txt", &guida("itembuilds", "Base di Valve", "item_Recipe_BFury"));
    p.d.join("Steam")
}

#[test]
fn il_negozio_di_dota_ha_schede_nomi_componenti_e_icone() {
    let p = Prova::nuova();
    dota_finto(&p);
    let n = catalogo("dota2", "it-IT", 0);
    assert_eq!((n.stato.as_str(), n.versione.as_str(), n.totale), ("dati", "7052", 3));
    let schede: Vec<_> = n.categorie.iter().map(|c| (c.id.as_str(), c.nome.as_str(), c.gruppo.as_str())).collect();
    assert_eq!(schede, [("consumables", "consumables", "Basics"), ("secretshop", "secretshop", "Basics"), ("weapons", "ARMI", "MIGLIORAM.")]);
    let furia = n.oggetti.iter().find(|o| o.id == "item_bfury").unwrap();
    assert_eq!((furia.nome.as_str(), furia.costo), ("Furia", 2400));
    assert_eq!(furia.componenti, ["item_broadsword", "item_broadsword"]);
    let spada = n.oggetti.iter().find(|o| o.id == "item_broadsword").unwrap();
    assert_eq!((spada.nome.as_str(), spada.categorie.len()), ("Broadsword", 2), "nome inglese se manca l'italiano");
    assert!(catalogo("dota2", "it", 100).oggetti.is_empty() && catalogo("dota2", "it", 100).categorie.is_empty());
    assert_eq!(catalogo("dota2", "../x", 0).oggetti.iter().find(|o| o.id == "item_bfury").unwrap().nome, "Battle Fury");

    let ids: Vec<String> = ["item_tango", "item_bfury", "../../x", "item_recipe_bfury"].map(String::from).to_vec();
    let i = icone("dota2", &ids);
    assert_eq!(i.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["item_tango", "item_bfury", "item_recipe_bfury"]);
    assert!(i[0].png.starts_with("iVBORw0KGgo"), "{}", i[0].png);
    assert_eq!(i[1].png, "", "senza immagine");
}

#[test]
fn la_build_segue_la_scelta_del_giocatore() {
    let p = Prova::nuova();
    let steam = dota_finto(&p);
    // senza nessuna scelta: la base di Valve, con la ricetta riconosciuta e il nome inventato saltato
    let b = build("antimage", "it");
    assert_eq!((b.stato.as_str(), b.origine.as_str(), b.plus, b.titolo.as_str()), ("dati", "base", false, ""));
    assert_eq!(b.fasi.iter().map(|f| f.nome.as_str()).collect::<Vec<_>>(), ["Oggetti di partenza", "mia fase"]);
    assert_eq!(b.fasi[0].oggetti.len(), 2);
    let r = &b.fasi[1].oggetti[0];
    assert_eq!((r.id.as_str(), r.nome.as_str(), r.costo, r.ricetta), ("item_recipe_bfury", "Furia", 400, true));
    assert_eq!(b.abilita.iter().map(|a| (a.livello, a.nome.as_str(), a.talento)).collect::<Vec<_>>(), [(1, "Blink", false), (2, "", true)]);

    let remote = steam.join("userdata/123/570/remote");
    std::fs::create_dir_all(remote.join("cfg")).unwrap();
    std::fs::create_dir_all(remote.join("guides")).unwrap();
    std::fs::write(remote.join("guides/am_1.build"), guida("guidedata", "  La mia\u{200b} guida ", "item_broadsword")).unwrap();
    p.file("Steam/steamapps/workshop/content/570/99/1_legacy.bin", &guida("guidedata", "Di un altro", "item_broadsword"));
    p.file("Steam/userdata/segreto.build", &guida("guidedata", "fuori", "item_broadsword"));
    let scrivi = |s: &str| std::fs::write(remote.join("cfg/herobuilds.cfg"), herobuilds(&[("antimage", s)])).unwrap();
    let esito = |s: &str| {
        scrivi(s);
        let b = build("antimage", "it");
        (b.origine.clone(), b.titolo.clone(), b.plus, b.mancata)
    };
    let e = |o: &str, t: &str, plus, mancata| (o.to_string(), t.to_string(), plus, mancata);
    assert_eq!(esito("cloud: guides/am_1.build"), e("cloud", "La mia guida", false, false));
    assert_eq!(esito("workshop: 99"), e("workshop", "Di un altro", false, false));
    assert_eq!(esito("plus: antimage"), e("base", "", true, false));
    assert_eq!(esito("itembuild: antimage"), e("base", "", false, false));
    for cattivo in ["cloud: guides/../../../segreto.build", "cloud: guides/../cfg/herobuilds.cfg", "cloud: C:/x.build", "workshop: ../99", "workshop: 5"] {
        assert_eq!(esito(cattivo), e("base", "", false, true), "{cattivo}");
    }
    // il file rotto (il gioco lo sta riscrivendo): vale l'ultima lettura buona
    scrivi("workshop: 99");
    assert_eq!(build("antimage", "it").origine, "workshop");
    std::fs::write(remote.join("cfg/herobuilds.cfg"), b"VBKV\0\0\0\0rotto").unwrap();
    assert_eq!(build("antimage", "it").origine, "workshop");
    assert_eq!(build("sconosciuto", "it").stato, "manca");
    p.file("Steam/steamapps/common/dota 2 beta/game/dota/itembuilds/default_naga_siren.txt", &guida("itembuilds/default_naga_siren.txt", "x", "item_tango"));
    assert_eq!(build("naga_siren", "it").stato, "dati");
    assert_eq!(build("../antimage", "it").stato, "manca");
}

#[test]
fn senza_dota_o_con_file_rotti_non_succede_niente() {
    let p = Prova::nuova();
    let steam = dota_finto(&p);
    let vpk = steam.join("steamapps/common/dota 2 beta/game/dota/pak01_dir.vpk");
    let buono = std::fs::read(&vpk).unwrap();
    for n in [0, 5, 27, 40, buono.len() / 2] {
        std::fs::write(&vpk, &buono[..n]).unwrap();
        assert_eq!(catalogo("dota2", "it", 0).stato, "manca", "{n}");
    }
    let mut grande = buono.clone();
    grande[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    std::fs::write(&vpk, grande).unwrap();
    assert_eq!(catalogo("dota2", "it", 0).stato, "manca");
    std::fs::remove_file(&vpk).unwrap();
    assert_eq!((catalogo("dota2", "it", 0).stato.as_str(), build("antimage", "it").stato.as_str()), ("manca", "manca"));
    assert_eq!(catalogo("cs2", "it", 0).stato, "nessuno");
}

#[test]
fn le_immagini_si_decodificano_e_quelle_rotte_no() {
    // un blocco DXT5: tutto del primo colore (rosso pieno), alfa 255
    let blocco = [255, 255, 0, 0, 0, 0, 0, 0, 0x00, 0xf8, 0, 0, 0, 0, 0, 0];
    let (l, a, px) = vpk::immagine(&vtex(6, 4, 2, &blocco.repeat(2), &[])).unwrap();
    assert_eq!((l, a, &px[..4], px.len()), (6, 4, &[255, 0, 0, 255][..], 96));
    // con YCoCg l'alfa e' la luminanza: un grigio pieno
    let grigio = [100, 100, 0, 0, 0, 0, 0, 0, 0x10, 0x84, 0x10, 0x84, 0, 0, 0, 0];
    let px = vpk::immagine(&vtex(4, 4, 2, &grigio, b"YCoCg")).unwrap().2;
    assert!(px[0].abs_diff(100) < 8 && px[1].abs_diff(100) < 8 && px[2].abs_diff(100) < 8 && px[3] == 255, "{:?}", &px[..4]);
    let (_, _, px) = vpk::immagine(&vtex(1, 1, 28, &[1, 2, 3, 4], &[])).unwrap();
    assert_eq!(px, [3, 2, 1, 4]);
    for rotta in [vtex(4, 4, 9, &blocco, &[]), vtex(0, 4, 2, &blocco, &[]), vtex(4000, 4000, 2, &blocco, &[]), vtex(64, 64, 2, &blocco, &[]), vec![0xff; 64], Vec::new()] {
        assert!(vpk::immagine(&rotta).is_none());
    }
}

/// Data Dragon finto: risponde dalla tabella, e segna cosa gli si chiede.
fn ddragon(p: &Prova, tabella: BTreeMap<&'static str, Vec<u8>>) -> Arc<Mutex<Vec<String>>> {
    let chiesti = Arc::new(Mutex::new(Vec::new()));
    let c = chiesti.clone();
    let finto: ScaricaFinto = Arc::new(move |r| {
        let coda = r.url.strip_prefix("https://ddragon.leagueoflegends.com/").expect("solo il sito di Riot");
        c.lock().unwrap().push(coda.to_string());
        tabella.get(coda).cloned().ok_or(ErroreRete::Http(404))
    });
    p.innesta("rete.scarica", finto);
    chiesti
}

fn catalogo_lol() -> Vec<u8> {
    let o = |nome: &str, costo: u32, mappa: bool, si: bool, tag: &str, altro: &str| {
        format!(r#"{{"name":"{nome}","gold":{{"total":{costo},"purchasable":{si}}},"maps":{{"11":{mappa}}},"tags":["{tag}"],"from":["1001","9999"]{altro}}}"#)
    };
    format!(
        r#"{{"data":{{"1001":{},"3006":{},"322006":{},"3007":{},"3008":{},"3009":{},"3010":{},"x1":{}}}}}"#,
        o("Stivali\u{202e}", 300, true, true, "Boots", ""),
        o("Gambali", 1100, true, true, "AttackSpeed", ""),
        o("Copia di modo", 1, true, true, "Boots", ""),
        o("Solo ARAM", 1, false, true, "Boots", ""),
        o("Non si compra", 1, true, false, "Boots", ""),
        o("Di un campione", 1, true, true, "Boots", r#","requiredChampion":"Kalista""#),
        o("Gambali", 1, true, true, "Boots", ""),
        o("Id strano", 1, true, true, "Boots", ""),
    )
    .into_bytes()
}

#[test]
fn il_negozio_di_lol_viene_da_data_dragon_e_resta_in_copia() {
    let p = Prova::nuova();
    let png = b"\x89PNG\r\n\x1a\nfinta".to_vec();
    let chiesti = ddragon(
        &p,
        BTreeMap::from([
            ("api/versions.json", br#"["../..","16.24.1","16.23.1"]"#.to_vec()),
            ("cdn/16.24.1/data/it_IT/item.json", catalogo_lol()),
            ("cdn/16.24.1/img/item/1001.png", png),
            ("cdn/16.24.1/img/item/3006.png", b"<html>".to_vec()),
        ]),
    );
    let n = catalogo("lol", "it", 0);
    assert_eq!((n.stato.as_str(), n.versione.as_str(), n.totale), ("dati", "16.24.1", 2));
    assert!(n.avviso.contains("isn't endorsed by Riot Games"));
    assert_eq!(n.oggetti.iter().map(|o| (o.nome.as_str(), o.costo, o.categorie.join(","))).collect::<Vec<_>>(), [("Stivali", 300, "movement".into()), ("Gambali", 1100, "attack".into())]);
    assert_eq!(n.oggetti[1].componenti, ["1001"], "quello che non e' nel negozio non si nomina");
    assert_eq!(n.categorie.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["attack", "movement"]);
    let ids = ["1001", "3006", "1001x", "404"].map(String::from);
    let i = icone("lol", &ids);
    assert_eq!(i.iter().map(|x| (x.id.as_str(), x.png.is_empty())).collect::<Vec<_>>(), [("1001", false), ("3006", true), ("1001x", true), ("404", true)]);
    let prima = chiesti.lock().unwrap().len();
    assert_eq!(catalogo("lol", "it", 0), n);
    assert!(!icone("lol", &ids[..1])[0].png.is_empty());
    assert_eq!(chiesti.lock().unwrap().len(), prima, "tutto dalla copia");
}

#[test]
fn senza_rete_e_senza_copia_il_negozio_di_lol_lo_dice() {
    let p = Prova::nuova();
    ddragon(&p, BTreeMap::new());
    assert_eq!(catalogo("lol", "it", 0), PaginaNegozio { stato: "rete".into(), ..PaginaNegozio::default() });
    assert!(icone("lol", &["1001".to_string()])[0].png.is_empty());
}

#[test]
fn una_icona_che_manca_non_ferma_le_altre_la_rete_giu_si() {
    let p = Prova::nuova();
    let chiesti = Arc::new(Mutex::new(Vec::new()));
    let c = chiesti.clone();
    let finto: ScaricaFinto = Arc::new(move |r| {
        c.lock().unwrap().push(r.url.clone());
        match r.url.rsplit('/').next().unwrap() {
            "versions.json" => Ok(br#"["1.2.3"]"#.to_vec()),
            "1.png" => Err(ErroreRete::Http(404)),
            "2.png" => Err(ErroreRete::TroppoGrande),
            "4.png" => Err(ErroreRete::NonRaggiungibile),
            _ => Ok(b"\x89PNG\r\n\x1a\nfinta".to_vec()),
        }
    });
    p.innesta("rete.scarica", finto);
    let i = icone("lol", &["1", "2", "3", "4", "5"].map(String::from));
    assert_eq!(i.iter().map(|x| x.png.is_empty()).collect::<Vec<_>>(), [true, true, false, true, true]);
    assert!(!chiesti.lock().unwrap().iter().any(|u| u.ends_with("/5.png")), "rete giu': non si aspetta per le altre");
}

#[test]
fn la_copia_di_lol_resta_finche_la_nuova_non_e_scaricata() {
    let p = Prova::nuova();
    let versioni = ("api/versions.json", br#"["16.24.1"]"#.to_vec());
    ddragon(&p, BTreeMap::from([versioni.clone(), ("cdn/16.24.1/data/it_IT/item.json", catalogo_lol())]));
    let vecchio = catalogo("lol", "it", 0);
    assert_eq!(vecchio.versione, "16.24.1");
    let dati = crate::ambiente::cartella_dati().join("negozio_lol");
    let ieri = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 3600);
    let invecchia = |nome: &str| std::fs::File::options().write(true).open(dati.join(nome)).unwrap().set_modified(ieri).unwrap();
    invecchia("versione.txt");
    // la patch nuova c'e' ma il suo catalogo non arriva
    let nuove = ("api/versions.json", br#"["16.25.1","16.24.1"]"#.to_vec());
    let chiesti = ddragon(&p, BTreeMap::from([nuove.clone()]));
    assert_eq!(catalogo("lol", "it", 0), vecchio);
    let prima = chiesti.lock().unwrap().len();
    assert_eq!(catalogo("lol", "it", 0), vecchio);
    assert_eq!(chiesti.lock().unwrap().len(), prima, "per un po' non si ritenta");
    invecchia("tentativo");
    ddragon(&p, BTreeMap::from([nuove, ("cdn/16.25.1/data/en_US/item.json", catalogo_lol())]));
    assert_eq!(catalogo("lol", "it", 0).versione, "16.25.1");
    assert!(!dati.join("16.24.1").exists(), "la vecchia si butta solo adesso");
}

#[test]
fn le_icone_stanno_in_un_messaggio() {
    let p = Prova::nuova();
    let mut grande = b"\x89PNG\r\n\x1a\n".to_vec();
    grande.resize(15_000, 7);
    let finto: ScaricaFinto = Arc::new(move |r| Ok(if r.url.ends_with("versions.json") { br#"["1.2.3"]"#.to_vec() } else { grande.clone() }));
    p.innesta("rete.scarica", finto);
    let ids: Vec<String> = (1..=24).map(|i| i.to_string()).collect();
    let i = icone("lol", &ids);
    assert_eq!(i.len(), 2);
    let r = crate::remoto::protocollo::Risposta::NegozioIcone { icone: i };
    assert!(serde_json::to_vec(&r).unwrap().len() < crate::remoto::canale::MASSIMO_PEZZO);
    assert_eq!(base64(b"ab"), "YWI=");
    assert_eq!(base64(b"abcd"), "YWJjZA==");
}

/// Prova a mano sul Dota vero: `ORGANIZER_PROVA_DOTA=<cartella di Steam> cargo test -p organizer-core dota_vero -- --ignored --nocapture`.
#[test]
#[ignore = "vuole un Dota installato"]
fn dota_vero() {
    // l'ambiente vero del processo, che la prova forza solo per i nomi suoi
    let steam = crate::ambiente::variabile_piena("ORGANIZER_PROVA_DOTA").unwrap();
    let p = Prova::nuova();
    p.sistema(Sistema::Windows);
    let reg = Arc::new(Finto::default());
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &steam)]);
    let come_registro: Arc<dyn Registro> = reg;
    p.innesta("giochi.registro", come_registro);
    let _ = Dato::Numero(0);
    let t = std::time::Instant::now();
    let primo = catalogo("dota2", "it", 0);
    println!("catalogo {} versione {} oggetti {} in {:?}", primo.stato, primo.versione, primo.totale, t.elapsed());
    for c in &primo.categorie {
        println!("  {} = {} ({})", c.id, c.nome, c.gruppo);
    }
    let mut tutti = primo.oggetti.clone();
    while (tutti.len() as u32) < primo.totale {
        tutti.extend(catalogo("dota2", "it", tutti.len() as u32).oggetti);
    }
    let misura = |r: &crate::remoto::protocollo::Risposta| serde_json::to_vec(r).unwrap().len();
    println!("prima pagina {} byte", misura(&crate::remoto::protocollo::Risposta::Negozio(Box::new(primo.clone()))));
    let senza_nome: Vec<_> = tutti.iter().filter(|o| o.nome == o.id.trim_start_matches("item_").replace('_', " ")).map(|o| &o.id).collect();
    println!("senza nome tradotto: {senza_nome:?}");
    let t = std::time::Instant::now();
    let ids: Vec<String> = tutti.iter().map(|o| o.id.clone()).chain(["item_recipe_bfury".to_string()]).collect();
    let (mut da, mut piene, mut vuote, mut messaggi, mut byte) = (0, 0, Vec::new(), 0, 0);
    while da < ids.len() {
        let i = icone("dota2", &ids[da..]);
        da += i.len();
        messaggi += 1;
        for x in &i {
            byte += x.png.len();
            if x.png.is_empty() { vuote.push(x.id.clone()) } else { piene += 1 }
        }
        if let (Ok(dove), Some(x)) = (crate::ambiente::variabile_piena("ORGANIZER_PROVA_ICONE").ok_or(()), i.iter().find(|x| x.id == "item_bfury" || x.id == "item_blink" || x.id == "item_wind_lace")) {
            std::fs::write(std::path::Path::new(&dove).join(format!("{}.b64", x.id)), &x.png).unwrap();
        }
    }
    println!("icone {piene}, vuote {vuote:?}, {messaggi} messaggi, base64 {byte} byte, {:?}", t.elapsed());
    // le build di tutti gli eroi: con la scelta vera degli account di questo computer
    let libreria = crate::giochi::steam::cartelle(&*crate::giochi::registro::registro()).1;
    let dir = libreria.iter().map(|l| l.join("steamapps/common/dota 2 beta/game/dota/itembuilds")).find(|d| d.is_dir()).unwrap();
    let mut eroi: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().filter_map(|f| f.file_name().to_str()?.strip_prefix("default_")?.strip_suffix(".txt").map(str::to_string)).collect();
    eroi.sort();
    let mut origini: BTreeMap<String, u32> = BTreeMap::new();
    let (mut ok, mut no, mut massimo, mut con_abilita) = (0, Vec::new(), 0, 0);
    let t = std::time::Instant::now();
    for e in &eroi {
        let b = build(e, "it");
        if b.stato == "dati" {
            ok += 1;
            *origini.entry(format!("{}{}{}", b.origine, if b.plus { "+plus" } else { "" }, if b.mancata { "+mancata" } else { "" })).or_default() += 1;
            con_abilita += u32::from(!b.abilita.is_empty());
            massimo = massimo.max(misura(&crate::remoto::protocollo::Risposta::Build(Box::new(b))));
        } else {
            no.push(e.clone());
        }
    }
    println!("eroi {} build {ok} senza {no:?} origini {origini:?} con abilita' {con_abilita} messaggio massimo {massimo} byte, {:?}", eroi.len(), t.elapsed());
}

/// League finto: quello che scrive il client di Riot, e le due forme dei set di oggetti.
fn league_finto(p: &Prova) {
    p.ambiente("ProgramData", Some(&p.d.join("pd").display().to_string()));
    p.file(
        "pd/Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml",
        &format!("product_install_full_path: \"{}\"\n", p.d.join("Lol").display().to_string().replace('\\', "/")),
    );
    let set = |titolo: &str, campione: &str, mappe: &str, oggetto: &str| {
        format!(r#"{{"title":"{titolo}","associatedChampions":[{campione}],"associatedMaps":{mappe},"blocks":[{{"type":"Core Items","items":[{{"count":1,"id":"{oggetto}"}},{{"id":"9999"}}]}}]}}"#)
    };
    p.file("Lol/Config/Champions/Aatrox/Recommended/a.json", &set("Aram\u{202e}", "266", "[12]", "3112"));
    // senza campione scritto vale la cartella
    p.file("Lol/Config/Champions/Aatrox/Recommended/b.json", &set("Senza nome", "", "[11]", "1001"));
    p.file("Lol/Config/Champions/Aatrox/Recommended/rotto.json", "{");
    let insieme = format!(
        r#"{{"accountId":123456789,"itemSets":[{},{},{},7]}}"#,
        set("Aram\u{202e}", "266", "[12]", "3112"),
        set("Altra mappa", "103", "[21]", "1001"),
        set("Di Ahri", "103", "[11,12]", "1001")
    );
    p.file("Lol/Config/ItemSets.json", &insieme);
}

fn dati_campioni() -> BTreeMap<&'static str, Vec<u8>> {
    let campioni = br#"{"data":{"Aatrox":{"key":"266","id":"Aatrox","name":"Aatrox"},"Ahri":{"key":"103","id":"Ahri","name":"Ahri"},"Zed":{"key":"238","id":"Zed","name":"Zed"},"Cattivo":{"key":"1","id":"../x","name":"No"}}}"#;
    let oggetti = br#"{"data":{"1001":{"name":"Stivali","gold":{"total":300,"purchasable":true},"maps":{"11":true},"tags":[]},"3112":{"name":"Solo ARAM","gold":{"total":400},"maps":{"11":false}}}}"#;
    let png = b"\x89PNG\r\n\x1a\nfinta".to_vec();
    BTreeMap::from([
        ("api/versions.json", br#"["16.24.1"]"#.to_vec()),
        ("cdn/16.24.1/data/it_IT/champion.json", campioni.to_vec()),
        ("cdn/16.24.1/data/en_US/champion.json", campioni.to_vec()),
        ("cdn/16.24.1/data/it_IT/item.json", oggetti.to_vec()),
        ("cdn/16.24.1/data/en_US/champion/Aatrox.json", br#"{"data":{"Aatrox":{"passive":{"image":{"full":"Aatrox_Passive.png"}},"spells":[{"image":{"full":"AatroxQ.png"}},{"image":{"full":"../x.png"}}]}}}"#.to_vec()),
        ("cdn/16.24.1/data/en_US/summoner.json", br#"{"data":{"SummonerHeal":{"image":{"full":"SummonerHeal.png"}}}}"#.to_vec()),
        ("cdn/16.24.1/img/champion/Aatrox.png", png.clone()),
        ("cdn/16.24.1/img/spell/AatroxQ.png", png.clone()),
        ("cdn/16.24.1/img/passive/Aatrox_Passive.png", png.clone()),
        ("cdn/16.24.1/img/spell/SummonerHeal.png", png),
    ])
}

#[test]
fn i_campioni_di_lol_e_le_loro_build_dai_file_di_league() {
    let p = Prova::nuova();
    league_finto(&p);
    ddragon(&p, dati_campioni());
    let n = catalogo("lol_campioni", "it", 0);
    assert_eq!((n.stato.as_str(), n.totale), ("dati", 3));
    let visti: Vec<_> = n.oggetti.iter().map(|o| (o.id.as_str(), o.interno.as_str(), o.categorie.join(","))).collect();
    assert_eq!(visti, [("266", "aatrox", "11,12".into()), ("103", "ahri", "11,12".into()), ("238", "zed", String::new())]);

    let b = build_campione("266", "it");
    assert_eq!(b.stato, "dati");
    let serie: Vec<_> = b.serie.iter().map(|s| (s.titolo.as_str(), s.mappe.clone(), s.fasi[0].oggetti.iter().map(|o| o.nome.as_str()).collect::<Vec<_>>())).collect();
    // la Landa prima; il set scritto in due posti una volta sola; l'oggetto sconosciuto saltato
    assert_eq!(serie, [("Senza nome", vec![11], vec!["Stivali"]), ("Aram", vec![12], vec!["Solo ARAM"])]);
    let testo = serde_json::to_string(&b).unwrap();
    assert!(!testo.contains("123456789"), "{testo}");
    assert_eq!(build_campione("238", "it").stato, "manca");
    assert_eq!(build_campione("../1", "it").stato, "manca");

    let i = icone("lol_campioni", &["266".into(), "238".into()]);
    assert_eq!(i.iter().map(|x| x.png.is_empty()).collect::<Vec<_>>(), [false, true]);
    let ids = ["c_aatrox_q", "c_aatrox_p", "s_summonerheal", "c_aatrox_w", "c_nessuno_q", "s_boh"].map(String::from);
    let i = icone("lol_abilita", &ids);
    assert_eq!(i.iter().map(|x| x.png.is_empty()).collect::<Vec<_>>(), [false, false, false, true, true, true]);
}

#[test]
fn senza_league_sul_pc_i_campioni_ci_sono_ma_senza_build() {
    let p = Prova::nuova();
    p.ambiente("ProgramData", Some(&p.d.join("pd").display().to_string()));
    ddragon(&p, dati_campioni());
    assert!(catalogo("lol_campioni", "it", 0).oggetti.iter().all(|o| o.categorie.is_empty()));
    assert_eq!(build_campione("266", "it").stato, "cartella");
}

#[test]
fn ritratti_e_rune_di_lol_stanno_in_un_messaggio() {
    let p = Prova::nuova();
    // un JPEG verticale come quelli veri, ma rumoroso: da solo supera il messaggio
    let rumore = image::RgbImage::from_fn(308, 560, |x, y| {
        let n = x.wrapping_mul(2_654_435_761).wrapping_add(y.wrapping_mul(40_503)).wrapping_mul(2_246_822_519);
        image::Rgb(n.to_le_bytes()[1..].try_into().unwrap())
    });
    let mut jpeg = std::io::Cursor::new(Vec::new());
    rumore.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 60)).unwrap();
    let jpeg = jpeg.into_inner();
    assert!(jpeg.len() > lol::IN_UN_MESSAGGIO && jpeg.len() < 200 * 1024, "{}", jpeg.len());
    let mut tabella = dati_campioni();
    tabella.insert("cdn/img/champion/loading/Aatrox_0.jpg", jpeg);
    tabella.insert(
        "cdn/16.24.1/data/en_US/runesReforged.json",
        br#"[{"slots":[{"runes":[{"id":8465,"icon":"perk-images/Styles/A/A.png"},{"id":1,"icon":"../../x.png"}]}]}]"#.to_vec(),
    );
    tabella.insert("cdn/img/perk-images/Styles/A/A.png", b"\x89PNG\r\n\x1a\nfinta".to_vec());
    ddragon(&p, tabella);
    let i = icone("lol_ritratti", &["aatrox".into(), "nessuno".into()]);
    assert!(i[0].png.starts_with("/9j/") && i[0].png.len() <= lol::IN_UN_MESSAGGIO * 4 / 3 + 4, "{}", i[0].png.len());
    assert_eq!(i[1].png, "");
    let i = icone("lol_abilita", &["r_8465".into(), "r_1".into(), "r_2".into()]);
    assert_eq!(i.iter().map(|x| x.png.is_empty()).collect::<Vec<_>>(), [false, true, true]);
}

#[test]
fn copertine_e_icone_di_steam() {
    let p = Prova::nuova();
    let steam = p.t.join("Steam");
    let cache = steam.join("appcache").join("librarycache").join("570");
    std::fs::create_dir_all(cache.join("abc")).unwrap();
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let reg = Finto::default();
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", steam.to_str().unwrap())]);
    let come_registro: Arc<dyn Registro> = Arc::new(reg);
    p.sistema(Sistema::Windows);
    p.ambiente("ProgramFiles(x86)", None);
    p.innesta("giochi.registro", come_registro);
    std::fs::write(cache.join("abc").join("library_hero.jpg"), b"\xff\xd8\xfflarga").unwrap();
    std::fs::write(cache.join("library_capsule.jpg"), b"\xff\xd8\xffalta").unwrap();
    let i = icone("steam_arte", &["570".into(), "570_c".into(), "571".into(), "x".into()]);
    assert_eq!(i.iter().map(|x| !x.png.is_empty()).collect::<Vec<_>>(), [true, true, false, false]);
    let impronta = "0123456789abcdef0123456789abcdef01234567";
    let buona = format!("570_{impronta}");
    let chiesti: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let segna = chiesti.clone();
    let finto: ScaricaFinto = std::sync::Arc::new(move |r| {
        segna.lock().unwrap().push(r.url.clone());
        Ok(b"\xff\xd8\xfficona".to_vec())
    });
    p.innesta("rete.scarica", finto);
    let ids = [buona.clone(), "570_corta".into(), format!("x_{impronta}")];
    let i = icone("steam_obiettivi", &ids);
    assert_eq!(i.iter().map(|x| !x.png.is_empty()).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(*chiesti.lock().unwrap(), [format!("https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps/570/{impronta}.jpg")]);
    // la seconda volta basta la copia
    icone("steam_obiettivi", &[buona]);
    assert_eq!(chiesti.lock().unwrap().len(), 1);
}
