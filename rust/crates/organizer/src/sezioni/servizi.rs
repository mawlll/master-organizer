// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Gruppo Export oltre a Spotify: «File scaricati» (Netflix, pacchetti dei dati, Google Takeout,
//! senza account) e «Servizi con API» (Jellyfin, Emby, Plex, Trakt, Tidal, YouTube con API
//! ufficiale). «Altri servizi» e' il nome tenuto per quelli senza API ufficiale, se arriveranno.
//! Ogni servizio ha il suo tutorial passo passo (`crate::tutorial`). Piano: `PIANO_EXPORT.md`; nucleo: `organizer_core::servizi`.

use std::path::PathBuf;

use egui::{RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::servizi::{self as sv, Account, Impostazioni, Servizio};
use organizer_core::{t, tf};

use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda, scegli_cartella};
use crate::tabella::{Tabella, apri_file};
use crate::tema::Palette;
use crate::tutorial::{self, Aperto, Fare, Tutorial};

/// I collaudi senza cartella dati di prova non toccano le impostazioni vere.
fn vero() -> bool {
    !cfg!(test) || organizer_core::ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

fn apri_browser(url: &str) -> organizer_core::base::Esito<()> {
    organizer_core::processo::apri_indirizzo(url)?;
    Ok(())
}

/// L'elenco dei servizi, una riga l'uno, coi pulsanti in colonna.
fn griglia(ui: &mut Ui, nome: &str, righe: impl FnOnce(&mut Ui)) {
    egui::Grid::new(nome).spacing([8.0, 6.0]).show(ui, righe);
}

fn pulsante_tutorial(ui: &mut Ui, p: &Palette, quale: &'static Tutorial, aperto: &mut Option<Aperto>) {
    if ui.add(Pulsante::new(tf("Tutorial {0}", &[&quale.nome]), p)).clicked() {
        *aperto = Some(Aperto::nuovo(quale));
    }
}

fn apri_cartella(f: &mut Finestra, p: &std::path::Path) {
    if let Err(e) = std::fs::create_dir_all(p).and_then(|()| organizer_core::processo::apri(p)) {
        f.mostra_errore("Export", e);
    }
}

// --- File scaricati ---------------------------------------------------------------------------

const AZIONI_FILE: [&str; 3] = [segna("Scegli una cartella…"), segna("Apri la cartella"), segna("Scegli un file o uno zip…")];

/// I servizi con un file da scaricare: il tutorial e cosa se ne ricava.
const TUTORIAL_FILE: [(&Tutorial, &str); 4] = [
    (&tutorial::FILE_NETFLIX, segna("titoli visti di un profilo, file pronto subito")),
    (&tutorial::FILE_NETFLIX_TUTTO, segna("titoli visti di tutti i profili, fino a 30 giorni di attesa")),
    (&tutorial::FILE_SPOTIFY, segna("cronologia degli ascolti, anche con account gratuito")),
    (&tutorial::FILE_YOUTUBE, segna("cronologia, iscrizioni e playlist da Google Takeout")),
];

#[derive(Default)]
pub struct FileScaricati {
    pub tutorial: Option<Aperto>,
}

impl FileScaricati {
    fn verso() -> PathBuf {
        sv::carica().unwrap_or_default().cartella_copie().join("File scaricati")
    }

    pub fn importa(&mut self, f: &mut Finestra, da: PathBuf) {
        let verso = Self::verso();
        f.in_fondo::<FileScaricati, sv::file::EsitoFile>(
            &t("File scaricati"),
            true,
            move |ferma, _| sv::file::importa(&[da], &verso, ferma),
            |_, e, f| {
                let parti: Vec<String> = e.parti.iter().map(|p| tf("{0}: {1} nuove ({2} in tutto)", &[&p.file, &p.nuove, &p.totale])).collect();
                f.stato(tf("Fatto: {0}.", &[&parti.join("; ")]));
                if !e.saltati.is_empty() {
                    f.attenzione(&t("File scaricati"), tf("Saltati: {0}", &[&e.saltati.join(", ")]));
                }
            },
        );
    }

    fn scegli_file(&mut self, f: &mut Finestra) {
        if let Some(da) = apri_file(&t("CSV, JSON o zip"), &["csv", "json", "zip"]) {
            self.importa(f, da);
        }
    }
}

impl Scheda for FileScaricati {
    fn titolo(&self) -> &'static str {
        "File scaricati"
    }

    fn sezione(&self) -> &'static str {
        "FileScaricati"
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Dai file che scarichi tu dai servizi: niente account, niente rete. Ogni file nuovo si unisce ai CSV già fatti.",
                ))
                .color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(tf("Cartella: {0}", &[&Self::verso().display()])).color(p.muto));
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(ui, p, &AZIONI_FILE, true) {
            Some(0) => {
                if let Some(da) = scegli_cartella("") {
                    self.importa(f, da);
                }
            }
            Some(1) => apri_cartella(f, &Self::verso()),
            Some(2) => self.scegli_file(f),
            _ => {}
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Come scaricare i tuoi dati, passo passo:")).color(p.testo));
        ui.add_space(4.0);
        griglia(ui, "tutorial_file", |ui| {
            for (quale, cosa) in TUTORIAL_FILE {
                pulsante_tutorial(ui, p, quale, &mut self.tutorial);
                ui.label(RichText::new(t(cosa)).color(p.muto));
                ui.end_row();
            }
        });
        if tutorial::mostra(&mut self.tutorial, ui, f) == Some(Fare::Finale) {
            self.scegli_file(f);
        }
    }
}

