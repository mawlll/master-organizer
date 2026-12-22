// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! «Segnala un problema»: manda al sito del progetto un testo che chi usa il programma ha letto e
//! approvato, e toglie dal registro di sessione quello che dice chi e' (percorsi, indirizzi,
//! codici segreti). Parte solo quando si preme «Invia».

use std::sync::LazyLock;
use std::time::Duration;

use regex::{Captures, Regex};
use serde_json::Value;

use crate::lingua::t;
use crate::rete::{self, ErroreRete, Richiesta, Rimandi};
use crate::tf;

pub const INDIRIZZO: &str = "https://master-organizer.multiutility.space/segnala";
/// Il sito rifiuta quello che e' piu' lungo; il modulo non ci arriva.
pub const MASSIMO: usize = 250_000;

type Regole = LazyLock<Vec<(Regex, &'static str)>>;

fn regole(v: &[(&str, &'static str)]) -> Vec<(Regex, &'static str)> {
    v.iter().filter_map(|(r, con)| Some((Regex::new(r).ok()?, *con))).collect()
}

static SEGRETI: Regole = LazyLock::new(|| {
    regole(&[
        (r"://[^/\s@]+@", "://<user>@"),
        (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+", "<email>"),
        (r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b", "<mac>"),
        (r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b", "<ip>"),
        (r"(?i)\b(?:[0-9a-f]{1,4}:){3,7}(?::?[0-9a-f]{1,4})+\b|\b(?:[0-9a-f]{1,4}:){1,6}:(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4})*)?", "<ip>"),
        (r"[A-Za-z0-9_-]{32,}", "<code>"),
    ])
});

/// Un percorso di Windows, di rete o di Unix, fino a dove puo' finire: `: ` (l'errore che segue),
/// ` | ` o la riga. I nomi hanno spazi, apostrofi e parentesi: meglio togliere troppo che poco.
/// Prima di una lettera di disco non c'e' un'altra lettera (`https:/` non e' un disco).
static PERCORSO: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(^|[^A-Za-z0-9])((?:[A-Za-z]:[\\/]|\\\\|~[\\/])(?:[^\n"<>|»”:]|:[^\s])*)|(^|[\s"'(«“„=\[])(/[^/\s:|][^/\n:|]*/(?:[^\n"<>|»”:]|:[^\s])*)"#).ok()
});

static NOMI: Regole = LazyLock::new(|| {
    regole(&[
        (r"«[^»\n]*»", "«…»"),
        (r"“[^”\n]*”", "“…”"),
    ])
});

/// Un nome di file senza percorso, con le parole che ha davanti; `<` = gia' tolto da [`PERCORSO`].
static FILE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(<?)[^\n|:«»“”"/\\<>]*\.(jpe?g|png|gif|heic|webp|tiff?|bmp|raw|cr2|nef|arw|dng|mp4|mkv|avi|mov|m4v|webm|wmv|mp3|flac|m4a|m4b|aac|ogg|opus|wav|wma|pdf|epub|mobi|azw3|cb[zr]|docx?|xlsx?|pptx?|od[tsp]|txt|csv|rtf|html?|zip|rar|7z|srt|nfo|iso|psd)\b"#,
    )
    .ok()
});

fn applica(testo: &str, regole: &Regole) -> String {
    regole.iter().fold(testo.to_string(), |t, (r, con)| r.replace_all(&t, *con).into_owned())
}

/// Il testo senza indirizzi, posta e codici lunghi: quello che non serve mai a nessuno.
pub fn senza_segreti(testo: &str) -> String {
    applica(testo, &SEGRETI)
}

/// Il testo senza percorsi (resta l'estensione del file) ne' nomi di file.
pub fn senza_percorsi(testo: &str) -> String {
    let Some(r) = PERCORSO.as_ref() else { return String::new() };
    let t = r.replace_all(testo, |c: &Captures<'_>| {
        let (prima, percorso) = match (c.get(2), c.get(4)) {
            (Some(p), _) => (&c[1], p.as_str()),
            (_, Some(p)) => (&c[3], p.as_str()),
            _ => return String::new(),
        };
        let ultimo = percorso.trim_end().rsplit(['\\', '/']).next().unwrap_or("");
        let estensione = ultimo
            .rsplit_once('.')
            .map(|(_, e)| e)
            .filter(|e| (1..=8).contains(&e.len()) && e.chars().all(|x| x.is_ascii_alphanumeric()))
            .map(|e| format!(".{}", e.to_lowercase()))
            .unwrap_or_default();
        format!("{prima}<path{estensione}>")
    });
    let Some(file) = FILE.as_ref() else { return String::new() };
    let t = file.replace_all(&t, |c: &Captures<'_>| if c[1].is_empty() { format!(" <file.{}>", c[2].to_lowercase()) } else { c[0].to_string() });
    applica(&t, &NOMI)
}

/// Manda il testo; torna il numero della segnalazione, o perche' non e' partita.
pub fn invia(testo: &str) -> Result<String, String> {
    let mut fine = testo.len().min(MASSIMO);
    while !testo.is_char_boundary(fine) {
        fine -= 1;
    }
    let r = Richiesta::post(INDIRIZZO, testo.as_bytes()[..fine].to_vec())
        .intestazione("Content-Type", "text/plain; charset=utf-8")
        .intestazione("User-Agent", &format!("MasterOrganizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(30))
        .tetto(10_000)
        .rimandi(Rimandi::Nessuno);
    let c = rete::scarica_completa(&r).map_err(|e| match e {
        ErroreRete::NonRaggiungibile | ErroreRete::SenzaRete => t("il sito non risponde: controlla la connessione"),
        altro => altro.to_string(),
    })?;
    match c.codice {
        200 => serde_json::from_slice::<Value>(&c.corpo)
            .ok()
            .and_then(|v| v["numero"].as_str().map(str::to_string))
            .filter(|n| (1..=12).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric()))
            .ok_or_else(|| tf("il sito ha risposto in modo strano ({0})", &[&"200"])),
        429 => Err(t("troppe segnalazioni in poco tempo: riprova fra qualche minuto")),
        altro => Err(tf("il sito ha risposto in modo strano ({0})", &[&altro])),
    }
}

/// Allega la schermata a una segnalazione appena mandata.
pub fn invia_foto(numero: &str, png: Vec<u8>) -> Result<(), String> {
    let r = Richiesta::post(&format!("{INDIRIZZO}/foto?numero={numero}"), png)
        .intestazione("Content-Type", "image/png")
        .intestazione("User-Agent", &format!("MasterOrganizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(60))
        .tetto(10_000)
        .rimandi(Rimandi::Nessuno);
    let c = rete::scarica_completa(&r).map_err(|e| e.to_string())?;
    if c.codice == 200 { Ok(()) } else { Err(tf("il sito ha risposto in modo strano ({0})", &[&c.codice])) }
}

#[cfg(test)]
mod prove {
    use std::sync::Arc;

    use super::*;
    use crate::prova::Prova;
    use crate::rete::{Completa, CompletaFinta};

    #[test]
    fn toglie_sempre_indirizzi_e_codici() {
        for (prima, dopo) in [
            ("https://utente:pass@sito.example/a", "https://<user>@sito.example/a"),
            ("scrivi a mario.rossi@posta.example", "scrivi a <email>"),
            ("router 192.0.2.17 e 2001:db8::17 mac 00:11:22:aa:bb:cc", "router <ip> e <ip> mac <mac>"),
            ("token 1234567890:AAHabcdefghijklmnopqrstuvwxyz0123456", "token 1234567890:<code>"),
            ("12:34:56 Rinomina: 3/10 file", "12:34:56 Rinomina: 3/10 file"),
            ("Windows 11 (26300.1)", "Windows 11 (26300.1)"),
        ] {
            assert_eq!(senza_segreti(prima), dopo, "{prima}");
        }
    }

    #[test]
    fn toglie_percorsi_e_nomi_interi() {
        for (prima, dopo) in [
            (r"Non trovato: C:\Users\mario rossi\Foto\mamma 2020.JPG: os error 2", "Non trovato: <path.jpg>: os error 2"),
            (r"Non trovato: D:\Foto\L'estate di Anna (mare); 2\ref.pdf: x", "Non trovato: <path.pdf>: x"),
            ("/run/media/mario/CHIAVE ANNA/referto.pdf: Permission denied", "<path.pdf>: Permission denied"),
            ("copia di /data/anna/x", "copia di <path>"),
            (r"\\nas\film\segreto.mkv", "<path.mkv>"),
            ("Avviso: Nomi: Referto Anna Rossi 2024.pdf: troppo lungo", "Avviso: Nomi: <file.pdf>: troppo lungo"),
            ("Eliminare la macro «di Anna»?", "Eliminare la macro «…»?"),
            ("https://sito.example/pagina/due", "https://sito.example/pagina/due"),
            ("12:34:56 apt/dnf/zypper 3/10 file", "12:34:56 apt/dnf/zypper 3/10 file"),
            ("10:00:01 click: Avvia ricerca", "10:00:01 click: Avvia ricerca"),
        ] {
            assert_eq!(senza_percorsi(prima), dopo, "{prima}");
        }
    }

    #[test]
    fn manda_e_legge_il_numero_o_il_perche() {
        let p = Prova::nuova();
        let risponde = |codice, corpo: &'static str| {
            Arc::new(move |r: &Richiesta| {
                assert_eq!((r.url.as_str(), r.corpo.as_deref().unwrap_or_default()), (INDIRIZZO, "Master Organizer ciao".as_bytes()));
                Ok(Completa { codice, riprova_dopo: None, corpo: corpo.into() })
            }) as CompletaFinta
        };
        p.innesta("rete.completa", risponde(200, r#"{"numero": "ABC234"}"#));
        assert_eq!(invia("Master Organizer ciao"), Ok("ABC234".to_string()));
        p.innesta("rete.completa", risponde(200, r#"{"numero": "<b>\n"}"#));
        assert!(invia("Master Organizer ciao").is_err());
        p.innesta("rete.completa", risponde(429, ""));
        assert_eq!(invia("Master Organizer ciao"), Err(t("troppe segnalazioni in poco tempo: riprova fra qualche minuto")));
    }
}
