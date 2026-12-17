// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sincronizza (una via): una cartella d'origine tenuta uguale in una destinazione.
//!
//! - Le coppie (origine, destinazione, modo) si salvano nelle impostazioni, ognuna con un id.
//! - [`confronta`] guarda ogni file e lo mette in una categoria: nuovo, cambiato, uguale, solo in
//!   destinazione, conflitto (la destinazione e' piu' nuova dell'origine). Dimensione e data
//!   (tolleranza di 2 secondi per FAT/exFAT); il contenuto si legge solo quando la dimensione e'
//!   la stessa e la data no, cosi' un file identico con un'altra data resta «uguale».
//! - [`applica`] copia in un file provvisorio accanto, controlla la dimensione e solo allora
//!   rinomina al nome vero: un lavoro fermato non lascia mai un file a meta' col nome vero.
//!   La versione vecchia di un file aggiornato va nel Cestino PRIMA che la nuova prenda il suo
//!   posto; dove il Cestino non c'e', quel file non si aggiorna. Nel modo «Specchio» i file che
//!   ci sono solo nella destinazione vanno nel Cestino, mai cancellati.
//! - Collegamenti e giunzioni non si seguono (si contano come saltati); i file «solo cloud» non
//!   si leggono (si contano); i file illeggibili si contano col motivo.
//! - Tutto cio' che va nel Cestino in una sincronizzazione sta in UN registro «cestino»: dalla
//!   sezione Registro lo si rimette dove era (i file copiati restano: copiarli non toglie niente).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::analisi::misura;
use crate::base::{Avanzamento, Errore, Esito, Ferma};
use crate::duplicati::{Lettura, impronta, separate};
use crate::lingua::{t, tf};
use crate::spazio::disco::{dentro_sistema, intoccabile};
use crate::{ambiente, archivi, browser, confronto, impostazioni, nuvola, sicuro};

#[cfg(test)]
mod prove;

/// La chiave delle coppie in `settings.json`.
const CHIAVE: &str = "sincronizza";
/// Due date di modifica a meno di 2 secondi sono la stessa (FAT ed exFAT tengono i secondi pari).
pub const TOLLERANZA: f64 = 2.0;

/// Cosa fa la sincronizzazione dei file che ci sono solo nella destinazione.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modo {
    /// aggiunge e aggiorna, non toglie niente
    #[default]
    Copia,
    /// toglie anche (nel Cestino) i file che ci sono solo nella destinazione
    Specchio,
}

impl Modo {
    /// Il nome per chi usa il programma (tradotto).
    pub fn testo(self) -> String {
        match self {
            Modo::Copia => t("Copia (aggiunge e aggiorna)"),
            Modo::Specchio => t("Specchio (toglie anche, nel Cestino)"),
        }
    }
}

/// Una coppia di cartelle da tenere sincronizzate.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Coppia {
    /// stabile: non cambia quando si modifica la coppia
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub nome: String,
    pub origine: PathBuf,
    pub destinazione: PathBuf,
    #[serde(default)]
    pub modo: Modo,
}

/// Una cartella vera (non un collegamento, non una giunzione).
pub(crate) fn cartella_vera(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// Una cartella scritta in un modo solo, per confrontarla con un'altra anche se non c'e' ancora:
/// la parte che esiste risolta (collegamenti, `..`, maiuscole vere), il resto aggiunto; senza
/// `\\?\`, con «/», senza barra finale, in minuscolo dove il disco non distingue le maiuscole.
pub(crate) fn chiave_cartella(p: &Path) -> String {
    let assoluto = sicuro::assoluto(p);
    let mut base = assoluto.clone();
    let mut resto: Vec<std::ffi::OsString> = Vec::new();
    let mut vero = loop {
        if let Ok(c) = fs::canonicalize(&base) {
            break c;
        }
        match (base.parent(), base.file_name()) {
            (Some(su), Some(n)) => {
                resto.push(n.to_os_string());
                base = su.to_path_buf();
            }
            _ => {
                resto.clear();
                break assoluto.clone();
            }
        }
    };
    for n in resto.iter().rev() {
        vero.push(n);
    }
    let s = vero.to_string_lossy().to_string();
    let s = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{r}")
    } else {
        s.strip_prefix(r"\\?\").map_or(s.clone(), str::to_string)
    };
    let s = if cfg!(windows) { s.replace('\\', "/") } else { s };
    let s = s.trim_end_matches('/').to_string();
    if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s }
}

