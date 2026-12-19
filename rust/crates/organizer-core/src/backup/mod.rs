// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Backup con versioni: una o piu' cartelle d'origine copiate in una destinazione, ogni volta in
//! una cartella datata nuova.
//!
//! - I processi (nome, origini, destinazione, quante versioni tenere) si salvano nelle
//!   impostazioni, ognuno con un id stabile; togliere un processo non tocca i backup fatti.
//! - Una versione e' la cartella `<destinazione>/<cartella del processo>/AAAA-MM-GG_HHMMSS`. Si
//!   scrive prima come `….in_corso` e prende il nome vero solo a copia finita, col suo elenco
//!   (`organizer-backup.json`) scritto per ultimo: una versione a meta' non conta mai.
//! - Dentro, una sottocartella per origine. Un file uguale (dimensione e data, tolleranza 2 s) a
//!   quello della versione precedente diventa un hard link: non occupa altro spazio. Dove il disco
//!   non li sa fare (FAT, exFAT, certe unita' di rete) si copia tutto, e lo si dice prima.
//! - Le copie passano da un file provvisorio accanto e poi la rinomina, con la data dell'origine;
//!   mai sopra un file che c'e'. File solo cloud, collegamenti, giunzioni e illeggibili si saltano
//!   e si contano col motivo.
//! - Dopo la copia una verifica a campione (o completa) rilegge i file e li confronta con
//!   l'impronta blake2b presa dall'origine.
//! - Rotazione: si tengono le piu' recenti di ogni giorno, settimana e mese secondo le soglie;
//!   le altre si spostano (rinomina sullo stesso disco, mai sopra niente) in `_da_svuotare`
//!   dentro la cartella del processo, mai la piu' recente. Non nel Cestino di sistema: troppo
//!   piccolo, Windows butterebbe via in silenzio gli elementi piu' vecchi o chiederebbe
//!   «eliminare definitivamente?» senza nessuno davanti. `_da_svuotare` si svuota solo a mano,
//!   dopo una domanda (e mai dal telefono). Le `.in_corso` rimaste da un'interruzione ci vanno al
//!   giro dopo dello stesso processo.
//! - Si pota solo dopo un giro riuscito del tutto: niente file saltati, rovinati o solo cloud, e
//!   una versione grande almeno la meta' (file e byte) dell'ultima completa. Una versione vuota o
//!   dimezzata (disco dell'origine staccato, cartella svuotata) non porta via le buone.
//! - Le versioni finite sono in sola lettura; ogni versione dice di che processo e' (il suo
//!   elenco) e la cartella del processo ha un file col suo id: un altro processo non la usa.
//! - Ripristino: sempre in una cartella nuova (vuota), mai sopra l'originale.
//! - Un file di blocco nella cartella del processo impedisce due giri insieme.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{Datelike, NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ambiente::cartella_dati;
use crate::analisi::misura;
use crate::base::{Avanzamento, Errore, Esito, Ferma};
use crate::duplicati::{Lettura, impronta, separate};
use crate::lingua::{t, tf};
use crate::pianifica::{self, Azione, Job};
use crate::sincronizza::{
    Problema, TOLLERANZA, cartella_vera, chiave_cartella, relativo, secondi, sovrapposte, unisci,
};
use crate::spazio::disco::{dentro_sistema, intoccabile};
use crate::{archivi, browser, confronto, impostazioni, nuvola, sicuro};

#[cfg(test)]
mod prove;

/// La chiave dei processi in `settings.json`.
const CHIAVE: &str = "backup";
/// L'elenco dei file di una versione, scritto per ultimo.
pub const MANIFEST: &str = "organizer-backup.json";
/// Il file di blocco nella cartella del processo.
const BLOCCO: &str = "organizer-backup.lock";
/// La coda del nome di una versione che si sta ancora scrivendo.
pub const IN_CORSO: &str = ".in_corso";
/// Il nome di una versione: la data e l'ora in cui e' partita.
const FORMATO: &str = "%Y-%m-%d_%H%M%S";
/// L'esito dell'ultimo giro di ogni processo, accanto alle impostazioni.
const STATO: &str = "backup_state.json";
/// La verifica a campione: almeno il 5% dei file, e almeno 20 se ci sono.
const CAMPIONE_MIN: usize = 20;
/// Il file di riconoscimento nella cartella del processo: contiene l'id del processo.
const RICONOSCIMENTO: &str = "organizer-backup.id";
/// Il segno, dentro una versione, che la verifica ha trovato problemi (non e' «completa»).
const PROBLEMI: &str = "organizer-backup.problemi";
/// La cartella, dentro quella del processo, delle versioni potate e interrotte.
pub const DA_SVUOTARE: &str = "_da_svuotare";
/// Il massimo di versioni da tenere (giorni + settimane + mesi): un file invariato ha un nome per
/// versione, e i dischi non ne reggono piu' di 1024.
pub const VERSIONI_MAX: u32 = 500;
/// Elenchi e stati piu' grandi di cosi' non si leggono (un file rovinato non riempie la memoria).
const TETTO_LETTURA: u64 = 256 * 1024 * 1024;

/// Legge un file di testo, rifiutandolo oltre [`TETTO_LETTURA`].
fn leggi_con_tetto(p: &Path) -> io::Result<String> {
    let n = fs::metadata(p)?.len();
    if n > TETTO_LETTURA {
        return Err(io::Error::other(tf(
            "file troppo grande da leggere ({0}): {1}",
            &[&misura(n as f64), &p.display()],
        )));
    }
    fs::read_to_string(p)
}

/// Quante versioni tenere: la piu' recente di ogni giorno, settimana (ISO) e mese.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conserva {
    pub giornaliere: u32,
    pub settimanali: u32,
    pub mensili: u32,
}

impl Default for Conserva {
    fn default() -> Self {
        Conserva { giornaliere: 7, settimanali: 4, mensili: 6 }
    }
}

/// Un processo di backup salvato.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Processo {
    /// stabile: non cambia quando si modifica il processo
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub nome: String,
    #[serde(default)]
    pub origini: Vec<PathBuf>,
    pub destinazione: PathBuf,
    #[serde(default)]
    pub conserva: Conserva,
    /// la cartella delle versioni dentro la destinazione: scelta la prima volta, poi resta (un
    /// nome cambiato non separa le versioni nuove dalle vecchie)
    #[serde(default)]
    pub cartella: String,
}

/// Un nome di cartella sicuro su ogni sistema, dal nome del processo.
fn nome_cartella(nome: &str, id: &str) -> String {
    let n: String = nome.chars().map(|c| if sicuro::carattere_vietato(c) { '_' } else { c }).collect();
    let n = n.trim_matches([' ', '.']).to_string();
    if sicuro::problema_nome(&n).is_some() { format!("backup_{id}") } else { n }
}

impl Processo {
    /// Un processo nuovo con un id tutto suo e le soglie di fabbrica.
    pub fn nuovo(nome: &str, origini: &[PathBuf], destinazione: &Path) -> Processo {
        Processo {
            id: sicuro::esadecimale(8),
            nome: nome.to_string(),
            origini: origini.to_vec(),
            destinazione: destinazione.to_path_buf(),
            conserva: Conserva::default(),
            cartella: String::new(),
        }
    }

    /// La cartella che contiene le versioni.
    pub fn radice(&self) -> PathBuf {
        let c = if self.cartella.is_empty() { nome_cartella(&self.nome, &self.id) } else { self.cartella.clone() };
        self.destinazione.join(c)
    }

    /// Controlla il processo prima di salvarlo e prima di ogni giro: cartelle che esistono, la
    /// destinazione fuori da ogni origine e nessuna origine dentro la destinazione (ne' una
    /// origine dentro un'altra); le origini non sono cartelle del sistema ne' dei browser (ne'
    /// le contengono); nella destinazione si scrive, quindi niente sistema ne' profili.
    pub fn controlla(&self) -> Esito<()> {
        impostazioni::nome_valido(&self.nome)?;
        if !self.cartella.is_empty()
            && (sicuro::problema_nome(&self.cartella).is_some() || self.cartella.starts_with('.'))
        {
            return Err(Errore::valore(tf("Nome di cartella non valido: {0}", &[&self.cartella])));
        }
        if self.origini.is_empty() {
            return Err(Errore::valore(t("Scegli almeno una cartella da salvare.")));
        }
        let d = &self.destinazione;
        if !d.is_absolute() || !cartella_vera(d) {
            return Err(Errore::valore(tf("La destinazione non è una cartella che esiste: {0}", &[&d.display()])));
        }
        for (i, o) in self.origini.iter().enumerate() {
            if !o.is_absolute() || !cartella_vera(o) {
                return Err(Errore::valore(tf("L'origine non è una cartella che esiste: {0}", &[&o.display()])));
            }
            separate(o, d)?;
            for altra in &self.origini[i + 1..] {
                separate(o, altra)?;
            }
            if intoccabile(o) || dentro_sistema(o) || browser::tocca_profili(o) {
                return Err(Errore::valore(tf(
                    "L'origine non può essere una cartella del sistema o dei browser: {0}",
                    &[&o.display()],
                )));
            }
        }
        if browser::destinazione_vietata(d) || browser::tocca_profili(d) {
            return Err(Errore::valore(tf(
                "La destinazione non può stare fra le cartelle del sistema o dei browser: {0}",
                &[&d.display()],
            )));
        }
        let c = &self.conserva;
        if c.giornaliere.saturating_add(c.settimanali).saturating_add(c.mensili) > VERSIONI_MAX {
            return Err(Errore::valore(tf("Versioni da tenere: in tutto al massimo {0}.", &[&VERSIONI_MAX])));
        }
        // uno Specchio toglierebbe le versioni come «file in piu'»
        let radice = self.radice();
        for k in crate::sincronizza::carica().iter().filter(|k| k.modo == crate::sincronizza::Modo::Specchio) {
            if sovrapposte(&radice, &k.destinazione) {
                return Err(Errore::valore(tf(
                    "La cartella dei backup si sovrappone alla destinazione della coppia Specchio «{0}»: scegli un'altra destinazione.",
                    &[&k.nome],
                )));
            }
        }
        Ok(())
    }
}

