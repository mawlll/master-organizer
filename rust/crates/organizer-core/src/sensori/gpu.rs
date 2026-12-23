// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le schede video. Windows: quello che usa anche Gestione attivita' (D3DKMT per nome, memoria,
//! temperatura e ventola; contatori di prestazioni per l'uso), di qualunque marca. Linux: i file di
//! `/sys/class/drm` (AMD, Intel) e `nvidia-smi` (NVIDIA). Sul Mac non si legge.

/// Una scheda video.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gpu {
    pub nome: String,
    /// percento
    pub uso: Option<f32>,
    pub mem_usata: Option<u64>,
    pub mem_totale: Option<u64>,
    pub gradi: Option<f32>,
    /// giri al minuto
    pub ventola: Option<u32>,
}

#[cfg(windows)]
pub use windows::Schede;
#[cfg(all(windows, feature = "giochi"))]
pub use windows::pianificazione;

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;

    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_CLOSEADAPTER,
        D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter,
        D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERPERFDATA,
        KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_WDDM_2_7_CAPS, KMTQUERYADAPTERINFOTYPE,
    };
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    use super::Gpu;

    /// I contatori di prestazioni restano aperti: l'uso e' la differenza fra due letture.
    pub struct Schede {
        domanda: PDH_HQUERY,
        uso: PDH_HCOUNTER,
        memoria: PDH_HCOUNTER,
    }

    // SAFETY: gli handle di PDH si possono usare da un filo diverso da quello che li ha aperti;
    // `Schede` non e' `Sync`, quindi li tocca un filo per volta.
    unsafe impl Send for Schede {}

    impl Default for Schede {
        fn default() -> Self {
            let mut s = Schede { domanda: std::ptr::null_mut(), uso: std::ptr::null_mut(), memoria: std::ptr::null_mut() };
            let largo = |t: &str| -> Vec<u16> { t.encode_utf16().chain(std::iter::once(0)).collect() };
            // SAFETY: i puntatori sono validi; i percorsi sono UTF-16 terminati da zero.
            unsafe {
                if PdhOpenQueryW(std::ptr::null(), 0, &mut s.domanda) == 0 {
                    PdhAddEnglishCounterW(s.domanda, largo(r"\GPU Engine(*)\Utilization Percentage").as_ptr(), 0, &mut s.uso);
                    PdhAddEnglishCounterW(s.domanda, largo(r"\GPU Adapter Memory(*)\Dedicated Usage").as_ptr(), 0, &mut s.memoria);
                }
            }
            s
        }
    }

    impl Drop for Schede {
        fn drop(&mut self) {
            if !self.domanda.is_null() {
                // SAFETY: domanda aperta da noi e chiusa una volta sola.
                unsafe { PdhCloseQuery(self.domanda) };
            }
        }
    }

    /// (nome dell'istanza, valore) di un contatore con l'asterisco.
    fn valori(contatore: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if contatore.is_null() {
            return Vec::new();
        }
        let (mut byte, mut quanti) = (0u32, 0u32);
        // SAFETY: con il blocco nullo la funzione dice solo quanta memoria serve.
        let r = unsafe { PdhGetFormattedCounterArrayW(contatore, PDH_FMT_DOUBLE, &mut byte, &mut quanti, std::ptr::null_mut()) };
        if r != PDH_MORE_DATA || byte == 0 {
            return Vec::new();
        }
        // u64: il blocco deve essere allineato come le voci
        let mut blocco = vec![0u64; (byte as usize).div_ceil(8)];
        let voci = blocco.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // SAFETY: blocco lungo almeno `byte` e allineato.
        if unsafe { PdhGetFormattedCounterArrayW(contatore, PDH_FMT_DOUBLE, &mut byte, &mut quanti, voci) } != 0 {
            return Vec::new();
        }
        // SAFETY: PDH ha scritto `quanti` voci all'inizio del blocco.
        let voci = unsafe { std::slice::from_raw_parts(voci, quanti as usize) };
        voci.iter()
            .filter(|v| v.FmtValue.CStatus <= 1 && !v.szName.is_null())
            .map(|v| {
                // SAFETY: nome UTF-16 terminato da zero dentro il blocco, ancora vivo.
                let nome = unsafe {
                    let mut n = 0;
                    while *v.szName.add(n) != 0 {
                        n += 1;
                    }
                    String::from_utf16_lossy(std::slice::from_raw_parts(v.szName, n))
                };
                // SAFETY: chiesto il formato double, il campo valido e' quello.
                (nome, unsafe { v.FmtValue.Anonymous.doubleValue })
            })
            .collect()
    }

    /// «..._luid_0x00000000_0x0000D1B2_phys_0...» -> il codice della scheda.
    pub(super) fn luid(istanza: &str) -> Option<(u32, u32)> {
        let mut pezzi = istanza.split("luid_0x").nth(1)?.split('_');
        let alto = u32::from_str_radix(pezzi.next()?, 16).ok()?;
        let basso = u32::from_str_radix(pezzi.next()?.strip_prefix("0x")?, 16).ok()?;
        Some((alto, basso))
    }

    fn chiedi<T>(scheda: u32, cosa: KMTQUERYADAPTERINFOTYPE) -> Option<Box<T>> {
        // SAFETY: usata solo con strutture di soli numeri, per cui tutto a zero e' valido.
        let mut risposta: Box<T> = Box::new(unsafe { std::mem::zeroed() });
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: scheda,
            Type: cosa,
            pPrivateDriverData: std::ptr::from_mut::<T>(&mut risposta).cast(),
            PrivateDriverDataSize: u32::try_from(std::mem::size_of::<T>()).ok()?,
        };
        // SAFETY: `risposta` e' grande quanto dichiarato e vive fino a fine chiamata.
        (unsafe { D3DKMTQueryAdapterInfo(&mut q) } >= 0).then_some(risposta)
    }

    fn testo(t: &[u16]) -> String {
        let fine = t.iter().position(|c| *c == 0).unwrap_or(t.len());
        String::from_utf16_lossy(t.get(..fine).unwrap_or_default()).trim().to_string()
    }

    /// Una scheda aperta con D3DKMT, che si chiude da sola.
    struct Aperta(D3DKMT_ADAPTERINFO);

    impl Drop for Aperta {
        fn drop(&mut self) {
            let chiusura = D3DKMT_CLOSEADAPTER { hAdapter: self.0.hAdapter };
            // SAFETY: handle restituito dall'elenco, chiuso una volta.
            unsafe { D3DKMTCloseAdapter(&chiusura) };
        }
    }

    /// Le schede video vere, col loro nome: quella «software» di Windows non lo e'.
    fn aperte() -> Vec<(Aperta, String)> {
        // SAFETY: struttura di soli numeri.
        let mut lista: [D3DKMT_ADAPTERINFO; 16] = unsafe { std::mem::zeroed() };
        let mut elenco = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: lista.as_mut_ptr() };
        // SAFETY: `lista` ha i 16 posti dichiarati.
        if unsafe { D3DKMTEnumAdapters2(&mut elenco) } < 0 {
            return Vec::new();
        }
        lista
            .iter()
            .take(elenco.NumAdapters as usize)
            .map(|a| {
                let nome = chiedi::<D3DKMT_ADAPTERREGISTRYINFO>(a.hAdapter, KMTQAITYPE_ADAPTERREGISTRYINFO);
                (Aperta(*a), nome.map(|i| testo(&i.AdapterString)).unwrap_or_default())
            })
            .filter(|(_, nome)| !nome.is_empty() && !nome.contains("Microsoft Basic"))
            .collect()
    }

    /// Per ogni scheda: il nome e se sa fare, e se fa, la pianificazione con accelerazione hardware.
    #[cfg(feature = "giochi")]
    pub fn pianificazione() -> Vec<(String, Option<(bool, bool)>)> {
        // i bit di `D3DKMT_WDDM_2_7_CAPS`: 0 = la sa fare, 1 = e' accesa
        let stato = |a: &Aperta| chiedi::<u32>(a.0.hAdapter, KMTQAITYPE_WDDM_2_7_CAPS).map(|v| (*v & 1 != 0, *v & 2 != 0));
        aperte().iter().map(|(a, nome)| (nome.clone(), stato(a))).collect()
    }

    impl Schede {
        pub fn leggi(&mut self) -> Vec<Gpu> {
            // l'uso di una scheda e' il motore piu' occupato, sommando i programmi (come Gestione attivita')
            let (mut motori, mut memorie) = (HashMap::new(), HashMap::new());
            // SAFETY: domanda aperta da noi (o nulla: la funzione lo rifiuta).
            if !self.domanda.is_null() && unsafe { PdhCollectQueryData(self.domanda) } == 0 {
                for (nome, v) in valori(self.uso) {
                    let Some(scheda) = luid(&nome) else { continue };
                    let motore = nome.split("_eng_").nth(1).unwrap_or_default().to_string();
                    *motori.entry((scheda, motore)).or_insert(0.0) += v;
                }
                for (nome, v) in valori(self.memoria) {
                    if let Some(scheda) = luid(&nome) {
                        *memorie.entry(scheda).or_insert(0.0) += v;
                    }
                }
            }
            let mut out = Vec::new();
            for (aperta, nome) in aperte() {
                let a = &aperta.0;
                let codice = (a.AdapterLuid.HighPart.cast_unsigned(), a.AdapterLuid.LowPart);
                let memoria = chiedi::<D3DKMT_SEGMENTSIZEINFO>(a.hAdapter, KMTQAITYPE_GETSEGMENTSIZE)
                    .map(|m| m.DedicatedVideoMemorySize)
                    .filter(|m| *m > 0);
                let stato = chiedi::<D3DKMT_ADAPTER_PERFDATA>(a.hAdapter, KMTQAITYPE_ADAPTERPERFDATA);
                let uso = motori.iter().filter(|((s, _), _)| *s == codice).map(|(_, v)| *v).fold(None, |m: Option<f64>, v| {
                    Some(m.map_or(v, |m| m.max(v)))
                });
                out.push(Gpu {
                    nome,
                    uso: uso.map(|u| u.clamp(0.0, 100.0) as f32),
                    mem_usata: memorie.get(&codice).map(|v| *v as u64),
                    mem_totale: memoria,
                    // decimi di grado
                    gradi: stato.as_ref().map(|s| s.Temperature as f32 / 10.0).filter(|g| *g > 0.0 && *g < 150.0),
                    ventola: stato.as_ref().map(|s| s.FanRPM).filter(|g| *g > 0),
                });
            }
            out
        }
    }

    #[cfg(test)]
    mod prove {
        #[test]
        fn il_codice_della_scheda_dal_nome_del_contatore() {
            assert_eq!(super::luid("pid_4_luid_0x00000001_0x0000D1B2_phys_0_eng_0_engtype_3D"), Some((1, 0xD1B2)));
            assert_eq!(super::luid("altro"), None);
        }
    }
}

