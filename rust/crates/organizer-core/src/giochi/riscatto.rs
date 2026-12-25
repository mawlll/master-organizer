// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Riscattare un gioco gratis col proprio account: la pagina si apre nel programma del negozio, dove chi lo usa e'
//! gia' entrato, o nel browser. Qui non passa nessuna password, e l'ultimo clic resta di chi usa il programma: i
//! negozi non danno un modo ufficiale di riscattare da fuori.
//!
//! Tiene anche i giochi gia' presi (lo dice l'utente: nell'account non si guarda) e quelli da annunciare.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::gratis::{FONTI, GAMERPOWER, Offerta, PRIME, Raccolta, Tipo, chiave, del_sito, nome_da_indirizzo};
use crate::base::{Errore, Esito};
use crate::lingua::segna;
use crate::rete::{self, ErroreRete, Filtro, Richiesta, Rimandi};
use crate::{ambiente, condiviso, tf};

/// Ogni quanto si guarda se c'e' un gioco nuovo.
pub const OGNI: i64 = 6 * 3600;
/// Un gioco non ancora preso si annuncia quando gli resta meno di cosi'.
const SCADE: i64 = 24 * 3600;

const STEAM: &str = "https://store.steampowered.com/app/";
const EPIC: &str = "https://store.epicgames.com/";

/// Un negozio dove entrare col proprio account.
pub struct Accesso {
    pub nome: &'static str,
    /// il suo programma
    programma: Option<&'static str>,
    pagina: &'static str,
}

pub const ACCESSI: [Accesso; 6] = [
    Accesso { nome: "Steam", programma: Some("steam://open/main"), pagina: "https://store.steampowered.com/login/" },
    Accesso { nome: "Epic Games", programma: Some("com.epicgames.launcher://store"), pagina: "https://www.epicgames.com/id/login" },
    Accesso { nome: "GOG", programma: None, pagina: "https://www.gog.com/account" },
    Accesso { nome: "itch.io", programma: None, pagina: "https://itch.io/login" },
    Accesso { nome: "IndieGala", programma: None, pagina: "https://www.indiegala.com/login" },
    Accesso { nome: "Amazon Prime", programma: None, pagina: PRIME },
];

impl Accesso {
    /// Dove si entra: il programma del negozio se c'e', senno' la sua pagina.
    pub fn dove(&self) -> Dove {
        self.programma.filter(|u| ha_il_programma(u)).map_or_else(|| Dove::Browser(self.pagina.into()), |u| Dove::Programma(u.into()))
    }
}

/// Dove si apre una pagina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dove {
    /// un indirizzo per [`super::apri`]
    Programma(String),
    Browser(String),
}

/// Fuori da Windows non si sa prima se il programma c'e': si usa il browser.
fn ha_il_programma(uri: &str) -> bool {
    ambiente::windows() && super::si_apre(uri)
}

/// La stessa pagina dentro il programma del negozio.
fn nel_programma(pagina: &str) -> Option<String> {
    let pagina = pagina.split(['?', '#']).next()?;
    if let Some(resto) = pagina.strip_prefix(STEAM) {
        let numero: u32 = resto.split('/').next()?.parse().ok()?;
        return Some(format!("steam://store/{numero}"));
    }
    // la lingua puo' stare davanti: «/it/p/nome»
    let pezzi: Vec<&str> = pagina.strip_prefix(EPIC)?.trim_end_matches('/').split('/').collect();
    match pezzi.as_slice() {
        [gruppo @ ("p" | "bundles"), nome] | [_, gruppo @ ("p" | "bundles"), nome] => {
            Some(format!("com.epicgames.launcher://store/{gruppo}/{}", nome_da_indirizzo(nome)?))
        }
        _ => None,
    }
}

