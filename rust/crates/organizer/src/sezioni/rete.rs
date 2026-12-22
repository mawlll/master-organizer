// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rete: quanto passa adesso in scaricamento e caricamento (col grafico degli ultimi due minuti),
//! i dati delle schede di rete, i programmi collegati a internet e la prova della velocita'.
//! I numeri si leggono dal computer; in rete ci va solo la prova, e solo se la si avvia.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, RichText, Sense, Stroke, Ui, pos2, vec2};
use organizer_core::analisi::misura;
use organizer_core::rete_pc::velocita::{self, Fase, Prova};
use organizer_core::rete_pc::{self, CAMPIONI, Contatore, collegati, in_bit, ookla, storico};
use organizer_core::base::Ferma;
use organizer_core::{t, tf};

use super::scheda_pc::voci;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::Tabella;
use crate::tema::Palette;

/// Ogni quanto si leggono i contatori.
const OGNI: Duration = Duration::from_secs(1);
const ALTEZZA: f32 = 150.0;

pub struct Rete {
    pub campi: Campi,
    pub contatore: Contatore,
    pub schede: Vec<rete_pc::Scheda>,
    pub collegati: Option<Vec<collegati::Collegato>>,
    pub prova: Option<Prova>,
    /// le prove passate, dalla piu' vecchia
    pub storico: Vec<storico::Voce>,
    /// la prova in corso, aggiornata dal filo che la fa
    vivo: Arc<Mutex<Option<(Fase, f64)>>>,
    arriva: Option<Receiver<(Instant, Vec<rete_pc::Scheda>)>>,
    chiesto: Option<Instant>,
}

impl Default for Rete {
    fn default() -> Self {
        Rete {
            campi: Campi::nuovi().con_spunta("tutte", false),
            contatore: Contatore::default(),
            schede: Vec::new(),
            collegati: None,
            prova: None,
            storico: Vec::new(),
            vivo: Arc::default(),
            arriva: None,
            chiesto: None,
        }
    }
}

