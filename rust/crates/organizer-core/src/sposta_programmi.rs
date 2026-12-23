// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Spostare un programma su un altro disco senza reinstallarlo (solo Windows): i file vanno sul
//! disco scelto e al vecchio percorso resta un collegamento di cartella (giunzione), cosi' registro,
//! collegamenti e aggiornamenti continuano a trovarlo dove era.
//!
//! Prudenza prima di tutto. Si propongono SOLO i programmi installati per il proprio utente (sotto
//! le cartelle dati dell'utente), senza servizi, driver, collegamenti interni o file cifrati, e mai
//! quelli di un elenco di categorie delicate (Windows, driver, antivirus, VPN, anti-cheat,
//! sincronizzazione cloud...). La copia si controlla file per file (SHA-256); l'originale non si
//! cancella: va nel Cestino. Qualunque intoppo rimette tutto com'era.

mod sistema;
#[cfg(feature = "giochi")]
pub(crate) use sistema::{disco_adatto, piu_nomi};

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{ambiente, t, tf};

/// Il nome della copia tenuta da parte mentre si sposta (e, alla fine, mandata nel Cestino).
const DA_PARTE: &str = ".organizer-prima";
/// Il nome della copia che torna indietro.
const IN_ARRIVO: &str = ".organizer-torna";
/// La cartella sul disco di destinazione.
pub const CARTELLA_DESTINAZIONE: &str = "Programmi spostati";

/// Parole (nel nome, nell'editore o nel percorso) dei programmi che non si spostano mai: pezzi di
/// Windows, driver, sicurezza, VPN, anti-cheat, sincronizzazione, navigatori, casseforti di password.
const DELICATI: &[&str] = &[
    "microsoft", "windows", "nvidia", "advanced micro devices", "amd software", "intel", "realtek", "driver",
    "antivirus", "defender", "kaspersky", "avast", "avira", "bitdefender", "eset", "norton", "mcafee",
    "malwarebytes", "sophos", "vpn", "wireguard", "tailscale", "anticheat", "anti-cheat", "battleye",
    "docker", "steam", "epic games", "onedrive", "dropbox", "google drive", "nextcloud", "organizer",
    "virtualbox", "chrome", "chromium", "firefox", "mozilla", "brave", "opera software", "vivaldi",
    "thunderbird", "syncthing", "megasync", "mega limited", "synology", "pcloud", "keepass", "bitwarden",
    "1password", "lastpass", "dashlane", "password",
];

/// Un programma che si puo' spostare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidato {
    pub nome: String,
    pub cartella: PathBuf,
    pub byte: u64,
}

/// Un programma gia' spostato (dal registro di Organizer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spostato {
    pub nome: String,
    pub origine: PathBuf,
    pub destinazione: PathBuf,
    pub byte: u64,
}

/// Un programma registrato in Windows: nome, editore, cartella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registrato {
    pub nome: String,
    pub editore: String,
    pub cartella: PathBuf,
}

fn delicato(nome: &str, editore: &str, cartella: &Path) -> bool {
    let tutto = format!("{nome}\n{editore}\n{}", cartella.display()).to_lowercase();
    DELICATI.iter().any(|p| tutto.contains(p))
}

/// Le radici delle installazioni per utente.
fn radici() -> Vec<PathBuf> {
    ["LOCALAPPDATA", "APPDATA"].iter().filter_map(|v| ambiente::variabile_piena(v).map(PathBuf::from)).collect()
}

