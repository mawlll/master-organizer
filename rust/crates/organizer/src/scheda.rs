// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le sezioni della finestra (le «schede» di Python) e i servizi che la finestra da' loro.
//!
//! Ogni sezione e' un tipo che implementa [`Scheda`] e si registra in `sezioni::tutte()`.
//! Disegna se stessa in [`Scheda::disegna`] e chiede alla finestra, tramite [`Finestra`]:
//! la barra di stato (`stato`), i lavori lunghi in un filo a parte (`in_fondo`, con barra di
//! avanzamento e pulsante «Ferma»), i messaggi e le domande (`avviso`, `chiedi`, `mostra_errore`).
//!
//! Stabilita': un errore (panic) nel disegno di una sezione o in un suo lavoro non chiude il
//! programma: la finestra lo raccoglie e lo mostra (vedi `app.rs` e `in_fondo`).

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use egui::Ui;
use organizer_core::energia::Azione;
use organizer_core::{Errore, Esito, Ferma, t, tf};
use serde_json::{Map, Value};

use crate::diario::annota;
use crate::tema::{Palette, Tema};

/// Quello che serve a una sezione per capire se le impostazioni sono cambiate dal via
/// (`_firma` di Python): coppie nome-valore.
pub type Firma = Vec<(String, String)>;

/// Una sezione della finestra. Il minimo: `titolo`, `sezione`, `disegna`.
/// La sezione come tipo `S`: lei stessa, oppure quella che tiene dentro (`Scheda::interna`).
/// Cosi' i richiami scritti per una sezione valgono anche per chi la riusa con un altro titolo.
pub(crate) fn come<S: Scheda>(s: &mut dyn Scheda) -> Option<&mut S> {
    if (&*s as &dyn Any).is::<S>() {
        return (s as &mut dyn Any).downcast_mut::<S>();
    }
    (s.interna()? as &mut dyn Any).downcast_mut::<S>()
}

pub trait Scheda: Any {
    /// Il titolo italiano, com'e' in Python («Rinomina», «Sposta e smista»): e' la chiave del
    /// catalogo delle lingue e del menu (`GRUPPI_MENU`), si traduce solo a video.
    fn titolo(&self) -> &'static str;

    /// La sezione vera, quando questa e' solo un'altra faccia della stessa (titolo diverso,
    /// stesso lavoro): i richiami di dialoghi e lavori in fondo arrivano a lei.
    fn interna(&mut self) -> Option<&mut dyn Scheda> {
        None
    }

    /// Il nome con cui si salvano i valori della sezione (`App._sezione` di Python: nome della
    /// classe senza «Scheda», es. «Sposta»): non cambia con la lingua.
    fn sezione(&self) -> &'static str;

    /// L'icona del menu (nome di `icone::ICONE`): di solito quella di `GRUPPI_MENU`.
    fn icona(&self) -> &'static str {
        crate::app::icona_di(self.titolo()).unwrap_or("")
    }

    /// Il gruppo del menu (italiano): di solito quello di `GRUPPI_MENU`. `None` = fuori dal menu.
    fn gruppo(&self) -> Option<&'static str> {
        crate::app::gruppo_di(self.titolo())
    }

    /// Disegna la sezione nello spazio a destra del menu, sotto il titolo.
    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra);

    /// La sezione e' appena stata scelta dal menu (il Registro si aggiorna).
    fn mostrata(&mut self, _f: &mut Finestra) {}

    /// Gira a ogni passaggio della finestra per ogni sezione, anche nascosta (`self.after` di
    /// Python): per i lavori che vanno avanti da soli, come Osserva. Deve essere leggero.
    fn tic(&mut self, _f: &mut Finestra) {}

    /// Il tema e' cambiato (`colora` di Python): per i colori tenuti dalla sezione.
    fn colora(&mut self, _p: &Palette) {}

    /// «Apri con Organizer» da una cartella: la sezione la mette nel suo campo cartella
    /// (in Python: la variabile `cartella` o `sorg`, se la sezione ce l'ha).
    fn apri_cartella(&mut self, _cartella: &Path) {}

    /// La sezione ha un lavoro che va avanti da solo (Osserva accesa): chiudere la finestra
    /// non deve fermarlo, e all'avvio del computer il programma resta nell'area di notifica.
    fn automazione_attiva(&self) -> bool {
        false
    }

    /// C'e' qualcosa di acceso che una copia nuova del programma non riprenderebbe (il Remoto: un
    /// telefono puo' starlo usando): non si riparte senza che lo chieda chi usa il PC.
    fn si_perde_ripartendo(&self) -> bool {
        false
    }

    /// Il programma si chiude davvero: la sezione ferma quello che non deve restare acceso senza di lui.
    fn alla_chiusura(&mut self) {}

    /// Partenza col computer: la sezione riaccende da sola quello che era acceso.
    fn riaccendi_da_sistema(&mut self, _f: &mut Finestra) {}

    /// I campi della sezione da salvare (preimpostazioni, profili, ultimi valori); vuoto = la
    /// sezione non ha campi da ricordare. `ricordo` = sono gli ultimi valori scritti alla chiusura.
    fn valori(&self, _ricordo: bool) -> Map<String, Value> {
        Map::new()
    }

    /// Rimette i campi salvati; quello che non ha la forma attesa si lascia com'e'.
    fn metti_valori(&mut self, _d: &Map<String, Value>, _ricordo: bool) {}

    /// I valori di tutti i campi (`_firma` di Python): se cambiano dopo l'anteprima, l'elenco
    /// mostrato non vale piu'. Vuoto = la sezione non lo controlla.
    fn firma(&self) -> Firma {
        Vec::new()
    }
}