/// Due cartelle uguali, o una dentro l'altra.
pub(crate) fn sovrapposte(a: &Path, b: &Path) -> bool {
    let (ka, kb) = (chiave_cartella(a), chiave_cartella(b));
    ka == kb || kb.starts_with(&format!("{ka}/")) || ka.starts_with(&format!("{kb}/"))
}

/// I file che il backup scrive nelle sue cartelle (l'elenco di una versione, il blocco, il file
/// di riconoscimento): una destinazione che li ha (sopra o dentro) e' la cartella di un backup.
pub(crate) const FILE_DEL_BACKUP: [&str; 3] = ["organizer-backup.json", "organizer-backup.lock", "organizer-backup.id"];

/// La cartella (o una sopra di lei) ha i file di un backup di Organizer?
fn dentro_un_backup(p: &Path) -> bool {
    p.ancestors().any(|su| FILE_DEL_BACKUP.iter().any(|n| sicuro::occupato(&su.join(n))))
}

/// Un file del backup (dal nome)?
fn del_backup(p: &Path) -> bool {
    let n = crate::base::nome(p).to_lowercase();
    FILE_DEL_BACKUP.contains(&n.as_str())
}

impl Coppia {
    /// Una coppia nuova con un id tutto suo.
    pub fn nuova(nome: &str, origine: &Path, destinazione: &Path, modo: Modo) -> Coppia {
        Coppia {
            id: sicuro::esadecimale(8),
            nome: nome.to_string(),
            origine: origine.to_path_buf(),
            destinazione: destinazione.to_path_buf(),
            modo,
        }
    }

    /// Controlla la coppia prima di salvarla e prima di ogni confronto: cartelle che esistono,
    /// diverse e non una dentro l'altra; l'origine non e' una cartella del sistema ne' dei
    /// browser (copiarla vorrebbe dire copiare password e cookie); nella destinazione si scrive,
    /// quindi niente cartelle del sistema ne' dei profili dei browser.
    pub fn controlla(&self) -> Esito<()> {
        impostazioni::nome_valido(&self.nome)?;
        if !self.origine.is_absolute() || !cartella_vera(&self.origine) {
            return Err(Errore::valore(tf("L'origine non è una cartella che esiste: {0}", &[&self.origine.display()])));
        }
        if !self.destinazione.is_absolute() || !cartella_vera(&self.destinazione) {
            return Err(Errore::valore(tf(
                "La destinazione non è una cartella che esiste: {0}",
                &[&self.destinazione.display()],
            )));
        }
        separate(&self.origine, &self.destinazione)?;
        if intoccabile(&self.origine) || dentro_sistema(&self.origine) || browser::tocca_profili(&self.origine) {
            return Err(Errore::valore(tf(
                "L'origine non può essere una cartella del sistema o dei browser: {0}",
                &[&self.origine.display()],
            )));
        }
        if browser::destinazione_vietata(&self.destinazione) || browser::tocca_profili(&self.destinazione) {
            return Err(Errore::valore(tf(
                "La destinazione non può stare fra le cartelle del sistema o dei browser: {0}",
                &[&self.destinazione.display()],
            )));
        }
        // le versioni di un backup non si aggiornano ne' si tolgono da qui
        if dentro_un_backup(&self.destinazione) {
            return Err(Errore::valore(tf(
                "La destinazione è dentro la cartella di un backup: scegline un'altra. {0}",
                &[&self.destinazione.display()],
            )));
        }
        #[cfg(feature = "backup")]
        for k in crate::backup::carica() {
            if sovrapposte(&self.destinazione, &k.radice()) {
                return Err(Errore::valore(tf(
                    "La destinazione si sovrappone alla cartella del backup «{0}»: scegline un'altra.",
                    &[&k.nome],
                )));
            }
        }
        // due Specchi nella stessa cartella si toglierebbero i file a vicenda
        if self.modo == Modo::Specchio {
            for c in carica().iter().filter(|c| c.id != self.id && c.modo == Modo::Specchio) {
                if sovrapposte(&self.destinazione, &c.destinazione) {
                    return Err(Errore::valore(tf(
                        "La destinazione si sovrappone a quella della coppia Specchio «{0}»: scegline un'altra.",
                        &[&c.nome],
                    )));
                }
            }
        }
        Ok(())
    }
}

// --- l'elenco salvato ----------------------------------------------------------------------------

