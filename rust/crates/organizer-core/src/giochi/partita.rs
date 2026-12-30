// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I dati della partita che Dota 2 e Counter-Strike 2 mandano da soli a chi li chiede: «Game State Integration», la
//! funzione di Valve. Si scrive un file nella cartella delle configurazioni del gioco, e lui manda a 127.0.0.1 lo stato
//! del giocatore; del gioco in esecuzione non si tocca e non si legge niente.
//!
//! Nel messaggio ci sono anche il numero di Steam, il nome e quello della partita: qui si prendono solo i campi di
//! [`Partita`], e il resto non si scrive da nessuna parte.
//!
//! Provato con Dota 2 (client del 23/12/2026): i dati arrivano dentro una partita, non dal menu, e l'opzione di avvio
//! `-gamestateintegration` non serve. Counter-Strike 2 segue la documentazione, mai visto dal vero.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Gioco, Negozio, Stato, guida};
use crate::base::{Errore, Esito, Ferma};
use crate::remoto::protocollo::{AbilitaLol, OggettoLol, Partita, Ricarica, SchedaLol, VocePartita};
use crate::{ambiente, condiviso};

/// Sta scritta nel file del gioco: cambiarla vuol dire riscriverlo.
pub const PORTA: u16 = 47476;
use super::FILE_DELLA_PARTITA as FILE;
/// La prima riga dei nostri file: quelli di altri programmi non si toccano.
const FIRMA: &str = "\"Master Organizer\"";
const TESTATA: usize = 8 * 1024;
const CORPO: usize = 512 * 1024;
const TEMPO: Duration = Duration::from_secs(2);
/// Il gioco si fa vivo almeno ogni 10 secondi: oltre questo la partita e' finita.
const VALIDA: Duration = Duration::from_secs(30);
/// Ogni quanto chi riceve rilegge la scelta: puo' averla cambiata un altro Organizer aperto (finestra e riga di comando).
const RILEGGI: Duration = Duration::from_secs(10);
/// Ogni quanto si rimettono i file che mancano: un gioco installato, aggiornato o ricollegato dopo.
const RIPASSA: Duration = Duration::from_secs(600);

struct Titolo {
    /// il numero su Steam
    id: &'static str,
    /// dalla cartella del gioco; quella di Dota 2 la si crea
    dove: &'static [&'static str],
    crea: bool,
    dati: &'static [&'static str],
    leggi: fn(&Value) -> Partita,
}

#[path = "partita_lol.rs"]
mod lol;
#[path = "partita_altri.rs"]
mod altri;

const TITOLI: [Titolo; 2] = [
    Titolo {
        id: "570",
        dove: &["game", "dota", "cfg", "gamestate_integration"],
        crea: true,
        dati: &["provider", "map", "player", "hero", "abilities", "items"],
        leggi: dota2,
    },
    Titolo {
        id: "730",
        dove: &["game", "csgo", "cfg"],
        crea: false,
        dati: &["provider", "map", "round", "player_id", "player_state", "player_weapons", "player_match_stats"],
        leggi: cs2,
    },
];

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Scelta {
    acceso: bool,
    /// il gioco la rimanda in ogni messaggio: senza, chiunque sul computer potrebbe scrivere sul pannello
    chiave: String,
}

static ULTIMA: Mutex<Option<(Instant, Partita)>> = Mutex::new(None);
/// Il filo che cura i file e la finestra che accende e spegne non scrivono insieme. Mai preso mentre si cercano i giochi.
static SCRITTURA: Mutex<()> = Mutex::new(());
static OCCUPATA: AtomicBool = AtomicBool::new(false);
/// Cambia a ogni accensione e spegnimento: chi riceve rilegge la scelta.
static VOLTA: AtomicU64 = AtomicU64::new(0);

fn file() -> PathBuf {
    ambiente::cartella_dati().join("partita.json")
}

fn scelta() -> Scelta {
    fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn salva(s: &Scelta) -> Esito<()> {
    let f = file();
    if let Some(c) = f.parent() {
        fs::create_dir_all(c)?;
    }
    let testo = serde_json::to_string(s).map_err(|e| Errore::valore(e.to_string()))?;
    Ok(condiviso::scrivi(&f, &testo)?)
}

pub fn accesa() -> bool {
    scelta().acceso
}

/// Un altro programma ha gia' preso la porta scritta nei file: dai giochi non arriva niente.
pub fn porta_occupata() -> bool {
    OCCUPATA.load(Ordering::SeqCst)
}

fn titolo_di(g: &Gioco) -> Option<&'static Titolo> {
    TITOLI.iter().find(|t| g.negozio == Negozio::Steam && g.id == t.id)
}

