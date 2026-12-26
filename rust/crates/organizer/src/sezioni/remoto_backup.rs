// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il riquadro «Backup del telefono» della sezione Remoto: per ogni telefono abilitato la cartella,
//! cosa salvare, il ritmo, Avvia e Ferma, l'avanzamento e l'ultimo giro.

use egui::{ProgressBar, RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::remoto::dispositivi::Dispositivo;
use organizer_core::remoto::telefono::{self, CADENZE, CATEGORIE, Piano};
use organizer_core::{t, tf};

use super::{Remoto, TITOLO, vero};
use crate::pulsanti::Pulsante;
use crate::scheda::{Finestra, scegli_cartella};

fn nome_categoria(c: &str) -> String {
    match c {
        "foto" => t("Foto e video"),
        "documenti" => t("Documenti e Download"),
        "musica" => t("Musica e registrazioni"),
        "altre" => t("Cartelle scelte sul telefono"),
        "contatti" => t("Contatti"),
        "agenda" => t("Agenda"),
        "sms" => t("SMS"),
        "chiamate" => t("Registro chiamate"),
        "app" => t("App installate"),
        "impostazioni" => t("Impostazioni"),
        altro => altro.to_string(),
    }
}

fn nome_cadenza(c: &str) -> String {
    match c {
        "giorno" => t("Ogni giorno"),
        "settimana" => t("Ogni settimana"),
        _ => t("Solo quando premo Avvia"),
    }
}

fn data(secondi: u64) -> String {
    chrono::DateTime::from_timestamp(i64::try_from(secondi).unwrap_or(0), 0)
        .map(|x| x.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_default()
}

impl Remoto {
    /// Rilegge i piani dei telefoni abilitati.
    pub(super) fn leggi_piani(&mut self) {
        self.piani = if vero() {
            self.dispositivi.iter().filter(|d| !d.revocato).map(|d| (d.chiave.clone(), telefono::piano(&d.chiave))).collect()
        } else {
            Default::default()
        };
    }

    /// Quali backup stanno dentro una cartella condivisa. Tocca i dischi (uno di rete spento puo'
    /// bloccare): solo quando cambia qualcosa, mai a ogni giro.
    pub(super) fn vedi_condivisi(&mut self) {
        let vero_percorso = |p: &std::path::Path| std::fs::canonicalize(p).ok();
        let radici: Vec<_> = self.radici.iter().filter_map(|r| vero_percorso(r)).collect();
        self.backup_visti = self
            .piani
            .iter()
            .filter(|(_, x)| x.cartella.as_deref().and_then(vero_percorso).is_some_and(|c| radici.iter().any(|r| c.starts_with(r))))
            .map(|(k, _)| k.clone())
            .collect();
    }

    pub(super) fn disegna_backup(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let telefoni: Vec<Dispositivo> = self.dispositivi.iter().filter(|d| !d.revocato).cloned().collect();
        if telefoni.is_empty() {
            return;
        }
        ui.add_space(10.0);
        ui.label(RichText::new(t("Backup del telefono")).strong().color(p.testo));
        ui.label(
            RichText::new(t("Il telefono copia i suoi dati in una cartella di questo PC. Serve il Remoto acceso e Organizer aperto sul telefono. Sul PC non si cancella e non si sovrascrive niente. I dati interni delle app e le chat non si possono leggere."))
                .color(p.muto),
        );
        for d in &telefoni {
            let piano = self.piani.get(&d.chiave).cloned().unwrap_or_default();
            ui.push_id(&d.chiave, |ui| self.disegna_telefono(ui, f, d, &piano));
        }
    }

    fn disegna_telefono(&mut self, ui: &mut Ui, f: &mut Finestra, d: &Dispositivo, piano: &Piano) {
        let p = f.palette();
        let mut esito = None;
        ui.add_space(6.0);
        ui.label(RichText::new(d.etichetta()).strong().color(p.testo));
        ui.horizontal(|ui| {
            if ui.add(Pulsante::new(t("Scegli la cartella"), p)).clicked() {
                let iniziale = piano.cartella.as_ref().map(|c| c.display().to_string()).unwrap_or_default();
                if let Some(c) = scegli_cartella(&iniziale) {
                    esito = Some(telefono::metti_cartella(&d.chiave, &c));
                }
            }
            if piano.cartella.is_some() && ui.add(Pulsante::new(t("Non fare più il backup"), p)).clicked() {
                esito = Some(telefono::togli_cartella(&d.chiave));
            }
            match &piano.cartella {
                Some(c) => ui.add(egui::Label::new(RichText::new(c.display().to_string()).color(p.testo)).truncate()),
                None => ui.label(RichText::new(t("Nessuna cartella: il backup è spento.")).color(p.muto)),
            };
        });
        if self.backup_visti.contains(&d.chiave) {
            ui.label(RichText::new(t("Questa cartella sta dentro una condivisa: anche gli altri telefoni abbinati possono vedere il backup.")).color(p.avviso()));
        }
        ui.horizontal_wrapped(|ui| {
            for c in CATEGORIE {
                let mut accesa = piano.categorie.iter().any(|x| x == c);
                if ui.checkbox(&mut accesa, nome_categoria(c)).changed() {
                    esito = Some(telefono::metti_categoria(&d.chiave, c, accesa));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for c in CADENZE {
                if ui.radio(piano.cadenza == c, nome_cadenza(c)).clicked() {
                    esito = Some(telefono::metti_cadenza(&d.chiave, c));
                }
            }
        });
        let corso = telefono::in_corso(&d.chiave);
        ui.horizontal_wrapped(|ui| {
            if corso.is_some() || piano.richiesta != 0 {
                if ui.add(Pulsante::new(t("Ferma il backup"), p)).clicked() {
                    esito = Some(telefono::ferma(&d.chiave));
                }
            } else if ui.add_enabled(piano.cartella.as_ref().is_some_and(|c| c.is_dir()) && self.acceso(), Pulsante::new(t("Avvia il backup"), p)).clicked() {
                esito = Some(telefono::avvia(&d.chiave));
            }
            if let Some(dove) = telefono::cartella_del_telefono(piano, d).filter(|c| c.is_dir())
                && ui.add(Pulsante::new(t("Apri la cartella"), p)).clicked()
                && let Err(e) = organizer_core::processo::apri(&dove)
            {
                f.mostra_errore(&t(TITOLO), organizer_core::base::Errore::from(e));
            }
        });
        if let Some(g) = corso {
            let parte = if g.totali == 0 { 0.0 } else { (g.fatti as f32 / g.totali as f32).min(1.0) };
            ui.add(ProgressBar::new(parte).desired_width(320.0).text(tf("{0} di {1} file, {2}", &[&g.fatti, &g.totali, &misura(g.byte as f64)])));
        } else if piano.richiesta != 0 {
            ui.label(RichText::new(t("In attesa del telefono: apri Organizer sul telefono.")).color(p.testo));
        } else if let Some(g) = &piano.ultimo {
            let testo = tf("Ultimo backup {0}: {1} file copiati ({2}), {3} non riusciti.", &[&data(g.quando), &g.fatti, &misura(g.byte as f64), &g.errori]);
            ui.label(RichText::new(testo).color(p.muto));
            if !g.assenti.is_empty() {
                let quali = g.assenti.iter().map(|c| nome_categoria(c)).collect::<Vec<_>>().join(", ");
                let testo = tf("Non salvati: {0}. Sul telefono manca il permesso, o la lettura non è riuscita.", &[&quali]);
                ui.label(RichText::new(testo).color(p.avviso()));
            }
        }
        if let Some(e) = esito {
            if let Err(e) = e {
                f.mostra_errore(&t(TITOLO), e);
            }
            self.leggi_piani();
            self.vedi_condivisi();
        }
    }
}