fn minuscolo(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

/// La cartella di un programma: dentro una radice utente, non la radice ne' un contenitore.
pub fn al_suo_posto(cartella: &Path, radici: &[PathBuf]) -> bool {
    if cartella.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let c = minuscolo(cartella);
    radici.iter().any(|r| {
        let Ok(resto) = c.strip_prefix(minuscolo(r)) else { return false };
        let pezzi: Vec<String> = resto.components().map(|x| x.as_os_str().to_string_lossy().into_owned()).collect();
        match pezzi.first().map(String::as_str) {
            None | Some("temp" | "packages" | "microsoft") => false,
            Some("programs") => pezzi.len() >= 2,
            _ => true,
        }
    })
}

#[cfg(windows)]
fn attributi(m: &fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes()
}

#[cfg(not(windows))]
fn attributi(_m: &fs::Metadata) -> u32 {
    0
}

/// Collegamento simbolico o giunzione.
fn collegamento(m: &fs::Metadata) -> bool {
    m.file_type().is_symlink() || attributi(m) & 0x400 != 0
}

/// Un file o una cartella che fa dire di no: un aggiornatore che agisce da solo, il profilo di un
/// navigatore, un driver.
fn nome_vietato(p: &Path, cartella: bool) -> bool {
    let nome = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if cartella {
        return nome == "user data";
    }
    match nome.rsplit_once('.') {
        Some((_, "sys")) => true,
        Some((base, "exe")) => base.contains("updat") || base == "squirrel",
        _ => false,
    }
}

/// Quanto pesa una cartella che si puo' spostare; `None` = dentro c'e' qualcosa che non si tocca
/// (collegamenti anche fisici, driver, aggiornatori, file cifrati, permessi messi apposta), non c'e'
/// nessun programma, o non si legge tutta.
pub fn peso_se_spostabile(cartella: &Path) -> Option<u64> {
    let m = fs::symlink_metadata(cartella).ok()?;
    if !m.is_dir() || collegamento(&m) || sistema::permessi_propri(cartella).ok()? {
        return None;
    }
    let mut totale = 0u64;
    let mut programma = false;
    let mut da_vedere = vec![cartella.to_path_buf()];
    while let Some(d) = da_vedere.pop() {
        for voce in fs::read_dir(d).ok()? {
            let p = voce.ok()?.path();
            let m = fs::symlink_metadata(&p).ok()?;
            // 0x4000 = cifrato (EFS): sul disco nuovo potrebbe non riaprirsi
            if collegamento(&m)
                || attributi(&m) & 0x4000 != 0
                || nome_vietato(&p, m.is_dir())
                || sistema::permessi_propri(&p).ok()?
            {
                return None;
            }
            if m.is_dir() {
                da_vedere.push(p);
                continue;
            }
            if sistema::piu_nomi(&p).ok()? {
                return None;
            }
            programma |= p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            totale = totale.saturating_add(m.len());
        }
    }
    programma.then_some(totale)
}

#[cfg(windows)]
fn registrati() -> Vec<Registrato> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const RAMO: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut out = Vec::new();
    for radice in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Ok(k) = RegKey::predef(radice).open_subkey(RAMO) else { continue };
        for chiave in k.enum_keys().flatten() {
            let Ok(voce) = k.open_subkey(chiave) else { continue };
            let testo = |n: &str| voce.get_value::<String, _>(n).unwrap_or_default().trim().to_string();
            let nome = testo("DisplayName");
            let cartella = testo("InstallLocation");
            let cartella = cartella.trim_matches('"').trim_end_matches('\\');
            if !nome.is_empty() && !cartella.is_empty() {
                out.push(Registrato { nome, editore: testo("Publisher"), cartella: PathBuf::from(cartella) });
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn registrati() -> Vec<Registrato> {
    Vec::new()
}

/// I comandi dei servizi di Windows, in minuscolo: un programma che ne ha uno non si sposta.
#[cfg(windows)]
fn servizi() -> Vec<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services") else {
        return Vec::new();
    };
    k.enum_keys()
        .flatten()
        .filter_map(|n| k.open_subkey(n).ok()?.get_value::<String, _>("ImagePath").ok())
        .map(|s| s.to_lowercase())
        .collect()
}

#[cfg(not(windows))]
fn servizi() -> Vec<String> {
    Vec::new()
}

/// Un programma di quella cartella e' in esecuzione.
pub(crate) fn in_uso(cartella: &Path) -> bool {
    let dentro = minuscolo(cartella);
    // se i processi non si leggono, decide la rinomina della cartella (riesce solo se niente e' aperto)
    let Ok(mut s) = sysinfo::System::new() else { return false };
    s.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    s.processes().values().any(|p| p.exe().is_some_and(|e| minuscolo(e).starts_with(&dentro)))
}

/// I programmi registrati da controllare (finti nei collaudi).
pub type RegistratiFinti = Vec<Registrato>;

fn elenco_registrati() -> Vec<Registrato> {
    crate::innesto!("sposta_programmi.registrati", RegistratiFinti).unwrap_or_else(registrati)
}

/// Tutti i controlli su un programma; il suo peso se si puo' spostare.
fn adatto(r: &Registrato, elenco: &[Registrato], radici: &[PathBuf], servizi: &[String]) -> Option<u64> {
    let mia = minuscolo(&r.cartella);
    let percorso = mia.to_string_lossy().into_owned();
    // una cartella che contiene un altro programma e' del produttore, non del programma
    let contiene_altri = elenco.iter().map(|x| minuscolo(&x.cartella)).any(|x| x != mia && x.starts_with(&mia));
    if delicato(&r.nome, &r.editore, &r.cartella)
        || !al_suo_posto(&r.cartella, radici)
        || servizi.iter().any(|s| s.contains(&percorso))
        || contiene_altri
    {
        return None;
    }
    peso_se_spostabile(&r.cartella)
}

/// Cerca i programmi che si possono spostare senza rischi.
pub fn cerca(fermato: &dyn Fn() -> bool, avanza: &dyn Fn(usize, usize)) -> Vec<Candidato> {
    let elenco = elenco_registrati();
    let radici = radici();
    let servizi = servizi();
    let mut out: Vec<Candidato> = Vec::new();
    for (i, r) in elenco.iter().enumerate() {
        if fermato() {
            break;
        }
        avanza(i, elenco.len());
        if out.iter().any(|c| minuscolo(&c.cartella) == minuscolo(&r.cartella)) {
            continue;
        }
        if let Some(byte) = adatto(r, &elenco, &radici, &servizi) {
            out.push(Candidato { nome: r.nome.clone(), cartella: r.cartella.clone(), byte });
        }
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.byte));
    out
}

