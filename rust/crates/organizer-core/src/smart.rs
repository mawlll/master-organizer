// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Salute dei dischi: quello che ogni disco dice di se' (SMART), con un giudizio semplice. Solo
//! lettura: nessuna prova sul disco, nessuna scrittura.
//!
//! - Windows: PowerShell (`Get-PhysicalDisk`), senza installare niente. Temperatura, usura e ore
//!   le dice solo all'amministratore: il pulsante apposta le chiede con il permesso di Windows.
//! - Linux e Mac: `smartctl` (smartmontools, installabile da qui). Su Linux vuole root: il
//!   pulsante passa da `pkexec`.
//!
//! I numeri di serie non si leggono: non servono e finirebbero nelle schermate.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::base::{Errore, Esito};
use crate::esterni::Esterno;
use crate::lingua::{t, tf};
use crate::processo::con_permesso;
use crate::{ambiente, processo};

/// smartmontools: `smartctl`, serve su Linux e Mac.
pub static SMARTMONTOOLS: Esterno = Esterno {
    nome: "smartmontools",
    id_winget: "smartmontools.smartmontools",
    brew: "smartmontools",
    apt: "smartmontools",
    pacman: "smartmontools",
    rpm: "smartmontools",
};

/// Quanto sta bene un disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Giudizio {
    Buono,
    #[default]
    NonSiSa,
    Attenzione,
    Pericolo,
}

pub mod eventi;
pub mod ioctl;

/// I dischi peggiorati da quando li si e' guardati l'ultima volta: giudizio piu' grave, errori in
/// piu' o usura arrivata al 90%. `memoria` tiene l'ultimo stato visto (anche dei dischi staccati).
/// Al primo giro contano solo quelli gia' da tenere d'occhio. `avvisa` manda gli avvisi: se non
/// ci riesce lo stato non si salva, e al giro dopo si riprova.
pub fn peggiorati(dischi: &[Disco], memoria: &std::path::Path, avvisa: impl FnOnce(&[String]) -> bool) -> Vec<String> {
    let mut visti: serde_json::Map<String, Value> =
        std::fs::read_to_string(memoria).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut avvisi = Vec::new();
    let mut uguali: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for d in dischi {
        let (g, motivi) = d.giudizio();
        // due dischi dello stesso modello (niente numeri di serie): si contano in ordine
        let mut chiave = format!("{} {}", d.nome, d.byte);
        let volte = uguali.entry(chiave.clone()).or_default();
        *volte += 1;
        if *volte > 1 {
            chiave = format!("{chiave} #{volte}");
        }
        let prima = visti.get(&chiave);
        let numero = |k: &str| prima.and_then(|p| p.get(k)).and_then(Value::as_i64);
        let grave = g as i64;
        let peggio = (g >= Giudizio::Attenzione && grave > numero("giudizio").unwrap_or(0))
            || d.errori.is_some_and(|e| numero("errori").is_some_and(|p| i64::try_from(e).unwrap_or(i64::MAX) > p))
            || d.usura.is_some_and(|u| u >= 90 && numero("usura").unwrap_or(0) < 90);
        if peggio {
            avvisi.push(format!("{}: {}", d.nome, motivi.join("; ")));
        }
        // un dato che stavolta manca (senza permessi) non cancella quello di prima
        let nuovo = serde_json::json!({
            "giudizio": grave,
            "errori": d.errori.and_then(|e| i64::try_from(e).ok()).or(numero("errori")),
            "usura": d.usura.or(numero("usura")),
        });
        visti.insert(chiave, nuovo);
    }
    if avvisi.is_empty() || avvisa(&avvisi) {
        if let Some(cartella) = memoria.parent() {
            let _ = std::fs::create_dir_all(cartella);
        }
        let _ = std::fs::write(memoria, Value::Object(visti).to_string());
    }
    avvisi
}

/// Un disco fisico.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Disco {
    pub nome: String,
    /// SSD, HDD o vuoto
    pub tipo: String,
    pub byte: u64,
    /// il disco stesso dice se sta bene; `None` = non l'ha detto
    pub sano: Option<bool>,
    pub gradi: Option<i64>,
    /// usura in percento (0 = nuovo, 100 = vita prevista finita)
    pub usura: Option<i64>,
    pub ore: Option<u64>,
    /// settori riallocati, in attesa o non correggibili; errori di lettura non corretti
    pub errori: Option<u64>,
    /// cosa ha scritto il sistema (o visto Organizer) nelle ultime ore
    #[serde(default, skip)]
    pub segnali: Vec<eventi::Segnale>,
}

impl Disco {
    /// Il disco sta dando errori veri, qualunque cosa dicano SMART e Windows.
    pub fn in_errore(&self) -> bool {
        self.segnali.iter().any(|s| s.genere.peso(s.volte) == Some(Giudizio::Pericolo))
    }

