// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! File temporanei e cache: quanto pesano e, per i posti spuntati, via per sempre (nel Cestino
//! continuerebbero a occupare spazio; sono file che i programmi rifanno da soli).
//!
//! Per questo le regole sono strette:
//! - solo un elenco CHIUSO di posti, tutti dentro le cartelle dell'utente; mai una cartella scelta;
//! - collegamenti mai seguiti e mai cancellati; cartelle del posto sempre tenute;
//! - nella cartella dei temporanei solo i file vecchi di almeno un giorno (Windows) o una settimana
//!   (Linux e Mac, dove un file aperto si puo' cancellare sotto i piedi del programma);
//! - un file in uso si salta e si conta, senza errori.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::ambiente::{self, variabile_piena};
use crate::base::{Avanzamento, Esito, Ferma};
use crate::lingua::t;
use crate::sicuro::collegamento;
use crate::spazio::disco::{dentro_sistema, intoccabile};

const GIORNO: Duration = Duration::from_secs(86_400);

/// Un posto da pulire.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Posto {
    pub nome: String,
    /// cosa succede a pulirlo, in una riga
    pub effetto: String,
    pub cartelle: Vec<PathBuf>,
    /// solo i file piu' vecchi di cosi'
    pub eta: Duration,
    /// spuntato di partenza
    pub consigliato: bool,
    pub byte: u64,
    pub file: usize,
}

/// Cartelle col profilo in mezzo: `base/<profilo>/<sotto>` per ogni profilo.
fn per_profilo(base: &Path, sotto: &[&str]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for p in fs::read_dir(base).into_iter().flatten().flatten().map(|x| x.path()) {
        v.extend(sotto.iter().map(|s| p.join(s)).filter(|c| c.is_dir()));
    }
    v
}

/// Le cartelle della cache di Chrome, Edge, Brave, Chromium e Firefox.
fn navigatori(locale: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let dentro = ["Cache", "Code Cache", "GPUCache"];
    for b in [
        "Google/Chrome/User Data",
        "Microsoft/Edge/User Data",
        "BraveSoftware/Brave-Browser/User Data",
        "Google/Chrome",
        "BraveSoftware/Brave-Browser",
        "Microsoft Edge",
        "google-chrome",
        "chromium",
        "microsoft-edge",
    ] {
        v.extend(per_profilo(&locale.join(b), &dentro));
    }
    v.extend(per_profilo(&locale.join("Mozilla/Firefox/Profiles"), &["cache2", "startupCache"]));
    v.extend(per_profilo(&locale.join("Firefox/Profiles"), &["cache2", "startupCache"]));
    v.extend(per_profilo(&locale.join("mozilla/firefox"), &["cache2", "startupCache"]));
    v
}

