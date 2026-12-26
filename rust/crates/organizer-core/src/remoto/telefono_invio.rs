// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il lato telefono del backup: elenca le origini, chiede al PC cosa gli manca, manda solo quello e
//! racconta a che punto e'. Si ferma se lo dice il telefono o il PC.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::canale::{DATI, Flusso, JSON, MASSIMO_PEZZO};
use super::condivisione::impronta_con;
use super::protocollo::{Richiesta, Risposta, VoceTelefono};
use super::telefono::MASSIMO_VOCI;

/// File al massimo in un giro.
const MASSIMO_FILE: usize = 500_000;
const PROFONDITA: usize = 24;
/// Quanto pesa al massimo una domanda «cosa manca» (sta in un pezzo del canale).
const PESO_DOMANDA: usize = 40_000;
/// File di fila andati male per il canale oltre i quali il giro si arrende.
const CADUTE: usize = 3;
/// Quanto si aspetta un PC che non risponde piu' (Wi-Fi che si riaggancia, Remoto riacceso), e ogni quanto si riprova.
const ATTESA_PC: Duration = Duration::from_secs(180);
const PAUSA: Duration = Duration::from_secs(5);
/// Il PC tiene occupato il file finche' non si accorge che il canale di prima e' caduto (due minuti).
const ATTESA_OCCUPATO: Duration = Duration::from_secs(150);
/// Mentre si calcola l'impronta di un file grande si dice al PC che il telefono c'e' ancora.
const BATTITO: Duration = Duration::from_secs(30);
/// L'attesa normale di una risposta, e quella in piu' per ogni tanti byte che il PC deve ricontrollare.
const ATTESA: Duration = Duration::from_secs(10);
const ATTESA_VERIFICA: Duration = Duration::from_secs(60);
const BYTE_AL_SECONDO: u64 = 4 * 1024 * 1024;

/// Una cartella (o un file solo) da salvare, con il nome che avra' sul PC.
#[derive(Debug, Clone)]
pub struct Origine {
    pub percorso: PathBuf,
    pub nome: String,
}

/// Com'e' andato il giro.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Esito {
    /// file copiati e file che mancavano
    pub fatti: u64,
    pub totali: u64,
    pub byte: u64,
    pub errori: u64,
    pub fermato: bool,
}

struct Trovato {
    voce: VoceTelefono,
    file: PathBuf,
}

fn aggiungi(v: &mut Vec<Trovato>, file: &Path, nome: String, m: &fs::Metadata) {
    if v.len() < MASSIMO_FILE {
        let modificato = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        v.push(Trovato { voce: VoceTelefono { percorso: nome, byte: m.len(), modificato }, file: file.to_path_buf() });
    }
}

/// Senza seguire i collegamenti, senza i nascosti (miniature, cestini, parziali).
fn cammina(cartella: &Path, nome: &str, giu: usize, v: &mut Vec<Trovato>) {
    let Ok(it) = fs::read_dir(cartella) else { return };
    for e in it.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with('.') {
            continue;
        }
        let p = e.path();
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        let rel = format!("{nome}/{n}");
        if m.is_dir() {
            if giu < PROFONDITA {
                cammina(&p, &rel, giu + 1, v);
            }
        } else if m.is_file() && !n.ends_with(".organizer-parziale") {
            aggiungi(v, &p, rel, &m);
        }
    }
}

fn elenca(origini: &[Origine]) -> Vec<Trovato> {
    let mut v = Vec::new();
    for o in origini {
        let Ok(m) = fs::symlink_metadata(&o.percorso) else { continue };
        if m.is_dir() {
            cammina(&o.percorso, &o.nome, 0, &mut v);
        } else if m.is_file() {
            aggiungi(&mut v, &o.percorso, o.nome.clone(), &m);
        }
    }
    v
}

fn chiedi(k: &mut dyn Flusso, r: &Richiesta) -> io::Result<Risposta> {
    k.invia(JSON, &serde_json::to_vec(r).map_err(io::Error::other)?)?;
    let (tipo, dati) = k.ricevi()?;
    if tipo != JSON {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "atteso un messaggio"));
    }
    serde_json::from_slice(&dati).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "messaggio non valido"))
}

