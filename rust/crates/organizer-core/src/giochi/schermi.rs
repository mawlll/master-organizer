// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quante volte al secondo si aggiorna ogni schermo (Hz): uno da 144 lasciato a 60 e' il difetto piu'
//! comune, e non si vede. Il cambio e' una prova: se non si conferma, torna da solo com'era.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::base::{Errore, Esito};
use crate::t;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schermo {
    /// il nome per Windows (`\\.\DISPLAY1`)
    pub id: String,
    pub nome: String,
    pub largo: u32,
    pub alto: u32,
    pub hz: u32,
    /// quelli che si possono scegliere senza cambiare altro, dal piu' alto
    pub possibili: Vec<u32>,
}

impl Schermo {
    /// Il massimo, se e' piu' alto di adesso. 59 e 60, 143 e 144 sono la stessa cosa scritta in due modi.
    pub fn meglio(&self) -> Option<u32> {
        self.possibili.first().copied().filter(|m| *m > self.hz + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Come {
    /// finche' non si conferma: al prossimo accesso Windows rimette quello di prima
    Prova,
    PerSempre,
}

/// Gli schermi: quelli di Windows, o finti nei collaudi (innesto `giochi.schermi`).
pub trait Schermi: Send + Sync {
    fn elenco(&self) -> Vec<Schermo>;
    fn metti(&self, id: &str, hz: u32, come: Come) -> Esito<()>;
}

/// Nessuno schermo: fuori da Windows, e nei collaudi senza innesto.
#[cfg_attr(all(windows, not(any(test, feature = "prova"))), allow(dead_code))]
struct Nessuno;

impl Schermi for Nessuno {
    fn elenco(&self) -> Vec<Schermo> {
        Vec::new()
    }

    fn metti(&self, _id: &str, _hz: u32, _come: Come) -> Esito<()> {
        Err(Errore::valore(t("solo su Windows")))
    }
}

fn schermi() -> Arc<dyn Schermi> {
    if let Some(finti) = crate::innesto!("giochi.schermi", Arc<dyn Schermi>) {
        return finti;
    }
    #[cfg(all(windows, not(any(test, feature = "prova"))))]
    return Arc::new(windows::Veri);
    #[cfg(not(all(windows, not(any(test, feature = "prova")))))]
    Arc::new(Nessuno)
}

pub fn elenco() -> Vec<Schermo> {
    schermi().elenco()
}

/// Un cambio in prova. Se si butta via senza [`Cambio::tieni`], lo schermo torna com'era.
#[derive(Debug)]
pub struct Cambio {
    pub schermo: Schermo,
    pub hz: u32,
    aperto: bool,
}

impl Cambio {
    pub fn prova(schermo: &Schermo, hz: u32) -> Esito<Cambio> {
        // com'era vuol dire adesso, non quando si e' fatto l'elenco: puo' averla cambiata Windows (corrente staccata)
        let schermo = elenco().into_iter().find(|s| s.id == schermo.id).ok_or_else(|| Errore::valore(t("Lo schermo non risponde.")))?;
        if !schermo.possibili.contains(&hz) {
            return Err(Errore::valore(t("Questo schermo non ha questa frequenza.")));
        }
        schermi().metti(&schermo.id, hz, Come::Prova)?;
        Ok(Cambio { schermo, hz, aperto: true })
    }

    pub fn tieni(mut self) -> Esito<()> {
        let esito = schermi().metti(&self.schermo.id, self.hz, Come::PerSempre);
        // non riuscito: buttando via `self` torna com'era
        self.aperto = esito.is_err();
        esito
    }

    pub fn annulla(mut self) -> Esito<()> {
        self.aperto = false;
        let indietro = || schermi().metti(&self.schermo.id, self.schermo.hz, Come::Prova);
        indietro().or_else(|_| indietro())
    }
}

impl Drop for Cambio {
    fn drop(&mut self) {
        if self.aperto {
            let _ = schermi().metti(&self.schermo.id, self.schermo.hz, Come::Prova);
        }
    }
}

/// Un cambio che torna indietro da solo allo scadere del tempo, anche se la finestra non si vede o non
/// risponde: il conto lo tiene un filo a parte. Buttandolo via torna indietro subito.
pub struct InProva {
    dentro: Arc<(Mutex<Dentro>, Condvar)>,
    pub schermo: Schermo,
    pub hz: u32,
    scade: Instant,
}

struct Dentro {
    /// finche' nessuno ha risposto
    cambio: Option<Cambio>,
    /// com'e' andato il ritorno da solo
    ritorno: Result<(), String>,
}

impl InProva {
    /// `sveglia` si chiama quando il tempo e' scaduto e si e' provato a rimettere lo schermo com'era; se si
    /// risponde prima si butta via. Quello che ha dentro vive quanto la prova.
    pub fn avvia(cambio: Cambio, attesa: Duration, sveglia: impl FnOnce() + Send + 'static) -> InProva {
        let (schermo, hz, scade) = (cambio.schermo.clone(), cambio.hz, Instant::now() + attesa);
        let dentro = Arc::new((Mutex::new(Dentro { cambio: Some(cambio), ritorno: Ok(()) }), Condvar::new()));
        let suo = Arc::clone(&dentro);
        std::thread::spawn(move || {
            let (posto, campana) = &*suo;
            let dentro = posto.lock().unwrap_or_else(PoisonError::into_inner);
            let (mut dentro, _) = campana.wait_timeout_while(dentro, attesa, |d| d.cambio.is_some()).unwrap_or_else(PoisonError::into_inner);
            // ancora li': nessuno ha risposto. Il lucchetto resta chiuso finche' lo schermo non e' tornato, un paio
            // di secondi: la finestra non lo aspetta ([`InProva::finita`]), la chiusura del programma si'
            if let Some(c) = dentro.cambio.take() {
                dentro.ritorno = c.annulla().map_err(|e| e.to_string());
                drop(dentro);
                sveglia();
            }
        });
        InProva { dentro, schermo, hz, scade }
    }

    /// `None` = lo schermo sta tornando com'era proprio adesso.
    fn guarda(&self) -> Option<MutexGuard<'_, Dentro>> {
        match self.dentro.0.try_lock() {
            Ok(d) => Some(d),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    pub fn resta(&self) -> Duration {
        self.scade.saturating_duration_since(Instant::now())
    }

    /// Il tempo e' scaduto: se lo schermo e' tornato com'era, o perche' no. `None` = la prova e' ancora in corso.
    pub fn finita(&self) -> Option<Result<(), String>> {
        self.guarda().filter(|d| d.cambio.is_none()).map(|d| d.ritorno.clone())
    }

    /// `None` = troppo tardi: e' gia' tornato com'era, o lo sta facendo.
    pub fn risposta(&self) -> Option<Cambio> {
        let c = self.guarda()?.cambio.take();
        self.dentro.1.notify_all();
        c
    }
}

impl Drop for InProva {
    fn drop(&mut self) {
        let c = self.dentro.0.lock().unwrap_or_else(PoisonError::into_inner).cambio.take();
        self.dentro.1.notify_all();
        drop(c);
    }
}

#[cfg(windows)]
#[cfg_attr(any(test, feature = "prova"), allow(dead_code))]
mod windows {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Graphics::Gdi::{
        CDS_TEST, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
        DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, DM_BITSPERPEL, DM_DISPLAYFREQUENCY, DM_INTERLACED, DM_PELSHEIGHT, DM_PELSWIDTH,
        ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
    };

    use super::{Come, Schermi, Schermo};
    use crate::base::{Errore, Esito};
    use crate::{t, tf};

    pub struct Veri;

    fn largo(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn testo(v: &[u16]) -> String {
        String::from_utf16_lossy(v.split(|c| *c == 0).next().unwrap_or_default()).trim().to_string()
    }

    /// La scheda numero `n`, o con `di` lo schermo numero `n` attaccato a quella scheda.
    fn dispositivo(di: Option<&str>, n: u32) -> Option<DISPLAY_DEVICEW> {
        let di = di.map(largo);
        // SAFETY: struttura di soli numeri: tutta a zero e' valida
        let mut d: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        // SAFETY: il nome e' chiuso da zero (o nullo) e vive fino a fine chiamata; `d` dice quanto e' grande
        (unsafe { EnumDisplayDevicesW(di.as_ref().map_or(null(), |v| v.as_ptr()), n, &mut d, 0) } != 0).then_some(d)
    }

    /// Il modo numero `n` di uno schermo.
    fn modo(id: &[u16], n: u32) -> Option<DEVMODEW> {
        let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY: `id` e' chiuso da zero; `m` dice quanto e' grande e non ha dati in coda
        (unsafe { EnumDisplaySettingsW(id.as_ptr(), n, &mut m) } != 0).then_some(m)
    }

    /// Verso e interlacciamento: due modi con questi diversi non sono lo stesso a frequenza diversa.
    fn altro(m: &DEVMODEW) -> (u32, u32) {
        // SAFETY: per uno schermo valgono questi campi delle due unioni, che sono comunque soli numeri
        unsafe { (m.Anonymous1.Anonymous2.dmDisplayOrientation, m.Anonymous2.dmDisplayFlags & DM_INTERLACED) }
    }

    impl Schermi for Veri {
        fn elenco(&self) -> Vec<Schermo> {
            let mut out = Vec::new();
            for d in (0..64).map_while(|n| dispositivo(None, n)) {
                if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 || d.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
                    continue;
                }
                let id = testo(&d.DeviceName);
                let di = largo(&id);
                // 0 e 1 vogliono dire «quello di fabbrica»: uno schermo finto, o un collegamento a distanza
                let Some(adesso) = modo(&di, ENUM_CURRENT_SETTINGS).filter(|m| m.dmDisplayFrequency > 1) else { continue };
                let mut possibili: Vec<u32> = (0..10_000)
                    .map_while(|n| modo(&di, n))
                    .filter(|m| {
                        (m.dmPelsWidth, m.dmPelsHeight, m.dmBitsPerPel, altro(m)) == (adesso.dmPelsWidth, adesso.dmPelsHeight, adesso.dmBitsPerPel, altro(&adesso))
                    })
                    .map(|m| m.dmDisplayFrequency)
                    .filter(|hz| *hz > 1)
                    .collect();
                possibili.sort_unstable_by(|a, b| b.cmp(a));
                possibili.dedup();
                out.push(Schermo {
                    nome: dispositivo(Some(&id), 0).map(|s| testo(&s.DeviceString)).unwrap_or_default(),
                    id,
                    largo: adesso.dmPelsWidth,
                    alto: adesso.dmPelsHeight,
                    hz: adesso.dmDisplayFrequency,
                    possibili,
                });
            }
            out
        }

        fn metti(&self, id: &str, hz: u32, come: Come) -> Esito<()> {
            let di = largo(id);
            let mut m = modo(&di, ENUM_CURRENT_SETTINGS).ok_or_else(|| Errore::valore(t("Lo schermo non risponde.")))?;
            m.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
            m.dmDisplayFrequency = hz;
            let per_davvero = if come == Come::PerSempre { CDS_UPDATEREGISTRY } else { 0 };
            for come in [CDS_TEST, per_davvero] {
                // SAFETY: `di` e' chiuso da zero, `m` e' il modo di adesso con la sola frequenza cambiata
                let esito = unsafe { ChangeDisplaySettingsExW(di.as_ptr(), &m, null_mut(), come, null()) };
                if esito != DISP_CHANGE_SUCCESSFUL {
                    return Err(Errore::valore(tf("Windows non accetta {0} Hz su questo schermo (codice {1}).", &[&hz, &esito])));
                }
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod prove {
        use super::*;

        /// Sul computer vero, sola lettura e a mano: nessun cambio.
        #[test]
        #[ignore = "legge gli schermi veri"]
        #[allow(clippy::print_stdout)]
        fn gli_schermi_di_questo_computer() {
            for s in Veri.elenco() {
                assert!(s.possibili.contains(&s.hz), "{s:?}");
                println!("{s:?} meglio {:?}", s.meglio());
            }
        }
    }
}

/// Schermi finti per i collaudi: ricordano ogni cambio.
#[cfg(any(test, feature = "prova"))]
#[derive(Default)]
pub struct Finti {
    pub schermi: std::sync::Mutex<Vec<Schermo>>,
    pub cambi: std::sync::Mutex<Vec<(String, u32, Come)>>,
    /// Windows non accetta questa frequenza
    pub rifiuta: std::sync::atomic::AtomicU32,
    /// quanti millisecondi resta nero lo schermo a ogni cambio
    pub lento: std::sync::atomic::AtomicU64,
}

#[cfg(any(test, feature = "prova"))]
impl Schermi for Finti {
    fn elenco(&self) -> Vec<Schermo> {
        self.schermi.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn metti(&self, id: &str, hz: u32, come: Come) -> Esito<()> {
        if self.rifiuta.load(std::sync::atomic::Ordering::SeqCst) == hz {
            return Err(Errore::valore("no"));
        }
        std::thread::sleep(Duration::from_millis(self.lento.load(std::sync::atomic::Ordering::SeqCst)));
        if let (Ok(mut schermi), Ok(mut cambi)) = (self.schermi.lock(), self.cambi.lock()) {
            schermi.iter_mut().filter(|s| s.id == id).for_each(|s| s.hz = hz);
            cambi.push((id.to_string(), hz, come));
        }
        Ok(())
    }
}

#[cfg(test)]
mod prove {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::prova::Prova;

    fn finti(p: &Prova) -> (Schermo, Arc<Finti>) {
        let uno = Schermo { id: "1".into(), hz: 60, possibili: vec![144, 120, 60, 59], ..Schermo::default() };
        let finti = Arc::new(Finti::default());
        finti.schermi.lock().unwrap().push(uno.clone());
        let come: Arc<dyn Schermi> = finti.clone();
        p.innesta("giochi.schermi", come);
        (uno, finti)
    }

    #[test]
    fn allo_scadere_del_tempo_torna_da_solo() {
        let p = Prova::nuova();
        let (uno, finti) = finti(&p);
        let hz = || elenco()[0].hz;
        let (manda, arriva) = std::sync::mpsc::channel();
        let prova = InProva::avvia(Cambio::prova(&uno, 144).unwrap(), Duration::from_millis(40), move || manda.send(()).unwrap());
        assert_eq!(prova.schermo.id, "1");
        arriva.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(prova.finita() == Some(Ok(())) && prova.risposta().is_none());
        assert_eq!(hz(), 60);
        // il ritorno non riesce: non si dice che e' tornato
        let (manda, arriva) = std::sync::mpsc::channel();
        let prova = InProva::avvia(Cambio::prova(&uno, 144).unwrap(), Duration::from_millis(40), move || manda.send(()).unwrap());
        finti.rifiuta.store(60, Ordering::SeqCst);
        arriva.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(prova.finita().unwrap().is_err() && hz() == 144);
        finti.rifiuta.store(0, Ordering::SeqCst);
        finti.metti("1", 60, Come::Prova).unwrap();
        // tenuto in tempo: il filo non tocca piu' niente, e non sveglia nessuno
        let (manda, arriva) = std::sync::mpsc::channel();
        let prova = InProva::avvia(Cambio::prova(&uno, 144).unwrap(), Duration::from_secs(60), move || manda.send(()).unwrap());
        assert!(prova.finita().is_none() && prova.resta() > Duration::from_secs(50));
        prova.risposta().unwrap().tieni().unwrap();
        assert!(arriva.recv_timeout(Duration::from_secs(10)).is_err());
        assert_eq!(hz(), 144);
        // chiuso il programma a meta': torna subito
        drop(InProva::avvia(Cambio::prova(&uno, 120).unwrap(), Duration::from_secs(60), || {}));
        assert_eq!(hz(), 144, "com'era prima della prova, non quando si e' letto l'elenco");
    }

    #[test]
    fn un_cambio_non_confermato_torna_indietro() {
        let p = Prova::nuova();
        assert!(elenco().is_empty(), "senza innesto niente schermi veri");
        let (uno, finti) = finti(&p);
        let hz = || elenco()[0].hz;
        assert_eq!(uno.meglio(), Some(144));
        assert_eq!(Schermo { hz: 143, ..uno.clone() }.meglio(), None, "143 e 144 sono lo stesso");
        assert!(Cambio::prova(&uno, 240).is_err());
        let c = Cambio::prova(&uno, 144).unwrap();
        assert_eq!(hz(), 144);
        drop(c);
        assert_eq!(hz(), 60);
        Cambio::prova(&uno, 144).unwrap().annulla().unwrap();
        assert_eq!(hz(), 60);
        Cambio::prova(&uno, 120).unwrap().tieni().unwrap();
        assert_eq!(hz(), 120);
        let cambi = finti.cambi.lock().unwrap().clone();
        assert_eq!(cambi.iter().filter(|c| c.2 == Come::PerSempre).count(), 1, "{cambi:?}");
        // la conferma non riesce: torna com'era prima della prova, anche se l'elenco letto diceva altro
        let c = Cambio::prova(&uno, 144).unwrap();
        finti.rifiuta.store(144, Ordering::SeqCst);
        assert!(c.tieni().is_err());
        assert_eq!(hz(), 120);
    }
}