/// Il risultato andato storto di un lavoro.
#[derive(Debug)]
pub enum Problema {
    /// Errore del nucleo (`OSError`, `ValueError`, `RuntimeError`, annullato).
    Errore(Errore),
    /// Un errore di programmazione (panic) raccolto: il programma resta aperto.
    Panico(String),
}

impl From<Errore> for Problema {
    fn from(e: Errore) -> Self {
        Problema::Errore(e)
    }
}

/// Il testo di un panic raccolto con `catch_unwind`.
pub fn testo_panico(dati: &(dyn Any + Send)) -> String {
    if let Some(s) = dati.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = dati.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}

/// Il tipo di un messaggio (`messagebox.showinfo / showwarning / showerror / askyesno`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoDialogo {
    Info,
    Avviso,
    Errore,
    Domanda,
    /// `simpledialog.askstring`: un testo da scrivere, poi OK o Annulla.
    Testo,
    /// Più di due risposte: un pulsante per scelta, più «Annulla e chiudi».
    Scelta,
}

/// Cose che solo la finestra intera sa fare, chieste da una sezione (Impostazioni).
#[derive(Debug, Clone, PartialEq)]
pub enum Richiesta {
    /// `app.metti_tutte(valori)`: un profilo caricato.
    MettiTutte(serde_json::Map<String, serde_json::Value>),
    /// Salva i valori di tutte le sezioni come profilo con questo nome (gia' controllato).
    SalvaProfilo(String),
    /// Gli ultimi valori sono stati cancellati: la chiusura non li riscrive.
    Dimenticati,
    /// «Cerca aggiornamento» del programma.
    ControllaVersione,
    /// Scarica e installa la versione nuova (dopo il «si'» di chi usa il programma).
    Aggiorna,
    /// Rilegge le preimpostazioni della sezione mostrata; con un nome, sceglie quella.
    ElencaPreimpostate(Option<String>),
    /// Apre la sezione con questo titolo (le tessere della Home).
    Vai(String),
    /// Cambia l'aspetto (nome salvato) e lo ricorda.
    Aspetto(String),
    /// «Avvia come amministratore» (dopo il «si'»): segna il programma, lo riavvia col consenso e si chiude.
    RiavviaAdmin,
    /// La lista degli aggiornamenti automatici e' cambiata: la sezione la rilegge.
    RileggiAutomatici,
    /// «Torna senza permessi admin» (dopo il «si'»): toglie la scelta, riavvia come utente normale e si chiude.
    SenzaAdmin,
    /// Riporta la finestra davanti.
    Mostra,
}

type Richiamo = Box<dyn FnOnce(&mut dyn Scheda, &mut Finestra)>;
type RichiamoTesto = Box<dyn FnOnce(&mut dyn Scheda, String, &mut Finestra)>;
type RichiamoScelta = Box<dyn FnOnce(&mut dyn Scheda, usize, &mut Finestra)>;
type Fine = Box<dyn FnOnce(&mut dyn Scheda, Box<dyn Any + Send>, &mut Finestra)>;

/// Si puo' solo chiudere: non chiede niente.
fn solo_avviso(tipo: TipoDialogo) -> bool {
    matches!(tipo, TipoDialogo::Info | TipoDialogo::Avviso | TipoDialogo::Errore)
}

/// Un messaggio che aspetta una risposta. Le finestre sono una alla volta, in ordine.
pub struct Dialogo {
    pub tipo: TipoDialogo,
    pub titolo: String,
    pub testo: String,
    /// Il testo scritto (dialoghi `Testo`).
    pub risposta: String,
    /// Domanda su qualcosa che non si annulla: la finestra parte da «No».
    pub irreversibile: bool,
    scheda: Option<usize>,
    si: Option<Richiamo>,
    si_testo: Option<RichiamoTesto>,
    /// I pulsanti dei dialoghi `Scelta`, e cosa fare con quello premuto.
    pub scelte: Vec<String>,
    si_scelta: Option<RichiamoScelta>,
    /// Il pulsante che non fa niente, se non e' il solito «Annulla e chiudi».
    pub annulla: Option<String>,
    /// Dialogo `Testo` per una password o un segreto: il campo mostra pallini.
    pub segreto: bool,
}

/// Cosa fare quando finisce il lavoro in corso (scelto nella barra di stato).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllaFine {
    /// un suono, anche se il lavoro e' finito con un errore
    Suona,
    /// chiude il programma, come la X della finestra
    Chiudi,
    /// sospende o spegne il computer
    Computer(Azione),
}

/// Messaggi del filo del lavoro alla finestra.
enum Messaggio {
    Av { fatto: usize, totale: usize, unita: String },
    /// Una riga da mostrare nella barra di stato (es. il codice da scrivere su un sito).
    Testo(String),
    Fine(Result<Box<dyn Any + Send>, Problema>),
}

/// L'avanzamento di un lavoro (`av(fatto, totale, unita)` di Python): si passa al filo del lavoro.
#[derive(Clone)]
pub struct Avanza {
    manda: Sender<Messaggio>,
    ctx: egui::Context,
}

impl Avanza {
    /// `fatto` su `totale`; `totale == 0` = non si sa ancora quanti («{0} file letti...»).
    pub fn av(&self, fatto: usize, totale: usize) {
        self.con_unita(fatto, totale, "");
    }

