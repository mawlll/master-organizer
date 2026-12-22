// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Mouse e tastiera del sistema: leggere che cosa e' premuto e premere al posto di chi usa il
//! computer. Windows: SendInput; Mac: Quartz (chiede il permesso Accessibilita'); Linux: X11 con
//! l'estensione XTEST (Wayland non lo permette a nessun programma).

pub trait Mani {
    fn posizione(&mut self) -> Result<(i32, i32), String>;
    /// sinistro, centrale, destro
    fn bottoni(&mut self) -> Result<[bool; 3], String>;
    /// I tasti premuti adesso, senza quello che ferma.
    fn tasti(&mut self) -> Result<Vec<u16>, String>;
    /// F8 e' premuto?
    fn premuto_ferma(&mut self) -> bool;
    /// Il tasto funzione F`n` e' premuto? (i tasti rapidi: F6 e F7)
    fn funzione(&mut self, n: u8) -> bool;
    fn muovi(&mut self, x: i32, y: i32) -> Result<(), String>;
    fn bottone(&mut self, quale: u8, giu: bool) -> Result<(), String>;
    fn tasto(&mut self, codice: u16, giu: bool) -> Result<(), String>;
    /// Come si chiama un tasto; vuoto se non si sa.
    fn nome(&mut self, codice: u16) -> String;
}

pub fn apri() -> Result<Box<dyn Mani>, String> {
    sistema::Vere::apri().map(|v| Box::new(v) as Box<dyn Mani>)
}

#[cfg(windows)]
mod sistema {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyNameTextW, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
        MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MapVirtualKeyW, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON, SetCursorPos};

    const F8: u16 = 0x77;

    pub struct Vere;

    fn errore() -> String {
        std::io::Error::last_os_error().to_string()
    }

    fn premuto(codice: u16) -> bool {
        // SAFETY: nessun puntatore; il bit alto dice se il tasto e' giu' adesso.
        unsafe { GetAsyncKeyState(i32::from(codice)) < 0 }
    }

    /// Coi tasti del mouse scambiati (mancini) Windows parla di quelli fisici: qui 0 e' sempre il principale.
    fn scambiati() -> bool {
        // SAFETY: nessun puntatore.
        unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
    }

    /// I tasti «estesi» (frecce, Canc, Win...): senza il segno, Windows li scambia con il tastierino.
    fn esteso(codice: u16) -> bool {
        matches!(codice, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5 | 0xA6..=0xB7)
    }

    fn scansione(codice: u16) -> u16 {
        // SAFETY: nessun puntatore.
        unsafe { MapVirtualKeyW(u32::from(codice), MAPVK_VK_TO_VSC) as u16 }
    }

    fn manda(colpo: INPUT) -> Result<(), String> {
        // SAFETY: un solo INPUT ben formato, con la sua misura.
        let fatti = unsafe { SendInput(1, &colpo, size_of::<INPUT>() as i32) };
        if fatti == 1 { Ok(()) } else { Err(errore()) }
    }

    impl Vere {
        pub fn apri() -> Result<Vere, String> {
            Ok(Vere)
        }
    }

    impl super::Mani for Vere {
        fn posizione(&mut self) -> Result<(i32, i32), String> {
            let mut p = POINT { x: 0, y: 0 };
            // SAFETY: `p` e' scrivibile.
            if unsafe { GetCursorPos(&mut p) } != 0 { Ok((p.x, p.y)) } else { Err(errore()) }
        }

        fn bottoni(&mut self) -> Result<[bool; 3], String> {
            let (uno, due) = if scambiati() { (2, 1) } else { (1, 2) };
            Ok([premuto(uno), premuto(4), premuto(due)])
        }

        fn tasti(&mut self) -> Result<Vec<u16>, String> {
            // i generici Maiusc, Ctrl e Alt si ripetono in quelli di sinistra e di destra
            Ok((0x08..=0xFEu16).filter(|c| !matches!(c, 0x10..=0x12 | 0xE7) && *c != F8 && premuto(*c)).collect())
        }

        fn premuto_ferma(&mut self) -> bool {
            premuto(F8)
        }

        fn funzione(&mut self, n: u8) -> bool {
            (1..=12).contains(&n) && premuto(0x6F + u16::from(n))
        }

        fn muovi(&mut self, x: i32, y: i32) -> Result<(), String> {
            // SAFETY: nessun puntatore.
            if unsafe { SetCursorPos(x, y) } != 0 { Ok(()) } else { Err(errore()) }
        }

        fn bottone(&mut self, quale: u8, giu: bool) -> Result<(), String> {
            let quale = if quale != 1 && scambiati() { 2 - quale.min(2) } else { quale };
            let azione = match (quale, giu) {
                (1, true) => MOUSEEVENTF_MIDDLEDOWN,
                (1, false) => MOUSEEVENTF_MIDDLEUP,
                (2, true) => MOUSEEVENTF_RIGHTDOWN,
                (2, false) => MOUSEEVENTF_RIGHTUP,
                (_, true) => MOUSEEVENTF_LEFTDOWN,
                (_, false) => MOUSEEVENTF_LEFTUP,
            };
            let mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: azione, time: 0, dwExtraInfo: 0 };
            manda(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } })
        }

        fn tasto(&mut self, codice: u16, giu: bool) -> Result<(), String> {
            let segni = if esteso(codice) { KEYEVENTF_EXTENDEDKEY } else { 0 } | if giu { 0 } else { KEYEVENTF_KEYUP };
            let ki = KEYBDINPUT { wVk: codice, wScan: scansione(codice), dwFlags: segni, time: 0, dwExtraInfo: 0 };
            manda(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } })
        }

        fn nome(&mut self, codice: u16) -> String {
            let quale = i32::from(scansione(codice)) << 16 | i32::from(esteso(codice)) << 24;
            let mut testo = [0u16; 64];
            // SAFETY: il buffer e' lungo quanto si dichiara.
            let n = unsafe { GetKeyNameTextW(quale, testo.as_mut_ptr(), testo.len() as i32) };
            String::from_utf16_lossy(testo.get(..usize::try_from(n).unwrap_or(0)).unwrap_or_default())
        }
    }
}

