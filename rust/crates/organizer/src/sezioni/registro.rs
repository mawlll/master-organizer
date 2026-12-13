// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Registro (`SchedaRegistro`): rinomine, spostamenti, tag e file mandati al Cestino. Una riga
//! si annulla per intero; di un giro «cestino» si possono rimettere a posto solo alcuni file.

use std::path::PathBuf;

use egui::{RichText, Ui};
use organizer_core::sicuro;
use organizer_core::{ambiente, analisi, processo, t, tf};
use serde_json::{Map, Value};

use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

/// La finestra «File del giro nel Cestino».
struct Giro {
    file: PathBuf,
    d: Map<String, Value>,
    tab: Tabella<usize>,
    aperta: bool,
}

pub struct Registro {
    pub tab: Tabella<PathBuf>,
    giro: Option<Giro>,
}

impl Default for Registro {
    fn default() -> Self {
        let mut s = Registro {
            tab: Tabella::new(&["quando", "tipo", "descrizione", "stato"], &[150.0, 90.0, 520.0, 120.0]),
            giro: None,
        };
        s.riempi();
        s
    }
}

fn lunghezza(d: &Map<String, Value>, chiave: &str) -> usize {
    match d.get(chiave) {
        Some(Value::Array(a)) => a.len(),
        Some(Value::Object(o)) => o.len(),
        _ => 0,
    }
}

fn testo(d: &Map<String, Value>, chiave: &str) -> String {
    match d.get(chiave) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(altro) => altro.to_string(),
    }
}

/// La colonna «stato» di una riga del registro.
fn stato_di(d: &Map<String, Value>) -> String {
    let annullato = d.get("annullato").is_some_and(|v| v.as_bool().unwrap_or(!v.is_null()));
    if annullato {
        return t("annullato");
    }
    match d.get("tipo").and_then(Value::as_str) {
        Some("tag") => tf("{0} file", &[&lunghezza(d, "tag")]),
        Some("cestino") => tf("{0} nel Cestino", &[&lunghezza(d, "voci")]),
        _ => tf("{0} mosse", &[&lunghezza(d, "mosse")]),
    }
}

impl Registro {
    fn riempi(&mut self) {
        self.tab.svuota_tenendo_firma();
        for d in sicuro::elenco_registri() {
            let tipo = testo(&d, "tipo");
            let tipo = match tipo.as_str() {
                "rinomina" | "sposta" | "tag" | "cestino" | "recupero" => t(&tipo),
                _ => tipo,
            };
            let annullato = stato_di(&d) == t("annullato");
            let valori = vec![testo(&d, "quando"), tipo, testo(&d, "descrizione"), stato_di(&d)];
            let come = Come::default().bloccato(true).tag(if annullato { Tag::Spento } else { Tag::Nessuno });
            self.tab.aggiungi(PathBuf::from(testo(&d, "file")), valori, come);
        }
    }

    /// «Aggiorna»: rilegge i registri dal disco.
    pub fn aggiorna(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        self.riempi();
    }

    fn selezionata(&self, f: &mut Finestra) -> Option<PathBuf> {
        match self.tab.selezionate().as_slice() {
            [i] => self.tab.righe.get(*i).map(|r| r.ogg.clone()),
            _ => {
                f.avviso("Master Organizer", t("Seleziona una riga sola."));
                None
            }
        }
    }

    /// «Annulla il selezionato».
    pub fn annulla(&mut self, f: &mut Finestra) {
        let Some(file) = self.selezionata(f) else { return };
        f.chiedi::<Registro>(&t("Annulla"), t("Riportare questi file com'erano?"), move |_, f| {
            f.in_fondo::<Registro, (usize, Vec<String>)>(
                &t("Annullamento"),
                false,
                move |_, _| sicuro::annulla_registro(&file),
                |s, (n, prob), f| {
                    f.stato(tf("Rimessi a posto {0} file.", &[&n]));
                    if !prob.is_empty() {
                        let primi: Vec<&str> = prob.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Annulla"), primi.join("\n"));
                    }
                    s.aggiorna(f);
                },
            );
        });
    }