/// Questo gioco sa mandare i suoi dati?
pub fn prevista(g: &Gioco) -> bool {
    titolo_di(g).is_some() || chiesto(g).is_some()
}

/// League of Legends: non ha file da scrivere, i dati si chiedono ([`lol`]).
fn di_riot(g: &Gioco) -> bool {
    g.negozio == Negozio::Riot && g.id.starts_with("league_of_legends")
}

fn di_rocket(g: &Gioco) -> bool {
    matches!((g.negozio, g.id.as_str()), (Negozio::Steam, "252950") | (Negozio::Epic, "Sugar"))
}

/// I giochi a cui i dati si chiedono, invece di aspettare che li mandino.
fn chiesto(g: &Gioco) -> Option<fn() -> Option<Partita>> {
    if di_riot(g) {
        Some(lol::adesso)
    } else if di_rocket(g) {
        Some(altri::rocket)
    } else if g.negozio == Negozio::Battlenet && g.id.eq_ignore_ascii_case("s2") {
        Some(altri::starcraft)
    } else if g.negozio == Negozio::Steam && g.id == "1551360" {
        Some(guida::forza)
    } else if g.negozio == Negozio::Steam && g.id == "244210" {
        Some(guida::assetto)
    } else {
        None
    }
}

/// Il nome del gioco nelle [`super::schermate`]: quello di [`Partita::gioco`], o «altri».
pub fn chiave_di(g: &Gioco) -> &'static str {
    match titolo_di(g).map(|t| t.id) {
        Some("570") => "dota2",
        Some("730") => "cs2",
        _ if di_riot(g) => "lol",
        _ if di_rocket(g) => "rocketleague",
        _ if g.negozio == Negozio::Steam && g.id == "1551360" => "forza",
        _ if g.negozio == Negozio::Steam && g.id == "244210" => "assetto",
        _ if chiesto(g).is_some() => "sc2",
        _ => "altri",
    }
}

/// La partita di League letta adesso (per il filo del riepilogo).
pub(super) fn di_league() -> Option<Partita> {
    lol::adesso()
}

/// L'ultima di Dota arrivata dal gioco, se fresca (per il filo del riepilogo).
pub(super) fn ultima_dota() -> Option<Partita> {
    let u = ULTIMA.lock().unwrap_or_else(PoisonError::into_inner);
    u.as_ref().filter(|(quando, p)| p.gioco == "dota2" && quando.elapsed() < std::time::Duration::from_secs(15)).map(|(_, p)| p.clone())
}

pub(super) fn chiedi_al_client(indirizzo: &str, chi: Option<&str>) -> Option<Vec<u8>> {
    lol::chiedi(indirizzo, chi)
}

/// La partita del gioco aperto, da chi la racconta.
pub fn di(g: &Gioco) -> Option<Partita> {
    chiesto(g).map_or_else(adesso, |f| f())
}

/// La porta occupata riguarda solo i giochi che mandano loro.
pub fn occupata_per(g: &Gioco) -> bool {
    if chiave_di(g) == "forza" {
        return guida::porta_occupata();
    }
    chiesto(g).is_none() && porta_occupata()
}

fn cartella_di(t: &Titolo, gioco: &Path) -> PathBuf {
    t.dove.iter().fold(gioco.to_path_buf(), |c, x| c.join(x))
}

fn testo_del_file(t: &Titolo, chiave: &str) -> String {
    let dati: String = t.dati.iter().map(|d| format!("    \"{d}\" \"1\"\n")).collect();
    format!(
        "{FIRMA}\n{{\n  \"uri\" \"http://127.0.0.1:{PORTA}/partita\"\n  \"timeout\" \"5.0\"\n  \"buffer\" \"0.1\"\n  \"throttle\" \"0.5\"\n  \
         \"heartbeat\" \"10.0\"\n  \"auth\"\n  {{\n    \"token\" \"{chiave}\"\n  }}\n  \"data\"\n  {{\n{dati}  }}\n}}\n"
    )
}

