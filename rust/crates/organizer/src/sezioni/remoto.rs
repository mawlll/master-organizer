// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Remoto: il telefono usa Organizer su questo PC (Disco, Duplicati, Cestino, file fra telefono e PC).
//!
//! Spento finche' non lo si accende, e si spegne da solo dopo i minuti scelti. Il telefono vede solo
//! le cartelle condivise qui. Un telefono nuovo entra solo col QR, o col suo testo copiato (vale 5 minuti, una
//! volta sola); ogni telefono si puo' revocare. Il canale e' cifrato da capo a capo.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, RichText, Sense, Ui, vec2};
use organizer_core::giochi::partita;
use organizer_core::remoto::chiavi::Chiavi;
use organizer_core::remoto::comandi::{self, GestoreBase};
use organizer_core::remoto::dispositivi::{self, Dispositivo};
use organizer_core::remoto::invito::{self, Collegamento};
use organizer_core::remoto::server::Servizio;
use organizer_core::remoto::strade::{Livello, Scelte};
use organizer_core::{ambiente, t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};

/// Le strade, nell'ordine della tendina.
pub const LIVELLI: [&str; 4] = ["Automatico", "Rete di casa", "Tailscale", "Relay"];
const TITOLO: &str = "Remoto";

fn livello_di(i: usize) -> Livello {
    match i {
        1 => Livello::Casa,
        2 => Livello::Tailscale,
        3 => Livello::Relay,
        _ => Livello::Automatico,
    }
}

fn indice_di(l: Livello) -> usize {
    match l {
        Livello::Automatico => 0,
        Livello::Casa => 1,
        Livello::Tailscale => 2,
        Livello::Relay => 3,
    }
}

/// Il QR aperto: la matrice da disegnare, il testo che c'e' dentro e quando smette di valere.
struct QrAperto {
    moduli: Vec<Vec<bool>>,
    testo: String,
    scade: Instant,
}

pub struct Remoto {
    pub campi: Campi,
    servizio: Option<Servizio>,
    acceso_da: Option<Instant>,
    minuti: u32,
    /// i telefoni aspettano che parta un gioco: il Remoto resta acceso, e si riaccende da solo
    pub sempre: bool,
    /// i giochi che lo sanno fare mandano anche i dati della partita
    pub partita: bool,
    partite: partite::Partite,
    /// cosa mostra il telefono in partita
    pub schermate: schermate::Schermate,
    /// quando riprovare a riaccenderlo (`None` = adesso)
    riprova: Option<Instant>,
    /// perche' non si e' riacceso da solo
    guasto: Option<String>,
    qr: Option<QrAperto>,
    pub radici: Vec<std::path::PathBuf>,
    pub dispositivi: Vec<Dispositivo>,
    /// il backup di ogni telefono abilitato, per chiave
    pub piani: std::collections::HashMap<String, organizer_core::remoto::telefono::Piano>,
    /// i telefoni con la cartella del backup dentro una condivisa
    pub backup_visti: std::collections::HashSet<String>,
}

/// I collaudi senza cartella dati di prova non toccano le scelte vere.
fn vero() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

impl Default for Remoto {
    fn default() -> Self {
        let s = if vero() { Scelte::leggi() } else { Scelte::default() };
        let mut campi = Campi::nuovi()
            .con_scelta("livello", &LIVELLI)
            .con_testo("relay", &s.relay)
            .con_testo("porta", &s.porta.to_string())
            .con_testo("minuti", &s.minuti.to_string())
            .con_testo("cartella", "")
            .fuori_firma(&["livello", "relay", "porta", "minuti", "cartella"])
            .non_ricordare(&["cartella"]);
        campi.metti_indice("livello", indice_di(s.livello));
        let mut r = Remoto {
            campi,
            servizio: None,
            acceso_da: None,
            minuti: s.minuti,
            sempre: s.sempre,
            partita: vero() && partita::accesa(),
            partite: Default::default(),
            schermate: Default::default(),
            riprova: None,
            guasto: None,
            qr: None,
            radici: if vero() { comandi::radici() } else { Vec::new() },
            dispositivi: if vero() { dispositivi::elenco() } else { Vec::new() },
            piani: Default::default(),
            backup_visti: Default::default(),
        };
        r.leggi_piani();
        r.vedi_condivisi();
        r
    }
}

