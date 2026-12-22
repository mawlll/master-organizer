// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Rete del computer: schede con indirizzi, gateway e DNS, quanto passa adesso in scaricamento e
//! caricamento, quali programmi sono collegati ([`collegati`]), e la prova di velocita' della
//! linea ([`velocita`]).
//!
//! Tutto si legge dal sistema, senza rete. Va in rete SOLO la prova di velocita' (pulsante). Il
//! nome della rete WiFi non si legge apposta: su Windows servirebbe il permesso di posizione, e
//! qui non si chiede.

pub mod collegati;
pub mod ookla;
pub mod storico;
pub mod velocita;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::IpAddr;
use std::time::Instant;

use sysinfo::{InterfaceOperationalState, Networks};

/// Una scheda di rete.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scheda {
    pub nome: String,
    pub attiva: bool,
    pub indirizzi: Vec<String>,
    pub mac: String,
    pub gateway: Vec<String>,
    pub dns: Vec<String>,
    /// bit al secondo dichiarati dalla scheda, 0 = non si sa
    pub collegamento: u64,
    /// byte passati da quando il computer e' acceso
    pub ricevuti: u64,
    pub inviati: u64,
}

/// Gateway e DNS di una scheda.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Strada {
    pub gateway: Vec<String>,
    pub dns: Vec<String>,
    /// gli indirizzi della scheda (solo Windows: servono per le schede che sysinfo non elenca)
    pub indirizzi: Vec<String>,
    /// accesa (solo Windows)
    pub su: bool,
}

fn loopback(nome: &str) -> bool {
    let n = nome.to_lowercase();
    n == "lo" || n == "lo0" || n.contains("loopback")
}

/// Le schede di rete, prima quelle attive con un gateway (da li' passa internet).
pub fn schede() -> Vec<Scheda> {
    if let Some(finte) = crate::innesto!("rete_pc.schede", Vec<Scheda>) {
        return finte;
    }
    let Ok(reti) = Networks::new_with_refreshed_list() else { return Vec::new() };
    let strade = strade();
    let mut out: Vec<Scheda> = reti
        .iter()
        .map(|(nome, d)| (nome.to_string_lossy().into_owned(), d))
        .filter(|(nome, _)| !loopback(nome))
        .map(|(nome, d)| {
            let s = strade.get(&nome).cloned().unwrap_or_default();
            let mac = d.mac_address();
            let mut indirizzi: Vec<IpAddr> = d.ip_networks().iter().map(|r| r.addr).collect();
            indirizzi.sort_by_key(IpAddr::is_ipv6);
            Scheda {
                nome,
                attiva: matches!(d.operational_state(), InterfaceOperationalState::Up)
                    || (!indirizzi.is_empty() && !s.gateway.is_empty()),
                indirizzi: indirizzi.iter().map(ToString::to_string).collect(),
                mac: if mac.is_unspecified() { String::new() } else { mac.to_string() },
                gateway: s.gateway,
                dns: s.dns,
                collegamento: d.receive_link_speed().unwrap_or(0),
                ricevuti: d.total_received(),
                inviati: d.total_transmitted(),
            }
        })
        .collect();
    // le schede virtuali senza indirizzo hardware (Tailscale, WireGuard) sysinfo non le elenca su
    // Windows: si prendono da GetAdaptersAddresses, se sono accese e hanno indirizzi
    for (nome, s) in &strade {
        if s.su && !s.indirizzi.is_empty() && !loopback(nome) && !out.iter().any(|x| &x.nome == nome) {
            out.push(Scheda {
                nome: nome.clone(),
                attiva: true,
                indirizzi: s.indirizzi.clone(),
                gateway: s.gateway.clone(),
                dns: s.dns.clone(),
                ..Default::default()
            });
        }
    }
    out.sort_by_key(|s| (!s.attiva, s.gateway.is_empty(), s.nome.to_lowercase()));
    out
}