    /// Il giudizio e i motivi, pronti da mostrare.
    pub fn giudizio(&self) -> (Giudizio, Vec<String>) {
        let mut g = if self.sano == Some(true) { Giudizio::Buono } else { Giudizio::NonSiSa };
        let mut motivi = Vec::new();
        let mut sale = |a: Giudizio, m: String| {
            g = g.max(a);
            motivi.push(m);
        };
        for s in &self.segnali {
            if let Some(peso) = s.genere.peso(s.volte) {
                sale(peso, s.genere.testo(s.volte));
            }
        }
        if self.sano == Some(false) {
            sale(Giudizio::Pericolo, t("il disco stesso dice che sta per rompersi: copia subito i dati altrove"));
        }
        match self.errori {
            Some(n) if n >= 50 => sale(Giudizio::Pericolo, tf("{0} settori rovinati o errori non corretti", &[&n])),
            Some(n) if n > 0 => sale(Giudizio::Attenzione, tf("{0} settori rovinati o errori non corretti", &[&n])),
            _ => {}
        }
        match self.usura {
            Some(n) if n >= 100 => sale(Giudizio::Pericolo, tf("vita prevista finita (usura {0}%)", &[&n])),
            Some(n) if n >= 80 => sale(Giudizio::Attenzione, tf("usura {0}%: pensa a un disco nuovo", &[&n])),
            _ => {}
        }
        // gli SSD NVMe lavorano bene fino a 70 gradi, i dischi meccanici fino a 55
        let limite = if self.tipo == "HDD" { 55 } else { 70 };
        if let Some(n) = self.gradi.filter(|n| *n >= limite) {
            sale(Giudizio::Attenzione, tf("troppo caldo: {0} °C", &[&n]));
        }
        (g, motivi)
    }
}

/// Serve un programma da installare per leggere i dischi su questo sistema?
pub fn manca_smartctl() -> bool {
    !ambiente::windows() && smartctl().is_none()
}

/// Su Windows i dischi USB si leggono solo con `smartctl` (e il permesso): manca? Lo si consiglia.
pub fn consigliato_smartctl() -> bool {
    ambiente::windows() && smartctl_windows().is_none()
}

pub fn smartctl() -> Option<std::path::PathBuf> {
    processo::trova_o_sistema("smartctl")
}

/// I dischi. `amministratore` = chiedi il permesso al sistema (finestra di Windows o di polkit)
/// per avere anche temperatura, usura e ore.
pub fn leggi(amministratore: bool) -> Esito<Vec<Disco>> {
    if let Some(finti) = crate::innesto!("smart.leggi", Vec<Disco>) {
        return Ok(finti);
    }
    let dischi = if ambiente::windows() { windows(amministratore) } else { unix(amministratore) }?;
    if amministratore {
        salva_ultima_lettura(&dischi);
    }
    Ok(dischi)
}

// --- l'ultima lettura completa ---------------------------------------------------------------------

/// L'ultima lettura fatta con il permesso di amministratore: il telefono (che quel permesso non ce
/// l'ha) la mostra con la sua data per i dischi che da soli non dicono tutto, come quelli USB.
#[derive(Serialize, Deserialize)]
struct UltimaLettura {
    /// secondi dal 1970
    quando: u64,
    dischi: Vec<Disco>,
}

fn file_ultima_lettura() -> std::path::PathBuf {
    ambiente::cartella_dati().join("dischi_completi.json")
}

fn salva_ultima_lettura(dischi: &[Disco]) {
    if dischi.is_empty() {
        return;
    }
    let quando = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let Ok(testo) = serde_json::to_vec(&UltimaLettura { quando, dischi: dischi.to_vec() }) else { return };
    let file = file_ultima_lettura();
    if let Some(cartella) = file.parent() {
        let _ = std::fs::create_dir_all(cartella);
    }
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, testo).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Ai dischi letti senza permessi toglie i buchi con l'ultima lettura completa (stesso nome e stessa
/// dimensione). Per ognuno dice anche da quando e' il dato preso di la' (`None` = letto adesso).
pub fn con_ultima_lettura(dischi: Vec<Disco>) -> Vec<(Disco, Option<u64>)> {
    let ultima: Option<UltimaLettura> =
        std::fs::read(file_ultima_lettura()).ok().and_then(|b| serde_json::from_slice(&b).ok());
    dischi
        .into_iter()
        .map(|mut d| {
            let Some(u) = &ultima else { return (d, None) };
            let Some(vecchio) = u.dischi.iter().find(|x| x.nome == d.nome && x.byte == d.byte) else { return (d, None) };
            let prima = d.clone();
            d.gradi = d.gradi.or(vecchio.gradi);
            d.usura = d.usura.or(vecchio.usura);
            d.ore = d.ore.or(vecchio.ore);
            d.errori = d.errori.or(vecchio.errori);
            d.sano = d.sano.or(vecchio.sano);
            if d.tipo.is_empty() {
                d.tipo = vecchio.tipo.clone();
            }
            let preso = d != prima;
            (d, preso.then_some(u.quando))
        })
        .collect()
}

