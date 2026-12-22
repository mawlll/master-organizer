// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Impostazioni (`SchedaImpostazioni`): scelte che valgono per tutto il programma (lingua,
//! ricordo dei valori, avviso di versione, voce nel menu di Esplora risorse) e i profili, cioè
//! i valori di tutte le sezioni insieme. Le scelte si salvano appena cambiano; i valori delle
//! sezioni li tocca la finestra intera (`Richiesta`).

use egui::{RichText, Ui};
use organizer_core::{impostazioni, lingua, menu_esplora, pianifica, t, tf};
use serde_json::{Map, Value};

use crate::campi::menu_voci;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Richiesta, Scheda};

pub struct Impostazioni {
    /// La lingua scelta, come si vede nel menu (prima voce = automatica).
    pub lingua: String,
    pub ricorda: bool,
    pub avviso: bool,
    /// La voce «Apri con Organizer» (solo dove c'e' Esplora risorse).
    pub menu: Option<bool>,
    pub profili: Vec<String>,
    pub profilo: String,
    rileggi: bool,
    /// L'aspetto scelto, col nome mostrato.
    aspetto: String,
    /// La dimensione dell'interfaccia scelta («125%»).
    scala: String,
    /// avviso del sistema a fine lavoro lungo
    notifica: bool,
    /// salta i file solo cloud (non scaricati)
    cloud: bool,
    /// parte da solo all'accesso al computer
    avvio: bool,
    /// minimizzando va nell'area di notifica
    vassoio: bool,
    chiusura: String,
}

/// Le voci del menu delle lingue: (codice, nome); "" = la lingua del sistema.
fn lingue() -> Vec<(&'static str, String)> {
    let mut v = vec![("", t("automatica (lingua del sistema)"))];
    v.extend(lingua::LINGUE.iter().map(|(c, n)| (*c, (*n).to_string())));
    v
}

impl Default for Impostazioni {
    fn default() -> Self {
        let scelta = lingua::codice_valido(&impostazioni::generale_testo("lingua")).unwrap_or("");
        let nome = lingue().into_iter().find(|(c, _)| *c == scelta).map(|(_, n)| n).unwrap_or_default();
        let mut s = Impostazioni {
            lingua: nome,
            ricorda: impostazioni::generale_si_no("ricorda"),
            avviso: impostazioni::generale_si_no("avviso_versione"),
            notifica: impostazioni::generale_si_no("notifica_fine"),
            cloud: impostazioni::generale_si_no("salta_cloud"),
            avvio: impostazioni::generale_si_no("avvio_sistema"),
            vassoio: impostazioni::generale_si_no("vassoio"),
            chiusura: impostazioni::generale_testo("chiusura"),
            menu: menu_esplora::disponibile().then(|| menu_esplora::attivo(menu_esplora::BASE)),
            profili: Vec::new(),
            profilo: String::new(),
            rileggi: false,
            aspetto: t(crate::tema::aspetto().etichetta()),
            scala: crate::tema::testo_scala(crate::tema::leggi_scala(&organizer_core::ambiente::cartella_dati())),
        };
        s.elenca();
        s
    }
}

impl Impostazioni {
    fn elenca(&mut self) {
        self.profili = impostazioni::profili().into_iter().map(|(n, _)| n).collect();
        if !self.profili.contains(&self.profilo) {
            self.profilo = self.profili.first().cloned().unwrap_or_default();
        }
    }

    /// La dimensione dell'interfaccia: subito, e ricordata.
    pub fn cambia_scala(&mut self, f: &mut Finestra, z: f32) {
        self.scala = crate::tema::testo_scala(z);
        f.ctx().set_zoom_factor(z);
        let dati = organizer_core::ambiente::cartella_dati();
        if let Err(e) = crate::tema::salva_valore(&dati, "scala", &z.to_string()) {
            f.mostra_errore(&t("Impostazioni"), e);
        }
    }

    /// La lingua scelta dal menu: vale dal prossimo avvio.
    pub fn cambia_lingua(&mut self, f: &mut Finestra) {
        let codice = lingue().into_iter().find(|(_, n)| *n == self.lingua).map_or("", |(c, _)| c);
        match impostazioni::metti_generale("lingua", Value::from(codice)) {
            Ok(()) => f.stato(t("Lingua salvata: vale dal prossimo avvio di Master Organizer.")),
            Err(e) => f.mostra_errore(&t("Impostazioni"), e),
        }
    }

