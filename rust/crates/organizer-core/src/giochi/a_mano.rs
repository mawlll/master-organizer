// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi senza un negozio, aggiunti dall'utente: nome, programma e cartella, in un file fra i dati del
//! programma. Aggiungerli o toglierli dall'elenco non tocca i loro file.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Gioco, Negozio, Stato, Trovati, anticheat, chiave, id_di_steam};
use crate::base::{Errore, Esito, Ferma, nome, suffisso_minuscolo};
use crate::{ambiente, condiviso, processo, tf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AMano {
    pub nome: String,
    pub programma: PathBuf,
    pub cartella: PathBuf,
    /// nella cartella c'e' solo questo gioco: se ne puo' contare il peso, e comprimerla
    #[serde(default)]
    pub sua: bool,
    /// l'ultima volta che e' partito da qui (secondi Unix)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultima: Option<i64>,
}

/// Quanti livelli si scende a cercare il programma di un gioco (`Gioco/Progetto/Binaries/Win64`).
const LIVELLI: usize = 5;
/// Quante cartelle si guardano al massimo per un gioco solo.
const CARTELLE: usize = 2000;

/// Cartelle che stanno dentro a quella del gioco: il suo nome e' piu' su.
const INTERNE: [&str; 16] = [
    "bin", "bin32", "bin64", "binaries", "win32", "win64", "wingdk", "winx64", "x64", "x86", "x86_64", "linux", "linux64", "system", "release",
    "retail",
];

/// Programmi che accompagnano un gioco e non sono il gioco.
pub(super) const ALTRI: [&str; 26] = [
    "activation", "cefprocess", "cleanup", "config", "crash", "dedicated", "directx", "dotnet", "dxsetup", "dxwebsetup", "easyanticheat",
    "beservice", "ffmpeg", "helper", "install", "oalinst", "physx", "redist", "report", "server", "settings", "setup", "touchup", "unins",
    "updat", "webview",
];

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_mano.json")
}

/// Quelli aggiunti. Un file che non si legge e' un errore: riscriverlo li perderebbe.
fn carica() -> Esito<Vec<AMano>> {
    let f = file();
    let testo = match fs::read_to_string(&f) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&testo).map_err(|_| Errore::valore(tf("L'elenco dei giochi aggiunti a mano non si legge: non lo tocco.\n{0}", &[&f.display()])))
}

fn modifica<R>(cambia: impl FnOnce(&mut Vec<AMano>) -> R) -> Esito<R> {
    let f = file();
    condiviso::sotto_lucchetto(&f, || {
        let mut v = carica()?;
        let prima = v.clone();
        let esito = cambia(&mut v);
        if v != prima {
            let testo = serde_json::to_string_pretty(&v).map_err(|e| Errore::valore(e.to_string()))?;
            condiviso::scrivi(&f, &testo)?;
        }
        Ok(esito)
    })?
}

/// Aggiunge i giochi nuovi e dice quanti erano. Lo stesso programma una volta sola: vale l'ultimo scritto.
pub fn aggiungi(giochi: Vec<AMano>) -> Esito<usize> {
    // uno solo cosi' farebbe fallire la scrittura di tutto l'elenco, senza dire quale
    if let Some(g) = giochi.iter().find(|g| !si_scrive(g)) {
        return Err(Errore::valore(tf("Il nome di questa cartella ha caratteri che non si possono scrivere: rinominala.\n{0}", &[&g.programma.display()])));
    }
    let giochi: Vec<(String, AMano)> = giochi
        .into_iter()
        .map(|mut g| {
            // un disco intero, o la cartella dei programmi, non e' di un gioco solo nemmeno se lo si dice
            g.sua &= !crate::spazio::disco::intoccabile(&g.cartella);
            (chiave(&g.programma), g)
        })
        .collect();
    modifica(|v| {
        // una volta sola: su un disco di rete spento ognuna puo' aspettare a lungo
        let mut dove: HashMap<String, usize> = v.iter().enumerate().map(|(i, x)| (chiave(&x.programma), i)).collect();
        let prima = v.len();
        for (k, mut g) in giochi {
            match dove.get(&k).and_then(|i| v.get_mut(*i)) {
                Some(gia) => {
                    g.ultima = g.ultima.or(gia.ultima);
                    *gia = g;
                }
                None => {
                    dove.insert(k, v.len());
                    v.push(g);
                }
            }
        }
        v.len() - prima
    })
}

/// I percorsi si possono scrivere nel file: su Linux un nome puo' anche non essere testo.
fn si_scrive(g: &AMano) -> bool {
    g.programma.to_str().is_some() && g.cartella.to_str().is_some()
}

