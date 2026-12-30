// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! League of Legends (e Teamfight Tactics, stesso client): qui non manda il gioco, si chiede. E' la «Live Client Data
//! API» di Riot: durante la partita il client risponde su 127.0.0.1:2999, senza chiavi, e non si scrive nessun file.
//! Nella risposta ci sono i nomi di tutti i giocatori: si prendono solo i campi di [`Partita`], e solo i propri.
//! Fatto sulla documentazione, mai visto da una partita vera.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{AbilitaLol, OggettoLol, Partita, Ricarica, SchedaLol, num, testo, vero, voce};
use crate::remoto::protocollo::{GiocatoreLol, TabellaLol};

const INDIRIZZO: &str = "https://127.0.0.1:2999/liveclientdata/allgamedata";
const TEMPO: Duration = Duration::from_millis(1500);
const CORPO: u64 = 2 * 1024 * 1024;

/// La partita in corso. `None` = il client non risponde: fuori da una partita la porta e' chiusa.
pub fn adesso() -> Option<Partita> {
    let indirizzo = crate::innesto!("giochi.lol", String).unwrap_or_else(|| INDIRIZZO.to_string());
    interpreta(&serde_json::from_slice(&chiedi(&indirizzo, None)?).ok()?)
}

/// Il certificato del client e' firmato da Riot stessa, in una forma che rustls non accetta: qui non si controlla.
/// Vale solo per questo indirizzo di questo computer, senza rimandi e senza proxy.
#[allow(deprecated)] // come in rete::agente: ring, senza scambio post-quantum
pub(in crate::giochi) fn chiedi(indirizzo: &str, chi: Option<&str>) -> Option<Vec<u8>> {
    use ureq::tls::{TlsConfig, TlsProvider};
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .disable_verification(true)
        .build();
    let config = ureq::Agent::config_builder().max_redirects(0).proxy(None).timeout_global(Some(TEMPO)).tls_config(tls).build();
    let mut r = ureq::Agent::new_with_config(config).get(indirizzo);
    if let Some(chi) = chi {
        r = r.header("Authorization", chi);
    }
    let mut r = r.call().ok()?;
    r.body_mut().with_config().limit(CORPO).read_to_vec().ok()
}

/// Un testo che arriva da fuori: niente comandi ne' caratteri che girano la scrittura, e non troppo lungo.
fn pulito(t: &str) -> String {
    let invisibile = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    t.chars().filter(|c| !c.is_control() && !invisibile(*c)).take(40).collect::<String>().trim().to_string()
}

fn lista<'a>(v: &'a Value, dove: &str) -> &'a [Value] {
    v.pointer(dove).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Di che squadra e' una torre o un inibitore, dal suo nome: «Turret_TChaos_L1_P3_…» (visto in una partita vera),
/// o i formati di prima «Turret_T2_…», «Barracks_T1_C1» (T1 = ORDER, T2 = CHAOS).
fn di_chi(nome: &str) -> Option<&'static str> {
    nome.split('_').find_map(|p| match p {
        "TOrder" | "T1" | "T100" => Some("ORDER"),
        "TChaos" | "T2" | "T200" => Some("CHAOS"),
        _ => None,
    })
}

/// (abbattute da noi, abbattute a noi) fra gli eventi `evento`, il cui campo `campo` nomina quella caduta. La squadra
/// e' di chi la perde: non serve sapere chi l'ha abbattuta.
fn abbattute(eventi: &[Value], evento: &str, campo: &str, nostra: &str) -> [i64; 2] {
    let mut out = [0, 0];
    for e in eventi.iter().filter(|e| testo(e, "/EventName") == evento) {
        if let Some(sua) = di_chi(testo(e, &format!("/{campo}")))
            && let Some(x) = out.get_mut(usize::from(sua == nostra))
        {
            *x += 1;
        }
    }
    out
}

