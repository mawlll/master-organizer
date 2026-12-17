// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Copia cifrata dei segnalibri di un profilo: un file `.orgsegnalibri` con dentro i soli
//! segnalibri, poche impostazioni innocue (lista bianca stretta) e l'elenco delle estensioni,
//! cifrato con una password scelta da chi lo usa.
//!
//! Regole:
//! - mai il profilo intero: niente `Login Data`, `Cookies`, `Web Data`, `History`, `Local State`
//!   (tiene la chiave con cui il browser cifra le password), token, sessioni, dati di sync. Dei
//!   file del profilo si leggono solo `Bookmarks`, `Preferences` (e di questo solo le chiavi di
//!   [`IMPOSTAZIONI`]) e i manifest delle estensioni;
//! - la password non si salva da nessuna parte e non finisce in log o messaggi; chiave e dati in
//!   chiaro si azzerano dopo l'uso;
//! - chiave da Argon2id (sale casuale di 16 byte), cifratura XChaCha20-Poly1305 (nonce casuale di
//!   24 byte); l'intestazione e' dentro l'autenticazione: un byte cambiato ovunque = file rifiutato;
//! - l'apertura scrive in una cartella nuova, mai dentro i profili dei browser: il file HTML da
//!   reimportare nel browser e un `leggimi.txt`. Organizer non scrive mai dentro un profilo.
//!
//! Formato del file (numeri little endian):
//! `ORGSEGNA` | versione (1 byte) | memoria KiB (u32) | passi (u32) | fili (u32) | sale (16) |
//! nonce (24) | testo cifrato col suo sigillo (JSON del contenuto).

use std::fs;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use super::{
    Estensione, Segnalibro, TETTO_LETTURA, cartella_vera, destinazione_vietata, estensioni, html_netscape, leggi_json,
    leggi_piccolo, nome_file, pulito, scrivi_nuovo, segnalibri_contati, trova,
};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::sicuro::nome_libero;

/// L'estensione dei file delle copie cifrate.
pub const ESTENSIONE: &str = "orgsegnalibri";
/// La password piu' corta che si accetta.
pub const MINIMO: usize = 10;

const MAGICO: &[u8; 8] = b"ORGSEGNA";
const VERSIONE: u8 = 1;
const LUNGO_SALE: usize = 16;
const LUNGO_NONCE: usize = 24;
const LUNGO_INTESTAZIONE: usize = MAGICO.len() + 1 + 12 + LUNGO_SALE + LUNGO_NONCE;
/// Il sigillo di Poly1305 in fondo al testo cifrato.
const LUNGO_SIGILLO: usize = 16;
/// Una copia di soli segnalibri non arriva mai qui: oltre, il file non e' quello che dice.
const TETTO_FILE: u64 = 64 * 1024 * 1024;
const FORMATO: &str = "organizer-segnalibri";

/// Quanto costa ricavare la chiave dalla password (Argon2id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Costo {
    pub memoria_kib: u32,
    pub passi: u32,
    pub fili: u32,
}

/// 64 MiB, 3 passi, 1 filo: circa un secondo su un PC normale, molto caro per chi prova password
/// a raffica.
pub const COSTO: Costo = Costo { memoria_kib: 64 * 1024, passi: 3, fili: 1 };

/// All'apertura il costo lo dice il file: oltre questi limiti (256 MiB, 8 passi, 4 fili) e'
/// rovinato o fatto apposta per riempire la memoria, e si rifiuta prima di riservarla.
pub const COSTO_MASSIMO: Costo = Costo { memoria_kib: 256 * 1024, passi: 8, fili: 4 };

/// Le sole impostazioni copiate da `Preferences` (puntatori JSON). Lista bianca: nient'altro.
pub const IMPOSTAZIONI: &[&str] = &[
    "/homepage",
    "/homepage_is_newtabpage",
    "/browser/show_home_button",
    "/session/restore_on_startup",
    "/session/startup_urls",
    "/default_search_provider_data/template_url_data/short_name",
    "/default_search_provider_data/template_url_data/keyword",
    "/default_search_provider_data/template_url_data/url",
    "/intl/accept_languages",
    "/bookmark_bar/show_on_all_tabs",
];

/// Un'impostazione copiata: la chiave (`session.startup_urls`) e il suo valore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Impostazione {
    pub chiave: String,
    pub valore: Value,
}