/// Le coppie salvate. Una voce rovinata non si porta via le altre; una cartella che oggi non c'e'
/// (disco staccato) resta in elenco.
pub fn carica() -> Vec<Coppia> {
    let v = impostazioni::leggi().get(CHIAVE).cloned().unwrap_or(Value::Null);
    let mut visti = BTreeSet::new();
    v.as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|x| serde_json::from_value::<Coppia>(x).ok())
        .filter(|c| !c.id.is_empty() && visti.insert(c.id.clone()))
        .collect()
}

fn salva(coppie: &[Coppia]) -> Esito<()> {
    impostazioni::metti(CHIAVE, json!(coppie))
}

/// La coppia con questo id.
pub fn trova(id: &str) -> Option<Coppia> {
    carica().into_iter().find(|c| c.id == id)
}

/// Salva una coppia nuova o modificata (stesso id = la stessa coppia). Senza id ne riceve uno.
pub fn metti(coppia: Coppia) -> Esito<Coppia> {
    coppia.controlla()?;
    let mut coppia = coppia;
    coppia.nome = impostazioni::nome_valido(&coppia.nome)?;
    if coppia.id.is_empty() {
        coppia.id = sicuro::esadecimale(8);
    }
    let mut tutte = carica();
    match tutte.iter_mut().find(|c| c.id == coppia.id) {
        Some(c) => *c = coppia.clone(),
        None => tutte.push(coppia.clone()),
    }
    salva(&tutte)?;
    Ok(coppia)
}

/// Toglie la coppia dall'elenco. I file delle due cartelle non si toccano.
pub fn togli(id: &str) -> Esito<bool> {
    let mut tutte = carica();
    let prima = tutte.len();
    tutte.retain(|c| c.id != id);
    if tutte.len() == prima {
        return Ok(false);
    }
    salva(&tutte)?;
    Ok(true)
}

// --- il confronto --------------------------------------------------------------------------------

/// La categoria di un file nel confronto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Categoria {
    /// c'e' solo nell'origine: si copia
    Nuovo,
    /// diverso, l'origine e' piu' nuova (o la data e' la stessa): si aggiorna
    Cambiato,
    /// stesso contenuto: niente da fare
    Uguale,
    /// c'e' solo nella destinazione: nel modo Specchio va nel Cestino
    SoloDestinazione,
    /// diverso e la destinazione e' piu' nuova: decide chi usa il programma
    Conflitto,
}

impl Categoria {
    pub const TUTTE: [Categoria; 5] =
        [Categoria::Nuovo, Categoria::Cambiato, Categoria::Conflitto, Categoria::SoloDestinazione, Categoria::Uguale];

    /// Il nome per chi usa il programma (tradotto).
    pub fn testo(self) -> String {
        match self {
            Categoria::Nuovo => t("nuovo"),
            Categoria::Cambiato => t("cambiato"),
            Categoria::Uguale => t("uguale"),
            Categoria::SoloDestinazione => t("solo in destinazione"),
            Categoria::Conflitto => t("conflitto"),
        }
    }
}

/// Un file del confronto.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Voce {
    /// percorso relativo con «/»
    pub rel: String,
    pub categoria: Categoria,
    /// il file nell'origine (nessuno per «solo in destinazione»)
    pub origine: Option<PathBuf>,
    /// dove sta (o andra') nella destinazione
    pub destinazione: PathBuf,
    pub byte_origine: u64,
    pub byte_destinazione: u64,
    /// data di modifica in secondi dal 1970 (None = non c'e' o non si legge)
    pub data_origine: Option<f64>,
    pub data_destinazione: Option<f64>,
}

/// Un file o una cartella non letta, col motivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problema {
    pub percorso: String,
    pub motivo: String,
}

/// L'esito di [`confronta`]: cosa farebbe la sincronizzazione.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piano {
    pub coppia: Coppia,
    /// tutti i file, uguali compresi, in ordine di percorso
    pub voci: Vec<Voce>,
    /// cartelle dell'origine che mancano nella destinazione (si creano, anche vuote)
    pub cartelle: Vec<String>,
    /// collegamenti, giunzioni e nomi che Windows confonderebbe: saltati
    pub saltati: Vec<String>,
    /// file solo cloud: non letti (leggerli li scaricherebbe)
    pub solo_cloud: Vec<String>,
    pub illeggibili: Vec<Problema>,
    /// qualche cartella dell'origine non si e' letta: nel modo Specchio non si toglie niente
    pub incompleto: bool,
    /// quanti file si sono letti nell'origine e nella destinazione
    pub file_origine: usize,
    pub file_destinazione: usize,
    /// chi usa il programma ha detto si' a togliere tanti file (vedi [`Piano::molte_rimozioni`]):
    /// senza, [`applica`] li rifiuta. Il confronto lo lascia sempre spento.
    pub consenti_molte_rimozioni: bool,
}