    /// Come [`av`](Self::av), con l'unita' da scrivere dopo i numeri («12/40 file»).
    pub fn con_unita(&self, fatto: usize, totale: usize, unita: &str) {
        let _ = self.manda.send(Messaggio::Av { fatto, totale, unita: unita.to_string() });
        self.ctx.request_repaint();
    }

    /// Mette un testo negli appunti (es. il codice da incollare su un sito) mentre il lavoro continua.
    pub fn copia(&self, testo: &str) {
        self.ctx.copy_text(testo.to_string());
        self.ctx.request_repaint();
    }

    /// Scrive una riga nella barra di stato mentre il lavoro continua.
    pub fn testo(&self, riga: impl Into<String>) {
        let _ = self.manda.send(Messaggio::Testo(riga.into()));
        self.ctx.request_repaint();
    }

    /// La funzione d'avanzamento nella forma del nucleo (`Avanzamento`): `Some(&a.come_fn())`.
    pub fn come_fn(&self) -> impl Fn(usize, usize) + Sync + '_ {
        move |fatto, totale| self.av(fatto, totale)
    }
}

/// Il lavoro in corso (uno alla volta, come in Python).
struct Lavoro {
    nome: String,
    scheda: usize,
    ricevi: Receiver<Messaggio>,
    fine: Option<Fine>,
    generazione: u64,
    /// quando e' partito: un lavoro lungo finito si annuncia (`avviso_di_fine`)
    inizio: std::time::Instant,
}

/// La barra di avanzamento: niente, indeterminata (lavoro appena partito) o fatti/totale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Barra {
    Ferma,
    Indeterminata,
    Determinata { fatto: usize, totale: usize },
}

/// I servizi della finestra per le sezioni: barra di stato, lavori, messaggi, tema.
pub struct Finestra {
    ctx: egui::Context,
    tema: Tema,
    testo: String,
    attiva: usize,
    lavoro: Option<Lavoro>,
    ferma: Ferma,
    fermabile: bool,
    /// Fermato da un'altra azione (non da chi preme «Ferma»): niente avviso «Fermato.».
    ferma_muto: bool,
    barra: Barra,
    dialoghi: VecDeque<Dialogo>,
    /// Si e' risposto «si'» alla domanda di chiusura a lavoro in corso.
    chiudi_appena_libero: bool,
    risposta_chiusura: Option<usize>,
    pendenti: Vec<(usize, Richiamo)>,
    firme_al_via: Option<(u64, Vec<Firma>)>,
    chiedi_firme: Option<u64>,
    generazione: u64,
    richieste: Vec<Richiesta>,
    /// com'e' andato l'ultimo «Cerca aggiornamento» del programma (lo mostrano le Impostazioni)
    pub esito_versione: Option<String>,
    /// scelto a lavoro in corso: cosa fare alla fine (vale per quel lavoro solo)
    pub alla_fine: Option<AllaFine>,
    /// lavoro finito bene con `alla_fine`: cosa fare, e da quando conta il conto alla rovescia
    pub in_uscita: Option<(AllaFine, std::time::Instant)>,
    /// il lavoro appena chiuso non ha fatto niente: il computer resta acceso
    pub resta_acceso: bool,
}

/// Come si chiama nel diario.
fn nome_dialogo(t: TipoDialogo) -> &'static str {
    match t {
        TipoDialogo::Info => "info",
        TipoDialogo::Avviso => "warning",
        TipoDialogo::Errore => "error",
        TipoDialogo::Domanda => "question",
        TipoDialogo::Testo => "text",
        TipoDialogo::Scelta => "choice",
    }
}

impl Finestra {
    pub fn new(ctx: egui::Context, tema: Tema) -> Self {
        Finestra {
            ctx,
            tema,
            testo: t("Pronto"),
            esito_versione: None,
            alla_fine: None,
            in_uscita: None,
            resta_acceso: false,
            attiva: 0,
            lavoro: None,
            ferma: Ferma::nuovo(),
            fermabile: false,
            ferma_muto: false,
            barra: Barra::Ferma,
            dialoghi: VecDeque::new(),
            chiudi_appena_libero: false,
            risposta_chiusura: None,
            pendenti: Vec::new(),
            firme_al_via: None,
            chiedi_firme: None,
            generazione: 0,
            richieste: Vec::new(),
        }
    }

    /// Chiede alla finestra intera una cosa che la sezione non puo' fare da sola.
    pub fn all_app(&mut self, r: Richiesta) {
        self.richieste.push(r);
        self.ctx.request_repaint();
    }

