// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Riga di comando: le stesse funzioni della finestra, senza finestra (`core/cli.py`).
//! Regola unica: senza `--applica` mostra solo l'anteprima e non tocca niente.
//! Eliminare = sempre Cestino. Ctrl+C ferma il lavoro e lascia il risultato parziale.
//! Codici di uscita: 0 ok, 1 errori durante l'azione, 2 uso sbagliato.
//!
//! Il parser e' clap senza abbreviazioni delle opzioni («--appl» non vale «--applica»: la
//! pianificazione controlla i nomi esatti), come `allow_abbrev=False` di argparse.

use std::collections::{HashMap, HashSet};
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
use crate::sicuro::rimessi::Firma;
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
        )
        .arg(bandiera("veloce").help(t("un disco NTFS intero (C:\\) letto dal suo indice: più veloce, chiede il permesso di amministratore")));

    let rapporto = con_aiuto(comando("rapporto"), "spazio occupato, cosa è cresciuto dall'ultima volta e cosa si può liberare")
        .arg(posizionale_cartella("cartella"));
    let scadenze = con_aiuto(comando("scadenze"), "i file scaduti secondo le regole della sezione Scadenze")
        .arg(bandiera("applica").help(t("manda i file scaduti nel Cestino")));
    let dischi = con_aiuto(comando("dischi"), "salute dei dischi (SMART)")
        .arg(bandiera("avvisa").help(t("manda un avviso del sistema se un disco è peggiorato")));

    let dispositivi = con_aiuto(comando("dispositivi"), "i dispositivi del computer, i loro driver e che cosa non va")
        .arg(bandiera("tutti").help(t("anche quelli che funzionano")))
        .arg(bandiera("nuovi").help(t("chiede a Windows Update quali driver offre, senza installarli")))
        .arg(Arg::new("copia").long("copia").value_name("CARTELLA").value_parser(percorso).help(t("salva qui una copia dei driver aggiunti a Windows")));
    let recupera = con_aiuto(comando("recupera"), "trova e salva i file cancellati da un disco NTFS, FAT32 o exFAT")
        .arg(Arg::new("disco").required(true).help(t("la lettera del disco (D:) o il file con la sua immagine")))
        .arg(Arg::new("cerca").long("cerca").value_name("TESTO").help(t("solo i file con questo testo nel nome o nella cartella")))
        .arg(Arg::new("in").long("in").value_name("CARTELLA").value_parser(percorso).help(t("salva i file trovati qui, su un altro disco")))
        .arg(bandiera("anche-persi").help(t("elenca anche i file ormai riscritti")))
        .arg(bandiera("profondo").help(t("cerca anche dal contenuto in tutto lo spazio libero: può durare ore, Ctrl+C si ferma e tiene i trovati")));

    let salva = con_aiuto(comando("salva"), crate::lingua::segna("salva i file da un disco che cede su un altro disco (l'origine si legge soltanto)"))
        .arg(Arg::new("origine").required(true).num_args(1..).value_parser(percorso).help(t("le unità o le cartelle da salvare")))
        .arg(Arg::new("in").long("in").value_name("CARTELLA").value_parser(percorso).help(t("salva qui, su un altro disco")))
        .arg(Arg::new("prima").long("prima").value_name("CARTELLA").action(ArgAction::Append).help(t("questa cartella per prima (si può ripetere)")))
        .arg(bandiera("applica").help(t("copia davvero: senza, solo anteprima")))
        .arg(bandiera("secondo-giro").help(t("ritenta a blocchi i file non letti")))
        .arg(bandiera("zeri").help(t("nel secondo giro riempie di zeri i pezzi illeggibili: i file sono segnati incompleti")))
        .arg(bandiera("anche-sistema").help(t("anche il Cestino e System Volume Information")))
        .arg(
            Arg::new("attesa")
                .long("attesa")
                .value_name("SECONDI")
                .value_parser(clap::value_parser!(u64).range(1..=600))
                .default_value("30")
                .help(t("tempo massimo di una lettura")),
        );

    #[cfg(feature = "remoto")]
    let remoto = con_aiuto(comando("remoto"), "il telefono usa Organizer su questo PC (Remoto)")
        .subcommand_required(true)
        .subcommand(
            con_aiuto(comando("avvia"), "accende il Remoto finché non lo fermi o scade")
                .arg(
                    // senza dirla vale quella salvata dalla finestra: un valore di base qui la scavalcherebbe
                    Arg::new("livello").long("livello").value_parser(["automatico", "casa", "tailscale", "relay"]),
                )
                .arg(Arg::new("relay").long("relay").value_name("HOST:PORTA").help(t("il relay che ospiti tu")))
                .arg(Arg::new("porta").long("porta").value_name("N").value_parser(clap::value_parser!(u16)))
                .arg(Arg::new("minuti").long("minuti").value_name("N").value_parser(clap::value_parser!(u32)).help(t("si spegne da solo dopo questi minuti (0 = mai)")))
                .arg(bandiera("invito").help(t("mostra il QR per abbinare un telefono nuovo"))),
        )
        .subcommand(con_aiuto(comando("dispositivi"), "i telefoni abilitati"))
        .subcommand(con_aiuto(comando("revoca"), "un telefono non entra più").arg(Arg::new("chiave").required(true)))
        .subcommand(con_aiuto(comando("cartelle"), "le cartelle condivise con il telefono"))
        .subcommand(con_aiuto(comando("condividi"), "condivide una cartella con il telefono").arg(posizionale_cartella("cartella")))
        .subcommand(con_aiuto(comando("togli"), "smette di condividere una cartella").arg(posizionale_percorso("cartella")));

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
            duplicati, integrita, pulizia, sposta, impronte, archivi, immagini, nomi, analisi, confronta, spazio, rapporto, scadenze, dischi, dispositivi, recupera, salva,
            osserva,
        ]);
    #[cfg(feature = "remoto")]
    let p = p.subcommand(remoto);
    #[cfg(feature = "browser")]
    let p = p.subcommand(browser());
    #[cfg(feature = "sincronizza")]
    let p = p.subcommand(sincronizza());
    #[cfg(feature = "backup")]
    let p = p.subcommand(backup());
    #[cfg(feature = "spotify")]
    let p = p.subcommand(spotify());
    #[cfg(feature = "servizi")]
    let p = p.subcommand(servizi());
    let p = pianificazioni(p);
    p.subcommands([storico, annulla])
}

/// `browser`: i profili dei browser, la pulizia della sola cache e i segnalibri in HTML.
#[cfg(feature = "browser")]
fn browser() -> Command {
    let profili = |obbligatorio: bool, tanti: bool| {
        let a = Arg::new("profilo").long("profilo").value_name("ID").required(obbligatorio).help(t("l'id del profilo (vedi browser elenco)"));
        if tanti { a.num_args(1..).action(ArgAction::Append) } else { a }
    };
    con_aiuto(comando("browser"), "i profili dei browser: quanto pesano, pulizia della sola cache, segnalibri")
        .subcommand_required(true)
        .subcommand(con_aiuto(comando("elenco"), "i profili trovati e quanto pesa ogni parte").arg(bandiera("json").help(t("uscita in JSON"))))
        .subcommand(
            con_aiuto(comando("pulisci-cache"), "toglie per sempre i file di cache dei profili scelti (non passano dal Cestino)")
                .arg(profili(true, true))
                .arg(bandiera("si").help(t("toglie davvero i file: senza, solo anteprima"))),
        )
        .subcommand(
            con_aiuto(comando("segnalibri"), "salva i segnalibri di un profilo in un file HTML")
                .arg(profili(true, false))
                .arg(Arg::new("in").long("in").value_name("CARTELLA").required(true).value_parser(cartella)),
        )
        .subcommand(
            con_aiuto(comando("copia-cifrata"), "copia cifrata con password di segnalibri, impostazioni semplici ed estensioni (la password si chiede dopo, senza eco)")
                .arg(profili(true, false))
                .arg(Arg::new("in").long("in").value_name("CARTELLA").required(true).value_parser(cartella)),
        )
        .subcommand(
            con_aiuto(comando("apri-copia"), "apre una copia cifrata: segnalibri in HTML e leggimi.txt in una cartella nuova (la password si chiede dopo, senza eco)")
                .arg(posizionale_percorso("file"))
                .arg(Arg::new("in").long("in").value_name("CARTELLA").required(true).value_parser(cartella)),
        )
}

/// La password scritta da chi usa il programma, senza eco sullo schermo. Mai dalla riga di
/// comando (resterebbe nella cronologia e nell'elenco dei processi). Nei collaudi dalla variabile
/// `ORGANIZER_PASSWORD`, che nel programma vero non si legge.
#[cfg(feature = "browser")]
fn leggi_password(domanda: &str) -> Esito<zeroize::Zeroizing<String>> {
    #[cfg(any(test, feature = "prova"))]
    if let Some(p) = crate::ambiente::variabile_piena("ORGANIZER_PASSWORD") {
        return Ok(zeroize::Zeroizing::new(p));
    }
    let mut err = io::stderr();
    let _ = write!(err, "{domanda} ");
    let _ = err.flush();
    let mut riga = zeroize::Zeroizing::new(String::new());
    let letti = senza_eco(|| io::stdin().read_line(&mut riga))?;
    let _ = writeln!(err);
    if letti == 0 {
        return Err(Errore::valore(t("Scrivi la password.")));
    }
    Ok(zeroize::Zeroizing::new(riga.trim_end_matches(['\r', '\n']).to_string()))
}

/// Il modo della console di prima, finche' l'eco e' spenta: se si esce in mezzo (due Ctrl+C
/// mentre si scrive la password) il gestore di Ctrl+C lo rimette con [`rimetti_eco`], altrimenti
/// la console resterebbe senza eco anche dopo.
#[cfg(all(feature = "browser", any(windows, unix)))]
static ECO_DI_PRIMA: std::sync::Mutex<Option<ModoConsole>> = std::sync::Mutex::new(None);
#[cfg(all(feature = "browser", windows))]
type ModoConsole = windows_sys::Win32::System::Console::CONSOLE_MODE;
#[cfg(all(feature = "browser", unix))]
type ModoConsole = libc::termios;

#[cfg(all(feature = "browser", any(windows, unix)))]
fn eco_di_prima() -> std::sync::MutexGuard<'static, Option<ModoConsole>> {
    ECO_DI_PRIMA.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Riaccende l'eco se e' ancora spenta da [`senza_eco`] (niente se e' gia' accesa).
#[cfg(all(feature = "browser", windows))]
pub(crate) fn rimetti_eco() {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode};
    if let Some(modo) = eco_di_prima().take() {
        // SAFETY: rimette il modo letto da `senza_eco` sulla maniglia dell'ingresso del processo.
        unsafe {
            SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), modo);
        }
    }
}