impl Rete {
    /// Prende la lettura arrivata e ne chiede un'altra quando e' ora. Si legge in un altro filo: su
    /// alcuni sistemi servono programmi esterni, e la finestra non deve scattare.
    /// Torna l'ora della lettura, quando ne e' arrivata una nuova.
    pub fn campiona(&mut self, ctx: &egui::Context) -> Option<Instant> {
        let mut nuova = None;
        match self.arriva.as_ref().map(Receiver::try_recv) {
            Some(Ok((quando, schede))) => {
                self.contatore.campione(&schede, quando);
                self.schede = schede;
                nuova = Some(quando);
                self.arriva = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.arriva = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        if self.arriva.is_none() && self.chiesto.is_none_or(|q| q.elapsed() >= OGNI) {
            self.chiesto = Some(Instant::now());
            let (manda, ricevi) = channel();
            let ctx = ctx.clone();
            let filo = std::thread::Builder::new().name("organizer: rete".into()).spawn(move || {
                let schede = rete_pc::schede();
                let _ = manda.send((Instant::now(), schede));
                ctx.request_repaint();
            });
            if filo.is_ok() {
                self.arriva = Some(ricevi);
            }
        }
        ctx.request_repaint_after(OGNI);
        nuova
    }

    pub fn leggi_collegati(&mut self, f: &mut Finestra) {
        f.in_fondo::<Rete, Vec<collegati::Collegato>>(
            &t("Programmi collegati"),
            false,
            |_, _| Ok(collegati::collegati()),
            |s, v, f| {
                f.stato(tf("{0} programmi collegati a internet.", &[&v.len()]));
                s.collegati = Some(v);
            },
        );
    }

    /// La prova con Speedtest di Ookla; se il suo programma manca, prima si propone di metterlo.
    pub fn prova_velocita(&mut self, f: &mut Finestra) {
        f.in_fondo::<Rete, bool>(&t("Prova della velocità"), false, |_, _| Ok(ookla::trova().is_some()), |s, c_e, f| s.chiedi_prova(f, c_e));
    }

    fn chiedi_prova(&mut self, f: &mut Finestra, c_e: bool) {
        let titolo = t("Prova della velocità");
        if c_e {
            let domanda = tf(
                "La prova usa Speedtest di Ookla: scambia dati con un server vicino per circa mezzo minuto e su una linea veloce può consumare più di 1 GB. Ookla riceve il tuo indirizzo IP e i dati della prova.\n\nCon Sì accetti la sua licenza (uso personale) e la sua informativa: {0}\n\nAvviare?",
                &[&format!("{}  {}", ookla::LICENZA, ookla::INFORMATIVA)],
            );
            f.chiedi::<Rete>(&titolo, domanda, |s, f| s.avvia_prova(f, "Ookla", ookla::prova));
        } else if organizer_core::ambiente::windows() {
            let domanda = tf(
                "Serve Speedtest di Ookla, che su questo computer non c'è. È gratuito per uso personale; installandolo ne accetti la licenza: {0}\n\nInstallarlo adesso con winget?",
                &[&ookla::LICENZA],
            );
            f.chiedi::<Rete>(&titolo, domanda, |_, f| {
                f.in_fondo::<Rete, Result<bool, String>>(
                    &t("Installo Speedtest di Ookla"),
                    true,
                    |ferma, _| Ok(ookla::installa(ferma).map(|()| ookla::trova().is_some())),
                    |s, esito, f| match esito {
                        Ok(true) => s.chiedi_prova(f, true),
                        Ok(false) => f.attenzione(&t("Prova della velocità"), t("Speedtest di Ookla non è installato")),
                        Err(e) => f.attenzione(&t("Prova della velocità"), tf("La prova non è riuscita: {0}", &[&e])),
                    },
                );
            });
        } else {
            let domanda = t("Serve Speedtest di Ookla, che su questo computer non c'è. Aprire la sua pagina ufficiale per installarlo?");
            f.chiedi::<Rete>(&titolo, domanda, |_, f| {
                if let Err(e) = organizer_core::processo::apri_indirizzo(ookla::PAGINA) {
                    f.errore(&t("Prova della velocità"), e.to_string());
                }
            });
        }
    }

    /// La prova senza programmi in piu', con speed.cloudflare.com.
    pub fn prova_cloudflare(&mut self, f: &mut Finestra) {
        let domanda = tf(
            "La prova scambia dati con {0} (Cloudflare) per una ventina di secondi: può consumare fino a {1}. Il servizio vede il tuo indirizzo IP.\n\nAvviare?",
            &[&velocita::HOST, &misura(2.0 * velocita::TETTO as f64)],
        );
        f.chiedi::<Rete>(&t("Prova della velocità"), domanda, |s, f| s.avvia_prova(f, "Cloudflare", velocita::prova));
    }

    fn avvia_prova(&mut self, f: &mut Finestra, servizio: &'static str, prova: fn(&Ferma, velocita::Avanti) -> organizer_core::Esito<Prova>) {
        let vivo = Arc::clone(&self.vivo);
        let ctx = f.ctx().clone();
        self.prova = None;
        f.in_fondo::<Rete, Result<Prova, String>>(
            &t("Prova della velocità"),
            true,
            move |ferma, _| {
                let avanti = |fase, quanto| {
                    *vivo.lock().unwrap_or_else(PoisonError::into_inner) = Some((fase, quanto));
                    ctx.request_repaint();
                };
                let esito = prova(ferma, &avanti);
                *vivo.lock().unwrap_or_else(PoisonError::into_inner) = None;
                match esito {
                    Err(organizer_core::Errore::Annullato) => Err(organizer_core::Errore::Annullato),
                    altro => Ok(altro.map_err(|e| e.to_string())),
                }
            },
            move |s, esito, f| match esito {
                Ok(p) => {
                    match storico::aggiungi(&p, chrono::Utc::now().timestamp(), servizio) {
                        Ok(v) => s.storico = v,
                        Err(e) => f.mostra_errore(&t("Prova della velocità"), e),
                    }
                    f.stato(t("Prova della velocità finita."));
                    s.prova = Some(p);
                }
                Err(e) => f.attenzione(&t("Prova della velocità"), tf("La prova non è riuscita: {0}", &[&e])),
            },
        );
    }

    /// Le schede mostrate: quelle da cui passa internet, o tutte.
    pub fn mostrate(&self) -> impl Iterator<Item = &rete_pc::Scheda> {
        let tutte = self.campi.spunta("tutte") || !self.schede.iter().any(|s| s.attiva && !s.gateway.is_empty());
        self.schede.iter().filter(move |s| tutte || (s.attiva && !s.gateway.is_empty()))
    }

    /// I dati delle schede mostrate, come testo.
    pub fn testo(&self) -> String {
        let mut righe = Vec::new();
        for s in self.mostrate() {
            righe.push(s.nome.clone());
            righe.extend(dati(s).into_iter().map(|(k, v)| format!("  {k}: {v}")));
            righe.push(String::new());
        }
        righe.join("\n")
    }

    fn risultato(&self, ui: &mut Ui, p: &Palette) {
        let vivo = *self.vivo.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((fase, quanto)) = vivo {
            let nome = match fase {
                Fase::Ritardo => t("Misuro il ritardo..."),
                Fase::Giu => tf("Scarico: {0}", &[&in_bit(quanto)]),
                Fase::Su => tf("Carico: {0}", &[&in_bit(quanto)]),
            };
            ui.label(RichText::new(nome).size(18.0).color(p.accento));
            return;
        }
        let Some(r) = &self.prova else { return };
        ui.horizontal_wrapped(|ui| {
            let numero = |ui: &mut Ui, nome: String, valore: String| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(nome).color(p.tenue));
                    ui.label(RichText::new(valore).size(20.0).strong().color(p.testo));
                });
                ui.add_space(24.0);
            };
            numero(ui, t("Scaricamento"), in_bit(r.giu));
            numero(ui, t("Caricamento"), in_bit(r.su));
            if let Some(ms) = r.ritardo {
                numero(ui, t("Ritardo"), format!("{ms:.0} ms"));
            }
        });
        let mut coda = tf("Dati usati dalla prova: {0}.", &[&misura(r.usati as f64)]);
        if !r.ip.is_empty() {
            coda = format!("{} {coda}", tf("Indirizzo pubblico: {0} ({1}).", &[&r.ip, &r.paese]));
        }
        if !r.server.is_empty() {
            coda = format!("{} {coda}", tf("Server: {0}.", &[&r.server]));
        }
        ui.add(egui::Label::new(RichText::new(coda).color(p.muto)).wrap());
        if !r.pagina.is_empty() {
            ui.hyperlink_to(t("Il risultato su speedtest.net"), &r.pagina);
        }
    }
}

