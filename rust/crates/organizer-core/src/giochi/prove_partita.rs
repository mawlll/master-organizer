// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi dei dati della partita: il file nei giochi, quello che si accetta e quello che si lascia fuori.

use serde_json::json;

use super::*;
use crate::ambiente::Sistema;
use crate::prova::Prova;

const STEAM: &str = ".local/share/Steam/steamapps";
const DOTA: &str = ".local/share/Steam/steamapps/common/dota 2 beta/game/dota/cfg";
const CS: &str = ".local/share/Steam/steamapps/common/CS2/game/csgo/cfg";

fn installa(p: &Prova) {
    p.sistema(Sistema::Linux);
    p.casa(&p.d);
    for (id, nome, cartella) in [(570, "Dota 2", "dota 2 beta"), (730, "Counter-Strike 2", "CS2"), (999, "Altro", "Altro")] {
        let testo = format!("\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{nome}\"\n\"StateFlags\" \"4\"\n\"installdir\" \"{cartella}\"\n}}\n");
        p.file(&format!("{STEAM}/appmanifest_{id}.acf"), &testo);
    }
    p.file(&format!("{DOTA}/config.cfg"), "suo");
    p.file(&format!("{CS}/config.cfg"), "suo");
    p.file(&format!("{STEAM}/common/Altro/x"), "1");
}

fn dota() -> Value {
    json!({
        "provider": {"name": "Dota 2", "appid": 570, "version": 48},
        "map": {"name": "dota", "matchid": "7700000001", "clock_time": 754, "radiant_score": 12, "dire_score": 9,
                "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS", "paused": false},
        "player": {"steamid": "76561190000000001", "accountid": "39734273", "name": "Nome Segreto", "team_name": "dire",
                   "kills": 3, "deaths": 1, "assists": 7, "last_hits": 88, "denies": 6, "gold": 1543, "gpm": 512, "xpm": 601},
        "hero": {"name": "npc_dota_hero_nevermore", "level": 11, "alive": false, "respawn_seconds": 23, "buyback_cost": 740,
                 "buyback_cooldown": 0, "health": 0, "max_health": 1200, "mana": 300, "max_mana": 640},
        "abilities": {
            "ability0": {"name": "nevermore_shadowraze1", "level": 4, "passive": false, "ability_active": true, "cooldown": 7},
            "ability1": {"name": "nevermore_necromastery", "level": 4, "passive": true, "ability_active": true, "cooldown": 0},
            "ability2": {"name": "nevermore_requiem", "level": 0, "passive": false, "ability_active": true, "cooldown": 0}
        },
        "items": {
            "slot0": {"name": "item_black_king_bar", "passive": false, "cooldown": 40},
            "slot1": {"name": "empty"},
            "slot2": {"name": "item_magic_wand", "passive": false, "cooldown": 0, "charges": 12},
            "slot3": {"name": "item_wraith_band", "passive": true},
            "teleport0": {"name": "item_tpscroll", "passive": false, "cooldown": 0, "charges": 2}
        },
        "auth": {"token": "chiave"}
    })
}

fn cs() -> Value {
    json!({
        "provider": {"name": "Counter-Strike: Global Offensive", "appid": 730, "steamid": "76561190000000001"},
        "map": {"mode": "competitive", "name": "de_ancient", "phase": "live", "round": 7, "team_ct": {"score": 3}, "team_t": {"score": 4}},
        "round": {"phase": "live", "bomb": "planted"},
        "player": {"steamid": "76561190000000001", "name": "Nome Segreto", "clan": "Clan", "team": "T", "activity": "playing",
                   "state": {"health": 64, "armor": 90, "money": 2350, "round_kills": 2, "equip_value": 4700},
                   "weapons": {"weapon_0": {"name": "weapon_knife", "state": "holstered"},
                               "weapon_1": {"name": "weapon_ak47", "state": "active", "ammo_clip": 21, "ammo_reserve": 90}},
                   "match_stats": {"kills": 9, "assists": 2, "deaths": 5, "mvps": 1, "score": 21}},
        "auth": {"token": "chiave"}
    })
}