fn messaggio(r: Risposta) -> String {
    match r {
        Risposta::Errore { messaggio, .. } => messaggio,
        _ => "risposta inattesa dal PC".into(),
    }
}

/// Manda un file. `Ok(false)` = il PC ha detto di no (il canale resta buono).
fn manda(k: &mut dyn Flusso, t: &Trovato, stato: &Richiesta, ferma: &dyn Fn() -> bool) -> io::Result<bool> {
    let fermo = || io::Error::from(io::ErrorKind::Interrupted);
    let mut battito = Instant::now();
    let mut canale: Option<io::Error> = None;
    let impronta = impronta_con(&t.file, &mut || {
        let mut esito = if ferma() { Err(fermo()) } else { Ok(()) };
        if esito.is_ok() && battito.elapsed() >= BATTITO {
            battito = Instant::now();
            esito = match chiedi(k, stato) {
                Ok(Risposta::TelPiano { ferma: true, .. }) => Err(fermo()),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            };
        }
        esito.map_err(|e| {
            let tipo = e.kind();
            canale = Some(e);
            io::Error::from(tipo)
        })
    });
    if let Some(e) = canale {
        return Err(e);
    }
    let Ok(sha256) = impronta else { return Ok(false) };
    let Ok(mut f) = File::open(&t.file) else { return Ok(false) };
    let v = &t.voce;
    let domanda = Richiesta::TelSalva { percorso: v.percorso.clone(), byte: v.byte, modificato: v.modificato, sha256 };
    let inizio = Instant::now();
    let r = loop {
        let r = chiedi(k, &domanda)?;
        let occupato = matches!(&r, Risposta::Errore { codice, .. } if codice == "occupato");
        if !occupato || inizio.elapsed() >= ATTESA_OCCUPATO {
            break r;
        }
        if ferma() {
            return Err(fermo());
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    if matches!(r, Risposta::Ricevuto { .. }) {
        return Ok(true); // c'era gia': la volta prima si era persa solo la risposta
    }
    let Risposta::Pronto { da_byte } = r else { return Ok(false) };
    f.seek(SeekFrom::Start(da_byte))?;
    let mut buf = vec![0u8; MASSIMO_PEZZO];
    let mut mandati = da_byte;
    while mandati < v.byte {
        // il canale si lascia cadere: il PC tiene il parziale e la volta dopo si riprende
        if ferma() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let quanti = usize::try_from((v.byte - mandati).min(MASSIMO_PEZZO as u64)).unwrap_or(MASSIMO_PEZZO);
        let n = f.read(buf.get_mut(..quanti).unwrap_or_default())?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "il file è cambiato durante l'invio"));
        }
        k.invia(DATI, buf.get(..n).unwrap_or_default())?;
        mandati += n as u64;
    }
    // il PC rilegge tutto il file prima di rispondere: l'attesa cresce con il peso
    k.attesa(ATTESA_VERIFICA + Duration::from_secs(v.byte / BYTE_AL_SECONDO))?;
    let (_, dati) = k.ricevi()?;
    k.attesa(ATTESA)?;
    Ok(matches!(serde_json::from_slice(&dati), Ok(Risposta::Ricevuto { .. })))
}

/// Riapre il canale dopo una caduta, con pazienza. `None` = nel frattempo si e' fermato dal telefono.
fn riconnetti<K>(connetti: &mut impl FnMut() -> Result<K, String>, ferma: &dyn Fn() -> bool) -> Result<Option<K>, String> {
    let pausa = crate::innesto!("telefono.pausa", Duration).unwrap_or(PAUSA);
    let inizio = Instant::now();
    loop {
        if ferma() {
            return Ok(None);
        }
        match connetti() {
            Ok(k) => return Ok(Some(k)),
            Err(e) if inizio.elapsed() >= ATTESA_PC => return Err(e),
            Err(_) => {}
        }
        let da = Instant::now();
        while da.elapsed() < pausa && !ferma() {
            std::thread::sleep(pausa.min(Duration::from_millis(250)));
        }
    }
}

