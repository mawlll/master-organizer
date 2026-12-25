// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I lavori lunghi che il telefono avvia sul PC (leggere un disco, cercare doppioni). Girano in un
//! filo a parte, il telefono ne chiede lo stato quando vuole e li puo' fermare. Pochi alla volta, e
//! si tengono in memoria solo gli ultimi risultati.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::base::{Errore, Esito, Ferma};
use crate::duplicati::{self, Criterio, Gruppo};
use crate::lingua::t;

use super::protocollo::{PostoTemporaneo, SaluteDisco, Trovato};
use crate::spazio::disco::{self, Albero};

/// Lavori in corso insieme.
pub const INSIEME: usize = 2;
/// Lavori che si ricordano (finiti compresi).
const RICORDATI: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Genere {
    Disco,
    Duplicati,
    Salute,
    Integrita,
    Vuote,
    Temporanei,
    Pulizia,
    Bloccati,
    Automazione,
    Installati,
    Aggiornamento,
    Rimozione,
    Browser,
    PuliziaBrowser,
    Giochi,
    Compressione,
    RimozioneGioco,
    Confronto,
    Sincronizzazione,
    Backup,
    Spotify,
    /// la copia di un account del gruppo Export oltre a Spotify
    Servizio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fase {
    InCorso,
    Finito,
    Fermato,
    Fallito,
}

/// Lo stato di un lavoro, come lo vede il telefono.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    pub id: u32,
    pub genere: Genere,
    pub cartella: String,
    pub fase: Fase,
    pub fatti: u64,
    pub totale: u64,
    pub unita: String,
    pub messaggio: String,
}

pub enum Risultato {
    Nessuno,
    Disco(Arc<Albero>),
    Duplicati(Arc<Vec<Gruppo>>),
    Salute(Arc<Vec<SaluteDisco>>),
    /// file rovinati o cartelle vuote
    Trovati(Arc<Vec<Trovato>>),
    Temporanei(Arc<Vec<PostoTemporaneo>>),
    /// la famiglia di pacchetti (winget, apt...) e i programmi trovati
    Installati(&'static str, Arc<Vec<crate::aggiorna::installati::Installato>>),
    #[cfg(feature = "bloccati")]
    Bloccati(Arc<Vec<crate::bloccati::Programma>>),
    /// i profili dei browser, gia' nella forma che va al telefono (senza percorsi)
    #[cfg(feature = "browser")]
    Browser(Arc<Vec<super::protocollo::ProfiloBrowser>>),
    #[cfg(feature = "giochi")]
    Giochi(Arc<Vec<super::giochi::Voce>>),
    /// il piano intero resta sul PC: al telefono vanno solo i numeri
    #[cfg(feature = "sincronizza")]
    Confronto(Arc<crate::sincronizza::Piano>),
    /// solo una riga per chi legge (finisce in `Info::messaggio`)
    Testo(String),
}

pub(super) struct Lavoro {
    info: Info,
    ferma: Ferma,
    risultato: Risultato,
    /// aggiornati dal filo del lavoro mentre gira
    fatti: Arc<AtomicU64>,
    totale: Arc<AtomicU64>,
    /// tolto dal telefono mentre girava: non si vede piu' e sparisce a fine filo
    via: bool,
    /// i lavori con la stessa chiave non girano insieme (la coppia di una sincronizzazione, un gioco)
    #[cfg_attr(not(any(feature = "sincronizza", feature = "giochi")), allow(dead_code))]
    chiave: String,
    /// un confronto gia' applicato: non si applica una seconda volta
    #[cfg_attr(not(feature = "sincronizza"), allow(dead_code))]
    usato: bool,
}

static LAVORI: Mutex<Vec<Lavoro>> = Mutex::new(Vec::new());
static PROSSIMO: AtomicU32 = AtomicU32::new(1);
/// I fili dei lavori ancora vivi: il tetto [`INSIEME`] conta questi, non l'elenco (un lavoro tolto
/// dall'elenco mentre gira resta un filo vivo).
static VIVI: AtomicUsize = AtomicUsize::new(0);

/// Tiene il conto di un filo vivo: lo scala quando il filo finisce (anche male) o non parte.
struct Vivo;

impl Drop for Vivo {
    fn drop(&mut self) {
        VIVI.fetch_sub(1, Ordering::SeqCst);
    }
}

fn con_lavori<T>(f: impl FnOnce(&mut Vec<Lavoro>) -> T) -> T {
    let mut v = LAVORI.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut v)
}

fn aggiorna(l: &mut Lavoro) -> Info {
    if l.info.fase == Fase::InCorso {
        l.info.fatti = l.fatti.load(Ordering::Relaxed);
        l.info.totale = l.totale.load(Ordering::Relaxed);
    }
    l.info.clone()
}

/// Lo stato di tutti i lavori, dal piu' recente.
pub fn elenco() -> Vec<Info> {
    con_lavori(|v| v.iter_mut().rev().filter(|l| !l.via).map(aggiorna).collect())
}

pub fn info(id: u32) -> Option<Info> {
    con_lavori(|v| v.iter_mut().find(|l| l.info.id == id && !l.via).map(aggiorna))
}

/// Chiede a un lavoro di fermarsi. `true` se c'era.
pub fn ferma(id: u32) -> bool {
    con_lavori(|v| v.iter().find(|l| l.info.id == id && !l.via).map(|l| l.ferma.ferma()).is_some())
}

