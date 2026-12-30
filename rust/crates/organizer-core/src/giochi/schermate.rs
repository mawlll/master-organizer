// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le schermate di gioco del telefono: per ogni gioco quali pagine, in che ordine si scorrono e quali blocchi del
//! pannello. Si scelgono sul PC, stanno in `schermate.json` e arrivano al telefono insieme alla partita.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::base::{Errore, Esito};
use crate::remoto::protocollo::Schermata;
use crate::{ambiente, condiviso};

/// La pagina che c'e' sempre.
pub const PANNELLO: &str = "pannello";

/// Quello che il telefono sa mostrare per un gioco.
pub struct Profilo {
    /// [`crate::remoto::protocollo::Partita::gioco`], oppure «altri»
    pub chiave: &'static str,
    /// nell'ordine di serie
    pub pagine: &'static [&'static str],
    pub blocchi: &'static [&'static str],
}

/// La pagina degli obiettivi di Steam.
pub const OBIETTIVI: &str = "obiettivi";

pub const PROFILI: [Profilo; 8] = [
    Profilo {
        chiave: "dota2",
        pagine: &[PANNELLO, "build", "negozio"],
        blocchi: &["personaggio", "risultato", "soldi", "numeri", "riscatto", "ricariche", "computer"],
    },
    Profilo { chiave: "cs2", pagine: &[PANNELLO, OBIETTIVI], blocchi: &["personaggio", "risultato", "soldi", "numeri", "computer"] },
    Profilo { chiave: "lol", pagine: &[PANNELLO, "build", "negozio"], blocchi: &["personaggio", "risultato", "soldi", "numeri", "ricariche", "computer"] },
    Profilo { chiave: "rocketleague", pagine: &[PANNELLO, OBIETTIVI], blocchi: &["risultato", "tempo", "numeri", "computer"] },
    Profilo { chiave: "sc2", pagine: &[PANNELLO], blocchi: &["personaggio", "tempo", "computer"] },
    Profilo { chiave: "forza", pagine: &[PANNELLO, OBIETTIVI], blocchi: &["tachimetro", "contagiri", "pedali", "gomme", "tempi", "computer"] },
    Profilo { chiave: "assetto", pagine: &[PANNELLO, OBIETTIVI], blocchi: &["tachimetro", "contagiri", "pedali", "tempi", "computer"] },
    Profilo { chiave: "altri", pagine: &[PANNELLO, OBIETTIVI], blocchi: &["gpu", "cpu", "memoria", "vram", "rete", "dischi"] },
];

pub fn profilo(chiave: &str) -> &'static Profilo {
    PROFILI.iter().find(|p| p.chiave == chiave).unwrap_or(&PROFILI[PROFILI.len() - 1])
}

/// Com'e' senza scelte: tutte le pagine e tutti i blocchi.
pub fn predefinita(chiave: &str) -> Schermata {
    Schermata { pagine: profilo(chiave).pagine.iter().map(ToString::to_string).collect(), nascosti: Vec::new() }
}

/// Toglie quello che il gioco non ha e i doppioni; il pannello c'e' sempre. Senza pagine = quelle di serie.
pub fn sistema(chiave: &str, s: &Schermata) -> Schermata {
    let p = profilo(chiave);
    if s.pagine.is_empty() {
        return Schermata { pagine: predefinita(chiave).pagine, ..sistema_blocchi(p, s) };
    }
    let mut pagine: Vec<String> = Vec::new();
    for x in &s.pagine {
        if p.pagine.contains(&x.as_str()) && !pagine.contains(x) {
            pagine.push(x.clone());
        }
    }
    if !pagine.iter().any(|x| x == PANNELLO) {
        pagine.insert(0, PANNELLO.to_string());
    }
    Schermata { pagine, ..sistema_blocchi(p, s) }
}

fn sistema_blocchi(p: &Profilo, s: &Schermata) -> Schermata {
    let nascosti = p.blocchi.iter().filter(|b| s.nascosti.iter().any(|n| n == *b)).map(ToString::to_string).collect();
    Schermata { pagine: Vec::new(), nascosti }
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("schermate.json")
}

/// Un file rotto vale come nessuna scelta.
fn scelte() -> BTreeMap<String, Schermata> {
    fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn di(chiave: &str) -> Schermata {
    scelte().get(chiave).map_or_else(|| predefinita(chiave), |s| sistema(chiave, s))
}

pub fn salva(chiave: &str, s: &Schermata) -> Esito<()> {
    let mut tutte = scelte();
    let s = sistema(chiave, s);
    if s == predefinita(chiave) {
        tutte.remove(chiave);
    } else {
        tutte.insert(chiave.to_string(), s);
    }
    let f = file();
    if let Some(c) = f.parent() {
        fs::create_dir_all(c)?;
    }
    let testo = serde_json::to_string_pretty(&tutte).map_err(|e| Errore::valore(e.to_string()))?;
    Ok(condiviso::scrivi(&f, &testo)?)
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;
    use crate::remoto::protocollo::Risposta;

    fn s(pagine: &[&str], nascosti: &[&str]) -> Schermata {
        Schermata { pagine: pagine.iter().map(ToString::to_string).collect(), nascosti: nascosti.iter().map(ToString::to_string).collect() }
    }

    #[test]
    fn senza_file_o_con_un_file_rotto_vale_quella_di_serie() {
        let _p = Prova::nuova();
        assert_eq!(di("dota2"), s(&["pannello", "build", "negozio"], &[]));
        fs::create_dir_all(file().parent().unwrap()).unwrap();
        for rotto in ["", "{", "[1]", "{\"dota2\": 3}"] {
            fs::write(file(), rotto).unwrap();
            assert_eq!(di("dota2"), predefinita("dota2"), "{rotto}");
        }
        // un file rotto si riscrive da capo
        salva("lol", &s(&["pannello"], &[])).unwrap();
        assert_eq!(di("lol"), s(&["pannello"], &[]));
    }

    #[test]
    fn si_salva_per_gioco_e_si_ripulisce() {
        let _p = Prova::nuova();
        salva("dota2", &s(&["negozio", "boh", "negozio", "pannello"], &["soldi", "gpu"])).unwrap();
        assert_eq!(di("dota2"), s(&["negozio", "pannello"], &["soldi"]));
        assert_eq!(di("lol"), predefinita("lol"));
        // il pannello non si toglie
        salva("dota2", &s(&["build"], &[])).unwrap();
        assert_eq!(di("dota2"), s(&["pannello", "build"], &[]));
        // tornata com'era non resta scritta
        salva("dota2", &predefinita("dota2")).unwrap();
        assert!(scelte().is_empty());
        assert_eq!(di("un gioco mai visto"), predefinita("altri"));
    }

    #[test]
    fn nel_protocollo_e_facoltativa() {
        let con = Risposta::Partita { stato: "dati".into(), partita: None, schermata: Some(s(&["pannello"], &["soldi"])), obiettivi: false, chiave: String::new(), riepilogo: None, stile: None };
        let testo = serde_json::to_string(&con).unwrap();
        assert!(testo.contains("\"schermata\":{\"pagine\":[\"pannello\"],\"nascosti\":[\"soldi\"]}"), "{testo}");
        assert_eq!(serde_json::from_str::<Risposta>(&testo).unwrap(), con);
        // un PC di prima non la manda
        let vecchio = serde_json::from_str::<Risposta>(r#"{"esito":"partita","stato":"attesa","partita":null}"#).unwrap();
        assert_eq!(vecchio, Risposta::Partita { stato: "attesa".into(), partita: None, schermata: None, obiettivi: false, chiave: String::new(), riepilogo: None, stile: None });
    }
}
