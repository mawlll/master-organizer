// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le strade fra telefono e PC: rete di casa, Tailscale, relay. A scelta o «Automatico».
//!
//! Il PC ascolta solo su indirizzi privati: quelli della rete di casa (10/8, 172.16/12, 192.168/16,
//! fd00::/8) e quelli di Tailscale (100.64/10, fd7a:115c:a1e0::/48). Mai su tutti gli indirizzi
//! (`0.0.0.0`) e mai su un indirizzo pubblico: da internet non si arriva, se non dal relay scelto
//! dall'utente, a cui e' il PC a collegarsi.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use serde::{Deserialize, Serialize};

/// La porta predefinita del Remoto sul PC.
pub const PORTA: u16 = 47474;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Livello {
    /// Rete di casa, poi Tailscale, poi relay (se c'e').
    #[default]
    Automatico,
    Casa,
    Tailscale,
    Relay,
}

/// Che strada e' un indirizzo del PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strada {
    Casa,
    Tailscale,
}

fn tailscale_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn tailscale_v6(ip: &Ipv6Addr) -> bool {
    let s = ip.segments();
    s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
}

/// La strada di un indirizzo, se e' uno su cui il PC puo' ascoltare.
pub fn strada(ip: &IpAddr) -> Option<Strada> {
    match ip {
        IpAddr::V4(v) if tailscale_v4(*v) => Some(Strada::Tailscale),
        IpAddr::V4(v) if v.is_private() => Some(Strada::Casa),
        IpAddr::V6(v) if tailscale_v6(v) => Some(Strada::Tailscale),
        // ULA (fc00::/7) usate dai router di casa: solo fd00::/8, le fc00::/8 non si assegnano
        IpAddr::V6(v) if v.segments()[0] & 0xff00 == 0xfd00 => Some(Strada::Casa),
        _ => None,
    }
}

/// Gli indirizzi del PC su cui ascoltare per un livello.
pub fn indirizzi(livello: Livello, porta: u16) -> Vec<SocketAddr> {
    let tutti: Vec<IpAddr> = crate::rete_pc::schede()
        .into_iter()
        .filter(|s| s.attiva)
        .flat_map(|s| {
            let ts = scheda_tailscale(&s.nome);
            s.indirizzi.into_iter().filter_map(|a| a.parse::<IpAddr>().ok()).filter(move |ip| ts || !cgnat(ip))
        })
        .collect();
    scegli(&tutti, livello, porta)
}

/// 100.64/10 e' anche lo spazio che i provider danno ai modem (CGNAT): li' ci sono gli altri clienti
/// dello stesso provider. Lo si prende per Tailscale solo sulla scheda di Tailscale.
fn cgnat(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v) if tailscale_v4(*v))
}

/// La scheda di rete di Tailscale: «Tailscale» su Windows, `tailscale0` su Linux, `utun…` sul Mac.
fn scheda_tailscale(nome: &str) -> bool {
    let n = nome.to_lowercase();
    n.contains("tailscale") || (cfg!(target_os = "macos") && n.starts_with("utun"))
}

/// [`indirizzi`] su un elenco dato (collaudi).
pub fn scegli(tutti: &[IpAddr], livello: Livello, porta: u16) -> Vec<SocketAddr> {
    let mut v: Vec<SocketAddr> = tutti
        .iter()
        .filter(|ip| {
            matches!(
                (strada(ip), livello),
                (Some(_), Livello::Automatico) | (Some(Strada::Casa), Livello::Casa) | (Some(Strada::Tailscale), Livello::Tailscale)
            )
        })
        .map(|ip| SocketAddr::new(*ip, porta))
        .collect();
    // prima casa, poi Tailscale; IPv4 prima di IPv6
    v.sort_by_key(|a| (strada(&a.ip()) == Some(Strada::Tailscale), a.is_ipv6()));
    v.dedup();
    v
}

/// Le scelte del Remoto, salvate sul PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scelte {
    #[serde(default)]
    pub livello: Livello,
    /// «host:porta» del relay scelto dall'utente; vuoto = nessun relay
    #[serde(default)]
    pub relay: String,
    #[serde(default = "porta_predefinita")]
    pub porta: u16,
    /// dopo quanti minuti il servizio si spegne da solo (0 = resta acceso finche' lo spegni)
    #[serde(default = "minuti_predefiniti")]
    pub minuti: u32,
    /// i telefoni aspettano che parta un gioco: il Remoto non si spegne da solo e si riaccende col programma
    #[serde(default)]
    pub sempre: bool,
}

fn porta_predefinita() -> u16 {
    PORTA
}

fn minuti_predefiniti() -> u32 {
    60
}

impl Default for Scelte {
    fn default() -> Self {
        Scelte { livello: Livello::Automatico, relay: String::new(), porta: PORTA, minuti: 60, sempre: false }
    }
}

impl Scelte {
    fn file() -> std::io::Result<std::path::PathBuf> {
        Ok(super::cartella()?.join("scelte.json"))
    }

    pub fn leggi() -> Self {
        Self::file().ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn salva(&self) -> crate::base::Esito<()> {
        self.controlla()?;
        let b = serde_json::to_vec_pretty(self).map_err(|e| crate::base::Errore::esecuzione(e.to_string()))?;
        Ok(super::scrivi_intero(&Self::file()?, &b)?)
    }

    /// Porta e relay sensati.
    pub fn controlla(&self) -> crate::base::Esito<()> {
        if self.porta < 1024 {
            return Err(crate::base::Errore::valore(crate::lingua::t("Porta: un numero fra 1024 e 65535.")));
        }
        let r = self.relay.trim();
        if !r.is_empty() && (r.len() > 80 || !r.contains(':') || !r.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '[' | ']'))) {
            return Err(crate::base::Errore::valore(crate::lingua::t("Relay: scrivi indirizzo:porta, per esempio relay.esempio.it:47475.")));
        }
        Ok(())
    }

    /// Le opzioni del servizio che queste scelte vogliono.
    pub fn opzioni(&self) -> super::server::Opzioni {
        let ascolto = if self.livello == Livello::Relay { Vec::new() } else { indirizzi(self.livello, self.porta) };
        let relay = Some(self.relay.trim().to_string())
            .filter(|r| !r.is_empty() && matches!(self.livello, Livello::Automatico | Livello::Relay));
        let scade = (self.minuti > 0 && !self.sempre).then(|| std::time::Duration::from_secs(u64::from(self.minuti) * 60));
        let segui = (self.livello != Livello::Relay).then_some((self.livello, self.porta));
        super::server::Opzioni { ascolto, relay, scade, segui, sempre: self.sempre, partite: true }
    }
}