fn letta(v: &Value) -> Partita {
    interpreta(v.to_string().as_bytes(), "chiave").unwrap().unwrap()
}

fn valore<'a>(p: &'a Partita, cosa: &str) -> Option<&'a str> {
    p.voci.iter().find(|v| v.cosa == cosa).map(|v| v.valore.as_str())
}

fn senza_persone(p: &Partita) {
    let testo = serde_json::to_string(p).unwrap();
    for x in ["Segreto", "7656119", "39734273", "7700000001", "Clan", "chiave"] {
        assert!(!testo.contains(x), "{x}: {testo}");
    }
}

#[test]
fn una_partita_di_dota() {
    let p = letta(&dota());
    assert_eq!((p.gioco.as_str(), p.fase.as_str(), p.orologio, p.punti), ("dota2", "in_corso", Some(754), Some([9, 12])));
    assert_eq!((p.personaggio.as_deref(), p.livello, p.vita, p.mana), (Some("Shadow Fiend"), Some(11), Some([0, 1200]), Some([300, 640])));
    assert_eq!((p.ritorno, p.kda, p.soldi, p.osservi), (Some(23), Some([3, 1, 7]), Some(1543), false));
    assert_eq!((valore(&p, "ultimi_colpi"), valore(&p, "oro_minuto"), valore(&p, "riscatto")), (Some("88"), Some("512"), Some("740")));
    assert!(valore(&p, "riscatto_fra").is_none());
    let r: Vec<_> = p.ricariche.iter().map(|r| (r.nome.as_str(), r.fra, r.cariche, r.oggetto)).collect();
    // niente passive, niente abilita' non ancora prese
    assert_eq!(r, [("Shadowraze1", 7, None, false), ("Black King Bar", 40, None, true), ("Magic Wand", 0, Some(12), true), ("TP", 0, Some(2), true)]);
    senza_persone(&p);
}

#[test]
fn una_partita_di_counter_strike() {
    let p = letta(&cs());
    assert_eq!((p.fase.as_str(), p.mappa.as_deref(), p.punti), ("in_corso", Some("Ancient"), Some([4, 3])));
    assert_eq!((p.vita, p.mana, p.soldi, p.kda), (Some([64, 100]), Some([90, 100]), Some(2350), Some([9, 5, 2])));
    assert_eq!((valore(&p, "arma"), valore(&p, "colpi"), valore(&p, "bomba"), valore(&p, "round")), (Some("Ak47"), Some("21 / 90"), Some("piantata"), Some("8")));
    senza_persone(&p);
    // da morti si guarda un compagno: i suoi numeri non si prendono
    let mut v = cs();
    v["player"]["steamid"] = json!("76561190000000002");
    let p = letta(&v);
    assert!(p.osservi && p.vita.is_none() && p.kda.is_none() && p.soldi.is_none() && valore(&p, "arma").is_none());
    assert_eq!(p.punti, Some([4, 3]));
}

