// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Segnala un problema»: il modulo in basso in ogni sezione, che manda al sito del progetto quello
//! che si legge e solo premendo «Invia»; e «Copia informazioni per la segnalazione», un testo breve
//! da incollare in una segnalazione su GitHub. Versione, sistema, lingua, aspetto, programmi
//! esterni trovati ed errori di questa sessione; mai percorsi personali (la cartella di casa e il
//! nome utente diventano `~` e `<utente>`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{RichText, TextEdit};
use organizer_core::{VERSIONE, ambiente, archivi, ffmpeg, lingua, pacchetti_linux, pdf_cbz, scheda_pc, segnala, t, tf};

use crate::diario;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::Finestra;
use crate::schermata::Schermata;
use crate::tema::{self, Tema};

/// Dove si aprono le segnalazioni.
pub const SEGNALAZIONI: &str = "https://github.com/mawlll/master-organizer/issues";

/// Il testo da copiare. `errori` = (sezione, messaggio) delle sezioni rotte in questa sessione.
pub fn rapporto(tema: Tema, errori: &[(String, String)]) -> String {
    let sistema = match ambiente::sistema() {
        ambiente::Sistema::Windows => "Windows".to_string(),
        _ => pacchetti_linux::nome_sistema(None),
    };
    let si_no = |c: bool| if c { "yes" } else { "no" };
    let mut righe = vec![
        format!("Master Organizer {VERSIONE}"),
        format!("System: {sistema} ({})", std::env::consts::ARCH),
        format!("Language: {}", lingua::attuale()),
        format!("Look: {}, {}", tema::aspetto().nome(), tema.nome()),
        format!("Edition: {}", if ambiente::portatile() { "portable" } else { "installed" }),
        format!("FFmpeg: {}", si_no(ffmpeg::programmi().is_some())),
        format!("Ghostscript: {}", si_no(pdf_cbz::trova_ghostscript().is_some())),
        format!("7-Zip: {}", si_no(archivi::sette_zip().is_some())),
    ];
    if ambiente::mac() {
        righe.push(format!("Homebrew: {}", si_no(pacchetti_linux::brew().is_some())));
    }
    if errori.is_empty() {
        righe.push("Errors in this session: none".to_string());
    } else {
        righe.push("Errors in this session:".to_string());
        righe.extend(errori.iter().map(|(s, m)| format!("- {s}: {}", anonimo(m))));
    }
    righe.join("\n")
}

/// Toglie dal testo la cartella di casa e il nome utente.
pub fn anonimo(testo: &str) -> String {
    let mut t = testo.to_string();
    let casa = ambiente::casa();
    for forma in [casa.display().to_string(), casa.display().to_string().replace('\\', "/")] {
        if forma.len() > 3 {
            t = t.replace(&forma, "~");
        }
    }
    for var in ["USERNAME", "USER"] {
        if let Some(nome) = ambiente::variabile_piena(var).filter(|n| n.len() > 2) {
            t = t.replace(&nome, "<user>");
        }
    }
    t
}

/// Il modulo di «Segnala un problema».
pub struct Modulo {
    pub descrizione: String,
    pub contatto: String,
    /// quello che si allega, senza e con i percorsi: si legge e si cambia prima di mandarlo
    pub rapporti: [String; 2],
    /// com'erano appena preparati
    pronti: [String; 2],
    /// allegare anche percorsi e nomi dei file; parte spento
    pub percorsi: bool,
    prepara: Option<Receiver<[String; 2]>>,
    invio: Option<Receiver<Result<String, String>>>,
    pub esito: Option<Result<String, String>>,
    /// il testo e' arrivato ma la schermata no
    foto_persa: Arc<AtomicBool>,
    /// allegare la schermata della finestra; parte spento
    pub allega: bool,
    pub foto: Option<Schermata>,
    /// la si sta prendendo: il modulo per quel momento non si disegna, se no coprirebbe tutto
    cattura: Option<Receiver<egui::ColorImage>>,
    attesa: u8,
}

/// Il risultato di un filo, se e' arrivato; `Err` se il filo si e' rotto.
fn arrivato<R>(r: &mut Option<Receiver<R>>) -> Option<Result<R, ()>> {
    let esito = match r.as_ref()?.try_recv() {
        Ok(v) => Ok(v),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(()),
    };
    *r = None;
    Some(esito)
}