/// Oltre questi file tolti in un giro serve sempre il si' esplicito.
pub const MOLTE_RIMOZIONI: usize = 1000;

impl Piano {
    /// Nel modo Specchio si toglierebbero molti file: piu' della meta' di quelli della
    /// destinazione, o piu' di [`MOLTE_RIMOZIONI`]. Un'origine staccata o svuotata per sbaglio
    /// svuoterebbe la destinazione: serve un si' esplicito.
    pub fn molte_rimozioni(&self) -> bool {
        let n = if self.toglie() { self.quanti(Categoria::SoloDestinazione) } else { 0 };
        n > 0 && (n > MOLTE_RIMOZIONI || n.saturating_mul(2) > self.file_destinazione)
    }

    /// Nel modo Specchio l'origine e' vuota e la destinazione no: si svuoterebbe tutto.
    pub fn origine_vuota(&self) -> bool {
        self.toglie() && self.file_origine == 0 && self.file_destinazione > 0
    }

    /// Quanti file di questa categoria.
    pub fn quanti(&self, c: Categoria) -> usize {
        self.voci.iter().filter(|v| v.categoria == c).count()
    }

    /// I file di questa categoria.
    pub fn di(&self, c: Categoria) -> impl Iterator<Item = &Voce> {
        self.voci.iter().filter(move |v| v.categoria == c)
    }

    /// Nel modo Specchio i «solo in destinazione» vanno davvero nel Cestino?
    pub fn toglie(&self) -> bool {
        self.coppia.modo == Modo::Specchio && !self.incompleto
    }

    /// I byte da scrivere nella destinazione con queste scelte per i conflitti.
    pub fn byte_da_copiare(&self, scelte: &Scelte) -> u64 {
        self.voci
            .iter()
            .filter(|v| match v.categoria {
                Categoria::Nuovo | Categoria::Cambiato => true,
                Categoria::Conflitto => scelta(scelte, &v.rel) != Scelta::Salta,
                _ => false,
            })
            .map(|v| v.byte_origine)
            .fold(0u64, u64::saturating_add)
    }
}

/// Un lato del confronto (origine o destinazione), letto senza seguire i collegamenti.
#[derive(Default)]
struct Lato {
    /// {chiave: (percorso, percorso relativo, metadati)}
    file: BTreeMap<String, (PathBuf, String, fs::Metadata)>,
    /// {chiave: percorso relativo} delle cartelle (non la radice)
    cartelle: BTreeMap<String, String>,
    /// chiavi di cio' che non si e' letto (collegamenti, nomi storti, file e cartelle illeggibili):
    /// dall'altra parte, dietro quel nome, non si tocca niente
    ombre: Vec<String>,
    saltati: Vec<String>,
    illeggibili: Vec<Problema>,
    incompleto: bool,
}

/// Il percorso relativo con «/».
pub(crate) fn relativo(p: &Path, radice: &Path) -> String {
    p.strip_prefix(radice)
        .map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/"))
        .unwrap_or_default()
}

/// `radice` + un percorso relativo con «/».
pub(crate) fn unisci(radice: &Path, rel: &str) -> PathBuf {
    let mut p = radice.to_path_buf();
    for pezzo in rel.split('/').filter(|x| !x.is_empty()) {
        p.push(pezzo);
    }
    p
}

/// La chiave di confronto: «è» scritto in due modi e, dove il disco le confonde, le maiuscole
/// sono lo stesso nome.
fn chiave(rel: &str, minuscole: bool) -> String {
    let r: String = if ambiente::mac() { rel.nfc().collect() } else { rel.to_string() };
    if minuscole { r.to_lowercase() } else { r }
}

/// La data di modifica in secondi dal 1970 (anche prima, in negativo).
pub(crate) fn secondi(m: &fs::Metadata) -> Option<f64> {
    let quando = m.modified().ok()?;
    Some(match quando.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    })
}

fn fermato(ferma: Option<&Ferma>) -> bool {
    ferma.is_some_and(Ferma::richiesto)
}

