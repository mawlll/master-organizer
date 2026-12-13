// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi (`SchedaProgrammi` e `SchedaProgrammiLinux`): installa i programmi spuntati di un
//! elenco e aggiorna quelli già installati (con winget senza finestre, con la barra sul
//! programma). Su Windows l'installazione usa winget (in una finestra nera, con
//! lo script `organizer.ps1`), su Linux con apt o pacman (permessi da pkexec), su macOS con
//! Homebrew. Una sezione sola: il modo dipende dal sistema.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::aggiorna::coda::{self, Passo, Stati};
use organizer_core::aggiorna::urgenza::{self, Urgenza};
use organizer_core::lingua::segna;
use organizer_core::trasloco;
use organizer_core::{Errore, aggiorna, ambiente, pacchetti_linux as pl, processo, sicuro, t, tf};
use serde_json::Value;

use crate::tabella::{ARANCIONE, ROSSO};
use crate::tema::Palette;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

/// L'elenco iniziale e lo script d'installazione, dentro l'exe.
const PROGRAMMI_JSON: &[u8] = include_bytes!("../../../../../programs.json");
const PROGRAMMI_LINUX_JSON: &[u8] = include_bytes!("../../../../../programs_linux.json");
const ORGANIZER_PS1: &[u8] = include_bytes!("../../../../../organizer.ps1");

/// Le voci dell'elenco di partenza nascono senza spunta; quelle scritte dall'utente con.
fn spuntato(voce: &serde_json::Map<String, Value>) -> bool {
    voce.get("spuntato").and_then(Value::as_bool).unwrap_or(true)
}

/// L'elenco vuoto che le versioni prima creavano, mai toccato.
fn mai_toccato(f: &std::path::Path) -> bool {
    std::fs::read_to_string(f).is_ok_and(|testo| {
        let senza: String = testo.chars().filter(|c| !c.is_whitespace() && *c != '\u{feff}').collect();
        senza == r#"{"programmi":[]}"#
    })
}

/// Aggiunge a `dati` i programmi che mancano; dice quanti (`None`: l'elenco non ha `programmi`).
fn unisci(dati: &mut Value, fam: &str, programmi: &[trasloco::Programma]) -> Option<usize> {
    let chiave = if fam == "winget" { "id" } else { fam };
    let voci = dati.get_mut("programmi").and_then(Value::as_array_mut)?;
    let ci_sono: std::collections::HashSet<String> =
        voci.iter().filter_map(|v| v.get(chiave)?.as_str()).map(str::to_lowercase).collect();
    let prima = voci.len();
    for p in programmi.iter().filter(|p| !ci_sono.contains(&p.id.to_lowercase())) {
        let mut voce = serde_json::Map::new();
        voce.insert("nome".into(), Value::from(p.nome.clone()));
        voce.insert(chiave.into(), Value::from(p.id.clone()));
        // gli id dello Store non hanno il punto e stanno in un'altra fonte
        if fam == "winget" && !p.id.contains('.') {
            voce.insert("fonte".into(), Value::from("msstore"));
        }
        voci.push(Value::Object(voce));
    }
    Some(voci.len() - prima)
}

fn salva_elenco(f: &std::path::Path, dati: &Value) -> std::io::Result<()> {
    let nuovo = f.with_extension("json.nuovo");
    std::fs::write(&nuovo, serde_json::to_string_pretty(dati)? + "\n")?;
    std::fs::rename(nuovo, f)
}

/// Cosa mostra l'elenco adesso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vista {
    Elenco,
    Aggiornamenti,
}

/// Windows (winget) o gli altri sistemi (apt, pacman, brew; `None` = non supportato).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modo {
    Winget,
    Pacchetti { fam: Option<&'static str>, sistema: String },
}

