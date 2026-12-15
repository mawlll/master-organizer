// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rapporto del mese: quanto spazio e' occupato, cosa e' cresciuto dall'ultima volta, cosa si puo'
//! liberare. Legge e basta: di suo scrive solo una «fotografia» dei pesi nella cartella dei dati
//! del programma, per poter confrontare la prossima volta.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analisi::misura;
use crate::base::{Avanzamento, Errore, Esito, Ferma, nome, suffisso_minuscolo, testo};
use crate::lingua::{t, tf};
use crate::spazio::disco;
use crate::{ambiente, sicuro, temporanei};

/// Quante fotografie si tengono per cartella.
const QUANTE: usize = 36;

/// I pesi di una cartella in un giorno.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Fotografia {
    /// AAAA-MM-GG
    pub giorno: String,
    pub cartella: String,
    pub totale: u64,
    /// peso di ogni sottocartella diretta (e «.» = i file sciolti)
    pub dentro: BTreeMap<String, u64>,
}

/// Il rapporto pronto.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rapporto {
    pub adesso: Fotografia,
    /// quella con cui si confronta
    pub prima: Option<Fotografia>,
    /// (nome, peso, differenza), i piu' cresciuti prima
    pub cambi: Vec<(String, u64, i64)>,
    pub dischi: Vec<disco::Unita>,
    /// temporanei e cache consigliati
    pub liberabile: u64,
    /// file scaricati piu' vecchi di 90 giorni: (quanti, peso)
    pub vecchi: (usize, u64),
    /// i file piu' grandi: (percorso, peso)
    pub grandi: Vec<(PathBuf, u64)>,
}

fn cartella_foto() -> PathBuf {
    ambiente::cartella_dati().join("rapporti")
}

/// Il nome del file delle fotografie di una cartella: un'impronta, il percorso non si vede.
fn file_foto(cartella: &Path) -> PathBuf {
    // FNV-1a: serve solo a distinguere, non a proteggere
    let n = testo(cartella).to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    cartella_foto().join(format!("{n:016x}.json"))
}

fn leggi_foto(cartella: &Path) -> Vec<Fotografia> {
    let testo = fs::read_to_string(file_foto(cartella)).unwrap_or_default();
    serde_json::from_str(&testo).unwrap_or_default()
}

fn salva_foto(cartella: &Path, f: &Fotografia) -> Esito<()> {
    let mut v = leggi_foto(cartella);
    v.retain(|x| x.giorno != f.giorno);
    v.push(f.clone());
    if v.len() > QUANTE {
        v.drain(..v.len() - QUANTE);
    }
    fs::create_dir_all(cartella_foto())?;
    let dest = file_foto(cartella);
    let tmp = crate::base::nome_provvisorio(&cartella_foto(), ".tmp");
    fs::write(&tmp, serde_json::to_string(&v).map_err(|e| Errore::esecuzione(e.to_string()))?)?;
    fs::rename(&tmp, &dest).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(())
}

/// Con quale fotografia confrontare: l'ultima di almeno 25 giorni fa, altrimenti la piu' vecchia.
fn confronto(v: &[Fotografia], oggi: &str) -> Option<Fotografia> {
    let data = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let oggi_d = data(oggi)?;
    let passate: Vec<&Fotografia> = v.iter().filter(|f| f.giorno.as_str() < oggi).collect();
    passate
        .iter()
        .rev()
        .find(|f| data(&f.giorno).is_some_and(|d| (oggi_d - d).num_days() >= 25))
        .or_else(|| passate.first())
        .map(|f| (*f).clone())
}

/// Fa il rapporto della cartella e salva la fotografia di oggi.
pub fn fai(cartella: &Path, ferma: &Ferma, avanzamento: Avanzamento) -> Esito<Rapporto> {
    if !cartella.is_dir() {
        return Err(Errore::valore(tf("non c'è: {0}", &[&cartella.display()])));
    }
    let oggi = chrono::Local::now().format("%Y-%m-%d").to_string();
    let albero = disco::scansiona_con(cartella, Some(ferma), avanzamento, false);
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let mut adesso = Fotografia { giorno: oggi.clone(), cartella: testo(cartella), ..Fotografia::default() };
    if let Some(r) = albero.nodo(0) {
        adesso.totale = r.byte;
    }
    let mut sciolti = adesso.totale;
    for i in albero.figli(0) {
        if let Some(n) = albero.nodo(i).filter(|n| n.tipo == disco::Tipo::Cartella) {
            sciolti = sciolti.saturating_sub(n.byte);
            adesso.dentro.insert(n.nome.to_string(), n.byte);
        }
    }
    adesso.dentro.insert(".".into(), sciolti);
    let prima = confronto(&leggi_foto(cartella), &oggi);
    let mut r = Rapporto { cambi: cambi(&adesso, prima.as_ref()), prima, ..Rapporto::default() };
    r.grandi = albero.grandi.iter().take(10).map(|(byte, p)| (p.clone(), *byte)).collect();
    r.dischi = disco::unita();
    r.liberabile = temporanei::misura(ferma, None)?.iter().filter(|p| p.consigliato).map(|p| p.byte).sum();
    r.vecchi = scaricati_vecchi(ferma);
    salva_foto(cartella, &adesso)?;
    r.adesso = adesso;
    Ok(r)
}