#[cfg(all(feature = "browser", unix))]
pub(crate) fn rimetti_eco() {
    if let Some(vecchio) = eco_di_prima().take() {
        // SAFETY: rimette le impostazioni lette da `senza_eco` sul descrittore 0.
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &vecchio);
        }
    }
}

#[cfg(not(all(feature = "browser", any(windows, unix))))]
pub(crate) fn rimetti_eco() {}

/// Un segreto lungo incollato (i cookie): tutte le righe fino a una vuota o alla fine
/// dell'ingresso, senza eco. Una riga sola non basta: quello che resta nel buffer della console
/// lo leggerebbe la shell dopo, come un comando, e finirebbe a video e nella sua cronologia.
#[cfg(feature = "browser")]
fn leggi_incollato(domanda: &str) -> Esito<zeroize::Zeroizing<String>> {
    #[cfg(any(test, feature = "prova"))]
    if let Some(p) = crate::ambiente::variabile_piena("ORGANIZER_PASSWORD") {
        return Ok(zeroize::Zeroizing::new(p));
    }
    const MASSIMO: usize = 64 * 1024;
    let mut err = io::stderr();
    let _ = write!(err, "{domanda} ");
    let _ = err.flush();
    let mut tutto = zeroize::Zeroizing::new(String::new());
    senza_eco(|| {
        loop {
            let mut riga = zeroize::Zeroizing::new(String::new());
            let letti = io::stdin().read_line(&mut riga)?;
            if letti == 0 || riga.trim().is_empty() {
                return Ok(());
            }
            // oltre il tetto si continua a leggere (il buffer va svuotato) ma non si tiene
            if tutto.len() + riga.len() <= MASSIMO {
                tutto.push_str(&riga);
            }
        }
    })?;
    let _ = writeln!(err);
    Ok(tutto)
}

/// Esegue `leggi` con l'eco della console spenta (se l'ingresso e' una console), poi la riaccende.
#[cfg(all(feature = "browser", windows))]
fn senza_eco<T>(leggi: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    use windows_sys::Win32::System::Console::{CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode};
    // SAFETY: chiamate alla console con la maniglia dell'ingresso del processo e una variabile locale.
    unsafe {
        let h = GetStdHandle(STD_INPUT_HANDLE);
        let mut modo: CONSOLE_MODE = 0;
        if GetConsoleMode(h, &mut modo) == 0 {
            // non e' una console (ingresso da un file o da un tubo): niente eco da spegnere
            return leggi();
        }
        *eco_di_prima() = Some(modo);
        SetConsoleMode(h, modo & !ENABLE_ECHO_INPUT);
    }
    let r = leggi();
    rimetti_eco();
    r
}

/// Esegue `leggi` con l'eco del terminale spenta (se l'ingresso e' un terminale), poi la riaccende.
#[cfg(all(feature = "browser", unix))]
fn senza_eco<T>(leggi: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    // SAFETY: `termios` e' una struttura di soli numeri: azzerata e' valida; il descrittore 0 e'
    // l'ingresso del processo.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut t) != 0 {
            return leggi();
        }
        *eco_di_prima() = Some(t);
        t.c_lflag &= !libc::ECHO;
        libc::tcsetattr(0, libc::TCSANOW, &t);
    }
    let r = leggi();
    rimetti_eco();
    r
}

#[cfg(feature = "browser")]
fn cmd_browser(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::browser;
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    match modo {
        "elenco" => {
            u.json |= s.get_flag("json");
            let v = browser::rileva(&c.ferma, c.av())?;
            c.fine_avanzamento();
            for p in &v {
                let aperto = if p.in_esecuzione { format!("  [{}]", t("aperto")) } else { String::new() };
                u.riga(&format!("{}  {} - {}{aperto}", p.id, p.browser, p.nome));
                u.riga(&tf(
                    "    cache {0}, cookie e sessioni {1}, cronologia {2}, estensioni {3}",
                    &[&misura(p.cache), &misura(p.cookie), &misura(p.cronologia), &misura(p.estensioni)],
                ));
            }
            if v.is_empty() {
                u.riga(&t("Nessun browser trovato."));
            }
            u.metti("profili", serde_json::to_value(&v).unwrap_or_default());
            Ok(OK)
        }
        "pulisci-cache" => {
            let scelti: Vec<String> = s.get_many::<String>("profilo").map(|v| v.cloned().collect()).unwrap_or_default();
            let v: Vec<browser::Profilo> = browser::rileva(&c.ferma, None)?.into_iter().filter(|p| scelti.contains(&p.id)).collect();
            if let Some(manca) = scelti.iter().find(|x| !v.iter().any(|p| &p.id == *x)) {
                return Err(Errore::valore(tf("Nessun profilo di browser con questo nome: {0}", &[manca])));
            }
            let totale: u64 = v.iter().map(|p| p.cache).sum();
            for p in &v {
                u.riga(&format!("{}  {}", p.id, misura(p.cache)));
            }
            if v.iter().any(|p| p.in_esecuzione) {
                u.riga(&browser::avviso_aperti());
            }
            u.metti("anteprima", json!(totale));
            if !s.get_flag("si") {
                u.riga(&tf("Si possono liberare fino a {0}.", &[&misura(totale)]));
                u.riga(&t("Aggiungi --si per togliere i file: non passano dal Cestino."));
                return Ok(OK);
            }
            let r = browser::pulisci_cache(&scelti, &c.ferma, c.av());
            c.fine_avanzamento();
            u.riga(&browser::esito_pulizia(&r));
            u.metti("pulito", serde_json::to_value(r).unwrap_or_default());
            Ok(OK)
        }
        "segnalibri" => {
            let id = testo_di(s, "profilo").to_string();
            let (f, n, persi) = browser::esporta_segnalibri(&id, &percorso_di(s, "in"))?;
            u.riga(&tf("{0} segnalibri salvati in {1}", &[&n, &f.display()]));
            if let Some(a) = browser::avviso_persi(persi) {
                u.riga(&a);
            }
            u.metti("file", json!(testo(&f)));
            u.metti("segnalibri", json!(n));
            u.metti("persi", json!(persi));
            Ok(OK)
        }
        "copia-cifrata" => {
            let id = testo_di(s, "profilo").to_string();
            let cartella = percorso_di(s, "in");
            // profilo e cartella prima della password: non la si fa scrivere per niente
            browser::segnalibri(&id)?;
            browser::copia::cartella_buona(&cartella)?;
            let pw = leggi_password(&format!("{}:", t("Password")))?;
            let ripetuta = leggi_password(&format!("{}:", t("Ripeti la password")))?;
            browser::copia::password_buona(&pw, &ripetuta)?;
            let (f, n, persi) = browser::copia_cifrata_con(&id, &cartella, &pw, &c.ferma)?;
            u.riga(&tf("{0} segnalibri nella copia cifrata {1}", &[&n, &f.display()]));
            if let Some(a) = browser::avviso_persi(persi) {
                u.riga(&a);
            }
            u.riga(&t("Se dimentichi la password nessuno può riaprire i file: non c'è modo di recuperarla."));
            u.metti("file", json!(testo(&f)));
            u.metti("segnalibri", json!(n));
            u.metti("persi", json!(persi));
            Ok(OK)
        }
        "apri-copia" => {
            let file = percorso_di(s, "file");
            let cartella = percorso_di(s, "in");
            browser::copia::file_buono(&file)?;
            browser::copia::cartella_buona(&cartella)?;
            let pw = leggi_password(&format!("{}:", t("Password")))?;
            let (nuova, n) = browser::apri_copia_con(&file, &cartella, &pw, &c.ferma)?;
            u.riga(&tf("{0} segnalibri pronti da importare nel browser, in {1}", &[&n, &nuova.display()]));
            u.metti("cartella", json!(testo(&nuova)));
            u.metti("segnalibri", json!(n));
            Ok(OK)
        }
        _ => Ok(USO),
    }
}

/// Byte in parole («1,2 GB»).
#[cfg(any(feature = "browser", feature = "sincronizza", feature = "backup"))]
fn misura(byte: u64) -> String {
    analisi::misura(byte as f64)
}

/// `sincronizza`: le coppie salvate, il confronto e la sincronizzazione (una via).
#[cfg(feature = "sincronizza")]
fn sincronizza() -> Command {
    let id = || Arg::new("id").value_name("ID").help(t("l'id della coppia (vedi sincronizza elenco)"));
    let specchio = || bandiera("specchio").help(t("toglie anche (nel Cestino) i file che ci sono solo nella destinazione"));
    con_aiuto(comando("sincronizza"), "tiene una cartella uguale a un'altra, in una sola direzione")
        .subcommand_required(true)
        .subcommand(con_aiuto(comando("elenco"), "le coppie di cartelle salvate").arg(bandiera("json").help(t("uscita in JSON"))))
        .subcommand(
            con_aiuto(comando("confronta"), "cosa farebbe la sincronizzazione, senza toccare niente")
                .arg(id().required_unless_present("da"))
                .arg(Arg::new("da").long("da").value_name("CARTELLA").value_parser(cartella).requires("a").conflicts_with("id"))
                .arg(Arg::new("a").long("a").value_name("CARTELLA").value_parser(cartella).requires("da"))
                .arg(specchio())
                .arg(bandiera("json").help(t("uscita in JSON"))),
        )
        .subcommand(
            con_aiuto(comando("esegui"), "sincronizza una coppia salvata (i conflitti si saltano)")
                .arg(id().required(true))
                .arg(specchio())
                .arg(bandiera("si").help(t("sincronizza davvero: senza, solo anteprima")))
                .arg(bandiera("consenti-molte-rimozioni").help(t(
                    "modo Specchio: permette di togliere più della metà dei file della destinazione (o più di 1000)",
                ))),
        )
}

