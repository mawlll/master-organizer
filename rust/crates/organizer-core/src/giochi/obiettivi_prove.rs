// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use super::*;
use crate::giochi::registro::{Finto, Registro};
use crate::prova::Prova;

fn z(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn scrivi(out: &mut Vec<u8>, voci: &[(&str, Nodo)]) {
    for (k, v) in voci {
        match v {
            Nodo::Gruppo(g) => {
                out.push(0);
                z(out, k);
                let g: Vec<(&str, Nodo)> = g.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                scrivi(out, &g);
            }
            Nodo::Testo(s) => {
                out.push(1);
                z(out, k);
                z(out, s);
            }
            Nodo::Numero(n) => {
                out.push(2);
                z(out, k);
                out.extend_from_slice(&i32::try_from(*n).unwrap().to_le_bytes());
            }
        }
    }
    out.push(8);
}

fn g(v: Vec<(&str, Nodo)>) -> Nodo {
    Nodo::Gruppo(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn s(x: &str) -> Nodo {
    Nodo::Testo(x.into())
}

fn file_di(v: Vec<(&str, Nodo)>) -> Vec<u8> {
    let mut out = Vec::new();
    scrivi(&mut out, &v);
    out
}

fn voce(nome: &str, italiano: &str, desc: &str, nascosto: Nodo) -> Nodo {
    g(vec![
        ("name", s("ACH_SEGRETO_FINALE")),
        (
            "display",
            g(vec![
                ("name", g(vec![("english", s(nome)), ("italian", s(italiano))])),
                ("desc", g(vec![("english", s(desc))])),
                ("hidden", nascosto),
            ]),
        ),
    ])
}

fn schema() -> Vec<u8> {
    file_di(vec![(
        "7",
        g(vec![(
            "stats",
            g(vec![
                ("1", g(vec![("type", s("4")), ("bits", g(vec![
                    ("0", voce("One", "Uno", "first", s("0"))),
                    ("31", voce("Two\u{202e}\u{0007}", "", "second", Nodo::Numero(1))),
                    ("32", voce("fuori", "fuori", "", s("0"))),
                ]))])),
                ("2", g(vec![("type", Nodo::Numero(1))])),
            ]),
        )]),
    )])
}

fn gioco(id: &str) -> Gioco {
    Gioco { negozio: Negozio::Steam, id: id.into(), ..Gioco::default() }
}

fn finto(p: &Prova, account: Option<u32>) -> PathBuf {
    let steam = p.t.join("Steam");
    let stats = steam.join("appcache").join("stats");
    std::fs::create_dir_all(&stats).unwrap();
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let reg = Finto::default();
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", steam.to_str().unwrap())]);
    if let Some(n) = account {
        reg.metti(Ramo::Utente, r"Software\Valve\Steam\ActiveProcess", "ActiveUser", Dato::Numero(n));
    }
    p.innesta("giochi.registro", Arc::new(reg) as Arc<dyn Registro>);
    p.sistema(crate::ambiente::Sistema::Windows);
    p.ambiente("ProgramFiles(x86)", None);
    stats
}

#[test]
fn nomi_nella_lingua_chiesta_e_i_segreti_restano_segreti() {
    let p = Prova::nuova();
    let stats = finto(&p, Some(111));
    std::fs::write(stats.join("UserGameStatsSchema_7.bin"), schema()).unwrap();
    assert!(ha(&gioco("7")));
    assert!(!ha(&gioco("8")));
    // l'account in uso non ha ancora un file: tutto da sbloccare, anche se un altro ne ha
    let altro = file_di(vec![("cache", g(vec![("1", g(vec![("data", Nodo::Numero(1))]))]))]);
    std::fs::write(stats.join("UserGameStats_222_7.bin"), &altro).unwrap();
    let a = pagina(Some(&gioco("7")), "it-IT", "", 0);
    assert_eq!((a.stato.as_str(), a.gioco.as_str(), a.totale, a.sbloccati), ("dati", "7", 2, 0));
    assert_eq!((a.voci[0].id.as_str(), a.voci[0].nome.as_str(), a.voci[0].descrizione.as_str()), ("1.0", "Uno", "first"));
    assert_eq!((a.voci[1].id.as_str(), a.voci[1].nome.as_str(), a.voci[1].descrizione.as_str(), a.voci[1].nascosto), ("1.31", "", "", true));
    let detto = serde_json::to_string(&a).unwrap();
    assert!(!detto.contains("SEGRETO") && !detto.contains("Two") && !detto.contains("111") && !detto.contains("222"), "{detto}");
    // sbloccati: il bit 31 (numero negativo) e l'ora
    let mio = file_di(vec![(
        "cache",
        g(vec![("1", g(vec![("data", Nodo::Numero(i64::from(i32::MIN) + 1)), ("AchievementTimes", g(vec![("31", Nodo::Numero(1_700_000_000))]))]))]),
    )]);
    std::fs::write(stats.join("UserGameStats_111_7.bin"), mio).unwrap();
    let b = pagina(Some(&gioco("7")), "de", &a.versione, 0);
    assert_eq!((b.stato.as_str(), b.sbloccati), ("dati", 2));
    assert_eq!((b.voci[1].nome.as_str(), b.voci[1].quando, b.voci[0].nome.as_str()), ("Two", Some(1_700_000_000), "One"));
    let c = pagina(Some(&gioco("7")), "de", &b.versione, 0);
    assert_eq!((c.stato.as_str(), c.voci.len()), ("uguale", 0));
}

#[test]
fn senza_account_noto_vale_il_file_piu_recente_e_senza_gioco_niente() {
    let p = Prova::nuova();
    let stats = finto(&p, None);
    std::fs::write(stats.join("UserGameStatsSchema_7.bin"), schema()).unwrap();
    let uno = file_di(vec![("cache", g(vec![("1", g(vec![("data", Nodo::Numero(1))]))]))]);
    std::fs::write(stats.join("UserGameStats_5_7.bin"), uno).unwrap();
    assert_eq!(pagina(Some(&gioco("7")), "it", "", 0).sbloccati, 1);
    assert_eq!(pagina(None, "it", "", 0).stato, "nessuno");
    assert_eq!(pagina(Some(&gioco("../7")), "it", "", 0).stato, "nessuno");
    assert_eq!(pagina(Some(&Gioco { negozio: Negozio::Epic, ..gioco("7") }), "it", "", 0).stato, "nessuno");
}

#[test]
fn tanti_obiettivi_vanno_a_pagine_che_stanno_in_un_messaggio() {
    let p = Prova::nuova();
    let stats = finto(&p, Some(1));
    let lungo = "è".repeat(500);
    let bits: Vec<(String, Nodo)> = (0..32).map(|i| (i.to_string(), voce(&lungo, &lungo, &lungo, s("0")))).collect();
    let gruppi: Vec<(String, Nodo)> = (1..=10).map(|n| (n.to_string(), g(vec![("bits", Nodo::Gruppo(bits.clone()))]))).collect();
    std::fs::write(stats.join("UserGameStatsSchema_7.bin"), file_di(vec![("7", g(vec![("stats", Nodo::Gruppo(gruppi))]))])).unwrap();
    let mut presi = 0;
    while presi < 320 {
        let x = pagina(Some(&gioco("7")), "it", "", presi);
        assert!(!x.voci.is_empty() && x.totale == 320);
        assert!(serde_json::to_vec(&x).unwrap().len() < 60_000);
        presi += u32::try_from(x.voci.len()).unwrap();
    }
    assert_eq!(presi, 320);
}

#[test]
fn file_rotti_o_assurdi_non_fermano() {
    let intero = schema();
    for n in 0..intero.len() {
        let _ = elenco(&analizza(&intero[..n]), "italian");
    }
    let _ = analizza(&vec![0u8; 100_000]);
    let _ = analizza(&[1, b'a', 0, b'b']);
    let _ = analizza(&[99; 1000]);
    assert!(elenco(&analizza(b"testo qualunque"), "english").is_empty());
}

/// Prova vera, a mano e in sola lettura: `cargo test -p organizer-core obiettivi_veri -- --ignored --nocapture`.
/// Stampa solo numeri.
#[test]
#[ignore = "legge i file di Steam di questo computer"]
fn obiettivi_veri() {
    let _p = Prova::nuova();
    _p.innesta("giochi.registro", Arc::new(crate::giochi::registro::Vero) as Arc<dyn Registro>);
    for app in ["570", "440", "1145360", "1551360", "244210"] {
        let mut da = 0;
        let (mut nascosti, mut con_nome, mut pesi) = (0, 0, 0);
        loop {
            let x = pagina(Some(&gioco(app)), "it-IT", "", da);
            if x.stato != "dati" {
                println!("{app}: {}", x.stato);
                break;
            }
            pesi = pesi.max(serde_json::to_vec(&x).unwrap().len());
            nascosti += x.voci.iter().filter(|v| v.nascosto).count();
            con_nome += x.voci.iter().filter(|v| !v.nome.is_empty()).count();
            da += u32::try_from(x.voci.len()).unwrap();
            if da >= x.totale || x.voci.is_empty() {
                println!("{app}: totale {} sbloccati {} letti {da} nascosti {nascosti} con_nome {con_nome} pagina_max {pesi} byte", x.totale, x.sbloccati);
                break;
            }
        }
    }
}