impl Rete {
    fn cancella_storico(&mut self, f: &mut Finestra) {
        f.chiedi::<Rete>(&t("Prova della velocità"), t("Cancellare lo storico delle prove? Non si può recuperare."), |s, f| {
            match storico::cancella() {
                Ok(()) => s.storico.clear(),
                Err(e) => f.mostra_errore(&t("Prova della velocità"), e),
            }
        });
    }

    /// Lo storico: il grafico delle ultime prove e le ultime dieci, la piu' nuova in cima.
    fn passate(&mut self, ui: &mut Ui, p: &Palette, f: &mut Finestra) {
        if self.storico.is_empty() {
            return;
        }
        ui.add_space(8.0);
        titolo(ui, p, t("Prove passate"));
        let ultime = &self.storico[self.storico.len().saturating_sub(30)..];
        if ultime.len() > 1 {
            let (rect, risposta) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
            let painter = ui.painter().with_clip_rect(rect);
            painter.rect_filled(rect, 8.0, p.carta);
            let dentro = rect.shrink2(vec2(10.0, 12.0));
            let massimo = ultime.iter().map(|x| x.giu.max(x.su)).fold(1.0, f64::max);
            let punto = |i: usize, v: f64| {
                let x = dentro.left() + dentro.width() * i as f32 / (ultime.len() - 1) as f32;
                pos2(x, dentro.bottom() - dentro.height() * (v / massimo) as f32)
            };
            for (colore, quale) in [(p.accento, true), (p.testo, false)] {
                let punti: Vec<_> = ultime.iter().enumerate().map(|(i, x)| punto(i, if quale { x.giu } else { x.su })).collect();
                for q in &punti {
                    painter.circle_filled(*q, 2.5, colore);
                }
                painter.add(egui::Shape::line(punti, Stroke::new(1.5, colore)));
            }
            painter.text(dentro.left_top(), Align2::LEFT_TOP, in_bit(massimo), FontId::proportional(11.5), p.tenue);
            let detto = tf("Scaricamento e caricamento delle ultime {0} prove", &[&ultime.len()]);
            risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &detto));
        }
        egui::Grid::new("rete.storico").num_columns(5).spacing([18.0, 3.0]).show(ui, |ui| {
            for x in self.storico.iter().rev().take(10) {
                let quando = chrono::DateTime::from_timestamp(x.quando, 0)
                    .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
                    .unwrap_or_default();
                ui.label(RichText::new(quando).color(p.tenue));
                ui.label(RichText::new(format!("\u{2193} {}", in_bit(x.giu))).color(p.testo));
                ui.label(RichText::new(format!("\u{2191} {}", in_bit(x.su))).color(p.testo));
                ui.label(RichText::new(x.ritardo.map(|ms| format!("{ms:.0} ms")).unwrap_or_default()).color(p.testo));
                ui.label(RichText::new(&x.servizio).color(p.muto));
                ui.end_row();
            }
        });
        if ui.button(t("Cancella lo storico")).clicked() {
            self.cancella_storico(f);
        }
    }
}