/// Quello che si e' e si ha: le abilita' stanno in `activePlayer`, il resto nella propria riga di `allPlayers`.
fn scheda(v: &Value, mio: &Value, eroe: Option<&str>) -> SchedaLol {
    let icona = |id: String| Some(id).filter(|x| super::super::negozio::nome_interno(x)).unwrap_or_default();
    let abilita = [("P", "Passive"), ("Q", "Q"), ("W", "W"), ("E", "E"), ("R", "R")]
        .into_iter()
        .filter_map(|(tasto, campo)| {
            let a = v.pointer(&format!("/activePlayer/abilities/{campo}"))?;
            Some(AbilitaLol {
                tasto: tasto.into(),
                nome: pulito(testo(a, "/displayName")),
                livello: num(a, "/abilityLevel"),
                icona: eroe.map(|e| icona(format!("c_{e}_{}", tasto.to_ascii_lowercase()))).unwrap_or_default(),
            })
        })
        .filter(|a| !a.nome.is_empty())
        .collect();
    let incantesimi = ["summonerSpellOne", "summonerSpellTwo"]
        .into_iter()
        .filter_map(|quale| {
            let a = mio.pointer(&format!("/summonerSpells/{quale}"))?;
            // «GeneratedTip_SummonerSpell_SummonerHeal_DisplayName»
            let interno = testo(a, "/rawDisplayName").split('_').nth(2).unwrap_or_default().to_ascii_lowercase();
            Some(AbilitaLol {
                nome: pulito(testo(a, "/displayName")),
                icona: if interno.is_empty() { String::new() } else { icona(format!("s_{interno}")) },
                ..AbilitaLol::default()
            })
        })
        .filter(|a| !a.nome.is_empty())
        .collect();
    let mut oggetti: Vec<OggettoLol> = lista(mio, "/items")
        .iter()
        .take(12)
        .filter_map(|o| {
            Some(OggettoLol {
                id: num(o, "/itemID").filter(|n| (1..1_000_000).contains(n))?.to_string(),
                nome: pulito(testo(o, "/displayName")),
                quanti: num(o, "/count").unwrap_or(1),
                casella: num(o, "/slot").unwrap_or(0),
            })
        })
        .collect();
    oggetti.sort_by_key(|o| o.casella);
    let runa_icona = num(mio, "/runes/keystone/id").filter(|n| (1..1_000_000).contains(n)).map(|n| format!("r_{n}")).unwrap_or_default();
    SchedaLol { abilita, incantesimi, oggetti, runa: pulito(testo(mio, "/runes/keystone/displayName")), runa_icona }
}