// --- Windows -------------------------------------------------------------------------------------

/// Un oggetto JSON per disco. Niente numeri di serie.
const COMANDO: &str = "$ErrorActionPreference='SilentlyContinue'; \
$d=@(Get-PhysicalDisk | ForEach-Object { $c=$_ | Get-StorageReliabilityCounter; \
[pscustomobject]@{numero=$_.DeviceId; nome=$_.FriendlyName; tipo=[string]$_.MediaType; byte=[uint64]$_.Size; stato=[string]$_.HealthStatus; \
gradi=$c.Temperature; usura=$c.Wear; ore=$c.PowerOnHours; errori=$c.ReadErrorsUncorrected} }); ConvertTo-Json -InputObject $d -Compress";

/// `smartctl` per Windows, da far girare come amministratore: solo quello nella cartella dei
/// programmi (scrivibile solo da un amministratore), mai uno trovato nel PATH.
pub fn smartctl_windows() -> Option<std::path::PathBuf> {
    if let Some(finto) = crate::innesto!("smart.windows", String) {
        return Some(std::path::PathBuf::from(finto));
    }
    ["ProgramFiles", "ProgramW6432"]
        .iter()
        .filter_map(|v| ambiente::variabile_piena(v))
        .map(|c| std::path::PathBuf::from(c).join("smartmontools").join("bin").join("smartctl.exe"))
        .find(|p| p.is_file())
}

/// Come `COMANDO`, e in piu' chiede a `smartctl` di ogni disco (anche dietro un ponte USB): e' l'unico
/// modo di sapere temperatura e salute dei dischi esterni, e solo l'amministratore puo'.
fn comando_con_smartctl(smartctl: &std::path::Path) -> String {
    let s = smartctl.display().to_string().replace('\'', "''");
    format!(
        "$ErrorActionPreference='SilentlyContinue'; $s='{s}'; \
$d=@(Get-PhysicalDisk | ForEach-Object {{ $c=$_ | Get-StorageReliabilityCounter; \
$t=& $s --json=c -i -H -A -d auto \"/dev/pd$($_.DeviceId)\" | Out-String; $j=$null; try {{ $j=$t | ConvertFrom-Json }} catch {{}}; \
[pscustomobject]@{{numero=$_.DeviceId; nome=$_.FriendlyName; tipo=[string]$_.MediaType; byte=[uint64]$_.Size; stato=[string]$_.HealthStatus; \
gradi=$c.Temperature; usura=$c.Wear; ore=$c.PowerOnHours; errori=$c.ReadErrorsUncorrected; smartctl=$j}} }}); \
ConvertTo-Json -Depth 10 -InputObject $d -Compress"
    )
}

fn windows(amministratore: bool) -> Esito<Vec<Disco>> {
    let attesa = Some(Duration::from_secs(if amministratore { 120 } else { 45 }));
    let prologo = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; ";
    let u = if amministratore {
        let comando = smartctl_windows().map_or_else(|| COMANDO.to_string(), |p| comando_con_smartctl(&p));
        let u = processo::esegui(&["powershell", "-NoProfile", "-NonInteractive", "-Command", &con_permesso("RunAs", &comando)], attesa)?;
        if u.out.trim().is_empty() {
            return Err(Errore::valore(t("permesso di amministratore non dato")));
        }
        u.out
    } else {
        processo::esegui(&["powershell", "-NoProfile", "-NonInteractive", "-Command", &format!("{prologo}{COMANDO}")], attesa)?.out
    };
    let mut v: Value = serde_json::from_str(u.trim_start_matches('\u{feff}').trim())
        .map_err(|_| Errore::esecuzione(t("Windows non dice niente dei dischi")))?;
    completa(&mut v);
    Ok(analizza_windows(&v, &eventi::di_windows()))
}

