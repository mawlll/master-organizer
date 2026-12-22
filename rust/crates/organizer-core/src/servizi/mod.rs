// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Gruppo «Export», oltre a Spotify: copie da file scaricati a mano (Netflix, pacchetti GDPR,
//! Google Takeout) e da servizi con API ufficiale (server media di casa, Trakt, Tidal, YouTube).
//!
//! Piano e fatti verificati: `PIANO_EXPORT.md`. Solo lettura dai servizi; token cifrati come quelli
//! di Spotify; password mai salvate; nei CSV mai IP, user agent o nomi utente interni.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::ambiente::{self, cartella_dati};
use crate::base::{Errore, Esito};
use crate::lingua::{t, tf};

pub mod deezer;
pub mod tidal_app;
pub mod ytmusic;
pub mod file;
pub mod oauth;
pub mod plex;
pub mod posta;
pub mod server;
pub mod tidal;
pub mod trakt;
pub mod youtube;

/// I servizi con un account collegato.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Servizio {
    Jellyfin,
    Emby,
    Plex,
    Trakt,
    Tidal,
    Youtube,
    /// profilo pubblico, API pubblica senza login (fra i «non ufficiali»)
    Deezer,
    /// la raccolta di YouTube Music letta coi cookie del browser (fra i «non ufficiali»)
    YtMusic,
    /// Tidal con login a codice e API interna, senza app da sviluppatore (fra i «non ufficiali»)
    TidalApp,
    /// una casella di posta (IMAP, sola lettura)
    Posta,
}

impl Servizio {
    /// Il nome per chi usa il programma.
    pub fn nome(self) -> &'static str {
        match self {
            Servizio::Jellyfin => "Jellyfin",
            Servizio::Emby => "Emby",
            Servizio::Plex => "Plex",
            Servizio::Trakt => "Trakt",
            Servizio::Tidal => "Tidal",
            Servizio::Youtube => "YouTube",
            Servizio::Deezer => "Deezer",
            Servizio::YtMusic => "YouTube Music",
            Servizio::TidalApp => "Tidal Link",
            Servizio::Posta => "E-mail",
        }
    }

    /// Servizi letti senza un'API ufficiale con login: stanno nella sezione «Altri servizi».
    pub fn non_ufficiale(self) -> bool {
        matches!(self, Servizio::Deezer | Servizio::YtMusic | Servizio::TidalApp)
    }
}

/// Un account collegato. Mai un token o una password qui: il token sta cifrato fra le chiavi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// stabile: servizio, indirizzo e utente
    pub id: String,
    pub servizio: Servizio,
    /// il nome dell'utente sul servizio
    pub nome: String,
    /// l'indirizzo del server (server media di casa)
    #[serde(default)]
    pub indirizzo: String,
    /// l'id dell'utente sul servizio
    #[serde(default)]
    pub utente: String,
    /// l'ultima copia riuscita (unix), 0 = mai
    #[serde(default)]
    pub ultima_ok: i64,
    /// l'errore dell'ultima copia, vuoto se e' andata
    #[serde(default)]
    pub errore: String,
}

/// Le impostazioni del gruppo Export.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impostazioni {
    /// la cartella delle copie; vuota = `~/Copie Export`
    #[serde(default)]
    pub destinazione: String,
    #[serde(default)]
    pub account: Vec<Account>,
    /// il Client ID dell'app dell'utente per servizio (Tidal, YouTube, Trakt); mai i segreti
    #[serde(default)]
    pub client: std::collections::BTreeMap<String, String>,
}

impl Impostazioni {
    /// Un account per id o per impronta (24 cifre esadecimali, come nella riga di comando).
    pub fn account(&self, id: &str) -> Option<&Account> {
        self.account.iter().find(|a| a.id == id || crate::spotify::impronta(&a.id) == id)
    }

    /// La cartella delle copie.
    pub fn cartella_copie(&self) -> PathBuf {
        if self.destinazione.trim().is_empty() {
            ambiente::casa().join("Copie Export")
        } else {
            PathBuf::from(self.destinazione.trim())
        }
    }
}

/// La cartella dei dati del gruppo Export (impostazioni, chiavi).
pub fn cartella() -> PathBuf {
    cartella_dati().join("servizi")
}

fn file_impostazioni() -> PathBuf {
    cartella().join("servizi.json")
}