// ---- il registro di Organizer ----------------------------------------------------------------

fn file_registro() -> PathBuf {
    ambiente::cartella_dati().join("programmi_spostati.json")
}

/// Il registro; vuoto solo se non c'e' ancora. Illeggibile = errore: riscriverlo vuoto farebbe
/// dimenticare i programmi gia' spostati.
fn leggi_registro() -> io::Result<Vec<Value>> {
    match fs::read_to_string(file_registro()) {
        Ok(testo) => Ok(serde_json::from_str(&testo)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn registro_rotto(e: &io::Error) -> String {
    tf("Il registro degli spostamenti è illeggibile ({0}): non tocco niente.", &[e])
}

fn scrivi_registro(voci: &[Value]) -> io::Result<()> {
    let f = file_registro();
    if let Some(d) = f.parent() {
        fs::create_dir_all(d)?;
    }
    let parziale = f.with_extension("json.nuovo");
    let mut nuovo = fs::File::create(&parziale)?;
    nuovo.write_all(&serde_json::to_vec_pretty(voci)?)?;
    nuovo.sync_all()?;
    drop(nuovo);
    fs::rename(parziale, f)
}

/// Un solo Organizer per volta lavora sugli spostamenti; il blocco si lascia chiudendo il file.
fn blocco() -> Result<fs::File, String> {
    let f = file_registro().with_extension("blocco");
    if let Some(d) = f.parent() {
        fs::create_dir_all(d).map_err(|e| errore(&e))?;
    }
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(f).map_err(|e| errore(&e))?;
    file.try_lock().map_err(|_| t("Un altro Organizer sta spostando un programma: aspetta che finisca."))?;
    Ok(file)
}

fn voce(s: &Spostato, fase: &str) -> Value {
    json!({"nome": s.nome, "origine": s.origine, "destinazione": s.destinazione, "byte": s.byte, "fase": fase})
}

fn da_voce(v: &Value) -> Option<(Spostato, String)> {
    let testo = |k: &str| v.get(k).and_then(Value::as_str);
    let s = Spostato {
        nome: testo("nome")?.to_string(),
        origine: PathBuf::from(testo("origine")?),
        destinazione: PathBuf::from(testo("destinazione")?),
        byte: v.get("byte").and_then(Value::as_u64).unwrap_or(0),
    };
    Some((s, testo("fase")?.to_string()))
}

/// Scrive (o toglie, con `fase` vuota) la voce del programma che stava in `origine`.
fn annota(s: &Spostato, fase: &str) -> io::Result<()> {
    let mut voci = leggi_registro()?;
    voci.retain(|v| da_voce(v).is_none_or(|(x, _)| x.origine != s.origine));
    if !fase.is_empty() {
        voci.push(voce(s, fase));
    }
    scrivi_registro(&voci)
}

fn accanto(p: &Path, coda: &str) -> PathBuf {
    let mut n = p.as_os_str().to_os_string();
    n.push(coda);
    PathBuf::from(n)
}

fn e_collegamento(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| collegamento(&m))
}

/// C'e' qualcosa a quel percorso, anche un collegamento che non porta da nessuna parte.
fn presente(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Una voce del registro di cui ci si puo' fidare: l'origine e' una cartella dell'utente e la
/// destinazione e' quella che avremmo scelto noi. Un registro manomesso non fa toccare altro.
fn voce_valida(s: &Spostato) -> bool {
    al_suo_posto(&s.origine, &radici())
        && s.destinazione.file_name() == s.origine.file_name()
        && s.destinazione.parent().is_some_and(|p| {
            p.file_name().is_some_and(|n| n == CARTELLA_DESTINAZIONE) && !e_collegamento(p)
        })
        && !e_collegamento(&s.destinazione)
}

/// `origine` e' il nostro collegamento e porta proprio li'.
fn punta_a(origine: &Path, destinazione: &Path) -> bool {
    e_collegamento(origine)
        && matches!((fs::canonicalize(origine), fs::canonicalize(destinazione)), (Ok(a), Ok(b)) if a == b)
}

fn togli_cartella_nostra(p: &Path) {
    if presente(p) && !e_collegamento(p) {
        let _ = fs::remove_dir_all(p);
    }
}

/// Uno spostamento interrotto da `origine` alla destinazione (corrente andata via).
fn ripara_andata(s: &Spostato) -> Option<String> {
    let da_parte = accanto(&s.origine, DA_PARTE);
    if punta_a(&s.origine, &s.destinazione) {
        let _ = annota(s, "fatto");
    } else if da_parte.is_dir() {
        if e_collegamento(&s.origine) {
            let _ = togli_collegamento(&s.origine);
        } else if presente(&s.origine) && fs::remove_dir(&s.origine).is_err() {
            // qualcuno ha ricreato la cartella e ci ha scritto: decide l'utente
            return Some(tf(
                "Spostamento interrotto da sistemare a mano: l'originale è in {0}, al suo posto c'è {1}.",
                &[&da_parte.display(), &s.origine.display()],
            ));
        }
        togli_cartella_nostra(&s.destinazione);
        if fs::rename(&da_parte, &s.origine).is_ok() {
            let _ = annota(s, "");
        }
    } else if s.origine.exists() {
        let _ = annota(s, "");
    }
    None
}

/// Un «Rimetti dov'era» interrotto: con la copia non finita si torna spostati, con la copia
/// finita e controllata si completa.
fn ripara_ritorno(s: &Spostato, copia_finita: bool) {
    let arrivo = accanto(&s.origine, IN_ARRIVO);
    let vecchia = accanto(&s.destinazione, DA_PARTE);
    // la copia si installa solo se lo scambio e' davvero a meta': con la destinazione al suo posto
    // il ritorno era stato annullato, e la copia puo' essere rimasta cancellata a meta'
    let a_meta = !presente(&s.origine) || (e_collegamento(&s.origine) && !presente(&s.destinazione));
    if copia_finita && arrivo.is_dir() && a_meta {
        if e_collegamento(&s.origine) && togli_collegamento(&s.origine).is_err() {
            return;
        }
        if fs::rename(&arrivo, &s.origine).is_ok() {
            let _ = annota(s, "");
        }
        return;
    }
    if s.origine.is_dir() && !e_collegamento(&s.origine) {
        let _ = annota(s, "");
        return;
    }
    if vecchia.is_dir() && !presente(&s.destinazione) {
        let _ = fs::rename(&vecchia, &s.destinazione);
    }
    if punta_a(&s.origine, &s.destinazione) {
        togli_cartella_nostra(&arrivo);
        let _ = annota(s, "fatto");
    }
}

/// Rimette in ordine gli spostamenti interrotti. Cancella soltanto copie parziali fatte da noi,
/// e solo se l'originale e' intero. Da' indietro quello che l'utente deve sapere.
pub fn ripara() -> Vec<String> {
    let voci = match leggi_registro() {
        Ok(v) if v.iter().filter_map(da_voce).all(|(_, f)| f == "fatto") => return Vec::new(),
        Ok(v) => v,
        Err(e) => return vec![registro_rotto(&e)],
    };
    let Ok(_blocco) = blocco() else { return Vec::new() };
    // riletto col blocco preso: un altro Organizer puo' aver finito nel frattempo
    let voci = leggi_registro().unwrap_or(voci);
    let mut avvisi = Vec::new();
    for (s, fase) in voci.iter().filter_map(da_voce).filter(|(s, _)| voce_valida(s)) {
        match fase.as_str() {
            "in_corso" => avvisi.extend(ripara_andata(&s)),
            "torna_copia" => ripara_ritorno(&s, false),
            "torna_scambio" => ripara_ritorno(&s, true),
            _ => {}
        }
    }
    avvisi
}

/// I programmi spostati che al vecchio posto hanno ancora il collegamento.
pub fn spostati() -> Vec<Spostato> {
    leggi_registro()
        .unwrap_or_default()
        .iter()
        .filter_map(da_voce)
        .filter(|(s, fase)| fase == "fatto" && voce_valida(s) && punta_a(&s.origine, &s.destinazione))
        .map(|(s, _)| s)
        .collect()
}

// ---- dischi ----------------------------------------------------------------------------------

fn lettera(p: &Path) -> Option<u8> {
    match p.components().next()? {
        Component::Prefix(x) => match x.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => Some(d.to_ascii_uppercase()),
            _ => None,
        },
        _ => None,
    }
}

/// I dischi (lettere) su cui si puo' spostare un programma: non quello di sistema.
pub fn dischi() -> Vec<String> {
    if let Some(finti) = crate::innesto!("sposta_programmi.dischi", Vec<String>) {
        return finti;
    }
    let di_sistema = radici().first().and_then(|r| lettera(r));
    (b'A'..=b'Z')
        .filter(|l| Some(*l) != di_sistema && sistema::disco_adatto(*l))
        .map(|l| format!("{}:\\", l as char))
        .collect()
}

// ---- collegamenti ----------------------------------------------------------------------------

/// Toglie il collegamento, non quello a cui punta.
fn togli_collegamento(p: &Path) -> io::Result<()> {
    if !e_collegamento(p) {
        return Err(io::Error::other("non e' un collegamento"));
    }
    fs::remove_dir(p).or_else(|_| fs::remove_file(p))
}

// ---- copiare e controllare -------------------------------------------------------------------

fn impronta(p: &Path) -> io::Result<[u8; 32]> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(buf.get(..n).unwrap_or_default());
    }
}