/// I buchi che Windows lascia si riempiono chiedendo direttamente al disco.
fn completa(v: &mut Value) {
    let voci: Vec<&mut Value> = match v {
        Value::Array(a) => a.iter_mut().collect(),
        altro => vec![altro],
    };
    for d in voci {
        // quello che dice smartctl (solo con il permesso), anche per i dischi dietro un ponte USB
        if let Some(smart) = d.get("smartctl").and_then(analizza_smartctl)
            && let Some(o) = d.as_object_mut()
        {
            let vuoto = |o: &serde_json::Map<String, Value>, k: &str| o.get(k).is_none_or(Value::is_null) || o.get(k).and_then(Value::as_i64) == Some(0);
            for (chiave, valore) in [
                ("gradi", smart.gradi),
                ("usura", smart.usura),
                ("ore", smart.ore.and_then(|n| i64::try_from(n).ok())),
                ("errori", smart.errori.and_then(|n| i64::try_from(n).ok())),
            ] {
                if let Some(n) = valore.filter(|_| vuoto(o, chiave)) {
                    o.insert(chiave.into(), Value::from(n));
                }
            }
            if !matches!(o.get("stato").and_then(Value::as_str), Some("Healthy" | "Warning" | "Unhealthy"))
                && let Some(ok) = smart.sano
            {
                o.insert("stato".into(), Value::from(if ok { "Healthy" } else { "Unhealthy" }));
            }
            if matches!(o.get("tipo").and_then(Value::as_str), None | Some("Unspecified" | "")) && !smart.tipo.is_empty() {
                o.insert("tipo".into(), Value::from(smart.tipo.clone()));
            }
            if !smart.byte.eq(&0) && o.get("byte").and_then(Value::as_u64).is_none_or(|b| b == 0) {
                o.insert("byte".into(), Value::from(smart.byte));
            }
            // il disco vero dietro il ponte (il nome di Windows e' quello del ponte)
            o.insert("modello".into(), Value::from(smart.nome));
        }
        let numero = d.get("numero").and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()));
        let Some(fisico) = numero.and_then(|n| u32::try_from(n).ok()).and_then(ioctl::leggi) else { continue };
        let Some(d) = d.as_object_mut() else { continue };
        for (chiave, valore) in [
            ("gradi", fisico.gradi),
            ("usura", fisico.usura),
            ("ore", fisico.ore.and_then(|n| i64::try_from(n).ok())),
            ("errori", fisico.errori.and_then(|n| i64::try_from(n).ok())),
        ] {
            // usura, ore ed errori arrivano solo dal registro NVMe, cioe' dal disco stesso: vincono
            // su Windows (che per certi SSD dice usura 0 quando e' a meta' vita)
            let manca = chiave != "gradi"
                || d.get(chiave).is_none_or(Value::is_null)
                || d.get(chiave).and_then(Value::as_i64) == Some(0);
            if let Some(n) = valore.filter(|_| manca) {
                d.insert(chiave.into(), Value::from(n));
            }
        }
    }
}

fn analizza_windows(v: &Value, segnali: &std::collections::BTreeMap<u32, Vec<eventi::Segnale>>) -> Vec<Disco> {
    let voci: Vec<&Value> = v.as_array().map_or_else(|| vec![v], |a| a.iter().collect());
    voci.into_iter()
        .filter(|d| d.get("nome").is_some_and(|n| n.is_string()))
        .map(|d| {
            let testo = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let numero = |k: &str| d.get(k).and_then(Value::as_i64);
            let tipo = testo("tipo");
            let ssd = tipo == "SSD";
            let modello = testo("modello");
            Disco {
                nome: if modello.is_empty() || modello == testo("nome") { testo("nome") } else { format!("{} · {modello}", testo("nome")) },
                tipo: if tipo == "SSD" || tipo == "HDD" { tipo } else { String::new() },
                byte: d.get("byte").and_then(Value::as_u64).unwrap_or(0),
                sano: match testo("stato").as_str() {
                    "Healthy" => Some(true),
                    "Warning" | "Unhealthy" => Some(false),
                    _ => None,
                },
                gradi: numero("gradi").filter(|n| *n > 0),
                // «0%» di Windows per un disco meccanico o di tipo ignoto non e' un'usura: e' un dato che
                // non c'e'. Vale solo per un SSD (o se e' sopra zero, come dal registro NVMe)
                usura: numero("usura").filter(|n| *n > 0 || ssd),
                ore: numero("ore").and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0),
                errori: numero("errori").and_then(|n| u64::try_from(n).ok()),
                segnali: d
                    .get("numero")
                    .and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()))
                    .and_then(|n| segnali.get(&u32::try_from(n).ok()?))
                    .cloned()
                    .unwrap_or_default(),
            }
        })
        .collect()
}

// --- Linux e Mac: smartctl -------------------------------------------------------------------------

/// Lo `smartctl` da far girare come amministratore: solo quello del sistema, che l'utente (e un
/// programma qualunque al suo posto) non puo' cambiare. Mai quello trovato nel PATH.
fn smartctl_del_sistema() -> Option<String> {
    if let Some(finto) = crate::innesto!("smart.del_sistema", String) {
        return Some(finto);
    }
    ["/usr/sbin/smartctl", "/usr/bin/smartctl", "/sbin/smartctl"]
        .into_iter()
        .find(|p| solo_di_root(std::path::Path::new(p)))
        .map(String::from)
}

#[cfg(unix)]
fn solo_di_root(p: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0)
}

#[cfg(not(unix))]
fn solo_di_root(_: &std::path::Path) -> bool {
    false
}