/// Toglie un lavoro dalla memoria. Uno in corso si ferma e sparisce solo quando il suo filo
/// finisce: fino ad allora conta fra i lavori in corso.
pub fn togli(id: u32) -> bool {
    con_lavori(|v| {
        let Some(i) = v.iter().position(|l| l.info.id == id && !l.via) else { return false };
        if v[i].info.fase == Fase::InCorso {
            v[i].ferma.ferma();
            v[i].via = true;
        } else {
            v.remove(i);
        }
        true
    })
}

/// Il risultato del lavoro `id`, se e' del tipo che `prendi` sa leggere.
fn risultato<T>(id: u32, prendi: impl FnOnce(&Risultato) -> Option<T>) -> Option<T> {
    con_lavori(|v| v.iter().find(|l| l.info.id == id && !l.via).and_then(|l| prendi(&l.risultato)))
}

pub fn albero(id: u32) -> Option<Arc<Albero>> {
    risultato(id, |r| if let Risultato::Disco(a) = r { Some(Arc::clone(a)) } else { None })
}

pub fn gruppi(id: u32) -> Option<Arc<Vec<Gruppo>>> {
    risultato(id, |r| if let Risultato::Duplicati(g) = r { Some(Arc::clone(g)) } else { None })
}

pub fn salute(id: u32) -> Option<Arc<Vec<SaluteDisco>>> {
    risultato(id, |r| if let Risultato::Salute(d) = r { Some(Arc::clone(d)) } else { None })
}

pub fn trovati(id: u32) -> Option<Arc<Vec<Trovato>>> {
    risultato(id, |r| if let Risultato::Trovati(d) = r { Some(Arc::clone(d)) } else { None })
}

pub fn temporanei(id: u32) -> Option<Arc<Vec<PostoTemporaneo>>> {
    risultato(id, |r| if let Risultato::Temporanei(d) = r { Some(Arc::clone(d)) } else { None })
}

/// I programmi trovati da un lavoro Installati, con la famiglia di pacchetti.
pub fn installati(id: u32) -> Option<(&'static str, Arc<Vec<crate::aggiorna::installati::Installato>>)> {
    risultato(id, |r| if let Risultato::Installati(f, d) = r { Some((*f, Arc::clone(d))) } else { None })
}

#[cfg(feature = "bloccati")]
pub fn bloccati(id: u32) -> Option<Arc<Vec<crate::bloccati::Programma>>> {
    risultato(id, |r| if let Risultato::Bloccati(d) = r { Some(Arc::clone(d)) } else { None })
}

#[cfg(feature = "browser")]
pub fn browser(id: u32) -> Option<Arc<Vec<super::protocollo::ProfiloBrowser>>> {
    risultato(id, |r| if let Risultato::Browser(d) = r { Some(Arc::clone(d)) } else { None })
}

#[cfg(feature = "giochi")]
pub fn giochi(id: u32) -> Option<Arc<Vec<super::giochi::Voce>>> {
    risultato(id, |r| if let Risultato::Giochi(d) = r { Some(Arc::clone(d)) } else { None })
}

/// Il piano di un lavoro Confronto finito bene (uno fermato a meta' non si applica).
#[cfg(feature = "sincronizza")]
pub fn confronto(id: u32) -> Option<Arc<crate::sincronizza::Piano>> {
    con_lavori(|v| {
        v.iter().find(|l| l.info.id == id && !l.via && l.info.fase == Fase::Finito).and_then(|l| match &l.risultato {
            Risultato::Confronto(p) => Some(Arc::clone(p)),
            _ => None,
        })
    })
}

/// Nessun altro lavoro con questa chiave sta girando, nemmeno tolto dall'elenco.
#[cfg(feature = "giochi")]
pub(super) fn chiave_libera(v: &[Lavoro], chiave: &str) -> bool {
    !v.iter().any(|l| l.chiave == chiave && l.info.fase == Fase::InCorso)
}

/// Ferma i lavori del telefono sulle cartelle dei giochi.
#[cfg(feature = "giochi")]
pub fn ferma_giochi() {
    con_lavori(|v| v.iter().filter(|l| matches!(l.info.genere, Genere::Compressione | Genere::RimozioneGioco)).for_each(|l| l.ferma.ferma()));
}