pub struct Programmi {
    pub campi: Campi,
    pub tab: Tabella<String>,
    pub modo: Modo,
    /// Il file dell'elenco fuori da Windows (nella cartella dei dati); su Windows e' il campo «elenco».
    pub elenco: String,
    pub vista: Vista,
    caricato: bool,
    /// gli aggiornamenti da colorare (id -> perche')
    pub urgenze: HashMap<String, Urgenza>,
    /// a che punto e' l'aggiornamento di ogni programma
    pub stati: Stati,
    /// com'e' andato l'ultimo aggiornamento: detto insieme alla ricerca che segue
    riepilogo: Option<String>,
}

/// La riga sotto la nota: che cosa vogliono dire i colori e, mentre si aggiorna, «Ferma».
pub(super) fn legenda(ui: &mut Ui, p: &Palette, urgenze: &HashMap<String, Urgenza>, stati: &Stati, fermabile: bool) {
    let ha = |u: Urgenza| urgenze.values().any(|v| *v == u);
    ui.horizontal_wrapped(|ui| {
        if ha(Urgenza::Importante) {
            ui.label(RichText::new(t(ROSSO)).color(p.errore));
        }
        if ha(Urgenza::Vecchio) {
            ui.label(RichText::new(t(ARANCIONE)).color(p.avviso()));
        }
    });
    if fermabile && !stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
        ui.label(
            RichText::new(t(
                "«Ferma» annulla subito lo scaricamento; a installazione iniziata finisce quel programma e salta gli altri.",
            ))
            .color(p.tenue),
        );
    }
}

