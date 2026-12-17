// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il lato del telefono: trovare il PC per una delle strade e stringere la mano.
//! In «Automatico» si prova la rete di casa, poi Tailscale, poi il relay (se il QR ne ha uno).

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use super::canale::{self, Canale, Presentazione};
use super::chiavi::Chiavi;
use super::invito::Collegamento;
use super::relay;
use super::strade::{Livello, Strada, strada};

/// Quanto si aspetta un indirizzo prima di provare il prossimo.
const TEMPO: Duration = Duration::from_millis(1500);

fn ammesso(a: &SocketAddr, livello: Livello) -> bool {
    match (livello, strada(&a.ip())) {
        (Livello::Automatico, Some(_)) => true,
        (Livello::Casa, Some(Strada::Casa)) => true,
        (Livello::Tailscale, Some(Strada::Tailscale)) => true,
        // i collaudi collegano su 127.0.0.1
        (Livello::Automatico | Livello::Casa, None) => a.ip().is_loopback(),
        _ => false,
    }
}

/// Si collega al PC del QR. `invito` = il codice del QR la prima volta, vuoto dopo.
pub fn collega(c: &Collegamento, livello: Livello, mie: &Chiavi, nome: &str, invito: &str) -> io::Result<Canale<TcpStream>> {
    let p = Presentazione::nuova(nome, invito);
    let mut ultimo = io::Error::new(io::ErrorKind::NotFound, "PC non raggiungibile");
    if livello != Livello::Relay {
        for a in c.indirizzi.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).filter(|a| ammesso(a, livello)) {
            match TcpStream::connect_timeout(&a, TEMPO) {
                Ok(s) => {
                    s.set_nodelay(true)?;
                    s.set_read_timeout(Some(Duration::from_secs(10)))?;
                    match canale::inizia(s, mie, &c.chiave, &p) {
                        Ok(k) => return Ok(k),
                        Err(e) => ultimo = e,
                    }
                }
                Err(e) => ultimo = e,
            }
        }
    }
    if matches!(livello, Livello::Automatico | Livello::Relay)
        && let Some(r) = &c.relay
    {
        let s = relay::chiama(r, &c.chiave, Duration::from_secs(10))?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        return canale::inizia(s, mie, &c.chiave, &p);
    }
    Err(ultimo)
}