/// L'ultimo pezzo di un percorso (il nome della cartella): quello che il telefono puo' vedere.
pub fn corto(p: &std::path::Path) -> String {
    p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

/// Un testo per il telefono senza i percorsi completi delle cartelle date: ognuno (anche nella
/// forma risolta dal sistema) diventa il suo ultimo pezzo.
pub fn senza_percorsi(testo: &str, percorsi: &[PathBuf]) -> String {
    let mut forme: Vec<(String, String)> = Vec::new();
    for p in percorsi {
        let c = corto(p);
        forme.push((p.to_string_lossy().into_owned(), c.clone()));
        if let Ok(vero) = std::fs::canonicalize(p) {
            forme.push((vero.to_string_lossy().into_owned(), c));
        }
    }
    forme.retain(|(f, _)| f.len() > 1);
    // prima le forme piu' lunghe: una cartella dentro l'altra non resta a meta'
    forme.sort_by_key(|(f, _)| std::cmp::Reverse(f.len()));
    let mut s = testo.to_string();
    for (f, c) in forme {
        s = s.replace(&f, &c);
    }
    s
}

/// Un errore per il telefono: stesso tipo, testo senza i percorsi completi.
#[cfg(any(feature = "sincronizza", feature = "backup", feature = "spotify"))]
fn senza_percorsi_errore(e: Errore, percorsi: &[PathBuf]) -> Errore {
    if matches!(e, Errore::Annullato) { e } else { Errore::valore(senza_percorsi(&e.to_string(), percorsi)) }
}

/// Un testo che va al telefono (errori e riassunti dei lavori): senza i percorsi completi delle
/// radici condivise e di quelli dati (le cartelle del lavoro).
pub fn per_il_telefono(testo: &str, altri: &[PathBuf]) -> String {
    let mut percorsi = super::comandi::radici();
    percorsi.extend_from_slice(altri);
    senza_percorsi(testo, &percorsi)
}

/// Quello che serve a un lavoro oltre al corpo.
#[derive(Default)]
pub(super) struct Extra {
    /// vedi [`Lavoro::chiave`]
    pub(super) chiave: String,
    /// i percorsi da togliere dai testi per il telefono
    pub(super) nascondi: Vec<PathBuf>,
}

/// Mette un lavoro nel registro e fa partire il filo. `corpo` riceve il fermo e i due contatori.
pub(super) fn avvia(genere: Genere, cartella: PathBuf, corpo: impl FnOnce(&Ferma, &AtomicU64, &AtomicU64) -> Esito<Risultato> + Send + 'static) -> Esito<u32> {
    avvia_con(genere, cartella, Extra::default(), |_| Ok(()), corpo)
}

/// Come [`avvia`]; `prima` guarda (e puo' segnare) l'elenco sotto lo stesso blocco che registra il
/// lavoro: un suo errore e il lavoro non parte.
pub(super) fn avvia_con(
    genere: Genere,
    cartella: PathBuf,
    extra: Extra,
    prima: impl FnOnce(&mut Vec<Lavoro>) -> Esito<()>,
    corpo: impl FnOnce(&Ferma, &AtomicU64, &AtomicU64) -> Esito<Risultato> + Send + 'static,
) -> Esito<u32> {
    let id = PROSSIMO.fetch_add(1, Ordering::SeqCst);
    let ferma = Ferma::nuovo();
    let fatti = Arc::new(AtomicU64::new(0));
    let totale = Arc::new(AtomicU64::new(0));
    let Extra { chiave, mut nascondi } = extra;
    nascondi.push(cartella.clone());
    let vivo = con_lavori(|v| {
        // i fili vivi, non le voci dell'elenco: un lavoro tolto mentre gira conta finche' non finisce
        if VIVI.load(Ordering::SeqCst) >= INSIEME {
            return Err(Errore::valore(t("Ci sono già lavori in corso: aspetta che finiscano o fermane uno.")));
        }
        prima(v)?;
        VIVI.fetch_add(1, Ordering::SeqCst);
        let vivo = Vivo;
        // si ricordano gli ultimi: si butta il piu' vecchio fra i finiti
        while v.len() >= RICORDATI {
            match v.iter().position(|l| l.info.fase != Fase::InCorso) {
                Some(i) => {
                    v.remove(i);
                }
                None => break,
            }
        }
        v.push(Lavoro {
            info: Info {
                id,
                genere,
                cartella: cartella.to_string_lossy().into_owned(),
                fase: Fase::InCorso,
                fatti: 0,
                totale: 0,
                unita: String::new(),
                messaggio: String::new(),
            },
            ferma: ferma.clone(),
            risultato: Risultato::Nessuno,
            fatti: Arc::clone(&fatti),
            totale: Arc::clone(&totale),
            via: false,
            chiave,
            usato: false,
        });
        Ok(vivo)
    })?;
    // `vivo` va nel filo: si scala quando il filo finisce, o subito se il filo non parte
    let avviato = thread::Builder::new().name("remoto-lavoro".into()).spawn(move || {
        let _vivo = vivo;
        let esito = corpo(&ferma, &fatti, &totale);
        // i testi per il telefono si puliscono fuori dal blocco (leggere le radici tocca il disco)
        let messaggio = match &esito {
            Ok(Risultato::Testo(testo)) => Some(per_il_telefono(testo, &nascondi)),
            Ok(_) | Err(Errore::Annullato) => None,
            Err(e) => Some(per_il_telefono(&e.to_string(), &nascondi)),
        };
        con_lavori(|v| {
            let Some(i) = v.iter().position(|l| l.info.id == id) else { return };
            if v[i].via {
                v.remove(i);
                return;
            }
            let l = &mut v[i];
            l.info.fatti = fatti.load(Ordering::Relaxed);
            l.info.totale = totale.load(Ordering::Relaxed);
            if let Some(m) = messaggio {
                l.info.messaggio = m;
            }
            match esito {
                Ok(r) => {
                    l.info.fase = if ferma.richiesto() { Fase::Fermato } else { Fase::Finito };
                    l.risultato = r;
                }
                Err(Errore::Annullato) => l.info.fase = Fase::Fermato,
                Err(_) => l.info.fase = Fase::Fallito,
            }
        });
    });
    if let Err(e) = avviato {
        con_lavori(|v| v.retain(|l| l.info.id != id));
        return Err(Errore::esecuzione(e.to_string()));
    }
    Ok(id)
}

/// Legge una cartella (deve essere gia' dentro una radice: lo controlla chi chiama).
pub fn avvia_disco(cartella: PathBuf) -> Esito<u32> {
    let c = cartella.clone();
    avvia(Genere::Disco, cartella, move |ferma, fatti, _| {
        let cb = |n: usize, _: usize| fatti.store(n as u64, Ordering::Relaxed);
        Ok(Risultato::Disco(Arc::new(disco::scansiona(&c, Some(ferma), Some(&cb)))))
    })
}

/// Cerca i file identici in una cartella (stessa cosa della sezione Duplicati: contenuto, mai il nome).
pub fn avvia_duplicati(cartella: PathBuf) -> Esito<u32> {
    let c = cartella.clone();
    avvia(Genere::Duplicati, cartella, move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize, _: &str| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let g = duplicati::per_contenuto(&c, true, &[] as &[&str], Criterio::PiuVecchio, Some(ferma), Some(&cb));
        Ok(Risultato::Duplicati(Arc::new(g)))
    })
}