/// La cartella dell'exe (`_cartella_exe` di Python).
fn cartella_exe() -> PathBuf {
    if let Some(finta) = organizer_core::innesto!("programmi.cartella_exe", PathBuf) {
        return finta;
    }
    if cfg!(test) {
        // i collaudi aprono la finestra sui Programmi: niente elenco scritto accanto all'exe di prova
        return std::env::temp_dir().join("organizer-collaudi-exe");
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

impl Default for Programmi {
    fn default() -> Self {
        if ambiente::windows() { Programmi::winget() } else { Programmi::linux() }
    }
}

/// Gli ultimi 600 caratteri dell'errore (o dell'uscita) di un comando.
fn coda(u: &processo::Uscita) -> String {
    let testo = if u.err.trim().is_empty() { u.out.trim() } else { u.err.trim() };
    let n = testo.chars().count();
    testo.chars().skip(n.saturating_sub(600)).collect()
}

/// `subprocess.run(cmd)`: codice e coda; un programma che non parte e' un codice 127.
pub(crate) fn esegui(cmd: &[String]) -> (i32, String) {
    match processo::esegui_con(cmd, &processo::Opzioni::default()) {
        Ok(u) => (u.codice.unwrap_or(-1), coda(&u)),
        Err(e) => (127, e.to_string()),
    }
}

impl Programmi {
    pub fn winget() -> Self {
        Self::nuova(Modo::Winget, cartella_exe().join("programs.json"))
    }

    /// Linux o macOS: la famiglia e il nome letti dal sistema.
    pub fn linux() -> Self {
        Self::pacchetti(pl::famiglia(None), pl::nome_sistema(None))
    }

    pub fn pacchetti(fam: Option<&'static str>, sistema: String) -> Self {
        Self::nuova(Modo::Pacchetti { fam, sistema }, ambiente::cartella_dati().join("programs_linux.json"))
    }

    fn nuova(modo: Modo, elenco: PathBuf) -> Self {
        let tab = match modo {
            Modo::Winget => Tabella::new(&["programma", "id winget", "fonte"], &[300.0, 360.0, 100.0]),
            Modo::Pacchetti { .. } => Tabella::new(&["programma", "pacchetto", "stato"], &[300.0, 300.0, 160.0]),
        };
        let campi = match modo {
            Modo::Winget => Campi::nuovi().con_testo("elenco", &elenco.display().to_string()),
            Modo::Pacchetti { .. } => Campi::nuovi(),
        };
        Programmi {
            campi,
            tab,
            modo,
            elenco: elenco.display().to_string(),
            vista: Vista::Elenco,
            caricato: false,
            urgenze: HashMap::new(),
            riepilogo: None,
            stati: Stati::default(),
        }
    }

    /// La famiglia degli aggiornamenti: winget, apt, dnf, zypper, pacman o brew.
    fn fam(&self) -> Option<&'static str> {
        match &self.modo {
            Modo::Winget => Some("winget"),
            Modo::Pacchetti { fam, .. } => *fam,
        }
    }

    /// Il file dell'elenco; se manca si crea con quello di partenza (`_assicura`).
    fn assicura(&self) -> std::io::Result<PathBuf> {
        let scritto = if self.modo == Modo::Winget { self.campi.testo("elenco") } else { self.elenco.clone() };
        let f = PathBuf::from(scritto.trim().trim_matches('"'));
        // fino alla 0.13 l'elenco accanto all'exe si chiamava programmi.json: si rinomina, mai perso
        if !f.exists() && f.file_name().is_some_and(|n| n == "programs.json") {
            let vecchio = f.with_file_name("programmi.json");
            if vecchio.is_file() {
                let _ = std::fs::rename(&vecchio, &f);
            }
        }
        if !f.exists() || mai_toccato(&f) {
            if let Some(su) = f.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(su)?;
            }
            let iniziale = if self.modo == Modo::Winget { PROGRAMMI_JSON } else { PROGRAMMI_LINUX_JSON };
            std::fs::write(&f, iniziale)?;
        }
        Ok(f)
    }

    /// «Aggiungi quelli di questo PC»: li legge dal gestore e aggiunge all'elenco quelli che il
    /// gestore sa reinstallare e che non ci sono gia'.
    pub fn aggiungi_di_qui(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam() else {
            f.avviso(&t("Programmi"), t("Sistema non supportato."));
            return;
        };
        let file = match self.assicura() {
            Ok(x) => x,
            Err(e) => return f.errore(&t("Programmi"), e.to_string()),
        };
        f.in_fondo::<Programmi, (PathBuf, Value, usize)>(
            &t("Lettura dei programmi"),
            false,
            move |_, _| {
                let voci = aggiorna::installati::installati(fam)?;
                let (elenco, _) = trasloco::prepara(fam, &voci);
                let testo = std::fs::read_to_string(&file)?;
                let mut dati: Value = serde_json::from_str(testo.trim_start_matches('\u{feff}'))
                    .map_err(|e| Errore::valore(tf("Elenco non leggibile: {0}", &[&e])))?;
                let nuovi = unisci(&mut dati, fam, &elenco.programmi)
                    .ok_or_else(|| Errore::valore(tf("Elenco non leggibile: {0}", &[&"\"programmi\""])))?;
                Ok((file, dati, nuovi))
            },
            |_, (file, dati, nuovi), f| {
                if nuovi == 0 {
                    f.avviso(&t("Programmi"), t("I programmi di questo computer sono già tutti nell'elenco."));
                    return;
                }
                let domanda = tf("Aggiungo all'elenco {0} programmi di questo computer?", &[&nuovi]);
                f.chiedi::<Programmi>(&t("Programmi"), domanda, move |s, f| {
                    if let Err(e) = salva_elenco(&file, &dati) {
                        return f.errore(&t("Programmi"), e.to_string());
                    }
                    s.carica(f);
                });
            },
        );
    }

    /// «Apri elenco»: col programma del sistema.
    pub fn apri(&mut self, f: &mut Finestra) {
        if let Err(e) = self.assicura().and_then(|p| processo::apri(&p)) {
            f.errore(&t("Programmi"), e.to_string());
        }
    }

    fn leggi_elenco(&self) -> Result<Vec<serde_json::Map<String, Value>>, String> {
        let f = self.assicura().map_err(|e| e.to_string())?;
        let testo = std::fs::read_to_string(f).map_err(|e| e.to_string())?;
        let dati: Value = serde_json::from_str(testo.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let voci = match dati.get("programmi") {
            Some(Value::Array(v)) => v.iter().filter_map(|x| x.as_object().cloned()).collect(),
            _ => Vec::new(),
        };
        Ok(voci)
    }

    /// «Ricarica».
    pub fn carica(&mut self, f: &mut Finestra) {
        self.caricato = true;
        self.urgenze.clear();
        self.pulisci_stati();
        self.tab.svuota(f, self.campi.firma());
        self.vista = Vista::Elenco;
        let fam = match &self.modo {
            Modo::Winget => None,
            Modo::Pacchetti { fam: None, .. } => {
                f.stato(if ambiente::mac() {
                    t("Serve Homebrew (brew.sh).")
                } else {
                    t("Sistema non supportato: servono apt, dnf, zypper o pacman.")
                });
                return;
            }
            Modo::Pacchetti { fam: Some(fam), .. } => Some(*fam),
        };
        let voci = match self.leggi_elenco() {
            Ok(v) => v,
            Err(e) => {
                f.stato(tf("Elenco non leggibile: {0}", &[&e]));
                return;
            }
        };
        let Some(fam) = fam else {
            for p in voci {
                let Some(id) = p.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
                let nome = p.get("nome").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(id);
                let fonte = p.get("fonte").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("winget");
                self.tab.aggiungi(
                    id.to_string(),
                    vec![nome.to_string(), id.to_string(), fonte.to_string()],
                    Come::default().attivo(spuntato(&p)),
                );
            }
            f.stato(if self.tab.is_empty() {
                t("Elenco vuoto: 'Apri elenco' e aggiungi i programmi (id da 'winget search').")
            } else {
                tf("Elenco: {0} programmi.", &[&self.tab.len()])
            });
            return;
        };
        type Righe = Vec<(String, String, Option<bool>, bool)>;
        f.in_fondo::<Programmi, Righe>(
            &t("Controllo programmi"),
            true,
            move |ferma, av| {
                let mut out = Vec::new();
                for (i, v) in voci.iter().enumerate() {
                    let si = spuntato(v);
                    if ferma.richiesto() {
                        break;
                    }
                    let nome = v.get("nome").and_then(Value::as_str).filter(|s| !s.is_empty());
                    let voce = Value::Object(v.clone());
                    match pl::pacchetto(&voce, fam) {
                        Some(n) => out.push((nome.unwrap_or(&n).to_string(), n.clone(), Some(pl::installato(&n, fam)), si)),
                        None => {
                            out.push((nome.unwrap_or("?").to_string(), tf("nessun nome valido per {0}", &[&fam]), None, si))
                        }
                    }
                    av.av(i + 1, voci.len());
                }
                Ok(out)
            },
            |s, righe, f| {
                for (nome, pacc, gia, si) in &righe {
                    let stato = match gia {
                        Some(true) => t("già presente"),
                        Some(false) => t("da installare"),
                        None => t("saltato"),
                    };
                    let tag = match gia {
                        Some(true) => Tag::Spento,
                        None => Tag::Problema,
                        Some(false) => Tag::Nessuno,
                    };
                    let da_fare = *gia == Some(false);
                    let come = Come::default().attivo(da_fare && *si).tag(tag).bloccato(!da_fare);
                    s.tab.aggiungi(pacc.clone(), vec![nome.clone(), pacc.clone(), stato], come);
                }
                f.stato(if righe.is_empty() {
                    t("Elenco vuoto: 'Apri elenco' e aggiungi i programmi.")
                } else {
                    tf("Elenco: {0} programmi.", &[&righe.len()])
                });
            },
        );
    }

    /// «Prova (non installa)» e «Installa gli spuntati».
    pub fn lancia(&mut self, f: &mut Finestra, prova: bool) {
        if self.vista != Vista::Elenco {
            self.carica(f);
            return;
        }
        let firma = self.campi.firma();
        let nomi: Vec<String> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if nomi.is_empty() {
            f.avviso(&t("Programmi"), t("Niente di spuntato."));
            return;
        }
        match self.modo.clone() {
            Modo::Winget => {
                if prova {
                    self.lancia_winget(f, nomi, true);
                } else {
                    f.chiedi::<Programmi>(
                        &t("Programmi"),
                        tf("Installare {0} programmi?", &[&nomi.len()]),
                        move |s, f| s.lancia_winget(f, nomi, false),
                    );
                }
            }
            Modo::Pacchetti { fam, .. } => {
                let Some(fam) = fam else { return };
                let cmd = match pl::comando(fam, &nomi, None) {
                    Ok(c) => c,
                    Err(e) => {
                        f.mostra_errore(&t("Programmi"), e);
                        return;
                    }
                };
                if prova {
                    f.avviso(&t("Programmi (prova)"), t("Verrebbe eseguito:\n\n") + &cmd.join(" "));
                    return;
                }
                if pl::manca_pkexec() {
                    f.attenzione(&t("Programmi"), t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."));
                    return;
                }
                let domanda = tf("Installare {0} programmi con {1}?", &[&nomi.len(), &fam]);
                f.chiedi::<Programmi>(&t("Programmi"), domanda, move |_, f| {
                    type Esiti = (i32, String, Vec<(String, bool)>);
                    f.in_fondo::<Programmi, Esiti>(
                        &t("Installazione"),
                        false,
                        move |_, _| {
                            let (codice, coda) = esegui(&cmd);
                            let esiti = nomi.iter().map(|n| (n.clone(), pl::installato(n, fam))).collect();
                            Ok((codice, coda, esiti))
                        },
                        |s, (codice, coda, esiti), f| {
                            let ok = esiti.iter().filter(|e| e.1).count();
                            f.stato(tf("Installati {0} su {1}.", &[&ok, &esiti.len()]));
                            if codice == 126 || codice == 127 {
                                f.avviso(&t("Programmi"), t("Password non data: niente installato."));
                            } else if ok < esiti.len() {
                                let mancano: Vec<&str> = esiti.iter().filter(|e| !e.1).map(|e| e.0.as_str()).collect();
                                let mut testo = t("Non installati: ") + &mancano.join(", ");
                                if !coda.is_empty() {
                                    testo.push_str(&format!("\n\n{coda}"));
                                }
                                f.attenzione(&t("Programmi"), testo);
                            }
                            s.carica(f);
                        },
                    );
                });
            }
        }
    }

    fn lancia_winget(&mut self, f: &mut Finestra, ids: Vec<String>, prova: bool) {
        // copia fuori dall'exe: lo script deve stare su disco per powershell
        let esito = (|| -> std::io::Result<()> {
            let dest = sicuro::cartella_dati().join("organizer.ps1");
            if let Some(su) = dest.parent() {
                std::fs::create_dir_all(su)?;
            }
            std::fs::write(&dest, ORGANIZER_PS1)?;
            let elenco = self.assicura()?;
            let mut cmd: Vec<String> = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]
                .iter()
                .map(|x| (*x).to_string())
                .collect();
            cmd.push(dest.display().to_string());
            cmd.extend(["-Elenco".to_string(), elenco.display().to_string(), "-Solo".to_string(), ids.join(",")]);
            cmd.push("-Pausa".to_string());
            if prova {
                cmd.push("-Prova".to_string());
            }
            processo::avvia_in_console(&cmd)
        })();
        match esito {
            Ok(()) => {
                f.stato(if prova { t("Prova avviata.") } else { t("Installazione avviata nella finestra nera.") })
            }
            Err(e) => f.mostra_errore(&t("Programmi"), organizer_core::Errore::Io(e)),
        }
    }

    /// «Cerca aggiornamenti».
    pub fn cerca_aggiornamenti(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam() else {
            f.avviso(&t("Programmi"), t("Sistema non supportato."));
            return;
        };
        f.in_fondo::<Programmi, (Vec<aggiorna::Aggiornamento>, HashMap<String, Urgenza>)>(
            &t("Ricerca aggiornamenti"),
            false,
            move |_, _| {
                let righe = aggiorna::disponibili(fam)?;
                let da_valutare: Vec<urgenza::Voce> = righe
                    .iter()
                    .map(|(nome, id, versione, nuova)| urgenza::Voce {
                        nome: nome.clone(),
                        id: id.clone(),
                        versione: versione.clone(),
                        nuova: nuova.clone(),
                    })
                    .collect();
                let urgenze = urgenza::valuta(fam, &da_valutare);
                Ok((righe, urgenze))
            },
            |s, (righe, urgenze), f| {
                s.urgenze = urgenze;
                s.tab.svuota(f, s.campi.firma());
                s.vista = Vista::Aggiornamenti;
                for (nome, ident, attuale, nuova) in &righe {
                    let valori = vec![nome.clone(), ident.clone(), format!("{attuale} \u{2192} {nuova}")];
                    s.tab.aggiungi(ident.clone(), valori, Come::default().attivo(false));
                }
                let trovati = if righe.is_empty() {
                    t("Nessun aggiornamento disponibile.")
                } else {
                    tf("{0} aggiornamenti disponibili: spunta quelli da fare.", &[&righe.len()])
                };
                f.stato(match s.riepilogo.take() {
                    Some(r) => format!("{r} {trovati}"),
                    None => trovati,
                });
            },
        );
    }

    /// «Aggiorna gli spuntati».
    pub fn aggiorna_spuntati(&mut self, f: &mut Finestra) {
        if self.vista != Vista::Aggiornamenti {
            f.avviso(&t("Programmi"), t("Premi prima 'Cerca aggiornamenti'."));
            return;
        }
        let firma = self.campi.firma();
        let ids: Vec<String> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if ids.is_empty() {
            f.avviso(&t("Programmi"), t("Niente di spuntato."));
            return;
        }
        let Some(fam) = self.fam() else { return };
        let domanda = aggiorna::domanda_sistema_intero(fam).unwrap_or_else(|| tf("Aggiornare {0} programmi?", &[&ids.len()]));
        f.chiedi::<Programmi>(&t("Programmi"), domanda, move |s, f| {
            s.pulisci_stati();
            if matches!(fam, "winget" | "brew") {
                let elementi = super::installati::elementi(fam, &ids);
                let stati = s.stati.clone();
                let ctx = f.ctx().clone();
                f.in_fondo::<Programmi, Option<(i32, String)>>(
                    &t("Aggiornamento"),
                    true,
                    move |ferma, av| {
                        Ok(coda::esegui(&elementi, &stati, &|| ferma.richiesto(), &|i, n| av.av(i, n), &|| ctx.request_repaint()))
                    },
                    |s, errori, f| {
                        // si sta chiudendo: niente nuova ricerca
                        if f.chiusura_confermata() {
                            return;
                        }
                        if let Some((codice, coda)) = errori {
                            f.attenzione(
                                &t("Programmi"),
                                tf("Aggiornamento non riuscito (codice {0}).\n\n{1}", &[&codice, &coda]),
                            );
                        }
                        let (fatti, tutti) = coda::conta(&s.stati);
                        s.riepilogo = Some(tf("Aggiornati {0} su {1}.", &[&fatti, &tutti]));
                        s.cerca_aggiornamenti(f);
                    },
                );
                return;
            }
            let cmd = match aggiorna::comando(fam, &ids, None) {
                Ok(c) => c,
                Err(e) => {
                    f.mostra_errore(&t("Programmi"), e);
                    return;
                }
            };
            s.metti_stati(&ids, Passo::Aggiorno(None));
            f.in_fondo::<Programmi, (i32, String)>(
                &t("Aggiornamento"),
                false,
                move |_, _| Ok(esegui(&cmd)),
                move |s, (codice, coda), f| {
                    s.metti_stati(
                        &ids,
                        match codice {
                            0 => Passo::Fatto,
                            126 | 127 => Passo::Fermato,
                            c => Passo::Fallito(c),
                        },
                    );
                    if codice == 126 || codice == 127 {
                        f.avviso(&t("Programmi"), t("Password non data: niente aggiornato."));
                    } else if codice != 0 {
                        f.attenzione(
                            &t("Programmi"),
                            tf("Aggiornamento non riuscito (codice {0}).\n\n{1}", &[&codice, &coda]),
                        );
                    } else {
                        f.stato(t("Aggiornamento finito."));
                    }
                    s.cerca_aggiornamenti(f);
                },
            );
        });
    }

    fn pulisci_stati(&self) {
        self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    fn metti_stati(&self, ids: &[String], passo: Passo) {
        let mut s = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for id in ids {
            s.insert(id.clone(), passo);
        }
    }

    /// La nota sotto l'elenco e se e' un errore (sistema non supportato).
    fn nota(&self) -> (String, bool) {
        match &self.modo {
            Modo::Winget => (
                t(
                    "Installa con winget i programmi spuntati, in silenzio, saltando quelli già presenti. Chiede i permessi di amministratore.",
                ),
                false,
            ),
            Modo::Pacchetti { fam: Some("brew"), sistema } => (
                tf(
                    "{0}: installa con Homebrew i programmi spuntati, saltando quelli già presenti. Nell'elenco il nome va sotto «brew».",
                    &[sistema],
                ),
                false,
            ),
            Modo::Pacchetti { fam: Some(fam), sistema } => (
                tf(
                    "{0}: installa con {1} i programmi spuntati, saltando quelli già presenti. La password la chiede il sistema.",
                    &[sistema, fam],
                ),
                false,
            ),
            Modo::Pacchetti { fam: None, sistema } if ambiente::mac() => {
                (tf("{0}: serve Homebrew (brew.sh).", &[sistema]), true)
            }
            Modo::Pacchetti { fam: None, sistema } => {
                (tf("{0}: non supportato (servono apt, dnf, zypper o pacman).", &[sistema]), true)
            }
        }
    }
}

impl Scheda for Programmi {
    fn titolo(&self) -> &'static str {
        "Programmi"
    }

    fn sezione(&self) -> &'static str {
        if self.modo == Modo::Winget { "Programmi" } else { "ProgrammiLinux" }
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        if !self.caricato && self.modo == Modo::Winget && !f.occupato() {
            self.carica(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let mut apri = false;
        ui.horizontal(|ui| {
            if self.modo == Modo::Winget {
                let larghezza = (ui.available_width() - 180.0).max(200.0);
                self.campi.campo(ui, "elenco", &t("Elenco"), larghezza);
            } else {
                ui.label(t("Elenco"));
                ui.label(&self.elenco);
            }
            apri = ui.add(crate::pulsanti::Pulsante::new(t("Apri elenco"), p)).clicked();
        });
        if apri {
            self.apri(f);
        }
        let (nota, errore) = self.nota();
        ui.label(RichText::new(nota).color(if errore { p.errore } else { p.tenue }));
        legenda(ui, p, &self.urgenze, &self.stati, f.si_puo_fermare());
        ui.add_space(6.0);
        let voci = [
            "Avvia ricerca",
            "Prova (non installa)",
            "Installa gli spuntati",
            "Cerca aggiornamenti",
            "Aggiorna gli spuntati",
            segna("Aggiungi quelli di questo PC"),
        ];
        let premuto = Tabella::<()>::pulsanti(ui, p, &voci, true);
        if premuto.is_some() && f.occupato() {
            // mai svuotare l'elenco o le barre di un lavoro che gira ancora
            f.avviso("Master Organizer", t("Aspetta che finisca il lavoro in corso."));
        }
        match premuto.filter(|_| !f.occupato()) {
            Some(0) => self.carica(f),
            Some(1) => self.lancia(f, true),
            Some(2) => self.lancia(f, false),
            Some(3) => {
                self.pulisci_stati();
                self.cerca_aggiornamenti(f);
            }
            Some(4) => self.aggiorna_spuntati(f),
            Some(5) => self.aggiungi_di_qui(f),
            _ => {}
        }
        {
            let stati = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.tab.colonna_passo = 2; // «stato»
            self.tab.segna(|id| (self.urgenze.get(id).copied(), stati.get(id).copied()));
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/programmi.rs"]
mod prove;
