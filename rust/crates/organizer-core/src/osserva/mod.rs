// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cartella osservata: guarda una cartella (es. Download) e propone, o fa da solo se l'utente lo
//! sceglie, lo smistamento dei file NUOVI. Un file è pronto solo quando è stabile: stessa
//! dimensione e data per `stabile_s` secondi, non è un file temporaneo di un download in corso e
//! non è aperto da un altro programma. All'avvio i file già presenti non contano (baseline), nemmeno
//! se poi si modificano o cambiano nome, salvo che dalla finestra si risponda «Sì» alla domanda su di
//! loro. Non sono arrivi neanche i file rimessi a posto da un annullamento, e quelli di un disco che si
//! monta dopo.
//! Nessuna cancellazione: si sposta con registro (annullabile). [`passo`] non tocca niente: stesso
//! codice per finestra, riga di comando e collaudi.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::base::{Errore, Esito, nome, suffisso_minuscolo};
use crate::lingua::tf;
use crate::sicuro::rimessi::{Firma, Rimessi, firma};
use crate::sicuro::{assoluto, collegamento, nome_storto};
use crate::sposta::{self, Mossa};

mod montaggio;
#[cfg(test)]
mod prove;

pub use montaggio::MontaggioFinto;
use montaggio::{Cambio, cambio, montaggio, posto};

/// Estensioni dei download ancora in corso.
pub const TEMPORANEI: &[&str] =
    &[".part", ".crdownload", ".tmp", ".download", ".opdownload", ".partial", ".temp", ".!ut", ".aria2"];
/// Le regole di smistamento.
pub const REGOLE: &[&str] = &["estensione", "az", "raccogli", "data"];

/// Quello che si ricorda di un file visto (lo stesso JSON di Python).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visto {
    /// (byte, data di modifica in nanosecondi)
    pub firma: Firma,
    /// quando la firma è stata vista così la prima volta (secondi)
    pub visto: f64,
    /// già presente all'avvio, o rimesso a posto da un annullamento: non si propone mai
    pub gia: bool,
    /// uno «già presente» che adesso non c'è: da quando
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manca: Option<f64>,
    /// manca da abbastanza letture: se torna un file diverso con quel nome, è un altro
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sparito: bool,
    /// si è scelto di lasciarlo dov'è: non si ripropone finché non cambia
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lasciato: bool,
}

impl Visto {
    fn nuovo(firma: Firma, visto: f64, gia: bool) -> Self {
        Visto { firma, visto, gia, manca: None, sparito: false, lasciato: false }
    }
}

/// La firma di un file «già presente» che alla prima lettura non si leggeva.
const SENZA_FIRMA: Firma = (u64::MAX, 0);

/// Tanti programmi salvano togliendo il file e rimettendone uno nuovo: uno «già presente» è sparito solo
/// se manca a due letture, distanti almeno così (secondi).
const SPARITO_S: f64 = 10.0;
/// Uno sparito si ricorda ancora per un po': se torna uguale (ripreso dal Cestino del sistema, un disco
/// dietro la cartella che va e viene) non è un arrivo.
const RICORDO_S: f64 = 60.0 * 86_400.0;

/// Una riga dei file rimessi si scrive prima di muovere il file: uno grosso, o l'ultimo di tanti, può
/// comparire molto dopo.
const RIMESSO_S: f64 = 86_400.0;
/// Lo stesso, quando si guarda solo il nome perché il file nel frattempo è cambiato.
const RIMESSO_CAMBIATO_S: f64 = 60.0;

type Visti = HashMap<String, Visto>;

