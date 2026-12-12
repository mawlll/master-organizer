// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi installati: tutti i programmi del computer, con la versione nuova quando c'e',
//! l'aggiornamento in un clic (gli spuntati o tutti) e la disinstallazione degli spuntati.
//! Windows con winget (in una finestra nera), Linux con apt o pacman (permessi da pkexec),
//! macOS con Homebrew. Con apt, prima di disinstallare si mostra TUTTO quello che se ne andrebbe.

use std::collections::HashSet;

use egui::{RichText, Ui};
use organizer_core::aggiorna::{self, installati::Installato};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, pacchetti_linux as pl, processo, t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Installati {
    pub campi: Campi,
    pub tab: Tabella<String>,
    /// winget, apt, pacman o brew; `None` = sistema non supportato.
    pub fam: Option<&'static str>,
    /// Tutto l'elenco letto; la tabella ne mostra la parte che passa il filtro.
    pub voci: Vec<Installato>,
    /// Il filtro con cui e' stata riempita la tabella (cerca, solo con aggiornamenti).
    filtro: (String, bool),
    /// Gli id spuntati, anche quelli che il filtro adesso nasconde.
    spuntati: HashSet<String>,
    caricato: bool,
}

impl Default for Installati {
    fn default() -> Self {
        Self::con(if ambiente::windows() { Some("winget") } else { pl::famiglia(None) })
    }
}

impl Installati {
    pub fn con(fam: Option<&'static str>) -> Self {
        let campi = Campi::nuovi()
            .con_testo("cerca", "")
            .con_spunta("solo_nuovi", false)
            .non_ricordare(&["cerca"])
            .fuori_firma(&["cerca", "solo_nuovi"]);
        let tab = Tabella::new(&["programma", "id", "versione", "disponibile"], &[300.0, 320.0, 130.0, 130.0]);
        Installati { campi, tab, fam, voci: Vec::new(), filtro: (String::new(), false), spuntati: HashSet::new(), caricato: false }
    }

    fn filtro_ora(&self) -> (String, bool) {
        (self.campi.testo("cerca").trim().to_lowercase(), self.campi.spunta("solo_nuovi"))
    }

    /// Rimette in tabella le voci che passano il filtro; le spunte restano.
    pub fn riempi(&mut self) {
        // le righe visibili dicono com'e' adesso la loro spunta; quelle nascoste restano com'erano
        for r in &self.tab.righe {
            if r.attivo {
                self.spuntati.insert(r.ogg.clone());
            } else {
                self.spuntati.remove(&r.ogg);
            }
        }
        let spuntati = &self.spuntati;
        self.filtro = self.filtro_ora();
        let (cerca, solo_nuovi) = self.filtro.clone();
        self.tab.svuota_tenendo_firma();
        for v in &self.voci {
            let passa = (cerca.is_empty()
                || v.nome.to_lowercase().contains(&cerca)
                || v.id.to_lowercase().contains(&cerca))
                && (!solo_nuovi || v.nuova.is_some());
            if !passa {
                continue;
            }
            let come = if v.aggiornabile || v.rimovibile {
                let c = Come::default().attivo(spuntati.contains(&v.id));
                // la versione nuova c'e' ma l'id non e' sicuro sulla riga di comando: solo «Aggiorna tutto»
                if v.nuova.is_some() && !v.aggiornabile { c.tag(Tag::Problema) } else { c }
            } else if v.nuova.is_some() {
                // la versione nuova c'e' ma l'id non e' sicuro sulla riga di comando: solo «Aggiorna tutto»
                Come::default().bloccato(true).tag(Tag::Problema)
            } else {
                Come::default().bloccato(true).tag(Tag::Spento)
            };
            let valori = vec![v.nome.clone(), v.id.clone(), v.versione.clone(), v.nuova.clone().unwrap_or_default()];
            self.tab.aggiungi(v.id.clone(), valori, come);
        }
        self.tab.metti_firma(self.campi.firma());
    }

    fn da_aggiornare(&self) -> usize {
        self.voci.iter().filter(|v| v.nuova.is_some()).count()
    }

    /// «Controlla aggiornamenti»: rilegge i programmi installati.
    pub fn carica(&mut self, f: &mut Finestra) {
        self.caricato = true;
        let Some(fam) = self.fam else {
            f.stato(if ambiente::mac() {
                t("Serve Homebrew (brew.sh).")
            } else {
                t("Sistema non supportato: servono apt, dnf, zypper o pacman.")
            });
            return;
        };
        f.in_fondo::<Installati, Vec<Installato>>(
            &t("Ricerca aggiornamenti"),
            false,
            move |_, _| aggiorna::installati::installati(fam),
            |s, voci, f| {
                s.voci = voci;
                s.riempi();
                f.stato(tf("{0} programmi installati, {1} da aggiornare.", &[&s.voci.len(), &s.da_aggiornare()]));
            },
        );
    }