/// Il giro intero. `connetti` apre un canale nuovo col PC (anche dopo una caduta); `avanza` si chiama
/// a ogni file. `assenti`: le categorie che il telefono non ha potuto leggere, da dire al PC.
pub fn copia<K: Flusso>(
    mut connetti: impl FnMut() -> Result<K, String>,
    origini: &[Origine],
    assenti: &[String],
    ferma: &dyn Fn() -> bool,
    avanza: &dyn Fn(&Esito),
) -> Result<Esito, String> {
    let tutti = elenca(origini);
    let mut k = connetti()?;
    // cosa manca, a mazzetti che stanno in un messaggio
    let mut mancanti: Vec<&Trovato> = Vec::new();
    let mut da = 0;
    while da < tutti.len() {
        let mut peso = 0;
        let mazzo: Vec<VoceTelefono> = tutti
            .iter()
            .skip(da)
            .take(MASSIMO_VOCI)
            .take_while(|t| {
                // i caratteri da proteggere nel JSON allungano il nome: si conta largo
                peso += t.voce.percorso.len() * 2 + 80;
                peso <= PESO_DOMANDA
            })
            .map(|t| t.voce.clone())
            .collect();
        if mazzo.is_empty() {
            da += 1; // un percorso smisurato: si salta
            continue;
        }
        let quanti = mazzo.len();
        match chiedi(&mut k, &Richiesta::TelMancanti { voci: mazzo }).map_err(|e| e.to_string())? {
            Risposta::TelMancanti { indici } => mancanti.extend(indici.iter().filter_map(|i| tutti.get(da + *i as usize))),
            altro => return Err(messaggio(altro)),
        }
        da += quanti;
    }
    let mut e = Esito { totali: mancanti.len() as u64, ..Default::default() };
    // quanti sono si dice subito: il primo puo' essere un video da giga
    let stato = |e: &Esito, finito| Richiesta::TelStato {
        fatti: e.fatti,
        totali: e.totali,
        byte: e.byte,
        errori: e.errori,
        finito,
        assenti: assenti.to_vec(),
    };
    avanza(&e);
    let mut ultimo: Option<Instant> = None;
    let mut cadute = 0;
    'file: for t in mancanti {
        if ferma() {
            e.fermato = true;
            break;
        }
        if ultimo.is_none_or(|u| u.elapsed() > Duration::from_secs(1)) {
            ultimo = Some(Instant::now());
            if let Ok(Risposta::TelPiano { ferma: true, .. }) = chiedi(&mut k, &stato(&e, false)) {
                e.fermato = true;
                break;
            }
        }
        // «Ferma» premuto sul PC a meta' di un file arriva come rifiuto o come canale caduto
        let detto_fermo = |k: &mut K, e: &Esito| matches!(chiedi(k, &stato(e, false)), Ok(Risposta::TelPiano { ferma: true, .. }));
        let mut riprovato = false;
        loop {
            match manda(&mut k, t, &stato(&e, false), ferma) {
                Ok(true) => {
                    e.fatti += 1;
                    e.byte += t.voce.byte;
                    cadute = 0;
                    break;
                }
                Ok(false) => {
                    if detto_fermo(&mut k, &e) {
                        e.fermato = true;
                        break 'file;
                    }
                    e.errori += 1;
                    break;
                }
                Err(x) if x.kind() == io::ErrorKind::Interrupted => {
                    e.fermato = true;
                    k = connetti()?;
                    break 'file;
                }
                Err(x) => {
                    let Some(nuovo) = riconnetti(&mut connetti, ferma)? else {
                        e.fermato = true;
                        avanza(&e);
                        return Ok(e);
                    };
                    k = nuovo;
                    if detto_fermo(&mut k, &e) {
                        e.fermato = true;
                        break 'file;
                    }
                    ultimo = Some(Instant::now());
                    // lo stesso file, da dove era arrivato; se cade di nuovo si passa oltre
                    if !riprovato {
                        riprovato = true;
                        continue;
                    }
                    cadute += 1;
                    e.errori += 1;
                    if cadute >= CADUTE {
                        return Err(x.to_string());
                    }
                    break;
                }
            }
        }
        avanza(&e);
    }
    chiedi(&mut k, &stato(&e, true)).map_err(|x| x.to_string())?;
    avanza(&e);
    Ok(e)
}