    fn generale(f: &mut Finestra, chiave: &str, si: bool) {
        if let Err(e) = impostazioni::metti_generale(chiave, Value::from(si)) {
            f.mostra_errore(&t("Impostazioni"), e);
        }
    }

    /// «Avvia all'accensione»: scrive o toglie la voce nel sistema; se non riesce la spunta torna com'era.
    pub fn cambia_avvio(&mut self, f: &mut Finestra) {
        if !cfg!(test)
            && let Err(e) = organizer_core::avvio_sistema::imposta(self.avvio)
        {
            self.avvio = !self.avvio;
            f.mostra_errore(&t("Impostazioni"), e);
            return;
        }
        Self::generale(f, "avvio_sistema", self.avvio);
    }

    /// La spunta della voce nel menu delle cartelle: la mette o la toglie subito.
    pub fn cambia_menu(&mut self, f: &mut Finestra) {
        let Some(si) = self.menu else { return };
        let esito = if si {
            let icona = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            menu_esplora::metti(&pianifica::avvio_exe(), &icona, menu_esplora::BASE)
        } else {
            menu_esplora::togli(menu_esplora::BASE).map_err(organizer_core::Errore::Io)
        };
        if let Err(e) = esito {
            f.mostra_errore(&t("Impostazioni"), e);
            self.menu = Some(menu_esplora::attivo(menu_esplora::BASE)); // la spunta dice com'e' davvero
        }
    }

    /// «Dimentica i valori ricordati».
    pub fn dimentica(&mut self, f: &mut Finestra) {
        let domanda = t("Dimenticare gli ultimi valori di ogni sezione?\nPreimpostazioni e profili restano.");
        f.chiedi::<Impostazioni>(&t("Impostazioni"), domanda, |_, f| match impostazioni::salva_ultime(&[]) {
            Ok(()) => {
                f.all_app(Richiesta::Dimenticati); // altrimenti la chiusura li riscriverebbe
                f.stato(t("Valori ricordati cancellati."));
            }
            Err(e) => f.mostra_errore(&t("Impostazioni"), e),
        });
    }

    /// «Copia» accanto a un indirizzo per le donazioni.
    fn copia_indirizzo(f: &mut Finestra, moneta: &str, indirizzo: &str) {
        f.ctx().copy_text(indirizzo.to_string());
        f.stato(tf("Indirizzo {0} copiato.", &[&moneta]));
    }

    /// «Carica» il profilo scelto in tutte le sezioni.
    pub fn carica(&mut self, f: &mut Finestra) {
        let Some((nome, p)) = impostazioni::profili().into_iter().find(|(n, _)| *n == self.profilo) else { return };
        let valori: Map<String, Value> = p.into_iter().map(|(k, v)| (k, Value::Object(v))).collect();
        f.all_app(Richiesta::MettiTutte(valori));
        f.stato(tf("Profilo «{0}» caricato.", &[&nome]));
    }

    /// «Salva tutte le sezioni come profilo...».
    pub fn salva(&mut self, f: &mut Finestra) {
        let iniziale = self.profilo.clone();
        f.chiedi_testo::<Impostazioni>(&t("Profilo"), t("Nome del profilo:"), &iniziale, |s, nome, f| {
            if nome.is_empty() {
                return;
            }
            let nome = match impostazioni::nome_valido(&nome) {
                Ok(n) => n,
                Err(e) => return f.mostra_errore(&t("Profilo"), e),
            };
            if impostazioni::profili().iter().any(|(n, _)| *n == nome) {
                let domanda = tf("«{0}» esiste: sostituirlo?", &[&nome]);
                f.chiedi::<Impostazioni>(&t("Profilo"), domanda, move |s, f| s.salva_come(nome, f));
            } else {
                s.salva_come(nome, f);
            }
        });
    }

    fn salva_come(&mut self, nome: String, f: &mut Finestra) {
        f.all_app(Richiesta::SalvaProfilo(nome.clone()));
        self.profilo = nome;
        self.rileggi = true;
    }

