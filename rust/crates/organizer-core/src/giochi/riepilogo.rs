// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La partita finita (League of Legends e Dota 2): il PC tiene **in memoria** l'ultima fotografia letta e la ridà al
//! telefono quando la partita non c'e' piu', e la salva fra le partite ([`super::storico`]). Niente nomi. League si
//! legge anche da se' ([`super::finale`]); Dota quando il telefono chiede, quindi l'ultima fotografia puo' essere di
//! prima della fine: [`Riepilogo::finale`] dice se la fine si e' vista davvero.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::finale::Finale;
use super::storico;
use crate::remoto::protocollo::{Partita, Riepilogo};

/// Quanto resta a disposizione, da quando la partita e' finita (o dall'ultima lettura).
pub const DURA: Duration = Duration::from_secs(30 * 60);
/// Senza dati da tanto, la partita e' finita: un solo buco (il client che non risponde in tempo) non basta.
const ASSENTE: Duration = Duration::from_secs(8);
/// Fino a quando, dopo la fine, si chiedono i numeri al client.
const COMPLETA: Duration = Duration::from_secs(120);
/// Ogni quanto si salva una partita ancora in corso.
const OGNI: Duration = Duration::from_secs(60);

struct Tenuta {
    partita: Partita,
    /// quando e' stata letta l'ultima volta
    letta: Instant,
    /// quando si e' vista la fine
    finita: Option<Instant>,
    id: u64,
    /// i numeri della schermata finale del client sono gia' arrivati
    completata: bool,
    /// l'ultima volta che e' finita nelle partite salvate
    scritta: Option<Instant>,
}

/// Cosa c'e' adesso, per decidere.
pub struct Adesso<'a> {
    /// [`Partita::gioco`] del gioco aperto; vuoto se non ce n'e'
    pub chiave: &'a str,
    /// da quanto e' aperto il suo programma
    pub aperto_da: Option<Duration>,
    pub letta: Option<&'a Partita>,
    pub quando: Instant,
}

#[derive(Default)]
pub struct Memoria(Option<Tenuta>);

/// La partita e' di quelle di cui si fa il riepilogo.
fn prevista(chiave: &str) -> bool {
    matches!(chiave, "lol" | "dota2")
}

impl Memoria {
    pub fn guarda(&mut self, a: &Adesso<'_>) -> Option<Riepilogo> {
        // un altro avvio di League dopo l'ultima fotografia: e' un'altra partita, anche mentre carica
        if a.chiave == "lol" && self.0.as_ref().is_some_and(|t| t.partita.gioco == "lol" && a.aperto_da.is_some_and(|d| d + Duration::from_secs(5) < a.quando.saturating_duration_since(t.letta))) {
            self.0 = None;
        }
        if let Some(p) = a.letta.filter(|p| prevista(&p.gioco)) {
            self.segna(p, a.quando);
        }
        let t = self.0.as_ref()?;
        if a.quando.saturating_duration_since(t.finita.unwrap_or(t.letta)) >= DURA {
            self.0 = None;
            return None;
        }
        let in_gioco = a.letta.is_some_and(|p| p.fase != "finita");
        let altro = !a.chiave.is_empty() && !prevista(a.chiave);
        let finita = t.finita.is_some() || a.quando.saturating_duration_since(t.letta) >= ASSENTE;
        (!in_gioco && !altro && finita).then(|| t.riepilogo())
    }

    /// Quello che va scritto adesso nelle partite salvate: la partita finita (anche chiusa di colpo), e ogni minuto
    /// quella in corso, perche' se si spegne tutto qualcosa resti.
    fn da_salvare(&mut self, quando: Instant) -> Option<Riepilogo> {
        let t = self.0.as_mut()?;
        let finita = t.finita.is_some() || quando.saturating_duration_since(t.letta) >= ASSENTE;
        if !finita && t.scritta.is_some_and(|s| quando.saturating_duration_since(s) < OGNI) {
            return None;
        }
        t.scritta = Some(quando);
        Some(t.riepilogo())
    }

    /// (id, orologio) di una partita di League finita da poco e senza i numeri del client.
    fn da_completare(&self, quando: Instant) -> Option<(u64, i64)> {
        let t = self.0.as_ref().filter(|t| t.partita.gioco == "lol" && !t.completata)?;
        let finita = t.finita.or_else(|| (quando.saturating_duration_since(t.letta) >= ASSENTE).then_some(t.letta))?;
        (quando.saturating_duration_since(finita) < COMPLETA).then(|| (t.id, t.partita.orologio.unwrap_or(0)))
    }