// --- l'elenco salvato ----------------------------------------------------------------------------

/// I processi salvati. Una voce rovinata non si porta via le altre; una cartella che oggi non c'e'
/// (disco staccato) resta in elenco.
pub fn carica() -> Vec<Processo> {
    let v = impostazioni::leggi().get(CHIAVE).cloned().unwrap_or(Value::Null);
    let mut visti = BTreeSet::new();
    v.as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|x| serde_json::from_value::<Processo>(x).ok())
        .filter(|p| !p.id.is_empty() && visti.insert(p.id.clone()))
        .collect()
}

fn salva(tutti: &[Processo]) -> Esito<()> {
    impostazioni::metti(CHIAVE, json!(tutti))
}

/// Il processo con questo id.
pub fn trova(id: &str) -> Option<Processo> {
    carica().into_iter().find(|p| p.id == id)
}

/// Salva un processo nuovo o modificato (stesso id = lo stesso processo). Senza id ne riceve uno;
/// la cartella delle versioni si sceglie la prima volta (libera fra i processi della stessa
/// destinazione) e poi resta, a meno che cambi la destinazione.
pub fn metti(processo: Processo) -> Esito<Processo> {
    let mut p = processo;
    p.nome = impostazioni::nome_valido(&p.nome)?;
    if p.id.is_empty() {
        p.id = sicuro::esadecimale(8);
    }
    let mut tutti = carica();
    let stessa = |a: &Path, b: &Path| chiave_cartella(a) == chiave_cartella(b);
    if let Some(vecchio) = tutti.iter().find(|x| x.id == p.id)
        && stessa(&vecchio.destinazione, &p.destinazione)
        && p.cartella.is_empty()
    {
        p.cartella = vecchio.cartella.clone();
    }
    if p.cartella.is_empty() {
        let base = nome_cartella(&p.nome, &p.id);
        // occupata da un altro processo salvato, o sul disco da un altro backup (anche tolto
        // dall'elenco): le versioni dei due si mescolerebbero
        let occupata = |c: &str| {
            tutti.iter().any(|x| x.id != p.id && stessa(&x.radice(), &p.destinazione.join(c)))
                || proprietario(&p.destinazione.join(c)).is_some_and(|id| id != p.id)
        };
        let mut c = base.clone();
        let mut n = 2;
        while occupata(&c) {
            c = format!("{base} ({n})");
            n += 1;
        }
        p.cartella = c;
    }
    if proprietario(&p.radice()).is_some_and(|id| id != p.id) {
        return Err(altro_backup(&p.radice()));
    }
    p.controlla()?;
    match tutti.iter_mut().find(|x| x.id == p.id) {
        Some(x) => *x = p.clone(),
        None => tutti.push(p.clone()),
    }
    salva(&tutti)?;
    Ok(p)
}

/// Toglie il processo dall'elenco (e la sua pianificazione). I backup gia' fatti non si toccano.
pub fn togli(id: &str) -> Esito<bool> {
    let mut tutti = carica();
    let prima = tutti.len();
    tutti.retain(|p| p.id != id);
    if tutti.len() == prima {
        return Ok(false);
    }
    if let Some(j) = pianificazione(id) {
        pianifica::togli(&j.id)?;
    }
    salva(&tutti)?;
    Ok(true)
}

// --- l'orologio, i nomi e le versioni ------------------------------------------------------------

/// Adesso, nell'ora del computer (finto nei collaudi).
fn adesso() -> NaiveDateTime {
    crate::innesto!("backup.adesso", NaiveDateTime).unwrap_or_else(|| chrono::Local::now().naive_local())
}

/// La data di una versione dal suo nome (None = non e' una versione).
pub fn data_di(nome: &str) -> Option<NaiveDateTime> {
    if nome.len() != 17 {
        return None;
    }
    NaiveDateTime::parse_from_str(nome, FORMATO).ok()
}

/// Un percorso relativo che resta dentro la sua cartella: niente «..», niente radici o lettere di
/// disco (un elenco scritto a mano non porta fuori).
fn rel_sicuro(rel: &str) -> bool {
    !rel.is_empty()
        && rel.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !(cfg!(windows) && p.contains(['\\', ':'])))
}

/// Una versione completa.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Versione {
    pub nome: String,
    #[serde(skip)]
    pub quando: NaiveDateTime,
    pub percorso: PathBuf,
}

/// L'id del processo scritto nel file di riconoscimento della cartella (None = non c'e').
fn proprietario(radice: &Path) -> Option<String> {
    use std::io::Read;
    let mut testo = String::new();
    fs::File::open(radice.join(RICONOSCIMENTO)).ok()?.take(256).read_to_string(&mut testo).ok()?;
    Some(testo.trim().to_string())
}

fn altro_backup(radice: &Path) -> Errore {
    Errore::valore(tf(
        "La cartella «{0}» è di un altro backup: scegli un altro nome o un'altra destinazione.",
        &[&radice.display()],
    ))
}

/// La cartella del processo e' sua: il file di riconoscimento ha il suo id. Se manca (cartella
/// nuova o di prima di questo file) lo si scrive, ma solo se le versioni che ci sono gia' sono
/// tutte di questo processo.
fn riconosci(radice: &Path, p: &Processo) -> Esito<()> {
    match proprietario(radice) {
        Some(id) if id == p.id => return Ok(()),
        Some(_) => return Err(altro_backup(radice)),
        None => {}
    }
    let estranee = fs::read_dir(radice).map(|d| {
        d.flatten().any(|e| {
            let nome = e.file_name().to_string_lossy().to_string();
            data_di(&nome).is_some()
                && e.path().join(MANIFEST).is_file()
                && processo_di(&e.path()).as_deref() != Some(&p.id)
        })
    });
    if estranee.unwrap_or(false) {
        return Err(altro_backup(radice));
    }
    match fs::OpenOptions::new().write(true).create_new(true).open(radice.join(RICONOSCIMENTO)) {
        Ok(mut h) => {
            h.write_all(p.id.as_bytes())?;
            Ok(())
        }
        // scritto nello stesso istante da un altro giro: conta cosa c'e' scritto
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => match proprietario(radice) {
            Some(id) if id == p.id => Ok(()),
            _ => Err(altro_backup(radice)),
        },
        Err(e) => Err(e.into()),
    }
}

/// Di che processo e' la versione in questa cartella (dal suo elenco). Si legge solo l'inizio:
/// l'id e' il primo campo che scriviamo; un elenco scritto in un altro ordine si legge tutto.
fn processo_di(cartella: &Path) -> Option<String> {
    use std::io::Read;
    let mut testa = Vec::new();
    fs::File::open(cartella.join(MANIFEST)).ok()?.take(64 * 1024).read_to_end(&mut testa).ok()?;
    let s = String::from_utf8_lossy(&testa);
    if let Some(i) = s.find("\"processo\"")
        && let Some(resto) = s.get(i + "\"processo\"".len()..)
        && let Some(resto) = resto.trim_start().strip_prefix(':')
        && let Some(Ok(id)) = serde_json::Deserializer::from_str(resto.trim_start()).into_iter::<String>().next()
    {
        return Some(id);
    }
    leggi_manifest(cartella).ok().map(|m| m.processo)
}

/// Le versioni complete di questo processo (col loro elenco, che dice che sono sue), dalla piu'
/// vecchia alla piu' nuova. Comprese quelle con una data nel futuro (vedi [`passate`]).
pub fn versioni(p: &Processo) -> Vec<Versione> {
    let radice = p.radice();
    let Ok(voci) = fs::read_dir(&radice) else { return Vec::new() };
    let mut v: Vec<Versione> = voci
        .flatten()
        .filter_map(|e| {
            let nome = e.file_name().to_string_lossy().to_string();
            let quando = data_di(&nome)?;
            let percorso = e.path();
            (cartella_vera(&percorso)
                && percorso.join(MANIFEST).is_file()
                && processo_di(&percorso).as_deref() == Some(&p.id))
            .then_some(Versione { nome, quando, percorso })
        })
        .collect();
    v.sort_by_key(|x| x.quando);
    v
}

/// Le versioni divise fra quelle vere e quelle con una data oltre domani (l'orologio del PC era
/// avanti, o un nome scritto a mano): queste non fanno da «precedente», non contano per il
/// semaforo e non si potano.
pub fn passate(v: Vec<Versione>) -> (Vec<Versione>, Vec<Versione>) {
    let limite = adesso() + TimeDelta::days(1);
    v.into_iter().partition(|x| x.quando <= limite)
}

/// Le versioni rimaste a meta' di questo processo (la cartella deve essere sua).
fn interrotte_di(p: &Processo) -> Vec<PathBuf> {
    let radice = p.radice();
    if proprietario(&radice).as_deref() != Some(&p.id) {
        return Vec::new();
    }
    interrotte(&radice)
}

