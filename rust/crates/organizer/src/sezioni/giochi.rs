// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Giochi installati: quelli di tutti i negozi in un elenco solo, con lo spazio, l'ultima volta e
//! l'anti-cheat se si riconosce; se si giocano online lo si chiede a Steam. Avviare, verificare e disinstallare lo fa il negozio; da qui si puo'
//! comprimere la cartella di un gioco, e toglierne la compressione. I giochi senza un negozio si aggiungono a
//! mano, uno per volta o tutti quelli di una cartella.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::base::Errore;
use organizer_core::giochi::a_mano::{self, AMano};
use organizer_core::giochi::analizzati::{self, Guardato};
use organizer_core::giochi::compressi;
use organizer_core::giochi::comprimi::{self, Analisi, Esame, Fatto};
use organizer_core::giochi::online::{self, Gioca};
use organizer_core::giochi::scskiller;
use organizer_core::giochi::tempo::{self, Contatore};
use organizer_core::giochi::{self, Gioco, Negozio, Stato, Trovati, anticheat};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, processo, t, tf};

use super::avviso_giochi;
use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Avanza, Finestra, Scheda, scegli_cartella};
use crate::tabella::{Come, Tabella, Tag, apri_file};

const TITOLO: &str = segna("Giochi installati");
const VISTE: [&str; 7] = [
    segna("Tutti i giochi"),
    segna("Con un anti-cheat riconosciuto"),
    segna("Non giocati da un anno"),
    segna("Da sistemare"),
    segna("Si giocano online"),
    segna("Già compressi"),
    segna("Conviene comprimerli"),
];
const ORDINI: [&str; 3] = [segna("nome"), segna("spazio"), segna("ultima volta")];
const APRO: &str = segna("Apro il programma del negozio");
const VERDE: &str = segna("In verde i giochi compressi.");
/// Altrove i giochi non si comprimono: niente colonna, ne' le viste che ne parlano.
const COLONNA: usize = cfg!(windows) as usize;
const COMPRESSO: usize = 3;
const ULTIMA: usize = 3 + COLONNA;
const TEMPO: usize = 4 + COLONNA;
/// Le viste che cambiano quando si comprime o si analizza.
const COMPRESSI: usize = 5;
const CONVIENE: usize = 6;
const ANNO: i64 = 365 * 86_400;
/// Quanti percorsi si scrivono in un messaggio.
const RIGHE: usize = 8;

pub struct Giochi {
    campi: Campi,
    /// il numero del gioco in `letti.giochi`
    pub tab: Tabella<usize>,
    pub letti: Option<Trovati>,
    /// quanto renderebbe comprimere: per cartella, da quando si e' chiesto
    analisi: HashMap<PathBuf, Analisi>,
    /// il programma del gioco che si sta aggiungendo: nome e cartella sono nei campi
    nuovo: Option<PathBuf>,
    /// il gioco di cui si stanno scrivendo le ore
    ore: Option<Gioco>,
    /// i giochi da tenere compressi ([`compressi::di`]); `None` = non ancora letti
    tenuti: Option<Vec<(String, PathBuf)>>,
    /// l'elenco dei tenuti non si legge: quando riprovare, e perche'
    riprova_tenuti: Option<Instant>,
    non_tengo: Option<String>,
    /// messo adesso: il secondo sguardo arriva prima
    presto: bool,
    /// il file dei tenuti com'era all'ultimo sguardo
    scritti: Option<std::time::SystemTime>,
    riguarda: Option<Instant>,
    /// il gioco aperto che fa rimandare la compressione
    aspetto: Option<String>,
    /// quando guardare se uno e' cambiato
    prossimo: Option<Instant>,
    guarda: Option<Receiver<compressi::Pronti>>,
    /// si contano le ore; `None` = non ancora letto
    conta: Option<bool>,
    /// nei collaudi: si conta anche senza che l'utente lo abbia chiesto, come fuori
    pub di_base: bool,
    contatore: Option<Contatore>,
    /// la scelta non si legge: quando riprovare, e perche'
    riprova: Option<Instant>,
    non_conto: Option<String>,
    /// le ore mostrate sono quelle di [`Contatore::scritture`] di allora
    viste: u64,
}

impl Default for Giochi {
    fn default() -> Self {
        let mut colonne = vec![
            segna("gioco"), segna("negozio"), segna("spazio"), segna("ultima volta"), segna("tempo di gioco"), segna("anti-cheat"), segna("online"),
            segna("stato"), segna("cartella"),
        ];
        let mut larghezze = vec![180.0, 75.0, 68.0, 80.0, 93.0, 115.0, 85.0, 90.0, 85.0];
        if cfg!(windows) {
            colonne.insert(COMPRESSO, segna("dopo compressione"));
            larghezze.insert(COMPRESSO, 115.0);
        }
        let mut tab = Tabella::new(&colonne, &larghezze);
        tab.senza_spunte = true;
        let campi = Campi::nuovi().con_testo("cerca", "").con_scelta("vista", if cfg!(windows) { &VISTE } else { &VISTE[..COMPRESSI] }).con_scelta("ordine", &ORDINI);
        let campi = campi.con_testo("nome", "").con_testo("cartella", "").con_spunta("sua", false).con_testo("ore", "").con_testo("minuti", "");
        let campi = campi.non_ricordare(&["cerca", "nome", "cartella", "sua", "ore", "minuti"]);
        let campi = campi.fuori_firma(&["cerca", "vista", "ordine", "nome", "cartella", "sua", "ore", "minuti"]);
        Giochi { campi, tab, letti: None, analisi: HashMap::new(), nuovo: None, ore: None, tenuti: None, riprova_tenuti: None, non_tengo: None, presto: false, scritti: None, riguarda: None, aspetto: None, prossimo: None, guarda: None, conta: None, di_base: false, contatore: None, riprova: None, non_conto: None, viste: 0 }
    }
}

fn giorno(s: Option<i64>) -> String {
    s.and_then(|s| chrono::DateTime::from_timestamp(s, 0)).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string()).unwrap_or_default()
}

fn tempo_di(g: &Gioco) -> String {
    g.giocati().filter(|m| *m > 0).map(|m| tf("{0} h {1} min", &[&(m / 60), &(m % 60)])).unwrap_or_default()
}

/// Quanto occupa da compresso: quello vero, o quello che si pensa se lo si e' analizzato.
fn dopo_compressione(g: &Gioco, a: Option<&Analisi>) -> String {
    let Some(byte) = g.byte.or_else(|| a.map(|a| a.peso).filter(|b| *b > 0)) else { return String::new() };
    let misura = |tolti: u64| misura(byte.saturating_sub(tolti) as f64);
    match (g.liberati.filter(|b| *b > 0), a) {
        (Some(gia), _) => misura(gia),
        (None, Some(a)) if a.no.is_some() => t("non si può"),
        (None, Some(a)) if a.conviene => tf("circa {0}", &[&misura(a.risparmio)]),
        (None, Some(_)) => t("non conviene"),
        (None, None) => String::new(),
    }
}

/// Perche' in quella colonna c'e' scritto cosi'.
fn nota_compressione(g: &Gioco, a: Option<&Analisi>) -> Option<String> {
    let misura = |b: u64| misura(b as f64);
    let gia = g.liberati.filter(|b| *b > 0).map(|b| tf("Già compresso: occupa {0} in meno.", &[&misura(b)]));
    let resto = a.and_then(|a| match (&a.no, a.conviene) {
        (Some(perche), _) => Some(perche.clone()),
        (None, true) if gia.is_some() => Some(tf("Comprimendo anche il resto si libererebbero circa altri {0}.", &[&misura(a.risparmio)])),
        (None, true) => Some(tf("Comprimendolo si libererebbero circa {0}.", &[&misura(a.risparmio)])),
        (None, false) if gia.is_some() => None,
        (None, false) => Some(tf("Comprimerlo libererebbe solo {0} circa: i suoi file sono già compressi per conto loro.", &[&misura(a.risparmio)])),
    });
    let parti: Vec<String> = gia.into_iter().chain(resto).collect();
    (!parti.is_empty()).then(|| parti.join(" "))
}

