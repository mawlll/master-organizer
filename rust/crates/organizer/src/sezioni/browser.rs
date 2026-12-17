// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Browser: i profili dei browser installati e quanto pesa ogni parte, la pulizia della sola
//! cache, i segnalibri in HTML, l'elenco delle estensioni, la pagina «cancella dati» del browser
//! e la copia cifrata dei segnalibri (la password non si salva e non va in nessun messaggio).

use std::path::PathBuf;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::browser::{self, Estensione, Profilo, Pulito, copia};
use organizer_core::{Errore, t, tf};
use zeroize::Zeroizing;

use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda, scegli_cartella};
use crate::tabella::{Come, Tabella, apri_file};

/// La finestra della password aperta: per fare una copia cifrata o per aprirne una.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chiesta {
    Copia { id: String, titolo: String, cartella: PathBuf },
    Apri { file: PathBuf, cartella: PathBuf },
}

pub struct Browser {
    /// id del profilo
    pub tab: Tabella<String>,
    /// i profili dell'ultima ricerca
    pub profili: Vec<Profilo>,
    /// le password della finestra (segrete: mai salvate)
    pub campi: Campi,
    pub chiesta: Option<Chiesta>,
}

impl Default for Browser {
    fn default() -> Self {
        Browser {
            tab: Tabella::new(
                &["browser", "profilo", "cache", "cookie e sessioni", "cronologia", "estensioni", "in esecuzione"],
                &[150.0, 200.0, 100.0, 130.0, 100.0, 100.0, 110.0],
            ),
            profili: Vec::new(),
            campi: Campi::nuovi().con_testo("password", "").con_testo("ripeti", "").segreti(&["password", "ripeti"]),
            chiesta: None,
        }
    }
}

impl Browser {
    pub fn cerca(&mut self, f: &mut Finestra) {
        f.in_fondo::<Browser, Vec<Profilo>>(
            &t("Browser"),
            true,
            |ferma, av| {
                let g = av.come_fn();
                browser::rileva(ferma, Some(&g))
            },
            |s, profili, f| {
                s.tab.svuota(f, Vec::new());
                let totale: u64 = profili.iter().map(|p| p.cache).sum();
                for p in &profili {
                    let aperto = if p.in_esecuzione { t("sì") } else { String::new() };
                    let valori = vec![
                        p.browser.clone(),
                        p.nome.clone(),
                        misura(p.cache as f64),
                        misura(p.cookie as f64),
                        misura(p.cronologia as f64),
                        misura(p.estensioni as f64),
                        aperto,
                    ];
                    s.tab.aggiungi(p.id.clone(), valori, Come::default().attivo(p.cache > 0));
                }
                if profili.is_empty() {
                    f.stato(t("Nessun browser trovato."));
                } else {
                    f.stato(tf("Si possono liberare fino a {0}.", &[&misura(totale as f64)]));
                }
                s.profili = profili;
            },
        );
    }

    pub fn pulisci(&mut self, f: &mut Finestra) {
        let scelti: Vec<String> = self.tab.scelti(f, &Vec::new()).into_iter().cloned().collect();
        if scelti.is_empty() {
            return;
        }
        let profili: Vec<&Profilo> = self.profili.iter().filter(|p| scelti.contains(&p.id)).collect();
        let totale: u64 = profili.iter().map(|p| p.cache).sum();
        let nomi: Vec<String> = profili.iter().map(|p| format!("{} - {}", p.browser, p.nome)).collect();
        let mut domanda = tf(
            "Togliere per sempre la cache di questi profili (circa {0})?\n{1}\n\nNon passano dal Cestino: la cache il browser la rifà da solo. Cookie, password, cronologia e segnalibri non si toccano.",
            &[&misura(totale as f64), &nomi.join("\n")],
        );
        if profili.iter().any(|p| p.in_esecuzione) {
            domanda.push_str("\n\n");
            domanda.push_str(&browser::avviso_aperti());
        }
        f.chiedi::<Browser>(&t("Browser"), domanda, move |_, f| {
            f.in_fondo::<Browser, Pulito>(
                &t("Browser"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    Ok(browser::pulisci_cache(&scelti, ferma, Some(&g)))
                },
                |s, r, f| {
                    s.tab.svuota(f, Vec::new());
                    s.profili.clear();
                    f.stato(browser::esito_pulizia(&r));
                },
            );
        });
        f.segna_irreversibile();
    }

    /// Il profilo su cui lavorare: la riga scelta col mouse, o l'unico spuntato.
    fn uno(&self, f: &mut Finestra) -> Option<Profilo> {
        let riga = match self.tab.selezionate().as_slice() {
            [i] => Some(*i),
            _ => {
                let spuntate: Vec<usize> = self.tab.righe.iter().enumerate().filter(|(_, r)| r.attivo).map(|(i, _)| i).collect();
                if let [i] = spuntate.as_slice() { Some(*i) } else { None }
            }
        };
        let p = riga.and_then(|i| self.tab.righe.get(i)).and_then(|r| self.profili.iter().find(|p| p.id == r.ogg)).cloned();
        if p.is_none() {
            f.avviso(&t("Browser"), t("Scegli un profilo nell'elenco (un clic sulla riga), dopo «Avvia ricerca»."));
        }
        p
    }