/// L'elenco chiuso dei posti per questo sistema (solo quelli che ci sono).
fn posti() -> Vec<Posto> {
    if let Some(finti) = crate::innesto!("temporanei.posti", Vec<Posto>) {
        return finti;
    }
    let casa = ambiente::casa();
    let windows = ambiente::windows();
    let mac = ambiente::mac();
    // la cartella delle cache dell'utente
    let locale = if windows {
        variabile_piena("LOCALAPPDATA").map_or_else(|| casa.join("AppData/Local"), PathBuf::from)
    } else if mac {
        casa.join("Library/Caches")
    } else {
        variabile_piena("XDG_CACHE_HOME").map_or_else(|| casa.join(".cache"), PathBuf::from)
    };
    let l = |nomi: &[&str]| -> Vec<PathBuf> { nomi.iter().map(|n| locale.join(n)).collect() };
    let posto = |nome: String, effetto: String, cartelle: Vec<PathBuf>, consigliato: bool| Posto {
        nome,
        effetto,
        cartelle,
        consigliato,
        ..Posto::default()
    };
    let rifa = || t("i programmi la rifanno da soli");
    let mut v = vec![Posto {
        eta: GIORNO * 7,
        ..posto(t("File temporanei"), t("solo quelli vecchi, che nessuno usa più"), temporanee(), true)
    }];
    v.push(posto(
        t("Cache dei browser"),
        t("i siti già visti si ricaricano da capo la prima volta; password e cronologia restano"),
        navigatori(&locale),
        true,
    ));
    if windows {
        v.push(posto(
            t("Rapporti di errore"),
            t("servono solo a chi ripara i programmi"),
            l(&["CrashDumps", "Microsoft/Windows/WER/ReportArchive", "Microsoft/Windows/WER/ReportQueue"]),
            true,
        ));
        v.push(posto(
            t("Cache della scheda video"),
            t("i giochi ci mettono di più al primo avvio"),
            l(&[
                "D3DSCache", "NVIDIA/DXCache", "NVIDIA/GLCache", "AMD/DxCache", "AMD/DxcCache", "AMD/Dx9Cache", "AMD/VkCache",
                "AMD/OglCache",
            ])
            .into_iter()
            // i driver di oggi la tengono anche qui
            .chain(
                ["AMD/DxCache", "NVIDIA/DXCache", "NVIDIA/PerDriverVersion/DXCache", "Intel/ShaderCache"]
                    .iter()
                    .map(|c| casa.join("AppData/LocalLow").join(c)),
            )
            .collect(),
            false,
        ));
        v.push(posto(
            t("Cache degli strumenti per programmatori"),
            t("i pacchetti si riscaricano quando servono"),
            l(&["pip/Cache", "npm-cache/_cacache", "Yarn/Cache", "go-build", "NuGet/v3-cache"]),
            false,
        ));
    } else {
        if !mac {
            v.push(posto(t("Miniature delle immagini"), rifa(), l(&["thumbnails"]), true));
            v.push(posto(t("Cache della scheda video"), rifa(), l(&["mesa_shader_cache", "nvidia/GLCache"]), false));
        } else {
            v.push(posto(
                t("Rapporti di errore"),
                t("servono solo a chi ripara i programmi"),
                vec![casa.join("Library/Logs/DiagnosticReports")],
                true,
            ));
        }
        v.push(posto(
            t("Cache degli strumenti per programmatori"),
            t("i pacchetti si riscaricano quando servono"),
            l(&["pip", "yarn", "go-build", "Homebrew/downloads"])
                .into_iter()
                .chain([casa.join(".npm/_cacache")])
                .collect(),
            false,
        ));
    }
    for p in &mut v {
        p.cartelle.retain(|c| buona(c));
    }
    v.retain(|p| !p.cartelle.is_empty());
    v
}

/// La cartella dei temporanei dell'utente; si accetta solo se il nome lo dice (una variabile TEMP
/// storta che punta altrove non deve far cancellare niente).
fn temporanee() -> Vec<PathBuf> {
    let c = std::env::temp_dir();
    let nome = crate::base::testo(&c).to_lowercase();
    let giusta = nome.split(['/', '\\']).any(|x| matches!(x, "temp" | "tmp" | "t"));
    if giusta { vec![c] } else { Vec::new() }
}

/// Esiste, e' una cartella vera e non e' una del sistema o la radice di un disco.
fn buona(c: &Path) -> bool {
    c.is_dir() && !collegamento(c) && !intoccabile(c) && !dentro_sistema(c)
}

/// La data piu' recente fra modifica, creazione, arrivo e ultima lettura: un file estratto da un
/// archivio porta la data vecchia dell'archivio, ma e' appena nato; uno letto ieri serve ancora.
fn recente(p: &Path, m: &fs::Metadata) -> Option<SystemTime> {
    let modifica = m.modified().ok()?;
    let date = [m.created().ok(), crate::sicuro::cambiato(p, m), m.accessed().ok().filter(|_| m.is_file())];
    Some(date.into_iter().flatten().fold(modifica, SystemTime::max))
}

/// Qualcuno sta usando la cartella? Basta un file recente o tenuto aperto: un programma che scompatta
/// i suoi pezzi nei temporanei li vuole tutti, anche quelli che ha gia' letto.
fn viva(c: &Path, limite: SystemTime, ferma: &Ferma) -> bool {
    for v in fs::read_dir(c).into_iter().flatten().flatten() {
        if ferma.richiesto() {
            return true;
        }
        let p = v.path();
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if collegamento(&p) {
            continue;
        }
        if m.is_dir() {
            if viva(&p, limite, ferma) {
                return true;
            }
        } else if recente(&p, &m).is_none_or(|q| q > limite) || in_uso(&p) {
            return true;
        }
    }
    false
}

/// Windows: un programma tiene il file (anche una libreria caricata): non si lascia aprire in
/// scrittura. Altrove non si sa: bastano le date.
#[cfg(windows)]
fn in_uso(p: &Path) -> bool {
    // 32 e 33: «usato da un altro processo»
    fs::OpenOptions::new().write(true).open(p).is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
}

#[cfg(not(windows))]
fn in_uso(_: &Path) -> bool {
    false
}