fn unix(amministratore: bool) -> Esito<Vec<Disco>> {
    let Some(smartctl) = smartctl() else {
        return Err(Errore::valore(tf("manca {0}", &[&SMARTMONTOOLS.nome])));
    };
    let smartctl = smartctl.display().to_string();
    let attesa = Some(Duration::from_secs(60));
    let scansione = processo::esegui(&[&smartctl, "--scan", "--json=c"], attesa)?.out;
    let nomi = dispositivi(&serde_json::from_str(&scansione).unwrap_or_default());
    let mut segnali = if ambiente::linux() { eventi::di_linux() } else { Default::default() };
    let mut out: Vec<Disco> = Vec::new();
    if amministratore && ambiente::linux() {
        // una sola richiesta di password per tutti i dischi: uno script fisso, i nomi come argomenti
        let script = "s=$1; shift; for d in \"$@\"; do \"$s\" --json=c -i -H -A \"$d\"; echo; done";
        let Some(sicuro) = smartctl_del_sistema() else {
            return Err(Errore::valore(tf("manca {0}", &[&"/usr/sbin/smartctl"])));
        };
        let mut comando: Vec<&str> = vec!["pkexec", "/bin/sh", "-c", script, "organizer", &sicuro];
        comando.extend(nomi.iter().map(String::as_str));
        let u = processo::esegui(&comando, Some(Duration::from_secs(180)))?;
        if u.out.trim().is_empty() {
            return Err(Errore::valore(t("permesso di amministratore non dato")));
        }
        for v in u.out.lines().filter_map(|r| serde_json::from_str::<Value>(r).ok()) {
            if let Some(mut disco) = analizza_smartctl(&v) {
                let nome = v.pointer("/device/name").and_then(Value::as_str).unwrap_or("");
                disco.segnali = segnali.remove(&eventi::corto(nome)).unwrap_or_default();
                out.push(disco);
            }
        }
    } else {
        for n in &nomi {
            let u = processo::esegui(&[&smartctl, "--json=c", "-i", "-H", "-A", n], attesa)?;
            let v = serde_json::from_str(&u.out).unwrap_or_default();
            let mut disco = analizza_smartctl(&v).unwrap_or_else(|| Disco { nome: n.clone(), ..Disco::default() });
            if ambiente::linux() {
                dal_nucleo(std::path::Path::new("/sys/block"), n, &mut disco);
            }
            disco.segnali = segnali.remove(&eventi::corto(n)).unwrap_or_default();
            out.push(disco);
        }
    }
    Ok(out)
}

/// Senza il permesso `smartctl` puo' non dire niente: modello, dimensione e tipo li da' lo stesso
/// il nucleo di Linux. `blocchi` = `/sys/block`.
fn dal_nucleo(blocchi: &std::path::Path, dispositivo: &str, disco: &mut Disco) {
    if disco.byte > 0 {
        return;
    }
    let Some(corto) = dispositivo.strip_prefix("/dev/") else { return };
    // smartctl nomina il controllore NVMe (`nvme0`), il disco e' il suo primo spazio (`nvme0n1`)
    let controllore = corto.strip_prefix("nvme").is_some_and(|n| !n.contains('n'));
    let cartella = blocchi.join(if controllore { format!("{corto}n1") } else { corto.to_string() });
    let leggi = |f: &str| std::fs::read_to_string(cartella.join(f)).map(|t| t.trim().to_string()).ok();
    disco.byte = leggi("size").and_then(|t| t.parse::<u64>().ok()).map_or(0, |n| n.saturating_mul(512));
    if let Some(modello) = leggi("device/model").filter(|m| !m.is_empty() && disco.nome == dispositivo) {
        disco.nome = modello;
    }
    if disco.tipo.is_empty() && leggi("queue/rotational").as_deref() == Some("0") {
        disco.tipo = "SSD".into();
    }
}