/// I cambiamenti, i piu' cresciuti prima; senza confronto, i pesi.
fn cambi(adesso: &Fotografia, prima: Option<&Fotografia>) -> Vec<(String, u64, i64)> {
    let intero = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    let mut v: Vec<(String, u64, i64)> = adesso
        .dentro
        .iter()
        .map(|(n, b)| {
            let era = prima.map_or(*b, |p| p.dentro.get(n).copied().unwrap_or(0));
            (n.clone(), *b, intero(*b) - intero(era))
        })
        .collect();
    // quelle sparite
    for (n, era) in prima.into_iter().flat_map(|p| &p.dentro) {
        if !adesso.dentro.contains_key(n) {
            v.push((n.clone(), 0, -intero(*era)));
        }
    }
    v.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
    v
}

/// La cartella degli scaricati: su Linux il nome segue la lingua («~/Scaricati»), e sta scritto in
/// user-dirs.dirs.
fn scaricati() -> PathBuf {
    let casa = ambiente::casa();
    let scritta = ambiente::linux().then(|| {
        let c = ambiente::variabile_piena("XDG_CONFIG_HOME").map_or_else(|| casa.join(".config"), PathBuf::from);
        let testo = fs::read_to_string(c.join("user-dirs.dirs")).ok()?;
        let r = testo.lines().find_map(|r| r.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?.trim_matches('"').to_string();
        Some(r.strip_prefix("$HOME").map_or_else(|| PathBuf::from(&r), |x| casa.join(x.trim_start_matches('/'))))
    });
    // la cartella personale intera vorrebbe dire «nessuna»
    scritta.flatten().filter(|c| c.is_absolute() && *c != casa).unwrap_or_else(|| casa.join("Downloads"))
}

/// I file scaricati piu' vecchi di 90 giorni.
fn scaricati_vecchi(ferma: &Ferma) -> (usize, u64) {
    let c = scaricati();
    let limite = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86_400);
    sicuro::tutti(&c, true, None)
        .take_while(|_| !ferma.richiesto())
        .filter(|p| suffisso_minuscolo(p) != ".ini")
        .filter_map(|p| fs::metadata(p).ok())
        .filter(|m| m.is_file() && m.modified().is_ok_and(|q| m.created().map_or(q, |c| c.max(q)) < limite))
        .fold((0, 0), |(n, b), m| (n + 1, b + m.len()))
}

/// «+1,2 GB» / «-300 MB» / «=».
pub fn differenza(d: i64) -> String {
    match d {
        0 => "=".into(),
        d if d > 0 => format!("+{}", misura(d as f64)),
        d => format!("-{}", misura(d.unsigned_abs() as f64)),
    }
}

/// «.» si mostra come «file sciolti».
pub fn nome_mostrato(n: &str) -> String {
    if n == "." { t("(file sciolti)") } else { n.to_string() }
}

/// Il rapporto come testo semplice (da salvare, o per i lavori pianificati).
pub fn in_testo(r: &Rapporto) -> String {
    let mut v = vec![
        tf("Rapporto del {0}", &[&r.adesso.giorno]),
        tf("{0}: {1}", &[&r.adesso.cartella, &misura(r.adesso.totale as f64)]),
    ];
    if let Some(p) = &r.prima {
        let d = i64::try_from(r.adesso.totale).unwrap_or(i64::MAX) - i64::try_from(p.totale).unwrap_or(i64::MAX);
        v.push(tf("dal {0}: {1}", &[&p.giorno, &differenza(d)]));
    }
    v.push(String::new());
    v.push(t("Dischi"));
    v.extend(r.dischi.iter().map(|u| {
        format!(
            "  {}  {}",
            u.percorso.display(),
            tf("{0} liberi di {1}", &[&misura(u.libero as f64), &misura(u.totale as f64)])
        )
    }));
    v.push(String::new());
    v.push(if r.prima.is_some() { t("Cosa è cresciuto di più") } else { t("Cosa pesa di più") });
    v.extend(
        r.cambi.iter().take(10).map(|(n, b, d)| {
            let coda = if r.prima.is_some() { format!("  {}", differenza(*d)) } else { String::new() };
            format!("  {}  {}{coda}", nome_mostrato(n), misura(*b as f64))
        }),
    );
    v.push(String::new());
    v.push(t("Cosa si può liberare"));
    v.push(format!("  {}: {}", t("File temporanei e cache"), misura(r.liberabile as f64)));
    if r.vecchi.0 > 0 {
        v.push(format!(
            "  {}",
            tf("{0} file scaricati più di 90 giorni fa: {1}", &[&r.vecchi.0, &misura(r.vecchi.1 as f64)])
        ));
    }
    if !r.grandi.is_empty() {
        v.push(String::new());
        v.push(t("I file più grandi"));
        v.extend(r.grandi.iter().map(|(p, b)| format!("  {}  {}", misura(*b as f64), p.display())));
    }
    v.join("\n") + "\n"
}