/// Le versioni rimaste a meta' (`….in_corso`).
fn interrotte(radice: &Path) -> Vec<PathBuf> {
    let Ok(voci) = fs::read_dir(radice) else { return Vec::new() };
    let mut v: Vec<PathBuf> = voci
        .flatten()
        .filter(|e| {
            let nome = e.file_name().to_string_lossy().to_string();
            nome.strip_suffix(IN_CORSO).is_some_and(|n| data_di(n).is_some())
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Un nome libero per la versione che parte adesso (se c'e' gia', un secondo dopo).
fn nome_nuovo(radice: &Path, quando: NaiveDateTime) -> String {
    let mut q = quando;
    loop {
        let n = q.format(FORMATO).to_string();
        if !sicuro::occupato(&radice.join(&n)) && !sicuro::occupato(&radice.join(format!("{n}{IN_CORSO}"))) {
            return n;
        }
        q += TimeDelta::seconds(1);
    }
}

// --- l'elenco dei file di una versione -----------------------------------------------------------

/// Un'origine e la sua sottocartella nella versione.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrigineSalvata {
    pub sotto: String,
    pub percorso: PathBuf,
}

/// Un file della versione.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoceFile {
    /// percorso relativo alla versione, con «/» (comincia con la sottocartella dell'origine)
    pub rel: String,
    pub byte: u64,
    #[serde(default)]
    pub data: Option<f64>,
    /// impronta blake2b del contenuto (presa dall'origine quando e' stato copiato)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// copiato in questa versione (false = hard link alla precedente)
    #[serde(default)]
    pub copiato: bool,
}

/// L'elenco di una versione (`organizer-backup.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub processo: String,
    #[serde(default)]
    pub nome: String,
    #[serde(default)]
    pub creata: String,
    #[serde(default)]
    pub hard_link: bool,
    #[serde(default)]
    pub origini: Vec<OrigineSalvata>,
    #[serde(default)]
    pub cartelle: Vec<String>,
    #[serde(default)]
    pub file: Vec<VoceFile>,
    /// la versione non e' completa (file saltati, solo cloud, vuota o dimezzata): non fa da
    /// misura per le versioni dopo. Le versioni di prima di questo campo contano come complete.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incompleta: bool,
}

impl Manifest {
    pub fn byte(&self) -> u64 {
        self.file.iter().map(|f| f.byte).fold(0u64, u64::saturating_add)
    }
}

/// L'elenco della versione in questa cartella.
pub fn leggi_manifest(cartella: &Path) -> Esito<Manifest> {
    let testo = leggi_con_tetto(&cartella.join(MANIFEST))?;
    serde_json::from_str(&testo).map_err(|e| Errore::valore(tf("Elenco della versione rovinato: {0}", &[&e])))
}

// --- l'anteprima ---------------------------------------------------------------------------------

/// Un file da salvare nella versione nuova.
#[derive(Debug, Clone, PartialEq)]
struct DaFare {
    rel: String,
    origine: PathBuf,
    /// il gemello nella versione precedente (stessa dimensione e data): hard link
    gemello: Option<PathBuf>,
    hash_gemello: Option<String>,
}

/// Cosa farebbe il giro adesso.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Anteprima {
    pub processo: Processo,
    /// la versione da cui si collegano i file invariati
    pub precedente: Option<String>,
    /// il disco della destinazione sa fare gli hard link (provato con un file sonda)
    pub hard_link: bool,
    pub file: usize,
    pub da_copiare: usize,
    pub da_collegare: usize,
    pub byte_totali: u64,
    pub byte_da_copiare: u64,
    /// spazio libero nella destinazione (None = non si sa)
    pub libero: Option<u64>,
    pub origini: Vec<OrigineSalvata>,
    pub cartelle: Vec<String>,
    pub saltati: Vec<String>,
    pub solo_cloud: Vec<String>,
    pub illeggibili: Vec<Problema>,
    /// versioni rimaste a meta' da un giro interrotto: vanno in `_da_svuotare`
    pub interrotte: Vec<String>,
    /// le versioni che la rotazione sposterebbe in `_da_svuotare` se il giro riesce del tutto
    pub da_potare: Vec<String>,
    /// versioni con una data oltre domani: ignorate
    pub future: Vec<String>,
    #[serde(skip)]
    lavori: Vec<DaFare>,
}

/// Le versioni che la rotazione toglierebbe, aggiungendo una versione nuova fatta `quando`
/// (la nuova non si toglie mai). Le versioni nel futuro non contano.
fn potature(passate: &[Versione], quando: NaiveDateTime, nuova: &str, c: &Conserva) -> Vec<Versione> {
    let mut tutte: Vec<(NaiveDateTime, Option<&Versione>)> = passate.iter().map(|v| (v.quando, Some(v))).collect();
    if !passate.iter().any(|v| v.nome == nuova) {
        tutte.push((quando, None));
    }
    tutte.sort_by_key(|x| x.0);
    let date: Vec<NaiveDateTime> = tutte.iter().map(|x| x.0).collect();
    da_potare(&date, c)
        .into_iter()
        .filter_map(|i| tutte.get(i).and_then(|x| x.1))
        .filter(|v| v.nome != nuova)
        .cloned()
        .collect()
}

fn fermato(ferma: Option<&Ferma>) -> bool {
    ferma.is_some_and(Ferma::richiesto)
}

/// Le sottocartelle delle origini nella versione: il nome dell'ultima parte del percorso, con
/// un numero se due si chiamano uguali.
fn sottocartelle(origini: &[PathBuf]) -> Vec<OrigineSalvata> {
    let mut usati: HashSet<String> =
        [MANIFEST, BLOCCO, PROBLEMI, RICONOSCIMENTO].iter().map(|x| x.to_lowercase()).collect();
    origini
        .iter()
        .map(|o| {
            let grezzo = o.file_name().map_or_else(|| o.display().to_string(), |n| n.to_string_lossy().to_string());
            let base = nome_cartella(&grezzo, "origine");
            let mut n = base.clone();
            let mut k = 2;
            while !usati.insert(n.to_lowercase()) {
                n = format!("{base} ({k})");
                k += 1;
            }
            OrigineSalvata { sotto: n, percorso: o.clone() }
        })
        .collect()
}

/// Un hard link (finto nei collaudi: un disco che non li sa fare).
fn collega(da: &Path, a: &Path) -> io::Result<()> {
    if crate::innesto!("backup.senza_hard_link", bool) == Some(true) {
        return Err(io::Error::new(io::ErrorKind::Unsupported, t("il disco non sa fare gli hard link")));
    }
    // collaudi: un file che ha gia' troppi nomi (un errore che riguarda solo lui)
    if let Some(nomi) = crate::innesto!("backup.link_rifiutato", Vec<String>)
        && nomi.contains(&crate::base::nome(da))
    {
        return Err(io::Error::other("troppi collegamenti"));
    }
    fs::hard_link(da, a)
}

/// Un errore che dice che il disco (o i permessi) non fanno gli hard link: si smette per tutto il
/// giro. Gli altri (il nome c'e' gia', troppi collegamenti a quel file) riguardano un file solo.
fn disco_senza_link(e: &io::Error) -> bool {
    if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied) || sicuro::tra_dischi(e) {
        return true;
    }
    match e.raw_os_error() {
        // ERROR_INVALID_FUNCTION, ERROR_NOT_SAME_DEVICE, ERROR_NOT_SUPPORTED
        Some(1 | 17 | 50) if cfg!(windows) => true,
        // EPERM, EXDEV, EOPNOTSUPP
        Some(1 | 18 | 95) if cfg!(unix) => true,
        _ => false,
    }
}

/// Il disco di questa cartella sa fare gli hard link? Si prova con un file sonda, poi tolto.
pub fn prova_hard_link(cartella: &Path) -> bool {
    let sonda = cartella.join(format!(".orgtmp_{}", sicuro::esadecimale(10)));
    let copia = cartella.join(format!(".orgtmp_{}", sicuro::esadecimale(10)));
    if fs::OpenOptions::new().write(true).create_new(true).open(&sonda).is_err() {
        return false;
    }
    let esito = collega(&sonda, &copia).is_ok();
    for f in [&copia, &sonda] {
        if f.exists() {
            let _ = sicuro::togli_nostro(f);
        }
    }
    esito
}