static SCRIVI: Mutex<()> = Mutex::new(());

/// Le impostazioni salvate; file assente = vuote; file rovinato = errore (mai sovrascritto).
pub fn carica() -> Esito<Impostazioni> {
    match fs::read_to_string(file_impostazioni()) {
        Ok(testo) => serde_json::from_str(&testo)
            .map_err(|_| Errore::valore(t("Le impostazioni dell'export sono rovinate: non le tocco."))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Impostazioni::default()),
        Err(e) => Err(e.into()),
    }
}

/// Rilegge, cambia e risalva in un colpo solo.
pub fn modifica<T>(cambia: impl FnOnce(&mut Impostazioni) -> Esito<T>) -> Esito<T> {
    let _g = SCRIVI.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut a = carica()?;
    let fuori = cambia(&mut a)?;
    let testo = serde_json::to_string_pretty(&a).map_err(|e| Errore::esecuzione(e.to_string()))?;
    scrivi_atomico(&file_impostazioni(), testo.as_bytes())?;
    Ok(fuori)
}

/// Scrive un file passando da un provvisorio accanto: chi legge vede il vecchio o il nuovo, mai
/// mezzo file.
pub fn scrivi_atomico(f: &Path, dati: &[u8]) -> Esito<()> {
    if let Some(su) = f.parent() {
        fs::create_dir_all(su)?;
    }
    let tmp = f.with_extension(format!("{}.tmp", crate::sicuro::esadecimale(8)));
    fs::write(&tmp, dati)?;
    if let Err(e) = fs::rename(&tmp, f) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Le attese finte dei collaudi (`p.innesta("servizi.dormi", ...)`).
pub type DormiFinto = std::sync::Arc<dyn Fn(std::time::Duration) + Send + Sync>;

fn dormi(d: std::time::Duration) {
    if let Some(finto) = crate::innesto!("servizi.dormi", DormiFinto) {
        return finto(d);
    }
    std::thread::sleep(d);
}

/// Una richiesta con i ritentativi (429 corti, 5xx e rete instabile tre volte). `Ok` = codice e
/// JSON (anche per 4xx: decide chi chiama); `Err` = fermato, rete spenta o servizio muto.
pub(crate) fn chiama(r: &crate::rete::Richiesta, servizio: &str, ferma: &crate::base::Ferma) -> Esito<(u16, serde_json::Value)> {
    use crate::rete::{Completa, ErroreRete};
    use serde_json::Value;
    let (mut lenti, mut guasti) = (0u32, 0u32);
    loop {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        match crate::rete::scarica_completa(r) {
            Ok(Completa { codice: 429, riprova_dopo, .. }) if lenti < 3 && riprova_dopo.unwrap_or(5) <= 60 => {
                lenti += 1;
                dormi(std::time::Duration::from_secs(riprova_dopo.unwrap_or(5).saturating_add(1)));
            }
            Ok(Completa { codice, .. }) if codice >= 500 && guasti < 3 => {
                guasti += 1;
                dormi(std::time::Duration::from_secs(3));
            }
            Ok(Completa { codice, corpo, .. }) => {
                let v = if corpo.is_empty() { Value::Null } else { serde_json::from_slice(&corpo).unwrap_or(Value::Null) };
                return Ok((codice, v));
            }
            // un rimando non seguito (nessuna richiesta segue i rimandi) e' una risposta, non un
            // guasto di rete: niente ritentativi, decide chi chiama (es. http che rimanda a https)
            Err(ErroreRete::Http(codice)) if (300..400).contains(&codice) => return Ok((codice, Value::Null)),
            Err(ErroreRete::SenzaRete) => return Err(Errore::valore(tf("Rete spenta: {0} non raggiungibile.", &[&servizio]))),
            Err(ErroreRete::TroppoGrande) => return Err(Errore::valore(tf("Risposta di {0} troppo grande.", &[&servizio]))),
            Err(_) if guasti < 3 => {
                guasti += 1;
                dormi(std::time::Duration::from_secs(2u64.pow(guasti)));
            }
            Err(_) => return Err(Errore::valore(tf("{0} non raggiungibile: controlla l'indirizzo e la connessione.", &[&servizio]))),
        }
    }
}

/// Giorni di storico tenuti per ogni account.
pub const GIORNI_STORICO: i64 = 90;

/// Salva una copia: i CSV in `<cartella>/ultimo/` (sostituiti) e uno zip datato in
/// `<cartella>/storico/`; gli zip piu' vecchi di [`GIORNI_STORICO`] si tolgono.
pub fn salva_copia(cartella: &Path, file: &[(String, Vec<u8>)]) -> Esito<PathBuf> {
    use std::io::Write;
    let ultimo = cartella.join("ultimo");
    fs::create_dir_all(&ultimo)?;
    for (nome, dati) in file {
        scrivi_atomico(&ultimo.join(nome), dati)?;
    }
    // le playlist o liste che non ci sono piu' escono da «ultimo» (restano negli zip)
    let tenuti: std::collections::HashSet<PathBuf> = file.iter().map(|(n, _)| ultimo.join(n)).collect();
    for sotto in ["playlist", "liste"] {
        let Ok(voci) = fs::read_dir(ultimo.join(sotto)) else { continue };
        for v in voci.flatten() {
            let p = v.path();
            let nostro = p.extension().is_some_and(|e| e == "csv") && v.file_type().is_ok_and(|t| t.is_file());
            if nostro && !tenuti.contains(&p) {
                let _ = fs::remove_file(&p);
            }
        }
    }
    let storico = cartella.join("storico");
    fs::create_dir_all(&storico)?;
    let adesso = chrono::Local::now();
    let mut zip = storico.join(format!("{}.zip", adesso.format("%Y-%m-%d_%H%M%S")));
    let mut n = 1;
    while zip.exists() {
        n += 1;
        zip = storico.join(format!("{}_{n}.zip", adesso.format("%Y-%m-%d_%H%M%S")));
    }
    let tmp = zip.with_extension("zip.tmp");
    let esito = (|| -> Esito<()> {
        let mut z = zip::ZipWriter::new(fs::File::create(&tmp)?);
        let opz = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (nome, dati) in file {
            z.start_file(nome.as_str(), opz).map_err(|e| Errore::esecuzione(e.to_string()))?;
            z.write_all(dati)?;
        }
        z.finish().map_err(|e| Errore::esecuzione(e.to_string()))?;
        fs::rename(&tmp, &zip)?;
        Ok(())
    })();
    if esito.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    esito?;
    let limite = adesso.timestamp() - GIORNI_STORICO * 86_400;
    for v in fs::read_dir(&storico)?.flatten() {
        let nome = v.file_name().to_string_lossy().into_owned();
        let data = nome.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let vecchio = data.and_then(|d| d.and_hms_opt(0, 0, 0)).is_some_and(|d| d.and_utc().timestamp() < limite);
        if nome.ends_with(".zip") && vecchio {
            let _ = fs::remove_file(v.path()); // solo i nostri zip datati
        }
    }
    Ok(zip)
}

/// La cartella delle copie di un account: `<servizio>_<nome>_<6 cifre dell'impronta>`.
pub fn cartella_account(a: &Account) -> Esito<PathBuf> {
    let base = carica()?.cartella_copie();
    let nome = crate::spotify::copia::cartella_profilo(&format!("{}_{}", a.servizio.nome(), a.nome), &a.id);
    Ok(base.join(nome.to_lowercase()))
}

/// Aggiunge o aggiorna un account (stesso id = stesso account).
pub fn metti_account(nuovo: Account) -> Esito<()> {
    modifica(|i| {
        match i.account.iter_mut().find(|a| a.id == nuovo.id) {
            Some(a) => {
                a.nome = nuovo.nome;
                a.utente = nuovo.utente;
                a.indirizzo = nuovo.indirizzo; // la posta: stesso server, porta nuova
                a.errore.clear();
            }
            None => i.account.push(nuovo),
        }
        Ok(())
    })
}

/// Un account nuovo dopo un login riuscito: salva il token di rinnovo cifrato e l'account.
pub(crate) fn nuovo_account(servizio: Servizio, utente: &str, nome: &str, rinnovo: &str) -> Esito<Account> {
    let utente: String = utente.chars().filter(|c| !c.is_control()).take(120).collect();
    if utente.is_empty() {
        return Err(Errore::valore(tf("{0} non ha detto chi e' l'utente.", &[&servizio.nome()])));
    }
    if rinnovo.is_empty() {
        return Err(Errore::valore(tf("{0} non ha dato il token di rinnovo.", &[&servizio.nome()])));
    }
    let nome: String = nome.chars().filter(|c| !c.is_control()).take(80).collect();
    let a = Account {
        id: format!("{}|{utente}", servizio.nome().to_lowercase()),
        servizio,
        nome: if nome.trim().is_empty() { utente.clone() } else { nome },
        indirizzo: String::new(),
        utente,
        ultima_ok: 0,
        errore: String::new(),
    };
    crate::spotify::chiavi::salva(&chiave(&a.id), rinnovo)?;
    metti_account(a.clone())?;
    Ok(a)
}

/// L'account di un servizio, per id o impronta.
pub(crate) fn account_di(id: &str, servizio: Servizio) -> Esito<Account> {
    let a = carica()?.account(id).cloned().ok_or_else(|| Errore::valore(t("Nessun account con questo id.")))?;
    if a.servizio != servizio {
        return Err(Errore::valore(tf("Questo account non e' di {0}.", &[&servizio.nome()])));
    }
    Ok(a)
}

/// Fa una copia di un account e ne ricorda l'esito.
pub(crate) fn con_esito<T>(a: &Account, copia: impl FnOnce() -> Esito<T>) -> Esito<T> {
    let esito = copia();
    let segno = match &esito {
        Ok(_) => Ok(()),
        Err(e) => Err(Errore::valore(e.to_string())),
    };
    segna_esito(&a.id, &segno)?;
    esito
}

/// Com'e' andata la copia di un account con playlist (Tidal, YouTube, Trakt).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EsitoCopia {
    /// per file: righe
    pub parti: Vec<(String, usize)>,
    pub zip: PathBuf,
    /// parti che il servizio non ha dato (le altre si')
    pub saltate: Vec<String>,
}

