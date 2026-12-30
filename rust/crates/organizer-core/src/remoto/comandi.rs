// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cosa fa il PC quando il telefono manda un comando.
//!
//! Le «radici» sono le uniche cartelle che il telefono puo' vedere o toccare: le sceglie chi usa il PC.
//! Una radice troppo larga (un disco intero, la cartella di casa, il sistema) si rifiuta, come per le Scadenze.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::base::{Errore, Esito};
use crate::lingua::{t, tf};
use crate::spazio::disco::{dentro_sistema, intoccabile, unita};

use crate::sicuro::{self, PostoCestino, annulla_registro, elenco_registri, giro_cestino};
use crate::spazio::disco::{Albero, Tipo};

use super::canale::{Flusso, JSON, MASSIMO_PEZZO};
use super::dispositivi::Dispositivo;
use super::{condivisione, lavori, telefono};
use super::protocollo::{
    CESTINA_MASSIMO, DiscoStato, FileDoppio, GruppoDoppi, PAGINA, PaginaDisco, PaginaDuplicati, Richiesta, Risposta, StatoPc,
    ProgrammaInstallato, TipoVoce, Trovato, VoceDisco, VoceTelefono,
};
use super::server::{Contesto, Gestore};
use super::{cartella, scrivi_intero};

/// Quanti gruppi di doppioni in una risposta.
const GRUPPI_PER_PAGINA: usize = 50;
/// Quanti file di un gruppo di doppioni si mandano (gli altri si contano soltanto).
const FILE_PER_GRUPPO: usize = 100;
/// Quanti errori del Cestino si mandano, e quanto lunghi al massimo.
const ERRORI_MASSIMI: usize = 20;
const ERRORE_LUNGO: usize = 300;
/// Una risposta deve stare in un pezzo del canale: le liste si accorciano sotto questo peso. Il
/// telefono va avanti di quante voci ha ricevuto, non di una pagina fissa.
pub(super) const PESO_RISPOSTA: usize = 55_000;

const MASSIMO_RADICI: usize = 16;
/// Quanti posti temporanei in una sola pulizia, e quanto lungo il nome di ognuno.
const NOMI_MASSIMI: usize = 64;
const NOME_LUNGO: usize = 200;
/// Quanti programmi in un solo «aggiorna» o «disinstalla».
const PROGRAMMI_MASSIMI: usize = 200;

fn file_radici() -> std::io::Result<PathBuf> {
    Ok(cartella()?.join("radici.json"))
}

/// Le cartelle ammesse (solo quelle che esistono ancora e si possono usare).
pub fn radici() -> Vec<PathBuf> {
    let Ok(f) = file_radici() else { return Vec::new() };
    let Ok(byte) = fs::read(f) else { return Vec::new() };
    let v: Vec<String> = serde_json::from_slice(&byte).unwrap_or_default();
    v.into_iter().map(PathBuf::from).filter(|p| p.is_dir() && controlla(p).is_ok()).collect()
}

/// Controlla una cartella prima di farne una radice.
pub(super) fn controlla(p: &Path) -> Esito<()> {
    let male = |x: &Path| !percorso_locale(x) || (!disco_dei_dati(x) && (intoccabile(x) || dentro_sistema(x)));
    // il testo scritto e poi il percorso vero (forma corta, giunzioni, \\?\ tolto): tutti e due
    if male(p) || fs::canonicalize(p).is_ok_and(|v| male(&senza_verbatim(&v))) {
        return Err(Errore::valore(tf(
            "questa cartella non si può condividere con il telefono: {0}. Scegline una più precisa, per esempio Download.",
            &[&p.display()],
        )));
    }
    Ok(())
}

/// Un disco intero che non e' quello di Windows (`N:\`): si puo' condividere o usare per il backup.
/// Il disco di Windows mai.
fn disco_dei_dati(p: &Path) -> bool {
    if !cfg!(windows) || !percorso_locale(p) {
        return false;
    }
    let p = senza_verbatim(p);
    let testo = p.to_string_lossy().to_lowercase();
    let sistema = crate::ambiente::variabile_piena("SystemDrive").unwrap_or_else(|| "C:".into()).to_lowercase();
    // solo «X:\»: lettera, due punti, barra
    testo.len() == 3 && testo.ends_with(":\\") && !testo.starts_with(&sistema) && !disco_con_il_profilo(&testo)
}

/// Un disco diverso da quello di Windows puo' avere il profilo di chi usa il PC, i dati dei programmi,
/// quelli di Organizer o un altro Windows: intero non si condivide.
fn disco_con_il_profilo(disco: &str) -> bool {
    let sta_li = |p: &Path| senza_verbatim(p).to_string_lossy().to_lowercase().starts_with(disco);
    ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "SystemRoot"]
        .iter()
        .filter_map(|v| crate::ambiente::variabile_piena(v))
        .any(|v| sta_li(Path::new(&v)))
        || super::cartella().is_ok_and(|c| sta_li(&c))
        || Path::new(&format!("{disco}windows\\system32")).is_dir()
}

/// Un percorso su un disco di questo PC. Su Windows solo `C:\…` (anche `\\?\C:\…`): niente percorsi
/// di rete (`\\host\…`, WebDAV) ne' dispositivi o pipe (`\\.\…`). Si guarda solo il testo, PRIMA di
/// toccare il disco: aprire un percorso di rete fa collegare Windows a quell'host, che riceverebbe
/// l'impronta della password dell'utente.
pub fn percorso_locale(p: &Path) -> bool {
    #[cfg(windows)]
    let disco = {
        use std::path::{Component, Prefix};
        matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    };
    #[cfg(not(windows))]
    let disco = true;
    p.is_absolute() && disco
}

/// `\\?\C:\cartella` diventa `C:\cartella` (i controlli sulle cartelle di sistema guardano quella forma).
fn senza_verbatim(p: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(resto) = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|r| !r.starts_with(r"UNC\")) {
        return PathBuf::from(resto);
    }
    p.to_path_buf()
}

/// Aggiunge una radice.
pub fn aggiungi_radice(p: &Path) -> Esito<()> {
    controlla(p)?;
    if !p.is_dir() {
        return Err(Errore::valore(t("Scegli una cartella che esiste.")));
    }
    let mut v = radici();
    let p = fs::canonicalize(p)?;
    if v.contains(&p) {
        return Ok(());
    }
    if v.len() >= MASSIMO_RADICI {
        return Err(Errore::valore(t("Troppe cartelle condivise: togline una prima.")));
    }
    v.push(p);
    salva(&v)
}

/// Toglie una radice.
pub fn togli_radice(p: &Path) -> Esito<()> {
    let v: Vec<PathBuf> = radici().into_iter().filter(|x| x != p).collect();
    salva(&v)
}