/// Quello che si sa di una cartella osservata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stato {
    /// percorso del file -> quello che se ne ricorda
    #[serde(flatten)]
    pub file: Visti,
    /// il suo disco all'ultima lettura (vedi [`montaggio`]); vuoto = non si sa
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub disco: String,
    /// il disco di prima, e quello che se ne sapeva: se torna, si riprende da lì
    #[serde(default, skip_serializing_if = "Option::is_none")]
    altro: Option<Box<(String, Visti)>>,
    /// l'ultima lettura riuscita (secondi); 0 = nessuna
    #[serde(default, skip_serializing_if = "mai")]
    letto: f64,
    /// quando si è accesa: gli annullamenti di prima non contano
    #[serde(default, skip_serializing_if = "mai")]
    acceso: f64,
    /// le estensioni guardate all'ultima lettura
    #[serde(default, skip_serializing_if = "Option::is_none")]
    estensioni: Option<Vec<String>>,
    /// staccato il suo disco, la cartella che si vede al suo posto: su che disco sta, se era vuota
    #[serde(default, skip_serializing_if = "String::is_empty")]
    vuota: String,
    /// il disco della destinazione l'ultima volta che si è spostato qualcosa
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verso: String,
    /// quanti file, all'ultima lettura, sono diventati «già presenti» perché il disco è un altro: da dire
    #[serde(skip)]
    pub messi_da_parte: usize,
}

fn mai(quando: &f64) -> bool {
    *quando == 0.0
}

impl Stato {
    /// Si riaccende sapendo solo su che dischi stavano la cartella e la destinazione.
    pub fn coi_dischi([disco, verso]: [String; 2]) -> Self {
        Stato { disco, verso, ..Default::default() }
    }

    /// Non si è ancora riusciti a leggere la cartella.
    pub fn mai_letto(&self) -> bool {
        mai(&self.letto)
    }

    /// I «già presenti» fra quelli che si guardano.
    pub fn gia_presenti(&self) -> Vec<PathBuf> {
        let est = self.estensioni.as_deref().unwrap_or_default();
        let gia = self.file.iter().filter(|(_, v)| v.gia && v.manca.is_none());
        gia.map(|(k, _)| PathBuf::from(k)).filter(|p| guardato(p, est)).collect()
    }

    /// Questi erano già arrivati, e aspettavano: non sono «già presenti». Tranne quelli che un annullamento ha
    /// rimesso dopo l'ora scritta accanto, la prima volta che si erano visti.
    pub fn riprendi<'a>(&mut self, file: impl IntoIterator<Item = (&'a Path, f64)>) {
        let file: Vec<(&Path, f64)> = file.into_iter().collect();
        let Some(dal) = file.iter().map(|f| f.1).reduce(f64::min) else { return };
        let rimessi = Rimessi::leggi(dal);
        for (p, visto) in file {
            if let Some(v) = self.file.get_mut(&p.display().to_string()) {
                v.gia = rimessi.contiene(p, v.firma, |_, quando| quando >= visto, sposta::stessa_cartella);
            }
        }
    }

    /// La stessa cartella si può scrivere in tanti modi: i percorsi diventano quelli di adesso.
    pub fn riporta(&mut self, cartella: &Path) {
        let giusti = |visti: &mut Visti| {
            let rifatti = visti.drain().map(|(k, v)| (cartella.join(nome(Path::new(&k))).display().to_string(), v));
            *visti = rifatti.collect::<Vec<_>>().into_iter().collect();
        };
        giusti(&mut self.file);
        if let Some(altro) = &mut self.altro {
            giusti(&mut altro.1);
        }
    }

    /// Adesso si guardano altre estensioni: i file che si vedevano senza guardarli non sono arrivi.
    fn altre_estensioni(&mut self, prima: &[String], ora: &[String]) {
        let altro = self.altro.iter_mut().flat_map(|a| a.1.iter_mut());
        for (k, v) in self.file.iter_mut().chain(altro) {
            v.gia |= guardato(Path::new(k), ora) && !guardato(Path::new(k), prima);
        }
    }

    /// La cartella adesso sta su un altro disco. Vero = di quel disco non si sa niente. Quello che si sapeva
    /// dell'altro resta: i file potrebbero essere stati portati qui.
    fn cambia_disco(&mut self, disco: &str) -> bool {
        let di_prima = self.altro.take();
        if !self.mai_letto() {
            self.altro = Some(Box::new((self.disco.clone(), self.file.clone())));
        }
        let Some(di_prima) = di_prima.filter(|d| d.0 == disco) else { return true };
        // quelli dell'altro disco qui valgono solo se sono proprio loro: uno diverso con lo stesso nome è un altro
        self.file.values_mut().for_each(|v| v.sparito = true);
        self.file.extend(di_prima.1);
        false
    }
}