/// Lo stato di un account in una riga e se c'e' qualcosa da guardare (per il telefono).
pub fn stato_account(a: &Account) -> (String, bool) {
    let mut pezzi = vec![if a.ultima_ok > 0 { tf("ultima copia {0}", &[&crate::spotify::data(a.ultima_ok)]) } else { t("mai copiato") }];
    if !a.errore.is_empty() {
        pezzi.push(a.errore.clone());
    }
    (pezzi.join(" · "), !a.errore.is_empty())
}

/// Toglie da un testo l'indirizzo di un server di casa (intero, con la porta o solo il nome): al
/// telefono non deve arrivare nemmeno dentro un errore.
pub fn senza_indirizzo(testo: &str, indirizzo: &str) -> String {
    let i = indirizzo.trim();
    if i.is_empty() {
        return testo.to_string();
    }
    let senza_schema = i.split_once("://").map_or(i, |(_, r)| r).trim_end_matches('/');
    let host_porta = senza_schema.split('/').next().unwrap_or("");
    let host = host_porta.rsplit_once(':').filter(|(_, p)| p.bytes().all(|c| c.is_ascii_digit())).map_or(host_porta, |(h, _)| h);
    let mut fuori = testo.to_string();
    for pezzo in [i, senza_schema, host_porta, host] {
        if pezzo.len() >= 3 {
            fuori = fuori.replace(pezzo, "…");
        }
    }
    fuori
}

