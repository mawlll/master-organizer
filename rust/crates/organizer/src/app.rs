// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La finestra principale (classe `App` di organizer_file.pyw): menu a gruppi a sinistra, sezione
//! scelta a destra col suo titolo, barra di stato in basso (avanzamento, «Ferma», testo, tema,
//! informazioni). Titolo «Organizer <versione>», 1200x760, almeno 900x560.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use egui::{Align, Frame, Id, Layout, Margin, RichText, Ui};
use std::sync::mpsc;

use organizer_core::energia::{self, Azione};
use organizer_core::lingua::segna;
use organizer_core::versione::aggiorna::{self, Problema, Tipo};
use organizer_core::versione::{self, Risposta};
use organizer_core::{VERSIONE, ambiente, impostazioni, menu_esplora, processo, t, tf};
use serde_json::{Map, Value};

use crate::caratteri;
use crate::guide::{self, guida_di};
use crate::navigazione::{self, Navigazione, Voce};
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{AllaFine, Barra, Finestra, Richiesta, Scheda, TipoDialogo, testo_panico};
use crate::tema::{self, Tema};
use crate::vassoio::{self, Vassoio};

/// Dimensioni della finestra (`geometry("1200x760")`, `minsize(900, 560)`).
/// La chiave con cui una sezione chiede di aprire la ricerca rapida.
pub const APRI_RICERCA: &str = "organizer.apri_ricerca";
pub const DIMENSIONI: [f32; 2] = [1200.0, 760.0];
pub const DIMENSIONI_MINIME: [f32; 2] = [900.0, 560.0];

/// Il menu laterale: gruppi e voci (titolo della sezione, icona), come `App.GRUPPI_MENU`.
pub const GRUPPI_MENU: &[(&str, &[(&str, &str)])] = &[
    ("Panoramica", &[("Inizio", "hom")]),
    (
        "Strumenti file",
        &[
            ("Rinomina", "ren"),
            ("Duplicati", "dup"),
            ("Sposta e smista", "mov"),
            ("Sincronizza", "syn"),
            ("Backup", "bak"),
            ("Pulizia", "cln"),
            ("Integrità", "int"),
            ("Impronte", "imp"),
            ("Archivi", "arc"),
            ("Nomi problematici", "nom"),
            ("Cartella protetta", "key"),
        ],
    ),
    ("Controllo", &[("Confronto", "cmp"), ("Spazio", "spc"), ("Disco", "dsk"), ("Analisi", "ana"), ("Rapporto mensile", "rep")]),
    ("Automatico", &[("Osserva", "eye"), ("Scadenze", "hrg"), ("Aggiornamenti automatici", "agg"), ("Pianifica", "clk"), ("Clic e macro", "mac")]),
    ("Media", &[("Media", "med"), ("Tag", "tag"), ("Immagini", "img"), ("Converti video", "vid"), ("Converti audio", "aud"), ("PDF e fumetti", "pdf"), ("PDF ricercabili", "ocr"), ("Filigrana", "wat"), ("Libreria musicale", "mus")]),
    ("Export", &[("Posta", "bus"), ("Spotify", "ond"), ("File scaricati", "scr"), ("Servizi con API", "spi"), ("Altri servizi", "nuv")]),
    ("Videogiochi", &[("Giochi installati", "gio"), ("Giochi gratis", "fre"), ("Prestazioni nei giochi", "prz"), ("DLSS e FSR", "fsr"), ("Scatti nei giochi", "sct")]),
    (
        "Computer",
        &[
            ("Scheda del PC", "pcs"),
            ("Rete", "net"),
            ("Remoto", "tel"),
            ("Monitor hardware", "qua"),
            ("Widget", "wdg"),
            ("Salute dei dischi", "hrt"),
            ("Salva da un disco", "sal"),
            ("Driver e controller", "chp"),
            ("Recupera file", "rec"),
            ("Temporanei e cache", "brm"),
            ("Browser", "web"),
            ("Programmi all'avvio", "pwr"),
            ("File bloccati", "lck"),
            ("Trasloco PC", "box"),
            ("Sposta programmi", "spp"),
        ],
    ),
    ("Sistema", &[("Programmi", "app"), ("Programmi installati", "upd"), ("Registro", "reg"), ("Impostazioni", "set"), ("Informazioni", "inf")]),
];

// i testi qui sopra si traducono a video: segnati per chi controlla i cataloghi
const _GRUPPI: [&str; 10] = [
    organizer_core::lingua::segna("Panoramica"),
    organizer_core::lingua::segna("Inizio"),
    organizer_core::lingua::segna("Strumenti file"),
    organizer_core::lingua::segna("Controllo"),
    organizer_core::lingua::segna("Automatico"),
    organizer_core::lingua::segna("Media"),
    organizer_core::lingua::segna("Export"),
    organizer_core::lingua::segna("Videogiochi"),
    organizer_core::lingua::segna("Computer"),
    organizer_core::lingua::segna("Sistema"),
];

/// L'icona di una sezione nel menu.
pub fn icona_di(titolo: &str) -> Option<&'static str> {
    GRUPPI_MENU.iter().flat_map(|(_, voci)| voci.iter()).find(|(t, _)| *t == titolo).map(|(_, i)| *i)
}

/// Il gruppo di una sezione nel menu.
pub fn gruppo_di(titolo: &str) -> Option<&'static str> {
    GRUPPI_MENU.iter().find(|(_, voci)| voci.iter().any(|(t, _)| *t == titolo)).map(|(g, _)| *g)
}

/// «Informazioni e licenza» (`INFORMAZIONI` di Python, stessa chiave del catalogo).
pub const INFORMAZIONI: &str = concat!(
    "Master Organizer {0} - open source, licenza GPL-3.0-or-later (file LICENSE).\n",
    "Copyright (C) 2026 Master Organizer contributors. Scritto con Claude, di Anthropic.\n\n",
    "NESSUNA GARANZIA: fornito così com'è. Fai una copia dei file importanti e controlla l'anteprima.\n",
    "Usalo solo su file che hai diritto di gestire. L'uso è a tuo rischio: chi ha scritto il programma non risponde di danni, perdite di dati o dell'uso che ne fai.\n\n",
    "PRIVACY: niente account né telemetria. Va in rete quando lo chiedi: winget/apt/dnf/zypper/pacman per installare, ",
    "e per dati e copertine TMDB, MusicBrainz, Cover Art Archive, Open Library, AniList (ricevono il titolo ",
    "cercato e il tuo indirizzo IP). Da solo, a ogni avvio, legge dal sito di Master Organizer il numero ",
    "dell'ultima versione (il sito riceve il tuo indirizzo IP e la versione che usi); si spegne nelle ",
    "Impostazioni. Scarica e installa una versione nuova solo se rispondi Sì, dallo stesso sito, e solo se la firma digitale del file torna.\n\n",
    "This product uses the TMDB API but is not endorsed or certified by TMDB.\n",
    "Informativa completa: https://master-organizer.multiutility.space/privacy.html"
);

/// La parte sulla rete delle sezioni arrivate con la 0.16 (a parte: il testo sopra e' gia' tradotto).
pub const INFORMAZIONI_RETE: &str = organizer_core::lingua::segna("La prova della velocità (sezione Rete) parla con Speedtest di Ookla o, se scegli quella, con speed.cloudflare.com, che riceve il tuo indirizzo IP. Le lingue per i PDF ricercabili si scaricano da GitHub. Tutte e due solo dopo il tuo Sì.");

/// Da dove viene l'elenco dei giochi gratis (a parte: i testi sopra sono gia' tradotti).
pub const INFORMAZIONI_GRATIS: &str = organizer_core::lingua::segna("L'elenco della sezione «Giochi gratis» viene da Epic Games, Steam, IndieGala e GamerPower: ricevono il tuo indirizzo IP, e i primi due anche il tuo Paese. Solo quando lo chiedi, o ogni 6 ore se hai acceso gli avvisi dei giochi nuovi. «Riscatta» può chiedere a GamerPower la pagina del negozio.");

/// Quello che le sezioni dei videogiochi scaricano, e cosa chiedono dei giochi installati.
pub const INFORMAZIONI_GIOCHI: &str = organizer_core::lingua::segna("Stuttometer, OptiScaler e i file che gli servono, e ANR (non libero) se lo chiedi, si scaricano da GitHub, che riceve il tuo indirizzo IP. In «Giochi installati» il pulsante «Controlla online» chiede a Steam quali si giocano online: riceve il tuo indirizzo IP e i nomi dei giochi, non il tuo account. L'elenco degli anti-cheat arriva da GitHub. Solo dopo il tuo Sì.");

/// Il titolo della finestra.
pub fn titolo_finestra() -> String {
    format!("Master Organizer {VERSIONE}")
}

/// La finestra.
/// Un controllo di versione: nuova, nessuna, oppure sito non letto.
pub type Esito = Result<Option<Risposta>, ()>;

/// Il tempo per annullare prima di sospendere, spegnere o chiudere il programma.
fn attesa_uscita(a: AllaFine) -> std::time::Duration {
    std::time::Duration::from_secs(match a {
        AllaFine::Suona => 0,
        AllaFine::Chiudi => 10,
        AllaFine::Computer(_) => 60,
    })
}

/// A scheda video persa (vedi `ripresa`): cosa fare a questo passaggio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mossa {
    Aspetta,
    /// una copia nuova prende il posto di questa
    Riparti,
    Esci,
}