/// Il file scritto davvero sul disco, non solo nella memoria del sistema.
fn sul_disco(p: &Path) -> io::Result<()> {
    let permessi = fs::metadata(p)?.permissions();
    let solo_lettura = permessi.readonly();
    if solo_lettura {
        let mut scrivibile = permessi.clone();
        #[allow(clippy::permissions_set_readonly_false)]
        scrivibile.set_readonly(false);
        fs::set_permissions(p, scrivibile)?;
    }
    let esito = fs::OpenOptions::new().write(true).open(p).and_then(|f| f.sync_all());
    if solo_lettura {
        fs::set_permissions(p, permessi)?;
    }
    esito
}

/// Copia il contenuto di `da` dentro `a` (cartella nostra, appena creata) e rilegge ogni file.
fn copia_controllata(da: &Path, a: &Path, fermato: &dyn Fn() -> bool, fatti: &mut u64, av: &dyn Fn(u64)) -> io::Result<()> {
    for voce in fs::read_dir(da)? {
        let p = voce?.path();
        if fermato() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "fermato"));
        }
        let Some(nome) = p.file_name() else { continue };
        let la = a.join(nome);
        let m = fs::symlink_metadata(&p)?;
        // due nomi che differiscono solo per le maiuscole si sovrascriverebbero
        if collegamento(&m) || presente(&la) {
            return Err(io::Error::other(format!("{}: collegamento o nome doppio", p.display())));
        }
        if m.is_dir() {
            fs::create_dir(&la)?;
            copia_controllata(&p, &la, fermato, fatti, av)?;
            continue;
        }
        fs::copy(&p, &la)?;
        sul_disco(&la)?;
        if impronta(&p)? != impronta(&la)? {
            return Err(io::Error::other(format!("{}: copia diversa", p.display())));
        }
        *fatti = fatti.saturating_add(m.len());
        av(*fatti);
    }
    Ok(())
}

