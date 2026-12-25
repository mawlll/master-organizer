// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Giochi gratis: quelli che adesso si riscattano senza pagare, negozio per negozio, con la pagina dove
//! farlo. Il programma non riscatta niente e non vede nessuna password: apre la pagina nel programma del negozio,
//! dove si e' gia' entrati, o nel browser, e l'ultimo clic resta di chi lo usa.

use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use organizer_core::giochi::gratis::{self, GAMERPOWER, Offerta, PRIME, Raccolta, Tipo};
use organizer_core::giochi::riscatto::{self, ACCESSI, Dove, Notizie, Preso};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, giochi, processo, t, tf};

use crate::campi::Campi;
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

const TITOLO: &str = segna("Giochi gratis");
const VISTE: [&str; 5] = [segna("Giochi interi"), segna("Aggiunte per un gioco"), segna("Prove e beta"), segna("Tutto"), segna("Già presi")];
/// La vista coi giochi segnati come presi.
const PRESI: usize = 4;

pub struct Gratis {
    campi: Campi,
    /// il numero dell'offerta in `letti.offerte`; nella vista [`PRESI`], quello in `presi`
    pub tab: Tabella<usize>,
    pub letti: Option<Raccolta>,
    /// a che ora
    letto: Option<i64>,
    /// le cominciate e le scadute quando si e' scritta la tabella: cambiano col passare del tempo
    contate: (usize, usize),
    presi: Vec<(String, Preso)>,
    /// perche' i giochi segnati, o la scelta degli avvisi, non si leggono
    non_letti: Option<String>,
    /// non si leggono: quando riprovare
    riprova: Option<Instant>,
    /// gli avvisi dei giochi nuovi; `None` = non ancora letto
    avvisa: Option<bool>,
    /// si vedono i pulsanti per entrare nei negozi
    accessi: bool,
    /// quando guardare se c'e' un gioco nuovo
    prossimo: Option<Instant>,
    /// l'ultimo avviso mandato
    detto: Option<String>,
}

/// Ogni quanto si guarda se e' ora ([`riscatto::OGNI`]), e dopo quanto si riprova se la rete non c'era.
const CONTROLLA: Duration = Duration::from_secs(600);
const RIPROVA: Duration = Duration::from_secs(3600);

/// I collaudi senza una cartella loro non leggono le scelte vere.
fn vere() -> bool {
    !cfg!(test) || ambiente::variabile_piena("ORGANIZER_DATI").is_some()
}

impl Default for Gratis {
    fn default() -> Self {
        let colonne = [segna("gioco"), segna("dove"), segna("tipo"), segna("costava"), segna("fino a"), segna("pagina per riscattarlo")];
        let mut tab = Tabella::new(&colonne, &[240.0, 140.0, 75.0, 70.0, 130.0, 420.0]);
        tab.senza_spunte = true;
        let campi = Campi::nuovi().con_testo("cerca", "").con_scelta("vista", &VISTE).con_spunta("da_sola", false);
        Gratis {
            campi: campi.non_ricordare(&["cerca"]).fuori_firma(&["cerca", "vista", "da_sola"]),
            tab,
            letti: None,
            letto: None,
            contate: (0, 0),
            presi: Vec::new(),
            non_letti: None,
            riprova: None,
            avvisa: None,
            accessi: false,
            prossimo: None,
            detto: None,
        }
    }
}

fn quando(s: i64, con_l_ora: bool) -> String {
    let Some(d) = chrono::DateTime::from_timestamp(s, 0) else { return String::new() };
    // senza un fuso si scrive il giorno come lo dice la fonte
    if con_l_ora { d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string() } else { d.format("%d/%m/%Y").to_string() }
}

fn adesso() -> i64 {
    chrono::Utc::now().timestamp()
}

fn scadenza(o: &Offerta) -> String {
    match (o.comincia(adesso()), o.fino) {
        (Some(dal), _) => tf("dal {0}", &[&quando(dal, true)]),
        (None, Some(fino)) => quando(fino, o.ora_certa),
        (None, None) => t("non detto"),
    }
}

fn tipo(x: Tipo) -> String {
    match x {
        Tipo::Gioco => t("gioco"),
        Tipo::Contenuto => t("aggiunta"),
        Tipo::Prova => t("prova"),
        Tipo::Altro => t("altro"),
    }
}

