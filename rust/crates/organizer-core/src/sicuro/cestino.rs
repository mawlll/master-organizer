// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il Cestino: mai cancellazione definitiva. Ogni giro di cestino diventa un registro «cestino»
//! da cui la scheda Registro rimette i file dove erano.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{assoluto, nome_libero, percorso_storto, rinomina_esclusiva, sposta_file, tra_dischi};
use crate::ambiente;
use crate::base::testo;
use crate::lingua::{t, tf};

thread_local! {
    /// Le voci del giro di cestino in corso in questo thread (None = nessun giro).
    static GIRO: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
}

/// True se il file sta su un disco dove Windows non ha il Cestino (rete, chiavette,
/// schede): li' "cestinare" vorrebbe dire cancellare per sempre. Nel dubbio True.
pub fn senza_cestino(percorso: &Path) -> bool {
    senza_cestino_esito(percorso).map_or(true, |m| m.is_some())
}

/// Perche' quel file non puo' andare nel Cestino (None = puo').
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manca {
    /// rete, chiavetta, Cestino spento, o non si sa
    Spento,
    /// il Cestino c'e' ma questo elemento non ci sta
    #[cfg_attr(not(windows), allow(dead_code))]
    Piccolo,
}

fn senza_cestino_esito(percorso: &Path) -> io::Result<Option<Manca>> {
    if let Some(finto) = crate::innesto!("sicuro.senza_cestino", bool) {
        return Ok(finto.then_some(Manca::Spento));
    }
    if !ambiente::windows() {
        return Ok(None); // su Linux il Cestino si rifiuta da solo
    }
    #[cfg(windows)]
    {
        let Some(radice) = super::sistema::radice_volume(&assoluto(percorso)) else {
            return Ok(Some(Manca::Spento)); // non si sa: meglio non cancellare
        };
        let tipo = crate::innesto!("sicuro.GetDriveTypeW", u32).unwrap_or_else(|| super::sistema::tipo_disco(&radice));
        if tipo != 3 {
            // 3 = DRIVE_FIXED
            return Ok(Some(Manca::Spento));
        }
        let Some(volume) = super::sistema::nome_volume(&radice) else {
            return Ok(None); // disco "subst" e simili: resta l'avviso di Windows
        };
        cestino_spento_o_piccolo(percorso, &volume)
            .map(|x| if x { spento(&volume).or(Some(Manca::Piccolo)) } else { None })
    }
    #[cfg(not(windows))]
    {
        let _ = percorso;
        Ok(None)
    }
}

/// Il Cestino di quel volume e' spento (`NukeOnDelete`)? Serve solo a dire il motivo giusto.
#[cfg(windows)]
fn spento(volume: &str) -> Option<Manca> {
    let valori = match crate::innesto!("sicuro.bitbucket", Option<HashMap<String, u64>>) {
        Some(finti) => finti,
        None if ambiente::variabile_piena("ORGANIZER_CESTINO_PROVA").is_some() => None,
        None => leggi_bitbucket(&guid_volume(volume)),
    };
    valori.and_then(|v| v.get("NukeOnDelete").copied()).is_some_and(|n| n != 0).then_some(Manca::Spento)
}

/// Quanto puo' ancora ricevere il Cestino di un disco prima che Windows butti via in silenzio
/// gli elementi piu' vecchi (anche quelli appena mandati) o chieda «eliminare definitivamente?»
/// senza nessuno davanti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostoCestino {
    /// niente Cestino: rete, chiavetta, Cestino spento
    Nessuno,
    /// il sistema non lo dice: nel dubbio come se non ci stesse niente
    Ignoto,
    /// i byte che ci stanno ancora
    Libero(u64),
}