#[cfg(feature = "sincronizza")]
fn cmd_sincronizza(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::sicuro::assoluto;
    use crate::sincronizza::{self as sinc, Categoria, Coppia, Modo, Piano, Scelte};
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let coppia_di = |s: &ArgMatches| -> Esito<Coppia> {
        let mut coppia = match s.try_get_one::<String>("id").ok().flatten() {
            Some(id) => sinc::trova(id).ok_or_else(|| Errore::valore(tf("Nessuna coppia con questo id: {0}", &[id])))?,
            None => {
                let da = assoluto(&percorso_di(s, "da"));
                // il nome della cartella d'origine (non si salva: serve solo al riassunto)
                let nome: String = crate::base::nome(&da).chars().take(crate::impostazioni::NOME_MAX).collect();
                Coppia::nuova(&nome, &da, &assoluto(&percorso_di(s, "a")), Modo::Copia)
            }
        };
        if s.get_flag("specchio") {
            coppia.modo = Modo::Specchio;
        }
        Ok(coppia)
    };
    let riassunto = |u: &mut Uscita, piano: &Piano| {
        let k = &piano.coppia;
        u.riga(&format!("{}: {} -> {}  ({})", k.nome, k.origine.display(), k.destinazione.display(), k.modo.testo()));
        for cat in Categoria::TUTTE {
            u.riga(&format!("  {}: {}", cat.testo(), piano.quanti(cat)));
        }
        for v in piano.voci.iter().filter(|v| v.categoria != Categoria::Uguale) {
            u.riga(&format!("    [{}] {}", v.categoria.testo(), v.rel));
        }
        if !piano.cartelle.is_empty() {
            u.riga(&format!("  {}", tf("Cartelle da creare: {0}.", &[&piano.cartelle.len()])));
        }
        if !piano.saltati.is_empty() {
            u.riga(&format!("  {}", tf("Collegamenti saltati: {0}.", &[&piano.saltati.len()])));
        }
        if !piano.solo_cloud.is_empty() {
            u.riga(&tf("{0} file solo cloud saltati (non scaricati).", &[&piano.solo_cloud.len()]));
        }
        for x in &piano.illeggibili {
            u.riga(&format!("  ! {}: {}", x.percorso, x.motivo));
        }
        if k.modo == Modo::Copia && piano.quanti(Categoria::SoloDestinazione) > 0 {
            u.riga(&format!("  {}", t("Modo Copia: i file che ci sono solo nella destinazione restano.")));
        }
        if k.modo == Modo::Specchio && piano.incompleto {
            u.riga(&t("Confronto incompleto (cartelle dell'origine non lette): nessun file tolto dalla destinazione."));
        }
        u.riga(&format!("  {}", tf("Da copiare: {0}.", &[&misura(piano.byte_da_copiare(&Scelte::new()))])));
        u.metti("piano", serde_json::to_value(piano).unwrap_or_default());
    };
    match modo {
        "elenco" => {
            u.json |= s.get_flag("json");
            let v = sinc::carica();
            for k in &v {
                u.riga(&format!(
                    "{}  {}: {} -> {}  ({})",
                    k.id,
                    k.nome,
                    k.origine.display(),
                    k.destinazione.display(),
                    k.modo.testo()
                ));
            }
            if v.is_empty() {
                u.riga(&t("Nessuna coppia salvata."));
            }
            u.metti("coppie", serde_json::to_value(&v).unwrap_or_default());
            Ok(OK)
        }
        "confronta" => {
            u.json |= s.get_flag("json");
            let piano = sinc::confronta(&coppia_di(s)?, Some(&c.ferma), c.av())?;
            c.fine_avanzamento();
            riassunto(u, &piano);
            Ok(OK)
        }
        "esegui" => {
            let mut piano = sinc::confronta(&coppia_di(s)?, Some(&c.ferma), c.av())?;
            c.fine_avanzamento();
            riassunto(u, &piano);
            if piano.molte_rimozioni() {
                u.riga(&tf(
                    "ATTENZIONE: lo Specchio toglierebbe {0} file su {1} della destinazione. Serve anche --consenti-molte-rimozioni.",
                    &[&piano.quanti(Categoria::SoloDestinazione), &piano.file_destinazione],
                ));
            }
            if !s.get_flag("si") {
                u.riga(&t("Aggiungi --si per sincronizzare davvero: le versioni vecchie e i file tolti vanno nel Cestino."));
                return Ok(OK);
            }
            piano.consenti_molte_rimozioni = s.get_flag("consenti-molte-rimozioni");
            let r = sinc::applica(&piano, &Scelte::new(), Some(&c.ferma), c.av())?;
            c.fine_avanzamento();
            u.riga(&tf(
                "Copiati {0}, aggiornati {1} (le versioni vecchie nel Cestino), nel Cestino {2}, conflitti saltati {3}.",
                &[&r.copiati, &r.aggiornati, &r.al_cestino, &r.conflitti_saltati],
            ));
            for x in r.avvisi.iter().chain(&r.non_riusciti) {
                u.riga(x);
            }
            if r.fermato {
                u.riga(&t("fermato dall'utente"));
            }
            let codice = if r.non_riusciti.is_empty() { OK } else { ERRORI };
            u.metti("risultato", serde_json::to_value(&r).unwrap_or_default());
            Ok(codice)
        }
        _ => Ok(USO),
    }
}

/// `backup`: i processi salvati, un giro adesso, le versioni, il ripristino e lo stato.
#[cfg(feature = "backup")]
fn backup() -> Command {
    let id = || Arg::new("id").value_name("ID").required(true).help(t("l'id del backup (vedi backup elenco)"));
    let json = || bandiera("json").help(t("uscita in JSON"));
    con_aiuto(comando("backup"), "copie con versioni datate di una o più cartelle")
        .subcommand_required(true)
        .subcommand(con_aiuto(comando("elenco"), "i backup salvati").arg(json()))
        .subcommand(
            con_aiuto(comando("esegui"), "fa adesso una versione nuova di un backup salvato")
                .arg(id())
                .arg(bandiera("verifica-completa").help(t("rilegge tutti i file invece di un campione"))),
        )
        .subcommand(con_aiuto(comando("versioni"), "le versioni complete di un backup").arg(id()).arg(json()))
        .subcommand(
            con_aiuto(comando("ripristina"), "rimette una versione in una cartella nuova (mai sopra l'originale)")
                .arg(id())
                .arg(Arg::new("versione").value_name("VERSIONE").required(true))
                .arg(Arg::new("in").long("in").value_name("CARTELLA").required(true).value_parser(percorso))
                .arg(Arg::new("sotto").long("sotto").value_name("CARTELLA").help(t("solo questa sottocartella della versione")))
                .arg(bandiera("si").help(t("ripristina davvero: senza, solo anteprima"))),
        )
        .subcommand(con_aiuto(comando("stato"), "età dell'ultima versione, esito e spazio di ogni backup").arg(json()))
        .subcommand(
            con_aiuto(comando("svuota"), "cancella per sempre le versioni potate (la cartella «_da_svuotare»)")
                .arg(id())
                .arg(bandiera("si").help(t("cancella davvero, per sempre: senza, dice solo cosa c'è"))),
        )
}

/// `spotify`: i profili collegati, la copia in CSV, la pianificazione, il Client ID.
#[cfg(feature = "spotify")]
fn spotify() -> Command {
    let id = || Arg::new("id").value_name("ID").required(true).help(t("l'id del profilo (vedi spotify profili)"));
    let json = || bandiera("json").help(t("uscita in JSON"));
    con_aiuto(comando("spotify"), "copia in CSV di playlist, preferiti e ascolti dei profili Spotify (sola lettura)")
        .subcommand_required(true)
        .subcommand(con_aiuto(comando("profili"), "i profili collegati, l'ultima copia e quando scade il login").arg(json()))
        .subcommand(
            con_aiuto(comando("collega"), "collega un profilo: si apre il browser per il consenso su Spotify")
                .arg(Arg::new("profilo").long("profilo").value_name("ID").help(t("rifà il login di questo profilo"))),
        )
        .subcommand(
            con_aiuto(comando("esegui"), "fa adesso la copia di un profilo")
                .arg(id())
                .arg(bandiera("pianificato").help(t("giro pianificato: copia solo se tocca secondo la cadenza"))),
        )
        .subcommand(
            con_aiuto(comando("pianifica"), "copia automatica: ogni giorno, ogni settimana o ogni N giorni")
                .arg(id())
                .arg(Arg::new("ora").long("ora").value_name("HH:MM").required(true))
                .arg(
                    Arg::new("cadenza")
                        .long("cadenza")
                        .value_name("CADENZA")
                        .default_value("giornaliera")
                        .help(t("giornaliera, settimanale:1-7 (1 = lunedì) o ogni:2-30")),
                ),
        )
        .subcommand(con_aiuto(comando("non-pianificare"), "toglie la copia automatica di un profilo").arg(id()))
        .subcommand(
            con_aiuto(comando("importa"), "rimette una copia su un profilo collegato (anche un account che ha già i suoi preferiti)")
                .arg(Arg::new("da").value_name("COPIA").required(true).value_parser(percorso).help(t("la cartella «ultimo» o uno zip dello storico")))
                .arg(Arg::new("in").long("in").value_name("ID").required(true).help(t("il profilo di destinazione (vedi spotify profili)")))
                .arg(
                    Arg::new("modo")
                        .long("modo")
                        .value_name("MODO")
                        .required(true)
                        .value_parser(["mantieni", "sostituisci"])
                        .help(t("mantieni: aggiunge solo quello che manca; sostituisci: toglie quello che non c'è nella copia (prima copia il profilo)")),
                )
                .arg(bandiera("si").help(t("scrive davvero su Spotify: senza, solo anteprima"))),
        )
        .subcommand(
            con_aiuto(comando("scollega"), "scollega un profilo: toglie il login dal PC, le copie restano")
                .arg(id())
                .arg(bandiera("si").help(t("scollega davvero: senza, dice solo cosa succede"))),
        )
        .subcommand(
            con_aiuto(comando("client-id"), "il Client ID della tua app Spotify (mai il Client secret)")
                .arg(Arg::new("valore").value_name("CLIENT_ID").required(true))
                .arg(bandiera("secondo").help(t("il secondo Client ID, per i profili dal sesto al decimo"))),
        )
        .subcommand(
            con_aiuto(comando("cartella"), "dove vanno le copie e quanti giorni di storico tenere")
                .arg(Arg::new("percorso").value_name("CARTELLA").value_parser(percorso))
                .arg(Arg::new("giorni").long("giorni").value_name("N").value_parser(clap::value_parser!(u32))),
        )
}