    pub fn esporta(&mut self, f: &mut Finestra) {
        let Some(p) = self.uno(f) else { return };
        if p.firefox() {
            // il suo database non si apre da qui: lo dice il nucleo
            if let Err(e) = browser::segnalibri(&p.id) {
                f.mostra_errore(&t("Esporta segnalibri"), e);
            }
            return;
        }
        let Some(cartella) = scegli_cartella("") else { return };
        f.in_fondo::<Browser, (PathBuf, usize, usize)>(
            &t("Esporta segnalibri"),
            false,
            move |_, _| browser::esporta_segnalibri(&p.id, &cartella),
            |_, (file, n, persi), f| {
                let mut testo = tf("{0} segnalibri salvati in {1}", &[&n, &file.display()]);
                if let Some(a) = browser::avviso_persi(persi) {
                    testo = format!("{testo}\n\n{a}");
                }
                f.avviso(&t("Esporta segnalibri"), testo);
            },
        );
    }

    pub fn estensioni(&mut self, f: &mut Finestra) {
        let Some(p) = self.uno(f) else { return };
        let titolo = format!("{} - {}", p.browser, p.nome);
        f.in_fondo::<Browser, Vec<Estensione>>(
            &t("Estensioni del browser"),
            false,
            move |_, _| browser::estensioni(&p.id),
            move |_, v, f| {
                if v.is_empty() {
                    f.avviso(&titolo, t("Nessuna estensione."));
                    return;
                }
                let righe: Vec<String> = v.iter().map(|e| format!("{}  {}  ({})", e.nome, e.versione, e.id)).collect();
                f.avviso(&titolo, format!("{}\n\n{}", tf("{0} estensioni (solo elenco):", &[&v.len()]), righe.join("\n")));
            },
        );
    }

    /// Le password scritte si azzerano e il loro campo dimentica anche la cronologia per annullare.
    fn dimentica(&mut self, ctx: &egui::Context) {
        self.campi.dimentica(ctx, &["password", "ripeti"]);
    }

    /// «Copia cifrata dei segnalibri...»: profilo scelto, cartella, poi la finestra della password.
    pub fn copia_cifrata(&mut self, f: &mut Finestra) {
        let Some(p) = self.uno(f) else { return };
        if p.firefox() {
            if let Err(e) = browser::segnalibri(&p.id) {
                f.mostra_errore(&t("Copia cifrata dei segnalibri"), e);
            }
            return;
        }
        let Some(cartella) = scegli_cartella("") else { return };
        self.dimentica(f.ctx());
        self.chiesta = Some(Chiesta::Copia { id: p.id.clone(), titolo: format!("{} - {}", p.browser, p.nome), cartella });
    }

    /// «Apri una copia cifrata...»: il file, la cartella dove mettere i segnalibri, poi la password.
    pub fn apri_copia(&mut self, f: &mut Finestra) {
        let Some(file) = apri_file(&t("Copia cifrata dei segnalibri"), &[copia::ESTENSIONE]) else { return };
        let Some(cartella) = scegli_cartella("") else { return };
        self.dimentica(f.ctx());
        self.chiesta = Some(Chiesta::Apri { file, cartella });
    }

    /// Il pulsante della finestra della password: controlla e avvia il lavoro. Le password si
    /// tolgono dai campi subito, riuscito o no; la copia che va al lavoro si azzera quando finisce.
    /// Il lavoro si puo' fermare (non a meta' della derivazione della chiave: subito dopo).
    pub fn conferma(&mut self, f: &mut Finestra) {
        let Some(chiesta) = self.chiesta.clone() else { return };
        // `grezzo`: gli spazi in una password contano
        let pw = Zeroizing::new(self.campi.grezzo("password"));
        let ripetuta = Zeroizing::new(self.campi.grezzo("ripeti"));
        match chiesta {
            Chiesta::Copia { id, cartella, .. } => {
                if let Err(e) = copia::password_buona(&pw, &ripetuta) {
                    f.mostra_errore(&t("Copia cifrata dei segnalibri"), e);
                    return;
                }
                self.dimentica(f.ctx());
                self.chiesta = None;
                f.in_fondo::<Browser, (PathBuf, usize, usize)>(
                    &t("Copia cifrata dei segnalibri"),
                    true,
                    move |ferma, _| browser::copia_cifrata_con(&id, &cartella, &pw, ferma),
                    |_, (file, n, persi), f| {
                        let mut testo = tf("{0} segnalibri nella copia cifrata {1}", &[&n, &file.display()]);
                        if let Some(a) = browser::avviso_persi(persi) {
                            testo = format!("{testo}\n\n{a}");
                        }
                        let testo = format!("{testo}\n\n{}", t("Se dimentichi la password nessuno può riaprire i file: non c'è modo di recuperarla."));
                        f.avviso(&t("Copia cifrata dei segnalibri"), testo);
                    },
                );
            }
            Chiesta::Apri { file, cartella } => {
                if pw.is_empty() {
                    f.mostra_errore(&t("Apri una copia cifrata"), Errore::valore(t("Scrivi la password.")));
                    return;
                }
                self.dimentica(f.ctx());
                self.chiesta = None;
                f.in_fondo::<Browser, (PathBuf, usize)>(
                    &t("Apri una copia cifrata"),
                    true,
                    move |ferma, _| browser::apri_copia_con(&file, &cartella, &pw, ferma),
                    |_, (nuova, n), f| {
                        let testo = format!(
                            "{}\n\n{}",
                            tf("{0} segnalibri pronti da importare nel browser, in {1}", &[&n, &nuova.display()]),
                            t("Nel browser: Segnalibri, Importa segnalibri e impostazioni, File HTML dei preferiti. Impostazioni ed estensioni da rimettere a mano sono nel leggimi.txt.")
                        );
                        f.avviso(&t("Apri una copia cifrata"), testo);
                    },
                );
            }
        }
    }

