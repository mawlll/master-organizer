// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Sincronizza: coppie di cartelle (origine e destinazione) tenute uguali in una sola direzione.
//! «Confronta» mostra cosa succederebbe a ogni file; per i conflitti (la destinazione e' piu'
//! nuova) si sceglie file per file; «Sincronizza» chiede conferma col riassunto. Le versioni
//! vecchie e, nel modo Specchio, i file in piu' vanno nel Cestino: si rimettono dal Registro.

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::lingua::segna;
use organizer_core::sincronizza::{self as sinc, Categoria, Coppia, Modo, Piano, Risultato, Scelta, Scelte};
use organizer_core::{ambiente, t, tf};

use crate::campi::Campi;
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella};

const TITOLO: &str = "Sincronizza";
/// Le voci della tendina del modo, nell'ordine di [`Modo`].
const MODI: [&str; 2] = [segna("Copia (aggiunge e aggiorna)"), segna("Specchio (toglie anche, nel Cestino)")];
/// La colonna della scelta per i conflitti.
const COLONNA_SCELTA: usize = 4;

pub struct Sincronizza {
    pub campi: Campi,
    pub coppie: Vec<Coppia>,
    /// l'id della coppia scelta nell'elenco
    pub scelta: Option<String>,
    /// percorso relativo del file
    pub tab: Tabella<String>,
    /// l'ultimo confronto, quello che «Sincronizza» esegue
    pub piano: Option<Piano>,
    pub scelte: Scelte,
}

impl Default for Sincronizza {
    fn default() -> Self {
        Sincronizza {
            campi: Campi::nuovi()
                .con_testo("nome", "")
                .con_testo("origine", "")
                .con_testo("destinazione", "")
                .con_scelta("modo", &MODI)
                .fuori_firma(&["nome", "origine", "destinazione", "modo"]),
            coppie: if vero() { sinc::carica() } else { Vec::new() },
            scelta: None,
            tab: Tabella::new(
                &["file", "stato", "origine", "destinazione", "scelta"],
                &[380.0, 150.0, 100.0, 100.0, 130.0],
            ),
            piano: None,
            scelte: Scelte::new(),
        }
    }
}

/// I collaudi senza cartella dati di prova non toccano le coppie vere.
fn vero() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

/// La coppia in una riga: «Foto: C:\Foto -> E:\Foto (Copia ...)».
pub fn descrivi(k: &Coppia) -> String {
    format!("{}: {} -> {}  ({})", k.nome, k.origine.display(), k.destinazione.display(), k.modo.testo())
}

impl Sincronizza {
    fn corrente(&self) -> Option<Coppia> {
        let id = self.scelta.as_ref()?;
        self.coppie.iter().find(|k| &k.id == id).cloned()
    }

    /// Dimentica l'ultimo confronto (coppia cambiata o tolta).
    fn dimentica(&mut self) {
        self.tab.svuota_tenendo_firma();
        self.piano = None;
        self.scelte.clear();
    }

    /// La coppia scritta nei campi (senza id).
    fn dai_campi(&self, f: &mut Finestra) -> Option<Coppia> {
        let origine = self.campi.cartella_valida("origine", f, "cartella")?;
        let destinazione = self.campi.cartella_valida("destinazione", f, "cartella")?;
        let mut nome = self.campi.testo("nome").trim().to_string();
        if nome.is_empty() {
            nome = organizer_core::base::nome(&origine).chars().take(organizer_core::impostazioni::NOME_MAX).collect();
        }
        let modo = if self.campi.indice("modo") == 1 { Modo::Specchio } else { Modo::Copia };
        Some(Coppia { id: String::new(), nome, origine, destinazione, modo })
    }