/// Gateway e DNS per nome di scheda.
#[cfg(windows)]
fn strade() -> BTreeMap<String, Strada> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

    let mut out = BTreeMap::new();
    let mut byte: u32 = 32 * 1024;
    let bandiere = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    for _ in 0..4 {
        // u64: il blocco dev'essere allineato come le strutture che contiene
        let mut blocco = vec![0u64; (byte as usize).div_ceil(8)];
        let primo = blocco.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: il blocco e' lungo almeno `byte`; Windows scrive la misura giusta se non basta
        let esito = unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), bandiere, std::ptr::null(), primo, &mut byte) };
        if esito == 111 {
            continue; // ERROR_BUFFER_OVERFLOW: si riprova con la misura giusta
        }
        if esito != 0 {
            break;
        }
        let mut a = primo.cast_const();
        // SAFETY: lista concatenata scritta da Windows dentro `blocco`, che resta vivo fino in fondo
        while let Some(v) = unsafe { a.as_ref() } {
            let mut s = Strada::default();
            let mut g = v.FirstGatewayAddress;
            // SAFETY: come sopra
            while let Some(x) = unsafe { g.as_ref() } {
                // SAFETY: indirizzo del blocco
                s.gateway.extend(unsafe { indirizzo(&x.Address) });
                g = x.Next;
            }
            let mut d = v.FirstDnsServerAddress;
            // SAFETY: come sopra
            while let Some(x) = unsafe { d.as_ref() } {
                // SAFETY: indirizzo del blocco. fec0:: sono i DNS finti che Windows mette da solo
                s.dns.extend(unsafe { indirizzo(&x.Address) }.filter(|i| !i.starts_with("fec0:")));
                d = x.Next;
            }
            let mut u = v.FirstUnicastAddress;
            // SAFETY: come sopra
            while let Some(x) = unsafe { u.as_ref() } {
                // SAFETY: indirizzo del blocco. Niente fe80:: (valgono solo sul cavo)
                s.indirizzi.extend(unsafe { indirizzo(&x.Address) }.filter(|i| !i.starts_with("fe80:")));
                u = x.Next;
            }
            // IfOperStatusUp = 1
            s.su = v.OperStatus == 1;
            // SAFETY: nome terminato da zero scritto da Windows
            out.insert(unsafe { largo(v.FriendlyName) }, s);
            a = v.Next;
        }
        break;
    }
    out
}

/// Il testo di un indirizzo di Windows (IPv4 o IPv6).
#[cfg(windows)]
unsafe fn indirizzo(s: &windows_sys::Win32::Networking::WinSock::SOCKET_ADDRESS) -> Option<String> {
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
    if s.lpSockaddr.is_null() {
        return None;
    }
    // SAFETY: il puntatore viene da GetAdaptersAddresses e punta dentro il blocco ancora vivo; il
    // tipo vero lo dice la famiglia, letta per prima
    unsafe {
        match (*s.lpSockaddr).sa_family {
            AF_INET => {
                let a = &*s.lpSockaddr.cast::<SOCKADDR_IN>();
                Some(std::net::Ipv4Addr::from(a.sin_addr.S_un.S_addr.to_ne_bytes()).to_string())
            }
            AF_INET6 => {
                let a = &*s.lpSockaddr.cast::<SOCKADDR_IN6>();
                Some(std::net::Ipv6Addr::from(a.sin6_addr.u.Byte).to_string())
            }
            _ => None,
        }
    }
}

/// Una stringa larga di Windows terminata da zero.
#[cfg(windows)]
unsafe fn largo(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0usize;
    // SAFETY: chi chiama garantisce lo zero finale
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

#[cfg(target_os = "macos")]
fn strade() -> BTreeMap<String, Strada> {
    let attesa = Some(std::time::Duration::from_secs(5));
    let leggi = |c: &[&str]| crate::processo::esegui(c, attesa).map(|u| u.out).unwrap_or_default();
    analizza_mac(&leggi(&["/sbin/route", "-n", "get", "default"]), &leggi(&["/usr/sbin/scutil", "--dns"]))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn strade() -> BTreeMap<String, Strada> {
    let leggi = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut dns = analizza_resolv(&leggi("/etc/resolv.conf"));
    if dns.iter().all(|d| d.starts_with("127.")) {
        // systemd-resolved: i DNS veri stanno nel suo file
        let veri = analizza_resolv(&leggi("/run/systemd/resolve/resolv.conf"));
        if !veri.is_empty() {
            dns = veri;
        }
    }
    let mut out: BTreeMap<String, Strada> = BTreeMap::new();
    for (scheda, gateway) in analizza_rotte(&leggi("/proc/net/route")) {
        let s = out.entry(scheda).or_default();
        s.gateway.push(gateway);
        s.dns.clone_from(&dns);
    }
    out
}

/// (scheda, gateway) delle strade di partenza di `/proc/net/route` (numeri esadecimali al rovescio).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn analizza_rotte(testo: &str) -> Vec<(String, String)> {
    testo
        .lines()
        .skip(1)
        .filter_map(|r| {
            let c: Vec<&str> = r.split_whitespace().collect();
            if *c.get(1)? != "00000000" {
                return None;
            }
            let g = u32::from_str_radix(c.get(2)?, 16).ok().filter(|g| *g != 0)?;
            Some(((*c.first()?).to_string(), std::net::Ipv4Addr::from(g.swap_bytes()).to_string()))
        })
        .collect()
}

#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn analizza_resolv(testo: &str) -> Vec<String> {
    testo
        .lines()
        .filter_map(|r| r.trim().strip_prefix("nameserver"))
        .filter_map(|r| r.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// `route -n get default` (gateway, interface) e `scutil --dns` (nameserver[0] : 1.1.1.1).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn analizza_mac(rotta: &str, scutil: &str) -> BTreeMap<String, Strada> {
    let campo = |nome: &str| rotta.lines().find_map(|r| r.trim().strip_prefix(nome)).map(|v| v.trim().to_string());
    let (Some(scheda), Some(gateway)) = (campo("interface:"), campo("gateway:")) else { return BTreeMap::new() };
    let mut dns: Vec<String> = Vec::new();
    for v in scutil.lines().filter(|r| r.trim().starts_with("nameserver[")).filter_map(|r| r.split_once(" : ")) {
        let v = v.1.trim().to_string();
        if !dns.contains(&v) {
            dns.push(v);
        }
    }
    BTreeMap::from([(scheda, Strada { gateway: vec![gateway], dns, ..Default::default() })])
}

// --- quanto passa adesso -------------------------------------------------------------------------

/// Byte al secondo nei due versi.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Passaggio {
    pub giu: f64,
    pub su: f64,
}

