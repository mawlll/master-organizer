// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salva da un disco che cede: si scelgono unità o cartelle, «Analizza» dice quanto serve e quali
//! dischi hanno posto, «Copia» porta i file su un altro disco. L'origine si legge soltanto; tutto
//! ciò che tocca i dischi gira in fondo, mai nel disegno della finestra.

use std::path::PathBuf;
use std::sync::Arc;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::salvataggio::{self as salva, Elenco, Opzioni, Proposta, Rapporto};
use organizer_core::spazio::disco::{self, Unita};
use organizer_core::{Errore, t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

const TITOLO: &str = organizer_core::lingua::segna("Salva da un disco");
/// Righe al massimo nella tabella: il resto sta nel rapporto.
const RIGHE: usize = 2000;

pub struct Salvataggio {
    pub campi: Campi,
    /// le unità e le cartelle da salvare
    pub origini: Vec<PathBuf>,
    /// le unità del computer, quando chieste
    pub unita: Vec<Unita>,
    /// l'ultima analisi e le scelte con cui è stata fatta
    pub elenco: Option<(Arc<Elenco>, String)>,
    pub proposte: Vec<Proposta>,
    pub rapporto: Option<Rapporto>,
    pub tab: Tabella<()>,
}

impl Default for Salvataggio {
    fn default() -> Self {
        let mut tab = Tabella::new(&["file", "esito", "motivo"], &[520.0, 120.0, 360.0]);
        tab.senza_spunte = true;
        Salvataggio {
            campi: Campi::nuovi()
                .con_testo("cartella", "")
                .con_testo("destinazione", "")
                .con_testo("prima", "")
                .con_spunta("sistema", false)
                .con_spunta("secondo", true)
                .con_spunta("zeri", false)
                .fuori_firma(&["cartella", "destinazione", "prima", "sistema", "secondo", "zeri"]),
            origini: Vec::new(),
            unita: Vec::new(),
            elenco: None,
            proposte: Vec::new(),
            rapporto: None,
            tab,
        }
    }
}

impl Salvataggio {
    fn opzioni(&self) -> Opzioni {
        Opzioni {
            priorita: self.campi.testo("prima").split(';').map(str::to_string).collect(),
            anche_sistema: self.campi.spunta("sistema"),
            secondo_giro: self.campi.spunta("secondo"),
            zeri: self.campi.spunta("zeri"),
            ..Opzioni::default()
        }
    }

    /// Le scelte che cambiano l'elenco.
    fn firma(&self) -> String {
        format!("{:?}|{}|{}", self.origini, self.campi.testo("prima"), self.campi.spunta("sistema"))
    }

    pub fn aggiungi(&mut self, p: PathBuf) {
        if !p.as_os_str().is_empty() && !self.origini.contains(&p) {
            self.origini.push(p);
            self.elenco = None;
            self.proposte.clear();
        }
    }

    fn aggiungi_scritta(&mut self, f: &mut Finestra) {
        let testo = self.campi.testo("cartella").trim().trim_matches('"').to_string();
        if testo.is_empty() {
            f.avviso(&t(TITOLO), t("Scegli almeno un'unità o una cartella da salvare."));
            return;
        }
        // non si guarda se esiste: su un disco che cede anche questo può restare appeso
        self.aggiungi(PathBuf::from(testo));
        self.campi.metti_testo("cartella", "");
    }

    fn mostra_unita(&mut self, f: &mut Finestra) {
        f.in_fondo::<Salvataggio, Vec<Unita>>(&t("Unità"), false, |_, _| Ok(disco::unita()), |s, u, _| s.unita = u);
    }

    pub fn analizza(&mut self, f: &mut Finestra) {
        if self.origini.is_empty() {
            f.avviso(&t(TITOLO), t("Scegli almeno un'unità o una cartella da salvare."));
            return;
        }
        let (origini, opzioni, firma) = (self.origini.clone(), self.opzioni(), self.firma());
        f.in_fondo::<Salvataggio, (Elenco, Vec<Proposta>)>(
            &t("Analizza"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let elenco = salva::analizza(&origini, &opzioni, Some(ferma), Some(&g))?;
                let proposte = salva::proposte(&elenco.origini, elenco.byte);
                Ok((elenco, proposte))
            },
            move |s, (elenco, proposte), f| {
                s.tab.svuota(f, Vec::new());
                s.rapporto = None;
                for p in elenco.illeggibili.iter().take(RIGHE) {
                    s.riga(&p.percorso, t("non letto"), &p.motivo, Tag::Problema);
                }
                for p in elenco.saltati.iter().take(RIGHE) {
                    s.riga(&p.percorso, t("saltato"), &p.motivo, Tag::Spento);
                }
                f.stato(tf("File da salvare: {0} ({1}).", &[&elenco.file.len(), &misura(elenco.byte as f64)]));
                if let Some(a) = elenco.arresto {
                    f.attenzione(&t(TITOLO), format!("{}\n{}", a.testo(), t("L'analisi dell'origine non era arrivata in fondo: rifalla e copia di nuovo.")));
                }
                s.proposte = proposte;
                s.elenco = Some((Arc::new(elenco), firma));
            },
        );
    }

    fn riga(&mut self, file: &str, esito: String, motivo: &str, tag: Tag) {
        self.tab.aggiungi((), vec![file.to_string(), esito, motivo.to_string()], Come::default().bloccato(true).tag(tag));
    }

    /// «Copia»: prima si controllano destinazione e spazio, poi si chiede.
    pub fn copia(&mut self, f: &mut Finestra) {
        let Some((elenco, _)) = self.elenco.clone().filter(|(_, firma)| *firma == self.firma()) else {
            f.avviso(&t(TITOLO), t("Prima premi «Analizza»."));
            return;
        };
        let destinazione = PathBuf::from(self.campi.testo("destinazione").trim().trim_matches('"'));
        let opzioni = self.opzioni();
        f.in_fondo::<Salvataggio, (Arc<Elenco>, PathBuf, Opzioni, u64)>(
            &t("Controllo"),
            false,
            move |_, _| {
                salva::controlla_destinazione(&elenco.origini, &destinazione)?;
                let serve = salva::da_copiare(&elenco, &destinazione);
                Ok((elenco, destinazione, opzioni, serve))
            },
            |_, (elenco, destinazione, opzioni, serve), f| {
                let domanda = tf(
                    "Copiare {0} file in «{1}»?\nAncora da scrivere: {2}.\nL'origine si legge soltanto. Niente viene sovrascritto.",
                    &[&elenco.file.len(), &destinazione.display(), &misura(serve as f64)],
                );
                f.chiedi::<Salvataggio>(&t(TITOLO), domanda, move |_, f| Self::avvia(elenco, destinazione, opzioni, f));
            },
        );
    }

    fn avvia(elenco: Arc<Elenco>, destinazione: PathBuf, opzioni: Opzioni, f: &mut Finestra) {
        f.in_fondo::<Salvataggio, Rapporto>(
            &t(TITOLO),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                salva::copia(&elenco, &destinazione, &opzioni, Some(ferma), Some(&g)).map_err(|e| match e {
                    Errore::Io(e) => Errore::valore(tf("La destinazione non accetta i file: {0}", &[&e])),
                    altro => altro,
                })
            },
            |s, r, f| {
                s.tab.svuota(f, Vec::new());
                for p in r.falliti.iter().take(RIGHE) {
                    s.riga(&p.percorso, t("non riuscito"), &p.motivo, Tag::Problema);
                }
                for p in r.incompleti.iter().take(RIGHE) {
                    s.riga(p, t("incompleto"), &t("pezzi illeggibili riempiti di zeri"), Tag::Problema);
                }
                for p in r.saltati.iter().take(RIGHE) {
                    s.riga(&p.percorso, t("saltato"), &p.motivo, Tag::Spento);
                }
                let testo = tf(
                    "Copiati {0}, già presenti {1}, incompleti {2}, saltati {3}, non riusciti {4}, non tentati {5}.",
                    &[&r.copiati, &r.gia, &r.incompleti.len(), &r.saltati.len(), &r.falliti.len(), &r.rimasti],
                );
                f.stato(testo.clone());
                let mut avviso = testo;
                if let Some(a) = r.arresto {
                    avviso = format!("{}\n\n{avviso}\n{}", a.testo(), t("Premi di nuovo «Copia» per riprendere: i file già copiati si saltano."));
                }
                avviso = format!("{avviso}\n{}", tf("Rapporto: {0}", &[&r.file.display()]));
                f.avviso(&t(TITOLO), avviso);
                s.rapporto = Some(r);
            },
        );
    }
}