pub struct App {
    pub schede: Vec<Box<dyn Scheda>>,
    pub finestra: Finestra,
    pub menu: Navigazione,
    corrente: usize,
    /// Le sezioni che si sono rotte disegnandosi: il messaggio, finche' non si riscelgono.
    guasti: Vec<Option<String>>,
    primo_passaggio: bool,
    informazioni: bool,
    /// «Segnala un problema», quando e' aperto
    pub segnala: Option<crate::segnalazione::Modulo>,
    /// Prove vere: schermata da salvare (`ORGANIZER_SCHERMATA`), dopo qualche passaggio.
    schermata: Option<(PathBuf, u32)>,
    /// «Dimentica i valori ricordati»: la chiusura non li riscrive.
    pub dimenticati: bool,
    /// La versione nuova trovata sul sito (pulsante nella barra di stato).
    pub nuova: Option<Risposta>,
    versione_arriva: Option<mpsc::Receiver<(Esito, bool)>>,
    /// L'aggiornamento in corso: avanzamento e fine, dal filo che scarica e installa.
    aggiorna_arriva: Option<mpsc::Receiver<Avanzo>>,
    /// C'e' un lavoro in corso (scritto a ogni giro): l'aggiornamento aspetta a installare.
    occupata: std::sync::Arc<std::sync::atomic::AtomicBool>,
    versione_al_via: bool,
    /// Versione nuova trovata all'avvio: la domanda si fa appena la finestra e' in vista e libera.
    da_chiedere: bool,
    /// L'ultimo controllo fatto da solo; `None` = non ancora (nei collaudi mai).
    ultimo_controllo: Option<std::time::SystemTime>,
    /// La versione per cui si e' gia' chiesto: il ricontrollo non ripete la domanda.
    gia_chiesta: Option<String>,
    /// Le preimpostazioni della sezione mostrata e quella scelta.
    pub pre_voci: Vec<String>,
    pub pre_nome: String,
    /// Ctrl+K (Cmd+K sul Mac): la ricerca rapida delle sezioni, col testo scritto.
    pub ricerca: Option<String>,
    /// L'icona nell'area di notifica, se c'e'.
    vassoio: Option<Vassoio>,
    /// «il programma c'e'»: lo guarda il widget per sapere se avviarne uno
    presente: Option<std::fs::File>,
    /// La finestra era ridotta a icona al giro prima.
    era_ridotta: bool,
    nata: std::time::Instant,
    /// La finestra e' nascosta nell'area di notifica.
    nascosta: bool,
    /// «Esci» dall'icona: la chiusura non si trattiene piu'.
    esci_davvero: bool,
    /// Chiusura non chiesta da chi usa il PC («alla fine del lavoro»): niente domanda.
    senza_chiedere: bool,
    /// All'avvio col computer eframe mostra la finestra dopo il primo disegno: la si nasconde
    /// ancora per qualche passaggio.
    da_nascondere: u8,
    /// La scheda video si e' interrotta: non si disegna piu'.
    scheda_persa: bool,
    /// A scheda persa: la finestra si riapre appena non c'e' piu' niente in corso. Falso = resta
    /// nell'area di notifica finche' non la si chiede.
    da_riaprire: bool,
    /// Il lavoro che era in corso quando la scheda si e' interrotta.
    lavoro_interrotto: bool,
    /// Il conto alla rovescia per sospendere o spegnere, che a scheda persa non si vede, e' stato detto.
    uscita_detta: bool,
    /// Al giro prima c'era un lavoro in corso.
    era_occupata: bool,
    /// La finestra si e' gia' vista: riaprendola non si chiedono i permessi di amministratore, che la
    /// farebbero ripartire vuota.
    vista: bool,
    /// La cartella chiesta («Apri con Organizer») a scheda persa: la apre la copia nuova.
    cartella_chiesta: Option<PathBuf>,
    /// Si esce: lo scarico dell'aggiornamento si ferma.
    ferma_scarico: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Tanto testo passa al massimo alla copia nuova: deve stare in una finestrella.
const MESSAGGI_MASSIMI: usize = 1500;

fn testo_riaperta() -> String {
    t("La scheda video si è interrotta e la finestra si è riaperta da sola. Gli elenchi che erano sullo schermo vanno rifatti.")
}

/// A scheda persa la finestra non si vede: si dice con un avviso del sistema.
fn avvisa_fuori(testo: &str) {
    if !cfg!(test) {
        organizer_core::notifica::manda("Master Organizer", testo);
    }
}

/// Uscire a scheda persa con un lavoro in corso: la domanda la fa una finestra del sistema.
fn conferma_uscita() -> bool {
    cfg!(test)
        || rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("Master Organizer")
            .set_description(t("C'è un lavoro in corso: lo fermo e chiudo?"))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
}

/// La X della finestra: «chiudi», «vassoio» o «chiedi».
fn scelta_chiusura() -> String {
    if impostazioni_vere() { impostazioni::generale_testo("chiusura") } else { "chiudi".into() }
}

/// {sezione: valori} come lo vogliono `impostazioni` (lista in ordine).
fn in_lista(m: Map<String, Value>) -> Vec<(String, impostazioni::Valori)> {
    m.into_iter()
        .filter_map(|(k, v)| match v {
            Value::Object(o) => Some((k, o)),
            _ => None,
        })
        .collect()
}

/// Ogni quanto si ricontrolla la versione a programma aperto (owner 27/12/2026).
const RICONTROLLO: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// Si guarda l'orologio del sistema: `Instant` non avanza mentre il computer dorme.
pub fn da_ricontrollare(ultimo: std::time::SystemTime, ora: std::time::SystemTime) -> bool {
    ora.duration_since(ultimo).map_or(true, |passato| passato >= RICONTROLLO)
}

/// I collaudi senza cartella dati di prova non leggono ne' scrivono le impostazioni vere.
/// Le prime novita' della versione nuova per l'avviso (owner 19/12/2026); se sono di piu',
/// il link alla pagina della versione su GitHub. Vuoto se il sito non le manda.
pub fn testo_novita(r: &Risposta) -> String {
    let Some(n) = r.novita_per(organizer_core::lingua::attuale()) else { return String::new() };
    let mut testo = t("Novità:");
    testo.push('\n');
    for voce in &n.voci {
        testo.push_str("• ");
        testo.push_str(voce);
        testo.push('\n');
    }
    if n.totale > n.voci.len()
        && let Some(pagina) = versione::pagina_versione(&r.versione)
    {
        testo.push_str(&tf("…e altre {0}. Tutte le novità:\n{1}", &[&(n.totale - n.voci.len()), &pagina]));
        testo.push('\n');
    }
    testo.push('\n');
    testo
}

fn impostazioni_vere() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

impl App {
    /// Crea la finestra con queste sezioni; `cartella` = «Apri con Organizer» da una cartella.
    pub fn nuova(ctx: &egui::Context, schede: Vec<Box<dyn Scheda>>, cartella: Option<&Path>) -> App {
        caratteri::installa(ctx);
        tema::metti_aspetto(tema::leggi_aspetto(&ambiente::cartella_dati()));
        ctx.set_zoom_factor(tema::leggi_scala(&ambiente::cartella_dati()));
        let tema = tema::leggi_scelta(&ambiente::cartella_dati());
        tema::applica(ctx, tema);
        let finestra = Finestra::new(ctx.clone(), tema);
        let mut menu = Navigazione::new("Master Organizer", gruppi(&schede));
        menu.metti_chiusi(&tema::leggi_valore(&ambiente::cartella_dati(), "menu_chiusi"));
        let guasti = vec![None; schede.len()];
        let mut app = App {
            schede,
            finestra,
            menu,
            corrente: 0,
            guasti,
            primo_passaggio: true,
            informazioni: false,
            segnala: None,
            schermata: None,
            dimenticati: false,
            nuova: None,
            versione_arriva: None,
            aggiorna_arriva: None,
            occupata: std::sync::Arc::default(),
            versione_al_via: cfg!(test), // nei collaudi mai il sito vero
            da_chiedere: false,
            ultimo_controllo: None,
            gia_chiesta: None,
            pre_voci: Vec::new(),
            pre_nome: String::new(),
            ricerca: None,
            vassoio: None,
            presente: impostazioni_vere().then(crate::widget::programma_presente).flatten(),
            era_ridotta: false,
            nata: std::time::Instant::now(),
            nascosta: false,
            esci_davvero: false,
            senza_chiedere: false,
            da_nascondere: 0,
            scheda_persa: false,
            da_riaprire: false,
            lavoro_interrotto: false,
            uscita_detta: false,
            era_occupata: false,
            vista: true,
            cartella_chiesta: None,
            ferma_scarico: std::sync::Arc::default(),
        };
        // gli ultimi valori ricordati, PRIMA della cartella aperta (che vince su quella ricordata)
        if impostazioni_vere() && impostazioni::generale_si_no("ricorda") {
            let ultime: Map<String, Value> =
                impostazioni::ultime().into_iter().map(|(k, v)| (k, Value::Object(v))).collect();
            app.metti_tutte(&ultime, true);
        }
        // lingua cambiata: la voce in Esplora risorse la segue. Mai nei collaudi (lingua o dati
        // forzati dall'ambiente): riscriverebbero la voce vera dell'utente
        if !cfg!(test)
            && ambiente::variabile_piena("ORGANIZER_LINGUA").is_none()
            && ambiente::variabile_piena("ORGANIZER_DATI").is_none()
        {
            let _ = menu_esplora::aggiorna_testo(menu_esplora::BASE);
        }
        if let Some(c) = cartella {
            for s in &mut app.schede {
                s.apri_cartella(c);
            }
        }
        // di norma si parte dalla Home; «Apri con Organizer» da una cartella va dritto al primo strumento
        let posto = usize::from(cartella.is_some());
        if let Some(prima) = app.menu.chiavi().get(posto).copied() {
            app.scegli(prima);
        }
        if cfg!(any(test, feature = "diagnostica"))
            && let Some(p) = ambiente::variabile_piena("ORGANIZER_SCHERMATA")
        {
            app.schermata = Some((PathBuf::from(p), 0));
            // la sezione da fotografare (nome di salvataggio, es. «Disco»)
            if let Some(i) = ambiente::variabile_piena("ORGANIZER_SCHERMATA_SEZIONE").and_then(|s| app.indice_di(&s)) {
                app.scegli(i);
            }
        }
        app
    }