/// I negozi a cui GamerPower puo' rimandare. Con altri si apre la sua pagina, e il browser fa il resto.
fn di_un_negozio(url: &str) -> bool {
    const SITI: [&str; 7] = ["store.epicgames.com", "store.steampowered.com", "gog.com", "itch.io", "indiegala.com", "ubisoft.com", "xbox.com"];
    let Some(host) = rete::nome_host(url).filter(|_| url.starts_with("https://") && url.len() < 400 && !url.contains('@')) else { return false };
    SITI.iter().any(|s| host == *s || host.strip_suffix(s).is_some_and(|p| p.ends_with('.')))
}

/// La pagina del negozio dietro un collegamento di GamerPower, che risponde con un rimando: si legge quello e basta.
fn pagina_vera(link: &str) -> Option<String> {
    del_sito(link, GAMERPOWER)?;
    let visto = Arc::new(Mutex::new(None));
    let v = visto.clone();
    let filtro: Filtro = Arc::new(move |url| {
        *v.lock().unwrap_or_else(PoisonError::into_inner) = Some(url.to_string());
        None
    });
    let r = Richiesta::get(link).intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE)).tempo(Duration::from_secs(10)).tetto(1 << 20);
    match rete::scarica(&r.rimandi(Rimandi::Filtrati(filtro))) {
        Err(ErroreRete::Http(300..=399)) => {}
        _ => return None,
    }
    let trovato = visto.lock().unwrap_or_else(PoisonError::into_inner).take();
    trovato.filter(|u| di_un_negozio(u))
}

/// Dove riscattarlo. Va in rete solo per un collegamento di GamerPower.
pub fn dove(link: &str) -> Dove {
    let pagina = pagina_vera(link).unwrap_or_else(|| link.to_string());
    match nel_programma(&pagina).filter(|u| ha_il_programma(u)) {
        Some(uri) => Dove::Programma(uri),
        None => Dove::Browser(pagina),
    }
}

/// Un gioco gia' preso.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preso {
    pub nome: String,
    pub dove: String,
    /// quando lo si e' segnato (secondi Unix)
    pub quando: i64,
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Archivio {
    #[serde(default)]
    avvisa: bool,
    /// l'ultima volta che si e' guardato; `None` = il prossimo giro impara cosa c'e', senza annunciarlo
    #[serde(default)]
    ultimo: Option<i64>,
    /// le fonti che hanno gia' risposto una volta: le offerte delle altre si imparano, senza annunciarle
    #[serde(default)]
    imparate: BTreeSet<String>,
    #[serde(default)]
    presi: BTreeMap<String, Preso>,
    #[serde(default)]
    visti: BTreeSet<String>,
    /// gia' annunciati perche' stavano per scadere
    #[serde(default)]
    in_scadenza: BTreeSet<String>,
}

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_gratis.json")
}

/// Un file che non si legge e' un errore: riscriverlo perderebbe i giochi segnati.
fn carica() -> Esito<Archivio> {
    let f = file();
    let testo = match std::fs::read_to_string(&f) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Archivio::default()),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&testo).map_err(|_| Errore::valore(tf("Il file coi giochi già presi non si legge: non lo tocco.\n{0}", &[&f.display()])))
}

fn modifica<R>(cambia: impl FnOnce(&mut Archivio) -> R) -> Esito<R> {
    let f = file();
    condiviso::sotto_lucchetto(&f, || {
        let mut a = carica()?;
        let prima = a.clone();
        let r = cambia(&mut a);
        if a != prima {
            let testo = serde_json::to_string_pretty(&a).map_err(|e| Errore::valore(e.to_string()))?;
            condiviso::scrivi(&f, &testo)?;
        }
        Ok(r)
    })?
}

/// L'offerta nel file: lo stesso gioco di un altro negozio e' un'altra cosa, e il nome del negozio cambia da una
/// fonte all'altra («Epic Games Store, Android»).
pub fn di(o: &Offerta) -> String {
    const NEGOZI: [&str; 6] = ["epic", "steam", "gog", "itch", "indiegala", "ubisoft"];
    let dove = o.dove.to_lowercase();
    let negozio = NEGOZI.into_iter().find(|n| dove.contains(n)).unwrap_or(&dove);
    format!("{:?}|{negozio}|{}", o.tipo, chiave(&o.nome))
}

