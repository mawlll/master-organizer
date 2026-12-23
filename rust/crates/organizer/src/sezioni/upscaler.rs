// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! DLSS e FSR: quali giochi li sanno gia' usare, e OptiScaler per avere FSR al posto di DLSS sulle schede che
//! non ce l'hanno (o, nei giochi Unity, dove non c'e' niente). Solo software libero, solo file aggiunti, mai con
//! un anti-cheat riconosciuto. Per tutti gli altri giochi si dice come ingrandire l'immagine da fuori.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::base::{Errore, Ferma, nome};
use organizer_core::giochi::upscaler::{self as ups, Messo, Sa};
use organizer_core::giochi::online::{self, Gioca};
use organizer_core::giochi::{self, Gioco, Negozio, Stato};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, processo, t, tf};

use super::{avviso_giochi, giochi as elenco};
use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag, apri_file};

const TITOLO: &str = segna("DLSS e FSR");
const VISTE: [&str; 3] = [segna("Tutti i giochi"), segna("Dove si può mettere"), segna("Dove c'è già")];

/// Un gioco e cosa se ne sa.
pub struct Riga {
    gioco: Gioco,
    pub sa: Sa,
    /// perche' OptiScaler non si mette
    pub no: Option<String>,
    /// dove l'abbiamo messo: resta da togliere anche se il gioco non e' piu' nell'elenco
    cartella: Option<PathBuf>,
}

impl Riga {
    fn guarda(mut gioco: Gioco, scelto: Option<PathBuf>, ferma: &Ferma) -> Riga {
        // il programma scelto a mano vale come quello di un gioco aggiunto a mano
        let sa = match scelto {
            Some(p) => ups::guarda_con(&gioco, &p, ferma),
            None => ups::guarda(&gioco, ferma),
        };
        let cartella = sa.programma.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        // di un gioco in una cartella con dentro altro i file non si erano guardati
        if let Some(d) = cartella.as_deref().filter(|_| gioco.anticheat.is_empty()) {
            gioco.anticheat.extend(ups::anticheat_intorno(d));
        }
        let no = if gioco.stato == Stato::Manca { Some(elenco::stato(gioco.stato)) } else { ups::perche_no(&gioco.anticheat, &sa) };
        Riga { gioco, sa, no, cartella }
    }

    /// Una cartella dove l'abbiamo messo e che non e' piu' nell'elenco dei giochi.
    fn senza_gioco(m: ups::Registrato) -> Riga {
        let stato = if m.cartella.is_dir() { Stato::Pronto } else { Stato::Manca };
        let come = if m.nome.is_empty() { nome(&m.cartella) } else { m.nome };
        let sa = Sa { messo: Messo::DaQui, ..Default::default() };
        let gioco = Gioco { nome: come, cartella: m.cartella.clone(), stato, ..Default::default() };
        Riga { gioco, sa, no: Some(t("OptiScaler c'è già.")), cartella: Some(m.cartella) }
    }

    /// Un gioco Unity senza niente di suo: serve anche l'aggiunta.
    fn unity(&self) -> bool {
        self.sa.unity && !self.sa.qualcosa()
    }
}

pub struct Upscaler {
    campi: Campi,
    /// il numero della riga in `letti`
    pub tab: Tabella<usize>,
    pub letti: Option<Vec<Riga>>,
    /// cosa si sapeva degli anti-cheat quando si sono letti ([`online::versione`])
    saputo: [Option<std::time::SystemTime>; 2],
}

impl Default for Upscaler {
    fn default() -> Self {
        let colonne = [segna("gioco"), segna("sa già usare"), segna("OptiScaler"), segna("anti-cheat"), segna("programma")];
        let mut tab = Tabella::new(&colonne, &[220.0, 200.0, 190.0, 130.0, 260.0]);
        tab.senza_spunte = true;
        let campi = Campi::nuovi().con_testo("cerca", "").con_scelta("vista", &VISTE);
        Upscaler { campi: campi.non_ricordare(&["cerca"]).fuori_firma(&["cerca", "vista"]), tab, letti: None, saputo: [None; 2] }
    }
}

/// Quello che si e' messo in un gioco che non e' piu' nell'elenco ha una riga sua, per poterlo togliere.
fn riporta(m: ups::Registrato, righe: &mut Vec<Riga>) {
    let stessa = |a: &Path, b: &Path| giochi::dentro(a, b) && giochi::dentro(b, a);
    for r in righe.iter().filter(|r| r.sa.messo == Messo::DaQui) {
        let Some(c) = &r.cartella else { continue };
        // la seconda: il percorso di prima, quando il disco aveva un'altra lettera
        if stessa(c, &m.cartella) || (!m.cartella.is_dir() && ups::messo_quando_era_in(c).as_ref() == Some(&m.cartella)) {
            return;
        }
    }
    righe.push(Riga::senza_gioco(m));
}