impl Scheda for Salvataggio {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Salvataggio"
    }

    fn apri_cartella(&mut self, cartella: &std::path::Path) {
        self.aggiungi(cartella.to_path_buf());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("Su un disco che cede non lanciare riparazioni (chkdsk) prima di aver copiato. Guasto fisico serio: laboratorio."))
                    .color(p.errore),
            )
            .wrap(),
        );
        ui.add(
            egui::Label::new(
                RichText::new(t("Copia i file su un altro disco. L'origine si legge soltanto; un file che non si legge si annota e si va avanti."))
                    .color(p.muto),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.label(t("Da salvare:"));
        let mut togli = None;
        for (i, o) in self.origini.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(o.display().to_string());
                if ui.small_button(t("Togli")).clicked() {
                    togli = Some(i);
                }
            });
        }
        if let Some(i) = togli {
            self.origini.remove(i);
            self.elenco = None;
            self.proposte.clear();
        }
        self.campi.cartella(ui, p, "cartella", &t("Cartella o unità da salvare"));
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Aggiungi"), p)).clicked() {
                self.aggiungi_scritta(f);
            }
            if ui.add(Pulsante::new(t("Mostra le unità"), p)).clicked() {
                self.mostra_unita(f);
            }
            let mut scelta = None;
            for u in &self.unita {
                let testo = tf("{0} (liberi {1} di {2})", &[&u.percorso.display(), &misura(u.libero as f64), &misura(u.totale as f64)]);
                if ui.button(testo).clicked() {
                    scelta = Some(u.percorso.clone());
                }
            }
            if let Some(s) = scelta {
                self.aggiungi(s);
            }
        });
        self.campi.campo(ui, "prima", &t("Cartelle da copiare per prime (separate da ;)"), 320.0);
        self.campi.casella(ui, "sistema", &t("Anche il Cestino e System Volume Information"));
        if Tabella::<()>::pulsanti(ui, p, &["Analizza"], !f.occupato()) == Some(0) {
            self.analizza(f);
        }
        ui.separator();
        if let Some((elenco, firma)) = &self.elenco
            && *firma == self.firma()
        {
            ui.label(tf("File da salvare: {0} ({1}).", &[&elenco.file.len(), &misura(elenco.byte as f64)]));
            if self.proposte.is_empty() {
                ui.label(RichText::new(t("Nessun altro disco ha abbastanza spazio.")).color(p.errore));
            }
            let mut scelta = None;
            for u in &self.proposte {
                let testo = tf("Unità con spazio: {0} (liberi {1})", &[&u.percorso.display(), &misura(u.libero as f64)]);
                if ui.button(testo).clicked() {
                    scelta = Some(u.percorso.join(t("Salvataggio")));
                }
            }
            if let Some(s) = scelta {
                self.campi.metti_testo("destinazione", &s.display().to_string());
            }
        }
        self.campi.cartella(ui, p, "destinazione", &t("Destinazione"));
        self.campi.casella(ui, "secondo", &t("Secondo giro a blocchi sui file non letti"));
        self.campi.casella(ui, "zeri", &t("Riempi di zeri i pezzi illeggibili (quei file sono segnati incompleti)"));
        if Tabella::<()>::pulsanti(ui, p, &["Copia"], !f.occupato()) == Some(0) {
            self.copia(f);
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/salvataggio.rs"]
mod prove;
