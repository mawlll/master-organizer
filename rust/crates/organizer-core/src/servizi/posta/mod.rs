// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Una casella di posta intera (IMAP) in cartelle leggibili, sola lettura.
//!
//! ```text
//! e-mail_anna@esempio_it_1a2b3c/
//!   indice.html                       le cartelle
//!   INBOX/indice.html                 i messaggi, dal piu' nuovo
//!   INBOX/2026-12-22 14.30 Mario Rossi - Preventivo/
//!     mail.eml                        il messaggio completo, com'era sul server
//!     mail.html  mail.txt             lo stesso, da leggere
//!     allegati/preventivo.pdf
//!   .organizer/messaggi.jsonl         cosa c'e' gia': la copia dopo prende solo i nuovi
//! ```
//!
//! Sul server non cambia niente (vedi `imap`). Un messaggio si scrive in una cartella provvisoria e
//! poi si rinomina: a meta' non se ne trovano. Quello che sparisce dalla casella resta nella copia.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::oauth::Fornitore;
use super::{Account, Servizio, account_di, cartella_account, con_esito, metti_account, token};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};

pub mod accesso;
pub mod imap;
pub mod messaggio;
mod peso;

use accesso::Accesso;
use imap::{Cartella, Guasto, Imap, Voce, pulito};
use messaggio::{collegamento, data_leggibile, nome_corto, pagina, protetto, tagliato, uguale};

/// Una cartella letta: validita' dei numeri, messaggi, vero se l'elenco e' completo.
type Elenco = (u64, Vec<Voce>, bool);

const PORTA: u16 = 993;
/// Quanti messaggi e quanti byte si chiedono in un colpo solo.
const INSIEME: usize = 25;
const INSIEME_BYTE: u64 = 16 * 1024 * 1024;
/// Cadute della rete di fila prima di arrendersi (se intanto arriva qualcosa si riparte da uno).
const CADUTE: u32 = 5;
/// Quante volte la rete puo' cadere sullo stesso messaggio (o cartella) prima di saltarlo.
const CADUTE_UGUALI: u32 = 2;
/// Il percorso intero piu' lungo: oltre 260 molti programmi di Windows non aprono il file.
const PERCORSO: usize = 245;
/// Posto che deve restare libero sul disco.
const MARGINE: u64 = 200 * 1024 * 1024;

/// I server dei servizi piu' usati, provati uno per uno il 22/12/2026 (rispondono in TLS sulla 993).
/// Per tutti gli altri si propone `imap.<dominio>`; chi usa il programma puo' sempre cambiarlo.
const NOTI: &[(&str, &[&str])] = &[
    ("imap.gmail.com", &["gmail.com", "googlemail.com"]),
    ("imap.mail.yahoo.com", &["yahoo.com", "yahoo.it", "yahoo.fr", "yahoo.de", "yahoo.es", "yahoo.co.uk", "ymail.com", "rocketmail.com"]),
    ("imap.mail.me.com", &["icloud.com", "me.com", "mac.com"]),
    ("imapmail.libero.it", &["libero.it", "inwind.it", "iol.it", "blu.it", "giallo.it"]),
    ("in.virgilio.it", &["virgilio.it"]),
    ("imap.tiscali.it", &["tiscali.it"]),
    ("imap.fastwebnet.it", &["fastwebnet.it"]),
    ("imaps.aruba.it", &["aruba.it", "technet.it"]),
    ("imaps.pec.aruba.it", &["pec.it", "arubapec.it"]),
    ("imap.gmx.net", &["gmx.net", "gmx.de", "gmx.at", "gmx.ch"]),
    ("imap.gmx.com", &["gmx.com"]),
    ("imap.web.de", &["web.de"]),
    ("secureimap.t-online.de", &["t-online.de"]),
    ("imap.orange.fr", &["orange.fr", "wanadoo.fr"]),
    ("imap.free.fr", &["free.fr"]),
    ("imap.laposte.net", &["laposte.net"]),
    ("imap.aol.com", &["aol.com"]),
    ("imap.zoho.com", &["zoho.com"]),
    ("imap.zoho.eu", &["zoho.eu"]),
    ("imap.fastmail.com", &["fastmail.com", "fastmail.fm"]),
    ("imap.mailbox.org", &["mailbox.org"]),
    ("imap.mail.ru", &["mail.ru", "inbox.ru", "list.ru", "bk.ru"]),
    ("imap.yandex.com", &["yandex.com", "yandex.ru", "ya.ru"]),
    ("imap.seznam.cz", &["seznam.cz"]),
    ("imap.wp.pl", &["wp.pl"]),
    ("poczta.o2.pl", &["o2.pl"]),
    ("imap.poczta.onet.pl", &["onet.pl", "op.pl"]),
    ("imap.interia.pl", &["interia.pl"]),
    ("imap.comcast.net", &["comcast.net"]),
];

/// Caselle Microsoft: dal 16/09/2024 niente password sulla posta (support.microsoft.com, «Modern
/// Authentication Methods now needed»).
fn di_microsoft(host_o_dominio: &str) -> bool {
    let s = host_o_dominio.to_lowercase();
    let radice = s.split('.').next().unwrap_or("");
    let dominio = !s.contains("imap") && matches!(radice, "outlook" | "hotmail" | "live" | "msn") && s.split('.').count() <= 3;
    dominio || s.ends_with(".outlook.com") || s.ends_with(".office365.com")
}

fn solo_microsoft() -> Errore {
    Errore::valore(t(
        "Outlook, Hotmail e Microsoft 365 non accettano più la password dagli altri programmi: usa «Collega Outlook», che apre il login nel browser.",
    ))
}

