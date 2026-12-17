// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Backup: copie con versioni datate di una o piu' cartelle in una destinazione. Ogni processo ha
//! il suo semaforo (verde = versione di meno di 2 giorni). «Esegui ora» mostra prima cosa copia;
//! i file invariati diventano hard link alla versione prima. Le versioni in piu' vanno in
//! «_da_svuotare» (non nel Cestino di sistema, troppo piccolo); «Svuota…» le cancella per sempre
//! dopo una domanda che parte da «No». Il ripristino scrive sempre in una cartella nuova:
//! l'originale non si tocca.

use std::path::PathBuf;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::backup::{
    self as bk, Anteprima, AnteprimaRipristino, Conserva, Processo, Rapporto, Semaforo, Stato,
};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Richiesta, Scheda};
use crate::tabella::{Come, Tabella};

const TITOLO: &str = "Backup";
/// I pulsanti sopra l'elenco delle versioni, nell'ordine di `disegna`.
const AZIONI: [&str; 6] = [
    segna("Esegui ora"),
    segna("Verifica completa"),
    segna("Ripristina…"),
    segna("Pianifica…"),
    segna("Calcola lo spazio"),
    segna("Svuota…"),
];

pub struct Backup {
    pub campi: Campi,
    /// le origini del processo che si sta scrivendo
    pub origini: Vec<PathBuf>,
    pub processi: Vec<Processo>,
    pub stati: Vec<Stato>,
    /// l'id del processo scelto nell'elenco
    pub scelto: Option<String>,
    /// le versioni del processo scelto (nome della versione)
    pub tab: Tabella<String>,
}

impl Default for Backup {
    fn default() -> Self {
        let c = Conserva::default();
        let mut s = Backup {
            campi: Campi::nuovi()
                .con_testo("nome", "")
                .con_testo("origine", "")
                .con_testo("destinazione", "")
                .con_testo("giornaliere", &c.giornaliere.to_string())
                .con_testo("settimanali", &c.settimanali.to_string())
                .con_testo("mensili", &c.mensili.to_string())
                .con_testo("ripristino", "")
                .con_testo("sotto", "")
                .fuori_firma(&[
                    "nome",
                    "origine",
                    "destinazione",
                    "giornaliere",
                    "settimanali",
                    "mensili",
                    "ripristino",
                    "sotto",
                ]),
            origini: Vec::new(),
            processi: Vec::new(),
            stati: Vec::new(),
            scelto: None,
            tab: Tabella::new(&["versione", "file", "dimensione"], &[220.0, 100.0, 120.0]),
        };
        s.ricarica();
        s
    }
}

/// I collaudi senza cartella dati di prova non toccano i backup veri.
fn vero() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

/// L'eta' dell'ultima versione in parole.
fn eta(ore: Option<f64>) -> String {
    match ore {
        None => t("nessuna versione"),
        Some(h) if h < 48.0 => tf("{0} ore fa", &[&format!("{:.0}", h.max(0.0))]),
        Some(h) => tf("{0} giorni fa", &[&format!("{:.0}", h / 24.0)]),
    }
}

impl Backup {
    /// Rilegge i processi, il loro stato (senza misurare lo spazio) e le versioni dello scelto.
    pub fn ricarica(&mut self) {
        if !vero() {
            return;
        }
        self.processi = bk::carica();
        self.stati = bk::stati(false);
        if self.scelto.as_ref().is_some_and(|id| !self.processi.iter().any(|p| &p.id == id)) {
            self.scelto = None;
        }
        self.riempi_versioni();
    }

    fn corrente(&self) -> Option<Processo> {
        let id = self.scelto.as_ref()?;
        self.processi.iter().find(|p| &p.id == id).cloned()
    }

    fn riempi_versioni(&mut self) {
        self.tab.svuota_tenendo_firma();
        let Some(p) = self.corrente() else { return };
        for v in bk::versioni(&p).into_iter().rev() {
            let (file, byte) = bk::leggi_manifest(&v.percorso).map_or((0, 0), |m| (m.file.len(), m.byte()));
            let valori = vec![v.nome.clone(), file.to_string(), misura(byte as f64)];
            self.tab.aggiungi(v.nome, valori, Come::spenta());
        }
    }