    fn salva(&mut self, coppia: Coppia, f: &mut Finestra) {
        match sinc::metti(coppia) {
            Ok(k) => {
                self.coppie = sinc::carica();
                self.scelta = Some(k.id);
                self.dimentica();
                f.stato(t("Coppia salvata."));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        }
    }

    pub fn aggiungi(&mut self, f: &mut Finestra) {
        if let Some(k) = self.dai_campi(f) {
            self.salva(k, f);
        }
    }

    /// Salva i campi sulla coppia scelta (stesso id).
    pub fn modifica(&mut self, f: &mut Finestra) {
        let Some(vecchia) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima una coppia nell'elenco."));
            return;
        };
        if let Some(k) = self.dai_campi(f) {
            self.salva(Coppia { id: vecchia.id, ..k }, f);
        }
    }

    /// Toglie la coppia dall'elenco: i file non si toccano.
    pub fn togli(&mut self, f: &mut Finestra) {
        let Some(k) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima una coppia nell'elenco."));
            return;
        };
        let domanda = tf("Togliere la coppia «{0}» dall'elenco? I file delle due cartelle non si toccano.", &[&k.nome]);
        f.chiedi::<Sincronizza>(&t(TITOLO), domanda, move |s, f| match sinc::togli(&k.id) {
            Ok(_) => {
                s.coppie = sinc::carica();
                s.scelta = None;
                s.dimentica();
                f.stato(t("Coppia tolta."));
            }
            Err(e) => f.mostra_errore(&t(TITOLO), e),
        });
    }

    /// Sceglie una coppia dell'elenco e ne mette i valori nei campi.
    pub fn usa(&mut self, id: &str) {
        let Some(k) = self.coppie.iter().find(|k| k.id == id).cloned() else { return };
        self.campi.metti_testo("nome", &k.nome);
        self.campi.metti_testo("origine", &k.origine.display().to_string());
        self.campi.metti_testo("destinazione", &k.destinazione.display().to_string());
        self.campi.metti_indice("modo", usize::from(k.modo == Modo::Specchio));
        self.scelta = Some(k.id);
        self.dimentica();
    }

    pub fn confronta(&mut self, f: &mut Finestra) {
        let Some(k) = self.corrente() else {
            f.avviso(&t(TITOLO), t("Scegli prima una coppia nell'elenco."));
            return;
        };
        f.in_fondo::<Sincronizza, Piano>(
            &t("Confronta"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                sinc::confronta(&k, Some(ferma), Some(&g))
            },
            |s, piano, f| s.mostra(piano, f),
        );
    }

    fn mostra(&mut self, piano: Piano, f: &mut Finestra) {
        self.tab.svuota(f, self.campi.firma());
        self.scelte.clear();
        let byte = |n: u64, c: bool| if c { misura(n as f64) } else { String::new() };
        for v in piano.voci.iter().filter(|v| v.categoria != Categoria::Uguale) {
            let conflitto = v.categoria == Categoria::Conflitto;
            let valori = vec![
                v.rel.clone(),
                v.categoria.testo(),
                byte(v.byte_origine, v.origine.is_some()),
                byte(v.byte_destinazione, !matches!(v.categoria, Categoria::Nuovo)),
                if conflitto { Scelta::Salta.testo() } else { String::new() },
            ];
            self.tab.aggiungi(v.rel.clone(), valori, Come::spenta().bloccato(!conflitto));
        }
        let mut testo = tf(
            "Nuovi {0}, cambiati {1}, uguali {2}, solo nella destinazione {3}, conflitti {4}.",
            &[
                &piano.quanti(Categoria::Nuovo),
                &piano.quanti(Categoria::Cambiato),
                &piano.quanti(Categoria::Uguale),
                &piano.quanti(Categoria::SoloDestinazione),
                &piano.quanti(Categoria::Conflitto),
            ],
        );
        if !piano.saltati.is_empty() {
            testo.push(' ');
            testo.push_str(&tf("Collegamenti saltati: {0}.", &[&piano.saltati.len()]));
        }
        f.stato(super::con_cloud(testo, piano.solo_cloud.len()));
        if !piano.illeggibili.is_empty() {
            let righe: Vec<String> =
                piano.illeggibili.iter().take(20).map(|x| format!("{}: {}", x.percorso, x.motivo)).collect();
            f.attenzione(
                &t(TITOLO),
                format!("{}\n{}", tf("{0} file non letti:", &[&piano.illeggibili.len()]), righe.join("\n")),
            );
        }
        self.piano = Some(piano);
    }

    /// Mette la scelta sui conflitti spuntati.
    pub fn scegli_conflitti(&mut self, scelta: Scelta, f: &mut Finestra) {
        let mut quanti = 0;
        for r in self.tab.righe.iter_mut().filter(|r| r.attivo && !r.bloccato) {
            self.scelte.insert(r.ogg.clone(), scelta);
            if let Some(c) = r.valori.get_mut(COLONNA_SCELTA) {
                *c = scelta.testo();
            }
            quanti += 1;
        }
        if quanti == 0 {
            f.avviso(&t(TITOLO), t("Spunta prima i conflitti nell'elenco."));
        }
    }

    pub fn sincronizza(&mut self, f: &mut Finestra) {
        let Some(piano) = self.piano.clone() else {
            f.avviso(&t(TITOLO), t("Prima premi «Confronta»."));
            return;
        };
        let scelte = self.scelte.clone();
        let conflitti = piano.quanti(Categoria::Conflitto);
        let decisi =
            piano.di(Categoria::Conflitto).filter(|v| scelte.get(&v.rel).is_some_and(|s| *s != Scelta::Salta)).count();
        let (nuovi, cambiati) = (piano.quanti(Categoria::Nuovo), piano.quanti(Categoria::Cambiato));
        let tolti = if piano.toglie() { piano.quanti(Categoria::SoloDestinazione) } else { 0 };
        if nuovi + cambiati + decisi + tolti == 0 && piano.cartelle.is_empty() {
            f.avviso(&t(TITOLO), t("Niente da sincronizzare: le cartelle sono già allineate."));
            return;
        }
        if piano.origine_vuota() {
            f.avviso(
                &t(TITOLO),
                t("L'origine è vuota e la destinazione no: nel modo Specchio la svuoterei tutta. Controlla l'origine (disco staccato?); non tolgo niente."),
            );
            return;
        }
        let molte = piano.molte_rimozioni();
        let mut domanda = tf(
            "Sincronizzare «{0}»?\n\nCopio {1} file nuovi.\nAggiorno {2} file: le versioni vecchie vanno nel Cestino.\nNel Cestino {3} file che ci sono solo nella destinazione.\nConflitti: {4} ({5} saltati).\nDa scrivere: {6}.",
            &[
                &piano.coppia.nome,
                &nuovi,
                &cambiati,
                &tolti,
                &conflitti,
                &conflitti.saturating_sub(decisi),
                &misura(piano.byte_da_copiare(&scelte) as f64),
            ],
        );
        if molte {
            domanda.push_str("\n\n");
            domanda.push_str(&tf(
                "ATTENZIONE: lo Specchio toglierebbe {0} file su {1} della destinazione. Se l'origine è staccata o svuotata per sbaglio, fermati qui.",
                &[&tolti, &piano.file_destinazione],
            ));
        }
        f.chiedi::<Sincronizza>(&t(TITOLO), domanda, move |_, f| {
            if !molte {
                Self::avvia(piano, scelte, f);
                return;
            }
            // tanti file tolti: una seconda domanda, che parte da «No»
            let seconda = tf(
                "Sicuro? Tolgo {0} file dalla destinazione «{1}». Vanno nel Cestino del sistema, che ha un limite di spazio: se non ci stanno, non tolgo niente.",
                &[&tolti, &piano.coppia.destinazione.display()],
            );
            f.chiedi::<Sincronizza>(&t(TITOLO), seconda, move |_, f| {
                let mut piano = piano;
                piano.consenti_molte_rimozioni = true;
                Self::avvia(piano, scelte, f);
            });
            f.segna_irreversibile();
        });
    }

    /// Il giro vero, in fondo, dopo le conferme.
    fn avvia(piano: Piano, scelte: Scelte, f: &mut Finestra) {
        {
            f.in_fondo::<Sincronizza, Risultato>(
                &t(TITOLO),
                true,
                move |ferma, av| {
                    let g = av.come_fn();
                    sinc::applica(&piano, &scelte, Some(ferma), Some(&g))
                },
                |s, r, f| {
                    s.dimentica();
                    let mut testo = tf(
                        "Copiati {0}, aggiornati {1} (le versioni vecchie nel Cestino), nel Cestino {2}, conflitti saltati {3}.",
                        &[&r.copiati, &r.aggiornati, &r.al_cestino, &r.conflitti_saltati],
                    );
                    if r.tenuti_entrambi > 0 {
                        testo.push(' ');
                        testo.push_str(&tf("Tenuti entrambi: {0}.", &[&r.tenuti_entrambi]));
                    }
                    if r.fermato {
                        testo.push(' ');
                        testo.push_str(&t("fermato dall'utente"));
                    }
                    f.stato(testo);
                    let problemi: Vec<String> = r.avvisi.iter().chain(&r.non_riusciti).take(20).cloned().collect();
                    if !problemi.is_empty() {
                        f.attenzione(&t(TITOLO), problemi.join("\n"));
                    }
                },
            );
        }
    }
}

