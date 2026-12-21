// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Un piccolo disco NTFS costruito in memoria, per i collaudi del nucleo e della finestra.
#![allow(dead_code)]

pub const CLUSTER: usize = 4096;
/// cluster del disco finto; la MFT comincia al 4 (copia al 2), la mappa al 3
pub const CLUSTER_TUTTI: usize = 400;
pub const MFT: usize = 4;
pub const REGISTRI: usize = 64;

pub fn attributo(tipo: u32, nome: &str, valore: &[u8]) -> Vec<u8> {
    let nome: Vec<u8> = nome.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let da = 24 + nome.len().next_multiple_of(8);
    let lungo = (da + valore.len()).next_multiple_of(8);
    let mut a = vec![0u8; lungo];
    a[..4].copy_from_slice(&tipo.to_le_bytes());
    a[4..8].copy_from_slice(&(lungo as u32).to_le_bytes());
    a[9] = (nome.len() / 2) as u8;
    a[10] = 24;
    a[16..20].copy_from_slice(&(valore.len() as u32).to_le_bytes());
    a[20..22].copy_from_slice(&(da as u16).to_le_bytes());
    a[24..24 + nome.len()].copy_from_slice(&nome);
    a[da..da + valore.len()].copy_from_slice(valore);
    a
}

/// `$DATA` sul disco: pezzi (cluster, quanti); `unita` = esponente della compressione.
pub fn fuori(da_vcn: u64, tratti: &[(Option<i64>, u8)], byte: u64, validi: u64, unita: u16) -> Vec<u8> {
    let mut r = Vec::new();
    let mut prima = 0i64;
    for (lcn, n) in tratti {
        match lcn {
            Some(l) => {
                r.extend([0x21, *n]);
                r.extend(((l - prima) as i16).to_le_bytes());
                prima = *l;
            }
            None => r.extend([0x01, *n]),
        }
    }
    r.push(0);
    let lungo = (72 + r.len()).next_multiple_of(8);
    let mut a = vec![0u8; lungo];
    a[..4].copy_from_slice(&0x80u32.to_le_bytes());
    a[4..8].copy_from_slice(&(lungo as u32).to_le_bytes());
    a[8] = 1;
    a[12..14].copy_from_slice(&u16::from(unita > 0).to_le_bytes());
    a[16..24].copy_from_slice(&da_vcn.to_le_bytes());
    a[32..34].copy_from_slice(&72u16.to_le_bytes());
    a[34..36].copy_from_slice(&unita.to_le_bytes());
    a[48..56].copy_from_slice(&byte.to_le_bytes());
    a[56..64].copy_from_slice(&validi.to_le_bytes());
    a[72..72 + r.len()].copy_from_slice(&r);
    a
}

pub fn nome(testo: &str, padre: u64, seq: u16, spazio: u8) -> Vec<u8> {
    let mut v = vec![0u8; 66];
    v[..8].copy_from_slice(&(padre | u64::from(seq) << 48).to_le_bytes());
    v[64] = testo.encode_utf16().count() as u8;
    v[65] = spazio;
    v.extend(testo.encode_utf16().flat_map(u16::to_le_bytes));
    attributo(0x30, "", &v)
}

/// Quando e' stato modificato, in giorni dal 1970.
pub fn modificato(giorni: u64) -> Vec<u8> {
    let mut v = vec![0u8; 48];
    v[8..16].copy_from_slice(&((11_644_473_600 + giorni * 86400) * 10_000_000).to_le_bytes());
    attributo(0x10, "", &v)
}

pub struct Disco(pub Vec<u8>);

pub const IN_USO: u16 = 1;
pub const CARTELLA: u16 = 2;

impl Disco {
    pub fn nuovo() -> Self {
        let mut d = Disco(vec![0u8; CLUSTER * CLUSTER_TUTTI]);
        let b = &mut d.0;
        b[3..11].copy_from_slice(b"NTFS    ");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = 8;
        b[40..48].copy_from_slice(&((CLUSTER_TUTTI * 8) as u64).to_le_bytes());
        b[48..56].copy_from_slice(&(MFT as u64).to_le_bytes());
        b[56..64].copy_from_slice(&2u64.to_le_bytes());
        b[64] = 0xf6; // 2^10
        let tutta = (REGISTRI * 1024) as u64;
        let mft = fuori(0, &[(Some(MFT as i64), (REGISTRI / 4) as u8)], tutta, tutta, 0);
        d.registro(0, 1, IN_USO, 0, &[nome("$MFT", 5, 5, 1), mft]);
        d.0.copy_within(MFT * CLUSTER..MFT * CLUSTER + 1024, 2 * CLUSTER);
        d.registro(5, 5, IN_USO | CARTELLA, 0, &[nome(".", 5, 5, 1)]);
        d.registro(6, 6, IN_USO, 0, &[nome("$Bitmap", 5, 5, 1), fuori(0, &[(Some(3), 1)], 50, 50, 0)]);
        d.occupa(0, MFT + REGISTRI / 4);
        d
    }

    pub fn registro(&mut self, numero: usize, seq: u16, segni: u16, base: u64, attributi: &[Vec<u8>]) {
        let mut r = vec![0u8; 1024];
        r[..4].copy_from_slice(b"FILE");
        r[4..6].copy_from_slice(&48u16.to_le_bytes());
        r[6..8].copy_from_slice(&3u16.to_le_bytes());
        r[16..18].copy_from_slice(&seq.to_le_bytes());
        r[20..22].copy_from_slice(&56u16.to_le_bytes());
        r[22..24].copy_from_slice(&segni.to_le_bytes());
        r[32..40].copy_from_slice(&base.to_le_bytes());
        let mut da = 56;
        for a in attributi {
            r[da..da + a.len()].copy_from_slice(a);
            da += a.len();
        }
        r[da..da + 4].fill(0xff);
        r[24..28].copy_from_slice(&(da as u32 + 8).to_le_bytes());
        // numero di controllo in fondo a ogni settore, byte veri nella tavola
        r[48..50].copy_from_slice(&[7, 7]);
        for s in 0..2 {
            let coda = s * 512 + 510;
            r.copy_within(coda..coda + 2, 50 + s * 2);
            r[coda..coda + 2].copy_from_slice(&[7, 7]);
        }
        let da = MFT * CLUSTER + numero * 1024;
        self.0[da..da + 1024].copy_from_slice(&r);
    }

    pub fn occupa(&mut self, da: usize, n: usize) {
        for c in da..da + n {
            self.0[3 * CLUSTER + c / 8] |= 1 << (c % 8);
        }
    }

    pub fn scrivi(&mut self, cluster: usize, b: &[u8]) {
        self.0[cluster * CLUSTER..cluster * CLUSTER + b.len()].copy_from_slice(b);
    }
}

/// Due file che si recuperano e uno gia' riscritto.
pub fn con_tre_file() -> Disco {
    let mut d = Disco::nuovo();
    d.registro(30, 1, IN_USO | CARTELLA, 0, &[nome("Viaggi", 5, 5, 1)]);
    d.registro(40, 2, 0, 0, &[modificato(20_000), nome("gita.txt", 30, 1, 1), attributo(0x80, "", b"al mare")]);
    d.registro(41, 2, 0, 0, &[modificato(20_001), nome("conti.txt", 5, 5, 1), attributo(0x80, "", b"1+1")]);
    d.registro(42, 2, 0, 0, &[nome("sparito.bin", 5, 5, 1), fuori(0, &[(Some(100), 1)], 4096, 4096, 0)]);
    d.occupa(100, 1);
    d
}