impl Gratis {
    pub fn cerca(&mut self, f: &mut Finestra) {
        f.in_fondo::<Gratis, Raccolta>(
            &t(TITOLO),
            true,
            |ferma, _| gratis::cerca(ferma),
            |s, r, f| {
                let interi = r.offerte.iter().filter(|o| o.tipo == Tipo::Gioco && o.dal.is_none()).count();
                f.stato(tf("{0} giochi interi gratis adesso, {1} offerte in tutto.", &[&interi, &r.offerte.len()]));
                // davanti a chi li ha chiesti: non c'e' piu' da annunciarli
                if s.avvisa == Some(true) {
                    let _ = riscatto::guarda(&r, adesso(), true); // se non riesce si annuncia uno gia' visto
                }
                (s.letti, s.letto) = (Some(r), Some(adesso()));
                s.elenca(f);
            },
        );
    }

    /// Il giro da solo: se la rete non c'e' si riprova dopo, senza una finestra d'errore.
    fn giro(&mut self, f: &mut Finestra) {
        f.in_fondo::<Gratis, Option<(Raccolta, Notizie)>>(
            &t("Guardo se ci sono giochi gratis nuovi"),
            true,
            |ferma, _| {
                Ok(gratis::cerca(ferma).ok().and_then(|r| {
                    let n = riscatto::guarda(&r, adesso(), false).ok()?;
                    Some((r, n))
                }))
            },
            |s, r, f| {
                let Some((r, n)) = r else {
                    s.prossimo = Some(Instant::now() + RIPROVA);
                    return;
                };
                (s.letti, s.letto) = (Some(r), Some(adesso()));
                s.elenca(f);
                if let Some(testo) = n.testo() {
                    if !cfg!(test) {
                        organizer_core::notifica::manda(&t(TITOLO), &testo);
                    }
                    s.detto = Some(testo);
                }
            },
        );
    }

    fn rileggi(&mut self) {
        if !vere() {
            self.avvisa = Some(false);
            return;
        }
        match riscatto::presi().and_then(|p| Ok((p, riscatto::si_avvisa()?))) {
            Ok((p, si)) => (self.presi, self.avvisa, self.non_letti) = (p, Some(si), None),
            // non si sa se vuole gli avvisi: si riprova, non si spengono
            Err(e) => (self.avvisa, self.non_letti, self.riprova) = (None, Some(e.to_string()), Some(Instant::now() + Duration::from_secs(30))),
        }
    }

    fn metti_avvisa(&mut self, si: bool, f: &mut Finestra) {
        if let Err(e) = riscatto::avvisa(si) {
            f.attenzione(&t(TITOLO), e.to_string());
            return;
        }
        (self.avvisa, self.prossimo) = (Some(si), si.then(Instant::now));
    }