impl Modulo {
    /// `sezione` = quella che si stava guardando; `errori` = le sezioni rotte.
    pub fn nuovo(sezione: &str, errori: Vec<(String, String)>, f: &Finestra) -> Modulo {
        let (manda, ricevi) = mpsc::channel();
        let (tema, ctx, sezione) = (f.tema(), f.ctx().clone(), sezione.to_string());
        std::thread::spawn(move || {
            let mut tutto = format!(
                "{}\nSection: {sezione}\n\n{}\nSession log:\n{}\n",
                rapporto(tema, &errori),
                scheda_pc::testo(&scheda_pc::leggi()),
                diario::sessione(25_000)
            );
            if let Some(prima) = diario::interrotta(12_000) {
                tutto.push_str(&format!("\nPrevious session, closed abruptly:\n{prima}\n"));
            }
            let tutto = segnala::senza_segreti(&tutto);
            // prima i percorsi interi, poi il nome utente: al contrario i percorsi non si riconoscono piu'
            let _ = manda.send([anonimo(&segnala::senza_percorsi(&tutto)), anonimo(&tutto)]);
            ctx.request_repaint();
        });
        let vuoti = || [String::new(), String::new()];
        Modulo { descrizione: String::new(), contatto: String::new(), rapporti: vuoti(), pronti: vuoti(), percorsi: false, prepara: Some(ricevi), invio: None, esito: None, allega: false, foto_persa: Arc::default(), foto: None, cattura: None, attesa: 0 }
    }

    /// Tutto quello che parte.
    pub fn testo(&self) -> String {
        let contatto = self.contatto.trim();
        let contatto = if contatto.is_empty() { "-" } else { contatto };
        format!("Master Organizer {VERSIONE}: problem report\n\n{}\n\nContact: {contatto}\n\n{}", self.descrizione.trim(), self.rapporti[usize::from(self.percorsi)])
    }

    fn salva(&self, f: &mut Finestra) {
        let Some(p) = crate::tabella::salva_file("master-organizer.txt", "txt", "txt") else { return };
        match std::fs::write(&p, self.testo()) {
            Ok(()) => f.stato(tf("Salvato: {0}", &[&p.display()])),
            Err(e) => f.mostra_errore(&t("Segnala un problema"), e),
        }
    }