/// La salute dei dischi, senza permessi di amministratore (dal telefono nessuno puo' dire di si').
#[cfg(feature = "smart")]
pub fn avvia_salute() -> Esito<u32> {
    use super::protocollo::GiudizioDisco;
    use crate::smart::{self, Giudizio};
    if smart::manca_smartctl() {
        return Err(Errore::valore(crate::lingua::tf("Sul PC manca {0}: installalo dalla sezione Salute.", &[&smart::SMARTMONTOOLS.nome])));
    }
    avvia(Genere::Salute, PathBuf::new(), |_, _, _| {
        // il telefono non ha il permesso di amministratore: quello che manca (dischi USB, temperature)
        // si prende dall'ultima lettura completa fatta sul PC, con la sua data
        let dischi = smart::con_ultima_lettura(smart::leggi(false)?)
            .into_iter()
            .map(|(d, lettura_del)| {
                let (g, motivi) = d.giudizio();
                let giudizio = match g {
                    Giudizio::Buono => GiudizioDisco::Buono,
                    Giudizio::NonSiSa => GiudizioDisco::NonSiSa,
                    Giudizio::Attenzione => GiudizioDisco::Attenzione,
                    Giudizio::Pericolo => GiudizioDisco::Pericolo,
                };
                SaluteDisco {
                    nome: d.nome,
                    tipo: d.tipo,
                    byte: d.byte,
                    giudizio,
                    motivi,
                    gradi: d.gradi,
                    usura: d.usura,
                    ore: d.ore,
                    errori: d.errori,
                    lettura_del,
                }
            })
            .collect();
        Ok(Risultato::Salute(Arc::new(dischi)))
    })
}

fn trovato(p: &std::path::Path, motivo: String) -> Trovato {
    Trovato { percorso: p.to_string_lossy().into_owned(), motivo }
}

/// Cerca i file rovinati (controllo veloce, sottocartelle comprese): stessa cosa della sezione Integrita'.
#[cfg(feature = "integrita")]
pub fn avvia_integrita(cartella: PathBuf) -> Esito<u32> {
    let c = cartella.clone();
    avvia(Genere::Integrita, cartella, move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let rotti = crate::integrita::controlla_tutti(&c, true, &[] as &[&str], false, Some(ferma), Some(&cb));
        Ok(Risultato::Trovati(Arc::new(rotti.into_iter().map(|(p, m)| trovato(&p, m)).collect())))
    })
}

/// Cerca le cartelle vuote (poi il telefono le puo' mandare nel Cestino).
pub fn avvia_vuote(cartella: PathBuf) -> Esito<u32> {
    let c = cartella.clone();
    avvia(Genere::Vuote, cartella, move |_, _, _| {
        let vuote = crate::pulizia::piano_cartelle_vuote(&c);
        Ok(Risultato::Trovati(Arc::new(vuote.iter().map(|p| trovato(p, String::new())).collect())))
    })
}

/// Misura i file temporanei (l'elenco chiuso di posti della sezione Temporanei).
#[cfg(feature = "temporanei")]
pub fn avvia_temporanei() -> Esito<u32> {
    avvia(Genere::Temporanei, PathBuf::new(), |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let posti = crate::temporanei::misura(ferma, Some(&cb))?
            .into_iter()
            .map(|p| PostoTemporaneo {
                nome: p.nome,
                effetto: p.effetto,
                consigliato: p.consigliato,
                byte: p.byte,
                file: p.file as u64,
            })
            .collect();
        Ok(Risultato::Temporanei(Arc::new(posti)))
    })
}

/// Svuota i posti scelti: di `nomi` conta solo il nome, i posti si rileggono dall'elenco chiuso.
#[cfg(feature = "temporanei")]
pub fn avvia_pulizia(nomi: Vec<String>) -> Esito<u32> {
    avvia(Genere::Pulizia, PathBuf::new(), move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let r = crate::temporanei::pulisci(&nomi, ferma, Some(&cb));
        let testo = crate::lingua::tf(
            "Liberati {0} ({1} file); {2} file in uso restano.",
            &[&crate::analisi::misura(r.byte as f64), &r.file, &r.saltati],
        );
        Ok(Risultato::Testo(testo))
    })
}

/// Chi tiene aperto un file o una cartella.
#[cfg(feature = "bloccati")]
pub fn avvia_bloccati(percorso: PathBuf) -> Esito<u32> {
    let c = percorso.clone();
    avvia(Genere::Bloccati, percorso, move |ferma, _, _| {
        Ok(Risultato::Bloccati(Arc::new(crate::bloccati::chi_usa(&c, ferma)?)))
    })
}