    /// Dopo averne segnato o rimesso uno.
    fn cambiati(&mut self, esito: organizer_core::base::Esito<()>, detto: String, f: &mut Finestra) {
        match esito {
            Ok(()) => f.stato(detto),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
        self.rileggi();
        self.elenca(f);
    }

    /// Nel programma del negozio o nel browser, come dice [`riscatto`].
    fn vai(dove: Dove, f: &mut Finestra) {
        match dove {
            Dove::Browser(pagina) => Self::apri(&pagina, f),
            Dove::Programma(uri) => Self::nel_programma(uri, t("Ho aperto il programma del negozio: finisci lì, poi torna qui e premi «L'ho preso»."), f),
        }
    }

    fn nel_programma(uri: String, detto: String, f: &mut Finestra) {
        f.in_fondo::<Gratis, ()>(&t("Apro il programma del negozio"), true, move |ferma, _| giochi::apri(&uri, ferma), move |_, (), f| f.stato(detto));
    }

    fn riscatta(link: String, f: &mut Finestra) {
        f.in_fondo::<Gratis, Dove>(&t("Cerco la pagina del negozio"), false, move |_, _| Ok(riscatto::dove(&link)), |_, dove, f| Self::vai(dove, f));
    }

    /// Quante devono ancora cominciare, e quante sono scadute.
    fn conta(&self, ora: i64) -> (usize, usize) {
        let offerte = self.letti.iter().flat_map(|r| &r.offerte);
        offerte.fold((0, 0), |(dopo, via), o| (dopo + usize::from(o.comincia(ora).is_some()), via + usize::from(o.scaduta(ora))))
    }

    /// Da richiedere: e' passata un'ora, o da allora e' cominciata o scaduta un'offerta.
    fn vecchio(&self) -> bool {
        let ora = adesso();
        self.letto.is_none_or(|q| ora - q >= 3600 || self.conta(q) != self.conta(ora))
    }

    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let ora = adesso();
        self.contate = self.conta(ora);
        let cerca = self.campi.testo("cerca").trim().to_lowercase();
        let vista = self.campi.indice("vista");
        if vista == PRESI {
            for (i, (_, p)) in self.presi.iter().enumerate() {
                if p.nome.to_lowercase().contains(&cerca) || p.dove.to_lowercase().contains(&cerca) {
                    let segnato = tf("preso il {0}", &[&quando(p.quando, true)]);
                    let valori = vec![p.nome.clone(), p.dove.clone(), String::new(), String::new(), segnato, p.link.clone()];
                    self.tab.aggiungi(i, valori, Come::default().bloccato(true));
                }
            }
            return;
        }
        let Some(letti) = &self.letti else { return };
        for (i, o) in letti.offerte.iter().enumerate() {
            let vale = match vista {
                0 => o.tipo == Tipo::Gioco,
                1 => o.tipo == Tipo::Contenuto,
                2 => o.tipo == Tipo::Prova,
                _ => true,
            };
            let preso = || self.presi.iter().any(|(k, _)| riscatto::e_questa(k, o));
            if !vale || o.scaduta(ora) || preso() || !(o.nome.to_lowercase().contains(&cerca) || o.dove.to_lowercase().contains(&cerca)) {
                continue;
            }
            let valori = vec![o.nome.clone(), o.dove.clone(), tipo(o.tipo), o.valore.clone(), scadenza(o), o.link.clone()];
            // non ancora riscattabile: in grigio
            let tag = if o.comincia(ora).is_some() { Tag::Spento } else { Tag::Nessuno };
            self.tab.aggiungi(i, valori, Come::default().bloccato(true).tag(tag));
        }
    }

