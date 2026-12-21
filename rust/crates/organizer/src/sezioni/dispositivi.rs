// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Driver e controller: i pezzi del computer, il driver di ognuno e che cosa non va. Legge e basta:
//! i driver nuovi si prendono dal produttore o da Windows Update, mai da raccolte di terzi.

use std::path::PathBuf;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::dispositivi::{self as disp, Copia, Dispositivo, Firma, Nuovo, Pagina};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, t, tf};

use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda, scegli_cartella};
use crate::tabella::{Come, Tabella, Tag};

const VISTE: [&str; 3] = [segna("Tutti i dispositivi"), segna("Con un problema"), segna("Controller di dischi e USB")];

pub struct Dispositivi {
    campi: Campi,
    /// il numero del dispositivo in `letti`
    pub tab: Tabella<usize>,
    letti: Vec<Dispositivo>,
    nuovi: Vec<Nuovo>,
}

impl Default for Dispositivi {
    fn default() -> Self {
        let mut tab = Tabella::new(
            &["dispositivo", "tipo", "stato", "versione del driver", "data", "velocità adesso", "firmato da", "produttore"],
            &[270.0, 150.0, 170.0, 125.0, 85.0, 200.0, 230.0, 170.0],
        );
        tab.senza_spunte = true;
        Dispositivi {
            campi: Campi::nuovi().con_testo("cerca", "").con_scelta("vista", &VISTE).non_ricordare(&["cerca"]).fuori_firma(&["cerca", "vista"]),
            tab,
            letti: Vec::new(),
            nuovi: Vec::new(),
        }
    }
}

fn firma(f: &Firma) -> String {
    match f {
        Firma::Valida(chi) => chi.clone(),
        Firma::NonValida => t("firma non valida"),
        Firma::NonSiSa => String::new(),
    }
}

impl Dispositivi {
    pub fn leggi(&mut self, f: &mut Finestra) {
        f.in_fondo::<Dispositivi, Vec<Dispositivo>>(
            &t("Driver e controller"),
            false,
            |_, _| disp::elenco(),
            |s, letti, f| {
                s.letti = letti;
                s.nuovi.clear();
                s.elenca(f);
                let male = s.letti.iter().filter(|d| d.perche().is_some()).count();
                f.stato(tf("{0} dispositivi, {1} con un problema.", &[&s.letti.len(), &male]));
            },
        );
    }