/// Una riga per la notifica.
pub fn in_breve(r: &Rapporto) -> String {
    let primo = r.cambi.first().filter(|c| c.2 > 0);
    match primo {
        Some((n, _, d)) => tf("Cresciuto di più: {0} ({1}). Si possono liberare {2}.", &[
            &nome_mostrato(n),
            &differenza(*d),
            &misura(r.liberabile as f64),
        ]),
        None => tf("Si possono liberare {0}.", &[&misura(r.liberabile as f64)]),
    }
}

/// Il nome proposto per salvarlo.
pub fn nome_file(r: &Rapporto) -> String {
    format!("{} {}.txt", nome(Path::new(&r.adesso.cartella)), r.adesso.giorno).trim_start().to_string()
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;
    use crate::temporanei::Posto;

    fn foto(giorno: &str, dentro: &[(&str, u64)]) -> Fotografia {
        Fotografia {
            giorno: giorno.into(),
            cartella: "x".into(),
            totale: dentro.iter().map(|d| d.1).sum(),
            dentro: dentro.iter().map(|(n, b)| (n.to_string(), *b)).collect(),
        }
    }

    #[test]
    fn confronta_con_la_fotografia_di_un_mese_prima() {
        let v = [foto("2026-10-01", &[]), foto("2026-11-10", &[]), foto("2026-12-05", &[])];
        assert_eq!(confronto(&v, "2026-12-13").unwrap().giorno, "2026-11-10");
        assert_eq!(confronto(&v[2..], "2026-12-13").unwrap().giorno, "2026-12-05");
        assert!(confronto(&v[2..], "2026-12-05").is_none());
        let c = cambi(&foto("b", &[("film", 900), ("foto", 100), ("nuova", 50)]), Some(&foto("a", &[("film", 500), ("foto", 300), ("via", 7)])));
        assert_eq!(c, vec![("film".into(), 900, 400), ("nuova".into(), 50, 50), ("via".into(), 0, -7), ("foto".into(), 100, -200)]);
        assert_eq!(cambi(&foto("b", &[("a", 1), ("b", 9)]), None)[0], ("b".into(), 9, 0));
    }

    #[test]
    fn fa_il_rapporto_e_la_seconda_volta_dice_cosa_cresce() {
        let p = Prova::nuova();
        p.casa(&p.d.join("casa"));
        let c = p.d.join("mia");
        p.file("mia/film/a.mkv", &"x".repeat(5000));
        p.file("mia/foto/b.jpg", &"x".repeat(100));
        p.file("mia/sciolto.txt", &"x".repeat(10));
        p.innesta("temporanei.posti", Vec::<Posto>::new());
        let r = fai(&c, &Ferma::nuovo(), None).unwrap();
        assert_eq!(r.adesso.totale, 5110);
        assert_eq!(r.adesso.dentro["."], 10);
        assert!(r.prima.is_none());
        assert_eq!(r.grandi[0].1, 5000);
        // si sposta la fotografia a un mese fa e si aggiunge un file
        salva_foto(&c, &Fotografia { giorno: "2020-01-01".into(), ..r.adesso.clone() }).unwrap();
        p.file("mia/foto/nuova.jpg", &"x".repeat(900));
        let r = fai(&c, &Ferma::nuovo(), None).unwrap();
        assert_eq!(r.prima.as_ref().unwrap().giorno, "2020-01-01");
        assert_eq!(r.cambi[0], ("foto".into(), 1000, 900));
        let testo = in_testo(&r);
        assert!(testo.contains("2020-01-01") && testo.contains("foto"), "{testo}");
        assert!(in_breve(&r).contains("foto"));
        assert_eq!(leggi_foto(&c).len(), 2); // una per giorno
        assert!(fai(&p.d.join("manca"), &Ferma::nuovo(), None).is_err());
    }
}