fn dominio(posta: &str) -> Option<String> {
    let (chi, d) = posta.trim().rsplit_once('@')?;
    let d = d.trim().to_lowercase();
    (!chi.is_empty() && host_valido(&d)).then_some(d)
}

fn host_valido(h: &str) -> bool {
    h.len() <= 253 && h.contains('.') && h.split('.').all(|p| !p.is_empty() && p.len() <= 63 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Il server da proporre per un indirizzo; vuoto se non si puo' dire.
pub fn server_per(posta: &str) -> Esito<String> {
    let Some(d) = dominio(posta) else { return Ok(String::new()) };
    if di_microsoft(&d) {
        return Err(solo_microsoft());
    }
    if matches!(d.as_str(), "proton.me" | "protonmail.com" | "pm.me" | "tuta.com" | "tutanota.com") {
        return Err(Errore::valore(tf("{0} non dà accesso IMAP agli altri programmi: esporta la posta dal suo.", &[&d])));
    }
    Ok(NOTI.iter().find(|(_, dom)| dom.contains(&d.as_str())).map_or_else(|| format!("imap.{d}"), |(h, _)| (*h).to_string()))
}

/// `host` o `host:porta`, controllato.
pub fn server_valido(testo: &str) -> Esito<(String, u16)> {
    let sbagliato = || Errore::valore(t("Server di posta non valido: scrivi solo il nome, per esempio imap.esempio.it."));
    let s = testo.trim().trim_end_matches('/').to_lowercase();
    let s = s.strip_prefix("imaps://").unwrap_or(&s);
    let (h, p) = match s.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(sbagliato)?),
        None => (s, PORTA),
    };
    if p == 143 {
        return Err(Errore::valore(t("La porta 143 parte senza cifratura: usa la 993.")));
    }
    if !host_valido(h) {
        return Err(sbagliato());
    }
    Ok((h.to_string(), p))
}

/// Come [`server_valido`], per chi entra con la password: i server di Microsoft non la accettano.
pub fn server_con_password(testo: &str) -> Esito<(String, u16)> {
    let (host, porta) = server_valido(testo)?;
    if di_microsoft(&host) {
        return Err(solo_microsoft());
    }
    Ok((host, porta))
}

fn non_raggiungibile(host: &str) -> Errore {
    Errore::valore(tf("{0} non raggiungibile: controlla l'indirizzo e la connessione.", &[&host]))
}

/// Entra nella casella; il rifiuto torna con le parole del server e un consiglio.
fn entra<'a>(host: &str, porta: u16, utente: &str, accesso: &mut Accesso, ferma: &'a Ferma) -> imap::Fatto<Imap<'a>> {
    let _ = accesso.guasto(); // quello del giro prima: ora il motivo puo' essere un altro
    // un token di Google o Microsoft va solo ai loro server, qualunque cosa ci sia scritta nell'account
    if accesso.server().is_some_and(|suo| (suo, PORTA) != (host, porta)) {
        return Err(Errore::valore(t("Accesso mancante: collega di nuovo l'account.")).into());
    }
    // prima il server: se manca la rete si riprova, senza chiedere un token per niente
    let mut i = Imap::apri(host, porta, ferma)?;
    if let Err(testo) = accesso.entra(&mut i, utente, ferma)? {
        let mut e = tf("{0} ha rifiutato l'accesso: {1}", &[&host, &testo]);
        e.push(' ');
        e.push_str(&accesso.consiglio());
        return Err(Errore::valore(e).into());
    }
    Ok(i)
}

fn utente_valido(utente: &str) -> Esito<&str> {
    let utente = utente.trim();
    if utente.is_empty() || utente.chars().count() > 200 || utente.chars().any(char::is_control) {
        return Err(Errore::valore(t("Scrivi l'indirizzo e-mail completo.")));
    }
    Ok(utente)
}

/// Collega una casella di Gmail o Outlook col login nel browser, anche con un dominio proprio.
pub fn collega_dal_browser(f: &'static Fornitore, utente: &str, ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Account> {
    let utente = utente_valido(utente)?;
    if dominio(utente).is_none() {
        return Err(Errore::valore(t("Scrivi l'indirizzo e-mail completo.")));
    }
    let accesso = Accesso::dal_browser(f, utente, ferma, apri)?;
    prova_e_salva(utente, accesso::server(f).to_string(), PORTA, accesso, ferma)
}

/// Collega una casella con la password.
pub fn collega(utente: &str, server: &str, password: &str, ferma: &Ferma) -> Esito<Account> {
    let utente = utente_valido(utente)?;
    let (host, porta) = server_con_password(server)?;
    // Google mostra la password per le app in quattro gruppi: gli spazi non ne fanno parte
    let password = zeroize::Zeroizing::new(if host == "imap.gmail.com" { password.replace(' ', "") } else { password.to_string() });
    if password.is_empty() {
        return Err(Errore::valore(t("Serve la password.")));
    }
    prova_e_salva(utente, host, porta, Accesso::Password(password), ferma)
}

/// Prova l'accesso e l'elenco delle cartelle, poi salva l'account. Password e token stanno fra le
/// chiavi (cifrate su Windows, leggibili solo dall'utente altrove).
fn prova_e_salva(utente: &str, host: String, porta: u16, mut accesso: Accesso, ferma: &Ferma) -> Esito<Account> {
    let mut prova = || -> imap::Fatto<()> {
        let mut i = entra(&host, porta, utente, &mut accesso, ferma)?;
        i.cartelle()?;
        i.esci();
        Ok(())
    };
    prova().map_err(|g| match g {
        Guasto::Rete => non_raggiungibile(&host),
        Guasto::Altro(e) => e,
    })?;
    let a = Account {
        id: format!("posta|{host}|{}", utente.to_lowercase()),
        servizio: Servizio::Posta,
        nome: utente.to_string(),
        indirizzo: if porta == PORTA { host } else { format!("{host}:{porta}") },
        utente: utente.to_string(),
        ultima_ok: 0,
        errore: String::new(),
    };
    crate::spotify::chiavi::salva(&super::chiave(&a.id), &accesso.da_salvare())?;
    metti_account(a.clone())?;
    Ok(a)
}