/// I dati di una scheda: etichetta e valore, solo quelli che ci sono.
fn dati(s: &rete_pc::Scheda) -> Vec<(String, String)> {
    let mut v = vec![(t("Stato"), if s.attiva { t("collegata") } else { t("non collegata") })];
    for (nome, valore) in [
        (t("Indirizzi"), s.indirizzi.join(", ")),
        (t("Router"), s.gateway.join(", ")),
        (t("DNS"), s.dns.join(", ")),
        (t("Indirizzo MAC"), s.mac.clone()),
        (t("Velocità del collegamento"), if s.collegamento > 0 { in_bit(s.collegamento as f64 / 8.0) } else { String::new() }),
    ] {
        if !valore.is_empty() {
            v.push((nome, valore));
        }
    }
    v.push((
        t("Da quando è acceso"),
        tf("{0} ricevuti, {1} inviati", &[&misura(s.ricevuti as f64), &misura(s.inviati as f64)]),
    ));
    v
}

/// Il grafico degli ultimi due minuti, il campione piu' nuovo a destra.
fn grafico(ui: &mut Ui, p: &Palette, c: &Contatore) {
    let (rect, risposta) = ui.allocate_exact_size(vec2(ui.available_width(), ALTEZZA), Sense::hover());
    let adesso = tf("Scaricamento {0}, caricamento {1}", &[&in_bit(c.adesso.giu), &in_bit(c.adesso.su)]);
    risposta.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &adesso));
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 8.0, p.carta);
    let dentro = rect.shrink2(vec2(8.0, 12.0));
    // almeno 1 Mbit/s di scala: il chiacchiericcio a riposo non deve sembrare un picco
    let massimo = c.storia.iter().map(|x| x.giu.max(x.su)).fold(125_000.0, f64::max);
    for i in 0..=2 {
        let y = dentro.top() + dentro.height() * i as f32 / 2.0;
        painter.hline(dentro.x_range(), y, Stroke::new(1.0, p.linea));
    }
    let punto = |i: usize, v: f64| {
        let da_destra = (c.storia.len() - 1 - i) as f32 / (CAMPIONI - 1) as f32;
        pos2(dentro.right() - dentro.width() * da_destra, dentro.bottom() - dentro.height() * (v / massimo) as f32)
    };
    let giu: Vec<_> = c.storia.iter().enumerate().map(|(i, x)| punto(i, x.giu)).collect();
    let su: Vec<_> = c.storia.iter().enumerate().map(|(i, x)| punto(i, x.su)).collect();
    let fondo: Color32 = p.accento.gamma_multiply(0.18);
    for w in giu.windows(2) {
        if let [a, b] = w {
            let pezzo = vec![*a, *b, pos2(b.x, dentro.bottom()), pos2(a.x, dentro.bottom())];
            painter.add(egui::Shape::convex_polygon(pezzo, fondo, Stroke::NONE));
        }
    }
    painter.add(egui::Shape::line(giu, Stroke::new(2.0, p.accento)));
    painter.add(egui::Shape::line(su, Stroke::new(2.0, p.testo)));
    let piccolo = FontId::proportional(11.5);
    painter.text(dentro.left_top() + vec2(2.0, 1.0), Align2::LEFT_TOP, in_bit(massimo), piccolo, p.tenue);
}