/// `export`: file scaricati (Netflix, pacchetti GDPR, Takeout) e account dei servizi.
#[cfg(feature = "servizi")]
fn servizi() -> Command {
    let id = || Arg::new("id").value_name("ID").required(true).help(t("l'id dell'account (vedi export account)"));
    con_aiuto(comando("export"), "copie da file scaricati (Netflix, Spotify, Google Takeout) e dai server media di casa")
        .subcommand_required(true)
        .subcommand(
            con_aiuto(comando("file"), "unisce in CSV i file scaricati: Netflix, pacchetto dei dati di Netflix o Spotify, Google Takeout")
                .arg(Arg::new("da").value_name("FILE").required(true).num_args(1..).value_parser(percorso).help(t("file, cartelle o zip")))
                .arg(Arg::new("in").long("in").value_name("CARTELLA").value_parser(percorso).help(t("dove scrivere (normale: «File scaricati» nella cartella delle copie)"))),
        )
        .subcommand(con_aiuto(comando("account"), "gli account collegati e l'ultima copia").arg(bandiera("json").help(t("uscita in JSON"))))
        .subcommand(
            con_aiuto(comando("collega-deezer"), "collega un profilo pubblico di Deezer (non ufficiale: senza login, solo quello che il profilo mostra a tutti)")
                .arg(Arg::new("profilo").value_name("INDIRIZZO").required(true).help(t("l'indirizzo del profilo o il suo numero"))),
        )
        .subcommand(con_aiuto(
            comando("collega-ytmusic"),
            "collega YouTube Music coi cookie del browser (non ufficiale: i cookie si chiedono, valgono come la password e si salvano cifrati)",
        ))
        .subcommand(
            con_aiuto(comando("collega-posta"), "collega una casella di posta (IMAP, sola lettura): la password si chiede e resta su questo computer")
                .arg(Arg::new("indirizzo").value_name("E-MAIL").required(true))
                .arg(Arg::new("server").long("server").value_name("HOST[:PORTA]").help(t("il server IMAP (normale: quello del servizio, o imap.<dominio>)")))
                .arg(
                    Arg::new("browser")
                        .long("browser")
                        .value_name("SERVIZIO")
                        .value_parser(["gmail", "outlook"])
                        .conflicts_with("server")
                        .help(t("login nel browser invece della password (serve prima il client-id della tua app)")),
                ),
        )
        .subcommand(
            con_aiuto(comando("collega-server"), "collega un utente di Jellyfin o Emby (la password si chiede e non si salva)")
                .arg(Arg::new("indirizzo").long("indirizzo").value_name("URL").required(true).help(t("per esempio http://192.168.1.10:8096")))
                .arg(Arg::new("utente").long("utente").value_name("NOME").required(true)),
        )
        .subcommand(
            con_aiuto(comando("collega"), "collega un account di Tidal, YouTube, Trakt o Plex (login nel browser o con un codice); tidalapp = Tidal non ufficiale, senza app")
                .arg(Arg::new("servizio").value_name("SERVIZIO").required(true).value_parser(["tidal", "youtube", "trakt", "plex", "tidalapp"])),
        )
        .subcommand(
            con_aiuto(comando("client-id"), "il Client ID della tua app (Tidal, YouTube, Trakt, Gmail, Outlook)")
                .arg(Arg::new("servizio").value_name("SERVIZIO").required(true).value_parser(["tidal", "youtube", "trakt", "gmail", "outlook"]))
                .arg(Arg::new("valore").value_name("CLIENT_ID").required(true)),
        )
        .subcommand(
            con_aiuto(comando("segreto"), "il client secret della tua app (YouTube desktop, Trakt, Gmail): si chiede e si salva su questo PC")
                .arg(Arg::new("servizio").value_name("SERVIZIO").required(true).value_parser(["youtube", "trakt", "gmail"])),
        )
        .subcommand(con_aiuto(comando("copia"), "fa adesso la copia di un account").arg(id()))
        .subcommand(
            con_aiuto(comando("scollega"), "scollega un account: toglie l'accesso dal PC, le copie restano")
                .arg(id())
                .arg(bandiera("si").help(t("scollega davvero: senza, dice solo cosa succede"))),
        )
        .subcommand(con_aiuto(comando("cartella"), "dove vanno le copie").arg(Arg::new("percorso").value_name("CARTELLA").value_parser(percorso)))
}

/// La pagina del consenso: si apre, e si scrive per chi e' senza browser qui.
#[cfg(feature = "servizi")]
fn apri_consenso(url: &str) -> Esito<()> {
    eprintln!("{}", t("Si apre il browser per il consenso. Se non si apre, copia questo indirizzo:"));
    eprintln!("{url}");
    let _ = crate::processo::apri_indirizzo(url);
    Ok(())
}

/// Il nome dell'app di chi usa il programma, com'e' salvato fra le impostazioni.
#[cfg(feature = "servizi")]
fn app_di(nome: &str) -> Esito<&'static str> {
    use crate::servizi as sv;
    let posta = sv::posta::accesso::fornitore(nome).map(|f| f.app);
    posta.or_else(|| sv::servizio_di(nome).map(sv::Servizio::nome)).ok_or_else(|| Errore::valore(t("Servizio sconosciuto.")))
}