/// Il posto che resta nel Cestino del disco di `percorso`. Su Windows: la capacita' scelta
/// (`MaxCapacity` nel registro; se manca, una stima prudente del 5% del volume) meno quello che
/// il Cestino tiene gia' (`SHQueryRecycleBinW`). Altrove, e nei collaudi col Cestino di prova,
/// non c'e' un limite. Innesto `cestino.capacita` (`Option<u64>`: None = ignoto).
pub fn posto_cestino(percorso: &Path) -> PostoCestino {
    if crate::innesto!("sicuro.senza_cestino", bool) == Some(true) {
        return PostoCestino::Nessuno;
    }
    if let Some(finto) = crate::innesto!("cestino.capacita", Option<u64>) {
        return finto.map_or(PostoCestino::Ignoto, PostoCestino::Libero);
    }
    if !cfg!(windows) || ambiente::variabile_piena("ORGANIZER_CESTINO_PROVA").is_some() {
        return PostoCestino::Libero(u64::MAX);
    }
    #[cfg(windows)]
    {
        posto_windows(percorso)
    }
    #[cfg(not(windows))]
    {
        let _ = percorso;
        PostoCestino::Libero(u64::MAX)
    }
}

#[cfg(windows)]
fn posto_windows(percorso: &Path) -> PostoCestino {
    let Some(radice) = super::sistema::radice_volume(&assoluto(percorso)) else { return PostoCestino::Ignoto };
    let tipo = crate::innesto!("sicuro.GetDriveTypeW", u32).unwrap_or_else(|| super::sistema::tipo_disco(&radice));
    if tipo != 3 {
        return PostoCestino::Nessuno; // 3 = DRIVE_FIXED: rete e chiavette non hanno il Cestino
    }
    let Some(volume) = super::sistema::nome_volume(&radice) else { return PostoCestino::Ignoto };
    let valori = leggi_bitbucket(&guid_volume(&volume)).unwrap_or_default();
    if valori.get("NukeOnDelete").is_some_and(|v| *v != 0) {
        return PostoCestino::Nessuno;
    }
    let Some((totale, occupato)) = super::sistema::volume_e_cestino(&radice) else { return PostoCestino::Ignoto };
    let capacita = match valori.get("MaxCapacity") {
        Some(mb) => mb.saturating_mul(1024 * 1024),
        None => totale / 20,
    };
    PostoCestino::Libero(capacita.saturating_sub(occupato))
}

/// Prima di un giro: `quanti` elementi per `byte` in tutto andranno nel Cestino del disco di
/// `dove`; ci stanno davvero? Err = il motivo, per chi usa il programma. Nel dubbio no.
pub fn ci_sta_nel_cestino(dove: &Path, quanti: usize, byte: u64) -> Result<(), String> {
    if quanti == 0 {
        return Ok(());
    }
    posto_cestino(dove).basta(byte)
}

impl PostoCestino {
    /// Ci stanno altri `byte`? Err = il motivo.
    pub fn basta(self, byte: u64) -> Result<(), String> {
        match self {
            PostoCestino::Nessuno => Err(t("su questo disco il Cestino non c'è (rete, chiavetta o Cestino spento)")),
            PostoCestino::Ignoto => Err(t("non so quanto posto resta nel Cestino di questo disco")),
            PostoCestino::Libero(l) if byte > l => Err(tf(
                "il Cestino di questo disco è troppo piccolo: servono {0}, ci stanno ancora {1}",
                &[&crate::analisi::misura(byte as f64), &crate::analisi::misura(l as f64)],
            )),
            PostoCestino::Libero(_) => Ok(()),
        }
    }
}