/// «▬ Scaricamento 12,3 Mbit/s (1,5 MB/s)», col colore della sua linea.
fn legenda(ui: &mut Ui, p: &Palette, colore: Color32, nome: &str, adesso: f64, massimo: f64) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 10.0), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(3.0, colore));
            ui.label(RichText::new(nome).color(p.tenue));
        });
        ui.label(RichText::new(in_bit(adesso)).size(22.0).strong().color(p.testo));
        let coda = tf("{0}/s, massimo {1}", &[&misura(adesso), &in_bit(massimo)]);
        ui.label(RichText::new(coda).size(12.0).color(p.muto));
    });
    ui.add_space(36.0);
}

impl Scheda for Rete {
    fn titolo(&self) -> &'static str {
        "Rete"
    }

    fn sezione(&self) -> &'static str {
        "Rete"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        // un file illeggibile si mostra come vuoto: la prossima prova lo rifa'
        self.storico = storico::leggi().unwrap_or_default();
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campiona(f.ctx());
        match Tabella::<()>::pulsanti(ui, p, &["Programmi collegati", "Copia i dati", "Prova con Cloudflare", "Prova la velocità"], true) {
            Some(0) => self.leggi_collegati(f),
            Some(1) => {
                f.ctx().copy_text(self.testo());
                f.stato(t("Dati di rete copiati."));
            }
            Some(2) => self.prova_cloudflare(f),
            Some(3) => self.prova_velocita(f),
            _ => {}
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.risultato(ui, p);
            self.passate(ui, p, f);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let c = &self.contatore;
                legenda(ui, p, p.accento, &t("Scaricamento"), c.adesso.giu, c.massimo.giu);
                legenda(ui, p, p.testo, &t("Caricamento"), c.adesso.su, c.massimo.su);
            });
            grafico(ui, p, &self.contatore);
            let passati = tf(
                "Ultimi due minuti. Da quando guardi: {0} ricevuti, {1} inviati.",
                &[&misura(self.contatore.ricevuti as f64), &misura(self.contatore.inviati as f64)],
            );
            ui.label(RichText::new(passati).color(p.muto));
            ui.add_space(12.0);
            if let Some(v) = &self.collegati {
                titolo(ui, p, t("Programmi collegati"));
                if v.is_empty() {
                    ui.label(RichText::new(t("Nessun collegamento aperto verso internet.")).color(p.tenue));
                }
                let righe: Vec<(String, String)> = v
                    .iter()
                    .map(|c| {
                        let nome = if c.programma.is_empty() { t("(programma di un altro utente)") } else { c.programma.clone() };
                        let mut dove = c.remoti.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
                        if c.remoti.len() > 4 {
                            dove.push_str(", ...");
                        }
                        (nome, format!("{}  -  {dove}", c.quanti))
                    })
                    .collect();
                voci(ui, p, "collegati", &righe);
                ui.add_space(12.0);
            }
            titolo(ui, p, t("Schede di rete"));
            self.campi.casella(ui, "tutte", &t("Mostra anche quelle virtuali e non collegate"));
            for (i, s) in self.mostrate().enumerate() {
                ui.add_space(6.0);
                ui.label(RichText::new(&s.nome).strong().color(p.testo));
                voci(ui, p, &format!("scheda{i}"), &dati(s));
            }
        });
    }
}

fn titolo(ui: &mut Ui, p: &Palette, testo: String) {
    ui.label(RichText::new(testo).size(15.0).strong().color(p.testo));
    ui.add_space(4.0);
}

#[cfg(test)]
#[path = "prove/rete.rs"]
mod prove;
