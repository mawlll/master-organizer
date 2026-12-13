// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Pianificazione (`core/pianifica.py`): controlli ricorrenti (Utilita' di pianificazione su
//! Windows, timer systemd utente su Linux, agente launchd su macOS). Il giro pianificato NON agisce
//! mai: lancia il comando in anteprima e salva il risultato in `anteprime/<id>.json`. Per agire si
//! apre la finestra, si rifa' l'anteprima e si conferma. Per questo i comandi accettati sono solo
//! di lettura e qualunque opzione che agisce (--applica, --automatico, --copia-in-*) e' rifiutata
//! sia quando si salva sia quando si esegue.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ambiente::{self, Sistema, cartella_dati};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::processo;

#[cfg(test)]
mod prove;

/// comando -> sottocomandi ammessi (`None` = nessun sottocomando)
pub const AMMESSI: [(&str, Option<&[&str]>); 12] = [
    ("duplicati", Some(&["cartelle", "confronto", "contenuto", "ebook", "foto", "nome"])),
    ("integrita", None),
    ("analisi", None),
    ("spazio", None),
    ("confronta", None),
    ("impronte", Some(&["verifica"])),
    ("archivi", None),
    ("immagini", None),
    ("nomi", None),
    ("rapporto", None),
    ("scadenze", None),
    ("dischi", None),
];
pub const VIETATE: [&str; 6] = ["--applica", "--automatico", "--copia-in-a", "--copia-in-b", "--solo", "--csv"];

static ORA: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^([01]\d|2[0-3]):([0-5]\d)$").ok());
static ID_OK: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[a-f0-9]{8}$").ok());

fn ora_buona(ora: &str) -> bool {
    ORA.as_ref().is_some_and(|r| r.is_match(ora))
}

fn id_buono(id: &str) -> bool {
    ID_OK.as_ref().is_some_and(|r| r.is_match(id))
}

/// Una pianificazione salvata (stessi campi, nello stesso ordine, del JSON di Python).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub nome: String,
    pub ora: String,
    pub comando: Vec<String>,
}

/// La registrazione nel sistema, finta nei collaudi: (crea, togli).
pub type CreaFinto = Arc<dyn Fn(&Job) -> Esito<()> + Send + Sync>;
pub type TogliFinto = Arc<dyn Fn(&str) + Send + Sync>;
/// Il programma da lanciare domani, finto nei collaudi.
pub type AvvioFinto = Vec<String>;

fn file() -> PathBuf {
    cartella_dati().join("schedules.json")
}

/// Una voce scritta a mano o rovinata (senza nome, ora o comando) non entra: chi la usa non deve
/// inciampare in un campo che manca.
fn voce_buona(j: &Value) -> bool {
    let Value::Object(o) = j else { return false };
    let id = o.get("id").map(|v| match v {
        Value::String(s) => s.clone(),
        altro => altro.to_string(),
    });
    id.is_some_and(|i| id_buono(&i))
        && o.get("nome").is_some_and(Value::is_string)
        && o.get("ora").and_then(Value::as_str).is_some_and(ora_buona)
        && o.get("comando").and_then(Value::as_array).is_some_and(|c| !c.is_empty() && c.iter().all(Value::is_string))
}

pub fn carica() -> Vec<Job> {
    let Ok(testo) = fs::read_to_string(file()) else { return Vec::new() };
    let Ok(Value::Array(voci)) = serde_json::from_str::<Value>(&testo) else { return Vec::new() };
    voci.into_iter().filter(voce_buona).filter_map(|v| serde_json::from_value(v).ok()).collect()
}

/// `json.dumps(x, ensure_ascii=False, indent=1)` scritto con un file provvisorio e `os.replace`.
fn scrivi_json<T: Serialize>(f: &Path, x: &T) -> Esito<()> {
    let mut testo = Vec::new();
    let formato = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut s = serde_json::Serializer::with_formatter(&mut testo, formato);
    x.serialize(&mut s).map_err(io::Error::other)?;
    if let Some(cartella) = f.parent() {
        fs::create_dir_all(cartella)?;
    }
    let tmp = f.with_extension("tmp");
    fs::write(&tmp, testo)?;
    // os.replace: sovrascrivere il vecchio file e' proprio quello che serve
    fs::rename(&tmp, f)?;
    Ok(())
}

