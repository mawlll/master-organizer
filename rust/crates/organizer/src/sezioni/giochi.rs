// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Giochi installati: quelli di tutti i negozi in un elenco solo, con lo spazio, l'ultima volta e
//! l'anti-cheat se si riconosce; se si giocano online lo si chiede a Steam. Avviare, verificare e disinstallare lo fa il negozio; da qui si puo'
//! comprimere la cartella di un gioco, e toglierne la compressione. I giochi senza un negozio si aggiungono a
//! mano, uno per volta o tutti quelli di una cartella.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::base::Errore;
use organizer_core::giochi::a_mano::{self, AMano};
use organizer_core::giochi::comprimi::{self, Esame, Fatto};
use organizer_core::giochi::online::{self, Gioca};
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
const VISTE: [&str; 5] = [
    segna("Tutti i giochi"),
    segna("Con un anti-cheat riconosciuto"),
    segna("Non giocati da un anno"),
    segna("Da sistemare"),
    segna("Si giocano online"),
];
const ORDINI: [&str; 3] = [segna("nome"), segna("spazio"), segna("ultima volta")];
const ANNO: i64 = 365 * 86_400;
/// Quanti percorsi si scrivono in un messaggio.
const RIGHE: usize = 8;

pub struct Giochi {
    campi: Campi,
    /// il numero del gioco in `letti.giochi`
    pub tab: Tabella<usize>,
    pub letti: Option<Trovati>,
    /// il programma del gioco che si sta aggiungendo: nome e cartella sono nei campi
    nuovo: Option<PathBuf>,
    /// il gioco di cui si stanno scrivendo le ore
    ore: Option<Gioco>,
    /// l'utente ha chiesto di contare le ore; `None` = non ancora letto
    conta: Option<bool>,
    contatore: Option<Contatore>,
    /// la scelta non si legge: quando riprovare, e perche'
    riprova: Option<Instant>,
    non_conto: Option<String>,
    /// le ore mostrate sono quelle di [`Contatore::scritture`] di allora
    viste: u64,
}

impl Default for Giochi {
    fn default() -> Self {
        let colonne = [
            segna("gioco"), segna("negozio"), segna("spazio"), segna("ultima volta"), segna("tempo di gioco"), segna("anti-cheat"), segna("online"),
            segna("stato"), segna("cartella"),
        ];
        let mut tab = Tabella::new(&colonne, &[180.0, 75.0, 68.0, 80.0, 93.0, 115.0, 85.0, 90.0, 85.0]);
        tab.senza_spunte = true;
        let campi = Campi::nuovi().con_testo("cerca", "").con_scelta("vista", &VISTE).con_scelta("ordine", &ORDINI);
        let campi = campi.con_testo("nome", "").con_testo("cartella", "").con_spunta("sua", false).con_testo("ore", "").con_testo("minuti", "");
        let campi = campi.non_ricordare(&["cerca", "nome", "cartella", "sua", "ore", "minuti"]);
        let campi = campi.fuori_firma(&["cerca", "vista", "ordine", "nome", "cartella", "sua", "ore", "minuti"]);
        Giochi { campi, tab, letti: None, nuovo: None, ore: None, conta: None, contatore: None, riprova: None, non_conto: None, viste: 0 }
    }
}

fn giorno(s: Option<i64>) -> String {
    s.and_then(|s| chrono::DateTime::from_timestamp(s, 0)).map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string()).unwrap_or_default()
}