/// Cosa farebbe il giro adesso: legge le origini (senza seguire collegamenti, senza scaricare i
/// file solo cloud) e la versione precedente. Non scrive niente se non il file sonda degli hard
/// link, subito tolto. Fermato = `Errore::Annullato`.
pub fn anteprima(p: &Processo, ferma: Option<&Ferma>) -> Esito<Anteprima> {
    p.controlla()?;
    let (vere, future) = passate(versioni(p));
    let quando = adesso();
    let da_potare: Vec<String> =
        potature(&vere, quando, &nome_nuovo(&p.radice(), quando), &p.conserva).into_iter().map(|v| v.nome).collect();
    let precedente = vere.last().cloned();
    let manifest_prec = precedente.as_ref().and_then(|v| leggi_manifest(&v.percorso).ok());
    let prec: BTreeMap<String, &VoceFile> =
        manifest_prec.iter().flat_map(|m| m.file.iter().map(|f| (f.rel.clone(), f))).collect();
    let hard_link = prova_hard_link(&p.destinazione);
    let origini = sottocartelle(&p.origini);
    let mut a = Anteprima {
        processo: p.clone(),
        precedente: precedente.as_ref().map(|v| v.nome.clone()),
        hard_link,
        file: 0,
        da_copiare: 0,
        da_collegare: 0,
        byte_totali: 0,
        byte_da_copiare: 0,
        libero: archivi::spazio_libero(&p.destinazione).ok(),
        origini: origini.clone(),
        cartelle: Vec::new(),
        saltati: Vec::new(),
        solo_cloud: Vec::new(),
        illeggibili: Vec::new(),
        interrotte: interrotte_di(p).iter().map(|x| crate::base::nome(x)).collect(),
        da_potare,
        future: future.into_iter().map(|v| v.nome).collect(),
        lavori: Vec::new(),
    };
    for o in &origini {
        a.cartelle.push(o.sotto.clone());
        let mut non_lette = Vec::new();
        for passo in sicuro::cammina(&o.percorso, false, Some(&mut non_lette)) {
            if fermato(ferma) {
                return Err(Errore::Annullato);
            }
            let rel_c = relativo(&passo.cartella, &o.percorso);
            if !rel_c.is_empty() {
                a.cartelle.push(format!("{}/{rel_c}", o.sotto));
            }
            for n in &passo.collegamenti {
                a.saltati.push(passo.cartella.join(n).display().to_string());
            }
            for f in &passo.file {
                if sicuro::di_sistema(&f.to_string_lossy()) {
                    continue; // .DS_Store, Thumbs.db: li rifa' il sistema
                }
                let percorso = passo.cartella.join(f);
                let md = match fs::symlink_metadata(&percorso) {
                    Ok(m) => m,
                    Err(e) => {
                        a.illeggibili
                            .push(Problema { percorso: percorso.display().to_string(), motivo: e.to_string() });
                        continue;
                    }
                };
                if nuvola::da_saltare(&percorso) {
                    a.solo_cloud.push(percorso.display().to_string());
                    continue;
                }
                let rel = format!("{}/{}", o.sotto, relativo(&percorso, &o.percorso));
                let data = secondi(&md);
                // il gemello: lo stesso percorso nella versione precedente, stessa dimensione e data
                let gemello = precedente.as_ref().map(|v| unisci(&v.percorso, &rel)).filter(|g| {
                    fs::symlink_metadata(g).is_ok_and(|m| {
                        m.is_file()
                            && m.len() == md.len()
                            && matches!((secondi(&m), data), (Some(x), Some(y)) if (x - y).abs() <= TOLLERANZA)
                    })
                });
                let gemello = if hard_link { gemello } else { None };
                let hash_gemello = gemello
                    .as_ref()
                    .and_then(|_| prec.get(&rel))
                    .filter(|v| v.byte == md.len())
                    .and_then(|v| v.hash.clone());
                a.file += 1;
                a.byte_totali = a.byte_totali.saturating_add(md.len());
                if gemello.is_some() {
                    a.da_collegare += 1;
                } else {
                    a.da_copiare += 1;
                    a.byte_da_copiare = a.byte_da_copiare.saturating_add(md.len());
                }
                a.lavori.push(DaFare { rel, origine: percorso, gemello, hash_gemello });
            }
        }
        for c in non_lette {
            a.illeggibili.push(Problema { percorso: c, motivo: t("cartella non leggibile") });
        }
    }
    Ok(a)
}

// --- il giro -------------------------------------------------------------------------------------

/// Come e' finito un giro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fine {
    /// versione completa, nessun problema
    #[default]
    Riuscito,
    /// versione completa, ma qualche file non salvato o rovinato
    ConErrori,
    /// fermato da chi usa il programma: nessuna versione nuova
    Fermato,
    /// nessuna versione nuova (destinazione sparita, disco pieno, origine sparita...)
    Fallito,
}

impl Fine {
    /// Il nome per chi usa il programma (tradotto).
    pub fn testo(self) -> String {
        match self {
            Fine::Riuscito => t("riuscito"),
            Fine::ConErrori => t("con errori"),
            Fine::Fermato => t("fermato"),
            Fine::Fallito => t("fallito"),
        }
    }
}

/// L'esito della verifica.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verifica {
    pub completa: bool,
    pub controllati: usize,
    /// «percorso relativo: motivo» dei file diversi dall'impronta o mancanti
    pub rovinati: Vec<String>,
    /// file senza impronta nell'elenco (non confrontabili)
    pub senza_impronta: usize,
    pub fermata: bool,
}

/// Com'e' andato un giro.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Rapporto {
    pub processo: String,
    pub nome: String,
    pub quando: String,
    pub fine: Fine,
    /// la versione creata (None se il giro non l'ha finita)
    pub versione: Option<String>,
    pub file: usize,
    pub copiati: usize,
    pub collegati: usize,
    pub byte_copiati: u64,
    pub byte_totali: u64,
    pub hard_link: bool,
    pub saltati: Vec<String>,
    pub solo_cloud: Vec<String>,
    pub illeggibili: Vec<Problema>,
    /// «percorso: motivo» dei file non salvati
    pub non_riusciti: Vec<String>,
    pub avvisi: Vec<String>,
    /// versioni spostate in `_da_svuotare` dalla rotazione
    pub potate: Vec<String>,
    /// versioni interrotte spostate in `_da_svuotare`
    pub interrotte: Vec<String>,
    pub verifica: Option<Verifica>,
    /// il motivo, se il giro e' fallito
    pub messaggio: String,
}

/// Le scelte di un giro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Opzioni {
    /// rilegge tutti i file invece di un campione
    pub verifica_completa: bool,
}

/// Il blocco: un giro alla volta per processo. Il file contiene il numero del programma e quando
/// e' partito; un blocco di un programma che non c'e' piu' si toglie.
pub(crate) struct Blocco(PathBuf);

/// Quando e' partito il programma con questo numero (None = non c'e').
fn nato(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut s) = System::new() else { return None };
    let pid = Pid::from_u32(pid);
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
    s.process(pid).map(sysinfo::Process::start_time)
}

/// Il blocco letto e' di un giro ancora vivo? Un blocco vuoto o illeggibile appena scritto
/// (meno di 2 minuti) conta come vivo: e' un giro che sta partendo.
fn blocco_vivo(testo: &str, f: &Path) -> bool {
    let mut pezzi = testo.split_whitespace().map(|x| x.parse::<u64>().ok());
    let (pid, quando) = (pezzi.next().flatten(), pezzi.next().flatten());
    let Some(pid) = pid else {
        let eta = fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok());
        return eta.is_none_or(|d| d.as_secs() < 120);
    };
    u32::try_from(pid).ok().and_then(nato).is_some_and(|n| quando.is_none_or(|q| q == 0 || q == n))
}

impl Blocco {
    /// Prende il blocco. Ok(None) = un altro giro e' in corso. Il blocco si scrive prima in un
    /// provvisorio e prende il nome vero con una rinomina che non sostituisce: chi lo legge lo
    /// trova sempre pieno.
    fn prendi(radice: &Path) -> Esito<Option<Blocco>> {
        Self::prendi_nome(radice, BLOCCO)
    }