#[cfg(feature = "servizi")]
fn cmd_servizi(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::servizi as sv;
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let data = |unix: i64| {
        chrono::DateTime::from_timestamp(unix, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    match modo {
        "file" => {
            let da: Vec<PathBuf> = s.get_many::<PathBuf>("da").map(|v| v.cloned().collect()).unwrap_or_default();
            let verso = match s.get_one::<PathBuf>("in") {
                Some(p) => p.clone(),
                None => sv::carica()?.cartella_copie().join("File scaricati"),
            };
            let e = sv::file::importa(&da, &verso, &c.ferma)?;
            for p in &e.parti {
                u.riga(&tf("{0}: {1} righe nuove, {2} in tutto", &[&p.file, &p.nuove, &p.totale]));
            }
            for x in &e.saltati {
                u.riga(&format!("  ! {x}"));
            }
            u.riga(&tf("Cartella: {0}", &[&e.cartella.display()]));
            u.metti("esito", serde_json::to_value(&e).unwrap_or_default());
            Ok(OK)
        }
        "account" => {
            u.json |= s.get_flag("json");
            let i = sv::carica()?;
            let mut voci = Vec::new();
            for a in &i.account {
                let ultima = if a.ultima_ok > 0 { data(a.ultima_ok) } else { t("mai") };
                u.riga(&format!("{}  {} {} ({}): {} {ultima}", crate::spotify::impronta(&a.id), a.servizio.nome(), a.nome, a.indirizzo, t("ultima copia")));
                if !a.errore.is_empty() {
                    u.riga(&format!("    ! {}", a.errore));
                }
                voci.push(json!({"id": crate::spotify::impronta(&a.id), "servizio": a.servizio.nome(), "nome": a.nome,
                    "indirizzo": a.indirizzo, "ultima_copia": (a.ultima_ok > 0).then(|| data(a.ultima_ok)), "errore": a.errore}));
            }
            if i.account.is_empty() {
                u.riga(&t("Nessun account collegato."));
            }
            u.metti("account", Value::Array(voci));
            u.metti("cartella", json!(testo(&i.cartella_copie())));
            Ok(OK)
        }
        "collega-deezer" => {
            let a = sv::deezer::collega(testo_di(s, "profilo"), &c.ferma)?;
            u.riga(&tf("Collegato: {0} {1} (id {2}).", &[&a.servizio.nome(), &a.nome, &crate::spotify::impronta(&a.id)]));
            Ok(OK)
        }
        #[cfg(feature = "browser")]
        "collega-ytmusic" => {
            let cookie = leggi_incollato(&t("Cookie di music.youtube.com (incolla, poi una riga vuota):"))?;
            let a = sv::ytmusic::collega(&cookie, &c.ferma)?;
            u.riga(&tf("Collegato: {0} (id {1}).", &[&a.servizio.nome(), &crate::spotify::impronta(&a.id)]));
            Ok(OK)
        }
        #[cfg(feature = "browser")]
        "collega-posta" => {
            let posta = testo_di(s, "indirizzo");
            if let Some(f) = s.get_one::<String>("browser").and_then(|n| sv::posta::accesso::fornitore(n)) {
                let a = sv::posta::collega_dal_browser(f, posta, &c.ferma, &apri_consenso)?;
                u.riga(&tf("Collegato: {0} {1} (id {2}).", &[&a.servizio.nome(), &a.nome, &crate::spotify::impronta(&a.id)]));
                return Ok(OK);
            }
            let server = match s.get_one::<String>("server") {
                Some(x) => x.clone(),
                None => sv::posta::server_per(posta)?,
            };
            sv::posta::server_con_password(&server)?;
            let password = leggi_password(&t("Password della posta (o password per le app):"))?;
            let a = sv::posta::collega(posta, &server, &password, &c.ferma)?;
            u.riga(&tf("Collegato: {0} {1} (id {2}).", &[&a.servizio.nome(), &a.nome, &crate::spotify::impronta(&a.id)]));
            Ok(OK)
        }
        #[cfg(feature = "browser")]
        "collega-server" => {
            // prima l'indirizzo e il server: la password si chiede solo se servira'
            sv::server::riconosci(testo_di(s, "indirizzo"), &c.ferma)?;
            let password = leggi_password(&t("Password del server:"))?;
            let a = sv::server::collega(testo_di(s, "indirizzo"), testo_di(s, "utente"), &password, &c.ferma)?;
            u.riga(&tf("Collegato: {0} {1} (id {2}).", &[&a.servizio.nome(), &a.nome, &crate::spotify::impronta(&a.id)]));
            Ok(OK)
        }
        "copia" => {
            let riassunto = sv::copia_account(testo_di(s, "id"), &c.ferma, &|passo: &str| {
                if c.avanzamento {
                    eprint!("\r{:60}", passo.chars().take(60).collect::<String>());
                }
            })?;
            c.fine_avanzamento();
            u.riga(&riassunto);
            u.metti("esito", json!(riassunto));
            Ok(OK)
        }
        "collega" => {
            let servizio = sv::servizio_di(testo_di(s, "servizio")).ok_or_else(|| Errore::valore(t("Servizio sconosciuto.")))?;
            let a = match servizio {
                sv::Servizio::Tidal => sv::tidal::collega(&c.ferma, &apri_consenso)?,
                sv::Servizio::Youtube => sv::youtube::collega(&c.ferma, &apri_consenso)?,
                sv::Servizio::Plex => sv::plex::collega(&c.ferma, &apri_consenso)?,
                sv::Servizio::Trakt => sv::trakt::collega(&c.ferma, &|url: &str, codice: &str| {
                    eprintln!("{}", tf("Su {0} scrivi il codice: {1}", &[&url, &codice]));
                    let _ = crate::processo::apri_indirizzo(url);
                    Ok(())
                })?,
                sv::Servizio::TidalApp => sv::tidal_app::collega(&c.ferma, &|url: &str, codice: &str| {
                    eprintln!("{}", tf("Su {0} scrivi il codice: {1}", &[&url, &codice]));
                    let _ = crate::processo::apri_indirizzo(&format!("{url}/{codice}"));
                    Ok(())
                })?,
                _ => return Err(Errore::valore(t("Per Jellyfin ed Emby: export collega-server."))),
            };
            u.riga(&tf("Collegato: {0} {1} (id {2}).", &[&a.servizio.nome(), &a.nome, &crate::spotify::impronta(&a.id)]));
            Ok(OK)
        }
        "client-id" => {
            let app = app_di(testo_di(s, "servizio"))?;
            let tolto = sv::oauth::metti_client_id(app, testo_di(s, "valore"))?;
            u.riga(&t("Client ID salvato."));
            if tolto {
                u.riga(&tf("Manca il client secret della tua app {0}.", &[&app]));
            }
            Ok(OK)
        }
        #[cfg(feature = "browser")]
        "segreto" => {
            let app = app_di(testo_di(s, "servizio"))?;
            let segreto = leggi_password(&t("Client secret:"))?;
            sv::oauth::metti_segreto(app, &segreto)?;
            u.riga(&t("Client secret salvato."));
            Ok(OK)
        }
        "scollega" => {
            let i = sv::carica()?;
            let a = i.account(testo_di(s, "id")).cloned().ok_or_else(|| Errore::valore(t("Nessun account con questo id.")))?;
            if !s.get_flag("si") {
                u.riga(&tf("Con --si si scollega «{0}»: l'accesso viene tolto da questo PC, le copie restano.", &[&a.nome]));
                return Ok(OK);
            }
            sv::scollega(&a.id)?;
            u.riga(&tf("Scollegato: {0}.", &[&a.nome]));
            Ok(OK)
        }
        "cartella" => {
            if let Some(p) = s.get_one::<PathBuf>("percorso") {
                if !p.is_absolute() {
                    return Err(Errore::valore(t("Serve un percorso completo.")));
                }
                sv::modifica(|i| {
                    i.destinazione = p.display().to_string();
                    Ok(())
                })?;
            }
            u.riga(&tf("Cartella delle copie: {0}", &[&sv::carica()?.cartella_copie().display()]));
            Ok(OK)
        }
        _ => Ok(USO),
    }
}

/// «giornaliera», «settimanale:N», «ogni:N».
#[cfg(feature = "spotify")]
fn cadenza_di(testo: &str) -> Esito<crate::spotify::Cadenza> {
    use crate::spotify::Cadenza;
    let testo = testo.trim().to_lowercase();
    let numero = |n: &str| n.trim().parse::<u32>().ok();
    let c = match testo.split_once(':') {
        None if testo == "giornaliera" => Some(Cadenza::Giornaliera),
        Some(("settimanale", n)) => numero(n).filter(|g| (1..=7).contains(g)).map(|g| Cadenza::Settimanale { giorno: g as u8 }),
        Some(("ogni", n)) => {
            numero(n).filter(|g| (2..=crate::spotify::GIORNI_MASSIMI).contains(g)).map(|giorni| Cadenza::OgniGiorni { giorni })
        }
        _ => None,
    };
    c.ok_or_else(|| Errore::valore(t("cadenza: giornaliera, settimanale:1-7 o ogni:2-30")))
}

#[cfg(feature = "spotify")]
fn cmd_spotify(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::spotify::{self as sp, Profilo};
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let quale = |s: &ArgMatches| -> Esito<Profilo> {
        sp::per_impronta(testo_di(s, "id")).ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))
    };
    let data = |unix: i64| {
        chrono::DateTime::from_timestamp(unix, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    let breve = |p: &Profilo| {
        let pian = sp::pianificazione(p);
        json!({
            "id": sp::impronta(&p.id), "nome": p.nome, "cartella": p.cartella,
            "ultima_copia": (p.ultima_ok > 0).then(|| data(p.ultima_ok)), "playlist": p.numero,
            "saltate": p.saltate, "errore": p.errore, "scaduto": p.scaduto, "login_scade": data(p.scade()),
            "in_scadenza": p.in_scadenza(sp::adesso()), "in_ritardo": sp::in_ritardo(p),
            "pianificata": pian.as_ref().map(|j| j.ora.clone()), "cadenza": p.cadenza,
        })
    };
    match modo {
        "profili" | "stato" => {
            u.json |= s.get_flag("json");
            let a = sp::carica()?;
            let mut voci = Vec::new();
            for p in &a.profili {
                let ultima = if p.ultima_ok > 0 { data(p.ultima_ok) } else { t("mai") };
                u.riga(&format!("{}  {}: {} {ultima}, {} playlist", sp::impronta(&p.id), p.nome, t("ultima copia"), p.numero));
                if let Some(j) = sp::pianificazione(p) {
                    u.riga(&format!("    {}", tf("copia automatica alle {0}", &[&j.ora])));
                }
                if p.scaduto {
                    u.riga(&format!("    ! {}", t("login scaduto o revocato: spotify collega --profilo <id>")));
                } else if p.in_scadenza(sp::adesso()) {
                    u.riga(&format!("    ! {}", tf("il login scade il {0}: rifallo prima", &[&data(p.scade())])));
                }
                if sp::in_ritardo(p) {
                    u.riga(&format!("    ! {}", t("copia automatica in ritardo: il PC era spento all'ora del giro?")));
                }
                if !p.errore.is_empty() {
                    u.riga(&format!("    ! {}", p.errore));
                }
                if !p.saltate.is_empty() {
                    u.riga(&format!("    {}: {}", t("non lette"), p.saltate.join(", ")));
                }
                voci.push(breve(p));
            }
            if a.profili.is_empty() {
                u.riga(&t("Nessun profilo Spotify collegato."));
            }
            u.metti("profili", Value::Array(voci));
            u.metti("cartella", json!(testo(&a.cartella_copie())));
            Ok(OK)
        }
        "collega" => {
            let profilo = s.try_get_one::<String>("profilo").ok().flatten().cloned();
            let id = match profilo {
                Some(imp) => Some(sp::per_impronta(&imp).ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))?.id),
                None => None,
            };
            let p = sp::collega(&c.ferma, id.as_deref(), &|url: &str| {
                eprintln!("{}", t("Si apre il browser per il consenso su Spotify. Se non si apre, copia questo indirizzo:"));
                eprintln!("{url}");
                let _ = crate::processo::apri_indirizzo(url);
                Ok(())
            })?;
            u.riga(&tf("Collegato: {0} (id {1}).", &[&p.nome, &sp::impronta(&p.id)]));
            u.metti("profilo", breve(&p));
            Ok(OK)
        }
        "esegui" => {
            let p = quale(s)?;
            if s.get_flag("pianificato") && !sp::tocca(&p) {
                u.riga(&t("Oggi non tocca: nessuna copia."));
                u.metti("copiato", json!(false));
                return Ok(OK);
            }
            let e = sp::copia::esegui(&p.id, &c.ferma, &|passo: &str| {
                if c.avanzamento {
                    eprint!("\r{:60}", passo.chars().take(60).collect::<String>());
                }
            })?;
            c.fine_avanzamento();
            u.riga(&tf("Copia di «{0}»: {1} playlist in {2}.", &[&p.nome, &e.playlist, &e.zip.display()]));
            u.riga(&format!("    {}", e.dopo_playlist()));
            if !e.saltate.is_empty() {
                u.riga(&format!("{}: {}", t("non lette"), e.saltate.join(", ")));
            }
            if e.bloccati > 0 {
                u.riga(&tf("{0} file di «ultimo» aperti in un altro programma: aggiornati alla prossima copia.", &[&e.bloccati]));
            }
            u.metti("copiato", json!(true));
            u.metti("playlist", json!(e.playlist));
            u.metti("saltate", json!(e.saltate));
            u.metti("zip", json!(testo(&e.zip)));
            Ok(OK)
        }
        "pianifica" => {
            let p = quale(s)?;
            let j = sp::pianifica(&p.id, testo_di(s, "ora"), cadenza_di(testo_di(s, "cadenza"))?)?;
            u.riga(&tf("Pianificata: {0} alle {1}.", &[&j.nome, &j.ora]));
            u.metti("pianificazione", serde_json::to_value(&j).unwrap_or_default());
            Ok(OK)
        }
        "importa" => {
            use crate::spotify::importa::{self, Modo};
            let verso = sp::per_impronta(testo_di(s, "in")).ok_or_else(|| Errore::valore(t("Nessun profilo Spotify con questo id.")))?;
            let modo = if testo_di(s, "modo") == "sostituisci" { Modo::Sostituisci } else { Modo::Mantieni };
            let si = s.get_flag("si");
            if modo == Modo::Sostituisci && !si {
                u.riga(&t("Con «sostituisci» si toglie dalla libreria quello che non c'è nella copia. Prima si copia il profilo di destinazione; senza --si solo anteprima."));
            }
            let avanza = |passo: &str| {
                if c.avanzamento {
                    eprint!("\r{:60}", passo.chars().take(60).collect::<String>());
                }
            };
            let prep = importa::prepara(&percorso_di(s, "da"), &verso.id, modo, &c.ferma, &|url: &str| {
                eprintln!("{}", t("Si apre il browser per il consenso su Spotify. Se non si apre, copia questo indirizzo:"));
                eprintln!("{url}");
                let _ = crate::processo::apri_indirizzo(url);
                Ok(())
            }, &avanza)?;
            c.fine_avanzamento();
            let r = prep.piano.riassunto();
            let elenco = |m: &std::collections::BTreeMap<String, usize>| {
                m.iter().filter(|x| *x.1 > 0).map(|(k, v)| format!("{} {v}", t(k))).collect::<Vec<_>>().join(", ")
            };
            u.riga(&tf("Su «{0}»: da aggiungere {1}.", &[&prep.nome, &elenco(&r.aggiungi)]));
            if !r.togli.is_empty() {
                u.riga(&tf("Da togliere: {0}.", &[&elenco(&r.togli)]));
            }
            u.riga(&tf(
                "Playlist: {0} nuove, {1} completate, {2} da seguire, {3} brani.",
                &[&r.playlist_nuove, &r.playlist_completate, &r.playlist_seguite, &r.brani_in_playlist],
            ));
            if !r.playlist_non_piu_seguite.is_empty() {
                u.riga(&tf("Playlist da non seguire più: {0}.", &[&r.playlist_non_piu_seguite.join(", ")]));
            }
            u.metti("anteprima", serde_json::to_value(&r).unwrap_or_default());
            if prep.piano.vuoto() {
                u.riga(&t("Niente da fare: il profilo ha già tutto."));
                return Ok(OK);
            }
            if !si {
                u.riga(&t("Aggiungi --si per scrivere davvero su Spotify."));
                return Ok(OK);
            }
            let e = importa::applica(prep, &c.ferma, &avanza)?;
            c.fine_avanzamento();
            u.riga(&tf(
                "Import fatto: {0} aggiunti, {1} tolti, {2} playlist create, {3} brani in playlist.",
                &[&e.aggiunti, &e.tolti, &e.playlist_create, &e.brani_in_playlist],
            ));
            for x in &e.rifiutati {
                u.riga(&format!("  ! {x}"));
            }
            u.metti("esito", serde_json::to_value(&e).unwrap_or_default());
            Ok(if e.rifiutati.is_empty() { OK } else { ERRORI })
        }
        "non-pianificare" => {
            let p = quale(s)?;
            let tolta = sp::togli_pianificazione(&p.id)?;
            u.riga(&if tolta { t("Copia automatica tolta.") } else { t("Nessuna copia automatica da togliere.") });
            Ok(OK)
        }
        "scollega" => {
            let p = quale(s)?;
            if !s.get_flag("si") {
                u.riga(&tf(
                    "«{0}» sarà scollegato: login tolto dal PC e niente più copie. Le copie fatte restano. Aggiungi --si.",
                    &[&p.nome],
                ));
                return Ok(OK);
            }
            sp::scollega(&p.id)?;
            u.riga(&tf("Scollegato: {0}. Per togliere anche il consenso su Spotify: spotify.com/account/apps.", &[&p.nome]));
            Ok(OK)
        }
        "client-id" => {
            let n = if s.get_flag("secondo") { 2 } else { 1 };
            sp::metti_client_id_n(n, testo_di(s, "valore"))?;
            u.riga(&t("Client ID salvato."));
            Ok(OK)
        }
        "cartella" => {
            let dove = s.try_get_one::<PathBuf>("percorso").ok().flatten().cloned();
            let giorni = s.try_get_one::<u32>("giorni").ok().flatten().copied();
            if dove.as_ref().is_some_and(|d| !d.is_absolute()) {
                return Err(Errore::valore(t("Serve un percorso completo.")));
            }
            let a = sp::modifica(|a| {
                if let Some(d) = &dove {
                    a.destinazione = testo(d);
                }
                if let Some(g) = giorni {
                    a.giorni_storico = g.min(3650);
                }
                Ok(a.clone())
            })?;
            u.riga(&tf("Copie in {0}, storico di {1} giorni.", &[&a.cartella_copie().display(), &a.giorni_storico]));
            Ok(OK)
        }
        _ => Ok(USO),
    }
}