pub(super) fn stato(s: Stato) -> String {
    match s {
        Stato::Pronto => t("pronto"),
        Stato::NonSiSa => t("installato"),
        Stato::DaAggiornare => t("da aggiornare"),
        Stato::InScarico => t("non finito di scaricare"),
        Stato::Manca => t("la cartella non c'è"),
        Stato::SenzaProgramma => t("il programma non c'è più"),
    }
}

/// Con chi si gioca, per la tabella.
fn con_chi(x: Option<Gioca>) -> String {
    match x {
        Some(Gioca::Soli) => t("no"),
        Some(Gioca::Vicini) => t("solo in casa"),
        Some(Gioca::Online) => t("sì"),
        Some(Gioca::Insieme) => t("insieme"),
        Some(Gioca::Contro) => t("contro altri"),
        None => t("non si sa"),
    }
}

/// Cosa vuol dire per chi ci gioca. Altrove (Steam Deck, Mac) gli stessi anti-cheat lavorano senza un driver.
fn nota_anticheat(g: &Gioco) -> Option<String> {
    if !g.anticheat.is_empty() {
        let quali = g.anticheat.join(", ");
        let regola = t("Con questo gioco non usare macro, mod o file cambiati: rischi il ban.");
        return Some(if ambiente::windows() && (g.driver || g.anticheat.iter().any(|a| anticheat::con_driver(a))) {
            format!("{} {regola}", tf("{0}: controlla i programmi aperti con un driver di sistema, che a volte resta anche dopo aver tolto il gioco.", &[&quali]))
        } else {
            format!("{} {regola}", tf("{0}: controlla se qualcuno bara.", &[&quali]))
        });
    }
    (g.online.is_some_and(Gioca::online)).then(|| t("Si gioca online: un anti-cheat può esserci anche se qui non lo riconosco. Non usare macro, mod o file cambiati."))
}

