// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Tag (`SchedaTag`): titolo, artista, album, traccia... in blocco, per audio, PDF ed EPUB.
//! Prima si legge la cartella e si spuntano i file, poi l'anteprima, poi la scrittura.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::Ui;
use organizer_core::tag::{self, Modifica, Piano};
use organizer_core::{nuvola, t, tf};

use super::con_cloud;
use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{self, Come, Tabella, Tag as Colore};

pub const OPERAZIONI: [&str; 3] = ["scrivi i campi qui sopra", "dal nome del file", "numera le tracce"];
/// I campi del tag in tre righe, con la larghezza (in caratteri, come Python).
pub const RIGHE: [&[(&str, f32)]; 3] = [
    &[("title", 28.0), ("artist", 20.0), ("album", 20.0)],
    &[("albumartist", 20.0), ("date", 8.0), ("tracknumber", 6.0), ("discnumber", 6.0)],
    &[("genre", 16.0), ("composer", 20.0), ("comment", 30.0)],
];
/// Tutto quello che non e' l'elenco: lo controlla `esegui` con `valori_piano`, non la firma.
const FUORI_FIRMA: [&str; 15] = [
    "title",
    "artist",
    "album",
    "albumartist",
    "date",
    "tracknumber",
    "discnumber",
    "genre",
    "composer",
    "comment",
    "immagine",
    "operazione",
    "modello",
    "inizio",
    "totale",
];

/// Cosa c'e' dietro una riga.
#[derive(Debug, Clone)]
pub enum Ogg {
    /// un file letto dalla cartella (o con un problema nell'anteprima)
    File(PathBuf),
    Modifica(Box<Modifica>),
}