/// Si può spostare in `destinazione`? No (col perché) se il suo disco (`verso`: com'era l'ultima volta, si
/// aggiorna da solo) adesso è staccato: i file finirebbero nella cartella che sta sotto, e al ritorno del disco
/// non si vedrebbero più.
pub fn si_arriva_a(verso: &mut String, destinazione: &Path) -> Result<(), String> {
    if !montaggio::si_sa() {
        return Ok(()); // Windows: vedi [`disco_c_e`]
    }
    let staccato = || Err(tf("{0} non raggiungibile", &[&destinazione.display()]));
    let scritta = destinazione;
    let destinazione = assoluto(destinazione);
    let c_e = destinazione.ancestors().find(|c| c.is_dir()).unwrap_or(&destinazione);
    let ora = montaggio(c_e);
    // la destinazione sta ancora in quel posto? Per com'e' davvero: ci si puo' arrivare da un collegamento
    let vero = if cfg!(unix) { fs::canonicalize(c_e).ok() } else { None };
    // della destinazione intera: a disco staccato puo' essere sparita anche la cartella dove stava montato
    let resto = destinazione.strip_prefix(c_e).unwrap_or(Path::new(""));
    let nel_posto = vero.as_deref().unwrap_or(c_e).join(resto).starts_with(posto(verso));
    // un collegamento che non porta da nessuna parte: il disco dove portava non c'e'
    if resto.iter().next().is_some_and(|primo| c_e.join(primo).symlink_metadata().is_ok_and(|m| m.is_symlink())) {
        return staccato();
    }
    let vuota = || c_e != destinazione || fs::read_dir(c_e).is_ok_and(|mut d| d.next().is_none());
    match cambio(verso, &ora) {
        // anche se la cartella c'e': puo' averla lasciata uno spostamento fatto a disco staccato
        Cambio::Via if nel_posto => return staccato(),
        // lo stesso posto con sotto un'altra cosa (un contenitore partito prima del NAS)
        Cambio::Altro if posto(verso) == posto(&ora) && posto(&ora) != "/" && vuota() => {
            return Err(tf(
                "Il disco di {0} è cambiato, e lì non c'è niente. Se è quello giusto, crea quella cartella con dentro qualcosa.",
                &[&scritta.display()],
            ));
        }
        _ => {}
    }
    if !ora.is_empty() {
        *verso = ora;
    }
    Ok(())
}

/// Windows: il disco della destinazione c'è? Altrove lo dice [`si_arriva_a`]. A un disco di rete spento può
/// volerci molto: mai dal filo della finestra.
pub fn disco_c_e(destinazione: &Path) -> Result<(), String> {
    if !cfg!(windows) || assoluto(destinazione).ancestors().any(Path::is_dir) {
        return Ok(());
    }
    Err(tf("{0} non raggiungibile", &[&destinazione.display()]))
}

/// Windows: un programma che scrive ancora il file ne impedisce l'apertura in scrittura.
fn in_uso(p: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    match fs::metadata(p) {
        Err(_) => return true,
        Ok(m) if m.permissions().readonly() => return false, // apertura in scrittura impossibile: basta la stabilita'
        Ok(_) => {}
    }
    fs::OpenOptions::new().read(true).write(true).open(p).is_err()
}

/// Nascosto o di sistema (desktop.ini, thumbs.db): solo su Windows.
#[cfg(windows)]
fn nascosto(m: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x6 != 0
}

#[cfg(not(windows))]
fn nascosto(_m: &fs::Metadata) -> bool {
    false
}