// --- Servizi con API --------------------------------------------------------------------------

/// I servizi dell'elenco: il tutorial, cosa si copia e l'azione di «Collega» (vedi `esegui`).
const SERVIZI: [(&Tutorial, &str, usize); 6] = [
    (&tutorial::JELLYFIN, segna("visti e preferiti dal tuo server"), 0),
    (&tutorial::EMBY, segna("visti e preferiti dal tuo server"), 0),
    (&tutorial::PLEX, segna("cronologia di visione dei tuoi server"), 1),
    (&tutorial::TRAKT, segna("cronologia, voti, watchlist, collezione e liste"), 2),
    (&tutorial::TIDAL, segna("brani, album, artisti preferiti e playlist"), 3),
    (&tutorial::YOUTUBE, segna("playlist, «Mi piace» e iscrizioni"), 4),
];

/// I servizi non ufficiali (sezione «Altri servizi»).
const ALTRI: [(&Tutorial, &str, usize); 3] = [
    (&tutorial::DEEZER, segna("brani, album, artisti preferiti e playlist di un profilo pubblico"), 9),
    (&tutorial::YTMUSIC, segna("brani piaciuti, playlist, album, artisti e cronologia, coi cookie del browser"), 10),
    (&tutorial::TIDAL_APP, segna("brani, album, artisti preferiti e playlist, con un codice e senza creare un'app"), 11),
];

/// La posta (sezione «Posta»): ogni strada copia tutta la casella in cartelle.
const POSTA: [(&Tutorial, &str, usize); 3] = [
    (&tutorial::GMAIL, segna("Gmail e Google Workspace, col login nel browser"), 13),
    (&tutorial::OUTLOOK, segna("Outlook, Hotmail e Microsoft 365, col login nel browser"), 14),
    (&tutorial::POSTA, segna("tutti gli altri servizi, con la password (Gmail con quella per le app)"), 12),
];

/// Quali servizi mostra una sezione.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gruppo {
    #[default]
    Api,
    /// i servizi non ufficiali
    Altri,
    Posta,
}

impl Gruppo {
    fn di(s: Servizio) -> Self {
        match s {
            Servizio::Posta => Gruppo::Posta,
            s if s.non_ufficiale() => Gruppo::Altri,
            _ => Gruppo::Api,
        }
    }
}

/// I pulsanti sotto gli account collegati; [`NUMERI`] = la loro azione in `esegui`.
const AZIONI: [&str; 4] = [segna("Imposta app…"), segna("Apri la cartella"), segna("Scollega…"), segna("Copia adesso")];
const NUMERI: [usize; 4] = [6, 7, 8, 5];

#[derive(Default)]
pub struct ServiziApi {
    pub imp: Impostazioni,
    pub scelto: Option<String>,
    /// L'azione chiesta mentre un collegamento era ancora in attesa: parte appena quello si ferma.
    pub in_attesa: Option<usize>,
    pub tutorial: Option<Aperto>,
    /// la sezione mostra solo questi servizi e i loro account
    pub gruppo: Gruppo,
}