/// Quanto pesa quello che si sta per cestinare: un file, o tutti quelli dentro una cartella.
pub(crate) fn peso(percorso: &Path) -> io::Result<u64> {
    if !percorso.is_dir() {
        return Ok(fs::metadata(percorso)?.len());
    }
    Ok(super::tutti(percorso, true, None)
        .filter_map(|f| fs::metadata(f).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .fold(0u64, u64::saturating_add))
}

/// Un percorso che il Cestino di Windows non prende (260 caratteri o piu'): Windows lo
/// cancellerebbe dopo una domanda che nessuno vede. Non ci si manda.
pub fn troppo_lungo_per_il_cestino(p: &Path) -> bool {
    if let Some(n) = crate::innesto!("cestino.lunghezza_massima", usize) {
        return testo(&assoluto(p)).encode_utf16().count() >= n;
    }
    cfg!(windows) && testo(&assoluto(p)).encode_utf16().count() >= 260
}

/// Il GUID dentro il nome del volume (`\\?\Volume{...}\` -> `{...}`).
pub(crate) fn guid_volume(volume: &str) -> String {
    match (volume.find('{'), volume.rfind('}')) {
        (Some(i), Some(j)) if i <= j => volume.get(i..=j).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// Impostazioni del Cestino di quel disco (solo lettura): spento, o troppo piccolo per
/// quello che si vuole cestinare. Nei collaudi (`ORGANIZER_CESTINO_PROVA`) il registro di Windows
/// non si legge: il cestino e' una cartella di prova.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn cestino_spento_o_piccolo(percorso: &Path, volume: &str) -> io::Result<bool> {
    let valori: Option<HashMap<String, u64>> = match crate::innesto!("sicuro.bitbucket", Option<HashMap<String, u64>>) {
        Some(finti) => finti,
        None if ambiente::variabile_piena("ORGANIZER_CESTINO_PROVA").is_some() => None,
        None => leggi_bitbucket(&guid_volume(volume)),
    };
    let Some(valori) = valori else {
        return Ok(false); // mai cambiate: Cestino acceso
    };
    if valori.get("NukeOnDelete").is_some_and(|v| *v != 0) {
        return Ok(true);
    }
    let Some(massimo) = valori.get("MaxCapacity") else {
        return Ok(false);
    };
    Ok(peso(percorso)? > massimo.saturating_mul(1024 * 1024))
}

#[cfg(windows)]
fn leggi_bitbucket(guid: &str) -> Option<HashMap<String, u64>> {
    super::sistema::valori_bitbucket(guid)
}

#[cfg(not(windows))]
fn leggi_bitbucket(_guid: &str) -> Option<HashMap<String, u64>> {
    None
}

/// Manda al Cestino di Windows; un percorso troppo lungo passa dal suo nome corto.
#[cfg(windows)]
fn cestino_windows(percorso: &str) -> io::Result<()> {
    let mut percorso = percorso.to_string();
    if percorso.encode_utf16().count() >= 259 {
        // la funzione di Windows vuole il nome corto
        let lungo = match percorso.strip_prefix(r"\\") {
            Some(resto) => format!(r"\\?\UNC\{resto}"),
            None => format!(r"\\?\{percorso}"),
        };
        if let Some(corto) = super::sistema::nome_corto(&lungo) {
            percorso = corto.replacen(r"\\?\UNC", r"\", 1);
            if let Some(resto) = percorso.strip_prefix(r"\\?\") {
                percorso = resto.to_string();
            }
        }
        if percorso.encode_utf16().count() >= 259 {
            return Err(io::Error::other(t("percorso troppo lungo per il Cestino")));
        }
    }
    super::sistema::sh_cestino(&percorso).map_err(|r| io::Error::other(tf("cestino rifiutato (codice {0})", &[&r])))
}

/// Un giro di cestino: tutto cio' che va al Cestino finche' la guardia vive finisce in UN
/// registro «cestino» (scritto quando la guardia muore, anche dopo un errore). Dalla scheda
/// Registro lo si rimette dove era. Giri annidati = un giro solo. Vale per il thread che la crea.
pub struct GiroCestino {
    esterno: bool,
    descrizione: String,
    _solo_questo_thread: PhantomData<*const ()>,
}

impl GiroCestino {
    pub fn nuovo(descrizione: &str) -> Self {
        let esterno = GIRO.with(|g| {
            let mut g = g.borrow_mut();
            if g.is_some() {
                true
            } else {
                *g = Some(Vec::new());
                false
            }
        });
        GiroCestino { esterno, descrizione: descrizione.to_string(), _solo_questo_thread: PhantomData }
    }
}

impl Drop for GiroCestino {
    fn drop(&mut self) {
        if self.esterno {
            return;
        }
        let voci = GIRO.with(|g| g.borrow_mut().take()).unwrap_or_default();
        if !voci.is_empty() {
            // il registro e' una comodita': i file sono gia' al sicuro
            let _ = scrivi_registro_cestino(&voci, &self.descrizione);
        }
    }
}

/// `with giro_cestino(descrizione): ...` di Python: esegue `lavoro` dentro un giro di cestino.
pub fn giro_cestino<T>(descrizione: &str, lavoro: impl FnOnce() -> T) -> T {
    let _giro = GiroCestino::nuovo(descrizione);
    lavoro()
}

fn giro_attivo() -> bool {
    GIRO.with(|g| g.borrow().is_some())
}

/// Scrive il registro «cestino» di un giro (`voci` = `[percorso, byte, e_cartella, dove, ora]`).
pub fn scrivi_registro_cestino(voci: &[Value], descrizione: &str) -> io::Result<PathBuf> {
    let descrizione = if descrizione.is_empty() { tf("{0} elementi", &[&voci.len()]) } else { descrizione.to_string() };
    let d = json!({
        "quando": super::registro::adesso("%Y-%m-%d %H:%M:%S"),
        "tipo": "cestino",
        "descrizione": descrizione,
        "annullato": false,
        "voci": voci,
    });
    super::registro::scrivi_nuovo("cestino", &d)
}

/// Sposta file o cartella nel Cestino. Mai la cancellazione definitiva sui file dell'utente.
/// `ORGANIZER_CESTINO_PROVA=<cartella>`: i collaudi spostano li' invece che nel Cestino vero.
/// `ripristinabile = false`: non va nel registro (il file e' stato sostituito sullo stesso percorso).
pub fn cestino(percorso: &Path, ripristinabile: bool) -> io::Result<()> {
    // `\\?\C:\…` (cosi' arrivano i percorsi risolti, per esempio dal telefono): il Cestino di Windows
    // lo rifiuta, e nel registro il ripristino non lo riconoscerebbe
    #[cfg(windows)]
    let corto = senza_prefisso(percorso);
    #[cfg(windows)]
    let percorso = corto.as_path();
    if percorso_storto(percorso) {
        return Err(io::Error::other(tf(
            "nome con punto o spazio in fondo, Windows lo confonderebbe con un altro: {0}",
            &[&percorso.display()],
        )));
    }
    let Ok(md) = fs::metadata(percorso) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, testo(percorso)));
    };
    let registra = ripristinabile && giro_attivo();
    let mut voce: Option<Vec<Value>> = if registra {
        let byte: i64 = if md.is_dir() { -1 } else { i64::try_from(md.len()).unwrap_or(i64::MAX) };
        Some(vec![json!(testo(&assoluto(percorso))), json!(byte), json!(md.is_dir()), json!("")])
    } else {
        None
    };
    cestino_interno(percorso, voce.as_mut())?;
    if let Some(mut v) = voce {
        // ora del cestino: al ripristino si sceglie la voce giusta
        v.push(json!(super::registro::ora_secondi()));
        GIRO.with(|g| {
            if let Some(l) = g.borrow_mut().as_mut() {
                l.push(Value::Array(v));
            }
        });
    }
    Ok(())
}