/// Il file e' nostro? Uno con lo stesso nome scritto da altri si lascia stare.
fn nostro(f: &Path) -> Option<String> {
    fs::read_to_string(f).ok().filter(|t| t.starts_with(FIRMA))
}

fn installati() -> impl Iterator<Item = (Gioco, &'static Titolo)> {
    super::trova().giochi.into_iter().filter_map(|g| titolo_di(&g).map(|t| (g, t)))
}

/// Accende: scrive il file in ogni gioco installato che lo sa leggere. Torna i nomi di quelli pronti.
pub fn accendi() -> Esito<Vec<String>> {
    let mut s = scelta();
    if s.chiave.is_empty() {
        s.chiave = crate::remoto::casuali(24)?.iter().map(|b| format!("{b:02x}")).collect();
    }
    s.acceso = true;
    salva(&s)?;
    VOLTA.fetch_add(1, Ordering::SeqCst);
    prepara()
}

/// Rimette i file che mancano: un gioco installato dopo, o reinstallato. Da spenti non scrive niente.
pub fn prepara() -> Esito<Vec<String>> {
    let s = scelta();
    let mut pronti = Vec::new();
    if !s.acceso || s.chiave.is_empty() {
        return Ok(pronti);
    }
    let mut guasto = None;
    for (g, t) in installati().filter(|(g, _)| matches!(g.stato, Stato::Pronto | Stato::DaAggiornare)) {
        // la ricerca puo' durare (un disco di rete): intanto uno puo' avere spento
        let _solo = SCRITTURA.lock().unwrap_or_else(PoisonError::into_inner);
        if scelta() != s {
            break;
        }
        match metti(&cartella_di(t, &g.cartella), t, &s.chiave) {
            Ok(true) => pronti.push(g.nome),
            Ok(false) => {}
            Err(e) => _ = guasto.get_or_insert(e),
        }
    }
    // quelli a cui si chiede: Rocket League va acceso nel suo file, gli altri non vogliono niente
    for g in super::trova().giochi.into_iter().filter(|g| chiesto(g).is_some()) {
        let _solo = SCRITTURA.lock().unwrap_or_else(PoisonError::into_inner);
        if scelta() != s {
            break;
        }
        match if di_rocket(&g) { altri::accendi_rocket(&g.cartella) } else { Ok(true) } {
            Ok(true) => pronti.push(g.nome),
            Ok(false) => {}
            Err(e) => _ = guasto.get_or_insert(e),
        }
    }
    guasto.map_or(Ok(pronti), |e| Err(e.into()))
}

/// Il nostro file in una cartella. `false` = la cartella non c'e', o il file li' e' di un altro programma.
fn metti(c: &Path, t: &Titolo, chiave: &str) -> io::Result<bool> {
    if t.crea && c.parent().is_some_and(Path::is_dir) && !c.exists() {
        fs::create_dir(c)?;
    }
    let (f, testo) = (c.join(FILE), testo_del_file(t, chiave));
    let gia = nostro(&f);
    if !c.is_dir() || (gia.is_none() && f.exists()) {
        return Ok(false);
    }
    // uguale non si riscrive: per chi tiene d'occhio la cartella sarebbe un aggiornamento del gioco
    if gia.as_deref() != Some(&testo) {
        condiviso::scrivi(&f, &testo)?;
    }
    Ok(true)
}

/// Spegne e toglie i nostri file dai giochi.
pub fn spegni() -> Esito<()> {
    let mut s = scelta();
    s.acceso = false;
    salva(&s)?;
    VOLTA.fetch_add(1, Ordering::SeqCst);
    let rocket = {
        let _solo = SCRITTURA.lock().unwrap_or_else(PoisonError::into_inner);
        altri::spegni_rocket()
    };
    togli(&s.chiave)?;
    Ok(rocket?)
}