fn chiudi_il_programma() -> String {
    t("Il programma è aperto o un suo file è in uso: chiudilo (anche dall'area di notifica) e riprova.")
}

fn errore(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::Interrupted { t("fermato dall'utente") } else { e.to_string() }
}

/// Com'e' finito uno spostamento: `cestinato` = la copia vecchia e' nel Cestino; se no resta in `resto`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Esito {
    pub cestinato: bool,
    pub resto: PathBuf,
}

/// Il Cestino la tiene di sicuro: acceso, non vietato, e la cartella e' piccola rispetto al disco
/// (piu' grande di cosi' Windows potrebbe cancellarla per sempre).
fn cestino_sicuro(p: &Path, byte: u64) -> bool {
    !crate::sicuro::senza_cestino(p)
        && !sistema::cestino_vietato()
        && sistema::spazio(p.parent().unwrap_or(p)).is_some_and(|(_, totale)| byte <= totale / 50)
}

/// La copia vecchia nel Cestino; se non ci puo' andare resta dov'e' (mai cancellata per sempre).
fn nel_cestino(p: &Path, byte: u64) -> Esito {
    let cestinato = cestino_sicuro(p, byte) && crate::sicuro::cestino(p, true).is_ok() && !p.exists();
    Esito { cestinato, resto: p.to_path_buf() }
}

