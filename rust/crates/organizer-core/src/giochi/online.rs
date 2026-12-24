// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quello che di un gioco si sa solo dalla rete: se si gioca online e contro chi (le categorie del negozio di
//! Steam, che valgono anche per lo stesso gioco preso altrove), l'anti-cheat che la sua scheda su Steam dichiara
//! e l'elenco degli anti-cheat di oggi ([`anticheat::aggiorna`]). Solo quando lo si chiede: Steam riceve i nomi dei giochi. La risposta resta fra i dati
//! del programma, e [`super::trova`] la rimette su ogni gioco.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Gioco, Stato, anticheat, id_di_steam, puo_essere_di_steam};
use crate::base::{Errore, Esito, Ferma};
use crate::rete::{self, Richiesta};
use crate::{ambiente, condiviso, t, tf};

/// Dal nome al numero del gioco su Steam.
const CERCA: &str = "https://store.steampowered.com/api/storesearch/";
/// Le schede di tanti giochi in una volta sola.
const SCHEDE: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const ALLA_VOLTA: usize = 50;
/// Dopo quanti errori di fila non si insiste.
const DI_FILA: usize = 3;

/// Con chi si gioca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gioca {
    /// da soli
    Soli,
    /// in piu' persone, ma sullo stesso schermo o in rete locale
    Vicini,
    /// online; Steam non dice se contro altri o insieme
    Online,
    /// online insieme ad altri, non contro
    Insieme,
    /// online contro altri: qui un anti-cheat c'e' quasi sempre
    Contro,
}

impl Gioca {
    pub fn online(self) -> bool {
        matches!(self, Gioca::Online | Gioca::Insieme | Gioca::Contro)
    }
}

