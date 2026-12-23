// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Spotify: copia in CSV (formato Exportify) di playlist, brani e album preferiti, podcast,
//! episodi e audiolibri salvati, artisti seguiti, brani e artisti piu' ascoltati e ascolti
//! recenti di uno o piu' profili. Sola lettura; il token resta sul PC. Piano: `PIANO_SPOTIFY.md`.
//!
//! - [`accesso`]: login PKCE nel browser dell'utente, ascolto su 127.0.0.1 solo durante il login.
//! - [`chiavi`]: il token di rinnovo, un file per profilo (DPAPI su Windows, 0600 altrove).
//! - [`api`]: solo `https://api.spotify.com/v1/`, rinnovo, attese, pagine.
//! - [`copia`]: `<destinazione>/<profilo>/ultimo/*.csv` e lo storico in zip datati.
//! - Qui: le impostazioni (Client ID di chi usa il programma, destinazione, giorni di storico) e
//!   i profili collegati, in `cartella_dati()/spotify/spotify.json`. Mai un token in questo file.
//!
//! Ogni persona usa il PROPRIO Client ID (app Spotify in modalita' sviluppo): quello di un altro
//! peserebbe sulla sua quota e mostrerebbe il suo nome nella pagina del consenso. Il Client
//! secret non serve (PKCE) e non si chiede mai.

pub mod accesso;
pub mod api;
pub mod chiavi;
pub mod copia;
pub mod importa;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ambiente::{self, cartella_dati};
use crate::base::{Errore, Esito};
use crate::lingua::{t, tf};

/// Il server dei login e dei token.
pub const ACCOUNTS: &str = "https://accounts.spotify.com";
/// L'unico indirizzo delle API che si chiama.
pub const API: &str = "https://api.spotify.com/v1/";
/// I permessi chiesti a Spotify: solo lettura, nessun altro.
pub const PERMESSI: &str = "playlist-read-private playlist-read-collaborative user-library-read \
                            user-follow-read user-top-read user-read-recently-played";
/// Giorni massimi di «ogni N giorni».
pub const GIORNI_MASSIMI: u32 = 30;
/// Spotify chiude un consenso dopo 6 mesi dal login.
pub const DURATA_ACCESSO: i64 = 180 * 86_400;
/// Da quando avvisare che il login va rifatto.
pub const AVVISO_SCADENZA: i64 = 14 * 86_400;
/// Giorni di storico predefiniti (zip piu' vecchi nel Cestino, mai l'ultimo).
pub const GIORNI_STORICO: u32 = 90;
/// Profili collegabili al massimo.
pub const MAX_PROFILI: usize = 10;
/// Utenti per app in modalita' sviluppo (regola di Spotify): oltre 5 serve il secondo Client ID.
pub const PER_APP: usize = 5;
/// Tolleranza dei giri pianificati: un giro che parte un po' prima dell'ora del giorno dopo vale.
const TOLLERANZA: i64 = 4 * 3600;

/// Ogni quanto parte la copia automatica di un profilo. Predefinita: ogni giorno.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum Cadenza {
    /// ogni giorno all'ora scelta
    #[default]
    Giornaliera,
    /// una volta a settimana: `giorno` da 1 (lunedi') a 7 (domenica)
    Settimanale { giorno: u8 },
    /// ogni `giorni` giorni (2-30)
    OgniGiorni { giorni: u32 },
}

impl Cadenza {
    /// Valori fuori campo si riportano nel campo, mai un errore: un salvataggio rovinato non deve
    /// fermare la copia.
    pub fn corretta(self) -> Cadenza {
        match self {
            Cadenza::Giornaliera => Cadenza::Giornaliera,
            Cadenza::Settimanale { giorno } => Cadenza::Settimanale { giorno: giorno.clamp(1, 7) },
            Cadenza::OgniGiorni { giorni } if giorni <= 1 => Cadenza::Giornaliera,
            Cadenza::OgniGiorni { giorni } => Cadenza::OgniGiorni { giorni: giorni.min(GIORNI_MASSIMI) },
        }
    }