/// Un'automazione che elimina per sempre: dal telefono non si lancia e non si accende.
#[cfg(feature = "pianifica")]
pub fn elimina_per_sempre(j: &crate::pianifica::Job) -> bool {
    matches!(j.azione, Some(crate::pianifica::Azione::Elimina))
}

/// I percorsi completi di un'automazione (pezzi del comando e cartella dove spostare): al telefono
/// ne va solo l'ultimo nome.
#[cfg(feature = "pianifica")]
pub fn percorsi_job(j: &crate::pianifica::Job) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = j.comando.iter().map(PathBuf::from).filter(|p| p.is_absolute()).collect();
    if let Some(crate::pianifica::Azione::Sposta { cartella }) = &j.azione {
        v.push(PathBuf::from(cartella));
    }
    v
}

/// Esegue subito un'automazione salvata. Il giro rilegge il job dal disco: il comando si
/// ricontrolla li', e li' (sulla stessa lettura che poi gira) si rifiuta quella che elimina per sempre.
#[cfg(feature = "pianifica")]
pub fn avvia_automazione(id: String) -> Esito<u32> {
    let job = crate::pianifica::carica().into_iter().find(|j| j.id == id);
    let nome = job.as_ref().map(|j| j.nome.clone()).unwrap_or_default();
    let nascondi = job.as_ref().map(percorsi_job).unwrap_or_default();
    avvia_con(Genere::Automazione, PathBuf::from(nome), Extra { nascondi, ..Extra::default() }, |_| Ok(()), move |_, _, _| {
        let d = crate::pianifica::giro_se(&id, &crate::pianifica::esegui_cli, &|j| {
            if elimina_per_sempre(j) {
                return Err(Errore::valore(t("questa automazione elimina per sempre: si lancia solo dal PC")));
            }
            Ok(())
        })?;
        Ok(Risultato::Testo(crate::pianifica::riassunto(Some(&d))))
    })
}

fn famiglia() -> Option<&'static str> {
    if let Some(finta) = crate::innesto!("remoto.famiglia", String) {
        return Some(if finta == "winget" { "winget" } else { "apt" });
    }
    if crate::ambiente::windows() { Some("winget") } else { crate::pacchetti_linux::famiglia(None) }
}

/// Legge i programmi installati e quelli da aggiornare (stesso elenco della sezione Programmi installati).
pub fn avvia_installati() -> Esito<u32> {
    let Some(fam) = famiglia() else {
        return Err(Errore::valore(t("Sistema non supportato: servono winget, apt, dnf, zypper, pacman o Homebrew.")));
    };
    avvia(Genere::Installati, PathBuf::new(), move |_, _, _| {
        let mut voci = crate::aggiorna::installati::installati(fam)?;
        // Windows: dal telefono si vedono solo i programmi che si toccano senza finestre sul PC.
        // Se il registro non si legge non si nasconde niente per sbaglio: meglio l'elenco intero.
        if fam == "winget"
            && let Ok(registro) = crate::aggiorna::installati::leggi_registro()
        {
            voci.retain(|v| crate::aggiorna::installati::silenzioso(&v.nome, &registro));
        }
        Ok(Risultato::Installati(fam, Arc::new(voci)))
    })
}

/// Il comando che aggiorna un programma; `None` dove non si fa programma per programma.
fn comando_aggiorna(fam: &str, id: &str) -> Option<Vec<String>> {
    use crate::aggiorna::coda;
    match fam {
        "winget" => Some(coda::comando_winget_uno(id)),
        "brew" => Some(coda::comando_brew_uno(id)),
        _ => None,
    }
}

/// Aggiorna i programmi `ids` del lavoro `da`. Gli id si controllano contro l'elenco trovato dal PC:
/// il telefono non puo' nominare un programma che l'elenco non ha o che non e' aggiornabile.
pub fn avvia_aggiornamento(da: u32, ids: Vec<String>) -> Esito<u32> {
    use crate::aggiorna::coda::{self, Elemento, Passo};
    let (fam, voci) = installati(da).ok_or_else(|| Errore::valore(t("elenco dei programmi non trovato: rileggilo")))?;
    let scelti: Vec<&crate::aggiorna::installati::Installato> =
        ids.iter().filter_map(|i| voci.iter().find(|v| &v.id == i && v.aggiornabile)).collect();
    if scelti.is_empty() || scelti.len() != ids.len() {
        return Err(Errore::valore(t("alcuni programmi non si possono aggiornare da qui")));
    }
    let elementi: Vec<Elemento> = scelti
        .iter()
        .map(|v| comando_aggiorna(fam, &v.id).map(|comando| Elemento { ids: vec![v.id.clone()], comando }))
        .collect::<Option<_>>()
        .ok_or_else(|| Errore::valore(t("su questo sistema si aggiorna solo dal PC")))?;
    avvia(Genere::Aggiornamento, PathBuf::new(), move |ferma, fatti, totale| {
        let stati = coda::Stati::default();
        let av = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        coda::esegui(&elementi, &stati, &|| ferma.richiesto(), &av, &|| {});
        let (buoni, tutti) = coda::conta(&stati);
        let falliti = stati.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|p| matches!(p, Passo::Fallito(_))).count();
        Ok(Risultato::Testo(crate::lingua::tf("Aggiornati {0} programmi su {1}; {2} non riusciti.", &[&buoni, &tutti, &falliti])))
    })
}