impl ServiziApi {
    pub fn ricarica(&mut self) {
        if !vero() {
            return;
        }
        self.imp = sv::carica().unwrap_or_default();
        if self.scelto.as_ref().is_some_and(|id| !self.miei().any(|a| &a.id == id)) {
            self.scelto = None;
        }
        if self.scelto.is_none() {
            let primo = self.miei().next().map(|a| a.id.clone());
            self.scelto = primo;
        }
    }

    /// Gli account di questa sezione.
    fn miei(&self) -> impl Iterator<Item = &Account> {
        self.imp.account.iter().filter(|a| Gruppo::di(a.servizio) == self.gruppo)
    }

    fn servizi(&self) -> &'static [(&'static Tutorial, &'static str, usize)] {
        match self.gruppo {
            Gruppo::Api => &SERVIZI,
            Gruppo::Altri => &ALTRI,
            Gruppo::Posta => &POSTA,
        }
    }

    /// Tidal non ufficiale: un codice da confermare sul sito di Tidal, come su una TV.
    pub fn collega_tidal_app(&mut self, f: &mut Finestra) {
        f.stato(t("Si apre il browser: accedi a Tidal e conferma il codice (hai 5 minuti)."));
        f.in_fondo::<ServiziApi, Account>(
            &t("Collega"),
            true,
            move |ferma, avanza| {
                sv::tidal_app::collega(ferma, &|url: &str, codice: &str| {
                    avanza.copia(codice);
                    avanza.testo(tf("Codice Tidal {0} copiato negli appunti: confermalo nella pagina {1} che si è aperta nel browser.", &[&codice, &url]));
                    // la pagina accetta il codice nell'indirizzo: si apre gia' scritto
                    apri_browser(&format!("{url}/{codice}"))
                })
            },
            ServiziApi::collegato,
        );
    }

    /// YouTube Music: i cookie del browser, chiesti come una password e salvati solo cifrati.
    pub fn collega_ytmusic(&mut self, f: &mut Finestra) {
        let testo = t("Cookie di music.youtube.com (valgono come la password: restano su questo PC, non incollarli mai altrove):");
        f.chiedi_segreto::<ServiziApi>("YouTube Music", testo, |_, cookie, f| {
            let cookie = zeroize::Zeroizing::new(cookie);
            if let Err(e) = sv::ytmusic::pulisci_cookie(&cookie) {
                f.mostra_errore("Export", e);
                return;
            }
            f.in_fondo::<ServiziApi, Account>(&t("Collega"), true, move |ferma, _| sv::ytmusic::collega(&cookie, ferma), ServiziApi::collegato);
        });
    }

    /// Deezer: l'indirizzo del profilo pubblico, nessun login.
    pub fn collega_deezer(&mut self, f: &mut Finestra) {
        f.chiedi_testo::<ServiziApi>("Deezer", t("Indirizzo del tuo profilo Deezer (deve essere pubblico):"), "https://www.deezer.com/", |_, profilo, f| {
            if let Err(e) = sv::deezer::numero_profilo(&profilo) {
                f.mostra_errore("Export", e);
                return;
            }
            f.in_fondo::<ServiziApi, Account>(&t("Collega"), true, move |ferma, _| sv::deezer::collega(&profilo, ferma), ServiziApi::collegato);
        });
    }

    /// Una casella di posta: indirizzo, server (proposto dall'indirizzo) e password.
    pub fn collega_posta(&mut self, f: &mut Finestra) {
        f.chiedi_testo::<ServiziApi>("E-mail", t("Indirizzo e-mail completo:"), "", |_, posta, f| {
            let proposto = match sv::posta::server_per(&posta) {
                Ok(s) => s,
                Err(e) => return f.mostra_errore("Export", e),
            };
            f.chiedi_testo::<ServiziApi>("E-mail", t("Server della posta in arrivo (IMAP). Se non sei sicuro lascia quello proposto:"), &proposto, move |_, server, f| {
                if let Err(e) = sv::posta::server_con_password(&server) {
                    return f.mostra_errore("Export", e);
                }
                let testo = t("Password (con Gmail, Yahoo e iCloud la «password per le app»). Resta su questo computer per le copie dopo:");
                f.chiedi_segreto::<ServiziApi>("E-mail", testo, move |_, password, f| {
                    let password = zeroize::Zeroizing::new(password);
                    f.in_fondo::<ServiziApi, Account>(
                        &t("Collega"),
                        true,
                        move |ferma, _| sv::posta::collega(&posta, &server, &password, ferma),
                        ServiziApi::collegato,
                    );
                });
            });
        });
    }

    /// Gmail o Outlook col login nel browser: si chiede solo l'indirizzo.
    pub fn collega_posta_browser(&mut self, f: &mut Finestra, quale: &'static sv::oauth::Fornitore) {
        if !self.imp.client.contains_key(quale.app) {
            return self.serve_app(f, if quale.app == "Gmail" { &tutorial::GMAIL } else { &tutorial::OUTLOOK });
        }
        f.chiedi_testo::<ServiziApi>(quale.app, t("Indirizzo e-mail completo:"), "", move |_, posta, f| {
            f.stato(t("Si apre il browser: accedi e accetta (hai 15 minuti)."));
            f.in_fondo::<ServiziApi, Account>(
                &t("Collega"),
                true,
                move |ferma, _| sv::posta::collega_dal_browser(quale, &posta, ferma, &apri_browser),
                ServiziApi::collegato,
            );
        });
    }

    /// Senza l'app dell'utente il login non puo' partire: si apre il tutorial, non un errore.
    fn serve_app(&mut self, f: &mut Finestra, quale: &'static Tutorial) {
        self.tutorial = Some(Aperto::nuovo(quale));
        f.stato(tf("Per {0} serve prima la tua app gratuita: segui i passi.", &[&quale.nome]));
    }

    fn corrente(&self, f: &mut Finestra) -> Option<Account> {
        let a = self.scelto.as_ref().and_then(|id| self.imp.account(id)).cloned();
        if a.is_none() {
            f.avviso("Export", t("Scegli prima un account nell'elenco (o collegane uno)."));
        }
        a
    }

    fn collegato(s: &mut ServiziApi, a: Account, f: &mut Finestra) {
        f.in_primo_piano();
        s.scelto = Some(a.id.clone());
        s.ricarica();
        f.stato(tf("Collegato: {0} {1}. Ora «Copia adesso».", &[&a.servizio.nome(), &a.nome]));
    }

    /// Jellyfin o Emby: indirizzo, utente, password (mai salvata).
    pub fn collega_server(&mut self, f: &mut Finestra) {
        f.chiedi_testo::<ServiziApi>(&t("Jellyfin o Emby"), t("Indirizzo del server (per esempio http://192.168.1.10:8096):"), "http://", |_, indirizzo, f| {
            if let Err(e) = sv::server::indirizzo_valido(&indirizzo) {
                f.mostra_errore("Export", e);
                return;
            }
            f.chiedi_testo::<ServiziApi>(&t("Jellyfin o Emby"), t("Nome utente sul server:"), "", move |_, utente, f| {
                let testo = if indirizzo.starts_with("http://") && !indirizzo.contains("127.0.0.1") {
                    t("Password (non si salva; con http passa in chiaro nella rete di casa):")
                } else {
                    t("Password (non si salva):")
                };
                f.chiedi_segreto::<ServiziApi>(&t("Jellyfin o Emby"), testo, move |_, password, f| {
                    let password = zeroize::Zeroizing::new(password);
                    f.in_fondo::<ServiziApi, Account>(
                        &t("Collega"),
                        true,
                        move |ferma, _| sv::server::collega(&indirizzo, &utente, &password, ferma),
                        ServiziApi::collegato,
                    );
                });
            });
        });
    }

    /// Il tutorial di un servizio che si collega dal browser.
    fn tutorial_di(servizio: Servizio) -> &'static Tutorial {
        match servizio {
            Servizio::Jellyfin => &tutorial::JELLYFIN,
            Servizio::Emby => &tutorial::EMBY,
            Servizio::Plex => &tutorial::PLEX,
            Servizio::Trakt => &tutorial::TRAKT,
            Servizio::Tidal => &tutorial::TIDAL,
            Servizio::Youtube => &tutorial::YOUTUBE,
            Servizio::Deezer => &tutorial::DEEZER,
            Servizio::YtMusic => &tutorial::YTMUSIC,
            Servizio::TidalApp => &tutorial::TIDAL_APP,
            Servizio::Posta => &tutorial::POSTA,
        }
    }

    pub fn collega(&mut self, f: &mut Finestra, servizio: Servizio) {
        if matches!(servizio, Servizio::Trakt | Servizio::Tidal | Servizio::Youtube) && !self.imp.client.contains_key(servizio.nome()) {
            return self.serve_app(f, Self::tutorial_di(servizio));
        }
        f.stato(t("Si apre il browser: accedi e accetta (hai 15 minuti)."));
        f.in_fondo::<ServiziApi, Account>(
            &t("Collega"),
            true,
            move |ferma, avanza| match servizio {
                Servizio::Plex => sv::plex::collega(ferma, &apri_browser),
                Servizio::Tidal => sv::tidal::collega(ferma, &apri_browser),
                Servizio::Youtube => sv::youtube::collega(ferma, &apri_browser),
                Servizio::Trakt => sv::trakt::collega(ferma, &|url: &str, codice: &str| {
                    // il codice lo deve scrivere l'utente su Trakt: avviso del sistema (la finestra e' occupata)
                    // copiato negli appunti (owner 19/12/2026): nella pagina di Trakt basta Ctrl+V
                    avanza.copia(codice);
                    organizer_core::notifica::manda("Trakt", &tf("Codice {0} copiato: incollalo con Ctrl+V nella pagina {1}", &[&codice, &url]));
                    // e anche nella barra di stato: la notifica di sistema si puo' perdere
                    avanza.testo(tf("Codice Trakt {0} copiato negli appunti: incollalo con Ctrl+V nella pagina {1} che si è aperta nel browser.", &[&codice, &url]));
                    // la pagina di attivazione accetta il codice nell'indirizzo: si apre gia' scritto
                    if !url.contains('?') && !codice.is_empty() && codice.chars().all(|c| c.is_ascii_alphanumeric()) {
                        apri_browser(&format!("{url}?user_code={codice}"))
                    } else {
                        apri_browser(url)
                    }
                }),
                _ => Err(organizer_core::base::Errore::valore(t("Usa «Collega Jellyfin» o «Collega Emby»."))),
            },
            ServiziApi::collegato,
        );
    }

    pub fn copia(&mut self, f: &mut Finestra) {
        let Some(a) = self.corrente(f) else { return };
        f.in_fondo::<ServiziApi, String>(
            &t("Copia adesso"),
            true,
            move |ferma, av| {
                if a.servizio == Servizio::Posta {
                    // ore di lavoro: si dice a che punto e', non solo che va
                    return sv::copia_account(&a.id, ferma, &|testo| av.testo(testo));
                }
                let passi = std::sync::atomic::AtomicUsize::new(0);
                sv::copia_account(&a.id, ferma, &|_| av.av(passi.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, 0))
            },
            |s, riassunto, f| {
                s.ricarica();
                f.stato(riassunto);
            },
        );
    }

    /// Client ID (e client secret) dell'app dell'utente per i servizi di questa sezione.
    pub fn imposta_app(&mut self, f: &mut Finestra) {
        let app: &'static [&'static str] = if self.gruppo == Gruppo::Posta { &["Gmail", "Outlook"] } else { &["Tidal", "YouTube", "Trakt"] };
        let scelte = app.iter().map(ToString::to_string).collect();
        f.scegli::<ServiziApi>(&t("Imposta app…"), t("Di quale servizio? Serve una tua app gratuita sul sito per sviluppatori del servizio."), scelte, move |s, i, f| {
            s.imposta_app_di(f, app[i.min(app.len() - 1)]);
        });
    }

    /// Client ID (e per Google il client secret) di un'app.
    pub fn imposta_app_di(&mut self, f: &mut Finestra, app: &'static str) {
        let attuale = self.imp.client.get(app).cloned().unwrap_or_default();
        let guida = match app {
            "Gmail" => t("console.cloud.google.com > modalità personale > client di tipo «App desktop». Client ID:"),
            "Outlook" => t("entra.microsoft.com > Registrazioni app > la tua app. ID applicazione (client):"),
            "Tidal" => t("developer.tidal.com > Dashboard > nuova app; Redirect URI http://127.0.0.1 ; permessi user.read collection.read playlists.read. Client ID:"),
            "YouTube" => t("console.cloud.google.com > API YouTube Data v3 > credenziali OAuth di tipo «App desktop». Client ID:"),
            _ => t("developer.trakt.tv > My Apps > nuova app (Redirect URI urn:ietf:wg:oauth:2.0:oob). Basta il Client ID:"),
        };
        f.chiedi_testo::<ServiziApi>(app, guida, &attuale, move |s, id, f| {
            let tolto = match sv::oauth::metti_client_id(app, &id) {
                Ok(tolto) => tolto,
                Err(e) => return f.mostra_errore("Export", e),
            };
            s.ricarica();
            // Trakt: le app nuove non hanno secret; quello delle app vecchie si mette da «export segreto trakt»
            if matches!(app, "YouTube" | "Gmail") {
                // cambiato il Client ID, quello di prima non c'e' piu': va riscritto
                let testo = if tolto { t("Client secret:") } else { t("Client secret (resta su questo PC; vuoto = lascia quello di prima):") };
                f.chiedi_segreto::<ServiziApi>(app, testo, move |_, segreto, f| {
                    let segreto = zeroize::Zeroizing::new(segreto);
                    if !segreto.trim().is_empty()
                        && let Err(e) = sv::oauth::metti_segreto(app, &segreto)
                    {
                        f.mostra_errore("Export", e);
                        return;
                    }
                    f.stato(t("App salvata."));
                });
            } else {
                f.stato(t("App salvata."));
            }
        });
    }

    pub fn scollega(&mut self, f: &mut Finestra) {
        let Some(a) = self.corrente(f) else { return };
        let testo = tf("Scollegare «{0}» ({1})? L'accesso viene tolto da questo PC. Le copie già fatte restano.", &[&a.nome, &a.servizio.nome()]);
        f.chiedi::<ServiziApi>("Export", testo, move |s, f| {
            match sv::scollega(&a.id) {
                Ok(_) => f.stato(tf("Scollegato: {0}.", &[&a.nome])),
                Err(e) => f.mostra_errore("Export", e),
            }
            s.ricarica();
        });
    }

    pub fn apri_cartella_account(&mut self, f: &mut Finestra) {
        let dove = match self.scelto.as_ref().and_then(|id| self.imp.account(id)) {
            Some(a) => sv::cartella_account(a).unwrap_or_else(|_| self.imp.cartella_copie()),
            None => self.imp.cartella_copie(),
        };
        apri_cartella(f, &dove);
    }
}