    pub(crate) fn prendi_richieste(&mut self) -> Vec<Richiesta> {
        std::mem::take(&mut self.richieste)
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Riporta la finestra davanti (dopo un passaggio nel browser, come il consenso di
    /// Spotify). Se il sistema non lascia prendere il fuoco, almeno la finestra lampeggia.
    pub fn in_primo_piano(&mut self) {
        self.all_app(Richiesta::Mostra); // lo fa la finestra intera, che sa se era nascosta
    }

    pub fn tema(&self) -> Tema {
        self.tema
    }

    pub fn palette(&self) -> &'static Palette {
        self.tema.palette()
    }

    pub(crate) fn metti_tema(&mut self, tema: Tema) {
        self.tema = tema;
    }

    /// L'indice della sezione che sta disegnando (o di quella mostrata).
    pub fn attiva(&self) -> usize {
        self.attiva
    }

    pub(crate) fn metti_attiva(&mut self, i: usize) {
        self.attiva = i;
    }

    // --- barra di stato -------------------------------------------------------------------------

    /// Scrive nella barra di stato (`app.stato(t)`).
    pub fn stato(&mut self, testo: impl Into<String>) {
        let testo = testo.into();
        if testo != self.testo {
            annota(&format!("message: {testo}"));
        }
        self.testo = testo;
    }

    pub fn testo_stato(&self) -> &str {
        &self.testo
    }

    pub fn barra(&self) -> Barra {
        self.barra
    }

    // --- lavori lunghi --------------------------------------------------------------------------

    /// True mentre gira un lavoro (`app.occupato`).
    pub fn occupato(&self) -> bool {
        self.lavoro.is_some()
    }

    /// Chiusura chiesta a lavoro in corso: si domanda una volta sola; con «si'» il lavoro si ferma.
    pub fn chiedi_di_chiudere(&mut self, scheda: usize) {
        let testo = t("C'è un lavoro in corso: lo fermo e chiudo?");
        if self.dialoghi.iter().any(|d| d.testo == testo) {
            return;
        }
        self.chiedi_per(scheda, "Master Organizer", testo, |_, f| {
            f.conferma_chiusura(true);
            f.ferma();
            organizer_core::remoto::lavori::ferma_giochi();
        });
    }

    /// Si chiude appena il lavoro fermato ha finito: intanto non ne partono altri.
    pub(crate) fn conferma_chiusura(&mut self, si: bool) {
        self.chiudi_appena_libero = si;
    }

    /// La X della finestra quando non c'e' una scelta fissa: icona (0), chiudi (1) o resta aperto.
    pub fn chiedi_cosa_chiudere(&mut self, scheda: usize) {
        let testo = t("Vuoi chiudere il programma o lasciarlo acceso come icona accanto all'orologio? La scelta fissa si mette in Impostazioni.");
        if self.dialoghi.iter().any(|d| d.testo == testo) {
            return;
        }
        self.metti_per(scheda, TipoDialogo::Scelta, "Master Organizer", testo, None);
        if let Some(d) = self.dialoghi.back_mut() {
            d.scelte = vec![t("Resta come icona"), t("Chiudi il programma")];
            d.annulla = Some(t("Lascia aperto"));
            d.si_scelta = Some(Box::new(|_: &mut dyn Scheda, i, f: &mut Finestra| f.risposta_chiusura = Some(i)));
        }
    }

    pub(crate) fn prendi_risposta_chiusura(&mut self) -> Option<usize> {
        self.risposta_chiusura.take()
    }

    pub fn chiusura_confermata(&self) -> bool {
        self.chiudi_appena_libero
    }

    /// True se il pulsante «Ferma» e' acceso.
    pub fn si_puo_fermare(&self) -> bool {
        self.lavoro.is_some() && self.fermabile
    }

    /// Chiede al lavoro in corso di fermarsi (pulsante «Ferma»).
    pub fn ferma(&self) {
        self.ferma.ferma();
    }

    /// Come [`ferma`](Self::ferma), ma senza l'avviso «Fermato.»: serve quando a fermarlo e' un'altra
    /// azione che parte subito dopo (es. un collegamento ancora in attesa e se ne chiede un altro).
    pub fn ferma_in_silenzio(&mut self) {
        self.ferma_muto = true;
        self.ferma.ferma();
    }

    /// Il nome del lavoro in corso, se ce n'e' uno.
    pub fn nome_lavoro(&self) -> Option<&str> {
        self.lavoro.as_ref().map(|l| l.nome.as_str())
    }

    /// Avvia `lavoro(ferma, avanza)` in un filo a parte; quando finisce, `fine(sezione, risultato,
    /// finestra)` gira nella finestra (`app.in_fondo` di Python). La sezione e' quella che sta
    /// disegnando. Un errore del lavoro diventa un messaggio; un panic pure: mai «occupato» per
    /// sempre. False (e un avviso) se un altro lavoro sta gia' girando.
    pub fn in_fondo<S, R>(
        &mut self,
        nome: &str,
        fermabile: bool,
        lavoro: impl FnOnce(&Ferma, &Avanza) -> Esito<R> + Send + 'static,
        fine: impl FnOnce(&mut S, R, &mut Finestra) + 'static,
    ) -> bool
    where
        S: Scheda,
        R: Send + 'static,
    {
        if self.occupato() {
            self.avviso("Master Organizer", t("Aspetta che finisca il lavoro in corso."));
            return false;
        }
        let (manda, ricevi) = mpsc::channel();
        let avanza = Avanza { manda: manda.clone(), ctx: self.ctx.clone() };
        self.ferma.azzera();
        self.ferma_muto = false;
        self.alla_fine = None;
        self.in_uscita = None;
        let ferma = self.ferma.clone();
        let ctx = self.ctx.clone();
        let conto = crate::ripresa::InCorso::nuovo();
        let filo = std::thread::Builder::new().name(format!("organizer: {nome}")).spawn(move || {
            let _conto = conto; // fino alla fine del lavoro
            // anche un errore insolito libera la finestra (mai "occupato" per sempre)
            let esito = match catch_unwind(AssertUnwindSafe(|| lavoro(&ferma, &avanza))) {
                Ok(Ok(r)) => Ok(Box::new(r) as Box<dyn Any + Send>),
                Ok(Err(e)) => Err(Problema::Errore(e)),
                Err(p) => Err(Problema::Panico(testo_panico(p.as_ref()))),
            };
            let _ = manda.send(Messaggio::Fine(esito));
            ctx.request_repaint();
        });
        if let Err(e) = filo {
            self.mostra_errore(nome, Problema::Errore(Errore::Io(e)));
            return false;
        }
        annota(&format!("start: {nome}"));
        self.generazione = self.generazione.wrapping_add(1);
        let fine: Fine = Box::new(move |s: &mut dyn Scheda, r: Box<dyn Any + Send>, f: &mut Finestra| {
            if let (Some(s), Ok(r)) = (come::<S>(s), r.downcast::<R>()) {
                fine(s, *r, f);
            }
        });
        self.lavoro = Some(Lavoro {
            nome: nome.to_string(),
            scheda: self.attiva,
            ricevi,
            fine: Some(fine),
            generazione: self.generazione,
            inizio: std::time::Instant::now(),
        });
        self.fermabile = fermabile;
        self.barra = Barra::Indeterminata;
        self.chiedi_firme = Some(self.generazione);
        self.stato(format!("{nome}..."));
        self.ctx.request_repaint();
        true
    }

    /// Le firme delle sezioni da prendere adesso (lavoro appena partito): le scrive `app.rs`.
    pub(crate) fn prendi_richiesta_firme(&mut self) -> Option<u64> {
        self.chiedi_firme.take()
    }

    pub(crate) fn metti_firme_al_via(&mut self, generazione: u64, firme: Vec<Firma>) {
        // Solo per il lavoro ancora in corso: uno gia' finito (coda letta prima della fine del
        // fotogramma) lascerebbe firme appese, e ogni «Ricarica» dopo userebbe quelle.
        if self.lavoro.as_ref().is_none_or(|l| l.generazione != generazione) {
            return;
        }
        self.firme_al_via = Some((generazione, firme));
    }

    /// La firma della sezione `indice` al via del lavoro in corso (`app.firme_al_via[id(s)]`):
    /// le opzioni con cui e' partito il lavoro che riempie l'elenco, non quelle di adesso.
    pub fn firma_al_via(&self, indice: usize) -> Option<&[(String, String)]> {
        self.firme_al_via.as_ref().and_then(|(_, f)| f.get(indice)).map(Vec::as_slice)
    }

    /// Un lavoro lungo e' finito mentre si guardava altrove: lampeggia la finestra e, se scelto
    /// nelle Impostazioni, arriva l'avviso del sistema col testo di stato.
    fn avviso_di_fine(&self, nome: &str, durata: std::time::Duration) {
        let a_fuoco = self.ctx.input(|i| i.focused);
        if !da_annunciare(durata, a_fuoco) {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        if !cfg!(test) && organizer_core::impostazioni::generale_si_no("notifica_fine") {
            organizer_core::notifica::manda("Master Organizer", &format!("{nome}: {}", self.testo));
        }
    }

    /// Legge i messaggi del lavoro (`_leggi_coda` di Python): avanzamento e fine.
    pub(crate) fn leggi_coda(&mut self, schede: &mut [Box<dyn Scheda>]) {
        loop {
            let Some(lavoro) = self.lavoro.as_ref() else { return };
            let messaggio = match lavoro.ricevi.try_recv() {
                Ok(m) => m,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Messaggio::Fine(Err(Problema::Panico("il lavoro si e' chiuso senza risultato".to_string())))
                }
            };
            match messaggio {
                Messaggio::Av { fatto, totale, unita } => {
                    if totale > 0 {
                        self.barra = Barra::Determinata { fatto, totale };
                        let mut riga = format!("{fatto}/{totale} {unita}").trim_end().to_string();
                        if let Some(manca) = self.lavoro.as_ref().and_then(|l| stima(l.inizio.elapsed(), fatto, totale)) {
                            riga = format!("{riga} · {manca}");
                        }
                        // l'avanzamento non va nel diario: coprirebbe il resto
                        self.testo = riga;
                    } else {
                        self.testo = tf("{0} file letti...", &[&fatto]);
                    }
                }
                Messaggio::Testo(riga) => self.testo = riga,
                Messaggio::Fine(esito) => {
                    let Some(mut lavoro) = self.lavoro.take() else { return };
                    self.barra = Barra::Ferma;
                    self.fermabile = false;
                    // fermato o fallito: il programma e il computer restano accesi; il suono invece
                    // avvisa anche di un errore, ma non se il lavoro l'ha fermato chi lo usa
                    let poi = self
                        .alla_fine
                        .take()
                        .filter(|a| !self.ferma.richiesto() && (esito.is_ok() || *a == AllaFine::Suona));
                    self.resta_acceso = false;
                    let come = match &esito {
                        Ok(_) if self.ferma.richiesto() => "stopped",
                        Ok(_) => "done",
                        Err(Problema::Errore(Errore::Annullato)) => "stopped",
                        Err(_) => "failed",
                    };
                    annota(&format!("{come}: {} ({:.1} s)", lavoro.nome, lavoro.inizio.elapsed().as_secs_f32()));
                    match esito {
                        Ok(r) => {
                            let fermato = self.ferma.richiesto();
                            if let (Some(fine), Some(s)) = (lavoro.fine.take(), schede.get_mut(lavoro.scheda)) {
                                let precedente = self.attiva;
                                self.attiva = lavoro.scheda;
                                let s: &mut dyn Scheda = s.as_mut();
                                if let Err(p) = catch_unwind(AssertUnwindSafe(|| fine(s, r, self))) {
                                    self.mostra_errore("Master Organizer", Problema::Panico(testo_panico(p.as_ref())));
                                }
                                self.attiva = precedente;
                            }
                            // `fine` non ha scritto niente (es. un'installazione): mai «Installazione
                            // di 7-Zip...» lasciato nella barra a lavoro finito
                            if self.testo == format!("{}...", lavoro.nome) {
                                self.stato(t("Pronto"));
                            }
                            if fermato {
                                // mai un elenco a meta' scambiato per completo
                                let ora = self.testo.clone();
                                self.stato(t("Fermato, risultato parziale. ") + &ora);
                            }
                        }
                        Err(p) => {
                            // fermato da chi lo usa: non e' un errore
                            let annullato = matches!(p, Problema::Errore(Errore::Annullato));
                            if annullato {
                                self.stato(t("Fermato."));
                            } else {
                                self.stato(tf("{0}: errore", &[&lavoro.nome]));
                            }
                            if !(annullato && self.ferma_muto) {
                                self.mostra_errore(&lavoro.nome, p);
                            }
                        }
                    }
                    self.avviso_di_fine(&lavoro.nome, lavoro.inizio.elapsed());
                    let poi = poi.filter(|a| !self.resta_acceso || *a == AllaFine::Suona);
                    // `fine` puo' aver avviato il seguito del lavoro: la scelta passa a lui
                    if self.lavoro.is_some() {
                        self.alla_fine = poi;
                    } else {
                        self.in_uscita = poi.map(|a| (a, std::time::Instant::now()));
                    }
                    // `fine` puo' aver gia' avviato un altro lavoro con le SUE firme: quelle restano
                    if self.firme_al_via.as_ref().is_some_and(|(g, _)| *g == lavoro.generazione) {
                        self.firme_al_via = None;
                    }
                    return;
                }
            }
        }
    }

    // --- messaggi -------------------------------------------------------------------------------

    fn metti(&mut self, tipo: TipoDialogo, titolo: &str, testo: String, si: Option<Richiamo>) {
        let scheda = self.attiva;
        self.metti_per(scheda, tipo, titolo, testo, si);
    }

    fn metti_per(&mut self, scheda: usize, tipo: TipoDialogo, titolo: &str, testo: String, si: Option<Richiamo>) {
        annota(&format!("dialog {}: {titolo}: {testo}", nome_dialogo(tipo)));
        // lo stesso avviso di un lavoro automatico, mentre nessuno guarda, si legge una volta sola
        if solo_avviso(tipo) && self.dialoghi.iter().any(|d| d.tipo == tipo && d.titolo == titolo && d.testo == testo) {
            return;
        }
        self.dialoghi.push_back(Dialogo {
            tipo,
            titolo: titolo.to_string(),
            testo,
            risposta: String::new(),
            irreversibile: false,
            scheda: Some(scheda),
            si,
            si_testo: None,
            scelte: Vec::new(),
            si_scelta: None,
            annulla: None,
            segreto: false,
        });
        self.ctx.request_repaint();
    }

    /// L'ultima domanda fatta riguarda qualcosa che non si puo' annullare: parte da «No», cosi'
    /// un Invio di troppo non cancella niente.
    pub fn segna_irreversibile(&mut self) {
        if let Some(d) = self.dialoghi.back_mut() {
            d.irreversibile = true;
        }
    }

    /// `askyesno` per una sezione qualsiasi (la finestra stessa, per le preimpostazioni).
    pub fn chiedi_per(
        &mut self,
        scheda: usize,
        titolo: &str,
        testo: impl Into<String>,
        si: impl FnOnce(&mut dyn Scheda, &mut Finestra) + 'static,
    ) {
        self.metti_per(scheda, TipoDialogo::Domanda, titolo, testo.into(), Some(Box::new(si)));
    }

    /// `simpledialog.askstring` per una sezione qualsiasi: con OK, `ok(sezione, testo, finestra)`.
    pub fn chiedi_testo_per(
        &mut self,
        scheda: usize,
        titolo: &str,
        testo: impl Into<String>,
        iniziale: &str,
        ok: impl FnOnce(&mut dyn Scheda, String, &mut Finestra) + 'static,
    ) {
        self.dialoghi.push_back(Dialogo {
            tipo: TipoDialogo::Testo,
            titolo: titolo.to_string(),
            testo: testo.into(),
            risposta: iniziale.to_string(),
            irreversibile: false,
            scheda: Some(scheda),
            si: None,
            si_testo: Some(Box::new(ok)),
            scelte: Vec::new(),
            si_scelta: None,
            annulla: None,
            segreto: false,
        });
        self.ctx.request_repaint();
    }

    /// `simpledialog.askstring` della sezione che chiede: con OK, `ok(sezione, testo, finestra)`.
    pub fn chiedi_testo<S: Scheda>(
        &mut self,
        titolo: &str,
        testo: impl Into<String>,
        iniziale: &str,
        ok: impl FnOnce(&mut S, String, &mut Finestra) + 'static,
    ) {
        let scheda = self.attiva;
        self.chiedi_testo_per(scheda, titolo, testo, iniziale, move |s: &mut dyn Scheda, r, f| {
            if let Some(s) = come::<S>(s) {
                ok(s, r, f);
            }
        });
    }

    /// Come [`Finestra::chiedi_testo`] per una password o un segreto: il campo mostra pallini e
    /// il testo non passa da nessun registro.
    pub fn chiedi_segreto<S: Scheda>(&mut self, titolo: &str, testo: impl Into<String>, ok: impl FnOnce(&mut S, String, &mut Finestra) + 'static) {
        self.chiedi_testo::<S>(titolo, testo, "", ok);
        if let Some(d) = self.dialoghi.back_mut() {
            d.segreto = true;
        }
    }

    /// Il testo scritto nel dialogo in cima (dialoghi `Testo`).
    pub fn risposta_mut(&mut self) -> Option<&mut String> {
        self.dialoghi.front_mut().map(|d| &mut d.risposta)
    }

    /// `messagebox.showinfo`.
    pub fn avviso(&mut self, titolo: &str, testo: impl Into<String>) {
        self.metti(TipoDialogo::Info, titolo, testo.into(), None);
    }

    /// `messagebox.showwarning`.
    pub fn attenzione(&mut self, titolo: &str, testo: impl Into<String>) {
        self.metti(TipoDialogo::Avviso, titolo, testo.into(), None);
    }

    /// `messagebox.showerror`.
    pub fn errore(&mut self, titolo: &str, testo: impl Into<String>) {
        self.metti(TipoDialogo::Errore, titolo, testo.into(), None);
    }

    /// `messagebox.askyesno`: se la risposta e' «Sì», `si(sezione, finestra)` gira sulla sezione
    /// che ha fatto la domanda.
    pub fn chiedi<S: Scheda>(
        &mut self,
        titolo: &str,
        testo: impl Into<String>,
        si: impl FnOnce(&mut S, &mut Finestra) + 'static,
    ) {
        let richiamo: Richiamo = Box::new(move |s: &mut dyn Scheda, f: &mut Finestra| {
            if let Some(s) = come::<S>(s) {
                si(s, f);
            }
        });
        self.metti(TipoDialogo::Domanda, titolo, testo.into(), Some(richiamo));
    }

    /// Una domanda con più risposte: `fatto(sezione, posizione della scelta, finestra)`.
    /// «Annulla e chiudi» (o Esc) non chiama niente.
    pub fn scegli<S: Scheda>(
        &mut self,
        titolo: &str,
        testo: impl Into<String>,
        scelte: Vec<String>,
        fatto: impl FnOnce(&mut S, usize, &mut Finestra) + 'static,
    ) {
        self.metti(TipoDialogo::Scelta, titolo, testo.into(), None);
        if let Some(d) = self.dialoghi.back_mut() {
            d.scelte = scelte;
            d.si_scelta = Some(Box::new(move |s: &mut dyn Scheda, i, f: &mut Finestra| {
                if let Some(s) = come::<S>(s) {
                    fatto(s, i, f);
                }
            }));
        }
    }

    /// Chiude il dialogo `Scelta` in cima: `None` = annullato.
    pub fn rispondi_scelta(&mut self, scelta: Option<usize>) {
        let Some(d) = self.dialoghi.pop_front() else { return };
        annota(&format!("answer: {}", scelta.and_then(|i| d.scelte.get(i)).map_or("cancel", String::as_str)));
        if let (Some(i), Some(richiamo), Some(scheda)) = (scelta, d.si_scelta, d.scheda) {
            self.pendenti.push((scheda, Box::new(move |s: &mut dyn Scheda, f: &mut Finestra| richiamo(s, i, f))));
        }
    }

    /// Il messaggio in cima (quello che si vede), se c'e'.
    pub fn dialogo(&self) -> Option<&Dialogo> {
        self.dialoghi.front()
    }

    /// C'e' una domanda che aspetta. Un avviso no: puo' essere comparso da solo, e i lavori automatici non devono
    /// fermarsi finche' qualcuno non lo chiude.
    pub fn domanda_aperta(&self) -> bool {
        self.dialoghi.iter().any(|d| !solo_avviso(d.tipo))
    }

    /// Un lavoro automatico puo' partire. Non durante il conto alla rovescia di «alla fine spegni il computer»: un
    /// lavoro nuovo lo annullerebbe, e chi l'ha chiesto non c'e' piu' per accorgersene.
    pub fn libera_da_sola(&self) -> bool {
        !self.occupato() && !self.domanda_aperta() && self.in_uscita.is_none()
    }

    /// Tutti i messaggi che aspettano, in ordine.
    pub fn dialoghi(&self) -> impl Iterator<Item = &Dialogo> {
        self.dialoghi.iter()
    }

    /// Chiude il messaggio in cima: `si` = «Sì» / «OK».
    pub fn rispondi(&mut self, si: bool) {
        let Some(d) = self.dialoghi.pop_front() else { return };
        // il testo scritto in una domanda (nomi, password) non si segna mai
        annota(if si { "answer: yes" } else { "answer: no" });
        if si && let (Some(richiamo), Some(scheda)) = (d.si, d.scheda) {
            self.pendenti.push((scheda, richiamo));
        }
        if si && let (Some(ok), Some(scheda)) = (d.si_testo, d.scheda) {
            let risposta = d.risposta;
            self.pendenti.push((scheda, Box::new(move |s: &mut dyn Scheda, f: &mut Finestra| ok(s, risposta, f))));
        }
    }

    /// Esegue le risposte «Sì» in attesa sulle loro sezioni (lo chiama `app.rs`).
    pub(crate) fn esegui_pendenti(&mut self, schede: &mut [Box<dyn Scheda>]) {
        for (indice, richiamo) in std::mem::take(&mut self.pendenti) {
            let Some(s) = schede.get_mut(indice) else { continue };
            let precedente = self.attiva;
            self.attiva = indice;
            let s: &mut dyn Scheda = s.as_mut();
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| richiamo(s, self))) {
                self.mostra_errore("Master Organizer", Problema::Panico(testo_panico(p.as_ref())));
            }
            self.attiva = precedente;
        }
    }

    /// Un errore spiegato bene (`mostra_errore` di Python): annullato = «Fermato.», scelta da
    /// correggere = avviso semplice, file che manca o protetto = avviso con il percorso, il resto
    /// = errore con il tipo.
    pub fn mostra_errore(&mut self, titolo: &str, problema: impl Into<Problema>) {
        match problema.into() {
            Problema::Errore(Errore::Annullato) => self.avviso(titolo, t("Fermato.")),
            Problema::Errore(Errore::Valore(m) | Errore::PerOra(m)) => self.attenzione(titolo, m),
            Problema::Errore(Errore::Io(e)) => match e.kind() {
                std::io::ErrorKind::NotFound => self.attenzione(titolo, tf("Non trovato: {0}", &[&e])),
                std::io::ErrorKind::PermissionDenied => self.attenzione(
                    titolo,
                    tf("Accesso negato: {0}\nFile aperto in un altro programma o cartella protetta.", &[&e]),
                ),
                _ => self.errore(titolo, format!("OSError: {e}")),
            },
            Problema::Errore(Errore::Esecuzione(m)) => self.errore(titolo, format!("RuntimeError: {m}")),
            Problema::Panico(m) => self.errore(titolo, format!("panic: {m}")),
        }
    }
}