/// La stessa offerta in due chiavi di [`di`]. GamerPower a volte dice solo «PC»: allora vale il nome.
fn stessa(a: &str, b: &str) -> bool {
    let pezzi = |k: &str| k.splitn(3, '|').map(String::from).collect::<Vec<_>>();
    match (pezzi(a).as_slice(), pezzi(b).as_slice()) {
        ([ta, na, a], [tb, nb, b]) => ta == tb && a == b && !a.is_empty() && (na == nb || na == "pc" || nb == "pc"),
        _ => a == b,
    }
}

/// `quale` (dalla chiave di un gioco preso) e' questa offerta.
pub fn e_questa(quale: &str, o: &Offerta) -> bool {
    stessa(quale, &di(o))
}

/// I giochi gia' presi, dall'ultimo.
pub fn presi() -> Esito<Vec<(String, Preso)>> {
    let mut v: Vec<_> = carica()?.presi.into_iter().collect();
    v.sort_by_key(|(_, p)| std::cmp::Reverse(p.quando));
    Ok(v)
}

pub fn segna_preso(o: &Offerta, ora: i64) -> Esito<()> {
    let preso = Preso { nome: o.nome.clone(), dove: o.dove.clone(), quando: ora, link: o.link.clone() };
    modifica(|a| {
        a.presi.insert(di(o), preso);
    })
}

/// Segnato per sbaglio: torna fra quelli da prendere.
pub fn non_preso(quale: &str) -> Esito<()> {
    modifica(|a| {
        a.presi.remove(quale);
    })
}

/// L'utente vuole gli avvisi.
pub fn si_avvisa() -> Esito<bool> {
    Ok(carica()?.avvisa)
}

/// Riaccendendoli non si annuncia quello che e' uscito nel frattempo.
pub fn avvisa(si: bool) -> Esito<()> {
    modifica(|a| {
        if a.avvisa != si {
            (a.avvisa, a.ultimo) = (si, None);
            a.imparate.clear();
        }
    })
}

pub fn da_guardare(ora: i64) -> Esito<bool> {
    let a = carica()?;
    // un orologio rimesso indietro non deve fermare tutto
    Ok(a.avvisa && a.ultimo.is_none_or(|u| ora - u >= OGNI || u > ora))
}

/// Quello che c'e' da dire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notizie {
    pub nuovi: Vec<String>,
    pub scadono: Vec<String>,
}

impl Notizie {
    /// Una notifica sola, corta; `None` = niente da dire.
    pub fn testo(&self) -> Option<String> {
        let righe: Vec<String> = [(segna("Gratis adesso: {0}."), &self.nuovi), (segna("Scadono entro un giorno: {0}."), &self.scadono)]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(testo, v)| tf(testo, &[&in_breve(v)]))
            .collect();
        (!righe.is_empty()).then(|| righe.join(" "))
    }
}

/// I primi due nomi, e quanti altri. Un nome lungo si taglia: l'avviso del sistema ha posto per poco.
fn in_breve(nomi: &[String]) -> String {
    let corto = |n: &String| if n.chars().count() > 32 { format!("{}…", n.chars().take(31).collect::<String>().trim_end()) } else { n.clone() };
    let primi = nomi.iter().take(2).map(corto).collect::<Vec<_>>().join(", ");
    match nomi.len().saturating_sub(2) {
        0 => primi,
        altri => format!("{primi} +{altri}"),
    }
}

