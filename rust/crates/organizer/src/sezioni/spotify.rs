// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Spotify (gruppo Export): copia in CSV di playlist, preferiti, podcast, audiolibri, artisti
//! seguiti e ascolti di fino a 10 profili, a frequenza scelta, e import di una copia su un
//! profilo collegato. Piano: `PIANO_SPOTIFY.md`; nucleo: `organizer_core::spotify`.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::spotify::{self as sp, Archivio, Cadenza, Profilo, cadenza_in_parole, copia::EsitoCopia, importa, stato_profilo};
use organizer_core::{ambiente, t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda, scegli_cartella};
use crate::tabella::{Tabella, apri_file};
use crate::tutorial::{self, Aperto, Fare};

const TITOLO: &str = "Spotify";
/// I pulsanti sotto l'elenco dei profili, nell'ordine di `disegna`.
const AZIONI: [&str; 8] = [
    segna("Collega un profilo"),
    segna("Rifai il login"),
    segna("Copia adesso"),
    segna("Pianifica…"),
    segna("Non pianificare"),
    segna("Importa una copia…"),
    segna("Apri la cartella"),
    segna("Scollega…"),
];

pub struct Spotify {
    pub campi: Campi,
    pub archivio: Archivio,
    /// l'id Spotify del profilo scelto nell'elenco
    pub scelto: Option<String>,
    pub tutorial: Option<Aperto>,
}

impl Default for Spotify {
    fn default() -> Self {
        let mut s = Spotify {
            campi: Campi::nuovi()
                .con_testo("client_id", "")
                .con_testo("client_id_2", "")
                .con_testo("destinazione", "")
                .con_testo("giorni", &sp::GIORNI_STORICO.to_string())
                .fuori_firma(&["client_id", "client_id_2", "destinazione", "giorni"]),
            archivio: Archivio::default(),
            scelto: None,
            tutorial: None,
        };
        s.ricarica();
        s
    }
}

/// I collaudi senza cartella dati di prova non toccano i profili veri.
fn vero() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

/// Apre il consenso di Spotify nel browser predefinito.
fn apri_browser(url: &str) -> organizer_core::base::Esito<()> {
    organizer_core::processo::apri_indirizzo(url)?;
    Ok(())
}

impl Spotify {
    /// Rilegge impostazioni e profili.
    pub fn ricarica(&mut self) {
        if !vero() {
            return;
        }
        match sp::carica() {
            Ok(a) => {
                self.campi.metti_testo("client_id", &a.client_id);
                self.campi.metti_testo("client_id_2", &a.client_id_2);
                self.campi.metti_testo("destinazione", &a.cartella_copie().display().to_string());
                self.campi.metti_testo("giorni", &a.giorni_storico.to_string());
                self.archivio = a;
            }
            Err(_) => self.archivio = Archivio::default(),
        }
        if self.scelto.as_ref().is_some_and(|id| self.archivio.profilo(id).is_none()) {
            self.scelto = None;
        }
        if self.scelto.is_none() {
            self.scelto = self.archivio.profili.first().map(|p| p.id.clone());
        }
    }

    fn corrente(&self, f: &mut Finestra) -> Option<Profilo> {
        let p = self.scelto.as_ref().and_then(|id| self.archivio.profilo(id)).cloned();
        if p.is_none() {
            f.avviso(&t(TITOLO), t("Scegli prima un profilo nell'elenco (o collegane uno)."));
        }
        p
    }