impl Ogg {
    fn file(&self) -> &Path {
        match self {
            Ogg::File(p) => p,
            Ogg::Modifica(m) => &m.file,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fase {
    Elenco,
    Anteprima,
}

pub struct TagSezione {
    pub campi: Campi,
    pub tab: Tabella<Ogg>,
    pub fase: Option<Fase>,
    /// i file dell'anteprima, i valori con cui e' stata fatta e la firma della cartella
    pub files: Vec<PathBuf>,
    piano_con: Option<Vec<(String, String)>>,
    firma_files: Option<Vec<(String, String)>>,
}

impl Default for TagSezione {
    fn default() -> Self {
        let mut campi = Campi::nuovi().con_testo("cartella", "").con_spunta("sotto", true);
        for riga in RIGHE {
            for (k, _) in riga {
                campi = campi.con_testo(k, "");
            }
        }
        TagSezione {
            campi: campi
                .con_testo("immagine", "")
                .con_scelta("operazione", &OPERAZIONI)
                .con_testo("modello", "{artist} - {title}")
                .con_testo("inizio", "1")
                .con_spunta("totale", false)
                .fuori_firma(&FUORI_FIRMA),
            tab: Tabella::new(
                &["file", "titolo", "artista", "album", "traccia", "modifica"],
                &[260.0, 180.0, 140.0, 140.0, 60.0, 440.0],
            ),
            fase: None,
            files: Vec::new(),
            piano_con: None,
            firma_files: None,
        }
    }
}

/// La riga dell'elenco (`_riga` di Python).
fn riga(p: &Path, tag: &BTreeMap<String, String>, modifica: String, radice: Option<&Path>) -> Vec<String> {
    let nome = match radice.and_then(|r| p.strip_prefix(r).ok()) {
        Some(rel) => rel.display().to_string(),
        None => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let v = |k: &str| tag.get(k).cloned().unwrap_or_default();
    vec![nome, v("title"), v("artist"), v("album"), v("tracknumber"), modifica]
}

impl TagSezione {
    /// Quello che cambia il piano: se cambia dopo l'anteprima, l'anteprima non vale piu'.
    pub fn valori_piano(&self) -> Vec<(String, String)> {
        FUORI_FIRMA.iter().map(|k| (k.to_string(), self.campi.grezzo(k))).collect()
    }

    pub fn leggi_cartella(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let sotto = self.campi.spunta("sotto");
        let c2 = c.clone();
        type Letto = (PathBuf, BTreeMap<String, String>, String);
        f.in_fondo::<TagSezione, (Vec<Letto>, usize)>(
            &t("Lettura tag"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let lista = tag::elenco(&c2, sotto);
                let mut righe = Vec::new();
                for (i, p) in lista.iter().enumerate() {
                    if ferma.richiesto() {
                        break;
                    }
                    righe.push(match tag::leggi(p) {
                        Ok(t) => (p.clone(), t, String::new()),
                        Err(e) => (p.clone(), BTreeMap::new(), tf("non leggibile: {0}", &[&e])),
                    });
                    g(i + 1, lista.len());
                }
                Ok((righe, nuvola::saltati()))
            },
            move |s, (righe, cloud), f| {
                s.tab.svuota(f, s.campi.firma());
                let n = righe.len();
                for (p, tg, err) in righe {
                    let problema = !err.is_empty();
                    let come = Come::default().bloccato(problema).tag(if problema {
                        Colore::Problema
                    } else {
                        Colore::Nessuno
                    });
                    let valori = riga(&p, &tg, err, Some(&c));
                    s.tab.aggiungi(Ogg::File(p), valori, come);
                }
                s.fase = Some(Fase::Elenco);
                f.stato(con_cloud(tf("{0} file. Spunta quelli da cambiare, poi Anteprima.", &[&n]), cloud));
            },
        );
    }

    /// «Carica il selezionato nei campi».
    pub fn carica(&mut self, f: &mut Finestra) {
        let sel = self.tab.selezionate();
        let ([i], true) = (sel.as_slice(), sel.len() == 1) else {
            f.avviso(&t("Tag"), t("Seleziona una riga sola."));
            return;
        };
        let Some(file) = self.tab.righe.get(*i).map(|r| r.ogg.file().to_path_buf()) else { return };
        let letti = match tag::leggi(&file) {
            Ok(x) => x,
            Err(e) => {
                f.attenzione(&t("Tag"), tf("Non leggibile: {0}", &[&e]));
                return;
            }
        };
        for riga in RIGHE {
            for (k, _) in riga {
                self.campi.metti_testo(k, letti.get(*k).map_or("", String::as_str));
            }
        }
        f.stato(t("Tag caricati nei campi. Per un file solo: lascia spuntata solo la sua riga."));
    }

    pub fn scegli_immagine(&mut self) {
        if let Some(p) = tabella::apri_file(&t("Immagini"), &["jpg", "jpeg", "png"]) {
            self.campi.metti_testo("immagine", &p.display().to_string());
        }
    }

    pub fn anteprima(&mut self, f: &mut Finestra) {
        let firma = self.campi.firma();
        if self.fase == Some(Fase::Anteprima) && self.firma_files.as_ref() != Some(&firma) {
            // cartella cambiata dopo l'anteprima: i file di prima non sono quelli della cartella scritta
            self.tab.svuota(f, firma);
            self.fase = None;
            f.avviso(&t("Tag"), t("Premi 'Leggi la cartella' e spunta i file da cambiare."));
            return;
        }
        let files: Vec<PathBuf> = if self.fase == Some(Fase::Anteprima) {
            // campi cambiati dopo l'anteprima: si rifa' sugli stessi file
            self.files.clone()
        } else {
            self.tab
                .scelti(f, &firma)
                .into_iter()
                .filter_map(|o| match o {
                    Ogg::File(p) => Some(p.clone()),
                    Ogg::Modifica(_) => None,
                })
                .collect()
        };
        if files.is_empty() {
            if f.dialogo().is_none() {
                f.avviso(&t("Tag"), t("Premi 'Leggi la cartella' e spunta i file da cambiare."));
            }
            return;
        }
        let valori_piano = self.valori_piano();
        let op = self.campi.indice("operazione");
        let valori: Vec<(String, String)> =
            RIGHE.iter().flat_map(|r| r.iter()).map(|(k, _)| (k.to_string(), self.campi.grezzo(k))).collect();
        let modello = self.campi.grezzo("modello");
        let totale = self.campi.spunta("totale");
        let immagine = self.campi.grezzo("immagine");
        let inizio = self.campi.testo("inizio");
        let numero = if op == 2 {
            match inizio.parse::<u32>() {
                Ok(n) if inizio.chars().all(|c| c.is_ascii_digit()) => n,
                _ => {
                    f.attenzione(&t("Tag"), t("Il primo numero va da 0 a 9999."));
                    return;
                }
            }
        } else {
            0
        };
        let quanti = files.len();
        let files_lavoro = files.clone();
        f.in_fondo::<TagSezione, Piano>(
            &t("Anteprima tag"),
            false,
            move |_, _| match op {
                0 => tag::piano_campi(&files_lavoro, &valori, &immagine),
                1 => tag::piano_da_nome(&files_lavoro, &modello),
                _ => tag::piano_numera(&files_lavoro, numero, totale),
            },
            move |s, (piano, problemi), f| {
                let firma_ora = s.campi.firma();
                s.tab.svuota(f, firma_ora.clone());
                let (n, np) = (piano.len(), problemi.len());
                for m in piano {
                    let valori = riga(&m.file, &m.prima, m.descrizione(), None);
                    s.tab.aggiungi(Ogg::Modifica(Box::new(m)), valori, Come::default());
                }
                for (p, motivo) in problemi {
                    let valori = riga(&p, &BTreeMap::new(), motivo, None);
                    s.tab.aggiungi(Ogg::File(p), valori, Come::default().bloccato(true).tag(Colore::Problema));
                }
                s.fase = Some(Fase::Anteprima);
                s.files = files;
                s.piano_con = Some(valori_piano);
                s.firma_files = Some(firma_ora);
                f.stato(tf(
                    "{0} file da cambiare, {1} già a posto, {2} con problemi.",
                    &[&n, &quanti.saturating_sub(n + np), &np],
                ));
            },
        );
    }

    pub fn esegui(&mut self, f: &mut Finestra) {
        if self.fase != Some(Fase::Anteprima) {
            f.avviso(&t("Tag"), t("Fai prima l'anteprima."));
            return;
        }
        if self.piano_con.as_ref() != Some(&self.valori_piano()) {
            f.avviso(&t("Tag"), t("Hai cambiato i campi o l'operazione dopo l'anteprima: rifalla prima di eseguire."));
            return;
        }
        let firma = self.campi.firma();
        let piano: Vec<Modifica> = self
            .tab
            .scelti(f, &firma)
            .into_iter()
            .filter_map(|o| match o {
                Ogg::Modifica(m) => Some((**m).clone()),
                Ogg::File(_) => None,
            })
            .collect();
        if piano.is_empty() {
            return;
        }
        let documenti = piano
            .iter()
            .filter(|m| {
                let e = m.file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                e == "pdf" || e == "epub"
            })
            .count();
        let nota = if documenti > 0 {
            tf(
                "\n{0} PDF/EPUB vengono riscritti: una copia dell'originale resta nella cartella del Registro.",
                &[&documenti],
            )
        } else {
            String::new()
        };
        let domanda = tf(
            "Scrivere i tag in {0} file?{1}\nSi annulla dal Registro, se i tag non sono stati cambiati dopo.",
            &[&piano.len(), &nota],
        );
        f.chiedi::<TagSezione>(&t("Esegui"), domanda, move |_, f| {
            f.in_fondo::<TagSezione, (usize, Vec<String>, Option<PathBuf>)>(
                &t("Scrittura tag"),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    tag::applica(&piano, Some(ferma), Some(&g))
                },
                |s, (n, errori, _), f| {
                    f.stato(tf("Tag scritti in {0} file. Annullabile dal Registro.", &[&n]));
                    if !errori.is_empty() {
                        let primi: Vec<&str> = errori.iter().take(20).map(String::as_str).collect();
                        f.attenzione(&t("Tag"), primi.join("\n"));
                    }
                    s.leggi_cartella(f);
                },
            );
        });
    }
}

impl Scheda for TagSezione {
    fn titolo(&self) -> &'static str {
        "Tag"
    }

    fn sezione(&self) -> &'static str {
        "Tag"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            ui.label(t("mp3, m4a, m4b, flac, ogg, opus, wv, mpc, tta, pdf, epub"));
        });
        for (i, r) in RIGHE.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(if i == 0 { t("Campi") } else { String::new() });
                for (k, larghezza) in r.iter() {
                    self.campi.campo(ui, k, &tag::etichetta(k), larghezza * 7.0);
                }
            });
        }
        let mut sfoglia = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Copertina"));
            self.campi.campo(ui, "immagine", "", 360.0);
            sfoglia = ui.button(t("Scegli immagine...")).clicked();
            ui.label(t("jpg o png, solo nei file audio"));
        });
        if sfoglia {
            self.scegli_immagine();
        }
        ui.label(tf(
            "Campo vuoto = non toccare. Scrivi {0} per cancellare quel tag o la copertina. PDF: titolo, artista (autore), commento (oggetto), genere (parole chiave). EPUB: anche anno.",
            &[&tag::VUOTO],
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Operazione"));
            self.campi.tendina(ui, "operazione", "", 200.0);
            self.campi.campo(ui, "modello", &t("modello"), 160.0);
            self.campi.campo(ui, "inizio", &t("primo numero"), 35.0);
            self.campi.casella(ui, "totale", &t("con totale (3/12)"));
        });
        ui.add_space(6.0);
        let voci = ["Leggi la cartella", "Carica il selezionato nei campi", "Anteprima", "Esegui gli spuntati"];
        match Tabella::<()>::pulsanti(ui, p, &voci, true) {
            Some(0) => self.leggi_cartella(f),
            Some(1) => self.carica(f),
            Some(2) => self.anteprima(f),
            Some(3) => self.esegui(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/tag.rs"]
mod prove;