    /// Partenza all'accensione del computer (`--sistema`): riaccende le automazioni ricordate.
    /// Nessuna accesa e nessun widget = il programma se ne va subito; altrimenti resta nell'area di
    /// notifica, con la finestra nascosta (se l'icona non si puo' mettere, la finestra si apre).
    pub fn da_sistema(&mut self, ctx: &egui::Context) {
        for s in &mut self.schede {
            s.riaccendi_da_sistema(&mut self.finestra);
        }
        if !self.schede.iter().any(|s| s.automazione_attiva()) && !crate::widget::voluti() {
            // un avviso in coda (cartella non pronta) va letto: la finestra si apre
            if self.finestra.dialoghi().next().is_some() {
                self.mostra_finestra(ctx);
                return;
            }
            self.esci_davvero = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        match Vassoio::nuovo(ctx) {
            Some(v) => {
                self.vassoio = Some(v);
                // un avviso che nessuno vede terrebbe ferme tutte le automazioni
                if self.finestra.dialoghi().next().is_some() {
                    self.mostra_finestra(ctx);
                    return;
                }
                (self.nascosta, self.vista) = (true, false);
                self.da_nascondere = 5;
            }
            None => self.mostra_finestra(ctx),
        }
    }

    /// La finestra nell'area di notifica la chiede chi usa il PC. Partita da sola all'accensione non
    /// ha i permessi di amministratore: se li si vuole sempre, e' adesso che si chiedono.
    fn apri_finestra(&mut self, ctx: &egui::Context, cartella: Option<&Path>) {
        use organizer_core::admin;
        if self.scheda_persa {
            self.cartella_chiesta = cartella.map(Path::to_path_buf).or(self.cartella_chiesta.take());
            return self.mostra_finestra(ctx);
        }
        if !self.vista
            && impostazioni_vere()
            && !admin::e_admin()
            && self.libero()
            && !self.schede.iter().any(|s| s.si_perde_ripartendo())
            && std::env::current_exe().is_ok_and(|exe| admin::voluto(&exe))
            && crate::avvio::da_chiedere()
            && self.passa_ad_admin(ctx, cartella).is_ok()
        {
            return;
        }
        if let Some(c) = cartella {
            self.usa_cartella(c);
        }
        self.mostra_finestra(ctx);
    }

    fn mostra_finestra(&mut self, ctx: &egui::Context) {
        if self.scheda_persa {
            // questa finestra non si disegna piu': si apre quella della copia nuova. Il conto alla
            // rovescia non si vede: chi chiama il programma lo annulla
            self.finestra.in_uscita = None;
            self.finestra.conferma_chiusura(false);
            self.ferma_scarico.store(false, std::sync::atomic::Ordering::Relaxed);
            (self.da_riaprire, self.esci_davvero) = (true, false);
            return;
        }
        (self.nascosta, self.vista) = (false, true);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Uscire adesso lascerebbe qualcosa a meta': un lavoro della finestra, o un gioco che si comprime dal telefono.
    fn scrive(&self) -> bool {
        self.finestra.occupato() || organizer_core::giochi::comprimi::in_corso()
    }

    fn nascondi_finestra(&mut self, ctx: &egui::Context) {
        self.nascosta = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    /// L'icona nell'area di notifica: i suoi comandi, la finestra minimizzata che si nasconde,
    /// la chiusura che si trattiene finche' c'e' un'automazione accesa.
    fn giro_vassoio(&mut self, ctx: &egui::Context) {
        // «chiudi lo stesso»: si esce appena il lavoro fermato ha finito di scrivere
        if self.finestra.chiusura_confermata() && !self.scrive() {
            self.esci_davvero = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !vassoio::disponibile() {
            return;
        }
        match self.finestra.prendi_risposta_chiusura() {
            Some(0) => {
                if self.vassoio.is_none() {
                    self.vassoio = Vassoio::nuovo(ctx);
                }
                if self.vassoio.is_some() {
                    self.nascondi_finestra(ctx);
                } else {
                    self.finestra.attenzione("Master Organizer", t("Qui l'icona accanto all'orologio non si può mettere: la finestra resta aperta. Su GNOME serve l'estensione AppIndicator."));
                }
            }
            Some(_) => {
                self.esci_davvero = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
        let comandi = self.vassoio.as_ref().map(Vassoio::comandi).unwrap_or_default();
        for c in comandi {
            match c {
                vassoio::Comando::Apri => self.apri_finestra(ctx, None),
                vassoio::Comando::Esci => {
                    self.esci_davvero = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        let automazione = self.schede.iter().any(|s| s.automazione_attiva());
        let (minimizzata, chiusura) = ctx.input(|i| (i.viewport().minimized == Some(true), i.viewport().close_requested()));
        let voluto = impostazioni_vere() && impostazioni::generale_si_no("vassoio");
        // solo nel passaggio: riaperta dall'icona, per un momento risulta ancora ridotta
        let appena_ridotta = minimizzata && !self.era_ridotta;
        self.era_ridotta = minimizzata;
        let scelta = scelta_chiusura();
        // vale per questa richiesta soltanto
        let da_sola = chiusura && std::mem::take(&mut self.senza_chiedere);
        // con «chiedi» resta com'era: un'automazione accesa e l'icona voluta non fanno domande
        let nell_icona = chiusura
            && !self.esci_davvero
            && !self.finestra.chiusura_confermata()
            && ((scelta == "vassoio" && !da_sola) || (scelta != "chiudi" && automazione && (self.vassoio.is_some() || voluto)));
        if nell_icona && self.vassoio.is_none() {
            self.vassoio = Vassoio::nuovo(ctx);
        }
        if nell_icona && self.vassoio.is_some() {
            // la finestra si chiude ma il programma continua: va nell'area di notifica
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.nascondi_finestra(ctx);
        } else if chiusura && !self.finestra.chiusura_confermata() && self.scrive() {
            // chiudere adesso lascerebbe il lavoro a meta' (file spostati senza registro)
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.esci_davvero = false;
            self.mostra_finestra(ctx);
            self.finestra.chiedi_di_chiudere(self.corrente);
        } else if chiusura
            && scelta == "chiedi"
            && vassoio::nascondibile()
            && !self.esci_davvero
            && !da_sola
            && !self.finestra.chiusura_confermata()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.mostra_finestra(ctx);
            self.finestra.chiedi_cosa_chiudere(self.corrente);
        } else if appena_ridotta && voluto && !self.nascosta {
            if self.vassoio.is_none() {
                self.vassoio = Vassoio::nuovo(ctx);
            }
            if self.vassoio.is_some() {
                self.nascondi_finestra(ctx);
            }
        }
        if self.nascosta && self.da_nascondere > 0 {
            self.da_nascondere -= 1;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            ctx.request_repaint();
        }
    }

    // --- la scheda video si interrompe (vedi `ripresa`) ------------------------------------------

    /// Niente in corso che chiudendo si perderebbe: lavori (anche chiesti da un telefono),
    /// aggiornamento, conto alla rovescia.
    fn libero(&self) -> bool {
        !self.finestra.occupato()
            && self.aggiorna_arriva.is_none()
            && self.finestra.in_uscita.is_none()
            && organizer_core::remoto::lavori::vivi() == 0
    }

    pub(crate) fn stato_da_riprendere(&self) -> crate::ripresa::Stato {
        crate::ripresa::Stato {
            sezione: self.scheda_corrente().map(|s| s.sezione().to_string()).unwrap_or_default(),
            osserva: self.schede.iter().any(|s| s.sezione() == "Osserva" && s.automazione_attiva()),
            remoto: self.schede.iter().any(|s| s.sezione() == "Remoto" && s.si_perde_ripartendo()),
            scatti: self.schede.iter().any(|s| s.sezione() == "Scatti" && s.si_perde_ripartendo()),
            ..Default::default()
        }
    }

    fn osserva(&mut self) -> Option<&mut crate::sezioni::osserva::Osserva> {
        self.schede.iter_mut().find_map(|s| crate::scheda::come(s.as_mut()))
    }

    /// Per la copia che prende il posto di questa: anche i messaggi non letti e quello che sa
    /// «Osserva» (i file possono essere tanti: non a ogni giro).
    fn stato_completo(&mut self) -> crate::ripresa::Stato {
        let visti = self.osserva().map(|o| o.visti());
        let cartella = self.cartella_chiesta.as_ref().map(|c| c.display().to_string()).unwrap_or_default();
        crate::ripresa::Stato { visti, cartella, messaggi: self.messaggi_da_leggere(), ..self.stato_da_riprendere() }
    }

    /// I messaggi che nessuno ha ancora letto (non le domande), senza ripetere quello di [`riprendi`](Self::riprendi).
    fn messaggi_da_leggere(&self) -> String {
        let riaperta = testo_riaperta();
        let da_leggere = self.finestra.dialoghi().filter(|d| matches!(d.tipo, TipoDialogo::Info | TipoDialogo::Avviso | TipoDialogo::Errore));
        let testi: Vec<String> = da_leggere
            .map(|d| {
                let testo = d.testo.strip_prefix(&riaperta).unwrap_or(&d.testo).trim();
                if testo.is_empty() || d.titolo == "Master Organizer" { testo.to_string() } else { format!("{}: {testo}", d.titolo) }
            })
            .filter(|s| !s.is_empty())
            .collect();
        testi.join("\n\n").chars().take(MESSAGGI_MASSIMI).collect()
    }

    /// Da adesso non si disegna piu' niente. Niente in corso: si riparte subito. Altrimenti il
    /// programma continua nell'area di notifica e lo si dice.
    pub fn perdi_scheda(&mut self, ctx: &egui::Context) {
        self.scheda_persa = true;
        self.lavoro_interrotto = self.finestra.occupato();
        if self.nascosta {
            return; // nessuno la guarda: si riparte quando la si chiede
        }
        self.da_riaprire = !self.schede.iter().any(|s| s.si_perde_ripartendo());
        if self.da_riaprire && self.libero() {
            return;
        }
        if self.vassoio.is_none() && !cfg!(test) && vassoio::disponibile() {
            self.vassoio = Vassoio::nuovo(ctx);
        }
        // senza icona non ci sarebbe modo di richiamarla
        self.da_riaprire |= self.vassoio.is_none();
        self.nascondi_finestra(ctx);
        self.avvisa_scheda_persa();
    }

    /// Ce ne si accorge a fine giro. `lavorava` = c'era un lavoro prima: se e' finito proprio adesso
    /// l'esito si dice lo stesso. Un «Esci» letto in questo giro, con un lavoro in corso, si richiede
    /// al passaggio dopo ([`mossa`](Self::mossa)), che sa fermarlo.
    fn persa_nel_giro(&mut self, ctx: &egui::Context, lavorava: bool) {
        self.perdi_scheda(ctx);
        self.lavoro_interrotto |= lavorava;
        if self.finestra.occupato() {
            self.esci_davvero = false;
        }
    }

    fn avvisa_scheda_persa(&self) {
        let mut testo = if self.da_riaprire {
            t("La scheda video si è interrotta: il lavoro continua e la finestra si riapre appena finisce.")
        } else {
            t("La scheda video si è interrotta: il programma continua accanto all'orologio. Clic sull'icona per riaprire la finestra.")
        };
        for s in self.schede.iter().filter(|s| s.si_perde_ripartendo()) {
            let cosa = if s.sezione() == "Scatti" { segna("Riaprendola, la registrazione degli scatti si ferma.") } else { segna("Riaprendola, il Remoto si spegne.") };
            testo = format!("{testo} {}", t(cosa));
        }
        avvisa_fuori(&testo);
    }

    /// Un passaggio a scheda persa, al posto di quello dell'area di notifica: le domande della
    /// finestra non si vedrebbero.
    fn giro_scheda_persa(&mut self, ctx: &egui::Context) -> Mossa {
        let (mut apri, mut esci) = (false, false);
        for c in self.vassoio.as_ref().map(Vassoio::comandi).unwrap_or_default() {
            match c {
                vassoio::Comando::Apri => apri = true,
                vassoio::Comando::Esci => esci = true,
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            esci = true;
        }
        self.mossa(ctx, apri, esci)
    }

    /// Cosa fare; `apri`, `esci` = chiesti adesso (icona, chiusura della finestra).
    fn mossa(&mut self, ctx: &egui::Context, apri: bool, esci: bool) -> Mossa {
        if apri {
            self.mostra_finestra(ctx);
        }
        if esci {
            self.finestra.in_uscita = None;
        }
        if esci && !self.esci_davvero {
            self.esci_davvero = !self.scrive() || conferma_uscita();
            if self.esci_davvero {
                // un lavoro fermato cosi' non ne avvia altri, e lo scarico dell'aggiornamento si ferma
                self.finestra.conferma_chiusura(true);
                self.finestra.ferma();
                organizer_core::remoto::lavori::ferma_giochi();
                self.ferma_scarico.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        match self.finestra.in_uscita {
            Some((AllaFine::Computer(a), _)) if !self.uscita_detta => {
                self.uscita_detta = true;
                let secondi = attesa_uscita(AllaFine::Computer(a)).as_secs();
                let mut testo = match a {
                    Azione::Sospendi => tf("Il computer si sospende tra {0} secondi.", &[&secondi]),
                    Azione::Spegni => tf("Il computer si spegne tra {0} secondi.", &[&secondi]),
                };
                if self.vassoio.is_some() {
                    testo = format!("{testo} {}", t("Clic sull'icona accanto all'orologio per annullare."));
                }
                avvisa_fuori(&testo);
            }
            Some(_) => {}
            None => self.uscita_detta = false,
        }
        let in_corso = self.scrive() || self.aggiorna_arriva.is_some();
        if (self.esci_davvero || self.finestra.chiusura_confermata()) && !in_corso {
            return Mossa::Esci;
        }
        if self.da_riaprire && self.libero() {
            return Mossa::Riparti;
        }
        if apri {
            self.avvisa_scheda_persa(); // si aspetta ancora: lo si dice
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.libero() { 1000 } else { 250 }));
        Mossa::Aspetta
    }

    /// Questa copia se ne va, e con `riparti` ne parte una nuova. Non passa dalla chiusura di eframe:
    /// disfare la grafica di una scheda persa va in panico.
    fn lascia(&mut self, riparti: bool) -> ! {
        let scatti = self.stato_da_riprendere().scatti; // chiudendo si ferma
        self.chiudi();
        self.vassoio = None;
        self.presente = None;
        if riparti {
            let lavoro = if self.lavoro_interrotto { self.finestra.testo_stato().to_string() } else { String::new() };
            crate::ripresa::riparti_o_avvisa(&crate::ripresa::Stato { lavoro, scatti, scheda: true, ..self.stato_completo() });
        } else {
            crate::diario::chiudi();
        }
        std::process::exit(0)
    }

    /// Prende il posto di una copia appena uscita: la sua sezione, «Osserva» se era acceso, e se era
    /// per la scheda video lo si dice.
    pub fn riprendi(&mut self, prima: &crate::ripresa::Stato) {
        if let Some(i) = self.indice_di(&prima.sezione) {
            self.scegli(i);
        }
        if prima.osserva {
            for s in &mut self.schede {
                s.riaccendi_da_sistema(&mut self.finestra);
            }
            if let (Some(visti), Some(o)) = (&prima.visti, self.osserva()) {
                o.continua_da(visti);
            }
        }
        if !prima.cartella.is_empty() {
            self.usa_cartella(Path::new(&prima.cartella));
        }
        if !prima.scheda {
            if !prima.messaggi.is_empty() {
                self.finestra.avviso("Master Organizer", prima.messaggi.clone());
            }
            return;
        }
        let mut testo = testo_riaperta();
        if !prima.lavoro.is_empty() {
            testo.push_str("\n\n");
            testo.push_str(&tf("Il lavoro in corso è finito prima di riaprire: {0}", &[&prima.lavoro]));
        }
        if prima.remoto {
            testo.push_str("\n\n");
            testo.push_str(&t("Il Remoto era acceso e adesso è spento: riaccendilo dalla sua sezione."));
        }
        if prima.scatti {
            testo.push_str("\n\n");
            testo.push_str(&t("La registrazione degli scatti si è fermata: riavviala dalla sua sezione."));
        }
        if !prima.messaggi.is_empty() {
            testo.push_str("\n\n");
            testo.push_str(&prima.messaggi);
        }
        self.finestra.avviso("Master Organizer", testo);
    }

    /// L'indice della sezione mostrata.
    pub fn corrente(&self) -> usize {
        self.corrente
    }

    /// La sezione mostrata.
    pub fn scheda_corrente(&self) -> Option<&dyn Scheda> {
        self.schede.get(self.corrente).map(|s| s.as_ref())
    }

    /// L'indice della sezione con quel nome di salvataggio («Sposta»).
    pub fn indice_di(&self, sezione: &str) -> Option<usize> {
        self.schede.iter().position(|s| s.sezione() == sezione)
    }

    /// Mostra la sezione `indice` (scelta dal menu).
    pub fn scegli(&mut self, indice: usize) {
        if indice >= self.schede.len() {
            return;
        }
        self.corrente = indice;
        self.menu.corrente = Some(indice);
        crate::diario::annota(&format!("section: {}", self.schede.get(indice).map_or("", |s| s.titolo())));
        if let Some(g) = self.guasti.get_mut(indice) {
            *g = None; // riscelta: si riprova a disegnarla
        }
        self.finestra.metti_attiva(indice);
        if let Some(s) = self.schede.get_mut(indice) {
            let s: &mut dyn Scheda = s.as_mut();
            let finestra = &mut self.finestra;
            if let Err(p) = catch_unwind(AssertUnwindSafe(|| s.mostrata(finestra))) {
                self.finestra.mostra_errore("Master Organizer", crate::scheda::Problema::Panico(testo_panico(p.as_ref())));
            }
        }
        self.elenca_preimpostate(None);
    }

    // --- impostazioni salvate -------------------------------------------------------------------

    /// Rilegge le preimpostazioni della sezione mostrata (`_elenca_preimpostate`).
    pub fn elenca_preimpostate(&mut self, scegli: Option<String>) {
        let Some(s) = self.schede.get(self.corrente) else { return };
        self.pre_voci = impostazioni::preimpostate(s.sezione()).into_iter().map(|(n, _)| n).collect();
        if let Some(n) = scegli {
            self.pre_nome = n;
        }
        if !self.pre_voci.contains(&self.pre_nome) {
            self.pre_nome.clear();
        }
    }

    /// Una voce scelta nel menu delle preimpostazioni si applica subito.
    pub fn applica_preimpostata(&mut self) {
        let i = self.corrente;
        let Some(s) = self.schede.get_mut(i) else { return };
        let v = impostazioni::preimpostate(s.sezione()).into_iter().find(|(n, _)| *n == self.pre_nome);
        if let Some((nome, v)) = v.filter(|(_, v)| !v.is_empty()) {
            s.metti_valori(&v, false);
            self.finestra.stato(tf("Preimpostazione «{0}» applicata.", &[&nome]));
        }
    }

    /// «Salva...»: nome chiesto, conferma se esiste gia'.
    pub fn salva_preimpostata(&mut self) {
        let iniziale = self.pre_nome.clone();
        self.finestra.chiedi_testo_per(
            self.corrente,
            &t("Preimpostazione"),
            t("Nome per i valori di questa sezione:"),
            &iniziale,
            |s, nome, f| {
                if nome.is_empty() {
                    return;
                }
                let nome = match impostazioni::nome_valido(&nome) {
                    Ok(n) => n,
                    Err(e) => return f.mostra_errore(&t("Preimpostazione"), e),
                };
                let sezione = s.sezione();
                let esiste = impostazioni::preimpostate(sezione).iter().any(|(n, _)| *n == nome);
                let domanda = tf("«{0}» esiste: sostituirla?", &[&nome]);
                let salva = move |s: &mut dyn Scheda, f: &mut Finestra| match impostazioni::salva_preimpostata(
                    sezione,
                    &nome,
                    &s.valori(false),
                ) {
                    Ok(()) => {
                        f.stato(tf("Preimpostazione «{0}» salvata.", &[&nome]));
                        f.all_app(Richiesta::ElencaPreimpostate(Some(nome)));
                    }
                    Err(e) => f.mostra_errore(&t("Preimpostazione"), e),
                };
                if esiste {
                    let qui = f.attiva();
                    f.chiedi_per(qui, &t("Preimpostazione"), domanda, salva);
                } else {
                    salva(s, f);
                }
            },
        );
    }

    /// «Togli» la preimpostazione scelta, dopo la conferma.
    pub fn togli_preimpostata(&mut self) {
        let nome = self.pre_nome.clone();
        if nome.is_empty() {
            return;
        }
        let domanda = tf("Togliere «{0}»?", &[&nome]);
        self.finestra.chiedi_per(self.corrente, &t("Preimpostazione"), domanda, move |s, f| {
            if let Err(e) = impostazioni::togli_preimpostata(s.sezione(), &nome) {
                f.mostra_errore(&t("Preimpostazione"), e);
            }
            f.all_app(Richiesta::ElencaPreimpostate(None));
        });
    }

    /// Una copia coi permessi di amministratore prende il posto di questa (Windows chiede la
    /// conferma). Errore = non dato: questa resta com'era.
    fn passa_ad_admin(&mut self, ctx: &egui::Context, cartella: Option<&Path>) -> organizer_core::Esito<()> {
        let exe = std::env::current_exe()?;
        let mut stato = self.stato_completo();
        if cartella.is_some() && stato.sezione == "Home" {
            stato.sezione.clear(); // su una cartella si apre il primo strumento, non la Home
        }
        let _ = crate::ripresa::lascia(&stato);
        self.cedi_il_posto();
        if let Err(e) = organizer_core::admin::avvia_come_admin(&exe, &crate::avvio::argomenti_admin(cartella)) {
            crate::ripresa::dimentica();
            self.riprendi_il_posto();
            return Err(e);
        }
        self.esci_davvero = true; // anche con «Osserva» accesa: niente area di notifica
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        Ok(())
    }

    /// «Avvia come amministratore»: con lavoro in corso aspetta; altrimenti lo si ricorda e parte la
    /// copia col consenso di Windows. Se non e' dato non cambia niente.
    fn riavvia_admin(&mut self, ctx: &egui::Context) {
        use organizer_core::admin;
        let titolo = t("Avvia come amministratore");
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => return self.finestra.errore(&titolo, e.to_string()),
        };
        if admin::e_admin() {
            match admin::ricorda(&exe, true) {
                Ok(()) => self.finestra.stato(t("Da ora il programma parte sempre come amministratore.")),
                Err(e) => self.finestra.mostra_errore(&titolo, e),
            }
            return;
        }
        if self.scrive() {
            return self.finestra.avviso(&titolo, t("C'è un lavoro in corso: aspetta che finisca e riprova."));
        }
        // prima la scelta: se non si puo' salvare, non parte niente e non si chiude niente
        let prima = admin::voluto(&exe);
        if let Err(e) = admin::ricorda(&exe, true) {
            return self.finestra.mostra_errore(&titolo, e);
        }
        if let Err(e) = self.passa_ad_admin(ctx, None) {
            // Windows ha negato il permesso o la copia non e' partita: la scelta torna com'era
            let _ = admin::ricorda(&exe, prima);
            self.finestra.mostra_errore(&titolo, e);
        }
    }

    /// «Torna senza permessi admin»: toglie la scelta «sempre come amministratore», riparte una copia
    /// coi permessi normali (via Esplora risorse) e questa si chiude. Se la scelta non si toglie non si chiude.
    fn senza_admin(&mut self, ctx: &egui::Context) {
        use organizer_core::admin;
        let titolo = t("Torna senza permessi admin");
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => return self.finestra.errore(&titolo, e.to_string()),
        };
        if self.scrive() {
            return self.finestra.avviso(&titolo, t("C'è un lavoro in corso: aspetta che finisca e riprova."));
        }
        if let Err(e) = admin::ricorda(&exe, false) {
            return self.finestra.mostra_errore(&titolo, e);
        }
        let _ = crate::ripresa::lascia(&self.stato_completo());
        self.cedi_il_posto();
        if let Err(e) = admin::avvia_senza_admin(&exe) {
            crate::ripresa::dimentica();
            self.riprendi_il_posto();
            return self.finestra.mostra_errore(&titolo, e);
        }
        self.esci_davvero = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Le richieste delle sezioni alla finestra intera.
    fn esegui_richieste(&mut self, ctx: &egui::Context) {
        for r in self.finestra.prendi_richieste() {
            match r {
                Richiesta::MettiTutte(v) => self.metti_tutte(&v, false),
                Richiesta::SalvaProfilo(nome) => {
                    let tutte = in_lista(self.tutte_le_sezioni(false));
                    match impostazioni::salva_profilo(&nome, &tutte) {
                        Ok(()) => self.finestra.stato(tf("Profilo «{0}» salvato.", &[&nome])),
                        Err(e) => self.finestra.mostra_errore(&t("Profilo"), e),
                    }
                }
                Richiesta::Dimenticati => self.dimenticati = true,
                Richiesta::ControllaVersione => self.controlla_versione(true),
                Richiesta::Aggiorna => self.avvia_aggiornamento(),
                Richiesta::ElencaPreimpostate(n) => self.elenca_preimpostate(n),
                Richiesta::Vai(titolo) => {
                    if let Some(i) = self.schede.iter().position(|s| s.titolo() == titolo) {
                        self.scegli(i);
                    }
                }
                Richiesta::Aspetto(nome) => self.cambia_aspetto(&nome),
                Richiesta::RiavviaAdmin => self.riavvia_admin(ctx),
                Richiesta::SenzaAdmin => self.senza_admin(ctx),
                // a scheda persa la finestra e' nascosta apposta: non si disegna piu'
                Richiesta::Mostra => {
                    if !self.scheda_persa {
                        self.mostra_finestra(ctx);
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
                    }
                }
                Richiesta::RileggiAutomatici => {
                    if let Some(s) = self.schede.iter_mut().find_map(|s| crate::scheda::come::<crate::sezioni::aggiornamenti_auto::AggiornamentiAuto>(s.as_mut())) {
                        s.rileggi();
                    }
                }
            }
        }
    }

    /// Il programma si chiude: ogni sezione ferma quello che ha lasciato in corso, e i campi si ricordano.
    pub fn chiudi(&mut self) {
        for s in &mut self.schede {
            // l'errore di una sezione non deve impedire di chiudere
            let _ = catch_unwind(AssertUnwindSafe(|| s.alla_chiusura()));
        }
        self.ricorda();
    }

    /// Ricorda i campi di ogni sezione (se scelto nelle Impostazioni). Non ricordare non deve impedire di
    /// chiudere.
    fn ricorda(&mut self) {
        if impostazioni_vere() && impostazioni::generale_si_no("ricorda") && !self.dimenticati {
            let _ = impostazioni::salva_ultime(&in_lista(self.tutte_le_sezioni(true)));
        }
    }

    // --- avviso di versione nuova ---------------------------------------------------------------

    /// Una lettura dal sito in un filo a parte (`forza` = «Cerca aggiornamento»).
    pub fn controlla_versione(&mut self, forza: bool) {
        // quello chiesto a mano prende il posto di quello in corso, che altrimenti non darebbe risposta
        if self.versione_arriva.is_some() && !forza {
            return;
        }
        let (manda, ricevi) = mpsc::channel();
        let ctx = self.finestra.ctx().clone();
        let filo = std::thread::Builder::new().name("organizer: versione".into()).spawn(move || {
            let r: Esito = if forza {
                catch_unwind(|| versione::controlla_esito(VERSIONE)).unwrap_or(Err(()))
            } else {
                Ok(catch_unwind(|| versione::controlla(VERSIONE, false)).ok().flatten())
            };
            let _ = manda.send((r, forza));
            ctx.request_repaint();
        });
        if filo.is_ok() {
            self.versione_arriva = Some(ricevi);
        }
    }

    fn versione(&mut self, ctx: &egui::Context) {
        self.aggiornamento(ctx);
        if !self.versione_al_via
            // a finestra nascosta il tempo di egui resta fermo: si guarda l'orologio
            && (ctx.input(|i| i.time) >= 4.0 || (self.nascosta && self.nata.elapsed().as_secs() >= 4))
        {
            self.versione_al_via = true;
            // avanzi di un aggiornamento passato (l'exe «.old» di Windows, i file scaricati)
            let _ = std::thread::Builder::new().name("organizer: pulizia aggiornamento".into()).spawn(aggiorna::pulisci);
            self.ultimo_controllo = Some(std::time::SystemTime::now());
            self.controlla_versione(false);
        } else if !self.versione_al_via {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        // chi resta aperto (o nell'area di notifica) non deve aspettare il prossimo avvio
        if let Some(ultimo) = self.ultimo_controllo {
            let ora = std::time::SystemTime::now();
            if da_ricontrollare(ultimo, ora) {
                self.ultimo_controllo = Some(ora);
                self.controlla_versione(false);
            }
            ctx.request_repaint_after(RICONTROLLO);
        }
        if self.da_chiedere && self.aggiorna_arriva.is_none() && !self.nascosta && !self.finestra.occupato() && self.finestra.dialogo().is_none() {
            self.da_chiedere = false;
            self.mostra_versione();
        }
        let Some(ricevi) = &self.versione_arriva else { return };
        match ricevi.try_recv() {
            Ok((r, forza)) => {
                self.versione_arriva = None;
                self.versione_trovata(r, forza);
            }
            Err(mpsc::TryRecvError::Disconnected) => self.versione_arriva = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    /// Il risultato del controllo (`_versione_trovata`).
    pub fn versione_trovata(&mut self, r: Esito, forza: bool) {
        if forza {
            self.finestra.esito_versione = Some(match &r {
                Ok(Some(r)) => tf("Versione {0} disponibile", &[&r.versione]),
                Ok(None) => tf("Hai l'ultima versione ({0}).", &[&VERSIONE]),
                Err(()) => t("Non ho potuto controllare: sito non raggiungibile."),
            });
        }
        match r {
            Ok(None) | Err(()) => {
                if forza && let Some(testo) = self.finestra.esito_versione.clone() {
                    self.finestra.avviso("Master Organizer", testo);
                }
            }
            Ok(Some(r)) => {
                self.nuova = Some(r);
                if forza {
                    self.da_chiedere = false;
                    self.mostra_versione();
                } else {
                    // trovata da solo: si chiede una volta per versione, il pulsante in basso resta
                    let versione = self.nuova.as_ref().map(|r| r.versione.clone());
                    self.da_chiedere = self.gia_chiesta != versione;
                    self.finestra.ctx().request_repaint();
                }
            }
        }
    }

    /// Il pulsante «Versione ... disponibile»: impronta e pagina da aprire, niente scaricato.
    pub fn mostra_versione(&mut self) {
        self.da_chiedere = false; // chiesta adesso (anche dal pulsante): mai una seconda volta
        let Some(r) = &self.nuova else { return };
        self.gia_chiesta = Some(r.versione.clone());
        let mut testo = tf("È uscita la versione {0} (hai la {1}).\n\n", &[&r.versione, &VERSIONE]);
        testo.push_str(&testo_novita(r));
        if let Some(tipo) = aggiorna::previsto(r) {
            // questa installazione sa aggiornarsi da sola: si chiede, e il file e' controllato con la firma
            testo.push_str(&t("Scaricarla e installarla adesso?\nPrima di aprirla controllo la firma del file: se non torna, lo cancello."));
            testo.push_str("\n\n");
            testo.push_str(&match tipo {
                Tipo::WindowsSetup => t("Organizer si chiude, si aggiorna e si riapre da solo."),
                Tipo::WindowsPortatile | Tipo::AppImage | Tipo::LinuxBinario => t("Organizer sostituisce il suo file e si riapre da solo."),
                Tipo::Deb | Tipo::Arch | Tipo::Rpm => t("Il sistema chiede la password per installare il pacchetto."),
                Tipo::MacArm64 | Tipo::MacX86_64 => t("L'app in Applicazioni viene sostituita e Organizer si riapre."),
            });
            self.finestra.chiedi_per(self.corrente, "Master Organizer", testo, |_, f| f.all_app(Richiesta::Aggiorna));
            return;
        }
        if let Some(sha) = r.sha256.get(versione::chiave_sistema()) {
            testo.push_str(&tf("Impronta SHA-256 del file:\n{0}\n\n", &[sha]));
        }
        testo.push_str(&t("Aprire la pagina per scaricarla?\nQuesta installazione non si aggiorna da sola."));
        self.finestra.chiedi_per(self.corrente, "Master Organizer", testo, |_, f| {
            if let Err(e) = processo::apri(Path::new(versione::PAGINA)) {
                f.errore("Master Organizer", e.to_string());
            }
        });
    }

    /// «Si'» all'aggiornamento: in un filo scarica, controlla la firma e installa. Chi chiama
    /// (`aggiornamento`) segue l'avanzamento e, a fine lavoro, chiude questo programma.
    pub fn avvia_aggiornamento(&mut self) {
        if self.aggiorna_arriva.is_some() {
            return;
        }
        let Some(r) = self.nuova.clone() else { return };
        let Some(tipo) = aggiorna::previsto(&r) else { return };
        let (manda, ricevi) = mpsc::channel();
        let ctx = self.finestra.ctx().clone();
        let occupata = self.occupata.clone();
        let ferma = self.ferma_scarico.clone();
        ferma.store(false, std::sync::atomic::Ordering::Relaxed);
        let filo = std::thread::Builder::new().name("organizer: aggiornamento".into()).spawn(move || {
            let mut ultimo = u64::MAX;
            let esito = catch_unwind(AssertUnwindSafe(|| {
                let (file, sha) = aggiorna::scarica(&r, tipo, &mut |fatti, totale| {
                    let per_cento = totale.filter(|t| *t > 0).map_or(0, |t| fatti.saturating_mul(100) / t);
                    if per_cento != ultimo {
                        ultimo = per_cento;
                        let _ = manda.send(Avanzo::Scarico(per_cento));
                        ctx.request_repaint();
                    }
                    !ferma.load(std::sync::atomic::Ordering::Relaxed)
                })?;
                // un lavoro partito durante lo scarico: si installa quando ha finito, altrimenti
                // la chiusura lo lascerebbe a meta' (o il programma vecchio resterebbe aperto)
                while occupata.load(std::sync::atomic::Ordering::Relaxed) && !ferma.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    ctx.request_repaint();
                }
                if ferma.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(Problema::Fermato); // chi esce non si ritrova il programma aggiornato e riaperto
                }
                // da qui e' un lavoro da non lasciare a meta', anche a scheda video persa
                let _conto = crate::ripresa::InCorso::nuovo();
                let _ = manda.send(Avanzo::Installo);
                ctx.request_repaint();
                // i widget girano dallo stesso exe: se restano aperti, il secondo aggiornamento
                // non riesce a togliere la copia vecchia
                if crate::widget::chiudi_tutti() {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                }
                aggiorna::installa(tipo, &file, &sha)
            }))
            .unwrap_or_else(|_| Err(Problema::File("panic".into())));
            let _ = manda.send(Avanzo::Fine(esito));
            ctx.request_repaint();
        });
        if filo.is_ok() {
            self.aggiorna_arriva = Some(ricevi);
            self.finestra.stato(tf("Scarico l'aggiornamento: {0}%", &[&0]));
        }
    }

    /// Segue l'aggiornamento: percentuale nella barra di stato; a fine lavoro chiude il programma
    /// (quello nuovo e' gia' partito, o parte l'installatore) oppure dice cosa non e' andato.
    fn aggiornamento(&mut self, ctx: &egui::Context) {
        self.occupata.store(self.scrive(), std::sync::atomic::Ordering::Relaxed);
        let Some(ricevi) = &self.aggiorna_arriva else { return };
        let mut fine = None;
        while let Ok(a) = ricevi.try_recv() {
            match a {
                Avanzo::Scarico(p) => self.finestra.stato(tf("Scarico l'aggiornamento: {0}%", &[&p])),
                Avanzo::Installo => self.finestra.stato(t("Installo l'aggiornamento...")),
                Avanzo::Fine(e) => fine = Some(e),
            }
        }
        let Some(esito) = fine else { return };
        self.aggiorna_arriva = None;
        if esito.is_err() {
            // i widget chiusi per liberare l'eseguibile tornano: il programma resta aperto
            crate::widget::riapri();
        }
        match esito {
            Ok(()) => {
                self.finestra.stato(t("Aggiornamento installato: chiudo."));
                self.esci_davvero = true; // anche con «Osserva» accesa: niente area di notifica
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(Problema::Fermato) => self.finestra.stato(t("Aggiornamento fermato.")),
            Err(Problema::NonPrevisto) => self.finestra.stato(t("Questa installazione non si aggiorna da sola.")),
            Err(Problema::Rete) => self.finestra.errore("Master Organizer", t("Aggiornamento non riuscito: il file non è arrivato intero. Riprova più tardi.")),
            Err(Problema::Firma) => {
                self.finestra.errore("Master Organizer", t("Aggiornamento non riuscito: la firma del file non torna. L'ho cancellato."));
            }
            Err(Problema::File(m) | Problema::Installazione(m)) => {
                self.finestra.errore("Master Organizer", tf("Aggiornamento non riuscito:\n{0}", &[&m]));
            }
        }
    }

    /// Il tema in uso.
    pub fn tema(&self) -> Tema {
        self.finestra.tema()
    }

    /// Passa all'altro tema e lo ricorda (`cambia_tema` di Python, senza la dissolvenza).
    pub fn cambia_tema(&mut self) {
        let nuovo = self.finestra.tema().altro();
        self.finestra.metti_tema(nuovo);
        tema::applica(self.finestra.ctx(), nuovo);
        tema::barra_titolo(self.finestra.ctx(), nuovo);
        for s in &mut self.schede {
            s.colora(nuovo.palette());
        }
        // tema cambiato lo stesso, solo non ricordato
        let _ = tema::salva_scelta(&ambiente::cartella_dati(), nuovo);
    }

    /// Cambia l'aspetto (la grafica) e lo ricorda; nome sconosciuto: niente.
    pub fn cambia_aspetto(&mut self, nome: &str) {
        let Some(a) = tema::Aspetto::da_nome(nome) else { return };
        tema::metti_aspetto(a);
        let tema = self.finestra.tema();
        tema::applica(self.finestra.ctx(), tema);
        for s in &mut self.schede {
            s.colora(tema.palette());
        }
        let _ = tema::salva_valore(&ambiente::cartella_dati(), "aspetto", a.nome());
    }

    /// I valori di tutte le sezioni che ne hanno (`tutte_le_sezioni` di Python).
    pub fn tutte_le_sezioni(&self, ricordo: bool) -> Map<String, Value> {
        let mut out = Map::new();
        for s in &self.schede {
            let v = s.valori(ricordo);
            if !v.is_empty() {
                out.insert(s.sezione().to_string(), Value::Object(v));
            }
        }
        out
    }

    /// Rimette i valori salvati in ogni sezione (`metti_tutte`); un valore che il campo non
    /// accetta resta com'e'.
    pub fn metti_tutte(&mut self, valori: &Map<String, Value>, ricordo: bool) {
        for s in &mut self.schede {
            if let Some(Value::Object(v)) = valori.get(s.sezione())
                && !v.is_empty()
            {
                let s: &mut dyn Scheda = s.as_mut();
                let _ = catch_unwind(AssertUnwindSafe(|| s.metti_valori(v, ricordo)));
            }
        }
    }

    /// Un passaggio della finestra: tutto il disegno e gli eventi.
    pub fn disegna(&mut self, ui: &mut Ui) {
        self.giro(&ui.ctx().clone());
        self.dipingi(ui);
    }

    /// Il lavoro di ogni giro, anche a finestra ridotta o nascosta: code, automazioni, aggiornamento e
    /// icona nell'area di notifica.
    fn giro(&mut self, ctx: &egui::Context) {
        self.giro_widget(ctx);
        self.finestra.leggi_coda(&mut self.schede);
        self.finestra.esegui_pendenti(&mut self.schede);
        // uscendo, o riaprendo la finestra appena si puo', le automazioni non avviano altri lavori
        if !self.esci_davvero && !(self.scheda_persa && self.da_riaprire) {
            self.tic();
        }
        let occupata = self.finestra.occupato();
        if occupata && !self.era_occupata {
            self.ricorda(); // i valori ricordati si salvano adesso: a scheda video persa puo' non esserci modo
        }
        self.era_occupata = occupata;
        self.esegui_richieste(ctx);
        self.versione(ctx);
        // a scheda persa decide `giro_scheda_persa`
        if !self.scheda_persa {
            self.giro_vassoio(ctx);
        }
        self.giro_uscita(ctx);
    }

    /// «Impostazioni del widget» dal suo tasto destro: si apre la sezione. Per accorgersene a
    /// finestra ferma si passa di qui una volta al secondo.
    pub fn giro_widget(&mut self, ctx: &egui::Context) {
        // il blocco puo' essere di un'altra finestra aperta prima: allora ci pensa lei, e quando se
        // ne va lo prende questa
        if self.presente.is_none() && impostazioni_vere() && !self.esci_davvero {
            self.presente = crate::widget::programma_presente();
        }
        if self.presente.is_none() {
            return;
        }
        if crate::widget::impostazioni_chieste() {
            self.apri_impostazioni_widget(ctx);
        }
        // rilanciato mentre e' gia' aperto: si fa avanti questa finestra, non se ne apre un'altra
        if let Some(cartella) = crate::widget::prendi_apri() {
            self.apri_finestra(ctx, cartella.as_deref());
            if self.scheda_persa && !self.libero() {
                self.avvisa_scheda_persa(); // si aspetta ancora: lo si dice
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
    }

    /// La sezione «Widget», chiesta dal tasto destro. A scheda persa la richiesta resta scritta (la
    /// sezione non si disegna, e la toglie lei): vale una volta sola, o annullerebbe ogni «Esci» dopo.
    fn apri_impostazioni_widget(&mut self, ctx: &egui::Context) {
        let Some(i) = self.schede.iter().position(|s| s.sezione() == "Widget") else { return };
        let cambia = self.corrente != i;
        if !cambia && self.scheda_persa && self.da_riaprire {
            return;
        }
        if cambia {
            self.scegli(i);
        }
        self.apri_finestra(ctx, None);
        if self.scheda_persa && !self.libero() {
            self.avvisa_scheda_persa(); // si aspetta ancora: lo si dice
        }
    }

    /// Prima di far partire la copia che prende il posto di questa: il suo posto e' libero.
    fn cedi_il_posto(&mut self) {
        self.presente = None;
        crate::diario::chiudi();
    }

    /// La copia nuova non e' partita: questa resta, e i widget chiusi nel frattempo tornano.
    fn riprendi_il_posto(&mut self) {
        if impostazioni_vere() {
            self.presente = crate::widget::programma_presente();
        }
        crate::diario::riprendi();
        crate::widget::riapri();
    }

    /// Lavoro finito con una scelta «alla fine»: il suono subito, il resto dopo il tempo per ripensarci.
    fn giro_uscita(&mut self, ctx: &egui::Context) {
        let Some((azione, da)) = self.finestra.in_uscita else { return };
        if da.elapsed() < attesa_uscita(azione) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        // il telefono sta comprimendo un gioco: il file a meta' non sarebbe ricontrollato
        if matches!(azione, AllaFine::Computer(_)) && self.scrive() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        self.finestra.in_uscita = None;
        match azione {
            AllaFine::Suona => organizer_core::suono::fine_lavoro(),
            // la finestra non c'e' piu': si esce, o con un'automazione accesa si resta come icona
            AllaFine::Chiudi if self.scheda_persa => {
                let resta = self.vassoio.is_some() && scelta_chiusura() != "chiudi" && self.schede.iter().any(|s| s.automazione_attiva());
                (self.da_riaprire, self.esci_davvero) = (false, !resta);
            }
            // come la X: con un'automazione accesa va nell'area di notifica e continua
            AllaFine::Chiudi => {
                self.senza_chiedere = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            AllaFine::Computer(a) => {
                if let Err(e) = energia::esegui(a) {
                    self.finestra.stato(tf("Non riesco a spegnere o sospendere il computer: {0}", &[&e]));
                } else if self.scheda_persa && a == Azione::Spegni {
                    self.esci_davvero = true; // si spegne: non si riapre niente
                }
            }
        }
    }

    /// La finestrella del conto alla rovescia, con «Annulla».
    fn disegna_uscita(&mut self, ctx: &egui::Context) {
        let Some((azione, da)) = self.finestra.in_uscita else { return };
        let secondi = attesa_uscita(azione).saturating_sub(da.elapsed()).as_secs();
        let p = self.finestra.palette();
        egui::Window::new("Master Organizer")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(match azione {
                    AllaFine::Suona => String::new(),
                    AllaFine::Chiudi => tf("Master Organizer si chiude tra {0} secondi.", &[&secondi]),
                    AllaFine::Computer(Azione::Sospendi) => tf("Il computer si sospende tra {0} secondi.", &[&secondi]),
                    AllaFine::Computer(Azione::Spegni) => tf("Il computer si spegne tra {0} secondi.", &[&secondi]),
                });
                if ui.add(Pulsante::new(t("Annulla"), p).stile(Stile::Accento)).clicked() {
                    self.finestra.in_uscita = None;
                }
            });
    }

    /// Solo il disegno: si fa quando la finestra si vede.
    fn dipingi(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.primo_passaggio {
            self.primo_passaggio = false;
            tema::barra_titolo(&ctx, self.finestra.tema());
        }
        let p = self.finestra.palette();
        self.disegna_uscita(&ctx);

        let fondo = if tema::vetro() { egui::Color32::TRANSPARENT } else { p.fondo };
        if tema::vetro() {
            tema::disegna_sfondo_vetro(ui.painter(), ui.max_rect(), self.finestra.tema() == Tema::Scuro);
        }

        egui::Panel::bottom("organizer.stato")
            .frame(Frame::NONE.fill(fondo).inner_margin(Margin::symmetric(6, 4)))
            .show_separator_line(false)
            .show(ui, |ui| self.barra_di_stato(ui));

        egui::Panel::left("organizer.menu")
            .exact_size(navigazione::LARGHEZZA)
            .resizable(false)
            .frame(Frame::NONE.fill(p.carta))
            .show(ui, |ui| {
                let prima = self.menu.chiusi.clone();
                if let Some(scelta) = self.menu.disegna(ui, p) {
                    self.scegli(scelta);
                }
                if self.menu.chiusi != prima {
                    // non salvato (file occupato): il menu resta com'e' fino alla chiusura, niente di piu'
                    let _ = tema::salva_valore(&ambiente::cartella_dati(), "menu_chiusi", &self.menu.chiusi_in_testo());
                }
            });

        egui::CentralPanel::default().frame(Frame::NONE.fill(fondo)).show(ui, |ui| self.destra(ui));

        self.trascinati(&ctx);
        self.ricerca_rapida(&ctx);
        self.dialogo(&ctx);
        self.finestra_informazioni(&ctx);
        if let Some(mut m) = self.segnala.take()
            && !m.disegna(&ctx, &mut self.finestra)
        {
            self.segnala = Some(m);
        }
        self.forse_schermata(&ctx);
    }

    /// Le sezioni che corrispondono al testo cercato (titolo o aiuto, maiuscole ignorate),
    /// prima quelle col testo nel titolo.
    pub fn cerca_sezioni(&self, testo: &str) -> Vec<usize> {
        let q = testo.trim().to_lowercase();
        let mut nel_titolo = Vec::new();
        let mut nell_aiuto = Vec::new();
        for (i, s) in self.schede.iter().enumerate() {
            if icona_di(s.titolo()).is_none() {
                continue; // la sezione di prova
            }
            let titolo = t(s.titolo()).to_lowercase();
            let aiuto = guida_di(s.titolo()).map(|g| guide::testo(g).to_lowercase()).unwrap_or_default();
            if q.is_empty() || titolo.contains(&q) {
                nel_titolo.push(i);
            } else if aiuto.contains(&q) {
                nell_aiuto.push(i);
            }
        }
        nel_titolo.extend(nell_aiuto);
        nel_titolo
    }

    /// Ctrl+K: una finestrella con un campo; Invio apre la prima sezione trovata, Esc chiude.
    fn ricerca_rapida(&mut self, ctx: &egui::Context) {
        // anche dal clic sulla scorciatoia, in Informazioni
        let chiesta = ctx.data_mut(|d| d.remove_temp::<bool>(Id::unique(APRI_RICERCA))).is_some();
        if chiesta || ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.ricerca = Some(String::new());
        }
        let Some(mut testo) = self.ricerca.take() else { return };
        let p = self.finestra.palette();
        let trovate = self.cerca_sezioni(&testo);
        let mut scelta = None;
        let mut chiudi = false;
        let modale = egui::Modal::new(Id::unique("organizer.ricerca")).show(ctx, |ui| {
            ui.set_width(460.0);
            let campo = ui.add(
                egui::TextEdit::singleline(&mut testo)
                    .hint_text(t("Cerca una sezione"))
                    .desired_width(f32::INFINITY),
            );
            campo.request_focus();
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                scelta = trovate.first().copied();
            }
            ui.add_space(6.0);
            for &i in trovate.iter().take(8) {
                let titolo = self.schede[i].titolo();
                let r = ui.add(egui::Button::new(RichText::new(t(titolo)).color(p.testo)).frame(false));
                if r.clicked() {
                    scelta = Some(i);
                }
                if let Some(g) = guida_di(titolo) {
                    ui.label(RichText::new(guide::testo(g)).small().color(p.tenue));
                }
            }
            if trovate.is_empty() {
                ui.label(RichText::new(t("Nessuna sezione trovata.")).color(p.tenue));
            }
        });
        if modale.should_close() {
            chiudi = true;
        }
        if let Some(i) = scelta {
            self.scegli(i);
        } else if !chiudi {
            self.ricerca = Some(testo);
        }
    }

    /// Una cartella (o un file: vale la sua cartella) trascinata sulla finestra: va nel campo
    /// cartella della sezione aperta; dalla Home va in tutte, e si apre il primo strumento.
    fn trascinati(&mut self, ctx: &egui::Context) {
        let (sopra, lasciati) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if sopra {
            let area = ctx.content_rect();
            let pittore = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("organizer.trascina")));
            pittore.rect_filled(area, 0.0, egui::Color32::from_black_alpha(120));
            pittore.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                t("Lascia qui la cartella da usare"),
                egui::FontId::proportional(22.0),
                egui::Color32::WHITE,
            );
        }
        let Some(percorso) = lasciati.first().map(|f| f.path().to_path_buf()) else { return };
        let cartella = if percorso.is_dir() { percorso } else { percorso.parent().map(Path::to_path_buf).unwrap_or(percorso) };
        self.usa_cartella(&cartella);
    }

    /// La cartella va nella sezione aperta; dalla Home va in tutte, e si apre il primo strumento.
    fn usa_cartella(&mut self, cartella: &Path) {
        if self.scheda_corrente().map(|s| s.sezione()) == Some("Home") {
            for s in &mut self.schede {
                s.apri_cartella(cartella);
            }
            if let Some(primo) = self.menu.chiavi().get(1).copied() {
                self.scegli(primo);
            }
        } else if let Some(s) = self.schede.get_mut(self.corrente) {
            s.apri_cartella(cartella);
        }
        self.finestra.stato(tf("Cartella scelta: {0}", &[&cartella.display()]));
    }

    /// I lavori di sottofondo delle sezioni (anche nascoste). Una sezione che si rompe qui si
    /// segna guasta come nel disegno, e smette di girare.
    fn tic(&mut self) {
        for (i, s) in self.schede.iter_mut().enumerate() {
            if self.guasti.get(i).is_some_and(Option::is_some) {
                continue;
            }
            self.finestra.metti_attiva(i);
            let s: &mut dyn Scheda = s.as_mut();
            let finestra = &mut self.finestra;
            if let Err(panico) = catch_unwind(AssertUnwindSafe(|| s.tic(finestra))) {
                let testo = testo_panico(panico.as_ref());
                crate::diario::annota(&format!("broken section: {}: {testo}", s.titolo()));
                eprintln!("Master Organizer: la sezione «{}» si e' rotta: {testo}", s.titolo());
                if let Some(g) = self.guasti.get_mut(i) {
                    *g = Some(testo);
                }
            }
        }
        self.finestra.metti_attiva(self.corrente);
        // lavoro appena partito da un tic: le opzioni di tutte le sezioni al via
        if let Some(generazione) = self.finestra.prendi_richiesta_firme() {
            let firme = self.schede.iter().map(|s| s.firma()).collect();
            self.finestra.metti_firme_al_via(generazione, firme);
        }
    }

    fn barra_di_stato(&mut self, ui: &mut Ui) {
        let p = self.finestra.palette();
        ui.horizontal(|ui| {
            let barra = match self.finestra.barra() {
                Barra::Ferma => egui::ProgressBar::new(0.0),
                Barra::Indeterminata => egui::ProgressBar::new(0.0).animate(true),
                Barra::Determinata { fatto, totale } => {
                    egui::ProgressBar::new(if totale > 0 { fatto as f32 / totale as f32 } else { 0.0 })
                }
            };
            // ferma: niente pallino di colore (egui disegna sempre un minimo di riempimento)
            let colore =
                if matches!(self.finestra.barra(), Barra::Ferma) { egui::Color32::TRANSPARENT } else { p.accento };
            ui.add(barra.desired_width(220.0).desired_height(6.0).fill(colore));
            let ferma = ui.add(Pulsante::new(t("Ferma"), p).attivo(self.finestra.si_puo_fermare()));
            if ferma.clicked() {
                self.finestra.ferma();
            }
            if self.finestra.occupato() {
                let nome = |a: Option<AllaFine>| match a {
                    None => t("alla fine: niente"),
                    Some(AllaFine::Suona) => t("alla fine: emetti un suono"),
                    Some(AllaFine::Chiudi) => t("alla fine: chiudi il programma"),
                    Some(AllaFine::Computer(Azione::Sospendi)) => t("alla fine: sospendi"),
                    Some(AllaFine::Computer(Azione::Spegni)) => t("alla fine: spegni"),
                };
                egui::ComboBox::from_id_salt("organizer.alla_fine").selected_text(nome(self.finestra.alla_fine)).show_ui(ui, |ui| {
                    let scelte = [AllaFine::Suona, AllaFine::Chiudi, AllaFine::Computer(Azione::Sospendi), AllaFine::Computer(Azione::Spegni)];
                    for a in std::iter::once(None).chain(scelte.map(Some)) {
                        ui.selectable_value(&mut self.finestra.alla_fine, a, nome(a));
                    }
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let scritta = if self.finestra.tema() == Tema::Scuro { t("Tema chiaro") } else { t("Tema scuro") };
                if ui.add(Pulsante::new(scritta, p)).clicked() {
                    self.cambia_tema();
                }
                if ui.add(Pulsante::new(t("Informazioni e licenza"), p)).clicked() {
                    self.informazioni = true;
                }
                if ui.add(Pulsante::new(t("Segnala un problema"), p)).clicked() {
                    self.apri_segnalazione();
                }
                if let Some(r) = &self.nuova {
                    let scritta = tf("Versione {0} disponibile", &[&r.versione]);
                    if ui.add(Pulsante::new(scritta, p).stile(Stile::Accento)).clicked() {
                        self.mostra_versione();
                    }
                }
                // il testo di stato prende lo spazio che resta, tagliato se non entra
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(self.finestra.testo_stato()).color(p.tenue))
                            .truncate()
                            .selectable(false),
                    );
                });
            });
        });
    }

    fn destra(&mut self, ui: &mut Ui) {
        let p = self.finestra.palette();
        let i = self.corrente;
        let Some(titolo) = self.schede.get(i).map(|s| s.titolo()) else { return };
        // preimpostazioni della sezione che si vede (solo se ha campi): scegliere una voce la applica
        let con_campi = self.schede.get(i).is_some_and(|s| !s.valori(false).is_empty());
        let (mut applica, mut salva, mut togli) = (false, false, false);
        Frame::NONE.inner_margin(Margin { left: 18, right: 18, top: 14, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(icona) = icona_di(titolo) {
                    let (posto, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                    crate::icone::disegna(ui.painter(), posto, icona, p.accento);
                }
                ui.label(RichText::new(t(titolo)).font(tema::carattere_titolo()).color(p.testo));
                if con_campi {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // nomi per i lettori di schermo: «Togli» c'e' anche dentro le sezioni
                        let nominato = |r: egui::Response, nome: String| {
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &nome));
                            r
                        };
                        let r = ui.add(Pulsante::new(t("Togli"), p));
                        togli = nominato(r, format!("{}: {}", t("Preimpostazione"), t("Togli"))).clicked();
                        let r = ui.add(Pulsante::new(t("Salva..."), p));
                        salva = nominato(r, format!("{}: {}", t("Preimpostazione"), t("Salva..."))).clicked();
                        let nome = t("Preimpostazioni");
                        applica = crate::campi::menu_voci(
                            ui,
                            "preimpostazioni",
                            &nome,
                            &self.pre_voci,
                            &mut self.pre_nome,
                            190.0,
                        );
                        ui.label(RichText::new(nome).color(p.tenue));
                    });
                }
            });
        });
        if let Some(g) = guida_di(titolo) {
            Frame::NONE.inner_margin(Margin { left: 18, right: 18, top: 0, bottom: 2 }).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(guide::testo(g)).color(p.tenue)).selectable(false));
            });
        }
        if applica {
            self.applica_preimpostata();
        }
        if salva {
            self.salva_preimpostata();
        }
        if togli {
            self.togli_preimpostata();
        }
        Frame::NONE.inner_margin(Margin { left: 14, right: 14, top: 4, bottom: 8 }).show(ui, |ui| {
            if let Some(Some(messaggio)) = self.guasti.get(i) {
                ui.label(RichText::new(tf("{0}: errore", &[&t(titolo)])).color(p.errore).strong());
                ui.label(RichText::new(format!("panic: {messaggio}")).color(p.errore));
                return;
            }
            self.finestra.metti_attiva(i);
            let Some(s) = self.schede.get_mut(i) else { return };
            let s: &mut dyn Scheda = s.as_mut();
            let finestra = &mut self.finestra;
            let esito = catch_unwind(AssertUnwindSafe(|| {
                ui.scope(|ui| s.disegna(ui, finestra));
            }));
            if let Err(panico) = esito {
                let testo = testo_panico(panico.as_ref());
                crate::diario::annota(&format!("broken section: {titolo}: {testo}"));
                eprintln!("Master Organizer: la sezione «{titolo}» si e' rotta: {testo}");
                if let Some(g) = self.guasti.get_mut(i) {
                    *g = Some(testo);
                }
                ui.ctx().request_repaint();
            }
        });
        // lavoro appena partito: le opzioni di tutte le sezioni al via (`firme_al_via`)
        if let Some(generazione) = self.finestra.prendi_richiesta_firme() {
            let firme = self.schede.iter().map(|s| s.firma()).collect();
            self.finestra.metti_firme_al_via(generazione, firme);
        }
    }

    fn dialogo(&mut self, ctx: &egui::Context) {
        let Some(d) = self.finestra.dialogo() else { return };
        let (tipo, titolo, testo, irreversibile, segreto) = (d.tipo, d.titolo.clone(), d.testo.clone(), d.irreversibile, d.segreto);
        let scelte = d.scelte.clone();
        let annulla_con = d.annulla.clone();
        let p = self.finestra.palette();
        let mut risposta = None;
        let mut scelta = None;
        let modale = egui::Modal::new(Id::unique("organizer.dialogo")).show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new(&titolo).font(egui::FontId::new(15.0, caratteri::forte())).color(p.testo));
            ui.add_space(6.0);
            let colore = match tipo {
                TipoDialogo::Errore => p.errore,
                _ => p.testo,
            };
            let etichetta = ui.label(RichText::new(&testo).color(colore));
            let mut invio = false;
            if tipo == TipoDialogo::Testo
                && let Some(r) = self.finestra.risposta_mut()
            {
                ui.add_space(6.0);
                let campo = ui.add(egui::TextEdit::singleline(r).password(segreto).desired_width(360.0)).labelled_by(etichetta.id);
                if !ui.memory(|m| m.focused().is_some()) {
                    campo.request_focus();
                }
                invio = campo.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tipo == TipoDialogo::Testo {
                    let annulla = ui.add(Pulsante::new(t("Annulla e chiudi"), p)); // «Annulla» nei cataloghi e' «Undo»
                    let ok = ui.add(Pulsante::new("OK", p).stile(Stile::Accento));
                    if ok.clicked() || invio {
                        risposta = Some(true);
                    }
                    if annulla.clicked() {
                        risposta = Some(false);
                    }
                } else if tipo == TipoDialogo::Scelta {
                    let annulla = ui.add(Pulsante::new(annulla_con.clone().unwrap_or_else(|| t("Annulla e chiudi")), p));
                    if !ui.memory(|m| m.focused().is_some()) {
                        annulla.request_focus(); // Invio non fa niente per sbaglio
                    }
                    if annulla.clicked() {
                        risposta = Some(false);
                    }
                    for (i, voce) in scelte.iter().enumerate().rev() {
                        if ui.add(Pulsante::new(voce.clone(), p)).clicked() {
                            scelta = Some(i);
                        }
                    }
                } else if tipo == TipoDialogo::Domanda {
                    let no = ui.add(Pulsante::new(t("No"), p));
                    let stile = if irreversibile { Stile::Pericolo } else { Stile::Accento };
                    let si = ui.add(Pulsante::new(t("Sì"), p).stile(stile));
                    if !ui.memory(|m| m.focused().is_some()) {
                        // «Sì» pronto per Invio, ma non per quello che non si annulla
                        if irreversibile { no.request_focus() } else { si.request_focus() }
                    }
                    if si.clicked() {
                        risposta = Some(true);
                    }
                    if no.clicked() {
                        risposta = Some(false);
                    }
                } else {
                    let ok = ui.add(Pulsante::new("OK", p).stile(Stile::Accento));
                    if !ui.memory(|m| m.focused().is_some()) {
                        ok.request_focus();
                    }
                    if ok.clicked() {
                        risposta = Some(true);
                    }
                }
            });
        });
        if tipo == TipoDialogo::Scelta {
            if scelta.is_some() || risposta.is_some() || modale.should_close() {
                self.finestra.rispondi_scelta(scelta);
            }
            return;
        }
        if risposta.is_none() && modale.should_close() {
            // Esc o clic fuori: «No» per le domande, «OK» per gli avvisi
            risposta = Some(!matches!(tipo, TipoDialogo::Domanda | TipoDialogo::Testo));
        }
        if let Some(si) = risposta {
            self.finestra.rispondi(si);
        }
    }

    /// Le sezioni che si sono rotte disegnandosi, col messaggio.
    fn errori(&self) -> Vec<(String, String)> {
        let rotte = self.schede.iter().zip(&self.guasti);
        rotte.filter_map(|(s, g)| g.as_ref().map(|m| (s.titolo().to_string(), m.clone()))).collect()
    }

    fn apri_segnalazione(&mut self) {
        let sezione = self.schede.get(self.corrente).map_or("", |s| s.titolo());
        self.segnala = Some(crate::segnalazione::Modulo::nuovo(sezione, self.errori(), &self.finestra));
    }

    fn finestra_informazioni(&mut self, ctx: &egui::Context) {
        if !self.informazioni {
            return;
        }
        let p = self.finestra.palette();
        let (mut chiudi, mut copia, mut segnala) = (false, false, false);
        let modale = egui::Modal::new(Id::unique("organizer.informazioni")).show(ctx, |ui| {
            ui.set_max_width(620.0);
            ui.label(RichText::new(format!("Master Organizer {VERSIONE}")).font(egui::FontId::new(15.0, caratteri::forte())));
            ui.add_space(6.0);
            ui.label(RichText::new(tf(INFORMAZIONI, &[&VERSIONE])).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_RETE)).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_GRATIS)).color(p.testo));
            ui.add_space(6.0);
            ui.label(RichText::new(t(INFORMAZIONI_GIOCHI)).color(p.testo));
            ui.add_space(6.0);
            egui::CollapsingHeader::new(t("Programmi di terzi e licenze")).id_salt("organizer.terzi").show(ui, |ui| {
                ui.label(RichText::new(t("Non inclusi: Organizer li trova sul sistema o li installa quando lo chiedi. Ognuno ha la sua licenza.")).color(p.tenue));
                egui::Grid::new("organizer.terzi.griglia").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                    for (nome, licenza, sito) in crate::terzi::PROGRAMMI {
                        ui.hyperlink_to(*nome, *sito);
                        ui.label(RichText::new(*licenza).color(p.tenue));
                        ui.end_row();
                    }
                });
                ui.hyperlink_to(t("Elenco completo, librerie comprese"), crate::terzi::ELENCO);
            });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = ui.add(Pulsante::new("OK", p).stile(Stile::Accento));
                if !ui.memory(|m| m.focused().is_some()) {
                    ok.request_focus();
                }
                chiudi |= ok.clicked();
                if ui.add(Pulsante::new(t("Copia informazioni per la segnalazione"), p)).clicked() {
                    copia = true;
                }
                if ui.link(t("Segnala un problema")).clicked() {
                    chiudi = true;
                    segnala = true;
                }
            });
        });
        if copia {
            ctx.copy_text(crate::segnalazione::rapporto(self.finestra.tema(), &self.errori()));
            self.finestra.stato(t("Informazioni copiate: incollale nella segnalazione su GitHub."));
        }
        if chiudi || modale.should_close() {
            self.informazioni = false;
        }
        if segnala {
            self.apri_segnalazione();
        }
    }

    /// Prove vere: dopo qualche passaggio salva una schermata in PNG (`ORGANIZER_SCHERMATA`).
    fn forse_schermata(&mut self, ctx: &egui::Context) {
        if self.finestra.occupato() {
            // un lavoro in corso (analisi partita da sola): si fotografa quando ha finito
            ctx.request_repaint();
            return;
        }
        let Some((percorso, passaggi)) = self.schermata.as_mut() else { return };
        *passaggi += 1;
        if *passaggi < 20 {
            ctx.request_repaint();
            return;
        }
        let percorso = percorso.clone();
        self.schermata = None;
        let richiesta = egui::ScreenshotCallback::new(move |immagine| {
            let [w, h] = immagine.resolution();
            let byte: Vec<u8> = immagine.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
            let esito = u32::try_from(w)
                .ok()
                .zip(u32::try_from(h).ok())
                .and_then(|(w, h)| image::RgbaImage::from_raw(w, h, byte))
                .map(|im| im.save(&percorso));
            eprintln!("schermata {}: {:?}", percorso.display(), esito.map(|e| e.map_err(|e| e.to_string())));
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(richiesta));
    }
}