    /// «File del giro nel Cestino...»: l'elenco dei file di un giro, per rimetterne solo alcuni.
    pub fn file_del_giro(&mut self, f: &mut Finestra) {
        let Some(file) = self.selezionata(f) else { return };
        let letto = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).map_err(|e| e.to_string()));
        let d = match letto {
            Ok(Value::Object(d)) => d,
            Ok(_) => {
                f.errore(&t("Registro"), file.display().to_string());
                return;
            }
            Err(e) => {
                f.errore(&t("Registro"), e);
                return;
            }
        };
        if d.get("tipo").and_then(Value::as_str) != Some("cestino") {
            f.avviso(&t("Registro"), t("Serve solo per i giri «cestino»: gli altri si annullano per intero."));
            return;
        }
        let mut tab = Tabella::new(&["percorso", "peso"], &[680.0, 100.0]);
        if let Some(Value::Array(voci)) = d.get("voci") {
            for (i, v) in voci.iter().enumerate() {
                let percorso = testo_di(v.get(0));
                let cartella = v.get(2).is_some_and(|x| x.as_bool().unwrap_or(false));
                let peso = if cartella {
                    t("cartella")
                } else {
                    analisi::misura(v.get(1).and_then(Value::as_f64).unwrap_or(0.0))
                };
                tab.aggiungi(i, vec![percorso, peso], Come::default().bloccato(true));
            }
        }
        self.giro = Some(Giro { file, d, tab, aperta: true });
    }

    /// «Rimetti i selezionati dov'erano» nella finestra del giro.
    pub fn rimetti(&mut self, f: &mut Finestra) {
        let Some(g) = &self.giro else { return };
        let scelti: Vec<usize> =
            g.tab.selezionate().iter().filter_map(|i| g.tab.righe.get(*i).map(|r| r.ogg)).collect();
        if scelti.is_empty() {
            return;
        }
        let (file, mut d) = (g.file.clone(), g.d.clone());
        f.in_fondo::<Registro, (usize, Vec<String>)>(
            &t("Ripristino"),
            false,
            move |_, _| Ok(sicuro::annulla_cestino(&file, &mut d, Some(&scelti))?),
            |s, (n, prob), f| {
                f.stato(tf("Rimessi a posto {0} file.", &[&n]));
                if !prob.is_empty() {
                    let primi: Vec<&str> = prob.iter().take(20).map(String::as_str).collect();
                    f.attenzione(&t("Registro"), primi.join("\n"));
                }
                s.giro = None;
                s.aggiorna(f);
            },
        );
    }

    fn disegna_giro(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let Some(g) = &mut self.giro else { return };
        let p = f.palette();
        let mut aperta = g.aperta;
        let mut premuto = false;
        egui::Window::new(t("File mandati al Cestino")).open(&mut aperta).default_size([820.0, 420.0]).show(
            &ui.ctx().clone(),
            |ui| {
                let scritta = t("Rimetti i selezionati dov'erano");
                let attivo = !f.occupato();
                premuto = ui.add(Pulsante::new(scritta, p).stile(Stile::Accento).attivo(attivo)).clicked();
                g.tab.disegna(ui, p, f);
            },
        );
        g.aperta = aperta;
        if !aperta {
            self.giro = None;
        } else if premuto {
            self.rimetti(f);
        }
    }
}

/// `str(v)` per un percorso salvato nel registro.
fn testo_di(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(altro) => altro.to_string(),
        None => String::new(),
    }
}

impl Scheda for Registro {
    fn titolo(&self) -> &'static str {
        "Registro"
    }

    fn sezione(&self) -> &'static str {
        "Registro"
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        self.aggiorna(f);
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(RichText::new(t("Rinomine, spostamenti, tag e file mandati al Cestino. Seleziona una riga e annullala: i file tornano ai nomi, ai posti e ai tag di prima, o escono dal Cestino.")).color(p.testo))
                .wrap(),
        );
        ui.add_space(6.0);
        let voci = ["Aggiorna", "Annulla il selezionato", "File del giro nel Cestino...", "Apri cartella registro"];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.aggiorna(f),
            Some(1) => self.annulla(f),
            Some(2) => self.file_del_giro(f),
            Some(3) => {
                let cartella = ambiente::cartella_dati().join("history");
                let esito = std::fs::create_dir_all(&cartella).and_then(|()| processo::apri(&cartella));
                if let Err(e) = esito {
                    f.errore(&t("Registro"), e.to_string());
                }
            }
            _ => {}
        }
        self.tab.disegna(ui, p, f);
        self.disegna_giro(ui, f);
    }
}

#[cfg(test)]
#[path = "prove/registro.rs"]
mod prove;