/// Disinstalla i programmi `ids` del lavoro `da`: solo quelli rimovibili e non critici dell'elenco.
/// Su Windows senza finestre (`--silent`); un programma che vuole fare domande puo' fallire.
pub fn avvia_rimozione(da: u32, ids: Vec<String>) -> Esito<u32> {
    let (fam, voci) = installati(da).ok_or_else(|| Errore::valore(t("elenco dei programmi non trovato: rileggilo")))?;
    let scelti: Vec<String> = ids
        .iter()
        .filter(|i| voci.iter().any(|v| &v.id == *i && v.rimovibile) && !crate::aggiorna::installati::critico_dal_telefono(fam, i))
        .cloned()
        .collect();
    if scelti.is_empty() || scelti.len() != ids.len() {
        return Err(Errore::valore(t("alcuni programmi non si possono disinstallare da qui")));
    }
    // winget col percorso completo, mai cercato nella cartella corrente
    let winget = if fam == "winget" { Some(winget()?) } else { None };
    // un comando per programma, cosi' se uno fallisce gli altri vanno avanti; con winget anche
    // l'id da ricontrollare dopo
    let comandi: Vec<(Vec<String>, Option<String>)> = scelti
        .iter()
        .map(|i| match &winget {
            Some(w) => Ok((
                [w.as_str(), "uninstall", "--id", i, "--exact", "--silent", "--accept-source-agreements", "--disable-interactivity"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                Some(i.clone()),
            )),
            None => crate::aggiorna::installati::comando_rimuovi(fam, std::slice::from_ref(i), None).map(|c| (c, None)),
        })
        .collect::<Esito<_>>()?;
    avvia(Genere::Rimozione, PathBuf::new(), move |ferma, fatti, totale| {
        let (mut bene, mut male, mut dubbi) = (0u32, 0u32, 0u32);
        totale.store(comandi.len() as u64, Ordering::Relaxed);
        for (n, (c, verifica)) in comandi.iter().enumerate() {
            if ferma.richiesto() {
                break;
            }
            let esito = crate::processo::esegui_a_righe(c, &|| ferma.richiesto(), &mut |_| {});
            // alcuni disinstallatori (non MSI) rispondono «completata» a winget senza togliere niente:
            // su winget si controlla che il programma non sia piu' nell'elenco, solo allora e' tolto
            let esito = match (esito, verifica, &winget) {
                (Ok(u), Some(id), Some(w)) if u.riuscito() => ancora_installato(w, id),
                (Ok(u), _, _) if u.riuscito() => Verifica::Tolto,
                _ => Verifica::Ancora,
            };
            match esito {
                Verifica::Tolto => bene += 1,
                Verifica::Ancora => male += 1,
                Verifica::NonSo => dubbi += 1,
            }
            fatti.store(n as u64 + 1, Ordering::Relaxed);
        }
        Ok(Risultato::Testo(if dubbi == 0 {
            crate::lingua::tf("Disinstallati {0} programmi; {1} non riusciti.", &[&bene, &male])
        } else {
            crate::lingua::tf("Disinstallati {0} programmi; {1} non riusciti; {2} da controllare sul PC.", &[&bene, &male, &dubbi])
        }))
    })
}

/// Il percorso completo di winget (le voci relative del PATH non contano).
fn winget() -> Esito<String> {
    crate::processo::trova("winget")
        .filter(|p| p.is_absolute())
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| Errore::valore(t("winget non c'è su questo PC")))
}

/// Dopo una disinstallazione: il programma c'e' ancora?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verifica {
    Tolto,
    Ancora,
    /// `winget list` non ha risposto in modo chiaro (errore, tempo scaduto): non si sa
    NonSo,
}

/// `winget list` quando non trova il pacchetto (APPINSTALLER_CLI_ERROR_NO_APPLICATIONS_FOUND).
pub const WINGET_NESSUN_PACCHETTO: i32 = -1_978_335_212; // 0x8A150014

/// Quanto si aspetta `winget list` (la prima volta aggiorna le sorgenti: puo' metterci un po').
const ATTESA_VERIFICA: std::time::Duration = std::time::Duration::from_secs(60);

/// winget: il pacchetto `id` risulta ancora installato? Esce con 0 se lo trova, con il codice
/// «nessun pacchetto» se non c'e'; qualunque altra cosa (o il tempo scaduto) = non si sa.
fn ancora_installato(winget: &str, id: &str) -> Verifica {
    let c: Vec<String> = [winget, "list", "--id", id, "--exact", "--accept-source-agreements", "--disable-interactivity"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let opzioni = crate::processo::Opzioni { attesa: Some(ATTESA_VERIFICA), ..Default::default() };
    match crate::processo::esegui_con(&c, &opzioni) {
        Ok(u) if u.riuscito() => Verifica::Ancora,
        Ok(u) if u.codice == Some(WINGET_NESSUN_PACCHETTO) => Verifica::Tolto,
        _ => Verifica::NonSo,
    }
}

/// Legge i profili dei browser (solo nomi e pesi, come la sezione Browser): un lavoro.
#[cfg(feature = "browser")]
pub fn avvia_browser() -> Esito<u32> {
    use super::protocollo::ProfiloBrowser;
    avvia(Genere::Browser, PathBuf::new(), |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let profili = crate::browser::rileva(ferma, Some(&cb))?
            .into_iter()
            .map(|p| ProfiloBrowser {
                id: p.id,
                browser: p.browser.chars().take(100).collect(),
                profilo: p.nome.chars().take(200).collect(),
                cache: p.cache,
                aperto: p.in_esecuzione,
            })
            .collect();
        Ok(Risultato::Browser(Arc::new(profili)))
    })
}