/// I gruppi del menu: quelli di `GRUPPI_MENU` con le sezioni che ci sono, poi i gruppi delle
/// sezioni che non stanno in `GRUPPI_MENU` (la sezione di prova).
fn gruppi(schede: &[Box<dyn Scheda>]) -> Vec<(String, Vec<Voce>)> {
    let indice = |titolo: &str| schede.iter().position(|s| s.titolo() == titolo);
    let mut out: Vec<(String, Vec<Voce>)> = Vec::new();
    for (gruppo, voci) in GRUPPI_MENU {
        let voci: Vec<Voce> = voci
            .iter()
            .filter_map(|(titolo, icona)| indice(titolo).map(|chiave| Voce { chiave, testo: t(titolo), icona }))
            .collect();
        if !voci.is_empty() {
            out.push((t(gruppo), voci));
        }
    }
    let mut altri: Vec<(&'static str, Vec<Voce>)> = Vec::new();
    for (chiave, s) in schede.iter().enumerate() {
        if icona_di(s.titolo()).is_some() {
            continue;
        }
        let Some(gruppo) = s.gruppo() else { continue };
        let voce = Voce { chiave, testo: t(s.titolo()), icona: s.icona() };
        match altri.iter_mut().find(|(g, _)| *g == gruppo) {
            Some((_, v)) => v.push(voce),
            None => altri.push((gruppo, vec![voce])),
        }
    }
    out.extend(altri.into_iter().map(|(g, v)| (t(g), v)));
    out
}

/// Cosa dice il filo che aggiorna.
enum Avanzo {
    Scarico(u64),
    Installo,
    Fine(Result<(), Problema>),
}

impl eframe::App for App {
    // a finestra ridotta o nascosta eframe chiama solo `logic`, mai `ui`
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let lavorava = self.finestra.occupato();
        self.giro(ctx);
        // dopo il giro, che puo' aver avviato un lavoro, e prima del disegno
        if !self.scheda_persa && crate::ripresa::persa(frame) {
            self.persa_nel_giro(ctx, lavorava);
        }
        if !self.scheda_persa {
            crate::ripresa::ricorda(self.stato_da_riprendere());
            return;
        }
        match self.giro_scheda_persa(ctx) {
            Mossa::Aspetta => {}
            Mossa::Riparti => self.lascia(true),
            Mossa::Esci => self.lascia(false),
        }
    }

    // a scheda persa niente disegno: con un elenco vuoto egui-wgpu non manda niente e non va in panico
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.scheda_persa {
            return;
        }
        self.dipingi(ui);
        if crate::ripresa::persa(frame) {
            // persa mentre si disegnava: si butta tutto e si rifa' subito il passaggio, da `logic`
            ui.ctx().request_discard("graphics device lost");
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.chiudi();
        crate::diario::chiudi();
        if self.scheda_persa {
            // dopo di qui eframe disfa la grafica: a scheda persa e' un panico
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
#[path = "prove/app.rs"]
mod prove;