fn salva(v: &[PathBuf]) -> Esito<()> {
    let testi: Vec<String> = v.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let byte = serde_json::to_vec_pretty(&testi).map_err(|e| Errore::esecuzione(e.to_string()))?;
    Ok(scrivi_intero(&file_radici()?, &byte)?)
}

/// Un percorso che arriva dal telefono, risolto: deve stare dentro una radice. `..`, collegamenti e
/// percorsi assoluti che escono dalle radici si rifiutano (si confronta il percorso vero, non il testo).
pub fn dentro_le_radici(relativo: &str) -> Option<PathBuf> {
    let p = Path::new(relativo);
    if !percorso_locale(p) {
        return None;
    }
    let reale = fs::canonicalize(p).ok()?;
    radici().iter().filter_map(|r| fs::canonicalize(r).ok()).any(|r| reale.starts_with(&r)).then_some(reale)
}

/// Il gestore di tutti i comandi.
pub struct GestoreBase;

pub(super) fn rispondi(f: &mut dyn Flusso, r: &Risposta) -> std::io::Result<()> {
    let byte = serde_json::to_vec(r).map_err(std::io::Error::other)?;
    if byte.len() > MASSIMO_PEZZO {
        // una voce sola troppo grande (un percorso lunghissimo): un errore invece del canale che cade
        let e = serde_json::to_vec(&Risposta::errore("troppo_grande", "risposta troppo grande")).map_err(std::io::Error::other)?;
        return f.invia(JSON, &e);
    }
    f.invia(JSON, &byte)
}

fn peso<T: Serialize>(x: &T) -> usize {
    serde_json::to_vec(x).map_or(usize::MAX, |v| v.len())
}

/// Quante voci entrano in una risposta che senza voci pesa `base` (almeno una).
pub(super) fn quante<T: Serialize>(base: usize, voci: &[T]) -> usize {
    let mut tot = base;
    let mut n = 0;
    for v in voci {
        tot = tot.saturating_add(peso(v) + 1);
        if tot > PESO_RISPOSTA && n > 0 {
            break;
        }
        n += 1;
    }
    n
}

