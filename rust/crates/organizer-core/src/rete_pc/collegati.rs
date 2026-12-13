// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quali programmi sono collegati adesso a internet o alla rete di casa. Solo lettura.

use std::collections::BTreeMap;
use std::net::IpAddr;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Un programma con i suoi collegamenti TCP aperti verso fuori.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Collegato {
    /// vuoto = il sistema non dice quale programma e' (di un altro utente, o gia' chiuso)
    pub programma: String,
    pub pid: u32,
    /// indirizzi remoti con la porta, senza ripetizioni
    pub remoti: Vec<String>,
    pub quanti: usize,
}

/// (pid, indirizzo remoto, porta) di un collegamento TCP stabilito.
pub type Connessione = (u32, IpAddr, u16);

/// I programmi collegati, prima quelli con piu' collegamenti. Quelli verso questo stesso computer
/// non contano. Su Linux e Mac i programmi degli altri utenti non si vedono senza amministratore.
pub fn collegati() -> Vec<Collegato> {
    let mut per_pid: BTreeMap<u32, Collegato> = BTreeMap::new();
    for (pid, ip, porta) in connessioni() {
        if ip.is_loopback() || ip.is_unspecified() {
            continue;
        }
        let c = per_pid.entry(pid).or_insert_with(|| Collegato { pid, ..Collegato::default() });
        c.quanti += 1;
        let dove = std::net::SocketAddr::new(ip, porta).to_string();
        if !c.remoti.contains(&dove) {
            c.remoti.push(dove);
        }
    }
    let pid: Vec<Pid> = per_pid.keys().map(|p| Pid::from_u32(*p)).collect();
    let mut s = System::new().ok();
    if let Some(s) = s.as_mut() {
        s.refresh_processes_specifics(ProcessesToUpdate::Some(&pid), true, ProcessRefreshKind::nothing());
    }
    let mut out: Vec<Collegato> = per_pid
        .into_values()
        .map(|mut c| {
            if let Some(p) = s.as_ref().and_then(|s| s.process(Pid::from_u32(c.pid))) {
                c.programma = p.name().to_string_lossy().into_owned();
            }
            c
        })
        .collect();
    out.sort_by(|a, b| b.quanti.cmp(&a.quanti).then_with(|| a.programma.cmp(&b.programma)));
    out
}

fn connessioni() -> Vec<Connessione> {
    if let Some(finte) = crate::innesto!("rete_pc.connessioni", Vec<Connessione>) {
        return finte;
    }
    connessioni_vere()
}

/// Le righe di una tabella di Windows: un numero e poi le righe, in un blocco allineato a 4.
#[cfg(windows)]
fn tabella<R: Copy>(famiglia: u16) -> Vec<R> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_CONNECTIONS};
    let mut byte: u32 = 16 * 1024;
    for _ in 0..5 {
        let mut blocco = vec![0u32; (byte as usize).div_ceil(4)];
        // SAFETY: blocco lungo almeno `byte`; se non basta Windows scrive la misura giusta
        let esito = unsafe {
            GetExtendedTcpTable(
                blocco.as_mut_ptr().cast(),
                &mut byte,
                0,
                u32::from(famiglia),
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if esito == 122 {
            byte = byte.saturating_add(4096); // ERROR_INSUFFICIENT_BUFFER: intanto possono crescere
            continue;
        }
        if esito != 0 {
            break;
        }
        let quante = blocco.first().copied().unwrap_or(0) as usize;
        let posto = (blocco.len() * 4).saturating_sub(4) / size_of::<R>();
        // SAFETY: le righe (solo u32 e byte, allineate a 4) cominciano dopo il primo u32, e non si
        // va oltre il blocco
        return (0..quante.min(posto)).map(|i| unsafe { *blocco.as_ptr().add(1).cast::<R>().add(i) }).collect();
    }
    Vec::new()
}

#[cfg(windows)]
fn connessioni_vere() -> Vec<Connessione> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        MIB_TCP_STATE_ESTAB, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let porta = |p: u32| u16::from_be((p & 0xFFFF) as u16);
    let mut out: Vec<Connessione> = tabella::<MIB_TCPROW_OWNER_PID>(AF_INET)
        .iter()
        .filter(|r| r.dwState == MIB_TCP_STATE_ESTAB as u32)
        .map(|r| (r.dwOwningPid, IpAddr::from(r.dwRemoteAddr.to_ne_bytes()), porta(r.dwRemotePort)))
        .collect();
    out.extend(
        tabella::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)
            .iter()
            .filter(|r| r.dwState == MIB_TCP_STATE_ESTAB as u32)
            .map(|r| (r.dwOwningPid, IpAddr::from(r.ucRemoteAddr).to_canonical(), porta(r.dwRemotePort))),
    );
    out
}