    /// Giorni minimi fra due copie.
    pub fn giorni_minimi(self) -> u32 {
        match self.corretta() {
            Cadenza::Giornaliera => 1,
            Cadenza::Settimanale { .. } => 7,
            Cadenza::OgniGiorni { giorni } => giorni,
        }
    }

    /// Il giro pianificato (il sistema lo lancia ogni giorno) deve copiare adesso? `ultima` = ora
    /// dell'ultima copia riuscita (0 = mai), `giorno` = oggi, 1 lunedi' .. 7 domenica. Una
    /// settimana saltata (PC spento il giorno giusto) si recupera al primo giro dopo.
    pub fn tocca(self, ultima: i64, ora: i64, giorno: u8) -> bool {
        let passati = ora.saturating_sub(ultima);
        match self.corretta() {
            Cadenza::Giornaliera => passati >= 86_400 - TOLLERANZA,
            Cadenza::Settimanale { giorno: g } => {
                (g == giorno && passati >= 86_400 - TOLLERANZA) || passati >= 7 * 86_400 - TOLLERANZA
            }
            Cadenza::OgniGiorni { giorni } => passati >= i64::from(giorni) * 86_400 - TOLLERANZA,
        }
    }
}

/// Una playlist della copia precedente: se lo `snap` non e' cambiato si riprende dallo zip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Salvata {
    pub snap: String,
    pub file: String,
}

/// Un profilo collegato. Niente token qui: stanno in [`chiavi`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profilo {
    /// l'id dell'utente Spotify
    pub id: String,
    /// il nome mostrato da Spotify
    pub nome: String,
    /// la sottocartella nella destinazione
    pub cartella: String,
    /// quando e' stato fatto il login (unix): il consenso scade 6 mesi dopo
    pub accesso: i64,
    /// ultima copia riuscita (unix, 0 = mai)
    pub ultima_ok: i64,
    /// l'errore dell'ultimo giro fallito (vuoto = nessuno)
    pub errore: String,
    /// accesso scaduto o revocato: serve un login nuovo
    pub scaduto: bool,
    /// le parti non lette dall'ultima copia (playlist negate, sezioni che Spotify non da')
    pub saltate: Vec<String>,
    /// quante playlist nell'ultima copia
    pub numero: usize,
    pub playlist: BTreeMap<String, Salvata>,
    /// lo zip dell'ultima copia, dentro `storico`
    pub zip: String,
    pub cadenza: Cadenza,
    /// la pianificazione del sistema (id di `pianifica`), vuoto = solo a mano
    pub job: String,
    /// il Client ID con cui e' collegato (vuoto = il primo, per i profili di prima)
    pub client_id: String,
}

impl Profilo {
    /// Quando scade il consenso (unix).
    pub fn scade(&self) -> i64 {
        self.accesso.saturating_add(DURATA_ACCESSO)
    }

    /// Il consenso scade entro 14 giorni (o e' gia' scaduto).
    pub fn in_scadenza(&self, ora: i64) -> bool {
        self.scaduto || self.scade().saturating_sub(ora) < AVVISO_SCADENZA
    }
}

fn giorni_storico() -> u32 {
    GIORNI_STORICO
}

/// Le impostazioni e i profili.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Archivio {
    /// il Client ID dell'app Spotify di chi usa il programma (32 cifre esadecimali)
    pub client_id: String,
    /// il secondo Client ID (un'altra app Spotify), per i profili dal sesto al decimo
    pub client_id_2: String,
    /// dove vanno le copie (vuoto = `casa()/Copie Spotify`)
    pub destinazione: String,
    /// giorni di storico (0 = solo l'ultima copia)
    #[serde(default = "giorni_storico")]
    pub giorni_storico: u32,
    pub profili: Vec<Profilo>,
}