impl Gestore for GestoreBase {
    fn gestisci(&self, d: &Dispositivo, richiesta: Richiesta, f: &mut dyn Flusso, c: &Contesto) -> std::io::Result<()> {
        // durante un trasferimento lungo si ricontrolla che il telefono non sia stato revocato
        let ancora = || super::da_esadecimale(&d.chiave).is_some_and(|k| super::dispositivi::abilitato(&k).is_some());
        match richiesta {
            Richiesta::Ping => rispondi(f, &Risposta::Pong),
            Richiesta::Stato => {
                let dischi = unita()
                    .into_iter()
                    .map(|u| DiscoStato { percorso: u.percorso.to_string_lossy().into_owned(), totale: u.totale, libero: u.libero })
                    .collect();
                let sistema = format!("{:?}", crate::ambiente::sistema());
                rispondi(f, &Risposta::Stato(StatoPc { versione: crate::VERSIONE.to_string(), sistema, dischi }))
            }
            Richiesta::Radici => {
                let radici = radici().iter().map(|p| p.to_string_lossy().into_owned()).collect();
                rispondi(f, &Risposta::Radici { radici })
            }
            Richiesta::AvviaDisco { cartella } => avvia(f, &cartella, lavori::avvia_disco),
            Richiesta::AvviaDuplicati { cartella } => avvia(f, &cartella, lavori::avvia_duplicati),
            Richiesta::Lavori => rispondi(f, &Risposta::Lavori { lavori: lavori::elenco() }),
            Richiesta::Lavoro { id } => match lavori::info(id) {
                Some(i) => rispondi(f, &Risposta::Lavoro(i)),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::FermaLavoro { id } => {
                if lavori::ferma(id) { rispondi(f, &Risposta::Fatto) } else { rispondi(f, &non_trovato()) }
            }
            Richiesta::TogliLavoro { id } => {
                if lavori::togli(id) { rispondi(f, &Risposta::Fatto) } else { rispondi(f, &non_trovato()) }
            }
            Richiesta::DiscoNodo { id, nodo, da } => match lavori::albero(id) {
                Some(a) => match pagina_disco(&a, nodo, da) {
                    Some(p) => rispondi(f, &Risposta::DiscoNodo(p)),
                    None => rispondi(f, &non_trovato()),
                },
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::DuplicatiGruppi { id, da } => match lavori::gruppi(id) {
                Some(g) => rispondi(f, &Risposta::Duplicati(pagina_doppi(&g, da))),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::Cestina { percorsi } => rispondi(f, &cestina(&percorsi)),
            Richiesta::AnnullaUltimo => rispondi(f, &annulla_ultimo()),
            Richiesta::Elenca { cartella, da } => condivisione::elenca(f, &cartella, da),
            Richiesta::Scarica { percorso, da_byte } => condivisione::scarica(f, &percorso, da_byte, &ancora),
            Richiesta::TelPiano => rispondi(f, &piano_telefono(&telefono::domanda(&d.chiave))),
            Richiesta::TelMancanti { voci } => rispondi(f, &mancanti(d, &voci)),
            Richiesta::TelSalva { percorso, byte, modificato, sha256 } => {
                let piano = telefono::piano(&d.chiave);
                // la cartella scelta deve esserci ancora: cancellata o su un disco staccato non si ricrea
                let scelta = piano.cartella.clone().filter(|c| c.is_dir());
                let (Some(scelta), Some(base)) = (scelta, telefono::cartella_del_telefono(&piano, d)) else {
                    return rispondi(f, &non_attivo());
                };
                if piano.ferma {
                    return rispondi(f, &Risposta::errore("fermato", "fermato dal PC"));
                }
                // prima di creare cartelle
                if let Some(no) = condivisione::annuncio_sbagliato(byte, &sha256) {
                    return rispondi(f, &no);
                }
                condivisione::ripassa_parziali(&base);
                let Some((dove, nome)) = telefono::pezzi(&percorso).and_then(|p| telefono::posto(&base, &p)) else {
                    return rispondi(f, &Risposta::errore("nome_non_valido", "percorso non valido"));
                };
                // «Ferma» o «Non fare più il backup» premuti sul PC interrompono anche il file che sta arrivando
                let continua = || {
                    telefono::vivo(&d.chiave);
                    let p = telefono::piano(&d.chiave);
                    ancora() && !p.ferma && p.cartella.as_ref() == Some(&scelta)
                };
                condivisione::ricevi_in(f, &dove, &nome, byte, &sha256, Some(&condivisione::Copia { base: &base, modificato }), &continua)
            }
            Richiesta::TelStato { fatti, totali, byte, errori, finito, assenti } => {
                let giro = telefono::Giro { quando: 0, fatti, totali, byte, errori, finito, assenti };
                match telefono::avanzamento(&d.chiave, giro) {
                    Ok(p) => rispondi(f, &piano_telefono(&p)),
                    Err(_) => rispondi(f, &non_attivo()),
                }
            }
            Richiesta::Carica { cartella, nome, byte, sha256 } => {
                condivisione::carica(f, &cartella, &nome, byte, &sha256, &ancora)
            }
            Richiesta::Monitor => {
                #[cfg(feature = "sensori")]
                return rispondi(f, &monitor());
                #[cfg(not(feature = "sensori"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::GiocoAperto { noto, attendi } => {
                #[cfg(feature = "giochi")]
                return super::giochi::aperto(f, c, &noto, attendi);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (noto, attendi, c);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Negozio { gioco, lingua, da } => {
                #[cfg(feature = "giochi")]
                return super::giochi::negozio(f, &gioco, &lingua, da);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (gioco, lingua, da);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Obiettivi { lingua, noto, da } => {
                #[cfg(feature = "giochi")]
                return super::giochi::obiettivi(f, &lingua, &noto, da);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (lingua, noto, da);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::NegozioIcone { gioco, ids } => {
                #[cfg(feature = "giochi")]
                return super::giochi::negozio_icone(f, &gioco, &ids);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (gioco, ids);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Storico { id } => {
                #[cfg(feature = "giochi")]
                return super::giochi::storico(f, &id);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::BuildCampione { campione, lingua } => {
                #[cfg(feature = "giochi")]
                return super::giochi::build_campione(f, &campione, &lingua);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (campione, lingua);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Build { eroe, lingua } => {
                #[cfg(feature = "giochi")]
                return super::giochi::build(f, &eroe, &lingua);
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (eroe, lingua);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Partita => {
                #[cfg(feature = "giochi")]
                return super::giochi::partita(f);
                #[cfg(not(feature = "giochi"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::AvviaSalute => {
                #[cfg(feature = "smart")]
                return avviato(f, lavori::avvia_salute());
                #[cfg(not(feature = "smart"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::Salute { id } => match lavori::salute(id) {
                Some(d) => rispondi(f, &Risposta::Salute { dischi: d.to_vec() }),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::AvviaIntegrita { cartella } => {
                #[cfg(feature = "integrita")]
                return avvia(f, &cartella, lavori::avvia_integrita);
                #[cfg(not(feature = "integrita"))]
                {
                    let _ = cartella;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AvviaVuote { cartella } => avvia(f, &cartella, lavori::avvia_vuote),
            Richiesta::Trovati { id, da } => match lavori::trovati(id) {
                Some(v) => rispondi(f, &pagina_trovati(&v, da)),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::AvviaTemporanei => {
                #[cfg(feature = "temporanei")]
                return avviato(f, lavori::avvia_temporanei());
                #[cfg(not(feature = "temporanei"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::Temporanei { id } => match lavori::temporanei(id) {
                Some(p) => rispondi(f, &Risposta::Temporanei { posti: p.to_vec() }),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::PulisciTemporanei { nomi } => {
                if nomi.is_empty() || nomi.len() > NOMI_MASSIMI || nomi.iter().any(|n| n.chars().count() > NOME_LUNGO) {
                    return rispondi(f, &Risposta::errore("troppi", "da 1 a 64 posti alla volta"));
                }
                #[cfg(feature = "temporanei")]
                return avviato(f, lavori::avvia_pulizia(nomi));
                #[cfg(not(feature = "temporanei"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::AvviaBloccati { percorso } => {
                #[cfg(feature = "bloccati")]
                return match dentro_le_radici(&percorso) {
                    Some(p) => avviato(f, lavori::avvia_bloccati(p)),
                    None => rispondi(f, &fuori_dalle_radici()),
                };
                #[cfg(not(feature = "bloccati"))]
                {
                    let _ = percorso;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Bloccati { id } => {
                #[cfg(feature = "bloccati")]
                return match lavori::bloccati(id) {
                    Some(v) => rispondi(f, &programmi(&v)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "bloccati"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::ChiudiProgramma { id, pid } => {
                #[cfg(feature = "bloccati")]
                return rispondi(f, &chiudi_programma(id, pid));
                #[cfg(not(feature = "bloccati"))]
                {
                    let _ = (id, pid);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Automazioni => {
                #[cfg(feature = "pianifica")]
                return rispondi(f, &automazioni());
                #[cfg(not(feature = "pianifica"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::EseguiAutomazione { id } => {
                #[cfg(feature = "pianifica")]
                return match eseguibile(&id) {
                    Ok(()) => avviato(f, lavori::avvia_automazione(id)),
                    Err(r) => rispondi(f, &r),
                };
                #[cfg(not(feature = "pianifica"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AvviaInstallati => avviato(f, lavori::avvia_installati()),
            Richiesta::Installati { id, da } => match lavori::installati(id) {
                Some((fam, v)) => rispondi(f, &pagina_installati(fam, &v, da)),
                None => rispondi(f, &non_trovato()),
            },
            Richiesta::AggiornaProgrammi { id, ids } => {
                if ids.is_empty() || ids.len() > PROGRAMMI_MASSIMI {
                    return rispondi(f, &Risposta::errore("troppi", "da 1 a 200 programmi alla volta"));
                }
                avviato(f, lavori::avvia_aggiornamento(id, ids))
            }
            Richiesta::DisinstallaProgrammi { id, ids } => {
                if ids.is_empty() || ids.len() > PROGRAMMI_MASSIMI {
                    return rispondi(f, &Risposta::errore("troppi", "da 1 a 200 programmi alla volta"));
                }
                avviato(f, lavori::avvia_rimozione(id, ids))
            }
            Richiesta::AvviaBrowser => {
                #[cfg(feature = "browser")]
                return avviato(f, lavori::avvia_browser());
                #[cfg(not(feature = "browser"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::Browser { id } => {
                #[cfg(feature = "browser")]
                return match lavori::browser(id) {
                    Some(v) => rispondi(f, &profili_browser(&v)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "browser"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::PulisciCacheBrowser { id, profili } => {
                if profili.is_empty() || profili.len() > NOMI_MASSIMI || profili.iter().any(|n| n.chars().count() > NOME_LUNGO) {
                    return rispondi(f, &Risposta::errore("troppi", "da 1 a 64 profili alla volta"));
                }
                #[cfg(feature = "browser")]
                return match lavori::browser(id) {
                    None => rispondi(f, &non_trovato()),
                    Some(v) if !profili.iter().all(|s| v.iter().any(|p| &p.id == s)) => rispondi(f, &fuori_elenco()),
                    Some(_) => avviato(f, lavori::avvia_pulizia_browser(id, profili)),
                };
                #[cfg(not(feature = "browser"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AvviaGiochi { analizza } => {
                #[cfg(feature = "giochi")]
                return avviato(f, super::giochi::avvia(analizza));
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = analizza;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Giochi { id, da } => {
                #[cfg(feature = "giochi")]
                return match lavori::giochi(id) {
                    Some(v) => rispondi(f, &pagina_giochi(&v, da)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (id, da);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::ComprimiGioco { id, gioco, togli } => {
                #[cfg(feature = "giochi")]
                return match super::giochi::scelto(id, &gioco) {
                    Some(g) => avviato(f, super::giochi::comprimi(g, togli)),
                    None => rispondi(f, &fuori_elenco()),
                };
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (id, gioco, togli);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::TieniGioco { id, gioco, tieni } => {
                #[cfg(feature = "giochi")]
                return match super::giochi::scelto(id, &gioco).map(|g| super::giochi::tieni(&g, tieni)) {
                    Some(Ok(())) => rispondi(f, &Risposta::Fatto),
                    Some(Err(testo)) => rispondi(f, &Risposta::errore("non_fatto", &testo)),
                    None => rispondi(f, &fuori_elenco()),
                };
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (id, gioco, tieni);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::DisinstallaGioco { id, gioco } => {
                #[cfg(feature = "giochi")]
                return match super::giochi::scelto(id, &gioco) {
                    Some(g) => avviato(f, super::giochi::disinstalla(g)),
                    None => rispondi(f, &fuori_elenco()),
                };
                #[cfg(not(feature = "giochi"))]
                {
                    let _ = (id, gioco);
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Sincronizzazioni => {
                #[cfg(feature = "sincronizza")]
                return rispondi(f, &coppie());
                #[cfg(not(feature = "sincronizza"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::AvviaConfronto { coppia } => {
                #[cfg(feature = "sincronizza")]
                return match crate::sincronizza::trova(&coppia) {
                    Some(c) => avviato(f, lavori::avvia_confronto(c)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "sincronizza"))]
                {
                    let _ = coppia;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Confronto { id } => {
                #[cfg(feature = "sincronizza")]
                return match lavori::confronto(id) {
                    Some(p) => rispondi(f, &riassunto_confronto(&p)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "sincronizza"))]
                {
                    let _ = id;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AvviaSincronizzazione { id_confronto } => {
                #[cfg(feature = "sincronizza")]
                return match lavori::confronto(id_confronto) {
                    Some(_) => avviato(f, lavori::avvia_sincronizzazione(id_confronto)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "sincronizza"))]
                {
                    let _ = id_confronto;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Backup => {
                #[cfg(feature = "backup")]
                return rispondi(f, &processi_backup());
                #[cfg(not(feature = "backup"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::AvviaBackup { processo } => {
                #[cfg(feature = "backup")]
                return match crate::backup::trova(&processo) {
                    Some(p) => avviato(f, lavori::avvia_backup(p)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "backup"))]
                {
                    let _ = processo;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::Spotify => {
                #[cfg(feature = "spotify")]
                return rispondi(f, &profili_spotify());
                #[cfg(not(feature = "spotify"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::Servizi => {
                #[cfg(feature = "servizi")]
                return rispondi(f, &account_servizi());
                #[cfg(not(feature = "servizi"))]
                rispondi(f, &non_disponibile())
            }
            Richiesta::AvviaServizio { account } => {
                #[cfg(feature = "servizi")]
                return match crate::servizi::per_impronta(&account) {
                    Some(a) => avviato(f, lavori::avvia_servizio(a)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "servizi"))]
                {
                    let _ = account;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AvviaSpotify { profilo } => {
                #[cfg(feature = "spotify")]
                return match crate::spotify::per_impronta(&profilo) {
                    Some(p) => avviato(f, lavori::avvia_spotify(p)),
                    None => rispondi(f, &non_trovato()),
                };
                #[cfg(not(feature = "spotify"))]
                {
                    let _ = profilo;
                    rispondi(f, &non_disponibile())
                }
            }
            Richiesta::AccendiAutomazione { id, accesa } => {
                #[cfg(feature = "pianifica")]
                return rispondi(f, &accendi_automazione(&id, accesa));
                #[cfg(not(feature = "pianifica"))]
                {
                    let _ = (id, accesa);
                    rispondi(f, &non_disponibile())
                }
            }
        }
    }
}

fn non_trovato() -> Risposta {
    Risposta::errore("non_trovato", "non trovato")
}

/// Questo PC non ha la parte che serve (un programma costruito senza quella sezione).
#[allow(dead_code)]
fn non_disponibile() -> Risposta {
    Risposta::errore("non_disponibile", "questa funzione non c'è nell'Organizer di questo PC")
}

fn piano_telefono(p: &telefono::Piano) -> Risposta {
    Risposta::TelPiano {
        categorie: p.categorie.clone(),
        cadenza: p.cadenza.clone(),
        avvia: p.richiesta != 0,
        ferma: p.ferma,
        pronto: p.cartella.as_ref().is_some_and(|c| c.is_dir()),
    }
}

fn non_attivo() -> Risposta {
    Risposta::errore("non_attivo", "sul PC non è stata scelta la cartella del backup")
}

fn mancanti(d: &Dispositivo, voci: &[VoceTelefono]) -> Risposta {
    if voci.len() > telefono::MASSIMO_VOCI {
        return Risposta::errore("troppi", "troppi file in una volta");
    }
    let piano = telefono::piano(&d.chiave);
    let Some(base) = telefono::cartella_del_telefono(&piano, d).filter(|_| piano.cartella.as_ref().is_some_and(|c| c.is_dir())) else {
        return non_attivo();
    };
    let indici = voci
        .iter()
        .enumerate()
        .filter(|(_, v)| telefono::pezzi(&v.percorso).is_some_and(|p| !telefono::presente(&base, &p, v.byte, v.modificato)))
        .filter_map(|(i, _)| u32::try_from(i).ok())
        .collect();
    Risposta::TelMancanti { indici }
}

fn fuori_dalle_radici() -> Risposta {
    Risposta::errore("fuori_dalle_radici", "questa cartella non è condivisa con il telefono")
}

fn avvia(f: &mut dyn Flusso, cartella: &str, via: impl FnOnce(PathBuf) -> Esito<u32>) -> std::io::Result<()> {
    let Some(p) = dentro_le_radici(cartella).filter(|p| p.is_dir()) else {
        return rispondi(f, &fuori_dalle_radici());
    };
    avviato(f, via(p))
}

/// Un lavoro avviato, o l'errore senza percorsi completi (delle radici resta l'ultimo nome).
#[allow(dead_code)]
fn avviato(f: &mut dyn Flusso, esito: Esito<u32>) -> std::io::Result<()> {
    match esito {
        Ok(id) => rispondi(f, &Risposta::Avviato { id }),
        Err(e) => rispondi(f, &Risposta::errore("non_avviato", &lavori::senza_percorsi(&e.to_string(), &radici()))),
    }
}

/// Il monitor: un lettore solo per tutto il PC (la velocita' e' la differenza fra due letture).
#[cfg(feature = "sensori")]
fn monitor() -> Risposta {
    use super::protocollo::{GradiDisco, MonitorPc, SchedaVideo, VolumeMonitor};
    use crate::sensori::Sensori;
    use std::sync::Mutex;
    static SENSORI: Mutex<Option<Sensori>> = Mutex::new(None);
    let l = {
        let mut s = SENSORI.lock().unwrap_or_else(|e| e.into_inner());
        s.get_or_insert_with(Sensori::new).leggi()
    };
    Risposta::Monitor(Box::new(MonitorPc {
        cpu_nome: l.cpu_nome,
        cpu: l.cpu,
        mhz: l.mhz,
        cpu_gradi: l.cpu_gradi,
        ram_usata: l.ram_usata,
        ram_totale: l.ram_totale,
        swap_usata: l.swap_usata,
        swap_totale: l.swap_totale,
        gpu: l
            .gpu
            .into_iter()
            .take(8)
            .map(|g| SchedaVideo { nome: g.nome, uso: g.uso, mem_usata: g.mem_usata, mem_totale: g.mem_totale, gradi: g.gradi })
            .collect(),
        volumi: l
            .volumi
            .into_iter()
            .take(32)
            .map(|v| VolumeMonitor { nome: v.nome, totale: v.totale, libero: v.libero, lettura: v.lettura, scrittura: v.scrittura })
            .collect(),
        dischi: l.dischi.into_iter().take(32).map(|d| GradiDisco { nome: d.nome, gradi: d.gradi }).collect(),
        giu: l.giu,
        su: l.su,
        acceso: l.acceso,
    }))
}

fn pagina_installati(fam: &str, v: &[crate::aggiorna::installati::Installato], da: u32) -> Risposta {
    let totale = u32::try_from(v.len()).unwrap_or(u32::MAX);
    let mut voci: Vec<ProgrammaInstallato> = v
        .iter()
        .skip(da as usize)
        .take(PAGINA as usize)
        .map(|p| ProgrammaInstallato {
            nome: p.nome.chars().take(200).collect(),
            id: p.id.clone(),
            versione: p.versione.chars().take(60).collect(),
            nuova: p.nuova.as_ref().map(|n| n.chars().take(60).collect()),
            aggiornabile: p.aggiornabile,
            // quelli che dal telefono non si tolgono (driver, VPN, antivirus...) non si offrono
            rimovibile: p.rimovibile && !crate::aggiorna::installati::critico_dal_telefono(fam, &p.id),
        })
        .collect();
    let base = peso(&Risposta::Installati { totale, da, voci: Vec::new() });
    voci.truncate(quante(base, &voci));
    Risposta::Installati { totale, da, voci }
}

#[cfg(feature = "giochi")]
fn pagina_giochi(v: &[super::giochi::Voce], da: u32) -> Risposta {
    let totale = u32::try_from(v.len()).unwrap_or(u32::MAX);
    let mut voci = super::giochi::per_il_telefono(v.iter().skip(da as usize).take(PAGINA as usize));
    let base = peso(&Risposta::Giochi { totale, da, voci: Vec::new() });
    voci.truncate(quante(base, &voci));
    Risposta::Giochi { totale, da, voci }
}

fn pagina_trovati(v: &[Trovato], da: u32) -> Risposta {
    let mut voci: Vec<Trovato> = v.iter().skip(da as usize).take(PAGINA as usize).cloned().collect();
    let totale = u32::try_from(v.len()).unwrap_or(u32::MAX);
    let base = peso(&Risposta::Trovati { totale, da, voci: Vec::new() });
    voci.truncate(quante(base, &voci));
    Risposta::Trovati { totale, da, voci }
}

#[cfg(feature = "bloccati")]
fn programmi(v: &[crate::bloccati::Programma]) -> Risposta {
    use super::protocollo::ProgrammaAperto;
    let mut programmi: Vec<ProgrammaAperto> = v
        .iter()
        .take(PAGINA as usize)
        .map(|p| ProgrammaAperto {
            pid: p.pid,
            nome: p.nome.clone(),
            sistema: p.sistema,
            file: u32::try_from(p.file.len()).unwrap_or(u32::MAX),
        })
        .collect();
    programmi.truncate(quante(peso(&Risposta::Bloccati { programmi: Vec::new() }), &programmi));
    Risposta::Bloccati { programmi }
}

/// Chiude (con la richiesta gentile, come la sezione File bloccati) solo un programma trovato dal
/// lavoro `id`: il telefono non puo' nominare un processo qualsiasi.
#[cfg(feature = "bloccati")]
fn chiudi_programma(id: u32, pid: u32) -> Risposta {
    let Some(trovati) = lavori::bloccati(id) else { return non_trovato() };
    let Some(p) = trovati.iter().find(|p| p.pid == pid) else { return non_trovato() };
    match crate::bloccati::chiedi_chiusura(p) {
        Ok(()) => Risposta::Fatto,
        Err(e) => Risposta::errore("non_chiuso", &e.to_string()),
    }
}

#[cfg(feature = "pianifica")]
fn automazioni() -> Risposta {
    use super::protocollo::Automazione;
    use crate::pianifica::{self, Azione};
    let radici = radici();
    let mut voci: Vec<Automazione> = pianifica::carica()
        .into_iter()
        .take(PAGINA as usize)
        .map(|j| {
            let azione = match &j.azione {
                None => "",
                Some(Azione::Cestino) => "cestino",
                Some(Azione::Sposta { .. }) => "sposta",
                Some(Azione::Elimina) => "elimina",
                Some(Azione::Backup { .. }) => "backup",
                Some(Azione::Spotify { .. }) => "spotify",
            };
            // al telefono niente percorsi completi: dei pezzi che lo sono resta l'ultimo nome
            let mut percorsi = radici.clone();
            percorsi.extend(lavori::percorsi_job(&j));
            let comando = j
                .comando
                .iter()
                .map(|s| if std::path::Path::new(s).is_absolute() { lavori::corto(std::path::Path::new(s)) } else { s.clone() })
                .collect::<Vec<_>>()
                .join(" ");
            Automazione {
                ultimo: lavori::senza_percorsi(&pianifica::riassunto(pianifica::ultimo(&j.id).as_ref()), &percorsi),
                eseguibile: !lavori::elimina_per_sempre(&j),
                accesa: !j.spenta,
                comando: lavori::senza_percorsi(&comando, &percorsi),
                azione: azione.to_string(),
                id: j.id,
                nome: j.nome,
                ora: j.ora,
            }
        })
        .collect();
    voci.truncate(quante(peso(&Risposta::Automazioni { voci: Vec::new() }), &voci));
    Risposta::Automazioni { voci }
}

/// Dal telefono si lancia solo un'automazione che c'e' e che non elimina per sempre (il protocollo
/// non cancella mai niente in modo definitivo).
#[cfg(feature = "pianifica")]
fn eseguibile(id: &str) -> Result<(), Risposta> {
    match crate::pianifica::carica().into_iter().find(|j| j.id == id) {
        None => Err(non_trovato()),
        Some(j) if lavori::elimina_per_sempre(&j) => Err(non_dal_telefono()),
        Some(_) => Ok(()),
    }
}

#[cfg(feature = "pianifica")]
fn non_dal_telefono() -> Risposta {
    Risposta::errore("non_dal_telefono", "questa automazione elimina per sempre: si accende e si lancia solo dal PC")
}

/// Accende o spegne un'automazione. Spegnere si puo' sempre; accendere una che elimina per sempre
/// no: poi la lancerebbe il sistema da solo. Il controllo e' sul job riletto da `accendi_se`.
#[cfg(feature = "pianifica")]
fn accendi_automazione(id: &str, accesa: bool) -> Risposta {
    use std::cell::Cell;
    let rifiutata = Cell::new(false);
    let mut percorsi = radici();
    let esito = crate::pianifica::accendi_se(id, accesa, &|j| {
        if lavori::elimina_per_sempre(j) {
            rifiutata.set(true);
            return Err(Errore::Annullato); // la risposta la sceglie chi chiama
        }
        Ok(())
    });
    if let Some(j) = crate::pianifica::carica().into_iter().find(|j| j.id == id) {
        percorsi.extend(lavori::percorsi_job(&j));
    }
    match esito {
        _ if rifiutata.get() => non_dal_telefono(),
        Ok(true) => Risposta::Fatto,
        Ok(false) => non_trovato(),
        Err(e) => Risposta::errore("non_fatto", &lavori::senza_percorsi(&e.to_string(), &percorsi)),
    }
}

/// Un nome che l'elenco letto dal PC non ha.
#[allow(dead_code)]
fn fuori_elenco() -> Risposta {
    Risposta::errore("fuori_elenco", "non è nell'elenco letto dal PC: rileggilo")
}

#[cfg(feature = "browser")]
fn profili_browser(v: &[super::protocollo::ProfiloBrowser]) -> Risposta {
    let mut profili: Vec<_> = v.iter().take(PAGINA as usize).cloned().collect();
    profili.truncate(quante(peso(&Risposta::Browser { profili: Vec::new() }), &profili));
    Risposta::Browser { profili }
}

#[cfg(feature = "sincronizza")]
fn nome_modo(m: crate::sincronizza::Modo) -> String {
    match m {
        crate::sincronizza::Modo::Copia => "copia",
        crate::sincronizza::Modo::Specchio => "specchio",
    }
    .to_string()
}

/// Le coppie salvate: delle cartelle solo l'ultimo pezzo.
#[cfg(feature = "sincronizza")]
fn coppie() -> Risposta {
    use super::protocollo::CoppiaSincronizza;
    let mut coppie: Vec<CoppiaSincronizza> = crate::sincronizza::carica()
        .into_iter()
        .take(PAGINA as usize)
        .map(|c| CoppiaSincronizza {
            nome: c.nome.chars().take(200).collect(),
            modo: nome_modo(c.modo),
            origine: lavori::corto(&c.origine).chars().take(200).collect(),
            destinazione: lavori::corto(&c.destinazione).chars().take(200).collect(),
            id: c.id,
        })
        .collect();
    coppie.truncate(quante(peso(&Risposta::Sincronizzazioni { coppie: Vec::new() }), &coppie));
    Risposta::Sincronizzazioni { coppie }
}

/// Quanti nomi di esempio per categoria, e quanto lunghi al massimo.
#[cfg(feature = "sincronizza")]
const ESEMPI_PER_CATEGORIA: usize = 10;
#[cfg(feature = "sincronizza")]
const ESEMPIO_LUNGO: usize = 120;

/// Un percorso relativo accorciato: se e' troppo lungo resta la fine (il nome del file).
#[cfg(feature = "sincronizza")]
fn accorcia(rel: &str) -> String {
    let n = rel.chars().count();
    if n <= ESEMPIO_LUNGO {
        return rel.to_string();
    }
    std::iter::once('…').chain(rel.chars().skip(n - (ESEMPIO_LUNGO - 1))).collect()
}

/// Il confronto in numeri, con i primi nomi relativi di ogni categoria (mai l'elenco intero).
#[cfg(feature = "sincronizza")]
fn riassunto_confronto(p: &crate::sincronizza::Piano) -> Risposta {
    use super::protocollo::{EsempioConfronto, RiassuntoConfronto};
    use crate::sincronizza::{Categoria, Scelte};
    let n = |c| u32::try_from(p.quanti(c)).unwrap_or(u32::MAX);
    let mut esempi = Vec::new();
    for (c, nome) in [
        (Categoria::Nuovo, "nuovo"),
        (Categoria::Cambiato, "cambiato"),
        (Categoria::SoloDestinazione, "solo_destinazione"),
        (Categoria::Conflitto, "conflitto"),
    ] {
        esempi.extend(
            p.di(c).take(ESEMPI_PER_CATEGORIA).map(|v| EsempioConfronto { categoria: nome.to_string(), nome: accorcia(&v.rel) }),
        );
    }
    let saltati = p.saltati.len() + p.solo_cloud.len() + p.illeggibili.len();
    let mut r = RiassuntoConfronto {
        coppia: p.coppia.nome.chars().take(200).collect(),
        modo: nome_modo(p.coppia.modo),
        nuovi: n(Categoria::Nuovo),
        cambiati: n(Categoria::Cambiato),
        uguali: n(Categoria::Uguale),
        solo_destinazione: n(Categoria::SoloDestinazione),
        conflitti: n(Categoria::Conflitto),
        byte: p.byte_da_copiare(&Scelte::new()),
        saltati: u32::try_from(saltati).unwrap_or(u32::MAX),
        incompleto: p.incompleto,
        esempi: Vec::new(),
    };
    esempi.truncate(quante(peso(&Risposta::Confronto(r.clone())), &esempi));
    r.esempi = esempi;
    Risposta::Confronto(r)
}

/// I profili Spotify collegati: id corto, nome e stato in una riga (niente percorsi, niente token).
#[cfg(feature = "spotify")]
fn profili_spotify() -> Risposta {
    use super::protocollo::ProfiloSpotify;
    let a = crate::spotify::carica().unwrap_or_default();
    let mut profili: Vec<ProfiloSpotify> = a
        .profili
        .iter()
        .take(PAGINA as usize)
        .map(|p| {
            let (stato, guarda) = crate::spotify::stato_profilo(p);
            ProfiloSpotify {
                id: crate::spotify::impronta(&p.id),
                nome: p.nome.chars().take(200).collect(),
                stato: lavori::senza_percorsi(&stato, &[a.cartella_copie()]),
                guarda,
                ore: crate::spotify::ore_dall_ultima(p).and_then(|h| u64::try_from(h).ok()),
            }
        })
        .collect();
    profili.truncate(quante(peso(&Risposta::Spotify { profili: Vec::new() }), &profili));
    Risposta::Spotify { profili }
}

/// Gli account Export oltre a Spotify: id corto, servizio, nome e stato in una riga (niente indirizzi, niente token).
#[cfg(feature = "servizi")]
fn account_servizi() -> Risposta {
    use super::protocollo::AccountServizio;
    let i = crate::servizi::carica().unwrap_or_default();
    let mut account: Vec<AccountServizio> = i
        .account
        .iter()
        .take(PAGINA as usize)
        .map(|a| {
            let (stato, guarda) = crate::servizi::stato_account(a);
            let altri = vec![i.cartella_copie()];
            AccountServizio {
                id: crate::spotify::impronta(&a.id),
                servizio: serde_json::to_value(a.servizio).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                nome: a.nome.chars().take(200).collect(),
                stato: crate::servizi::senza_indirizzo(&lavori::senza_percorsi(&stato, &altri), &a.indirizzo),
                guarda,
                ore: (a.ultima_ok > 0).then(|| u64::try_from(crate::spotify::adesso().saturating_sub(a.ultima_ok) / 3600).unwrap_or(0)),
            }
        })
        .collect();
    account.truncate(quante(peso(&Risposta::Servizi { account: Vec::new() }), &account));
    Risposta::Servizi { account }
}

/// I backup salvati con il semaforo: niente percorsi, niente spazio misurato (sarebbe lento).
#[cfg(feature = "backup")]
fn processi_backup() -> Risposta {
    use super::protocollo::{ProcessoBackup, Semaforo};
    use crate::backup::{self, Semaforo as S};
    let mut processi: Vec<ProcessoBackup> = backup::carica()
        .iter()
        .take(PAGINA as usize)
        .map(|p| {
            // una destinazione di rete spenta bloccherebbe la risposta (e il gestore) per decine di
            // secondi: non si tocca, il semaforo dice «non si sa»
            if !destinazione_locale(&p.destinazione) {
                let ultimo = backup::ultimo_giro(&p.id).map_or_else(String::new, |u| format!("{} · {}", u.quando, u.fine.testo()));
                return ProcessoBackup {
                    id: p.id.clone(),
                    nome: p.nome.chars().take(200).collect(),
                    semaforo: Semaforo::NonSiSa,
                    giudizio: t("destinazione di rete: lo stato si vede dal PC"),
                    ore: None,
                    versioni: 0,
                    ultimo,
                };
            }
            let s = backup::stato(p, false);
            let semaforo = match s.semaforo {
                _ if !s.raggiungibile => Semaforo::NonSiSa,
                S::Verde => Semaforo::Verde,
                S::Arancione => Semaforo::Arancio,
                S::Rosso => Semaforo::Rosso,
            };
            let ultimo = s.ultimo.as_ref().map_or_else(String::new, |u| format!("{} · {}", u.quando, u.fine.testo()));
            ProcessoBackup {
                id: p.id.clone(),
                nome: p.nome.chars().take(200).collect(),
                semaforo,
                giudizio: s.giudizio,
                ore: s.ore.map(|h| h.max(0.0) as u64),
                versioni: u32::try_from(s.versioni).unwrap_or(u32::MAX),
                ultimo,
            }
        })
        .collect();
    processi.truncate(quante(peso(&Risposta::Backup { processi: Vec::new() }), &processi));
    Risposta::Backup { processi }
}

/// Una destinazione su un disco di questo PC: non un percorso di rete (`\\server\...`) ne'
/// un'unita' di rete collegata a una lettera. Si guarda solo il nome e il tipo dell'unita' (che
/// Windows sa senza andare in rete), mai la cartella.
#[cfg(feature = "backup")]
pub(super) fn destinazione_locale(p: &Path) -> bool {
    if !percorso_locale(p) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(x)) = p.components().next() else { return false };
        let (Prefix::Disk(l) | Prefix::VerbatimDisk(l)) = x.kind() else { return false };
        let tipo = crate::innesto!("remoto.tipo_unita", u32).unwrap_or_else(|| {
            use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
            let radice: Vec<u16> = format!("{}:\\\0", l as char).encode_utf16().collect();
            // SAFETY: `radice` e' UTF-16 terminata da zero.
            unsafe { GetDriveTypeW(radice.as_ptr()) }
        });
        // 4 = DRIVE_REMOTE
        tipo != 4
    }
    #[cfg(not(windows))]
    true
}

fn tipo_voce(t: Tipo) -> TipoVoce {
    match t {
        Tipo::Cartella => TipoVoce::Cartella,
        Tipo::File => TipoVoce::File,
        Tipo::Altri => TipoVoce::Altri,
        Tipo::Libero => TipoVoce::Libero,
        Tipo::Ignoto => TipoVoce::Ignoto,
    }
}

fn pagina_disco(a: &Albero, nodo: u32, da: u32) -> Option<PaginaDisco> {
    let n = a.nodo(nodo)?;
    let visibili: Vec<u32> = n.figli.iter().copied().filter(|&i| a.nodo(i).is_some_and(|x| !x.tolto)).collect();
    let mut voci: Vec<VoceDisco> = visibili
        .iter()
        .skip(da as usize)
        .take(PAGINA as usize)
        .filter_map(|&i| {
            let x = a.nodo(i)?;
            let percorso = if x.tipo.sintetico() { String::new() } else { a.percorso(i).to_string_lossy().into_owned() };
            Some(VoceDisco {
                nodo: i,
                nome: x.nome.clone(),
                tipo: tipo_voce(x.tipo),
                byte: x.byte,
                file: x.file,
                figli: u32::try_from(x.figli.len()).unwrap_or(u32::MAX),
                percorso,
            })
        })
        .collect();
    let mut pagina = PaginaDisco {
        nodo,
        nome: n.nome.clone(),
        padre: n.padre,
        byte: n.byte,
        file: n.file,
        totale_figli: u32::try_from(visibili.len()).unwrap_or(u32::MAX),
        voci: Vec::new(),
    };
    voci.truncate(quante(peso(&Risposta::DiscoNodo(pagina.clone())), &voci));
    pagina.voci = voci;
    Some(pagina)
}

fn pagina_doppi(g: &[crate::duplicati::Gruppo], da: u32) -> PaginaDuplicati {
    let mut gruppi: Vec<GruppoDoppi> = g
        .iter()
        .skip(da as usize)
        .take(GRUPPI_PER_PAGINA)
        .map(|gr| {
            // quello da tenere va sempre fra i file mandati
            let mut elementi: Vec<&PathBuf> = gr.elementi.iter().collect();
            elementi.sort_by_key(|p| **p != gr.tieni);
            GruppoDoppi {
                altri: u32::try_from(elementi.len().saturating_sub(FILE_PER_GRUPPO)).unwrap_or(u32::MAX),
                file: elementi
                    .into_iter()
                    .take(FILE_PER_GRUPPO)
                    .map(|p| FileDoppio {
                        percorso: p.to_string_lossy().into_owned(),
                        byte: gr.dimensioni.get(p).copied().unwrap_or(0),
                        tieni: *p == gr.tieni,
                    })
                    .collect(),
            }
        })
        .collect();
    let mut pagina = PaginaDuplicati { totale_gruppi: u32::try_from(g.len()).unwrap_or(u32::MAX), da, gruppi: Vec::new() };
    gruppi.truncate(quante(peso(&Risposta::Duplicati(pagina.clone())), &gruppi));
    // un gruppo solo ancora troppo grande (percorsi lunghi): meno file, il resto contato in «altri»
    if let [solo] = gruppi.as_mut_slice() {
        let base = peso(&Risposta::Duplicati(pagina.clone())) + 64;
        let n = quante(base, &solo.file);
        let tolti = solo.file.len() - n;
        solo.file.truncate(n);
        solo.altri = solo.altri.saturating_add(u32::try_from(tolti).unwrap_or(u32::MAX));
    }
    pagina.gruppi = gruppi;
    pagina
}

/// «Dal telefono» nel registro: serve per ritrovare l'ultima cosa fatta e annullarla.
fn descrizione_giro() -> String {
    t("Dal telefono")
}

/// Manda nel Cestino. Ogni percorso e' controllato: dentro una radice, non una radice stessa, non un
/// collegamento. Quello che non passa si salta e si dice perche'; il resto va avanti.
fn cestina(percorsi: &[String]) -> Risposta {
    if percorsi.is_empty() || percorsi.len() > CESTINA_MASSIMO {
        return Risposta::errore("troppi", "da 1 a 500 percorsi alla volta");
    }
    let radici: Vec<PathBuf> = radici().iter().filter_map(|r| fs::canonicalize(r).ok()).collect();
    let mut errori = Vec::new();
    let mut fatti = 0u32;
    // sul PC non c'e' nessuno a rispondere: quello che non sta nel Cestino non si tocca, o Windows
    // butterebbe via in silenzio i file piu' vecchi (anche quelli appena mandati)
    let mut posti: std::collections::HashMap<std::ffi::OsString, PostoCestino> = std::collections::HashMap::new();
    giro_cestino(&descrizione_giro(), || {
        for testo in percorsi {
            let p = Path::new(testo);
            // prima il controllo sul testo (dentro_le_radici), poi si tocca il disco
            let Some(reale) = dentro_le_radici(testo) else {
                errori.push(tf("fuori dalle cartelle condivise: {0}", &[testo]));
                continue;
            };
            let collegamento = fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
            if collegamento || radici.contains(&reale) {
                errori.push(tf("non si può togliere: {0}", &[testo]));
                continue;
            }
            if solo_disco_intero(&reale, &radici) {
                errori.push(tf("in un disco intero condiviso dal telefono non si cestina: {0}", &[testo]));
                continue;
            }
            let corto = senza_verbatim(&reale);
            if sicuro::troppo_lungo_per_il_cestino(&corto) {
                errori.push(format!("{testo}: {}", t("percorso troppo lungo per il Cestino: non lo tocco")));
                continue;
            }
            let disco = corto.components().next().map(|c| c.as_os_str().to_os_string()).unwrap_or_default();
            let posto = posti.entry(disco).or_insert_with(|| sicuro::posto_cestino(&corto));
            // senza limite (Linux, Mac) pesare le cartelle non serve
            let peso = match posto {
                PostoCestino::Libero(u64::MAX) => 0,
                _ => sicuro::peso(&reale).unwrap_or(u64::MAX),
            };
            if let Err(no) = posto.basta(peso) {
                errori.push(format!("{testo}: {no}"));
                continue;
            }
            match sicuro::cestino(&reale, true) {
                Ok(()) => {
                    fatti += 1;
                    if let PostoCestino::Libero(l) = posto {
                        *l = l.saturating_sub(peso);
                    }
                }
                Err(e) => errori.push(format!("{testo}: {e}")),
            }
        }
    });
    Risposta::Cestinati { fatti, errori: pochi_errori(errori) }
}

/// Contro le cancellazioni per sbaglio: dove si e' condiviso un disco intero il telefono legge e copia,
/// non cestina. Una cartella condivisa apposta dentro quel disco torna a permetterlo.
fn solo_disco_intero(reale: &Path, radici: &[PathBuf]) -> bool {
    radici.iter().filter(|r| reale.starts_with(r)).all(|r| r.parent().is_none())
}

/// Al telefono vanno i primi errori, corti, e quanti altri ce ne sono.
fn pochi_errori(errori: Vec<String>) -> Vec<String> {
    let altri = errori.len().saturating_sub(ERRORI_MASSIMI);
    let mut v: Vec<String> = errori
        .into_iter()
        .take(ERRORI_MASSIMI)
        .map(|e| if e.chars().count() > ERRORE_LUNGO { e.chars().take(ERRORE_LUNGO).chain(['…']).collect() } else { e })
        .collect();
    if altri > 0 {
        v.push(tf("e altri {0} errori", &[&altri]));
    }
    v
}

/// Annulla l'ultimo giro fatto dal telefono (il piu' recente non ancora annullato).
fn annulla_ultimo() -> Risposta {
    let descrizione = descrizione_giro();
    let trovato = elenco_registri().into_iter().find(|d| {
        d.get("descrizione").and_then(|v| v.as_str()) == Some(descrizione.as_str())
            && d.get("annullato").and_then(|v| v.as_bool()) != Some(true)
    });
    let Some(file) = trovato.and_then(|d| d.get("file").and_then(|v| v.as_str()).map(PathBuf::from)) else {
        return Risposta::errore("niente_da_annullare", "non c'è niente da annullare");
    };
    match annulla_registro(&file) {
        Ok((rimessi, problemi)) => {
            Risposta::Annullato { rimessi: u32::try_from(rimessi).unwrap_or(u32::MAX), problemi }
        }
        Err(e) => Risposta::errore("annulla_fallito", &e.to_string()),
    }
}

#[cfg(all(test, windows))]
mod prove_disco_intero {
    use super::*;

    #[test]
    fn in_un_disco_intero_non_si_cestina() {
        let disco = PathBuf::from(r"\\?\N:\");
        let film = PathBuf::from(r"\\?\N:\film");
        let file = film.join("a.mkv");
        assert!(solo_disco_intero(&file, std::slice::from_ref(&disco)));
        assert!(!solo_disco_intero(&file, &[disco, film.clone()]), "cartella condivisa apposta");
        assert!(!solo_disco_intero(&file, &[film]));
    }
}