#[test]
fn messaggi_a_meta_strani_o_di_altri() {
    // dal menu: il gioco c'e', la partita no
    assert_eq!(interpreta(br#"{"provider":{"appid":570},"player":{},"auth":{"token":"chiave"}}"#, "chiave"), Some(None));
    // scelta dell'eroe: quasi vuoto
    let p = interpreta(br#"{"provider":{"appid":"570"},"map":{"name":"dota","game_state":"DOTA_GAMERULES_STATE_HERO_SELECTION"},"hero":{"id":0},"auth":{"token":"chiave"}}"#, "chiave").unwrap().unwrap();
    assert_eq!((p.fase.as_str(), p.personaggio, p.vita, p.kda, p.ricariche.len()), ("scelta", None, None, None, 0));
    for (testo, chiave) in [
        (dota().to_string(), "altra"),
        (dota().to_string(), ""),
        (r#"{"provider":{"appid":570},"map":{"name":"dota"},"auth":{"token":""}}"#.into(), ""),
        (r#"{"provider":{"appid":570},"map":{"name":"dota"}}"#.into(), "chiave"),
        (r#"{"provider":{"appid":440},"map":{"name":"x"},"auth":{"token":"chiave"}}"#.into(), "chiave"),
        ("{ rotto".into(), "chiave"),
        (format!("{}1{}", "[".repeat(5000), "]".repeat(5000)), "chiave"),
    ] {
        assert_eq!(interpreta(testo.as_bytes(), chiave), None, "{}", testo.chars().take(80).collect::<String>());
    }
    // numeri assurdi e testo che non e' un nome
    let mut v = dota();
    v["player"]["gold"] = json!(1e300);
    v["hero"]["level"] = json!("undici");
    v["hero"]["name"] = json!("npc_dota_hero_\u{202e}<b>x\n".to_string() + &"a".repeat(500));
    let p = letta(&v);
    assert_eq!((p.soldi, p.livello), (Some(1_000_000_000), None));
    let nome = p.personaggio.unwrap();
    assert!(nome.len() <= 40 && nome.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '), "{nome}");
}

#[test]
fn il_file_si_scrive_e_si_toglie_solo_se_e_nostro() {
    let p = Prova::nuova();
    installa(&p);
    let (d, c) = (p.d.join(DOTA).join("gamestate_integration"), p.d.join(CS));
    assert!(prepara().unwrap().is_empty() && !d.exists(), "da spenta non scrive");
    let mut pronti = accendi().unwrap();
    pronti.sort();
    assert_eq!((pronti, accesa()), (vec!["Counter-Strike 2".to_string(), "Dota 2".into()], true));
    let testo = std::fs::read_to_string(d.join(FILE)).unwrap();
    assert!(testo.contains("http://127.0.0.1:47476/") && testo.contains("\"abilities\" \"1\"") && !testo.starts_with('\u{feff}'), "{testo}");
    assert!(scelta().chiave.len() == 48 && testo.contains(&scelta().chiave));
    assert!(std::fs::read_to_string(c.join(FILE)).unwrap().contains("\"player_match_stats\" \"1\""));

    // uguale non si riscrive; tolto o cambiato si rimette
    let quando = || std::fs::metadata(d.join(FILE)).unwrap().modified().unwrap();
    let prima = quando();
    std::thread::sleep(Duration::from_millis(30));
    prepara().unwrap();
    assert_eq!(quando(), prima);
    std::fs::remove_file(c.join(FILE)).unwrap();
    prepara().unwrap();
    assert!(c.join(FILE).is_file());

    // quello di un altro programma resta, e la cartella con lui
    p.file(&format!("{DOTA}/gamestate_integration/gamestate_integration_altro.cfg"), "\"altro\" {}");
    p.file(&format!("{CS}/{FILE}"), "\"non nostro\" {}");
    assert_eq!(prepara().unwrap(), ["Dota 2"]);
    spegni().unwrap();
    assert!(!accesa() && !d.join(FILE).exists() && d.join("gamestate_integration_altro.cfg").exists());
    assert_eq!(std::fs::read_to_string(c.join(FILE)).unwrap(), "\"non nostro\" {}");
    assert!(c.join("config.cfg").exists());

    // la cartella che avevamo creato, vuota, se ne va
    std::fs::remove_file(d.join("gamestate_integration_altro.cfg")).unwrap();
    accendi().unwrap();
    spegni().unwrap();
    assert!(!d.exists() && p.d.join(DOTA).join("config.cfg").exists());
}

/// Spenta col disco staccato: al ritorno il file se ne va. E un guasto in un gioco non ferma l'altro.
#[test]
fn i_file_rimasti_si_tolgono_quando_il_disco_torna() {
    let p = Prova::nuova();
    installa(&p);
    accendi().unwrap();
    let (vera, via) = (p.d.join(STEAM), p.d.join("staccato"));
    let f = p.d.join(DOTA).join("gamestate_integration").join(FILE);
    std::fs::rename(&vera, &via).unwrap();
    spegni().unwrap();
    std::fs::rename(&via, &vera).unwrap();
    assert!(f.is_file() && !accesa());
    let gira = |quando: &str, vero: &dyn Fn() -> bool| {
        let ferma = Ferma::nuovo();
        let f = ferma.clone();
        let filo = thread::spawn(move || ricevi(&f));
        finche(quando, vero);
        ferma.ferma();
        filo.join().unwrap();
    };
    gira("tolti", &|| !f.exists() && !p.d.join(CS).join(FILE).exists());
    assert!(!f.parent().unwrap().exists());
    // col Remoto acceso un file che manca torna
    accendi().unwrap();
    std::fs::remove_file(&f).unwrap();
    gira("rimesso", &|| f.is_file());
    // quello di un altro Organizer, con un'altra chiave, non si tocca
    std::fs::write(&f, format!("{FIRMA}\n{{ \"token\" \"sua\" }}\n")).unwrap();
    spegni().unwrap();
    assert!(f.is_file() && !p.d.join(CS).join(FILE).exists());
}

/// Counter-Strike viene prima: se li' non si puo' scrivere o cancellare, Dota si fa lo stesso e il guasto si dice.
#[test]
fn un_guasto_in_un_gioco_non_ferma_l_altro() {
    let p = Prova::nuova();
    installa(&p);
    accendi().unwrap();
    let (cs, dota) = (p.d.join(CS).join(FILE), p.d.join(DOTA).join("gamestate_integration").join(FILE));
    std::fs::remove_file(&cs).unwrap();
    std::fs::remove_file(&dota).unwrap();
    // al posto del file provvisorio, una cartella
    let provvisorio = cs.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir(&provvisorio).unwrap();
    assert!(prepara().is_err());
    assert!(dota.is_file() && !cs.exists());
    std::fs::remove_dir(&provvisorio).unwrap();
    prepara().unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let tenuto = std::fs::OpenOptions::new().read(true).share_mode(1).open(&cs).unwrap();
        assert!(spegni().is_err());
        assert!(cs.is_file() && !dota.exists());
        drop(tenuto);
    }
    spegni().unwrap();
    assert!(!cs.exists() && !dota.exists());
}

/// La cartella che chi usa il PC ha messo li' come collegamento resta: si toglie solo il file.
#[test]
fn un_collegamento_al_posto_della_cartella_resta() {
    let p = Prova::nuova();
    installa(&p);
    let (vera, d) = (p.d.join("altrove"), p.d.join(DOTA).join("gamestate_integration"));
    std::fs::create_dir(&vera).unwrap();
    if !crate::prova::giunzione(&d, &vera) {
        return;
    }
    accendi().unwrap();
    assert!(vera.join(FILE).is_file());
    spegni().unwrap();
    assert!(!vera.join(FILE).exists() && std::fs::symlink_metadata(&d).is_ok());
    crate::prova::togli_giunzione(&d);
}

/// La scelta cambiata da un altro Organizer (la finestra, mentre riceve la riga di comando) arriva anche qui.
#[test]
fn la_scelta_cambiata_altrove_si_rilegge() {
    let p = Prova::nuova();
    installa(&p);
    let porta = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    p.innesta("giochi.partita", porta);
    p.innesta("giochi.partita.rileggi", Duration::from_millis(50));
    let ferma = Ferma::nuovo();
    let f = ferma.clone();
    let filo = thread::spawn(move || ricevi(&f));
    let aperta = || TcpStream::connect((Ipv4Addr::LOCALHOST, porta)).is_ok();
    thread::sleep(Duration::from_millis(200));
    // solo il file, come lo lascia un altro processo
    salva(&Scelta { acceso: true, chiave: "ab".into() }).unwrap();
    finche("ascolta", aperta);
    salva(&Scelta { acceso: false, chiave: "ab".into() }).unwrap();
    finche("smette", || !aperta());
    // anche mentre la porta e' di un altro programma
    let altro = TcpListener::bind((Ipv4Addr::LOCALHOST, porta)).unwrap();
    salva(&Scelta { acceso: true, chiave: "ab".into() }).unwrap();
    finche("occupata", porta_occupata);
    salva(&Scelta { acceso: false, chiave: "ab".into() }).unwrap();
    finche("lascia perdere", || !porta_occupata());
    drop(altro);
    ferma.ferma();
    filo.join().unwrap();
}

/// Quello che si manda e quello che torna; `None` se ha chiuso senza rispondere.
fn manda(porta: u16, testata: &str, corpo: &[u8]) -> Option<String> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, porta)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(testata.as_bytes()).ok()?;
    let _ = s.write_all(corpo);
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    Some(String::from_utf8_lossy(&b).into_owned()).filter(|x| !x.is_empty())
}

fn post(lungo: usize, altro: &str) -> String {
    format!("POST /partita HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{altro}Content-Length: {lungo}\r\n\r\n")
}

fn finche(cosa: &str, vero: impl Fn() -> bool) {
    let limite = Instant::now() + Duration::from_secs(10);
    while !vero() {
        assert!(Instant::now() < limite, "mai: {cosa}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn riceve_solo_dal_gioco_e_si_spegne() {
    let p = Prova::nuova();
    installa(&p);
    let occupa = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let porta = occupa.local_addr().unwrap().port();
    drop(occupa);
    p.innesta("giochi.partita", porta);
    let ferma = Ferma::nuovo();
    let f = ferma.clone();
    let filo = thread::spawn(move || ricevi(&f));
    let aperta = || TcpStream::connect((Ipv4Addr::LOCALHOST, porta)).is_ok();
    thread::sleep(Duration::from_millis(100));
    assert!(!aperta(), "da spenta non ascolta");
    accendi().unwrap();
    finche("ascolta", aperta);

    let mut v = dota();
    let sbagliata = v.to_string();
    assert!(manda(porta, &post(sbagliata.len(), ""), sbagliata.as_bytes()).unwrap().starts_with("HTTP/1.1 200"));
    assert!(adesso().is_none(), "la chiave non e' la sua");
    v["auth"]["token"] = json!(scelta().chiave);
    let giusta = v.to_string();
    // una pagina del browser, un metodo diverso, un corpo enorme, una testata senza fine
    let origine = "Origin: https://esempio.test\r\n";
    assert!(manda(porta, &post(giusta.len(), origine), giusta.as_bytes()).is_none_or(|r| r.starts_with("HTTP/1.1 403")));
    assert!(manda(porta, "GET /partita HTTP/1.1\r\n\r\n", b"").unwrap().starts_with("HTTP/1.1 403"));
    assert!(manda(porta, &post(CORPO + 1, ""), b"{}").is_none_or(|r| r.starts_with("HTTP/1.1 403")));
    assert!(manda(porta, &"x".repeat(TESTATA * 2), b"").is_none());
    assert!(adesso().is_none());
    // chi si collega e non dice niente non ferma gli altri per piu' di due secondi
    let muto = TcpStream::connect((Ipv4Addr::LOCALHOST, porta)).unwrap();
    let r = manda(porta, &post(giusta.len(), "Expect: 100-continue\r\n"), giusta.as_bytes()).unwrap();
    assert!(r.starts_with("HTTP/1.1 100") && r.contains("HTTP/1.1 200 OK"), "{r}");
    drop(muto);
    finche("arriva", || adesso().is_some());
    assert_eq!(adesso().unwrap().personaggio.as_deref(), Some("Shadow Fiend"));

    // tornati al menu la partita non c'e' piu'
    let menu = json!({"provider": {"appid": 570}, "auth": {"token": scelta().chiave}}).to_string();
    manda(porta, &post(menu.len(), ""), menu.as_bytes()).unwrap();
    finche("finita", || adesso().is_none());

    spegni().unwrap();
    finche("non ascolta piu'", || !aperta());
    ferma.ferma();
    filo.join().unwrap();
}

#[test]
fn la_porta_presa_da_un_altro_si_dice() {
    let p = Prova::nuova();
    installa(&p);
    let altro = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    p.innesta("giochi.partita", altro.local_addr().unwrap().port());
    accendi().unwrap();
    let ferma = Ferma::nuovo();
    let f = ferma.clone();
    let filo = thread::spawn(move || ricevi(&f));
    finche("occupata", porta_occupata);
    ferma.ferma();
    filo.join().unwrap();
    assert!(!porta_occupata());
}