    /// L'offerta della riga scelta.
    fn scelta(&self) -> Option<&Offerta> {
        if self.campi.indice("vista") == PRESI {
            return None;
        }
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i))?;
        self.letti.as_ref()?.offerte.get(riga.ogg)
    }

    fn apri(indirizzo: &str, f: &mut Finestra) {
        match processo::apri_indirizzo(indirizzo) {
            // se poi il browser si e' aperto davvero non lo dice nessuno
            Ok(()) => f.stato(tf("Ho chiesto al browser di aprire {0}: riscattalo lì, col tuo account.", &[&indirizzo])),
            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
        }
    }

    fn come_si_fa(o: &Offerta, f: &mut Finestra) {
        let mut testo = match (o.fonte, o.tipo) {
            ("Epic Games", Tipo::Contenuto) => t("Apri la pagina, entra col tuo account Epic e premi «Ottieni»: il prezzo dev'essere zero. È un'aggiunta: per usarla serve il gioco a cui appartiene."),
            ("Epic Games", _) => t("Apri la pagina, entra col tuo account Epic e premi «Ottieni»: il prezzo dev'essere zero. Il gioco resta tuo anche dopo la scadenza."),
            ("Steam", Tipo::Gioco) => t("Apri la pagina, entra col tuo account Steam e premi «Aggiungi all'account». Il gioco resta tuo anche dopo la scadenza."),
            ("Steam", Tipo::Contenuto) => t("Apri la pagina, entra col tuo account Steam e premi «Aggiungi all'account». È un'aggiunta: per usarla serve il gioco a cui appartiene."),
            _ => t("Apri la pagina, entra col tuo account e segui quello che chiede il sito."),
        };
        if !o.come.is_empty() {
            testo = format!("{testo}\n\n{}\n{}", t("Le istruzioni di GamerPower (in inglese):"), o.come);
        }
        testo.push_str("\n\n");
        testo.push_str(&t("Se un sito chiede una carta, la password di un altro account o di scaricare un programma sconosciuto, lascia perdere."));
        f.avviso(&o.nome, testo);
    }

    fn preso_scelto(&self) -> Option<&(String, Preso)> {
        if self.campi.indice("vista") != PRESI {
            return None;
        }
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i))?;
        self.presi.get(riga.ogg)
    }

    /// Un pulsante per negozio: si entra li', col proprio account.
    fn pulsanti_accessi(ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let spiega = if !ambiente::windows() {
            t("Entra una volta in ogni negozio e resta collegato: si aprono nel browser. Le password le scrivi solo lì: Master Organizer non le vede, e non può sapere se sei entrato.")
        } else {
            t("Entra una volta in ogni negozio e resta collegato. Steam ed Epic si aprono nel loro programma, se è installato; gli altri nel browser. Le password le scrivi solo lì: Master Organizer non le vede, e non può sapere se sei entrato.")
        };
        ui.label(RichText::new(spiega).color(p.muto));
        ui.horizontal_wrapped(|ui| {
            for a in &ACCESSI {
                if ui.add(Pulsante::new(tf("Entra in {0}", &[&a.nome]), p)).clicked() {
                    match a.dove() {
                        Dove::Browser(pagina) => match processo::apri_indirizzo(&pagina) {
                            Ok(()) => f.stato(tf("Ho aperto {0}: entra col tuo account.", &[&a.nome])),
                            Err(e) => f.attenzione(&t(TITOLO), e.to_string()),
                        },
                        Dove::Programma(uri) => Self::nel_programma(uri, tf("Ho aperto {0}: entra col tuo account.", &[&a.nome]), f),
                    }
                }
            }
        });
    }

    fn pulsanti_presi(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let scelto = self.preso_scelto().cloned();
        if ui.add(Pulsante::new(t("Non l'ho preso"), f.palette()).attivo(scelto.is_some())).clicked()
            && let Some((k, p)) = scelto
        {
            self.cambiati(riscatto::non_preso(&k), tf("«{0}» torna fra quelli da prendere.", &[&p.nome]), f);
        }
    }

    fn pulsanti(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let o = self.scelta().cloned();
        let gia = o.as_ref().is_some_and(|o| o.comincia(adesso()).is_none() && !o.scaduta(adesso()));
        ui.horizontal_wrapped(|ui| {
            let riscatta = ui.add(Pulsante::new(t("Riscatta"), p).stile(Stile::Accento).attivo(gia && !f.occupato())).clicked();
            let mut premuto = |testo: &str, attivo: bool| ui.add(Pulsante::new(t(testo), p).attivo(attivo)).clicked();
            let preso = premuto(segna("L'ho preso"), gia);
            let vai = premuto(segna("Apri nel browser"), gia);
            let copia = premuto(segna("Copia l'indirizzo"), o.is_some());
            let come = premuto(segna("Come si riscatta"), o.is_some());
            if let Some(o) = &o {
                if riscatta {
                    Self::riscatta(o.link.clone(), f);
                }
                if preso {
                    self.cambiati(riscatto::segna_preso(o, adesso()), tf("«{0}» segnato come preso: lo ritrovi in «Già presi».", &[&o.nome]), f);
                }
                if vai {
                    Self::apri(&o.link, f);
                }
                if copia {
                    f.ctx().copy_text(o.link.clone());
                    f.stato(t("Indirizzo copiato."));
                }
                if come {
                    Self::come_si_fa(o, f);
                }
            }
            if premuto(segna("Giochi di Amazon Prime"), true) {
                Self::apri(PRIME, f);
            }
        });
        // la pagina della riga scelta, da premere: nella tabella l'indirizzo e' solo scritto
        if let Some(o) = &o {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&o.nome).strong());
                ui.hyperlink(&o.link);
            });
        }
    }
}

