// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le poche impostazioni di Windows che contano per i giochi e che si possono cambiare senza permessi di
//! amministratore: le stesse del pannello Impostazioni. Prima di scrivere si segna com'era
//! (`giochi_impostazioni.json` nella cartella dei dati) e si puo' sempre tornare indietro; quello che nel
//! frattempo ha cambiato qualcun altro non si tocca. Niente sicurezza spenta, niente servizi, niente
//! timer del sistema, niente priorita' dei giochi: fanno danni o non servono.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::registro::{Dato, Ramo, registro, testo};
use crate::base::{Errore, Esito};
use crate::lingua::segna;
use crate::{ambiente, condiviso, t, tf};

pub const BILANCIATO: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const RISPARMIO: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const PRESTAZIONI: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruttore {
    ModalitaGioco,
    Registrazione,
    Finestra,
    /// acceso = il piano energetico non e' «Risparmio»
    Piano,
}

/// Dove sta un valore.
#[derive(Clone, Copy)]
enum Posto {
    /// un numero nel registro dell'utente
    Numero(&'static str, &'static str),
    /// una voce dentro l'elenco `nome=valore;` di DirectX: le altre restano come sono
    DirectX(&'static str),
    Piano,
}

const DIRECTX: (&str, &str) = (r"Software\Microsoft\DirectX\UserGpuPreferences", "DirectXUserGlobalSettings");

impl Posto {
    fn nome(self) -> &'static str {
        match self {
            Posto::Numero(_, n) | Posto::DirectX(n) => n,
            Posto::Piano => "PowerScheme",
        }
    }

    /// Il suo nome fra i ricordi, su questo computer ([`impronta`]).
    fn chiave(self, qui: &str) -> String {
        format!("{qui}/{}", self.nome())
    }

    fn leggi(self) -> io::Result<Option<String>> {
        match self {
            Posto::Numero(chiave, nome) => match registro().leggi(Ramo::Utente, chiave, nome)? {
                Some(Dato::Numero(n)) => Ok(Some(n.to_string())),
                None => Ok(None),
                Some(Dato::Testo(_)) => Err(io::Error::from(io::ErrorKind::InvalidData)),
            },
            Posto::DirectX(nome) => Ok(directx()?.unwrap_or_default().into_iter().find(|(k, _)| k == nome).map(|(_, v)| v)),
            Posto::Piano => piano::leggi().map(Some),
        }
    }

    fn scrivi(self, valore: Option<&str>) -> io::Result<()> {
        match self {
            Posto::Numero(chiave, nome) => {
                let n = valore.map(|v| v.parse().map(Dato::Numero)).transpose().map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
                registro().scrivi(chiave, nome, n.as_ref())
            }
            Posto::DirectX(nome) => {
                let mut voci = directx()?.unwrap_or_default();
                match (voci.iter().position(|(k, _)| k == nome), valore) {
                    (Some(i), Some(v)) => voci[i].1 = v.to_string(),
                    (Some(i), None) => {
                        voci.remove(i);
                    }
                    (None, Some(v)) => voci.push((nome.to_string(), v.to_string())),
                    (None, None) => return Ok(()),
                }
                let riga: String = voci.iter().map(|(k, v)| if v.is_empty() { format!("{k};") } else { format!("{k}={v};") }).collect();
                registro().scrivi(DIRECTX.0, DIRECTX.1, (!riga.is_empty()).then_some(Dato::Testo(riga)).as_ref())
            }
            Posto::Piano => piano::metti(valore.unwrap_or(BILANCIATO)),
        }
    }
}

