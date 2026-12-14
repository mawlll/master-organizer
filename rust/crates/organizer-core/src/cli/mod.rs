// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Riga di comando: le stesse funzioni della finestra, senza finestra (`core/cli.py`).
//! Regola unica: senza `--applica` mostra solo l'anteprima e non tocca niente.
//! Eliminare = sempre Cestino. Ctrl+C ferma il lavoro e lascia il risultato parziale.
//! Codici di uscita: 0 ok, 1 errori durante l'azione, 2 uso sbagliato.
//!
//! Il parser e' clap senza abbreviazioni delle opzioni («--appl» non vale «--applica»: la
//! pianificazione controlla i nomi esatti), come `allow_abbrev=False` di argparse.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command};
use serde_json::{Map, Value, json};

use crate::ambiente::cartella_dati;
use crate::base::{Avanzamento, AvanzamentoMb, Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::{
    analisi, archivi, confronto, duplicati, ebook, foto, immagini, impronte, integrita, nomi, osserva, pulizia, sicuro,
    spazio, sposta,
};

#[cfg(test)]
mod prove;

pub const OK: i32 = 0;
pub const ERRORI: i32 = 1;
pub const USO: i32 = 2;

const CRITERI: [&str; 5] = ["piu_vecchio", "piu_recente", "percorso_corto", "piu_piccolo", "piu_grande"];

// --- tipi degli argomenti ------------------------------------------------------------------------

/// `--ext a,b`: elenco senza voci vuote (vuoto = nessuna scelta, come `None` in Python).
fn elenco(testo: &str) -> Result<Vec<String>, String> {
    Ok(testo.split(',').map(str::trim).filter(|e| !e.is_empty()).map(String::from).collect())
}

fn data(testo: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(testo, "%Y-%m-%d").map_err(|_| tf("data non valida: {0} (serve AAAA-MM-GG)", &[&testo]))
}

fn cartella(testo: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(testo);
    if !p.is_dir() {
        return Err(tf("non è una cartella: {0}", &[&testo]));
    }
    Ok(p)
}

fn percorso(testo: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(testo))
}

// --- costruzione del parser ----------------------------------------------------------------------

fn comando(nome: &'static str) -> Command {
    Command::new(nome).args_override_self(true).disable_help_subcommand(true)
}

fn con_aiuto(c: Command, aiuto: &str) -> Command {
    c.about(t(aiuto))
}

fn bandiera(nome: &'static str) -> Arg {
    Arg::new(nome).long(nome).action(ArgAction::SetTrue)
}

fn posizionale_cartella(nome: &'static str) -> Arg {
    Arg::new(nome).required(true).value_parser(cartella)
}

fn posizionale_percorso(nome: &'static str) -> Arg {
    Arg::new(nome).required(true).value_parser(percorso)
}

fn ext() -> Arg {
    Arg::new("ext").long("ext").value_name("a,b").value_parser(elenco).help(t("solo queste estensioni (es. pdf,epub)"))
}

/// `comune()` di Python: `--ext` e la scelta delle sottocartelle (di default si' o no).
fn comune(c: Command, sottocartelle_di_default: bool) -> Command {
    let c = c.arg(ext());
    if sottocartelle_di_default { c.arg(bandiera("senza-sottocartelle")) } else { c.arg(bandiera("sottocartelle")) }
}

fn scelta(nome: &'static str, scelte: &[&'static str], predefinita: &'static str) -> Arg {
    Arg::new(nome).long(nome).value_parser(scelte.to_vec()).default_value(predefinita)
}