fn a_capo(pezzi: &[String]) -> String {
    pezzi.join("\n\n")
}

impl Upscaler {
    pub fn leggi(&mut self, f: &mut Finestra) {
        let saputo = online::versione();
        f.in_fondo::<Upscaler, (Vec<Riga>, Option<String>)>(
            &t(TITOLO),
            true,
            |ferma, av| {
                let trovati = giochi::trova().giochi;
                let quanti = trovati.len();
                let mut righe = Vec::with_capacity(quanti);
                for (n, mut g) in trovati.into_iter().enumerate() {
                    if ferma.richiesto() {
                        return Err(Errore::Annullato);
                    }
                    av.av(n, quanti);
                    giochi::riconosci(&mut g, ferma);
                    righe.push(Riga::guarda(g, None, ferma));
                }
                // fermato durante l'ultimo: quello che se ne sa e' a meta'
                if ferma.richiesto() {
                    return Err(Errore::Annullato);
                }
                let (messi, errore) = match ups::messi() {
                    Ok(v) => (v, None),
                    Err(e) => (Vec::new(), Some(e.to_string())),
                };
                for m in messi {
                    riporta(m, &mut righe);
                }
                Ok((righe, errore))
            },
            move |s, (righe, errore), f| {
                s.saputo = saputo;
                let (si, forse): (Vec<_>, Vec<_>) = righe.iter().filter(|r| r.no.is_none()).partition(|r| r.sa.qualcosa() || r.unity());
                f.stato(tf("{0} giochi guardati: OptiScaler si può mettere in {1}, e forse in altri {2}.", &[&righe.len(), &si.len(), &forse.len()]));
                s.letti = Some(righe);
                s.elenca(f);
                if let Some(e) = errore {
                    f.attenzione(&t(TITOLO), e);
                }
            },
        );
    }

    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let Some(letti) = &self.letti else { return };
        let cerca = self.campi.testo("cerca").to_lowercase();
        let vista = self.campi.indice("vista");
        for (i, r) in letti.iter().enumerate() {
            let vale = match vista {
                1 => r.no.is_none(),
                2 => r.sa.messo != Messo::No,
                _ => true,
            };
            if !vale || !r.gioco.nome.to_lowercase().contains(&cerca) {
                continue;
            }
            let (stato, tag) = match (r.sa.messo, &r.no) {
                // il gioco si e' aggiornato e adesso ne ha uno: cosi' si rischia il ban
                (Messo::DaQui, _) if !r.gioco.anticheat.is_empty() => (t("da togliere"), Tag::Problema),
                (Messo::DaQui, _) => (t("messo da qui"), Tag::Nessuno),
                (Messo::DaAltri, _) => (t("messo da altri"), Tag::Spento),
                (Messo::No, Some(_)) => (t("no"), Tag::Spento),
                (Messo::No, None) if r.unity() => (t("si può, con l'aggiunta per Unity"), Tag::Nessuno),
                (Messo::No, None) if r.sa.qualcosa() => (t("si può mettere"), Tag::Nessuno),
                (Messo::No, None) => (t("forse"), Tag::Nessuno),
            };
            let anticheat = if r.gioco.anticheat.is_empty() { t("non riconosciuto") } else { r.gioco.anticheat.join(", ") };
            let usa = if r.sa.qualcosa() || r.sa.dlss_g { r.sa.elenco().join(", ") } else { t("non si vede") };
            let programma = r.sa.programma.as_ref().or(r.cartella.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
            self.tab.aggiungi(i, vec![r.gioco.nome.clone(), usa, stato, anticheat, programma], Come::default().bloccato(true).tag(tag));
        }
    }