fn tempo_di(g: &Gioco) -> String {
    g.giocati().filter(|m| *m > 0).map(|m| tf("{0} h {1} min", &[&(m / 60), &(m % 60)])).unwrap_or_default()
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
fn nota(scelto: Option<&Gioco>) -> (String, bool) {
    let anticheat = scelto.and_then(nota_anticheat);
    let avviso = anticheat.is_some();
    let solo_dal_nome = |g: &&Gioco| g.online.is_some() && g.negozio != Negozio::Steam;
    let parti: Vec<String> = [
        anticheat,
        scelto.filter(solo_dal_nome).map(|_| t("Se si gioca online lo dice Steam del gioco che si chiama così: può essere un'altra edizione.")),
        scelto.filter(|g| g.tempo_mio()).map(|_| t("Le ore le hai scritte tu o le ho contate io, non il negozio.")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !parti.is_empty() {
        return (parti.join(" "), avviso);
    }
    let mut testo = t("In arancione i giochi con un anti-cheat. «Non riconosciuto» non vuol dire che non ci sia: molti non lasciano tracce nella cartella.");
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

/// Il negozio puo' aver cominciato un aggiornamento dopo l'elenco, o mentre la domanda era aperta: si guarda
/// com'e' adesso. Nella stessa cartella possono stare piu' giochi: devono andare bene tutti. Quelli aggiunti a mano
/// dentro la cartella di un altro, o senza piu' il programma, non hanno un negozio che ci scrive.
fn si_puo_comprimere(cartella: &Path) -> Result<(), Errore> {
    let suoi = |g: &Gioco| g.cartella == cartella && !g.mista && g.stato != Stato::SenzaProgramma;
    let qui: Vec<Stato> = giochi::trova().giochi.into_iter().filter(suoi).map(|g| g.stato).collect();
    if qui.is_empty() || qui.iter().any(|s| !matches!(s, Stato::Pronto | Stato::NonSiSa)) {
        return Err(Errore::valore(t("Il gioco non è pronto: lascia che il negozio finisca di scaricarlo o aggiornarlo, poi riprova.")));
    }
    Ok(())
}

/// La compressione si toglie anche a un gioco da aggiornare o che il negozio non elenca piu', ma non mentre lo scarica.
fn si_puo_decomprimere(cartella: &Path) -> Result<(), Errore> {
    if giochi::trova().giochi.iter().any(|g| g.cartella == cartella && g.stato == Stato::InScarico) {
        return Err(Errore::valore(t("Il negozio sta scaricando o aggiornando questo gioco: lascialo finire, poi riprova.")));
    }
    Ok(())
}

/// L'avanzamento in MB di un lavoro contato in byte.
fn in_mb(av: &Avanza) -> impl Fn(u64, u64) + '_ {
    let mb = |b: u64| usize::try_from(b >> 20).unwrap_or(usize::MAX);
    move |fatti, totale| av.con_unita(mb(fatti), mb(totale), "MB")
}

impl Giochi {
    pub fn leggi(&mut self, f: &mut Finestra) {
        f.in_fondo::<Giochi, Trovati>(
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
                Ok(v)
            },
            |s, v, f| {
                let byte: u64 = v.giochi.iter().filter_map(|g| g.byte).sum();
                let protetti = v.giochi.iter().filter(|g| !g.anticheat.is_empty()).count();
                f.stato(tf("{0} giochi installati, {1}. Con un anti-cheat riconosciuto: {2}.", &[&v.giochi.len(), &misura(byte as f64), &protetti]));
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
            let valori = vec![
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
            let tag = match g.stato {
                Stato::Manca | Stato::SenzaProgramma => Tag::Problema,
                _ if !g.anticheat.is_empty() => Tag::Attenzione,
                Stato::Pronto | Stato::NonSiSa => Tag::Nessuno,
                _ => Tag::Spento,
            };
            self.tab.aggiungi(i, valori, Come::default().bloccato(true).tag(tag));
        }
    }

    /// Il gioco della riga scelta.
    fn scelto(&self) -> Option<&Gioco> {
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i))?;
        self.letti.as_ref()?.giochi.get(riga.ogg)
    }

    fn apri(&self, uri: &str, f: &mut Finestra) {
        match giochi::apri(uri) {
            Ok(()) if ambiente::windows() => f.stato(t("Fatto: ora tocca al programma del negozio.")),
            // fuori da Windows non si sa se qualcuno ha aperto l'indirizzo
            Ok(()) => f.stato(t("Ho chiesto al sistema di aprire il programma del negozio: se non succede niente, aprilo a mano.")),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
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
                    riga.valori[3] = giorno(letti.giochi[i].ultima);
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
                riga.valori[3] = giorno(g.ultima);
                riga.valori[4] = tempo_di(g);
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

    /// Fa partire il conto, se l'utente lo ha chiesto anche una volta sola.
    fn segui_ore(&mut self) {
        if self.conta.is_none() && self.riprova.is_none_or(|x| Instant::now() >= x) {
            // i collaudi senza una cartella loro non leggono le scelte vere
            let vere = !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some();
            match if vere { tempo::si_conta() } else { Ok(false) } {
                Ok(si) => (self.conta, self.non_conto) = (Some(si), None),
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
        let dove = if uri == giochi::PROGRAMMI_DI_WINDOWS { t("Impostazioni di Windows") } else { negozio };
        let domanda = format!(
            "{}\n\n{}",
            tf("Per disinstallare «{0}» si apre {1}: la conferma la dai lì.", &[&nome, &dove]),
            t("I salvataggi che non sono sul cloud si possono perdere: se ci tieni, copiali prima. Continuare?")
        );
        f.chiedi::<Giochi>(&t(TITOLO), domanda, move |s, f| s.apri(&uri, f));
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

    /// Guarda la cartella, dice quanto si risparmia e, dopo il si', comprime.
    pub fn comprimi(&mut self, f: &mut Finestra) {
        let Some(g) = self.con_cartella_sua(f) else { return };
        avviso_giochi::poi(self, f, move |_, f| {
            let cartella = g.cartella.clone();
            f.in_fondo::<Giochi, Esame>(
                &t("Guardo quanto si può comprimere"),
                true,
                move |ferma, _| {
                    si_puo_comprimere(&cartella)?;
                    comprimi::esamina(&cartella, ferma)
                },
                move |_, e, f| proponi(&g, e, f),
            );
        });
    }

    pub fn decomprimi(&mut self, f: &mut Finestra) {
        let Some(g) = self.con_cartella_sua(f) else { return };
        f.in_fondo::<Giochi, Fatto>(
            &t("Tolgo la compressione"),
            true,
            move |ferma, av| {
                si_puo_decomprimere(&g.cartella)?;
                comprimi::decomprimi(&g.cartella, ferma, &in_mb(av))
            },
            |_, x, f| {
                if x == Fatto::default() {
                    f.avviso(&t(TITOLO), t("In questa cartella non c'è niente di compresso."));
                    return;
                }
                finito(&x, tf("Compressione tolta da {0} file: ora occupano {1}.", &[&x.file, &misura(x.dopo as f64)]), f);
            },
        );
    }

    fn pulsanti(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let libero = !f.occupato();
        let g = self.scelto().cloned();
        let presente = g.as_ref().is_some_and(|g| g.stato != Stato::Manca);
        let intero = presente && g.as_ref().is_some_and(|g| g.stato != Stato::SenzaProgramma);
        let di = |v: Option<&String>| v.filter(|u| giochi::si_apre(u)).cloned();
        let programma = g.as_ref().and_then(|g| g.programma.clone());
        let (avvia, verifica, togli) = g.as_ref().map_or((None, None, None), |g| (di(g.avvia.as_ref()), di(g.verifica.as_ref()), di(g.togli.as_ref())));
        ui.horizontal_wrapped(|ui| {
            let mut premuto = |testo: &str, attivo: bool| ui.add(Pulsante::new(t(testo), p).attivo(attivo)).clicked();
            // a lavoro in corso niente di questo: il negozio o il gioco troverebbero i file occupati
            if premuto(segna("Avvia"), libero && intero && (avvia.is_some() || programma.is_some())) {
                match (&avvia, programma) {
                    (_, Some(x)) => self.avvia_a_mano(x, f),
                    (Some(u), None) => self.apri(u, f),
                    (None, None) => {}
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
                self.apri(u, f);
            }
            if premuto(segna("Disinstalla dal negozio"), libero && togli.is_some()) {
                self.disinstalla(f);
            }
            if ambiente::windows() {
                if premuto(segna("Comprimi la cartella"), libero && intero) {
                    self.comprimi(f);
                }
                if premuto(segna("Togli la compressione"), libero && presente) {
                    self.decomprimi(f);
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
            if ui.checkbox(&mut si, t("Conta le ore da adesso")).changed() {
                self.conta_ore(si, f);
            }
        });
        // la stessa cosa la puo' dire anche l'elenco: una volta sola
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

/// Dice quanto si risparmia e chiede se farlo.
fn proponi(g: &Gioco, e: Esame, f: &mut Finestra) {
    if !e.vale_la_pena() {
        let testo = if e.gia > 0 {
            tf("«{0}» è già compresso: non c'è altro da guadagnare.", &[&g.nome])
        } else {
            tf("Comprimere «{0}» non conviene: i suoi file sono già compressi per conto loro.", &[&g.nome])
        };
        f.avviso(&t(TITOLO), testo);
        return;
    }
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
    if g.anticheat.is_empty() {
        testo.push_str(&t("Non ho riconosciuto un anti-cheat, ma potrebbe esserci: se è un gioco online, meglio di no."));
    } else {
        testo.push_str(&tf(
            "ATTENZIONE: questo gioco ha un anti-cheat ({0}). Per un gioco online (Rainbow Six Siege) è stato segnalato che da compresso non partiva più. Sui giochi online è sconsigliato, e il rischio per l'account è tuo.",
            &[&g.anticheat.join(", ")],
        ));
    }
    f.chiedi::<Giochi>(&t(TITOLO), testo, move |_, f| {
        f.in_fondo::<Giochi, Fatto>(
            &t("Comprimo la cartella del gioco"),
            true,
            move |ferma, av| {
                si_puo_comprimere(&e.cartella)?;
                comprimi::comprimi(&e, ferma, &in_mb(av))
            },
            |_, x, f| {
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

impl Scheda for Giochi {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Giochi"
    }

    crate::usa_campi!();

    fn tic(&mut self, _f: &mut Finestra) {
        self.segui_ore();
        let scritture = self.contatore.as_ref().map_or(0, Contatore::scritture);
        if scritture != self.viste {
            self.viste = scritture;
            self.rileggi_ore();
        }
    }

    /// Si conta mentre si gioca: chiudere la finestra non deve smettere.
    fn automazione_attiva(&self) -> bool {
        self.contatore.is_some()
    }

    fn riaccendi_da_sistema(&mut self, f: &mut Finestra) {
        self.segui_ore();
        // non si sa se l'utente vuole contare: si dice, invece di andarsene in silenzio
        if self.conta.is_none()
            && let Some(x) = &self.non_conto
        {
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
            cambiato |= self.campi.campo(ui, "cerca", &t("Nome o negozio"), 115.0).changed();
            cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 210.0);
            cambiato |= self.campi.tendina(ui, "ordine", &t("Ordina per"), 120.0);
        });
        if cambiato {
            self.elenca(f);
        }
        self.a_mano(ui, f);
        self.problemi(ui, f);
        if self.letti.as_ref().is_some_and(|v| v.giochi.is_empty()) {
            ui.label(RichText::new(t("Nessun gioco trovato nei negozi che conosco: Steam, Epic, GOG, Ubisoft, Battle.net, EA, Riot, Rockstar, Xbox, Heroic. Quelli senza un negozio li puoi aggiungere tu.")).color(p.tenue));
        }
        if self.letti.is_some() {
            self.pulsanti(ui, f);
            let (testo, avviso) = nota(self.scelto());
            let colore = if avviso { p.avviso() } else { p.muto };
            ui.add(egui::Label::new(RichText::new(testo).color(colore)).wrap());
        }
        ui.add_space(4.0);
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/giochi.rs"]
mod prove;