#[cfg(feature = "backup")]
fn cmd_backup(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::backup::{self, Fine};
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    let processo = |s: &ArgMatches| -> Esito<backup::Processo> {
        let id = testo_di(s, "id");
        backup::trova(id).ok_or_else(|| Errore::valore(tf("Nessun backup con questo id: {0}", &[&id])))
    };
    let ore = |h: Option<f64>| h.map_or_else(|| t("mai"), |h| tf("{0} ore fa", &[&format!("{h:.0}")]));
    match modo {
        "elenco" => {
            u.json |= s.get_flag("json");
            let v = backup::carica();
            for k in &v {
                let origini: Vec<String> = k.origini.iter().map(|o| o.display().to_string()).collect();
                u.riga(&format!("{}  {}: {} -> {}", k.id, k.nome, origini.join(", "), k.radice().display()));
            }
            if v.is_empty() {
                u.riga(&t("Nessun backup salvato."));
            }
            u.metti("backup", serde_json::to_value(&v).unwrap_or_default());
            Ok(OK)
        }
        "esegui" => {
            let k = processo(s)?;
            let opzioni = backup::Opzioni { verifica_completa: s.get_flag("verifica-completa") };
            let r = backup::esegui(&k, opzioni, Some(&c.ferma), c.av())?;
            c.fine_avanzamento();
            let breve = backup::in_breve(&r);
            u.riga(&breve);
            for x in r.avvisi.iter().chain(&r.non_riusciti) {
                u.riga(x);
            }
            for x in &r.illeggibili {
                u.riga(&format!("  ! {}: {}", x.percorso, x.motivo));
            }
            if !r.solo_cloud.is_empty() {
                u.riga(&tf("{0} file solo cloud saltati (non scaricati).", &[&r.solo_cloud.len()]));
            }
            if let Some(v) = &r.verifica {
                for x in &v.rovinati {
                    u.riga(&format!("  ! {x}"));
                }
            }
            u.metti("in_breve", json!(breve));
            u.metti("rapporto", serde_json::to_value(&r).unwrap_or_default());
            Ok(if r.fine == Fine::Riuscito { OK } else { ERRORI })
        }
        "versioni" => {
            u.json |= s.get_flag("json");
            let k = processo(s)?;
            let mut voci = Vec::new();
            for v in backup::versioni(&k) {
                let (file, byte) = backup::leggi_manifest(&v.percorso).map_or((0, 0), |m| (m.file.len(), m.byte()));
                u.riga(&tf("{0}  {1} file, {2}", &[&v.nome, &file, &misura(byte)]));
                voci.push(json!({"nome": v.nome, "percorso": testo(&v.percorso), "file": file, "byte": byte}));
            }
            if voci.is_empty() {
                u.riga(&t("Nessuna versione."));
            }
            u.metti("versioni", Value::Array(voci));
            Ok(OK)
        }
        "ripristina" => {
            let k = processo(s)?;
            let sotto = s.try_get_one::<String>("sotto").ok().flatten().map(String::as_str);
            let a = backup::anteprima_ripristino(&k, testo_di(s, "versione"), sotto, &percorso_di(s, "in"))?;
            u.riga(&tf(
                "Versione {0}: {1} file ({2}) e {3} cartelle in {4}.",
                &[&a.versione, &a.file, &misura(a.byte), &a.cartelle, &a.dove.display()],
            ));
            u.metti("anteprima", serde_json::to_value(&a).unwrap_or_default());
            if !s.get_flag("si") {
                u.riga(&t("Aggiungi --si per ripristinare davvero (in una cartella nuova: l'originale non si tocca)."));
                return Ok(OK);
            }
            let r = backup::ripristina(&a, Some(&c.ferma), c.av())?;
            c.fine_avanzamento();
            u.riga(&tf("Ripristinati {0} file ({1}).", &[&r.copiati, &misura(r.byte)]));
            for x in &r.non_riusciti {
                u.riga(x);
            }
            if r.fermato {
                u.riga(&t("fermato dall'utente"));
            }
            u.metti("risultato", serde_json::to_value(&r).unwrap_or_default());
            Ok(if r.non_riusciti.is_empty() && !r.fermato { OK } else { ERRORI })
        }
        "stato" => {
            u.json |= s.get_flag("json");
            let v = backup::stati(true);
            for x in &v {
                let esito = x.ultimo.as_ref().map_or_else(|| t("mai eseguito"), |g| g.fine.testo());
                u.riga(&format!("{}  {}: {} ({})", x.processo.id, x.processo.nome, x.giudizio, ore(x.ore)));
                let occupato = x.occupato.map_or_else(String::new, |b| if x.stima { format!("~{}", misura(b)) } else { misura(b) });
                let libero = x.libero.map_or_else(|| "?".to_string(), misura);
                u.riga(&format!(
                    "    {}",
                    tf("versioni {0}, ultimo giro: {1}, occupato {2}, libero {3}", &[&x.versioni, &esito, &occupato, &libero])
                ));
                if x.da_svuotare > 0 {
                    let byte = x.byte_da_svuotare.map_or_else(|| "?".to_string(), misura);
                    u.riga(&format!(
                        "    {}",
                        tf("in «_da_svuotare»: {0} versioni, {1} (backup svuota {2} --si)", &[&x.da_svuotare, &byte, &x.processo.id])
                    ));
                }
                for a in &x.avvisi {
                    u.riga(&format!("    ! {a}"));
                }
            }
            if v.is_empty() {
                u.riga(&t("Nessun backup salvato."));
            }
            u.metti("stato", serde_json::to_value(&v).unwrap_or_default());
            Ok(OK)
        }
        "svuota" => {
            let k = processo(s)?;
            let d = backup::da_svuotare(&k);
            u.riga(&tf(
                "In «_da_svuotare» di «{0}»: {1} versioni, si liberano {2}.",
                &[&k.nome, &d.versioni.len(), &misura(d.byte)],
            ));
            if d.versioni.is_empty() {
                return Ok(OK);
            }
            if !s.get_flag("si") {
                u.riga(&t("Aggiungi --si per cancellarle davvero: per sempre, non vanno nel Cestino."));
                u.metti("da_svuotare", serde_json::to_value(&d).unwrap_or_default());
                return Ok(OK);
            }
            let r = backup::svuota(&k)?;
            u.riga(&tf("Cancellate per sempre {0} versioni.", &[&r.versioni.len()]));
            for x in &r.non_riusciti {
                u.riga(x);
            }
            u.metti("svuotate", serde_json::to_value(&r).unwrap_or_default());
            Ok(if r.non_riusciti.is_empty() { OK } else { ERRORI })
        }
        _ => Ok(USO),
    }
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

/// Come [`cmd_spazio`], ma conta lo spazio occupato davvero e legge la MFT del disco.
fn cmd_spazio_veloce(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::spazio::disco::Tipo;
    let scelta = percorso_di(m, "cartella");
    let Some(lettera) = crate::recupero::disco_intero(&scelta) else {
        return Err(Errore::valore(t("La lettura veloce vale solo per un disco intero, per esempio C:\\")));
    };
    let a = crate::recupero::disco_veloce(lettera, Some(&c.ferma), c.av())?;
    c.fine_avanzamento();
    let (byte, file) = a.nodo(0).map_or((0, 0), |n| (n.byte, n.file));
    u.metti("file", json!(file));
    u.metti("byte", json!(byte));
    let cartelle: Vec<_> = a.figli(0).filter_map(|i| a.nodo(i)).filter(|n| n.tipo == Tipo::Cartella).collect();
    u.metti("cartelle", Value::Array(cartelle.iter().map(|n| json!({"nome": n.nome, "byte": n.byte, "file": n.file})).collect()));
    let grandi = a.grandi.iter().take(numero_di(m, "grandi", 20usize));
    u.metti("grandi", Value::Array(grandi.clone().map(|(b, p)| json!({"byte": b, "percorso": testo(p)})).collect()));
    u.riga(&tf("{0} file, {1}", &[&file, &analisi::misura(byte as f64)]));
    for n in cartelle.iter().take(30) {
        u.riga(&tf("  {0:>10}  {1:>7} file  {2}", &[&analisi::misura(n.byte as f64), &n.file, &n.nome]));
    }
    for (b, p) in grandi {
        u.riga(&format!("  {:>10}  {}", analisi::misura(*b as f64), p.display()));
    }
    Ok(OK)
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
            _ if d.in_errore() => t("IN ERRORE"),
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
    if !smart::eventi::leggibile() {
        u.riga(&t("Gli errori registrati dal sistema qui non si possono controllare: il giudizio viene solo da SMART."));
    }
    if m.get_flag("avvisa") {
        let testo = |avvisi: &[String]| {
            if dischi.iter().any(smart::Disco::in_errore) {
                tf(
                    "Questi dischi sono in errore, anche se SMART o Windows li dicono sani. Non scriverci, niente chkdsk, copia subito quello che conta (sezione «Salva da un disco»). Se fanno rumori meccanici ripetitivi, spegnili.\n{0}",
                    &[&avvisi.join("\n")],
                )
            } else {
                tf("Copia subito altrove i file importanti: questi dischi possono rompersi.\n{0}", &[&avvisi.join("\n")])
            }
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

/// `salva`: senza `--applica` dice cosa c'è e quanto serve.
fn cmd_salva(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::salvataggio::{self as salva, Arresto};
    let origini: Vec<PathBuf> = m.get_many::<PathBuf>("origine").into_iter().flatten().cloned().collect();
    let opzioni = salva::Opzioni {
        priorita: m.get_many::<String>("prima").into_iter().flatten().cloned().collect(),
        anche_sistema: bool_di(m, "anche-sistema"),
        secondo_giro: bool_di(m, "secondo-giro"),
        zeri: bool_di(m, "zeri"),
        attesa: std::time::Duration::from_secs(m.get_one::<u64>("attesa").copied().unwrap_or(30)),
    };
    u.riga(&t("Su un disco che cede non lanciare riparazioni (chkdsk) prima di aver copiato. Guasto fisico serio: laboratorio."));
    // l'elenco non ha un totale: niente conta sul terminale
    let elenco = salva::analizza(&origini, &opzioni, Some(&c.ferma), None)?;
    let serve = analisi::misura(elenco.byte as f64);
    u.riga(&tf("File da salvare: {0} ({1}).", &[&elenco.file.len(), &serve]));
    u.metti("file", json!(elenco.file.len()));
    u.metti("byte", json!(elenco.byte));
    for p in &elenco.illeggibili {
        u.riga(&format!("{}: {}", p.percorso, p.motivo));
    }
    if let Some(a) = elenco.arresto {
        u.riga(&a.testo());
    }
    let destinazione = m.get_one::<PathBuf>("in").map(|d| crate::sicuro::assoluto(d));
    let Some(destinazione) = destinazione else {
        let proposte = salva::proposte(&elenco.origini, elenco.byte);
        let mut voci = Vec::new();
        for p in &proposte {
            u.riga(&tf("Unità con spazio: {0} (liberi {1})", &[&p.percorso.display(), &analisi::misura(p.libero as f64)]));
            voci.push(json!({"percorso": p.percorso, "libero": p.libero}));
        }
        if proposte.is_empty() {
            u.riga(&t("Nessun altro disco ha abbastanza spazio."));
        }
        u.metti("proposte", Value::Array(voci));
        return Ok(OK);
    };
    salva::controlla_destinazione(&elenco.origini, &destinazione)?;
    if !bool_di(m, "applica") {
        u.riga(&tf("Ancora da copiare: {0}.", &[&analisi::misura(salva::da_copiare(&elenco, &destinazione) as f64)]));
        u.riga(&t("Senza --applica: solo anteprima."));
        return Ok(OK);
    }
    let r = salva::copia(&elenco, &destinazione, &opzioni, Some(&c.ferma), c.av())?;
    let testo = tf(
        "Copiati {0}, già presenti {1}, incompleti {2}, saltati {3}, non riusciti {4}, non tentati {5}.",
        &[&r.copiati, &r.gia, &r.incompleti.len(), &r.saltati.len(), &r.falliti.len(), &r.rimasti],
    );
    u.riga(&testo);
    if let Some(a) = r.arresto {
        u.riga(&a.testo());
    }
    u.riga(&tf("Rapporto: {0}", &[&r.file.display()]));
    u.metti("in_breve", json!(testo));
    for (chiave, valore) in [
        ("copiati", json!(r.copiati)),
        ("gia", json!(r.gia)),
        ("incompleti", json!(r.incompleti.len())),
        ("saltati", json!(r.saltati.len())),
        ("falliti", json!(r.falliti.len())),
        ("rimasti", json!(r.rimasti)),
        ("rapporto", json!(r.file)),
    ] {
        u.metti(chiave, valore);
    }
    let male = !r.falliti.is_empty() || !r.incompleti.is_empty() || elenco.arresto.is_some();
    Ok(if male || r.arresto.is_some_and(|a| a != Arresto::Utente) { ERRORI } else { OK })
}

/// Senza `--tutti` solo chi ha un problema e i controller di dischi e USB.
fn cmd_dispositivi(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::dispositivi::{self, Firma};
    let letti = dispositivi::elenco()?;
    let tutti = bool_di(m, "tutti");
    let nuovi = if bool_di(m, "nuovi") { dispositivi::cerca_nuovi()? } else { Vec::new() };
    let mut male = 0;
    let mut voci = Vec::new();
    for d in &letti {
        let perche = d.perche();
        male += usize::from(perche.is_some());
        if !(tutti || perche.is_some() || d.controller.is_some()) {
            continue;
        }
        let (stato, velocita) = (perche.clone().unwrap_or_else(|| t("funziona")), d.velocita());
        u.riga(format!("{}  [{}]  {stato}  {}  {}  {velocita}", d.nome, d.classe, d.versione, d.data).trim_end());
        let firma = match &d.firma {
            Firma::Valida(chi) => json!(chi),
            Firma::NonValida => json!(false),
            Firma::NonSiSa => Value::Null,
        };
        voci.push(json!({
            "id": d.id, "nome": d.nome, "classe": d.classe, "produttore": d.produttore, "fornitore": d.fornitore,
            "versione": d.versione, "data": d.data, "firmato_da": firma, "codice": d.problema, "problema": perche,
            "velocita": velocita, "pagina": dispositivi::pagina_produttore(d).map(|p| p.url),
        }));
    }
    u.metti("dispositivi", Value::Array(voci));
    if bool_di(m, "nuovi") {
        for n in &nuovi {
            u.riga(&tf("Windows Update offre: {0} ({1})", &[&n.titolo, &n.data]));
        }
        u.metti("nuovi", json!(nuovi.iter().map(|n| json!({"titolo": n.titolo, "data": n.data, "hardware": n.hardware})).collect::<Vec<_>>()));
    }
    let mut in_breve = tf("{0} dispositivi, {1} con un problema.", &[&letti.len(), &male]);
    let mut codice = OK;
    if let Some(dest) = m.try_get_one::<PathBuf>("copia").ok().flatten() {
        let fatta = dispositivi::copia_driver(dest, Some(&c.ferma), c.av())?;
        c.fine_avanzamento();
        for e in &fatta.errori {
            u.riga(e);
        }
        if !fatta.errori.is_empty() {
            codice = ERRORI;
        }
        in_breve = tf("{0} driver copiati ({1}) in {2}", &[&fatta.pacchetti, &analisi::misura(fatta.byte as f64), &testo(&fatta.dove)]);
        u.metti("copia", json!(testo(&fatta.dove)));
        u.metti("errori", json!(fatta.errori));
    }
    u.riga(&in_breve);
    u.metti("in_breve", json!(in_breve));
    Ok(codice)
}

fn cmd_recupera(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::recupero::{self, Scelte};
    let scelto = testo_di(m, "disco");
    let dest = m.try_get_one::<PathBuf>("in").ok().flatten();
    // prima del permesso di Windows: chi sbaglia la destinazione non deve nemmeno vederlo
    let lettera = recupero::lettera_di(scelto);
    if let (Some(l), Some(d)) = (lettera, dest)
        && recupero::destinazione_vietata(l, d)
    {
        return Err(Errore::valore(t("Scegli una cartella su un altro disco: salvare qui cancellerebbe per sempre proprio i file che cerchi.")));
    }
    let (_, vol) = recupero::apri_scelto(scelto)?;
    let piatti = lettera.is_some_and(|l| recupero::unita().iter().any(|x| x.lettera == l && x.ssd == Some(false)));
    let mut trovati = recupero::cerca(&vol, Scelte { assaggia: !piatti }, Some(&c.ferma), c.av())?;
    c.fine_avanzamento();
    if bool_di(m, "profondo") {
        let mut p = recupero::Profondo::nuovo(&vol, &trovati.file, piatti)?;
        // un errore del disco non butta via quello che si e' gia' trovato
        let male = p.avanti(Some(&c.ferma), c.av()).err().filter(|e| !matches!(e, Errore::Annullato));
        c.fine_avanzamento();
        if let Some(e) = &male {
            u.riga(&e.to_string());
        }
        if !p.finita() {
            u.riga(&tf("Ricerca profonda interrotta al {0}%.", &[&p.percento()]));
        }
        // fermata la ricerca, i file trovati si elencano e si salvano lo stesso
        c.ferma.azzera();
        u.metti("profondo_percento", json!(p.percento()));
        trovati.illeggibili += p.illeggibili();
        trovati.file.extend(p.file());
    }
    let cerca = testo_di(m, "cerca").trim().to_lowercase();
    let tutti = bool_di(m, "anche-persi");
    let file: Vec<_> = trovati.file.into_iter().filter(|f| (tutti || f.stato.si_puo()) && f.contiene(&cerca)).collect();
    let mut voci = Vec::new();
    for f in &file {
        let (nome, cartella) = (recupero::pulito(&f.nome), f.cartella_mostrata());
        u.riga(&format!("{}  {}  {cartella}\\{nome}", f.stato.parola(), analisi::misura(f.byte as f64)));
        voci.push(json!({"nome": nome, "cartella": cartella, "byte": f.byte, "modificato": f.modificato, "stato": f.stato.parola()}));
    }
    u.metti("file", Value::Array(voci));
    let mut in_breve = tf("{0} file cancellati trovati.", &[&file.len()]);
    let mut codice = OK;
    if let Some(dest) = dest {
        let mut errori = Vec::new();
        let salvati = recupero::salva_tutti(&vol, &file, dest, true, &mut errori, Some(&c.ferma), c.av());
        c.fine_avanzamento();
        in_breve = recupero::in_breve(&salvati, errori.len());
        if salvati.len() + errori.len() < file.len() {
            // Ctrl+C a meta': non e' un successo
            codice = ERRORI;
        }
        for e in &errori {
            u.riga(e);
        }
        if !errori.is_empty() {
            codice = ERRORI;
        }
        u.metti("salvati", json!(salvati.iter().map(|s| testo(&s.dove)).collect::<Vec<_>>()));
        u.metti("errori", json!(errori));
    }
    if trovati.illeggibili > 0 {
        u.riga(&t("Il disco ha parti che non si leggono: copialo prima che peggiori."));
    }
    u.riga(&in_breve);
    u.metti("in_breve", json!(in_breve));
    Ok(codice)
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
    stato.riporta(&cartella);
    let mut annunciati: HashSet<PathBuf> = HashSet::new();
    // quelli che con questa regola non hanno un posto, e com'erano quando lo si è visto
    let mut senza_posto: HashMap<PathBuf, Option<Firma>> = HashMap::new();
    let (mut totale, mut sbagli) = (0usize, 0usize);
    let avviso = if automatico {
        "Osservo {0} (automatico). Ctrl+C per fermare."
    } else {
        "Osservo {0} (solo avvisi). Ctrl+C per fermare."
    };
    let _ = writeln!(err, "{}", tf(avviso, &[&cartella.display()]));
    // `lontana`: perche' non si arriva a dove si smista, come lo si e' gia' detto
    let (mut manca, mut lontana) = (false, String::new());
    let salva = |stato: &osserva::Stato| {
        let Ok(testo) = serde_json::to_string(stato) else { return };
        let tmp = stato_file.with_extension(format!("{}.tmp", std::process::id()));
        if fs::write(&tmp, testo).is_ok() {
            // os.replace: qui sovrascrivere il vecchio stato e' proprio quello che serve
            let _ = fs::rename(&tmp, &stato_file);
        }
    };
    loop {
        let Some(mut pronti) = osserva::leggi(&cartella, &mut stato, None, stabile, nuovo, &ext) else {
            // disco staccato o rete caduta: quello che si sa resta e si riprova. Mai letta: niente da
            // salvare, se no al prossimo avvio i file di prima sembrerebbero arrivati
            if !nuovo {
                salva(&stato);
            }
            if !manca {
                let _ = writeln!(err, "{}", tf("{0} non raggiungibile", &[&cartella.display()]));
            }
            manca = true;
            if una_volta {
                sbagli += 1;
            }
            if una_volta || aspetta(&c.ferma, ogni) {
                break;
            }
            continue;
        };
        (nuovo, manca) = (false, false);
        // il disco e' un altro, o lo stato lo ha svuotato la 0.27.1
        if stato.messi_da_parte > 0 {
            let _ = writeln!(err, "{}", tf("{0} file c'erano già e restano dove sono: per smistarli usa Sposta.", &[&stato.messi_da_parte]));
        }
        // quelli già detti, o che non hanno un posto, non lo tolgono agli altri
        let firma = |p: &Path| stato.file.get(&p.display().to_string()).map(|v| v.firma);
        annunciati.retain(|p| firma(p).is_some());
        senza_posto.retain(|p, com_era| firma(p) == *com_era);
        pronti.retain(|p| !annunciati.contains(p) && !senza_posto.contains_key(p));
        let mut mosse = Vec::new();
        for gruppo in pronti.chunks(massimo) {
            match osserva::piano(gruppo, &regola, &destinazione) {
                Ok(x) => mosse = x,
                Err(e) => {
                    u.riga(&tf("errore: {0}", &[&e]));
                    sbagli += 1;
                    break;
                }
            }
            let fuori = gruppo.iter().filter(|p| !mosse.iter().any(|m| m.0 == **p) && osserva::senza_posto(p, &regola, &destinazione));
            senza_posto.extend(fuori.map(|p| (p.clone(), firma(p))));
            if !mosse.is_empty() || c.ferma.richiesto() {
                break;
            }
        }
        let arrivo = if automatico && !mosse.is_empty() {
            osserva::disco_c_e(&destinazione).and_then(|()| osserva::si_arriva_a(&mut stato.verso, &destinazione))
        } else {
            Ok(())
        };
        if let Err(perche) = arrivo {
            // staccato il disco dove si smista: i file aspettano dove sono
            if lontana != perche || una_volta {
                let _ = writeln!(err, "{perche}");
            }
            lontana = perche;
            sbagli += usize::from(una_volta);
        } else if automatico && !mosse.is_empty() {
            lontana.clear();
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
        salva(&stato);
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
        "spazio" if bool_di(s, "veloce") => cmd_spazio_veloce(u, c, s),
        "spazio" => Ok(cmd_spazio(u, c, s)),
        "rapporto" => cmd_rapporto(u, c, s),
        "scadenze" => cmd_scadenze(u, c, s),
        "dischi" => cmd_dischi(u, s),
        "dispositivi" => cmd_dispositivi(u, c, s),
        "recupera" => cmd_recupera(u, c, s),
        "salva" => cmd_salva(u, c, s),
        "osserva" => Ok(cmd_osserva(u, c, s, err)),
        #[cfg(feature = "pianifica")]
        "giro" | "pianifica" => pianificazione(u, comando, s),
        "storico" => Ok(cmd_storico(u)),
        "annulla" => cmd_annulla(u, s, err),
        #[cfg(feature = "remoto")]
        "remoto" => cmd_remoto(u, c, s),
        #[cfg(feature = "browser")]
        "browser" => cmd_browser(u, c, s),
        #[cfg(feature = "sincronizza")]
        "sincronizza" => cmd_sincronizza(u, c, s),
        #[cfg(feature = "backup")]
        "backup" => cmd_backup(u, c, s),
        #[cfg(feature = "spotify")]
        "spotify" => cmd_spotify(u, c, s),
        #[cfg(feature = "servizi")]
        "export" => cmd_servizi(u, c, s),
        _ => Ok(USO),
    }
}

#[cfg(feature = "remoto")]
fn cmd_remoto(u: &mut Uscita, c: &Contesto, m: &ArgMatches) -> Esito<i32> {
    use crate::remoto::{chiavi::Chiavi, comandi, dispositivi, invito, relay, server::Servizio, strade};
    let Some((modo, s)) = m.subcommand() else { return Ok(USO) };
    match modo {
        "dispositivi" => {
            let v = dispositivi::elenco();
            for d in &v {
                let stato = if d.revocato { t("revocato") } else { t("abilitato") };
                u.riga(&format!("{}  {}  {}", d.chiave, stato, d.nome));
            }
            u.metti("dispositivi", serde_json::to_value(&v).unwrap_or_default());
            Ok(OK)
        }
        "revoca" => {
            let chiave = s.get_one::<String>("chiave").cloned().unwrap_or_default();
            if dispositivi::revoca(&chiave)? {
                u.riga(&t("Telefono revocato."));
                Ok(OK)
            } else {
                u.riga(&t("Nessun telefono con questa chiave."));
                Ok(ERRORI)
            }
        }
        "cartelle" => {
            let v: Vec<String> = comandi::radici().iter().map(|p| testo(p)).collect();
            for r in &v {
                u.riga(r);
            }
            u.metti("cartelle", json!(v));
            Ok(OK)
        }
        "condividi" => {
            let cartella = s.get_one::<PathBuf>("cartella").cloned().unwrap_or_default();
            comandi::aggiungi_radice(&cartella)?;
            u.riga(&tf("Condivisa con il telefono: {0}", &[&cartella.display()]));
            Ok(OK)
        }
        "togli" => {
            let cartella = s.get_one::<PathBuf>("cartella").cloned().unwrap_or_default();
            let reale = std::fs::canonicalize(&cartella).unwrap_or(cartella);
            comandi::togli_radice(&reale)?;
            u.riga(&tf("Non più condivisa: {0}", &[&reale.display()]));
            Ok(OK)
        }
        "avvia" => {
            let mut scelte = strade::Scelte::leggi();
            if let Some(l) = s.get_one::<String>("livello") {
                scelte.livello = serde_json::from_value(json!(l)).unwrap_or_default();
            }
            if let Some(r) = s.get_one::<String>("relay") {
                scelte.relay = r.clone();
            }
            if let Some(p) = s.get_one::<u16>("porta") {
                scelte.porta = *p;
            }
            if let Some(n) = s.get_one::<u32>("minuti") {
                scelte.minuti = *n;
                // chi dice quanto lo vuole acceso vale piu' della spunta della finestra
                scelte.sempre = false;
            }
            scelte.controlla()?;
            let chiavi = Chiavi::del_servizio()?;
            let opzioni = scelte.opzioni();
            let servizio = Servizio::avvia_con(&opzioni, chiavi.clone(), std::sync::Arc::new(comandi::GestoreBase))?;
            // quello che il servizio usa davvero: con una strada diversa quello salvato non conta
            let relay = opzioni.relay;
            let indirizzi: Vec<String> = servizio.indirizzi().iter().map(ToString::to_string).collect();
            if !indirizzi.is_empty() {
                u.riga(&tf("Remoto acceso su: {0}", &[&indirizzi.join(", ")]));
            } else if let Some(e) = servizio.guasto() {
                u.riga(&e);
            } else if scelte.livello != strade::Livello::Relay {
                u.riga(&t("Acceso, aspetto la rete"));
            }
            if let Some(r) = &relay {
                u.riga(&tf("Relay: {0}", &[r]));
                u.riga(&tf("Numero di questo PC per il relay: {0}", &[&relay::numero(&chiavi.pubblica)]));
            }
            u.metti("indirizzi", json!(indirizzi));
            if s.get_flag("invito") {
                // acceso ad aspettare la rete: un invito che non dice dove andare non porta da nessuna parte
                if indirizzi.is_empty() && relay.is_none() {
                    return Err(Errore::valore(t("Nessuna rete su cui ascoltare: collega il PC alla rete di casa o a Tailscale, oppure indica un relay.")));
                }
                let codice = invito::crea()?;
                let q = invito::Collegamento {
                    chiave: chiavi.pubblica.clone(),
                    codice,
                    indirizzi: indirizzi.clone(),
                    relay,
                };
                let testo_qr = q.testo();
                u.riga(&t("Inquadra questo QR con Organizer sul telefono (vale 5 minuti, una volta sola):"));
                if let Some(disegno) = invito::qr_terminale(&testo_qr) {
                    u.riga(&disegno);
                }
                // anche come testo: si incolla nell'app quando il QR non si puo' inquadrare
                u.riga(&testo_qr);
                u.metti("invito", json!(testo_qr));
            }
            u.riga(&t("Ctrl+C per spegnere."));
            u.fine();
            u.dati.clear();
            while servizio.acceso() && !c.ferma.richiesto() {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            invito::annulla();
            servizio.ferma();
            u.riga(&t("Remoto spento."));
            Ok(OK)
        }
        _ => Ok(USO),
    }
}

#[cfg(feature = "pianifica")]
fn pianificazione(u: &mut Uscita, comando: &str, m: &ArgMatches) -> Esito<i32> {
    use crate::pianifica;
    if comando == "giro" {
        // e' il comando che lancia il sistema: un'attivita' rimasta li' non fa girare un lavoro spento
        let accesa = |j: &pianifica::Job| if j.spenta { Err(Errore::valore(t("la pianificazione è spenta"))) } else { Ok(()) };
        let d = pianifica::giro_se(testo_di(m, "id"), &pianifica::esegui_cli, &accesa)?;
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
                    Some(pianifica::Azione::Backup { .. }) => format!("  {}", t("Backup")),
                    Some(pianifica::Azione::Spotify { .. }) => format!("  {}", t("Spotify")),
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
            // se si stava scrivendo una password, la console torna con l'eco
            rimetti_eco();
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