    /// Riempie la tabella con i dispositivi che passano il filtro.
    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let cerca = self.campi.testo("cerca").trim().to_lowercase();
        let vista = self.campi.indice("vista");
        for (i, d) in self.letti.iter().enumerate() {
            let perche = d.perche();
            let vale = match vista {
                1 => perche.is_some(),
                2 => d.controller.is_some(),
                _ => true,
            };
            let dentro = |s: &str| s.to_lowercase().contains(&cerca);
            if !(vale && (dentro(&d.nome) || dentro(&d.classe) || dentro(&d.produttore) || dentro(&d.fornitore))) {
                continue;
            }
            let nuovo = self.nuovi.iter().find(|n| n.vale_per(d));
            let tag = if perche.is_some() { Tag::Problema } else { Tag::Nessuno };
            let stato = match (perche, nuovo) {
                (Some(p), Some(n)) => format!("{p}; {}", tf("Windows Update offre un driver del {0}", &[&n.data])),
                (Some(p), None) => p,
                (None, Some(n)) => tf("Windows Update offre un driver del {0}", &[&n.data]),
                (None, None) => t("funziona"),
            };
            let tipo = d.controller.map_or_else(|| d.classe.clone(), |c| format!("{}: {}", c.parola(), d.classe));
            let valori =
                vec![d.nome.clone(), tipo, stato, d.versione.clone(), d.data.clone(), d.velocita(), firma(&d.firma), d.produttore.clone()];
            self.tab.aggiungi(i, valori, Come::default().bloccato(true).tag(tag));
        }
    }

    pub fn cerca_nuovi(&mut self, f: &mut Finestra) {
        f.in_fondo::<Dispositivi, Vec<Nuovo>>(
            &t("Driver e controller"),
            false,
            |_, _| disp::cerca_nuovi(),
            |s, nuovi, f| {
                s.nuovi = nuovi;
                s.elenca(f);
                let titolo = t("Driver e controller");
                if s.nuovi.is_empty() {
                    f.avviso(&titolo, t("Windows Update non offre altri driver per questo computer. Il produttore può averne di più nuovi: guarda la sua pagina."));
                    return;
                }
                let nomi: Vec<String> = s.nuovi.iter().map(|n| format!("{}  ({})", n.titolo, n.data)).collect();
                f.avviso(&titolo, tf("Driver offerti da Windows Update: {0}. Si installano da lì, anche quelli di dispositivi ora staccati.\n{1}", &[&nomi.len(), &nomi.join("\n")]));
            },
        );
    }

    /// Il dispositivo della riga scelta.
    fn scelto(&self, f: &mut Finestra) -> Option<&Dispositivo> {
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i));
        let d = riga.and_then(|r| self.letti.get(r.ogg));
        if d.is_none() {
            f.avviso(&t("Driver e controller"), t("Scegli prima un dispositivo nella tabella."));
        }
        d
    }

    /// La pagina di chi ha fatto il pezzo; se non si conosce, quella di chi ha fatto il computer.
    pub fn pagina_ufficiale(&self, f: &mut Finestra) {
        let Some(d) = self.scelto(f) else { return };
        apri(disp::pagina_produttore(d).or_else(disp::pagina_computer), f);
    }

    pub fn catalogo(&self, f: &mut Finestra) {
        let Some(d) = self.scelto(f) else { return };
        apri(disp::pagina_catalogo(d), f);
    }

    pub fn copia(&mut self, f: &mut Finestra) {
        let Some(dest) = scegli_cartella("") else { return };
        self.copia_in(dest, f);
    }

    fn copia_in(&mut self, dest: PathBuf, f: &mut Finestra) {
        f.in_fondo::<Dispositivi, Copia>(
            &t("Driver e controller"),
            true,
            move |ferma, av| disp::copia_driver(&dest, Some(ferma), Some(&|a, b| av.av(a, b))),
            |_, c, f| {
                let titolo = t("Driver e controller");
                let mut testo = tf("{0} driver copiati ({1}) in {2}", &[&c.pacchetti, &misura(c.byte as f64), &c.dove.display()]);
                f.stato(testo.clone());
                for e in c.errori.iter().take(10) {
                    testo.push('\n');
                    testo.push_str(e);
                }
                if c.errori.is_empty() { f.avviso(&titolo, testo) } else { f.attenzione(&titolo, testo) }
            },
        );
    }
}

fn apri(pagina: Option<Pagina>, f: &mut Finestra) {
    let titolo = t("Driver e controller");
    let Some(p) = pagina else {
        f.avviso(&titolo, t("Di questo pezzo non conosco la pagina ufficiale: prova il catalogo di Microsoft."));
        return;
    };
    match organizer_core::processo::apri_indirizzo(&p.url) {
        Ok(()) => f.stato(tf("Aperta la pagina ufficiale di {0}.", &[&p.di])),
        Err(e) => f.attenzione(&titolo, e.to_string()),
    }
}

impl Scheda for Dispositivi {
    fn titolo(&self) -> &'static str {
        "Driver e controller"
    }

    fn sezione(&self) -> &'static str {
        "Dispositivi"
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("Qui si legge soltanto: i driver nuovi si prendono dal produttore o da Windows Update. Se tutto funziona, non serve cambiarli.")).color(p.muto),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let (libero, windows) = (!f.occupato(), ambiente::windows());
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Leggi i dispositivi"), p).stile(Stile::Accento).attivo(libero)).clicked() {
                self.leggi(f);
            }
            if windows && ui.add(Pulsante::new(t("Salva una copia dei driver"), p).attivo(libero)).clicked() {
                self.copia(f);
            }
        });
        if !self.letti.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if windows && ui.add(Pulsante::new(t("Cerca driver nuovi"), p).attivo(libero)).clicked() {
                    self.cerca_nuovi(f);
                }
                if !self.nuovi.is_empty()
                    && ui.add(Pulsante::new(t("Apri Windows Update"), p)).clicked()
                    && let Err(e) = disp::apri_windows_update()
                {
                    f.attenzione(&t("Driver e controller"), e.to_string());
                }
                if ui.add(Pulsante::new(t("Pagina ufficiale"), p)).clicked() {
                    self.pagina_ufficiale(f);
                }
                if ui.add(Pulsante::new(t("Catalogo di Microsoft"), p)).clicked() {
                    self.catalogo(f);
                }
            });
            let mut cambiato = false;
            ui.horizontal_wrapped(|ui| {
                cambiato |= self.campi.campo(ui, "cerca", &t("Nome, tipo o produttore"), 220.0).changed();
                cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 200.0);
            });
            if cambiato {
                self.elenca(f);
            }
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/dispositivi.rs"]
mod prove;