/// L'account con questo id corto (l'impronta che va al telefono).
pub fn per_impronta(imp: &str) -> Option<Account> {
    carica().ok()?.account.into_iter().find(|a| crate::spotify::impronta(&a.id) == imp)
}

/// Fa la copia di un account di qualunque servizio; torna un riassunto per chi usa il programma.
pub fn copia_account(id: &str, ferma: &crate::base::Ferma, avanza: &dyn Fn(&str)) -> Esito<String> {
    let a = carica()?.account(id).cloned().ok_or_else(|| Errore::valore(t("Nessun account con questo id.")))?;
    let riassunto = |e: EsitoCopia| {
        let parti: Vec<String> = e.parti.iter().map(|(f, n)| format!("{f} {n}")).collect();
        let mut s = tf("Copia di «{0}» fatta: {1}.", &[&a.nome, &parti.join(", ")]);
        if !e.saltate.is_empty() {
            s.push(' ');
            s.push_str(&tf("Non lette: {0}.", &[&e.saltate.join(", ")]));
        }
        s
    };
    Ok(match a.servizio {
        Servizio::Jellyfin | Servizio::Emby => {
            let e = server::copia(&a.id, ferma, avanza)?;
            tf("Copia di «{0}» fatta: {1} visti, {2} preferiti.", &[&a.nome, &e.visti, &e.preferiti])
        }
        Servizio::Plex => riassunto(plex::copia(&a.id, ferma, avanza)?),
        Servizio::Trakt => riassunto(trakt::copia(&a.id, ferma, avanza)?),
        Servizio::Tidal => riassunto(tidal::copia(&a.id, ferma, avanza)?),
        Servizio::Youtube => riassunto(youtube::copia(&a.id, ferma, avanza)?),
        Servizio::Deezer => riassunto(deezer::copia(&a.id, ferma, avanza)?),
        Servizio::YtMusic => riassunto(ytmusic::copia(&a.id, ferma, avanza)?),
        Servizio::TidalApp => riassunto(tidal_app::copia(&a.id, ferma, avanza)?),
        Servizio::Posta => posta::riassunto(&a.nome, &posta::copia(&a.id, ferma, avanza)?),
    })
}