impl From<std::io::Error> for Problema {
    fn from(e: std::io::Error) -> Self {
        Problema::Errore(Errore::Io(e))
    }
}

// --- campi comuni delle sezioni ---------------------------------------------------------------

/// La finestra «scegli una cartella» del sistema (`filedialog.askdirectory`); `None` = annullata.
/// Nei collaudi mai la finestra vera: `p.innesta("finestra.scegli_cartella", Some(percorso))`.
pub fn scegli_cartella(iniziale: &str) -> Option<PathBuf> {
    if let Some(finta) = organizer_core::innesto!("finestra.scegli_cartella", Option<PathBuf>) {
        return finta;
    }
    if cfg!(test) {
        return None;
    }
    let mut d = rfd::FileDialog::new();
    if !iniziale.trim().is_empty() && Path::new(iniziale.trim()).is_dir() {
        d = d.set_directory(iniziale.trim());
    }
    d.pick_folder()
}

/// La cartella di un elemento trascinato: lei stessa, o quella che contiene il file.
pub fn cartella_trascinata(p: &Path) -> PathBuf {
    if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_else(|| p.to_path_buf()) }
}

/// Un campo cartella (`Scheda.campo_cartella` di Python): etichetta, testo, «Sfoglia...».
/// Accetta una cartella (o un file: vale la sua cartella) trascinata sul campo.
/// True se il valore e' cambiato.
pub fn campo_cartella(ui: &mut Ui, p: &Palette, etichetta: &str, valore: &mut String) -> bool {
    let mut cambiato = false;
    ui.horizontal(|ui| {
        let nome = if etichetta.is_empty() { None } else { Some(ui.label(etichetta).id) };
        let larghezza = (ui.available_width() - 110.0).max(120.0);
        let campo = ui.add(egui::TextEdit::singleline(valore).desired_width(larghezza));
        // lettori di schermo: il campo prende il nome dall'etichetta (o da «Cartella»)
        let campo = match nome {
            Some(id) => campo.labelled_by(id),
            None => {
                let testo = t("Cartella");
                campo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &testo));
                campo
            }
        };
        cambiato |= campo.changed();
        let lasciati = ui.input(|i| {
            let sopra = i.pointer.hover_pos().is_some_and(|pos| campo.rect.contains(pos));
            if sopra { i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).next() } else { None }
        });
        if let Some(lasciato) = lasciati {
            *valore = organizer_core::base::testo(&cartella_trascinata(&lasciato));
            cambiato = true;
        }
        if ui.add(crate::pulsanti::Pulsante::new(t("Sfoglia..."), p)).clicked()
            && let Some(c) = scegli_cartella(valore)
        {
            *valore = organizer_core::base::testo(&c);
            cambiato = true;
        }
    });
    cambiato
}