    /// Sceglie un processo dell'elenco e ne mette i valori nei campi.
    pub fn usa(&mut self, id: &str) {
        let Some(p) = self.processi.iter().find(|p| p.id == id).cloned() else { return };
        self.campi.metti_testo("nome", &p.nome);
        self.campi.metti_testo("destinazione", &p.destinazione.display().to_string());
        self.campi.metti_testo("giornaliere", &p.conserva.giornaliere.to_string());
        self.campi.metti_testo("settimanali", &p.conserva.settimanali.to_string());
        self.campi.metti_testo("mensili", &p.conserva.mensili.to_string());
        self.origini.clone_from(&p.origini);
        self.scelto = Some(p.id);
        self.riempi_versioni();
    }

    pub fn aggiungi_origine(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("origine", f, "cartella") else { return };
        if !self.origini.contains(&c) {
            self.origini.push(c);
        }
        self.campi.metti_testo("origine", "");
    }

    /// Il processo scritto nei campi (senza id).
    fn dai_campi(&self, f: &mut Finestra) -> Option<Processo> {
        if self.origini.is_empty() {
            f.avviso(&t(TITOLO), t("Scegli almeno una cartella da salvare."));
            return None;
        }
        let destinazione = self.campi.cartella_valida("destinazione", f, "cartella")?;
        let numero = |nome: &str| self.campi.testo(nome).trim().parse::<u32>().ok().filter(|n| *n <= 999);
        let (Some(giornaliere), Some(settimanali), Some(mensili)) =
            (numero("giornaliere"), numero("settimanali"), numero("mensili"))
        else {
            f.avviso(&t(TITOLO), t("Versioni da tenere: numeri da 0 a 999."));
            return None;
        };
        let mut nome = self.campi.testo("nome").trim().to_string();
        if nome.is_empty() {
            nome = self.origini.first().map(|o| organizer_core::base::nome(o)).unwrap_or_default();
            nome = nome.chars().take(organizer_core::impostazioni::NOME_MAX).collect();
        }
        let mut p = Processo::nuovo(&nome, &self.origini, &destinazione);
        p.id = String::new();
        p.conserva = Conserva { giornaliere, settimanali, mensili };
        Some(p)
    }