fn leggi_lato(radice: &Path, minuscole: bool, ferma: Option<&Ferma>) -> Esito<Lato> {
    let mut l = Lato::default();
    let mut non_lette = Vec::new();
    for passo in sicuro::cammina(radice, false, Some(&mut non_lette)) {
        if fermato(ferma) {
            return Err(Errore::Annullato);
        }
        let rel_c = relativo(&passo.cartella, radice);
        if !rel_c.is_empty() {
            l.cartelle.insert(chiave(&rel_c, minuscole), rel_c);
        }
        for n in &passo.collegamenti {
            let p = passo.cartella.join(n);
            l.ombre.push(chiave(&relativo(&p, radice), minuscole));
            l.saltati.push(p.display().to_string());
        }
        for f in &passo.file {
            if sicuro::di_sistema(&f.to_string_lossy()) {
                continue; // .DS_Store, Thumbs.db: li rifa' il sistema
            }
            let p = passo.cartella.join(f);
            let rel = relativo(&p, radice);
            let k = chiave(&rel, minuscole);
            match fs::symlink_metadata(&p) {
                Ok(md) => {
                    if let Some((altro, _, _)) = l.file.insert(k.clone(), (p, rel, md)) {
                        // due nomi che differiscono solo per le maiuscole: uno resterebbe fuori
                        l.ombre.push(k);
                        l.illeggibili.push(Problema {
                            percorso: altro.display().to_string(),
                            motivo: t("un altro file ha lo stesso nome con maiuscole diverse"),
                        });
                    }
                }
                Err(e) => {
                    l.ombre.push(k);
                    l.illeggibili.push(Problema { percorso: p.display().to_string(), motivo: e.to_string() });
                }
            }
        }
    }
    for c in non_lette {
        l.ombre.push(chiave(&relativo(Path::new(&c), radice), minuscole));
        l.illeggibili.push(Problema { percorso: c, motivo: t("cartella non leggibile") });
        l.incompleto = true;
    }
    Ok(l)
}

/// La chiave sta sotto (o e') una delle ombre?
fn in_ombra(k: &str, ombre: &[String]) -> bool {
    ombre.iter().any(|o| o.is_empty() || k == o || k.starts_with(&format!("{o}/")))
}