    /// «Aggiorna gli spuntati».
    pub fn aggiorna_spuntati(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let Some(ids) = self.spuntati_che(f, |v| v.aggiornabile) else { return };
        if ids.is_empty() {
            f.avviso(&t("Programmi installati"), t("Nessuno degli spuntati ha un aggiornamento."));
            return;
        }
        let domanda = aggiorna::domanda_sistema_intero(fam).unwrap_or_else(|| tf("Aggiornare {0} programmi?", &[&ids.len()]));
        let cmd = aggiorna::comando(fam, &ids, None);
        self.lancia(f, fam, domanda, cmd, false);
    }

    /// Gli id spuntati e visibili che passano `tiene` (quello che si vede e' quello che si fa);
    /// `None`, con l'avviso gia' dato, se non c'e' niente di spuntato.
    fn spuntati_che(&self, f: &mut Finestra, tiene: impl Fn(&Installato) -> bool) -> Option<Vec<String>> {
        let firma = self.campi.firma();
        let scelti: Vec<String> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            // spunte c'erano ma le opzioni sono cambiate: l'avviso l'ha gia' dato la tabella
            if !self.tab.righe.iter().any(|r| r.attivo) {
                f.avviso(&t("Programmi installati"), t("Niente di spuntato."));
            }
            return None;
        }
        let mut ids: Vec<String> =
            scelti.into_iter().filter(|id| self.voci.iter().any(|v| &v.id == id && tiene(v))).collect();
        ids.sort();
        ids.dedup();
        Some(ids)
    }

    /// «Disinstalla gli spuntati»: chiede mostrando l'elenco (con apt: anche quello che apt
    /// toglierebbe in piu'), poi disinstalla e rilegge l'elenco.
    pub fn disinstalla_spuntati(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let Some(ids) = self.spuntati_che(f, |v| v.rimovibile) else { return };
        if ids.is_empty() {
            f.avviso(&t("Programmi installati"), t("Nessuno degli spuntati si può disinstallare da qui."));
            return;
        }
        let nomi: Vec<String> = ids
            .iter()
            .map(|id| self.voci.iter().find(|v| &v.id == id).map_or_else(|| id.clone(), |v| v.nome.clone()))
            .collect();
        if fam != "apt" {
            let mut domanda = tf("Disinstallare {0} programmi?", &[&ids.len()]) + "\n\n" + &elenco_breve(&nomi);
            if fam == "winget" {
                domanda.push_str("\n\n");
                domanda.push_str(&t("Si apre la finestra nera: alcuni programmi fanno le loro domande."));
            }
            let cmd = aggiorna::installati::comando_rimuovi(fam, &ids, None);
            self.lancia(f, fam, domanda, cmd, true);
            return;
        }
        // apt: prima la prova a vuoto, per dire TUTTO quello che se ne va
        let ids2 = ids.clone();
        f.in_fondo::<Installati, Vec<String>>(
            &t("Controllo dipendenze"),
            false,
            move |_, _| aggiorna::installati::anteprima_rimozione("apt", &ids2),
            move |s, via, f| {
                let extra: Vec<String> = via.iter().filter(|p| !ids.contains(p)).cloned().collect();
                let mut domanda = tf("Disinstallare {0} programmi?", &[&ids.len()]) + "\n\n" + &elenco_breve(&nomi);
                if !extra.is_empty() {
                    domanda.push_str("\n\n");
                    domanda.push_str(&tf(
                        "ATTENZIONE: apt toglie anche {0} pacchetti che ne hanno bisogno:",
                        &[&extra.len()],
                    ));
                    domanda.push('\n');
                    domanda.push_str(&elenco_breve(&extra));
                }
                let cmd = aggiorna::installati::comando_rimuovi("apt", &ids, None);
                s.lancia(f, "apt", domanda, cmd, true);
            },
        );
    }

    /// «Aggiorna tutto»: tutto quello che ha una versione nuova, in un clic.
    pub fn aggiorna_tutto(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let n = self.da_aggiornare();
        if n == 0 {
            f.avviso(&t("Programmi installati"), t("Nessun aggiornamento disponibile."));
            return;
        }
        let domanda = aggiorna::domanda_sistema_intero(fam).unwrap_or_else(|| tf("Aggiornare {0} programmi?", &[&n]));
        let cmd = aggiorna::installati::comando_tutto(fam, None);
        self.lancia(f, fam, domanda, cmd, false);
    }

    /// Chiede, poi aggiorna (o disinstalla, con `via`): winget nella finestra nera, gli altri qui
    /// (la password la chiede pkexec), e alla fine rilegge l'elenco.
    fn lancia(
        &mut self,
        f: &mut Finestra,
        fam: &'static str,
        domanda: String,
        cmd: organizer_core::Esito<Vec<String>>,
        via: bool,
    ) {
        let titolo = t("Programmi installati");
        let cmd = match cmd {
            Ok(c) => c,
            Err(e) => {
                f.mostra_errore(&titolo, e);
                return;
            }
        };
        if cmd.first().is_some_and(|c| c == "pkexec") && pl::manca_pkexec() {
            f.attenzione(&titolo, t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."));
            return;
        }
        f.chiedi::<Installati>(&titolo, domanda, move |_, f| {
            if fam == "winget" {
                match processo::avvia_in_console(&cmd) {
                    Ok(()) if via => f.stato(t("Disinstallazione avviata nella finestra nera.")),
                    Ok(()) => f.stato(t("Aggiornamento avviato nella finestra nera.")),
                    Err(e) => f.mostra_errore(&t("Programmi installati"), organizer_core::Errore::Io(e)),
                }
                return;
            }
            f.in_fondo::<Installati, (i32, String)>(
                &if via { t("Disinstallazione") } else { t("Aggiornamento") },
                false,
                move |_, _| Ok(super::programmi::esegui(&cmd)),
                move |s, (codice, coda), f| {
                    let titolo = t("Programmi installati");
                    if codice == 126 || codice == 127 {
                        let testo = if via {
                            t("Password non data: niente disinstallato.")
                        } else {
                            t("Password non data: niente aggiornato.")
                        };
                        f.avviso(&titolo, testo);
                    } else if codice != 0 && via {
                        f.attenzione(&titolo, tf("Disinstallazione non riuscita (codice {0}).\n\n{1}", &[&codice, &coda]));
                    } else if codice != 0 {
                        f.attenzione(&titolo, tf("Aggiornamento non riuscito (codice {0}).\n\n{1}", &[&codice, &coda]));
                    } else {
                        f.stato(if via { t("Disinstallazione finita.") } else { t("Aggiornamento finito.") });
                    }
                    s.carica(f);
                },
            );
        });
    }

    /// La nota sotto il filtro e se e' un errore (sistema non supportato).
    fn nota(&self) -> (String, bool) {
        match self.fam {
            Some(fam) => (
                tf(
                    "Tutti i programmi installati ({0}). Spunta quelli da aggiornare o da disinstallare, oppure «Aggiorna tutto». I permessi li chiede il sistema.",
                    &[&fam],
                ),
                false,
            ),
            None if ambiente::mac() => (t("Serve Homebrew (brew.sh)."), true),
            None => (t("Sistema non supportato: servono apt, dnf, zypper o pacman."), true),
        }
    }
}