#[cfg(target_os = "macos")]
mod sistema {
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    /// Esc, e F8 per le tastiere che lo mandano: i tasti che fermano.
    const FERMA: [u16; 2] = [53, 100];
    /// Due clic dello stesso tasto entro questo tempo sono un doppio clic (come di fabbrica).
    const DOPPIO: Duration = Duration::from_millis(500);
    /// `kCGMouseEventClickState`
    const QUANTI_CLIC: u32 = 1;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Punto {
        x: f64,
        y: f64,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn CGEventCreate(sorgente: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(evento: *mut c_void) -> Punto;
        fn CGEventCreateMouseEvent(sorgente: *const c_void, tipo: u32, dove: Punto, bottone: u32) -> *mut c_void;
        fn CGEventCreateKeyboardEvent(sorgente: *const c_void, tasto: u16, giu: bool) -> *mut c_void;
        fn CGEventSetIntegerValueField(evento: *mut c_void, campo: u32, valore: i64);
        fn CGEventPost(dove: u32, evento: *mut c_void);
        fn CGEventSourceButtonState(stato: i32, bottone: u32) -> bool;
        fn CGEventSourceKeyState(stato: i32, tasto: u16) -> bool;
        fn CFRelease(cosa: *const c_void);
    }

    pub struct Vere {
        /// l'ultimo clic: quando, dove, che tasto e il quanto di fila
        ultimo: Option<(Instant, (i32, i32), u8, i64)>,
        /// l'ultimo spostamento chiesto: il sistema lo fa un attimo dopo, e chiedendogli dove sta il
        /// puntatore risponderebbe ancora col posto vecchio
        meta: Option<(Instant, (i32, i32))>,
    }

    impl Vere {
        pub fn apri() -> Result<Vere, String> {
            // SAFETY: nessun argomento.
            if unsafe { AXIsProcessTrusted() } == 0 {
                return Err(crate::lingua::t("serve il permesso Accessibilità: Impostazioni di Sistema, Privacy e sicurezza, Accessibilità"));
            }
            Ok(Vere { ultimo: None, meta: None })
        }
    }

    /// Manda l'evento al sistema e lo libera.
    fn manda(evento: *mut c_void) -> Result<(), String> {
        if evento.is_null() {
            return Err("CGEvent".to_string());
        }
        // SAFETY: evento appena creato e non nullo; dopo la spedizione non serve piu'.
        unsafe {
            CGEventPost(0, evento);
            CFRelease(evento);
        }
        Ok(())
    }

    /// Il numero di Quartz: 0 sinistro, 1 destro, 2 centrale.
    fn quartz(quale: u8) -> u32 {
        match quale {
            1 => 2,
            2 => 1,
            _ => 0,
        }
    }

    impl super::Mani for Vere {
        fn posizione(&mut self) -> Result<(i32, i32), String> {
            // SAFETY: evento creato qui, letto e liberato.
            unsafe {
                let e = CGEventCreate(std::ptr::null());
                if e.is_null() {
                    return Err("CGEvent".to_string());
                }
                let p = CGEventGetLocation(e);
                CFRelease(e);
                Ok((p.x.round() as i32, p.y.round() as i32))
            }
        }

        fn bottoni(&mut self) -> Result<[bool; 3], String> {
            // SAFETY: nessun puntatore.
            Ok([0u8, 1, 2].map(|n| unsafe { CGEventSourceButtonState(0, quartz(n)) }))
        }

        fn tasti(&mut self) -> Result<Vec<u16>, String> {
            // SAFETY: nessun puntatore.
            Ok((0..128u16).filter(|c| !FERMA.contains(c) && unsafe { CGEventSourceKeyState(0, *c) }).collect())
        }

        fn premuto_ferma(&mut self) -> bool {
            // SAFETY: nessun puntatore.
            FERMA.iter().any(|c| unsafe { CGEventSourceKeyState(0, *c) })
        }

        fn funzione(&mut self, n: u8) -> bool {
            let codice = match n {
                6 => 97,
                7 => 98,
                _ => return false,
            };
            // SAFETY: nessun puntatore.
            unsafe { CGEventSourceKeyState(0, codice) }
        }

        fn muovi(&mut self, x: i32, y: i32) -> Result<(), String> {
            // col bottone premuto per il Mac e' un trascinamento, non un movimento
            let (tipo, bottone) = match self.bottoni()? {
                [true, ..] => (6, 0),
                [_, _, true] => (7, 1),
                [_, true, _] => (27, 2),
                _ => (5, 0),
            };
            let dove = Punto { x: f64::from(x), y: f64::from(y) };
            // SAFETY: la sorgente nulla e' ammessa.
            manda(unsafe { CGEventCreateMouseEvent(std::ptr::null(), tipo, dove, bottone) })?;
            self.meta = Some((Instant::now(), (x, y)));
            Ok(())
        }

        fn bottone(&mut self, quale: u8, giu: bool) -> Result<(), String> {
            let tipo = match (quale, giu) {
                (1, true) => 25,
                (1, false) => 26,
                (2, true) => 3,
                (2, false) => 4,
                (_, true) => 1,
                (_, false) => 2,
            };
            let (x, y) = match self.meta {
                Some((quando, meta)) if quando.elapsed() < Duration::from_millis(100) => meta,
                _ => self.posizione()?,
            };
            // il Mac non conta i clic da solo: senza il numero, due clic non fanno un doppio clic
            if giu {
                let quanti = match self.ultimo {
                    Some((quando, (a, b), tasto, n)) if tasto == quale && quando.elapsed() < DOPPIO && a.abs_diff(x) < 5 && b.abs_diff(y) < 5 => n + 1,
                    _ => 1,
                };
                self.ultimo = Some((Instant::now(), (x, y), quale, quanti));
            }
            let quanti = self.ultimo.filter(|u| u.2 == quale).map_or(1, |u| u.3);
            let dove = Punto { x: f64::from(x), y: f64::from(y) };
            // SAFETY: la sorgente nulla e' ammessa.
            let evento = unsafe { CGEventCreateMouseEvent(std::ptr::null(), tipo, dove, quartz(quale)) };
            if !evento.is_null() {
                // SAFETY: evento appena creato e non nullo.
                unsafe { CGEventSetIntegerValueField(evento, QUANTI_CLIC, quanti) };
            }
            manda(evento)
        }

        fn tasto(&mut self, codice: u16, giu: bool) -> Result<(), String> {
            // SAFETY: la sorgente nulla e' ammessa.
            manda(unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), codice, giu) })
        }

        fn nome(&mut self, _codice: u16) -> String {
            String::new()
        }
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod sistema {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    const F8: u32 = 0xFFC5;

    pub struct Vere {
        x: RustConnection,
        radice: u32,
        /// il primo simbolo di ogni tasto, dal codice piu' basso
        simboli: Vec<u32>,
        primo: u8,
        ferma: Option<u8>,
    }

    fn testo(e: impl std::fmt::Display) -> String {
        e.to_string()
    }

    impl Vere {
        pub fn apri() -> Result<Vere, String> {
            if crate::ambiente::variabile_piena("WAYLAND_DISPLAY").is_some() {
                return Err(crate::lingua::t("Wayland non lo permette ai programmi: serve una sessione X11 (Xorg)"));
            }
            let (x, schermo) = x11rb::connect(None).map_err(testo)?;
            let radice = x.setup().roots.get(schermo).ok_or("X11")?.root;
            x.xtest_get_version(2, 2).map_err(testo)?.reply().map_err(testo)?;
            let (primo, ultimo) = (x.setup().min_keycode, x.setup().max_keycode);
            let quanti = ultimo.saturating_sub(primo).saturating_add(1);
            let mappa = x.get_keyboard_mapping(primo, quanti).map_err(testo)?.reply().map_err(testo)?;
            let passo = usize::from(mappa.keysyms_per_keycode).max(1);
            let simboli: Vec<u32> = mappa.keysyms.chunks(passo).map(|c| c.first().copied().unwrap_or(0)).collect();
            let ferma = simboli.iter().position(|s| *s == F8).and_then(|i| u8::try_from(i).ok()).map(|i| primo.saturating_add(i));
            Ok(Vere { x, radice, simboli, primo, ferma })
        }

        fn mappa(&self) -> Result<[u8; 32], String> {
            Ok(self.x.query_keymap().map_err(testo)?.reply().map_err(testo)?.keys)
        }

        fn finto(&self, tipo: u8, dettaglio: u8, x: i16, y: i16) -> Result<(), String> {
            self.x.xtest_fake_input(tipo, dettaglio, 0, self.radice, x, y, 0).map_err(testo)?.check().map_err(testo)
        }
    }

    fn giu(mappa: &[u8; 32], codice: u8) -> bool {
        mappa[usize::from(codice / 8)] & (1 << (codice % 8)) != 0
    }

    impl super::Mani for Vere {
        fn posizione(&mut self) -> Result<(i32, i32), String> {
            let r = self.x.query_pointer(self.radice).map_err(testo)?.reply().map_err(testo)?;
            Ok((i32::from(r.root_x), i32::from(r.root_y)))
        }

        fn bottoni(&mut self) -> Result<[bool; 3], String> {
            let m = self.x.query_pointer(self.radice).map_err(testo)?.reply().map_err(testo)?.mask;
            Ok([KeyButMask::BUTTON1, KeyButMask::BUTTON2, KeyButMask::BUTTON3].map(|b| m.contains(b)))
        }

        fn tasti(&mut self) -> Result<Vec<u16>, String> {
            let m = self.mappa()?;
            Ok((8..=255u8).filter(|c| Some(*c) != self.ferma && giu(&m, *c)).map(u16::from).collect())
        }

        fn premuto_ferma(&mut self) -> bool {
            let Some(f) = self.ferma else { return false };
            self.mappa().is_ok_and(|m| giu(&m, f))
        }

        fn funzione(&mut self, n: u8) -> bool {
            let simbolo = 0xFFBD + u32::from(n);
            let dove = self.simboli.iter().position(|s| *s == simbolo).and_then(|i| u8::try_from(i).ok());
            let Some(codice) = dove.map(|i| self.primo.saturating_add(i)) else { return false };
            self.mappa().is_ok_and(|m| giu(&m, codice))
        }

        fn muovi(&mut self, x: i32, y: i32) -> Result<(), String> {
            let stringi = |n: i32| n.clamp(0, i32::from(i16::MAX)) as i16;
            self.finto(6, 0, stringi(x), stringi(y))
        }

        fn bottone(&mut self, quale: u8, giu: bool) -> Result<(), String> {
            self.finto(if giu { 4 } else { 5 }, quale.min(2) + 1, 0, 0)
        }

        fn tasto(&mut self, codice: u16, giu: bool) -> Result<(), String> {
            let codice = u8::try_from(codice).map_err(testo)?;
            self.finto(if giu { 2 } else { 3 }, codice, 0, 0)
        }

        fn nome(&mut self, codice: u16) -> String {
            let i = usize::from(codice).checked_sub(usize::from(self.primo));
            match i.and_then(|i| self.simboli.get(i)).copied().unwrap_or(0) {
                s @ (0x21..=0x7E | 0xA1..=0xFF) => char::from_u32(s).map(|c| c.to_uppercase().collect()).unwrap_or_default(),
                0x20 => "Space".into(),
                0xFF08 => "Backspace".into(),
                0xFF09 => "Tab".into(),
                0xFF0D => "Enter".into(),
                0xFF1B => "Esc".into(),
                0xFF51 => "\u{2190}".into(),
                0xFF52 => "\u{2191}".into(),
                0xFF53 => "\u{2192}".into(),
                0xFF54 => "\u{2193}".into(),
                0xFFFF => "Del".into(),
                s @ 0xFFBE..=0xFFC9 => format!("F{}", s - 0xFFBD),
                0xFFE1 | 0xFFE2 => "Shift".into(),
                0xFFE3 | 0xFFE4 => "Ctrl".into(),
                0xFFE9 | 0xFFEA => "Alt".into(),
                0xFFEB | 0xFFEC => "Super".into(),
                _ => String::new(),
            }
        }
    }
}

#[cfg(target_os = "android")]
mod sistema {
    /// Sul telefono non c'e' la sezione.
    pub enum Vere {}

    impl Vere {
        pub fn apri() -> Result<Vere, String> {
            Err(std::io::Error::from(std::io::ErrorKind::Unsupported).to_string())
        }
    }

    impl super::Mani for Vere {
        fn posizione(&mut self) -> Result<(i32, i32), String> {
            match *self {}
        }
        fn bottoni(&mut self) -> Result<[bool; 3], String> {
            match *self {}
        }
        fn tasti(&mut self) -> Result<Vec<u16>, String> {
            match *self {}
        }
        fn premuto_ferma(&mut self) -> bool {
            match *self {}
        }
        fn funzione(&mut self, _: u8) -> bool {
            match *self {}
        }
        fn muovi(&mut self, _: i32, _: i32) -> Result<(), String> {
            match *self {}
        }
        fn bottone(&mut self, _: u8, _: bool) -> Result<(), String> {
            match *self {}
        }
        fn tasto(&mut self, _: u16, _: bool) -> Result<(), String> {
            match *self {}
        }
        fn nome(&mut self, _: u16) -> String {
            match *self {}
        }
    }
}