#[cfg(windows)]
fn senza_prefisso(p: &Path) -> PathBuf {
    let Some(resto) = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) else { return p.to_path_buf() };
    match resto.strip_prefix(r"UNC\") {
        Some(rete) => PathBuf::from(format!(r"\\{rete}")),
        // solo `X:\…`: un volume (`Volume{…}`) senza prefisso non vuol dire niente
        None if resto.as_bytes().get(1) == Some(&b':') => PathBuf::from(resto),
        None => p.to_path_buf(),
    }
}

/// La cartella che su Android fa da Cestino.
#[cfg(target_os = "android")]
pub(crate) fn cestino_android() -> PathBuf {
    ambiente::variabile_piena("ORGANIZER_CESTINO_ANDROID")
        .map_or_else(|| ambiente::casa().join(".Cestino-Organizer"), PathBuf::from)
}

fn metti_dove(voce: Option<&mut Vec<Value>>, dove: &str) {
    if let Some(v) = voce
        && let Some(x) = v.get_mut(3)
    {
        *x = json!(dove);
    }
}

fn cestino_interno(p: &Path, voce: Option<&mut Vec<Value>>) -> io::Result<()> {
    match senza_cestino_esito(p)? {
        Some(Manca::Spento) => {
            return Err(io::Error::other(t(
                "qui il Cestino non c'è (rete, chiavetta o Cestino spento): non cancello niente",
            )));
        }
        Some(Manca::Piccolo) => {
            return Err(io::Error::other(t(
                "il Cestino di questo disco è troppo piccolo per questo elemento: non cancello niente",
            )));
        }
        None => {}
    }
    if let Some(prova) = ambiente::variabile_piena("ORGANIZER_CESTINO_PROVA") {
        return sposta_nel_cestino_proprio(p, &PathBuf::from(prova), voce);
    }
    // abspath e non canonicalize: un collegamento va al Cestino lui, non il file a cui punta
    let assoluto = assoluto(p);
    #[cfg(windows)]
    {
        let _ = &voce;
        cestino_windows(&testo(&assoluto))
    }
    #[cfg(target_os = "macos")]
    {
        // si annota dove e' finito il file, cosi' il ripristino lo rimette a posto anche se il
        // Finder l'ha rinominato
        let dove = super::sistema::cestino_mac(&assoluto)
            .map_err(|codice| io::Error::other(tf("cestino rifiutato (codice {0})", &[&codice])))?;
        if let Some(d) = dove {
            metti_dove(voce, &d);
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    {
        // Android non ha un Cestino di sistema: l'app ne tiene uno suo (la cartella la da' l'app
        // con ORGANIZER_CESTINO_ANDROID, altrimenti sta nella cartella di casa)
        sposta_nel_cestino_proprio(&assoluto, &cestino_android(), voce)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let _ = &voce;
        trash::delete(&assoluto).map_err(|e| io::Error::other(e.to_string()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (&voce, &assoluto);
        Err(io::Error::other(t("cestino non disponibile: manca send2trash")))
    }
}

/// Il Cestino «proprio»: una cartella dove si sposta il file (collaudi e Android). Se si cambia
/// disco si copia e poi si toglie l'originale. `voce` riceve dove e' finito, per il ripristino.
fn sposta_nel_cestino_proprio(p: &Path, cartella: &Path, voce: Option<&mut Vec<Value>>) -> io::Result<()> {
    fs::create_dir_all(cartella)?;
    let dove = nome_libero(&cartella.join(p.file_name().unwrap_or_default()), None);
    // shutil.move: prima la rinomina, fra dischi diversi la copia
    match rinomina_esclusiva(p, &dove) {
        Ok(()) => {}
        Err(e) if tra_dischi(&e) && !p.is_dir() => sposta_file(p, &dove, false)?,
        Err(e) => return Err(e),
    }
    metti_dove(voce, &testo(&dove));
    Ok(())
}

#[cfg(all(test, windows))]
mod prove_prefisso {
    use super::*;

    #[test]
    fn il_cestino_riceve_percorsi_senza_prefisso() {
        let via = |s: &str| senza_prefisso(Path::new(s)).display().to_string();
        assert_eq!(via(r"\\?\C:\a\b.txt"), r"C:\a\b.txt");
        assert_eq!(via(r"\\?\UNC\pc\c\b.txt"), r"\\pc\c\b.txt");
        assert_eq!(via(r"C:\a"), r"C:\a");
        assert_eq!(via(r"\\?\Volume{1}\a"), r"\\?\Volume{1}\a");
    }

    /// Il Cestino vero di Windows: `cargo test -- --ignored`, lascia un file di prova nel Cestino.
    #[test]
    #[ignore = "usa il Cestino vero"]
    fn il_cestino_vero_prende_un_percorso_risolto() {
        let f = std::env::temp_dir().join("organizer_prova_cestino.txt");
        std::fs::write(&f, b"prova").unwrap();
        cestino(&std::fs::canonicalize(&f).unwrap(), false).unwrap();
        assert!(!f.exists());
    }
}