/// Passa su un posto. Con un limite di eta' (i file temporanei) ogni cartella di primo livello si
/// toglie solo se e' tutta vecchia e nessuno la usa.
fn giro_posto(c: &Path, p: &Posto, ferma: &Ferma, via: &mut dyn FnMut(&Path, u64), vuote: bool) {
    let limite = limite(p);
    if p.eta.is_zero() {
        return giro(c, limite, ferma, via, vuote);
    }
    let vive: std::collections::HashSet<PathBuf> = fs::read_dir(c)
        .into_iter()
        .flatten()
        .flatten()
        .map(|x| x.path())
        .filter(|x| x.is_dir() && !collegamento(x) && viva(x, limite, ferma))
        .collect();
    giro_salvo(c, limite, ferma, via, vuote, &vive);
}

/// Passa su ogni file che si puo' togliere; `via` dice se e' andata.
fn giro(c: &Path, limite: SystemTime, ferma: &Ferma, via: &mut dyn FnMut(&Path, u64), vuote: bool) {
    giro_salvo(c, limite, ferma, via, vuote, &std::collections::HashSet::new());
}

fn giro_salvo(
    c: &Path,
    limite: SystemTime,
    ferma: &Ferma,
    via: &mut dyn FnMut(&Path, u64),
    vuote: bool,
    salve: &std::collections::HashSet<PathBuf>,
) {
    for v in fs::read_dir(c).into_iter().flatten().flatten() {
        if ferma.richiesto() {
            return;
        }
        let p = v.path();
        // i metadati del collegamento, non di quello a cui punta
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if collegamento(&p) || salve.contains(&p) {
            continue;
        }
        if m.is_dir() {
            giro(&p, limite, ferma, via, vuote);
            if vuote && recente(&p, &m).is_some_and(|q| q <= limite) {
                let _ = fs::remove_dir(&p); // riesce solo se e' vuota
            }
        } else if m.is_file() && recente(&p, &m).is_some_and(|q| q <= limite) {
            via(&p, m.len());
        }
    }
}

fn limite(p: &Posto) -> SystemTime {
    SystemTime::now().checked_sub(p.eta).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// I posti con quanto pesano adesso, i piu' grossi prima; quelli vuoti non si mostrano.
pub fn misura(ferma: &Ferma, avanzamento: Avanzamento) -> Esito<Vec<Posto>> {
    let mut v = posti();
    let quanti = v.len();
    for (i, p) in v.iter_mut().enumerate() {
        let (mut byte, mut file) = (0u64, 0usize);
        for c in &p.cartelle {
            giro_posto(
                c,
                p,
                ferma,
                &mut |_, n| {
                    byte = byte.saturating_add(n);
                    file += 1;
                },
                false,
            );
        }
        (p.byte, p.file) = (byte, file);
        if let Some(a) = avanzamento {
            a(i + 1, quanti);
        }
    }
    if ferma.richiesto() {
        return Err(crate::Errore::Annullato);
    }
    v.retain(|p| p.file > 0);
    v.sort_by_key(|p| std::cmp::Reverse(p.byte));
    Ok(v)
}

/// Com'e' andata la pulizia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pulito {
    pub byte: u64,
    pub file: usize,
    /// in uso o senza permesso: restano
    pub saltati: usize,
}