/// Le voci dell'elenco di DirectX, nell'ordine in cui sono scritte.
fn directx() -> io::Result<Option<Vec<(String, String)>>> {
    match registro().leggi(Ramo::Utente, DIRECTX.0, DIRECTX.1)? {
        None => Ok(None),
        Some(Dato::Numero(_)) => Err(io::Error::from(io::ErrorKind::InvalidData)),
        Some(Dato::Testo(s)) => {
            let coppia = |v: &str| v.split_once('=').map_or((v.to_string(), String::new()), |(k, x)| (k.to_string(), x.to_string()));
            Ok(Some(s.split(';').map(str::trim).filter(|v| !v.is_empty()).map(coppia).collect()))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stato {
    /// `None` = mai impostata: decide Windows
    pub acceso: Option<bool>,
    /// l'ha cambiata Master Organizer, ed e' ancora cosi': si puo' rimettere com'era
    pub nostra: bool,
}

impl Interruttore {
    pub const TUTTI: [Interruttore; 4] = [Interruttore::ModalitaGioco, Interruttore::Registrazione, Interruttore::Finestra, Interruttore::Piano];

    pub fn nome(self) -> &'static str {
        match self {
            Interruttore::ModalitaGioco => segna("Modalità gioco di Windows"),
            Interruttore::Registrazione => segna("Registrazione della Barra giochi"),
            Interruttore::Finestra => segna("Ottimizzazioni per i giochi in finestra"),
            Interruttore::Piano => segna("Piano energetico"),
        }
    }

    pub fn spiega(self) -> &'static str {
        match self {
            Interruttore::ModalitaGioco => segna(
                "Mentre giochi Windows dà la precedenza al gioco e rimanda gli aggiornamenti. Conviene accesa, soprattutto se tieni altri programmi aperti.",
            ),
            Interruttore::Registrazione => segna(
                "Se non registri mai video con la Barra giochi puoi spegnerla: può costare qualcosa mentre giochi. Da spenta non funzionano più le clip e le catture della Barra giochi.",
            ),
            Interruttore::Finestra => segna(
                "Per i giochi DirectX 10 e 11 in finestra o senza bordi: meno ritardo fra il comando e l'immagine. Conviene accesa; vale dal prossimo avvio del gioco.",
            ),
            Interruttore::Piano => segna(
                "Col piano «Risparmio energia» il processore va piano anche nei giochi. «Bilanciato» basta: i piani più spinti di solito consumano e scaldano senza dare di più. Qui si guarda solo il piano: la modalità di alimentazione e l'interruttore «Risparmio energia» stanno in Impostazioni, Sistema, Alimentazione, e se accesi frenano lo stesso.",
            ),
        }
    }

    /// Come conviene averla. `None` = dipende da come si usa il computer.
    pub fn consigliato(self) -> Option<bool> {
        (self != Interruttore::Registrazione).then_some(true)
    }

    fn posti(self) -> &'static [Posto] {
        match self {
            Interruttore::ModalitaGioco => &[Posto::Numero(r"Software\Microsoft\GameBar", "AutoGameModeEnabled")],
            Interruttore::Registrazione => &[
                Posto::Numero(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled"),
                Posto::Numero(r"System\GameConfigStore", "GameDVR_Enabled"),
            ],
            Interruttore::Finestra => &[Posto::DirectX("SwapEffectUpgradeEnable")],
            Interruttore::Piano => &[Posto::Piano],
        }
    }

    /// Il valore da scrivere per averla cosi'.
    fn valore(self, acceso: bool) -> &'static str {
        match (self, acceso) {
            (Interruttore::Piano, true) => BILANCIATO,
            (Interruttore::Piano, false) => RISPARMIO,
            (_, true) => "1",
            (_, false) => "0",
        }
    }

    fn acceso(self, valori: &[Option<String>]) -> Option<bool> {
        match self {
            Interruttore::Piano => valori.first().and_then(Option::as_deref).map(|g| g != RISPARMIO),
            // di fabbrica e' accesa, e il valore non c'e'
            Interruttore::ModalitaGioco => Some(valori.iter().flatten().all(|v| v != "0")),
            _ if valori.iter().flatten().any(|v| v == "0") => Some(false),
            _ => valori.iter().any(Option::is_some).then_some(true),
        }
    }

    /// Questo Windows ce l'ha?
    fn c_e(self) -> bool {
        ambiente::windows() && (self != Interruttore::Finestra || windows_11())
    }
}

fn windows_11() -> bool {
    let k = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    testo(&*registro(), Ramo::Macchina, k, "CurrentBuildNumber").and_then(|b| b.parse::<u32>().ok()).is_some_and(|b| b >= 22_000)
}

/// Com'era un valore prima che lo cambiasse Master Organizer, e come l'ha messo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ricordo {
    prima: Option<String>,
    messo: String,
}