/// Lo toglie dall'elenco. I file del gioco restano dove sono.
pub fn togli(programma: &Path) -> Esito<bool> {
    modifica(|v| {
        let quanti = v.len();
        v.retain(|x| x.programma != programma);
        v.len() != quanti
    })
}

/// Fa partire il gioco, e si segna quando.
pub fn avvia(programma: &Path) -> Esito<()> {
    if !programma.exists() {
        return Err(Errore::valore(tf("Il programma del gioco non c'è più:\n{0}", &[&programma.display()])));
    }
    processo::apri_programma(programma)?;
    let ora = chrono::Utc::now().timestamp();
    // il gioco e' partito: una data non scritta non e' un errore da mostrare
    let _ = modifica(|v| v.iter_mut().filter(|x| x.programma == programma).for_each(|x| x.ultima = Some(ora)));
    Ok(())
}

/// Aggiunge i suoi a quelli dei negozi. Chi li ha aggiunti li vuole vedere, anche quando stanno nella cartella
/// di un altro (un programma di mod dentro un gioco di Steam): allora la cartella pero' e' dell'altro, e anche il
/// suo anti-cheat vale per tutti e due.
pub(super) fn trova(out: &mut Trovati) {
    let v = carica().unwrap_or_else(|_| {
        out.non_letti.push(file());
        Vec::new()
    });
    // le cartelle degli altri, e di chi sono
    let mut prese: Vec<(PathBuf, usize)> = out.giochi.iter().enumerate().map(|(i, g)| (PathBuf::from(chiave(&g.cartella)), i)).collect();
    for x in v {
        let sua = PathBuf::from(chiave(&x.cartella));
        let suo_programma = PathBuf::from(chiave(&x.programma));
        let del_tutto = |i: &usize| out.giochi.get(*i).is_some_and(|g| !g.mista);
        // dentro una cartella con di tutto (Download) ognuno ha la sua; dentro quella di un altro gioco no
        let di_altri = prese.iter().any(|(p, i)| p.starts_with(&sua) || (del_tutto(i) && sua.starts_with(p)));
        let padrone = prese.iter().find(|(p, i)| del_tutto(i) && suo_programma.starts_with(p)).and_then(|(_, i)| out.giochi.get(*i));
        // quelli che si sanno gia' li ha detti Steam ([`super::online::riporta`])
        let mut anticheat = padrone.map(|g| g.anticheat.clone()).unwrap_or_default();
        for a in padrone.map(|g| anticheat::di(&g.nome, id_di_steam(g), None, &|| false)).unwrap_or_default() {
            if !anticheat.contains(&a) {
                anticheat.push(a);
            }
        }
        let online = padrone.and_then(|g| g.online);
        let driver = padrone.is_some_and(|g| g.driver);
        let stato = match (x.cartella.is_dir(), x.programma.exists()) {
            (false, _) => Stato::Manca,
            (true, false) => Stato::SenzaProgramma,
            (true, true) => Stato::Pronto,
        };
        // uno che non c'e' piu' non toglie la cartella a quello che ha preso il suo posto
        if stato == Stato::Pronto {
            prese.push((sua, out.giochi.len()));
        }
        out.giochi.push(Gioco {
            nome: x.nome,
            negozio: Negozio::AMano,
            id: x.programma.to_string_lossy().into_owned(),
            stato,
            cartella: x.cartella,
            ultima: x.ultima,
            mista: !x.sua || di_altri,
            programma: Some(x.programma),
            anticheat,
            driver,
            online,
            ..Default::default()
        });
    }
}

/// Una cartella con dentro di tutto: dischi interi, quelle del sistema e dell'utente, Download, Desktop (anche
/// quando OneDrive se lo prende).
pub(super) fn di_tutto(cartella: &Path) -> bool {
    let c = crate::sicuro::assoluto(cartella);
    let mut case = vec![chiave(&ambiente::casa())];
    let di_onedrive = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(ambiente::variabile_piena);
    case.extend(di_onedrive.map(|d| chiave(Path::new(&d))));
    crate::spazio::disco::intoccabile(&c) || case.contains(&chiave(&c)) || c.parent().is_some_and(|p| case.contains(&chiave(p)))
}

/// Programmi e cartelle di servizio; `suo` = il nome del gioco, perche' «Observer» ha dentro «server».
pub(super) fn di_servizio(nome_minuscolo: &str, suo: &str) -> bool {
    ALTRI.iter().any(|a| nome_minuscolo.contains(a) && !suo.contains(a))
}

/// In cima a questa cartella c'e' un programma.
fn con_programma(cartella: &Path) -> bool {
    let suo = anticheat::chiave(&nome(cartella));
    fs::read_dir(cartella).into_iter().flatten().flatten().any(|v| {
        let app = ambiente::mac() && suffisso_minuscolo(&v.path()) == ".app";
        v.file_type().is_ok_and(|x| x.is_file() || app) && !di_servizio(&v.file_name().to_string_lossy().to_lowercase(), &suo) && parte(&v.path())
    })
}