    fn numero(&self) -> Option<usize> {
        self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i)).map(|r| r.ogg)
    }

    fn scelta(&self) -> Option<&Riga> {
        self.letti.as_ref()?.get(self.numero()?)
    }

    /// Una riga e' cambiata: si riscrive la tabella restando dove si era.
    fn aggiorna(&mut self, i: usize, r: Riga, f: &mut Finestra) {
        if let Some(posto) = self.letti.as_mut().and_then(|v| v.get_mut(i)) {
            *posto = r;
        }
        self.elenca(f);
        if let Some(n) = self.tab.righe.iter().position(|r| r.ogg == i) {
            self.tab.seleziona(n);
        }
    }

    /// Dice cosa succede e, dopo il si', mette OptiScaler accanto al gioco.
    pub fn metti(&mut self, f: &mut Finestra) {
        let Some(i) = self.numero() else { return };
        if let Some(no) = self.scelta().and_then(|r| r.no.clone()) {
            f.avviso(&t(TITOLO), no);
            return;
        }
        avviso_giochi::poi(self, f, move |s, f| {
            let Some(r) = s.letti.as_ref().and_then(|v| v.get(i)) else { return };
            let (gioco, sa, unity) = (r.gioco.clone(), r.sa.clone(), r.unity());
            let testo = domanda(&gioco, &sa, unity);
            f.chiedi::<Upscaler>(&t(TITOLO), testo, move |_, f| {
                let scelto = sa.programma.clone();
                f.in_fondo::<Upscaler, (Riga, Option<String>)>(
                    &t("Metto OptiScaler"),
                    true,
                    move |ferma, av| {
                        let mb = |b: u64| usize::try_from(b >> 20).unwrap_or(usize::MAX);
                        let esito = ups::metti(&gioco, &sa, unity, ferma, &|fatti, totale| av.con_unita(mb(fatti), mb(totale), "MB"));
                        let errore = match esito {
                            Err(Errore::Annullato) => return Err(Errore::Annullato),
                            altro => altro.err().map(|e| e.to_string()),
                        };
                        // anche dopo un errore: puo' essere rimasto qualcosa da togliere
                        Ok((Riga::guarda(gioco, scelto, &Ferma::nuovo()), errore))
                    },
                    move |s, (r, errore), f| {
                        let gioco = r.gioco.clone();
                        s.aggiorna(i, r, f);
                        match errore {
                            Some(e) => f.attenzione(&t(TITOLO), e),
                            None => f.avviso(&t(TITOLO), a_capo(&messo(&gioco))),
                        }
                    },
                );
            });
        });
    }

    pub fn togli(&mut self, f: &mut Finestra) {
        let Some(i) = self.numero() else { return };
        let Some(r) = self.scelta().filter(|r| r.sa.messo == Messo::DaQui) else { return };
        let Some(cartella) = r.cartella.clone() else { return };
        if r.gioco.stato == Stato::Manca {
            let domanda = tf("La cartella di «{0}» non c'è. Se sta su un disco staccato premi No e ricollegalo: poi potrai togliere OptiScaler. Se invece hai cancellato il gioco, lo tolgo da questo elenco?", &[&r.gioco.nome]);
            f.chiedi::<Upscaler>(&t(TITOLO), domanda, move |s, f| match ups::dimentica(&cartella) {
                Ok(()) => s.leggi(f),
                Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
            });
            return;
        }
        let domanda = tf("Togliere OptiScaler da «{0}»? Tolgo solo i file che ho messo, comprese le impostazioni cambiate dal suo menu. Prima chiudi il gioco.", &[&r.gioco.nome]);
        let (gioco, scelto) = (r.gioco.clone(), r.sa.programma.clone());
        f.chiedi::<Upscaler>(&t(TITOLO), domanda, move |_, f| {
            f.in_fondo::<Upscaler, (Riga, Vec<PathBuf>)>(
                &t("Tolgo OptiScaler"),
                false,
                move |ferma, _| {
                    let rimasti = ups::togli(&cartella)?;
                    Ok((Riga::guarda(gioco, scelto, ferma), rimasti))
                },
                move |s, (r, rimasti), f| {
                    s.aggiorna(i, r, f);
                    if rimasti.is_empty() {
                        f.stato(t("Tolto: la cartella del gioco è come prima."));
                        return;
                    }
                    let quali = rimasti.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
                    f.avviso(&t(TITOLO), tf("Tolto. Questi file però non sono più quelli che avevo messo io, quindi li ho lasciati:\n{0}", &[&quali]));
                },
            );
        });
    }

    /// Il programma non si e' trovato, o e' quello sbagliato.
    pub fn scegli_programma(&mut self, f: &mut Finestra) {
        let Some(i) = self.numero() else { return };
        let Some(gioco) = self.scelta().filter(|r| r.sa.messo != Messo::DaQui).map(|r| r.gioco.clone()) else { return };
        let Some(p) = apri_file(&t("Programma del gioco"), &["exe"]) else { return };
        if !giochi::dentro(&p, &gioco.cartella) {
            f.attenzione(&t(TITOLO), t("Il programma del gioco non è in quella cartella."));
            return;
        }
        f.in_fondo::<Upscaler, Riga>(
            &t(TITOLO),
            true,
            move |ferma, _| {
                let r = Riga::guarda(gioco, Some(p), ferma);
                // guardato a meta' direbbe che non sa fare niente: resta la riga di prima
                if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(r) }
            },
            move |s, r, f| s.aggiorna(i, r, f),
        );
    }

    fn copia(testo: &str, f: &mut Finestra) {
        f.ctx().copy_text(testo.to_string());
        f.stato(t("Riga copiata: incollala nelle opzioni di avvio del gioco in Steam."));
    }

    fn pulsanti(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let libero = !f.occupato();
        let r = self.scelta();
        let (messo, cartella) = (r.map(|r| r.sa.messo), r.filter(|r| r.gioco.stato != Stato::Manca).and_then(|r| r.cartella.clone()));
        let no = r.and_then(|r| r.no.clone());
        // «c'e' gia'» si legge nella tabella; che e' arrivato un anti-cheat va detto
        let si_sa = r.is_some_and(|r| r.sa.messo == Messo::DaQui && r.gioco.anticheat.is_empty());
        let di_steam = r.is_none_or(|r| r.gioco.negozio == Negozio::Steam);
        let scelto = messo.is_some();
        ui.horizontal_wrapped(|ui| {
            let mut premuto = |testo: &str, attivo: bool| ui.add(Pulsante::new(t(testo), p).attivo(attivo)).clicked();
            if premuto(segna("Metti OptiScaler"), libero && scelto && no.is_none()) {
                self.metti(f);
            }
            if premuto(segna("Togli OptiScaler"), libero && messo == Some(Messo::DaQui)) {
                self.togli(f);
            }
            if premuto(segna("Scegli il programma..."), libero && scelto && messo != Some(Messo::DaQui)) {
                self.scegli_programma(f);
            }
            if premuto(segna("Apri la cartella"), cartella.is_some())
                && let Some(c) = &cartella
                && let Err(e) = processo::apri(c)
            {
                f.attenzione(&t(TITOLO), e.to_string());
            }
            if !ambiente::windows() && !ambiente::mac() && premuto(segna("Copia la riga per Steam"), di_steam) {
                Self::copia(ups::RIGA_STEAM, f);
            }
        });
        if let Some(no) = no.filter(|_| !si_sa) {
            ui.add(egui::Label::new(RichText::new(no).color(p.avviso())).wrap());
        }
    }

    /// Per i giochi che non hanno niente: ingrandire l'immagine finita, senza toccare il gioco.
    fn da_fuori(ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let spiega = |ui: &mut Ui, testo: String| ui.add(egui::Label::new(RichText::new(testo).color(p.muto)).wrap());
        if ambiente::windows() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Per qualunque altro gioco, Magpie ingrandisce la finestra da fuori con FSR 1, senza toccarne i file: abbassa la risoluzione nel gioco e lascialo in finestra. Il suo codice è libero, ma il pacchetto usa anche un componente chiuso di Microsoft: per questo non lo installo da qui.")).color(p.muto));
                ui.hyperlink_to("Magpie", ups::PAGINA_MAGPIE);
            });
        } else if !ambiente::mac() {
            spiega(ui, t("Per qualunque altro gioco, una riga nelle opzioni di avvio di Steam ingrandisce l'immagine con FSR 1, senza toccare i file. La prima vuole il pacchetto gamescope (cambia le misure con quelle del tuo schermo), la seconda funziona solo con GE-Proton: metti il gioco a schermo intero e scegli nelle sue impostazioni una risoluzione più bassa di quella dello schermo."));
            for riga in [ups::RIGA_GAMESCOPE, ups::RIGA_GE_PROTON] {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(riga);
                    if ui.button(t("Copia la riga")).clicked() {
                        Self::copia(riga, f);
                    }
                });
            }
        }
    }
}