impl Scheda for ServiziApi {
    fn titolo(&self) -> &'static str {
        segna("Servizi con API")
    }

    fn sezione(&self) -> &'static str {
        "ServiziApi"
    }

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.ricarica();
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                // la frase che dice cosa fa la sezione e' gia' la guida in cima: qui solo il resto
                RichText::new(match self.gruppo {
                    Gruppo::Altri => t("Non ufficiali: questi servizi non offrono un'API con login a chi non è loro socio. Possono smettere di funzionare da un giorno all'altro; il tutorial di ognuno dice cosa rischi."),
                    Gruppo::Api => t("Password mai salvate; i token restano su questo PC. Netflix, Disney+ e simili non hanno API: usa «File scaricati»."),
                    Gruppo::Posta => t("La posta sul server non cambia: niente si cancella, si sposta o si segna come letto. La copia non è cifrata: chi apre la cartella la legge. I messaggi tolti dalla casella restano nella copia."),
                })
                .color(if self.gruppo == Gruppo::Altri { p.avviso() } else { p.tenue }),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let mut chiesta = None;
        griglia(ui, "servizi_api", |ui| {
            for &(quale, cosa, azione) in self.servizi() {
                if ui.add(Pulsante::new(tf("Collega {0}", &[&quale.nome]), p)).clicked() {
                    chiesta = Some(azione);
                }
                pulsante_tutorial(ui, p, quale, &mut self.tutorial);
                ui.label(RichText::new(t(cosa)).color(p.muto));
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(tf("Cartella delle copie: {0}", &[&self.imp.cartella_copie().display()])).color(p.muto));
        ui.label(RichText::new(tf("Account collegati: {0}", &[&self.miei().count()])).color(p.testo));
        let mut scelta = None;
        egui::ScrollArea::vertical().id_salt("account_servizi").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
            for a in self.miei() {
                let (colore, stato) = if !a.errore.is_empty() {
                    (p.avviso(), a.errore.clone())
                } else if a.ultima_ok > 0 {
                    (p.ok, tf("ultima copia {0}", &[&organizer_core::spotify::data(a.ultima_ok)]))
                } else {
                    (p.muto, t("mai copiato"))
                };
                let attivo = self.scelto.as_deref() == Some(a.id.as_str());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25cf}").color(colore));
                    if ui.selectable_label(attivo, format!("{} {}  ({stato})", a.servizio.nome(), a.nome)).clicked() {
                        scelta = Some(a.id.clone());
                    }
                });
            }
        });
        if let Some(id) = scelta {
            self.scelto = Some(id);
        }
        ui.add_space(6.0);
        // l'azione rimandata parte appena il collegamento in attesa si e' fermato
        if let Some(a) = self.in_attesa
            && !f.occupato()
        {
            self.in_attesa = None;
            self.esegui(f, a);
        }
        // senza app da impostare (Deezer non ne ha) il primo pulsante non serve
        let da = usize::from(self.gruppo == Gruppo::Altri);
        if let Some(i) = Tabella::<()>::pulsanti(ui, p, &AZIONI[da..], true) {
            chiesta = NUMERI.get(i + da).copied();
        }
        // il tutorial aperto: il suo ultimo passo collega, quello di mezzo scrive il Client ID
        let nome = self.tutorial.map(|a| a.quale.nome);
        let voce = self.servizi().iter().find(|(q, _, _)| Some(q.nome) == nome);
        match (tutorial::mostra(&mut self.tutorial, ui, f), voce) {
            (Some(Fare::Finale), Some((_, _, azione))) => chiesta = Some(*azione),
            (Some(Fare::ImpostaApp), Some((q, _, _))) => {
                self.imposta_app_di(f, q.nome);
            }
            _ => {}
        }
        if let Some(a) = chiesta {
            self.esegui(f, a);
        }
    }
}