/// Sotto l'elenco: quello del gioco scelto, o come si legge la tabella. `true` = e' un avviso.
fn nota(scelto: Option<&Gioco>, a: Option<&Analisi>) -> (String, bool) {
    let anticheat = scelto.and_then(nota_anticheat);
    let avviso = anticheat.is_some();
    let solo_dal_nome = |g: &&Gioco| g.online.is_some() && g.negozio != Negozio::Steam;
    let parti: Vec<String> = [
        anticheat,
        scelto.filter(solo_dal_nome).map(|_| t("Se si gioca online lo dice Steam del gioco che si chiama così: può essere un'altra edizione.")),
        scelto.and_then(|g| nota_compressione(g, a)),
        scelto.filter(|g| g.tempo_mio()).map(|_| t("Le ore le hai scritte tu o le ho contate io, non il negozio.")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !parti.is_empty() {
        return (parti.join(" "), avviso);
    }
    let mut testo = t("In arancione i giochi con un anti-cheat. «Non riconosciuto» non vuol dire che non ci sia: molti non lasciano tracce nella cartella.");
    if ambiente::windows() {
        testo.push(' ');
        testo.push_str(&t(VERDE));
    }
    if let Some(q) = online::quando() {
        testo.push(' ');
        testo.push_str(&tf("Controllati online il {0}.", &[&chrono::DateTime::<chrono::Local>::from(q).format("%d/%m/%Y")]));
    }
    (testo, false)
}

/// Le prime voci, una per riga.
fn elenco(voci: impl ExactSizeIterator<Item = String>) -> String {
    let quante = voci.len();
    let mut righe: Vec<String> = voci.take(RIGHE).collect();
    if quante > RIGHE {
        righe.push(tf("e altri {0}", &[&(quante - RIGHE)]));
    }
    righe.join("\n")
}

/// L'avanzamento in MB di un lavoro contato in byte.
fn in_mb(av: &Avanza) -> impl Fn(u64, u64) + '_ {
    let mb = |b: u64| usize::try_from(b >> 20).unwrap_or(usize::MAX);
    move |fatti, totale| av.con_unita(mb(fatti), mb(totale), "MB")
}

impl Giochi {
    pub fn leggi(&mut self, f: &mut Finestra) {
        f.in_fondo::<Giochi, (Trovati, HashMap<PathBuf, Analisi>)>(
            &t(TITOLO),
            true,
            |ferma, av| {
                let mut v = giochi::trova();
                let quanti = v.giochi.len();
                for (n, g) in v.giochi.iter_mut().enumerate() {
                    if ferma.richiesto() {
                        return Err(Errore::Annullato);
                    }
                    av.av(n, quanti);
                    giochi::completa(g, ferma);
                }
                // quelli gia' guardati e rimasti uguali, anche prima di chiudere il programma
                let note = v.giochi.iter().filter_map(|g| Some((g.cartella.clone(), analizzati::di(g, ferma)?))).collect();
                Ok((v, note))
            },
            |s, (v, note), f| {
                let byte: u64 = v.giochi.iter().filter_map(|g| g.byte).sum();
                let protetti = v.giochi.iter().filter(|g| !g.anticheat.is_empty()).count();
                f.stato(tf("{0} giochi installati, {1}. Con un anti-cheat riconosciuto: {2}.", &[&v.giochi.len(), &misura(byte as f64), &protetti]));
                // letto adesso vale piu' dell'analisi di prima: restano quelle dei giochi rimasti uguali
                s.analisi = note;
                s.letti = Some(v);
                s.elenca(f);
                if let Some(c) = &s.contatore {
                    c.rileggi();
                }
            },
        );
    }

    /// Chiede a Steam e a GitHub, dopo il si': i nomi dei giochi escono dal computer.
    pub fn controlla_online(&mut self, f: &mut Finestra) {
        let Some(letti) = &self.letti else { return };
        let giochi = letti.giochi.clone();
        let domanda = t("Chiedo a Steam quali dei tuoi giochi si giocano online, contro chi e quale anti-cheat dichiara la loro scheda, e prendo da GitHub l'elenco di oggi degli anti-cheat (AreWeAntiCheatYet). Steam e GitHub ricevono il tuo indirizzo IP e la versione del programma; Steam anche i numeri dei suoi giochi e i nomi degli altri, quelli aggiunti a mano come li hai scritti, ma non il tuo account. Continuare?");
        f.chiedi::<Giochi>(&t(TITOLO), domanda, move |_, f| {
            f.in_fondo::<Giochi, online::Fatto>(
                &t("Controlla online"),
                true,
                move |ferma, av| online::controlla(&giochi, ferma, &|n, quanti| av.av(n, quanti)),
                |s, x, f| {
                    if !x.problemi.is_empty() {
                        f.attenzione(&t(TITOLO), format!("{}\n{}", t("Non tutto ha risposto: il resto vale lo stesso."), x.problemi.join("\n")));
                    }
                    s.leggi(f);
                },
            );
        });
    }

    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let Some(letti) = &self.letti else { return };
        let cerca = self.campi.testo("cerca").trim().to_lowercase();
        let (vista, ordine) = (self.campi.indice("vista"), self.campi.indice("ordine"));
        let un_anno_fa = chrono::Local::now().timestamp() - ANNO;
        let mut quali: Vec<usize> = (0..letti.giochi.len())
            .filter(|i| {
                let g = &letti.giochi[*i];
                let vale = match vista {
                    1 => !g.anticheat.is_empty(),
                    // senza una data non si sa: non si dice che e' fermo da un anno
                    2 => g.ultima.is_some_and(|u| u < un_anno_fa),
                    3 => !matches!(g.stato, Stato::Pronto | Stato::NonSiSa),
                    // di quelli che Steam non conosce lo dice l'anti-cheat: serve solo in rete
                    4 => g.online.map_or(!g.anticheat.is_empty(), Gioca::online),
                    COMPRESSI => g.liberati.is_some_and(|b| b > 0),
                    CONVIENE => self.analisi.get(&g.cartella).is_some_and(|a| a.conviene),
                    _ => true,
                };
                vale && (g.nome.to_lowercase().contains(&cerca) || g.negozio.nome().to_lowercase().contains(&cerca))
            })
            .collect();
        match ordine {
            1 => quali.sort_by_key(|i| std::cmp::Reverse(letti.giochi[*i].byte)),
            2 => quali.sort_by_key(|i| std::cmp::Reverse(letti.giochi[*i].ultima)),
            _ => {}
        }
        for i in quali {
            let g = &letti.giochi[i];
            let anticheat = if g.anticheat.is_empty() { t("non riconosciuto") } else { g.anticheat.join(", ") };
            let mut valori = vec![
                g.nome.clone(),
                g.negozio.nome(),
                g.byte.map(|b| misura(b as f64)).unwrap_or_default(),
                giorno(g.ultima),
                tempo_di(g),
                anticheat,
                con_chi(g.online),
                stato(g.stato),
                g.cartella.display().to_string(),
            ];
            if cfg!(windows) {
                valori.insert(COMPRESSO, dopo_compressione(g, self.analisi.get(&g.cartella)));
            }
            let tag = match g.stato {
                Stato::Manca | Stato::SenzaProgramma => Tag::Problema,
                _ if !g.anticheat.is_empty() => Tag::Attenzione,
                Stato::Pronto | Stato::NonSiSa => Tag::Nessuno,
                _ => Tag::Spento,
            };
            self.tab.aggiungi(i, valori, Come::default().bloccato(true).tag(tag));
        }
        self.colora();
    }

    /// Il nome in verde per i giochi compressi.
    fn colora(&mut self) {
        let Some(letti) = &self.letti else { return };
        self.tab.nomi_verdi(|i| letti.giochi.get(*i).filter(|g| g.liberati.is_some_and(|b| b > 0)).map(|_| VERDE));
    }

    /// Il gioco della riga scelta.
    fn scelto(&self) -> Option<&Gioco> {
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i))?;
        self.letti.as_ref()?.giochi.get(riga.ogg)
    }

    /// In fondo: il programma del negozio, se e' chiuso, ci mette anche un minuto ad aprirsi.
    fn apri(uri: String, f: &mut Finestra) {
        f.in_fondo::<Giochi, ()>(&t(APRO), true, move |ferma, _| giochi::apri(&uri, ferma), |_, (), f| {
            f.stato(if ambiente::windows() {
                t("Fatto: ora tocca al programma del negozio.")
            } else {
                // fuori da Windows non si sa se qualcuno ha aperto l'indirizzo
                t("Ho chiesto al sistema di aprire il programma del negozio: se non succede niente, aprilo a mano.")
            });
        });
    }

    /// Parte col comando del suo negozio.
    fn lancia(c: giochi::Comando, f: &mut Finestra) {
        f.in_fondo::<Giochi, ()>(&t(APRO), false, move |_, _| giochi::lancia(&c), |_, (), f| f.stato(t("Ho chiesto al sistema di avviare il gioco.")));
    }

    /// Un gioco senza negozio parte da qui.
    fn avvia_a_mano(&mut self, programma: PathBuf, f: &mut Finestra) {
        let quale = programma.clone();
        f.in_fondo::<Giochi, ()>(
            &t("Avvia"),
            false,
            move |_, _| a_mano::avvia(&programma),
            move |s, (), f| {
                f.stato(t("Ho chiesto al sistema di avviare il gioco."));
                let Some(letti) = &mut s.letti else { return };
                let Some(i) = letti.giochi.iter().position(|g| g.programma.as_ref() == Some(&quale)) else { return };
                letti.giochi[i].ultima = Some(chrono::Utc::now().timestamp());
                if let Some(riga) = s.tab.righe.iter_mut().find(|r| r.ogg == i) {
                    riga.valori[ULTIMA] = giorno(letti.giochi[i].ultima);
                }
            },
        );
    }

    /// Si sceglie il programma del gioco; nome e cartella si propongono e si possono cambiare.
    pub fn aggiungi(&mut self, f: &mut Finestra) {
        let estensioni: &[&str] = if ambiente::windows() { &["exe", "bat", "cmd"] } else { &[] };
        let Some(programma) = apri_file(&t("Programma del gioco"), estensioni) else { return };
        let gia = self.letti.as_ref().and_then(|v| v.giochi.iter().find(|g| g.programma.as_ref() == Some(&programma)));
        if let Some(g) = gia {
            f.avviso(&t(TITOLO), tf("«{0}» è già nell'elenco.", &[&g.nome]));
            return;
        }
        let x = a_mano::proposta(&programma);
        self.campi.metti_testo("nome", &x.nome);
        self.campi.metti_testo("cartella", &x.cartella.display().to_string());
        self.campi.metti_spunta("sua", x.sua);
        self.nuovo = Some(x.programma);
    }

    fn conferma_nuovo(&mut self, f: &mut Finestra) {
        let Some(programma) = self.nuovo.clone() else { return };
        let nome = self.campi.testo("nome");
        if nome.is_empty() {
            f.attenzione(&t(TITOLO), t("Scrivi il nome del gioco."));
            return;
        }
        let Some(cartella) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let cartella = organizer_core::sicuro::assoluto(&cartella);
        if !giochi::dentro(&programma, &cartella) {
            f.attenzione(&t(TITOLO), t("Il programma del gioco non è in quella cartella."));
            return;
        }
        let gioco = AMano { nome, programma, cartella, sua: self.campi.spunta("sua"), ultima: None };
        self.metti(vec![gioco], f);
    }

    fn metti(&mut self, giochi: Vec<AMano>, f: &mut Finestra) {
        // in fondo: quelli gia' scritti possono stare su un disco di rete che non risponde
        f.in_fondo::<Giochi, usize>(
            &t(TITOLO),
            false,
            move |_, _| a_mano::aggiungi(giochi),
            |s, _, f| {
                s.nuovo = None;
                s.leggi(f);
            },
        );
    }

    /// Una cartella con tanti giochi, uno per cartella: si dice cosa si e' trovato e si aggiungono dopo il si'.
    pub fn cerca_in(&mut self, f: &mut Finestra) {
        let Some(cartella) = scegli_cartella("") else { return };
        f.in_fondo::<Giochi, Vec<AMano>>(
            &t("Cerco i giochi nella cartella"),
            true,
            move |ferma, _| a_mano::cerca_in(&cartella, &giochi::trova().giochi, ferma),
            |_, v, f| {
                if v.is_empty() {
                    f.avviso(&t(TITOLO), t("Qui non ho trovato giochi che l'elenco non abbia già. Se ce n'è uno, scegli tu il suo programma con «Aggiungi un gioco...»."));
                    return;
                }
                let quali = elenco(v.iter().map(|g| format!("{}: {}", g.nome, g.programma.strip_prefix(&g.cartella).unwrap_or(&g.programma).display())));
                let domanda = format!(
                    "{}\n{quali}\n\n{}",
                    tf("Giochi trovati: {0}. Accanto a ognuno c'è il programma che lo avvia.", &[&v.len()]),
                    t("Li aggiungo all'elenco? I loro file non si toccano, e quelli che non sono giochi si tolgono dopo.")
                );
                f.chiedi::<Giochi>(&t(TITOLO), domanda, move |s, f| s.metti(v, f));
            },
        );
    }

    /// Le ore di un gioco che il suo negozio non conta: si scrivono qui.
    pub fn scrivi_ore(&mut self) {
        let Some(g) = self.scelto().filter(|g| g.senza_tempo()).cloned() else { return };
        let m = g.giocati().unwrap_or(0);
        self.campi.metti_testo("ore", &(m / 60).to_string());
        self.campi.metti_testo("minuti", &(m % 60).to_string());
        self.ore = Some(g);
    }

    fn salva_ore(&mut self, f: &mut Finestra) {
        let Some(g) = &self.ore else { return };
        // vuoto vale zero; centomila ore sono undici anni senza mai smettere
        let numero = |x: String, tetto: u64| if x.is_empty() { Some(0) } else { x.parse::<u64>().ok().filter(|n| *n <= tetto) };
        let (Some(ore), Some(minuti)) = (numero(self.campi.testo("ore"), 100_000), numero(self.campi.testo("minuti"), 59)) else {
            f.attenzione(&t(TITOLO), t("Scrivi ore e minuti con numeri interi: i minuti vanno da 0 a 59."));
            return;
        };
        if let Err(e) = tempo::scrivi(g, ore * 60 + minuti) {
            f.attenzione(&t(TITOLO), e.to_string());
            return;
        }
        self.ore = None;
        self.rileggi_ore();
    }

    /// Rimette nella tabella le ore scritte o contate, senza rifare l'elenco.
    fn rileggi_ore(&mut self) {
        let Some(letti) = &mut self.letti else { return };
        if tempo::riporta(&mut letti.giochi).is_err() {
            return;
        }
        for riga in &mut self.tab.righe {
            if let Some(g) = letti.giochi.get(riga.ogg) {
                riga.valori[ULTIMA] = giorno(g.ultima);
                riga.valori[TEMPO] = tempo_di(g);
            }
        }
    }

    /// Contare vuol dire guardare ogni minuto quali programmi sono aperti: lo si dice, e si comincia dopo il si'.
    pub fn conta_ore(&mut self, si: bool, f: &mut Finestra) {
        if !si {
            self.metti_conta(false, f);
            return;
        }
        let domanda = format!(
            "{}\n\n{}",
            t("Da adesso conto le ore dei giochi di cui il negozio non le dice, e quelle che hai scritto tu continuano da lì. Ogni minuto guardo quali programmi sono aperti, come fa Gestione attività: del gioco leggo solo dove si trova, non lo tocco, e niente esce dal computer."),
            t("Conto solo mentre Master Organizer è aperto, anche ridotto a icona accanto all'orologio. Per non perdere ore, nelle Impostazioni fallo partire all'accensione del computer. Continuare?")
        );
        f.chiedi::<Giochi>(&t(TITOLO), domanda, |s, f| s.metti_conta(true, f));
    }

    fn metti_conta(&mut self, si: bool, f: &mut Finestra) {
        if let Err(e) = tempo::conta(si) {
            f.attenzione(&t(TITOLO), e.to_string());
            return;
        }
        self.conta = Some(si);
        self.contatore = None;
        self.segui_ore();
        f.stato(if si { t("Da adesso conto le ore di gioco.") } else { t("Non conto più le ore di gioco: quelle già contate restano.") });
    }

    /// Fa partire il conto, se l'utente non lo ha spento.
    fn segui_ore(&mut self) {
        if self.conta.is_none() && self.riprova.is_none_or(|x| Instant::now() >= x) {
            // i collaudi senza una cartella loro non leggono le scelte vere
            let vere = !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some();
            match if vere { tempo::scelta() } else { Ok(Some(false)) } {
                // chi non ha detto niente si conta; nei collaudi solo quando si prova questo
                Ok(si) => (self.conta, self.non_conto) = (Some(si.unwrap_or(!cfg!(test) || self.di_base)), None),
                Err(e) => (self.riprova, self.non_conto) = (Some(Instant::now() + Duration::from_secs(30)), Some(e.to_string())),
            }
        }
        if self.conta == Some(true) && self.contatore.is_none() {
            self.viste = 0;
            match Contatore::parti() {
                Ok(c) => self.contatore = Some(c),
                Err(e) => (self.conta, self.non_conto) = (Some(false), Some(e.to_string())),
            }
        }
    }

    /// Via dall'elenco: i file del gioco restano dove sono.
    pub fn togli_dall_elenco(&mut self, f: &mut Finestra) {
        let Some((nome, programma)) = self.scelto().and_then(|g| Some((g.nome.clone(), g.programma.clone()?))) else { return };
        let domanda = tf("Togliere «{0}» dall'elenco? Il gioco resta sul computer, i suoi file non si toccano.", &[&nome]);
        f.chiedi::<Giochi>(&t(TITOLO), domanda, move |s, f| match a_mano::togli(&programma) {
            Ok(_) => s.leggi(f),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        });
    }

    pub fn disinstalla(&self, f: &mut Finestra) {
        let Some((nome, negozio, uri)) = self.scelto().and_then(|g| Some((g.nome.clone(), g.negozio.nome(), g.togli.clone()?))) else { return };
        if let Some(d) = self.scelto().and_then(|g| g.disinstallatore.clone()) {
            let domanda = format!(
                "{}\n\n{}",
                tf("Si avvia il disinstallatore di «{0}»: può cominciare subito a cancellare il gioco, senza chiedere altro.", &[&nome]),
                t("I salvataggi che non sono sul cloud si possono perdere: se ci tieni, copiali prima. Continuare?")
            );
            f.chiedi::<Giochi>(&t(TITOLO), domanda, move |_, f| {
                f.in_fondo::<Giochi, ()>(&t(APRO), true, move |ferma, _| giochi::disinstalla(&d, ferma), |_, (), f| {
                    f.stato(t("Fatto: ora tocca al programma del negozio."));
                });
            });
            return;
        }
        let dove = if uri.starts_with(giochi::PROGRAMMI_DI_WINDOWS) { t("Impostazioni di Windows") } else { negozio };
        let domanda = format!(
            "{}\n\n{}",
            tf("Per disinstallare «{0}» si apre {1}: la conferma la dai lì.", &[&nome, &dove]),
            t("I salvataggi che non sono sul cloud si possono perdere: se ci tieni, copiali prima. Continuare?")
        );
        f.chiedi::<Giochi>(&t(TITOLO), domanda, move |_, f| Self::apri(uri, f));
    }

    /// Il gioco scelto, se nella sua cartella c'e' solo lui.
    fn con_cartella_sua(&self, f: &mut Finestra) -> Option<Gioco> {
        let g = self.scelto().cloned()?;
        if g.mista {
            let testo = tf("«{0}» è stato aggiunto a mano: nella sua cartella può esserci altro, quindi non la tocco.\n{1}", &[&g.nome, &g.cartella.display()]);
            f.avviso(&t(TITOLO), testo);
            return None;
        }
        Some(g)
    }

    /// Guarda tutti i giochi in una volta: quali sono gia' compressi e quanto renderebbero gli altri. Non cambia niente.
    pub fn analizza(&mut self, f: &mut Finestra) {
        let Some(letti) = &self.letti else { return };
        let quali: Vec<Gioco> = letti.giochi.iter().filter(|g| !g.mista && g.stato != Stato::Manca).cloned().collect();
        f.in_fondo::<Giochi, (Vec<(PathBuf, Analisi)>, usize)>(
            &t("Analizzo la compressione dei giochi"),
            true,
            move |ferma, av| Ok(analizzati::analizza(&quali, ferma, &|n, quanti| av.av(n, quanti))),
            |s, (v, di_prima), f| {
                let gia: Vec<u64> = v.iter().map(|(_, a)| a.liberati).filter(|b| *b > 0).collect();
                let altri: Vec<u64> = v.iter().filter(|(_, a)| a.conviene).map(|(_, a)| a.risparmio).collect();
                let somma = |v: &[u64]| misura(v.iter().sum::<u64>() as f64);
                let detto = tf(
                    "Analizzati {0}. Già compressi: {1}, {2} liberati. Conviene comprimerne {3}: circa {4} da liberare.",
                    &[&v.len(), &gia.len(), &somma(&gia), &altri.len(), &somma(&altri)],
                );
                f.stato([Some(detto), analizzati::non_riguardati(di_prima)].into_iter().flatten().collect::<Vec<_>>().join(" "));
                for (cartella, a) in v {
                    s.metti_analisi(cartella, a);
                }
                s.riscrivi_compressi(f);
            },
        );
    }

    fn metti_analisi(&mut self, cartella: PathBuf, a: Analisi) {
        if a.no.is_none() {
            for g in self.letti.iter_mut().flat_map(|v| &mut v.giochi).filter(|g| g.cartella == cartella && !g.mista) {
                g.liberati = Some(a.liberati);
            }
        }
        self.analisi.insert(cartella, a);
    }

    /// Compressa, o tolta la compressione: la colonna dice subito quanto occupa adesso.
    fn cambiato(&mut self, cartella: &Path, x: &Fatto, tolta: bool, f: &mut Finestra) {
        let quanto = x.prima.abs_diff(x.dopo);
        for g in self.letti.iter_mut().flat_map(|v| &mut v.giochi).filter(|g| g.cartella == cartella && !g.mista) {
            let era = g.liberati.unwrap_or(0);
            g.liberati = Some(if tolta { era.saturating_sub(quanto) } else { era + quanto });
        }
        // a meta', o con dei file rimasti com'erano, non si sa quanto resta
        if x.fermato || x.pieno || !x.non_riusciti.is_empty() || !x.non_visti.is_empty() {
            self.analisi.remove(cartella);
        } else if let Some(a) = self.analisi.get_mut(cartella) {
            (a.conviene, a.risparmio) = if tolta { (a.conviene || quanto > 0, a.risparmio + quanto) } else { (false, 0) };
            a.liberati = if tolta { a.liberati.saturating_sub(quanto) } else { a.liberati + quanto };
        }
        // cosi' lo si sa anche la prossima volta, senza rileggerlo
        match self.analisi.get(cartella) {
            Some(a) => analizzati::aggiorna(cartella, a),
            None => analizzati::dimentica(cartella),
        }
        self.riscrivi_compressi(f);
    }

    fn riscrivi_compressi(&mut self, f: &mut Finestra) {
        // qui cambia anche chi sta nell'elenco
        if matches!(self.campi.indice("vista"), COMPRESSI | CONVIENE) {
            let era = self.scelto().map(|g| (g.cartella.clone(), g.nome.clone()));
            self.elenca(f);
            let giochi = self.letti.as_ref().map_or(&[][..], |v| &v.giochi);
            let stesso = |i: usize| giochi.get(i).zip(era.as_ref()).is_some_and(|(g, (c, n))| g.cartella == *c && g.nome == *n);
            if let Some(i) = self.tab.righe.iter().position(|r| stesso(r.ogg)) {
                self.tab.seleziona(i);
            }
            return;
        }
        if !cfg!(windows) {
            return;
        }
        let Some(letti) = &self.letti else { return };
        for riga in &mut self.tab.righe {
            if let Some(g) = letti.giochi.get(riga.ogg) {
                riga.valori[COMPRESSO] = dopo_compressione(g, self.analisi.get(&g.cartella));
            }
        }
        self.colora();
    }

    /// Guarda la cartella, dice quanto si risparmia e, dopo il si', comprime.
    pub fn comprimi(&mut self, f: &mut Finestra) {
        let Some(g) = self.con_cartella_sua(f) else { return };
        avviso_giochi::poi(self, f, move |_, f| {
            let cartella = g.cartella.clone();
            f.in_fondo::<Giochi, Guardato>(
                &t("Guardo quanto si può comprimere"),
                true,
                move |ferma, _| {
                    comprimi::si_puo_comprimere(&cartella)?;
                    analizzati::esamina(&cartella, ferma)
                },
                move |s, x, f| {
                    let a = match &x {
                        Guardato::Esame(e) => Analisi::from(e),
                        Guardato::NonConviene(a) => a.clone(),
                    };
                    s.metti_analisi(g.cartella.clone(), a.clone());
                    s.riscrivi_compressi(f);
                    match x {
                        Guardato::Esame(e) if a.conviene => proponi(&g, e, f),
                        _ => f.avviso(&t(TITOLO), analizzati::niente_da_fare(&g.nome, &a)),
                    }
                },
            );
        });
    }

    fn leggi_tenuti(&mut self) {
        // i collaudi senza una cartella loro non leggono le scelte vere
        let ora_si = self.riprova_tenuti.is_none_or(|x| Instant::now() >= x);
        if self.tenuti.is_none() && ora_si && ambiente::windows() && (!cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()) {
            match compressi::tenuti() {
                Ok(v) => (self.tenuti, self.non_tengo) = (Some(v), None),
                Err(e) => (self.riprova_tenuti, self.non_tengo) = (Some(Instant::now() + Duration::from_secs(30)), Some(e.to_string())),
            }
        }
    }

    fn tenuto(&self, g: &Gioco) -> bool {
        self.tenuti.as_ref().is_some_and(|t| compressi::e_fra(t, g))
    }

    /// La spunta: tenerlo compresso anche dopo gli aggiornamenti, o smettere.
    pub fn tieni_compresso(&mut self, si: bool, f: &mut Finestra) {
        if !si {
            if let Some(g) = self.scelto().cloned() {
                self.metti_tenuto(&g, false, f);
            }
            return;
        }
        let Some(g) = self.con_cartella_sua(f) else { return };
        avviso_giochi::poi(self, f, move |_, f| {
            let testo = tf("Tenere compresso «{0}»? Lo comprimo adesso e, quando il negozio lo aggiorna, ricomprimo da solo i file cambiati: aspetto che l'aggiornamento sia finito e che nessun gioco sia aperto. Lo faccio solo mentre Master Organizer è aperto, anche accanto all'orologio.", &[&g.nome]);
            let non_dice = tf("{0} non mi dice se sta scaricando o aggiornando il gioco: guardalo lì prima di continuare.", &[&g.negozio.nome()]);
            let non_dice = if g.stato == Stato::NonSiSa { format!("{non_dice}\n\n") } else { String::new() };
            f.chiedi::<Giochi>(&t(TITOLO), format!("{testo}\n\n{non_dice}{}", avviso_anticheat(&g)), move |s, f| s.metti_tenuto(&g, true, f));
        });
    }

    fn metti_tenuto(&mut self, g: &Gioco, si: bool, f: &mut Finestra) {
        if let Err(e) = compressi::tieni(g, si) {
            f.attenzione(&t(TITOLO), e.to_string());
            return;
        }
        (self.tenuti, self.riprova_tenuti, self.guarda, self.aspetto) = (None, None, None, None);
        self.leggi_tenuti();
        (self.prossimo, self.presto) = (Some(Instant::now()), si);
        let testo = if si { segna("«{0}» si tiene compresso da solo: comincio fra poco.") } else { segna("«{0}» non si ricomprime più da solo. Quello che è già compresso resta così.") };
        f.stato(tf(testo, &[&g.nome]));
    }

    /// Ogni tanto guarda, in un filo suo, se un gioco da tenere compresso e' cambiato; poi il lavoro si vede e si ferma
    /// come gli altri.
    fn segui_compressi(&mut self, f: &mut Finestra) {
        // il telefono, o un altro Organizer, puo' averne aggiunto uno
        if self.tenuti.is_some() && self.riguarda.is_none_or(|x| x.elapsed() > Duration::from_secs(60)) {
            self.riguarda = Some(Instant::now());
            let com_e = compressi::quando();
            if self.scritti != com_e {
                self.scritti = com_e;
                let prima = self.tenuti.take().unwrap_or_default();
                self.leggi_tenuti();
                // uno in piu': come con la spunta di qui, si guarda subito
                if self.tenuti.iter().flatten().any(|(k, _)| !prima.iter().any(|(x, _)| x == k)) {
                    (self.prossimo, self.presto) = (Some(Instant::now()), true);
                }
            }
        }
        self.leggi_tenuti();
        if let Some(r) = &self.guarda {
            match r.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.guarda = None,
                Ok(compressi::Pronti { giochi: v, aspetto }) => {
                    (self.guarda, self.aspetto) = (None, aspetto);
                    // quelli disinstallati sono usciti dall'elenco
                    self.tenuti = None;
                    self.leggi_tenuti();
                    if !v.is_empty() {
                        if f.libera_da_sola() {
                            comprimi_da_solo(v, f);
                        } else {
                            self.prossimo = Some(Instant::now() + Duration::from_secs(60));
                        }
                    }
                }
            }
        }
        if self.tenuti.as_ref().is_none_or(Vec::is_empty) {
            return;
        }
        // il primo giro cinque minuti dopo l'apertura: prima si lascia partire il computer
        let ora = Instant::now();
        let quando = *self.prossimo.get_or_insert(ora + Duration::from_secs(300));
        if ora < quando || !f.libera_da_sola() || comprimi::in_corso() {
            f.ctx().request_repaint_after(quando.saturating_duration_since(ora).max(Duration::from_secs(5)));
            return;
        }
        // con un gioco aperto, o appena messo, si riguarda prima
        self.prossimo = Some(ora + if std::mem::take(&mut self.presto) || self.aspetto.is_some() { PRESTO } else { GUARDA_COMPRESSI });
        let (manda, arriva) = channel();
        let ctx = f.ctx().clone();
        let guarda = move || {
            if let Ok(v) = compressi::pronti() {
                let _ = manda.send(v); // la finestra puo' essersi chiusa intanto
            }
            ctx.request_repaint();
        };
        if std::thread::Builder::new().name("giochi compressi".into()).spawn(guarda).is_ok() {
            self.guarda = Some(arriva);
        }
    }

    pub fn decomprimi(&mut self, f: &mut Finestra) {
        let Some(g) = self.con_cartella_sua(f) else { return };
        // chi la toglie non la rivuole al prossimo aggiornamento
        if self.tenuto(&g) {
            self.metti_tenuto(&g, false, f);
        }
        let cartella = g.cartella.clone();
        let di_ntfs = g.liberati.is_some_and(|b| b > 0);
        f.in_fondo::<Giochi, Fatto>(
            &t("Tolgo la compressione"),
            true,
            move |ferma, av| {
                comprimi::si_puo_decomprimere(&g.cartella)?;
                comprimi::decomprimi(&g.cartella, ferma, &in_mb(av))
            },
            move |s, x, f| {
                s.cambiato(&cartella, &x, true, f);
                if x == Fatto::default() {
                    f.avviso(&t(TITOLO), if di_ntfs {
                        t("Questa cartella è compressa col metodo di Windows «Comprimi contenuto per risparmiare spazio su disco»: si toglie dalle proprietà della cartella.")
                    } else {
                        t("In questa cartella non c'è niente di compresso.")
                    });
                    return;
                }
                finito(&x, tf("Compressione tolta da {0} file: ora occupano {1}.", &[&x.file, &misura(x.dopo as f64)]), f);
            },
        );
    }

    fn pulsanti(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let dal_telefono = !f.occupato() && comprimi::in_corso();
        if dal_telefono {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Dal telefono: sto comprimendo un gioco, o togliendo la compressione.")).color(p.avviso()));
                if ui.add(Pulsante::new(t("Ferma"), p)).clicked() {
                    organizer_core::remoto::lavori::ferma_giochi();
                }
            });
            f.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let libero = !f.occupato() && !dal_telefono;
        let g = self.scelto().cloned();
        let presente = g.as_ref().is_some_and(|g| g.stato != Stato::Manca);
        let intero = presente && g.as_ref().is_some_and(|g| g.stato != Stato::SenzaProgramma);
        let di = |v: Option<&String>| v.filter(|u| giochi::si_apre(u)).cloned();
        let programma = g.as_ref().and_then(|g| g.programma.clone());
        let lancio = g.as_ref().and_then(|g| g.lancio.clone());
        let disinstallatore = g.as_ref().is_some_and(|g| g.disinstallatore.is_some());
        let (avvia, verifica, togli) = g.as_ref().map_or((None, None, None), |g| (di(g.avvia.as_ref()), di(g.verifica.as_ref()), di(g.togli.as_ref())));
        ui.horizontal_wrapped(|ui| {
            let mut premuto = |testo: &str, attivo: bool| ui.add(Pulsante::new(t(testo), p).attivo(attivo)).clicked();
            // a lavoro in corso niente di questo: il negozio o il gioco troverebbero i file occupati
            if premuto(segna("Avvia"), libero && intero && (avvia.is_some() || programma.is_some() || lancio.is_some())) {
                match (&avvia, programma, &lancio) {
                    (_, Some(x), _) => self.avvia_a_mano(x, f),
                    (_, _, Some(c)) => Self::lancia(c.clone(), f),
                    (Some(u), ..) => Self::apri(u.clone(), f),
                    _ => {}
                }
            }
            if premuto(segna("Apri la cartella"), presente)
                && let Some(g) = &g
                && let Err(e) = processo::apri(&g.cartella)
            {
                f.attenzione(&t(TITOLO), e.to_string());
            }
            if premuto(segna("Verifica i file"), libero && verifica.is_some())
                && let Some(u) = &verifica
            {
                Self::apri(u.clone(), f);
            }
            if premuto(segna("Disinstalla dal negozio"), libero && (togli.is_some() || disinstallatore)) {
                self.disinstalla(f);
            }
            if ambiente::windows() {
                if premuto(segna("Comprimi la cartella"), libero && intero) {
                    self.comprimi(f);
                }
                if premuto(segna("Togli la compressione"), libero && presente) {
                    self.decomprimi(f);
                }
                let mut si = g.as_ref().is_some_and(|g| self.tenuto(g));
                let attiva = libero && (intero || si);
                let spunta = egui::Checkbox::new(&mut si, t("Comprimi da solo dopo gli aggiornamenti"));
                if ui.add_enabled(attiva, spunta).changed() {
                    self.tieni_compresso(si, f);
                }
                if let Some(quale) = self.aspetto.as_ref().filter(|_| si) {
                    ui.label(RichText::new(tf("Per comprimere aspetto che si chiuda «{0}».", &[quale])).color(p.tenue));
                }
            }
        });
    }

    /// I giochi senza un negozio: aggiungerli, cercarli in una cartella, toglierli dall'elenco.
    fn a_mano(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let libero = !f.occupato();
        let mio = self.scelto().is_some_and(|g| g.negozio == Negozio::AMano);
        let senza_tempo = self.scelto().is_some_and(Gioco::senza_tempo);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Giochi senza un negozio:")).color(p.tenue));
            if ui.add(Pulsante::new(t("Aggiungi un gioco..."), p).attivo(libero)).clicked() {
                self.aggiungi(f);
            }
            if ui.add(Pulsante::new(t("Cerca in una cartella..."), p).attivo(libero)).clicked() {
                self.cerca_in(f);
            }
            if ui.add(Pulsante::new(t("Togli dall'elenco"), p).attivo(libero && mio)).clicked() {
                self.togli_dall_elenco(f);
            }
            ui.separator();
            let scrivi = ui.add(Pulsante::new(t("Scrivi le ore..."), p).attivo(senza_tempo));
            if scrivi.on_disabled_hover_text(t("Scegli un gioco di cui il negozio non dice le ore.")).clicked() {
                self.scrivi_ore();
            }
            let mut si = self.conta == Some(true);
            let spiega = "Da adesso conto le ore dei giochi di cui il negozio non le dice, e quelle che hai scritto tu continuano da lì. Ogni minuto guardo quali programmi sono aperti, come fa Gestione attività: del gioco leggo solo dove si trova, non lo tocco, e niente esce dal computer.";
            if ui.checkbox(&mut si, t("Conta le ore da adesso")).on_hover_text(t(spiega)).changed() {
                self.conta_ore(si, f);
            }
        });
        // la stessa cosa la puo' dire anche l'elenco: una volta sola
        if let Some(x) = &self.non_tengo {
            ui.label(RichText::new(x).color(p.avviso()));
        }
        let perche = self.non_conto.clone().or_else(|| self.contatore.as_ref()?.problema()).or_else(|| self.letti.as_ref()?.ore.clone());
        if let Some(x) = perche {
            ui.label(RichText::new(x).color(p.avviso()));
        }
        self.modulo_ore(ui, f);
        let Some(programma) = &self.nuovo else { return };
        ui.label(RichText::new(programma.display().to_string()).color(p.tenue));
        ui.horizontal_wrapped(|ui| self.campi.campo(ui, "nome", &t("Nome del gioco"), 260.0));
        self.campi.cartella(ui, p, "cartella", &t("Cartella del gioco"));
        self.campi.casella(ui, "sua", &t("In questa cartella c'è solo questo gioco"));
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Aggiungi"), p).stile(Stile::Accento).attivo(libero)).clicked() {
                self.conferma_nuovo(f);
            }
            if ui.add(Pulsante::new(t("Annulla"), p)).clicked() {
                self.nuovo = None;
            }
        });
    }

    fn modulo_ore(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let Some(domanda) = self.ore.as_ref().map(|g| tf("Ore giocate finora a «{0}»:", &[&g.nome])) else { return };
        ui.horizontal_wrapped(|ui| {
            ui.label(domanda);
            self.campi.campo(ui, "ore", &t("Ore"), 70.0);
            self.campi.campo(ui, "minuti", &t("Minuti"), 45.0);
            if ui.add(Pulsante::new(t("Salva"), p).stile(Stile::Accento)).clicked() {
                self.salva_ore(f);
            }
            if ui.add(Pulsante::new(t("Annulla"), p)).clicked() {
                self.ore = None;
            }
        });
    }

    fn problemi(&self, ui: &mut Ui, f: &mut Finestra) {
        let Some(v) = &self.letti else { return };
        let p = f.palette();
        for (testo, spiega, percorsi) in [
            (
                segna("Librerie che adesso non ci sono: {0}"),
                segna("Un negozio le conosce ma il disco non è collegato, o la cartella è stata spostata. I giochi lì dentro non sono nell'elenco."),
                &v.scollegate,
            ),
            (
                segna("File con i giochi che non si leggono: {0}"),
                segna("I giochi scritti in questi file non sono nell'elenco. Se il file è di un negozio, di solito basta aprire il suo programma, che lo rifà."),
                &v.non_letti,
            ),
        ] {
            if percorsi.is_empty() {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tf(testo, &[&percorsi.len()])).color(p.avviso()));
                if ui.button(t("Quali?")).clicked() {
                    f.avviso(&t(TITOLO), format!("{}\n\n{}", t(spiega), elenco(percorsi.iter().map(|x| x.display().to_string()))));
                }
            });
        }
    }
}