fn salva(jobs: &[Job]) -> Esito<()> {
    scrivi_json(&file(), &jobs)
}

/// Errore se il comando non e' di sola lettura o non e' ammesso.
pub fn controlla_comando<S: AsRef<str>>(cmd: &[S]) -> Esito<()> {
    let Some(primo) = cmd.first().map(AsRef::as_ref) else {
        return Err(Errore::valore(t("comando vuoto")));
    };
    let Some((_, ammessi)) = AMMESSI.iter().find(|(c, _)| *c == primo) else {
        return Err(Errore::valore(tf("comando non pianificabile: {0}", &[&primo])));
    };
    if let Some(ammessi) = ammessi {
        let secondo = cmd.get(1).map(AsRef::as_ref);
        if !secondo.is_some_and(|s| ammessi.contains(&s)) {
            return Err(Errore::valore(tf("serve uno fra: {0}", &[&ammessi.join(", ")])));
        }
    }
    for a in cmd.iter().map(AsRef::as_ref) {
        let nome = a.split('=').next().unwrap_or(a);
        // anche le abbreviazioni («--appl») e «--json» che cambierebbe l'uscita salvata
        if a.starts_with("--")
            && (VIETATE.contains(&nome) || VIETATE.iter().any(|v| v.starts_with(nome)) || nome.starts_with("--json"))
        {
            return Err(Errore::valore(tf("la pianificazione non agisce da sola: {0} non è ammesso", &[&a])));
        }
    }
    Ok(())
}

/// Come lanciare questo programma: l'exe. Dentro un AppImage l'exe sta in una cartella montata che
/// sparisce alla chiusura: il file da lanciare domani e' l'AppImage stesso (variabile APPIMAGE).
pub fn avvio_exe() -> Vec<String> {
    if let Some(finto) = crate::innesto!("pianifica.avvio", AvvioFinto) {
        return finto;
    }
    if let Some(immagine) = ambiente::variabile_piena("APPIMAGE")
        && Path::new(&immagine).is_file()
    {
        return vec![immagine];
    }
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "organizer".to_string());
    vec![exe]
}

// --- registrazione nel sistema (separata: i collaudi non toccano mai il sistema vero) ------------