#[cfg(target_os = "macos")]
fn connessioni_vere() -> Vec<Connessione> {
    let comando = ["/usr/sbin/lsof", "-nP", "-iTCP", "-sTCP:ESTABLISHED", "-Fpn"];
    let attesa = Some(std::time::Duration::from_secs(15));
    analizza_lsof(&crate::processo::esegui(&comando, attesa).map(|u| u.out).unwrap_or_default())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn connessioni_vere() -> Vec<Connessione> {
    let mut per_inode: BTreeMap<u64, (IpAddr, u16)> = BTreeMap::new();
    for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
        per_inode.extend(analizza_tcp(&std::fs::read_to_string(f).unwrap_or_default()));
    }
    let mut out = Vec::new();
    for p in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        for fd in std::fs::read_dir(p.path().join("fd")).into_iter().flatten().flatten() {
            let Ok(dove) = std::fs::read_link(fd.path()) else { continue };
            let inode = dove.to_str().and_then(|d| d.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u64>().ok());
            if let Some((ip, porta)) = inode.and_then(|i| per_inode.remove(&i)) {
                out.push((pid, ip, porta));
            }
        }
    }
    out
}

/// inode e (remoto, porta) dei collegamenti stabiliti (stato 01) di `/proc/net/tcp` e `tcp6`.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn analizza_tcp(testo: &str) -> Vec<(u64, (IpAddr, u16))> {
    testo
        .lines()
        .skip(1)
        .filter_map(|r| {
            let c: Vec<&str> = r.split_whitespace().collect();
            if *c.get(3)? != "01" {
                return None;
            }
            let (ip, porta) = c.get(2)?.split_once(':')?;
            // parole di 4 byte scritte al rovescio
            let mut byte = Vec::new();
            for i in (0..ip.len()).step_by(8) {
                byte.extend(u32::from_str_radix(ip.get(i..i + 8)?, 16).ok()?.to_le_bytes());
            }
            let ip = match byte.len() {
                4 => IpAddr::from(<[u8; 4]>::try_from(byte).ok()?),
                _ => IpAddr::from(<[u8; 16]>::try_from(byte).ok()?).to_canonical(),
            };
            Some((c.get(9)?.parse().ok()?, (ip, u16::from_str_radix(porta, 16).ok()?)))
        })
        .collect()
}

/// `lsof -Fpn`: righe «p<pid>» e «n<locale>-><remoto>».
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn analizza_lsof(testo: &str) -> Vec<Connessione> {
    let mut pid = 0u32;
    let mut out = Vec::new();
    for r in testo.lines() {
        if let Some(p) = r.strip_prefix('p') {
            pid = p.parse().unwrap_or(0);
        } else if let Some((_, remoto)) = r.strip_prefix('n').and_then(|n| n.split_once("->"))
            && let Ok(a) = remoto.parse::<std::net::SocketAddr>()
        {
            out.push((pid, a.ip(), a.port()));
        }
    }
    out
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    #[test]
    fn i_programmi_si_raggruppano_e_il_computer_stesso_non_conta() {
        let p = Prova::nuova();
        for c in collegati() {
            assert!(c.quanti >= c.remoti.len() && !c.remoti.is_empty()); // quelli veri
        }
        let io = std::process::id();
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        p.innesta::<Vec<Connessione>>(
            "rete_pc.connessioni",
            vec![
                (io, ip("192.0.2.7"), 443),
                (io, ip("192.0.2.7"), 443),
                (io, ip("127.0.0.1"), 80),
                (4_000_000_000, ip("2001:db8::1"), 22),
            ],
        );
        let c = collegati();
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].pid, c[0].quanti, c[0].remoti.clone()), (io, 2, vec!["192.0.2.7:443".to_string()]));
        assert!(!c[0].programma.is_empty());
        assert_eq!((c[1].programma.as_str(), c[1].remoti[0].as_str()), ("", "[2001:db8::1]:22"));
    }

    #[test]
    fn legge_proc_net_tcp_e_lsof() {
        let t = "  sl local rem st tx rx tr tm->when retrnsmt uid timeout inode\n\
            0: 0100007F:1F90 0200000A:01BB 01 00000000:00000000 00:00000000 00000000 1000 0 4242 1\n\
            1: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 4243 1\n";
        // il campo 9 e' l'inode: tx e rx stanno insieme in un campo solo
        assert_eq!(analizza_tcp(t), vec![(4242, ("10.0.0.2".parse().unwrap(), 443))]);
        assert_eq!(
            analizza_lsof("p12\nf3\nn10.0.0.5:50000->93.184.216.34:443\nn*:80\np13\nn[::1]:5->[2001:db8::1]:22\n"),
            vec![(12, "93.184.216.34".parse().unwrap(), 443), (13, "2001:db8::1".parse().unwrap(), 22)]
        );
    }
}