/// Ogni quanto si guarda se un gioco da tenere compresso e' cambiato.
const GUARDA_COMPRESSI: Duration = Duration::from_secs(1800);
const PRESTO: Duration = Duration::from_secs(300);

fn comprimi_da_solo(giochi: Vec<Gioco>, f: &mut Finestra) {
    f.in_fondo::<Giochi, Vec<compressi::Andata>>(
        &t("Comprimo la cartella del gioco"),
        true,
        move |ferma, av| compressi::comprimi(&giochi, ferma, &in_mb(av)),
        |s, v, f| {
            s.tenuti = None;
            s.leggi_tenuti();
            // da adesso: chi l'ha fermata non se la ritrova subito. Presto solo se l'ha interrotta un gioco: il disco pieno
            // o un errore fra cinque minuti ci sono ancora, e ogni volta si rileggerebbe tutta la cartella
            let interrotto = |a: &compressi::Andata| a.rimandato && a.perche.is_none() && a.esito.as_ref().is_ok_and(|x| !x.pieno);
            s.prossimo = Some(Instant::now() + if v.iter().any(interrotto) { PRESTO } else { GUARDA_COMPRESSI });
            for a in v {
                s.analisi.remove(&a.cartella);
                for g in s.letti.iter_mut().flat_map(|v| &mut v.giochi).filter(|g| g.cartella == a.cartella && !g.mista) {
                    g.liberati = a.liberati.or(g.liberati);
                }
                match a.esito {
                    Ok(x) if a.rimandato && x.non_visti.is_empty() => {
                        let detto = tf("«{0}»: compressione rimandata, riprendo da solo più tardi.", &[&a.nome]);
                        f.stato(a.perche.map_or(detto.clone(), |x| format!("{detto} {x}")));
                    }
                    Ok(x) if x.non_visti.is_empty() && x.non_riusciti.is_empty() && !x.fermato => {
                        f.stato(tf("«{0}» compresso da solo: {1} file, da {2} a {3}.", &[&a.nome, &x.file, &misura(x.prima as f64), &misura(x.dopo as f64)]));
                    }
                    Ok(x) => finito(&x, a.nome, f),
                    Err(perche) => f.attenzione(&t(TITOLO), tf("Non comprimo più «{0}» da solo: {1}", &[&a.nome, &perche])),
                }
            }
            s.riscrivi_compressi(f);
        },
    );
}

