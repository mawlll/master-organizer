// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! ANR, Apex Neural Rendering (github.com/apex-compute/ANR): una rete neurale al posto di DLSS, con un solo
//! `_nvngx.dll` e la cartella `anr` accanto al programma del gioco.
//!
//! **Non e' software libero**: il repository non ha nessuna licenza. E' l'unica eccezione alla regola «solo software
//! libero», chiesta dall'owner il 31/12/2026 e valida solo per questo. Dentro il programma non c'e' niente di suo:
//! si scarica dalla release ufficiale solo se lo si chiede. Degli script del pacchetto non se ne esegue nessuno.
//!
//! Mai provato con un gioco vero.

use std::io::{Cursor, Read};

use super::*;

pub const PAGINA: &str = "https://github.com/apex-compute/ANR";
pub const RIGA_STEAM: &str = "WINEDLLOVERRIDES=\"_nvngx=n\" %command%";
const VERSIONE: &str = "0.2.1";
const ARCHIVIO: &str = "anr-0.2.1-standalone.zip";
pub const ENTRATA: &str = "_nvngx.dll";
const CARTELLA: &str = "anr";
const INI: &str = "anr/anr.ini";
/// Dove si salva il `_nvngx.dll` che c'era (lo stesso posto del loro installatore).
const COPIA: &str = "anr/anr_backup/_nvngx.dll";
/// Il registro del loro `install.ps1`.
const DI_ALTRI: &str = "anr/anr_standalone_install.json";
const SEGNO: &str = "ANR.organizer.json";
/// Tetto di tutto quello che si estrae.
const TUTTO: u64 = 256 * 1024 * 1024;

pub(super) const SOMME: Fonte = Fonte {
    url: "https://github.com/apex-compute/ANR/releases/download/v0.2.1/SHA256SUMS.txt",
    byte: 477,
    impronta: Impronta::Sha256("0db3d6b6b39b20efe6a394b584e92102e2db2eb000750ddf134ee4a84b629b8f"),
};
pub(super) const PACCHETTO: Fonte = Fonte {
    url: "https://github.com/apex-compute/ANR/releases/download/v0.2.1/anr-0.2.1-standalone.zip",
    byte: 71_012_276,
    impronta: Impronta::Sha256("a7b4effb2011fe9cf6cd1fbf0ad2d2bcdcd138589bcf73c06d9714bc61ce60f6"),
};

// --- il registro ----------------------------------------------------------------------------------------

fn registro() -> PathBuf {
    ambiente::cartella_dati().join("giochi_anr.json")
}

fn carica() -> Esito<Vec<Registrato>> {
    let testo = match fs::read_to_string(registro()) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&testo).map_err(|_| Errore::valore(tf("L'elenco dei giochi con ANR non si legge: non lo tocco.\n{0}", &[&registro().display()])))
}

fn modifica(cambia: impl FnOnce(&mut Vec<Registrato>)) -> Esito<()> {
    let f = registro();
    condiviso::sotto_lucchetto(&f, || {
        let mut v = carica()?;
        cambia(&mut v);
        let testo = serde_json::to_string_pretty(&v).map_err(|e| Errore::valore(e.to_string()))?;
        Ok(condiviso::scrivi(&f, &testo)?)
    })?
}

/// Dove l'abbiamo messo: anche sui dischi staccati, ma non dove i file sono spariti insieme al gioco.
pub fn messi() -> Esito<Vec<Registrato>> {
    let mut v = carica()?;
    v.retain(|m| !m.cartella.is_dir() || nostro_in(&m.cartella, std::slice::from_ref(m)).is_some());
    Ok(v)
}

/// Via dal registro un gioco che non c'e' piu'.
pub fn dimentica(cartella: &Path) -> Esito<()> {
    let k = chiave(cartella);
    modifica(|v| v.retain(|x| chiave(&x.cartella) != k))
}