impl Remoto {
    pub fn acceso(&self) -> bool {
        self.servizio.as_ref().is_some_and(Servizio::acceso)
    }

    fn scelte(&self) -> Result<Scelte, String> {
        let porta = self.campi.testo("porta").trim().parse::<u16>().map_err(|_| t("Porta: un numero fra 1024 e 65535."))?;
        let minuti = self.campi.testo("minuti").trim().parse::<u32>().map_err(|_| t("Minuti: un numero (0 = resta acceso finché lo spegni)."))?;
        let relay = self.campi.testo("relay").trim().to_string();
        let s = Scelte { livello: livello_di(self.campi.indice("livello")), relay, porta, minuti, sempre: self.sempre };
        s.controlla().map_err(|e| e.to_string())?;
        Ok(s)
    }

    pub fn accendi(&mut self, f: &mut Finestra) {
        if self.acceso() {
            return;
        }
        let s = match self.scelte() {
            Ok(s) => s,
            Err(e) => {
                f.attenzione(&t(TITOLO), e);
                return;
            }
        };
        if let Err(e) = s.salva() {
            f.mostra_errore(&t(TITOLO), e);
            return;
        }
        match self.avvia(&s) {
            Ok(()) => f.stato(tf("Remoto acceso su: {0}", &[&self.dove()])),
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    fn avvia(&mut self, s: &Scelte) -> organizer_core::Esito<()> {
        self.servizio = Some(Chiavi::del_servizio().and_then(|c| Servizio::avvia_con(&s.opzioni(), c, Arc::new(GestoreBase)))?);
        self.acceso_da = Some(Instant::now());
        self.guasto = None;
        self.minuti = if s.sempre { 0 } else { s.minuti };
        Ok(())
    }

    fn dove(&self) -> String {
        let v = self.servizio.as_ref().map(Servizio::indirizzi).unwrap_or_default();
        v.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
    }

    pub fn spegni(&mut self, f: &mut Finestra) {
        // chi lo spegne lo vuole spento: non si riaccende da solo un attimo dopo
        if self.sempre {
            self.ricorda_sempre(false, f);
        }
        self.ferma();
        f.stato(t("Remoto spento."));
    }

    fn ferma(&mut self) {
        invito::annulla();
        self.qr = None;
        if let Some(s) = self.servizio.take() {
            s.ferma();
        }
        self.acceso_da = None;
    }

    fn ricorda_sempre(&mut self, si: bool, f: &mut Finestra) -> bool {
        let mut s = Scelte::leggi();
        s.sempre = si;
        match s.salva() {
            Ok(()) => self.sempre = si,
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
        self.sempre == si
    }

    /// La spunta: i telefoni sanno subito che e' partito un gioco solo se il Remoto resta acceso.
    pub fn avvisa_i_telefoni(&mut self, si: bool, f: &mut Finestra) {
        // un campo sbagliato si dice prima di ricordare la spunta: dopo, si riaccenderebbe da solo con le scelte di prima
        if si && let Err(e) = self.scelte() {
            f.attenzione(&t(TITOLO), e);
            return;
        }
        if !self.ricorda_sempre(si, f) {
            return;
        }
        // acceso com'era prima avrebbe la scadenza di prima
        self.ferma();
        self.accendi(f);
    }

    /// La seconda spunta: scrive o toglie il file nelle cartelle dei giochi.
    pub fn dati_della_partita(&mut self, si: bool, f: &mut Finestra) {
        self.partita = si;
        f.in_fondo::<Remoto, _>(
            &t("Dati della partita"),
            false,
            move |_, _| Ok(if si { partita::accendi() } else { partita::spegni().map(|()| Vec::new()) }),
            move |s, esito, f| {
                s.partita = partita::accesa();
                match esito {
                    Ok(pronti) if si && pronti.is_empty() => {
                        f.stato(t("Dati della partita accesi. Dota 2 e Counter-Strike 2 non sono pronti su questo PC: quando lo saranno, col Remoto acceso il file si scrive da solo."));
                    }
                    Ok(pronti) if si => f.stato(tf("Dati della partita accesi: {0}. Se il gioco è aperto, riavvialo.", &[&pronti.join(", ")])),
                    Ok(_) => f.stato(t("Dati della partita spenti.")),
                    Err(e) => f.mostra_errore(&t(TITOLO), e),
                }
            },
        );
    }

    /// Riaccende il Remoto che deve restare acceso, senza finestre: se non riesce riprova da solo.
    fn riaccendi(&mut self) {
        if !self.sempre || self.acceso() || !vero() || self.riprova.is_some_and(|x| Instant::now() < x) {
            return;
        }
        self.riprova = Some(Instant::now() + Duration::from_secs(30));
        self.guasto = self.avvia(&Scelte::leggi()).err().map(|e| e.to_string());
    }

    /// Apre il QR per un telefono nuovo (serve il Remoto acceso).
    pub fn abbina(&mut self, f: &mut Finestra) {
        let Some(serv) = &self.servizio else {
            f.avviso(&t(TITOLO), t("Prima accendi il Remoto."));
            return;
        };
        let s = Scelte::leggi();
        let relay = Some(s.relay.trim().to_string()).filter(|r| !r.is_empty() && matches!(s.livello, Livello::Automatico | Livello::Relay));
        let indirizzi: Vec<String> = serv.indirizzi().iter().map(ToString::to_string).collect();
        // un invito che non dice dove andare non porta da nessuna parte
        if indirizzi.is_empty() && relay.is_none() {
            let perche = serv.guasto();
            f.avviso(&t(TITOLO), perche.unwrap_or_else(|| t("Nessuna rete su cui ascoltare: collega il PC alla rete di casa o a Tailscale, oppure indica un relay.")));
            return;
        }
        let esito = Chiavi::del_servizio().and_then(|c| {
            let codice = invito::crea()?;
            Ok(Collegamento { chiave: c.pubblica, codice, indirizzi, relay })
        });
        match esito.map(|q| (invito::qr(&q.testo()), q.testo())) {
            Ok((Some(moduli), testo)) => self.qr = Some(QrAperto { moduli, testo, scade: Instant::now() + invito::DURATA }),
            Ok((None, _)) => f.attenzione(&t(TITOLO), t("Troppi indirizzi per un QR: scegli una sola strada.")),
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    pub fn condividi(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        match comandi::aggiungi_radice(&c) {
            Ok(()) => {
                self.radici = comandi::radici();
                self.leggi_piani();
                self.vedi_condivisi();
                self.campi.metti_testo("cartella", "");
                f.stato(tf("Condivisa con il telefono: {0}", &[&c.display()]));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    pub fn togli_radice(&mut self, i: usize, f: &mut Finestra) {
        let Some(r) = self.radici.get(i).cloned() else { return };
        match comandi::togli_radice(&r) {
            Ok(()) => {
                self.radici = comandi::radici();
                self.leggi_piani();
                self.vedi_condivisi();
                f.stato(tf("Non più condivisa: {0}", &[&organizer_core::nomi::corto(&r.display().to_string())]));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    pub fn revoca(&mut self, i: usize, f: &mut Finestra) {
        let Some(d) = self.dispositivi.get(i).cloned() else { return };
        let domanda = tf("Revocare «{0}»? Non potrà più collegarsi finché non lo abbini di nuovo con il QR.", &[&d.etichetta()]);
        f.chiedi::<Remoto>(&t(TITOLO), domanda, move |s, f| {
            match dispositivi::revoca(&d.chiave) {
                Ok(_) => f.stato(tf("Telefono revocato: {0}", &[&d.etichetta()])),
                Err(e) => f.mostra_errore(&t(TITOLO), e),
            }
            s.dispositivi = dispositivi::elenco();
        });
    }

    fn disegna_qr(ui: &mut Ui, moduli: &[Vec<bool>]) {
        let lato = moduli.len() as f32;
        let passo = (260.0 / lato).floor().max(2.0);
        let (r, pittore) = ui.allocate_painter(vec2(lato * passo, lato * passo), Sense::hover());
        pittore.rect_filled(r.rect, 0.0, Color32::WHITE);
        for (y, riga) in moduli.iter().enumerate() {
            for (x, &nero) in riga.iter().enumerate() {
                if nero {
                    let min = r.rect.min + vec2(x as f32 * passo, y as f32 * passo);
                    pittore.rect_filled(egui::Rect::from_min_size(min, vec2(passo, passo)), 0.0, Color32::BLACK);
                }
            }
        }
    }

    fn contenuto(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.label(
            RichText::new(t("Il telefono usa Organizer su questo PC: Disco, Duplicati, Cestino e file fra telefono e PC. Vede solo le cartelle condivise qui sotto. Il collegamento è cifrato da capo a capo."))
                .color(p.muto),
        );
        ui.add_space(6.0);
        let acceso = self.acceso();
        ui.add_enabled_ui(!acceso, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.campi.tendina(ui, "livello", &t("Strada"), 140.0);
                self.campi.campo(ui, "relay", &t("Relay (host:porta, ospitato da te)"), 200.0);
                self.campi.campo(ui, "porta", &t("Porta"), 60.0);
                self.campi.campo(ui, "minuti", &t("Si spegne dopo minuti (0 = mai)"), 50.0);
            });
        });
        ui.horizontal_wrapped(|ui| {
            if acceso {
                if ui.add(Pulsante::new(t("Spegni"), p)).clicked() {
                    self.spegni(f);
                }
                if ui.add(Pulsante::new(t("Abbina un telefono"), p)).clicked() {
                    self.abbina(f);
                }
                if let Some(serv) = &self.servizio {
                    let dove = self.dove();
                    let solo_relay = self.campi.indice("livello") == indice_di(Livello::Relay);
                    let mut riga = if !dove.is_empty() {
                        tf("Acceso su {0}", &[&dove])
                    } else if solo_relay {
                        t("Acceso (solo relay)")
                    } else {
                        serv.guasto().unwrap_or_else(|| t("Acceso, aspetto la rete"))
                    };
                    if let Some(da) = self.acceso_da
                        && self.minuti > 0
                    {
                        let resta = u64::from(self.minuti) * 60 - da.elapsed().as_secs().min(u64::from(self.minuti) * 60);
                        riga.push_str(&format!(" · {}", tf("si spegne fra {0} min", &[&resta.div_ceil(60)])));
                    }
                    ui.label(RichText::new(riga).color(p.testo));
                }
            } else {
                if ui.add(Pulsante::new(t("Accendi"), p)).clicked() {
                    self.accendi(f);
                }
                // doveva riaccendersi da solo, e non riesce
                if let Some(e) = self.guasto.as_ref().filter(|_| self.sempre) {
                    ui.label(RichText::new(e).color(p.testo));
                }
            }
        });
        let mut si = self.sempre;
        if ui.checkbox(&mut si, t("Avvisa i telefoni quando parte un gioco")).changed() {
            self.avvisa_i_telefoni(si, f);
        }
        ui.label(RichText::new(t("Il Remoto resta acceso e si riaccende insieme a Master Organizer. Sul telefono accendi l'avviso nella pagina di questo PC: quando parte un gioco arriva una notifica, e da lì si apre il pannello con lo stato del computer.")).color(p.muto));
        let mut si = self.partita;
        if ui.add_enabled(!f.occupato(), egui::Checkbox::new(&mut si, t("Manda al telefono anche i dati della partita (Dota 2 e Counter-Strike 2)"))).changed() {
            self.dati_della_partita(si, f);
        }
        ui.label(RichText::new(t("Eroe, vita, oro, uccisioni e ricariche accanto ai numeri del computer. Usa la «Game State Integration» di Valve: Master Organizer scrive un suo file nella cartella del gioco e il gioco gli manda i dati, solo su questo PC; il gioco aperto non viene toccato. Serve il Remoto acceso e vale dal prossimo avvio del gioco. Togliendo la spunta il file si cancella. Secondo Valve in Dota 2 può costare qualche fotogramma.")).color(p.muto));
        ui.label(RichText::new(t("Vale anche per League of Legends, Rocket League e StarCraft II, solo su questo PC. Per Rocket League cambia una riga nelle impostazioni del gioco e la rimette com’era togliendo la spunta.")).color(p.muto));
        ui.label(RichText::new(tf("Forza Horizon 5 (Steam) e Assetto Corsa mandano il cruscotto, solo su questo PC, con la spunta qui sopra. Assetto Corsa non chiede niente. In Forza Horizon 5, nelle impostazioni «HUD e gioco», accendi «Data Out» con indirizzo 127.0.0.1 e porta {0}. Non ancora provati: il gioco potrebbe non mandare i dati allo stesso computer.", &[&organizer_core::giochi::guida::PORTA_FORZA])).color(p.muto));
        egui::CollapsingHeader::new(t("Giochi supportati e cosa mostrano")).show(ui, |ui| {
            ui.label(RichText::new(t("Dota 2: eroe, livello, vita, mana, uccisioni, oro, colpi, riscatto e ricariche; negozio oggetti e build dell’eroe (solo da guardare)\nCounter-Strike 2 (non ancora provato): squadra, vita, armatura, soldi, uccisioni, arma, colpi e round\nLeague of Legends (non ancora provato): campione, livello, vita, mana, oro, uccisioni, colpi e oggetti; negozio oggetti (solo da guardare)\nRocket League (non ancora provato): punteggio, tempo, gol, assist, parate e tiri\nStarCraft II (non ancora provato): tempo di partita e razze\nForza Horizon 5 di Steam (non ancora provato): velocità, marcia, contagiri, pedali, gomme e tempi sul giro\nAssetto Corsa (non ancora provato): velocità, marcia, contagiri, pedali e tempi sul giro\nGiochi di Steam con obiettivi (non ancora provato): quali sono sbloccati e quali no, con uno da fissare in cima\nAltri giochi: nome, da quanto è aperto e lo stato del computer.")).color(p.muto));
        });
        egui::CollapsingHeader::new(t("Schermate di gioco sul telefono")).show(ui, |ui| self.disegna_schermate(ui, f));
        egui::CollapsingHeader::new(t("Partite salvate")).show(ui, |ui| self.partite.disegna(ui));
        if self.partita && self.acceso() && partita::porta_occupata() {
            ui.label(RichText::new(tf("La porta {0} è usata da un altro programma: i dati della partita non arrivano.", &[&partita::PORTA])).color(p.testo));
        }
        if let Some(q) = &self.qr {
            ui.add_space(6.0);
            let resta = q.scade.saturating_duration_since(Instant::now()).as_secs();
            ui.label(RichText::new(tf("Inquadra il QR con Organizer sul telefono. Vale ancora {0} secondi, per un solo telefono.", &[&resta])).color(p.testo));
            let moduli = q.moduli.clone();
            Self::disegna_qr(ui, &moduli);
            ui.horizontal_wrapped(|ui| {
                if ui.add(Pulsante::new(t("Copia il codice"), p)).clicked()
                    && let Some(q) = &self.qr
                {
                    ui.ctx().copy_text(q.testo.clone());
                    f.stato(t("Codice copiato: sul telefono premi «Incolla il codice»."));
                }
                if ui.add(Pulsante::new(t("Chiudi il QR"), p)).clicked() {
                    invito::annulla();
                    self.qr = None;
                }
            });
            ui.label(RichText::new(t("Senza fotocamera, copia il codice e mandalo al telefono: vale come il QR, una volta sola e finché resta aperto. Chi lo riceve può abbinare il suo telefono a questo PC.")).color(p.muto));
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Cartelle condivise con il telefono")).strong().color(p.testo));
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        if ui.add(Pulsante::new(t("Condividi"), p)).clicked() {
            self.condividi(f);
        }
        let mut via = None;
        if self.radici.is_empty() {
            ui.label(RichText::new(t("Nessuna cartella condivisa: il telefono non vede niente di questo PC.")).color(p.muto));
        }
        for (i, r) in self.radici.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.add(Pulsante::new(t("Togli"), p)).clicked() {
                    via = Some(i);
                }
                ui.add(egui::Label::new(RichText::new(organizer_core::nomi::corto(&r.display().to_string())).color(p.testo)).truncate());
            });
        }
        if let Some(i) = via {
            self.togli_radice(i, f);
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Telefoni abilitati")).strong().color(p.testo));
        let mut revoca = None;
        let abilitati: Vec<(usize, &Dispositivo)> = self.dispositivi.iter().enumerate().filter(|(_, d)| !d.revocato).collect();
        if abilitati.is_empty() {
            ui.label(RichText::new(t("Nessun telefono abilitato.")).color(p.muto));
        }
        for (i, d) in abilitati {
            ui.horizontal(|ui| {
                if ui.add(Pulsante::new(t("Revoca"), p)).clicked() {
                    revoca = Some(i);
                }
                let quando = chrono::DateTime::from_timestamp(i64::try_from(d.ultimo).unwrap_or(0), 0)
                    .map(|x| x.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
                    .unwrap_or_default();
                ui.label(RichText::new(format!("{}  ·  {}", d.etichetta(), tf("ultimo collegamento {0}", &[&quando]))).color(p.testo));
            });
        }
        if let Some(i) = revoca {
            self.revoca(i, f);
        }
        self.disegna_backup(ui, f);
    }
}

impl Scheda for Remoto {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Remoto"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn automazione_attiva(&self) -> bool {
        self.acceso() || self.sempre
    }

    fn riaccendi_da_sistema(&mut self, _f: &mut Finestra) {
        self.riaccendi();
    }

    fn si_perde_ripartendo(&self) -> bool {
        self.acceso() && !self.sempre
    }

    fn alla_chiusura(&mut self) {
        self.sempre = false; // solo qui: la scelta scritta resta
    }

    fn tic(&mut self, f: &mut Finestra) {
        self.riaccendi();
        // spento da solo (tempo scaduto)
        if self.servizio.as_ref().is_some_and(|s| !s.acceso()) {
            self.servizio = None;
            self.acceso_da = None;
            self.qr = None;
            invito::annulla();
            f.stato(t("Remoto spento: tempo scaduto."));
        }
        // il QR usato o scaduto si chiude; un telefono nuovo compare nell'elenco
        if let Some(q) = &self.qr
            && (Instant::now() >= q.scade || !invito::aperto())
        {
            self.qr = None;
            self.dispositivi = dispositivi::elenco();
        }
        if self.servizio.is_some() {
            // l'avanzamento e l'ultimo giro del backup arrivano dal telefono
            self.leggi_piani();
            f.ctx().request_repaint_after(Duration::from_secs(1));
        }
    }

    fn mostrata(&mut self, _f: &mut Finestra) {
        if vero() {
            self.dispositivi = dispositivi::elenco();
            self.radici = comandi::radici();
        }
        self.leggi_piani();
        self.vedi_condivisi();
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        // in una finestra bassa il riquadro del backup resterebbe sotto il bordo
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.contenuto(ui, f));
    }
}

#[path = "remoto_backup.rs"]
mod backup;
#[path = "remoto_schermate.rs"]
mod schermate;
#[path = "remoto_partite.rs"]
mod partite;

#[cfg(test)]
#[path = "prove/remoto.rs"]
mod prove;