fn avviso_anticheat(g: &Gioco) -> String {
    if g.anticheat.is_empty() {
        return t("Non ho riconosciuto un anti-cheat, ma potrebbe esserci: se è un gioco online, meglio di no.");
    }
    tf(
        "ATTENZIONE: questo gioco ha un anti-cheat ({0}). Per un gioco online (Rainbow Six Siege) è stato segnalato che da compresso non partiva più. Sui giochi online è sconsigliato, e il rischio per l'account è tuo.",
        &[&g.anticheat.join(", ")],
    )
}

/// Dice quanto si risparmia e chiede se farlo.
fn proponi(g: &Gioco, e: Esame, f: &mut Finestra) {
    let mut testo = tf(
        "Comprimere «{0}»? Si dovrebbero liberare circa {1} ({2} file, {3} in tutto).",
        &[&g.nome, &misura(e.risparmio as f64), &e.file.len(), &misura(e.byte as f64)],
    );
    testo.push_str(&format!("\n{}\n\n", e.cartella.display()));
    testo.push_str(&t(
        "I file restano identici per chi li legge e la compressione si toglie quando vuoi. Il gioco non diventa più veloce: si guadagna spazio. Programmi, librerie e file dell'anti-cheat non si toccano. Mentre lavora non aprire il gioco, non farlo aggiornare e non spegnere il computer. A ogni aggiornamento i file cambiati tornano normali.",
    ));
    testo.push_str("\n\n");
    if g.stato == Stato::NonSiSa {
        testo.push_str(&tf("{0} non mi dice se sta scaricando o aggiornando il gioco: guardalo lì prima di continuare.", &[&g.negozio.nome()]));
        testo.push_str("\n\n");
    }
    testo.push_str(&avviso_anticheat(g));
    let cartella = g.cartella.clone();
    f.chiedi::<Giochi>(&t(TITOLO), testo, move |_, f| {
        f.in_fondo::<Giochi, Fatto>(
            &t("Comprimo la cartella del gioco"),
            true,
            move |ferma, av| {
                comprimi::si_puo_comprimere(&e.cartella)?;
                comprimi::comprimi(&e, ferma, &in_mb(av))
            },
            move |s, x, f| {
                s.cambiato(&cartella, &x, false, f);
                let testo = tf(
                    "{0} file compressi: da {1} a {2}. Avvia il gioco una volta per prova: se non parte, premi «Togli la compressione».",
                    &[&x.file, &misura(x.prima as f64), &misura(x.dopo as f64)],
                );
                finito(&x, testo, f);
            },
        );
    });
}