#[cfg(test)]
#[path = "prove/scheda.rs"]
mod prove;

/// Quanto manca, dai secondi passati e da quanto e' fatto. Solo dopo 15 secondi: prima la stima
/// salta troppo per dire qualcosa.
pub fn stima(passati: std::time::Duration, fatto: usize, totale: usize) -> Option<String> {
    let passati = passati.as_secs();
    if passati < 15 || fatto == 0 || fatto >= totale {
        return None;
    }
    let secondi = passati as f64 * (totale - fatto) as f64 / fatto as f64;
    let minuti = (secondi / 60.0).round() as u64;
    Some(match minuti {
        0 => t("manca meno di un minuto"),
        1..=59 => tf("mancano circa {0} min", &[&minuti]),
        _ => tf("mancano circa {0} h {1} min", &[&(minuti / 60), &(minuti % 60)]),
    })
}

/// Un lavoro si annuncia se e' durato almeno [`LAVORO_LUNGO`] e la finestra non e' in primo piano.
pub fn da_annunciare(durata: std::time::Duration, a_fuoco: bool) -> bool {
    durata >= LAVORO_LUNGO && !a_fuoco
}

/// Da quanto un lavoro e' «lungo».
pub const LAVORO_LUNGO: std::time::Duration = std::time::Duration::from_secs(20);

#[cfg(test)]
mod prove_stima {
    use super::stima;
    use std::time::Duration;

    #[test]
    fn quanto_manca() {
        let s = |passati, fatto| stima(Duration::from_secs(passati), fatto, 100);
        assert!(s(10, 50).is_none() && s(60, 0).is_none() && s(60, 100).is_none()); // troppo presto, fermo, finito
        assert!(s(600, 25).unwrap().contains("30")); // 10 minuti per un quarto: ne mancano 30
        assert!(s(1800, 25).unwrap().contains('1')); // 1 h 30
        assert!(s(20, 99).is_some());
    }
}