/// Dalle categorie di Steam.
fn gioca(categorie: &[u64]) -> Option<Gioca> {
    let ha = |quali: &[u64]| quali.iter().any(|c| categorie.contains(c));
    if ha(&[36, 20]) {
        Some(Gioca::Contro) // «Online PvP», «MMO»
    } else if ha(&[38]) {
        Some(Gioca::Insieme) // «Online Co-op»
    } else if ha(&[27, 8]) {
        Some(Gioca::Online) // «Cross-Platform Multiplayer», e l'anti-cheat di Valve che c'e' solo in rete
    } else if ha(&[37, 39, 47, 48]) {
        Some(Gioca::Vicini) // contro o insieme, sullo stesso schermo o in rete locale
    } else if ha(&[24]) {
        // «Shared/Split Screen»: con «Multi-player» o «Co-op» e nient'altro, Steam non dice se anche online
        (!ha(&[1, 9])).then_some(Gioca::Vicini)
    } else if ha(&[1, 9, 49]) {
        Some(Gioca::Online) // «Multi-player» e basta
    } else if ha(&[2]) {
        Some(Gioca::Soli)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Scheda {
    gioca: Option<Gioca>,
    /// «Valve Anti-Cheat enabled»
    vac: bool,
    /// l'anti-cheat che la scheda dichiara, col nome che usiamo qui; «?» = lo dichiara, ma la risposta non dice quale
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dichiarato: Option<String>,
    /// ... e che lavora con un driver di sistema («Uses Kernel Level Anti-Cheat»)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    nel_sistema: bool,
    /// Steam non ha mandato i dettagli, o le categorie: di quelli vale quello che si sapeva
    #[serde(skip)]
    senza_dettagli: bool,
    #[serde(skip)]
    senza_categorie: bool,
}

/// Dalla dichiarazione della scheda («Uses Anti-Cheat Software»): chi vende il gioco la scrive da se', e non tutti
/// la scrivono. Se c'e' la voce, anche vuota, l'anti-cheat c'e': il nome arriva solo quando e' uno di quelli che
/// Steam ha in elenco, non quando e' scritto a mano (visto il 24/12/2026 su cinque pagine con la voce vuota).
fn dichiarato(v: &Value) -> Option<String> {
    let nome = v.as_object()?.get("name").and_then(Value::as_str).and_then(anticheat::nostro);
    Some(nome.filter(|n| !n.is_empty()).unwrap_or_else(|| "?".to_string()))
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saputi {
    /// col numero di Steam
    #[serde(default)]
    per_id: BTreeMap<u32, Scheda>,
    /// presi altrove: col nome, come lo scrive [`anticheat::chiave`]
    #[serde(default)]
    per_nome: BTreeMap<String, Scheda>,
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_online.json")
}

/// Si puo' rifare in ogni momento: uno che non si legge vale come nessuno.
fn carica() -> Saputi {
    std::fs::read(file()).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default()
}

/// Mette su ogni gioco quello che si e' saputo l'ultima volta.
pub(super) fn riporta(giochi: &mut [Gioco]) {
    let s = carica();
    for g in giochi {
        let scheda = match id_di_steam(g) {
            Some(id) => s.per_id.get(&id),
            None => s.per_nome.get(&anticheat::chiave(&g.nome)),
        };
        let Some(x) = scheda else { continue };
        g.online = x.gioca.or(g.online);
        if x.vac && puo_essere_di_steam(g) && !g.anticheat.iter().any(|a| a == anticheat::VAC) {
            g.anticheat.push(anticheat::VAC.to_string());
        }
        // quello di Valve c'e' solo nella copia di Steam; uno senza nome non aggiunge niente a chi ne ha gia' uno
        let suo = x.dichiarato.as_deref().filter(|d| *d != anticheat::VAC || puo_essere_di_steam(g));
        g.driver |= suo.is_some() && x.nel_sistema;
        match suo {
            Some("?") if g.anticheat.is_empty() => g.anticheat.push(t(anticheat::PROPRIO)),
            Some(d) if d != "?" && !g.anticheat.iter().any(|a| a == d) => g.anticheat.push(d.to_string()),
            _ => {}
        }
    }
}

/// Quando si e' chiesto l'ultima volta; `None` = mai.
pub fn quando() -> Option<SystemTime> {
    std::fs::metadata(file()).ok()?.modified().ok()
}

/// Cambia quando [`controlla`] ha portato qualcosa di nuovo: chi ha letto i giochi prima li deve rileggere.
pub fn versione() -> [Option<SystemTime>; 2] {
    [quando(), anticheat::quando()]
}

#[derive(Debug, Default, PartialEq)]
pub struct Fatto {
    /// i giochi di cui Steam ha detto qualcosa
    pub trovati: usize,
    /// cosa non e' riuscito: il resto vale lo stesso
    pub problemi: Vec<String>,
}

fn leggi(url: &str, valori: &[(&str, &str)]) -> Esito<Value> {
    let r = Richiesta::get(&format!("{url}?{}", rete::codifica_query(valori)))
        .intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(20))
        .tetto(4 << 20);
    let dati = rete::scarica(&r).map_err(|e| Errore::valore(e.to_string()))?;
    serde_json::from_slice(&dati).map_err(|_| Errore::valore(t("La risposta del sito non si capisce.")))
}

/// Il numero su Steam del gioco che si chiama proprio cosi'; uno che gli somiglia no, sarebbe un altro. Con due che si
/// chiamano uguale non si sa quale dei due.
fn id_dal_nome(nome: &str) -> Esito<Option<u32>> {
    let v = leggi(CERCA, &[("term", nome), ("l", "english"), ("cc", "US")])?;
    let k = anticheat::chiave(nome);
    let voci = v.pointer("/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let di = |x: &Value, campo: &str| x.get(campo).and_then(Value::as_str).unwrap_or_default().to_string();
    let suoi = voci.iter().filter(|x| di(x, "type") == "app" && anticheat::chiave(&di(x, "name")) == k);
    let mut id: Vec<u32> = suoi.filter_map(|x| x.get("id")?.as_u64()?.try_into().ok()).collect();
    id.dedup();
    Ok(if let [uno] = id[..] { Some(uno) } else { None })
}

fn schede(id: &[u32]) -> Esito<BTreeMap<u32, Scheda>> {
    let voci: Vec<Value> = id.iter().map(|i| serde_json::json!({ "appid": i })).collect();
    // coi dettagli in piu' arriva anche la dichiarazione dell'anti-cheat
    let cosa = serde_json::json!({ "include_extra_details": true });
    let chiesto = serde_json::json!({ "ids": voci, "context": { "language": "english", "country_code": "US" }, "data_request": cosa });
    let v = leggi(SCHEDE, &[("input_json", &chiesto.to_string())])?;
    let Some(voci) = v.pointer("/response/store_items").and_then(Value::as_array) else {
        return Err(Errore::valore(t("La risposta del sito non si capisce.")));
    };
    let una = |x: &Value| {
        let id: u32 = x.get("appid")?.as_u64()?.try_into().ok()?;
        let voce = x.pointer("/extra_details/anticheat");
        let dichiarato = voce.and_then(dichiarato);
        let categorie = x.get("categories").and_then(Value::as_object);
        let senza_categorie = categorie.is_none();
        if senza_categorie && dichiarato.is_none() {
            return None; // ritirato, o la risposta non dice niente
        }
        let categorie: Vec<u64> =
            categorie.into_iter().flat_map(|c| c.values()).filter_map(Value::as_array).flatten().filter_map(Value::as_u64).collect();
        let nel_sistema = voce.and_then(|v| v.get("kernel_mode")).and_then(Value::as_bool).unwrap_or(false);
        let senza_dettagli = x.get("extra_details").is_none();
        Some((id, Scheda { gioca: gioca(&categorie), vac: categorie.contains(&8), dichiarato, nel_sistema, senza_dettagli, senza_categorie }))
    };
    Ok(voci.iter().filter_map(una).collect())
}

/// Chiede a Steam dei giochi e a GitHub l'elenco degli anti-cheat. Quello che non riesce si dice, e il resto si tiene.
pub fn controlla(giochi: &[Gioco], ferma: &Ferma, av: &dyn Fn(usize, usize)) -> Esito<Fatto> {
    let mut fatto = Fatto::default();
    if let Err(e) = anticheat::aggiorna() {
        fatto.problemi.push(format!("GitHub: {e}"));
    }
    let mut id: Vec<u32> = giochi.iter().filter_map(id_di_steam).collect();
    // gli altri si cercano per nome, una volta sola ognuno; un nome di due lettere non dice niente. Quelli che non ci
    // sono piu' non si chiedono: aggiunti a mano, il loro nome l'ha scritto l'utente
    let ci_sono = giochi.iter().filter(|g| id_di_steam(g).is_none() && !matches!(g.stato, Stato::Manca | Stato::SenzaProgramma));
    let mut nomi: Vec<(String, &str)> = ci_sono.map(|g| (anticheat::chiave(&g.nome), &*g.nome)).collect();
    nomi.retain(|(k, _)| k.chars().count() > 2);
    nomi.sort();
    nomi.dedup_by(|a, b| a.0 == b.0);
    // prima quelli mai saputi: se ci si ferma a meta', la volta dopo si va avanti
    let saputi = carica().per_nome;
    nomi.sort_by_key(|(k, _)| saputi.contains_key(k));
    let mut trovati: Vec<(String, u32)> = Vec::new();
    let mut di_steam = None;
    let (mut errori, mut saltati) = (0, 0);
    for (n, (k, nome)) in nomi.iter().enumerate() {
        if ferma.richiesto() {
            break;
        }
        av(n, nomi.len());
        match id_dal_nome(nome) {
            Ok(x) => {
                trovati.extend(x.map(|x| (k.clone(), x)));
                errori = 0;
            }
            Err(e) => {
                di_steam = Some(e);
                errori += 1;
                saltati += 1;
                if errori == DI_FILA {
                    saltati += nomi.len() - n - 1;
                    break;
                }
            }
        }
    }
    let fermato = ferma.richiesto();
    if fermato {
        id.clear(); // si finisce solo con quelli gia' trovati: quello che si sa si scrive
    }
    id.extend(trovati.iter().map(|(_, i)| *i));
    id.sort_unstable();
    id.dedup();
    let mut nuove = BTreeMap::new();
    for pezzo in id.chunks(ALLA_VOLTA) {
        if ferma.richiesto() && !fermato {
            break;
        }
        match schede(pezzo) {
            Ok(x) => nuove.extend(x),
            Err(e) => {
                di_steam = Some(e);
                break;
            }
        }
    }
    fatto.problemi.extend(di_steam.map(|e| format!("Steam: {e}")));
    if saltati > 0 {
        fatto.problemi.push(tf("Giochi cercati per nome senza una risposta: {0}. Riprova più tardi: si ricomincia da loro.", &[&saltati]));
    }
    fatto.trovati = nuove.len();
    if !nuove.is_empty() {
        ricorda(trovati, nuove)?;
    }
    if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(fatto) }
}

fn ricorda(trovati: Vec<(String, u32)>, mut nuove: BTreeMap<u32, Scheda>) -> Esito<()> {
    let f = file();
    condiviso::sotto_lucchetto(&f, || {
        let mut s = carica();
        for (i, x) in &mut nuove {
            let Some(prima) = s.per_id.get(i) else { continue };
            if x.senza_dettagli {
                (x.dichiarato, x.nel_sistema) = (prima.dichiarato.clone(), prima.nel_sistema);
            }
            if x.senza_categorie {
                (x.gioca, x.vac) = (prima.gioca, prima.vac);
            }
        }
        for (k, i) in trovati {
            if let Some(x) = nuove.get(&i) {
                s.per_nome.insert(k, x.clone());
            }
        }
        s.per_id.append(&mut nuove);
        let testo = serde_json::to_string(&s).map_err(|e| Errore::valore(e.to_string()))?;
        Ok(condiviso::scrivi(&f, &testo)?)
    })?
}

#[cfg(test)]
mod prove {
    #![allow(clippy::unwrap_used)]
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::giochi::Negozio;
    use crate::prova::Prova;
    use crate::rete::{ErroreRete, ScaricaFinto};

    fn gioco(nome: &str, negozio: Negozio, id: &str) -> Gioco {
        Gioco { nome: nome.into(), negozio, id: id.into(), ..Default::default() }
    }

    fn elenco(quanti: usize) -> String {
        let mut v: Vec<Value> = (0..quanti).map(|i| serde_json::json!({"name": format!("Finto {i}"), "anticheats": ["Easy Anti-Cheat"], "storeIds": {}})).collect();
        v.push(serde_json::json!({"name": "Nuovissimo", "anticheats": ["Ricochet", "FACEIT"], "storeIds": {"steam": "9999930"}}));
        Value::from(v).to_string()
    }

    /// La rete finta: chi ha chiesto cosa, e cosa risponde Steam.
    fn rete(p: &Prova, elenco: Result<String, ErroreRete>) -> Arc<Mutex<Vec<String>>> {
        let chiesti = Arc::new(Mutex::new(Vec::new()));
        let (c, elenco) = (chiesti.clone(), Mutex::new(Some(elenco)));
        let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
            c.lock().unwrap().push(r.url.clone());
            if r.url.contains("term=Doppio") {
                return Ok(br#"{"items":[{"type":"app","name":"Doppio","id":9999940},{"type":"sub","name":"Doppio","id":9999932},{"type":"app","name":"DOPPIO","id":9999931}]}"#.to_vec());
            }
            if r.url.contains("term=Guasto") {
                return Err(ErroreRete::Http(502));
            }
            if r.url.starts_with(CERCA) {
                return Ok(br#"{"total":2,"items":[{"type":"app","name":"Drago IV: Colonna sonora","id":9},{"type":"app","name":"Drago\u00ae IV","id":9999931}]}"#.to_vec());
            }
            if r.url.starts_with(SCHEDE) {
                return Ok(br#"{"response":{"store_items":[
                    {"appid":9999930,"success":1,"categories":{"supported_player_categoryids":[2,1,49,36],"feature_categoryids":[22,8]},
                     "extra_details":{"anticheat":{"kernel_mode":true,"uninstall_completely":true,"name":"Easy Anti-Cheat","name_loc":"Store_AntiCheat_Type_easyac"}}},
                    {"appid":9999931,"success":1,"categories":{"supported_player_categoryids":[2,1,38]},"extra_details":{"anticheat":{"kernel_mode":true}}},
                    {"appid":9999932,"success":1,"categories":{"supported_player_categoryids":[2]},"extra_details":{"is_free":false}},
                    {"appid":9999933,"success":42}]}}"#.to_vec());
            }
            elenco.lock().unwrap().take().unwrap_or(Err(ErroreRete::Http(404))).map(String::into_bytes)
        });
        p.innesta("rete.scarica", finto);
        chiesti
    }

    fn giochi() -> Vec<Gioco> {
        vec![
            gioco("Nuovissimo", Negozio::Steam, "9999930"),
            gioco("Drago IV", Negozio::Battlenet, "x"),
            gioco("DRAGO IV", Negozio::AMano, "y"),
            gioco("Solo", Negozio::Steam, "9999932"),
            gioco("Ritirato", Negozio::Steam, "9999933"),
            gioco("Ab", Negozio::AMano, "z"),
        ]
    }

    #[test]
    fn con_chi_si_gioca() {
        for (categorie, voluto) in [
            (&[2_u64, 22][..], Some(Gioca::Soli)),
            (&[1, 27, 8], Some(Gioca::Online)),
            (&[1, 9, 8], Some(Gioca::Online)),
            (&[2, 1, 49, 36, 9, 38], Some(Gioca::Contro)),
            (&[2, 1, 9, 38, 39], Some(Gioca::Insieme)),
            (&[2, 1, 24, 39], Some(Gioca::Vicini)),
            (&[2, 24], Some(Gioca::Vicini)),
            (&[2, 1, 24], None),
            (&[2, 1, 9, 24, 8], Some(Gioca::Online)),
            (&[1, 20], Some(Gioca::Contro)),
            (&[22], None),
        ] {
            assert_eq!(gioca(categorie), voluto, "{categorie:?}");
        }
    }

    #[test]
    fn si_chiede_e_si_ricorda() {
        let p = Prova::nuova();
        let chiesti = rete(&p, Ok(elenco(400)));
        let mut v = giochi();
        riporta(&mut v);
        assert!(v.iter().all(|g| g.online.is_none()), "senza chiedere non si sa");
        let fatto = controlla(&v, &Ferma::nuovo(), &|_, _| {}).unwrap();
        assert_eq!(fatto, Fatto { trovati: 3, problemi: vec![] });
        // l'elenco, un nome solo per i due «Drago IV» (e niente per «Ab»), una richiesta per tutte le schede
        let c = chiesti.lock().unwrap().clone();
        assert_eq!(c.len(), 3, "{c:?}");
        assert!(c[1].to_lowercase().contains("term=drago") && c[2].contains("9999930") && c[2].contains("include_extra_details"));
        riporta(&mut v);
        let di = |i: usize| (v[i].online, v[i].anticheat.clone());
        // la categoria di Steam e quello che la scheda dichiara
        assert_eq!(di(0), (Some(Gioca::Contro), vec!["VAC".to_string(), "Easy Anti-Cheat".to_string()]));
        // dichiarato senza nome: vale anche per lo stesso gioco preso altrove
        assert_eq!((di(1), di(2)), ((Some(Gioca::Insieme), vec![t(anticheat::PROPRIO)]), (Some(Gioca::Insieme), vec![t(anticheat::PROPRIO)])));
        assert_eq!((di(3), di(4).0, di(5).0), ((Some(Gioca::Soli), vec![]), None, None));
        // a rifarlo non si ripete niente, e chi ha gia' un nome non prende quello senza
        riporta(&mut v);
        assert_eq!((v[0].anticheat.len(), v[1].anticheat.len()), (2, 1));
        let mut gia = vec![Gioco { anticheat: vec!["Warden".into()], ..gioco("Drago IV", Negozio::Battlenet, "x") }];
        riporta(&mut gia);
        assert_eq!(gia[0].anticheat, ["Warden"]);
        // dichiarato nel sistema: lo dice anche a chi legge, col nome o senza
        assert_eq!(v.iter().map(|g| g.driver).collect::<Vec<_>>(), [true, true, true, false, false, false]);
        // il nome che si trova dopo, nell'elenco o nella cartella, prende il posto di quello senza nome
        let mut elenco = Gioco { nome: "Valorant".into(), anticheat: vec![t(anticheat::PROPRIO)], ..v[1].clone() };
        super::super::riconosci(&mut elenco, &Ferma::nuovo());
        assert_eq!(elenco.anticheat, ["Vanguard"]);
        super::super::riconosci(&mut v[1], &Ferma::nuovo());
        assert_eq!(v[1].anticheat, [t(anticheat::PROPRIO)], "se non se ne trova un altro resta");
        // l'elenco nuovo vale subito, e quello del programma resta
        assert_eq!(anticheat::di("Nuovissimo", Some(9_999_930), None, &|| false), ["RICOCHET"]);
        assert_eq!(anticheat::di("x", Some(730), None, &|| false), ["VAC"]);
    }

    /// Un sito che non risponde, o risponde altro, non porta via quello che si sapeva.
    #[test]
    fn quello_che_non_riesce_si_dice() {
        let p = Prova::nuova();
        rete(&p, Ok(elenco(400)));
        controlla(&giochi(), &Ferma::nuovo(), &|_, _| {}).unwrap();
        for risposta in [Ok(elenco(3)), Ok("<html>".to_string()), Err(ErroreRete::Http(500))] {
            rete(&p, risposta);
            let fatto = controlla(&giochi(), &Ferma::nuovo(), &|_, _| {}).unwrap();
            assert!(fatto.trovati == 3 && fatto.problemi.len() == 1 && fatto.problemi[0].starts_with("GitHub: "), "{fatto:?}");
            assert_eq!(anticheat::di("Nuovissimo", None, None, &|| false), ["RICOCHET"]);
        }
        // un nome andato storto non ferma gli altri; tre di fila si'
        let guasto = |n: usize| gioco(&format!("Guasto {n}"), Negozio::Epic, "g");
        rete(&p, Ok(elenco(400)));
        let fatto = controlla(&[guasto(1), gioco("Drago IV", Negozio::Epic, "x")], &Ferma::nuovo(), &|_, _| {}).unwrap();
        assert!(fatto.trovati == 3 && fatto.problemi.len() == 2 && fatto.problemi[1].contains(": 1."), "{fatto:?}");
        let chiesti = rete(&p, Ok(elenco(400)));
        let tanti: Vec<Gioco> = (0..9).map(guasto).collect();
        let fatto = controlla(&tanti, &Ferma::nuovo(), &|_, _| {}).unwrap();
        assert!(fatto.problemi[1].contains(": 9.") && chiesti.lock().unwrap().len() == 4, "{fatto:?}");
        let tutto_giu: ScaricaFinto = Arc::new(|_: &Richiesta| Err(ErroreRete::Http(503)));
        p.innesta("rete.scarica", tutto_giu);
        let fatto = controlla(&giochi(), &Ferma::nuovo(), &|_, _| {}).unwrap();
        assert_eq!((fatto.trovati, fatto.problemi.len()), (0, 3));
        let mut v = giochi();
        riporta(&mut v);
        assert_eq!(v[0].online, Some(Gioca::Contro));
        let ferma = Ferma::nuovo();
        ferma.ferma();
        assert!(matches!(controlla(&giochi(), &ferma, &|_, _| {}), Err(Errore::Annullato)));
    }

    /// Due che si chiamano uguale, uno che non c'e' piu', una copia di un altro negozio, e il pulsante «Ferma».
    #[test]
    fn dal_nome_solo_quando_e_sicuro() {
        let p = Prova::nuova();
        let chiesti = rete(&p, Ok(elenco(400)));
        let sparito = Gioco { stato: Stato::Manca, ..gioco("Cartella di una persona", Negozio::AMano, "z") };
        let ferma = Ferma::nuovo();
        let mut v = vec![gioco("Doppio", Negozio::Epic, "d"), sparito, gioco("Drago IV", Negozio::Gog, "x"), gioco("Drago IV", Negozio::AMano, "y")];
        // «Ferma» all'ultimo nome: quello che si sa gia' resta
        let fermato = controlla(&v, &ferma, &|n, _| if n == 1 { ferma.ferma() });
        assert!(matches!(fermato, Err(Errore::Annullato)));
        assert!(!chiesti.lock().unwrap().iter().any(|u| u.contains("persona")), "{chiesti:?}");
        let di_valve = Scheda { gioca: Some(Gioca::Insieme), vac: true, dichiarato: Some("VAC".into()), ..Default::default() };
        ricorda(vec![("dragoiv".into(), 5)], BTreeMap::from([(5, di_valve)])).unwrap();
        riporta(&mut v);
        assert_eq!((v[0].online, v[1].online, v[2].online), (None, None, Some(Gioca::Insieme)));
        assert!(v[2].anticheat.is_empty() && v[3].anticheat == ["VAC"], "quello di Valve c'e' solo nella copia di Steam");
        assert!(quando().is_some());
    }

    /// Quello che la scheda dichiara, coi nomi che usiamo qui; e un file scritto da una versione di prima si legge.
    #[test]
    fn l_anticheat_dichiarato_dalla_scheda() {
        let di = |x: &str| dichiarato(&serde_json::from_str(x).unwrap());
        assert_eq!(di(r#"{"kernel_mode":true,"name":"Denuvo","name_loc":"x"}"#).as_deref(), Some("Denuvo Anti-Cheat"));
        assert_eq!(di(r#"{"name":"VAC (Valve Anti-Cheat)"}"#).as_deref(), Some("VAC"));
        assert_eq!(di(r#"{"kernel_mode":true,"name":"Anti-Cheat Expert (ACE)"}"#).as_deref(), Some("Anti-Cheat Expert (ACE)"));
        assert_eq!(di(r#"{"kernel_mode":true,"name":"SARD Anti-Cheat"}"#).as_deref(), Some("SARD"));
        // la voce c'e', il nome no (o non si legge): dichiarato lo stesso
        for senza in ["{}", r#"{"kernel_mode":true}"#, r#"{"kernel_mode":false}"#, r#"{"boot_protection":true}"#, r#"{"name":""}"#, r#"{"name":7}"#, r#"{"name":"\u200b"}"#] {
            assert_eq!(di(senza).as_deref(), Some("?"), "{senza}");
        }
        assert_eq!((di("null"), di("[]"), di("true")), (None, None, None));
        // quello che scrive il sito non e' fidato: niente a capo, niente separatori, non piu' di tanto
        let sporco = di(r#"{"name":"Uno\tdue|tre\nquattro"}"#).unwrap();
        assert!(!sporco.contains(['\t', '\n', '|']), "{sporco}");
        assert!(di(&format!(r#"{{"name":"{}"}}"#, "x".repeat(500))).unwrap().chars().count() <= 60);
        let vecchio: Saputi = serde_json::from_str(r#"{"per_id":{"5":{"gioca":"Soli","vac":false}}}"#).unwrap();
        assert_eq!(vecchio.per_id[&5], Scheda { gioca: Some(Gioca::Soli), ..Default::default() });
        assert_eq!(serde_json::to_string(&vecchio).unwrap(), r#"{"per_id":{"5":{"gioca":"Soli","vac":false}},"per_nome":{}}"#);
    }

    /// Una risposta senza i dettagli non cancella la dichiarazione che si sapeva; una coi dettagli e senza la voce si'.
    #[test]
    fn una_risposta_a_meta_non_cancella_la_dichiarazione() {
        let p = Prova::nuova();
        let risponde = |voce: &str| {
            let testo = format!(r#"{{"response":{{"store_items":[{{"appid":77,"success":1{voce}}}]}}}}"#);
            let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| if r.url.starts_with(SCHEDE) { Ok(testo.clone().into_bytes()) } else { Err(ErroreRete::Http(404)) });
            p.innesta("rete.scarica", finto);
            let mut v = vec![gioco("Settantasette", Negozio::Steam, "77")];
            let trovati = controlla(&v, &Ferma::nuovo(), &|_, _| {}).unwrap().trovati;
            riporta(&mut v);
            (trovati, v[0].anticheat.join("|"), v[0].driver, v[0].online)
        };
        let categorie = r#","categories":{"supported_player_categoryids":[2,1,36]}"#;
        let battleye = r#","extra_details":{"anticheat":{"kernel_mode":true,"name":"BattlEye"}}"#;
        assert_eq!(risponde(&format!("{categorie}{battleye}")), (1, "BattlEye".into(), true, Some(Gioca::Contro)));
        assert_eq!(risponde(categorie), (1, "BattlEye".into(), true, Some(Gioca::Contro)));
        assert_eq!(risponde(&format!(r#"{categorie},"extra_details":{{}}"#)), (1, String::new(), false, Some(Gioca::Contro)));
        // senza le categorie resta quello che si sapeva, VAC compreso; senza niente la scheda non dice niente
        assert_eq!(risponde(battleye), (1, "BattlEye".into(), true, Some(Gioca::Contro)));
        assert_eq!(risponde(&categorie.replace("36", "36,8")).1, "VAC|BattlEye");
        assert_eq!(risponde(r#","extra_details":{"anticheat":{}}"#), (1, "VAC".into(), false, Some(Gioca::Contro)));
        assert_eq!(risponde("").0, 0);
    }

    /// Coi siti veri.
    #[test]
    #[ignore = "va in rete"]
    fn dai_siti_veri() {
        let p = Prova::nuova();
        p.ambiente("ORGANIZER_SENZA_RETE", None);
        let mut v = vec![gioco("Counter-Strike 2", Negozio::Steam, "730"), gioco("Diablo IV", Negozio::Battlenet, "x"), gioco("The Witcher 3", Negozio::Steam, "292030")];
        v.push(gioco("Delta Force", Negozio::Steam, "2507950"));
        v.push(gioco("Alien Swarm: Reactive Drop", Negozio::Steam, "563560"));
        let fatto = controlla(&v, &Ferma::nuovo(), &|_, _| {}).unwrap();
        assert_eq!(fatto, Fatto { trovati: 5, problemi: vec![] });
        riporta(&mut v);
        assert!(v[0].online.is_some_and(Gioca::online) && v[0].anticheat == ["VAC"], "{:?}", v[0]);
        assert!(v[1].online.is_some_and(Gioca::online) && v[2].online == Some(Gioca::Soli), "{v:?}");
        // dichiarato dalla scheda: il 24/12/2026 «Anti-Cheat Expert (ACE)», che lavora nel sistema
        assert!(v[3].anticheat == ["Anti-Cheat Expert (ACE)"] && v[3].driver, "{:?}", v[3]);
        // la voce c'e' ed e' vuota: la pagina dice «Uses Anti-Cheat Software», col nome scritto a mano
        assert!(!v[4].anticheat.is_empty() && !v[4].driver, "{:?}", v[4]);
        assert!(v[2].anticheat.is_empty());
        assert!(di_oggi_c_e());
    }

    fn di_oggi_c_e() -> bool {
        ambiente::cartella_dati().join("anticheat.tsv").metadata().is_ok_and(|m| m.len() > 20_000)
    }
}