/// Un messaggio gia' copiato: una riga di `messaggi.jsonl`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Riga {
    /// la cartella sul server, col suo nome grezzo
    c: String,
    /// UIDVALIDITY: se cambia, i numeri della cartella non valgono piu'
    v: u64,
    u: u32,
    /// dove sta, relativo alla copia, con `/`; vuoto = c'era gia' in un'altra cartella
    #[serde(default)]
    dove: String,
    #[serde(default)]
    sha: String,
    #[serde(default)]
    gm: u64,
    #[serde(default)]
    data: i64,
    #[serde(default)]
    da: String,
    #[serde(default)]
    oggetto: String,
    #[serde(default)]
    allegati: usize,
    /// quanto e' grande `mail.eml`: se non torna, il messaggio si riprende
    #[serde(default)]
    byte: Option<u64>,
}

/// Com'e' andata.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EsitoPosta {
    pub nuovi: usize,
    pub gia: usize,
    /// gia' copiati che il server ha solo rinumerato (compresi in `gia`)
    rinumerati: usize,
    pub allegati: usize,
    /// messaggi elencati ma non dati dal server
    pub mancanti: usize,
    /// messaggi oltre [`imap::MESSAGGIO_MASSIMO`]: non si chiedono nemmeno
    pub grandi: usize,
    /// allegati non scritti a parte (sono comunque dentro `mail.eml`)
    pub allegati_persi: usize,
    /// messaggi arrivati ma non scritti, col primo motivo
    pub errori: usize,
    pub motivo: String,
    /// cartelle che il server non ha aperto, o ha elencato solo in parte
    pub saltate: Vec<String>,
}

impl EsitoPosta {
    /// Quanti messaggi della casella non sono nella copia.
    fn fuori(&self) -> usize {
        self.mancanti + self.grandi + self.errori
    }

    /// Manca qualcosa: chi svuotasse la casella adesso lo perderebbe.
    fn incompleta(&self) -> bool {
        self.fuori() > 0 || !self.saltate.is_empty()
    }
}

/// Il nome di una cartella per il registro. I server vecchi mandano byte che non sono UTF-8: due
/// nomi diversi non devono diventare lo stesso.
fn chiave_di(grezzo: &[u8]) -> String {
    match std::str::from_utf8(grezzo) {
        Ok(s) => s.to_string(),
        Err(_) => format!("\u{1}{}", grezzo.iter().map(|b| format!("{b:02x}")).collect::<String>()),
    }
}

/// La cartella che si sta copiando.
struct Qui<'q> {
    chiave: &'q str,
    validita: u64,
    /// dove finiscono i messaggi, relativo alla copia
    dove: &'q str,
    doppia: bool,
}

struct Copia<'a> {
    radice: PathBuf,
    registro: fs::File,
    righe: Vec<Riga>,
    /// (cartella, validita, uid)
    /// -> vero se e' arrivato con questa copia
    visti: HashMap<(String, u64, u32), bool>,
    /// (cartella, impronta) -> indice della riga: serve quando il server rinumera la cartella
    impronte: HashMap<(String, String), usize>,
    /// copiati, ma il loro `mail.eml` non c'e' piu' o non e' intero
    rovinati: HashMap<(String, u64, u32), Riga>,
    /// cartella del server -> cartella della copia, e quelle gia' prese (in minuscolo: per Windows
    /// e macOS «Lavoro» e «lavoro» sono la stessa)
    cartelle: HashMap<String, String>,
    prese: HashSet<String>,
    /// messaggi da chiedere uno alla volta, e quante volte ognuno ha fatto cadere la rete
    sospetti: HashMap<(String, u64, u32), u32>,
    /// quante volte di fila la rete e' caduta aprendo una cartella
    cartelle_cadute: HashMap<String, u32>,
    /// numeri di Gmail e impronte di tutto cio' che e' salvato, per le raccolte di doppioni
    gm: HashSet<u64>,
    tutte: HashSet<String>,
    esito: EsitoPosta,
    ferma: &'a Ferma,
    avanza: &'a dyn Fn(&str),
    ultimo: Instant,
    fatti: usize,
    totale: usize,
}

const DATI: &str = ".organizer";
const INDICE: &str = "indice.html";