/// Una cartella di giochi e non di un gioco: almeno due delle sue hanno un programma in cima. Con una sola
/// puo' essere un gioco col suo editor.
fn raccolta(cartella: &Path) -> bool {
    let sue = sottocartelle(cartella).unwrap_or_default().into_iter().filter(|c| {
        let n = nome(c).to_lowercase();
        // i pezzi di un gioco solo: il lanciatore, l'editor, il gioco vero e proprio
        let pezzo = ["app", "client", "engine", "game"].contains(&n.as_str()) || ["editor", "launcher", "tool"].iter().any(|x| n.contains(x));
        !pezzo && !INTERNE.contains(&n.as_str()) && !di_servizio(&n, "")
    });
    sue.take(CARTELLE).filter(|c| con_programma(c)).nth(1).is_some()
}

/// Le cartelle dentro a questa, per nome; i collegamenti no.
fn sottocartelle(cartella: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(cartella)?.flatten().filter(|v| v.file_type().is_ok_and(|t| t.is_dir())).map(|v| v.path()).collect();
    v.sort_by_key(|p| nome(p).to_lowercase());
    Ok(v)
}

pub(super) fn senza_estensione(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default()
}

/// Il programma si chiama come la cartella, o quasi: anche coi numeri romani scritti in cifre
/// («Hades II», `Hades2`) o con le sole iniziali («STAR WARS Galactic Racer», `SWGR`).
fn somiglia(programma: &Path, cartella: &str) -> bool {
    const ROMANI: [&str; 9] = ["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
    let k = anticheat::chiave(&senza_estensione(programma));
    let parole: Vec<String> = cartella.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(str::to_lowercase).collect();
    let cifre: String = parole.iter().map(|p| ROMANI.iter().position(|r| r == p).map_or_else(|| p.clone(), |i| (i + 2).to_string())).collect();
    let iniziali: String = parole.iter().filter_map(|p| p.chars().next()).collect();
    let dentro = |suo: &str| !suo.is_empty() && (k.contains(suo) || suo.contains(&k));
    !k.is_empty() && (dentro(&anticheat::chiave(cartella)) || dentro(&cifre) || (parole.len() >= 3 && k == iniziali))
}

/// Un'app del Mac e' una cartella: il gioco e' lei.
fn app_del_mac(p: &Path) -> Option<AMano> {
    let app = ambiente::mac() && suffisso_minuscolo(p) == ".app";
    app.then(|| AMano { nome: senza_estensione(p), programma: p.to_path_buf(), cartella: p.to_path_buf(), sua: true, ultima: None })
}

/// Il gioco di questo programma: la sua cartella e' la prima, salendo, che non e' una di quelle interne.
pub fn proposta(programma: &Path) -> AMano {
    let programma = crate::sicuro::assoluto(programma);
    if let Some(app) = app_del_mac(&programma) {
        return app;
    }
    let mut cartella = programma.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut salito = false;
    while INTERNE.contains(&nome(&cartella).to_lowercase().as_str())
        && let Some(su) = cartella.parent().filter(|s| !di_tutto(s))
    {
        cartella = su.to_path_buf();
        salito = true;
    }
    // Unreal: il programma sta in `Gioco/Progetto/Binaries/Win64`, accanto a `Gioco/Engine`
    if salito && let Some(su) = cartella.parent().filter(|s| s.join("Engine").is_dir() && !di_tutto(s)) {
        cartella = su.to_path_buf();
    }
    // un programma sciolto in mezzo alle cartelle degli altri giochi
    let da_solo = || somiglia(&programma, &nome(&cartella)) || !raccolta(&cartella);
    let sua = !di_tutto(&cartella) && da_solo();
    let suo = if sua { nome(&cartella).trim().to_string() } else { senza_estensione(&programma) };
    AMano { nome: suo, programma, cartella, sua, ultima: None }
}

/// Si puo' far partire? Si guarda il contenuto: un `.exe` vero ovunque (fuori da Windows lo apre chi sa
/// farlo, Wine o Proton); altrove anche un programma del sistema o uno script, col permesso.
pub(super) fn parte(p: &Path) -> bool {
    let est = suffisso_minuscolo(p);
    let inizio = || {
        let mut b = [0u8; 4];
        fs::File::open(p).and_then(|mut f| f.read(&mut b)).map(|n| (b, n))
    };
    let di_windows = || est == ".exe" && inizio().is_ok_and(|(b, n)| n >= 2 && b.starts_with(b"MZ"));
    if ambiente::windows() {
        return di_windows();
    }
    if ambiente::mac() && est == ".app" {
        return p.is_dir();
    }
    if est == ".exe" {
        return di_windows();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // i dischi scritti da Windows danno il permesso a tutto: un file di dati non diventa un programma
        let da_programma = matches!(est.as_str(), "" | ".sh" | ".x86_64" | ".x86" | ".appimage" | ".bin");
        // ELF, script, Mach-O (una sola architettura o piu' d'una)
        let e_un_programma = |b: [u8; 4]| {
            b.starts_with(b"#!") || matches!(&b, b"\x7fELF" | [0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe])
        };
        da_programma
            && fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            && inizio().is_ok_and(|(b, _)| e_un_programma(b))
    }
    #[cfg(not(unix))]
    false
}

/// Il programma principale di una cartella: il piu' in alto, meglio se si chiama come lei, poi il piu' grosso.
/// `parte`: quali file sono programmi.
pub(super) fn programma_di(cartella: &Path, parte: &dyn Fn(&Path) -> bool, ferma: &Ferma) -> Option<PathBuf> {
    let intero = nome(cartella);
    let suo = anticheat::chiave(&intero);
    let mut giro = vec![cartella.to_path_buf()];
    let mut viste = 0;
    for _ in 0..LIVELLI {
        let (mut sotto, mut buoni) = (Vec::new(), Vec::new());
        for d in giro {
            viste += 1;
            if ferma.richiesto() || viste > CARTELLE {
                break;
            }
            for v in fs::read_dir(&d).into_iter().flatten().flatten() {
                let Ok(tipo) = v.file_type() else { continue };
                let (p, n) = (v.path(), v.file_name().to_string_lossy().to_lowercase());
                if di_servizio(&n, &suo) {
                    continue;
                }
                if (tipo.is_file() || (tipo.is_dir() && n.ends_with(".app"))) && parte(&p) {
                    buoni.push((somiglia(&p, &intero), fs::metadata(&p).map_or(0, |m| m.len()), p));
                } else if tipo.is_dir() {
                    sotto.push(p);
                }
            }
        }
        if let Some(migliore) = buoni.into_iter().max() {
            return Some(migliore.2);
        }
        giro = sotto;
    }
    None
}

/// I giochi di una cartella che ne contiene tanti, uno per cartella; una che a sua volta ne raccoglie altri si
/// apre anche lei. `noti`: quelli che l'elenco ha gia'. Se non ce n'e', puo' essere lei stessa un gioco.
pub fn cerca_in(cartella: &Path, noti: &[Gioco], ferma: &Ferma) -> Esito<Vec<AMano>> {
    let dentro = sottocartelle(cartella)?;
    // un negozio puo' tenere i suoi giochi qui sotto (`steamapps/common`): quelli li sa gia'. Uno aggiunto a mano
    // che non c'e' piu' invece non nasconde quello che ha preso il suo posto
    let vivi = noti.iter().filter(|g| !(g.negozio == Negozio::AMano && matches!(g.stato, Stato::Manca | Stato::SenzaProgramma)));
    let sue: Vec<(PathBuf, bool)> = vivi.map(|g| (PathBuf::from(chiave(&g.cartella)), g.mista)).collect();
    let programmi: Vec<String> = noti.iter().filter_map(|g| g.programma.as_deref()).map(chiave).collect();
    let gia = |c: &Path| {
        let c = PathBuf::from(chiave(c));
        sue.iter().any(|(n, mista)| n.starts_with(&c) || (!mista && c.starts_with(n)))
    };
    let mut out = Vec::new();
    let quella = |c: &Path, out: &mut Vec<AMano>| {
        let trovato = app_del_mac(c).or_else(|| {
            let programma = programma_di(c, &parte, ferma).filter(|p| !programmi.contains(&chiave(p)))?;
            let app = suffisso_minuscolo(&programma) == ".app" && c == cartella;
            let suo = if app { senza_estensione(&programma) } else { nome(c) };
            Some(AMano { nome: suo, cartella: c.to_path_buf(), sua: !di_tutto(c), programma, ultima: None })
        });
        out.extend(trovato.filter(si_scrive));
    };
    for c in &dentro {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        if app_del_mac(c).is_none() && !con_programma(c) && raccolta(c) {
            for s in sottocartelle(c).unwrap_or_default().iter().filter(|s| !gia(s)) {
                quella(s, &mut out);
            }
        } else if !gia(c) {
            quella(c, &mut out);
        }
    }
    if out.is_empty() && !gia(cartella) && !di_tutto(cartella) {
        quella(cartella, &mut out);
    }
    if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(out) }
}