/// Quello che sta dentro la copia, prima della cifratura.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contenuto {
    pub formato: String,
    pub versione: u32,
    pub browser: String,
    pub profilo: String,
    /// quando e' stata fatta (AAAA-MM-GG HH:MM, ora locale)
    pub creata: String,
    pub segnalibri: Vec<Segnalibro>,
    pub impostazioni: Vec<Impostazione>,
    pub estensioni: Vec<Estensione>,
}

/// La password va bene? Abbastanza lunga e scritta uguale due volte.
pub fn password_buona(password: &str, ripetuta: &str) -> Esito<()> {
    if password.chars().count() < MINIMO {
        return Err(Errore::valore(tf("La password deve avere almeno {0} caratteri.", &[&MINIMO])));
    }
    if password != ripetuta {
        return Err(Errore::valore(t("Le due password non sono uguali.")));
    }
    Ok(())
}

fn costo() -> Costo {
    crate::innesto!("browser.costo", Costo).unwrap_or(COSTO)
}

// --- cosa entra nella copia --------------------------------------------------------------------

/// Un valore di un'impostazione, solo se semplice: testo, si'/no, numero piccolo, elenco di testi.
fn valore_semplice(v: &Value) -> Option<Value> {
    match v {
        Value::String(s) => Some(Value::String(pulito(s, 2048))),
        Value::Bool(_) => Some(v.clone()),
        Value::Number(n) => n.as_i64().filter(|n| n.unsigned_abs() < 1_000_000).map(Value::from),
        Value::Array(a) => {
            let testi: Option<Vec<Value>> = a.iter().take(50).map(|x| x.as_str().map(|s| Value::String(pulito(s, 2048)))).collect();
            testi.map(Value::Array)
        }
        _ => None,
    }
}

/// Le impostazioni della lista bianca lette da `Preferences` del profilo.
fn impostazioni_di(profilo: &Path) -> Vec<Impostazione> {
    let Some(p) = leggi_json(&profilo.join("Preferences"), TETTO_LETTURA) else { return Vec::new() };
    IMPOSTAZIONI
        .iter()
        .filter_map(|k| {
            let valore = valore_semplice(p.pointer(k)?)?;
            Some(Impostazione { chiave: k.trim_start_matches('/').replace('/', "."), valore })
        })
        .collect()
}

/// Il contenuto della copia di un profilo (segnalibri, impostazioni, estensioni).
pub fn contenuto(id_profilo: &str) -> Esito<Contenuto> {
    contenuto_contato(id_profilo).map(|(c, _)| c)
}

/// Il contenuto e quanti segnalibri restano fuori perche' troppo in fondo.
fn contenuto_contato(id_profilo: &str) -> Esito<(Contenuto, usize)> {
    let (_, p) = trova(id_profilo)?;
    let (segnalibri, persi) = segnalibri_contati(id_profilo)?;
    if segnalibri.iter().map(Segnalibro::link).sum::<usize>() == 0 {
        return Err(Errore::valore(t("Questo profilo non ha segnalibri da esportare.")));
    }
    let impostazioni = if p.firefox() { Vec::new() } else { impostazioni_di(&p.percorso) };
    let c = Contenuto {
        formato: FORMATO.into(),
        versione: 1,
        browser: p.browser.clone(),
        profilo: p.nome.clone(),
        creata: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        segnalibri,
        impostazioni,
        estensioni: estensioni(id_profilo).unwrap_or_default(),
    };
    Ok((c, persi))
}

// --- cifratura ---------------------------------------------------------------------------------

fn rovinato() -> Errore {
    Errore::valore(t("La copia cifrata è rovinata o non è completa."))
}

/// La chiave dalla password gia' com'e' (vedi [`nfc`]).
fn chiave(password: &[u8], sale: &[u8], c: Costo) -> Esito<Zeroizing<[u8; 32]>> {
    let parametri = Params::new(c.memoria_kib, c.passi, c.fili, Some(32)).map_err(|_| rovinato())?;
    let mut k = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, parametri).hash_password_into(password, sale, k.as_mut()).map_err(|_| rovinato())?;
    Ok(k)
}

/// La password in forma NFC: «è» scritta come un carattere solo o come «e» + accento (Mac,
/// alcune tastiere) da' la stessa chiave.
fn nfc(password: &str) -> Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    Zeroizing::new(password.nfc().collect())
}

fn intestazione(c: Costo, sale: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(LUNGO_INTESTAZIONE);
    v.extend_from_slice(MAGICO);
    v.push(VERSIONE);
    for n in [c.memoria_kib, c.passi, c.fili] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(sale);
    v.extend_from_slice(nonce);
    v
}

