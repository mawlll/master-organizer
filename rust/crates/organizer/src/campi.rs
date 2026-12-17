// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I campi di una sezione (le `tk.Variable` di Python): testo, spunta, scelta da un menu.
//!
//! Ogni sezione tiene i suoi campi in un [`Campi`], per nome (lo stesso nome della variabile
//! Python, cosi' preimpostazioni e ultimi valori salvati da Python restano validi). Da li' vengono
//! gratis `valori`/`metti_valori` (salvataggio) e `firma` (l'anteprima non vale piu' se un campo
//! cambia), come `Scheda._campi`, `valori`, `metti_valori` e `_firma` di Python.
//!
//! Un menu a tendina mostra la voce tradotta ma il valore e' sempre la voce italiana scritta nel
//! codice (la `Scelta` di Python): i confronti non dipendono dalla lingua, e si salva la
//! posizione della voce (resta valida cambiando lingua).

use std::collections::BTreeMap;

use egui::{Response, Ui};
use organizer_core::t;
use serde_json::{Map, Value};

use crate::scheda::Firma;

/// Il valore di un campo.
#[derive(Debug, Clone, PartialEq)]
pub enum Valore {
    /// `tk.StringVar` con un campo di testo
    Testo(String),
    /// `tk.BooleanVar` con una casella
    Spunta(bool),
    /// menu a tendina chiuso: voci italiane e posizione scelta
    Scelta { voci: Vec<&'static str>, scelta: usize },
    /// menu a tendina dove si puo' anche scrivere: voci proposte e testo
    Libera { voci: Vec<&'static str>, testo: String },
}

impl Valore {
    /// `str(x.get())` di Python (per la firma).
    fn come_testo(&self) -> String {
        match self {
            Valore::Testo(s) | Valore::Libera { testo: s, .. } => s.clone(),
            Valore::Spunta(b) => if *b { "True" } else { "False" }.to_string(),
            Valore::Scelta { voci, scelta } => voci.get(*scelta).copied().unwrap_or("").to_string(),
        }
    }
}

/// I campi di una sezione, per nome.
#[derive(Debug, Clone, Default)]
pub struct Campi {
    mappa: BTreeMap<String, Valore>,
    /// campi che non si salvano (`NON_SALVARE`: chiave TMDB, file dell'elenco programmi)
    non_salvare: Vec<&'static str>,
    /// campi che nascono con un valore del giorno e non si ricordano (`NON_RICORDARE`)
    non_ricordare: Vec<&'static str>,
    /// campi che non cambiano il piano (`FUORI_FIRMA`)
    fuori_firma: Vec<&'static str>,
}

impl Campi {
    pub fn nuovi() -> Self {
        Campi { non_salvare: vec!["chiave", "elenco"], fuori_firma: vec!["chiave"], ..Default::default() }
    }

    // --- costruzione ----------------------------------------------------------------------------

    pub fn con_testo(mut self, nome: &str, valore: &str) -> Self {
        self.mappa.insert(nome.to_string(), Valore::Testo(valore.to_string()));
        self
    }

    pub fn con_spunta(mut self, nome: &str, valore: bool) -> Self {
        self.mappa.insert(nome.to_string(), Valore::Spunta(valore));
        self
    }

    pub fn con_scelta(mut self, nome: &str, voci: &[&'static str]) -> Self {
        self.mappa.insert(nome.to_string(), Valore::Scelta { voci: voci.to_vec(), scelta: 0 });
        self
    }

    pub fn con_libera(mut self, nome: &str, voci: &[&'static str], testo: &str) -> Self {
        self.mappa.insert(nome.to_string(), Valore::Libera { voci: voci.to_vec(), testo: testo.to_string() });
        self
    }

    /// Valori che non finiscono mai su disco: ne' ultimi valori, ne' preimpostazioni, ne' profili.
    pub fn segreti(mut self, nomi: &[&'static str]) -> Self {
        self.non_salvare.extend_from_slice(nomi);
        self
    }

    pub fn non_ricordare(mut self, nomi: &[&'static str]) -> Self {
        self.non_ricordare.extend_from_slice(nomi);
        self
    }

    pub fn fuori_firma(mut self, nomi: &[&'static str]) -> Self {
        self.fuori_firma.extend_from_slice(nomi);
        self
    }

    // --- lettura e scrittura --------------------------------------------------------------------

    pub fn valore(&self, nome: &str) -> Option<&Valore> {
        self.mappa.get(nome)
    }

    /// Il testo del campo (per una scelta: la voce italiana). Spazi ai lati tolti.
    pub fn testo(&self, nome: &str) -> String {
        self.mappa.get(nome).map(Valore::come_testo).unwrap_or_default().trim().to_string()
    }

    /// Il testo com'e', senza togliere gli spazi (modelli di rinomina, testi da cercare).
    pub fn grezzo(&self, nome: &str) -> String {
        self.mappa.get(nome).map(Valore::come_testo).unwrap_or_default()
    }

    pub fn spunta(&self, nome: &str) -> bool {
        matches!(self.mappa.get(nome), Some(Valore::Spunta(true)))
    }

    /// La voce italiana scelta di un menu (o il testo di un menu scrivibile).
    pub fn scelta(&self, nome: &str) -> &'static str {
        match self.mappa.get(nome) {
            Some(Valore::Scelta { voci, scelta }) => voci.get(*scelta).copied().unwrap_or(""),
            Some(Valore::Libera { voci, testo }) => voci.iter().copied().find(|v| v == testo).unwrap_or(""),
            _ => "",
        }
    }

    /// La posizione scelta di un menu chiuso.
    pub fn indice(&self, nome: &str) -> usize {
        match self.mappa.get(nome) {
            Some(Valore::Scelta { scelta, .. }) => *scelta,
            _ => 0,
        }
    }

    pub fn metti_testo(&mut self, nome: &str, valore: &str) {
        match self.mappa.get_mut(nome) {
            Some(Valore::Testo(s) | Valore::Libera { testo: s, .. }) => *s = valore.to_string(),
            Some(Valore::Scelta { voci, scelta }) => {
                if let Some(i) = voci.iter().position(|v| *v == valore) {
                    *scelta = i;
                }
            }
            _ => {}
        }
    }

    pub fn metti_spunta(&mut self, nome: &str, valore: bool) {
        if let Some(Valore::Spunta(b)) = self.mappa.get_mut(nome) {
            *b = valore;
        }
    }

    pub fn metti_indice(&mut self, nome: &str, i: usize) {
        if let Some(Valore::Scelta { voci, scelta }) = self.mappa.get_mut(nome)
            && i < voci.len()
        {
            *scelta = i;
        }
    }

    /// Cambia le voci di un menu (es. i formati dipendono dal tipo); la scelta torna alla prima
    /// se quella di prima non c'e' piu'.
    pub fn metti_voci(&mut self, nome: &str, nuove: &[&'static str]) {
        if let Some(Valore::Scelta { voci, scelta }) = self.mappa.get_mut(nome) {
            let prima = voci.get(*scelta).copied();
            *voci = nuove.to_vec();
            *scelta = prima.and_then(|p| voci.iter().position(|v| *v == p)).unwrap_or(0);
        }
    }

    // --- salvataggio (`valori` / `metti_valori` / `_firma` di Python) ---------------------------

    pub fn valori(&self, ricordo: bool) -> Map<String, Value> {
        let mut out = Map::new();
        for (nome, v) in &self.mappa {
            if self.non_salvare.contains(&nome.as_str()) || (ricordo && self.non_ricordare.contains(&nome.as_str())) {
                continue;
            }
            let valore = match v {
                Valore::Testo(s) | Valore::Libera { testo: s, .. } => Value::String(s.clone()),
                Valore::Spunta(b) => Value::Bool(*b),
                Valore::Scelta { scelta, .. } => Value::from(*scelta),
            };
            out.insert(nome.clone(), valore);
        }
        out
    }

    /// Rimette i valori salvati; quello che non ha la forma attesa si lascia com'e'.
    /// True se e' cambiato qualche campo.
    pub fn metti_valori(&mut self, d: &Map<String, Value>, ricordo: bool) -> bool {
        let mut cambiato = false;
        for (nome, v) in self.mappa.iter_mut() {
            if self.non_salvare.contains(&nome.as_str()) || (ricordo && self.non_ricordare.contains(&nome.as_str())) {
                continue;
            }
            let Some(nuovo) = d.get(nome) else { continue };
            match (v, nuovo) {
                (Valore::Scelta { voci, scelta }, Value::Number(n)) => {
                    if let Some(i) = n.as_u64().and_then(|i| usize::try_from(i).ok())
                        && i < voci.len()
                    {
                        *scelta = i;
                        cambiato = true;
                    }
                }
                (Valore::Spunta(b), Value::Bool(x)) => {
                    *b = *x;
                    cambiato = true;
                }
                (Valore::Testo(s) | Valore::Libera { testo: s, .. }, Value::String(x)) => {
                    s.clone_from(x);
                    cambiato = true;
                }
                _ => {}
            }
        }
        cambiato
    }

    pub fn firma(&self) -> Firma {
        self.mappa
            .iter()
            .filter(|(nome, _)| !self.fuori_firma.contains(&nome.as_str()))
            .map(|(nome, v)| (nome.clone(), v.come_testo()))
            .collect()
    }

    // --- disegno --------------------------------------------------------------------------------

    /// Un campo di testo con l'etichetta (vuota = nessuna etichetta, nome accessibile = `nome`).
    pub fn campo(&mut self, ui: &mut Ui, nome: &str, etichetta: &str, larghezza: f32) -> Response {
        let id_etichetta = (!etichetta.is_empty()).then(|| ui.label(etichetta).id);
        let mut vuoto = String::new();
        let testo = match self.mappa.get_mut(nome) {
            Some(Valore::Testo(s) | Valore::Libera { testo: s, .. }) => s,
            _ => &mut vuoto,
        };
        let r = ui.add(egui::TextEdit::singleline(testo).desired_width(larghezza));
        accessibile(r, id_etichetta, nome)
    }

    /// Come [`Campi::campo`], ma il testo non si vede (`show="*"`: chiavi e password).
    pub fn segreto(&mut self, ui: &mut Ui, nome: &str, etichetta: &str, larghezza: f32) -> Response {
        let id_etichetta = (!etichetta.is_empty()).then(|| ui.label(etichetta).id);
        let mut vuoto = String::new();
        let testo = match self.mappa.get_mut(nome) {
            Some(Valore::Testo(s)) => s,
            _ => &mut vuoto,
        };
        let r = ui.add(egui::TextEdit::singleline(testo).password(true).id(Self::id_segreto(nome)).desired_width(larghezza));
        accessibile(r, id_etichetta, nome)
    }

    /// L'id fisso del campo segreto `nome`: serve a ritrovarne lo stato per cancellarlo.
    pub fn id_segreto(nome: &str) -> egui::Id {
        egui::Id::unique(("campo segreto", nome))
    }

    /// Dimentica i campi segreti: il testo si azzera in memoria prima di svuotarlo, e lo stato
    /// del campo (con la cronologia per annullare, che terrebbe le versioni di prima) si toglie.
    pub fn dimentica(&mut self, ctx: &egui::Context, nomi: &[&str]) {
        use zeroize::Zeroize;
        for nome in nomi {
            if let Some(Valore::Testo(s)) = self.mappa.get_mut(*nome) {
                s.zeroize();
            }
            let id = Self::id_segreto(nome);
            ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
        }
    }

    /// Un campo cartella con «Sfoglia...» e trascinamento (`campo_cartella` di Python).
    pub fn cartella(&mut self, ui: &mut Ui, p: &crate::tema::Palette, nome: &str, etichetta: &str) -> bool {
        match self.mappa.get_mut(nome) {
            Some(Valore::Testo(s)) => crate::scheda::campo_cartella(ui, p, etichetta, s),
            _ => false,
        }
    }

    /// La cartella scritta nel campo, se esiste (`cartella_valida` di Python); altrimenti un
    /// avviso «Scegli una {0} che esiste.» (`descrizione` italiana, di solito «cartella»).
    pub fn cartella_valida(
        &self,
        nome: &str,
        f: &mut crate::scheda::Finestra,
        descrizione: &str,
    ) -> Option<std::path::PathBuf> {
        let testo = self.grezzo(nome);
        let pulito = testo.trim().trim_matches('"');
        let p = std::path::PathBuf::from(pulito);
        if pulito.is_empty() || !p.is_dir() {
            f.attenzione("Master Organizer", organizer_core::tf("Scegli una {0} che esiste.", &[&t(descrizione)]));
            return None;
        }
        Some(p)
    }

    /// Una casella da spuntare.
    pub fn casella(&mut self, ui: &mut Ui, nome: &str, etichetta: &str) -> Response {
        let mut vuoto = false;
        let b = match self.mappa.get_mut(nome) {
            Some(Valore::Spunta(b)) => b,
            _ => &mut vuoto,
        };
        ui.checkbox(b, etichetta)
    }

    /// Un menu a tendina (chiuso o scrivibile) con l'etichetta. True se la scelta e' cambiata.
    pub fn tendina(&mut self, ui: &mut Ui, nome: &str, etichetta: &str, larghezza: f32) -> bool {
        if !etichetta.is_empty() {
            ui.label(etichetta);
        }
        let accessibile = if etichetta.is_empty() { nome.to_string() } else { etichetta.to_string() };
        let mut cambiato = false;
        match self.mappa.get_mut(nome) {
            Some(Valore::Scelta { voci, scelta }) => {
                let attuale = voci.get(*scelta).map(|v| t(v)).unwrap_or_default();
                egui::ComboBox::from_id_salt(("tendina", nome))
                    .selected_text(attuale)
                    .width(larghezza)
                    .show_ui(ui, |ui| {
                        for (i, v) in voci.iter().enumerate() {
                            if ui.selectable_label(i == *scelta, t(v)).clicked() && i != *scelta {
                                *scelta = i;
                                cambiato = true;
                            }
                        }
                    })
                    .response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &accessibile));
            }
            Some(Valore::Libera { voci, testo }) => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let r = ui.add(egui::TextEdit::singleline(testo).desired_width(larghezza - 24.0));
                    cambiato |= accessibile_testo(r, &accessibile).changed();
                    egui::ComboBox::from_id_salt(("libera", nome))
                        .selected_text("")
                        .width(20.0)
                        .show_ui(ui, |ui| {
                            for v in voci.iter() {
                                if ui.selectable_label(testo == v, t(v)).clicked() {
                                    *testo = v.to_string();
                                    cambiato = true;
                                }
                            }
                        })
                        .response
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &accessibile));
                });
            }
            _ => {}
        }
        cambiato
    }
}

