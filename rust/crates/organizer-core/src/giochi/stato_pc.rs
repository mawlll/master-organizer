// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cosa puo' frenare i giochi e non si cambia da qui: memoria sotto la sua velocita', driver video vecchio,
//! pianificazione della scheda video, le protezioni che certi giochi online pretendono. Solo lettura: si
//! dice com'e' e cosa vuol dire, senza promettere niente.

use super::registro::{Ramo, registro, testo};
use crate::ambiente::{self, Sistema};
use crate::lingua::segna;
use crate::{processo, t, tf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Giudizio {
    Bene,
    Nota,
    Avviso,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Riga {
    pub cosa: &'static str,
    pub valore: String,
    pub giudizio: Giudizio,
    pub spiega: String,
}

/// Quello che si legge dal computer, tutto insieme: i collaudi lo danno finto (innesto `giochi.grezzo`).
#[derive(Debug, Clone, Default)]
pub struct Grezzo {
    /// le tabelle SMBIOS, senza l'intestazione di Windows
    pub smbios: Vec<u8>,
    pub schede: Vec<Scheda>,
    /// l'integrita' della memoria e' attiva adesso
    pub hvci: Option<bool>,
    /// la versione del TPM: 0 = non c'e', 1, 2
    pub tpm: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scheda {
    pub nome: String,
    /// la pianificazione accelerata dall'hardware: (la scheda la sa fare, e' accesa)
    pub pianificazione: Option<(bool, bool)>,
}

/// Un modulo di memoria: quanto va adesso, quanto dichiara, la sua sigla. In MT/s.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Modulo {
    adesso: u32,
    dichiarata: u32,
    sigla: String,
}

/// I moduli di memoria dalle tabelle SMBIOS (struttura di tipo 17).
fn moduli(tabelle: &[u8]) -> Vec<Modulo> {
    let mut out = Vec::new();
    let mut resto = tabelle;
    while let [tipo, lunga, ..] = *resto {
        let lunga = usize::from(lunga);
        // dopo la struttura ci sono i suoi testi, chiusi da due zeri
        let Some((corpo, coda)) = resto.split_at_checked(lunga).filter(|_| lunga >= 4) else { break };
        let Some(fine) = coda.windows(2).position(|w| w == [0, 0]) else { break };
        let testi: Vec<&[u8]> = coda[..fine].split(|b| *b == 0).collect();
        let u16_a = |i: usize| corpo.get(i..i + 2).and_then(|b| b.try_into().ok()).map_or(0, |b| u32::from(u16::from_le_bytes(b)));
        let u32_a = |i: usize| corpo.get(i..i + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
        // 0xFFFF: la velocita' vera sta in un campo piu' largo, in fondo
        let velocita = |i: usize, larga: usize| if u16_a(i) == 0xFFFF { u32_a(larga) & 0x7FFF_FFFF } else { u16_a(i) };
        if tipo == 17 && u16_a(0x0C) != 0 {
            let sigla = corpo.get(0x1A).and_then(|n| usize::from(*n).checked_sub(1)).and_then(|n| testi.get(n)).copied().unwrap_or_default();
            let m = Modulo { adesso: velocita(0x20, 0x58), dichiarata: velocita(0x15, 0x54), sigla: String::from_utf8_lossy(sigla).trim().to_string() };
            if m.adesso > 0 {
                out.push(m);
            }
        }
        if tipo == 127 {
            break;
        }
        resto = &coda[fine + 2..];
    }
    out
}

/// Le velocita' con cui si vendono le memorie. Un altro numero dentro una sigla e' un codice qualunque.
const VELOCITA: [u32; 40] = [
    2666, 2800, 2933, 3000, 3200, 3333, 3400, 3466, 3600, 3733, 3800, 3866, 4000, 4133, 4200, 4266, 4400, 4600, 4800, 5000, 5200, 5333, 5600, 5800,
    6000, 6200, 6400, 6600, 6800, 7000, 7200, 7400, 7600, 7800, 8000, 8200, 8400, 8600, 8800, 9000,
];

/// La velocita' scritta nella sigla di un modulo («CMK16GX4M2B3600C18» = 3600), se ce n'e' una credibile.
fn dalla_sigla(sigla: &str) -> Option<u32> {
    sigla.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).filter(|n| VELOCITA.contains(n)).max()
}

fn memoria(g: &Grezzo) -> Option<Riga> {
    let m = moduli(&g.smbios);
    let adesso = m.iter().map(|m| m.adesso).min()?;
    // moduli diversi vanno tutti alla velocita' del piu' lento: conta la sua
    let dichiarata = m.iter().map(|m| m.dichiarata).filter(|d| *d > 0).min().unwrap_or(0);
    let sigla = m.iter().map(|m| dalla_sigla(&m.sigla).unwrap_or(m.dichiarata)).filter(|d| *d > 0).min().unwrap_or(0);
    let bios = t("Il limite può essere del processore o della scheda madre, e allora va bene così. Altrimenti si cambia solo dal BIOS, scegliendo il profilo XMP o EXPO se c'è: è un piccolo overclock e, se il computer diventa instabile, si toglie.");
    let (giudizio, spiega) = if dichiarata > adesso {
        (Giudizio::Avviso, format!("{} {bios}", tf("I moduli dichiarano {0} MT/s ma vanno a {1}: in alcuni giochi si può sentire.", &[&dichiarata, &adesso])))
    } else if sigla > adesso {
        (Giudizio::Nota, format!("{} {bios}", tf("Forse i moduli possono andare a {0} MT/s: è il numero scritto nella loro sigla.", &[&sigla])))
    } else {
        (Giudizio::Bene, t("Va alla velocità dichiarata dai moduli."))
    };
    Some(Riga { cosa: segna("Memoria"), valore: format!("{adesso} MT/s"), giudizio, spiega })
}

/// La data del driver come la scrive il registro (mese-giorno-anno).
fn data_driver(s: &str) -> Option<chrono::NaiveDate> {
    let mut pezzi = s.split('-').map(|n| n.trim().parse::<u32>().ok());
    let (mese, giorno, anno) = (pezzi.next()??, pezzi.next()??, pezzi.next()??);
    chrono::NaiveDate::from_ymd_opt(i32::try_from(anno).ok()?, mese, giorno)
}

fn driver(g: &Grezzo) -> Vec<Riga> {
    const CLASSE: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    /// giorni oltre i quali vale la pena guardare se ce n'e' uno nuovo
    const VECCHIO: i64 = 270;
    let reg = registro();
    let numeri = reg.sotto(Ramo::Macchina, CLASSE).into_iter().filter(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()));
    // restano anche quelli di schede tolte: contano solo quelle che ci sono
    let driver: Vec<(String, chrono::NaiveDate)> = numeri
        .filter_map(|n| {
            let di = |v: &str| testo(&*reg, Ramo::Macchina, &format!(r"{CLASSE}\{n}"), v);
            Some((di("DriverDesc")?, data_driver(&di("DriverDate")?)?))
        })
        .collect();
    let oggi = chrono::Local::now().date_naive();
    g.schede
        .iter()
        .filter_map(|s| {
            let data = driver.iter().filter(|(n, _)| *n == s.nome).map(|(_, d)| *d).max()?;
            let vecchio = (oggi - data).num_days() > VECCHIO;
            Some(Riga {
                cosa: segna("Driver video"),
                valore: format!("{} ({})", s.nome, data.format("%d/%m/%Y")),
                giudizio: if vecchio { Giudizio::Nota } else { Giudizio::Bene },
                spiega: if vecchio {
                    t("Ha più di nove mesi: guarda sul sito di chi ha fatto la scheda se ce n'è uno nuovo, soprattutto per i giochi usciti da poco. Uno nuovo di solito aiuta, ma può anche peggiorare.")
                } else {
                    t("È recente.")
                },
            })
        })
        .collect()
}

fn pianificazione(g: &Grezzo) -> Vec<Riga> {
    let riga = |s: &Scheda| {
        let (sa, accesa) = s.pianificazione?;
        let stato = if accesa {
            t("accesa")
        } else if sa {
            t("spenta")
        } else {
            t("non disponibile")
        };
        Some(Riga {
            cosa: segna("Pianificazione GPU con accelerazione hardware"),
            valore: format!("{}: {stato}", s.nome),
            giudizio: if accesa || !sa { Giudizio::Bene } else { Giudizio::Nota },
            spiega: t("Serve accesa per la generazione di fotogrammi di NVIDIA (DLSS). Per il resto cambia poco: lasciala com'è. Si trova nelle impostazioni dello schermo, alla voce Grafica, e vuole un riavvio."),
        })
    };
    g.schede.iter().filter_map(riga).collect()
}

fn protezioni(g: &Grezzo) -> Riga {
    use super::registro::Dato;
    let avvio = match registro().leggi(Ramo::Macchina, r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled") {
        Ok(Some(Dato::Numero(n))) => Some(n != 0),
        _ => None,
    };
    let dire = |v: Option<bool>| match v {
        Some(true) => t("sì"),
        Some(false) => t("no"),
        None => t("non si sa"),
    };
    let valore = tf("Secure Boot: {0}, TPM 2.0: {1}, integrità della memoria: {2}", &[&dire(avvio), &dire(g.tpm.map(|v| v >= 2)), &dire(g.hvci)]);
    let manca = avvio == Some(false) || g.tpm.is_some_and(|v| v < 2);
    Riga {
        cosa: segna("Protezioni del computer"),
        valore,
        giudizio: if manca { Giudizio::Nota } else { Giudizio::Bene },
        spiega: t("Alcuni giochi online non partono se una di queste è spenta. L'integrità della memoria può costare qualche fotogramma, ma difende davvero il computer: Master Organizer non spegne nessuna protezione."),
    }
}

/// Le righe da mostrare. Un dato che manca non c'e' e basta.
pub fn leggi() -> Vec<Riga> {
    match ambiente::sistema() {
        Sistema::Windows => {
            let g = grezzo();
            memoria(&g).into_iter().chain(driver(&g)).chain(pianificazione(&g)).chain([protezioni(&g)]).collect()
        }
        Sistema::Mac => vec![Riga {
            cosa: segna("Modalità gioco del Mac"),
            valore: t("automatica"),
            giudizio: Giudizio::Bene,
            spiega: t("Sui Mac con processore Apple e macOS 14 o successivo si accende da sola quando un gioco va a schermo intero: non c'è niente da impostare."),
        }],
        _ => linux(std::path::Path::new("/sys/devices/system/cpu/cpufreq")),
    }
}

fn linux(cpufreq: &std::path::Path) -> Vec<Riga> {
    let c_e = processo::trova("gamemoderun").is_some();
    let mut out = vec![Riga {
        cosa: "GameMode",
        valore: if c_e { t("installato") } else { t("non installato") },
        giudizio: Giudizio::Nota,
        spiega: format!(
            "{} {}",
            tf("Mentre giochi mette il processore al massimo, e dopo rimette tutto com'era. Su Steam scrivi {0} nelle opzioni di avvio del gioco.", &[&"gamemoderun %command%"]),
            t("Carica una piccola libreria nel gioco: se il gioco online ha un anti-cheat, leggi prima le sue regole.")
        ),
    }];
    let leggi = |nome: &str| std::fs::read_to_string(cpufreq.join("policy0").join(nome)).map(|s| s.trim().to_string()).unwrap_or_default();
    let (governatore, guida) = (leggi("scaling_governor"), leggi("scaling_driver"));
    if !governatore.is_empty() {
        // con amd-pstate e intel_pstate «powersave» e' quello normale, non quello lento
        let lento = governatore == "powersave" && !guida.contains("pstate");
        out.push(Riga {
            cosa: segna("Velocità del processore"),
            valore: format!("{governatore} ({guida})"),
            giudizio: if lento { Giudizio::Avviso } else { Giudizio::Bene },
            spiega: if lento {
                t("Il processore è fermo alla velocità più bassa: scegli un profilo energetico diverso nelle impostazioni del sistema, o usa GameMode.")
            } else {
                t("Va bene così.")
            },
        });
    }
    out
}

fn grezzo() -> Grezzo {
    #[cfg(any(test, feature = "prova"))]
    {
        crate::innesto!("giochi.grezzo", Grezzo).unwrap_or_default()
    }
    #[cfg(all(windows, not(any(test, feature = "prova"))))]
    {
        vero::leggi()
    }
    #[cfg(all(not(windows), not(any(test, feature = "prova"))))]
    {
        Grezzo::default()
    }
}

#[cfg(windows)]
#[cfg_attr(any(test, feature = "prova"), allow(dead_code))]
mod vero {
    use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemCodeIntegrityInformation};
    use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
    use windows_sys::Win32::System::TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo};
    use windows_sys::Win32::System::WindowsProgramming::SYSTEM_CODEINTEGRITY_INFORMATION;

    use super::{Grezzo, Scheda};

    pub fn leggi() -> Grezzo {
        Grezzo {
            smbios: smbios(),
            schede: crate::sensori::gpu::pianificazione().into_iter().map(|(nome, pianificazione)| Scheda { nome, pianificazione }).collect(),
            hvci: hvci(),
            tpm: tpm(),
        }
    }

    fn smbios() -> Vec<u8> {
        // SAFETY: senza spazio la funzione dice solo quanto ne serve
        let serve = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
        let mut b = vec![0u8; serve as usize];
        // SAFETY: `b` e' lungo quanto dichiarato
        let scritti = unsafe { GetSystemFirmwareTable(RSMB, 0, b.as_mut_ptr(), serve) } as usize;
        // davanti: quattro byte di versione e la lunghezza
        if scritti > b.len() || scritti < 8 { Vec::new() } else { b[8..scritti].to_vec() }
    }

    fn hvci() -> Option<bool> {
        /// `CODEINTEGRITY_OPTION_HVCI_KMCI_ENABLED`
        const ATTIVA: u32 = 0x400;
        let lunga = size_of::<SYSTEM_CODEINTEGRITY_INFORMATION>() as u32;
        let mut i = SYSTEM_CODEINTEGRITY_INFORMATION { Length: lunga, CodeIntegrityOptions: 0 };
        // SAFETY: `i` e' grande quanto dichiarato e vive fino a fine chiamata
        let esito = unsafe { NtQuerySystemInformation(SystemCodeIntegrityInformation, std::ptr::from_mut(&mut i).cast(), lunga, std::ptr::null_mut()) };
        (esito >= 0).then_some(i.CodeIntegrityOptions & ATTIVA != 0)
    }

    fn tpm() -> Option<u32> {
        /// `TBS_E_TPM_NOT_FOUND`
        const NON_C_E: u32 = 0x8028_400F;
        let mut i = TPM_DEVICE_INFO { structVersion: 1, tpmVersion: 0, tpmInterfaceType: 0, tpmImpRevision: 0 };
        // SAFETY: `i` e' grande quanto dichiarato e vive fino a fine chiamata
        match unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, std::ptr::from_mut(&mut i).cast()) } {
            0 => Some(i.tpmVersion),
            NON_C_E => Some(0),
            _ => None,
        }
    }
}

