// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La prova di velocita' della linea. Parte solo dal pulsante: usa speed.cloudflare.com (gratuito,
//! senza account), che riceve l'indirizzo IP e i dati finti della prova.

use std::io;
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::rete::{self, ErroreRete, Richiesta};

/// Il servizio della prova.
pub const HOST: &str = "speed.cloudflare.com";
/// Quanto dura ogni meta' della prova.
const DURATA: Duration = Duration::from_secs(6);
/// Collegamenti insieme: uno solo non riempie le linee veloci.
const FILI: usize = 4;
/// Tetto di dati per verso: una linea da 1 Gbit/s non deve consumare giga a ogni prova.
pub const TETTO: u64 = 250_000_000;

/// Il risultato della prova.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Prova {
    /// millisecondi di andata e ritorno
    pub ritardo: Option<f64>,
    /// byte al secondo
    pub giu: f64,
    pub su: f64,
    /// l'indirizzo con cui si esce su internet e il paese (due lettere) o il gestore della linea,
    /// se il servizio li dice
    pub ip: String,
    pub paese: String,
    /// quanti byte ha consumato la prova
    pub usati: u64,
    /// il server della prova e la pagina col risultato, se il servizio li dice
    pub server: String,
    pub pagina: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fase {
    Ritardo,
    Giu,
    Su,
}

/// A che punto e' la prova: (fase, byte al secondo finora).
pub type Avanti<'a> = &'a (dyn Fn(Fase, f64) + Sync);

fn testo_errore(e: &ErroreRete) -> Errore {
    match e {
        ErroreRete::SenzaRete => Errore::valore(t("la rete è spenta (ORGANIZER_SENZA_RETE)")),
        ErroreRete::Fermato => Errore::Annullato,
        ErroreRete::Http(429) => Errore::valore(t("troppe prove in poco tempo: riprova fra qualche minuto")),
        ErroreRete::Http(c) => Errore::valore(tf("il servizio della prova ha risposto con l'errore {0}", &[c])),
        _ => Errore::valore(tf("{0} non si raggiunge: controlla la connessione", &[&HOST])),
    }
}

/// Misura ritardo, scaricamento e caricamento (una ventina di secondi).
pub fn prova(ferma: &Ferma, avanti: Avanti) -> Esito<Prova> {
    if let Some(finta) = crate::innesto!("rete_pc.prova", Result<Prova, String>) {
        return finta.map_err(Errore::valore);
    }
    if crate::ambiente::senza_rete() {
        return Err(testo_errore(&ErroreRete::SenzaRete));
    }
    avanti(Fase::Ritardo, 0.0);
    let r = Richiesta::get(&format!("https://{HOST}/cdn-cgi/trace")).tempo(Duration::from_secs(10)).tetto(64 * 1024);
    let traccia = rete::scarica(&r).map_err(|e| testo_errore(&e))?;
    let (ip, paese) = analizza_traccia(&String::from_utf8_lossy(&traccia));
    let ritardo = ritardo().ok();
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let (giu, usati_giu) = misura(ferma, &|v| avanti(Fase::Giu, v), DURATA, &scarica_pezzi)?;
    let (su, usati_su) = misura(ferma, &|v| avanti(Fase::Su, v), DURATA, &carica_pezzi)?;
    Ok(Prova { ritardo, giu, su, ip, paese, usati: usati_giu.saturating_add(usati_su), ..Prova::default() })
}

/// `ip=` e `loc=` della pagina di traccia: si credono solo se hanno senso (vanno a video).
fn analizza_traccia(testo: &str) -> (String, String) {
    let campo = |n: &str| testo.lines().find_map(|r| r.strip_prefix(n)).unwrap_or("").trim().to_string();
    let (ip, paese) = (campo("ip="), campo("loc="));
    (
        if ip.parse::<IpAddr>().is_ok() { ip } else { String::new() },
        if paese.len() == 2 && paese.chars().all(|c| c.is_ascii_uppercase()) { paese } else { String::new() },
    )
}

/// Il tempo di apertura di un collegamento = un'andata e ritorno. La mediana di cinque.
fn ritardo() -> io::Result<f64> {
    let dove = (HOST, 443u16)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, HOST))?;
    let mut tempi = Vec::new();
    for _ in 0..5 {
        let inizio = Instant::now();
        TcpStream::connect_timeout(&dove, Duration::from_secs(3))?;
        tempi.push(inizio.elapsed().as_secs_f64() * 1000.0);
    }
    tempi.sort_by(f64::total_cmp);
    tempi.get(tempi.len() / 2).copied().ok_or_else(|| io::Error::other(HOST))
}

/// Dice a un filo se continuare.
type Attivo<'a> = &'a (dyn Fn() -> bool + Sync);
/// Un filo della prova: lavora finche' `attivo()` e conta i byte passati.
type Filo<'a> = &'a (dyn Fn(Attivo, &AtomicU64) -> Result<(), ErroreRete> + Sync);