    /// «Elimina» il profilo scelto, dopo la conferma.
    pub fn elimina(&mut self, f: &mut Finestra) {
        let nome = self.profilo.clone();
        if nome.is_empty() {
            return;
        }
        let domanda = tf("Eliminare il profilo «{0}»?", &[&nome]);
        f.chiedi::<Impostazioni>(&t("Profilo"), domanda, move |s, f| {
            if let Err(e) = impostazioni::togli_profilo(&nome) {
                f.mostra_errore(&t("Profilo"), e);
            }
            s.elenca();
        });
    }
}

impl Scheda for Impostazioni {
    fn titolo(&self) -> &'static str {
        "Impostazioni"
    }

    fn sezione(&self) -> &'static str {
        "Impostazioni"
    }

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.elenca();
        // cambiano anche da «Aggiornamenti automatici»
        self.vassoio = impostazioni::generale_si_no("vassoio");
        self.chiusura = impostazioni::generale_testo("chiusura");
        // la voce vera sta nel sistema: la si rilegge (mai nei collaudi: toccherebbe il sistema)
        if !cfg!(test) {
            self.avvio = organizer_core::avvio_sistema::attivo();
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        // scorre: con le donazioni in fondo non sta in una finestra piccola
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.contenuto(ui, f));
    }
}

impl Impostazioni {
    fn contenuto(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if std::mem::take(&mut self.rileggi) {
            self.elenca();
        }
        let nota = |ui: &mut Ui, testo: String| ui.label(RichText::new(testo).color(p.tenue));
        let largo = 150.0;

        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Lingua")));
            let nomi: Vec<String> = lingue().into_iter().map(|(_, n)| n).collect();
            if menu_voci(ui, "lingua", &t("Lingua"), &nomi, &mut self.lingua, 230.0) {
                self.cambia_lingua(f);
            }
            nota(ui, t("Vale dal prossimo avvio di Master Organizer."));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Aspetto")));
            let nomi: Vec<String> = crate::tema::Aspetto::TUTTI.iter().map(|a| t(a.etichetta())).collect();
            if menu_voci(ui, "aspetto", &t("Aspetto"), &nomi, &mut self.aspetto, 230.0)
                && let Some(a) = crate::tema::Aspetto::TUTTI.iter().find(|a| t(a.etichetta()) == self.aspetto)
            {
                f.all_app(Richiesta::Aspetto(a.nome().to_string()));
            }
            nota(ui, t("Chiaro o scuro si cambia col pulsante in basso a destra."));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Dimensione")));
            let voci: Vec<String> = crate::tema::SCALE.iter().map(|z| crate::tema::testo_scala(*z)).collect();
            if menu_voci(ui, "scala", &t("Dimensione"), &voci, &mut self.scala, 120.0)
                && let Some(z) = crate::tema::SCALE.iter().copied().find(|z| crate::tema::testo_scala(*z) == self.scala)
            {
                self.cambia_scala(f, z);
            }
            nota(ui, t("Testo e pulsanti più grandi o più piccoli."));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("All'avvio")));
            if ui.checkbox(&mut self.ricorda, t("ricorda gli ultimi valori di ogni sezione")).changed() {
                Self::generale(f, "ricorda", self.ricorda);
            }
            if ui.add(Pulsante::new(t("Dimentica i valori ricordati"), p)).clicked() {
                self.dimentica(f);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Accensione")));
            if ui.checkbox(&mut self.avvio, t("avvia Master Organizer all'accensione del computer")).changed() {
                self.cambia_avvio(f);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(largo + ui.spacing().item_spacing.x);
            nota(ui, t("Resta come icona se hai widget sul desktop o una sorveglianza (Osserva) accesa, altrimenti si chiude subito. I widget si vedono solo con Master Organizer acceso."));
        });
        if crate::vassoio::disponibile() {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([largo, 20.0], egui::Label::new(t("Chiudendo la finestra")));
                for (valore, nome) in [("chiedi", t("chiedi ogni volta")), ("vassoio", t("Resta come icona")), ("chiudi", t("Chiudi il programma"))] {
                    if ui.radio(self.chiusura == valore, nome).clicked() {
                        self.chiusura = valore.into();
                        if let Err(e) = impostazioni::metti_generale("chiusura", Value::from(valore)) {
                            f.mostra_errore(&t("Impostazioni"), e);
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([largo, 20.0], egui::Label::new(t("Area di notifica")));
                if ui.checkbox(&mut self.vassoio, t("minimizzando, vai nell'area di notifica (accanto all'orologio)")).changed() {
                    Self::generale(f, "vassoio", self.vassoio);
                }
            });
            if cfg!(target_os = "linux") {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(largo + ui.spacing().item_spacing.x);
                    nota(ui, t("Su Linux vale dal prossimo avvio; su GNOME serve l'estensione AppIndicator."));
                });
                if self.chiusura == "chiedi" && !crate::vassoio::nascondibile() {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(largo + ui.spacing().item_spacing.x);
                        nota(ui, t("Con Wayland la finestra non si può nascondere: con «chiedi ogni volta» la X chiude il programma."));
                    });
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Avvisi")));
            if ui.checkbox(&mut self.notifica, t("avvisa quando finisce un lavoro lungo (con la finestra in secondo piano)")).changed() {
                Self::generale(f, "notifica_fine", self.notifica);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Cloud")));
            if ui.checkbox(&mut self.cloud, t("non leggere i file solo cloud (OneDrive, iCloud...): leggerli li scarica")).changed() {
                Self::generale(f, "salta_cloud", self.cloud);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Versione")));
            if ui.checkbox(&mut self.avviso, t("avvisa quando esce una versione nuova")).changed() {
                Self::generale(f, "avviso_versione", self.avviso);
            }
            if ui.add(Pulsante::new(t("Cerca aggiornamento"), p)).clicked() {
                f.esito_versione = Some(t("Controllo in corso..."));
                f.all_app(Richiesta::ControllaVersione);
            }
        });
        if let Some(esito) = &f.esito_versione {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(largo + ui.spacing().item_spacing.x);
                ui.label(esito);
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(largo + ui.spacing().item_spacing.x);
            nota(ui, t("Una lettura al giorno dal sito, senza mandare niente. Non scarica e non installa."));
        });
        if let Some(mut si) = self.menu {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([largo, 20.0], egui::Label::new(t("Esplora risorse")));
                let scritta = t("voce «Apri con Master Organizer» nel menu delle cartelle (tasto destro)");
                if ui.checkbox(&mut si, scritta).changed() {
                    self.menu = Some(si);
                    self.cambia_menu(f);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(t("Profili")));
            menu_voci(ui, "profili", &t("Profili"), &self.profili, &mut self.profilo, 230.0);
            if ui.add(Pulsante::new(t("Carica"), p)).clicked() {
                self.carica(f);
            }
            if ui.add(Pulsante::new(t("Salva tutte le sezioni come profilo..."), p)).clicked() {
                self.salva(f);
            }
            if ui.add(Pulsante::new(t("Elimina"), p)).clicked() {
                self.elimina(f);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(largo + ui.spacing().item_spacing.x);
            nota(ui, t("Un profilo ricorda i campi di tutte le sezioni insieme. Le preimpostazioni di una sola sezione si salvano in alto a destra, dentro la sezione."));
        });
        ui.add_space(14.0);
        ui.separator();
        donazioni(ui, f);
    }
}

