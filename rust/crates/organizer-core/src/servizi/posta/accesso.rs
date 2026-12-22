// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Come si entra in una casella: con la password, o col login nel browser (OAuth, `XOAUTH2`).
//!
//! E' la strada dei programmi di posta (Thunderbird compreso): Microsoft non accetta altro dal
//! 16/09/2024, Google la preferisce alla «password per le app». L'app registrata pero' e' quella di
//! chi usa il programma: gli id di Thunderbird sono di Mozilla, e usarli vorrebbe dire presentarsi
//! a Google e Microsoft come se fossimo loro.
//!
//! - Il permesso e' quello di IMAP, che i due servizi danno solo intero: non ne esiste uno di sola
//!   lettura. Che non si scriva niente lo garantisce `imap`, che non ha i comandi per farlo.
//! - Fra le chiavi cifrate sta il token di rinnovo; quello d'accesso (un'ora) solo in memoria, e se
//!   ne chiede uno a ogni collegamento.

use serde_json::json;
use zeroize::Zeroizing;

use super::imap::{Fatto, Guasto, Imap};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::servizi::Servizio;
use crate::servizi::oauth::{self, App, Fornitore, NoToken};

pub const GMAIL: Fornitore = Fornitore {
    servizio: Servizio::Posta,
    app: "Gmail",
    autorizza: "https://accounts.google.com/o/oauth2/v2/auth",
    token: "https://oauth2.googleapis.com/token",
    permessi: "https://mail.google.com/",
    extra: &[("access_type", "offline"), ("prompt", "consent")],
    con_segreto: false, // la «modalita' personale» puo' non darne uno: se c'e' si manda
    corpo_json: false,
    ritorno: "127.0.0.1",
};

pub const OUTLOOK: Fornitore = Fornitore {
    servizio: Servizio::Posta,
    app: "Outlook",
    autorizza: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
    token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
    permessi: "https://outlook.office.com/IMAP.AccessAsUser.All offline_access",
    extra: &[],
    con_segreto: false,
    corpo_json: false,
    // Microsoft ignora la porta solo per «localhost», e il percorso deve essere uguale
    ritorno: "localhost",
};

/// Il server IMAP di chi si collega dal browser: vale anche per i domini propri.
pub fn server(f: &Fornitore) -> &'static str {
    if f.app == GMAIL.app { "imap.gmail.com" } else { "outlook.office365.com" }
}

/// `gmail` o `outlook`, comunque scritto.
pub fn fornitore(nome: &str) -> Option<&'static Fornitore> {
    [&GMAIL, &OUTLOOK].into_iter().find(|f| f.app.eq_ignore_ascii_case(nome))
}

/// Davanti all'accesso dal browser salvato: poi c'e' un JSON con l'app e il token di rinnovo. L'app
/// si tiene con l'account perche' quella di Google in «modalita' personale» vale per un account
/// solo: con due caselle Gmail le app sono due. Una password non puo' cominciare cosi': i caratteri di
/// controllo non sono ammessi.
const SEGNO: &str = "\u{1}oauth:";

fn scritto(f: &Fornitore, app: &App, rinnovo: &str) -> Zeroizing<String> {
    let segreto = app.segreto.as_ref().map_or("", |s| s.as_str());
    Zeroizing::new(format!("{SEGNO}{}", json!({"servizio": f.app, "client": app.id, "segreto": segreto, "rinnovo": rinnovo})))
}

pub enum Accesso {
    Password(Zeroizing<String>),
    Browser {
        f: &'static Fornitore,
        app: App,
        rinnovo: Zeroizing<String>,
        /// il token appena avuto dal login: vale per il primo collegamento
        adesso: Option<Zeroizing<String>>,
        /// l'account a cui salvare il rinnovo quando il servizio lo cambia; vuoto = non ancora salvato
        id: String,
        /// l'ultimo guasto passeggero del server dei token
        guasto: Option<String>,
    },
}