impl Default for Archivio {
    fn default() -> Self {
        Archivio {
            client_id: String::new(),
            client_id_2: String::new(),
            destinazione: String::new(),
            giorni_storico: GIORNI_STORICO,
            profili: Vec::new(),
        }
    }
}

impl Archivio {
    pub fn profilo(&self, id: &str) -> Option<&Profilo> {
        self.profili.iter().find(|p| p.id == id)
    }

    /// Il Client ID di un profilo.
    pub fn client_id_di<'a>(&'a self, p: &'a Profilo) -> &'a str {
        if p.client_id.is_empty() { &self.client_id } else { &p.client_id }
    }

    /// Quanti profili usano questo Client ID.
    pub fn su_app(&self, client_id: &str) -> usize {
        self.profili.iter().filter(|p| self.client_id_di(p) == client_id).count()
    }

    /// Il Client ID per un profilo nuovo: il primo con un posto libero (5 per app).
    pub fn app_libera(&self) -> Option<String> {
        [&self.client_id, &self.client_id_2]
            .into_iter()
            .filter_map(|c| client_id_valido(c))
            .find(|c| self.su_app(c) < PER_APP)
    }

    /// La cartella delle copie.
    pub fn cartella_copie(&self) -> PathBuf {
        if self.destinazione.trim().is_empty() {
            ambiente::casa().join("Copie Spotify")
        } else {
            PathBuf::from(self.destinazione.trim())
        }
    }
}

/// La cartella dei dati di Spotify (impostazioni, chiavi, blocchi).
pub fn cartella() -> PathBuf {
    cartella_dati().join("spotify")
}

fn file_archivio() -> PathBuf {
    cartella().join("spotify.json")
}

/// Una modifica alla volta dentro il programma (finestra, giro pianificato, Remoto).
static SCRIVI: Mutex<()> = Mutex::new(());

/// Le impostazioni salvate; file assente = vuote; file rovinato = errore (mai sovrascritto).
pub fn carica() -> Esito<Archivio> {
    match fs::read_to_string(file_archivio()) {
        Ok(testo) => serde_json::from_str(&testo)
            .map_err(|_| Errore::valore(t("Le impostazioni di Spotify sono rovinate: non le tocco."))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Archivio::default()),
        Err(e) => Err(e.into()),
    }
}