    /// I numeri del client al posto di quelli di gioco; incantesimi, runa e squadre gia' visti restano.
    fn completa(&mut self, id: u64, f: Finale) {
        let Some(t) = self.0.as_mut().filter(|t| t.id == id) else { return };
        let mut nuova = f.tabella;
        if let Some(prima) = t.partita.tabella.take() {
            for g in &mut nuova.giocatori {
                let Some(v) = prima.giocatori.iter().find(|v| v.nostro == g.nostro && !g.eroe.is_empty() && v.eroe == g.eroe) else { continue };
                g.io |= v.io;
                g.campione.clone_from(&v.campione);
                g.incantesimi.clone_from(&v.incantesimi);
                g.runa_icona.clone_from(&v.runa_icona);
                let manca: Vec<(String, i64)> = v.stat.iter().filter(|x| !g.stat.iter().any(|y| y.0 == x.0)).cloned().collect();
                g.stat.extend(manca);
            }
            nuova.squadre = prima.squadre;
            nuova.campione = prima.campione;
        }
        t.partita.tabella = Some(Box::new(nuova));
        t.partita.orologio = Some(f.durata);
        if !f.esito.is_empty() {
            t.partita.esito = f.esito.into();
        }
        t.finita.get_or_insert(t.letta);
        t.completata = true;
        t.scritta = None;
    }

    fn segna(&mut self, p: &Partita, quando: Instant) {
        // Dota: scelta e preparazione sono gia' la partita dopo
        if !matches!(p.fase.as_str(), "in_corso" | "pausa" | "finita") {
            self.0 = None;
            return;
        }
        let finita = p.fase == "finita";
        // senza i propri dati (si guarda un altro, o il client sta chiudendo) resta quella di prima
        if p.personaggio.is_none() || p.osservi {
            if let Some(t) = self.0.as_mut().filter(|t| finita && t.partita.gioco == p.gioco) {
                t.finita.get_or_insert(quando);
                if t.partita.esito.is_empty() {
                    t.partita.esito.clone_from(&p.esito);
                }
            }
            return;
        }
        let stessa = self.0.as_ref().filter(|t| {
            t.partita.gioco == p.gioco
                && t.partita.personaggio == p.personaggio
                && (finita || t.finita.is_none())
                // l'orologio di una partita non torna indietro
                && p.orologio.unwrap_or(0) + 5 >= t.partita.orologio.unwrap_or(0)
        });
        let id = stessa.map_or_else(
            || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or(1),
            |t| t.id,
        );
        let prima = stessa.and_then(|t| t.finita);
        // gia' completata dal client: la partita che il gioco ripete ancora non la riscrive
        if self.0.as_ref().is_some_and(|t| t.completata && t.id == id) {
            return;
        }
        let scritta = stessa.is_some().then(|| self.0.as_ref().and_then(|t| t.scritta)).flatten();
        self.0 = Some(Tenuta { partita: p.clone(), letta: quando, finita: finita.then(|| prima.unwrap_or(quando)), id, completata: false, scritta });
    }
}

static MEMORIA: Mutex<Memoria> = Mutex::new(Memoria(None));

fn memoria() -> std::sync::MutexGuard<'static, Memoria> {
    MEMORIA.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tenuta {
    fn riepilogo(&self) -> Riepilogo {
        Riepilogo {
            id: self.id,
            esito: self.partita.esito.clone(),
            finale: self.finita.is_some(),
            partita: Box::new(self.partita.clone()),
            tabella: self.partita.tabella.clone(),
        }
    }
}

pub fn guarda(a: &Adesso<'_>) -> Option<Riepilogo> {
    let (mostra, scrivi) = {
        let mut m = memoria();
        (m.guarda(a), m.da_salvare(a.quando))
    };
    if let Some(r) = scrivi {
        storico::salva(&r);
    }
    mostra
}

/// La lettura del filo del Remoto ([`super::finale`]): tiene la fotografia anche senza un telefono.
pub(super) fn letta_dal_filo(p: Option<&Partita>) {
    guarda(&Adesso { chiave: p.map_or("", |p| p.gioco.as_str()), aperto_da: None, letta: p, quando: Instant::now() });
}

pub(super) fn da_completare(quando: Instant) -> Option<(u64, i64)> {
    memoria().da_completare(quando)
}

pub(super) fn completa(id: u64, f: Finale) {
    let scrivi = {
        let mut m = memoria();
        m.completa(id, f);
        m.da_salvare(Instant::now())
    };
    if let Some(r) = scrivi {
        storico::salva(&r);
    }
}

/// Lettura della partita spenta sul PC: non resta niente in memoria (le partite gia' salvate restano).
pub fn dimentica() {
    *MEMORIA.lock().unwrap_or_else(PoisonError::into_inner) = Memoria::default();
}

#[cfg(test)]
mod prove {
    use super::*;

    fn partita(orologio: i64, fase: &str, esito: &str) -> Partita {
        Partita { gioco: "lol".into(), fase: fase.into(), orologio: Some(orologio), personaggio: Some("Zed".into()), esito: esito.into(), ..Partita::default() }
    }

    fn a<'a>(chiave: &'a str, letta: Option<&'a Partita>, inizio: Instant, secondi: u64) -> Adesso<'a> {
        Adesso { chiave, aperto_da: None, letta, quando: inizio + Duration::from_secs(secondi) }
    }