/// Cifra `chiaro` con la password: intestazione + testo cifrato.
pub fn cifra(chiaro: &[u8], password: &str) -> Esito<Vec<u8>> {
    let c = costo();
    let mut sale = [0u8; LUNGO_SALE];
    let mut nonce = [0u8; LUNGO_NONCE];
    getrandom::fill(&mut sale)
        .and_then(|()| getrandom::fill(&mut nonce))
        .map_err(|e| Errore::esecuzione(format!("getrandom: {e}")))?;
    let k = chiave(nfc(password).as_bytes(), &sale, c)?;
    let testa = intestazione(c, &sale, &nonce);
    let cifrario = XChaCha20Poly1305::new_from_slice(k.as_ref()).map_err(|_| rovinato())?;
    let cifrato = cifrario
        .encrypt(&XNonce::from(nonce), Payload { msg: chiaro, aad: &testa })
        .map_err(|_| Errore::esecuzione("cifratura non riuscita"))?;
    let mut v = testa;
    v.extend_from_slice(&cifrato);
    Ok(v)
}

fn u32_a(d: &[u8], da: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(da..da + 4)?.try_into().ok()?))
}

/// Decifra un file fatto da [`cifra`]. Password sbagliata o un solo byte cambiato = errore.
pub fn decifra(dati: &[u8], password: &str) -> Esito<Zeroizing<Vec<u8>>> {
    if dati.len() < MAGICO.len() + 1 || &dati[..MAGICO.len()] != MAGICO {
        return Err(Errore::valore(t("Questo file non è una copia cifrata dei segnalibri di Master Organizer.")));
    }
    if dati[MAGICO.len()] != VERSIONE {
        return Err(Errore::valore(t(
            "Questa copia cifrata è di un tipo che questa versione di Master Organizer non conosce: aggiornalo e riprova.",
        )));
    }
    if dati.len() < LUNGO_INTESTAZIONE + LUNGO_SIGILLO {
        return Err(rovinato());
    }
    let base = MAGICO.len() + 1;
    let (Some(memoria_kib), Some(passi), Some(fili)) = (u32_a(dati, base), u32_a(dati, base + 4), u32_a(dati, base + 8)) else {
        return Err(rovinato());
    };
    let c = Costo { memoria_kib, passi, fili };
    if c.memoria_kib > COSTO_MASSIMO.memoria_kib || c.passi > COSTO_MASSIMO.passi || c.fili > COSTO_MASSIMO.fili {
        return Err(rovinato());
    }
    let sale = &dati[base + 12..base + 12 + LUNGO_SALE];
    let nonce = XNonce::try_from(&dati[base + 12 + LUNGO_SALE..LUNGO_INTESTAZIONE]).map_err(|_| rovinato())?;
    let prova = |pw: &[u8]| -> Esito<Option<Vec<u8>>> {
        let k = chiave(pw, sale, c)?;
        let cifrario = XChaCha20Poly1305::new_from_slice(k.as_ref()).map_err(|_| rovinato())?;
        Ok(cifrario.decrypt(&nonce, Payload { msg: &dati[LUNGO_INTESTAZIONE..], aad: &dati[..LUNGO_INTESTAZIONE] }).ok())
    };
    let normale = nfc(password);
    let mut chiaro = prova(normale.as_bytes())?;
    // una copia fatta prima della forma NFC, con una password scritta in un'altra forma
    if chiaro.is_none() && normale.as_str() != password {
        chiaro = prova(password.as_bytes())?;
    }
    let chiaro = chiaro.ok_or_else(|| Errore::valore(t("Password sbagliata, oppure il file è stato cambiato o è rovinato.")))?;
    Ok(Zeroizing::new(chiaro))
}

// --- copia e apertura --------------------------------------------------------------------------

/// La cartella dove scrivere va bene? Esiste ed e' fuori dai profili e dal sistema. Si chiama
/// anche prima di chiedere la password.
pub fn cartella_buona(cartella: &Path) -> Esito<()> {
    if !cartella_vera(cartella) {
        return Err(Errore::valore(tf("non è una cartella: {0}", &[&cartella.display()])));
    }
    if destinazione_vietata(cartella) {
        return Err(Errore::valore(t("Scegli una cartella fuori dai profili dei browser e dalle cartelle del sistema.")));
    }
    Ok(())
}

/// Il file da aprire puo' essere una copia? Un file vero, non un collegamento, non enorme. Si
/// chiama anche prima di chiedere la password.
pub fn file_buono(file: &Path) -> Esito<()> {
    let m = fs::symlink_metadata(file).map_err(|e| crate::base::con_percorso(e, file))?;
    if m.file_type().is_symlink() {
        return Err(Errore::valore(t("Questo file è un collegamento: scegli il file vero della copia cifrata.")));
    }
    if !m.is_file() || m.len() > TETTO_FILE {
        return Err(Errore::valore(t("Questo file non è una copia cifrata dei segnalibri di Master Organizer.")));
    }
    Ok(())
}