/// Fa girare [`FILI`] fili per `durata` e restituisce (byte al secondo, byte passati). Il primo
/// quinto non conta: i collegamenti stanno ancora prendendo velocita'.
fn misura(ferma: &Ferma, dice: &(dyn Fn(f64) + Sync), durata: Duration, filo: Filo) -> Esito<(f64, u64)> {
    let conta = AtomicU64::new(0);
    let inizio = Instant::now();
    let attivo = || !ferma.richiesto() && inizio.elapsed() < durata && conta.load(Ordering::Relaxed) < TETTO;
    let riscaldo = durata.mul_f64(0.2);
    let mut partenza: Option<(Instant, u64)> = None;
    let mut ultimo: (Instant, u64) = (inizio, 0);
    let errori: Vec<ErroreRete> = std::thread::scope(|s| {
        let fili: Vec<_> = (0..FILI).map(|_| s.spawn(|| filo(&attivo, &conta))).collect();
        while fili.iter().any(|f| !f.is_finished()) {
            std::thread::sleep(Duration::from_millis(50));
            let ora = conta.load(Ordering::Relaxed);
            if ora > ultimo.1 {
                ultimo = (Instant::now(), ora);
            }
            if partenza.is_none() && inizio.elapsed() >= riscaldo && ora > 0 {
                partenza = Some((Instant::now(), ora));
            }
            dice(ora as f64 / inizio.elapsed().as_secs_f64().max(0.001));
        }
        fili.into_iter().filter_map(|f| f.join().ok()).filter_map(Result::err).collect()
    });
    if ferma.richiesto() {
        return Err(Errore::Annullato);
    }
    let byte = conta.load(Ordering::SeqCst);
    if byte == 0 {
        return Err(testo_errore(errori.first().unwrap_or(&ErroreRete::NonRaggiungibile)));
    }
    let (da, gia) = partenza
        .filter(|(d, b)| ultimo.0.duration_since(*d) > durata.mul_f64(0.2) && ultimo.1 > *b)
        .unwrap_or((inizio, 0));
    let secondi = ultimo.0.duration_since(da).as_secs_f64().max(0.05);
    Ok((ultimo.1.max(gia).saturating_sub(gia) as f64 / secondi, byte))
}

fn scarica_pezzi(attivo: Attivo, conta: &AtomicU64) -> Result<(), ErroreRete> {
    while attivo() {
        let r = Richiesta::get(&format!("https://{HOST}/__down?bytes=25000000"))
            .intestazione("Accept-Encoding", "identity")
            .tempo(Duration::from_secs(15))
            .tetto(30_000_000);
        let mut gia = 0u64;
        let esito = rete::scarica_su(&r, &mut io::sink(), &mut |fatti, _| {
            conta.fetch_add(fatti.saturating_sub(gia), Ordering::Relaxed);
            gia = fatti;
            attivo()
        });
        match esito {
            Ok(_) | Err(ErroreRete::Fermato) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn carica_pezzi(attivo: Attivo, conta: &AtomicU64) -> Result<(), ErroreRete> {
    // si parte piccoli e si raddoppia: un pezzo conta solo quando e' arrivato tutto
    let mut byte = 128 * 1024usize;
    while attivo() {
        let r = Richiesta::post(&format!("https://{HOST}/__up"), vec![b'0'; byte])
            .intestazione("Content-Type", "application/octet-stream")
            .tempo(Duration::from_secs(20))
            .tetto(64 * 1024);
        let inizio = Instant::now();
        rete::scarica(&r)?;
        conta.fetch_add(byte as u64, Ordering::Relaxed);
        if inizio.elapsed() < Duration::from_millis(500) {
            byte = (byte * 2).min(8 * 1024 * 1024);
        }
    }
    Ok(())
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova as Banco;

    #[test]
    fn misura_i_byte_si_ferma_e_dice_gli_errori() {
        let _p = Banco::nuova();
        let ferma = Ferma::nuovo();
        let buono = |attivo: Attivo, conta: &AtomicU64| -> Result<(), ErroreRete> {
            while attivo() {
                std::thread::sleep(Duration::from_millis(10));
                conta.fetch_add(10_000, Ordering::Relaxed);
            }
            Ok(())
        };
        let (v, byte) = misura(&ferma, &|_| {}, Duration::from_millis(600), &buono).unwrap();
        assert!(v > 100_000.0 && v < 4_500_000.0 && byte > 0, "{v}");
        let rotto = |_: Attivo, _: &AtomicU64| -> Result<(), ErroreRete> { Err(ErroreRete::Http(429)) };
        let e = misura(&ferma, &|_| {}, Duration::from_millis(200), &rotto).unwrap_err().to_string();
        assert_eq!(e, t("troppe prove in poco tempo: riprova fra qualche minuto"));
        ferma.ferma();
        assert!(matches!(misura(&ferma, &|_| {}, Duration::from_millis(200), &buono), Err(Errore::Annullato)));
        // nei collaudi la rete e' spenta: la prova lo dice e non parte
        assert!(prova(&Ferma::nuovo(), &|_, _| {}).is_err());
    }

    #[test]
    fn la_traccia_si_crede_solo_se_ha_senso() {
        assert_eq!(analizza_traccia("fl=1\nip=192.0.2.9\nloc=IT\n"), ("192.0.2.9".into(), "IT".into()));
        assert_eq!(analizza_traccia("ip=<script>\nloc=ITALIA\n"), (String::new(), String::new()));
    }

    /// Con la rete vera: `cargo test -p organizer-core --lib velocita -- --ignored --nocapture`.
    #[test]
    #[ignore = "usa la rete vera"]
    fn prova_vera() {
        let p = prova(&Ferma::nuovo(), &|_, _| {}).unwrap();
        let bit = super::super::in_bit;
        println!("ritardo {:?} ms, giu {}, su {}, {} byte", p.ritardo, bit(p.giu), bit(p.su), p.usati);
        assert!(p.giu > 10_000.0 && p.su > 10_000.0 && p.ritardo.is_some() && !p.ip.is_empty());
    }
}