type Ricordi = BTreeMap<String, Ricordo>;

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_impostazioni.json")
}

/// Di quale computer e di quale utente e' un ricordo: la versione portatile viaggia da un PC all'altro coi suoi
/// dati, e il «com'era» di uno non e' quello dell'altro. Un'impronta, non i nomi.
fn impronta() -> String {
    let computer = testo(&*registro(), Ramo::Macchina, r"SOFTWARE\Microsoft\Cryptography", "MachineGuid");
    let nome = |v: &str| ambiente::variabile_piena(v).unwrap_or_default();
    let chi = format!("{}\n{}\n{}", computer.unwrap_or_else(|| nome("COMPUTERNAME")), nome("USERDOMAIN"), nome("USERNAME"));
    Sha256::digest(chi).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Un file rotto e' un errore: senza sapere com'era non si cambia niente.
fn ricordi() -> Esito<Ricordi> {
    match std::fs::read_to_string(file()) {
        Ok(s) => serde_json::from_str(&s).map_err(|e| Errore::valore(tf("{0} non si legge: {1}", &[&file().display(), &e]))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Ricordi::new()),
        Err(e) => Err(e.into()),
    }
}

fn salva(r: &Ricordi) -> Esito<()> {
    let testo = serde_json::to_string_pretty(r).map_err(|e| Errore::valore(e.to_string()))?;
    Ok(condiviso::scrivi(&file(), &testo)?)
}

/// `None` = questo Windows non ce l'ha, o il valore non si legge.
pub fn stato(i: Interruttore) -> Option<Stato> {
    if !i.c_e() {
        return None;
    }
    let valori: Vec<Option<String>> = i.posti().iter().map(|p| p.leggi()).collect::<io::Result<_>>().ok()?;
    let (ricordi, qui) = (ricordi().unwrap_or_default(), impronta());
    let nostra = i.posti().iter().zip(&valori).any(|(p, v)| ricordi.get(&p.chiave(&qui)).is_some_and(|r| v.as_ref() == Some(&r.messo)));
    Some(Stato { acceso: i.acceso(&valori), nostra })
}

/// Il nome del piano energetico di adesso.
pub fn nome_piano() -> Option<String> {
    Some(match piano::leggi().ok()?.as_str() {
        BILANCIATO => t("Bilanciato"),
        RISPARMIO => t("Risparmio energia"),
        PRESTAZIONI => t("Prestazioni elevate"),
        _ => t("un piano personale"),
    })
}

/// Scrive e rilegge: Windows (o un antivirus) puo' dire di si' e non cambiare niente.
fn metti(p: Posto, valore: Option<&str>) -> io::Result<()> {
    p.scrivi(valore)?;
    if p.leggi()?.as_deref() == valore { Ok(()) } else { Err(io::Error::other(t("Windows non ha tenuto il cambio"))) }
}

/// Mette questi valori, o nessuno: se uno non riesce, gli altri tornano come prima.
fn metti_tutti(cambi: &[(Posto, Option<String>, Option<String>)]) -> io::Result<()> {
    for (n, (p, _, dopo)) in cambi.iter().enumerate() {
        if let Err(e) = metti(*p, dopo.as_deref()) {
            for (p, prima, _) in &cambi[..=n] {
                // si rimette quello che si puo': l'errore da dire e' il primo
                let _ = p.scrivi(prima.as_deref());
            }
            return Err(e);
        }
    }
    Ok(())
}

pub fn imposta(i: Interruttore, acceso: bool) -> Esito<()> {
    if !i.c_e() {
        return Err(Errore::valore(t("Questo Windows non ha questa impostazione.")));
    }
    condiviso::sotto_lucchetto(&file(), || {
        let (vecchi, qui) = (ricordi()?, impronta());
        let mut nuovi = vecchi.clone();
        let mut cambi = Vec::new();
        let voluto = i.valore(acceso).to_string();
        for p in i.posti() {
            let adesso = p.leggi()?;
            if adesso.as_ref() == Some(&voluto) {
                continue;
            }
            // cambiata due volte da qui: com'era davvero e' quella della prima
            let chiave = p.chiave(&qui);
            let prima = match vecchi.get(&chiave) {
                Some(r) if adesso.as_ref() == Some(&r.messo) => r.prima.clone(),
                _ => adesso.clone(),
            };
            if prima.as_ref() == Some(&voluto) {
                nuovi.remove(&chiave);
            } else {
                nuovi.insert(chiave, Ricordo { prima, messo: voluto.clone() });
            }
            cambi.push((*p, adesso, Some(voluto.clone())));
        }
        if cambi.is_empty() {
            return Ok(());
        }
        // prima si segna com'era, poi si cambia: cadendo a meta' si sa ancora tornare indietro
        let mut insieme = vecchi.clone();
        insieme.extend(nuovi.clone());
        salva(&insieme)?;
        let esito = metti_tutti(&cambi);
        salva(if esito.is_ok() { &nuovi } else { &vecchi })?;
        Ok(esito?)
    })?
}

/// Rimette com'era cio' che ha cambiato [`imposta`]. Un valore cambiato da qualcun altro resta.
pub fn rimetti(i: Interruttore) -> Esito<()> {
    condiviso::sotto_lucchetto(&file(), || {
        let (mut ricordi, qui) = (ricordi()?, impronta());
        let mut cambi = Vec::new();
        for p in i.posti() {
            if let Some(r) = ricordi.remove(&p.chiave(&qui)) {
                let adesso = p.leggi()?;
                if adesso.as_ref() == Some(&r.messo) {
                    cambi.push((*p, adesso, r.prima));
                }
            }
        }
        metti_tutti(&cambi)?;
        salva(&ricordi)
    })?
}

/// Il piano energetico attivo, col suo codice. Nei collaudi e' finto (innesto `giochi.piano`).
mod piano {
    use std::io;

    #[cfg(any(test, feature = "prova"))]
    pub fn leggi() -> io::Result<String> {
        let finto = crate::innesto!("giochi.piano", super::PianoFinto).ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))?;
        Ok(finto.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    }

    #[cfg(any(test, feature = "prova"))]
    pub fn metti(codice: &str) -> io::Result<()> {
        let finto = crate::innesto!("giochi.piano", super::PianoFinto).ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))?;
        *finto.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = codice.to_string();
        Ok(())
    }

    #[cfg(all(windows, not(any(test, feature = "prova"))))]
    pub fn leggi() -> io::Result<String> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::System::Power::PowerGetActiveScheme;
        let mut g = std::ptr::null_mut();
        // SAFETY: Windows scrive in `g` l'indirizzo di un GUID che poi va liberato
        let esito = unsafe { PowerGetActiveScheme(std::ptr::null_mut(), &mut g) };
        if esito != 0 || g.is_null() {
            return Err(io::Error::from_raw_os_error(esito.cast_signed()));
        }
        // SAFETY: `g` punta a un GUID valido, letto prima di liberarlo e liberato una volta
        let v = unsafe {
            let v = *g;
            LocalFree(g.cast());
            v
        };
        let c = v.data4;
        Ok(format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            v.data1, v.data2, v.data3, c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]
        ))
    }

    #[cfg(all(windows, not(any(test, feature = "prova"))))]
    pub fn metti(codice: &str) -> io::Result<()> {
        use windows_sys::Win32::System::Power::PowerSetActiveScheme;
        let cifre: String = codice.chars().filter(|c| *c != '-').collect();
        let numero = u128::from_str_radix(&cifre, 16).ok().filter(|_| cifre.len() == 32).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let g = windows_sys::core::GUID::from_u128(numero);
        // SAFETY: `g` vive fino alla fine della chiamata
        let esito = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &g) };
        if esito == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(esito.cast_signed())) }
    }

    #[cfg(all(not(windows), not(any(test, feature = "prova"))))]
    pub fn leggi() -> io::Result<String> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    #[cfg(all(not(windows), not(any(test, feature = "prova"))))]
    pub fn metti(_codice: &str) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Il piano energetico finto dei collaudi.