/// Fa la copia cifrata dei segnalibri del profilo in un file nuovo dentro `cartella` (mai sopra
/// un file che c'e' gia'). Restituisce il file e quanti segnalibri ci sono.
pub fn copia_cifrata(id_profilo: &str, cartella: &Path, password: &str) -> Esito<(PathBuf, usize)> {
    copia_cifrata_con(id_profilo, cartella, password, &Ferma::nuovo()).map(|(f, n, _)| (f, n))
}

/// Come [`copia_cifrata`], fermabile (prima di scrivere: la derivazione della chiave non si
/// interrompe a meta'), e in piu' quanti segnalibri sono rimasti fuori perche' troppo in fondo.
pub fn copia_cifrata_con(id_profilo: &str, cartella: &Path, password: &str, ferma: &Ferma) -> Esito<(PathBuf, usize, usize)> {
    cartella_buona(cartella)?;
    if password.chars().count() < MINIMO {
        return Err(Errore::valore(tf("La password deve avere almeno {0} caratteri.", &[&MINIMO])));
    }
    let (c, persi) = contenuto_contato(id_profilo)?;
    let quanti: usize = c.segnalibri.iter().map(Segnalibro::link).sum();
    let nome = nome_file(&tf("Segnalibri {0} {1}", &[&c.browser, &c.profilo]));
    let chiaro = Zeroizing::new(serde_json::to_vec(&c).map_err(|e| Errore::esecuzione(e.to_string()))?);
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let cifrato = cifra(&chiaro, password)?;
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let f = scrivi_nuovo(&cartella.join(format!("{nome}.{ESTENSIONE}")), &cifrato)?;
    Ok((f, quanti, persi))
}

/// Legge e decifra una copia: il suo contenuto.
pub fn leggi_copia(file: &Path, password: &str) -> Esito<Contenuto> {
    file_buono(file)?;
    let dati = leggi_piccolo(file, TETTO_FILE).ok_or_else(rovinato)?;
    let chiaro = decifra(&dati, password)?;
    let c: Contenuto = serde_json::from_slice(&chiaro).map_err(|_| rovinato())?;
    if c.formato != FORMATO {
        return Err(rovinato());
    }
    Ok(c)
}

/// I testi della copia ripuliti di nuovo (caratteri di controllo e di direzione): li ha scritti
/// un browser, cioe' le pagine visitate.
fn ripulisci(v: &mut [Segnalibro]) {
    for s in v {
        match s {
            Segnalibro::Link { titolo, url } => {
                *titolo = pulito(titolo, 1000);
                *url = pulito(url, 8192);
            }
            Segnalibro::Cartella { titolo, figli } => {
                *titolo = pulito(titolo, 1000);
                ripulisci(figli);
            }
        }
    }
}

fn etichetta(chiave: &str) -> String {
    match chiave {
        "homepage" => t("Pagina iniziale"),
        "homepage_is_newtabpage" => t("Pagina iniziale = pagina Nuova scheda"),
        "browser.show_home_button" => t("Mostra il pulsante Pagina iniziale"),
        "session.restore_on_startup" => t("All'avvio"),
        "session.startup_urls" => t("Pagine da aprire all'avvio"),
        "default_search_provider_data.template_url_data.short_name" => t("Motore di ricerca predefinito"),
        "default_search_provider_data.template_url_data.keyword" => t("Parola chiave del motore di ricerca"),
        "default_search_provider_data.template_url_data.url" => t("Indirizzo del motore di ricerca"),
        "intl.accept_languages" => t("Lingue delle pagine"),
        "bookmark_bar.show_on_all_tabs" => t("Mostra la barra dei preferiti"),
        altro => pulito(altro, 200),
    }
}

fn valore_a_testo(chiave: &str, v: &Value) -> String {
    match v {
        Value::Bool(true) => t("sì"),
        Value::Bool(false) => t("no"),
        Value::String(s) => pulito(s, 2048),
        Value::Number(n) if chiave == "session.restore_on_startup" => match n.as_i64() {
            Some(1) => t("riprendi da dove eri rimasto"),
            Some(4) => t("apri pagine specifiche"),
            Some(5) => t("apri la pagina Nuova scheda"),
            _ => n.to_string(),
        },
        Value::Number(n) => n.to_string(),
        Value::Array(a) => {
            let righe: Vec<String> = a.iter().filter_map(Value::as_str).map(|s| format!("\n    - {}", pulito(s, 2048))).collect();
            righe.concat()
        }
        _ => String::new(),
    }
}