/// I file da guardare; `None` = la cartella adesso non si legge, o ha smesso a meta' elenco (disco
/// staccato, rete caduta).
fn candidati(cartella: &Path) -> Option<Vec<PathBuf>> {
    let voci = fs::read_dir(cartella).ok()?;
    let mut out = Vec::new();
    for v in voci {
        let v = v.ok()?;
        let p = v.path();
        let Ok(tipo) = v.file_type() else { continue };
        if !tipo.is_file() || collegamento(&p) {
            continue;
        }
        // illeggibile adesso: resta in elenco, decide `leggi` (un file sparito esce al giro dopo)
        if fs::symlink_metadata(&p).is_ok_and(|md| nascosto(&md)) {
            continue;
        }
        let n = nome(&p);
        if nome_storto(&n) {
            continue; // Windows non lo sa toccare (punto o spazio in fondo)
        }
        let e = suffisso_minuscolo(&p);
        if n.starts_with("~$") || n.starts_with('.') || TEMPORANEI.contains(&e.as_str()) {
            continue;
        }
        out.push(p);
    }
    Some(out)
}

/// Con queste estensioni si guarda anche lui? Nessuna = tutti.
fn guardato(p: &Path, estensioni: &[String]) -> bool {
    estensioni.is_empty() || estensioni.contains(&suffisso_minuscolo(p))
}

fn adesso_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Un giro di controllo. `stato` ricorda quello che si è visto (si aggiorna da solo).
/// `baseline`: i file che ci sono ora sono «già presenti» e non si propongono mai.
/// Ritorna i file nuovi e stabili, pronti per essere smistati, in ordine di nome.
pub fn passo<S: AsRef<str>>(
    cartella: &Path,
    stato: &mut Stato,
    adesso: Option<f64>,
    stabile_s: f64,
    baseline: bool,
    estensioni: &[S],
) -> Vec<PathBuf> {
    leggi(cartella, stato, adesso, stabile_s, baseline, estensioni).unwrap_or_default()
}

/// Quello che serve per decidere se un file comparso adesso e' un arrivo.
struct Arrivi {
    letto: f64,
    acceso: f64,
    /// letti alla prima domanda: quasi sempre non ce n'e' nessuna
    rimessi: Option<Rimessi>,
    /// i «già presenti» che col loro nome non si vedono più, o hanno lasciato il posto a un altro file
    spariti: HashMap<Firma, usize>,
}

impl Arrivi {
    fn rimessi(&mut self) -> &Rimessi {
        let dal = self.letto - RIMESSO_S;
        self.rimessi.get_or_insert_with(|| Rimessi::leggi(dal))
    }

    /// `p` non c'era e adesso c'e': ce l'ha rimesso un annullamento?
    fn rimesso(&mut self, p: &Path, firma: Firma) -> bool {
        let (letto, acceso) = (self.letto, self.acceso - RIMESSO_CAMBIATO_S);
        let vale = |cambiato, quando| {
            quando >= acceso && quando >= letto - if cambiato { RIMESSO_CAMBIATO_S } else { RIMESSO_S }
        };
        self.rimessi().contiene(p, firma, vale, sposta::stessa_cartella)
    }

    /// `p`, un arrivo visto la prima volta a quell'ora, da allora e' stato spostato e poi rimesso?
    fn andato_e_tornato(&mut self, p: &Path, firma: Firma, visto: f64) -> bool {
        self.rimessi().contiene(p, firma, |_, quando| quando >= visto, sposta::stessa_cartella)
    }

    /// Un «già presente» con quella firma non si vede più: a `p` hanno solo cambiato nome.
    fn rinominato(&mut self, firma: Firma) -> bool {
        self.spariti.get_mut(&firma).filter(|n| **n > 0).map(|n| *n -= 1).is_some()
    }
}