/// Un menu a tendina di voci che cambiano (profili, preimpostazioni): `scelta` e' il testo
/// della voce scelta ("" = nessuna). True se l'utente ne ha scelta un'altra.
pub fn menu_voci(
    ui: &mut Ui,
    id: &str,
    accessibile: &str,
    voci: &[String],
    scelta: &mut String,
    larghezza: f32,
) -> bool {
    let mut cambiato = false;
    egui::ComboBox::from_id_salt(("voci", id))
        .selected_text(scelta.as_str())
        .width(larghezza)
        .show_ui(ui, |ui| {
            for v in voci {
                if ui.selectable_label(v == scelta, v).clicked() && v != scelta {
                    v.clone_into(scelta);
                    cambiato = true;
                }
            }
        })
        .response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, accessibile));
    cambiato
}

/// Dentro `impl Scheda for X`: salvataggio e firma presi dai `campi` della sezione.
#[macro_export]
macro_rules! usa_campi {
    () => {
        fn valori(&self, ricordo: bool) -> serde_json::Map<String, serde_json::Value> {
            self.campi.valori(ricordo)
        }

        fn metti_valori(&mut self, d: &serde_json::Map<String, serde_json::Value>, ricordo: bool) {
            self.campi.metti_valori(d, ricordo);
        }

        fn firma(&self) -> $crate::scheda::Firma {
            self.campi.firma()
        }
    };
}

/// Il nome per i lettori di schermo (e per i collaudi): l'etichetta, o il nome del campo.
fn accessibile(r: Response, etichetta: Option<egui::Id>, nome: &str) -> Response {
    match etichetta {
        Some(id) => r.labelled_by(id),
        None => accessibile_testo(r, nome),
    }
}

fn accessibile_testo(r: Response, nome: &str) -> Response {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, nome));
    r
}

/// `lista_est` di Python: estensioni separate da virgole, punti e virgola o spazi.
pub fn lista_est(testo: &str) -> Vec<String> {
    testo.replace([';', ' '], ",").split(',').map(str::trim).filter(|e| !e.is_empty()).map(String::from).collect()
}

/// `data_it` di Python: gg/mm/aaaa, aaaa-mm-gg o gg-mm-aaaa.
pub fn data_it(s: &str) -> organizer_core::Esito<chrono::NaiveDate> {
    let s = s.trim();
    for formato in ["%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y"] {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, formato) {
            return Ok(d);
        }
    }
    Err(organizer_core::Errore::valore(organizer_core::tf("data non valida: {0!r} (usa gg/mm/aaaa)", &[&s])))
}

#[cfg(test)]
#[path = "prove/campi.rs"]
mod prove;