fn finito(x: &Fatto, mut testo: String, f: &mut Finestra) {
    f.stato(testo.clone());
    if x.fermato {
        testo.push_str("\n\n");
        testo.push_str(&t("Fermato prima della fine: i file già fatti vanno bene così, puoi riprendere quando vuoi."));
    }
    if x.pieno {
        testo.push_str("\n\n");
        testo.push_str(&t("Il disco è pieno, quindi mi sono fermato: i file già fatti vanno bene così. Libera un po' di spazio e riprendi."));
    }
    if !x.non_riusciti.is_empty() {
        testo.push_str("\n\n");
        let quali = elenco(x.non_riusciti.iter().map(|(f, perche)| format!("{}: {perche}", f.display())));
        testo.push_str(&tf("{0} file sono rimasti com'erano:\n{1}", &[&x.non_riusciti.len(), &quali]));
    }
    if !x.non_visti.is_empty() {
        testo.push_str("\n\n");
        let quali = elenco(x.non_visti.iter().map(|f| f.display().to_string()));
        testo.push_str(&tf(
            "{0} file non ho potuto ricontrollarli dopo la compressione, perché un altro programma li tiene aperti. Chiudilo, premi «Togli la compressione» e, se il gioco ha un negozio, verifica lì i suoi file:\n{1}",
            &[&x.non_visti.len(), &quali],
        ));
    }
    f.avviso(&t(TITOLO), testo);
}