/// Cosa fare dopo averlo messo.
fn messo(g: &Gioco) -> Vec<String> {
    let mut v = vec![
        tf("OptiScaler è accanto a «{0}». Avvia il gioco e accendi DLSS, FSR o XeSS nelle impostazioni grafiche; per i giochi Unity senza niente, l'antialiasing TAA. Il tasto Ins apre il menu di OptiScaler. Se il gioco non parte o si vede male, premi «Togli OptiScaler».", &[&g.nome]),
        t("Se Ins non apre niente, il gioco non ha caricato OptiScaler: se nelle sue opzioni si può scegliere, passa a DirectX 12 o 11; altrimenti qui non funziona, toglilo."),
    ];
    if ambiente::windows() {
        return v;
    }
    v.push(if g.negozio == Negozio::Steam {
        tf("Su Linux serve anche questa riga nelle opzioni di avvio del gioco in Steam («Copia la riga per Steam»):\n{0}", &[&ups::RIGA_STEAM])
    } else {
        tf("Su Linux, se il menu non si apre, aggiungi una variabile d'ambiente nelle impostazioni del gioco dentro il programma che lo avvia (Heroic, Lutris...): nome {0}, valore {1}", &[&"WINEDLLOVERRIDES", &"dxgi=n,b"])
    });
    v
}

