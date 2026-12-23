// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il diario della sessione: sezioni aperte, pulsanti premuti, domande e risposte, lavori, messaggi
//! ed errori, con l'ora. Serve solo a «Segnala un problema», che lo allega (i percorsi soltanto se
//! chi segnala mette la spunta). Sta sul computer (`sessione.log` fra i dati), gia' senza indirizzi
//! ne' codici segreti; una sessione chiusa di colpo si riconosce all'avvio dopo e il suo diario resta da allegare.
//! Quello che si scrive nei campi non ci finisce mai.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError, TryLockError};
use std::time::Duration;

use organizer_core::ambiente;

/// Le righe che si tengono in memoria.
const RIGHE: usize = 400;
/// Oltre, il file si riscrive con le sole righe in memoria.
const MASSIMO: usize = 1024 * 1024;
/// La riga che chiude una sessione finita bene.
const FINE: &str = "end";
/// Una sessione interrotta interessa finche' e' recente.
const RECENTE: Duration = Duration::from_secs(7 * 86_400);

struct Diario {
    righe: VecDeque<String>,
    ultima: String,
    file: Option<File>,
    /// chi lo tiene scrive il file
    _lucchetto: Option<File>,
    scritti: usize,
}

static DIARIO: LazyLock<Mutex<Diario>> =
    LazyLock::new(|| Mutex::new(Diario { righe: VecDeque::new(), ultima: String::new(), file: None, _lucchetto: None, scritti: 0 }));

fn file() -> PathBuf {
    ambiente::cartella_dati().join("sessione.log")
}

fn interrotto() -> PathBuf {
    ambiente::cartella_dati().join("sessione.interrotta.log")
}

/// Comincia il file della sessione. Un'altra finestra gia' aperta tiene il suo: questa scrive solo in memoria.
pub fn avvia() {
    let _ = fs::create_dir_all(ambiente::cartella_dati());
    let Ok(lucchetto) = File::options().create(true).truncate(false).write(true).open(file().with_extension("lucchetto")) else { return };
    if lucchetto.try_lock().is_err() {
        return;
    }
    let vecchio = fs::read(file()).unwrap_or_default();
    let vecchio = String::from_utf8_lossy(&vecchio);
    if vecchio.lines().last().is_some_and(|r| !r.ends_with(FINE)) {
        let _ = organizer_core::condiviso::scrivi(&interrotto(), &vecchio);
    }
    // vuoto e solo per chi lo possiede, poi si aggiunge in fondo
    let _ = organizer_core::condiviso::scrivi(&file(), "");
    let Ok(f) = File::options().append(true).open(file()) else { return };
    {
        let mut d = DIARIO.lock().unwrap_or_else(PoisonError::into_inner);
        (d.file, d._lucchetto) = (Some(f), Some(lucchetto));
        d.scritti = 0;
    }
    annota(&format!("start: Master Organizer {}", organizer_core::VERSIONE));
    let prima = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        annota(&format!("panic: {p}"));
        prima(p);
    }));
}

/// La copia che doveva prendere il posto di questa non e' partita: si continua lo stesso file.
pub fn riprendi() {
    let Ok(lucchetto) = File::options().create(true).truncate(false).write(true).open(file().with_extension("lucchetto")) else { return };
    let mut d = DIARIO.lock().unwrap_or_else(PoisonError::into_inner);
    if d.file.is_none()
        && lucchetto.try_lock().is_ok()
        && let Ok(f) = File::options().append(true).open(file())
    {
        (d.file, d._lucchetto) = (Some(f), Some(lucchetto));
    }
}

/// La sessione finisce bene; il file resta libero per la prossima finestra.
pub fn chiudi() {
    annota(FINE);
    interrompi();
}

/// Il file resta libero per la prossima finestra, ma la sessione risulta interrotta: il suo diario si
/// tiene (la scheda video persa interessa a chi segnala un problema).
pub fn interrompi() {
    let mut d = DIARIO.lock().unwrap_or_else(PoisonError::into_inner);
    (d.file, d._lucchetto) = (None, None);
}