fn parser() -> Command {
    let duplicati = con_aiuto(comando("duplicati"), "trova e togli i doppioni")
        .subcommand_required(true)
        .subcommand(
            comune(
                con_aiuto(comando("contenuto"), "file identici byte per byte").arg(posizionale_cartella("cartella")),
                true,
            )
            .arg(scelta("criterio", &CRITERI, "piu_vecchio"))
            .arg(bandiera("applica")),
        )
        .subcommand(
            comune(
                con_aiuto(comando("nome"), "x.pdf, x (1).pdf, x_compressed.pdf").arg(posizionale_cartella("cartella")),
                true,
            )
            .arg(scelta("criterio", &CRITERI, "piu_piccolo"))
            .arg(
                scelta("compressa", &["originale", "compressa"], "originale")
                    .help(t("con una x_compressed tieni l'originale o la compressa")),
            )
            .arg(bandiera("applica")),
        )
        .subcommand(
            con_aiuto(comando("ebook"), "stesso libro in formati diversi: tieni il preferito")
                .arg(posizionale_cartella("cartella"))
                .arg(bandiera("senza-sottocartelle"))
                .arg(
                    Arg::new("formati")
                        .long("formati")
                        .value_name("epub,azw3,...")
                        .value_parser(elenco)
                        .help(t("ordine di preferenza, il primo vince (default epub,azw3,mobi,azw,pdf,fb2)")),
                )
                .arg(bandiera("anche-fra-cartelle").help(t("stesso titolo anche in cartelle diverse (più rischioso)")))
                .arg(bandiera("a-fondo").help(t("controllo integrità completo (lento)")))
                .arg(bandiera("applica")),
        )
        .subcommand(
            comune(
                con_aiuto(comando("foto"), "foto simili (stessa foto, risoluzione o compressione diversa)")
                    .arg(posizionale_cartella("cartella")),
                true,
            )
            .arg(
                Arg::new("soglia")
                    .long("soglia")
                    .value_name("0-12")
                    .value_parser(clap::value_parser!(u32))
                    .help(t("somiglianza: più alto = gruppi più larghi, più rischio di errori")),
            )
            .arg(bandiera("applica")),
        )
        .subcommand(
            comune(
                con_aiuto(comando("confronto"), "file di B già presenti identici in A: si tiene A, si propone B")
                    .arg(posizionale_cartella("origine").help(t("A: da tenere, non si tocca mai")))
                    .arg(posizionale_cartella("altra").help(t("B: da liberare"))),
                true,
            )
            .arg(bandiera("applica")),
        )
        .subcommand(
            con_aiuto(comando("cartelle"), "sottocartelle uguali fra due percorsi")
                .arg(posizionale_cartella("cartella1"))
                .arg(posizionale_cartella("cartella2"))
                .arg(scelta("tieni", &["primo", "secondo"], "primo"))
                .arg(bandiera("applica")),
        );

    let integrita = comune(
        con_aiuto(comando("integrita"), "trova file rotti o troncati (PDF, EPUB, CBZ, MOBI, AZW, immagini)")
            .arg(posizionale_cartella("cartella")),
        true,
    )
    .arg(bandiera("a-fondo").help(t("legge tutto il file: lento ma completo")))
    .arg(bandiera("applica").help(t("manda i file rotti al Cestino")));

    let pulizia = con_aiuto(comando("pulizia"), "manda al Cestino file o cartelle vuote")
        .subcommand_required(true)
        .subcommand(
            con_aiuto(comando("tieni"), "tieni solo queste estensioni, il resto va al Cestino")
                .arg(posizionale_cartella("cartella"))
                .arg(Arg::new("ext").long("ext").value_name("a,b").value_parser(elenco).required(true))
                .arg(bandiera("senza-sottocartelle"))
                .arg(bandiera("applica")),
        )
        .subcommand(
            comune(
                con_aiuto(comando("data"), "file modificati fra due date")
                    .arg(posizionale_cartella("cartella"))
                    .arg(Arg::new("da").long("da").value_parser(data).required(true))
                    .arg(Arg::new("a").long("a").value_parser(data).required(true)),
                true,
            )
            .arg(bandiera("applica")),
        )
        .subcommand(
            con_aiuto(comando("vuote"), "cartelle vuote")
                .arg(posizionale_cartella("cartella"))
                .arg(bandiera("applica")),
        );

    let mut sposta = con_aiuto(comando("sposta"), "raccogli o smista i file").subcommand_required(true);
    for (nome, aiuto, sott) in [
        ("raccogli", "tutti i file in una cartella", true),
        ("az", "in sottocartelle A-Z", false),
        ("estensione", "in sottocartelle per estensione", false),
        ("data", "in sottocartelle Anno/Anno-Mese (data di scatto delle foto)", false),
    ] {
        let s = con_aiuto(comando(nome), aiuto)
            .arg(posizionale_cartella("sorgente"))
            .arg(posizionale_percorso("destinazione"));
        sposta = sposta.subcommand(
            comune(s, sott)
                .arg(bandiera("copia").help(t("copia, l'originale resta")))
                .arg(bandiera("togli-vuote").help(t("dopo, togli le cartelle rimaste vuote")))
                .arg(bandiera("applica")),
        );
    }

    let impronte = con_aiuto(comando("impronte"), "impronte SHA-256 di una cartella: scopre i file rovinati dal disco")
        .subcommand_required(true)
        .subcommand(
            con_aiuto(comando("crea"), "crea o aggiorna le impronte (scrive .organizer_impronte.json nella cartella)")
                .arg(posizionale_cartella("cartella"))
                .arg(bandiera("senza-sottocartelle")),
        )
        .subcommand(
            con_aiuto(comando("verifica"), "rilegge i file e li confronta con le impronte")
                .arg(posizionale_cartella("cartella")),
        );

    let mut archivi =
        con_aiuto(comando("archivi"), "estrae ogni archivio in una cartella, o chiude ogni sottocartella in uno zip")
            .subcommand_required(true);
    for (nome, aiuto) in [
        ("estrai", "ogni archivio (zip, tar, 7z, rar) in una cartella col suo nome"),
        ("comprimi", "ogni sottocartella diretta in uno zip accanto"),
    ] {
        archivi = archivi.subcommand(
            con_aiuto(comando(nome), aiuto)
                .arg(posizionale_cartella("cartella"))
                .arg(bandiera("senza-sottocartelle"))
                .arg(bandiera("cestina").help(t("originale nel Cestino, solo se riuscito")))
                .arg(bandiera("applica")),
        );
    }

    let formati: Vec<&'static str> = immagini::Formato::TUTTI.iter().map(|f| f.nome()).collect();
    let dati: Vec<&'static str> = immagini::Dati::TUTTI.iter().map(|d| d.nome()).collect();
    let immagini = con_aiuto(comando("immagini"), "cambia formato, riduce, toglie posizione o dati nascosti")
        .arg(posizionale_cartella("cartella"))
        .arg(Arg::new("formato").long("formato").value_parser(formati))
        .arg(
            Arg::new("lato")
                .long("lato")
                .value_name("PIXEL")
                .value_parser(clap::value_parser!(u32))
                .default_value("0")
                .help(t("lato lungo massimo (mai ingrandisce)")),
        )
        .arg(scelta("dati", &dati, "tieni").help(t("gps = via la posizione; tutti = via EXIF, XMP, IPTC")))
        .arg(
            Arg::new("qualita")
                .long("qualita")
                .value_name("30-100")
                .value_parser(clap::value_parser!(i64))
                .default_value("90"),
        )
        .arg(bandiera("sostituisci").help(t("l'originale va nel Cestino")))
        .arg(bandiera("senza-sottocartelle"))
        .arg(bandiera("applica"));

    let nomi = con_aiuto(comando("nomi"), "nomi che Windows non sa usare: percorsi lunghi, punto finale, riservati")
        .arg(posizionale_cartella("cartella"))
        .arg(bandiera("senza-sottocartelle"))
        .arg(bandiera("vuoti").help(t("elenca anche i file vuoti; con --applica vanno nel Cestino")))
        .arg(bandiera("applica").help(t("rinomina i nomi sbagliati (mai sopra un altro file)")));

    let analisi = con_aiuto(comando("analisi"), "spazio per estensione e file più grandi")
        .arg(posizionale_cartella("cartella"))
        .arg(
            Arg::new("grandi")
                .long("grandi")
                .value_name("N")
                .value_parser(clap::value_parser!(usize))
                .default_value("50"),
        )
        .arg(Arg::new("csv").long("csv").value_name("FILE").value_parser(percorso));

    let confronta = con_aiuto(comando("confronta"), "confronta due cartelle (per percorso relativo)")
        .arg(posizionale_cartella("a"))
        .arg(posizionale_cartella("b"))
        .arg(Arg::new("ext").long("ext").value_name("a,b").value_parser(elenco))
        .arg(bandiera("a-fondo").help(t("confronta tutto il contenuto (lento)")))
        .arg(bandiera("copia-in-b").help(t("copia in B i file che mancano in B")))
        .arg(bandiera("copia-in-a").help(t("copia in A i file che mancano in A")))
        .arg(
            bandiera("specchio")
                .help(t("rende B uguale ad A: copia i mancanti, aggiorna i diversi (versione di B nel Cestino)")),
        )
        .group(ArgGroup::new("copie").args(["copia-in-b", "copia-in-a", "specchio"]).multiple(false))
        .arg(bandiera("togli-extra").help(t("con --specchio: i file che ci sono solo in B vanno nel Cestino")))
        .arg(bandiera("applica"));

    let spazio = con_aiuto(comando("spazio"), "peso di ogni sottocartella e file più grandi")
        .arg(posizionale_cartella("cartella"))
        .arg(
            Arg::new("grandi")
                .long("grandi")
                .value_name("N")
                .value_parser(clap::value_parser!(usize))
                .default_value("20"),
        );

    let rapporto = con_aiuto(comando("rapporto"), "spazio occupato, cosa è cresciuto dall'ultima volta e cosa si può liberare")
        .arg(posizionale_cartella("cartella"));
    let scadenze = con_aiuto(comando("scadenze"), "i file scaduti secondo le regole della sezione Scadenze")
        .arg(bandiera("applica").help(t("manda i file scaduti nel Cestino")));
    let dischi = con_aiuto(comando("dischi"), "salute dei dischi (SMART)")
        .arg(bandiera("avvisa").help(t("manda un avviso del sistema se un disco è peggiorato")));

    let osserva = con_aiuto(comando("osserva"), "guarda una cartella e smista i file nuovi (avviso o automatico)")
        .arg(posizionale_cartella("cartella"))
        .arg(posizionale_percorso("destinazione"))
        .arg(scelta("regola", osserva::REGOLE, "estensione"))
        .arg(Arg::new("ext").long("ext").value_name("a,b").value_parser(elenco))
        .arg(bandiera("automatico").help(t("sposta da solo (con registro, annullabile). Senza: solo avvisi")))
        .arg(secondi("ogni", "ogni quanti secondi controlla"))
        .arg(secondi("stabile", "un file è pronto se non cambia da questi secondi"))
        .arg(
            Arg::new("massimo")
                .long("massimo")
                .value_name("N")
                .value_parser(clap::value_parser!(i64))
                .default_value("50")
                .help(t("file al massimo per controllo")),
        )
        .arg(bandiera("una-volta").help(t("un solo controllo (per le pianificazioni)")))
        .arg(
            Arg::new("stato")
                .long("stato")
                .value_name("FILE")
                .value_parser(percorso)
                .help(t("dove ricordare i file visti")),
        );

    let storico = con_aiuto(comando("storico"), "elenco delle operazioni annullabili (più recenti per prime)");
    let annulla = con_aiuto(comando("annulla"), "annulla un'operazione dal suo registro")
        .arg(posizionale_percorso("registro"))
        .arg(
            Arg::new("solo")
                .long("solo")
                .value_name("0,2")
                .value_parser(elenco)
                .help(t("giri «cestino»: rimetti solo questi numeri (vedi storico)")),
        );

    let p = comando("organizer")
        .version(crate::VERSIONE)
        .about(t("Riga di comando: le stesse funzioni della finestra, senza finestra."))
        .after_help(t("Senza --applica: solo anteprima."))
        .subcommand_required(true)
        .arg(bandiera("json").help(t("uscita in JSON")))
        .subcommands([
            duplicati, integrita, pulizia, sposta, impronte, archivi, immagini, nomi, analisi, confronta, spazio, rapporto, scadenze, dischi,
            osserva,
        ]);
    let p = pianificazioni(p);
    p.subcommands([storico, annulla])
}