impl<'a> Copia<'a> {
    fn apri(radice: PathBuf, ferma: &'a Ferma, avanza: &'a dyn Fn(&str)) -> Esito<Self> {
        let dati = radice.join(DATI);
        fs::create_dir_all(&dati)?;
        // i resti di una copia interrotta: solo i nostri provvisori
        for v in fs::read_dir(&dati)?.flatten() {
            if v.file_name().to_string_lossy().starts_with("parziale_") {
                let _ = if v.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(v.path()) } else { fs::remove_file(v.path()) };
            }
        }
        let f = dati.join("messaggi.jsonl");
        let vecchio = match fs::read(&f) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut registro = fs::OpenOptions::new().create(true).append(true).open(&f)?;
        if vecchio.last().is_some_and(|&b| b != b'\n') {
            registro.write_all(b"\n")?; // l'ultima riga era rimasta a meta'
        }
        let mut c = Copia {
            radice,
            registro,
            righe: Vec::new(),
            visti: HashMap::new(),
            impronte: HashMap::new(),
            rovinati: HashMap::new(),
            cartelle: HashMap::new(),
            prese: HashSet::new(),
            sospetti: HashMap::new(),
            cartelle_cadute: HashMap::new(),
            gm: HashSet::new(),
            tutte: HashSet::new(),
            esito: EsitoPosta::default(),
            ferma,
            avanza,
            ultimo: Instant::now(),
            fatti: 0,
            totale: 0,
        };
        let mut richiami = Vec::new();
        for r in String::from_utf8_lossy(&vecchio).lines().filter_map(|l| serde_json::from_str::<Riga>(l).ok()) {
            if r.dove.is_empty() {
                richiami.push(r);
                continue;
            }
            let Some(p) = dentro(&r.dove) else { continue };
            if let Some((su, _)) = r.dove.rsplit_once('/') {
                c.prese.insert(uguale(su));
                c.cartelle.entry(r.c.clone()).or_insert_with(|| su.to_string());
            }
            // tolto a mano, messo in quarantena, vuoto dopo un salto di corrente: si riprende
            let p = c.radice.join(p);
            let misura = fs::metadata(p.join("mail.eml")).ok().filter(fs::Metadata::is_file).map(|m| m.len());
            if misura.is_some_and(|n| r.byte.map_or(n > 0, |b| b == n)) {
                c.rovinati.remove(&(r.c.clone(), r.v, r.u));
                c.ricorda(r, false);
            } else if p.is_dir() {
                c.rovinati.insert((r.c.clone(), r.v, r.u), r);
            }
        }
        // «c'e' gia' altrove» vale solo finche' l'altro c'e' davvero
        for r in richiami {
            if (r.gm != 0 && c.gm.contains(&r.gm)) || c.tutte.contains(&r.sha) {
                c.ricorda(r, false);
            }
        }
        Ok(c)
    }

    fn ricorda(&mut self, r: Riga, nuovo: bool) {
        self.visti.insert((r.c.clone(), r.v, r.u), nuovo);
        if !r.dove.is_empty() {
            self.impronte.insert((r.c.clone(), r.sha.clone()), self.righe.len());
            self.tutte.insert(r.sha.clone());
            if r.gm != 0 {
                self.gm.insert(r.gm);
            }
        }
        self.righe.push(r);
    }

    fn segna(&mut self, r: Riga) -> Esito<()> {
        let mut testo = serde_json::to_vec(&r).map_err(|e| Errore::esecuzione(e.to_string()))?;
        testo.push(b'\n');
        self.registro.write_all(&testo)?;
        self.ricorda(r, true);
        Ok(())
    }

    fn di(&mut self, testo: &str, subito: bool) {
        if subito || self.ultimo.elapsed() > Duration::from_millis(200) {
            self.ultimo = Instant::now();
            (self.avanza)(testo);
        }
    }

    /// Quanto si e' andati avanti: se cresce, una caduta della rete non e' come quella di prima.
    fn passi(&self) -> usize {
        let troppe = |n: &&u32| **n >= CADUTE_UGUALI;
        self.righe.len() + self.sospetti.values().filter(troppe).count() + self.cartelle_cadute.values().filter(troppe).count()
    }

    /// La cartella della copia per una cartella del server: sempre la stessa, e di nessun'altra.
    fn cartella_di(&mut self, c: &Cartella) -> String {
        let chiave = chiave_di(&c.grezzo);
        if let Some(d) = self.cartelle.get(&chiave) {
            return d.clone();
        }
        let unisci = |tetto: usize| c.parti.iter().map(|p| nome_corto(p, tetto)).collect::<Vec<_>>().join("/");
        let mut base = unisci(40);
        if base.is_empty() {
            base = nome_corto("", 40);
        }
        if base.chars().count() > 90 {
            base = unisci((90 / c.parti.len().max(1)).clamp(8, 40));
        }
        // i nomi che servono a noi: l'indice e i dati della copia
        let nostro = |s: &str| s.rsplit('/').next() == Some(INDICE) || s.split('/').next() == Some(DATI);
        let mut dove = base.clone();
        let mut n = 2;
        while nostro(&dove.to_lowercase()) || !self.prese.insert(uguale(&dove)) {
            dove = format!("{base} ({n})");
            n += 1;
        }
        self.cartelle.insert(chiave, dove.clone());
        dove
    }

    /// Apre una cartella e ne legge l'elenco (vuoto il motivo se si salta). Se la rete ci cade sopra piu' volte di fila si salta.
    fn guarda(&mut self, i: &mut Imap<'_>, c: &Cartella) -> imap::Fatto<Result<Elenco, String>> {
        let chiave = chiave_di(&c.grezzo);
        if self.cartelle_cadute.get(&chiave).is_some_and(|&n| n >= CADUTE_UGUALI) {
            return Ok(Err(String::new()));
        }
        let r = (|| match i.guarda(c)? {
            Ok(a) => Ok(i.elenco(a.quanti)?.map(|(v, intero)| (a.validita, v, intero))),
            Err(e) => Ok(Err(e)),
        })();
        match r {
            Err(Guasto::Rete) => *self.cartelle_cadute.entry(chiave).or_default() += 1,
            _ => {
                self.cartelle_cadute.remove(&chiave);
            }
        }
        r
    }

    /// C'e' posto per altri `serve` byte?
    fn posto_per(&self, serve: u64) -> Esito<()> {
        let serve = serve.saturating_add(MARGINE);
        let libero = crate::archivi::spazio_libero(&self.radice).unwrap_or(u64::MAX);
        if libero >= serve {
            return Ok(());
        }
        let m = |b: u64| crate::analisi::misura(b as f64);
        Err(Errore::valore(tf("Non c'è posto per la copia: servono circa {0}, liberi {1}. Scegli un altro disco per le copie.", &[&m(serve), &m(libero)])))
    }

    /// Un giro intero: elenco di tutto, controllo del posto, poi i messaggi che mancano.
    fn giro(&mut self, host: &str, porta: u16, utente: &str, accesso: &mut Accesso) -> imap::Fatto<()> {
        let mut i = entra(host, porta, utente, accesso, self.ferma)?;
        let cartelle = i.cartelle()?;
        let mut lavoro: Vec<(Cartella, u64, Vec<Voce>)> = Vec::new();
        // dopo una caduta si ricomincia l'elenco: questi conti si rifanno da capo
        self.esito = EsitoPosta { nuovi: self.esito.nuovi, allegati: self.esito.allegati, gia: self.esito.rinumerati, rinumerati: self.esito.rinumerati, ..Default::default() };
        let mut byte = 0u64;
        let mut gm: HashSet<u64> = HashSet::new();
        let rinumerate: HashSet<(String, u64)> = self.righe.iter().map(|r| (r.c.clone(), r.v)).collect();
        for (n, c) in cartelle.iter().enumerate() {
            let nome = pulito(c.parti.join("/").as_bytes(), 60);
            self.di(&tf("Guardo la cartella {0} di {1}: {2}", &[&(n + 1), &cartelle.len(), &nome]), false);
            let Ok((validita, mut voci, intero)) = self.guarda(&mut i, c)? else {
                self.esito.saltate.push(nome);
                continue;
            };
            if !intero {
                self.esito.saltate.push(nome); // quelli elencati si prendono lo stesso
            }
            let chiave = chiave_di(&c.grezzo);
            let mut gia = 0;
            voci.retain(|v| match self.visti.get(&(chiave.clone(), validita, v.uid)) {
                Some(nuovo) => {
                    gia += usize::from(!nuovo && !c.doppia);
                    false
                }
                None => true,
            });
            self.esito.gia += gia;
            let prima = voci.len();
            voci.retain(|v| v.byte <= imap::MESSAGGIO_MASSIMO);
            self.esito.grandi += prima - voci.len();
            let prima = voci.len();
            voci.retain(|v| self.sospetti.get(&(chiave.clone(), validita, v.uid)).is_none_or(|&n| n < CADUTE_UGUALI));
            self.esito.mancanti += prima - voci.len();
            // Nelle raccolte di Gmail occupano posto solo i messaggi archiviati, che non stanno
            // altrove; una cartella rinumerata di solito e' gia' tutta qui. Per tutto quello che
            // non si puo' sapere prima, il posto si riguarda durante la copia.
            let rinumerata = rinumerate.iter().any(|(k, v)| *k == chiave && *v != validita);
            for v in &voci {
                let nuovo = if c.doppia { v.gm != 0 && !self.gm.contains(&v.gm) && !gm.contains(&v.gm) } else { !rinumerata };
                if nuovo {
                    byte = byte.saturating_add(v.byte);
                }
                gm.insert(v.gm);
            }
            if !voci.is_empty() {
                lavoro.push((c.clone(), validita, voci));
            }
        }
        // ogni messaggio sta due volte: completo e aperto (testo e allegati)
        if byte > 0 {
            self.posto_per(byte.saturating_mul(2))?;
        }
        self.totale = self.fatti + lavoro.iter().map(|(_, _, v)| v.len()).sum::<usize>();
        for (c, validita, voci) in lavoro {
            self.una_cartella(&mut i, &c, validita, voci)?;
        }
        i.esci();
        Ok(())
    }

    fn una_cartella(&mut self, i: &mut Imap<'_>, c: &Cartella, validita: u64, mut voci: Vec<Voce>) -> imap::Fatto<()> {
        let chiave = chiave_di(&c.grezzo);
        let nome = pulito(c.parti.join("/").as_bytes(), 60);
        if c.doppia {
            // Gmail da' a ogni messaggio un numero unico: i doppioni non si scaricano nemmeno
            let (gia, nuove): (Vec<Voce>, Vec<Voce>) = voci.into_iter().partition(|v| v.gm != 0 && self.gm.contains(&v.gm));
            for v in gia {
                self.segna(Riga { c: chiave.clone(), v: validita, u: v.uid, gm: v.gm, ..Default::default() })?;
                self.fatti += 1;
            }
            voci = nuove;
        }
        if voci.is_empty() {
            return Ok(());
        }
        match i.guarda(c)? {
            Ok(a) if a.validita == validita => {}
            // rinumerata o sparita fra l'elenco e adesso: la prende la prossima copia
            _ => {
                self.esito.saltate.push(nome);
                self.fatti += voci.len();
                return Ok(());
            }
        }
        let dove = self.cartella_di(c);
        let qui = Qui { chiave: &chiave, validita, dove: &dove, doppia: c.doppia };
        let mut da = 0;
        while da < voci.len() {
            let mut a = da;
            let mut peso = 0u64;
            let da_solo = |v: &Voce| self.sospetti.contains_key(&(chiave.clone(), validita, v.uid));
            while a < voci.len() && a - da < INSIEME && (a == da || peso.saturating_add(voci[a].byte) <= INSIEME_BYTE && !da_solo(&voci[a]) && !da_solo(&voci[da])) {
                peso = peso.saturating_add(voci[a].byte);
                a += 1;
            }
            let gruppo = &voci[da..a];
            da = a;
            self.posto_per(peso.saturating_mul(2))?;
            self.di(&tf("Copio la posta: {0} di {1} messaggi, cartella «{2}»", &[&self.fatti, &self.totale, &nome]), false);
            let mut presi: HashSet<u32> = HashSet::new();
            let uid: Vec<u32> = gruppo.iter().map(|v| v.uid).collect();
            let r = self.chiedi(i, &uid, gruppo, &qui, &mut presi)?;
            if r.is_err() && uid.len() > 1 {
                // uno rovinato sul server fa rifiutare tutto il gruppo: uno alla volta
                for u in uid.iter().filter(|u| !presi.contains(u)).copied().collect::<Vec<_>>() {
                    let _ = self.chiedi(i, &[u], gruppo, &qui, &mut presi)?;
                }
            }
            self.esito.mancanti += gruppo.iter().filter(|v| !presi.contains(&v.uid)).count();
            self.fatti += gruppo.len();
        }
        Ok(())
    }

    /// Chiede dei messaggi. Se la rete cade si segna chi mancava: la volta dopo si chiedono da
    /// soli, e chi la fa cadere ancora si salta. Un messaggio rotto sul server non deve fermare
    /// per sempre tutto quello che viene dopo.
    fn chiedi(&mut self, i: &mut Imap<'_>, uid: &[u32], gruppo: &[Voce], qui: &Qui<'_>, presi: &mut HashSet<u32>) -> imap::Fatto<Result<(), String>> {
        let r = self.prendi(i, uid, gruppo, qui, presi);
        if matches!(r, Err(Guasto::Rete)) {
            for u in uid.iter().filter(|u| !presi.contains(u)) {
                let n = self.sospetti.entry((qui.chiave.to_string(), qui.validita, *u)).or_default();
                *n += u32::from(uid.len() == 1);
            }
        }
        r
    }

    fn prendi(&mut self, i: &mut Imap<'_>, uid: &[u32], gruppo: &[Voce], qui: &Qui<'_>, presi: &mut HashSet<u32>) -> imap::Fatto<Result<(), String>> {
        i.messaggi(uid, &mut |u, grezzo| {
            let Some(voce) = gruppo.iter().find(|v| v.uid == u) else { return Ok(()) };
            if !presi.insert(u) {
                return Ok(());
            }
            let sha: String = Sha256::digest(grezzo).iter().map(|b| format!("{b:02x}")).collect();
            let base = Riga { c: qui.chiave.to_string(), v: qui.validita, u, gm: voce.gm, sha: sha.clone(), ..Default::default() };
            if qui.doppia && self.tutte.contains(&sha) {
                return Ok(self.segna(base)?);
            }
            // la cartella e' stata rinumerata: il messaggio c'e' gia', cambia solo il numero
            if let Some(vecchia) = self.impronte.get(&(qui.chiave.to_string(), sha)).and_then(|&n| self.righe.get(n)).filter(|r| r.v != qui.validita) {
                let nuova = Riga { v: qui.validita, u, ..vecchia.clone() };
                self.esito.gia += 1;
                self.esito.rinumerati += 1;
                return Ok(self.segna(nuova)?);
            }
            let rotto = self.rovinati.get(&(qui.chiave.to_string(), qui.validita, u)).filter(|r| r.sha == base.sha).cloned();
            let scritto = match rotto {
                // la cartella c'e' ancora: si rimette solo il file completo, senza farne un'altra
                Some(r) => self.rimetti(&r.dove, grezzo).map(|()| (r, 0)),
                None => self.scrivi(qui.dove, grezzo, voce.arrivo),
            };
            match scritto {
                Ok((r, persi)) => {
                    self.esito.nuovi += 1;
                    self.esito.allegati += r.allegati;
                    self.esito.allegati_persi += persi;
                    self.segna(Riga { c: base.c, v: base.v, u, gm: base.gm, sha: base.sha, byte: Some(grezzo.len() as u64), ..r })?;
                }
                Err(e) => {
                    if pieno(&e) || !self.radice.is_dir() {
                        return Err(e.into());
                    }
                    self.esito.errori += 1;
                    if self.esito.motivo.is_empty() {
                        self.esito.motivo = e.to_string();
                    }
                }
            }
            Ok(())
        })
    }

    /// Rimette `mail.eml` in un messaggio gia' copiato che l'ha perso.
    fn rimetti(&self, dove: &str, grezzo: &[u8]) -> Esito<()> {
        let Some(p) = dentro(dove) else { return Err(Errore::esecuzione("percorso")) };
        let tmp = self.radice.join(DATI).join(format!("parziale_{}.eml", crate::sicuro::esadecimale(12)));
        let esito = scrivi_sicuro(&tmp, grezzo).and_then(|()| Ok(sposta(&tmp, &self.radice.join(p).join("mail.eml"))?));
        if esito.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        esito
    }

    /// Scrive un messaggio nella sua cartella; torna anche quanti allegati non si sono scritti.
    fn scrivi(&self, cartella: &str, grezzo: &[u8], arrivo: i64) -> Esito<(Riga, usize)> {
        // un messaggio che fa cadere il lettore non ferma la copia: resta il file completo
        let mut l = std::panic::catch_unwind(|| messaggio::leggi(grezzo, arrivo)).unwrap_or_else(|_| messaggio::Letto { data: arrivo, ..Default::default() });
        let tmp = self.radice.join(DATI).join(format!("parziale_{}", crate::sicuro::esadecimale(12)));
        let nome_allegati = nome_corto(&t("allegati"), 30);
        let esito = (|| -> Esito<(Riga, usize)> {
            let dove = self.posto(cartella, &l)?;
            fs::create_dir_all(&tmp)?;
            scrivi_sicuro(&tmp.join("mail.eml"), grezzo)?;
            let mut persi = 0;
            if !l.allegati.is_empty() {
                let resta = PERCORSO.saturating_sub(lungo(&self.radice.join(&dove).join(&nome_allegati)) + 1);
                messaggio::accorcia(&mut l.allegati, resta.clamp(24, 90));
                let d = tmp.join(&nome_allegati);
                fs::create_dir(&d)?;
                let mut scritti = Vec::with_capacity(l.allegati.len());
                for (n, (nome, dati)) in std::mem::take(&mut l.allegati).into_iter().enumerate() {
                    // un nome che il disco non vuole, o un file che l'antivirus blocca: il
                    // messaggio completo si salva lo stesso
                    let semplice = format!("{}_{}.bin", nome_corto(&t("allegato"), 20), n + 1);
                    let mut fatto = None;
                    for nome in [nome, semplice] {
                        let f = d.join(&nome);
                        match scrivi_nuovo(&f, &dati) {
                            Ok(()) => {
                                crate::sicuro::segna_da_fuori(&f);
                                fatto = Some(nome);
                                break;
                            }
                            // c'e' gia': e' un altro allegato, non si tocca
                            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                            Err(e) => {
                                let _ = fs::remove_file(&f);
                                let e = Errore::from(e);
                                if pieno(&e) || !d.is_dir() {
                                    return Err(e);
                                }
                            }
                        }
                    }
                    match fatto {
                        Some(nome) => scritti.push((nome, dati)),
                        None => persi += 1,
                    }
                }
                l.allegati = scritti;
            }
            fs::write(tmp.join("mail.html"), messaggio::in_html(&l, &nome_allegati))?;
            fs::write(tmp.join("mail.txt"), messaggio::in_testo(&l))?;
            sposta(&tmp, &self.radice.join(&dove))?;
            let r = Riga { dove, data: l.data, da: l.da.clone(), oggetto: l.oggetto.clone(), allegati: l.allegati.len(), ..Default::default() };
            Ok((r, persi))
        })();
        if esito.is_err() {
            let _ = fs::remove_dir_all(&tmp);
        }
        esito
    }

    /// Una cartella libera per il messaggio: «data ora mittente - oggetto».
    fn posto(&self, cartella: &str, l: &messaggio::Letto) -> Esito<String> {
        let quando = chrono::DateTime::from_timestamp(l.data, 0)
            .filter(|_| l.data > 0)
            .map_or_else(|| "0000-00-00 00.00".to_string(), |d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H.%M").to_string());
        // «Mario Rossi <mario@…>»: nel nome basta chi e'
        let chi = l.da.split(" <").next().unwrap_or("").trim_matches(['"', ' ']);
        let mut nome = quando;
        if !chi.is_empty() {
            nome.push(' ');
            nome.push_str(&nome_corto(chi, 25));
        }
        if !l.oggetto.is_empty() {
            nome.push_str(" - ");
            nome.push_str(&nome_corto(&l.oggetto, 50));
        }
        // resta posto per «/allegati/» e un nome leggibile
        let resta = PERCORSO.saturating_sub(lungo(&self.radice.join(cartella)) + 50).clamp(40, 95);
        let nome = crate::media::nome_sicuro(tagliato(&nome, resta, 200));
        fs::create_dir_all(self.radice.join(cartella))?;
        for n in 1..10_000 {
            let dove = if n == 1 { format!("{cartella}/{nome}") } else { format!("{cartella}/{nome} ({n})") };
            if !self.radice.join(&dove).exists() {
                return Ok(dove);
            }
        }
        Err(Errore::valore(t("Troppi messaggi con lo stesso nome.")))
    }

    /// Le pagine per sfogliare: una con le cartelle, una per cartella coi messaggi.
    fn pagine(&self, nome: &str) -> Esito<()> {
        let mut per: BTreeMap<&str, BTreeMap<&str, &Riga>> = BTreeMap::new();
        for r in &self.righe {
            if let Some((c, m)) = r.dove.rsplit_once('/') {
                per.entry(c).or_default().insert(m, r); // per nome: una cartella rinumerata non raddoppia
            }
        }
        let mut indice = format!("<h1>{}</h1>\n<table class=\"elenco\">", protetto(nome));
        for (c, messaggi) in &per {
            let Some(vera) = dentro(c) else { continue };
            let mut parti: Vec<&str> = c.split('/').collect();
            let su = "../".repeat(parti.len());
            parti.push(INDICE);
            indice.push_str(&format!("<tr><td><a href=\"{}\">{}</a></td><td class=\"stretto\">{}</td></tr>\n", collegamento(&parti), protetto(c), messaggi.len()));
            let mut righe: Vec<(&str, &Riga)> = messaggi.iter().map(|(m, r)| (*m, *r)).collect();
            righe.sort_by(|a, b| b.1.data.cmp(&a.1.data).then_with(|| a.0.cmp(b.0)));
            let mut p = format!(
                "<p class=\"nota\"><a href=\"{su}{INDICE}\">{}</a></p>\n<h1>{}</h1>\n<table class=\"elenco\"><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>\n",
                protetto(nome),
                protetto(c),
                protetto(&t("Data")),
                protetto(&t("Da")),
                protetto(&t("Oggetto")),
                protetto(&t("Allegati"))
            );
            for (m, r) in righe {
                let oggetto = if r.oggetto.is_empty() { t("(senza oggetto)") } else { r.oggetto.clone() };
                let quanti = if r.allegati > 0 { r.allegati.to_string() } else { String::new() };
                p.push_str(&format!(
                    "<tr><td class=\"stretto\">{}</td><td>{}</td><td><a href=\"{}\">{}</a></td><td>{quanti}</td></tr>\n",
                    data_leggibile(r.data),
                    protetto(&r.da),
                    collegamento(&[m, "mail.html"]),
                    protetto(&oggetto)
                ));
            }
            p.push_str("</table>");
            super::scrivi_atomico(&self.radice.join(vera).join(INDICE), pagina(c, &p).as_bytes())?;
        }
        indice.push_str("</table>");
        if self.esito.incompleta() {
            indice.push_str(&format!("\n<p class=\"nota\">{}</p>", protetto(&riassunto(nome, &self.esito))));
        }
        super::scrivi_atomico(&self.radice.join(INDICE), pagina(nome, &indice).as_bytes())
    }
}