/// Come [`passo`], ma `None` = la cartella adesso non si legge, o il suo disco e' staccato e al suo
/// posto c'e' una cartella vuota: quello che si e' visto resta, se no al ritorno i file di prima
/// sembrerebbero tutti nuovi. Un file solo che non si legge (su Windows uno
/// chiamato `nul` non si legge mai) non ferma gli altri: con `baseline` e' «già presente» anche lui.
pub fn leggi<S: AsRef<str>>(
    cartella: &Path,
    stato: &mut Stato,
    adesso: Option<f64>,
    stabile_s: f64,
    baseline: bool,
    estensioni: &[S],
) -> Option<Vec<PathBuf>> {
    let adesso = adesso.unwrap_or_else(adesso_s);
    let mut est: Vec<String> = estensioni
        .iter()
        .map(|e| e.as_ref().to_lowercase())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e } else { format!(".{e}") })
        .collect();
    est.sort_unstable();
    est.dedup();
    // l'orologio puo' essere andato indietro: niente e' successo nel futuro
    (stato.letto, stato.acceso) = (stato.letto.min(adesso), stato.acceso.min(adesso));
    let _aperta = fs::read_dir(cartella).ok()?; // certi dischi di rete si montano solo quando li si apre
    let disco = montaggio(cartella);
    let presenti = candidati(cartella)?;
    if montaggio(cartella) != disco {
        return None; // montato o staccato proprio adesso: di chi sono quei file?
    }
    let cambiato = cambio(&stato.disco, &disco);
    if cambiato == Cambio::Via && presenti.is_empty() {
        stato.vuota = disco;
        return None;
    }
    let com_era = (baseline || cambiato != Cambio::Nessuno).then(|| stato.clone());
    // la 0.27.1 svuotava lo stato col disco staccato, senza ricordarsi del disco
    let svuotato = stato.mai_letto() && stato.disco.is_empty() && stato.file.is_empty() && !matches!(posto(&disco), "" | "/");
    // una cartella rifatta al posto del disco, e gia' vista vuota: quelli che ci sono adesso sono arrivati
    let vista_vuota = cambiato == Cambio::Via && stato.vuota == disco;
    let da_capo = (cambiato != Cambio::Nessuno && stato.cambia_disco(&disco) && !vista_vuota) || baseline || svuotato;
    let gia_prima: HashSet<PathBuf> = if da_capo && !baseline { stato.gia_presenti().into_iter().collect() } else { HashSet::new() };
    let est_prima = stato.estensioni.take();
    if let Some(prima) = est_prima.as_ref().filter(|e| **e != est) {
        stato.altre_estensioni(prima, &est);
    }
    // con altre estensioni si guardano file che prima non si guardavano: non sono arrivati adesso
    let mai_guardato = |p: &Path| match &est_prima {
        Some(prima) => guardato(p, &est) && !guardato(p, prima),
        None => !guardato(p, &est), // fino alla 0.27.1 quelli fuori dalle estensioni non si segnavano
    };
    let presenti: Vec<(PathBuf, String, Option<Firma>)> = presenti
        .into_iter()
        .map(|p| {
            let (k, firma) = (p.display().to_string(), fs::metadata(&p).ok().map(|md| firma(&md)));
            (p, k, firma)
        })
        .collect();
    let ci_sono: HashMap<String, Option<Firma>> = presenti.iter().map(|(_, k, f)| (k.clone(), *f)).collect();
    let mut arrivi = Arrivi { letto: stato.letto, acceso: stato.acceso, rimessi: None, spariti: HashMap::new() };
    for (k, v) in stato.file.iter().filter(|(_, v)| v.gia) {
        // `Some(None)`: c'e', ma adesso non si legge
        if ci_sono.get(k).is_none_or(|f| f.is_some_and(|f| f != v.firma)) {
            *arrivi.spariti.entry(v.firma).or_default() += 1;
        }
    }
    let (mut pronti, mut vuoti, mut illeggibili) = (Vec::new(), HashSet::new(), false);
    for (p, k, firma) in presenti {
        let Some(firma) = firma else {
            illeggibili = true;
            if da_capo || mai_guardato(&p) {
                stato.file.insert(k, Visto::nuovo(SENZA_FIRMA, adesso, true));
            }
            continue;
        };
        // vuoto = download non ancora partito o segnaposto: non conta, nemmeno fra i «già presenti»;
        // uno che lo era si svuota un attimo mentre un programma lo riscrive
        if firma.0 == 0 {
            vuoti.insert(k);
            continue;
        }
        let Some(v) = stato.file.get_mut(&k).filter(|v| !v.sparito || v.firma == firma) else {
            let gia = da_capo || mai_guardato(&p) || arrivi.rimesso(&p, firma) || arrivi.rinominato(firma);
            stato.file.insert(k, Visto::nuovo(firma, adesso, gia));
            continue;
        };
        let uguale = v.firma == firma;
        v.visto = v.visto.min(adesso);
        let pronto = uguale && !v.gia && !v.lasciato && guardato(&p, &est) && adesso - v.visto >= stabile_s;
        if !v.gia && !uguale {
            v.gia = da_capo || arrivi.rinominato(firma);
        }
        if !v.gia && (pronto || !uguale) {
            v.gia = arrivi.andato_e_tornato(&p, firma, v.visto);
        }
        if !uguale {
            // chi c'era gia' resta tale anche se si modifica; per gli altri riparte l'attesa
            (v.firma, v.visto, v.lasciato) = (firma, adesso, false);
        } else if pronto && !v.gia && !in_uso(&p) {
            pronti.push(p);
        }
    }
    if illeggibili
        && (fs::read_dir(cartella).is_err() || montaggio(cartella) != disco)
        && let Some(com_era) = com_era
    {
        *stato = com_era; // il disco e' sparito a meta' della prima lettura: si rifa' tutta
        return None;
    }
    // via quelli spostati o cancellati da altri
    stato.file.retain(|k, v| {
        // uno tolto, col segnaposto di uno scarico al suo posto, manca ancora
        if ci_sono.contains_key(k) && (!vuoti.contains(k) || (v.gia && v.manca.is_none())) {
            (v.manca, v.sparito) = (None, false);
            return true;
        }
        let assente = adesso - *v.manca.get_or_insert(adesso);
        v.sparito |= assente >= SPARITO_S;
        v.gia && assente < RICORDO_S
    });
    if !disco.is_empty() {
        stato.disco = disco;
    }
    stato.vuota.clear();
    (stato.letto, stato.estensioni) = (adesso, Some(est));
    if baseline {
        stato.acceso = adesso;
    }
    let nuovi = |stato: &Stato| stato.gia_presenti().iter().filter(|p| !gia_prima.contains(*p)).count();
    stato.messi_da_parte = if da_capo && !baseline { nuovi(stato) } else { 0 };
    pronti.sort_by_key(|p| nome(p).to_lowercase());
    Some(pronti)
}

