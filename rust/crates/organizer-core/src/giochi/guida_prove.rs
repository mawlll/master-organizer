// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
#![allow(clippy::unwrap_used)]

use std::net::{Ipv4Addr, UdpSocket};
use std::thread;
use std::time::Duration;

use super::*;
use crate::prova::Prova;

fn metti(b: &mut [u8], da: usize, x: [u8; 4]) {
    b[da..da + 4].copy_from_slice(&x);
}

fn forza_finto() -> Vec<u8> {
    let mut b = vec![0u8; 324];
    metti(&mut b, 0, 1i32.to_le_bytes());
    for (da, x) in [(8, 8000.0f32), (16, 4321.4), (256, 50.0), (268, 212.0), (272, 32.0), (276, f32::NAN), (280, 100.0), (296, 61.5), (300, 62.0), (304, 3.25)] {
        metti(&mut b, da, x.to_le_bytes());
    }
    b[312] = 2;
    (b[314], b[315], b[316], b[319]) = (3, 255, 51, 4);
    b
}

#[test]
fn forza_si_legge_e_il_resto_si_scarta() {
    let p = interpreta_forza(&forza_finto()).unwrap();
    let g = p.guida.unwrap();
    assert_eq!((p.gioco.as_str(), g.velocita, g.marcia, g.giri, g.giri_massimi), ("forza", 180, 4, 4321, 8000));
    assert_eq!((g.acceleratore, g.freno, g.frizione, g.posizione, g.giri_fatti), (Some(100), Some(20), Some(0), Some(3), Some(2)));
    assert_eq!((g.giro, g.ultimo, g.migliore), (Some(3250), Some(62_000), Some(61_500)));
    assert_eq!(g.gomme, None, "una gomma che non e' un numero: nessuna");
    let mut b = forza_finto();
    metti(&mut b, 276, 212.0f32.to_le_bytes());
    assert_eq!(interpreta_forza(&b).unwrap().guida.unwrap().gomme, Some([100, 0, 100, 38]));
    b[319] = 0;
    assert_eq!(interpreta_forza(&b).unwrap().guida.unwrap().marcia, -1);
    // nel menu, di un'altra lunghezza, o con numeri impossibili
    metti(&mut b, 0, 0i32.to_le_bytes());
    assert!(interpreta_forza(&b).is_none());
    assert!(interpreta_forza(&forza_finto()[..311]).is_none());
    assert!(interpreta_forza(&[1; 1024]).is_none());
    let mut b = forza_finto();
    metti(&mut b, 256, f32::INFINITY.to_le_bytes());
    assert!(interpreta_forza(&b).is_none());
}

fn assetto_finto(marcia: i32) -> Vec<u8> {
    let mut b = vec![0u8; 328];
    b[0] = b'a';
    metti(&mut b, 4, 328i32.to_le_bytes());
    metti(&mut b, 8, 101.6f32.to_le_bytes());
    metti(&mut b, 44, 91_234i32.to_le_bytes());
    metti(&mut b, 52, 2i32.to_le_bytes());
    metti(&mut b, 56, 0.5f32.to_le_bytes());
    metti(&mut b, 68, 6500.0f32.to_le_bytes());
    metti(&mut b, 76, marcia.to_le_bytes());
    b
}

#[test]
fn assetto_si_legge_e_il_resto_si_scarta() {
    let p = interpreta_assetto(&assetto_finto(3), "prova_uno").unwrap();
    assert_eq!(p.personaggio.as_deref(), Some("prova_uno"));
    let g = p.guida.unwrap();
    assert_eq!((g.velocita, g.marcia, g.giri, g.giri_massimi), (102, 2, 6500, 6500));
    assert_eq!((g.acceleratore, g.ultimo, g.giro, g.giri_fatti), (Some(50), Some(91_234), None, Some(2)));
    assert_eq!(interpreta_assetto(&assetto_finto(0), "x").unwrap().guida.unwrap().marcia, -1);
    assert!(interpreta_assetto(&assetto_finto(1)[..327], "x").is_none());
    let mut b = assetto_finto(1);
    b[0] = b'b';
    assert!(interpreta_assetto(&b, "x").is_none());
    let nome: Vec<u8> = "gt3\u{202e}_x%spazzatura".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(nome_utf16(&nome), "gt3_x");
}

#[test]
fn forza_arriva_sulla_porta_e_una_porta_presa_si_vede() {
    let p = Prova::nuova();
    let libera = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let porta = libera.local_addr().unwrap().port();
    p.innesta("giochi.forza", porta);
    assert!(forza().is_none() && porta_occupata(), "la porta e' ancora presa");
    drop(libera);
    let gioco = thread::spawn(move || {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        for _ in 0..100 {
            let _ = s.send_to(b"rumore", (Ipv4Addr::LOCALHOST, porta));
            let _ = s.send_to(&forza_finto(), (Ipv4Addr::LOCALHOST, porta));
            thread::sleep(Duration::from_millis(10));
        }
    });
    let letta = forza();
    gioco.join().unwrap();
    assert_eq!(letta.unwrap().guida.unwrap().velocita, 180);
    assert!(!porta_occupata());
}

#[test]
fn assetto_saluta_si_iscrive_legge_e_se_ne_va() {
    let p = Prova::nuova();
    let gioco = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    gioco.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    p.innesta("giochi.assetto", gioco.local_addr().unwrap().port());
    let server = thread::spawn(move || {
        let mut b = [0u8; 64];
        let mut chieste = Vec::new();
        while chieste.last() != Some(&3) {
            let (n, chi) = gioco.recv_from(&mut b).unwrap();
            assert_eq!(n, 12);
            let cosa = i32::from_le_bytes(b[8..12].try_into().unwrap());
            chieste.push(cosa);
            if cosa == 0 {
                let mut r = vec![0u8; 408];
                for (i, c) in "auto".encode_utf16().enumerate() {
                    r[i * 2..i * 2 + 2].copy_from_slice(&c.to_le_bytes());
                }
                gioco.send_to(&r, chi).unwrap();
            } else if cosa == 1 {
                gioco.send_to(&assetto_finto(2), chi).unwrap();
            }
        }
        chieste
    });
    let letta = assetto().unwrap();
    assert_eq!((letta.personaggio.as_deref(), letta.guida.unwrap().marcia), (Some("auto"), 1));
    assert_eq!(server.join().unwrap(), [0, 1, 3]);
}