/// Un nome che si puo' scrivere dentro la cartella del gioco senza uscirne: pezzi veri, separati da `/`.
fn nome_sicuro(n: &str) -> bool {
    let riservato = |x: &str| {
        let base = x.split('.').next().unwrap_or_default().to_ascii_lowercase();
        matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
            || (base.len() == 4 && (base.starts_with("com") || base.starts_with("lpt")) && base.ends_with(|c: char| c.is_ascii_digit()))
    };
    n.split('/').all(|x| {
        !x.is_empty() && !x.ends_with(['.', ' ']) && !x.contains([':', '\\', '<', '>', '"', '|', '?', '*']) && !x.chars().any(char::is_control) && !riservato(x)
    })
}

/// Un nome che puo' essere fra quelli messi da noi.
fn dei_nostri(n: &str) -> bool {
    let piccolo = n.to_ascii_lowercase();
    n == ENTRATA || (nome_sicuro(n) && n.starts_with("anr/") && !piccolo.starts_with("anr/anr_backup") && piccolo != DI_ALTRI)
}

/// Il segno accanto al gioco: puo' averlo scritto chiunque, valgono solo i nomi che mettiamo noi.
fn segno(cartella: &Path) -> Option<Registrato> {
    let mut testo = String::new();
    fs::File::open(cartella.join(SEGNO)).ok()?.take(256 * 1024).read_to_string(&mut testo).ok()?;
    let mut m: Registrato = serde_json::from_str(&testo).ok()?;
    if m.programma.contains(['/', '\\', ':']) {
        m.programma.clear();
    }
    m.file.retain(|(n, _)| dei_nostri(n));
    m.cartella = cartella.to_path_buf();
    Some(m)
}

/// Quello che si e' messo in questa cartella. `None` anche se il registro ce l'ha ma dei file non c'e' piu' niente
/// (il `_nvngx.dll` da solo non basta: puo' essere quello del gioco rimesso).
fn nostro_in(cartella: &Path, messi: &[Registrato]) -> Option<Registrato> {
    let k = chiave(cartella);
    let m = match messi.iter().find(|m| chiave(&m.cartella) == k) {
        Some(m) => m.clone(),
        None => segno(cartella)?,
    };
    let c_e = |n: &str| cartella.join(n).symlink_metadata().is_ok();
    (m.file.iter().any(|(n, _)| n != ENTRATA && n != INI && c_e(n)) || (m.originale.is_some() && c_e(COPIA))).then_some(m)
}

fn in_cartella(cartella: &Path, messi: &[Registrato]) -> Messo {
    if nostro_in(cartella, messi).is_some() {
        Messo::DaQui
    } else if [DI_ALTRI, "anr/kernels", "anr/programs"].iter().any(|n| cartella.join(n).exists()) {
        Messo::DaAltri
    } else {
        Messo::No
    }
}

/// ANR accanto al programma che sta in questa cartella.
pub(super) fn messo_in(cartella: &Path) -> Messo {
    in_cartella(cartella, &carica().unwrap_or_default())
}

// --- si puo'? -------------------------------------------------------------------------------------------

