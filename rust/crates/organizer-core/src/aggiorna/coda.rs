// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La coda degli aggiornamenti: un programma alla volta, senza finestre, con lo stato di ognuno
//! (in coda, percentuale, fatto, non riuscito, fermato) da mostrare accanto al suo nome.
//! «Ferma» annulla subito uno scaricamento in corso; un'installazione gia' partita si lascia
//! finire (troncarla puo' rompere il programma) e i successivi si saltano.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use crate::processo;

/// A che punto e' l'aggiornamento di un programma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passo {
    InCoda,
    /// Con la percentuale dello scaricamento, quando il gestore la dice.
    Aggiorno(Option<u8>),
    Fatto,
    Fallito(i32),
    Fermato,
}

/// Gli stati per id, scritti dal lavoro in fondo e letti dalla finestra.
pub type Stati = Arc<Mutex<HashMap<String, Passo>>>;

/// Un comando della coda e gli id che aggiorna (di solito uno).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elemento {
    pub ids: Vec<String>,
    pub comando: Vec<String>,
}

/// La funzione finta dei collaudi: (comando, riceve l'uscita) -> codice.
pub type Finto = Arc<dyn Fn(&[String], &mut dyn FnMut(&str)) -> io::Result<i32> + Send + Sync>;

/// Come `Finto`, ma riceve anche la domanda «va chiuso adesso?».
#[cfg(test)]
pub(crate) type FintoConStop =
    Arc<dyn Fn(&[String], &mut dyn FnMut() -> bool, &mut dyn FnMut(&str)) -> io::Result<i32> + Send + Sync>;