/// Toglie i nostri file da tutti i giochi; il primo guasto si dice alla fine. Solo quelli con la nostra chiave: un altro
/// Organizer (portatile, di un altro utente) ha il suo.
fn togli(chiave: &str) -> Esito<()> {
    let mut guasto = None;
    for (g, t) in installati() {
        let c = cartella_di(t, &g.cartella);
        let f = c.join(FILE);
        if chiave.is_empty() || !nostro(&f).is_some_and(|t| t.contains(chiave)) {
            continue;
        }
        if let Err(e) = fs::remove_file(&f) {
            guasto.get_or_insert(e);
        } else if t.crea && fs::symlink_metadata(&c).is_ok_and(|m| m.is_dir()) {
            // con dentro i file di altri non si toglie; un collegamento lo ha messo chi usa il PC, e resta
            let _ = fs::remove_dir(&c);
        }
    }
    guasto.map_or(Ok(()), |e| Err(e.into()))
}

/// Tiene i file come dice la scelta: accesa, li rimette ogni tanto; spenta, all'inizio toglie quelli rimasti (il disco
/// del gioco era staccato).
fn cura(ferma: &Ferma) {
    let s = scelta();
    if !s.acceso && !s.chiave.is_empty() {
        let _ = togli(&s.chiave); // si riprova al prossimo avvio
        let _solo = SCRITTURA.lock().unwrap_or_else(PoisonError::into_inner);
        if !scelta().acceso {
            let _ = altri::spegni_rocket();
        }
    }
    while !ferma.richiesto() {
        let _ = prepara();
        aspetta(RIPASSA, &|| !ferma.richiesto());
    }
}

/// La partita in corso, se il gioco se n'e' fatto vivo da poco.
pub fn adesso() -> Option<Partita> {
    let u = ULTIMA.lock().unwrap_or_else(PoisonError::into_inner);
    u.as_ref().filter(|(quando, _)| quando.elapsed() < VALIDA).map(|(_, p)| p.clone())
}

// --- quello che arriva dal gioco -------------------------------------------------------------------

/// Riceve dai giochi finche' non si ferma; da spenta non ascolta. Solo da questo computer.
pub fn ricevi(ferma: &Ferma) {
    // in un filo suo, che nessuno aspetta: cercare i giochi su un disco di rete spento puo' durare minuti
    let f = ferma.clone();
    let _cura = thread::Builder::new().name("partita: file".into()).spawn(move || cura(&f));
    while !ferma.richiesto() {
        let volta = VOLTA.load(Ordering::SeqCst);
        let s = scelta();
        let riletta = Cell::new(Instant::now());
        let continua = || {
            if ferma.richiesto() || VOLTA.load(Ordering::SeqCst) != volta {
                return false;
            }
            if riletta.get().elapsed() < crate::innesto!("giochi.partita.rileggi", Duration).unwrap_or(RILEGGI) {
                return true;
            }
            // cambiata, resta cambiata anche per chi lo richiede subito dopo
            let uguale = scelta() == s;
            if uguale {
                riletta.set(Instant::now());
            }
            uguale
        };
        if s.acceso {
            ascolta(&s.chiave, &continua);
            *ULTIMA.lock().unwrap_or_else(PoisonError::into_inner) = None;
        } else {
            aspetta(Duration::MAX, &continua);
        }
    }
    // la cartella dei dati di un collaudo sparisce con lui
    #[cfg(any(test, feature = "prova"))]
    if let Ok(c) = _cura {
        let _ = c.join();
    }
}

