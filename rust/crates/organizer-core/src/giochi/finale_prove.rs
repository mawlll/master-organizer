// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un client di League finto: `lockfile` inventato e un server su 127.0.0.1. Il client vero non si tocca.

use std::io::{Read, Write};
use std::net::TcpListener;

use serde_json::json;

use super::*;
use crate::prova::Prova;

fn schermata_finale() -> Value {
    json!({"gameLength": 1200, "gameId": 77, "localPlayer": {"puuid": "mio"}, "teams": [
        {"isPlayerTeam": true, "isWinningTeam": true, "players": [
            {"puuid": "mio", "championId": 266, "summonerName": "NomeSegreto", "items": [1001, 0, 3340],
             "stats": {"CHAMPIONS_KILLED": 3, "MINIONS_KILLED": 100, "NEUTRAL_MINIONS_KILLED": 4, "TOTAL_HEAL": 512.0, "ALTRO": 1}}]},
        {"isPlayerTeam": false, "isWinningTeam": false, "players": [{"puuid": "suo", "championId": 1, "riotIdGameName": "Segreto2", "stats": {}}]}
    ]})
}

#[test]
fn la_schermata_finale_senza_nomi_e_senza_inventare() {
    let f = interpreta(&schermata_finale(), |n| (format!("C{n}"), String::new())).unwrap();
    assert_eq!((f.durata, f.esito, f.tabella.partita, f.tabella.dal_client, f.tabella.giocatori.len()), (1200, "vinta", Some(77), true, 2));
    let t = &f.tabella;
    let io = &t.giocatori[0];
    assert!(io.io && io.nostro && !t.giocatori[1].io && !t.giocatori[1].nostro);
    assert_eq!(io.oggetti, ["1001", "3340"]);
    let voce = |k: &str| io.stat.iter().find(|x| x.0 == k).map(|x| x.1);
    assert_eq!((voce("kill"), voce("cs"), voce("cure"), voce("oro")), (Some(3), Some(104), Some(512), None));
    assert!(t.giocatori[1].stat.is_empty());
    assert!(!serde_json::to_string(t).unwrap().contains("Segreto"));
    assert!(interpreta(&json!({"teams": []}), |_| Default::default()).is_none());
}

#[test]
fn una_get_al_client_finto_con_la_parola_del_lockfile() {
    let p = Prova::nuova();
    p.ambiente("ProgramData", Some(&p.d.join("pd").display().to_string()));
    p.file(
        "pd/Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml",
        &format!("product_install_full_path: \"{}\"\n", p.d.join("Lol").display().to_string().replace('\\', "/")),
    );
    std::fs::create_dir_all(p.d.join("Lol")).unwrap();
    // senza lockfile non si chiede niente
    assert!(dal_client().is_none());
    let ascolta = TcpListener::bind("127.0.0.1:0").unwrap();
    let porta = ascolta.local_addr().unwrap().port();
    p.file("Lol/lockfile", &format!("LeagueClient:123:{porta}:finta-parola:https"));
    p.innesta("giochi.lcu", "http".to_string());
    let server = std::thread::spawn(move || {
        let (mut c, _) = ascolta.accept().unwrap();
        let mut b = [0; 2048];
        let n = c.read(&mut b).unwrap();
        let corpo = schermata_finale().to_string();
        write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}", corpo.len()).unwrap();
        String::from_utf8_lossy(&b[..n]).into_owned()
    });
    assert_eq!(dal_client().unwrap()["gameLength"], 1200);
    let chiesto = server.join().unwrap();
    assert!(chiesto.starts_with("GET /lol-end-of-game/v1/eog-stats-block "), "{chiesto}");
    assert!(chiesto.contains("Basic cmlvdDpmaW50YS1wYXJvbGE="), "{chiesto}");
    p.file("Lol/lockfile", "LeagueClient:123:0:x:https");
    assert!(serratura().is_none());
}