#[cfg(not(windows))]
#[derive(Default)]
pub struct Schede;

#[cfg(not(windows))]
impl Schede {
    pub fn leggi(&mut self) -> Vec<Gpu> {
        let mut out = drm(std::path::Path::new("/sys/class/drm"));
        out.extend(nvidia());
        out
    }
}

/// Linux, AMD e Intel.
#[cfg(not(windows))]
fn drm(base: &std::path::Path) -> Vec<Gpu> {
    let Ok(cartella) = std::fs::read_dir(base) else { return Vec::new() };
    let mut schede: Vec<_> = cartella
        .flatten()
        .map(|d| d.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().strip_prefix("card").is_some_and(|r| r.parse::<u8>().is_ok())))
        .collect();
    schede.sort();
    schede
        .iter()
        .filter_map(|c| {
            let testo = |f: &std::path::Path| std::fs::read_to_string(f).ok().map(|s| s.trim().to_string());
            let numero = |f: &str| testo(&c.join("device").join(f)).and_then(|s| s.parse::<u64>().ok());
            let sensore = std::fs::read_dir(c.join("device/hwmon")).ok().and_then(|mut d| d.next()?.ok()).map(|d| d.path());
            let gpu = Gpu {
                nome: testo(&c.join("device/product_name")).unwrap_or_else(|| "GPU".into()),
                uso: numero("gpu_busy_percent").map(|n| n.min(100) as f32),
                mem_usata: numero("mem_info_vram_used"),
                mem_totale: numero("mem_info_vram_total"),
                gradi: sensore.as_ref().and_then(|s| testo(&s.join("temp1_input"))).and_then(|s| s.parse::<f32>().ok()).map(|g| g / 1000.0),
                ventola: sensore.as_ref().and_then(|s| testo(&s.join("fan1_input"))).and_then(|s| s.parse().ok()),
            };
            // una scheda di cui non si sa niente (NVIDIA: la dice nvidia-smi) non si mostra
            (gpu.uso.is_some() || gpu.mem_totale.is_some() || gpu.gradi.is_some()).then_some(gpu)
        })
        .collect()
}

#[cfg(not(windows))]
fn nvidia() -> Vec<Gpu> {
    let Some(programma) = crate::processo::trova("nvidia-smi") else { return Vec::new() };
    let programma = programma.display().to_string();
    let chiesto = "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu";
    let Ok(u) = crate::processo::esegui(
        &[&programma, chiesto, "--format=csv,noheader,nounits"],
        Some(std::time::Duration::from_secs(5)),
    ) else {
        return Vec::new();
    };
    u.out
        .lines()
        .filter_map(|r| {
            let p: Vec<&str> = r.split(',').map(str::trim).collect();
            let [nome, uso, usata, totale, gradi] = p.as_slice() else { return None };
            let mib = |t: &str| t.parse::<u64>().ok().map(|n| n * 1024 * 1024);
            Some(Gpu {
                nome: (*nome).to_string(),
                uso: uso.parse().ok(),
                mem_usata: mib(usata),
                mem_totale: mib(totale),
                gradi: gradi.parse().ok(),
                ventola: None,
            })
        })
        .collect()
}