impl Scheda for Gratis {
    fn titolo(&self) -> &'static str {
        TITOLO
    }

    fn sezione(&self) -> &'static str {
        "Gratis"
    }

    crate::usa_campi!();

    /// Gli avvisi arrivano anche a finestra chiusa.
    fn automazione_attiva(&self) -> bool {
        self.avvisa == Some(true)
    }

    fn riaccendi_da_sistema(&mut self, f: &mut Finestra) {
        self.rileggi();
        // si dice, invece di andarsene in silenzio
        if let Some(e) = self.non_letti.as_ref().filter(|_| self.avvisa.is_none()) {
            f.attenzione(&t(TITOLO), e.clone());
        }
    }

    fn tic(&mut self, f: &mut Finestra) {
        if self.avvisa.is_none() && self.riprova.is_none_or(|x| Instant::now() >= x) {
            self.rileggi();
            // letti al secondo tentativo: l'elenco era senza i giochi gia' presi
            if self.avvisa.is_some() && self.riprova.take().is_some() {
                self.elenca(f);
            }
        }
        if !self.automazione_attiva() || !vere() {
            return;
        }
        let ora = Instant::now();
        // il primo giro due minuti dopo l'apertura: prima si lascia partire il computer
        let quando = *self.prossimo.get_or_insert(ora + Duration::from_secs(120));
        if ora < quando {
            f.ctx().request_repaint_after(quando - ora);
            return;
        }
        // occupata, con una domanda aperta o in chiusura: si riprova fra poco
        let libera = f.libera_da_sola();
        let fra = if libera { CONTROLLA } else { Duration::from_secs(60) };
        self.prossimo = Some(ora + fra);
        f.ctx().request_repaint_after(fra);
        if libera && riscatto::da_guardare(adesso()).unwrap_or(false) {
            self.giro(f);
        }
    }

    fn mostrata(&mut self, f: &mut Finestra) {
        self.rileggi();
        if self.campi.indice("vista") == PRESI {
            self.elenca(f);
        }
        // va in rete: da solo solo se chi usa il programma l'ha chiesto con la spunta
        if self.campi.spunta("da_sola") && !f.occupato() && self.vecchio() {
            self.cerca(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let mut cambiato = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add(Pulsante::new(t("Cerca i giochi gratis"), p).stile(Stile::Accento).attivo(!f.occupato())).clicked() {
                self.cerca(f);
            }
            cambiato |= self.campi.campo(ui, "cerca", &t("Nome o negozio"), 200.0).changed();
            cambiato |= self.campi.tendina(ui, "vista", &t("Mostra"), 210.0);
            self.campi.casella(ui, "da_sola", &t("Cerca da solo quando apro questa pagina"));
            let mut si = self.avvisa == Some(true);
            let aiuto = t("Ogni 6 ore, finché Master Organizer è aperto o accanto all'orologio: ti avviso dei giochi interi nuovi e di quelli non ancora presi che scadono entro un giorno.");
            if ui.checkbox(&mut si, t("Avvisami dei giochi nuovi")).on_hover_text(aiuto).changed() {
                self.metti_avvisa(si, f);
            }
            if ui.add(Pulsante::new(t("I miei account"), p)).clicked() {
                self.accessi = !self.accessi;
            }
        });
        if self.accessi {
            Self::pulsanti_accessi(ui, f);
        }
        if let Some(e) = &self.non_letti {
            ui.label(RichText::new(e).color(p.errore));
        }
        if cambiato || self.contate != self.conta(adesso()) {
            self.elenca(f);
        }
        ui.horizontal_wrapped(|ui| {
            let da_dove = t("L'elenco viene da Epic Games, Steam, IndieGala e GamerPower, che ricevono il tuo indirizzo IP. I giochi di Amazon Prime vogliono l'abbonamento e si vedono solo sul loro sito.");
            ui.label(RichText::new(da_dove).color(p.muto));
            ui.hyperlink_to("gamerpower.com", GAMERPOWER);
        });
        if let Some(r) = &self.letti
            && !r.mute.is_empty()
        {
            ui.label(RichText::new(tf("Non hanno risposto, e le loro offerte mancano: {0}.", &[&r.mute.join(", ")])).color(p.avviso()));
        }
        if self.campi.indice("vista") == PRESI {
            self.pulsanti_presi(ui, f);
        } else if self.letti.is_some() {
            if let Some(q) = self.letto {
                ui.label(RichText::new(tf("Elenco letto il {0}.", &[&quando(q, true)])).color(p.muto));
            }
            self.pulsanti(ui, f);
        }
        ui.add_space(4.0);
        self.tab.disegna(ui, p, f);
    }
}

#[cfg(test)]
#[path = "prove/gratis.rs"]
mod prove;