fn secondi(nome: &'static str, aiuto: &str) -> Arg {
    Arg::new(nome)
        .long(nome)
        .value_name("SEC")
        .value_parser(clap::value_parser!(f64))
        .default_value("10")
        .help(t(aiuto))
}

#[cfg(feature = "pianifica")]
fn pianificazioni(p: Command) -> Command {
    let giro = con_aiuto(comando("giro"), "(pianificazioni) esegue una volta una pianificazione")
        .arg(Arg::new("id").required(true));
    let pianifica = con_aiuto(comando("pianifica"), "controlli ricorrenti (le azioni automatiche si scelgono solo dalla finestra)")
        .subcommand_required(true)
        .subcommand(comando("elenco"))
        .subcommand(
            con_aiuto(comando("aggiungi"), "organizer pianifica aggiungi --ora 03:00 -- integrita /cartella")
                .arg(Arg::new("nome").long("nome").default_value(""))
                .arg(Arg::new("ora").long("ora").value_name("HH:MM").required(true))
                .arg(
                    Arg::new("cmd")
                        .value_name("comando")
                        .num_args(0..)
                        .trailing_var_arg(true)
                        .allow_hyphen_values(true),
                ),
        )
        .subcommand(comando("togli").arg(Arg::new("id").required(true)))
        .subcommand(con_aiuto(comando("ultimo"), "risultato dell'ultimo giro").arg(Arg::new("id").required(true)));
    p.subcommands([giro, pianifica])
}

#[cfg(not(feature = "pianifica"))]
fn pianificazioni(p: Command) -> Command {
    p
}

/// Solo l'analisi degli argomenti, senza eseguire niente (per la pianificazione e i collaudi).
pub fn analizza(argv: &[String]) -> Result<ArgMatches, clap::Error> {
    let mut tutti: Vec<OsString> = vec![OsString::from("organizer")];
    tutti.extend(argv.iter().map(OsString::from));
    parser().try_get_matches_from(tutti)
}

// --- uscita --------------------------------------------------------------------------------------

/// Raccoglie il risultato: testo per l'utente, struttura per `--json`.
struct Uscita<'a> {
    json: bool,
    dati: Map<String, Value>,
    out: &'a mut dyn Write,
}

impl Uscita<'_> {
    fn riga(&mut self, testo: &str) {
        if !self.json {
            let _ = writeln!(self.out, "{testo}");
        }
    }

    fn metti(&mut self, chiave: &str, valore: Value) {
        self.dati.insert(chiave.to_string(), valore);
    }

    fn fine(&mut self) {
        if self.json {
            let testo = serde_json::to_string_pretty(&Value::Object(self.dati.clone())).unwrap_or_default();
            let _ = writeln!(self.out, "{testo}");
        }
    }
}

/// Quello che serve a ogni comando oltre agli argomenti.
struct Contesto {
    ferma: Ferma,
    /// avanzamento sul terminale (solo se stderr e' un terminale e senza `--json`)
    avanzamento: bool,
}

fn conta(fatti: usize, totale: usize) {
    if totale > 0 {
        eprint!("\r{fatti}/{totale}   ");
    }
}

fn conta_mb(fatti: usize, totale: usize, unita: &str) {
    if totale > 0 {
        let riga = format!("{fatti}/{totale} {unita}");
        eprint!("\r{}   ", riga.trim_end());
    }
}

impl Contesto {
    fn av(&self) -> Avanzamento<'static> {
        if self.avanzamento { Some(&conta) } else { None }
    }

    fn av_mb(&self) -> AvanzamentoMb<'static> {
        if self.avanzamento { Some(&conta_mb) } else { None }
    }

    fn fine_avanzamento(&self) {
        if self.avanzamento {
            eprintln!();
        }
    }
}

fn testo(p: &Path) -> String {
    p.display().to_string()
}

/// `str(valore)` di Python per i valori letti dai registri.
fn come_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(altro) => altro.to_string(),
    }
}

/// `repr(float)` di Python: 50.0 resta «50.0», non «50».
fn come_float(x: f64) -> String {
    if x.is_finite() && x.fract() == 0.0 { format!("{x:.1}") } else { format!("{x}") }
}

fn bool_di(m: &ArgMatches, nome: &str) -> bool {
    m.try_get_one::<bool>(nome).ok().flatten().copied().unwrap_or(false)
}

fn percorso_di(m: &ArgMatches, nome: &str) -> PathBuf {
    m.try_get_one::<PathBuf>(nome).ok().flatten().cloned().unwrap_or_default()
}

fn testo_di<'a>(m: &'a ArgMatches, nome: &str) -> &'a str {
    m.try_get_one::<String>(nome).ok().flatten().map_or("", String::as_str)
}

fn elenco_di(m: &ArgMatches, nome: &str) -> Vec<String> {
    m.try_get_one::<Vec<String>>(nome).ok().flatten().cloned().unwrap_or_default()
}

fn numero_di<T: Copy + Send + Sync + 'static>(m: &ArgMatches, nome: &str, altrimenti: T) -> T {
    m.try_get_one::<T>(nome).ok().flatten().copied().unwrap_or(altrimenti)
}

/// Le sottocartelle: `--senza-sottocartelle` dove si entra di default, `--sottocartelle` altrove.
fn sottocartelle(m: &ArgMatches) -> bool {
    match m.try_get_one::<bool>("sottocartelle") {
        Ok(Some(s)) => *s,
        _ => !bool_di(m, "senza-sottocartelle"),
    }
}

fn errori_righe(u: &mut Uscita, errori: &[String]) {
    for e in errori {
        u.riga(&tf("errore: {0}", &[e]));
    }
}

fn esito(errori: &[String]) -> i32 {
    if errori.is_empty() { OK } else { ERRORI }
}

// --- i comandi -----------------------------------------------------------------------------------

fn mostra_gruppi(u: &mut Uscita, gruppi: &[duplicati::Gruppo]) {
    let mut voci = Vec::new();
    let mut liberi: u64 = 0;
    for g in gruppi {
        let togli = g.da_togliere();
        let mut diversi: Vec<String> = g.diversi.iter().map(|p| testo(p)).collect();
        diversi.sort();
        let mut note: Vec<(&PathBuf, &String)> = g.note.iter().collect();
        note.sort();
        let note: Map<String, Value> = note.into_iter().map(|(p, m)| (testo(p), json!(m))).collect();
        voci.push(json!({
            "chiave": g.chiave,
            "tieni": testo(&g.tieni),
            "togli": togli.iter().map(|p| testo(p)).collect::<Vec<_>>(),
            "diversi": diversi,
            "note": note,
        }));
        u.riga(&format!("= {}", g.chiave));
        u.riga(&tf("  tieni: {0}", &[&g.tieni.display()]));
        for p in &togli {
            let mut riga = tf("  togli: {0}", &[&p.display()]);
            if g.diversi.contains(p) {
                riga.push_str(&t("  (non toccato)"));
            }
            if let Some(n) = g.note.get(p) {
                riga.push_str(&format!("  [{n}]"));
            }
            u.riga(&riga);
            if !g.diversi.contains(p) {
                liberi = liberi.saturating_add(g.dimensioni.get(p).copied().unwrap_or(0));
            }
        }
    }
    u.metti("gruppi", Value::Array(voci));
    u.metti("gruppi_n", json!(gruppi.len()));
    u.metti("byte_da_liberare", json!(liberi));
    u.riga(&tf("{0} gruppi, {1} da liberare", &[&gruppi.len(), &analisi::misura(liberi as f64)]));
}