/// Perche' qui ANR non si mette; `None` = si puo'. `online`: il gioco si sa che si gioca in rete.
pub fn perche_no(anticheat: &[String], online: bool, sa: &Sa) -> Option<String> {
    if ambiente::mac() {
        return Some(t("ANR qui si mette solo nei giochi per Windows, su Windows o su Linux con Proton."));
    }
    if let Some(quale) = anticheat.first().cloned().or_else(|| anticheat_intorno(sa)) {
        if sa.anr == Messo::DaQui {
            return Some(tf("Adesso questo gioco ha un anti-cheat ({0}): prima di giocare togli ANR, rischi il ban.", &[&quale]));
        }
        return Some(tf("Questo gioco ha un anti-cheat ({0}): qui non lo metto, rischieresti il ban.", &[&quale]));
    }
    let Some(programma) = &sa.programma else {
        return Some(t("Non ho trovato il programma del gioco: sceglilo tu con «Scegli il programma...»."));
    };
    let Some(cartella) = programma.parent() else { return Some(t("Questo file non è un programma per Windows.")) };
    match a_64_bit(programma) {
        Some(true) => {}
        Some(false) => return Some(t("Il gioco non è a 64 bit: ANR non funziona.")),
        None => return Some(t("Questo file non è un programma per Windows.")),
    }
    match sa.anr {
        Messo::DaQui => return Some(t("ANR c'è già.")),
        Messo::DaAltri => return Some(t("ANR c'è già, ma non l'ha messo Master Organizer: non lo tocco.")),
        Messo::No => {}
    }
    // senza una scheda NVIDIA il gioco non carica la libreria: provato su AMD, Windows e Proton
    if !super::nvidia() {
        return Some(t("ANR prende il posto del DLSS di NVIDIA: qui non vedo una scheda NVIDIA, quindi non si mette."));
    }
    if sa.messo != Messo::No {
        return Some(t("Qui c'è già OptiScaler: i due insieme non si mettono, togli prima quello."));
    }
    if online {
        return Some(t("Secondo Steam questo gioco si gioca anche online: ANR è solo per i giochi in singolo o offline, qui non lo metto."));
    }
    if !sa.dlss && !sa.dlss_g {
        return Some(t("ANR prende il posto del DLSS: in questo gioco il DLSS non si vede, quindi qui non si mette."));
    }
    if cartella.join("Engine").is_dir() {
        return Some(t("Accanto a questo programma c'è la cartella Engine: di solito è solo un lanciatore, e il gioco vero sta più sotto, in Binaries\\Win64. Sceglilo tu con «Scegli il programma...»."));
    }
    None
}

/// Un programma aperto che sta in questa cartella (il gioco).
fn gioco_aperto(cartella: &Path) -> Esito<()> {
    let qui = PathBuf::from(chiave(cartella));
    if crate::giochi::tempo::percorsi_aperti().iter().any(|p| PathBuf::from(chiave(p)).starts_with(&qui)) {
        return Err(Errore::valore(t("Il gioco è aperto: chiudilo e riprova.")));
    }
    Ok(())
}

// --- il pacchetto ---------------------------------------------------------------------------------------

fn deposito() -> PathBuf {
    ambiente::cartella_dati().join("ANR").join(VERSIONE).join(ARCHIVIO)
}

/// Quanto si scarica la prima volta, in byte.
pub fn da_scaricare() -> u64 {
    if deposito().is_file() { 0 } else { (PACCHETTO.byte + SOMME.byte) as u64 }
}

fn e_giusto(f: &Fonte, dati: &[u8]) -> bool {
    match crate::innesto!("giochi.impronte", HashMap<&'static str, String>) {
        Some(finte) => finte.get(f.url) == Some(&sha256(dati)),
        None => f.impronta.e_di(dati),
    }
}