/// Aggiunge una riga, senza indirizzi ne' codici segreti.
pub fn annota(riga: &str) {
    let riga: String = riga.replace(['\n', '\r'], " | ").chars().take(1000).collect();
    let riga: String = pulito(&riga).chars().take(400).collect();
    // un errore dentro la scrittura del diario non deve bloccare il programma
    let mut d = match DIARIO.try_lock() {
        Ok(d) => d,
        Err(TryLockError::Poisoned(d)) => d.into_inner(),
        Err(TryLockError::WouldBlock) => {
            // un altro filo sta scrivendo: si aspetta poco, mai per sempre (il panico puo' venire da qui)
            std::thread::sleep(Duration::from_millis(5));
            let Ok(d) = DIARIO.try_lock() else { return };
            d
        }
    };
    if riga == d.ultima {
        return;
    }
    let intera = format!("{} {riga}\n", chrono::Local::now().format("%H:%M:%S"));
    d.ultima = riga;
    if d.righe.len() >= RIGHE {
        d.righe.pop_front();
    }
    d.righe.push_back(intera.trim_end().to_string());
    let troppo = d.scritti > MASSIMO;
    let tutte = if troppo { d.righe.iter().fold(String::new(), |s, r| s + r + "\n") } else { intera };
    if let Some(f) = d.file.as_mut() {
        if troppo {
            let _ = f.set_len(0);
        }
        let _ = f.write_all(tutte.as_bytes());
    }
    d.scritti = if troppo { tutte.len() } else { d.scritti + tutte.len() };
}

/// Le ultime righe di questa sessione, al massimo `byte`, dalla piu' vecchia.
pub fn sessione(byte: usize) -> String {
    let d = DIARIO.lock().unwrap_or_else(PoisonError::into_inner);
    ultime(d.righe.iter().map(String::as_str).rev(), byte)
}

/// Il diario di una sessione recente chiusa di colpo.
pub fn interrotta(byte: usize) -> Option<String> {
    let f = interrotto();
    let recente = fs::metadata(&f).and_then(|m| m.modified()).ok()?.elapsed().map_or(true, |d| d < RECENTE);
    let testo = fs::read_to_string(&f).ok().filter(|_| recente)?;
    Some(ultime(testo.lines().rev(), byte))
}

/// Mandata una segnalazione, il diario interrotto non serve piu'.
pub fn dimentica_interrotta() {
    let _ = fs::remove_file(interrotto());
}

fn ultime<'a>(dal_fondo: impl Iterator<Item = &'a str>, byte: usize) -> String {
    let mut quanto = 0usize;
    let mut v: Vec<&str> = dal_fondo
        .take_while(|r| {
            quanto = quanto.saturating_add(r.len() + 1);
            quanto <= byte
        })
        .collect();
    v.reverse();
    v.join("\n")
}

fn pulito(riga: &str) -> String {
    organizer_core::segnala::senza_segreti(riga)
}

#[cfg(test)]
mod prove {
    use super::*;
    use organizer_core::prova::Prova;

    #[test]
    fn una_sessione_chiusa_di_colpo_resta_da_allegare() {
        let _p = Prova::nuova();
        fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        fs::write(file(), "10:00:00 start\n10:00:09 click: Avvia\n").unwrap();
        avvia();
        assert!(interrotta(1000).unwrap().ends_with("click: Avvia"));
        annota("Errore: rete di casa 192.0.2.4");
        let scritto = fs::read_to_string(file()).unwrap();
        assert!(scritto.contains("rete di casa <ip>"), "{scritto}");
        chiudi();
        dimentica_interrotta();
        avvia();
        assert_eq!(interrotta(1000), None, "l'altra era finita bene");
        chiudi();
        riprendi();
        annota("click: Annulla");
        let scritto = fs::read_to_string(file()).unwrap();
        assert!(scritto.contains(" end\n") && scritto.ends_with("click: Annulla\n"), "{scritto}");
        annota("graphics: device lost");
        interrompi();
        avvia();
        assert!(interrotta(1000).unwrap().ends_with("graphics: device lost"));
        dimentica_interrotta();
        chiudi();
    }

    #[test]
    fn si_tengono_le_piu_nuove() {
        assert_eq!(ultime(["terza", "seconda", "prima"].into_iter(), 14), "seconda\nterza");
    }
}