/// I dischi di `smartctl --scan`: solo nomi fatti come si deve, finiscono in una riga di comando.
fn dispositivi(v: &Value) -> Vec<String> {
    v.get("devices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| d.get("name").and_then(Value::as_str))
        .filter(|n| n.starts_with("/dev/") || n.starts_with("IOService:/"))
        .map(str::to_string)
        .collect()
}

/// Un disco da `smartctl --json -i -H -A`; `None` se non c'e' nemmeno il modello.
fn analizza_smartctl(v: &Value) -> Option<Disco> {
    let nome = ["model_name", "scsi_model_name"].iter().find_map(|k| v.get(k).and_then(Value::as_str))?;
    let intero = |p: &str| v.pointer(p).and_then(Value::as_i64);
    let attributo = |id: i64| {
        v.pointer("/ata_smart_attributes/table")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|a| a.get("id").and_then(Value::as_i64) == Some(id))
    };
    // 5 riallocati, 197 in attesa, 198 non correggibili
    let ata: Vec<u64> = [5, 197, 198]
        .iter()
        .filter_map(|id| attributo(*id)?.pointer("/raw/value")?.as_u64())
        .map(|n| n & 0xFFFF_FFFF) // certi dischi mettono altro nei byte alti
        .collect();
    let nvme = v.pointer("/nvme_smart_health_information_log/media_errors").and_then(Value::as_u64);
    // SSD SATA: il «valore» normalizzato scende da 100 a 0
    let usura_ata = [231, 233, 177, 202]
        .iter()
        .find_map(|id| attributo(*id)?.get("value")?.as_i64())
        .filter(|n| (0..=100).contains(n))
        .map(|n| 100 - n);
    let giri = intero("/rotation_rate");
    Some(Disco {
        nome: nome.trim().to_string(),
        tipo: match giri {
            Some(0) => "SSD".into(),
            Some(_) => "HDD".into(),
            None if v.pointer("/device/type").and_then(Value::as_str) == Some("nvme") => "SSD".into(),
            None => String::new(),
        },
        byte: v.pointer("/user_capacity/bytes").and_then(Value::as_u64).unwrap_or(0),
        sano: v.pointer("/smart_status/passed").and_then(Value::as_bool),
        gradi: intero("/temperature/current").filter(|n| *n > 0),
        usura: intero("/nvme_smart_health_information_log/percentage_used")
            .or_else(|| if giri == Some(0) { usura_ata } else { None }),
        ore: v.pointer("/power_on_time/hours").and_then(Value::as_u64),
        errori: nvme.or_else(|| (!ata.is_empty()).then(|| ata.iter().sum())),
        segnali: Vec::new(),
    })
}

#[cfg(test)]
mod prove {
    use serde_json::json;

    use super::*;
    use crate::prova::Prova;

    #[test]
    fn senza_permesso_la_dimensione_la_dice_linux() {
        let p = Prova::nuova();
        let d = p.d.join("nvme0n1");
        std::fs::create_dir_all(d.join("device")).unwrap();
        std::fs::create_dir_all(d.join("queue")).unwrap();
        std::fs::write(d.join("size"), "1000215216\n").unwrap();
        std::fs::write(d.join("device/model"), "Disco Prova 512GB   \n").unwrap();
        std::fs::write(d.join("queue/rotational"), "0\n").unwrap();
        let mut disco = Disco { nome: "/dev/nvme0".into(), ..Disco::default() };
        dal_nucleo(&p.d, "/dev/nvme0", &mut disco);
        assert_eq!((disco.nome.as_str(), disco.tipo.as_str(), disco.byte), ("Disco Prova 512GB", "SSD", 512_110_190_592));
        assert_eq!(disco.giudizio().0, Giudizio::NonSiSa);
    }

    #[test]
    fn il_giudizio_prende_il_peggio() {
        let _p = Prova::nuova();
        let d = Disco { sano: Some(true), ..Disco::default() };
        assert_eq!(d.giudizio(), (Giudizio::Buono, vec![]));
        assert_eq!(Disco::default().giudizio().0, Giudizio::NonSiSa);
        assert_eq!(Disco { errori: Some(3), ..d.clone() }.giudizio().0, Giudizio::Attenzione);
        assert_eq!(Disco { errori: Some(80), usura: Some(85), ..d.clone() }.giudizio().0, Giudizio::Pericolo);
        assert_eq!(Disco { usura: Some(100), ..d.clone() }.giudizio().0, Giudizio::Pericolo);
        assert_eq!(Disco { tipo: "HDD".into(), gradi: Some(60), ..d.clone() }.giudizio().0, Giudizio::Attenzione);
        assert_eq!(Disco { tipo: "SSD".into(), gradi: Some(60), ..d.clone() }.giudizio().0, Giudizio::Buono);
        let (g, motivi) = Disco { sano: Some(false), errori: Some(1), ..d }.giudizio();
        assert_eq!((g, motivi.len()), (Giudizio::Pericolo, 2));
    }