/// Confronta origine e destinazione della coppia. Fermato = `Errore::Annullato` (un confronto a
/// meta' non basta per decidere cosa togliere).
pub fn confronta(coppia: &Coppia, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Piano> {
    coppia.controlla()?;
    let (o_radice, d_radice) = (&coppia.origine, &coppia.destinazione);
    let minuscole = confronto::MAIUSCOLE_UGUALI || confronto::confonde(o_radice) || confronto::confonde(d_radice);
    let o = leggi_lato(o_radice, minuscole, ferma)?;
    let d = leggi_lato(d_radice, minuscole, ferma)?;
    // dentro la destinazione c'e' un backup: le sue versioni non si toccano
    if let Some((p, _, _)) = d.file.values().find(|(p, _, _)| del_backup(p)) {
        return Err(Errore::valore(tf(
            "Nella destinazione c'è la cartella di un backup: scegline un'altra. {0}",
            &[&p.display()],
        )));
    }
    let mut piano = Piano {
        coppia: coppia.clone(),
        voci: Vec::new(),
        cartelle: Vec::new(),
        saltati: o.saltati.iter().chain(&d.saltati).cloned().collect(),
        solo_cloud: Vec::new(),
        illeggibili: o.illeggibili.iter().chain(&d.illeggibili).cloned().collect(),
        incompleto: o.incompleto,
        file_origine: o.file.len(),
        file_destinazione: d.file.len(),
        consenti_molte_rimozioni: false,
    };
    let mut ombre_o = o.ombre.clone();
    piano.cartelle = o
        .cartelle
        .iter()
        .filter(|(k, _)| !d.cartelle.contains_key(*k) && !d.file.contains_key(*k) && !in_ombra(k, &d.ombre))
        .map(|(_, rel)| rel.clone())
        .collect();
    let totale = o.file.len();
    for (i, (k, (po, rel, mo))) in o.file.iter().enumerate() {
        if fermato(ferma) {
            return Err(Errore::Annullato);
        }
        if let Some(av) = avanzamento {
            av(i + 1, totale);
        }
        if d.cartelle.contains_key(k) || in_ombra(k, &d.ombre) {
            piano.illeggibili.push(Problema {
                percorso: po.display().to_string(),
                motivo: t("nella destinazione c'è una cartella o un collegamento con lo stesso nome"),
            });
            continue;
        }
        // l'origine si legge per copiarla: un file solo cloud si scaricherebbe
        if nuvola::da_saltare(po) {
            piano.solo_cloud.push(po.display().to_string());
            ombre_o.push(k.clone());
            continue;
        }
        let mut voce = Voce {
            rel: rel.clone(),
            categoria: Categoria::Nuovo,
            origine: Some(po.clone()),
            destinazione: unisci(d_radice, rel),
            byte_origine: mo.len(),
            byte_destinazione: 0,
            data_origine: secondi(mo),
            data_destinazione: None,
        };
        if let Some((pd, _, md)) = d.file.get(k) {
            voce.destinazione = pd.clone();
            voce.byte_destinazione = md.len();
            voce.data_destinazione = secondi(md);
            let (so, sd) = (mo.len(), md.len());
            let (vicine, dest_piu_nuova) = match (voce.data_origine, voce.data_destinazione) {
                (Some(a), Some(b)) => ((a - b).abs() <= TOLLERANZA, b > a + TOLLERANZA),
                _ => (false, false),
            };
            voce.categoria = if so == sd && vicine {
                Categoria::Uguale
            } else {
                // stessa dimensione e data diversa: si guarda il contenuto (un file copiato con
                // un'altra data non e' «cambiato»)
                let stesso = if so == sd {
                    if nuvola::da_saltare(pd) {
                        piano.solo_cloud.push(pd.display().to_string());
                        ombre_o.push(k.clone());
                        continue;
                    }
                    match (impronta(po, false, ferma, None), impronta(pd, false, ferma, None)) {
                        (Err(Lettura::Fermato), _) | (_, Err(Lettura::Fermato)) => return Err(Errore::Annullato),
                        (Ok(a), Ok(b)) => a == b,
                        (Err(Lettura::Io(e)), _) | (_, Err(Lettura::Io(e))) => {
                            piano
                                .illeggibili
                                .push(Problema { percorso: po.display().to_string(), motivo: e.to_string() });
                            continue;
                        }
                    }
                } else {
                    false
                };
                if stesso {
                    Categoria::Uguale
                } else if dest_piu_nuova {
                    Categoria::Conflitto
                } else {
                    Categoria::Cambiato
                }
            };
        }
        piano.voci.push(voce);
    }
    for (k, (pd, rel, md)) in &d.file {
        // dietro un nome non letto nell'origine non si tocca niente
        if o.file.contains_key(k) || o.cartelle.contains_key(k) || in_ombra(k, &ombre_o) {
            continue;
        }
        piano.voci.push(Voce {
            rel: rel.clone(),
            categoria: Categoria::SoloDestinazione,
            origine: None,
            destinazione: pd.clone(),
            byte_origine: 0,
            byte_destinazione: md.len(),
            data_origine: None,
            data_destinazione: secondi(md),
        });
    }
    piano.voci.sort_by_key(|v| chiave(&v.rel, minuscole));
    Ok(piano)
}

// --- la sincronizzazione -------------------------------------------------------------------------

/// Cosa fare di un conflitto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scelta {
    /// non si tocca (il modo predefinito)
    #[default]
    Salta,
    /// la copia dell'origine va accanto, con un nome libero
    TieniEntrambi,
    /// la versione della destinazione va nel Cestino, poi si copia quella dell'origine
    UsaOrigine,
}

impl Scelta {
    /// Il nome per chi usa il programma (tradotto).
    pub fn testo(self) -> String {
        match self {
            Scelta::Salta => t("salta"),
            Scelta::TieniEntrambi => t("tieni entrambi"),
            Scelta::UsaOrigine => t("usa l'origine"),
        }
    }
}

/// {percorso relativo: scelta} dei conflitti; quelli che mancano si saltano.
pub type Scelte = BTreeMap<String, Scelta>;

fn scelta(scelte: &Scelte, rel: &str) -> Scelta {
    scelte.get(rel).copied().unwrap_or_default()
}

/// Com'e' andata una sincronizzazione.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Risultato {
    /// file nuovi copiati
    pub copiati: usize,
    /// file aggiornati (la versione vecchia e' nel Cestino), conflitti «usa l'origine» compresi
    pub aggiornati: usize,
    /// conflitti con la copia dell'origine messa accanto
    pub tenuti_entrambi: usize,
    pub conflitti_saltati: usize,
    /// «solo in destinazione» mandati nel Cestino (modo Specchio)
    pub al_cestino: usize,
    pub cartelle: usize,
    pub byte: u64,
    /// «percorso: motivo» dei file non riusciti (restano com'erano)
    pub non_riusciti: Vec<String>,
    pub avvisi: Vec<String>,
    pub fermato: bool,
}