fn abbastanza(disco: &Path, byte: u64) -> Result<(), String> {
    let libero = crate::innesto!("sposta_programmi.libero", u64).or_else(|| sistema::spazio(disco).map(|(l, _)| l));
    if libero.is_none_or(|l| l < byte.saturating_add(byte / 10).saturating_add(100 * 1024 * 1024)) {
        return Err(t("Sul disco scelto non c'è abbastanza spazio."));
    }
    Ok(())
}

fn occupata(p: &Path) -> Result<(), String> {
    if presente(p) {
        return Err(tf("C'è già una cartella in {0}: spostala o rinominala e riprova.", &[&p.display()]));
    }
    Ok(())
}

/// Sposta un programma sul disco `disco` («D:\»).
pub fn sposta(c: &Candidato, disco: &Path, fermato: &dyn Fn() -> bool, avanza: &dyn Fn(u64)) -> Result<Esito, String> {
    let _blocco = blocco()?;
    leggi_registro().map_err(|e| registro_rotto(&e))?;
    let no = || t("Questo programma non si può spostare in sicurezza.");
    // i controlli si rifanno adesso: fra la ricerca e il clic le cose possono essere cambiate
    let elenco = elenco_registrati();
    let editore = elenco.iter().find(|r| r.cartella == c.cartella).map(|r| r.editore.clone()).unwrap_or_default();
    let r = Registrato { nome: c.nome.clone(), editore, cartella: c.cartella.clone() };
    let byte = adatto(&r, &elenco, &radici(), &servizi()).ok_or_else(no)?;
    if in_uso(&c.cartella) {
        return Err(chiudi_il_programma());
    }
    abbastanza(disco, byte)?;
    let nome = c.cartella.file_name().ok_or_else(no)?;
    let base = disco.join(CARTELLA_DESTINAZIONE);
    let destinazione = base.join(nome);
    let da_parte = accanto(&c.cartella, DA_PARTE);
    occupata(&destinazione)?;
    occupata(&da_parte)?;
    fs::create_dir_all(&base).map_err(|e| errore(&e))?;
    if e_collegamento(&base) {
        return Err(no());
    }
    let s = Spostato { nome: c.nome.clone(), origine: c.cartella.clone(), destinazione: destinazione.clone(), byte };
    annota(&s, "in_corso").map_err(|e| errore(&e))?;
    // rinominare la cartella riesce solo se niente dentro e' aperto
    if fs::rename(&c.cartella, &da_parte).is_err() {
        let _ = annota(&s, "");
        return Err(chiudi_il_programma());
    }
    let mut creata = false;
    let fatto = (|| {
        fs::create_dir(&destinazione)?;
        creata = true;
        sistema::stessi_permessi(&da_parte, &destinazione)?;
        let mut fatti = 0;
        copia_controllata(&da_parte, &destinazione, fermato, &mut fatti, avanza)?;
        sistema::giunzione(&c.cartella, &destinazione)?;
        if !punta_a(&c.cartella, &destinazione) || fs::read_dir(&c.cartella)?.next().is_none() {
            return Err(io::Error::other("collegamento non funzionante"));
        }
        annota(&s, "fatto")
    })();
    if let Err(e) = fatto {
        // si torna com'era: via il collegamento e la copia nuova, l'originale riprende il suo nome
        if e_collegamento(&c.cartella) {
            let _ = togli_collegamento(&c.cartella);
        }
        if creata && !e_collegamento(&c.cartella) {
            togli_cartella_nostra(&destinazione);
        }
        if fs::rename(&da_parte, &c.cartella).is_ok() {
            let _ = annota(&s, "");
        }
        return Err(errore(&e));
    }
    Ok(nel_cestino(&da_parte, byte))
}