/// Dopo ogni lettura dell'elenco: cosa e' uscito e cosa sta per scadere, fra i giochi interi non ancora presi.
/// `si_vede` = l'elenco e' davanti a chi usa il programma: i nuovi non si annunciano piu'.
pub fn guarda(r: &Raccolta, ora: i64, si_vede: bool) -> Esito<Notizie> {
    modifica(|a| {
        let mut n = Notizie::default();
        if !a.avvisa {
            return n;
        }
        let ci_sono: BTreeMap<String, &Offerta> =
            r.offerte.iter().filter(|o| o.tipo == Tipo::Gioco && o.comincia(ora).is_none() && !o.scaduta(ora)).map(|o| (di(o), o)).collect();
        for (k, o) in ci_sono.iter().filter(|(k, _)| !a.presi.keys().any(|x| stessa(x, k))) {
            let mai_vista = !a.visti.iter().any(|x| stessa(x, k));
            a.visti.insert(k.clone());
            let nuovo = mai_vista && a.imparate.contains(o.fonte);
            if nuovo && !si_vede {
                n.nuovi.push(o.nome.clone());
            }
            let gia_detto = a.in_scadenza.iter().any(|x| stessa(x, k));
            if !si_vede && !gia_detto && o.fino.is_some_and(|f| f - ora < SCADE) {
                a.in_scadenza.insert(k.clone());
                if !nuovo {
                    n.scadono.push(o.nome.clone());
                }
            }
        }
        // finiti: se un giorno tornano gratis si ridicono. Con una fonte muta non si sa se sono finiti
        if r.mute.is_empty() {
            a.visti.retain(|k| ci_sono.keys().any(|x| stessa(x, k)));
            a.in_scadenza.retain(|k| ci_sono.keys().any(|x| stessa(x, k)));
        }
        a.imparate.extend(FONTI.iter().filter(|f| !r.mute.contains(f)).map(|f| f.to_string()));
        a.ultimo = Some(ora);
        n
    })
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::ambiente::Sistema;
    use crate::prova::Prova;
    use crate::rete::ScaricaFinto;

    fn offerta(nome: &str, dove: &str, fino: Option<i64>) -> Offerta {
        Offerta {
            nome: nome.into(),
            dove: dove.into(),
            fonte: "GamerPower",
            tipo: Tipo::Gioco,
            valore: String::new(),
            dal: None,
            fino,
            ora_certa: true,
            link: "https://www.gamerpower.com/open/x".into(),
            come: String::new(),
        }
    }

    fn raccolta(offerte: Vec<Offerta>) -> Raccolta {
        Raccolta { offerte, mute: Vec::new() }
    }

    /// Il sito finto rimanda qui, come fa quello vero: con un codice 301 e senza un corpo.
    fn rimanda(p: &Prova, a: &'static str) {
        let finto: ScaricaFinto = Arc::new(move |r: &Richiesta| {
            let Rimandi::Filtrati(f) = &r.rimandi else { panic!("un rimando non si segue") };
            assert!(f(a).is_none(), "si legge e basta");
            Err(ErroreRete::Http(301))
        });
        p.innesta("rete.scarica", finto);
    }

    /// Una fonte muta al primo giro: quando risponde, quello che aveva gia' non e' una novita'.
    #[test]
    fn una_fonte_muta_si_impara_dopo_e_un_gioco_preso_resta_preso() {
        let _p = Prova::nuova();
        avvisa(true).unwrap();
        let ora = 1_000_000;
        let di_epic = Offerta { fonte: "Epic Games", ..offerta("Di Epic", "Epic Games", None) };
        let muta = Raccolta { offerte: vec![offerta("Uno", "Steam", None)], mute: vec!["Epic Games"] };
        assert_eq!(guarda(&muta, ora, false).unwrap(), Notizie::default());
        let v = vec![offerta("Uno", "Steam", None), di_epic.clone()];
        assert_eq!(guarda(&raccolta(v.clone()), ora, false).unwrap(), Notizie::default(), "si impara");
        let altro = Offerta { fonte: "Epic Games", ..offerta("Altro", "Epic Games", None) };
        assert_eq!(guarda(&raccolta([v, vec![altro]].concat()), ora, false).unwrap().nuovi, ["Altro"]);
        // preso da IndieGala; poi lo dice solo GamerPower, che del negozio scrive «PC»
        segna_preso(&Offerta { fonte: "IndieGala", ..offerta("Botte", "IndieGala", None) }, ora).unwrap();
        let solo_pc = offerta("Botte", "PC", None);
        assert_eq!(guarda(&raccolta(vec![solo_pc.clone()]), ora, false).unwrap(), Notizie::default());
        assert!(e_questa(&presi().unwrap()[0].0, &solo_pc) && !e_questa(&presi().unwrap()[0].0, &offerta("Botte", "Steam", None)));
    }

    #[test]
    fn la_pagina_nel_programma_del_negozio() {
        let casi = [
            ("https://store.steampowered.com/app/10/", Some("steam://store/10")),
            ("https://store.steampowered.com/app/10/Nome/?snr=1", Some("steam://store/10")),
            ("https://store.steampowered.com/app/x/", None),
            ("https://store.epicgames.com/p/venditore-1", Some("com.epicgames.launcher://store/p/venditore-1")),
            ("https://store.epicgames.com/it/p/venditore-1?epic=x", Some("com.epicgames.launcher://store/p/venditore-1")),
            ("https://store.epicgames.com/en-US/bundles/due-1", Some("com.epicgames.launcher://store/bundles/due-1")),
            ("https://store.epicgames.com/free-games", None),
            ("https://store.epicgames.com/p/%22x", None),
            ("https://store.epicgames.com.example/p/x", None),
            ("https://freebies.indiegala.com/botte", None),
        ];
        for (pagina, vale) in casi {
            assert_eq!(nel_programma(pagina).as_deref(), vale, "{pagina}");
        }
    }

    #[test]
    fn il_rimando_di_gamerpower_si_legge_solo_se_porta_a_un_negozio() {
        let p = Prova::nuova();
        p.sistema(Sistema::Linux);
        let link = "https://www.gamerpower.com/open/x";
        for buona in ["https://store.epicgames.com/p/venditore-1", "https://tizio.itch.io/gioco", "https://www.gog.com/en/game/x"] {
            rimanda(&p, buona);
            assert_eq!(dove(link), Dove::Browser(buona.into()));
        }
        for cattiva in ["http://store.epicgames.com/p/x", "https://itch.io.example/x", "https://finto-itch.io/x", "https://store.epicgames.com@altrove.example/p/x", "https://altrove.example/"] {
            rimanda(&p, cattiva);
            assert_eq!(dove(link), Dove::Browser(link.into()), "{cattiva}");
        }
        // un negozio detto da lui non si chiede a nessuno
        let finto: ScaricaFinto = Arc::new(|_: &Richiesta| panic!("niente rete"));
        p.innesta("rete.scarica", finto);
        assert_eq!(dove("https://freebies.indiegala.com/botte"), Dove::Browser("https://freebies.indiegala.com/botte".into()));
    }

    #[test]
    fn i_presi_si_ricordano_e_si_rimettono() {
        let _p = Prova::nuova();
        let (epic, steam) = (offerta("Botte!", "Epic Games Store, Android", None), offerta("Botte", "Steam", None));
        assert_ne!(di(&epic), di(&steam));
        assert_eq!(di(&epic), di(&offerta("botte", "Epic Games Store", None)));
        segna_preso(&epic, 10).unwrap();
        segna_preso(&steam, 20).unwrap();
        let v = presi().unwrap();
        assert_eq!(v.iter().map(|(_, p)| p.dove.as_str()).collect::<Vec<_>>(), ["Steam", "Epic Games Store, Android"]);
        non_preso(&di(&steam)).unwrap();
        assert_eq!(presi().unwrap().len(), 1);
        std::fs::write(file(), "{rotto").unwrap();
        assert!(presi().is_err() && segna_preso(&steam, 30).is_err());
        assert_eq!(std::fs::read_to_string(file()).unwrap(), "{rotto", "non si riscrive");
    }

    #[test]
    fn si_annunciano_i_nuovi_e_quelli_che_scadono_una_volta_sola() {
        let _p = Prova::nuova();
        let ora = 1_000_000;
        let lungo = Some(ora + 10 * SCADE);
        let vecchio = offerta("Vecchio", "Steam", lungo);
        assert!(!da_guardare(ora).unwrap());
        assert_eq!(guarda(&raccolta(vec![vecchio.clone()]), ora, false).unwrap(), Notizie::default(), "spenti");
        avvisa(true).unwrap();
        assert!(da_guardare(ora).unwrap());
        assert_eq!(guarda(&raccolta(vec![vecchio.clone()]), ora, false).unwrap(), Notizie::default(), "il primo giro impara");
        assert!(!da_guardare(ora + OGNI - 1).unwrap() && da_guardare(ora + OGNI).unwrap() && da_guardare(ora - 5).unwrap());

        let mut dlc = offerta("Aggiunta", "Steam", lungo);
        dlc.tipo = Tipo::Contenuto;
        let mut dopo = offerta("Domani", "Steam", lungo);
        dopo.dal = Some(ora + 500);
        let tutti = raccolta(vec![vecchio.clone(), offerta("Nuovo", "Epic Games Store", lungo), dlc, dopo]);
        assert_eq!(guarda(&tutti, ora, false).unwrap().nuovi, ["Nuovo"]);
        assert_eq!(guarda(&tutti, ora, false).unwrap(), Notizie::default());

        // manca meno di un giorno: una volta, e non per quello gia' preso
        segna_preso(&vecchio, ora).unwrap();
        let tardi = ora + 9 * SCADE + 1;
        let n = guarda(&tutti, tardi, false).unwrap();
        assert_eq!((n.nuovi, n.scadono), (vec!["Domani".to_string()], vec!["Nuovo".to_string()]));
        assert_eq!(guarda(&tutti, tardi, false).unwrap(), Notizie::default());

        // una fonte muta non fa sembrare nuovo quello che gia' c'era
        let mut muta = raccolta(Vec::new());
        muta.mute.push("Steam");
        guarda(&muta, tardi, false).unwrap();
        assert_eq!(guarda(&tutti, tardi, false).unwrap(), Notizie::default());
        // finito davvero e poi tornato: si ridice
        guarda(&raccolta(Vec::new()), tardi, false).unwrap();
        assert_eq!(guarda(&tutti, tardi, false).unwrap().nuovi, ["Nuovo", "Domani"]);
        // visto nell'elenco: come nuovo non si annuncia, che sta per scadere si'
        let altro = raccolta(vec![offerta("Altro", "Steam", lungo)]);
        assert_eq!(guarda(&altro, tardi, true).unwrap(), Notizie::default());
        let n = guarda(&altro, tardi, false).unwrap();
        assert_eq!((n.nuovi.len(), n.scadono), (0, vec!["Altro".to_string()]));
    }

    /// Dai siti veri, a mano: dove porta ogni gioco gratis di adesso. Non apre niente.
    #[test]
    #[ignore = "va in rete"]
    #[allow(clippy::print_stdout)]
    fn dai_siti_veri() {
        let r = super::super::gratis::cerca(&crate::base::Ferma::nuovo()).unwrap();
        for o in r.offerte.iter().filter(|o| o.tipo == Tipo::Gioco) {
            let pagina = pagina_vera(&o.link).unwrap_or_else(|| o.link.clone());
            println!("{} | {} | {} | {:?}", o.nome, o.dove, pagina, nel_programma(&pagina));
        }
    }

    #[test]
    fn la_notifica_sta_nel_suo_posto() {
        let _p = Prova::nuova();
        assert_eq!(Notizie::default().testo(), None);
        let lunghi: Vec<String> = (0..5).map(|i| format!("{i} {}", "nome lunghissimo ".repeat(6))).collect();
        let testo = Notizie { nuovi: lunghi.clone(), scadono: lunghi }.testo().unwrap();
        assert!(testo.contains("+3") && testo.chars().count() <= 200, "{testo}");
    }
}