/// Il testo del `leggimi.txt`: come reimportare i segnalibri, le impostazioni da rimettere a mano
/// e le estensioni da reinstallare.
pub fn leggimi(c: &Contenuto, file_html: &str) -> String {
    let mut r = vec![
        tf("Copia dei segnalibri di {0} - {1}, fatta il {2}.", &[&pulito(&c.browser, 100), &pulito(&c.profilo, 100), &pulito(&c.creata, 40)]),
        String::new(),
        tf(
            "Per rimettere i segnalibri: nel browser apri Segnalibri, Importa segnalibri e impostazioni, scegli «File HTML dei preferiti» e poi il file {0}.",
            &[&file_html],
        ),
        String::new(),
        t("Impostazioni (da rimettere a mano nelle impostazioni del browser):"),
    ];
    if c.impostazioni.is_empty() {
        r.push(format!("  {}", t("nessuna")));
    }
    for i in &c.impostazioni {
        r.push(format!("  {}: {}", etichetta(&i.chiave), valore_a_testo(&i.chiave, &i.valore)));
    }
    r.push(String::new());
    r.push(t("Estensioni da reinstallare dal negozio del browser:"));
    if c.estensioni.is_empty() {
        r.push(format!("  {}", t("nessuna")));
    }
    for e in &c.estensioni {
        r.push(format!("  {}  {}  ({})", pulito(&e.nome, 200), pulito(&e.versione, 50), pulito(&e.id, 200)));
    }
    r.push(String::new());
    r.join("\n")
}

/// Apre una copia cifrata e scrive in una cartella nuova dentro `cartella` il file HTML dei
/// segnalibri (da importare nel browser) e il `leggimi.txt`. Password sbagliata, file cambiato o
/// cartella vietata = errore e nessun file scritto. Restituisce la cartella nuova e quanti
/// segnalibri ci sono.
pub fn apri_copia(file: &Path, cartella: &Path, password: &str) -> Esito<(PathBuf, usize)> {
    apri_copia_con(file, cartella, password, &Ferma::nuovo())
}

/// Come [`apri_copia`], fermabile prima di scrivere il primo file.
pub fn apri_copia_con(file: &Path, cartella: &Path, password: &str, ferma: &Ferma) -> Esito<(PathBuf, usize)> {
    cartella_buona(cartella)?;
    let mut c = leggi_copia(file, password)?;
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    ripulisci(&mut c.segnalibri);
    let quanti: usize = c.segnalibri.iter().map(Segnalibro::link).sum();
    let nome = nome_file(&tf("Segnalibri {0} {1}", &[&c.browser, &c.profilo]));
    let file_html = format!("{nome}.html");
    // tutto pronto prima di scrivere il primo byte
    let html = Zeroizing::new(html_netscape(&c.segnalibri));
    let testo = Zeroizing::new(leggimi(&c, &file_html));
    let nuova = cartella_nuova(&cartella.join(&nome))?;
    let mut scritti: Vec<PathBuf> = Vec::new();
    for (n, dati) in [(file_html.as_str(), html.as_bytes()), ("leggimi.txt", testo.as_bytes())] {
        match scrivi_nuovo(&nuova.join(n), dati) {
            Ok(f) => scritti.push(f),
            Err(e) => {
                // via solo quello appena creato da qui: i file scritti e la cartella nuova
                for f in &scritti {
                    let _ = fs::remove_file(f);
                }
                let _ = fs::remove_dir(&nuova);
                return Err(e);
            }
        }
    }
    Ok((nuova, quanti))
}

/// Crea una cartella che prima non c'era, col nome voluto o il primo libero accanto. Su Linux e
/// Mac la apre solo a chi la crea (dentro ci sono i segnalibri in chiaro).
fn cartella_nuova(voluta: &Path) -> Esito<PathBuf> {
    let mut occupati = std::collections::HashSet::new();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut crea = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut crea, 0o700);
    for _ in 0..100 {
        let c = nome_libero(voluta, Some(&mut occupati));
        match crea.create(&c) {
            Ok(()) => return Ok(c),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::base::con_percorso(e, &c).into()),
        }
    }
    Err(Errore::valore(t("Nessun nome libero per la cartella.")))
}

#[cfg(test)]
#[path = "prove_copia.rs"]
mod prove;