fn pieno(e: &Errore) -> bool {
    e.tipo_io().is_some_and(|k| matches!(k, std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded))
}

/// Quanto e' lungo un percorso, contato come fa Windows.
fn lungo(p: &Path) -> usize {
    p.to_string_lossy().encode_utf16().count()
}

/// Scrive e aspetta che i dati siano sul disco: dopo un salto di corrente un file col nome giusto
/// e dentro il vuoto passerebbe per copiato.
fn scrivi_sicuro(f: &Path, dati: &[u8]) -> Esito<()> {
    let mut h = fs::File::create(f)?;
    h.write_all(dati)?;
    h.sync_all()?;
    Ok(())
}

/// Scrive un file che non c'e' ancora: mai sopra un altro, comunque il disco confronti i nomi.
fn scrivi_nuovo(f: &Path, dati: &[u8]) -> std::io::Result<()> {
    fs::File::create_new(f)?.write_all(dati)
}

/// Un percorso relativo letto dal registro: solo se resta dentro la copia.
fn dentro(p: &str) -> Option<&Path> {
    let p = Path::new(p);
    (!p.as_os_str().is_empty() && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))).then_some(p)
}

/// Rinomina la cartella pronta. Su Windows un antivirus puo' tenerla aperta un attimo.
fn sposta(da: &Path, a: &Path) -> std::io::Result<()> {
    let mut n = 0;
    loop {
        match fs::rename(da, a) {
            Err(e) if n < 20 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                n += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// Una cosa sola per volta sulla stessa casella, anche fra programmi diversi: dalla finestra, dal
/// telefono e dal terminale.
pub(super) fn blocco(id: &str) -> Esito<crate::backup::Blocco> {
    fs::create_dir_all(super::cartella())?;
    crate::backup::Blocco::prendi_nome(&super::cartella(), &format!("posta_{}.lock", crate::spotify::impronta(id)))?
        .ok_or_else(|| Errore::valore(t("Una copia di questa casella è già in corso.")))
}

/// Copia la casella: solo i messaggi che mancano. Se la rete cade riprende da dove era.
pub fn copia(id: &str, ferma: &Ferma, avanza: &dyn Fn(&str)) -> Esito<EsitoPosta> {
    let a = account_di(id, Servizio::Posta)?;
    let _blocco = blocco(id)?;
    let e = con_esito(&a, || {
        let mut accesso = Accesso::salvato(&a.id, &token(&a.id)?)?;
        let (host, porta) = server_valido(&a.indirizzo)?;
        let mut c = Copia::apri(cartella_account(&a)?, ferma, avanza)?;
        let mut cadute = 0;
        let fine = loop {
            let prima = c.passi();
            match c.giro(&host, porta, &a.utente, &mut accesso) {
                Ok(()) => break Ok(()),
                Err(Guasto::Altro(e)) => break Err(e),
                Err(Guasto::Rete) => {
                    cadute = if c.passi() > prima { 1 } else { cadute + 1 };
                    if cadute > CADUTE {
                        break Err(accesso.guasto().unwrap_or_else(|| non_raggiungibile(&host)));
                    }
                    c.di(&t("La connessione è caduta: riprovo…"), true);
                    for _ in 0..(1u32 << cadute) {
                        if !ferma.richiesto() {
                            super::dormi(Duration::from_secs(1));
                        }
                    }
                    if ferma.richiesto() {
                        break Err(Errore::Annullato);
                    }
                }
            }
        };
        // anche fermata a meta', quello che c'e' si sfoglia
        let pagine = c.pagine(&a.nome);
        fine?;
        pagine?;
        Ok(c.esito)
    })?;
    if e.incompleta() {
        // resta scritto sull'account: chi guarda dopo non deve credere di avere tutto
        let nota = tf("Copia incompleta: messaggi non copiati {0}, cartelle non lette {1}.", &[&e.fuori(), &e.saltate.len()]);
        super::segna_esito(&a.id, &Err(Errore::valore(nota)))?;
    }
    Ok(e)
}

/// Il riassunto per chi usa il programma.
pub fn riassunto(nome: &str, e: &EsitoPosta) -> String {
    let mut s = tf("Copia di «{0}» fatta: {1} messaggi nuovi, {2} già copiati, {3} allegati.", &[&nome, &e.nuovi, &e.gia, &e.allegati]);
    if e.mancanti > 0 {
        s.push(' ');
        s.push_str(&tf("Messaggi non dati dal server: {0}.", &[&e.mancanti]));
    }
    if e.grandi > 0 {
        s.push(' ');
        s.push_str(&tf("Messaggi più grandi di {0}, non copiati: {1}.", &[&crate::analisi::misura(imap::MESSAGGIO_MASSIMO as f64), &e.grandi]));
    }
    if e.allegati_persi > 0 {
        s.push(' ');
        s.push_str(&tf("Allegati non scritti a parte: {0} (sono dentro mail.eml).", &[&e.allegati_persi]));
    }
    if e.errori > 0 {
        s.push(' ');
        s.push_str(&tf("Messaggi non scritti: {0} ({1}).", &[&e.errori, &e.motivo]));
    }
    if !e.saltate.is_empty() {
        s.push(' ');
        s.push_str(&tf("Non lette: {0}.", &[&e.saltate.join(", ")]));
    }
    s
}

#[cfg(test)]
#[path = "prove.rs"]
mod prove;