impl Giochi {
    /// SCSKiller, un programma a parte: si apre, o prima si scarica dicendo cos'e'.
    fn shader(&mut self, ui: &mut Ui, f: &mut Finestra) {
        if !scskiller::disponibile() {
            return;
        }
        let p = f.palette();
        ui.horizontal_wrapped(|ui| {
            let c_e = scskiller::installato();
            let scritta = if c_e.is_some() { t("Apri SCSKiller") } else { t("Scarica SCSKiller") };
            if ui.add(Pulsante::new(scritta, p).attivo(!f.occupato())).clicked() {
                match c_e {
                    Some(programma) => apri_shader(&programma, f),
                    None => self.scarica_shader(f),
                }
            }
            ui.label(RichText::new(t("Scatti da compilazione degli shader: un programma a parte che li compila prima di giocare.")).color(p.muto));
            ui.hyperlink_to("SCSKiller", scskiller::PAGINA);
        });
    }

    pub fn scarica_shader(&mut self, f: &mut Finestra) {
        let testo = tf("Scarico SCSKiller ({0} MB) dalla sua pagina ufficiale su GitHub, controllo l'impronta e lo apro.\n\nNon è di Organizer: è un programma libero di altri, senza firma digitale, che poi si aggiorna da solo.\n\nATTENZIONE: nei giochi online con anti-cheat non usare la sua registrazione durante il gioco: si rischia il ban.", &[&scskiller::peso()]);
        f.chiedi::<Giochi>("SCSKiller", testo, |_, f| {
            f.in_fondo::<Giochi, PathBuf>(
                &t("Scarico SCSKiller"),
                true,
                |ferma, av| {
                    let mb = |b: u64| usize::try_from(b >> 20).unwrap_or(usize::MAX);
                    scskiller::ottieni(ferma, &|fatti, totale| av.con_unita(mb(fatti), mb(totale), "MB"))
                },
                |_, programma, f| apri_shader(&programma, f),
            );
        });
    }
}