/// L'archivio, preso dal deposito o scaricato e confrontato anche con `SHA256SUMS.txt` della stessa release.
fn archivio(ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<Vec<u8>> {
    if let Some(dati) = fs::read(deposito()).ok().filter(|d| e_giusto(&PACCHETTO, d)) {
        return Ok(dati);
    }
    let somme = String::from_utf8(scarica(&SOMME, ferma, &|_, _| {})?).unwrap_or_default();
    let scritta = somme.lines().find_map(|r| {
        let (impronta, nome) = r.trim().split_once(char::is_whitespace)?;
        (nome.trim_start().trim_start_matches('*') == ARCHIVIO).then(|| impronta.to_ascii_lowercase())
    });
    let dati = scarica(&PACCHETTO, ferma, av)?;
    if scritta.as_deref() != Some(sha256(&dati).as_str()) {
        return Err(Errore::valore(t("il file scaricato non corrisponde all'impronta: non installato")));
    }
    if let Some(d) = deposito().parent() {
        fs::create_dir_all(d)?;
    }
    fs::write(deposito(), &dati)?;
    Ok(dati)
}

/// I file di `game/`, coi nomi che avranno accanto al gioco, per primo quello che accende tutto. Un percorso che
/// uscirebbe dalla cartella, un collegamento, un doppione o troppa roba: l'archivio intero non vale.
fn spacchetta(dati: &[u8], ferma: &Ferma) -> Esito<Vec<(String, Vec<u8>)>> {
    let rotto = || Errore::valore(t("archivio non valido"));
    let mut z = zip::ZipArchive::new(Cursor::new(dati)).map_err(|_| rotto())?;
    if z.len() > 512 {
        return Err(rotto());
    }
    let mut fuori: Vec<(String, Vec<u8>)> = Vec::new();
    let mut tutto = 0;
    for i in 0..z.len() {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        let mut voce = z.by_index(i).map_err(|_| rotto())?;
        let percorso = voce.name().map(|n| n.replace('\\', "/")).map_err(|_| rotto())?;
        let pulito = percorso.strip_suffix('/').unwrap_or(&percorso);
        let collegamento = voce.is_symlink() || voce.unix_mode().is_some_and(|m| !matches!(m & 0o170_000, 0 | 0o100_000 | 0o040_000));
        if collegamento || !nome_sicuro(pulito) {
            return Err(rotto());
        }
        let Some(n) = percorso.strip_prefix("game/").filter(|_| voce.is_file()) else { continue };
        if !dei_nostri(n) || fuori.iter().any(|(x, _)| x.eq_ignore_ascii_case(n)) {
            return Err(rotto());
        }
        let mut b = Vec::new();
        (&mut voce).take(TETTO + 1).read_to_end(&mut b).map_err(|_| rotto())?;
        tutto += b.len() as u64;
        if b.len() as u64 > TETTO || tutto > TUTTO {
            return Err(rotto());
        }
        fuori.push((n.to_string(), b));
    }
    if ![ENTRATA, INI].iter().all(|n| fuori.iter().any(|(x, _)| x == n)) {
        return Err(rotto());
    }
    fuori.sort_by_key(|(n, _)| n != ENTRATA);
    Ok(fuori)
}

#[cfg(any(test, feature = "prova"))]
pub(super) fn nel_deposito(zip: &[u8]) -> HashMap<&'static str, String> {
    let fatto = deposito().parent().map(fs::create_dir_all).map(|_| fs::write(deposito(), zip));
    assert!(matches!(fatto, Some(Ok(()))), "archivio finto non scritto: {fatto:?}");
    [(PACCHETTO.url, sha256(zip))].into()
}

// --- mettere e togliere ---------------------------------------------------------------------------------

/// Fra la cartella del gioco e il file, nessun collegamento e nessun file al posto di una cartella.
fn strada_vera(cartella: &Path, n: &str) -> bool {
    Path::new(n).ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).all(|a| match cartella.join(a).symlink_metadata() {
        Ok(m) => m.is_dir() && !m.file_type().is_symlink(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    })
}