/// Il riquadro delle donazioni, uguale in Impostazioni e in Informazioni.
pub fn donazioni(ui: &mut Ui, f: &mut Finestra) {
    let p = f.palette();
    let largo = 180.0;
    ui.label(RichText::new(t("Donazioni")).font(egui::FontId::new(15.0, crate::caratteri::forte())));
    let nota = |ui: &mut Ui, testo: String| ui.label(RichText::new(testo).color(p.tenue));
    nota(ui, t("Master Organizer è gratuito e senza pubblicità. Se ti è utile, puoi sostenerlo con una donazione in criptovaluta."));
    nota(ui, t("Invia solo la moneta indicata, sulla rete indicata: un invio sbagliato va perso. Controlla l'indirizzo prima di confermare."));
    for (moneta, rete, indirizzo) in organizer_core::DONAZIONI {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([largo, 20.0], egui::Label::new(format!("{moneta} · {rete}")));
            if ui.add(Pulsante::new(t("Copia"), p)).clicked() {
                Impostazioni::copia_indirizzo(f, moneta, indirizzo);
            }
            ui.add(egui::Label::new(RichText::new(indirizzo).monospace()).selectable(true));
        });
    }
}

#[cfg(test)]
#[path = "prove/impostazioni.rs"]
mod prove;
