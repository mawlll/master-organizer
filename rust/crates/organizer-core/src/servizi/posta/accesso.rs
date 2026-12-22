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

use zeroize::Zeroizing;

use super::imap::{Fatto, Imap};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::servizi::Servizio;
use crate::servizi::oauth::{self, Fornitore};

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

/// Davanti al token di rinnovo salvato. Una password non puo' cominciare cosi': i caratteri di
/// controllo non sono ammessi.
const SEGNO: &str = "\u{1}oauth:";

pub enum Accesso {
    Password(Zeroizing<String>),
    Browser {
        f: &'static Fornitore,
        rinnovo: Zeroizing<String>,
        /// il token appena avuto dal login: vale per il primo collegamento
        adesso: Option<Zeroizing<String>>,
        /// dove salvare il rinnovo quando il servizio lo cambia; vuoto = account non ancora salvato
        chiave: String,
    },
}

impl Accesso {
    /// Quello che era stato salvato sotto `chiave`.
    pub fn salvato(chiave: &str, scritto: &str) -> Esito<Self> {
        let Some(resto) = scritto.strip_prefix(SEGNO) else {
            return Ok(Accesso::Password(Zeroizing::new(scritto.to_string())));
        };
        let trovato = resto.split_once(':').and_then(|(app, r)| Some((fornitore(app)?, r)));
        let Some((f, r)) = trovato else {
            return Err(Errore::valore(t("Accesso mancante: collega di nuovo l'account.")));
        };
        Ok(Accesso::Browser { f, rinnovo: Zeroizing::new(r.to_string()), adesso: None, chiave: chiave.to_string() })
    }

    /// Il login nel browser, col conto giusto gia' proposto.
    pub fn dal_browser(f: &'static Fornitore, utente: &str, ferma: &Ferma, apri: &dyn Fn(&str) -> Esito<()>) -> Esito<Self> {
        let tk = oauth::login_di(f, utente, ferma, apri)?;
        if tk.rinnovo.is_empty() {
            // senza, la copia di domani chiederebbe un altro login
            return Err(Errore::valore(crate::lingua::tf("{0} non ha dato il token d'accesso.", &[&f.app])));
        }
        Ok(Accesso::Browser { f, rinnovo: tk.rinnovo, adesso: Some(tk.accesso), chiave: String::new() })
    }

    /// Cosa salvare fra le chiavi.
    pub fn da_salvare(&self) -> Zeroizing<String> {
        match self {
            Accesso::Password(p) => p.clone(),
            Accesso::Browser { f, rinnovo, .. } => Zeroizing::new(format!("{SEGNO}{}:{}", f.app, rinnovo.as_str())),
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

    fn token(&mut self, ferma: &Ferma) -> Esito<Zeroizing<String>> {
        let Accesso::Browser { f, rinnovo, adesso, chiave } = self else { return Ok(Zeroizing::default()) };
        if let Some(tk) = adesso.take() {
            return Ok(tk);
        }
        let tk = oauth::rinnova(f, rinnovo, ferma)?;
        if !tk.rinnovo.is_empty() && tk.rinnovo != *rinnovo {
            *rinnovo = tk.rinnovo; // Microsoft ne da' uno nuovo ogni volta
            if !chiave.is_empty() {
                let nuovo = Zeroizing::new(format!("{SEGNO}{}:{}", f.app, rinnovo.as_str()));
                crate::spotify::chiavi::salva(chiave, &nuovo)?;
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