/// Windows. Task giornaliero alle HH:MM, nell'account dell'utente.
pub fn comando_schtasks(job: &Job, exe: &[String]) -> Vec<String> {
    let mut tr: Vec<String> = exe.iter().map(|x| format!("\"{x}\"")).collect();
    tr.push(format!("giro {}", job.id));
    [
        "schtasks",
        "/Create",
        "/TN",
        &format!("Organizer\\{}", job.id),
        "/TR",
        &tr.join(" "),
        "/SC",
        "DAILY",
        "/ST",
        &job.ora,
        "/F",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Linux: (service, timer) di systemd utente.
pub fn testo_unita_systemd(job: &Job, exe: &[String]) -> (String, String) {
    // virgolette doppie con \ e " protetti: un apostrofo nel percorso (/home/dell'orto) non rompe l'unita'
    let avvio: Vec<String> =
        exe.iter().map(|x| format!("\"{}\"", x.replace('\\', "\\\\").replace('"', "\\\""))).collect();
    let avvio = format!("{} giro {}", avvio.join(" ").replace('%', "%%").replace('$', "$$"), job.id);
    let servizio = format!("[Unit]\nDescription=Organizer: {}\n\n[Service]\nType=oneshot\nExecStart={avvio}\n", job.id);
    let timer = format!(
        "[Unit]\nDescription=Organizer: {}\n\n[Timer]\nOnCalendar=*-*-* {}:00\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n",
        job.id, job.ora
    );
    (servizio, timer)
}

pub fn etichetta_launchd(job_id: &str) -> String {
    format!("space.multiutility.organizer.{job_id}")
}

fn xml(testo: &str) -> String {
    testo.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// macOS: agente launchd dell'utente, ogni giorno alle HH:MM. Come `plistlib.dumps` (chiavi in
/// ordine, caratteri speciali protetti); gli argomenti passano uno per uno, senza shell.
pub fn testo_plist_launchd(job: &Job, exe: &[String]) -> String {
    let (ora, minuti) = job.ora.split_once(':').unwrap_or(("0", "0"));
    let ora: u32 = ora.parse().unwrap_or(0);
    let minuti: u32 = minuti.parse().unwrap_or(0);
    let mut argomenti: Vec<String> = exe.to_vec();
    argomenti.extend(["giro".to_string(), job.id.clone()]);
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    s.push_str(&format!("\t<key>Label</key>\n\t<string>{}</string>\n", xml(&etichetta_launchd(&job.id))));
    s.push_str("\t<key>ProcessType</key>\n\t<string>Background</string>\n");
    s.push_str("\t<key>ProgramArguments</key>\n\t<array>\n");
    for a in &argomenti {
        s.push_str(&format!("\t\t<string>{}</string>\n", xml(a)));
    }
    s.push_str("\t</array>\n");
    s.push_str(&format!(
        "\t<key>StartCalendarInterval</key>\n\t<dict>\n\t\t<key>Hour</key>\n\t\t<integer>{ora}</integer>\n\t\t<key>Minute</key>\n\t\t<integer>{minuti}</integer>\n\t</dict>\n"
    ));
    s.push_str("</dict>\n</plist>\n");
    s
}

/// Dove launchd cerca gli agenti dell'utente (finta nei collaudi con la casa di prova).
fn agenti_dir() -> PathBuf {
    ambiente::casa().join("Library").join("LaunchAgents")
}

fn unita_dir() -> PathBuf {
    let base = ambiente::variabile_piena("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| ambiente::casa().join(".config"));
    base.join("systemd").join("user")
}

fn uid() -> u32 {
    if let Some(finto) = crate::innesto!("pianifica.uid", u32) {
        return finto;
    }
    uid_vero()
}

#[cfg(unix)]
fn uid_vero() -> u32 {
    // SAFETY: getuid non ha argomenti, non tocca memoria e non puo' fallire.
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn uid_vero() -> u32 {
    0
}

fn lancia(comando: &[String]) -> io::Result<processo::Uscita> {
    processo::esegui_con(
        comando,
        &processo::Opzioni { attesa: Some(std::time::Duration::from_secs(60)), ..Default::default() },
    )
}

fn comando(pezzi: &[&str]) -> Vec<String> {
    pezzi.iter().map(|s| s.to_string()).collect()
}

/// Il messaggio d'errore di un comando di sistema: stderr, o stdout, o il codice.
fn spiega(u: &processo::Uscita) -> String {
    let testo = if !u.err.trim().is_empty() {
        u.err.clone()
    } else if !u.out.trim().is_empty() {
        u.out.clone()
    } else {
        u.codice.map_or_else(|| "?".to_string(), |c| c.to_string())
    };
    testo.trim().to_string()
}

fn esegui_o_errore(cmd: &[String], prefisso: &str) -> Esito<()> {
    let u = lancia(cmd).map_err(|e| Errore::Io(io::Error::new(e.kind(), format!("{}{e}", t(prefisso)))))?;
    if !u.riuscito() {
        return Err(Errore::Io(io::Error::other(format!("{}{}", t(prefisso), spiega(&u)))));
    }
    Ok(())
}

pub fn sistema_crea(job: &Job) -> Esito<()> {
    if let Some(finto) = crate::innesto!("pianifica.crea", CreaFinto) {
        return finto(job);
    }
    let exe = avvio_exe();
    match ambiente::sistema() {
        Sistema::Mac => {
            let d = agenti_dir();
            fs::create_dir_all(&d)?;
            let f = d.join(format!("{}.plist", etichetta_launchd(&job.id)));
            fs::write(&f, testo_plist_launchd(job, &exe))?;
            let cmd = comando(&["launchctl", "bootstrap", &format!("gui/{}", uid()), &f.display().to_string()]);
            let esito = esegui_o_errore(&cmd, "launchd: ");
            if esito.is_err() {
                let _ = fs::remove_file(&f);
            }
            esito
        }
        Sistema::Windows => esegui_o_errore(&comando_schtasks(job, &exe), "Utilità di pianificazione: "),
        Sistema::Linux => {
            if processo::trova("systemctl").is_none() {
                return Err(Errore::Io(io::Error::other(format!(
                    "{}{}»",
                    t("systemd non c'è su questo sistema: pianifica con cron lanciando «organizer giro "),
                    job.id
                ))));
            }
            let (servizio, timer) = testo_unita_systemd(job, &exe);
            let d = unita_dir();
            fs::create_dir_all(&d)?;
            fs::write(d.join(format!("organizer-{}.service", job.id)), servizio)?;
            fs::write(d.join(format!("organizer-{}.timer", job.id)), timer)?;
            esegui_o_errore(&comando(&["systemctl", "--user", "daemon-reload"]), "systemd: ")?;
            let unita = format!("organizer-{}.timer", job.id);
            esegui_o_errore(&comando(&["systemctl", "--user", "enable", "--now", &unita]), "systemd: ")
        }
    }
}

pub fn sistema_togli(job_id: &str) {
    if let Some(finto) = crate::innesto!("pianifica.togli", TogliFinto) {
        finto(job_id);
        return;
    }
    match ambiente::sistema() {
        Sistema::Mac => {
            let _ =
                lancia(&comando(&["launchctl", "bootout", &format!("gui/{}/{}", uid(), etichetta_launchd(job_id))]));
            let _ = fs::remove_file(agenti_dir().join(format!("{}.plist", etichetta_launchd(job_id))));
        }
        Sistema::Windows => {
            let _ = lancia(&comando(&["schtasks", "/Delete", "/TN", &format!("Organizer\\{job_id}"), "/F"]));
        }
        Sistema::Linux => {
            let systemctl = processo::trova("systemctl").is_some();
            if systemctl {
                let unita = format!("organizer-{job_id}.timer");
                let _ = lancia(&comando(&["systemctl", "--user", "disable", "--now", &unita]));
            }
            for est in ["service", "timer"] {
                let _ = fs::remove_file(unita_dir().join(format!("organizer-{job_id}.{est}")));
            }
            if systemctl {
                let _ = lancia(&comando(&["systemctl", "--user", "daemon-reload"]));
            }
        }
    }
}

// --- elenco --------------------------------------------------------------------------------------

/// 8 cifre esadecimali a caso (`uuid4().hex[:8]`), da quelle del sistema.
fn nuovo_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut h = RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.write_u32(std::process::id());
    format!("{:08x}", h.finish() & 0xffff_ffff)
}

pub fn aggiungi<S: AsRef<str>>(nome: &str, ora: &str, cmd: &[S]) -> Esito<Job> {
    controlla_comando(cmd)?;
    if !ora_buona(ora) {
        return Err(Errore::valore(t("l'ora è nella forma HH:MM (24 ore)")));
    }
    let cmd: Vec<String> = cmd.iter().map(|s| s.as_ref().to_string()).collect();
    let nome = if nome.is_empty() { cmd.join(" ") } else { nome.to_string() };
    let nome: String = nome.chars().take(80).collect::<String>().trim().to_string();
    let job = Job { id: nuovo_id(), nome, ora: ora.to_string(), comando: cmd };
    sistema_crea(&job)?; // prima il sistema: se fallisce, niente a meta'
    let mut jobs = carica();
    jobs.push(job.clone());
    salva(&jobs)?;
    Ok(job)
}

pub fn togli(job_id: &str) -> Esito<bool> {
    if !id_buono(job_id) {
        return Err(Errore::valore(t("identificativo non valido")));
    }
    let jobs = carica();
    let resto: Vec<Job> = jobs.iter().filter(|j| j.id != job_id).cloned().collect();
    sistema_togli(job_id);
    salva(&resto)?;
    let _ = fs::remove_file(anteprime().join(format!("{job_id}.json")));
    Ok(resto.len() != jobs.len())
}

fn anteprime() -> PathBuf {
    let d = cartella_dati().join("previews");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn ultimo(job_id: &str) -> Option<Map<String, Value>> {
    if !id_buono(job_id) {
        return None;
    }
    let testo = fs::read_to_string(anteprime().join(format!("{job_id}.json"))).ok()?;
    match serde_json::from_str::<Value>(&testo).ok()? {
        Value::Object(d) => Some(d),
        _ => None,
    }
}

/// La riga di comando come la lancia il giro: argomenti, uscita, errori; restituisce il codice.
pub type EseguiCli = dyn Fn(&[String], &mut dyn Write, &mut dyn Write) -> i32;

/// La riga di comando vera, senza avanzamento e senza Ctrl+C.
pub fn esegui_cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    crate::cli::esegui_con(argv, out, err, &Ferma::nuovo(), false)
}

/// Gli ultimi `n` caratteri (`testo[-n:]`).
fn coda(testo: &str, n: usize) -> String {
    let quanti = testo.chars().count();
    testo.chars().skip(quanti.saturating_sub(n)).collect()
}

/// Esegue UNA volta il comando salvato, solo in anteprima, e ne salva il risultato.
pub fn giro(job_id: &str, esegui: &EseguiCli) -> Esito<Map<String, Value>> {
    let Some(job) = carica().into_iter().find(|j| j.id == job_id) else {
        return Err(Errore::valore(tf("pianificazione sconosciuta: {0}", &[&job_id])));
    };
    controlla_comando(&job.comando)?; // riletto dal disco: ricontrollato
    let mut argv = vec!["--json".to_string()];
    argv.extend(job.comando.iter().cloned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let codice = esegui(&argv, &mut out, &mut err);
    let out = String::from_utf8_lossy(&out).into_owned();
    let err = String::from_utf8_lossy(&err).into_owned();
    let risultato = serde_json::from_str::<Value>(&out).unwrap_or_else(|_| json!({"testo": coda(&out, 4000)}));
    let mut d = Map::new();
    d.insert("id".into(), json!(job_id));
    d.insert("nome".into(), json!(job.nome));
    d.insert("quando".into(), json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()));
    d.insert("codice".into(), json!(codice));
    d.insert("errori".into(), json!(coda(&err, 2000)));
    d.insert("risultato".into(), risultato);
    scrivi_json(&anteprime().join(format!("{job_id}.json")), &d)?;
    Ok(d)
}

/// `str(valore)` di Python.
fn come_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(altro) => altro.to_string(),
    }
}

fn lunghezza(v: Option<&Value>) -> usize {
    match v {
        Some(Value::Array(a)) => a.len(),
        Some(Value::Object(o)) => o.len(),
        Some(Value::String(s)) => s.chars().count(),
        _ => 0,
    }
}

/// Una riga leggibile dell'ultimo giro.
pub fn riassunto(d: Option<&Map<String, Value>>) -> String {
    let Some(d) = d.filter(|d| !d.is_empty()) else { return t("mai eseguita") };
    let vuoto = Map::new();
    let r = match d.get("risultato") {
        Some(Value::Object(r)) => r,
        _ => &vuoto,
    };
    let num = |k: &str| r.get(k).map_or_else(|| "0".to_string(), |v| come_str(Some(v)));
    let parte = if r.contains_key("gruppi_n") {
        tf("{0} gruppi, {1} byte da liberare", &[&num("gruppi_n"), &num("byte_da_liberare")])
    } else if r.contains_key("rovinati") {
        tf(
            "{0} controllati, {1} rovinati, {2} mancanti",
            &[&num("controllati"), &lunghezza(r.get("rovinati")), &lunghezza(r.get("mancanti"))],
        )
    } else if let Some(Value::String(s)) = r.get("in_breve") {
        s.clone()
    } else if r.contains_key("rotti") {
        tf("{0} file rotti", &[&lunghezza(r.get("rotti"))])
    } else if r.contains_key("byte") {
        tf("{0} file, {1} byte", &[&num("file"), &num("byte")])
    } else if r.contains_key("uguali") {
        tf(
            "{0} uguali, {1} solo in A, {2} solo in B",
            &[&num("uguali"), &lunghezza(r.get("solo_a")), &lunghezza(r.get("solo_b"))],
        )
    } else {
        t("fatto")
    };
    let codice = d.get("codice");
    let coda = if codice.and_then(Value::as_i64) == Some(0) {
        String::new()
    } else {
        format!(" (codice {})", come_str(codice))
    };
    format!("{}: {parte}{coda}", come_str(d.get("quando")))
}