impl Scheda for Installati {
    fn titolo(&self) -> &'static str {
        "Programmi installati"
    }

    fn sezione(&self) -> &'static str {
        "Installati"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        if !self.caricato && !f.occupato() {
            self.carica(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal(|ui| {
            self.campi.campo(ui, "cerca", &t("Cerca"), 260.0);
            self.campi.casella(ui, "solo_nuovi", &t("Solo con aggiornamenti"));
        });
        if self.filtro_ora() != self.filtro {
            self.riempi();
        }
        let (nota, errore) = self.nota();
        ui.label(RichText::new(nota).color(if errore { p.errore } else { p.tenue }));
        ui.add_space(6.0);
        let voci = [
            segna("Controlla aggiornamenti"),
            segna("Aggiorna gli spuntati"),
            segna("Aggiorna tutto"),
            segna("Disinstalla gli spuntati"),
        ];
        match crate::tabella::Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato()) {
            Some(0) => self.carica(f),
            Some(1) => self.aggiorna_spuntati(f),
            Some(2) => self.aggiorna_tutto(f),
            Some(3) => self.disinstalla_spuntati(f),
            _ => {}
        }
        self.tab.disegna(ui, p, f);
    }
}

/// I primi 15 nomi, uno per riga, e «... e altri N».
fn elenco_breve(nomi: &[String]) -> String {
    let mut righe: Vec<String> = nomi.iter().take(15).map(|n| format!("• {n}")).collect();
    if nomi.len() > 15 {
        righe.push(tf("... e altri {0}", &[&(nomi.len() - 15)]));
    }
    righe.join("\n")
}

#[cfg(test)]
#[path = "prove/installati.rs"]
mod prove;