/// Il file e' ancora quello del confronto (stessa dimensione e data)?
fn come_nel_confronto(p: &Path, byte: u64, data: Option<f64>) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.len() == byte && secondi(&m) == data)
}

fn cambiato_dopo() -> io::Error {
    io::Error::other(t("cambiato dopo il confronto: rifai il confronto"))
}

/// Copia un file nuovo: provvisorio accanto, dimensione controllata, poi il nome vero (mai sopra
/// un file che c'e').
fn copia_nuovo(da: &Path, a: &Path, radice: &Path) -> Esito<()> {
    confronto::dentro(a, Some(radice))?;
    if let Some(sopra) = a.parent() {
        fs::create_dir_all(sopra)?;
    }
    sicuro::sposta_file(da, a, true)?;
    Ok(())
}

/// Esegue un piano di [`confronta`]. Prima controlla lo spazio libero; ogni file si ricontrolla
/// (se e' cambiato dopo il confronto non si tocca). Fermato = si finisce il file in corso e ci si
/// ferma: nessun file a meta' col nome vero, nessun provvisorio rimasto.
pub fn applica(piano: &Piano, scelte: &Scelte, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Risultato> {
    let c = &piano.coppia;
    c.controlla()?;
    let radice = &c.destinazione;
    let serve = piano.byte_da_copiare(scelte);
    if serve > 0 {
        let libero = archivi::spazio_libero(radice)?;
        if serve > libero {
            return Err(Errore::valore(tf(
                "Spazio insufficiente nella destinazione: servono {0}, liberi {1}.",
                &[&misura(serve as f64), &misura(libero as f64)],
            )));
        }
    }
    if piano.origine_vuota() {
        return Err(Errore::valore(t(
            "L'origine è vuota e la destinazione no: nel modo Specchio la svuoterei tutta. Controlla l'origine (disco staccato?); non tolgo niente.",
        )));
    }
    if piano.molte_rimozioni() && !piano.consenti_molte_rimozioni {
        return Err(Errore::valore(tf(
            "Il modo Specchio toglierebbe {0} file su {1} della destinazione: troppi senza un sì esplicito. Non tolgo niente.",
            &[&piano.quanti(Categoria::SoloDestinazione), &piano.file_destinazione],
        )));
    }
    let mut r = Risultato::default();
    if c.modo == Modo::Specchio && piano.incompleto {
        r.avvisi
            .push(t("Confronto incompleto (cartelle dell'origine non lette): nessun file tolto dalla destinazione."));
    }
    let mut lavori: Vec<&Voce> = piano
        .voci
        .iter()
        .filter(|v| match v.categoria {
            Categoria::Uguale => false,
            Categoria::SoloDestinazione => piano.toglie(),
            _ => true,
        })
        .collect();
    // i file da togliere per ultimi: una copia rifiutata perche' il nome c'e' gia' (maiuscole
    // diverse) deve poter salvare quel file prima che lo si tolga
    lavori.sort_by_key(|v| v.categoria == Categoria::SoloDestinazione);
    // cosa va nel Cestino in questo giro: le versioni vecchie dei file da aggiornare e i file in
    // piu'. Tutto insieme deve starci, altrimenti Windows butta via in silenzio i piu' vecchi
    // (anche quelli appena mandati) o chiede «eliminare definitivamente?» senza nessuno davanti.
    let va_nel_cestino = |v: &Voce| {
        matches!(
            (v.categoria, scelta(scelte, &v.rel)),
            (Categoria::Cambiato, _) | (Categoria::Conflitto, Scelta::UsaOrigine) | (Categoria::SoloDestinazione, _)
        )
    };
    let lunghi: BTreeSet<&str> = lavori
        .iter()
        .filter(|v| va_nel_cestino(v) && sicuro::troppo_lungo_per_il_cestino(&v.destinazione))
        .map(|v| v.rel.as_str())
        .collect();
    let (quanti, byte_cestino) = lavori
        .iter()
        .filter(|v| va_nel_cestino(v) && !lunghi.contains(v.rel.as_str()))
        .fold((0usize, 0u64), |(n, b), v| (n + 1, b.saturating_add(v.byte_destinazione)));
    let senza_cestino = sicuro::ci_sta_nel_cestino(radice, quanti, byte_cestino).err();
    if let Some(m) = &senza_cestino {
        r.avvisi.push(tf(
            "Niente nel Cestino in questo giro ({0}): i file cambiati non si aggiornano e nessun file si toglie dalla destinazione.",
            &[m],
        ));
    }
    // chiavi (in minuscolo) dei file nuovi rifiutati perche' il nome c'e' gia': non si tolgono
    let mut gia_presenti: BTreeSet<String> = BTreeSet::new();
    sicuro::giro_cestino(&tf("sincronizza: {0}", &[&c.nome]), || {
        for rel in &piano.cartelle {
            let p = unisci(radice, rel);
            if p.is_dir() {
                continue;
            }
            match confronto::dentro(&p.join("x"), Some(radice)).and_then(|()| Ok(fs::create_dir_all(&p)?)) {
                Ok(()) => r.cartelle += 1,
                Err(e) => r.non_riusciti.push(format!("{rel}: {e}")),
            }
        }
        for (i, v) in lavori.iter().enumerate() {
            if fermato(ferma) {
                r.fermato = true;
                break;
            }
            let da = v.origine.as_deref().unwrap_or(Path::new(""));
            let origine_ok = || come_nel_confronto(da, v.byte_origine, v.data_origine);
            let dest_ok = || come_nel_confronto(&v.destinazione, v.byte_destinazione, v.data_destinazione);
            if va_nel_cestino(v) {
                let motivo = if lunghi.contains(v.rel.as_str()) {
                    Some(t("percorso troppo lungo per il Cestino: non lo tocco"))
                } else if gia_presenti.contains(&v.rel.to_lowercase()) {
                    Some(t("un file con lo stesso nome (maiuscole diverse) non si è copiato: non lo tolgo"))
                } else {
                    senza_cestino.clone()
                };
                if let Some(m) = motivo {
                    r.non_riusciti.push(format!("{}: {m}", v.rel));
                    if let Some(av) = avanzamento {
                        av(i + 1, lavori.len());
                    }
                    continue;
                }
            }
            let esito: Esito<()> = match (v.categoria, scelta(scelte, &v.rel)) {
                (Categoria::Nuovo, _) => {
                    if origine_ok() {
                        match copia_nuovo(da, &v.destinazione, radice) {
                            Ok(()) => {
                                r.copiati += 1;
                                r.byte = r.byte.saturating_add(v.byte_origine);
                                Ok(())
                            }
                            Err(e) => {
                                if matches!(&e, Errore::Io(x) if x.kind() == io::ErrorKind::AlreadyExists) {
                                    gia_presenti.insert(v.rel.to_lowercase());
                                }
                                Err(e)
                            }
                        }
                    } else {
                        Err(cambiato_dopo().into())
                    }
                }
                (Categoria::Cambiato, _) | (Categoria::Conflitto, Scelta::UsaOrigine) => {
                    if origine_ok() && dest_ok() {
                        confronto::dentro(&v.destinazione, Some(radice))
                            .and_then(|()| Ok(confronto::aggiorna(da, &v.destinazione)?))
                            .map(|()| {
                                r.aggiornati += 1;
                                r.byte = r.byte.saturating_add(v.byte_origine);
                            })
                    } else {
                        Err(cambiato_dopo().into())
                    }
                }
                (Categoria::Conflitto, Scelta::TieniEntrambi) => {
                    if origine_ok() {
                        let accanto = sicuro::nome_libero(&v.destinazione, None);
                        copia_nuovo(da, &accanto, radice).map(|()| {
                            r.tenuti_entrambi += 1;
                            r.byte = r.byte.saturating_add(v.byte_origine);
                        })
                    } else {
                        Err(cambiato_dopo().into())
                    }
                }
                (Categoria::Conflitto, Scelta::Salta) => {
                    r.conflitti_saltati += 1;
                    Ok(())
                }
                (Categoria::SoloDestinazione, _) => {
                    if dest_ok() {
                        // il file deve stare davvero nella destinazione (niente collegamenti sopra)
                        confronto::dentro(&v.destinazione, Some(radice))
                            .and_then(|()| sicuro::cestino(&v.destinazione, true).map_err(Errore::Io))
                            .map(|()| r.al_cestino += 1)
                    } else {
                        Err(cambiato_dopo().into())
                    }
                }
                (Categoria::Uguale, _) => Ok(()),
            };
            if let Err(e) = esito {
                r.non_riusciti.push(format!("{}: {e}", v.rel));
            }
            if let Some(av) = avanzamento {
                av(i + 1, lavori.len());
            }
        }
    });
    Ok(r)
}