impl ServiziApi {
    /// Un pulsante premuto. Collegare e copiare sono lavori: se c'e' ancora un collegamento in
    /// attesa (codice o consenso mai dati) si ferma da solo e l'azione parte subito dopo; con un
    /// altro lavoro in corso si avvisa PRIMA di chiedere qualcosa (una password scritta si perderebbe).
    pub fn esegui(&mut self, f: &mut Finestra, azione: usize) {
        if (azione <= 5 || azione >= 9) && f.occupato() {
            if f.nome_lavoro() == Some(t("Collega").as_str()) {
                f.ferma_in_silenzio();
                self.in_attesa = Some(azione);
                f.stato(t("Fermo il collegamento in attesa..."));
            } else {
                f.avviso("Master Organizer", t("Aspetta che finisca il lavoro in corso (o premi «Ferma» in basso)."));
            }
            return;
        }
        match azione {
            0 => self.collega_server(f),
            1 => self.collega(f, Servizio::Plex),
            2 => self.collega(f, Servizio::Trakt),
            3 => self.collega(f, Servizio::Tidal),
            4 => self.collega(f, Servizio::Youtube),
            5 => self.copia(f),
            6 => self.imposta_app(f),
            7 => self.apri_cartella_account(f),
            8 => self.scollega(f),
            9 => self.collega_deezer(f),
            10 => self.collega_ytmusic(f),
            11 => self.collega_tidal_app(f),
            12 => self.collega_posta(f),
            13 => self.collega_posta_browser(f, &sv::posta::accesso::GMAIL),
            14 => self.collega_posta_browser(f, &sv::posta::accesso::OUTLOOK),
            _ => {}
        }
    }
}