    pub fn salva_client_id(&mut self, f: &mut Finestra) {
        let (uno, due) = (self.campi.testo("client_id"), self.campi.testo("client_id_2"));
        let esito = sp::metti_client_id_n(1, &uno).and_then(|()| sp::metti_client_id_n(2, &due));
        match esito {
            Ok(()) => f.stato(t("Client ID salvato.")),
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
        self.ricarica();
    }

    pub fn salva_cartella(&mut self, f: &mut Finestra) {
        let dove = self.campi.testo("destinazione");
        let dove = dove.trim().to_string();
        let Some(giorni) = self.campi.testo("giorni").trim().parse::<u32>().ok().filter(|g| *g <= 3650) else {
            f.avviso(&t(TITOLO), t("Giorni di storico: un numero da 0 a 3650 (0 = solo l'ultima copia)."));
            return;
        };
        if !dove.is_empty() && !Path::new(&dove).is_absolute() {
            f.avviso(&t(TITOLO), t("Serve un percorso completo."));
            return;
        }
        let esito = sp::modifica(|a| {
            a.destinazione = dove;
            a.giorni_storico = giorni;
            Ok(())
        });
        match esito {
            Ok(()) => f.stato(t("Cartella delle copie salvata.")),
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
        self.ricarica();
    }

    /// Collega un profilo nuovo (`None`) o rifà il login di quello scelto.
    pub fn collega(&mut self, f: &mut Finestra, di_nuovo: bool) {
        let profilo = if di_nuovo {
            let Some(p) = self.corrente(f) else { return };
            Some(p.id)
        } else {
            None
        };
        f.stato(t("Si apre il browser: scegli l'account Spotify e accetta (hai 15 minuti)."));
        f.in_fondo::<Spotify, Profilo>(
            &t("Collega un profilo"),
            true,
            move |ferma, _| sp::collega(ferma, profilo.as_deref(), &apri_browser),
            |s, p, f| {
                f.in_primo_piano();
                s.scelto = Some(p.id.clone());
                s.ricarica();
                f.stato(tf("Collegato: {0}. Ora «Copia adesso» o «Pianifica…».", &[&p.nome]));
            },
        );
    }

    pub fn copia_adesso(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        f.in_fondo::<Spotify, EsitoCopia>(
            &t("Copia adesso"),
            true,
            move |ferma, av| {
                let passi = std::sync::atomic::AtomicUsize::new(0);
                sp::copia::esegui(&p.id, ferma, &|_| {
                    let n = passi.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    av.av(n, 0);
                })
            },
            |s, e, f| {
                s.ricarica();
                f.stato(format!("{} {}", tf("Copia fatta: {0} playlist in {1}.", &[&e.playlist, &e.zip.display()]), e.dopo_playlist()));
                if !e.saltate.is_empty() {
                    f.attenzione(&t(TITOLO), tf("Spotify non ha dato queste parti (restano quelle della copia prima): {0}", &[&e.saltate.join(", ")]));
                }
            },
        );
    }

    /// «Pianifica…»: l'ora, poi ogni quanto.
    pub fn pianifica(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        let ora = sp::pianificazione(&p).map_or_else(|| "03:00".to_string(), |j| j.ora);
        f.chiedi_testo::<Spotify>(&t("Pianifica"), t("A che ora parte il controllo ogni giorno? (HH:MM, 24 ore)"), &ora, move |_, ora, f| {
            let scelte = vec![t("Ogni giorno"), t("Una volta a settimana"), t("Ogni tot giorni")];
            f.scegli::<Spotify>(&t("Pianifica"), t("Ogni quanto fare la copia?"), scelte, move |s, i, f| match i {
                0 => s.metti_pianificazione(&p.id, &ora, Cadenza::Giornaliera, f),
                1 => f.chiedi_testo::<Spotify>(&t("Pianifica"), t("Che giorno? (1 = lunedì … 7 = domenica)"), "1", move |s, g, f| {
                    match g.trim().parse::<u8>().ok().filter(|g| (1..=7).contains(g)) {
                        Some(giorno) => s.metti_pianificazione(&p.id, &ora, Cadenza::Settimanale { giorno }, f),
                        None => f.avviso(&t(TITOLO), t("Un numero da 1 a 7.")),
                    }
                }),
                _ => f.chiedi_testo::<Spotify>(&t("Pianifica"), t("Ogni quanti giorni? (da 2 a 30)"), "3", move |s, g, f| {
                    match g.trim().parse::<u32>().ok().filter(|g| (2..=sp::GIORNI_MASSIMI).contains(g)) {
                        Some(giorni) => s.metti_pianificazione(&p.id, &ora, Cadenza::OgniGiorni { giorni }, f),
                        None => f.avviso(&t(TITOLO), t("Un numero da 2 a 30.")),
                    }
                }),
            });
        });
    }

    fn metti_pianificazione(&mut self, id: &str, ora: &str, c: Cadenza, f: &mut Finestra) {
        match sp::pianifica(id, ora.trim(), c) {
            Ok(j) => f.stato(tf("Pianificata alle {0}, {1}.", &[&j.ora, &cadenza_in_parole(c)])),
            Err(e) => f.mostra_errore(&t("Pianifica"), e),
        }
        self.ricarica();
    }

    pub fn non_pianificare(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        match sp::togli_pianificazione(&p.id) {
            Ok(true) => f.stato(t("Copia automatica tolta.")),
            Ok(false) => f.stato(t("Nessuna copia automatica da togliere.")),
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
        self.ricarica();
    }

    pub fn apri_cartella_profilo(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        let c = self.archivio.cartella_copie().join(&p.cartella);
        if !c.is_dir() {
            f.avviso(&t(TITOLO), t("Nessuna copia ancora: prima «Copia adesso»."));
            return;
        }
        if let Err(e) = organizer_core::processo::apri(&c) {
            f.mostra_errore(&t(TITOLO), organizer_core::base::Errore::from(e));
        }
    }

    pub fn scollega(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        let domanda = tf(
            "Scollegare «{0}»? Il login viene tolto da questo PC e la copia automatica si ferma. Le copie già fatte restano. Per togliere anche il permesso su Spotify: spotify.com/account/apps.",
            &[&p.nome],
        );
        f.chiedi::<Spotify>(&t(TITOLO), domanda, move |s, f| {
            match sp::scollega(&p.id) {
                Ok(_) => f.stato(tf("Scollegato: {0}.", &[&p.nome])),
                Err(e) => f.mostra_errore(&t(TITOLO), e),
            }
            s.scelto = None;
            s.ricarica();
        });
    }

    /// «Importa una copia…»: da dove, su quale profilo (lo scelto), mantenere o sostituire,
    /// login di scrittura, anteprima, conferma, import.
    pub fn importa(&mut self, f: &mut Finestra) {
        let Some(p) = self.corrente(f) else { return };
        let iniziale = self.archivio.cartella_copie().display().to_string();
        let scelte = vec![t("La cartella «ultimo» di una copia"), t("Uno zip dello storico")];
        let domanda = tf("Importare una copia su «{0}» (il profilo scelto)? Da dove?", &[&p.nome]);
        f.scegli::<Spotify>(&t("Importa"), domanda, scelte, move |_, i, f| {
            let da: Option<PathBuf> = if i == 0 { scegli_cartella(&iniziale) } else { apri_file("zip", &["zip"]) };
            let Some(da) = da else { return };
            let modi = vec![
                t("Mantieni quello che c'è: aggiunge solo quello che manca"),
                t("Sostituisci: toglie dalla libreria quello che non c'è nella copia"),
            ];
            let testo = t("Il profilo ha già preferiti e playlist: cosa farne? Con «Sostituisci» prima si fa una copia del profilo, e ascolti recenti e più ascoltati non cambiano comunque (Spotify non lo permette).");
            f.scegli::<Spotify>(&t("Importa"), testo, modi, move |_, m, f| {
                let modo = if m == 1 { importa::Modo::Sostituisci } else { importa::Modo::Mantieni };
                f.stato(t("Si apre il browser: accedi con l'account di destinazione e accetta i permessi di scrittura (solo per questo import)."));
                let id = p.id.clone();
                f.in_fondo::<Spotify, importa::Preparato>(
                    &t("Importa"),
                    true,
                    move |ferma, av| {
                        let passi = std::sync::atomic::AtomicUsize::new(0);
                        importa::prepara(&da, &id, modo, ferma, &apri_browser, &|_| {
                            av.av(passi.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, 0);
                        })
                    },
                    |s, prep, f| s.conferma_import(prep, f),
                );
            });
        });
    }

    fn conferma_import(&mut self, prep: importa::Preparato, f: &mut Finestra) {
        f.in_primo_piano();
        self.ricarica();
        if prep.piano.vuoto() {
            f.avviso(&t("Importa"), tf("«{0}» ha già tutto quello che c'è nella copia.", &[&prep.nome]));
            return;
        }
        let r = prep.piano.riassunto();
        let parti = |m: &std::collections::BTreeMap<String, usize>| {
            let v: Vec<String> = m.iter().filter(|x| *x.1 > 0).map(|(k, n)| format!("{} {n}", t(k))).collect();
            if v.is_empty() { t("niente") } else { v.join(", ") }
        };
        let mut testo = tf("Su «{0}»:\n\nDa aggiungere: {1}.", &[&prep.nome, &parti(&r.aggiungi)]);
        testo.push('\n');
        testo.push_str(&tf(
            "Playlist: {0} nuove, {1} completate, {2} da seguire ({3} brani).",
            &[&r.playlist_nuove, &r.playlist_completate, &r.playlist_seguite, &r.brani_in_playlist],
        ));
        let sostituisci = prep.modo == importa::Modo::Sostituisci;
        if sostituisci {
            testo.push_str("\n\n");
            testo.push_str(&tf("Da TOGLIERE dalla libreria: {0}.", &[&parti(&r.togli)]));
            if !r.playlist_non_piu_seguite.is_empty() {
                let nomi: Vec<String> = r.playlist_non_piu_seguite.iter().take(15).cloned().collect();
                testo.push('\n');
                testo.push_str(&tf(
                    "Playlist da non seguire più ({0}): {1}. Quelle tue si recuperano per 90 giorni da spotify.com/account/recover-playlists.",
                    &[&r.playlist_non_piu_seguite.len(), &nomi.join(", ")],
                ));
            }
            testo.push('\n');
            testo.push_str(&t("La copia del profilo fatta prima dell'import è nella sua cartella."));
        }
        testo.push_str("\n\n");
        testo.push_str(&t("Procedo?"));
        f.chiedi::<Spotify>(&t("Importa"), testo, move |_, f| {
            f.in_fondo::<Spotify, importa::EsitoImport>(
                &t("Importa"),
                true,
                move |ferma, av| {
                    let passi = std::sync::atomic::AtomicUsize::new(0);
                    importa::applica(prep, ferma, &|_| av.av(passi.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, 0))
                },
                |s, e, f| {
                    s.ricarica();
                    f.stato(tf(
                        "Import fatto: {0} aggiunti, {1} tolti, {2} playlist create, {3} brani in playlist.",
                        &[&e.aggiunti, &e.tolti, &e.playlist_create, &e.brani_in_playlist],
                    ));
                    if !e.rifiutati.is_empty() {
                        f.attenzione(&t("Importa"), e.rifiutati.join("\n"));
                    }
                },
            );
        });
        if sostituisci {
            f.segna_irreversibile();
        }
    }
}

impl Scheda for Spotify {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Spotify"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.ricarica(); // la copia automatica puo' aver girato mentre si guardava altro
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Copia in CSV (formato Exportify) di playlist, brani e album preferiti, podcast, audiolibri, artisti seguiti e ascolti di fino a 10 profili, con lo storico in zip datati. Le copie leggono soltanto; il login resta su questo PC, cifrato.",
                ))
                .color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "client_id", &t("Client ID"), 260.0);
            self.campi.campo(ui, "client_id_2", &t("secondo Client ID (profili 6-10)"), 260.0);
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Salva i Client ID"), p)).clicked() {
                self.salva_client_id(f);
            }
            if ui.add(Pulsante::new(tf("Tutorial {0}", &[&TITOLO]), p)).clicked() {
                self.tutorial = Some(Aperto::nuovo(&tutorial::SPOTIFY));
            }
        });
        self.campi.cartella(ui, p, "destinazione", &t("Cartella delle copie"));
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "giorni", &t("giorni di storico"), 50.0);
            if ui.add(Pulsante::new(t("Salva la cartella"), p)).clicked() {
                self.salva_cartella(f);
            }
        });
        ui.add_space(6.0);
        let n = self.archivio.profili.len();
        ui.label(RichText::new(tf("Profili collegati: {0} di {1}", &[&n, &sp::MAX_PROFILI])).color(p.testo));
        if n == 0 {
            ui.label(RichText::new(t("Nessun profilo. Salva il Client ID, poi «Collega un profilo».")).color(p.muto));
        }
        let mut scelta = None;
        egui::ScrollArea::vertical().id_salt("profili_spotify").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
            for q in &self.archivio.profili {
                let (testo, guarda) = stato_profilo(q);
                let colore = if guarda {
                    p.avviso()
                } else if q.ultima_ok > 0 {
                    p.ok
                } else {
                    p.muto
                };
                let attivo = self.scelto.as_deref() == Some(q.id.as_str());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25cf}").color(colore));
                    if ui.selectable_label(attivo, format!("{}  ({testo})", q.nome)).clicked() {
                        scelta = Some(q.id.clone());
                    }
                });
            }
        });
        if let Some(id) = scelta {
            self.scelto = Some(id);
        }
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Per collegare un altro account: nella pagina di Spotify premi «Non sei tu?» e accedi con l'altro account. Non serve uscire dal browser né usare una finestra in incognito.",
                ))
                .color(p.muto),
            )
            .wrap(),
        );
        match Tabella::<()>::pulsanti(ui, p, &AZIONI, true) {
            Some(0) => self.collega(f, false),
            Some(1) => self.collega(f, true),
            Some(2) => self.copia_adesso(f),
            Some(3) => self.pianifica(f),
            Some(4) => self.non_pianificare(f),
            Some(5) => self.importa(f),
            Some(6) => self.apri_cartella_profilo(f),
            Some(7) => self.scollega(f),
            _ => {}
        }
        if tutorial::mostra(&mut self.tutorial, ui, f) == Some(Fare::Finale) {
            self.collega(f, false);
        }
    }
}

#[cfg(test)]
#[path = "prove/spotify.rs"]
mod prove;