    /// Come [`prendi`](Self::prendi), con un nome di file scelto (altri moduli: Spotify).
    pub(crate) fn prendi_nome(radice: &Path, nome: &str) -> Esito<Option<Blocco>> {
        let f = radice.join(nome);
        let mio = std::process::id();
        let contenuto = format!("{mio} {}\n", nato(mio).unwrap_or(0));
        for _ in 0..3 {
            let tmp = radice.join(format!(".orgtmp_{}", sicuro::esadecimale(10)));
            {
                let mut h = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
                h.write_all(contenuto.as_bytes())?;
            }
            let preso = sicuro::rinomina_esclusiva(&tmp, &f);
            if sicuro::occupato(&tmp) {
                let _ = sicuro::togli_nostro(&tmp);
            }
            match preso {
                Ok(()) => return Ok(Some(Blocco(f))),
                Err(_) if sicuro::occupato(&f) => {
                    let letto = fs::read_to_string(&f).unwrap_or_default();
                    if blocco_vivo(&letto, &f) {
                        return Ok(None);
                    }
                    // di un giro che non c'e' piu': il file e' nostro, si toglie (se e' ancora
                    // quello letto: un altro giro potrebbe averlo appena preso)
                    if fs::read_to_string(&f).unwrap_or_default() == letto {
                        sicuro::togli_nostro(&f)?;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }
}

impl Drop for Blocco {
    fn drop(&mut self) {
        let _ = sicuro::togli_nostro(&self.0);
    }
}

/// Quali versioni potare: le posizioni (nell'elenco dal piu' vecchio al piu' nuovo) di quelle che
/// non sono la piu' recente del loro giorno, settimana ISO o mese fra i piu' recenti da tenere.
/// La piu' recente in assoluto resta sempre.
pub fn da_potare(date: &[NaiveDateTime], c: &Conserva) -> Vec<usize> {
    let n = date.len();
    if n == 0 {
        return Vec::new();
    }
    let mut tieni: HashSet<usize> = HashSet::from([n - 1]);
    let mut regola = |chiave: &dyn Fn(&NaiveDateTime) -> (i32, u32), quante: u32| {
        let mut viste: Vec<(i32, u32)> = Vec::new();
        for i in (0..n).rev() {
            let k = chiave(&date[i]);
            if viste.contains(&k) {
                continue;
            }
            if viste.len() >= quante as usize {
                break;
            }
            viste.push(k);
            tieni.insert(i);
        }
    };
    regola(&|d| (d.year(), d.ordinal()), c.giornaliere);
    regola(&|d| (d.iso_week().year(), d.iso_week().week()), c.settimanali);
    regola(&|d| (d.year(), d.month()), c.mensili);
    (0..n).filter(|i| !tieni.contains(i)).collect()
}

/// Un'impronta, o None se il file non si legge (Ferma = Err).
fn impronta_di(p: &Path, ferma: Option<&Ferma>) -> Result<Option<String>, ()> {
    match impronta(p, false, ferma, None) {
        Ok(h) => Ok(Some(h)),
        Err(Lettura::Fermato) => Err(()),
        Err(Lettura::Io(_)) => Ok(None),
    }
}

/// Esegue un giro: una versione nuova, la verifica e la rotazione. L'esito si salva (anche se il
/// giro fallisce) e lo legge la sezione e la pianificazione. Un altro giro dello stesso processo in
/// corso = errore, senza toccare niente.
pub fn esegui(p: &Processo, opzioni: Opzioni, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Rapporto> {
    let quando = adesso();
    // un errore prima del giro (destinazione staccata, cartella di un altro backup...) si salva
    // anche lui: la sezione e la pianificazione lo vedono. «Gia' in corso» no: l'altro giro
    // salvera' il suo esito.
    let registra = |e: &Errore| {
        let r = Rapporto {
            processo: p.id.clone(),
            nome: p.nome.clone(),
            quando: quando.format("%Y-%m-%d %H:%M:%S").to_string(),
            fine: if matches!(e, Errore::Annullato) { Fine::Fermato } else { Fine::Fallito },
            messaggio: e.to_string(),
            ..Rapporto::default()
        };
        let _ = salva_ultimo(&p.id, &UltimoGiro::da(&r));
    };
    let preparato = (|| -> Esito<(PathBuf, Option<Blocco>)> {
        p.controlla()?;
        let radice = p.radice();
        if sicuro::occupato(&radice) && !cartella_vera(&radice) {
            return Err(Errore::valore(tf(
                "La cartella dei backup non è una cartella vera: {0}",
                &[&radice.display()],
            )));
        }
        fs::create_dir_all(&radice)?;
        riconosci(&radice, p)?;
        let blocco = Blocco::prendi(&radice)?;
        Ok((radice, blocco))
    })();
    let (radice, _blocco) = match preparato {
        Ok((radice, Some(b))) => (radice, b),
        Ok((_, None)) => return Err(Errore::valore(tf("Il backup «{0}» è già in corso.", &[&p.nome]))),
        Err(e) => {
            registra(&e);
            return Err(e);
        }
    };
    let esito = giro(p, &radice, quando, opzioni, ferma, avanzamento);
    match &esito {
        Ok(r) => {
            let _ = salva_ultimo(&p.id, &UltimoGiro::da(r));
        }
        Err(e) => registra(e),
    }
    esito
}

/// Sposta una versione (potata o interrotta) in `_da_svuotare`: una rinomina sullo stesso disco,
/// istantanea, mai sopra niente (un nome gia' usato prende un numero). Ritorna il nome usato.
fn metti_da_parte(radice: &Path, v: &Path) -> io::Result<String> {
    let dove = radice.join(DA_SVUOTARE);
    if sicuro::occupato(&dove) && !cartella_vera(&dove) {
        return Err(io::Error::other(tf("«{0}» non è una cartella vera: non ci sposto niente", &[&DA_SVUOTARE])));
    }
    fs::create_dir_all(&dove)?;
    let a = sicuro::nome_libero(&dove.join(crate::base::nome(v)), None);
    sicuro::rinomina_esclusiva(v, &a)?;
    Ok(crate::base::nome(&a))
}

/// L'ultima versione completa prima di questo giro (la misura per la versione nuova): elenco
/// senza «incompleta» e senza il segno dei problemi della verifica.
fn ultima_completa(vere: &[Versione]) -> Option<(String, Manifest)> {
    vere.iter().rev().filter(|v| !v.percorso.join(PROBLEMI).exists()).find_map(|v| {
        let m = leggi_manifest(&v.percorso).ok()?;
        (!m.incompleta).then(|| (v.nome.clone(), m))
    })
}

/// La versione e' troppo povera per contare come completa? Il motivo, per chi usa il programma.
fn versione_povera(m: &Manifest, riferimento: Option<&(String, Manifest)>) -> Option<String> {
    if m.file.is_empty() {
        return Some(t("La versione non ha nessun file (origine vuota o non leggibile): nessuna potatura."));
    }
    let (nome, r) = riferimento?;
    let (file, byte, file_r, byte_r) = (m.file.len() as u64, m.byte(), r.file.len() as u64, r.byte());
    (file.saturating_mul(2) < file_r || byte.saturating_mul(2) < byte_r).then(|| {
        tf(
            "La versione ha meno della metà dei file o dei byte dell'ultima completa ({0}: {1} file, {2}; ora {3} file, {4}). Origine staccata o svuotata? Nessuna potatura.",
            &[&nome, &file_r, &misura(byte_r as f64), &file, &misura(byte as f64)],
        )
    })
}

/// Mette in sola lettura un file della versione finita (Windows: l'attributo; altrove: via i
/// permessi di scrittura). Gli hard link lo condividono: va bene, anche quelle versioni sono finite.
fn sola_lettura(p: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    if !md.is_file() || md.permissions().readonly() {
        return Ok(());
    }
    let mut perm = md.permissions();
    perm.set_readonly(true);
    fs::set_permissions(p, perm)
}

fn giro(
    p: &Processo,
    radice: &Path,
    quando: NaiveDateTime,
    opzioni: Opzioni,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<Rapporto> {
    let mut r = Rapporto {
        processo: p.id.clone(),
        nome: p.nome.clone(),
        quando: quando.format("%Y-%m-%d %H:%M:%S").to_string(),
        ..Rapporto::default()
    };
    // le versioni rimaste a meta' da un giro interrotto (questo processo e' bloccato: nessun altro
    // giro le sta scrivendo) vanno in `_da_svuotare`
    for v in &interrotte_di(p) {
        match metti_da_parte(radice, v) {
            Ok(_) => r.interrotte.push(crate::base::nome(v)),
            Err(e) => r.avvisi.push(format!("{}: {e}", crate::base::nome(v))),
        }
    }
    let a = anteprima(p, ferma)?;
    for f in &a.future {
        r.avvisi.push(tf("Versione con una data nel futuro, ignorata (orologio del PC?): {0}", &[f]));
    }
    let riferimento = ultima_completa(&passate(versioni(p)).0);
    r.hard_link = a.hard_link;
    r.saltati.clone_from(&a.saltati);
    r.solo_cloud.clone_from(&a.solo_cloud);
    r.illeggibili.clone_from(&a.illeggibili);
    r.byte_totali = a.byte_totali;
    if a.precedente.is_some() && !a.hard_link {
        r.avvisi.push(t("Il disco della destinazione non sa fare gli hard link: ogni versione è una copia piena."));
    }
    if a.byte_da_copiare > 0 {
        let libero = archivi::spazio_libero(&p.destinazione)?;
        if a.byte_da_copiare > libero {
            return Err(Errore::valore(tf(
                "Spazio insufficiente nella destinazione: servono {0}, liberi {1}.",
                &[&misura(a.byte_da_copiare as f64), &misura(libero as f64)],
            )));
        }
    }
    let nome = nome_nuovo(radice, quando);
    let in_corso = radice.join(format!("{nome}{IN_CORSO}"));
    fs::create_dir(&in_corso)?;
    for c in &a.cartelle {
        let d = unisci(&in_corso, c);
        confronto::dentro(&d.join("x"), Some(&in_corso))?;
        fs::create_dir_all(&d)?;
    }
    let mut manifest = Manifest {
        processo: p.id.clone(),
        nome: p.nome.clone(),
        creata: r.quando.clone(),
        hard_link: a.hard_link,
        origini: a.origini.clone(),
        cartelle: a.cartelle.clone(),
        file: Vec::new(),
        incompleta: false,
    };
    let mut collega_ok = a.hard_link;
    let totale = a.lavori.len();
    for (i, f) in a.lavori.iter().enumerate() {
        if fermato(ferma) {
            r.fine = Fine::Fermato;
            return Ok(r); // la .in_corso resta e va in `_da_svuotare` al giro dopo
        }
        let dest = unisci(&in_corso, &f.rel);
        if let Err(e) = confronto::dentro(&dest, Some(&in_corso)) {
            r.non_riusciti.push(format!("{}: {e}", f.rel));
            continue;
        }
        let mut fatto = false;
        if collega_ok && let Some(g) = &f.gemello {
            match collega(g, &dest) {
                Ok(()) => {
                    r.collegati += 1;
                    let md = fs::symlink_metadata(&dest)?;
                    manifest.file.push(VoceFile {
                        rel: f.rel.clone(),
                        byte: md.len(),
                        data: secondi(&md),
                        hash: f.hash_gemello.clone(),
                        copiato: false,
                    });
                    fatto = true;
                }
                Err(e) if disco_senza_link(&e) => {
                    // il disco li rifiuta (rete, permessi): da qui in poi copie piene
                    collega_ok = false;
                    r.hard_link = false;
                    r.avvisi.push(tf("Hard link non riusciti ({0}): da qui in poi copie piene.", &[&e]));
                }
                Err(e) => {
                    // riguarda solo questo file (troppi nomi, nome gia' usato): copia piena di lui
                    r.avvisi.push(tf("{0}: hard link non riuscito ({1}), copia piena.", &[&f.rel, &e]));
                }
            }
        }
        if !fatto && f.gemello.is_some() {
            // doveva essere un hard link: lo spazio per la copia non era nel conto di prima
            let serve = fs::symlink_metadata(&f.origine).map(|m| m.len()).unwrap_or(0);
            if archivi::spazio_libero(&p.destinazione).is_ok_and(|libero| serve > libero) {
                r.non_riusciti.push(format!("{}: {}", f.rel, t("spazio insufficiente nella destinazione")));
                if let Some(av) = avanzamento {
                    av(i + 1, totale);
                }
                continue;
            }
        }
        if !fatto {
            let prima = fs::symlink_metadata(&f.origine).ok();
            match sicuro::sposta_file(&f.origine, &dest, true) {
                Ok(()) => {
                    let md = fs::symlink_metadata(&dest)?;
                    // l'impronta si prende dall'origine, se non e' cambiata durante la copia: la
                    // verifica confronta poi la copia con l'originale
                    let uguale = prima.as_ref().is_some_and(|m| m.len() == md.len() && secondi(m) == secondi(&md))
                        && fs::symlink_metadata(&f.origine)
                            .is_ok_and(|m| m.len() == md.len() && secondi(&m) == secondi(&md));
                    let hash = if uguale {
                        match impronta_di(&f.origine, ferma) {
                            Ok(h) => h,
                            Err(()) => {
                                r.fine = Fine::Fermato;
                                return Ok(r);
                            }
                        }
                    } else {
                        None
                    };
                    r.copiati += 1;
                    r.byte_copiati = r.byte_copiati.saturating_add(md.len());
                    manifest.file.push(VoceFile {
                        rel: f.rel.clone(),
                        byte: md.len(),
                        data: secondi(&md),
                        hash,
                        copiato: true,
                    });
                }
                Err(e) => {
                    if !cartella_vera(&in_corso) {
                        // la destinazione e' sparita (disco staccato): niente versione
                        return Err(Errore::valore(tf(
                            "La destinazione non risponde più: {0}",
                            &[&p.destinazione.display()],
                        )));
                    }
                    r.non_riusciti.push(format!("{}: {e}", f.rel));
                }
            }
        }
        if let Some(av) = avanzamento {
            av(i + 1, totale);
        }
    }
    r.file = manifest.file.len();
    if totale > 0 && manifest.file.is_empty() {
        return Err(Errore::valore(t("Nessun file salvato: la versione non è stata creata.")));
    }
    // e' una versione completa? (niente saltato, e non vuota o dimezzata rispetto all'ultima
    // completa): solo allora conta come misura per le prossime e permette di potare
    let mut motivi: Vec<String> = Vec::new();
    if let Some(m) = versione_povera(&manifest, riferimento.as_ref()) {
        motivi.push(m);
    }
    if !r.solo_cloud.is_empty() {
        motivi.push(tf("{0} file solo cloud non salvati (non scaricati).", &[&r.solo_cloud.len()]));
    }
    manifest.incompleta = !motivi.is_empty() || !r.non_riusciti.is_empty() || !r.illeggibili.is_empty();
    // l'elenco per ultimo, poi il nome vero: da qui la versione conta
    let testo = serde_json::to_string_pretty(&manifest).map_err(io::Error::other)?;
    let mf = in_corso.join(MANIFEST);
    {
        let mut h = fs::OpenOptions::new().write(true).create_new(true).open(&mf)?;
        h.write_all(testo.as_bytes())?;
        h.sync_all()?;
    }
    let finale = radice.join(&nome);
    sicuro::rinomina_esclusiva(&in_corso, &finale)?;
    r.versione = Some(nome.clone());
    // la versione finita non si cambia piu': file in sola lettura
    for f in manifest.file.iter().filter(|f| rel_sicuro(&f.rel)) {
        if let Err(e) = sola_lettura(&unisci(&finale, &f.rel)) {
            r.avvisi.push(tf("{0}: sola lettura non riuscita ({1})", &[&f.rel, &e]));
        }
    }
    let _ = sola_lettura(&finale.join(MANIFEST));
    // la verifica
    let v = verifica_cartella(&finale, &manifest, opzioni.verifica_completa, ferma, None);
    if v.fermata {
        motivi.push(t("Verifica fermata a metà."));
    }
    if !v.rovinati.is_empty() {
        motivi.push(tf("La verifica ha trovato {0} file rovinati.", &[&v.rovinati.len()]));
    }
    let problemi_verifica = v.fermata || !v.rovinati.is_empty();
    r.verifica = Some(v);
    if problemi_verifica {
        // la versione resta, ma non fa da misura per le prossime
        let _ = fs::OpenOptions::new().write(true).create_new(true).open(finale.join(PROBLEMI));
    }
    let riuscito = !manifest.incompleta && !problemi_verifica;
    r.fine = if riuscito { Fine::Riuscito } else { Fine::ConErrori };
    r.avvisi.extend(motivi.iter().cloned());
    r.messaggio = motivi.join(" ");
    // la rotazione: solo dopo un giro riuscito del tutto (una versione vuota o dimezzata non porta
    // via le buone); la nuova resta sempre, le versioni nel futuro non si toccano
    let (vere, _) = passate(versioni(p));
    let via = potature(&vere, quando, &nome, &p.conserva);
    if !via.is_empty() && !riuscito {
        r.avvisi.push(tf(
            "{0} versioni vecchie restano: si spostano in «_da_svuotare» solo dopo un giro riuscito del tutto.",
            &[&via.len()],
        ));
    } else {
        for x in &via {
            match metti_da_parte(radice, &x.percorso) {
                Ok(_) => r.potate.push(x.nome.clone()),
                Err(e) => r.avvisi.push(format!("{}: {e}", x.nome)),
            }
        }
    }
    Ok(r)
}

/// Il campione da verificare: tutti, oppure il 5% (almeno 20) scelti a caso.
fn campione(n: usize, completa: bool) -> Vec<usize> {
    let quanti = if completa { n } else { n.div_ceil(20).max(CAMPIONE_MIN.min(n)) };
    let mut ordine: Vec<(u64, usize)> = (0..n)
        .map(|i| {
            use std::hash::{BuildHasher, Hasher};
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            (h.finish(), i)
        })
        .collect();
    ordine.sort_unstable();
    let mut scelti: Vec<usize> = ordine.into_iter().take(quanti).map(|(_, i)| i).collect();
    scelti.sort_unstable();
    scelti
}

/// Rilegge i file della versione e li confronta con l'impronta dell'elenco.
fn verifica_cartella(
    cartella: &Path,
    m: &Manifest,
    completa: bool,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Verifica {
    let mut v = Verifica { completa, ..Verifica::default() };
    let scelti = campione(m.file.len(), completa);
    let totale = scelti.len();
    for (k, i) in scelti.into_iter().enumerate() {
        let Some(f) = m.file.get(i) else { continue };
        if fermato(ferma) {
            v.fermata = true;
            break;
        }
        if let Some(av) = avanzamento {
            av(k + 1, totale);
        }
        if !rel_sicuro(&f.rel) {
            v.rovinati.push(format!("{}: {}", f.rel, t("percorso non valido")));
            continue;
        }
        let p = unisci(cartella, &f.rel);
        v.controllati += 1;
        match fs::symlink_metadata(&p) {
            Ok(md) if md.is_file() && md.len() == f.byte => {}
            Ok(_) => {
                v.rovinati.push(format!("{}: {}", f.rel, t("dimensione diversa")));
                continue;
            }
            Err(_) => {
                v.rovinati.push(format!("{}: {}", f.rel, t("manca")));
                continue;
            }
        }
        let Some(atteso) = &f.hash else {
            v.senza_impronta += 1;
            continue;
        };
        match impronta(&p, false, ferma, None) {
            Ok(h) if &h == atteso => {}
            Ok(_) => v.rovinati.push(format!("{}: {}", f.rel, t("contenuto diverso dall'originale"))),
            Err(Lettura::Fermato) => {
                v.fermata = true;
                break;
            }
            Err(Lettura::Io(e)) => v.rovinati.push(format!("{}: {e}", f.rel)),
        }
    }
    v
}

/// La versione completa con questo nome.
fn versione(p: &Processo, nome: &str) -> Esito<Versione> {
    if data_di(nome).is_none() {
        return Err(Errore::valore(tf("Versione sconosciuta: {0}", &[&nome])));
    }
    versioni(p)
        .into_iter()
        .find(|v| v.nome == nome)
        .ok_or_else(|| Errore::valore(tf("Versione sconosciuta: {0}", &[&nome])))
}

/// Verifica una versione gia' fatta (campione o completa). Non cambia niente.
pub fn verifica(
    p: &Processo,
    nome: &str,
    completa: bool,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<Verifica> {
    let v = versione(p, nome)?;
    let m = leggi_manifest(&v.percorso)?;
    Ok(verifica_cartella(&v.percorso, &m, completa, ferma, avanzamento))
}

// --- il ripristino -------------------------------------------------------------------------------

/// Cosa farebbe il ripristino.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnteprimaRipristino {
    pub versione: String,
    /// la sottocartella scelta («Foto/2024»); None = tutto
    pub sotto: Option<String>,
    pub dove: PathBuf,
    pub file: usize,
    pub byte: u64,
    pub cartelle: usize,
    #[serde(skip)]
    voci: Vec<(PathBuf, String)>,
    #[serde(skip)]
    vuote: Vec<String>,
}

/// Com'e' andato un ripristino.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RisultatoRipristino {
    pub copiati: usize,
    pub byte: u64,
    pub non_riusciti: Vec<String>,
    pub fermato: bool,
}

/// La cartella di arrivo: nuova o vuota, non del sistema ne' dei browser.
fn controlla_arrivo(dove: &Path) -> Esito<()> {
    let rifiuta =
        || Errore::valore(tf("Scegli una cartella nuova o vuota, fuori dal sistema: {0}", &[&dove.display()]));
    if !dove.is_absolute() || dove.parent().is_none() {
        return Err(rifiuta());
    }
    // la parte che esiste gia' (per i controlli che risolvono il percorso)
    let mut esiste = dove.to_path_buf();
    while !esiste.exists() {
        match esiste.parent() {
            Some(su) => esiste = su.to_path_buf(),
            None => return Err(rifiuta()),
        }
    }
    if sicuro::occupato(dove) {
        let vuota = cartella_vera(dove) && fs::read_dir(dove).is_ok_and(|mut d| d.next().is_none());
        if !vuota {
            return Err(Errore::valore(tf("La cartella di arrivo non è vuota: {0}", &[&dove.display()])));
        }
    }
    if !cartella_vera(&esiste)
        || intoccabile(dove)
        || dentro_sistema(dove)
        || browser::destinazione_vietata(&esiste)
        || browser::tocca_profili(&esiste)
    {
        return Err(rifiuta());
    }
    Ok(())
}

/// Cosa si rimetterebbe: tutta la versione o una sua sottocartella, dentro `dove` (nuova o vuota).
pub fn anteprima_ripristino(p: &Processo, nome: &str, sotto: Option<&str>, dove: &Path) -> Esito<AnteprimaRipristino> {
    let v = versione(p, nome)?;
    let m = leggi_manifest(&v.percorso)?;
    controlla_arrivo(dove)?;
    let sotto = sotto.map(|s| s.trim().trim_matches(['/', '\\']).replace('\\', "/")).filter(|s| !s.is_empty());
    if let Some(s) = &sotto
        && !rel_sicuro(s)
    {
        return Err(Errore::valore(tf("Nella versione non c'è questa cartella: {0}", &[s])));
    }
    // il percorso nella cartella di arrivo: senza la sottocartella scelta davanti
    let taglia = |rel: &str| -> Option<String> {
        match &sotto {
            None => Some(rel.to_string()),
            Some(s) => rel.strip_prefix(&format!("{s}/")).map(str::to_string),
        }
    };
    let mut a = AnteprimaRipristino {
        versione: v.nome.clone(),
        sotto: sotto.clone(),
        dove: dove.to_path_buf(),
        file: 0,
        byte: 0,
        cartelle: 0,
        voci: Vec::new(),
        vuote: Vec::new(),
    };
    for f in m.file.iter().filter(|f| rel_sicuro(&f.rel)) {
        if let Some(rel) = taglia(&f.rel) {
            a.file += 1;
            a.byte = a.byte.saturating_add(f.byte);
            a.voci.push((unisci(&v.percorso, &f.rel), rel));
        }
    }
    for c in m.cartelle.iter().filter(|c| rel_sicuro(c)) {
        if sotto.as_deref() == Some(c.as_str()) {
            continue;
        }
        if let Some(rel) = taglia(c) {
            a.cartelle += 1;
            a.vuote.push(rel);
        }
    }
    let c_esiste = sotto.as_ref().is_none_or(|s| m.cartelle.contains(s));
    if a.file == 0 && a.cartelle == 0 && !c_esiste {
        return Err(Errore::valore(tf(
            "Nella versione non c'è questa cartella: {0}",
            &[&sotto.as_deref().unwrap_or("")],
        )));
    }
    Ok(a)
}

/// Rimette i file dell'anteprima nella cartella di arrivo (creata se non c'e'), con le loro date.
/// Mai sopra un file che c'e'; fermato = ci si ferma dopo il file in corso.
pub fn ripristina(
    a: &AnteprimaRipristino,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<RisultatoRipristino> {
    controlla_arrivo(&a.dove)?;
    fs::create_dir_all(&a.dove)?;
    let mut r = RisultatoRipristino::default();
    for c in &a.vuote {
        let d = unisci(&a.dove, c);
        if let Err(e) = confronto::dentro(&d.join("x"), Some(&a.dove)).and_then(|()| Ok(fs::create_dir_all(&d)?)) {
            r.non_riusciti.push(format!("{c}: {e}"));
        }
    }
    for (i, (da, rel)) in a.voci.iter().enumerate() {
        if fermato(ferma) {
            r.fermato = true;
            break;
        }
        let dest = unisci(&a.dove, rel);
        let esito = confronto::dentro(&dest, Some(&a.dove)).and_then(|()| {
            if let Some(su) = dest.parent() {
                fs::create_dir_all(su)?;
            }
            sicuro::sposta_file(da, &dest, true)?;
            // la copia ha preso la sola lettura della versione: il file ripristinato e' di nuovo
            // un file normale
            let perm = fs::symlink_metadata(&dest)?.permissions();
            if perm.readonly() {
                fs::set_permissions(&dest, sicuro::scrivibile(perm))?;
            }
            Ok(())
        });
        match esito {
            Ok(()) => {
                r.copiati += 1;
                r.byte = r.byte.saturating_add(fs::metadata(&dest).map(|m| m.len()).unwrap_or(0));
            }
            Err(e) => r.non_riusciti.push(format!("{rel}: {e}")),
        }
        if let Some(av) = avanzamento {
            av(i + 1, a.voci.len());
        }
    }
    Ok(r)
}

// --- lo stato e il semaforo ----------------------------------------------------------------------

/// L'ultimo giro di un processo, salvato accanto alle impostazioni (lo legge anche la
/// pianificazione).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UltimoGiro {
    pub quando: String,
    pub fine: Fine,
    #[serde(default)]
    pub versione: Option<String>,
    #[serde(default)]
    pub copiati: usize,
    #[serde(default)]
    pub collegati: usize,
    #[serde(default)]
    pub non_riusciti: usize,
    #[serde(default)]
    pub rovinati: usize,
    #[serde(default)]
    pub messaggio: String,
}

impl UltimoGiro {
    fn da(r: &Rapporto) -> UltimoGiro {
        UltimoGiro {
            quando: r.quando.clone(),
            fine: r.fine,
            versione: r.versione.clone(),
            copiati: r.copiati,
            collegati: r.collegati,
            non_riusciti: r.non_riusciti.len() + r.illeggibili.len(),
            rovinati: r.verifica.as_ref().map_or(0, |v| v.rovinati.len()),
            messaggio: r.messaggio.chars().take(500).collect(),
        }
    }
}

fn file_stato() -> PathBuf {
    cartella_dati().join(STATO)
}

fn leggi_stati() -> serde_json::Map<String, Value> {
    match leggi_con_tetto(&file_stato()).ok().and_then(|x| serde_json::from_str::<Value>(&x).ok()) {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    }
}

fn salva_ultimo(id: &str, u: &UltimoGiro) -> Esito<()> {
    static UNA_ALLA_VOLTA: Mutex<()> = Mutex::new(());
    let _turno = UNA_ALLA_VOLTA.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = leggi_stati();
    m.insert(id.to_string(), serde_json::to_value(u).map_err(io::Error::other)?);
    let f = file_stato();
    if let Some(su) = f.parent() {
        fs::create_dir_all(su)?;
    }
    let tmp = f.with_file_name(format!("{STATO}.{}.tmp", std::process::id()));
    let testo = serde_json::to_string_pretty(&Value::Object(m)).map_err(io::Error::other)?;
    if let Err(e) = fs::write(&tmp, testo).and_then(|()| fs::rename(&tmp, &f)) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// L'ultimo giro salvato di questo processo.
pub fn ultimo_giro(id: &str) -> Option<UltimoGiro> {
    leggi_stati().get(id).and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Il semaforo di un processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Semaforo {
    Verde,
    Arancione,
    Rosso,
}

/// Lo stato di un processo.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stato {
    pub processo: Processo,
    /// la destinazione c'e' (disco collegato)
    pub raggiungibile: bool,
    pub versioni: usize,
    pub ultima: Option<String>,
    /// ore dall'ultima versione completa
    pub ore: Option<f64>,
    pub ultimo: Option<UltimoGiro>,
    /// spazio occupato dalle versioni (gli hard link contati una volta); None = non misurato
    pub occupato: Option<u64>,
    /// lo spazio occupato e' una stima (gli hard link non si riconoscono su questo sistema)
    pub stima: bool,
    pub libero: Option<u64>,
    pub semaforo: Semaforo,
    pub giudizio: String,
    /// le versioni (potate o interrotte) in `_da_svuotare`
    pub da_svuotare: usize,
    /// lo spazio che si libererebbe svuotando `_da_svuotare` (i file che hanno un nome anche in
    /// una versione tenuta non contano); None = non misurato
    pub byte_da_svuotare: Option<u64>,
    /// cose strane da dire (versioni con una data nel futuro)
    pub avvisi: Vec<String>,
}

/// Lo spazio occupato da queste cartelle: ogni file con piu' nomi (hard link) contato una volta
/// (anche fra una chiamata e l'altra con gli stessi `visti`).
fn occupato(cartelle: &[PathBuf], visti: &crate::spazio::disco::Visti) -> u64 {
    let mut tot = 0u64;
    for c in cartelle {
        for passo in sicuro::cammina(c, false, None) {
            for f in &passo.file {
                let p = passo.cartella.join(f);
                if let Ok(md) = fs::symlink_metadata(&p)
                    && let Some(b) = crate::spazio::disco::su_disco(&p, &md, visti, false)
                {
                    tot = tot.saturating_add(b);
                }
            }
        }
    }
    tot
}

/// Le versioni in `_da_svuotare` (le cartelle vere: un collegamento non e' nostro).
fn in_da_svuotare(p: &Processo) -> Vec<PathBuf> {
    let dove = p.radice().join(DA_SVUOTARE);
    if !cartella_vera(&dove) {
        return Vec::new();
    }
    let mut v: Vec<PathBuf> = fs::read_dir(&dove)
        .map(|d| d.flatten().map(|e| e.path()).filter(|x| cartella_vera(x)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Cosa c'e' in `_da_svuotare` di un processo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DaSvuotare {
    pub versioni: Vec<String>,
    /// lo spazio che si libererebbe (i file che hanno un nome anche in una versione tenuta non
    /// contano: restano)
    pub byte: u64,
    /// «nome: motivo» di cio' che non si e' potuto togliere (solo per [`svuota`])
    pub non_riusciti: Vec<String>,
}

/// Cosa c'e' in `_da_svuotare` e quanto spazio libererebbe svuotarlo (legge tutte le versioni).
pub fn da_svuotare(p: &Processo) -> DaSvuotare {
    let dentro = in_da_svuotare(p);
    let visti = crate::spazio::disco::Visti::default();
    let tenute: Vec<PathBuf> = versioni(p).into_iter().map(|v| v.percorso).collect();
    let _ = occupato(&tenute, &visti);
    DaSvuotare {
        versioni: dentro.iter().map(|x| crate::base::nome(x)).collect(),
        byte: occupato(&dentro, &visti),
        non_riusciti: Vec::new(),
    }
}

/// Svuota `_da_svuotare`: le versioni li' dentro si CANCELLANO PER SEMPRE (non nel Cestino).
/// Solo dopo una domanda esplicita a chi usa il programma (la sezione) o `--si` (riga di
/// comando); mai dal telefono. Prende il blocco del processo: un giro in corso = errore. Ritorna
/// cosa e' stato tolto.
pub fn svuota(p: &Processo) -> Esito<DaSvuotare> {
    let radice = p.radice();
    if !cartella_vera(&radice) {
        return Err(Errore::valore(tf("La cartella dei backup non è una cartella vera: {0}", &[&radice.display()])));
    }
    if proprietario(&radice).is_some_and(|id| id != p.id) {
        return Err(altro_backup(&radice));
    }
    let Some(_blocco) = Blocco::prendi(&radice)? else {
        return Err(Errore::valore(tf("Il backup «{0}» è già in corso.", &[&p.nome])));
    };
    let prima = da_svuotare(p);
    let mut r = DaSvuotare { byte: prima.byte, ..DaSvuotare::default() };
    let base = radice.join(DA_SVUOTARE);
    for v in in_da_svuotare(p) {
        let nome = crate::base::nome(&v);
        // solo le cartelle vere direttamente dentro `_da_svuotare`
        if v.parent() != Some(base.as_path()) || !cartella_vera(&v) {
            continue;
        }
        match cancella_versione(&v) {
            Ok(()) => r.versioni.push(nome),
            Err(e) => r.non_riusciti.push(format!("{nome}: {e}")),
        }
    }
    Ok(r)
}

/// Cancella per sempre una cartella di versione, anche coi file in sola lettura. Prima la via
/// della libreria (che su Windows ignora la sola lettura senza toccare l'attributo, condiviso con
/// gli hard link delle versioni tenute); se non basta, si toglie la sola lettura e si riprova.
fn cancella_versione(v: &Path) -> io::Result<()> {
    if fs::remove_dir_all(v).is_ok() {
        return Ok(());
    }
    for passo in sicuro::cammina(v, false, None) {
        for f in &passo.file {
            let x = passo.cartella.join(f);
            if let Ok(md) = fs::symlink_metadata(&x)
                && md.is_file()
                && md.permissions().readonly()
            {
                let _ = fs::set_permissions(&x, sicuro::scrivibile(md.permissions()));
            }
        }
    }
    fs::remove_dir_all(v)
}

/// Lo stato di un processo per il semaforo. `misura` = conta anche lo spazio occupato (legge tutte
/// le versioni: piu' lento).
pub fn stato(p: &Processo, misura_spazio: bool) -> Stato {
    let raggiungibile = cartella_vera(&p.destinazione);
    let (v, future) = passate(versioni(p));
    let avvisi: Vec<String> = future
        .iter()
        .map(|f| tf("Versione con una data nel futuro, ignorata (orologio del PC?): {0}", &[&f.nome]))
        .collect();
    let ultima = v.last();
    let ore = ultima.map(|x| (adesso() - x.quando).num_seconds() as f64 / 3600.0);
    let ultimo = ultimo_giro(&p.id);
    let fallito = ultimo.as_ref().is_some_and(|u| u.fine == Fine::Fallito);
    let problemi = ultimo.as_ref().is_some_and(|u| matches!(u.fine, Fine::ConErrori | Fine::Fermato));
    let (semaforo, giudizio) = match ore {
        _ if !raggiungibile => (Semaforo::Rosso, t("destinazione non raggiungibile")),
        _ if fallito => (Semaforo::Rosso, t("l'ultimo giro è fallito")),
        None => (Semaforo::Rosso, t("nessuna versione")),
        Some(h) if h < 48.0 && !problemi => (Semaforo::Verde, t("aggiornato")),
        Some(h) if h < 168.0 => {
            (Semaforo::Arancione, if problemi { t("l'ultimo giro ha avuto problemi") } else { t("più di 2 giorni fa") })
        }
        Some(_) => (Semaforo::Rosso, t("più di 7 giorni fa")),
    };
    Stato {
        processo: p.clone(),
        raggiungibile,
        versioni: v.len(),
        ultima: ultima.map(|x| x.nome.clone()),
        ore,
        ultimo,
        occupato: misura_spazio.then(|| {
            let cartelle: Vec<PathBuf> = v.iter().chain(&future).map(|x| x.percorso.clone()).collect();
            occupato(&cartelle, &crate::spazio::disco::Visti::default())
        }),
        stima: !(cfg!(unix) || cfg!(windows)),
        libero: if raggiungibile { archivi::spazio_libero(&p.destinazione).ok() } else { None },
        semaforo,
        giudizio,
        da_svuotare: in_da_svuotare(p).len(),
        byte_da_svuotare: misura_spazio.then(|| da_svuotare(p).byte),
        avvisi,
    }
}

/// Lo stato di tutti i processi salvati.
pub fn stati(misura_spazio: bool) -> Vec<Stato> {
    carica().iter().map(|p| stato(p, misura_spazio)).collect()
}

// --- la pianificazione ---------------------------------------------------------------------------

/// La pianificazione di questo processo, se c'e'.
pub fn pianificazione(id: &str) -> Option<Job> {
    pianifica::carica().into_iter().find(|j| matches!(&j.azione, Some(Azione::Backup { id: x }) if x == id))
}

/// Pianifica il processo ogni giorno all'ora data (`organizer backup esegui <id>`).
pub fn pianifica(id: &str, ora: &str) -> Esito<Job> {
    let p = trova(id).ok_or_else(|| Errore::valore(tf("Nessun backup con questo id: {0}", &[&id])))?;
    if let Some(j) = pianificazione(id) {
        return Err(Errore::valore(tf("Questo backup è già pianificato alle {0}.", &[&j.ora])));
    }
    let nome = tf("Backup: {0}", &[&p.nome]);
    pianifica::aggiungi_con(&nome, ora, &pianifica::comando_backup(id), Some(Azione::Backup { id: id.to_string() }))
}

/// Il giro in una riga (lo mostra anche la pianificazione).
pub fn in_breve(r: &Rapporto) -> String {
    let mut s = match r.fine {
        Fine::Fallito => tf("Backup «{0}» fallito: {1}", &[&r.nome, &r.messaggio]),
        Fine::Fermato => tf("Backup «{0}» fermato: nessuna versione nuova.", &[&r.nome]),
        _ => tf(
            "Backup «{0}»: versione {1}, {2} file copiati ({3}), {4} invariati collegati.",
            &[
                &r.nome,
                &r.versione.clone().unwrap_or_default(),
                &r.copiati,
                &misura(r.byte_copiati as f64),
                &r.collegati,
            ],
        ),
    };
    if let Some(v) = &r.verifica {
        s.push(' ');
        s.push_str(&tf("Verificati {0}, rovinati {1}.", &[&v.controllati, &v.rovinati.len()]));
    }
    let problemi = r.non_riusciti.len() + r.illeggibili.len();
    if problemi > 0 {
        s.push(' ');
        s.push_str(&tf("Non salvati: {0}.", &[&problemi]));
    }
    if !r.potate.is_empty() {
        s.push(' ');
        s.push_str(&tf("Versioni vecchie spostate in «_da_svuotare»: {0}.", &[&r.potate.len()]));
    }
    if r.fine == Fine::ConErrori && !r.messaggio.is_empty() {
        s.push(' ');
        s.push_str(&r.messaggio);
    }
    s
}