    /// Disegna il modulo; vero quando si chiude.
    pub fn disegna(&mut self, ctx: &egui::Context, f: &mut Finestra) -> bool {
        if let Some(r) = arrivato(&mut self.prepara) {
            self.rapporti = r.unwrap_or_default();
            self.pronti = self.rapporti.clone();
        }
        if let Some(r) = arrivato(&mut self.invio) {
            let esito = r.unwrap_or_else(|()| Err("panic".to_string()));
            if esito.is_ok() {
                diario::dimentica_interrotta();
            }
            self.esito = Some(esito);
        }
        if let Some(r) = self.cattura.as_ref() {
            if let Ok(im) = r.try_recv() {
                self.foto = Some(Schermata::nuova(&im));
                self.cattura = None;
            } else {
                // due passaggi senza il modulo prima di scattare; se non arriva si lascia perdere
                self.attesa = self.attesa.saturating_add(1);
                if self.attesa == 2 {
                    self.scatta(ctx);
                } else if self.attesa > 120 {
                    (self.cattura, self.allega) = (None, false);
                }
                ctx.request_repaint();
                return false;
            }
        }
        let p = f.palette();
        let mut chiudi = false;
        let modale = egui::Modal::new(egui::Id::unique("organizer.segnala")).show(ctx, |ui| {
            ui.set_max_width(620.0);
            ui.label(RichText::new(t("Segnala un problema")).font(egui::FontId::new(15.0, crate::caratteri::forte())).color(p.testo));
            ui.add_space(6.0);
            if let Some(Ok(numero)) = &self.esito {
                ui.label(RichText::new(tf("Segnalazione inviata, grazie. Il suo numero: {0}", &[numero])).color(p.testo));
                if self.foto_persa.load(Ordering::SeqCst) {
                    ui.label(RichText::new(t("La schermata non è partita: è arrivato solo il testo.")).color(p.avviso()));
                }
                ui.add_space(10.0);
                chiudi = ui.add(Pulsante::new("OK", p).stile(Stile::Accento)).clicked();
                return;
            }
            let libero = self.invio.is_none();
            let alta = (ui.ctx().content_rect().height() - 260.0).max(200.0);
            egui::ScrollArea::vertical().id_salt("segnala_modulo").max_height(alta).show(ui, |ui| ui.add_enabled_ui(libero, |ui| {
                let detto = ui.label(RichText::new(t("Che cosa è successo? Scrivi cosa stavi facendo e cosa ti aspettavi.")).color(p.testo));
                ui.add(TextEdit::multiline(&mut self.descrizione).desired_rows(4).desired_width(f32::INFINITY).char_limit(4000)).labelled_by(detto.id);
                ui.add_space(4.0);
                let detto = ui.label(RichText::new(t("Un contatto, solo se vuoi una risposta")).color(p.tenue));
                ui.add(TextEdit::singleline(&mut self.contatto).desired_width(f32::INFINITY).char_limit(200)).labelled_by(detto.id);
                ui.add_space(4.0);
                let detto = ui.label(RichText::new(t("Rapporto allegato: puoi leggerlo, cambiarlo o cancellarlo")).color(p.tenue));
                ui.checkbox(&mut self.percorsi, t("Includi percorsi e nomi dei file: aiutano a capire il problema"));
                if self.prepara.is_some() {
                    ui.spinner();
                } else {
                    egui::ScrollArea::vertical().id_salt("segnala_rapporto").max_height(180.0).show(ui, |ui| {
                        ui.add(TextEdit::multiline(&mut self.rapporti[usize::from(self.percorsi)]).code_editor().char_limit(45_000).desired_rows(6).desired_width(f32::INFINITY)).labelled_by(detto.id);
                    });
                }
                if ui.checkbox(&mut self.allega, t("Allega una schermata della finestra")).changed() {
                    self.chiedi_foto();
                }
                if self.allega
                    && let Some(foto) = self.foto.as_mut()
                {
                    ui.label(RichText::new(t("Trascina sulla schermata per coprire di nero quello che non vuoi mandare.")).color(p.tenue));
                    foto.disegna(ui, &t("Allega una schermata della finestra"));
                    if ui.button(t("Scopri tutto")).clicked() {
                        foto.ricomincia();
                    }
                }
            }));
            ui.add_space(6.0);
            let spiega = t("Parte solo quello che leggi qui, verso il sito di Master Organizer: lo vede solo chi sviluppa il programma e si cancella dopo 180 giorni. Nome utente, indirizzi e codici segreti sono già tolti dal rapporto. Non scrivere password.");
            ui.label(RichText::new(spiega).color(p.muto));
            if let Some(Err(e)) = &self.esito {
                ui.label(RichText::new(tf("Segnalazione non inviata: {0}", &[e])).color(p.errore));
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pronto = libero && self.prepara.is_none() && !self.descrizione.trim().is_empty();
                if ui.add(Pulsante::new(t("Invia"), p).stile(Stile::Accento).attivo(pronto)).clicked() && pronto {
                    self.invia(ctx);
                }
                if ui.add(Pulsante::new(t("Salva in un file..."), p).attivo(self.prepara.is_none())).clicked() {
                    self.salva(f);
                }
                // mentre parte non si annulla piu': si aspetta l'esito
                chiudi |= ui.add(Pulsante::new(t("Annulla e chiudi"), p).attivo(libero)).clicked() && libero;
                if !libero {
                    ui.spinner();
                }
                ui.hyperlink_to("GitHub", SEGNALAZIONI);
            });
        });
        // con del testo scritto un clic fuori non lo butta via
        let scritto = self.invio.is_some() || !(self.descrizione.trim().is_empty() && self.contatto.trim().is_empty() && self.rapporti == self.pronti);
        let scritto = scritto && !matches!(self.esito, Some(Ok(_)));
        chiudi || (modale.should_close() && !scritto)
    }

    /// La spunta: la prima volta si prende la schermata, togliendola si butta.
    fn chiedi_foto(&mut self) {
        if !self.allega {
            self.foto = None;
        } else if self.foto.is_none() {
            let (_, ricevi) = mpsc::channel();
            (self.cattura, self.attesa) = (Some(ricevi), 0);
        }
    }

    fn scatta(&mut self, ctx: &egui::Context) {
        let (manda, ricevi) = mpsc::channel();
        self.cattura = Some(ricevi);
        let sveglia = ctx.clone();
        let richiesta = egui::ScreenshotCallback::new(move |immagine| {
            let [w, h] = immagine.resolution();
            let pixel = immagine.pixels().to_vec();
            if w * h == pixel.len() {
                let _ = manda.send(egui::ColorImage::new([w, h], pixel));
            }
            sveglia.request_repaint();
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(richiesta));
    }

    fn invia(&mut self, ctx: &egui::Context) {
        let (manda, ricevi) = mpsc::channel();
        let (testo, ctx) = (self.testo(), ctx.clone());
        let foto = self.foto.as_ref().filter(|_| self.allega).and_then(Schermata::png);
        self.esito = None;
        self.invio = Some(ricevi);
        let persa = Arc::clone(&self.foto_persa);
        persa.store(self.allega && foto.is_none(), Ordering::SeqCst);
        std::thread::spawn(move || {
            let esito = segnala::invia(&testo).inspect(|numero| {
                // il testo e' arrivato: se la schermata non passa, la segnalazione resta valida
                if let Some(png) = foto {
                    persa.store(segnala::invia_foto(numero, png).is_err(), Ordering::SeqCst);
                }
            });
            let _ = manda.send(esito);
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    use organizer_core::prova::Prova;
    use organizer_core::rete::{Completa, CompletaFinta, Richiesta};
    use std::sync::{Arc, Mutex};

    use crate::banco;

    #[test]
    fn dal_pulsante_in_basso_parte_solo_quello_che_si_legge() {
        let p = Prova::nuova();
        let arrivati: Arc<Mutex<Vec<String>>> = Arc::default();
        let a = Arc::clone(&arrivati);
        let sito: CompletaFinta = Arc::new(move |r: &Richiesta| {
            a.lock().unwrap().push(String::from_utf8(r.corpo.clone().unwrap()).unwrap());
            Ok(Completa { codice: 200, riprova_dopo: None, corpo: br#"{"numero":"ABC234"}"#.to_vec() })
        });
        p.ambiente("USERNAME", Some("anna"));
        p.innesta("rete.completa", sito);
        p.innesta("scheda_pc.leggi", Vec::<scheda_pc::Gruppo>::new());
        let mut h = banco::apri("Rinomina");
        diario::annota("Errore: C:\\Users\\anna\\diario.txt: os error 5");
        banco::premi(&mut h, &t("Segnala un problema"));
        let aspetta = |h: &mut egui_kittest::Harness<'_, banco::Banco>, si: &dyn Fn(&Modulo) -> bool| {
            for _ in 0..500 {
                h.step();
                if h.state().app.as_ref().unwrap().segnala.as_ref().is_some_and(si) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("mai pronto");
        };
        aspetta(&mut h, &|m| m.prepara.is_none());
        assert!(arrivati.lock().unwrap().is_empty(), "aprire il modulo non manda niente");
        h.state_mut().app.as_mut().unwrap().segnala.as_mut().unwrap().descrizione = "non rinomina".into();
        h.step();
        banco::premi(&mut h, &t("Invia"));
        aspetta(&mut h, &|m| m.esito.is_some());
        let v = arrivati.lock().unwrap().clone();
        assert_eq!(v.len(), 1);
        assert!(v[0].starts_with("Master Organizer") && v[0].contains("non rinomina") && v[0].contains("Section: Rinomina"), "{}", v[0]);
        assert!(v[0].contains("<path.txt>: os error 5") && !v[0].contains("anna"), "{}", v[0]);
        // le azioni di questa sessione ci sono; con la spunta anche i percorsi, mai il nome utente
        assert!(v[0].contains("section: Rinomina") && v[0].contains("click: "), "{}", v[0]);
        let m = h.state_mut().app.as_mut().unwrap().segnala.as_mut().unwrap();
        m.percorsi = true;
        assert!(m.testo().contains(r"C:\Users\<user>\diario.txt"), "{}", m.testo());
    }

    #[test]
    fn niente_percorsi_personali() {
        let p = Prova::nuova();
        p.casa(std::path::Path::new("C:/Users/mario"));
        p.ambiente("USERNAME", Some("mario"));
        let r = rapporto(Tema::Scuro, &[("Rinomina".into(), "panic in C:/Users/mario/foto: mario".into())]);
        assert!(r.starts_with(&format!("Master Organizer {VERSIONE}")));
        assert!(r.contains("- Rinomina: panic in ~/foto: <user>"), "{r}");
        assert!(!r.contains("mario"), "{r}");
        assert!(r.contains("Edition: "));
    }
}