impl Scheda for Sincronizza {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Sincronizza"
    }

    fn apri_cartella(&mut self, cartella: &std::path::Path) {
        self.campi.metti_testo("origine", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Copia i file nuovi e aggiorna quelli cambiati, solo dall'origine alla destinazione. Le versioni vecchie e, nel modo Specchio, i file in più vanno nel Cestino del sistema e si rimettono dal Registro. Il Cestino ha un limite di spazio: se non ci stanno tutti, quei file non si toccano.",
                ))
                .color(p.tenue),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        self.campi.cartella(ui, p, "origine", &t("Origine"));
        self.campi.cartella(ui, p, "destinazione", &t("Destinazione"));
        ui.horizontal_wrapped(|ui| {
            self.campi.campo(ui, "nome", &t("Nome"), 160.0);
            self.campi.tendina(ui, "modo", &t("Modo"), 260.0);
            if ui.add(Pulsante::new(t("Aggiungi la coppia"), p)).clicked() {
                self.aggiungi(f);
            }
            if ui.add(Pulsante::new(t("Salva le modifiche"), p)).clicked() {
                self.modifica(f);
            }
            if ui.add(Pulsante::new(t("Togli la coppia"), p)).clicked() {
                self.togli(f);
            }
        });
        ui.add_space(6.0);
        if self.coppie.is_empty() {
            ui.label(
                RichText::new(t("Nessuna coppia. Scegli origine e destinazione, poi «Aggiungi la coppia»."))
                    .color(p.muto),
            );
        }
        let mut scelta = None;
        egui::ScrollArea::vertical().id_salt("coppie").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
            for k in &self.coppie {
                let attiva = self.scelta.as_deref() == Some(k.id.as_str());
                if ui.selectable_label(attiva, descrivi(k)).clicked() {
                    scelta = Some(k.id.clone());
                }
            }
        });
        if let Some(id) = scelta {
            self.usa(&id);
        }
        ui.add_space(6.0);
        match Tabella::<()>::pulsanti(
            ui,
            p,
            &[
                "Confronta",
                "Conflitti spuntati: salta",
                "Conflitti spuntati: tieni entrambi",
                "Conflitti spuntati: usa l'origine",
                "Sincronizza adesso",
            ],
            true,
        ) {
            Some(0) => self.confronta(f),
            Some(1) => self.scegli_conflitti(Scelta::Salta, f),
            Some(2) => self.scegli_conflitti(Scelta::TieniEntrambi, f),
            Some(3) => self.scegli_conflitti(Scelta::UsaOrigine, f),
            Some(4) => self.sincronizza(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/sincronizza.rs"]
mod prove;