/// Svuota la cache dei profili `scelti`, che devono stare tutti nell'elenco del lavoro `da`: il
/// telefono non puo' nominare un profilo che il PC non gli ha mostrato. Cookie, password e
/// cronologia restano (la pulizia conosce solo le cartelle di cache).
#[cfg(feature = "browser")]
pub fn avvia_pulizia_browser(da: u32, scelti: Vec<String>) -> Esito<u32> {
    let profili = browser(da).ok_or_else(|| Errore::valore(t("elenco dei profili non trovato: rileggilo")))?;
    if scelti.is_empty() || !scelti.iter().all(|s| profili.iter().any(|p| &p.id == s)) {
        return Err(Errore::valore(t("alcuni profili non sono nell'elenco: rileggilo")));
    }
    avvia(Genere::PuliziaBrowser, PathBuf::new(), move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let r = crate::browser::pulisci_cache(&scelti, ferma, Some(&cb));
        let testo = crate::lingua::tf(
            "Liberati {0} ({1} file); {2} file in uso restano.",
            &[&crate::analisi::misura(r.byte as f64), &r.file, &r.saltati],
        );
        Ok(Risultato::Testo(testo))
    })
}

/// Confronta le cartelle di una coppia salvata sul PC (chi chiama l'ha gia' presa dall'elenco).
#[cfg(feature = "sincronizza")]
pub fn avvia_confronto(coppia: crate::sincronizza::Coppia) -> Esito<u32> {
    avvia(Genere::Confronto, PathBuf::from(&coppia.nome), move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let percorsi = [coppia.origine.clone(), coppia.destinazione.clone()];
        let piano = crate::sincronizza::confronta(&coppia, Some(ferma), Some(&cb)).map_err(|e| senza_percorsi_errore(e, &percorsi))?;
        Ok(Risultato::Confronto(Arc::new(piano)))
    })
}

/// Applica il piano del confronto `id`, cosi' com'e': i conflitti si saltano tutti (dal telefono
/// non si sceglie), i file cambiati dopo il confronto non si toccano. La coppia deve essere ancora
/// quella salvata sul PC.
#[cfg(feature = "sincronizza")]
pub fn avvia_sincronizzazione(id: u32) -> Esito<u32> {
    use crate::sincronizza::{self, Scelte};
    let piano = confronto(id).ok_or_else(|| Errore::valore(t("confronto non trovato: rifallo")))?;
    if sincronizza::trova(&piano.coppia.id).as_ref() != Some(&piano.coppia) {
        return Err(Errore::valore(t("la coppia è cambiata sul PC: rifai il confronto")));
    }
    // togliere tanti file (o svuotare la destinazione) si decide solo davanti al PC
    if piano.molte_rimozioni() || piano.origine_vuota() {
        return Err(Errore::valore(t(
            "lo Specchio toglierebbe molti file dalla destinazione: dal telefono non si fa, sincronizza dal PC",
        )));
    }
    let chiave = format!("sincronizza:{}", piano.coppia.id);
    let extra = Extra { chiave: chiave.clone(), nascondi: vec![piano.coppia.origine.clone(), piano.coppia.destinazione.clone()] };
    // sotto lo stesso blocco che registra il lavoro: il confronto vale una volta sola e la stessa
    // coppia non si sincronizza due volte insieme
    let prima = move |v: &mut Vec<Lavoro>| {
        if v.iter().any(|l| l.info.fase == Fase::InCorso && l.chiave == chiave) {
            return Err(Errore::valore(t("questa coppia si sta già sincronizzando: aspetta che finisca")));
        }
        let Some(c) = v.iter_mut().find(|l| l.info.id == id && !l.via) else {
            return Err(Errore::valore(t("confronto non trovato: rifallo")));
        };
        if c.usato {
            return Err(Errore::valore(t("questo confronto è già stato applicato: rifallo")));
        }
        c.usato = true;
        Ok(())
    };
    avvia_con(Genere::Sincronizzazione, PathBuf::from(&piano.coppia.nome), extra, prima, move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let percorsi = [piano.coppia.origine.clone(), piano.coppia.destinazione.clone()];
        let r = sincronizza::applica(&piano, &Scelte::new(), Some(ferma), Some(&cb)).map_err(|e| senza_percorsi_errore(e, &percorsi))?;
        Ok(Risultato::Testo(crate::lingua::tf(
            "Copiati {0}, aggiornati {1}, nel Cestino {2}; conflitti saltati {3}; non riusciti {4}.",
            &[&r.copiati, &r.aggiornati, &r.al_cestino, &r.conflitti_saltati, &r.non_riusciti.len()],
        )))
    })
}

/// Fa una versione nuova di un backup salvato (chi chiama l'ha gia' preso dall'elenco). Un altro
/// giro dello stesso backup in corso (anche dal PC) = il blocco del modulo lo rifiuta.
#[cfg(feature = "backup")]
pub fn avvia_backup(p: crate::backup::Processo) -> Esito<u32> {
    use crate::backup::{self, Opzioni};
    avvia(Genere::Backup, PathBuf::from(&p.nome), move |ferma, fatti, totale| {
        let cb = |f: usize, tot: usize| {
            fatti.store(f as u64, Ordering::Relaxed);
            totale.store(tot as u64, Ordering::Relaxed);
        };
        let mut percorsi = p.origini.clone();
        percorsi.push(p.destinazione.clone());
        let r = backup::esegui(&p, Opzioni::default(), Some(ferma), Some(&cb)).map_err(|e| senza_percorsi_errore(e, &percorsi))?;
        Ok(Risultato::Testo(senza_percorsi(&backup::in_breve(&r), &percorsi)))
    })
}