/// Tutti i giocatori e le squadre, per il riepilogo. I nomi servono solo qui dentro, a capire di chi e' un evento.
fn tabella(v: &Value, mio: &Value) -> TabellaLol {
    let nostra = testo(mio, "/team");
    let giocatori = lista(v, "/allPlayers");
    let eventi = lista(v, "/events/Events");
    let suo = |g: &Value, nome: &str| {
        !nome.is_empty() && ["/riotId", "/riotIdGameName", "/summonerName"].iter().any(|c| testo(g, c) == nome)
    };
    let righe: Vec<GiocatoreLol> = giocatori
        .iter()
        .take(16)
        .map(|g| {
            let conta = |evento: &str, chi: &str, serie: Option<i64>| {
                eventi.iter().filter(|e| testo(e, "/EventName") == evento && suo(g, testo(e, chi)) && serie.is_none_or(|n| num(e, "/KillStreak") == Some(n))).count() as i64
            };
            let mut stat: Vec<(String, i64)> = [
                ("livello", "/level"),
                ("kill", "/scores/kills"),
                ("morti", "/scores/deaths"),
                ("assist", "/scores/assists"),
                ("cs", "/scores/creepScore"),
                ("visione", "/scores/wardScore"),
            ]
            .iter()
            .filter_map(|(nome, dove)| Some(((*nome).to_string(), g.pointer(dove).and_then(Value::as_f64)?.round() as i64)))
            .collect();
            let oggetti = lista(g, "/items");
            if !oggetti.is_empty() {
                let valore = oggetti.iter().map(|o| num(o, "/price").unwrap_or(0) * num(o, "/count").unwrap_or(1)).sum();
                stat.push(("valore".into(), valore));
            }
            for (nome, serie) in [("doppie", 2), ("triple", 3), ("quadruple", 4), ("penta", 5)] {
                let n = conta("Multikill", "/KillerName", Some(serie));
                if n > 0 {
                    stat.push((nome.into(), n));
                }
            }
            if conta("FirstBlood", "/Recipient", None) > 0 {
                stat.push(("primo_sangue".into(), 1));
            }
            let scheda = scheda(v, g, None);
            GiocatoreLol {
                nostro: testo(g, "/team") == nostra,
                io: std::ptr::eq(g, mio),
                campione: pulito(testo(g, "/championName")),
                eroe: testo(g, "/rawChampionName")
                    .rsplit_once('_')
                    .map(|x| x.1.to_ascii_lowercase())
                    .filter(|x| super::super::negozio::nome_interno(x))
                    .unwrap_or_default(),
                stat,
                oggetti: scheda.oggetti.into_iter().map(|o| o.id).collect(),
                incantesimi: scheda.incantesimi.into_iter().map(|a| a.icona).collect(),
                runa_icona: scheda.runa_icona,
            }
        })
        .collect();
    let somma = |cosa: &str, nostro: bool| {
        righe.iter().filter(|r| r.nostro == nostro).flat_map(|r| &r.stat).filter(|x| x.0 == cosa).map(|x| x.1).sum::<i64>()
    };
    let mut squadre: Vec<(String, i64, i64)> = ["kill", "valore"].iter().map(|c| ((*c).to_string(), somma(c, true), somma(c, false))).collect();
    for (nome, evento) in [("torri", "TurretKilled"), ("inibitori", "InhibKilled")] {
        let [a, b] = abbattute(eventi, evento, evento, nostra);
        squadre.push((nome.into(), a, b));
    }
    for (nome, evento) in [("draghi", "DragonKill"), ("baroni", "BaronKill")] {
        let presi: Vec<Option<bool>> = eventi
            .iter()
            .filter(|e| testo(e, "/EventName") == evento)
            .map(|e| giocatori.iter().find(|g| suo(g, testo(e, "/KillerName"))).map(|g| testo(g, "/team") == nostra))
            .collect();
        // uno che non si sa di chi sia: meglio niente che un conto sbagliato
        if presi.iter().all(Option::is_some) {
            let noi = presi.iter().filter(|x| **x == Some(true)).count() as i64;
            squadre.push((nome.into(), noi, presi.len() as i64 - noi));
        }
    }
    let campione = [
        ("vita_max", "maxHealth", 1.0),
        ("ad", "attackDamage", 1.0),
        ("ap", "abilityPower", 1.0),
        ("armatura", "armor", 1.0),
        ("resistenza", "magicResist", 1.0),
        ("velocita_attacco", "attackSpeed", 100.0),
        ("movimento", "moveSpeed", 1.0),
        ("celerita", "abilityHaste", 1.0),
    ]
    .iter()
    .filter_map(|(nome, campo, per)| {
        let x = v.pointer(&format!("/activePlayer/championStats/{campo}")).and_then(Value::as_f64)?;
        Some(((*nome).to_string(), (x * per).round() as i64))
    })
    .collect();
    TabellaLol { giocatori: righe, squadre, campione, dal_client: false, partita: None }
}