/// Tutto quello che c'e' da sapere prima di dire di si'.
fn domanda(g: &Gioco, sa: &Sa, unity: bool) -> String {
    let programma = sa.programma.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let mut v = vec![tf("Mettere OptiScaler in «{0}»? Va accanto a questo programma:\n{1}", &[&g.nome, &programma])];
    v.push(if sa.qualcosa() {
        tf("Il gioco ha già {0}: OptiScaler usa al suo posto l'FSR di AMD, che va su ogni scheda video (il 3.1 nei giochi DirectX 12, il 2.2 negli altri).", &[&sa.elenco().join(", ")])
    } else if unity {
        t("Il gioco non ha né DLSS né FSR, ma è fatto con Unity: metto anche UnityUpscalerBridge, che glieli aggiunge. È giovane, e in molti giochi migliora l'immagine senza renderli più veloci.")
    } else {
        t("Nei file del gioco non vedo né DLSS né FSR né XeSS. Se non ne trovi uno nelle sue impostazioni grafiche, OptiScaler non può fare niente.")
    });
    if sa.dlss && ups::nvidia() {
        v.push(t("Hai una scheda NVIDIA: se è una RTX il gioco può già usare il suo DLSS, che di solito si vede meglio, e questo non ti serve."));
    }
    v.push(t("Aggiungo solo file nuovi, quelli del gioco non si sostituiscono, e «Togli OptiScaler» li leva. Non è detto che funzioni con questo gioco: guarda l'elenco di quelli provati."));
    v.push(t("ATTENZIONE: solo per giocare da soli. Un gioco online può espellerti o bannarti, anche se qui non ho riconosciuto un anti-cheat."));
    if g.online.is_some_and(Gioca::online) {
        v.push(t("Secondo Steam questo gioco si gioca anche online: prima di andarci togli OptiScaler."));
    }
    let byte = ups::da_scaricare(unity);
    if byte > 0 {
        v.push(tf("Si scaricano da GitHub {0}, solo questa volta.", &[&misura(byte as f64)]));
    }
    v.push(t("Metto solo software libero: OptiScaler e UnityUpscalerBridge (GPL-3.0), fakenvapi e l'FSR di AMD (MIT). Le librerie chiuse che stanno nello stesso archivio restano fuori."));
    a_capo(&v)
}

impl Scheda for Upscaler {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Upscaler"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        // «Controlla online» in «Giochi installati» puo' aver trovato altri anti-cheat
        if (self.letti.is_none() || self.saputo != online::versione()) && !f.occupato() {
            self.leggi(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        avviso_giochi::riga(ui, f);
        ui.add_space(4.0);
        let spiega = t("Fanno disegnare al gioco un'immagine più piccola e la ingrandiscono: di solito più fotogrammi, con un'immagine appena meno nitida. Il DLSS vero è software chiuso e va solo sulle schede NVIDIA RTX, quindi da qui non si aggiunge. Con OptiScaler i giochi che hanno DLSS, FSR 2 o XeSS usano l'FSR di AMD, che è libero e va su ogni scheda.");
        ui.add(egui::Label::new(RichText::new(spiega).color(p.muto)).wrap());
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to("OptiScaler", ups::PAGINA);
            ui.hyperlink_to(t("Giochi provati con OptiScaler"), ups::PROVATI);
            ui.hyperlink_to(t("Giochi Unity provati"), ups::PROVATI_UNITY);
        });
        Self::da_fuori(ui, f);
        ui.add_space(4.0);
        let mut cambiato = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Cerca i giochi"), p).stile(Stile::Accento).attivo(!f.occupato())).clicked() {
                self.leggi(f);
            }
            cambiato |= self.campi.campo(ui, "cerca", &t("Nome"), 200.0).changed();
            cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 210.0);
        });
        if cambiato {
            self.elenca(f);
        }
        if self.letti.is_some() {
            self.pulsanti(ui, f);
            let nota = t("«Non si vede» non vuol dire che non ci sia: un gioco può avere FSR chiuso dentro il programma.");
            ui.add(egui::Label::new(RichText::new(nota).color(p.muto)).wrap());
        }
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/upscaler.rs"]
mod prove;