#[cfg(any(test, feature = "prova"))]
pub type PianoFinto = std::sync::Arc<std::sync::Mutex<String>>;

#[cfg(test)]
mod prove {
    use std::sync::{Arc, Mutex};

    use super::super::registro::{Finto, Registro};
    use super::*;
    use crate::ambiente::Sistema;
    use crate::prova::Prova;

    fn finto(p: &Prova, build: &str) -> Arc<Finto> {
        p.sistema(Sistema::Windows);
        let reg = Arc::new(Finto::default());
        reg.testi(Ramo::Macchina, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", &[("CurrentBuildNumber", build)]);
        let come: Arc<dyn Registro> = reg.clone();
        p.innesta("giochi.registro", come);
        reg
    }

    fn acceso(i: Interruttore) -> Option<bool> {
        stato(i).unwrap().acceso
    }

    #[test]
    fn si_cambia_e_si_torna_esattamente_come_prima() {
        let p = Prova::nuova();
        let reg = finto(&p, "26100");
        // mai toccata: accesa di fabbrica, e il valore non c'e'
        assert_eq!(stato(Interruttore::ModalitaGioco), Some(Stato { acceso: Some(true), nostra: false }));
        imposta(Interruttore::ModalitaGioco, false).unwrap();
        assert_eq!(stato(Interruttore::ModalitaGioco), Some(Stato { acceso: Some(false), nostra: true }));
        // cambiata due volte: com'era resta quella di prima della prima
        imposta(Interruttore::ModalitaGioco, true).unwrap();
        assert_eq!(reg.utente().len(), 1);
        rimetti(Interruttore::ModalitaGioco).unwrap();
        assert!(reg.utente().is_empty(), "il valore non c'era: si toglie");
        assert!(!stato(Interruttore::ModalitaGioco).unwrap().nostra);
        // due valori insieme, uno c'era e uno no
        reg.metti(Ramo::Utente, r"System\GameConfigStore", "GameDVR_Enabled", Dato::Numero(1));
        let prima = reg.utente();
        assert_eq!(acceso(Interruttore::Registrazione), Some(true));
        imposta(Interruttore::Registrazione, false).unwrap();
        assert_eq!(acceso(Interruttore::Registrazione), Some(false));
        rimetti(Interruttore::Registrazione).unwrap();
        assert_eq!(reg.utente(), prima);
        // rimesso a mano com'era: niente piu' da rimettere
        imposta(Interruttore::Registrazione, false).unwrap();
        imposta(Interruttore::Registrazione, true).unwrap();
        rimetti(Interruttore::Registrazione).unwrap();
        assert_eq!(reg.utente(), prima);
    }

    #[test]
    fn dell_elenco_di_directx_si_cambia_solo_la_propria_voce() {
        let p = Prova::nuova();
        let reg = finto(&p, "22631");
        let scritto = || testo(&*registro(), Ramo::Utente, DIRECTX.0, DIRECTX.1);
        assert_eq!(acceso(Interruttore::Finestra), None, "mai impostata: decide Windows");
        imposta(Interruttore::Finestra, true).unwrap();
        assert_eq!(scritto().as_deref(), Some("SwapEffectUpgradeEnable=1;"));
        rimetti(Interruttore::Finestra).unwrap();
        assert_eq!(scritto(), None);
        let iniziale = "VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;Strana;AutoHDREnable=1;";
        reg.testi(Ramo::Utente, DIRECTX.0, &[(DIRECTX.1, iniziale)]);
        imposta(Interruttore::Finestra, true).unwrap();
        assert_eq!(scritto().unwrap(), iniziale.replace("Enable=0;Strana", "Enable=1;Strana"));
        // nel frattempo Windows cambia un'altra voce: tornando indietro resta
        reg.testi(Ramo::Utente, DIRECTX.0, &[(DIRECTX.1, "SwapEffectUpgradeEnable=1;AutoHDREnable=0;")]);
        rimetti(Interruttore::Finestra).unwrap();
        assert_eq!(scritto().as_deref(), Some("SwapEffectUpgradeEnable=0;AutoHDREnable=0;"));
        // Windows 10 non ce l'ha
        reg.testi(Ramo::Macchina, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", &[("CurrentBuildNumber", "19045")]);
        assert_eq!(stato(Interruttore::Finestra), None);
        assert!(imposta(Interruttore::Finestra, true).is_err());
    }

    /// La versione portatile porta i ricordi con se': quelli di un altro computer non valgono qui, e restano.
    #[test]
    fn i_ricordi_di_un_altro_computer_non_si_usano() {
        let p = Prova::nuova();
        let reg = finto(&p, "26100");
        let computer = |quale: &str| reg.testi(Ramo::Macchina, r"SOFTWARE\Microsoft\Cryptography", &[("MachineGuid", quale)]);
        let nostra = || stato(Interruttore::ModalitaGioco).unwrap().nostra;
        computer("uno");
        imposta(Interruttore::ModalitaGioco, false).unwrap();
        assert!(nostra());
        computer("due");
        assert!(!nostra(), "su questo computer non l'ha cambiata Master Organizer");
        rimetti(Interruttore::ModalitaGioco).unwrap();
        assert_eq!(acceso(Interruttore::ModalitaGioco), Some(false), "resta com'e'");
        computer("uno");
        assert!(nostra());
        rimetti(Interruttore::ModalitaGioco).unwrap();
        assert!(reg.utente().is_empty());
        assert!(!std::fs::read_to_string(file()).unwrap().contains("uno"));
    }

    #[test]
    fn cio_che_ha_cambiato_un_altro_non_si_tocca() {
        let p = Prova::nuova();
        let reg = finto(&p, "26100");
        reg.metti(Ramo::Utente, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", Dato::Numero(1));
        imposta(Interruttore::ModalitaGioco, false).unwrap();
        // dalle Impostazioni di Windows
        reg.metti(Ramo::Utente, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", Dato::Numero(2));
        assert!(!stato(Interruttore::ModalitaGioco).unwrap().nostra);
        rimetti(Interruttore::ModalitaGioco).unwrap();
        assert_eq!(reg.utente()[0].2, Dato::Numero(2));
    }

    #[test]
    fn se_una_scrittura_non_riesce_resta_tutto_com_era() {
        let p = Prova::nuova();
        let reg = finto(&p, "26100");
        reg.metti(Ramo::Utente, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", Dato::Numero(1));
        let prima = reg.utente();
        reg.rifiuta("GameDVR_Enabled");
        assert!(imposta(Interruttore::Registrazione, false).is_err());
        assert_eq!(reg.utente(), prima);
        assert!(!stato(Interruttore::Registrazione).unwrap().nostra);
        // il file con com'era e' rotto: non si cambia niente
        std::fs::write(file(), "{ rotto").unwrap();
        reg.rifiuta("");
        assert!(imposta(Interruttore::Registrazione, false).is_err());
        assert_eq!(reg.utente(), prima);
        // un valore di un altro tipo non si sovrascrive
        reg.testi(Ramo::Utente, r"Software\Microsoft\GameBar", &[("AutoGameModeEnabled", "testo")]);
        assert_eq!(stato(Interruttore::ModalitaGioco), None);
        assert!(imposta(Interruttore::ModalitaGioco, false).is_err());
    }

    #[test]
    fn il_piano_energetico() {
        let p = Prova::nuova();
        finto(&p, "26100");
        assert_eq!(stato(Interruttore::Piano), None, "senza innesto quello vero non si legge");
        let piano: PianoFinto = Arc::new(Mutex::new(RISPARMIO.into()));
        p.innesta("giochi.piano", piano.clone());
        assert_eq!((acceso(Interruttore::Piano), nome_piano().as_deref()), (Some(false), Some("Risparmio energia")));
        imposta(Interruttore::Piano, true).unwrap();
        assert_eq!(*piano.lock().unwrap(), BILANCIATO);
        rimetti(Interruttore::Piano).unwrap();
        assert_eq!(*piano.lock().unwrap(), RISPARMIO);
        *piano.lock().unwrap() = "11111111-2222-3333-4444-555555555555".into();
        assert_eq!((acceso(Interruttore::Piano), nome_piano().as_deref()), (Some(true), Some("un piano personale")));
    }

    #[test]
    fn fuori_da_windows_non_c_e_niente() {
        let p = Prova::nuova();
        p.sistema(Sistema::Linux);
        for i in Interruttore::TUTTI {
            assert_eq!(stato(i), None);
            assert!(imposta(i, true).is_err());
        }
    }
}