fn salva(a: &Archivio) -> Esito<()> {
    fs::create_dir_all(cartella())?;
    let f = file_archivio();
    let tmp = f.with_extension(format!("{}.tmp", crate::sicuro::esadecimale(8)));
    let testo = serde_json::to_string_pretty(a).map_err(|e| Errore::esecuzione(e.to_string()))?;
    fs::write(&tmp, testo)?;
    if let Err(e) = fs::rename(&tmp, &f) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Rilegge, cambia e risalva in un colpo solo.
pub fn modifica<T>(cambia: impl FnOnce(&mut Archivio) -> Esito<T>) -> Esito<T> {
    let _g = SCRIVI.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut a = carica()?;
    let fuori = cambia(&mut a)?;
    salva(&a)?;
    Ok(fuori)
}

/// Il Client ID ripulito (minuscole), se ha la forma giusta: 32 cifre esadecimali.
pub fn client_id_valido(testo: &str) -> Option<String> {
    let c = testo.trim().to_ascii_lowercase();
    (c.len() == 32 && c.bytes().all(|b| b.is_ascii_hexdigit())).then_some(c)
}

/// Salva il Client ID dopo averlo controllato.
pub fn metti_client_id(testo: &str) -> Esito<()> {
    metti_client_id_n(1, testo)
}

/// Salva il primo (`n` = 1) o il secondo (`n` = 2) Client ID. Il secondo si puo' anche togliere
/// (testo vuoto) se nessun profilo lo usa. Non si cambia un Client ID che ha profili collegati:
/// il loro token vale solo con quello.
pub fn metti_client_id_n(n: u8, testo: &str) -> Esito<()> {
    let vuoto = testo.trim().is_empty() && n == 2;
    let c = if vuoto {
        String::new()
    } else {
        client_id_valido(testo).ok_or_else(|| {
            Errore::valore(t("Il Client ID ha 32 cifre e lettere da a a f: copialo dalla pagina della tua app Spotify."))
        })?
    };
    modifica(|a| {
        let altro = if n == 2 { a.client_id.clone() } else { a.client_id_2.clone() };
        if !c.is_empty() && c == altro {
            return Err(Errore::valore(t("Il secondo Client ID deve essere di un'altra app Spotify.")));
        }
        let vecchio = if n == 2 { a.client_id_2.clone() } else { a.client_id.clone() };
        if vecchio != c && !vecchio.is_empty() && a.su_app(&vecchio) > 0 {
            return Err(Errore::valore(t("Questo Client ID ha profili collegati: scollegali prima di cambiarlo.")));
        }
        if n == 2 { a.client_id_2 = c } else { a.client_id = c }
        Ok(())
    })
}

/// Un nome breve e stabile per i file di un profilo (l'id di Spotify puo' avere di tutto).
pub fn impronta(id: &str) -> String {
    let h = Sha256::digest(id.as_bytes());
    h.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Adesso, in secondi unix.
pub fn adesso() -> i64 {
    Local::now().timestamp()
}

/// Oggi: 1 lunedi' .. 7 domenica.
pub fn oggi() -> u8 {
    u8::try_from(Local::now().weekday().number_from_monday()).unwrap_or(1)
}

/// Collega un profilo: login nel browser (`apri` riceve l'indirizzo da aprire), token salvato,
/// profilo aggiunto o aggiornato (la sua cartella resta quella di prima). `profilo` = rifare il
/// login di un profilo gia' collegato (stesso Client ID; un altro account si rifiuta); `None` =
/// un profilo nuovo, sull'app con un posto libero. Su Spotify si sceglie sempre l'account, anche
/// se il browser ne ha gia' uno aperto.
pub fn collega(ferma: &crate::base::Ferma, profilo: Option<&str>, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Profilo> {
    let a = carica()?;
    if client_id_valido(&a.client_id).is_none() {
        return Err(Errore::valore(t("Manca il Client ID della tua app Spotify.")));
    }
    let client_id = match profilo {
        Some(id) => {
            let p = a.profilo(id).ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))?;
            a.client_id_di(p).to_string()
        }
        None if a.profili.len() >= MAX_PROFILI => {
            return Err(Errore::valore(t("Hai gia' 10 profili collegati: scollegane uno prima.")));
        }
        None => a.app_libera().ok_or_else(|| {
            Errore::valore(t("Ogni app Spotify accetta 5 utenti: per il sesto profilo aggiungi il secondo Client ID."))
        })?,
    };
    let login = accesso::prepara(&client_id, true)?;
    apri(&login.url)?;
    let c = login.aspetta(ferma, accesso::ATTESA)?;
    if profilo.is_some_and(|id| id != c.id) {
        return Err(Errore::valore(t("Su Spotify hai scelto un altro account: rifai il login con quello del profilo.")));
    }
    let ora = adesso();
    let fatto = modifica(|a| {
        let i = match a.profili.iter().position(|p| p.id == c.id) {
            Some(i) => i,
            None => {
                // ricontrollati qui: intanto potrebbe esserne stato collegato un altro
                if a.profili.len() >= MAX_PROFILI || a.su_app(&client_id) >= PER_APP {
                    return Err(Errore::valore(t("Hai gia' 10 profili collegati: scollegane uno prima.")));
                }
                a.profili.push(Profilo {
                    id: c.id.clone(),
                    cartella: copia::cartella_profilo(&c.nome, &c.id),
                    ..Profilo::default()
                });
                a.profili.len() - 1
            }
        };
        let primo = a.client_id.clone();
        let Some(p) = a.profili.get_mut(i) else { return Err(Errore::esecuzione("profilo")) };
        p.nome = c.nome.clone();
        p.accesso = ora;
        p.scaduto = false;
        p.errore.clear();
        p.client_id = if client_id == primo { String::new() } else { client_id.clone() };
        Ok(p.clone())
    })?;
    // il token si salva solo per un profilo accettato
    chiavi::salva(&c.id, &c.rinnovo)?;
    Ok(fatto)
}

/// Il profilo con questa impronta (l'id usato dalla riga di comando e dalla pianificazione).
pub fn per_impronta(imp: &str) -> Option<Profilo> {
    carica().ok()?.profili.into_iter().find(|p| impronta(&p.id) == imp)
}

/// Scollega un profilo: toglie il token e il profilo dall'elenco (e la sua pianificazione). I
/// file delle copie restano dove sono.
pub fn scollega(id: &str) -> Esito<bool> {
    let job = modifica(|a| {
        let job = a.profilo(id).map(|p| p.job.clone());
        a.profili.retain(|p| p.id != id);
        Ok(job)
    })?;
    let Some(job) = job else { return Ok(false) };
    chiavi::togli(id)?;
    if !job.is_empty()
        && let Err(e) = crate::pianifica::togli(&job)
    {
        // il login e' via lo stesso; la pianificazione rimasta si toglie da «Pianifica»
        return Err(Errore::esecuzione(format!("{}: {e}", t("Pianifica"))));
    }
    Ok(true)
}

/// Pianifica la copia di un profilo: il sistema lancia il giro ogni giorno all'ora data, la copia
/// si fa quando tocca secondo `cadenza`. Una pianificazione di prima si sostituisce.
pub fn pianifica(id: &str, ora: &str, cadenza: Cadenza) -> Esito<crate::pianifica::Job> {
    let a = carica()?;
    let p = a.profilo(id).ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))?;
    let imp = impronta(&p.id);
    let nome = crate::lingua::tf("Spotify: {0}", &[&p.nome]);
    let (vecchio, cadenza_di_prima) = (p.job.clone(), p.cadenza);
    let job = crate::pianifica::aggiungi_con(
        &nome,
        ora,
        &crate::pianifica::comando_spotify(&imp),
        Some(crate::pianifica::Azione::Spotify { id: imp.clone() }),
    )?;
    let salvato = modifica(|a| {
        let Some(q) = a.profili.iter_mut().find(|q| q.id == id) else {
            return Err(Errore::valore(t("Nessun profilo Spotify con questo id.")));
        };
        q.job = job.id.clone();
        q.cadenza = cadenza.corretta();
        Ok(())
    });
    if let Err(e) = salvato {
        let _ = crate::pianifica::togli(&job.id); // niente pianificazioni orfane
        return Err(e);
    }
    // quella di prima, e quelle rimaste da uno «scollega» che il sistema ha rifiutato
    let sua = |j: &crate::pianifica::Job| matches!(&j.azione, Some(crate::pianifica::Azione::Spotify { id }) if *id == imp);
    let mut altre: Vec<String> = crate::pianifica::carica().into_iter().filter(|j| j.id != job.id && sua(j)).map(|j| j.id).collect();
    if !vecchio.is_empty() && !altre.contains(&vecchio) {
        altre.push(vecchio);
    }
    for altra in altre {
        if let Err(e) = crate::pianifica::togli(&altra) {
            // gira ancora: resta lei e si torna com'era, mai due copie automatiche dello stesso profilo
            let _ = crate::pianifica::togli(&job.id);
            modifica(|a| {
                if let Some(q) = a.profili.iter_mut().find(|q| q.id == id) {
                    (q.job, q.cadenza) = (altra.clone(), cadenza_di_prima);
                }
                Ok(())
            })?;
            return Err(e);
        }
    }
    Ok(job)
}