/// «Altri servizi»: la stessa sezione, coi soli servizi non ufficiali.
pub struct AltriServizi(pub ServiziApi);

impl Default for AltriServizi {
    fn default() -> Self {
        AltriServizi(ServiziApi { gruppo: Gruppo::Altri, ..Default::default() })
    }
}

impl Scheda for AltriServizi {
    fn titolo(&self) -> &'static str {
        segna("Altri servizi")
    }

    fn sezione(&self) -> &'static str {
        "AltriServizi"
    }

    fn interna(&mut self) -> Option<&mut dyn Scheda> {
        Some(&mut self.0)
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        self.0.mostrata(f);
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        self.0.disegna(ui, f);
    }
}

/// «Posta»: la stessa sezione, con le sole caselle di posta.
pub struct Posta(pub ServiziApi);

impl Default for Posta {
    fn default() -> Self {
        Posta(ServiziApi { gruppo: Gruppo::Posta, ..Default::default() })
    }
}

impl Scheda for Posta {
    fn titolo(&self) -> &'static str {
        segna("Posta")
    }

    fn sezione(&self) -> &'static str {
        "Posta"
    }

    fn interna(&mut self) -> Option<&mut dyn Scheda> {
        Some(&mut self.0)
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        self.0.mostrata(f);
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        self.0.disegna(ui, f);
    }
}

#[cfg(test)]
#[path = "prove/servizi.rs"]
mod prove;