/// Fa la copia di un profilo Spotify collegato (chi chiama l'ha gia' preso dall'elenco). Una copia
/// dello stesso profilo in corso (anche dal PC o pianificata) = il blocco del modulo la rifiuta.
/// Al telefono niente percorsi: solo quante playlist.
#[cfg(feature = "spotify")]
pub fn avvia_spotify(p: crate::spotify::Profilo) -> Esito<u32> {
    let cartella = crate::spotify::carica().map(|a| a.cartella_copie()).unwrap_or_default();
    avvia(Genere::Spotify, PathBuf::from(&p.nome), move |ferma, fatti, _| {
        let e = crate::spotify::copia::esegui(&p.id, ferma, &|_| {
            fatti.fetch_add(1, Ordering::Relaxed);
        })
        .map_err(|e| senza_percorsi_errore(e, std::slice::from_ref(&cartella)))?;
        // niente percorsi al telefono: tutto quello che e' stato copiato, in numeri
        let testa = crate::lingua::tf("Copia di «{0}» fatta: {1} playlist.", &[&p.nome, &e.playlist]);
        let mut testo = format!("{} {}.", testa.trim_end_matches(['.', '。']), e.dopo_playlist());
        if !e.saltate.is_empty() {
            testo.push(' ');
            testo.push_str(&crate::lingua::tf("non lette: {0}", &[&e.saltate.join(", ")]));
        }
        Ok(Risultato::Testo(testo))
    })
}

/// Fa la copia di un account Export (server media, Trakt, Tidal, YouTube, Deezer...) gia' preso
/// dall'elenco. Al telefono niente percorsi, ne' indirizzi di server: solo il riassunto.
#[cfg(feature = "servizi")]
pub fn avvia_servizio(a: crate::servizi::Account) -> Esito<u32> {
    let cartella = crate::servizi::carica().map(|i| i.cartella_copie()).unwrap_or_default();
    avvia(Genere::Servizio, PathBuf::from(&a.nome), move |ferma, fatti, _| {
        let testo = crate::servizi::copia_account(&a.id, ferma, &|_| {
            fatti.fetch_add(1, Ordering::Relaxed);
        })
        .map_err(|e| {
            let e = senza_percorsi_errore(e, std::slice::from_ref(&cartella));
            if matches!(e, Errore::Annullato) { e } else { Errore::valore(crate::servizi::senza_indirizzo(&e.to_string(), &a.indirizzo)) }
        })?;
        Ok(Risultato::Testo(crate::servizi::senza_indirizzo(&senza_percorsi(&testo, std::slice::from_ref(&cartella)), &a.indirizzo)))
    })
}

/// Solo per i collaudi: un lavoro Installati gia' finito, con l'elenco dato.
#[cfg(test)]
pub fn metti_installati(fam: &'static str, voci: Vec<crate::aggiorna::installati::Installato>) -> u32 {
    let id = PROSSIMO.fetch_add(1, Ordering::SeqCst);
    con_lavori(|v| {
        v.push(Lavoro {
            info: Info {
                id,
                genere: Genere::Installati,
                cartella: String::new(),
                fase: Fase::Finito,
                fatti: 0,
                totale: 0,
                unita: String::new(),
                messaggio: String::new(),
            },
            ferma: Ferma::nuovo(),
            risultato: Risultato::Installati(fam, Arc::new(voci)),
            fatti: Arc::default(),
            totale: Arc::default(),
            via: false,
            chiave: String::new(),
            usato: false,
        });
    });
    id
}

/// Solo per i collaudi: un lavoro che non sente il fermo e finisce solo quando `libero` diventa vero.
#[cfg(test)]
pub fn avvia_finto(libero: Arc<std::sync::atomic::AtomicBool>) -> Esito<u32> {
    metti_in_corso_con_chiave("", libero)
}

/// Solo per i collaudi: come [`avvia_finto`], con la chiave data (una sincronizzazione in corso).
#[cfg(test)]
pub fn metti_in_corso_con_chiave(chiave: &str, libero: Arc<std::sync::atomic::AtomicBool>) -> Esito<u32> {
    let extra = Extra { chiave: chiave.to_string(), ..Extra::default() };
    avvia_con(Genere::Disco, PathBuf::new(), extra, |_| Ok(()), move |_, _, _| {
        while !libero.load(Ordering::SeqCst) {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(Risultato::Nessuno)
    })
}

/// I fili dei lavori ancora vivi (il programma non riparte da solo finche' ce n'e' uno).
pub fn vivi() -> usize {
    VIVI.load(Ordering::SeqCst)
}

/// Solo per i collaudi: toglie tutto e aspetta (poco) che i fili fermati finiscano.
#[cfg(test)]
pub fn azzera() {
    con_lavori(|v| {
        for l in v.iter() {
            l.ferma.ferma();
        }
        v.clear();
    });
    let fine = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while vivi() > 0 && std::time::Instant::now() < fine {
        thread::sleep(std::time::Duration::from_millis(10));
    }
}