fn apri_shader(programma: &std::path::Path, f: &mut Finestra) {
    if let Err(e) = organizer_core::processo::apri_programma(programma) {
        f.attenzione("SCSKiller", e.to_string());
    }
}

impl Scheda for Giochi {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Giochi"
    }

    crate::usa_campi!();

    fn tic(&mut self, f: &mut Finestra) {
        self.segui_ore();
        self.segui_compressi(f);
        let scritture = self.contatore.as_ref().map_or(0, Contatore::scritture);
        if scritture != self.viste {
            self.viste = scritture;
            self.rileggi_ore();
        }
    }

    /// Si conta mentre si gioca: chiudere la finestra non deve smettere.
    fn automazione_attiva(&self) -> bool {
        self.contatore.as_ref().is_some_and(Contatore::resta) || self.tenuti.as_ref().is_some_and(|t| !t.is_empty())
    }

    fn riaccendi_da_sistema(&mut self, f: &mut Finestra) {
        self.segui_ore();
        self.leggi_tenuti();
        // non si sa se l'utente vuole contare: si dice, invece di andarsene in silenzio
        if self.conta.is_none()
            && let Some(x) = &self.non_conto
        {
            f.attenzione(&t(TITOLO), x.clone());
        }
        if let Some(x) = self.non_tengo.as_ref().filter(|_| self.tenuti.is_none()) {
            f.attenzione(&t(TITOLO), x.clone());
        }
    }

    fn alla_chiusura(&mut self) {
        self.contatore = None;
        self.conta = Some(false); // solo qui: la scelta scritta resta
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        // si legge e basta: la prima volta lo fa da solo
        if self.letti.is_none() && !f.occupato() {
            self.leggi(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        avviso_giochi::riga(ui, f);
        ui.add_space(6.0);
        let mut cambiato = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Cerca i giochi"), p).stile(Stile::Accento).attivo(!f.occupato())).clicked() {
                self.leggi(f);
            }
            if ui.add(Pulsante::new(t("Controlla online"), p).attivo(!f.occupato() && self.letti.is_some())).clicked() {
                self.controlla_online(f);
            }
            if ambiente::windows() && ui.add(Pulsante::new(t("Analizza la compressione"), p).attivo(!f.occupato() && self.letti.is_some())).clicked() {
                self.analizza(f);
            }
            cambiato |= self.campi.campo(ui, "cerca", &t("Nome o negozio"), 115.0).changed();
            cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 210.0);
            cambiato |= self.campi.tendina(ui, "ordine", &t("Ordina per"), 120.0);
        });
        if cambiato {
            self.elenca(f);
        }
        self.shader(ui, f);
        self.a_mano(ui, f);
        self.problemi(ui, f);
        if self.letti.as_ref().is_some_and(|v| v.giochi.is_empty()) {
            ui.label(RichText::new(t("Nessun gioco trovato nei negozi che conosco: Steam, Epic, GOG, Ubisoft, Battle.net, EA, Riot, Rockstar, Xbox, Heroic. Quelli senza un negozio li puoi aggiungere tu.")).color(p.tenue));
        }
        if self.letti.is_some() {
            self.pulsanti(ui, f);
            let (testo, avviso) = {
                let g = self.scelto();
                nota(g, g.and_then(|g| self.analisi.get(&g.cartella)))
            };
            let colore = if avviso { p.avviso() } else { p.muto };
            ui.add(egui::Label::new(RichText::new(testo).color(colore)).wrap());
        }
        if self.letti.is_some() && self.analisi.is_empty() && self.campi.indice("vista") == CONVIENE {
            ui.label(RichText::new(t("Per riempire questo elenco premi «Analizza la compressione».")).color(p.tenue));
        }
        ui.add_space(4.0);
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/giochi.rs"]
mod prove;