    fn salva(&mut self, p: Processo, f: &mut Finestra) {
        match bk::metti(p) {
            Ok(p) => {
                self.scelto = Some(p.id);
                self.ricarica();
                f.stato(t("Backup salvato."));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    pub fn aggiungi(&mut self, f: &mut Finestra) {
        if let Some(p) = self.dai_campi(f) {
            self.salva(p, f);
        }
    }

    /// Salva i campi sul processo scelto (stesso id).
    pub fn modifica(&mut self, f: &mut Finestra) {
        let Some(vecchio) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        if let Some(p) = self.dai_campi(f) {
            self.salva(Processo { id: vecchio.id, cartella: String::new(), ..p }, f);
        }
    }

    /// Toglie il processo dall'elenco: i backup fatti restano nella destinazione.
    pub fn togli(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        let domanda = tf("Togliere «{0}» dall'elenco? I backup già fatti restano nella destinazione.", &[&p.nome]);
        f.chiedi::<Backup>(&t(TITOLO), domanda, move |s, f| match bk::togli(&p.id) {
            Ok(_) => {
                s.scelto = None;
                s.ricarica();
                f.stato(t("Backup tolto dall'elenco."));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        });
    }

    /// «Esegui ora»: prima l'anteprima, poi la conferma col riassunto, poi il giro.
    pub fn esegui_ora(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        f.in_fondo::<Backup, Anteprima>(&t(TITOLO), true, move |ferma, _| bk::anteprima(&p, Some(ferma)), |_, a, f| {
            let mut domanda = tf(
                "Fare adesso una versione nuova di «{0}»?\n\nFile: {1} ({2}).\nDa copiare: {3} ({4}).\nInvariati, collegati alla versione prima: {5}.",
                &[
                    &a.processo.nome,
                    &a.file,
                    &misura(a.byte_totali as f64),
                    &a.da_copiare,
                    &misura(a.byte_da_copiare as f64),
                    &a.da_collegare,
                ],
            );
            if !a.hard_link {
                domanda.push_str("\n\n");
                domanda.push_str(&t("Il disco della destinazione non sa fare gli hard link: ogni versione è una copia piena."));
            }
            if let Some(l) = a.libero {
                domanda.push('\n');
                domanda.push_str(&tf("Spazio libero nella destinazione: {0}.", &[&misura(l as f64)]));
            }
            if !a.interrotte.is_empty() {
                domanda.push('\n');
                domanda.push_str(&tf("Versioni interrotte che vanno in «_da_svuotare»: {0}.", &[&a.interrotte.len()]));
            }
            if !a.da_potare.is_empty() {
                domanda.push('\n');
                domanda.push_str(&tf(
                    "Versioni vecchie che vanno in «_da_svuotare» se il giro riesce del tutto: {0}.",
                    &[&a.da_potare.len()],
                ));
            }
            for x in &a.future {
                domanda.push('\n');
                domanda.push_str(&tf("Versione con una data nel futuro, ignorata (orologio del PC?): {0}", &[x]));
            }
            let p = a.processo.clone();
            f.chiedi::<Backup>(&t(TITOLO), domanda, move |_, f| {
                f.in_fondo::<Backup, Rapporto>(
                    &t(TITOLO),
                    true,
                    move |ferma, av| {
                        let g = av.come_fn();
                        bk::esegui(&p, bk::Opzioni::default(), Some(ferma), Some(&g))
                    },
                    |s, r, f| {
                        s.ricarica();
                        f.stato(super::con_cloud(bk::in_breve(&r), r.solo_cloud.len()));
                        let mut problemi: Vec<String> = r.avvisi.clone();
                        problemi.extend(r.non_riusciti.iter().cloned());
                        problemi.extend(r.illeggibili.iter().map(|x| format!("{}: {}", x.percorso, x.motivo)));
                        if let Some(v) = &r.verifica {
                            problemi.extend(v.rovinati.iter().cloned());
                        }
                        if !problemi.is_empty() {
                            let righe: Vec<String> = problemi.into_iter().take(20).collect();
                            f.attenzione(&t(TITOLO), righe.join("\n"));
                        }
                    },
                );
            });
        });
    }

    /// La versione scelta nell'elenco (una sola).
    fn versione_scelta(&self, f: &mut Finestra) -> Option<String> {
        match self.tab.selezionate().as_slice() {
            [i] => self.tab.righe.get(*i).map(|r| r.ogg.clone()),
            _ => {
                f.avviso(&t(TITOLO), t("Scegli una versione nell'elenco."));
                None
            }
        }
    }

    /// «Verifica completa» della versione scelta: rilegge ogni file.
    pub fn verifica(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        let Some(nome) = self.versione_scelta(f) else { return };
        f.in_fondo::<Backup, bk::Verifica>(
            &t("Verifica completa"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                bk::verifica(&p, &nome, true, Some(ferma), Some(&g))
            },
            |_, v, f| {
                f.stato(tf("Verificati {0}, rovinati {1}.", &[&v.controllati, &v.rovinati.len()]));
                if !v.rovinati.is_empty() {
                    let righe: Vec<String> = v.rovinati.iter().take(20).cloned().collect();
                    f.attenzione(&t(TITOLO), righe.join("\n"));
                }
            },
        );
    }

    /// «Ripristina…»: la versione scelta in una cartella nuova, dopo l'anteprima.
    pub fn ripristina(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        let Some(nome) = self.versione_scelta(f) else { return };
        let dove = self.campi.testo("ripristino").trim().trim_matches('"').to_string();
        if dove.is_empty() {
            f.avviso(&t(TITOLO), t("Scegli la cartella nuova dove ripristinare."));
            return;
        }
        let sotto = self.campi.testo("sotto").trim().to_string();
        let sotto = (!sotto.is_empty()).then_some(sotto);
        let a = match bk::anteprima_ripristino(&p, &nome, sotto.as_deref(), &PathBuf::from(&dove)) {
            Ok(a) => a,
            Err(e) => {
                f.mostra_errore(&t(TITOLO), e);
                return;
            }
        };
        let domanda = tf(
            "Ripristinare la versione {0} in «{1}»?\n\n{2} file ({3}) e {4} cartelle. L'originale non si tocca.",
            &[&a.versione, &a.dove.display(), &a.file, &misura(a.byte as f64), &a.cartelle],
        );
        f.chiedi::<Backup>(&t(TITOLO), domanda, move |_, f| {
            f.in_fondo::<Backup, bk::RisultatoRipristino>(
                &t("Ripristina…"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    let a: AnteprimaRipristino = a;
                    bk::ripristina(&a, Some(ferma), Some(&g))
                },
                |_, r, f| {
                    let mut testo = tf("Ripristinati {0} file ({1}).", &[&r.copiati, &misura(r.byte as f64)]);
                    if r.fermato {
                        testo.push(' ');
                        testo.push_str(&t("fermato dall'utente"));
                    }
                    f.stato(testo);
                    if !r.non_riusciti.is_empty() {
                        let righe: Vec<String> = r.non_riusciti.iter().take(20).cloned().collect();
                        f.attenzione(&t(TITOLO), righe.join("\n"));
                    }
                },
            );
        });
    }

    /// «Pianifica…»: crea la pianificazione (chiede l'ora) o, se c'e' gia', porta alla sezione.
    pub fn pianifica(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        if let Some(j) = bk::pianificazione(&p.id) {
            f.avviso(&t(TITOLO), tf("Questo backup è già pianificato alle {0}.", &[&j.ora]));
            f.all_app(Richiesta::Vai("Pianifica".to_string()));
            return;
        }
        f.chiedi_testo::<Backup>(
            &t("Pianifica"),
            t("Ogni giorno a che ora? (HH:MM, 24 ore)"),
            "03:00",
            move |_, ora, f| match bk::pianifica(&p.id, ora.trim()) {
                Ok(j) => {
                    f.stato(tf("Pianificata: {0} alle {1}.", &[&j.nome, &j.ora]));
                    f.all_app(Richiesta::Vai("Pianifica".to_string()));
                }
                Err(e) => f.mostra_errore(&t("Pianifica"), e),
            },
        );
    }

    /// «Calcola lo spazio»: quanto occupano le versioni (gli hard link una volta) e quanto resta.
    pub fn calcola_spazio(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        f.in_fondo::<Backup, Stato>(
            &t("Calcola lo spazio"),
            false,
            move |_, _| Ok(bk::stato(&p, true)),
            |s, st, f| {
                let occupato = st.occupato.map_or_else(String::new, |b| misura(b as f64));
                let occupato = if st.stima { format!("~{occupato}") } else { occupato };
                let libero = st.libero.map_or_else(|| "?".to_string(), |b| misura(b as f64));
                let mut testo = tf(
                    "{0} versioni, occupano {1}; liberi nella destinazione {2}.",
                    &[&st.versioni, &occupato, &libero],
                );
                if st.da_svuotare > 0 {
                    testo.push(' ');
                    testo.push_str(&tf(
                        "In «_da_svuotare»: {0} versioni, si liberano {1}.",
                        &[&st.da_svuotare, &misura(st.byte_da_svuotare.unwrap_or(0) as f64)],
                    ));
                }
                f.stato(testo);
                if let Some(x) = s.stati.iter_mut().find(|x| x.processo.id == st.processo.id) {
                    *x = st;
                }
            },
        );
    }

    /// «Svuota…»: cancella per sempre le versioni in «_da_svuotare», dopo una domanda che dice
    /// quante sono e quanto spazio liberano, e che parte da «No».
    pub fn svuota(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima un backup nell'elenco."));
            return;
        };
        f.in_fondo::<Backup, bk::DaSvuotare>(&t("Svuota…"), false, move |_, _| Ok(bk::da_svuotare(&p)), move |s, d, f| {
            let Some(p) = s.corrente() else { return };
            if d.versioni.is_empty() {
                f.avviso(&t(TITOLO), t("In «_da_svuotare» non c'è niente."));
                return;
            }
            let domanda = tf(
                "Cancellare PER SEMPRE {0} versioni vecchie di «{1}» (la cartella «_da_svuotare»)? Si liberano {2}.\n\nNon vanno nel Cestino: non si possono rimettere.",
                &[&d.versioni.len(), &p.nome, &misura(d.byte as f64)],
            );
            f.chiedi::<Backup>(&t(TITOLO), domanda, move |_, f| {
                f.in_fondo::<Backup, bk::DaSvuotare>(&t("Svuota…"), false, move |_, _| bk::svuota(&p), |s, r, f| {
                    s.ricarica();
                    f.stato(tf("Cancellate per sempre {0} versioni.", &[&r.versioni.len()]));
                    if !r.non_riusciti.is_empty() {
                        let righe: Vec<String> = r.non_riusciti.iter().take(20).cloned().collect();
                        f.attenzione(&t(TITOLO), righe.join("\n"));
                    }
                });
            });
            f.segna_irreversibile();
        });
    }
}

impl Scheda for Backup {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Backup"
    }

    fn apri_cartella(&mut self, cartella: &std::path::Path) {
        self.campi.metti_testo("origine", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.ricarica(); // la pianificazione puo' aver fatto un giro mentre si guardava altro
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Copie con versioni datate. I file invariati non occupano altro spazio (hard link); le versioni in più vanno in «_da_svuotare», che si svuota solo con «Svuota…». Il ripristino scrive sempre in una cartella nuova.",
                ))
                .color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        self.campi.cartella(ui, p, "origine", &t("Origine"));
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Aggiungi l'origine"), p)).clicked() {
                self.aggiungi_origine(f);
            }
            if ui.add(Pulsante::new(t("Togli l'ultima origine"), p)).clicked() {
                self.origini.pop();
            }
            let elenco: Vec<String> = self.origini.iter().map(|o| o.display().to_string()).collect();
            let testo = if elenco.is_empty() { t("Nessuna origine.") } else { elenco.join("  |  ") };
            ui.label(RichText::new(testo).color(p.testo));
        });
        self.campi.cartella(ui, p, "destinazione", &t("Destinazione"));
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "nome", &t("Nome"), 160.0);
            ui.label(t("Versioni da tenere"));
            self.campi.campo(ui, "giornaliere", &t("giorni"), 40.0);
            self.campi.campo(ui, "settimanali", &t("settimane"), 40.0);
            self.campi.campo(ui, "mensili", &t("mesi"), 40.0);
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Aggiungi il backup"), p)).clicked() {
                self.aggiungi(f);
            }
            if ui.add(Pulsante::new(t("Salva le modifiche"), p)).clicked() {
                self.modifica(f);
            }
            if ui.add(Pulsante::new(t("Togli il backup"), p)).clicked() {
                self.togli(f);
            }
        });
        ui.add_space(6.0);
        if self.processi.is_empty() {
            ui.label(
                RichText::new(t("Nessun backup. Scegli le origini e la destinazione, poi «Aggiungi il backup»."))
                    .color(p.muto),
            );
        }
        let mut scelta = None;
        egui::ScrollArea::vertical().id_salt("processi").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
            for k in &self.processi {
                let st = self.stati.iter().find(|x| x.processo.id == k.id);
                let colore = match st.map(|x| x.semaforo) {
                    Some(Semaforo::Verde) => p.ok,
                    Some(Semaforo::Arancione) => p.avviso(),
                    _ => p.errore,
                };
                let attivo = self.scelto.as_deref() == Some(k.id.as_str());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25cf}").color(colore));
                    let dettaglio = st.map_or_else(String::new, |x| {
                        let mut d = format!("{}, {}", x.giudizio, eta(x.ore));
                        if x.da_svuotare > 0 {
                            d.push_str(", ");
                            d.push_str(&tf("{0} in «_da_svuotare»", &[&x.da_svuotare]));
                        }
                        for a in &x.avvisi {
                            d.push_str(", ");
                            d.push_str(a);
                        }
                        d
                    });
                    let riga = format!("{} -> {}  ({dettaglio})", k.nome, k.destinazione.display());
                    if ui.selectable_label(attivo, riga).clicked() {
                        scelta = Some(k.id.clone());
                    }
                });
            }
        });
        if let Some(id) = scelta {
            self.usa(&id);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            self.campi.cartella(ui, p, "ripristino", &t("Ripristina in (cartella nuova)"));
        });
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "sotto", &t("solo questa sottocartella (vuoto = tutto)"), 260.0);
        });
        match Tabella::<()>::pulsanti(ui, p, &AZIONI, true) {
            Some(0) => self.esegui_ora(f),
            Some(1) => self.verifica(f),
            Some(2) => self.ripristina(f),
            Some(3) => self.pianifica(f),
            Some(4) => self.calcola_spazio(f),
            Some(5) => self.svuota(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/backup.rs"]
mod prove;
