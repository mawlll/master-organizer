// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il registro delle mosse (`<dati>/registro/<AAAAmmgg_HHMMSS>_<tipo>_<6 esadecimali>.json`) e
//! il loro annullamento. Stesso formato della versione Python 0.10: i registri scritti da una
//! si annullano dall'altra.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{cartella_dati, come_pathlib, esadecimale, rimessi, rinomina_esclusiva, sposta_file, stesso_disco, tra_dischi};
use crate::base::{con_nome, nome, suffisso, testo};
use crate::lingua::{t, tf};
use crate::{Avanzamento, Errore, Esito, Ferma};

/// L'ora locale nel formato di `time.strftime`.
pub(crate) fn adesso(formato: &str) -> String {
    chrono::Local::now().format(formato).to_string()
}

/// `time.time()`: secondi dal 1970, con i decimali.
pub(crate) fn ora_secondi() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Il testo JSON come `json.dumps(d, ensure_ascii=False, indent=1)`.
pub(crate) fn json_testo(d: &Value) -> io::Result<String> {
    let mut buf = Vec::new();
    let formato = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formato);
    d.serialize(&mut ser).map_err(io::Error::other)?;
    String::from_utf8(buf).map_err(io::Error::other)
}

/// Scrive un registro NUOVO (mai sopra un altro: il nome ha una parte a caso, e se esistesse
/// gia' se ne sceglie un'altra).
pub(crate) fn scrivi_nuovo(tipo: &str, d: &Value) -> io::Result<PathBuf> {
    let cartella = cartella_dati().join("history");
    fs::create_dir_all(&cartella)?;
    let contenuto = json_testo(d)?;
    let mut tentativi = 0;
    loop {
        let f = cartella.join(format!("{}_{}_{}.json", adesso("%Y%m%d_%H%M%S"), tipo, esadecimale(6)));
        match OpenOptions::new().write(true).create_new(true).open(&f) {
            Ok(mut h) => {
                if let Err(e) = h.write_all(contenuto.as_bytes()) {
                    drop(h);
                    let _ = fs::remove_file(&f); // il nostro file a meta'
                    return Err(e);
                }
                return Ok(f);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists && tentativi < 100 => tentativi += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Riscrive un registro (nostro) in modo atomico: temporaneo accanto + sostituzione.
pub(crate) fn riscrivi(f: &Path, d: &Value) -> io::Result<()> {
    let contenuto = json_testo(d)?;
    let tmp = con_nome(f, &format!(".{}.{}.tmp", nome(f), esadecimale(6)));
    let esito = (|| -> io::Result<()> {
        let mut h = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        h.write_all(contenuto.as_bytes())?;
        h.sync_all()?;
        drop(h);
        // os.replace di un file NOSTRO: qui sostituire e' voluto
        fs::rename(&tmp, f)
    })();
    if esito.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    esito
}

/// mosse = [(da, a), ...] gia' eseguite. Serve per l'annullamento. None se non c'e' niente.
pub fn scrivi_registro(tipo: &str, mosse: &[(PathBuf, PathBuf)], descrizione: &str) -> io::Result<Option<PathBuf>> {
    if mosse.is_empty() {
        return Ok(None);
    }
    let d = json!({
        "quando": adesso("%Y-%m-%d %H:%M:%S"),
        "tipo": tipo,
        "descrizione": descrizione,
        "annullato": false,
        "mosse": mosse.iter().map(|(a, b)| json!([testo(a), testo(b)])).collect::<Vec<_>>(),
    });
    scrivi_nuovo(tipo, &d).map(Some)
}

/// Tutti i registri, dal piu' recente; ognuno con la chiave `file` (dove sta). Quelli illeggibili
/// si saltano.
pub fn elenco_registri() -> Vec<Map<String, Value>> {
    let cartella = cartella_dati().join("history");
    let Ok(voci) = fs::read_dir(&cartella) else {
        return Vec::new();
    };
    let windows = cfg!(windows);
    let mut file: Vec<PathBuf> = voci
        .flatten()
        .map(|v| v.path())
        .filter(|p| if windows { suffisso(p).to_lowercase() == ".json" } else { suffisso(p) == ".json" })
        .collect();
    // l'ordine di pathlib: su Windows senza distinguere le maiuscole
    let chiave = |p: &PathBuf| if windows { testo(p).to_lowercase() } else { testo(p) };
    file.sort_by_key(|p| std::cmp::Reverse(chiave(p)));
    let mut out = Vec::new();
    for f in file {
        let Ok(contenuto) = fs::read_to_string(&f) else { continue };
        let Ok(Value::Object(mut d)) = serde_json::from_str::<Value>(contenuto.trim_start_matches('\u{feff}')) else {
            continue;
        };
        d.insert("file".into(), json!(testo(&f)));
        out.push(d);
    }
    out
}

/// Un'operazione e' fallita e non tutti i file sono tornati al loro nome: quelli rimasti
/// sono in un registro di recupero, annullabile dalla scheda Registro. Viaggia dentro un
/// `io::Error` (e' un `OSError` in Python): [`ripristino_incompleto`] lo riconosce.
#[derive(Debug, Clone)]
pub struct RipristinoIncompleto {
    pub messaggio: String,
    /// il registro di recupero (None se non si e' potuto scrivere)
    pub registro: Option<PathBuf>,
    /// quanti file non sono tornati al loro nome
    pub rimasti: usize,
}

impl fmt::Display for RipristinoIncompleto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.messaggio)
    }
}

impl std::error::Error for RipristinoIncompleto {}

/// Il `RipristinoIncompleto` dentro un errore, se c'e' (`isinstance(e, RipristinoIncompleto)`).
pub fn ripristino_incompleto(e: &io::Error) -> Option<&RipristinoIncompleto> {
    e.get_ref().and_then(|x| x.downcast_ref::<RipristinoIncompleto>())
}

type Tripla = (PathBuf, PathBuf, PathBuf); // (da, temporaneo, a)

/// Esegue (da, a) passando da nomi temporanei: scambi (a->b, b->a) e cambi di sole
/// maiuscole funzionano. Se qualcosa fallisce torna tutto com'era e restituisce l'errore; se
/// anche il ritorno fallisce per qualche file, scrive un registro di recupero e da'
/// [`RipristinoIncompleto`]. «Fermato» = errore `Interrupted`. Ritorna le mosse fatte.
pub fn sposta_a_due_fasi(
    mosse: &[(PathBuf, PathBuf)],
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let mut temporanei: Vec<Tripla> = Vec::new();
    let mut fatti: Vec<Tripla> = Vec::new();
    let totale = mosse.len().saturating_mul(2);
    // anche un arresto improvviso (dentro `avanzamento`) rimette tutto com'era: `except BaseException`
    let esito = panic::catch_unwind(AssertUnwindSafe(|| -> io::Result<()> {
        for (i, (da, a)) in mosse.iter().enumerate() {
            if ferma.is_some_and(Ferma::richiesto) {
                return Err(io::Error::new(ErrorKind::Interrupted, t("fermato dall'utente")));
            }
            let tmp = con_nome(da, &format!(".orgtmp_{}{}", esadecimale(10), suffisso(da)));
            rinomina_esclusiva(da, &tmp)?;
            temporanei.push((da.clone(), tmp, a.clone()));
            if let Some(f) = avanzamento {
                f(i + 1, totale);
            }
        }
        for (j, (da, tmp, a)) in temporanei.iter().enumerate() {
            if let Some(sopra) = a.parent()
                && !sopra.as_os_str().is_empty()
            {
                fs::create_dir_all(sopra)?;
            }
            rinomina_esclusiva(tmp, a)?;
            fatti.push((da.clone(), tmp.clone(), a.clone()));
            if let Some(f) = avanzamento {
                f(mosse.len() + j + 1, totale);
            }
        }
        Ok(())
    }));
    let errore = match esito {
        Ok(Ok(())) => return Ok(temporanei.into_iter().map(|(da, _, a)| (da, a)).collect()),
        Ok(Err(e)) => Ok(e),
        Err(arresto) => Err(arresto),
    };
    let rimasti = torna_indietro(&temporanei, &fatti);
    let (testo_errore, arresto) = match errore {
        Ok(e) => (e.to_string(), Err(e)),
        Err(a) => (String::from("panic"), Ok(a)),
    };
    let incompleto = if rimasti.is_empty() {
        None
    } else {
        let mosse_recupero: Vec<(PathBuf, PathBuf)> =
            rimasti.iter().map(|(ora, orig)| (orig.clone(), ora.clone())).collect();
        let descrizione = tf("{0} file da rimettere a posto dopo un errore", &[&rimasti.len()]);
        let registro = scrivi_registro("recupero", &mosse_recupero, &descrizione).ok().flatten();
        let dove = registro.as_ref().map(|r| testo(r)).unwrap_or_default();
        let messaggio = tf(
            "{0}. {1} file non sono tornati al loro nome: annullabili dalla scheda Registro (recupero). {2}",
            &[&testo_errore, &rimasti.len(), &dove],
        );
        Some(RipristinoIncompleto { messaggio, registro, rimasti: rimasti.len() })
    };
    match arresto {
        Ok(a) => panic::resume_unwind(a),
        Err(e) => Err(match incompleto {
            Some(r) => io::Error::other(r),
            None => e,
        }),
    }
}

/// Rimette ai nomi di prima; ritorna (dove si trova ora, nome originale) dei file rimasti fuori.
fn torna_indietro(temporanei: &[Tripla], fatti: &[Tripla]) -> Vec<(PathBuf, PathBuf)> {
    let mut rimasti: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (da, tmp, a) in fatti.iter().rev() {
        if rinomina_esclusiva(a, tmp).is_err() {
            rimasti.push((a.clone(), da.clone()));
        }
    }
    let fatti_tmp: HashSet<&PathBuf> = fatti.iter().map(|(_, t, _)| t).collect();
    for (da, tmp, _) in temporanei.iter().rev() {
        if fatti_tmp.contains(tmp) && rimasti.iter().any(|r| &r.1 == da) {
            continue;
        }
        if rinomina_esclusiva(tmp, da).is_err() {
            rimasti.push((tmp.clone(), da.clone()));
        }
    }
    rimasti
}

/// La «verita'» di un valore come in Python (`if d.get("annullato")`).
fn vero(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Rimette dal Cestino i file del giro (tutti, o solo `indici`). Quelli non rimessi restano
/// nel registro: si puo' riprovare. Ritorna (rimessi, problemi).
pub fn annulla_cestino(
    f: &Path,
    d: &mut Map<String, Value>,
    indici: Option<&[usize]>,
) -> io::Result<(usize, Vec<String>)> {
    let voci: Vec<Value> = match d.get("voci") {
        Some(Value::Array(v)) => v.clone(),
        _ => Vec::new(),
    };
    let scelti: Vec<usize> = (0..voci.len()).filter(|i| indici.is_none_or(|s| s.contains(i))).collect();
    let da_rimettere: Vec<Value> = scelti.iter().filter_map(|&i| voci.get(i).cloned()).collect();
    let (rimesse, problemi) = crate::ripristino::ripristina(&da_rimettere);
    let rimessi: HashSet<usize> = rimesse.iter().filter_map(|&k| scelti.get(k).copied()).collect();
    let restano: Vec<Value> =
        voci.into_iter().enumerate().filter(|(i, _)| !rimessi.contains(i)).map(|(_, v)| v).collect();
    let annullato = restano.is_empty();
    d.insert("voci".into(), Value::Array(restano));
    d.insert("annullato".into(), json!(annullato));
    riscrivi(f, &Value::Object(d.clone()))?;
    Ok((rimessi.len(), problemi))
}

fn leggi_registro(f: &Path) -> Esito<Map<String, Value>> {
    let contenuto = fs::read_to_string(f)?;
    match serde_json::from_str::<Value>(contenuto.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(d)) => Ok(d),
        Ok(_) => Err(Errore::valore(testo(f))),
        Err(e) => Err(Errore::valore(e.to_string())),
    }
}

fn leggi_mosse(d: &Map<String, Value>) -> Esito<Vec<(PathBuf, PathBuf)>> {
    // KeyError: 'mosse' in Python
    let Some(Value::Array(elenco)) = d.get("mosse") else {
        return Err(Errore::valore("'mosse'"));
    };
    let mut mosse = Vec::with_capacity(elenco.len());
    for m in elenco {
        match m.as_array().map(Vec::as_slice) {
            Some([Value::String(da), Value::String(a)]) => mosse.push((come_pathlib(da), come_pathlib(a))),
            _ => return Err(Errore::valore(format!("'mosse': {m}"))),
        }
    }
    Ok(mosse)
}

// ------------------------------------------------------------------------------------------------
// REGISTRI DEI TAG: li annulla il modulo `tag` (feature «tag»), con questa firma ESATTA:
//
//     pub fn annulla(file_registro: &Path, d: &serde_json::Value) -> Esito<(usize, Vec<String>)>
//
// (`d` = il registro letto, un oggetto JSON; stesso ritorno di `annulla_registro`).
// ------------------------------------------------------------------------------------------------
#[cfg(feature = "tag")]
fn annulla_tag(f: &Path, d: &Map<String, Value>) -> Esito<(usize, Vec<String>)> {
    crate::tag::annulla(f, &Value::Object(d.clone()))
}

#[cfg(not(feature = "tag"))]
fn annulla_tag(f: &Path, _d: &Map<String, Value>) -> Esito<(usize, Vec<String>)> {
    Err(Errore::esecuzione(format!("{}: tag", testo(f))))
}

/// Riporta i file ai nomi/posti di prima. Un posto vecchio occupato da un file che lo
/// stesso annullamento libera (scambi, catene) non e' un problema. Quelli saltati restano nel
/// registro: si puo' riprovare. Ritorna (rimessi, problemi).
pub fn annulla_registro(file_registro: &Path) -> Esito<(usize, Vec<String>)> {
    let f = file_registro;
    let mut d = leggi_registro(f)?;
    if vero(d.get("annullato")) {
        return Ok((0, vec![t("già annullato")]));
    }
    match d.get("tipo").and_then(Value::as_str) {
        Some("tag") => return annulla_tag(f, &d),
        Some("cestino") => return Ok(annulla_cestino(f, &mut d, None)?),
        _ => {}
    }
    let mosse = leggi_mosse(&d)?;
    let minuscolo = |p: &Path| testo(p).to_lowercase();
    // una mossa saltata NON libera il suo posto: si ricalcola finche' l'elenco non cambia piu',
    // altrimenti una catena con un anello rotto bloccava tutto l'annullamento
    let mut bloccate: HashSet<(PathBuf, PathBuf)> = HashSet::new();
    // cartella rinominata DOPO un file che ci sta dentro (nomi sistemati dal fondo): il percorso del
    // file torna vero solo quando la cartella e' tornata. Si va in ordine, controllando ogni volta.
    let annidate = mosse.iter().enumerate().any(|(i, (_, a))| {
        mosse.iter().skip(i + 1).any(|(da, _)| a != da && a.starts_with(da))
    });
    let (inverse, mut problemi, mut saltate) = if annidate {
        (mosse.iter().rev().map(|(da, a)| (a.clone(), da.clone())).collect(), Vec::new(), Vec::new())
    } else { loop {
        let liberati: HashSet<String> = mosse
            .iter()
            .filter(|(da, a)| a.exists() && !bloccate.contains(&(da.clone(), a.clone())))
            .map(|(_, a)| minuscolo(a))
            .collect();
        let mut inverse: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut problemi: Vec<String> = Vec::new();
        let mut saltate: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (da, a) in mosse.iter().rev() {
            if !a.exists() {
                problemi.push(tf("sparito: {0}", &[&a.display()]));
                saltate.push((da.clone(), a.clone()));
            } else if da.exists() && !liberati.contains(&minuscolo(da)) && minuscolo(da) != minuscolo(a) {
                problemi.push(tf("posto occupato: {0}", &[&da.display()]));
                saltate.push((da.clone(), a.clone()));
            } else {
                inverse.push((a.clone(), da.clone()));
            }
        }
        if saltate.iter().all(|s| bloccate.contains(s)) {
            break (inverse, problemi, saltate);
        }
        bloccate.extend(saltate);
    } };
    let mut fatte: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut insieme = !annidate && !inverse.is_empty() && inverse.iter().all(|(a, b)| stesso_disco(a, b));
    if insieme {
        if let Err(e) = rimessi::segna(inverse.iter().map(|(a, b)| (a.as_path(), b.as_path()))) {
            problemi.push(format!("rimessi.jsonl: {e}"));
        }
        match sposta_a_due_fasi(&inverse, None, None) {
            Ok(f) => fatte = f,
            Err(e) if ripristino_incompleto(&e).is_some() => return Err(Errore::Io(e)),
            // un file aperto altrove: le due fasi hanno rimesso tutto com'era. Si va una mossa
            // per volta, cosi' gli altri tornano a posto e quello bloccato resta nel registro
            Err(_) => insieme = false,
        }
    }
    if !insieme {
        // una per volta, mai sopra
        for (a, b) in &inverse {
            if annidate {
                let guaio = if !a.exists() {
                    Some(tf("sparito: {0}", &[&a.display()]))
                } else if b.exists() && minuscolo(a) != minuscolo(b) {
                    Some(tf("posto occupato: {0}", &[&b.display()]))
                } else {
                    None
                };
                if let Some(g) = guaio {
                    problemi.push(g);
                    saltate.push((b.clone(), a.clone()));
                    continue;
                }
            }
            if let Err(e) = rimessi::segna([(a.as_path(), b.as_path())]) {
                problemi.push(format!("rimessi.jsonl: {e}"));
            }
            let esito = (|| -> io::Result<()> {
                if let Some(sopra) = b.parent()
                    && !sopra.as_os_str().is_empty()
                {
                    fs::create_dir_all(sopra)?;
                }
                if stesso_disco(a, b) {
                    // regge anche il cambio di sole maiuscole
                    match sposta_a_due_fasi(&[(a.clone(), b.clone())], None, None) {
                        // lo stesso disco montato in due posti (contenitori): rinominare non si puo'
                        Err(e) if tra_dischi(&e) => {}
                        esito => return esito.map(|_| ()),
                    }
                }
                sposta_file(a, b, false)
            })();
            match esito {
                Ok(()) => {
                    let _ = rimessi::segna([(b.as_path(), b.as_path())]); // una copia fra dischi puo' durare ore: l'ora giusta e' questa
                    fatte.push((a.clone(), b.clone()));
                }
                Err(e) => {
                    problemi.push(format!("{}: {e}", a.display()));
                    saltate.push((b.clone(), a.clone()));
                }
            }
        }
    }
    let annullato = saltate.is_empty();
    d.insert("mosse".into(), Value::Array(saltate.iter().rev().map(|(x, y)| json!([testo(x), testo(y)])).collect()));
    d.insert("annullato".into(), json!(annullato));
    d.insert("problemi_annullamento".into(), json!(problemi));
    riscrivi(f, &Value::Object(d))?;
    Ok((fatte.len(), problemi))
}