/// Il servizio dal nome scritto dall'utente (minuscole, «youtube» o «yt»).
pub fn servizio_di(nome: &str) -> Option<Servizio> {
    Some(match nome.trim().to_lowercase().as_str() {
        "jellyfin" => Servizio::Jellyfin,
        "emby" => Servizio::Emby,
        "plex" => Servizio::Plex,
        "trakt" => Servizio::Trakt,
        "tidal" => Servizio::Tidal,
        "youtube" | "yt" => Servizio::Youtube,
        "deezer" => Servizio::Deezer,
        "ytmusic" | "youtube music" => Servizio::YtMusic,
        "tidalapp" | "tidal-app" => Servizio::TidalApp,
        "posta" | "email" | "e-mail" | "imap" => Servizio::Posta,
        _ => return None,
    })
}

/// Il nome di file di una playlist, unico nella copia.
pub(crate) fn nome_playlist(nome: &str, usati: &mut std::collections::HashSet<String>) -> String {
    format!("playlist/{}", crate::spotify::copia::nome_file(nome, usati, ".csv"))
}

/// Ricorda com'e' andata l'ultima copia.
pub fn segna_esito(id: &str, esito: &Esito<()>) -> Esito<()> {
    modifica(|i| {
        if let Some(a) = i.account.iter_mut().find(|a| a.id == id) {
            match esito {
                Ok(()) => {
                    a.ultima_ok = chrono::Utc::now().timestamp();
                    a.errore.clear();
                }
                Err(e) => a.errore = e.to_string().chars().take(300).collect(),
            }
        }
        Ok(())
    })
}

/// Scollega: toglie il token e l'account. Le copie gia' fatte restano.
pub fn scollega(id: &str) -> Esito<bool> {
    // una copia di posta puo' durare ore: scollegata a meta' continuerebbe a leggere la casella
    let posta = carica()?.account.into_iter().find(|a| a.servizio == Servizio::Posta && (a.id == id || crate::spotify::impronta(&a.id) == id));
    let _blocco = match &posta {
        Some(a) => Some(posta::blocco(&a.id)?),
        None => None,
    };
    modifica(|i| {
        let Some(pos) = i.account.iter().position(|a| a.id == id || crate::spotify::impronta(&a.id) == id) else {
            return Ok(false);
        };
        let a = i.account.remove(pos);
        crate::spotify::chiavi::togli(&chiave(&a.id))?;
        Ok(true)
    })
}

/// Il nome del token fra le chiavi cifrate (separato da quelli di Spotify).
pub(crate) fn chiave(id: &str) -> String {
    format!("servizi|{id}")
}

/// Il token cambiato dal servizio: si salva solo sopra quello di partenza (vedi `chiavi::cambia`).
pub(crate) fn cambia_token(id: &str, prima: &str, nuovo: &str) -> Esito<()> {
    token(id)?; // tolto: l'errore giusto per questi servizi
    crate::spotify::chiavi::cambia(&chiave(id), prima, nuovo)
}

/// Il token salvato di un account; assente = va rifatto il collegamento.
pub(crate) fn token(id: &str) -> Esito<zeroize::Zeroizing<String>> {
    crate::spotify::chiavi::leggi(&chiave(id)).map_err(|_| Errore::valore(t("Accesso mancante: collega di nuovo l'account.")))
}

#[cfg(test)]
#[path = "prove.rs"]
mod prove;