/// Rimette un programma spostato al suo posto di prima.
pub fn rimetti(s: &Spostato, fermato: &dyn Fn() -> bool, avanza: &dyn Fn(u64)) -> Result<Esito, String> {
    let _blocco = blocco()?;
    leggi_registro().map_err(|e| registro_rotto(&e))?;
    if !voce_valida(s) || !punta_a(&s.origine, &s.destinazione) || !s.destinazione.is_dir() {
        return Err(t("Il collegamento non c'è più: non tocco niente."));
    }
    if in_uso(&s.origine) || in_uso(&s.destinazione) {
        return Err(chiudi_il_programma());
    }
    let arrivo = accanto(&s.origine, IN_ARRIVO);
    let vecchia = accanto(&s.destinazione, DA_PARTE);
    occupata(&arrivo)?;
    occupata(&vecchia)?;
    abbastanza(s.origine.parent().unwrap_or(&s.origine), s.byte)?;
    annota(s, "torna_copia").map_err(|e| errore(&e))?;
    // da qui il programma non puo' piu' partire ne' scrivere: la copia parte da una cartella ferma
    if fs::rename(&s.destinazione, &vecchia).is_err() {
        let _ = annota(s, "fatto");
        return Err(chiudi_il_programma());
    }
    let mut fatti = 0;
    let mut creata = false;
    let copiato = (|| {
        fs::create_dir(&arrivo)?;
        creata = true;
        copia_controllata(&vecchia, &arrivo, fermato, &mut fatti, avanza)?;
        annota(s, "torna_scambio")?;
        togli_collegamento(&s.origine)
    })();
    if let Err(e) = copiato {
        // «torna_copia» prima di cancellare: interrotta qui, la copia a meta' si butta e basta
        if fs::rename(&vecchia, &s.destinazione).is_ok() && annota(s, "torna_copia").is_ok() {
            if creata {
                togli_cartella_nostra(&arrivo);
            }
            let _ = annota(s, "fatto");
        }
        return Err(errore(&e));
    }
    if let Err(e) = fs::rename(&arrivo, &s.origine) {
        if fs::rename(&vecchia, &s.destinazione).is_ok()
            && sistema::giunzione(&s.origine, &s.destinazione).is_ok()
            && annota(s, "torna_copia").is_ok()
        {
            togli_cartella_nostra(&arrivo);
            let _ = annota(s, "fatto");
        }
        return Err(errore(&e));
    }
    let _ = annota(s, "");
    Ok(nel_cestino(&vecchia, fatti))
}

#[cfg(test)]
#[path = "prove_sposta_programmi.rs"]
mod prove;