    #[test]
    fn legge_la_risposta_di_windows() {
        let uno = json!({"nome":"SSD A ","tipo":"SSD","byte":1_000_204_886_016u64,"stato":"Healthy","gradi":null,"usura":null,"ore":null,"errori":null});
        let v = analizza_windows(&json!([uno, {"nome":"HDD B","tipo":"HDD","byte":1,"stato":"Warning","gradi":41,"usura":0,"ore":9000,"errori":7}, {"altro":1}]), &Default::default());
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].nome.as_str(), v[0].sano, v[0].gradi, v[0].errori), ("SSD A", Some(true), None, None));
        assert_eq!((v[1].sano, v[1].gradi, v[1].ore, v[1].errori), (Some(false), Some(41), Some(9000), Some(7)));
        // usura 0 dichiarata da un HDD o da un disco senza tipo: non si sa, non «0%»
        let strani = analizza_windows(&json!([
            {"nome":"A","tipo":"HDD","usura":0},
            {"nome":"B","tipo":"Unspecified","usura":0},
            {"nome":"C","tipo":"SSD","usura":0},
            {"nome":"D","tipo":"SSD","usura":51},
            {"nome":"E","tipo":"Unspecified","usura":12}
        ]), &Default::default());
        assert_eq!(strani.iter().map(|d| d.usura).collect::<Vec<_>>(), [None, None, Some(0), Some(51), Some(12)]);
        assert_eq!(analizza_windows(&uno, &Default::default()).len(), 1); // un disco solo puo' non essere in una lista
        assert!(!COMANDO.to_lowercase().contains("serial"));
        assert_eq!(processo::base64_utf16("ab"), "YQBiAA==");
        assert_eq!(processo::base64_utf16("abc"), "YQBiAGMA");
        assert_eq!(processo::base64_utf16("a"), "YQA=");
    }

    #[cfg(windows)]
    #[test]
    fn i_dischi_veri_di_windows() {
        let _p = Prova::nuova();
        let v = leggi(false).unwrap();
        assert!(v.iter().all(|d| !d.nome.is_empty()));
        // il canale, senza chiedere il permesso: stessa risposta
        let comando = con_permesso("Open", COMANDO);
        let u = processo::esegui(&["powershell", "-NoProfile", "-NonInteractive", "-Command", &comando], Some(Duration::from_secs(60)));
        let letti: Value = serde_json::from_str(u.unwrap().out.trim()).unwrap();
        assert_eq!(analizza_windows(&letti, &Default::default()).len(), v.len());
    }

    #[test]
    fn i_dischi_usb_si_completano_con_smartctl() {
        let sat = json!({"device":{"type":"sat"},"model_name":"ST24000NM000C","user_capacity":{"bytes":24_000_000_000_000u64},
            "rotation_rate":7200,"smart_status":{"passed":true},"temperature":{"current":38},"power_on_time":{"hours":4000},
            "ata_smart_attributes":{"table":[{"id":5,"value":100,"raw":{"value":0}}]}});
        let mut v = json!([
            {"numero":4,"nome":"ASMT 2235","tipo":"Unspecified","byte":0,"stato":"Unspecified","gradi":null,"usura":null,"ore":null,"errori":null,"smartctl":sat},
            {"numero":7,"nome":"Mass Storage Device","tipo":"Unspecified","byte":125829120u64,"stato":"Unspecified","smartctl":null}
        ]);
        completa(&mut v);
        let d = analizza_windows(&v, &Default::default());
        assert_eq!(d[0].nome, "ASMT 2235 · ST24000NM000C");
        assert_eq!((d[0].tipo.as_str(), d[0].gradi, d[0].ore, d[0].errori, d[0].sano), ("HDD", Some(38), Some(4000), Some(0), Some(true)));
        assert_eq!(d[0].byte, 24_000_000_000_000);
        assert_eq!(d[0].giudizio().0, Giudizio::Buono);
        // senza risposta di smartctl (una chiavetta) il disco resta com'era: non si sa
        assert_eq!((d[1].nome.as_str(), d[1].gradi, d[1].sano), ("Mass Storage Device", None, None));
    }

    #[test]
    fn lo_script_con_permesso_usa_solo_il_percorso_dato_e_non_legge_numeri_di_serie() {
        let c = comando_con_smartctl(std::path::Path::new(r"C:\Program Files\smart'mon\bin\smartctl.exe"));
        assert!(c.contains(r"$s='C:\Program Files\smart''mon\bin\smartctl.exe'"), "{c}");
        assert!(c.contains("--json=c -i -H -A -d auto"));
        assert!(!c.to_lowercase().contains("serial"));
        assert!(c.contains("ConvertTo-Json -Depth 10"));
    }

    #[test]
    fn l_ultima_lettura_completa_riempie_i_buchi_con_la_data() {
        let p = Prova::nuova();
        let _ = &p;
        let usb = |gradi: Option<i64>| Disco { nome: "ASMT 2235 · X".into(), byte: 5, sano: gradi.map(|_| true), gradi, ..Disco::default() };
        // niente lettura salvata: resta com'e'
        assert_eq!(con_ultima_lettura(vec![usb(None)]), vec![(usb(None), None)]);
        salva_ultima_lettura(&[usb(Some(36)), Disco { nome: "altro".into(), byte: 9, gradi: Some(1), ..Disco::default() }]);
        let v = con_ultima_lettura(vec![usb(None), Disco { nome: "ASMT 2235 · X".into(), byte: 6, ..Disco::default() }]);
        assert_eq!(v[0].0.gradi, Some(36));
        assert!(v[0].1.is_some());
        // stesso nome ma dimensione diversa: un altro disco, niente dati presi in prestito
        assert_eq!((v[1].0.gradi, v[1].1), (None, None));
        // un dato letto adesso non si sovrascrive e non porta la data
        assert_eq!(con_ultima_lettura(vec![usb(Some(40))])[0], (usb(Some(40)), None));
    }

    #[test]
    fn legge_smartctl_ata_e_nvme() {
        let ata = json!({"device":{"type":"sat"},"model_name":"WDC X","user_capacity":{"bytes":4000787030016u64},"rotation_rate":5400,
            "smart_status":{"passed":true},"temperature":{"current":33},"power_on_time":{"hours":12000},
            "ata_smart_attributes":{"table":[{"id":5,"value":100,"raw":{"value":4}},{"id":197,"value":100,"raw":{"value":4_294_967_297u64}}]}});
        let d = analizza_smartctl(&ata).unwrap();
        assert_eq!((d.tipo.as_str(), d.errori, d.usura, d.gradi, d.ore), ("HDD", Some(5), None, Some(33), Some(12000)));
        let nvme = json!({"device":{"type":"nvme"},"model_name":"NV","smart_status":{"passed":true},
            "nvme_smart_health_information_log":{"percentage_used":12,"media_errors":0},"temperature":{"current":45}});
        let d = analizza_smartctl(&nvme).unwrap();
        assert_eq!((d.tipo.as_str(), d.usura, d.errori, d.giudizio().0), ("SSD", Some(12), Some(0), Giudizio::Buono));
        let sata = json!({"model_name":"S","rotation_rate":0,"ata_smart_attributes":{"table":[{"id":231,"value":15,"raw":{"value":1}}]}});
        assert_eq!(analizza_smartctl(&sata).unwrap().usura, Some(85));
        assert!(analizza_smartctl(&json!({"smartctl":{"exit_status":2}})).is_none());
    }

    #[test]
    fn linux_passa_i_nomi_come_argomenti_e_scarta_quelli_strani() {
        use crate::ambiente::Sistema;
        use std::sync::{Arc, Mutex};
        let p = Prova::nuova();
        p.sistema(Sistema::Linux);
        p.innesta::<processo::TrovaFinto>("processo.trova", Arc::new(|n: &str| Some(format!("/usr/sbin/{n}").into())));
        p.innesta("smart.del_sistema", "/usr/sbin/smartctl".to_string());
        p.innesta("smart.nucleo", None::<String>);
        let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let v2 = visti.clone();
        p.innesta::<processo::EseguiFinto>(
            "processo.esegui",
            Arc::new(move |c: &[String], _: &processo::Opzioni| {
                v2.lock().unwrap().push(c.to_vec());
                let out = if c.iter().any(|x| x == "--scan") {
                    json!({"devices":[{"name":"/dev/sda"},{"name":"; rm -rf /"}]}).to_string()
                } else {
                    format!("{}\n\n", json!({"model_name":"X","smart_status":{"passed":true}}))
                };
                Ok(processo::Uscita { codice: Some(0), out, err: String::new() })
            }),
        );
        assert_eq!(leggi(true).unwrap().len(), 1);
        assert_eq!(leggi(false).unwrap()[0].sano, Some(true));
        let v = visti.lock().unwrap();
        assert_eq!((v[1][0].as_str(), v[1].last().unwrap().as_str()), ("pkexec", "/dev/sda"));
        assert!(!v.iter().flatten().any(|a| a.contains("rm -rf")));
    }
}