#[cfg(test)]
mod prove {
    use std::sync::Arc;

    use super::super::registro::{Dato, Finto, Registro};
    use super::*;
    use crate::prova::Prova;

    /// Una struttura SMBIOS di tipo 17 con la sigla come primo testo.
    fn modulo(dimensione: u16, dichiarata: u16, adesso: u16, sigla: &str) -> Vec<u8> {
        let mut b = vec![0u8; 0x5C];
        (b[0], b[1], b[0x1A]) = (17, 0x5C, 1);
        b[0x0C..0x0E].copy_from_slice(&dimensione.to_le_bytes());
        b[0x15..0x17].copy_from_slice(&dichiarata.to_le_bytes());
        b[0x20..0x22].copy_from_slice(&adesso.to_le_bytes());
        b[0x58..0x5C].copy_from_slice(&70_000u32.to_le_bytes());
        b.extend(sigla.as_bytes());
        b.extend([0, 0]);
        b
    }

    fn tabelle(moduli: &[Vec<u8>]) -> Vec<u8> {
        // una struttura senza testi davanti, la fine in fondo
        let mut b = vec![1, 4, 0, 0, 0, 0];
        moduli.iter().for_each(|m| b.extend(m));
        b.extend([127, 4, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn la_velocita_della_memoria() {
        let _p = Prova::nuova();
        let di = |m: &[Vec<u8>]| memoria(&Grezzo { smbios: tabelle(m), ..Grezzo::default() });
        let vuoto = modulo(0, 0, 0, "");
        let r = di(&[modulo(8192, 3600, 2133, "ABC"), vuoto.clone()]).unwrap();
        assert_eq!((r.giudizio, r.valore.as_str()), (Giudizio::Avviso, "2133 MT/s"));
        assert!(r.spiega.contains("3600"));
        // la sigla dice di piu' di quello che il modulo dichiara: forse
        let r = di(&[modulo(8192, 3200, 3200, "CMK16GX4M2B3600C18")]).unwrap();
        assert_eq!(r.giudizio, Giudizio::Nota);
        assert_eq!(di(&[modulo(8192, 3200, 3200, "XYZ-32")]).unwrap().giudizio, Giudizio::Bene);
        assert_eq!(di(&[vuoto]), None);
        // moduli misti: tutti alla velocita' del piu' lento, che e' quella giusta, anche se la sigla dell'altro dice di piu'
        assert_eq!(di(&[modulo(8192, 3200, 2666, "ABC"), modulo(8192, 2666, 2666, "DEF")]).unwrap().giudizio, Giudizio::Bene);
        assert_eq!(di(&[modulo(8192, 2666, 2666, "CMK16GX4M2B3600C18"), modulo(8192, 2666, 2666, "DEF")]).unwrap().giudizio, Giudizio::Bene);
        // il campo largo delle memorie velocissime
        assert_eq!(moduli(&tabelle(&[modulo(1, 0xFFFF, 0xFFFF, "")]))[0].adesso, 70_000);
        // tabelle rotte o troncate
        for n in 0..120 {
            let intere = tabelle(&[modulo(8192, 3600, 2133, "ABC")]);
            moduli(&intere[..n.min(intere.len())]);
        }
        assert!(moduli(&[17, 0, 0, 0]).is_empty() && moduli(&[17]).is_empty());
        assert_eq!((dalla_sigla("F4-3200C16-8GVK"), dalla_sigla("KF552C40-16"), dalla_sigla("99999")), (Some(3200), None, None));
        // numeri che non sono velocita'
        for (sigla, vera) in [("99U5428-018.A00LF", None), ("RMSA3260ME78HAF-2666", Some(2666)), ("CT8G4DFS8266", None)] {
            assert_eq!(dalla_sigla(sigla), vera, "{sigla}");
        }
    }

    #[test]
    fn le_righe_di_windows() {
        let p = Prova::nuova();
        p.sistema(Sistema::Windows);
        // niente si legge: resta la riga delle protezioni, che lo dice
        let r = leggi();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].giudizio, r[0].valore.matches("non si sa").count()), (Giudizio::Bene, 3));
        let reg = Arc::new(Finto::default());
        let classe = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        reg.testi(Ramo::Macchina, &format!(r"{classe}\0000"), &[("DriverDesc", "Scheda A"), ("DriverDate", "1-15-2020")]);
        reg.testi(Ramo::Macchina, &format!(r"{classe}\0001"), &[("DriverDesc", "Scheda tolta"), ("DriverDate", "1-15-2010")]);
        reg.testi(Ramo::Macchina, &format!(r"{classe}\0002"), &[("DriverDesc", "Scheda B"), ("DriverDate", &chrono::Local::now().format("%m-%d-%Y").to_string())]);
        reg.metti(Ramo::Macchina, r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled", Dato::Numero(0));
        let come: Arc<dyn Registro> = reg;
        p.innesta("giochi.registro", come);
        let scheda = |n: &str, h| Scheda { nome: n.into(), pianificazione: h };
        p.innesta(
            "giochi.grezzo",
            Grezzo { schede: vec![scheda("Scheda A", Some((true, false))), scheda("Scheda B", Some((true, true))), scheda("Scheda C", None)], hvci: Some(true), tpm: Some(2), ..Grezzo::default() },
        );
        let r = leggi();
        let giudizi: Vec<(&str, Giudizio)> = r.iter().map(|r| (r.cosa, r.giudizio)).collect();
        assert_eq!(
            giudizi,
            [
                ("Driver video", Giudizio::Nota),
                ("Driver video", Giudizio::Bene),
                ("Pianificazione GPU con accelerazione hardware", Giudizio::Nota),
                ("Pianificazione GPU con accelerazione hardware", Giudizio::Bene),
                ("Protezioni del computer", Giudizio::Nota),
            ]
        );
        assert!(r[0].valore.contains("15/01/2020"), "{}", r[0].valore);
        assert!(r[4].valore.contains("Secure Boot: no, TPM 2.0: sì"), "{}", r[4].valore);
    }

    #[test]
    fn linux_e_mac() {
        let p = Prova::nuova();
        p.sistema(Sistema::Mac);
        assert_eq!(leggi().len(), 1);
        p.file("cpu/policy0/scaling_governor", "powersave\n");
        p.file("cpu/policy0/scaling_driver", "acpi-cpufreq\n");
        assert_eq!(linux(&p.d.join("cpu"))[1].giudizio, Giudizio::Avviso);
        p.file("cpu/policy0/scaling_driver", "amd-pstate-epp\n");
        assert_eq!(linux(&p.d.join("cpu"))[1].giudizio, Giudizio::Bene);
        assert_eq!(linux(&p.d.join("niente")).len(), 1);
    }

    /// Sul computer vero, sola lettura e a mano.
    #[cfg(windows)]
    #[test]
    #[ignore = "legge il computer vero"]
    #[allow(clippy::print_stdout)]
    fn su_questo_computer() {
        let g = vero::leggi();
        println!("moduli {:?}\nschede {:?}\nhvci {:?} tpm {:?}", moduli(&g.smbios), g.schede, g.hvci, g.tpm);
    }
}