impl Accesso {
    /// Quello che era stato salvato per l'account `id`.
    pub fn salvato(id: &str, scritto: &str) -> Esito<Self> {
        let Some(resto) = scritto.strip_prefix(SEGNO) else {
            return Ok(Accesso::Password(Zeroizing::new(scritto.to_string())));
        };
        let v: serde_json::Value = serde_json::from_str(resto).unwrap_or_default();
        let preso = |k: &str| v.get(k).and_then(serde_json::Value::as_str).filter(|s| !s.is_empty());
        let (Some(f), Some(client), Some(r)) = (preso("servizio").and_then(fornitore), preso("client"), preso("rinnovo")) else {
            return Err(Errore::valore(t("Accesso mancante: collega di nuovo l'account.")));
        };
        Ok(Accesso::Browser {
            f,
            app: App { id: client.to_string(), segreto: preso("segreto").map(|s| Zeroizing::new(s.to_string())) },
            rinnovo: Zeroizing::new(r.to_string()),
            adesso: None,
            id: id.to_string(),
            guasto: None,
        })
    }

    /// Il login nel browser, col conto giusto gia' proposto.
    pub fn dal_browser(f: &'static Fornitore, utente: &str, ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Self> {
        let app = App::attuale(f.app)?;
        let tk = oauth::login_di(f, &app, utente, ferma, apri)?;
        if tk.rinnovo.is_empty() {
            // senza, la copia di domani chiederebbe un altro login
            return Err(Errore::valore(crate::lingua::tf("{0} non ha dato il token d'accesso.", &[&f.app])));
        }
        Ok(Accesso::Browser { f, app, rinnovo: tk.rinnovo, adesso: Some(tk.accesso), id: String::new(), guasto: None })
    }

    /// Cosa salvare fra le chiavi.
    pub fn da_salvare(&self) -> Zeroizing<String> {
        match self {
            Accesso::Password(p) => p.clone(),
            Accesso::Browser { f, app, rinnovo, .. } => scritto(f, app, rinnovo),
        }
    }

    /// Il solo server a cui si puo' dare questo accesso; niente = quello scelto da chi si collega.
    pub fn server(&self) -> Option<&'static str> {
        match self {
            Accesso::Password(_) => None,
            Accesso::Browser { f, .. } => Some(server(f)),
        }
    }

    /// Perche' il server dei token non ha risposto, se e' lui il motivo dell'ultima caduta.
    pub fn guasto(&mut self) -> Option<Errore> {
        match self {
            Accesso::Password(_) => None,
            Accesso::Browser { guasto, .. } => guasto.take().map(Errore::valore),
        }
    }

    /// Entra nella casella gia' collegata. `Ok(Err(testo))` = rifiutato, con le parole del server.
    pub fn entra(&mut self, i: &mut Imap<'_>, utente: &str, ferma: &Ferma) -> Fatto<Result<(), String>> {
        if let Accesso::Password(p) = self {
            return i.entra(utente, p);
        }
        let token = self.token(ferma)?;
        i.entra_con_token(utente, &token)
    }

    fn token(&mut self, ferma: &Ferma) -> Fatto<Zeroizing<String>> {
        let Accesso::Browser { f, app, rinnovo, adesso, id, guasto } = self else { return Ok(Zeroizing::default()) };
        *guasto = None;
        if let Some(tk) = adesso.take() {
            return Ok(tk);
        }
        let tk = match oauth::rinnova(f, app, rinnovo, ferma) {
            Ok(tk) => tk,
            Err(NoToken::Definitivo(e)) => return Err(e.into()),
            Err(NoToken::Passeggero(e)) => {
                *guasto = Some(e.to_string());
                return Err(Guasto::Rete); // come una caduta: si riprova con calma
            }
        };
        if !tk.rinnovo.is_empty() && tk.rinnovo != *rinnovo {
            let prima = scritto(f, app, rinnovo);
            *rinnovo = tk.rinnovo; // Microsoft ne da' uno nuovo ogni volta
            if !id.is_empty() {
                crate::servizi::cambia_token(id, &prima, &scritto(f, app, rinnovo))?;
            }
        }
        Ok(tk.accesso)
    }

    /// Il consiglio per un accesso rifiutato.
    pub fn consiglio(&self) -> String {
        match self {
            Accesso::Password(_) => t("Molti servizi (Gmail, Yahoo, iCloud) vogliono una «password per le app», da creare nelle impostazioni di sicurezza dell'account."),
            Accesso::Browser { f, .. } if f.app == OUTLOOK.app => {
                t("Controlla che in Outlook.com l'accesso IMAP sia acceso (Impostazioni, Posta, Inoltro e IMAP) e di essere entrato nel browser con questo stesso indirizzo.")
            }
            Accesso::Browser { .. } => t("Controlla di essere entrato nel browser con questo stesso indirizzo."),
        }
    }
}