#[cfg(test)]
mod prove_peggiorati {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn avvisa_solo_quando_peggiora() {
        let p = Prova::nuova();
        let memoria = p.d.join("m").join("dischi.json");
        let mut d = Disco { nome: "Disco".into(), byte: 1000, sano: Some(true), errori: Some(0), usura: Some(10), ..Default::default() };
        let guarda = |d: &Disco| peggiorati(std::slice::from_ref(d), &memoria, |_| true).len();
        assert_eq!(guarda(&d), 0); // sano al primo giro: niente
        d.errori = Some(3);
        assert_eq!(guarda(&d), 1);
        assert_eq!(guarda(&d), 0); // gia' detto
        d.errori = None;
        d.usura = None;
        assert_eq!(guarda(&d), 0);
        d.errori = Some(4); // piu' di prima, anche dopo un giro senza permessi
        assert_eq!(guarda(&d), 1);
        d.usura = Some(92);
        assert_eq!(guarda(&d), 1);
        d.sano = Some(false);
        assert_eq!(guarda(&d), 1);
        assert_eq!(guarda(&d), 0);
    }

    #[test]
    fn avviso_non_partito_si_ripete_e_i_gemelli_non_si_confondono() {
        let p = Prova::nuova();
        let memoria = p.d.join("dischi.json");
        let sano = Disco { nome: "Disco".into(), byte: 1000, sano: Some(true), errori: Some(0), ..Default::default() };
        let rotto = Disco { errori: Some(3), ..sano.clone() };
        let due = [sano, rotto];
        assert_eq!(peggiorati(&due, &memoria, |_| false).len(), 1);
        assert_eq!(peggiorati(&due, &memoria, |_| true).len(), 1); // non era partito: di nuovo
        assert_eq!(peggiorati(&due, &memoria, |_| true).len(), 0);
    }
}