#[cfg(test)]
mod prove {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::ambiente::Sistema;
    use crate::giochi::registro::{Finto, Ramo, Registro};
    use crate::prova::Prova;

    /// Il sistema vero, senza negozi.
    fn vuoto(p: &Prova) -> Arc<Finto> {
        p.casa(&p.d.join("casa"));
        for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME"] {
            p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
        }
        p.innesta("spazio.unita", Vec::<crate::spazio::disco::Unita>::new());
        let reg = Arc::new(Finto::default());
        let come: Arc<dyn Registro> = reg.clone();
        p.innesta("giochi.registro", come);
        reg
    }

    /// Un programma che questo sistema farebbe partire. `rel` senza estensione; `peso` in byte.
    fn programma(p: &Prova, rel: &str, peso: usize) -> PathBuf {
        let mut dati = vec![b'x'; peso.max(2)];
        dati[..2].copy_from_slice(if cfg!(windows) { b"MZ" } else { b"#!" });
        let f = p.file_byte(&if cfg!(windows) { format!("{rel}.exe") } else { rel.to_string() }, &dati);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        }
        f
    }

    fn tutti() -> Vec<Gioco> {
        super::super::trova().giochi
    }

    fn trovati(v: &[AMano]) -> Vec<(&str, String)> {
        v.iter().map(|g| (g.nome.as_str(), g.programma.file_stem().unwrap().to_string_lossy().into_owned())).collect()
    }

    #[test]
    fn si_aggiunge_si_avvia_e_si_toglie() {
        let p = Prova::nuova();
        vuoto(&p);
        let partiti = Arc::new(Mutex::new(Vec::new()));
        let l = partiti.clone();
        let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
            l.lock().unwrap().push(x.to_path_buf());
            Ok(())
        });
        p.innesta("processo.apri", finto);
        let exe = programma(&p, "Giochi/Perla/perla", 10);
        assert_eq!(aggiungi(vec![proposta(&exe)]).unwrap(), 1);
        let mut v = tutti();
        assert_eq!((v.len(), v[0].nome.as_str(), v[0].negozio, v[0].stato, v[0].mista), (1, "Perla", Negozio::AMano, Stato::Pronto, false));
        super::super::completa(&mut v[0], &Ferma::nuovo());
        assert_eq!(v[0].byte, Some(10));
        // lo stesso programma un'altra volta: si aggiorna, non si raddoppia, e non perde la data
        avvia(&exe).unwrap();
        assert_eq!(*partiti.lock().unwrap(), std::slice::from_ref(&exe));
        assert_eq!(aggiungi(vec![AMano { nome: "Perla nera".into(), ..proposta(&exe) }]).unwrap(), 0);
        let v = tutti();
        assert_eq!((v.len(), v[0].nome.as_str()), (1, "Perla nera"));
        assert!(v[0].ultima.is_some_and(|u| u > 1_700_000_000));
        // il programma sparisce: resta scritto, e non parte
        fs::remove_file(&exe).unwrap();
        assert_eq!(tutti()[0].stato, Stato::SenzaProgramma);
        assert!(avvia(&exe).is_err());
        assert_eq!(partiti.lock().unwrap().len(), 1);
        assert!(togli(&exe).unwrap() && !togli(&exe).unwrap());
        assert!(tutti().is_empty() && exe.parent().unwrap().is_dir());
    }

    #[test]
    fn un_elenco_rovinato_si_dice_e_non_si_riscrive() {
        let p = Prova::nuova();
        vuoto(&p);
        fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        fs::write(file(), "[{\"nome\": \"Perla\",").unwrap();
        assert_eq!(super::super::trova().non_letti, [file()]);
        let exe = programma(&p, "Giochi/Perla/perla", 10);
        assert!(aggiungi(vec![proposta(&exe)]).is_err() && togli(&exe).is_err());
        assert_eq!(fs::read_to_string(file()).unwrap(), "[{\"nome\": \"Perla\",");
    }

    #[test]
    fn la_cartella_proposta_e_quella_del_gioco() {
        let p = Prova::nuova();
        vuoto(&p);
        let di = |rel: &str| {
            let x = proposta(&programma(&p, rel, 10));
            (x.nome, x.cartella.strip_prefix(&p.d).unwrap().to_string_lossy().replace('\\', "/"), x.sua)
        };
        assert_eq!(di("Giochi/Uno/uno"), ("Uno".into(), "Giochi/Uno".into(), true));
        assert_eq!(di("Giochi/Due/bin/x64/g"), ("Due".into(), "Giochi/Due".into(), true));
        // Unreal: `Engine` sta accanto alla cartella del progetto
        p.file("Giochi/Tre/Engine/x.txt", "");
        assert_eq!(di("Giochi/Tre/Progetto/Binaries/Win64/Progetto-Win64-Shipping"), ("Tre".into(), "Giochi/Tre".into(), true));
        // in Download c'e' di tutto: il nome e' quello del programma e la cartella non e' sua
        assert_eq!(di("casa/Download/quattro"), ("quattro".into(), "casa/Download".into(), false));
        assert_eq!(di("casa/Download/bin/cinque"), ("bin".into(), "casa/Download/bin".into(), true));
    }

    /// Aggiornato a mano, il programma si chiama in un altro modo: la voce vecchia non toglie la cartella alla nuova.
    #[test]
    fn il_programma_che_cambia_nome() {
        let p = Prova::nuova();
        vuoto(&p);
        aggiungi(vec![proposta(&programma(&p, "G/Perla/Perla 10", 10))]).unwrap();
        fs::remove_file(&tutti()[0].id).unwrap();
        programma(&p, "G/Perla/Perla 11", 10);
        let v = cerca_in(&p.d.join("G"), &tutti(), &Ferma::nuovo()).unwrap();
        assert_eq!(trovati(&v), [("Perla", "Perla 11".to_string())]);
        aggiungi(v).unwrap();
        let v: Vec<_> = tutti().into_iter().map(|g| (g.stato, g.mista)).collect();
        assert!(v.contains(&(Stato::Pronto, false)) && v.contains(&(Stato::SenzaProgramma, false)), "{v:?}");
    }

    /// Un programma sciolto in mezzo alle cartelle degli altri giochi non si prende la cartella di tutti.
    #[test]
    fn sciolto_in_una_raccolta() {
        let p = Prova::nuova();
        vuoto(&p);
        let exe = programma(&p, "Roba/perla", 10);
        programma(&p, "Roba/Alfa/alfa", 10);
        assert_eq!((proposta(&exe).nome.as_str(), proposta(&exe).sua), ("Roba", true), "con una cartella sola puo' essere il suo editor");
        programma(&p, "Roba/Beta/beta", 10);
        assert_eq!((proposta(&exe).nome.as_str(), proposta(&exe).sua), ("perla", false));
        // si chiama come la cartella: e' sua, con quello che ci sta dentro
        assert!(proposta(&programma(&p, "Roba/roba", 10)).sua);
        // il Desktop dentro OneDrive resta il Desktop
        p.ambiente("OneDrive", Some(&p.d.join("Nuvola").display().to_string()));
        let x = proposta(&programma(&p, "Nuvola/Desktop/gemma", 10));
        assert_eq!((x.nome.as_str(), x.sua), ("gemma", false));
    }

    /// Il VAC lo sa solo Steam: vale anche per il programma messo a mano nella sua cartella, che ha un altro nome.
    #[test]
    fn dentro_un_gioco_vale_quello_che_ha_detto_steam() {
        let p = Prova::nuova();
        vuoto(&p);
        fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        fs::write(ambiente::cartella_dati().join("giochi_online.json"), r#"{"per_id":{"9999930":{"gioca":"Contro","vac":true,"nel_sistema":true,"dichiarato":"?"}}}"#).unwrap();
        let exe = programma(&p, "Fuori/mod", 10);
        aggiungi(vec![proposta(&exe)]).unwrap();
        let mut out = Trovati {
            giochi: vec![Gioco { nome: "Finto".into(), id: "9999930".into(), cartella: p.d.join("Fuori"), ..Default::default() }],
            ..Default::default()
        };
        super::super::online::riporta(&mut out.giochi);
        trova(&mut out);
        let mio = out.giochi.last().unwrap();
        assert_eq!((mio.negozio, &mio.anticheat[..], mio.online), (Negozio::AMano, &["VAC".to_string()][..], out.giochi[0].online));
        assert!(mio.online.is_some() && mio.driver);
    }

    /// Quello che sta dentro un gioco di un negozio ha il suo anti-cheat, anche se nella cartella non se ne vede.
    #[test]
    fn dentro_un_gioco_vale_il_suo_anticheat() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        let reg = vuoto(&p);
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
        p.file("Steam/steamapps/appmanifest_730.acf", "\"AppState\"\n{\n\"appid\" \"730\"\n\"name\" \"Uno\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Uno\"\n}\n");
        let exe = programma(&p, "Steam/steamapps/common/Uno/game/bin/win64/x", 10);
        aggiungi(vec![proposta(&exe)]).unwrap();
        let mut g = tutti().into_iter().find(|g| g.negozio == Negozio::AMano).unwrap();
        super::super::riconosci(&mut g, &Ferma::nuovo());
        assert!(g.mista && g.anticheat == ["VAC"], "{:?}", g.anticheat);
    }

    /// Un disco intero non e' di un gioco solo, nemmeno se lo si dice.
    #[test]
    fn la_cartella_di_tutti_non_diventa_sua() {
        let p = Prova::nuova();
        vuoto(&p);
        let exe = programma(&p, "g", 10);
        let radice = exe.ancestors().last().unwrap().to_path_buf();
        aggiungi(vec![AMano { nome: "G".into(), programma: exe, cartella: radice, sua: true, ultima: None }]).unwrap();
        assert!(tutti()[0].mista);
    }

    #[test]
    fn dentro_la_cartella_di_un_altro_la_cartella_e_dell_altro() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        let reg = vuoto(&p);
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
        p.file("Steam/steamapps/appmanifest_9999920.acf", "\"AppState\"\n{\n\"appid\" \"9999920\"\n\"name\" \"Drago\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Drago\"\n}\n");
        let mod_ = programma(&p, "Steam/steamapps/common/Drago/mod", 10);
        aggiungi(vec![proposta(&mod_), proposta(&programma(&p, "Giochi/Solo/solo", 10))]).unwrap();
        let v = tutti();
        let di = |n: Negozio| v.iter().filter(|g| g.negozio == n).map(|g| (g.nome.as_str(), g.mista)).collect::<Vec<_>>();
        assert_eq!(di(Negozio::Steam), [("Drago", false)]);
        assert_eq!(di(Negozio::AMano), [("Drago", true), ("Solo", false)]);
    }

    /// Un gioco di Windows copiato su Linux: tutto ha il permesso, ma i dati non sono programmi.
    #[cfg(unix)]
    #[test]
    fn i_file_di_dati_col_permesso_non_sono_programmi() {
        use std::os::unix::fs::PermissionsExt;
        let p = Prova::nuova();
        vuoto(&p);
        let tutto = |rel: &str, dati: &[u8]| {
            let f = p.file_byte(rel, dati);
            fs::set_permissions(&f, fs::Permissions::from_mode(0o777)).unwrap();
        };
        tutto("G/Tazza/Tazza.exe", b"MZ..");
        tutto("G/Tazza/Tazza_Data/level46", &[0u8; 9000]);
        tutto("G/Tazza/Tazza OST MP3/.DS_Store", &[0, 0, 0, 1, b'B']);
        tutto("G/Spedizione/Engine/Renderer/TessellationTable.bin", &[7u8; 9000]);
        tutto("G/Spedizione/Spedizione.exe", b"MZ..");
        tutto("G/Nativo/nativo", b"\x7fELF....");
        let v = cerca_in(&p.d.join("G"), &[], &Ferma::nuovo()).unwrap();
        let voluti = [("Nativo", "nativo"), ("Spedizione", "Spedizione"), ("Tazza", "Tazza")];
        assert_eq!(trovati(&v), voluti.map(|(a, b)| (a, b.to_string())));
    }

    #[test]
    fn il_nome_vale_anche_coi_numeri_romani_e_con_le_iniziali() {
        let si = |p: &str, c: &str| somiglia(Path::new(p), c);
        assert!(si("Hades2.exe", "Hades II") && si("SWGR.exe", "STAR WARS - Galactic Racer"));
        assert!(!si("F10.exe", "Hades II") && !si("Launcher.exe", "STAR WARS - Galactic Racer"));
        // due iniziali sono troppo poche per dire che e' lui
        assert!(!si("XY.exe", "Xeno York"));
    }

    #[test]
    fn in_una_cartella_di_giochi_uno_per_cartella() {
        let p = Prova::nuova();
        vuoto(&p);
        programma(&p, "G/Alfa/alfa", 10);
        programma(&p, "G/Alfa/strumento", 900); // piu' grosso, ma non si chiama come il gioco
        programma(&p, "G/Alfa/unins000", 5000);
        programma(&p, "G/Beta/redist/vc_redist", 9000);
        programma(&p, "G/Beta/piccolo", 10);
        programma(&p, "G/Beta/grosso", 500);
        programma(&p, "G/Gamma/Progetto/Binaries/Win64/Gamma-Win64-Shipping", 700);
        programma(&p, "G/Observer/observer", 10); // «server» fa parte del nome
        programma(&p, "G/Observer/CrashReport", 800);
        p.file("G/Musica/brano.mp3", "x");
        p.file("G/Finto/finto.exe", "non e' un programma");
        let v = cerca_in(&p.d.join("G"), &[], &Ferma::nuovo()).unwrap();
        let voluti = [("Alfa", "alfa"), ("Beta", "grosso"), ("Gamma", "Gamma-Win64-Shipping"), ("Observer", "observer")];
        assert_eq!(trovati(&v), voluti.map(|(a, b)| (a, b.to_string())));
        assert!(v.iter().all(|g| g.sua && g.programma.starts_with(&g.cartella)));
        // aggiunti: la seconda volta non c'e' piu' niente di nuovo
        assert_eq!(aggiungi(v).unwrap(), 4);
        assert!(cerca_in(&p.d.join("G"), &tutti(), &Ferma::nuovo()).unwrap().is_empty());
        programma(&p, "G/Nuovo/nuovo", 10);
        assert_eq!(trovati(&cerca_in(&p.d.join("G"), &tutti(), &Ferma::nuovo()).unwrap()), [("Nuovo", "nuovo".to_string())]);
    }

    /// `D:\\` con dentro `D:\\Giochi`: si apre anche quella, invece di farne un gioco solo.
    #[test]
    fn una_raccolta_dentro_un_altra() {
        let p = Prova::nuova();
        vuoto(&p);
        for n in ["Indie/Uno/uno", "Indie/Due/due", "Gamma/Progetto/Binaries/Win64/Gamma-Win64-Shipping", "Perla/bin/perla", "Lancia/game/x", "Lancia/launcher/y"] {
            programma(&p, &format!("G/{n}"), 10);
        }
        let v = cerca_in(&p.d.join("G"), &[], &Ferma::nuovo()).unwrap();
        assert_eq!(v.iter().map(|g| g.nome.as_str()).collect::<Vec<_>>(), ["Gamma", "Due", "Uno", "Lancia", "Perla"]);
        // uno gia' aggiunto non nasconde gli altri della sua raccolta
        aggiungi(v.into_iter().filter(|g| g.nome == "Uno").collect()).unwrap();
        let v = cerca_in(&p.d.join("G"), &tutti(), &Ferma::nuovo()).unwrap();
        assert_eq!(v.iter().map(|g| g.nome.as_str()).collect::<Vec<_>>(), ["Gamma", "Due", "Lancia", "Perla"]);
    }

    /// Su Linux un nome puo' non essere testo: si salta quello, e gli altri si aggiungono.
    #[cfg(target_os = "linux")]
    #[test]
    fn un_nome_che_non_e_testo() {
        use std::os::unix::ffi::OsStrExt;
        let p = Prova::nuova();
        vuoto(&p);
        programma(&p, "G/Uno/uno", 10);
        let strana = p.d.join("G").join(std::ffi::OsStr::from_bytes(b"caff\xe8"));
        fs::rename(programma(&p, "G/Due/due", 10).parent().unwrap(), &strana).unwrap();
        assert_eq!(trovati(&cerca_in(&p.d.join("G"), &[], &Ferma::nuovo()).unwrap()), [("Uno", "uno".to_string())]);
        assert!(aggiungi(vec![proposta(&strana.join("due"))]).is_err());
        assert!(tutti().is_empty());
    }

    #[test]
    fn la_cartella_puo_essere_lei_il_gioco() {
        let p = Prova::nuova();
        vuoto(&p);
        programma(&p, "G/Solo/solo", 10);
        p.file("G/Solo/dati/x.pak", "x");
        let v = cerca_in(&p.d.join("G/Solo"), &[], &Ferma::nuovo()).unwrap();
        assert_eq!(trovati(&v), [("Solo", "solo".to_string())]);
        aggiungi(v).unwrap();
        assert!(cerca_in(&p.d.join("G/Solo"), &tutti(), &Ferma::nuovo()).unwrap().is_empty());
        let ferma = Ferma::nuovo();
        ferma.ferma();
        assert!(matches!(cerca_in(&p.d.join("G"), &[], &ferma), Err(Errore::Annullato)));
        assert!(cerca_in(&p.d.join("G/manca"), &[], &Ferma::nuovo()).is_err());
    }

    /// Un gioco aggiunto a mano in Download non nasconde quelli che ci arrivano dopo, ognuno nella sua cartella.
    #[test]
    fn uno_in_download_non_nasconde_gli_altri() {
        let p = Prova::nuova();
        vuoto(&p);
        aggiungi(vec![proposta(&programma(&p, "casa/Download/uno", 10))]).unwrap();
        programma(&p, "casa/Download/Due/due", 10);
        let v = cerca_in(&p.d.join("casa/Download"), &tutti(), &Ferma::nuovo()).unwrap();
        assert_eq!(trovati(&v), [("Due", "due".to_string())]);
        // e una volta aggiunto la sua cartella e' solo sua
        aggiungi(v).unwrap();
        assert_eq!(tutti().iter().map(|g| (g.nome.as_str(), g.mista)).collect::<Vec<_>>(), [("Due", false), ("uno", true)]);
    }

    /// Steam su Windows scrive la sua cartella tutta in minuscolo.
    #[cfg(windows)]
    #[test]
    fn lo_stesso_percorso_scritto_in_due_modi() {
        let p = Prova::nuova();
        let exe = programma(&p, "Giochi/Perla/perla", 10);
        let minuscola = PathBuf::from(p.d.join("Giochi").join("Perla").to_string_lossy().to_lowercase());
        assert!(super::super::dentro(&exe, &minuscola) && !super::super::dentro(&exe, &p.d.join("Giochi").join("Per")));
    }
}