/// Toglie la pianificazione di un profilo (le copie fatte restano).
pub fn togli_pianificazione(id: &str) -> Esito<bool> {
    let job = carica()?.profilo(id).map(|p| p.job.clone()).unwrap_or_default();
    if job.is_empty() {
        return Ok(false);
    }
    crate::pianifica::togli(&job)?; // prima il sistema: se rifiuta, la copia automatica c'e' ancora
    modifica(|a| {
        if let Some(q) = a.profili.iter_mut().find(|q| q.id == id && q.job == job) {
            q.job.clear();
        }
        Ok(())
    })?;
    Ok(true)
}

/// La pianificazione di un profilo esiste ancora nel sistema?
pub fn pianificazione(p: &Profilo) -> Option<crate::pianifica::Job> {
    if p.job.is_empty() {
        return None;
    }
    crate::pianifica::carica().into_iter().find(|j| j.id == p.job)
}

/// Il giro pianificato di oggi deve copiare questo profilo?
pub fn tocca(p: &Profilo) -> bool {
    p.cadenza.tocca(p.ultima_ok, adesso(), oggi())
}

/// Ore dall'ultima copia riuscita (`None` = mai). Oltre 48 ore con una pianificazione giornaliera
/// la finestra avvisa: il PC era spento all'ora del giro.
pub fn ore_dall_ultima(p: &Profilo) -> Option<i64> {
    (p.ultima_ok > 0).then(|| adesso().saturating_sub(p.ultima_ok) / 3600)
}