fn ascolta(chiave: &str, continua: &dyn Fn() -> bool) {
    let porta = crate::innesto!("giochi.partita", u16).unwrap_or(PORTA);
    let ascolto = loop {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, porta)).and_then(|l| l.set_nonblocking(true).map(|()| l));
        OCCUPATA.store(l.is_err(), Ordering::SeqCst);
        match l {
            Ok(l) => break l,
            Err(_) => aspetta(Duration::from_secs(30), continua),
        }
        if !continua() {
            OCCUPATA.store(false, Ordering::SeqCst);
            return;
        }
    };
    while continua() {
        match ascolto.accept() {
            Ok((s, _)) => {
                if let Ok(Some(p)) = messaggio(s, chiave) {
                    *ULTIMA.lock().unwrap_or_else(PoisonError::into_inner) = p.map(|p| (Instant::now(), p));
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn aspetta(quanto: Duration, continua: &dyn Fn() -> bool) {
    let da = Instant::now();
    while da.elapsed() < quanto && continua() {
        thread::sleep(Duration::from_millis(500));
    }
}

/// Un messaggio del gioco: la risposta si manda subito, senza non ne arrivano altri. `None` = non viene dal gioco;
/// `Some(None)` = il gioco c'e', ma non in una partita.
fn messaggio(mut s: TcpStream, chiave: &str) -> io::Result<Option<Option<Partita>>> {
    s.set_nonblocking(false)?;
    s.set_write_timeout(Some(TEMPO))?;
    let fine = Instant::now() + TEMPO;
    let mut letti = Vec::new();
    let corpo_da = loop {
        if let Some(i) = letti.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if letti.len() > TESTATA {
            return Ok(None);
        }
        leggi_ancora(&mut s, &mut letti, fine)?;
    };
    let testata = String::from_utf8_lossy(letti.get(..corpo_da).unwrap_or_default()).to_ascii_lowercase();
    let campo = |nome: &str| testata.lines().filter_map(|r| r.split_once(':')).find(|(n, _)| n.trim() == nome).map(|(_, v)| v.trim());
    let lungo = campo("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    // una pagina aperta nel browser dice da dove viene; il gioco no
    if !testata.starts_with("post ") || campo("origin").is_some() || lungo == 0 || lungo > CORPO {
        s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Ok(None);
    }
    if campo("expect").is_some() {
        s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    while letti.len() < corpo_da + lungo {
        leggi_ancora(&mut s, &mut letti, fine)?;
    }
    s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    Ok(letti.get(corpo_da..corpo_da + lungo).and_then(|c| interpreta(c, chiave)))
}

fn leggi_ancora(s: &mut TcpStream, in_: &mut Vec<u8>, fine: Instant) -> io::Result<()> {
    let resta = fine.saturating_duration_since(Instant::now());
    if resta.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    s.set_read_timeout(Some(resta))?;
    let mut b = [0u8; 16 * 1024];
    let n = s.read(&mut b)?;
    if n == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    in_.extend_from_slice(b.get(..n).unwrap_or_default());
    Ok(())
}

fn interpreta(corpo: &[u8], chiave: &str) -> Option<Option<Partita>> {
    let v: Value = serde_json::from_slice(corpo).ok()?;
    let sua = v.pointer("/auth/token").and_then(Value::as_str)?;
    if chiave.is_empty() || !crate::remoto::uguali(sua.as_bytes(), chiave.as_bytes()) {
        return None;
    }
    let id = num(&v, "/provider/appid")?.to_string();
    let t = TITOLI.iter().find(|t| t.id == id)?;
    // dal menu arriva solo il nome del gioco
    Some(v.pointer("/map/name").map(|_| (t.leggi)(&v)))
}

/// Un numero, anche scritto come testo; quelli assurdi si tagliano.
fn num(v: &Value, dove: &str) -> Option<i64> {
    let x = v.pointer(dove)?;
    let n = x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)).or_else(|| x.as_str()?.trim().parse().ok())?;
    Some(n.clamp(-1_000_000_000, 1_000_000_000))
}

fn testo<'a>(v: &'a Value, dove: &str) -> &'a str {
    v.pointer(dove).and_then(Value::as_str).unwrap_or_default()
}

fn vero(v: &Value, dove: &str) -> bool {
    v.pointer(dove).and_then(Value::as_bool).unwrap_or(false)
}

fn coppia(v: &Value, uno: &str, due: &str) -> Option<[i64; 2]> {
    Some([num(v, uno)?, num(v, due)?])
}

fn voce(cosa: &str, valore: Option<impl ToString>) -> Option<VocePartita> {
    valore.map(|x| VocePartita { cosa: cosa.into(), valore: x.to_string() })
}

/// «black_king_bar» diventa «Black King Bar». Solo lettere, cifre e poco altro: e' testo che arriva da fuori.
fn leggibile(nome: &str) -> String {
    let parola = |p: &str| {
        let mut c = p.chars();
        c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    let puro: String = nome.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).take(40).collect();
    puro.split_whitespace().map(parola).collect::<Vec<_>>().join(" ")
}

/// Gli eroi che dentro il gioco hanno un altro nome.
const EROI: [(&str, &str); 23] = [
    ("antimage", "Anti-Mage"),
    ("nevermore", "Shadow Fiend"),
    ("vengefulspirit", "Vengeful Spirit"),
    ("windrunner", "Windranger"),
    ("zuus", "Zeus"),
    ("necrolyte", "Necrophos"),
    ("queenofpain", "Queen of Pain"),
    ("skeleton_king", "Wraith King"),
    ("rattletrap", "Clockwerk"),
    ("furion", "Nature's Prophet"),
    ("life_stealer", "Lifestealer"),
    ("doom_bringer", "Doom"),
    ("obsidian_destroyer", "Outworld Destroyer"),
    ("treant", "Treant Protector"),
    ("wisp", "Io"),
    ("shredder", "Timbersaw"),
    ("magnataur", "Magnus"),
    ("centaur", "Centaur Warrunner"),
    ("abyssal_underlord", "Underlord"),
    ("keeper_of_the_light", "Keeper of the Light"),
    ("crystal_maiden", "Crystal Maiden"),
    ("drow_ranger", "Drow Ranger"),
    ("ancient_apparition", "Ancient Apparition"),
];

fn dota2(v: &Value) -> Partita {
    let fase = match testo(v, "/map/game_state").trim_start_matches("DOTA_GAMERULES_STATE_") {
        _ if vero(v, "/map/paused") => "pausa",
        "GAME_IN_PROGRESS" => "in_corso",
        "PRE_GAME" | "STRATEGY_TIME" | "TEAM_SHOWCASE" => "preparazione",
        "POST_GAME" => "finita",
        _ => "scelta",
    };
    let radiant = testo(v, "/player/team_name") != "dire";
    let punti = coppia(v, "/map/radiant_score", "/map/dire_score").map(|[r, d]| if radiant { [r, d] } else { [d, r] });
    let interno = testo(v, "/hero/name").trim_start_matches("npc_dota_hero_");
    let eroe = EROI.iter().find(|(n, _)| *n == interno).map_or_else(|| leggibile(interno), |(_, nome)| (*nome).to_string());
    let voci = [
        voce("ultimi_colpi", num(v, "/player/last_hits")),
        voce("negati", num(v, "/player/denies")),
        voce("oro_minuto", num(v, "/player/gpm")),
        voce("esperienza_minuto", num(v, "/player/xpm")),
        voce("riscatto", num(v, "/hero/buyback_cost").filter(|x| *x > 0)),
        voce("riscatto_fra", num(v, "/hero/buyback_cooldown").filter(|x| *x > 0)),
    ];
    let mut ricariche = Vec::new();
    for i in 0..10 {
        let a = |campo: &str| format!("/abilities/ability{i}/{campo}");
        let nome = testo(v, &a("name"));
        let imparata = num(v, &a("level")).unwrap_or(0) > 0;
        if imparata && !vero(v, &a("passive")) && vero(v, &a("ability_active")) && !nome.starts_with("special_bonus") {
            let corto = nome.strip_prefix(interno).unwrap_or(nome);
            ricariche.push(ricarica(v, &format!("/abilities/ability{i}"), leggibile(corto), false));
        }
    }
    let caselle = (0..6).map(|i| format!("slot{i}")).chain(["teleport0".to_string(), "neutral0".to_string()]);
    for casella in caselle {
        let dove = format!("/items/{casella}");
        let nome = testo(v, &format!("{dove}/name"));
        // quelli che non si usano non hanno niente da dire
        if !nome.starts_with("item_") || vero(v, &format!("{dove}/passive")) {
            continue;
        }
        let nome = if nome == "item_tpscroll" { "TP".into() } else { leggibile(nome.trim_start_matches("item_")) };
        ricariche.push(ricarica(v, &dove, nome, true));
    }
    // a partita finita la mappa dice chi ha vinto
    let esito = match (fase, testo(v, "/map/win_team"), testo(v, "/player/team_name")) {
        ("finita", vince @ ("radiant" | "dire"), mia @ ("radiant" | "dire")) => {
            if vince == mia { "vinta" } else { "persa" }
        }
        _ => "",
    };
    Partita {
        id_partita: Some(testo(v, "/map/matchid")).filter(|x| *x != "0" && (1..=20).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit())).map(str::to_string),
        esito: esito.into(),
        gioco: "dota2".into(),
        fase: fase.into(),
        orologio: num(v, "/map/clock_time"),
        punti,
        personaggio: Some(eroe).filter(|x| !x.is_empty()),
        eroe: Some(interno).filter(|x| super::negozio::nome_interno(x)).map(str::to_string),
        livello: num(v, "/hero/level"),
        negozio: true,
        posseduti: posseduti(v),
        vita: coppia(v, "/hero/health", "/hero/max_health"),
        mana: coppia(v, "/hero/mana", "/hero/max_mana"),
        ritorno: num(v, "/hero/respawn_seconds").filter(|x| *x > 0),
        kda: kda(v, "/player"),
        soldi: num(v, "/player/gold"),
        voci: voci.into_iter().flatten().collect(),
        ricariche,
        ..Partita::default()
    }
}

/// Gli oggetti che si hanno: tutte le caselle, anche quelli passivi.
fn posseduti(v: &Value) -> Vec<String> {
    let caselle = (0..9).map(|i| format!("slot{i}")).chain((0..6).map(|i| format!("stash{i}"))).chain(["teleport0".to_string(), "neutral0".to_string()]);
    caselle
        .filter_map(|c| {
            let nome = testo(v, &format!("/items/{c}/name"));
            (nome.starts_with("item_") && super::negozio::nome_interno(nome)).then(|| nome.to_string())
        })
        .collect()
}

fn kda(v: &Value, dove: &str) -> Option<[i64; 3]> {
    Some([num(v, &format!("{dove}/kills"))?, num(v, &format!("{dove}/deaths"))?, num(v, &format!("{dove}/assists"))?])
}

fn ricarica(v: &Value, dove: &str, nome: String, oggetto: bool) -> Ricarica {
    Ricarica {
        nome,
        fra: num(v, &format!("{dove}/cooldown")).unwrap_or(0).max(0),
        cariche: num(v, &format!("{dove}/charges")).filter(|x| *x > 0),
        oggetto,
    }
}

fn cs2(v: &Value) -> Partita {
    let fase = match (testo(v, "/map/phase"), testo(v, "/round/phase")) {
        ("warmup", _) => "riscaldamento",
        ("gameover", _) => "finita",
        ("intermission", _) => "pausa",
        (_, "freezetime") => "preparazione",
        _ => "in_corso",
    };
    // da morti il gioco manda i dati di chi si sta guardando
    let mio = testo(v, "/player/steamid") == testo(v, "/provider/steamid");
    let mut p = Partita {
        gioco: "cs2".into(),
        fase: fase.into(),
        mappa: Some(leggibile(testo(v, "/map/name").trim_start_matches("de_").trim_start_matches("cs_"))).filter(|x| !x.is_empty()),
        osservi: !mio,
        ..Partita::default()
    };
    let bomba = match testo(v, "/round/bomb") {
        "planted" => Some("piantata"),
        "defused" => Some("disinnescata"),
        "exploded" => Some("esplosa"),
        _ => None,
    };
    let round = num(v, "/map/round").map(|x| x + 1);
    p.voci = [voce("round", round), voce("bomba", bomba)].into_iter().flatten().collect();
    // la squadra di chi si guarda e' la propria: gli avversari non si possono guardare
    let ct = testo(v, "/player/team") != "T";
    p.punti = coppia(v, "/map/team_ct/score", "/map/team_t/score").map(|[c, t]| if ct { [c, t] } else { [t, c] });
    if !mio {
        return p;
    }
    p.personaggio = match testo(v, "/player/team") {
        "CT" => Some("CT".into()),
        "T" => Some("T".into()),
        _ => None,
    };
    p.vita = num(v, "/player/state/health").map(|x| [x, 100]);
    p.mana = num(v, "/player/state/armor").map(|x| [x, 100]);
    p.soldi = num(v, "/player/state/money");
    p.kda = kda(v, "/player/match_stats");
    let arma = v.pointer("/player/weapons").and_then(Value::as_object).and_then(|a| a.values().find(|x| testo(x, "/state") != "holstered"));
    let colpi = arma.and_then(|a| Some(format!("{} / {}", num(a, "/ammo_clip")?, num(a, "/ammo_reserve")?)));
    let altre = [
        voce("arma", arma.map(|a| leggibile(testo(a, "/name").trim_start_matches("weapon_")))),
        voce("colpi", colpi),
        voce("uccisioni_round", num(v, "/player/state/round_kills")),
        voce("mvp", num(v, "/player/match_stats/mvps")),
        voce("punteggio", num(v, "/player/match_stats/score")),
    ];
    p.voci.extend(altre.into_iter().flatten());
    p
}

#[cfg(test)]
#[path = "prove_partita.rs"]
mod prove;