fn togli_gruppi(u: &mut Uscita, c: &Contesto, gruppi: &[duplicati::Gruppo]) -> i32 {
    // stesso nome ma contenuto diverso: mai
    let esclusi: HashSet<PathBuf> = gruppi.iter().flat_map(|g| g.diversi.iter().cloned()).collect();
    let (fatti, errori) = duplicati::togli(gruppi, &esclusi, Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("cestinati", json!(fatti));
    u.metti("errori", json!(errori));
    u.riga(&tf("nel Cestino: {0}", &[&fatti]));
    errori_righe(u, &errori);
    esito(&errori)
}

fn al_cestino(u: &mut Uscita, c: &Contesto, percorsi: &[PathBuf]) -> i32 {
    let (fatti, errori) = pulizia::al_cestino(percorsi, Some(&c.ferma), c.av(), None);
    c.fine_avanzamento();
    u.metti("cestinati", json!(fatti));
    u.metti("errori", json!(errori));
    u.riga(&tf("nel Cestino: {0}", &[&fatti]));
    errori_righe(u, &errori);
    esito(&errori)
}

fn cmd_duplicati(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let sott = sottocartelle(s);
    let ext = elenco_di(s, "ext");
    let criterio = duplicati::Criterio::da_nome(testo_di(s, "criterio"));
    let ferma = Some(&c.ferma);
    let gruppi = match modo {
        "contenuto" => duplicati::per_contenuto(&percorso_di(s, "cartella"), sott, &ext, criterio, ferma, c.av_mb()),
        "nome" => {
            let compressa = if testo_di(s, "compressa") == "compressa" {
                duplicati::Compressa::Compressa
            } else {
                duplicati::Compressa::Originale
            };
            duplicati::per_nome(&percorso_di(s, "cartella"), sott, &ext, criterio, ferma, c.av(), compressa)
        }
        "foto" => {
            foto::simili(&percorso_di(s, "cartella"), sott, &ext, numero_di(s, "soglia", foto::SOGLIA), ferma, c.av())
        }
        "confronto" => {
            duplicati::fra_cartelle(&percorso_di(s, "origine"), &percorso_di(s, "altra"), sott, &ext, ferma, c.av_mb())?
        }
        "ebook" => ebook::per_titolo(
            &percorso_di(s, "cartella"),
            sott,
            &elenco_di(s, "formati"),
            !bool_di(s, "anche-fra-cartelle"),
            bool_di(s, "a-fondo"),
            ferma,
            c.av(),
        )?,
        _ => duplicati::cartelle_doppie(
            &percorso_di(s, "cartella1"),
            &percorso_di(s, "cartella2"),
            testo_di(s, "tieni") != "secondo",
            ferma,
            c.av(),
        )?,
    };
    c.fine_avanzamento();
    mostra_gruppi(u, &gruppi);
    Ok(if bool_di(s, "applica") && !gruppi.is_empty() { togli_gruppi(u, c, &gruppi) } else { OK })
}

fn cmd_integrita(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let rotti = integrita::controlla_tutti(
        &percorso_di(m, "cartella"),
        sottocartelle(m),
        &elenco_di(m, "ext"),
        bool_di(m, "a-fondo"),
        Some(&c.ferma),
        c.av(),
    );
    c.fine_avanzamento();
    u.metti("rotti", Value::Array(rotti.iter().map(|(p, m)| json!({"percorso": testo(p), "motivo": m})).collect()));
    for (p, motivo) in &rotti {
        u.riga(&tf("rotto: {0}  ({1})", &[&p.display(), motivo]));
    }
    u.riga(&tf("{0} file rotti", &[&rotti.len()]));
    if !(bool_di(m, "applica") && !rotti.is_empty()) {
        return OK;
    }
    let percorsi: Vec<PathBuf> = rotti.into_iter().map(|(p, _)| p).collect();
    al_cestino(u, c, &percorsi)
}

fn cmd_pulizia(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let cartella = percorso_di(s, "cartella");
    let (piano, tipo) = match modo {
        "tieni" => (pulizia::piano_tieni_solo(&cartella, &elenco_di(s, "ext"), sottocartelle(s))?, "togli"),
        "data" => {
            let da = s.try_get_one::<NaiveDate>("da").ok().flatten().copied();
            let a = s.try_get_one::<NaiveDate>("a").ok().flatten().copied();
            let (Some(da), Some(a)) = (da, a) else { return Ok(USO) };
            (pulizia::piano_per_data(&cartella, da, a, &elenco_di(s, "ext"), sottocartelle(s))?, "togli")
        }
        _ => (pulizia::piano_cartelle_vuote(&cartella), "vuota"),
    };
    u.metti("piano", json!(piano.iter().map(|p| testo(p)).collect::<Vec<_>>()));
    for p in &piano {
        u.riga(&format!("{tipo}: {}", p.display()));
    }
    u.riga(&tf("{0} da mandare al Cestino", &[&piano.len()]));
    if !(bool_di(s, "applica") && !piano.is_empty()) {
        return Ok(OK);
    }
    Ok(al_cestino(u, c, &piano))
}

fn cmd_sposta(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let Some((modo, s)) = m.subcommand() else { return USO };
    let sorgente = percorso_di(s, "sorgente");
    let destinazione = percorso_di(s, "destinazione");
    let ext = elenco_di(s, "ext");
    let sott = sottocartelle(s);
    let piano = match modo {
        "raccogli" => sposta::piano_raccogli(&sorgente, &destinazione, &ext, sott),
        "az" => sposta::piano_smista_az(&sorgente, &destinazione, &ext, sott),
        "estensione" => sposta::piano_smista_estensione(&sorgente, &destinazione, &ext, sott),
        _ => sposta::piano_smista_data(&sorgente, &destinazione, &ext, sott),
    };
    u.metti("piano", json!(piano.iter().map(|(a, b)| [testo(a), testo(b)]).collect::<Vec<_>>()));
    for (a, b) in &piano {
        u.riga(&format!("{} -> {}", a.display(), b.display()));
    }
    let copia = bool_di(s, "copia");
    let quanti = if copia { "{0} file da copiare" } else { "{0} file da spostare" };
    u.riga(&tf(quanti, &[&piano.len()]));
    if !(bool_di(s, "applica") && !piano.is_empty()) {
        return OK;
    }
    let vuote = bool_di(s, "togli-vuote").then_some(sorgente.as_path());
    let r = sposta::esegui(&piano, copia, vuote, Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("fatti", json!(r.fatti));
    u.metti("errori", json!(r.errori));
    u.metti("registro", r.registro.as_ref().map_or(Value::Null, |p| json!(testo(p))));
    let mut riga = tf("fatti: {0}", &[&r.fatti]);
    if let Some(reg) = &r.registro {
        riga.push_str(&tf(", registro: {0}", &[&reg.display()]));
    }
    u.riga(&riga);
    errori_righe(u, &r.errori);
    esito(&r.errori)
}

fn cmd_impronte(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let cartella = percorso_di(s, "cartella");
    if modo == "crea" {
        let r = impronte::crea(&cartella, sottocartelle(s), Some(&c.ferma), c.av_mb())?;
        c.fine_avanzamento();
        u.metti("file", json!(r.file));
        u.metti("nuovi", json!(r.nuovi));
        u.metti("tolti", json!(r.tolti));
        u.riga(&tf("impronte di {0} file ({1} lette ora, {2} tolte)", &[&r.file, &r.nuovi, &r.tolti]));
        return Ok(OK);
    }
    let r = impronte::verifica(&cartella, Some(&c.ferma), c.av_mb())?;
    c.fine_avanzamento();
    u.metti("controllati", json!(r.controllati));
    let elenchi = [
        ("rovinati", "rovinato", &r.rovinati),
        ("modificati", "modificato", &r.modificati),
        ("mancanti", "mancante", &r.mancanti),
        ("nuovi", "nuovo", &r.nuovi),
        ("illeggibili", "illeggibile", &r.illeggibili),
    ];
    for (nome, _, voci) in &elenchi {
        u.metti(nome, json!(voci));
    }
    for (_, uno, voci) in &elenchi {
        let uno = t(uno);
        for rel in voci.iter() {
            u.riga(&format!("{uno}: {rel}"));
        }
    }
    u.riga(&tf(
        "{0} controllati, {1} rovinati, {2} modificati, {3} mancanti, {4} nuovi",
        &[&r.controllati, &r.rovinati.len(), &r.modificati.len(), &r.mancanti.len(), &r.nuovi.len()],
    ));
    Ok(OK)
}

fn cmd_archivi(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let Some((modo, s)) = m.subcommand() else { return USO };
    let cartella = percorso_di(s, "cartella");
    let estrae = modo == "estrai";
    let mut voci = Vec::new();
    let mut rifiutati: Vec<String> = Vec::new();
    if estrae {
        for p in archivi::trova(&cartella, sottocartelle(s)) {
            match archivi::controlla(&p) {
                Ok(r) => {
                    u.riga(&tf("{0}: {1} file, {2}", &[&p.display(), &r.file, &analisi::misura(r.byte as f64)]));
                    voci.push(p);
                }
                Err(e) => {
                    let nome = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    rifiutati.push(format!("{nome}: {e}"));
                    u.riga(&tf("non si estrae: {0}: {1}", &[&p.display(), &e]));
                }
            }
        }
    } else {
        voci = sicuro::tutti(&cartella, false, None)
            .filter(|p| p.is_dir() && sicuro::tutti(p, true, None).any(|x| x.is_file()))
            .collect();
        voci.sort();
        for p in &voci {
            u.riga(&testo(p));
        }
    }
    u.metti("trovati", json!(voci.iter().map(|p| testo(p)).collect::<Vec<_>>()));
    u.metti("rifiutati", json!(rifiutati));
    let quanti = if estrae { "{0} da estrarre, {1} rifiutati" } else { "{0} da chiudere in zip, {1} rifiutati" };
    u.riga(&tf(quanti, &[&voci.len(), &rifiutati.len()]));
    if !(bool_di(s, "applica") && !voci.is_empty()) {
        return esito(&rifiutati);
    }
    let modo = if estrae { archivi::Modo::Estrai } else { archivi::Modo::Comprimi };
    let r = archivi::esegui(&voci, modo, bool_di(s, "cestina"), Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("fatti", json!(r.fatti.iter().map(|x| testo(&x.1)).collect::<Vec<_>>()));
    u.metti("cestinati", json!(r.cestinati));
    u.metti("errori", json!(r.errori));
    u.riga(&tf("fatti: {0}, originali nel Cestino: {1}", &[&r.fatti.len(), &r.cestinati]));
    errori_righe(u, &r.errori);
    if r.errori.is_empty() && rifiutati.is_empty() { OK } else { ERRORI }
}

fn cmd_immagini(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let qualita = numero_di(m, "qualita", 90i64);
    let Ok(qualita) =
        u8::try_from(qualita).map_err(|_| ()).and_then(|q| if (30..=100).contains(&q) { Ok(q) } else { Err(()) })
    else {
        u.riga(&t("errore: --qualita fra 30 e 100"));
        return ERRORI;
    };
    let dati = immagini::Dati::da_nome(testo_di(m, "dati")).unwrap_or(immagini::Dati::Tieni);
    let sostituisci = bool_di(m, "sostituisci");
    let piano =
        m.try_get_one::<String>("formato").ok().flatten().map(|f| immagini::Formato::da_nome(f)).transpose().and_then(
            |formato| {
                immagini::piano(
                    &percorso_di(m, "cartella"),
                    sottocartelle(m),
                    formato,
                    numero_di(m, "lato", 0u32),
                    dati,
                    sostituisci,
                )
            },
        );
    let voci = match piano {
        Ok(v) => v,
        Err(e) => {
            u.riga(&tf("errore: {0}", &[&e]));
            return ERRORI;
        }
    };
    let (pronte, saltate): (Vec<immagini::Voce>, Vec<immagini::Voce>) =
        voci.into_iter().partition(|v| v.salta.is_empty());
    let dest = |v: &immagini::Voce| v.dest.as_deref().map(testo).unwrap_or_default();
    for v in &pronte {
        let nome =
            v.dest.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        u.riga(&format!("{} -> {nome}: {}", v.p.display(), v.cosa));
    }
    u.metti(
        "da_fare",
        Value::Array(pronte.iter().map(|v| json!({"file": testo(&v.p), "diventa": dest(v), "cosa": v.cosa})).collect()),
    );
    u.metti("saltate", Value::Array(saltate.iter().map(|v| json!({"file": testo(&v.p), "motivo": v.salta})).collect()));
    u.riga(&tf("{0} da fare, {1} saltate", &[&pronte.len(), &saltate.len()]));
    if !(bool_di(m, "applica") && !pronte.is_empty()) {
        return OK;
    }
    let r = immagini::esegui(&pronte, dati, qualita, sostituisci, Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("fatte", json!(r.fatti.len()));
    u.metti("prima", json!(r.prima));
    u.metti("dopo", json!(r.dopo));
    u.metti("errori", json!(r.errori));
    u.riga(&tf(
        "fatte: {0}, da {1} a {2}",
        &[&r.fatti.len(), &analisi::misura(r.prima as f64), &analisi::misura(r.dopo as f64)],
    ));
    errori_righe(u, &r.errori);
    esito(&r.errori)
}

fn cmd_nomi(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let voci = nomi::cerca(&percorso_di(m, "cartella"), sottocartelle(m), bool_di(m, "vuoti"), Some(&c.ferma), c.av());
    c.fine_avanzamento();
    for v in &voci {
        let mut riga = format!("{}: {}", nomi::descrizione(v.problema), nomi::corto(&v.percorso));
        if !v.nuovo.is_empty() {
            riga.push_str(&format!(" -> {}", v.nuovo));
        }
        u.riga(&riga);
    }
    u.metti(
        "trovati",
        Value::Array(
            voci.iter()
                .map(|v| json!({"percorso": nomi::corto(&v.percorso), "problema": v.problema, "diventa": v.nuovo}))
                .collect(),
        ),
    );
    u.riga(&tf("{0} trovati", &[&voci.len()]));
    let da_fare: Vec<nomi::Voce> =
        voci.into_iter().filter(|v| nomi::RINOMINA.contains(&v.problema) || v.problema == "vuoto").collect();
    if !(bool_di(m, "applica") && !da_fare.is_empty()) {
        return OK;
    }
    let r = nomi::sistema(&da_fare, Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("rinominati", json!(r.rinominati.len()));
    u.metti("cestinati", json!(r.cestinati));
    u.metti("errori", json!(r.errori));
    u.riga(&tf("rinominati: {0}, nel Cestino: {1}", &[&r.rinominati.len(), &r.cestinati]));
    errori_righe(u, &r.errori);
    esito(&r.errori)
}

fn cmd_analisi(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    let r = analisi::analizza(&percorso_di(m, "cartella"), Some(&c.ferma), c.av(), numero_di(m, "grandi", 50usize));
    c.fine_avanzamento();
    u.metti("file", json!(r.file));
    u.metti("byte", json!(r.byte));
    u.metti(
        "estensioni",
        Value::Array(r.estensioni.iter().map(|(e, n, s)| json!({"estensione": e, "file": n, "byte": s})).collect()),
    );
    u.metti("grandi", Value::Array(r.grandi.iter().map(|(s, p)| json!({"byte": s, "percorso": testo(p)})).collect()));
    u.riga(&tf("{0} file, {1}", &[&r.file, &analisi::misura(r.byte as f64)]));
    for (e, n, s) in r.estensioni.iter().take(20) {
        u.riga(&tf("  {0:<12} {1:>8} file  {2:>10}", &[e, n, &analisi::misura(*s as f64)]));
    }
    if let Ok(Some(csv)) = m.try_get_one::<PathBuf>("csv") {
        analisi::esporta_csv(&r, csv)?;
        u.riga(&tf("CSV: {0}", &[&csv.display()]));
    }
    Ok(OK)
}

fn cmd_confronta(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    let a = percorso_di(m, "a");
    let b = percorso_di(m, "b");
    let r = confronto::confronta(&a, &b, &elenco_di(m, "ext"), bool_di(m, "a-fondo"), Some(&c.ferma), c.av())?;
    c.fine_avanzamento();
    u.metti("uguali", json!(r.uguali));
    u.metti("percentuale", json!(r.percentuale));
    u.metti("solo_a", json!(r.solo_a.iter().map(|v| v.rel.clone()).collect::<Vec<_>>()));
    u.metti("solo_b", json!(r.solo_b.iter().map(|v| v.rel.clone()).collect::<Vec<_>>()));
    u.metti("diversi", json!(r.diversi.iter().map(|v| v.rel.clone()).collect::<Vec<_>>()));
    u.riga(&tf("uguali: {0} ({1}%)", &[&r.uguali, &come_float(r.percentuale)]));
    for (etichetta, voci) in [(t("solo in A"), &r.solo_a), (t("solo in B"), &r.solo_b)] {
        for v in voci {
            u.riga(&format!("{etichetta}: {}", v.rel));
        }
    }
    for v in &r.diversi {
        u.riga(&tf("diverso: {0}", &[&v.rel]));
    }
    if r.incompleto {
        u.riga(&t("confronto incompleto: fermato o cartelle non lette"));
    }
    let applica = bool_di(m, "applica");
    if bool_di(m, "specchio") {
        let azioni = match confronto::piano_specchio(&r, &b, bool_di(m, "togli-extra")) {
            Ok(x) => x,
            Err(e) => {
                u.riga(&tf("errore: {0}", &[&e]));
                return Ok(ERRORI);
            }
        };
        let quanti = |f: fn(&confronto::Azione) -> bool| azioni.iter().filter(|x| f(x)).count();
        let copia = quanti(|x| matches!(x, confronto::Azione::Copia { .. }));
        let aggiorna = quanti(|x| matches!(x, confronto::Azione::Aggiorna { .. }));
        let togli = quanti(|x| matches!(x, confronto::Azione::Togli { .. }));
        u.metti("da_copiare", json!(copia));
        u.metti("da_aggiornare", json!(aggiorna));
        u.metti("da_togliere", json!(togli));
        u.riga(&tf(
            "specchio di A in B: {0} da copiare, {1} da aggiornare, {2} da togliere",
            &[&copia, &aggiorna, &togli],
        ));
        if !(applica && !azioni.is_empty()) {
            return Ok(OK);
        }
        let s = confronto::esegui_specchio(&azioni, Some(&c.ferma), c.av(), Some(&b));
        c.fine_avanzamento();
        u.metti("copiati", json!(s.copiati));
        u.metti("aggiornati", json!(s.aggiornati));
        u.metti("tolti", json!(s.tolti));
        u.metti("errori", json!(s.errori));
        u.riga(&tf("copiati: {0}, aggiornati: {1}, tolti: {2}", &[&s.copiati, &s.aggiornati, &s.tolti]));
        errori_righe(u, &s.errori);
        return Ok(esito(&s.errori));
    }
    let (in_a, in_b) = (bool_di(m, "copia-in-a"), bool_di(m, "copia-in-b"));
    if !(in_a || in_b) {
        return Ok(OK);
    }
    let piano = if in_b { confronto::piano_copia(&r.solo_a, &b)? } else { confronto::piano_copia(&r.solo_b, &a)? };
    u.riga(&tf("{0} file da copiare", &[&piano.len()]));
    if !(applica && !piano.is_empty()) {
        return Ok(OK);
    }
    let e = sposta::esegui(&piano, true, None, Some(&c.ferma), c.av());
    c.fine_avanzamento();
    u.metti("copiati", json!(e.fatti));
    u.metti("errori", json!(e.errori));
    u.riga(&tf("copiati: {0}", &[&e.fatti]));
    errori_righe(u, &e.errori);
    Ok(esito(&e.errori))
}

fn cmd_spazio(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> i32 {
    let r = spazio::cartelle(&percorso_di(m, "cartella"), Some(&c.ferma), c.av(), numero_di(m, "grandi", 20usize));
    c.fine_avanzamento();
    u.metti("file", json!(r.file));
    u.metti("byte", json!(r.byte));
    u.metti(
        "cartelle",
        Value::Array(r.voci.iter().map(|(n, b, q)| json!({"nome": n, "byte": b, "file": q})).collect()),
    );
    u.metti("grandi", Value::Array(r.grandi.iter().map(|(b, p)| json!({"byte": b, "percorso": testo(p)})).collect()));
    u.riga(&tf("{0} file, {1}", &[&r.file, &analisi::misura(r.byte as f64)]));
    for (n, b, q) in r.voci.iter().take(30) {
        u.riga(&tf("  {0:>10}  {1:>7} file  {2}", &[&analisi::misura(*b as f64), q, n]));
    }
    for (b, p) in &r.grandi {
        u.riga(&format!("  {:>10}  {}", analisi::misura(*b as f64), p.display()));
    }
    OK
}

fn cmd_rapporto(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::rapporto;
    let r = rapporto::fai(&percorso_di(m, "cartella"), &c.ferma, c.av())?;
    c.fine_avanzamento();
    u.metti("in_breve", json!(rapporto::in_breve(&r)));
    u.metti("totale", json!(r.adesso.totale));
    u.metti("confronto_con", json!(r.prima.as_ref().map(|p| p.giorno.clone())));
    let cambi = r.cambi.iter().map(|(n, b, d)| json!({"nome": n, "byte": b, "differenza": d})).collect();
    u.metti("cartelle", Value::Array(cambi));
    u.metti("da_liberare", json!(r.liberabile));
    for riga in rapporto::in_testo(&r).lines() {
        u.riga(riga);
    }
    Ok(OK)
}

fn cmd_scadenze(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::scadenze;
    let (mut scaduti, mut problemi): (Vec<scadenze::Scaduto>, Vec<String>) = Default::default();
    for r in scadenze::carica() {
        match scadenze::scaduti(&r, &c.ferma) {
            Ok(v) => scaduti.extend(v.into_iter().filter(|x| !scaduti.iter().any(|s| s.file == x.file)).collect::<Vec<_>>()),
            Err(Errore::Annullato) => return Err(Errore::Annullato),
            Err(e) => problemi.push(format!("{}: {e}", r.cartella.display())),
        }
    }
    let byte: u64 = scaduti.iter().map(|s| s.byte).sum();
    let breve = tf("{0} file scaduti, {1}.", &[&scaduti.len(), &analisi::misura(byte as f64)]);
    u.metti("in_breve", json!(breve));
    u.metti("scaduti", Value::Array(scaduti.iter().map(|s| json!({"percorso": testo(&s.file), "giorni": s.giorni, "byte": s.byte})).collect()));
    for s in &scaduti {
        u.riga(&format!("{:>6}  {:>10}  {}", s.giorni, analisi::misura(s.byte as f64), s.file.display()));
    }
    u.riga(&breve);
    if m.get_flag("applica") {
        let (fatti, errori) = scadenze::esegui(&scaduti, Some(&c.ferma), c.av());
        c.fine_avanzamento();
        u.metti("cestinati", json!(fatti));
        u.riga(&tf("{0} file nel Cestino.", &[&fatti]));
        problemi.extend(errori);
    }
    for p in &problemi {
        u.riga(&tf("problema: {0}", &[p]));
    }
    u.metti("problemi", json!(problemi));
    Ok(if problemi.is_empty() { OK } else { ERRORI })
}

fn cmd_dischi(u: &mut Uscita, m: &ArgMatches) -> Esito<i32> {
    use crate::smart::{self, Giudizio};
    let dischi = smart::leggi(false)?;
    let mut malati = 0;
    let mut voci = Vec::new();
    for d in &dischi {
        let (g, motivi) = d.giudizio();
        let parola = match g {
            Giudizio::Buono => t("sta bene"),
            Giudizio::NonSiSa => t("non si sa"),
            Giudizio::Attenzione => t("da tenere d'occhio"),
            Giudizio::Pericolo => t("IN PERICOLO"),
        };
        malati += i32::from(g == Giudizio::Pericolo);
        voci.push(json!({"nome": d.nome, "byte": d.byte, "giudizio": parola, "motivi": motivi}));
        u.riga(format!("{}  {}  {parola}  {}", d.nome, analisi::misura(d.byte as f64), motivi.join("; ")).trim_end());
    }
    u.metti("in_breve", json!(tf("{0} dischi controllati.", &[&dischi.len()])));
    u.metti("dischi", Value::Array(voci));
    if m.get_flag("avvisa") {
        let testo = |avvisi: &[String]| {
            tf("Copia subito altrove i file importanti: questi dischi possono rompersi.\n{0}", &[&avvisi.join("\n")])
        };
        // si aspetta l'esito: il programma finisce subito, e un avviso non partito si ripete
        let avvisi = smart::peggiorati(&dischi, &cartella_dati().join("dischi_salute.json"), |a| {
            crate::notifica::manda_ora(&t("Salute dei dischi"), &testo(a))
        });
        if !avvisi.is_empty() {
            u.riga(&testo(&avvisi));
        }
    }
    Ok(if malati == 0 { OK } else { ERRORI })
}

/// Il file dove `osserva` ricorda i file visti: `watch_<sha1 del percorso vero>.json`, lo stesso
/// nome di Python (`Path.resolve()`), cosi' lo stato di prima non si perde.
fn file_stato(cartella: &Path) -> PathBuf {
    use sha1::{Digest, Sha1};
    let vero = fs::canonicalize(cartella)
        .map_or_else(|_| sicuro::assoluto(cartella), |p| PathBuf::from(nomi::corto(&testo(&p))));
    let impronta = Sha1::digest(testo(&vero).as_bytes());
    let esa: String = impronta.iter().map(|b| format!("{b:02x}")).collect();
    let corta: String = esa.chars().take(10).collect();
    cartella_dati().join(format!("watch_{corta}.json"))
}

fn cmd_osserva(u: &mut Uscita, c: &Contesto, m: &ArgMatches, err: &mut dyn Write) -> i32 {
    let cartella = percorso_di(m, "cartella");
    let destinazione = percorso_di(m, "destinazione");
    let regola = testo_di(m, "regola").to_string();
    let ext = elenco_di(m, "ext");
    let automatico = bool_di(m, "automatico");
    let ogni = numero_di(m, "ogni", 10.0f64).max(0.2);
    let stabile = numero_di(m, "stabile", 10.0f64);
    let massimo = usize::try_from(numero_di(m, "massimo", 50i64).max(1)).unwrap_or(1);
    let una_volta = bool_di(m, "una-volta");
    let stato_file = m.try_get_one::<PathBuf>("stato").ok().flatten().cloned().unwrap_or_else(|| file_stato(&cartella));
    let letto: Option<osserva::Stato> = fs::read_to_string(&stato_file)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .and_then(|v| serde_json::from_value(v).ok());
    let mut nuovo = letto.is_none();
    let mut stato = letto.unwrap_or_default();
    let mut annunciati: HashSet<PathBuf> = HashSet::new();
    let (mut totale, mut sbagli) = (0usize, 0usize);
    let avviso = if automatico {
        "Osservo {0} (automatico). Ctrl+C per fermare."
    } else {
        "Osservo {0} (solo avvisi). Ctrl+C per fermare."
    };
    let _ = writeln!(err, "{}", tf(avviso, &[&cartella.display()]));
    loop {
        let mut pronti = osserva::passo(&cartella, &mut stato, None, stabile, nuovo, &ext);
        nuovo = false;
        pronti.truncate(massimo);
        let mosse = if pronti.is_empty() {
            Vec::new()
        } else {
            match osserva::piano(&pronti, &regola, &destinazione) {
                Ok(x) => x,
                Err(e) => {
                    u.riga(&tf("errore: {0}", &[&e]));
                    sbagli += 1;
                    Vec::new()
                }
            }
        };
        if automatico && !mosse.is_empty() {
            let r = sposta::esegui(&mosse, false, None, Some(&c.ferma), None);
            totale += r.fatti;
            let mut riga = tf("spostati {0}", &[&r.fatti]);
            if let Some(reg) = &r.registro {
                riga.push_str(&tf(", registro: {0}", &[&reg.display()]));
            }
            u.riga(&riga);
            sbagli += r.errori.len();
            errori_righe(u, &r.errori);
        } else {
            for (da, a) in &mosse {
                if annunciati.insert(da.clone()) {
                    u.riga(&tf("da spostare: {0} -> {1}", &[&da.display(), &a.display()]));
                }
            }
        }
        if let Ok(testo) = serde_json::to_string(&stato) {
            let tmp = stato_file.with_extension("tmp");
            if fs::write(&tmp, testo).is_ok() {
                // os.replace: qui sovrascrivere il vecchio stato e' proprio quello che serve
                let _ = fs::rename(&tmp, &stato_file);
            }
        }
        if una_volta || aspetta(&c.ferma, ogni) {
            break;
        }
    }
    u.metti("spostati", json!(totale));
    u.metti("errori", json!(sbagli));
    if sbagli > 0 { ERRORI } else { OK }
}

/// `evento.wait(secondi)`: vero se e' arrivato lo stop.
fn aspetta(ferma: &Ferma, secondi: f64) -> bool {
    let fine = Instant::now() + Duration::from_secs_f64(secondi.clamp(0.0, 86_400.0));
    while Instant::now() < fine {
        if ferma.richiesto() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100).min(fine.saturating_duration_since(Instant::now())));
    }
    ferma.richiesto()
}

fn cmd_storico(u: &mut Uscita) -> i32 {
    let voci = sicuro::elenco_registri();
    let mut uscita = Vec::new();
    for d in &voci {
        let elementi = ["voci", "mosse", "tag"].iter().find_map(|k| d.get(*k)).map_or(0, |v| match v {
            Value::Array(a) => a.len(),
            Value::Object(o) => o.len(),
            Value::String(s) => s.chars().count(),
            _ => 0,
        });
        let annullato = d.get("annullato").is_some_and(|v| match v {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::String(s) => !s.is_empty(),
            Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
        });
        uscita.push(json!({
            "file": d.get("file").cloned().unwrap_or(Value::Null),
            "quando": d.get("quando").cloned().unwrap_or(Value::Null),
            "tipo": d.get("tipo").cloned().unwrap_or(Value::Null),
            "descrizione": d.get("descrizione").cloned().unwrap_or_else(|| json!("")),
            "annullato": annullato,
            "elementi": elementi,
        }));
        let stato = if annullato { t("annullato") } else { t("attivo") };
        let descrizione = d.get("descrizione").map_or_else(String::new, |v| come_str(Some(v)));
        u.riga(&format!(
            "{}  {:<8} {:<9} {}  [{}]",
            come_str(d.get("quando")),
            come_str(d.get("tipo")),
            stato,
            descrizione,
            come_str(d.get("file"))
        ));
    }
    u.metti("registri", Value::Array(uscita));
    OK
}

fn cmd_annulla(u: &mut Uscita, m: &ArgMatches, err: &mut dyn Write) -> Esito<i32> {
    let registro = percorso_di(m, "registro");
    let solo = elenco_di(m, "solo");
    let (rimessi, problemi) = if solo.is_empty() {
        sicuro::annulla_registro(&registro)?
    } else {
        let testo = fs::read_to_string(&registro)?;
        let valore: Value = serde_json::from_str(&testo).map_err(|e| Errore::valore(e.to_string()))?;
        let mut d = match valore {
            Value::Object(d) if d.get("tipo").and_then(Value::as_str) == Some("cestino") => d,
            _ => {
                let _ = writeln!(err, "{}", t("errore: --solo vale solo per i giri «cestino»"));
                return Ok(USO);
            }
        };
        let indici = solo
            .iter()
            .map(|x| x.parse::<usize>().map_err(|e| Errore::valore(format!("{x}: {e}"))))
            .collect::<Esito<Vec<usize>>>()?;
        sicuro::annulla_cestino(&registro, &mut d, Some(&indici))?
    };
    u.metti("rimessi", json!(rimessi));
    u.metti("problemi", json!(problemi));
    u.riga(&tf("rimessi: {0}", &[&rimessi]));
    for e in &problemi {
        u.riga(&tf("problema: {0}", &[e]));
    }
    Ok(if problemi.is_empty() { OK } else { ERRORI })
}

fn esegui(u: &mut Uscita, c: &Contesto, m: &ArgMatches, err: &mut dyn Write) -> Esito<i32> {
    let Some((comando, s)) = m.subcommand() else { return Ok(USO) };
    match comando {
        "duplicati" => cmd_duplicati(u, c, s),
        "integrita" => Ok(cmd_integrita(u, c, s)),
        "pulizia" => cmd_pulizia(u, c, s),
        "sposta" => Ok(cmd_sposta(u, c, s)),
        "impronte" => cmd_impronte(u, c, s),
        "archivi" => Ok(cmd_archivi(u, c, s)),
        "immagini" => Ok(cmd_immagini(u, c, s)),
        "nomi" => Ok(cmd_nomi(u, c, s)),
        "analisi" => cmd_analisi(u, c, s),
        "confronta" => cmd_confronta(u, c, s),
        "spazio" => Ok(cmd_spazio(u, c, s)),
        "rapporto" => cmd_rapporto(u, c, s),
        "scadenze" => cmd_scadenze(u, c, s),
        "dischi" => cmd_dischi(u, s),
        "osserva" => Ok(cmd_osserva(u, c, s, err)),
        #[cfg(feature = "pianifica")]
        "giro" | "pianifica" => pianificazione(u, comando, s),
        "storico" => Ok(cmd_storico(u)),
        "annulla" => cmd_annulla(u, s, err),
        _ => Ok(USO),
    }
}

#[cfg(feature = "pianifica")]
fn pianificazione(u: &mut Uscita, comando: &str, m: &ArgMatches) -> Esito<i32> {
    use crate::pianifica;
    if comando == "giro" {
        let d = pianifica::giro(testo_di(m, "id"), &pianifica::esegui_cli)?;
        for k in ["id", "nome", "quando", "codice"] {
            u.metti(k, d.get(k).cloned().unwrap_or(Value::Null));
        }
        u.riga(&pianifica::riassunto(Some(&d)));
        // il codice del comando pianificato: l'Utilita' di pianificazione / systemd mostrano l'esito vero
        let codice = d.get("codice").and_then(Value::as_i64).and_then(|c| i32::try_from(c).ok());
        return Ok(match codice {
            Some(c @ (OK | ERRORI | USO)) => c,
            _ => ERRORI,
        });
    }
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    match modo {
        "elenco" => {
            let jobs = pianifica::carica();
            let mut voci = Vec::new();
            for j in &jobs {
                let ultimo = pianifica::riassunto(pianifica::ultimo(&j.id).as_ref());
                let mut v = serde_json::to_value(j).unwrap_or(Value::Null);
                if let Value::Object(o) = &mut v {
                    o.insert("ultimo".to_string(), json!(ultimo));
                }
                voci.push(v);
                let azione = match &j.azione {
                    None => String::new(),
                    Some(pianifica::Azione::Cestino) => format!("  {}", t("manda al Cestino")),
                    Some(pianifica::Azione::Sposta { cartella }) => {
                        format!("  {}: {cartella}", t("sposta in cartella"))
                    }
                    Some(pianifica::Azione::Elimina) => format!("  {}", t("elimina per sempre")),
                };
                let riga = tf("{0}  ogni giorno alle {1}  {2}  [{3}]", &[&j.id, &j.ora, &j.nome, &ultimo]);
                u.riga(&(riga + &azione));
            }
            u.metti("pianificazioni", Value::Array(voci));
        }
        "aggiungi" => {
            let cmd: Vec<String> = s
                .try_get_many::<String>("cmd")
                .ok()
                .flatten()
                .map(|v| v.filter(|a| *a != "--").cloned().collect())
                .unwrap_or_default();
            let j = pianifica::aggiungi(testo_di(s, "nome"), testo_di(s, "ora"), &cmd)?;
            u.metti("id", json!(j.id));
            u.riga(&tf("pianificata {0}: ogni giorno alle {1}, solo anteprima", &[&j.id, &j.ora]));
        }
        "togli" => {
            let tolta = pianifica::togli(testo_di(s, "id"))?;
            u.metti("tolta", json!(tolta));
            u.riga(&if tolta { t("tolta") } else { t("non c'era") });
        }
        _ => {
            let d = pianifica::ultimo(testo_di(s, "id"));
            u.metti("ultimo", d.clone().map_or(Value::Null, Value::Object));
            u.riga(&pianifica::riassunto(d.as_ref()));
        }
    }
    Ok(OK)
}

// --- ingresso ------------------------------------------------------------------------------------

/// Esegue la riga di comando scrivendo su `out` e `err`: restituisce il codice di uscita.
/// `terminale`: avanzamento su stderr (solo da un terminale vero).
pub fn esegui_con(argv: &[String], out: &mut dyn Write, err: &mut dyn Write, ferma: &Ferma, terminale: bool) -> i32 {
    let m = match analizza(argv) {
        Ok(m) => m,
        Err(e) => {
            let testo = e.render().to_string();
            if e.use_stderr() {
                let _ = write!(err, "{testo}");
            } else {
                let _ = write!(out, "{testo}");
            }
            return e.exit_code();
        }
    };
    let json = bool_di(&m, "json");
    let c = Contesto { ferma: ferma.clone(), avanzamento: terminale && !json };
    let osserva = m.subcommand_name() == Some("osserva");
    let mut u = Uscita { json, dati: Map::new(), out };
    sicuro::azzera_storti();
    match esegui(&mut u, &c, &m, err) {
        Ok(codice) => {
            let storti = sicuro::annuncia_storti();
            if !storti.is_empty() {
                u.metti("nomi_saltati", json!(storti));
                let _ = writeln!(err, "{storti}");
            }
            u.fine();
            if ferma.richiesto() && !osserva {
                let _ = writeln!(err, "{}", t("Fermato."));
                return ERRORI;
            }
            codice
        }
        Err(e) => {
            let _ = writeln!(err, "{}", tf("errore: {0}", &[&e]));
            if matches!(e, Errore::Valore(_)) { USO } else { ERRORI }
        }
    }
}

/// `core.cli.main`: la riga di comando vera, su stdout e stderr. Ctrl+C ferma il lavoro (il
/// risultato parziale resta); un secondo Ctrl+C chiude subito.
pub fn main(argv: &[String]) -> i32 {
    let ferma = Ferma::nuovo();
    let per_segnale = ferma.clone();
    let _ = ctrlc::set_handler(move || {
        if per_segnale.richiesto() {
            std::process::exit(ERRORI);
        }
        per_segnale.ferma();
    });
    let terminale = io::stderr().is_terminal();
    let mut out = io::stdout().lock();
    let mut err = io::stderr();
    let codice = esegui_con(argv, &mut out, &mut err, &ferma, terminale);
    let _ = out.flush();
    codice
}