    fn disegna_password(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let Some(chiesta) = self.chiesta.clone() else { return };
        let p = f.palette();
        let ctx = ui.ctx().clone();
        let (mut aperta, mut ok, mut annulla) = (true, false, false);
        let (titolo, spiega, tasto) = match &chiesta {
            Chiesta::Copia { titolo, cartella, .. } => (
                t("Copia cifrata dei segnalibri"),
                tf(
                    "Segnalibri, impostazioni semplici ed elenco delle estensioni di {0}, cifrati in un file nuovo in {1}. Password, cookie e cronologia non entrano mai nella copia.",
                    &[titolo, &cartella.display()],
                ),
                t("Cifra e salva"),
            ),
            Chiesta::Apri { file, cartella } => (
                t("Apri una copia cifrata"),
                tf("{0}\nI segnalibri vanno in una cartella nuova dentro {1}.", &[&file.display(), &cartella.display()]),
                t("Apri la copia"),
            ),
        };
        let da_fare = matches!(chiesta, Chiesta::Copia { .. });
        egui::Window::new(&titolo).open(&mut aperta).collapsible(false).resizable(false).show(&ctx, |ui| {
            ui.add(egui::Label::new(RichText::new(spiega).color(p.tenue)).wrap());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                self.campi.segreto(ui, "password", &t("Password"), 220.0);
                if da_fare {
                    self.campi.segreto(ui, "ripeti", &t("ripetila"), 220.0);
                }
            });
            if da_fare {
                // la password non si salva: persa quella, persa la copia
                let nota = format!(
                    "{}\n{}",
                    tf("La password deve avere almeno {0} caratteri.", &[&copia::MINIMO]),
                    t("Se dimentichi la password nessuno può riaprire i file: non c'è modo di recuperarla.")
                );
                ui.add(egui::Label::new(RichText::new(nota).color(p.muto)).wrap());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ok = ui.add(Pulsante::new(tasto, p).stile(Stile::Accento)).clicked();
                annulla = ui.add(Pulsante::new(t("Annulla"), p)).clicked();
            });
        });
        if ok {
            self.conferma(f);
        } else if annulla || !aperta {
            self.dimentica(&ctx);
            self.chiesta = None;
        }
    }

    pub fn impostazioni(&mut self, f: &mut Finestra) {
        let Some(p) = self.uno(f) else { return };
        match browser::apri_impostazioni(&p.id) {
            Ok(()) => f.stato(tf("Aperta in {0} la pagina per cancellare i dati di navigazione.", &[&p.browser])),
            Err(e) => f.mostra_errore(&t("Apri impostazioni dati"), e),
        }
    }
}

impl Scheda for Browser {
    fn titolo(&self) -> &'static str {
        "Browser"
    }

    fn sezione(&self) -> &'static str {
        "Browser"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Si toglie solo la cache, che il browser rifà da solo. Password, cookie e cronologia non si leggono né si toccano: qui se ne vede solo quanto pesano. Per cancellarli usa «Apri impostazioni dati».",
                ))
                .color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(
            ui,
            p,
            &[
                "Avvia ricerca",
                "Pulisci la cache degli spuntati",
                "Esporta segnalibri",
                "Copia cifrata dei segnalibri...",
                "Apri una copia cifrata...",
                "Estensioni del browser",
                "Apri impostazioni dati",
            ],
            true,
        ) {
            Some(0) => self.cerca(f),
            Some(1) => self.pulisci(f),
            Some(2) => self.esporta(f),
            Some(3) => self.copia_cifrata(f),
            Some(4) => self.apri_copia(f),
            Some(5) => self.estensioni(f),
            Some(6) => self.impostazioni(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
        self.disegna_password(ui, f);
    }
}

#[cfg(test)]
#[path = "prove/browser.rs"]
mod prove;
