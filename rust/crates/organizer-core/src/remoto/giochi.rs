// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi del PC dal telefono: l'elenco, la compressione e la disinstallazione. Il telefono nomina solo giochi che
//! l'elenco letto dal PC ha gia'; i percorsi non escono, e prima di ogni lavoro si guarda com'e' il gioco adesso.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::canale::Flusso;
use super::comandi::rispondi;
use super::lavori::{self, Extra, Genere, Risultato};
use super::protocollo::{GiocoAperto, GiocoInCorso, Risposta, Stile, VoceGioco};
use super::server::Contesto;
use crate::ambiente;
use crate::base::{Errore, Esito, Ferma};
use crate::giochi::analizzati::{self, Guardato};
use crate::giochi::comprimi::{self as compressione, Analisi, Fatto};
use crate::giochi::{self, Gioco, Stato, adesso, compressi, partita, riepilogo, temi};
use crate::lingua::{t, tf};

/// Un gioco dell'elenco.
pub struct Voce {
    id: String,
    gioco: Gioco,
    analisi: Option<Analisi>,
}

/// I giochi di cui e' appena partita la disinstallazione, per non farla partire due volte.
static VIA: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
const APPENA: Duration = Duration::from_secs(120);

fn prendi<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Come lo nomina il telefono: sempre uguale finche' il gioco sta li', e non dice dov'e'.
fn id_di(g: &Gioco) -> String {
    let tutto = format!("{}|{}|{}|{}", g.negozio.nome(), g.id, g.nome, compressi::di(g));
    Sha256::digest(tutto.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// L'attesa piu' lunga che un telefono puo' chiedere: ogni tanto il canale deve dare segno di vita.
const ATTESA: Duration = Duration::from_secs(300);

/// Il gioco aperto: subito, se il telefono non lo sa gia'; altrimenti quando cambia, o alla fine dell'attesa.
pub fn aperto(f: &mut dyn Flusso, c: &Contesto, noto: &str, attendi: u32) -> io::Result<()> {
    let fine = Instant::now() + Duration::from_secs(attendi.into()).min(ATTESA);
    let mut dormito = false;
    loop {
        let (segno, gioco) = adesso::guarda();
        let rispondo = segno != noto || Instant::now() >= fine;
        // revocato mentre aspettava: non sa piu' niente, nemmeno questo
        if (c.basta)(rispondo && dormito) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        if rispondo {
            let gioco = gioco.map(|x| GiocoInCorso {
                id: id_di(&x.gioco),
                nome: x.gioco.nome.clone(),
                negozio: x.gioco.negozio.nome(),
                da_secondi: x.da.as_secs(),
            });
            let indirizzi = (c.indirizzi)().iter().map(ToString::to_string).collect();
            return rispondi(f, &Risposta::GiocoAperto(Box::new(GiocoAperto { segno, gioco, sempre: c.sempre, indirizzi })));
        }
        dormito = true;
        std::thread::sleep(crate::innesto!("giochi.adesso", Duration).unwrap_or(Duration::from_secs(1)));
    }
}

/// La partita del gioco aperto, se e' uno di quelli che la raccontano.
pub fn partita(f: &mut dyn Flusso) -> io::Result<()> {
    let (aperto, aperto_da) = adesso::guarda().1.map_or((None, None), |x| (Some(x.gioco), Some(x.da)));
    // riletta ogni volta: cambiandola nella finestra il telefono la vede subito
    let schermata = aperto.as_ref().map(|g| crate::giochi::schermate::di(partita::chiave_di(g)));
    let obiettivi = aperto.as_ref().is_some_and(crate::giochi::obiettivi::ha);
    let (tema, arte) = temi::di(aperto.as_ref(), obiettivi, aperto.is_none() && adesso::client_di_league());
    let gioco = aperto.filter(partita::prevista);
    let previsto = gioco.is_some();
    // la scelta si rilegge: puo' averla cambiata la finestra, mentre qui risponde la riga di comando
    let accesa = previsto && partita::accesa();
    let dati = gioco.as_ref().filter(|_| accesa).and_then(partita::di);
    let stato = match (&dati, previsto) {
        (_, false) => "nessuno",
        _ if !accesa => "spento",
        (Some(_), _) => "dati",
        _ if gioco.as_ref().is_some_and(partita::occupata_per) => "occupata",
        _ => "attesa",
    };
    // fra una partita e l'altra League non e' «aperto», ma il campione si sceglie li'
    let chiave = gioco.as_ref().map(|g| partita::chiave_di(g).to_string()).unwrap_or_else(|| if adesso::client_di_league() { "lol".into() } else { String::new() });
    // lettura spenta sul PC: del riepilogo non resta niente
    if previsto && !accesa {
        riepilogo::dimentica();
    }
    let aperto_chiave = if gioco.is_some() { chiave.as_str() } else { "" };
    let fine = riepilogo::guarda(&riepilogo::Adesso { chiave: aperto_chiave, aperto_da, letta: dati.as_ref(), quando: Instant::now() });
    rispondi(f, &Risposta::Partita { stato: stato.into(), partita: dati.map(Box::new), schermata, obiettivi, chiave, riepilogo: fine.map(Box::new), stile: (!tema.is_empty() || !arte.is_empty()).then(|| Box::new(Stile { tema, arte })) })
}

/// Gli obiettivi di Steam del gioco aperto, sola vista.
pub fn obiettivi(f: &mut dyn Flusso, lingua: &str, noto: &str, da: u32) -> io::Result<()> {
    let aperto = adesso::guarda().1.map(|x| x.gioco);
    rispondi(f, &Risposta::Obiettivi(Box::new(crate::giochi::obiettivi::pagina(aperto.as_ref(), lingua, noto, da))))
}

/// Il negozio del gioco, sola vista.
pub fn negozio(f: &mut dyn Flusso, gioco: &str, lingua: &str, da: u32) -> io::Result<()> {
    rispondi(f, &Risposta::Negozio(Box::new(crate::giochi::negozio::catalogo(gioco, lingua, da))))
}

pub fn negozio_icone(f: &mut dyn Flusso, gioco: &str, ids: &[String]) -> io::Result<()> {
    rispondi(f, &Risposta::NegozioIcone { icone: crate::giochi::negozio::icone(gioco, ids) })
}

pub fn storico(f: &mut dyn Flusso, id: &str) -> io::Result<()> {
    use crate::giochi::storico;
    let uno = storico::leggi(id).map(Box::new);
    let voci = if id.is_empty() { storico::elenco() } else { Vec::new() };
    rispondi(f, &Risposta::Storico { voci, uno })
}

pub fn build_campione(f: &mut dyn Flusso, campione: &str, lingua: &str) -> io::Result<()> {
    rispondi(f, &Risposta::BuildCampione(Box::new(crate::giochi::negozio::build_campione(campione, lingua))))
}

pub fn build(f: &mut dyn Flusso, eroe: &str, lingua: &str) -> io::Result<()> {
    rispondi(f, &Risposta::Build(Box::new(crate::giochi::negozio::build(eroe, lingua))))
}

fn misura(byte: u64) -> String {
    crate::analisi::misura(byte as f64)
}

/// Solo su Windows, e se nella sua cartella c'e' solo lui.
fn comprimibile(g: &Gioco) -> bool {
    ambiente::windows() && !g.mista && g.stato != Stato::Manca
}

/// Legge i giochi, con lo spazio e l'anti-cheat; con `analizza` anche quanto renderebbe comprimerli.
pub fn avvia(analizza: bool) -> Esito<u32> {
    lavori::avvia(Genere::Giochi, PathBuf::new(), move |ferma, fatti, totale| {
        let trovati = giochi::trova().giochi;
        totale.store(trovati.len() as u64, Ordering::Relaxed);
        let mut voci = Vec::with_capacity(trovati.len());
        for mut g in trovati {
            if ferma.richiesto() {
                return Err(Errore::Annullato);
            }
            giochi::completa(&mut g, ferma);
            let id = id_di(&g);
            let mut analisi = analizzati::di(&g, ferma);
            if analizza && analisi.is_none() && comprimibile(&g) {
                analisi = compressione::analizza(std::slice::from_ref(&g.cartella), ferma, &|_, _| {}).pop().map(|(_, a)| a);
                if let Some(a) = &analisi {
                    analizzati::ricorda(&g, a, ferma);
                }
            }
            if let Some(a) = analisi.as_ref().filter(|a| analizza && a.no.is_none()) {
                g.liberati = Some(a.liberati);
            }
            voci.push(Voce { id, gioco: g, analisi });
            fatti.fetch_add(1, Ordering::Relaxed);
        }
        Ok(Risultato::Giochi(Arc::new(voci)))
    })
}

/// Le voci come le vede il telefono.
pub fn per_il_telefono<'a>(voci: impl Iterator<Item = &'a Voce>) -> Vec<VoceGioco> {
    let tenuti = compressi::tenuti().unwrap_or_default();
    let corto = |x: &str, quanto: usize| x.chars().take(quanto).collect::<String>();
    voci.map(|v| {
        let (g, a) = (&v.gioco, v.analisi.as_ref());
        VoceGioco {
            id: v.id.clone(),
            nome: corto(&g.nome, 200),
            negozio: g.negozio.nome(),
            byte: g.byte.or_else(|| a.map(|a| a.peso).filter(|b| *b > 0)),
            liberati: g.liberati,
            risparmio: a.filter(|a| a.no.is_none()).map(|a| a.risparmio),
            conviene: a.is_some_and(|a| a.conviene),
            no: a.and_then(|a| a.no.as_ref()).map(|x| corto(&lavori::per_il_telefono(x, std::slice::from_ref(&g.cartella)), 300)),
            comprimibile: comprimibile(g),
            tenuto: compressi::e_fra(&tenuti, g),
            disinstallabile: g.disinstallatore.is_some() || g.togli.is_some(),
            subito: g.disinstallatore.is_some(),
            da_windows: g.disinstallatore.is_none() && dalle_impostazioni(g),
            non_si_sa: g.stato == Stato::NonSiSa,
            anticheat: g.anticheat.iter().take(8).map(|x| corto(x, 60)).collect(),
        }
    })
    .collect()
}

fn dalle_impostazioni(g: &Gioco) -> bool {
    g.togli.as_ref().is_some_and(|x| x.starts_with(giochi::PROGRAMMI_DI_WINDOWS))
}

/// Il gioco che il telefono ha nominato, se e' nell'elenco del lavoro `da`.
pub fn scelto(da: u32, id: &str) -> Option<Gioco> {
    lavori::giochi(da)?.iter().find(|v| v.id == id).map(|v| v.gioco.clone())
}

/// Lo stesso gioco com'e' adesso: dall'elenco puo' essere passata un'ora.
fn adesso(g: &Gioco) -> Esito<Gioco> {
    let id = id_di(g);
    giochi::trova().giochi.into_iter().find(|x| id_di(x) == id).ok_or_else(|| Errore::valore(t("Questo gioco non c'è più: rileggi l'elenco.")))
}

/// Il gioco e i file di Organizer: il loro percorso ha il nome dell'utente.
fn nascondi(g: &Gioco) -> Vec<PathBuf> {
    vec![g.cartella.clone(), ambiente::cartella_dati()]
}

/// Un lavoro alla volta sullo stesso gioco, e niente su uno che si sta disinstallando.
fn su_un_gioco(
    genere: Genere,
    g: &Gioco,
    corpo: impl FnOnce(&Ferma, &AtomicU64, &AtomicU64) -> Esito<Risultato> + Send + 'static,
) -> Esito<u32> {
    let chiave = format!("gioco:{}", compressi::di(g));
    let (sua, id) = (chiave.clone(), id_di(g));
    let prima = move |v: &mut Vec<lavori::Lavoro>| {
        if !lavori::chiave_libera(v, &sua) {
            return Err(Errore::PerOra(t("C'è già un lavoro su questo gioco: aspetta che finisca, o fermalo.")));
        }
        let mut via = prendi(&VIA);
        via.retain(|(_, quando)| quando.elapsed() < APPENA);
        if via.iter().any(|(x, _)| *x == id) {
            return Err(Errore::PerOra(t("La disinstallazione di questo gioco è già partita: guarda sul PC.")));
        }
        Ok(())
    };
    lavori::avvia_con(genere, PathBuf::from(&g.nome), Extra { chiave, nascondi: nascondi(g) }, prima, corpo)
}

/// Comprime il gioco, o lo riporta com'era. Chi toglie la compressione non la rivuole al prossimo aggiornamento.
pub fn comprimi(g: Gioco, togli: bool) -> Esito<u32> {
    if !comprimibile(&g) {
        return Err(Errore::valore(t("Questa cartella non si comprime da qui.")));
    }
    su_un_gioco(Genere::Compressione, &g.clone(), move |ferma, fatti, totale| {
        let solo = compressione::uno_alla_volta()?;
        let di_ntfs = g.liberati.is_some_and(|b| b > 0);
        let g = adesso(&g)?;
        let va = || compressi::si_continua(&g, togli);
        let avanza = |f: u64, tot: u64| {
            fatti.store(f, Ordering::Relaxed);
            totale.store(tot, Ordering::Relaxed);
        };
        if crate::sposta_programmi::in_uso(&g.cartella) {
            return Err(Errore::PerOra(t("Il gioco è aperto: chiudilo e riprova.")));
        }
        if togli {
            compressione::si_puo_decomprimere(&g.cartella)?;
            compressi::tieni(&g, false)?;
            analizzati::dimentica(&g.cartella);
            let x = compressi::sorvegliato(ferma, &avanza, &va, |basta, guarda| compressione::decomprimi_da(&solo, &g.cartella, basta, guarda))?;
            let testo = if x == Fatto::default() && di_ntfs {
                t("Questa cartella è compressa col metodo di Windows «Comprimi contenuto per risparmiare spazio su disco»: si toglie dalle proprietà della cartella.")
            } else if x == Fatto::default() {
                t("In questa cartella non c'è niente di compresso.")
            } else {
                tf("Compressione tolta da {0} file: ora occupano {1}.", &[&x.file, &misura(x.dopo)])
            };
            return Ok(Risultato::Testo(finito(testo, &x, ferma)));
        }
        compressione::si_puo_comprimere(&g.cartella)?;
        let e = match analizzati::esamina(&g.cartella, ferma)? {
            Guardato::Esame(e) if e.vale_la_pena() => e,
            Guardato::Esame(e) => return Ok(Risultato::Testo(analizzati::niente_da_fare(&g.nome, &Analisi::from(&e)))),
            Guardato::NonConviene(a) => return Ok(Risultato::Testo(analizzati::niente_da_fare(&g.nome, &a))),
        };
        // l'esame dura minuti: il negozio puo' aver cominciato un aggiornamento
        compressione::si_puo_comprimere(&g.cartella)?;
        analizzati::dimentica(&g.cartella);
        let x = compressi::sorvegliato(ferma, &avanza, &va, |basta, guarda| compressione::comprimi_da(&solo, &e, basta, guarda))?;
        let testo = tf(
            "{0} file compressi: da {1} a {2}. Avvia il gioco una volta per prova: se non parte, premi «Togli la compressione».",
            &[&x.file, &misura(x.prima), &misura(x.dopo)],
        );
        Ok(Risultato::Testo(finito(testo, &x, ferma)))
    })
}

/// Il resoconto, senza i nomi dei file: quelli si guardano sul PC.
fn finito(mut testo: String, x: &Fatto, ferma: &Ferma) -> String {
    let mut anche = |riga: String| {
        testo.push_str("\n\n");
        testo.push_str(&riga);
    };
    if x.fermato && !ferma.richiesto() {
        anche(t("Il gioco è stato aperto, o il negozio ha cominciato ad aggiornarlo, quindi mi sono fermato: i file già fatti vanno bene così."));
    } else if x.fermato {
        anche(t("Fermato prima della fine: i file già fatti vanno bene così, puoi riprendere quando vuoi."));
    }
    if x.pieno {
        anche(t("Il disco è pieno, quindi mi sono fermato: i file già fatti vanno bene così. Libera un po' di spazio e riprendi."));
    }
    let rimasti = x.non_riusciti.len() + x.non_visti.len();
    if rimasti > 0 {
        anche(tf("{0} file non si sono potuti fare o ricontrollare: guarda dalla sezione «Giochi installati» del PC.", &[&rimasti]));
    }
    testo
}

/// `Err` = il perche', gia' da mandare al telefono.
pub fn tieni(g: &Gioco, si: bool) -> Result<(), String> {
    let fallo = || {
        if si && !comprimibile(g) {
            return Err(Errore::valore(t("Questa cartella non si comprime da qui.")));
        }
        compressi::tieni(&if si { adesso(g)? } else { g.clone() }, si)
    };
    fallo().map_err(|e| lavori::per_il_telefono(&e.to_string(), &nascondi(g)))
}

/// Fa partire sul PC il disinstallatore, o la pagina del negozio dove si conferma.
pub fn disinstalla(g: Gioco) -> Esito<u32> {
    su_un_gioco(Genere::RimozioneGioco, &g.clone(), move |ferma: &Ferma, _: &AtomicU64, _: &AtomicU64| {
        // chi comprime tiene i file occupati: il disinstallatore li lascerebbe li'
        let _solo = compressione::uno_alla_volta()?;
        let g = adesso(&g)?;
        if crate::sposta_programmi::in_uso(&g.cartella) {
            return Err(Errore::PerOra(t("Il gioco è aperto: chiudilo e riprova.")));
        }
        let testo = match (&g.disinstallatore, &g.togli) {
            (Some(d), _) => {
                giochi::disinstalla(d, ferma)?;
                t("Sul PC è partita la disinstallazione: se il programma del negozio chiede conferma, si dà lì.")
            }
            (None, Some(uri)) => {
                giochi::apri(uri, ferma)?;
                if dalle_impostazioni(&g) {
                    t("Sul PC si sono aperte le Impostazioni di Windows: il gioco si toglie da lì.")
                } else {
                    t("Sul PC si è aperto il programma del negozio: la disinstallazione si fa o si conferma lì.")
                }
            }
            (None, None) => return Err(Errore::valore(t("Questo gioco non si disinstalla da qui."))),
        };
        prendi(&VIA).push((id_di(&g), Instant::now()));
        Ok(Risultato::Testo(testo))
    })
}