/// Il comando winget (senza finestra) che aggiorna un programma.
pub fn comando_winget_uno(id: &str) -> Vec<String> {
    [
        "winget",
        "upgrade",
        "--id",
        id,
        "--exact",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

/// Un comando per programma (winget o Homebrew).
pub fn elementi_per(fam: &str, ids: &[String]) -> Vec<Elemento> {
    ids.iter()
        .map(|id| Elemento { ids: vec![id.clone()], comando: if fam == "winget" { comando_winget_uno(id) } else { comando_brew_uno(id) } })
        .collect()
}

/// Il comando winget per tutto il resto (id che l'elenco non ha saputo leggere interi).
pub fn comando_winget_tutto() -> Vec<String> {
    ["winget", "upgrade", "--all", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn scrivi(stati: &Stati, ids: &[String], passo: Passo) {
    let mut s = stati.lock().unwrap_or_else(PoisonError::into_inner);
    for id in ids {
        s.insert(id.clone(), passo);
    }
}

/// Il testo senza le sequenze di controllo del terminale; quelle che spostano il cursore
/// diventano un a capo (la console finta ridisegna la barra cosi').
pub fn senza_controlli(testo: &str) -> String {
    let mut out = String::with_capacity(testo.len());
    let mut c = testo.chars();
    while let Some(x) = c.next() {
        if x == '\r' {
            out.push('\n');
            continue;
        }
        if x != '\u{1b}' {
            if x == '\n' || !x.is_control() {
                out.push(x);
            }
            continue;
        }
        match c.next() {
            // CSI: parametri fino alla lettera finale
            Some('[') => {
                for f in c.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&f) {
                        if matches!(f, 'H' | 'f' | 'E' | 'F') {
                            out.push('\n');
                        }
                        break;
                    }
                }
            }
            // OSC (titolo della finestra): fino al campanello o a ESC \
            Some(']') => {
                while let Some(f) = c.next() {
                    if f == '\u{7}' {
                        break;
                    }
                    if f == '\u{1b}' {
                        c.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// «12,5 MB» -> byte.
fn byte(numero: &str, unita: &str) -> Option<f64> {
    let n: f64 = numero.replace(',', ".").parse().ok()?;
    let per = match unita {
        "B" => 1.0,
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(n * per)
}

/// «12 MB / 168 MB» in una riga: (fatti, totale) in byte.
fn coppia(riga: &str) -> Option<(f64, f64)> {
    let parole: Vec<&str> = riga.split_whitespace().collect();
    parole.windows(5).find_map(|w| match w {
        [a, ua, "/", b, ub] => Some((byte(a, ua)?, byte(b, ub)?)),
        _ => None,
    })
}

/// Si sta ancora scaricando? `Some(true)` solo se l'ultima riga scritta e' la barra in byte di
/// uno scaricamento non finito: e' l'unico momento in cui chiudere il programma non fa danni.
/// Una barra in sola percentuale puo' essere gia' l'installazione. `None` = il pezzo non scrive niente.
pub fn scaricamento(testo: &str) -> Option<bool> {
    let pulito = senza_controlli(testo);
    let riga = pulito.lines().rev().find(|r| !r.trim().is_empty())?;
    Some(coppia(riga).is_some_and(|(fatti, totale)| fatti < totale))
}

/// La percentuale dell'ultima barra di avanzamento nel testo: «12 MB / 168 MB» oppure «45%» su una
/// riga con i blocchi della barra. Senza barra, `None`.
pub fn percentuale(testo: &str) -> Option<u8> {
    let pulito = senza_controlli(testo);
    pulito.lines().rev().find_map(|riga| {
        if let Some((fatti, totale)) = coppia(riga) {
            return (totale > 0.0).then(|| (fatti * 100.0 / totale).clamp(0.0, 100.0) as u8);
        }
        if !riga.contains(['\u{2588}', '\u{2592}']) {
            return None;
        }
        riga.split_whitespace().find_map(|p| p.strip_suffix('%')?.parse::<u8>().ok().filter(|n| *n <= 100))
    })
}

/// Un comando della coda: codice di uscita, oppure `Interrupted` se fermato nello scaricamento.
fn lancia(
    comando: &[String],
    chiudi: &mut dyn FnMut() -> bool,
    pezzo: &mut dyn FnMut(&str),
    errori: &mut String,
) -> io::Result<i32> {
    #[cfg(test)]
    if let Some(finto) = crate::innesto!("aggiorna.coda.stop", FintoConStop) {
        return finto(comando, chiudi, pezzo);
    }
    if let Some(finto) = crate::innesto!("aggiorna.coda", Finto) {
        return finto(comando, pezzo);
    }
    #[cfg(windows)]
    if comando.first().is_some_and(|c| c == "winget") {
        return super::console::esegui(comando, chiudi, pezzo);
    }
    let _ = chiudi;
    // brew: nessuna percentuale e mai chiuso a meta'
    let u = processo::esegui_a_righe(comando, &|| false, pezzo)?;
    let codice = u.codice.unwrap_or(-1);
    if codice != 0 {
        // bastano le ultime righe: il motivo sta in fondo
        let righe: Vec<&str> = u.err.lines().filter(|r| !r.trim().is_empty()).collect();
        for riga in righe.iter().skip(righe.len().saturating_sub(8)) {
            errori.push_str(riga);
            errori.push('\n');
        }
    }
    Ok(codice)
}

/// Esegue la coda. `fermato()` = e' stato premuto «Ferma»; `avanza(fatti, totale)` per la barra
/// generale; `cambiato()` quando cambia uno stato (la finestra si ridisegna). Restituisce il codice
/// e il testo degli errori, quando il gestore li scrive a parte (brew).
pub fn esegui(
    elementi: &[Elemento],
    stati: &Stati,
    fermato: &dyn Fn() -> bool,
    avanza: &dyn Fn(usize, usize),
    cambiato: &dyn Fn(),
) -> Option<(i32, String)> {
    let mut errori = String::new();
    let mut ultimo_codice = 0;
    for e in elementi {
        scrivi(stati, &e.ids, Passo::InCoda);
    }
    for (i, e) in elementi.iter().enumerate() {
        if fermato() {
            scrivi(stati, &e.ids, Passo::Fermato);
            cambiato();
            continue;
        }
        avanza(i, elementi.len());
        scrivi(stati, &e.ids, Passo::Aggiorno(None));
        cambiato();
        // la percentuale dell'ultima barra vista, e se in questo momento si sta scaricando
        let ultima = std::cell::Cell::new(None::<u8>);
        let scarica = std::cell::Cell::new(false);
        let prima = errori.len();
        let esito = lancia(
            &e.comando,
            &mut || fermato() && scarica.get(),
            &mut |testo| {
                if let Some(s) = scaricamento(testo) {
                    scarica.set(s);
                }
                if let Some(p) = percentuale(testo)
                    && ultima.get() != Some(p)
                {
                    ultima.set(Some(p));
                    // finito lo scaricamento la barra torna «sto installando»
                    scrivi(stati, &e.ids, Passo::Aggiorno((p < 100).then_some(p)));
                    cambiato();
                }
            },
            &mut errori,
        );
        if errori.len() > prima
            && let Ok(c) = esito
        {
            ultimo_codice = c;
        }
        let passo = match esito {
            Ok(0) => Passo::Fatto,
            // «nessun aggiornamento applicabile»: il programma e' gia' alla versione nuova
            Ok(c) if c == GIA_AGGIORNATO => Passo::Fatto,
            Ok(c) => Passo::Fallito(c),
            Err(x) if x.kind() == io::ErrorKind::Interrupted => Passo::Fermato,
            Err(x) => Passo::Fallito(x.raw_os_error().unwrap_or(127)),
        };
        scrivi(stati, &e.ids, passo);
        avanza(i + 1, elementi.len());
        cambiato();
    }
    (!errori.is_empty()).then(|| (ultimo_codice, errori.trim_end().to_string()))
}

/// winget: «non e' stato trovato alcun aggiornamento applicabile» (0x8A15002B).
pub const GIA_AGGIORNATO: i32 = 0x8A15_002Bu32.cast_signed();

/// Perche' un aggiornamento non e' riuscito, in parole: (in breve, cosa fare). `None` = codice
/// che non conosciamo. I codici sono quelli di winget (`winget error <codice>`) e di Windows.
pub fn motivo(codice: i32) -> Option<(&'static str, &'static str)> {
    use crate::lingua::segna;
    let c = codice.cast_unsigned();
    // gia' con i permessi di amministratore: il pulsante non servirebbe a niente
    if serve_admin(codice) && crate::admin::e_admin() {
        return Some((
            segna("non riuscito anche da amministratore"),
            segna("Non è riuscito nemmeno con i permessi di amministratore. Di solito il programma è aperto o in uso (anche in un terminale): chiudilo e riprova. Se si ripete, installa a mano la versione nuova dal sito del produttore."),
        ));
    }
    Some(match c {
        0x8A15_0019 | 0x8007_3D28 | 0x8007_0005 => (
            segna("servono i permessi"),
            segna("Servono i permessi di amministratore: premi «Riprova come amministratore»."),
        ),
        0x8A15_0030 => (
            segna("versione vecchia non tolta"),
            segna("Non si è riusciti a togliere la versione vecchia. Di solito servono i permessi di amministratore: premi «Riprova come amministratore»."),
        ),
        0x8A15_0006 => (
            segna("installazione interrotta"),
            segna("Il programma di installazione si è fermato. Quasi sempre servono i permessi di amministratore: premi «Riprova come amministratore». Se non basta, il programma è aperto o in uso: chiudilo (anche i terminali che lo usano) e riprova."),
        ),
        0x8A15_008E => (
            segna("installato in un altro modo"),
            segna("Windows non lo può aggiornare perché è stato installato in un modo diverso da quello della nuova versione. Disinstallalo e installalo di nuovo (o scarica la nuova versione dal sito del produttore)."),
        ),
        0x8A15_002B => (
            segna("nessun aggiornamento adatto"),
            segna("L'elenco lo propone ma non esiste una versione nuova adatta a questo computer (di solito è un pacchetto di sicurezza che arriva da Windows Update). Si può ignorare."),
        ),
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => (segna("programma aperto"), segna("Il programma è aperto o in uso: chiudilo e riprova.")),
        0x8A15_0102 => (segna("altra installazione in corso"), segna("Un'altra installazione è già in corso: aspetta che finisca e riprova.")),
        0x8A15_0105 => (segna("disco pieno"), segna("Non c'è più spazio sul disco: libera spazio e riprova.")),
        0x8A15_0008 | 0x8A15_0107 => (segna("scaricamento non riuscito"), segna("Il file non si è scaricato: controlla la connessione e riprova.")),
        0x8A15_0109 => (segna("riavvia il PC"), segna("L'installazione finisce al prossimo riavvio del computer.")),
        0x8A15_010A => (segna("riavvia il PC"), segna("Serve riavviare il computer prima di installare: riavvia e riprova.")),
        0x8A15_010C => (segna("annullato"), segna("L'installazione è stata annullata.")),
        0x8A15_010F => (segna("bloccato dai criteri"), segna("I criteri di questo computer impediscono l'installazione.")),
        0x8A15_0011 => (
            segna("file non integro"),
            segna("Il file scaricato non è quello dichiarato dal catalogo: non è stato installato. Riprova più tardi."),
        ),
        0x8A15_0010 => (segna("non adatto a questo PC"), segna("Nessuna versione di questo programma va bene per questo computer.")),
        0x8A15_0014 => (segna("non trovato"), segna("Il catalogo non trova più questo programma.")),
        0x8A15_0056 => (
            segna("non va da amministratore"),
            segna("Questo programma non si installa con i permessi di amministratore: riprova dal pulsante «Aggiorna gli spuntati»."),
        ),
        _ if caduto(codice) => (
            segna("winget si è chiuso da solo"),
            segna("Il programma di Windows che aggiorna (winget) si è chiuso per un suo errore. L'aggiornamento può essere riuscito lo stesso: «Avvia ricerca» lo dice."),
        ),
        _ => return None,
    })
}

/// Il gestore si e' chiuso per un suo errore (codici NTSTATUS, come la violazione di accesso
/// 0xC0000005): non dice niente su com'e' andata l'installazione.
pub fn caduto(codice: i32) -> bool {
    (0xC000_0000..0xD000_0000).contains(&codice.cast_unsigned())
}

/// Il codice dice proprio che mancano i permessi di amministratore (non un errore qualunque).
pub fn serve_admin(codice: i32) -> bool {
    matches!(codice.cast_unsigned(), 0x8A15_0019 | 0x8007_3D28 | 0x8007_0005 | 0x8A15_0030 | 0x8A15_0006)
}

/// Con i permessi di amministratore puo' andare? (non per «programma aperto», «disco pieno»...)
pub fn da_riprovare_con_permesso(codice: i32) -> bool {
    if crate::admin::e_admin() {
        return false; // gia' amministratore: riprovare uguale non cambia niente
    }
    serve_admin(codice) || (motivo(codice).is_none() && codice != 0)
}

/// Un id che si puo' scrivere in un comando: lettere, cifre e `. - _ +`.
pub fn id_sicuro(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c))
}

/// La risposta finta dei collaudi a [`con_permesso`]: gli id -> le righe «id=codice».
pub type FintoPermesso = Arc<dyn Fn(&[String]) -> String + Send + Sync>;

/// winget con i permessi di amministratore (Windows chiede il consenso una volta sola), un
/// programma alla volta, senza finestre. Restituisce il codice di ognuno; vuoto = consenso non dato.
/// Gli id che non sono [`id_sicuro`] si saltano.
pub fn con_permesso(ids: &[String]) -> io::Result<HashMap<String, i32>> {
    let ids: Vec<String> = ids.iter().filter(|i| id_sicuro(i)).cloned().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let testo = if let Some(finto) = crate::innesto!("aggiorna.permesso", FintoPermesso) {
        finto(&ids)
    } else {
        let elenco: Vec<String> = ids.iter().map(|i| format!("'{i}'")).collect();
        let dentro = format!(
            "$r=@(); foreach($i in @({})){{ $global:LASTEXITCODE=$null; & winget upgrade --id $i --exact --silent --accept-package-agreements              --accept-source-agreements --disable-interactivity | Out-Null; $r+=\"$i=$(if($null -eq $global:LASTEXITCODE){{127}}else{{$global:LASTEXITCODE}})\" }}; $r -join ';'",
            elenco.join(",")
        );
        let ps = crate::admin::sistema("WindowsPowerShell\\v1.0\\powershell.exe");
        let comando = [ps.as_str(), "-NoProfile", "-NonInteractive", "-Command", &processo::con_permesso("RunAs", &dentro)].map(String::from);
        // un'ora in tutto: un installatore fermo non blocca la finestra per sempre
        let opzioni = processo::Opzioni { attesa: Some(std::time::Duration::from_secs(3600)), ..Default::default() };
        processo::esegui_con(&comando, &opzioni)?.out
    };
    Ok(testo
        .split([';', '\n'])
        .filter_map(|r| {
            let (id, codice) = r.trim().trim_start_matches('\u{feff}').rsplit_once('=')?;
            Some((ids.iter().find(|i| i.as_str() == id)?.clone(), codice.trim().parse().ok()?))
        })
        .collect())
}

/// Quanti programmi risultano aggiornati e quanti ce ne sono in tutto.
pub fn conta(stati: &Stati) -> (usize, usize) {
    let s = stati.lock().unwrap_or_else(PoisonError::into_inner);
    (s.values().filter(|p| **p == Passo::Fatto).count(), s.len())
}

/// Il comando di Homebrew che aggiorna un programma.
pub fn comando_brew_uno(id: &str) -> Vec<String> {
    let brew = crate::pacchetti_linux::brew().unwrap_or_else(|| "brew".to_string());
    vec![brew, "upgrade".to_string(), id.to_string()]
}

#[cfg(test)]
#[path = "prove_coda.rs"]
mod prove;