    #[test]
    fn la_fine_vista_da_l_esito_subito_e_resta_mezz_ora() {
        let (mut m, t) = (Memoria::default(), Instant::now());
        let in_corso = partita(600, "in_corso", "");
        assert!(m.guarda(&a("lol", Some(&in_corso), t, 0)).is_none());
        let finita = partita(601, "finita", "vinta");
        let r = m.guarda(&a("lol", Some(&finita), t, 1)).unwrap();
        assert_eq!((r.esito.as_str(), r.finale, r.partita.orologio), ("vinta", true, Some(601)));
        // il client chiude: resta, con lo stesso numero
        let dopo = m.guarda(&a("", None, t, 20 * 60)).unwrap();
        assert_eq!((dopo.id, dopo.esito.as_str()), (r.id, "vinta"));
        assert!(m.guarda(&a("cs2", None, t, 21 * 60)).is_none(), "con un altro gioco aperto non si mostra");
        assert!(m.guarda(&a("lol", None, t, 22 * 60)).is_some());
        assert!(m.guarda(&a("", None, t, 31 * 60 + 2)).is_none(), "scaduto");
    }

    #[test]
    fn senza_la_fine_l_esito_non_si_inventa() {
        let (mut m, t) = (Memoria::default(), Instant::now());
        let p = partita(600, "in_corso", "");
        m.guarda(&a("lol", Some(&p), t, 0));
        assert!(m.guarda(&a("lol", None, t, 3)).is_none(), "un buco solo non e' la fine");
        let r = m.guarda(&a("", None, t, 9)).unwrap();
        assert_eq!((r.esito.as_str(), r.finale), ("", false));
        // i dati tornano: la partita continua, niente riepilogo
        assert!(m.guarda(&a("lol", Some(&p), t, 12)).is_none());
    }

    #[test]
    fn un_altra_partita_lo_toglie() {
        let (mut m, t) = (Memoria::default(), Instant::now());
        m.guarda(&a("lol", Some(&partita(900, "finita", "persa")), t, 0));
        assert!(m.guarda(&a("lol", Some(&partita(3, "in_corso", "")), t, 60)).is_none());
        let r = m.guarda(&a("", None, t, 120)).unwrap();
        assert_eq!((r.partita.orologio, r.finale, r.esito.as_str()), (Some(3), false, ""));
        // mentre carica il client non risponde, ma il programma e' appena partito
        m.guarda(&a("lol", Some(&partita(900, "finita", "persa")), t, 200));
        let caricando = Adesso { aperto_da: Some(Duration::from_secs(20)), ..a("lol", None, t, 300) };
        assert!(m.guarda(&caricando).is_none());
        assert!(m.guarda(&a("", None, t, 310)).is_none());
    }

    #[test]
    fn senza_i_propri_dati_resta_la_fotografia_di_prima() {
        let (mut m, t) = (Memoria::default(), Instant::now());
        m.guarda(&a("lol", Some(&partita(900, "in_corso", "")), t, 0));
        let vuota = Partita { personaggio: None, ..partita(901, "finita", "vinta") };
        let r = m.guarda(&a("lol", Some(&vuota), t, 1)).unwrap();
        assert_eq!((r.partita.personaggio.as_deref(), r.esito.as_str(), r.finale), (Some("Zed"), "vinta", true));
    }
}

#[cfg(test)]
mod prove_salvate {
    use super::*;
    use crate::remoto::protocollo::{GiocatoreLol, TabellaLol};

    #[test]
    fn si_salva_alla_fine_e_i_numeri_del_client_si_aggiungono() {
        let (mut m, t) = (Memoria::default(), Instant::now());
        let dopo = |s| t + Duration::from_secs(s);
        let io = GiocatoreLol { nostro: true, io: true, campione: "Zed".into(), eroe: "zed".into(), stat: vec![("visione".into(), 9)], ..Default::default() };
        let mut p = Partita { gioco: "lol".into(), fase: "in_corso".into(), orologio: Some(600), personaggio: Some("Zed".into()), ..Partita::default() };
        p.tabella = Some(Box::new(TabellaLol { giocatori: vec![io.clone()], squadre: vec![("torri".into(), 2, 1)], ..Default::default() }));
        m.guarda(&Adesso { chiave: "lol", aperto_da: None, letta: Some(&p), quando: dopo(0) });
        assert!(m.da_salvare(dopo(0)).is_some_and(|r| !r.finale));
        assert!(m.da_salvare(dopo(2)).is_none(), "non ogni due secondi");
        // chiuso di colpo: dopo un po' si salva lo stesso
        assert!(m.da_salvare(dopo(9)).is_some());
        let (id, orologio) = m.da_completare(dopo(9)).unwrap();
        assert_eq!(orologio, 600);
        let del_client = GiocatoreLol { io: true, nostro: true, eroe: "zed".into(), stat: vec![("oro".into(), 9000)], ..Default::default() };
        m.completa(id, Finale { tabella: TabellaLol { giocatori: vec![del_client], dal_client: true, ..Default::default() }, durata: 612, esito: "persa" });
        let r = m.da_salvare(dopo(10)).unwrap();
        let tab = r.tabella.unwrap();
        assert_eq!((r.esito.as_str(), r.partita.orologio, tab.squadre.len(), tab.giocatori[0].stat.len()), ("persa", Some(612), 1, 2));
        assert!(m.da_completare(dopo(11)).is_none());
    }
}