pub(super) fn interpreta(v: &Value) -> Option<Partita> {
    let orologio = num(v, "/gameData/gameTime")?;
    let chi = |x: &Value| {
        let id = testo(x, "/riotId");
        if id.is_empty() { testo(x, "/summonerName").to_string() } else { id.to_string() }
    };
    let io = v.pointer("/activePlayer").map(chi).unwrap_or_default();
    let giocatori = lista(v, "/allPlayers");
    let mio = giocatori.iter().find(|g| !io.is_empty() && chi(g) == io);
    let eventi = lista(v, "/events/Events");
    let fine = eventi.iter().find(|e| testo(e, "/EventName") == "GameEnd");
    let finita = fine.is_some();
    // detto dal punto di vista di chi gioca
    let esito = match fine.map(|e| testo(e, "/Result")) {
        Some("Win") => "vinta",
        Some("Lose") => "persa",
        _ => "",
    };
    let punti = mio.map(|m| {
        let mut p = [0, 0];
        for g in giocatori {
            let altra = usize::from(testo(g, "/team") != testo(m, "/team"));
            if let Some(x) = p.get_mut(altra) {
                *x += num(g, "/scores/kills").unwrap_or(0);
            }
        }
        p
    });
    let squadra = mio.map(|m| testo(m, "/team")).filter(|s| matches!(*s, "ORDER" | "CHAOS"));
    let torri = squadra.map(|s| abbattute(eventi, "TurretKilled", "TurretKilled", s));
    let inibitori = squadra.map(|s| abbattute(eventi, "InhibKilled", "InhibKilled", s));
    let io_dato = |campo: &str| num(v, &format!("/activePlayer/championStats/{campo}"));
    let coppia = |a: &str, b: &str| Some([io_dato(a)?, io_dato(b)?]).filter(|x| x[1] > 0);
    let oggetti = mio.map(|m| lista(m, "/items")).unwrap_or_default();
    // il nome mostrato e' tradotto: quello interno sta in «game_character_displayname_MonkeyKing»
    let eroe = mio
        .and_then(|m| testo(m, "/rawChampionName").rsplit_once('_'))
        .map(|x| x.1.to_ascii_lowercase())
        .filter(|x| super::super::negozio::nome_interno(x));
    let lol = mio.map(|m| Box::new(scheda(v, m, eroe.as_deref())));
    Some(Partita {
        tabella: mio.map(|m| Box::new(tabella(v, m))),
        esito: esito.into(),
        lol,
        mappa_numero: num(v, "/gameData/mapNumber"),
        eroe,
        gioco: "lol".into(),
        // il catalogo e' quello della Landa: in Teamfight Tactics (mappa 22) non c'entra
        negozio: testo(v, "/gameData/gameMode") != "TFT" && num(v, "/gameData/mapNumber") != Some(22),
        fase: if finita { "finita" } else { "in_corso" }.into(),
        orologio: Some(orologio),
        punti,
        torri,
        inibitori,
        personaggio: mio.map(|m| pulito(testo(m, "/championName"))).filter(|x| !x.is_empty()),
        livello: num(v, "/activePlayer/level"),
        vita: coppia("currentHealth", "maxHealth"),
        // energia, furia e simili non sono mana: non si mostrano col nome sbagliato
        mana: coppia("resourceValue", "resourceMax").filter(|_| testo(v, "/activePlayer/championStats/resourceType") == "MANA"),
        ritorno: mio.filter(|m| vero(m, "/isDead")).and_then(|m| num(m, "/respawnTimer")).filter(|x| *x > 0),
        kda: mio.and_then(|m| super::kda(m, "/scores")),
        soldi: num(v, "/activePlayer/currentGold"),
        voci: voce("ultimi_colpi", mio.and_then(|m| num(m, "/scores/creepScore"))).into_iter().collect(),
        // i tempi di ricarica il client non li dice: solo cosa si ha
        ricariche: oggetti
            .iter()
            .take(12)
            .map(|o| Ricarica { nome: pulito(testo(o, "/displayName")), fra: 0, cariche: num(o, "/count").filter(|x| *x > 1), oggetto: true })
            .filter(|r| !r.nome.is_empty())
            .collect(),
        ..Partita::default()
    })
}
