// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I tutorial passo passo del gruppo Export: una finestra con un passo alla volta, i pulsanti per
//! aprire la pagina giusta e copiare i valori da incollare, e all'ultimo passo l'azione vera
//! (collega, scegli il file). Un tutorial per ogni servizio.

use egui::{RichText, Ui};
use organizer_core::lingua::segna;
use organizer_core::{t, tf};

use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::Finestra;

/// Cosa offre un passo oltre al testo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aiuto {
    /// apre questa pagina nel browser
    Pagina(&'static str),
    /// copia questo valore negli appunti
    Copia(&'static str),
    /// chiede alla sezione di fare la cosa vera
    Fai(&'static str, Fare),
}

/// Le azioni che un tutorial puo' chiedere alla sezione che lo mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fare {
    /// l'ultimo passo: collega l'account o scegli il file (il tutorial si chiude)
    Finale,
    /// scrivi il Client ID dell'app (il tutorial resta aperto)
    ImpostaApp,
}

pub struct Passo {
    pub testo: &'static str,
    pub aiuti: &'static [Aiuto],
}

pub struct Tutorial {
    /// il nome del servizio (non si traduce)
    pub nome: &'static str,
    pub passi: &'static [Passo],
}

const fn passo(testo: &'static str, aiuti: &'static [Aiuto]) -> Passo {
    Passo { testo, aiuti }
}

use Aiuto::{Copia, Fai, Pagina};

const COLLEGA: Aiuto = Fai(segna("Collega adesso"), Fare::Finale);
const IMPOSTA: Aiuto = Fai(segna("Scrivi il Client ID"), Fare::ImpostaApp);
const SCEGLI: Aiuto = Fai(segna("Scegli il file…"), Fare::Finale);

const INDIRIZZO_SERVER: Passo = passo(
    segna("Trova l'indirizzo del server: è quello che scrivi nel browser per aprirlo. In casa somiglia a http://192.168.1.10:8096, da fuori a https://media.esempio.it. Se comincia con https:// la porta di solito non serve."),
    &[],
);
const UTENTE_SERVER: Passo = passo(
    segna("Prepara nome utente e password con cui entri in quel server. Basta un utente normale, non serve l'amministratore: si copiano solo i visti e i preferiti di quell'utente."),
    &[],
);
const COLLEGA_SERVER: Passo = passo(
    segna("Premi «Collega adesso» e scrivi indirizzo, nome utente e password. La password serve solo per entrare e non si salva."),
    &[COLLEGA],
);
const ORA_COPIA: &str = segna("Quando l'account compare nell'elenco sceglilo e premi «Copia adesso»: i CSV finiscono nella cartella delle copie. «Apri la cartella» te li mostra.");

pub static JELLYFIN: Tutorial = Tutorial { nome: "Jellyfin", passi: &[INDIRIZZO_SERVER, UTENTE_SERVER, COLLEGA_SERVER, passo(ORA_COPIA, &[])] };
pub static EMBY: Tutorial = Tutorial { nome: "Emby", passi: &[INDIRIZZO_SERVER, UTENTE_SERVER, COLLEGA_SERVER, passo(ORA_COPIA, &[])] };

const ORA_COPIA_POSTA: &str = segna("Scegli l'account nell'elenco e premi «Copia adesso». La prima volta può durare ore: puoi fermarla, la volta dopo riprende da dove era. Poi apri «indice.html» nella cartella.");

pub static POSTA: Tutorial = Tutorial {
    nome: "E-mail",
    passi: &[
        passo(segna("Si copia tutta la casella in cartelle, senza cambiare niente sul server: ogni messaggio ha il file completo (.eml), la pagina da leggere e gli allegati. Outlook e Hotmail non accettano più la password: per loro c'è «Collega Outlook»."), &[]),
        passo(segna("Con Gmail serve una «password per le app» di 16 lettere, non quella con cui entri: accendi la verifica in due passaggi, poi creala da questa pagina. Se Google non te la lascia creare, usa «Collega Gmail»."), &[Pagina("https://myaccount.google.com/apppasswords")]),
        passo(segna("Anche Yahoo e iCloud vogliono una password per le app, da creare nelle impostazioni di sicurezza dell'account. Con gli altri servizi basta di solito la password normale; alcuni chiedono prima di accendere l'accesso IMAP nelle impostazioni della posta."), &[]),
        passo(segna("Premi «Collega adesso» e scrivi indirizzo, server e password. La password resta su questo computer (cifrata su Windows) per le copie dopo; «Scollega» la toglie."), &[COLLEGA]),
        passo(ORA_COPIA_POSTA, &[]),
    ],
};

pub static GMAIL: Tutorial = Tutorial {
    nome: "Gmail",
    passi: &[
        passo(segna("Qui entri con Google nel browser, senza password per le app. Serve una volta sola una tua app gratuita su Google Cloud: vale solo per te. Se hai già la verifica in due passaggi, è più rapido «Collega E-mail» con una password per le app."), &[]),
        passo(segna("Apri questa pagina ed entra con lo stesso account Gmail da copiare: Google la chiama «modalità personale», e l'app funziona solo per l'account che la crea."), &[Pagina("https://console.cloud.google.com/auth/overview/personal")]),
        passo(segna("Come tipo di applicazione scegli «App desktop» e vai avanti. Tieni aperta la finestra con «Client ID» e «Client secret»: il secret poi non si rivede."), &[]),
        passo(segna("Scrivi in Organizer prima il Client ID, poi il Client secret (se Google te ne dà uno). Il secret resta su questo PC (cifrato su Windows)."), &[IMPOSTA]),
        passo(segna("Premi «Collega adesso», scrivi l'indirizzo e accetta nel browser. Google dà un permesso solo, quello completo sulla posta: Organizer legge soltanto, non cancella e non invia niente."), &[COLLEGA]),
        passo(ORA_COPIA_POSTA, &[]),
    ],
};

pub static OUTLOOK: Tutorial = Tutorial {
    nome: "Outlook",
    passi: &[
        passo(segna("Outlook, Hotmail e Microsoft 365 si leggono solo entrando nel browser. Serve una volta sola una tua app registrata da Microsoft: per crearla ci vuole un account Azure, gratuito ma chiede una carta. Con un account di lavoro o scuola l'azienda può bloccare l'accesso."), &[]),
        passo(segna("Con Outlook.com e Hotmail accendi prima l'accesso IMAP: Impostazioni, Posta, «Inoltro e IMAP», poi salva."), &[Pagina("https://outlook.live.com/mail/0/options/mail/forwarding")]),
        passo(segna("Apri le registrazioni delle app e premi «Nuova registrazione». Nome a piacere; fra i tipi di account scegli quello che comprende sia le organizzazioni sia gli account Microsoft personali."), &[Pagina("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade")]),
        passo(segna("Nella stessa pagina, in «URI di reindirizzamento», scegli «Client pubblico/nativo (per dispositivi mobili e desktop)» e incolla il valore qui sotto. Poi registra."), &[Copia("http://localhost")]),
        passo(segna("Copia l'«ID applicazione (client)» e scrivilo in Organizer. Non serve nessun segreto."), &[IMPOSTA]),
        passo(segna("Premi «Collega adesso», scrivi l'indirizzo e accetta nel browser con lo stesso account."), &[COLLEGA]),
        passo(ORA_COPIA_POSTA, &[]),
    ],
};

pub static PLEX: Tutorial = Tutorial {
    nome: "Plex",
    passi: &[
        passo(segna("Serve un account Plex proprietario di almeno un server: si copia solo la tua cronologia sui tuoi server, mai quella degli altri utenti. Il server deve essere acceso."), &[]),
        passo(segna("Premi «Collega adesso»: si apre Plex nel browser. Accedi e accetta la richiesta di Organizer. Hai 15 minuti."), &[COLLEGA]),
        passo(ORA_COPIA, &[]),
    ],
};

pub static TRAKT: Tutorial = Tutorial {
    nome: "Trakt",
    passi: &[
        passo(segna("Apri la pagina per sviluppatori di Trakt, accedi col tuo account (basta quello gratuito) e crea una nuova app in «My Apps»."), &[Pagina("https://developer.trakt.tv")]),
        passo(segna("Dai all'app un nome a piacere. In «Redirect URI» incolla il valore qui sotto, poi salva."), &[Copia("urn:ietf:wg:oauth:2.0:oob")]),
        passo(segna("Copia il «Client ID» dell'app e scrivilo in Organizer. Il «Client Secret» non serve, anche se la pagina dice che non è stato emesso."), &[IMPOSTA]),
        passo(segna("Premi «Collega adesso»: si apre Trakt col codice già scritto (è anche negli appunti, si incolla con Ctrl+V). Conferma e accetta."), &[COLLEGA]),
        passo(ORA_COPIA, &[]),
    ],
};

pub static TIDAL: Tutorial = Tutorial {
    nome: "Tidal",
    passi: &[
        passo(segna("Apri la pagina per sviluppatori di Tidal, accedi col tuo account e crea una nuova app dalla «Dashboard»."), &[Pagina("https://developer.tidal.com/dashboard")]),
        passo(segna("Nelle impostazioni dell'app aggiungi questo «Redirect URI»."), &[Copia("http://127.0.0.1")]),
        passo(segna("Fra i permessi («Scopes») accendi solo questi tre, tutti di sola lettura: user.read, collection.read, playlists.read. Poi salva."), &[]),
        passo(segna("Copia il «Client ID» dell'app e scrivilo in Organizer. Il «Client Secret» non serve."), &[IMPOSTA]),
        passo(segna("Premi «Collega adesso»: si apre il browser. Accedi a Tidal e accetta. Hai 15 minuti."), &[COLLEGA]),
        passo(ORA_COPIA, &[]),
    ],
};

pub static YOUTUBE: Tutorial = Tutorial {
    nome: "YouTube",
    passi: &[
        passo(segna("Apri Google Cloud, accedi col tuo account Google e crea un progetto con un nome a piacere. È gratuito e non serve una carta."), &[Pagina("https://console.cloud.google.com/projectcreate")]),
        passo(segna("Con quel progetto scelto in alto, apri «YouTube Data API v3» e premi «Abilita»."), &[Pagina("https://console.cloud.google.com/apis/library/youtube.googleapis.com")]),
        passo(segna("Configura la schermata di consenso: nome dell'app a piacere, la tua email, pubblico «Esterno»."), &[Pagina("https://console.cloud.google.com/auth/overview")]),
        passo(segna("Nella pagina «Pubblico» premi «Pubblica app». Se l'app resta «In fase di test», Google fa scadere l'accesso dopo 7 giorni e devi ricollegarti ogni volta."), &[Pagina("https://console.cloud.google.com/auth/audience")]),
        passo(segna("Nella pagina «Client» crea un client di tipo «App desktop». Tieni aperta la finestra con «Client ID» e «Client secret»: il secret poi non si rivede."), &[Pagina("https://console.cloud.google.com/auth/clients")]),
        passo(segna("Scrivi in Organizer prima il Client ID, poi il Client secret. Il secret resta su questo PC (cifrato su Windows)."), &[IMPOSTA]),
        passo(segna("Premi «Collega adesso» e accedi. Google avvisa che l'app non è verificata: è la tua, quindi premi «Avanzate», poi «Vai a…», e accetta la sola lettura di YouTube."), &[COLLEGA]),
        passo(ORA_COPIA, &[]),
        passo(segna("La cronologia e «Guarda più tardi» Google non le dà con l'API: si prendono col Takeout, tutorial «YouTube» nella sezione «File scaricati»."), &[]),
    ],
};

pub static DEEZER: Tutorial = Tutorial {
    nome: "Deezer",
    passi: &[
        passo(segna("Deezer non fa più creare app con login: si può leggere solo quello che il tuo profilo mostra a tutti. Niente password e niente cookie. Rischio: Deezer può chiudere questa strada quando vuole."), &[]),
        passo(segna("Apri Deezer, accedi e apri il tuo profilo. Nelle impostazioni dell'account controlla che il profilo sia pubblico: di un profilo privato non esce niente."), &[Pagina("https://www.deezer.com/")]),
        passo(segna("Copia l'indirizzo della pagina del profilo dalla barra del browser. Somiglia a https://www.deezer.com/it/profile/123456"), &[]),
        passo(segna("Premi «Collega adesso» e incolla l'indirizzo."), &[COLLEGA]),
        passo(ORA_COPIA, &[]),
    ],
};

pub static YTMUSIC: Tutorial = Tutorial {
    nome: "YouTube Music",
    passi: &[
        passo(
            segna("Attenzione: qui servono i cookie del tuo account Google, che valgono come la password. Restano su questo PC (cifrati su Windows) e vanno solo a music.youtube.com, in sola lettura. Leggere il sito così è contro le condizioni di YouTube e può smettere di funzionare; Google potrebbe anche limitare l'account. Se preferisci la strada sicura usa YouTube in «Servizi con API» o Google Takeout in «File scaricati»."),
            &[],
        ),
        passo(segna("Apri YouTube Music nel browser ed entra col tuo account. Se nel browser hai più account Google, si legge il primo."), &[Pagina("https://music.youtube.com/")]),
        passo(segna("Premi F12, apri la scheda «Rete» (Network) e scrivi browse nel filtro. Poi nel sito apri «Raccolta»: nell'elenco compare una riga «browse»."), &[]),
        passo(segna("Clicca la riga «browse». Fra le intestazioni della richiesta cerca «Cookie», tasto destro e «Copia valore». Non incollarlo mai in una chat, in una mail o in un sito."), &[]),
        passo(segna("Premi «Collega adesso» e incolla i cookie nella casella."), &[COLLEGA]),
        passo(segna("Fatto: scegli l'account nell'elenco e premi «Copia adesso». I cookie durano finché non esci dall'account nel browser: dopo, collega di nuovo. «Scollega…» li toglie da questo PC."), &[]),
    ],
};

pub static TIDAL_APP: Tutorial = Tutorial {
    nome: "Tidal Link",
    passi: &[
        passo(
            segna("Questa strada non passa dall'API ufficiale: il programma si presenta a Tidal come una delle sue app e legge i tuoi preferiti, in sola lettura. Niente password qui dentro. Tidal può chiuderla quando vuole e, in teoria, limitare l'account. La strada ufficiale è Tidal in «Servizi con API», che chiede di creare un'app gratuita."),
            &[],
        ),
        passo(segna("Premi «Collega adesso»: si apre la pagina link.tidal.com col codice già scritto (è anche copiato negli appunti)."), &[COLLEGA]),
        passo(segna("Nel browser accedi a Tidal se serve e conferma. Hai 5 minuti; poi torna qui."), &[]),
        passo(ORA_COPIA, &[]),
    ],
};

pub static SPOTIFY: Tutorial = Tutorial {
    nome: "Spotify",
    passi: &[
        passo(segna("Serve una tua app gratuita sul sito per sviluppatori di Spotify. Chi crea l'app deve avere un account Premium. Apri la pagina, accedi e premi «Create app»."), &[Pagina("https://developer.spotify.com/dashboard")]),
        passo(segna("Dai all'app un nome e una descrizione a piacere. In «Redirect URIs» incolla il valore qui sotto, spunta «Web API» e salva."), &[Copia("http://127.0.0.1:3839/")]),
        passo(segna("In «User Management» aggiungi nome ed email di ogni account da copiare: al massimo 5 per app. Per 10 profili crea una seconda app."), &[]),
        passo(segna("Copia il «Client ID» (32 caratteri), incollalo nella casella «Client ID» della sezione Spotify e premi «Salva i Client ID». Il «Client secret» non serve: non scriverlo mai qui."), &[]),
        passo(segna("Premi «Collega adesso»: si apre il browser, scegli l'account e accetta. Per un altro account premi «Non sei tu?» in quella pagina."), &[COLLEGA]),
        passo(segna("Scegli il profilo nell'elenco e premi «Copia adesso». Con «Pianifica…» la copia si ripete da sola."), &[]),
    ],
};

pub static FILE_NETFLIX: Tutorial = Tutorial {
    nome: "Netflix",
    passi: &[
        passo(segna("Apri l'attività di visione di Netflix nel browser, accedi e controlla di essere nel profilo giusto: il file vale per un profilo solo."), &[Pagina("https://www.netflix.com/viewingactivity")]),
        passo(segna("In fondo alla pagina premi «Scarica tutto»: arriva subito un file CSV."), &[]),
        passo(segna("Scegli quel file. Per un altro profilo rifai i passi: i titoli nuovi si aggiungono senza doppioni."), &[SCEGLI]),
    ],
};

pub static FILE_NETFLIX_TUTTO: Tutorial = Tutorial {
    nome: "Netflix (tutto l'account)",
    passi: &[
        passo(segna("Apri la pagina di Netflix per chiedere i tuoi dati personali, accedi e invia la richiesta."), &[Pagina("https://www.netflix.com/account/getmyinfo")]),
        passo(segna("Conferma dall'email che ti manda Netflix. Il pacchetto può metterci fino a 30 giorni: un'altra email ti avvisa quando è pronto."), &[]),
        passo(segna("Scarica lo zip e sceglilo così com'è, senza aprirlo. Si prende solo la cronologia di visione di tutti i profili: indirizzi IP e dispositivi non si copiano."), &[SCEGLI]),
    ],
};

pub static FILE_SPOTIFY: Tutorial = Tutorial {
    nome: "Spotify",
    passi: &[
        passo(segna("Apri la pagina Privacy del tuo account Spotify e accedi. Va bene anche un account gratuito."), &[Pagina("https://www.spotify.com/account/privacy/")]),
        passo(segna("In «Scarica i tuoi dati» scegli: «Dati dell'account» (ultimo anno, pochi giorni) o «Cronologia di streaming estesa» (tutti gli anni, fino a 30 giorni). Invia la richiesta."), &[]),
        passo(segna("Conferma dall'email di Spotify e aspetta quella col link per scaricare."), &[]),
        passo(segna("Scarica lo zip e sceglilo così com'è, senza aprirlo."), &[SCEGLI]),
    ],
};

pub static FILE_YOUTUBE: Tutorial = Tutorial {
    nome: "YouTube",
    passi: &[
        passo(segna("Apri Google Takeout e accedi. Premi «Deseleziona tutto», poi spunta solo «YouTube e YouTube Music»."), &[Pagina("https://takeout.google.com/")]),
        passo(segna("Importante: in «Più formati» metti la cronologia in JSON. Google propone HTML, che Organizer non legge."), &[]),
        passo(segna("In «Tutti i dati di YouTube inclusi» lascia cronologia, iscrizioni e playlist e togli i video: lo zip resta piccolo."), &[]),
        passo(segna("Premi «Passaggio successivo» e «Crea esportazione», in formato zip. L'email di Google arriva dopo minuti o ore."), &[]),
        passo(segna("Scarica lo zip e sceglilo così com'è, senza aprirlo."), &[SCEGLI]),
    ],
};

/// Il tutorial aperto e a che passo e'.
#[derive(Clone, Copy)]
pub struct Aperto {
    pub quale: &'static Tutorial,
    pub passo: usize,
}

impl Aperto {
    pub fn nuovo(quale: &'static Tutorial) -> Self {
        Aperto { quale, passo: 0 }
    }
}

/// Disegna il tutorial aperto, se c'e'. Restituisce quello che la sezione deve fare.
pub fn mostra(stato: &mut Option<Aperto>, ui: &Ui, f: &mut Finestra) -> Option<Fare> {
    let a = stato.as_mut()?;
    let p = f.palette();
    let ctx = ui.ctx().clone();
    let quanti = a.quale.passi.len();
    a.passo = a.passo.min(quanti.saturating_sub(1));
    let passo = a.quale.passi.get(a.passo)?;
    let (mut aperta, mut chiudi, mut fare) = (true, false, None);
    egui::Window::new(tf("Tutorial: {0}", &[&a.quale.nome]))
        .id(egui::Id::unique("organizer.tutorial"))
        .open(&mut aperta)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        // al centro la prima volta: in alto a sinistra copriva il menu e i pulsanti
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(&ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new(tf("Passo {0} di {1}", &[&(a.passo + 1), &quanti])).strong().color(p.testo));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(t(passo.testo)).color(p.testo)).wrap());
            ui.add_space(8.0);
            for aiuto in passo.aiuti {
                ui.horizontal_wrapped(|ui| match *aiuto {
                    Pagina(url) => {
                        if ui.add(Pulsante::new(t("Apri la pagina"), p)).on_hover_text(url).clicked()
                            && let Err(e) = organizer_core::processo::apri_indirizzo(url)
                        {
                            f.mostra_errore("Export", e);
                        }
                        ui.label(RichText::new(url).color(p.muto));
                    }
                    Copia(valore) => {
                        if ui.add(Pulsante::new(t("Copia"), p)).clicked() {
                            ui.ctx().copy_text(valore.to_string());
                            f.stato(tf("Copiato: {0}", &[&valore]));
                        }
                        ui.label(RichText::new(valore).monospace().color(p.testo));
                    }
                    Fai(etichetta, cosa) => {
                        if ui.add(Pulsante::new(t(etichetta), p).stile(Stile::Accento)).clicked() {
                            fare = Some(cosa);
                        }
                    }
                });
                ui.add_space(4.0);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add(Pulsante::new(t("Indietro"), p).attivo(a.passo > 0)).clicked() {
                    a.passo = a.passo.saturating_sub(1);
                }
                if a.passo + 1 < quanti {
                    if ui.add(Pulsante::new(t("Avanti"), p)).clicked() {
                        a.passo += 1;
                    }
                } else if ui.add(Pulsante::new(t("Fine"), p)).clicked() {
                    chiudi = true;
                }
            });
        });
    if !aperta || chiudi || fare == Some(Fare::Finale) {
        *stato = None;
    }
    fare
}

#[cfg(test)]
mod prove {
    use super::*;

    /// Ogni tutorial ha i passi scritti, pagine solo https e una sola azione finale.
    #[test]
    fn ogni_tutorial_e_completo() {
        for tu in [&POSTA, &GMAIL, &OUTLOOK, &DEEZER, &YTMUSIC, &TIDAL_APP, &JELLYFIN, &EMBY, &PLEX, &TRAKT, &TIDAL, &YOUTUBE, &SPOTIFY, &FILE_NETFLIX, &FILE_NETFLIX_TUTTO, &FILE_SPOTIFY, &FILE_YOUTUBE] {
            assert!(tu.passi.len() >= 3, "{}", tu.nome);
            let aiuti: Vec<Aiuto> = tu.passi.iter().flat_map(|p| p.aiuti.iter().copied()).collect();
            assert_eq!(aiuti.iter().filter(|a| matches!(a, Fai(_, Fare::Finale))).count(), 1, "{}", tu.nome);
            assert!(aiuti.iter().all(|a| !matches!(a, Pagina(u) if !u.starts_with("https://"))), "{}", tu.nome);
            assert!(tu.passi.iter().all(|p| !p.testo.trim().is_empty()), "{}", tu.nome);
        }
    }
}
