// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il generatore del sito di Organizer (sito/genera.py, legale.py, lingue_sito.py).
//!
//! ```text
//! organizer-sito [genera] [--sorgente <cartella sito>] [--uscita <cartella>] [--rilascio <cartella>]
//! organizer-sito esporta [--sorgente <cartella sito>]
//! organizer-sito controlla [--sorgente <cartella sito>] [codice ...]
//! ```
//!
//! `--sorgente` e' la cartella del sito (quella con lingue/ e pubblico/; di solito quella corrente),
//! `--uscita` dove vanno le pagine (di solito <sorgente>/pubblico), `--rilascio` la cartella dei
//! file da scaricare da cui si leggono pesi e impronte (di solito <sorgente>/pubblico/download).
//! I file statici (stile.css, anima.js, immagini, 404.html, robots.txt) non si generano.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod genera;
pub mod lingue_sito;

use std::path::{Path, PathBuf};

pub const USO: &str = "Testi del sito nelle altre lingue e pagine del sito.

    organizer-sito [genera] [--sorgente S] [--uscita U] [--rilascio R]
                                         genera le pagine di tutte le lingue e versione.json
    organizer-sito esporta [--sorgente S]           scrive lingue/_it.json e lingue/_en.json (da tradurre)
    organizer-sito controlla [--sorgente S] [cod]   controlla le traduzioni presenti
";

/// Le opzioni della riga di comando.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opzioni {
    pub comando: String,
    pub sorgente: PathBuf,
    pub uscita: Option<PathBuf>,
    pub rilascio: Option<PathBuf>,
    pub codici: Vec<String>,
}

/// Legge gli argomenti (senza il nome del programma). `Err` = uso sbagliato.
pub fn leggi_argomenti(argomenti: &[String]) -> Result<Opzioni, String> {
    let mut o = Opzioni { comando: "genera".into(), sorgente: PathBuf::from("."), ..Default::default() };
    let mut i = 0;
    let mut primo = true;
    while let Some(a) = argomenti.get(i) {
        let valore =
            |i: usize| argomenti.get(i + 1).map(PathBuf::from).ok_or_else(|| format!("manca il valore di {a}"));
        match a.as_str() {
            "--sorgente" => {
                o.sorgente = valore(i)?;
                i += 1;
            }
            "--uscita" => {
                o.uscita = Some(valore(i)?);
                i += 1;
            }
            "--rilascio" => {
                o.rilascio = Some(valore(i)?);
                i += 1;
            }
            "genera" | "esporta" | "controlla" if primo => o.comando = a.clone(),
            x if x.starts_with("--") => return Err(format!("opzione sconosciuta: {x}")),
            x if o.comando == "controlla" => o.codici.push(x.to_string()),
            x => return Err(format!("comando sconosciuto: {x}")),
        }
        primo = false;
        i += 1;
    }
    if o.comando != "controlla" && !o.codici.is_empty() {
        return Err("codici di lingua solo con «controlla»".into());
    }
    Ok(o)
}

fn relativo(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).display().to_string()
}

/// Esegue un comando; ritorna il codice d'uscita (0 bene, 1 errori, 2 uso sbagliato).
pub fn esegui(o: &Opzioni, out: &mut dyn std::io::Write) -> i32 {
    let lingue = o.sorgente.join("lingue");
    let pubblico = o.sorgente.join("pubblico");
    let download = o.rilascio.clone().unwrap_or_else(|| pubblico.join("download"));
    let sito = match genera::Sito::carica(&lingue, &download) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(out, "errore: {e}");
            return 1;
        }
    };
    match o.comando.as_str() {
        "esporta" => {
            for l in ["it", "en"] {
                let nome = format!("_{l}.json");
                if let Err(e) = lingue_sito::scrivi(&lingue, &nome, &sito.raccogli(l)) {
                    let _ = writeln!(out, "errore: lingue/{nome}: {e}");
                    return 1;
                }
                let _ = writeln!(out, "scritto lingue/{nome}");
            }
            0
        }
        "controlla" => {
            let rif = sito.raccogli("en");
            let mut male = 0;
            let tutte: Vec<String> =
                lingue_sito::LINGUE.iter().map(|(c, _)| c.to_string()).filter(|c| c != "it" && c != "en").collect();
            let codici = if o.codici.is_empty() { &tutte } else { &o.codici };
            for codice in codici {
                let tr = match lingue_sito::leggi(&lingue, codice) {
                    Err(e) => {
                        let _ = writeln!(out, "{codice}: non si legge ({})", e.0);
                        male += 1;
                        continue;
                    }
                    Ok(None) => {
                        let _ = writeln!(out, "{codice}: manca");
                        male += 1;
                        continue;
                    }
                    Ok(Some(tr)) => tr,
                };
                let errori = lingue_sito::controlla(&rif, &tr);
                if errori.is_empty() {
                    let _ = writeln!(out, "{codice}: ok");
                } else {
                    male += 1;
                    let _ = writeln!(out, "{codice}: {} errori", errori.len());
                }
                for e in errori.iter().take(20) {
                    let _ = writeln!(out, "    {e}");
                }
            }
            i32::from(male > 0)
        }
        _ => {
            // Una lingua saltata = sito monco: le sue pagine restano quelle
            // vecchie, con i download della versione prima (404 dopo il rilascio
            // 0.21.0). Niente si scrive finche' tutte le lingue non passano.
            if !sito.saltate.is_empty() {
                for (codice, motivo) in &sito.saltate {
                    let _ = writeln!(out, "LINGUA SALTATA {codice}: {motivo}");
                }
                let _ = writeln!(
                    out,
                    "errore: {} lingue saltate, sito non generato (organizer-sito controlla per i dettagli)",
                    sito.saltate.len()
                );
                return 1;
            }
            let uscita = o.uscita.clone().unwrap_or(pubblico);
            let mut stampa = |p: &Path| {
                let _ = writeln!(out, "scritto {}", relativo(p, &o.sorgente));
            };
            match sito.genera(&uscita, &mut stampa) {
                Ok(_) => 0,
                Err(e) => {
                    let _ = writeln!(out, "errore: {e}");
                    1
                }
            }
        }
    }
}

#[cfg(test)]
mod prove;