/// Toglie i file dei posti scelti. I posti si rileggono dall'elenco chiuso: di `scelti` conta solo
/// il nome.
pub fn pulisci(scelti: &[String], ferma: &Ferma, avanzamento: Avanzamento) -> Pulito {
    let mut r = Pulito::default();
    for (i, p) in posti().iter().filter(|p| scelti.contains(&p.nome)).enumerate() {
        for c in &p.cartelle {
            giro_posto(
                c,
                p,
                ferma,
                &mut |f, n| match fs::remove_file(f) {
                    Ok(()) => {
                        r.byte = r.byte.saturating_add(n);
                        r.file += 1;
                    }
                    Err(_) => r.saltati += 1,
                },
                true,
            );
        }
        if let Some(a) = avanzamento {
            a(i + 1, scelti.len());
        }
    }
    r
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    fn invecchia(p: &Path, giorni: u64) {
        let f = fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - GIORNO * u32::try_from(giorni).unwrap()).unwrap();
    }

    #[test]
    fn misura_e_pulisce_solo_i_posti_scelti() {
        let p = Prova::nuova();
        p.file("cache/a/uno.bin", &"x".repeat(1000));
        p.file("cache/due.bin", &"x".repeat(500));
        p.file("altra/tre.bin", "xyz");
        let posto = |nome: &str, c: &str| Posto { nome: nome.into(), cartelle: vec![p.d.join(c)], ..Posto::default() };
        p.innesta("temporanei.posti", vec![posto("A", "cache"), posto("B", "altra")]);
        let v = misura(&Ferma::nuovo(), None).unwrap();
        assert_eq!(v.iter().map(|x| (x.nome.as_str(), x.byte, x.file)).collect::<Vec<_>>(), vec![("A", 1500, 2), ("B", 3, 1)]);
        let r = pulisci(&["A".into(), "inventato".into()], &Ferma::nuovo(), None);
        assert_eq!(r, Pulito { byte: 1500, file: 2, saltati: 0 });
        assert!(p.d.join("cache").is_dir() && !p.d.join("cache/a").exists());
        assert!(p.d.join("altra/tre.bin").is_file());
    }

    #[test]
    fn i_file_giovani_e_i_collegamenti_restano() {
        let p = Prova::nuova();
        let fuori = p.file("fuori/prezioso.txt", "non toccare");
        // data di modifica vecchia ma file appena nato: resta (e' il caso di un archivio estratto)
        invecchia(&p.file("temp/estratto.txt", "x"), 400);
        let c = p.d.join("temp/link");
        let collegato = crate::prova::giunzione(&c, fuori.parent().unwrap());
        p.innesta(
            "temporanei.posti",
            vec![Posto { nome: "T".into(), cartelle: vec![p.d.join("temp")], eta: GIORNO, ..Posto::default() }],
        );
        assert!(misura(&Ferma::nuovo(), None).unwrap().is_empty());
        assert_eq!(pulisci(&["T".into()], &Ferma::nuovo(), None).file, 0);
        assert!(p.d.join("temp/estratto.txt").is_file());
        // senza limite di eta' il file va via, il collegamento e quello che c'e' dietro no
        p.innesta("temporanei.posti", vec![Posto { nome: "T".into(), cartelle: vec![p.d.join("temp")], ..Posto::default() }]);
        assert_eq!(pulisci(&["T".into()], &Ferma::nuovo(), None).file, 1);
        assert!(fuori.is_file());
        if collegato {
            assert!(fs::symlink_metadata(&c).is_ok());
            crate::prova::togli_giunzione(&c);
        }
    }

    #[test]
    fn i_posti_veri_sono_tutti_dell_utente() {
        let _p = Prova::nuova();
        for x in posti() {
            for c in x.cartelle {
                assert!(buona(&c), "{}", c.display());
            }
        }
        assert!(!buona(Path::new(if cfg!(windows) { "C:\\" } else { "/" })));
    }

    /// Un programma scompattato nei temporanei: un pezzo aperto salva anche gli altri.
    #[cfg(windows)]
    #[test]
    fn la_cartella_di_un_programma_aperto_resta_intera() {
        use std::os::windows::fs::FileTimesExt;
        let p = Prova::nuova();
        p.innesta("sicuro.senza_cambiato", true);
        let allora = SystemTime::now() - GIORNO * 30;
        for rel in ["t/_MEI1/certificati.pem", "t/_MEI1/pezzo.dll", "t/vecchia/a.txt", "t/mista/vecchio.txt"] {
            let f = fs::OpenOptions::new().write(true).open(p.file(rel, "x")).unwrap();
            f.set_times(fs::FileTimes::new().set_modified(allora).set_created(allora).set_accessed(allora)).unwrap();
        }
        p.file("t/mista/nuovo.txt", "x");
        let _aperto = fs::File::open(p.d.join("t/_MEI1/pezzo.dll")).unwrap();
        let _tenuto = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new().read(true).share_mode(1).open(p.d.join("t/_MEI1/pezzo.dll")).unwrap()
        };
        let posto = Posto { nome: "T".into(), cartelle: vec![p.d.join("t")], eta: GIORNO * 7, ..Posto::default() };
        p.innesta("temporanei.posti", vec![posto]);
        assert_eq!(pulisci(&["T".into()], &Ferma::nuovo(), None).file, 1);
        assert!(!p.d.join("t/vecchia/a.txt").exists());
        assert!(p.d.join("t/_MEI1/certificati.pem").is_file() && p.d.join("t/mista/vecchio.txt").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn un_file_in_uso_si_salta_e_si_conta() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = Prova::nuova();
        let f = p.file("c/aperto.bin", "x");
        let _tenuto = fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
        p.innesta("temporanei.posti", vec![Posto { nome: "C".into(), cartelle: vec![p.d.join("c")], ..Posto::default() }]);
        assert_eq!(pulisci(&["C".into()], &Ferma::nuovo(), None), Pulito { byte: 0, file: 0, saltati: 1 });
    }
}