/// Campioni tenuti per il grafico (uno al secondo: due minuti).
pub const CAMPIONI: usize = 120;

/// (ricevuti, inviati) per nome di scheda.
type Totali = HashMap<String, (u64, u64)>;

/// Il contatore della velocita': tiene i totali dell'ultima lettura e la storia per il grafico.
#[derive(Default)]
pub struct Contatore {
    /// quando, e i totali (ricevuti, inviati) di ogni scheda
    ultimo: Option<(Instant, Totali)>,
    pub storia: VecDeque<Passaggio>,
    pub adesso: Passaggio,
    pub massimo: Passaggio,
    /// byte passati da quando si guarda
    pub ricevuti: u64,
    pub inviati: u64,
}

impl Contatore {
    /// Legge i totali di `schede` e aggiorna velocita', massimi e storia.
    pub fn campione(&mut self, schede: &[Scheda], quando: Instant) {
        let ora: Totali =
            contate(schede).map(|s| (s.nome.clone(), (s.ricevuti, s.inviati))).collect();
        if let Some((prima, vecchi)) = &self.ultimo {
            let secondi = quando.duration_since(*prima).as_secs_f64();
            if secondi < 0.2 {
                return; // troppo vicino: verrebbero numeri a caso
            }
            if secondi > BUCO {
                // non si guardava: il grafico degli ultimi due minuti riparte da qui
                self.storia.clear();
                self.adesso = Passaggio::default();
                self.ultimo = Some((quando, ora));
                return;
            }
            // solo le schede che c'erano anche prima: una che torna porta i totali di tutto il giorno,
            // e sembrerebbero passati in un secondo
            let (piu_giu, piu_su) = ora
                .iter()
                .filter_map(|(n, (g, s))| vecchi.get(n).map(|v| (g.saturating_sub(v.0), s.saturating_sub(v.1))))
                .fold((0u64, 0u64), |(a, b), (g, s)| (a.saturating_add(g), b.saturating_add(s)));
            let p = Passaggio { giu: piu_giu as f64 / secondi, su: piu_su as f64 / secondi };
            self.ricevuti = self.ricevuti.saturating_add(piu_giu);
            self.inviati = self.inviati.saturating_add(piu_su);
            self.adesso = p;
            self.massimo = Passaggio { giu: self.massimo.giu.max(p.giu), su: self.massimo.su.max(p.su) };
            self.storia.push_back(p);
            while self.storia.len() > CAMPIONI {
                self.storia.pop_front();
            }
        }
        self.ultimo = Some((quando, ora));
    }
}

/// Dopo tanti secondi senza letture (sezione chiusa, computer sospeso) si ricomincia.
const BUCO: f64 = 15.0;

/// Le schede da cui passa internet; senza gateway, quelle attive.
/// Sommare tutto conterebbe due volte lo stesso byte: le schede virtuali (Docker, VPN, Hyper-V)
/// passano poi da quella vera.
fn contate(schede: &[Scheda]) -> impl Iterator<Item = &Scheda> {
    let con_strada = schede.iter().any(|s| s.attiva && !s.gateway.is_empty());
    schede.iter().filter(move |s| s.attiva && (!con_strada || !s.gateway.is_empty()))
}

/// «12.3 Mbit/s» da byte al secondo: le linee si vendono in bit.
pub fn in_bit(byte_al_secondo: f64) -> String {
    let bit = (byte_al_secondo * 8.0).max(0.0);
    let (n, unita) = if bit >= 1e9 {
        (bit / 1e9, "Gbit/s")
    } else if bit >= 1e6 {
        (bit / 1e6, "Mbit/s")
    } else {
        (bit / 1e3, "kbit/s")
    };
    if n >= 100.0 { format!("{n:.0} {unita}") } else { format!("{n:.1} {unita}") }
}