/// `p` si legge ma con quella regola non ha un posto (data illeggibile)? Lo si richiede da solo: se il giro di
/// tutti lo ha saltato perché la rete è mancata per un attimo, un posto ce l'ha.
pub fn senza_posto(p: &Path, regola: &str, destinazione: &Path) -> bool {
    fs::metadata(p).is_ok() && piano(&[p.to_path_buf()], regola, destinazione).is_ok_and(|m| m.is_empty()) && fs::metadata(p).is_ok()
}

/// (da, a) per i file pronti secondo la regola; i nomi uguali non si sovrascrivono («nome (2)»).
/// Un file con la data illeggibile o sparito resta dov'è.
pub fn piano(pronti: &[PathBuf], regola: &str, destinazione: &Path) -> Esito<Vec<Mossa>> {
    if !REGOLE.contains(&regola) {
        return Err(Errore::valore(tf("regola sconosciuta: {0}", &[&regola])));
    }
    let dove = |p: &Path| -> Esito<PathBuf> {
        let n = nome(p);
        Ok(match regola {
            "estensione" => destinazione.join(sposta::cartella_estensione(p)).join(n),
            "az" => destinazione.join(sposta::lettera(&n)).join(n),
            "data" => sposta::unisci(destinazione, &sposta::cartella_data(p)?).join(n),
            _ => destinazione.join(n),
        })
    };
    let coppie = pronti.iter().filter_map(|p| dove(p).ok().map(|d| (p.clone(), d))).collect();
    Ok(sposta::piano(coppie))
}