/// L'impronta di un file vero; `None` se non c'e'.
fn impronta_di(p: &Path) -> std::io::Result<Option<String>> {
    match p.symlink_metadata() {
        Ok(m) if !m.is_file() => Ok(Some(String::new())),
        Ok(_) => Ok(Some(sha256(&fs::read(p)?))),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Mette ANR accanto al programma del gioco. Un `_nvngx.dll` che c'era si salva prima; `anr.ini` se c'e' resta.
/// Se qualcosa va storto si torna come prima.
pub fn metti(g: &Gioco, sa: &Sa, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<()> {
    let online = g.online.is_some_and(crate::giochi::online::Gioca::online);
    let Some((programma, cartella)) = sa.programma.as_deref().and_then(|p| Some((p, p.parent()?.to_path_buf()))) else {
        return Err(Errore::valore(perche_no(&g.anticheat, online, sa).unwrap_or_default()));
    };
    // si riguarda adesso: l'elenco puo' essere di ieri
    let adesso = Sa { messo: super::messo_in(&cartella, &super::carica()?), anr: in_cartella(&cartella, &carica()?), ..sa.clone() };
    if let Some(no) = perche_no(&anticheat_di_adesso(g, ferma), online, &adesso) {
        return Err(Errore::valore(no));
    }
    let del_gioco = sa.sua.as_deref().filter(|d| !sa.indovinata && cartella.starts_with(d)).unwrap_or(&cartella);
    gioco_aperto(del_gioco)?;
    let mut pezzi = spacchetta(&archivio(ferma, av)?, ferma)?;
    gioco_aperto(del_gioco)?; // scaricare dura: intanto puo' essere partito
    if cartella.join(INI).symlink_metadata().is_ok() {
        pezzi.retain(|(n, _)| n != INI); // le impostazioni di chi gioca restano le sue
    }
    let gia = |n: &String| Errore::valore(tf("Accanto al gioco c'è già un {0} di un altro programma (per esempio ReShade): non lo sostituisco.", &[n]));
    let occupato = pezzi.iter().map(|(n, _)| n.as_str()).chain([COPIA, INI]).find(|n| !strada_vera(&cartella, n) || (*n != ENTRATA && *n != INI && cartella.join(n).symlink_metadata().is_ok()));
    if let Some(n) = occupato {
        return Err(gia(&n.to_string()));
    }
    let entrata = cartella.join(ENTRATA);
    let prima = match entrata.symlink_metadata() {
        Ok(m) if m.is_file() => Some(fs::read(&entrata)?),
        Ok(_) => return Err(gia(&ENTRATA.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let m = Registrato {
        nome: g.nome.clone(),
        cartella: cartella.clone(),
        programma: nome(programma),
        versione: VERSIONE.to_string(),
        file: pezzi.iter().map(|(n, d)| (n.clone(), sha256(d))).collect(),
        con_cartella: false,
        originale: prima.as_deref().map(sha256),
    };
    let k = chiave(&cartella);
    let testo = serde_json::to_string_pretty(&m).map_err(|e| Errore::valore(e.to_string()))?;
    // prima si scrive cosa si mette: interrotti a meta', «togli» sa cosa togliere
    modifica(|v| {
        v.retain(|x| chiave(&x.cartella) != k);
        v.push(m.clone());
    })?;
    let scritti = (|| -> std::io::Result<()> {
        let _ = fs::remove_file(cartella.join(SEGNO));
        crea(&cartella.join(SEGNO), testo.as_bytes())?;
        if let Some(dati) = &prima {
            let copia = cartella.join(COPIA);
            fs::create_dir_all(cartella.join(COPIA).parent().unwrap_or(&cartella))?;
            crea(&copia, dati)?;
            if Some(sha256(&fs::read(&copia)?)) != m.originale {
                return Err(std::io::Error::other(COPIA));
            }
        }
        for (n, dati) in pezzi.iter().rev() {
            let p = cartella.join(n);
            fs::create_dir_all(p.parent().unwrap_or(&cartella))?;
            if n == ENTRATA && prima.is_some() {
                // l'unico che si sostituisce: intero da parte, poi al suo posto
                let da_parte = a_meta(&p);
                fs::write(&da_parte, dati)?;
                fs::rename(&da_parte, &p)?;
            } else {
                crea(&p, dati)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = scritti {
        if cartella.is_dir() && leva(&m).is_ok() {
            modifica(|v| v.retain(|x| chiave(&x.cartella) != k))?;
        }
        return Err(Errore::valore(tf("Non riesco a scrivere nella cartella del gioco: {0}. Se il gioco è aperto chiudilo; se sta in una cartella protetta, avvia Master Organizer come amministratore.", &[&e])));
    }
    Ok(())
}

/// Toglie i file messi e rimette l'originale. Ritorna quello che resta perche' non e' (piu') nostro. Se la copia
/// dell'originale non e' piu' quella, non tocca niente.
fn leva(m: &Registrato) -> std::io::Result<Vec<PathBuf>> {
    let c = &m.cartella;
    let entrata = c.join(ENTRATA);
    let messa = m.file.iter().find(|(n, _)| n == ENTRATA).map(|(_, x)| x.clone());
    let adesso = impronta_di(&entrata)?;
    let _ = fs::remove_file(a_meta(&entrata));
    let mut rimasti = Vec::new();
    let copia = c.join(COPIA);
    let salvata = if strada_vera(c, COPIA) { impronta_di(&copia)? } else { None };
    let _ = fs::remove_file(a_meta(&copia));
    if let Some(originale) = &m.originale {
        if adesso.as_ref() == Some(originale) {
            // gia' il suo (interrotti prima di sostituirlo, o il gioco l'ha rimesso)
            if salvata.as_ref() == Some(originale) {
                fs::remove_file(&copia)?;
            }
        } else if adesso.is_none() || adesso == messa {
            if salvata.as_ref() != Some(originale) {
                return Err(std::io::Error::other(tf("La copia dell'originale non è più quella, non tocco niente: {0}", &[&copia.display()])));
            }
            fs::rename(&copia, &entrata)?;
        } else {
            rimasti.push(entrata);
        }
    } else if adesso.is_some() {
        if adesso == messa {
            fs::remove_file(&entrata)?;
        } else {
            rimasti.push(entrata);
        }
    }
    for (n, impronta) in m.file.iter().filter(|(n, _)| n != ENTRATA && strada_vera(c, n)) {
        let p = c.join(n);
        let _ = fs::remove_file(a_meta(&p));
        if impronta_di(&p)?.as_ref() == Some(impronta) {
            fs::remove_file(&p)?;
        }
    }
    let dentro = c.join(CARTELLA);
    if dentro.symlink_metadata().is_ok_and(|x| x.is_dir() && !x.file_type().is_symlink()) {
        // i suoi registri
        for v in fs::read_dir(&dentro)?.flatten() {
            let n = v.file_name().to_string_lossy().to_lowercase();
            if n.starts_with("anr-") && n.ends_with(".log") && v.file_type().is_ok_and(|x| x.is_file()) {
                fs::remove_file(v.path())?;
            }
        }
        // le cartelle rimaste vuote, dalle piu' fonde
        let mut cartelle: Vec<PathBuf> = m.file.iter().map(|(n, _)| n.as_str()).chain([COPIA]).flat_map(|n| Path::new(n).ancestors().skip(1)).filter(|a| !a.as_os_str().is_empty()).map(|a| c.join(a)).collect();
        cartelle.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for d in cartelle {
            let _ = fs::remove_dir(d);
        }
        for passo in crate::sicuro::cammina(&dentro, false, None) {
            rimasti.extend(passo.file.iter().map(|f| passo.cartella.join(f)));
        }
    }
    let _ = fs::remove_file(a_meta(&c.join(SEGNO)));
    match fs::remove_file(c.join(SEGNO)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(rimasti),
    }
}

/// Toglie ANR dalla cartella di un gioco.
pub fn togli(cartella: &Path) -> Esito<Vec<PathBuf>> {
    let k = chiave(cartella);
    let messi = carica()?;
    if !cartella.is_dir() {
        return Err(Errore::valore(tf("La cartella del gioco non c'è: se il disco è staccato, ricollegalo e riprova.\n{0}", &[&cartella.display()])));
    }
    let Some(m) = messi.iter().find(|m| chiave(&m.cartella) == k).cloned().or_else(|| segno(cartella)) else {
        if in_cartella(cartella, &messi) == Messo::No {
            return Ok(Vec::new());
        }
        return Err(Errore::valore(t("ANR c'è già, ma non l'ha messo Master Organizer: non lo tocco.")));
    };
    gioco_aperto(cartella)?;
    let prima = fs::read_to_string(cartella.join(SEGNO))
        .ok()
        .and_then(|x| serde_json::from_str::<Registrato>(&x).ok())
        .map(|x| x.cartella)
        .filter(|d| !d.is_dir())
        .map(|d| chiave(&d));
    let rimasti = leva(&m).map_err(|e| Errore::valore(tf("Non riesco a togliere tutto: {0}. Chiudi il gioco e riprova.", &[&e])))?;
    modifica(|v| v.retain(|x| Some(chiave(&x.cartella)) != prima && chiave(&x.cartella) != k))?;
    Ok(rimasti)
}

#[cfg(test)]
#[path = "upscaler_anr_prove.rs"]
mod prove;