/// Copia in ritardo: pianificata ma senza una copia riuscita da piu' dei giorni della cadenza + 1.
pub fn in_ritardo(p: &Profilo) -> bool {
    !p.job.is_empty()
        && p.ultima_ok > 0
        && adesso().saturating_sub(p.ultima_ok) > (i64::from(p.cadenza.giorni_minimi()) + 1) * 86_400
}

// --- in parole (finestra e telefono) ------------------------------------------------------------

/// Una data unix in parole.
pub fn data(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_default()
}

/// La cadenza in parole.
pub fn cadenza_in_parole(c: Cadenza) -> String {
    match c.corretta() {
        Cadenza::Giornaliera => t("ogni giorno"),
        Cadenza::Settimanale { giorno } => {
            let giorni = [t("lunedì"), t("martedì"), t("mercoledì"), t("giovedì"), t("venerdì"), t("sabato"), t("domenica")];
            let nome = giorni.get(usize::from(giorno).saturating_sub(1)).cloned().unwrap_or_default();
            tf("ogni settimana ({0})", &[&nome])
        }
        Cadenza::OgniGiorni { giorni } => tf("ogni {0} giorni", &[&giorni]),
    }
}

/// Lo stato di un profilo in una riga: (testo, va guardato).
pub fn stato_profilo(p: &Profilo) -> (String, bool) {
    let mut pezzi = vec![if p.ultima_ok > 0 { tf("ultima copia {0}", &[&data(p.ultima_ok)]) } else { t("mai copiato") }];
    let mut guarda = false;
    if let Some(j) = pianificazione(p) {
        pezzi.push(tf("automatica alle {0}, {1}", &[&j.ora, &cadenza_in_parole(p.cadenza)]));
    }
    if p.scaduto {
        pezzi.push(t("login scaduto: «Rifai il login»"));
        guarda = true;
    } else if p.in_scadenza(adesso()) {
        pezzi.push(tf("il login scade il {0}", &[&data(p.scade())]));
        guarda = true;
    }
    if in_ritardo(p) {
        pezzi.push(t("copia automatica in ritardo"));
        guarda = true;
    }
    if !p.errore.is_empty() {
        pezzi.push(p.errore.clone());
        guarda = true;
    }
    if !p.saltate.is_empty() {
        pezzi.push(tf("non lette: {0}", &[&p.saltate.join(", ")]));
    }
    (pezzi.join(", "), guarda)
}

#[cfg(test)]
mod prove;