#[cfg(test)]
mod prove {
    use std::time::Duration;

    use super::*;
    use crate::prova::Prova;

    fn scheda(nome: &str, attiva: bool, gateway: bool, giu: u64, su: u64) -> Scheda {
        Scheda {
            nome: nome.into(),
            attiva,
            gateway: if gateway { vec!["192.0.2.1".into()] } else { vec![] },
            ricevuti: giu,
            inviati: su,
            ..Scheda::default()
        }
    }

    #[test]
    fn legge_le_schede_di_questo_computer() {
        let _p = Prova::nuova();
        for s in schede() {
            assert!(!s.nome.is_empty() && !loopback(&s.nome));
            for i in s.indirizzi.iter().chain(&s.gateway).chain(&s.dns) {
                let pulito = i.split('%').next().unwrap_or(i);
                assert!(pulito.parse::<IpAddr>().is_ok(), "{i}");
            }
        }
    }

    #[test]
    fn la_velocita_si_conta_solo_dove_passa_internet() {
        let v = [
            scheda("Ethernet", true, true, 1000, 100),
            scheda("vEthernet", true, false, 5000, 5000),
            scheda("giu", false, true, 9, 9),
        ];
        let nomi = |v: &[Scheda]| contate(v).map(|s| s.ricevuti).collect::<Vec<_>>();
        assert_eq!(nomi(&v), [1000]);
        assert_eq!(nomi(&v[1..]), [5000]);
        let mut c = Contatore::default();
        let t0 = Instant::now();
        c.campione(&v[..1], t0);
        assert!(c.storia.is_empty());
        c.campione(&[scheda("Ethernet", true, true, 3000, 600)], t0 + Duration::from_secs(2));
        assert_eq!(c.adesso, Passaggio { giu: 1000.0, su: 250.0 });
        // troppo vicino: non conta; scheda staccata: zero, mai negativo
        c.campione(&[scheda("Ethernet", true, true, 4000, 600)], t0 + Duration::from_millis(2050));
        assert_eq!(c.storia.len(), 1);
        c.campione(&[], t0 + Duration::from_secs(3));
        assert_eq!(c.adesso, Passaggio::default());
        assert_eq!((c.ricevuti, c.inviati, c.massimo.giu), (2000, 500, 1000.0));
        // la scheda torna coi totali di tutto il giorno: non e' traffico di adesso
        c.campione(&[scheda("Ethernet", true, true, 10_000_000_000, 600)], t0 + Duration::from_secs(4));
        assert_eq!((c.adesso, c.ricevuti), (Passaggio::default(), 2000));
        for i in 0..200u64 {
            c.campione(&[], t0 + Duration::from_secs(5 + i));
        }
        assert_eq!(c.storia.len(), CAMPIONI);
        c.campione(&[], t0 + Duration::from_secs(400)); // sezione chiusa per un po': si riparte
        assert!(c.storia.is_empty());
    }

    #[test]
    fn le_velocita_sono_in_bit() {
        assert_eq!(in_bit(125.0), "1.0 kbit/s");
        assert_eq!(in_bit(12_500_000.0), "100 Mbit/s");
        assert_eq!(in_bit(1_250_000.0), "10.0 Mbit/s");
        assert_eq!(in_bit(125_000_000.0), "1.0 Gbit/s");
        assert_eq!(in_bit(-3.0), "0.0 kbit/s");
    }

    #[test]
    fn legge_i_file_di_linux_e_i_comandi_del_mac() {
        let r = "Iface\tDestination\tGateway\tFlags\neth0\t00000000\t0102A8C0\t0003\neth0\t0002A8C0\t00000000\t0001\nrotta\n";
        assert_eq!(analizza_rotte(r), vec![("eth0".to_string(), "192.168.2.1".to_string())]);
        assert_eq!(
            analizza_resolv("# x\nnameserver 1.1.1.1\nsearch casa\nnameserver 9.9.9.9 # y\n"),
            vec!["1.1.1.1", "9.9.9.9"]
        );
        let m = analizza_mac(
            "   route to: default\n    gateway: 192.0.2.1\n  interface: en0\n",
            "  nameserver[0] : 192.0.2.53\n  nameserver[1] : 1.1.1.1\nresolver #2\n  nameserver[0] : 1.1.1.1\n",
        );
        let atteso = Strada { gateway: vec!["192.0.2.1".into()], dns: vec!["192.0.2.53".into(), "1.1.1.1".into()], ..Default::default() };
        assert_eq!(m["en0"], atteso);
        assert!(analizza_mac("", "").is_empty());
    }
}
