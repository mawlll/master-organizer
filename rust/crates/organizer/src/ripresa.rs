// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La scheda video che si interrompe a programma acceso (driver aggiornato o bloccato, scheda
//! staccata). wgpu perde il dispositivo e non lo riprende piu'; egui pero' disegna lo stesso e va in
//! panico («Failed to create staging buffer»), e un secondo panico mentre si chiude la grafica abbatte
//! il processo, col lavoro in corso a meta'. Dentro lo stesso processo non si rimedia: la finestra
//! nuova vuole un dispositivo nuovo, e buttare via quello vecchio e' proprio cio' che va in panico.
//!
//! Percio' ce ne si accorge PRIMA di disegnare ([`persa`]), non si disegna piu', si lascia finire
//! quello che e' in corso e poi una copia nuova del programma prende il posto di questa
//! ([`riparti`]), sulla stessa sezione. Se il panico arriva comunque (scheda persa fra il controllo e
//! il disegno) fa lo stesso, in fretta, [`dal_panico`].
//!
//! Lo stesso passaggio di consegne ([`Stato`]) serve a chi riparte coi permessi di amministratore.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use eframe::wgpu;
use organizer_core::{ambiente, condiviso, notifica, osserva, pianifica, remoto, t, versione};
use serde_json::{Value, json};

/// I panici di chi disegna a dispositivo perso o a memoria video finita (testi loro): egui-wgpu
/// (`renderer.rs`, `update_buffers`), wgpu (`default_error_handler`) e la finestra che cambia misura.
const PANICI: [&str; 3] = ["Failed to create staging buffer", "wgpu error", "The surface isn't supported"];
/// Le riprese si contano su questo tempo.
const FINESTRA: i64 = 10 * 60;
/// Dopo tante riprese ravvicinate la copia nuova prova prima l'altra grafica (OpenGL).
const ALTRA_GRAFICA: usize = 3;
/// Dopo tante non si riparte piu' da soli.
const MASSIMO: usize = 5;
/// Uno stato piu' vecchio di cosi' non e' della copia appena uscita.
const FRESCO: i64 = 10 * 60;
/// Un widget nato da meno di cosi' non si riapre: si riaprirebbe senza fine.
const WIDGET_GIOVANE: Duration = Duration::from_secs(60);

static PERSA: AtomicBool = AtomicBool::new(false);
/// [`persa`] sta interrogando la scheda: il suo panico lo raccoglie lei.
static CONTROLLO: AtomicBool = AtomicBool::new(false);
/// Il filo della finestra, l'unico che disegna.
static FILO: OnceLock<ThreadId> = OnceLock::new();
static LAVORI: AtomicUsize = AtomicUsize::new(0);
static ULTIMO: Mutex<Option<Stato>> = Mutex::new(None);
static NATO: OnceLock<Instant> = OnceLock::new();

/// Quello che la copia nuova ritrova.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stato {
    /// la sezione aperta (nome di salvataggio)
    pub sezione: String,
    /// la cartella con cui aprirla, se ne e' stata chiesta una
    pub cartella: String,
    /// «Osserva» era acceso
    pub osserva: bool,
    /// quello che «Osserva» sa di ogni cartella. Di una che non c'e', come con `None`, non si sa niente
    pub visti: Option<BTreeMap<String, osserva::Stato>>,
    /// il Remoto era acceso (la copia nuova non lo riaccende)
    pub remoto: bool,
    /// si registravano gli scatti di un gioco (la copia nuova non ricomincia)
    pub scatti: bool,
    /// com'e' finito il lavoro che era in corso, se ce n'era uno
    pub lavoro: String,
    /// i messaggi che nessuno ha fatto in tempo a leggere
    pub messaggi: String,
    /// per la scheda video (si conta e si dice); altrimenti per i permessi di amministratore
    pub scheda: bool,
}

// --- accorgersene ------------------------------------------------------------------------------

/// Da chiamare appena la finestra c'e': da adesso wgpu avvisa se perde il dispositivo.
pub fn sorveglia(cc: &eframe::CreationContext<'_>) {
    let _ = NATO.set(Instant::now());
    let _ = FILO.set(std::thread::current().id());
    // una grafica provata prima di questa e chiusa ha avvisato anche lei
    PERSA.store(false, Ordering::SeqCst);
    let Some(r) = &cc.wgpu_render_state else { return };
    let ctx = cc.egui_ctx.clone();
    r.device.set_device_lost_callback(move |motivo, testo| {
        annota_persa(&format!("{motivo:?} {testo}"));
        ctx.request_repaint();
    });
    let ctx = cc.egui_ctx.clone();
    r.device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        if errore_da_scheda(&e) {
            annota_persa("out of memory");
            ctx.request_repaint();
        } else {
            errore_del_programma(&e);
        }
    }));
    #[cfg(feature = "diagnostica")]
    prova::perdi_dopo(&r.device, &cc.egui_ctx);
}

/// A memoria video finita wgpu butta il dispositivo, e a dispositivo perso ogni errore viene da li'.
fn errore_da_scheda(e: &wgpu::Error) -> bool {
    matches!(e, wgpu::Error::OutOfMemory { .. }) || PERSA.load(Ordering::SeqCst)
}

/// Un errore di chi disegna, non della scheda: un panico, come fa wgpu da solo.
#[allow(clippy::panic)]
fn errore_del_programma(e: &wgpu::Error) {
    panic!("wgpu error: {e}\n");
}

/// Il dispositivo e' perso: la prima volta lo si scrive nel diario.
fn annota_persa(motivo: &str) {
    if !PERSA.swap(true, Ordering::SeqCst) {
        crate::diario::annota(&format!("graphics: device lost ({motivo})"));
    }
}

/// DirectX 12 non fa sapere a wgpu che la scheda non c'e' piu' (ogni attesa risulta finita): lo si
/// chiede a lui. Con le altre grafiche risponde wgpu.
#[cfg(windows)]
fn rimosso(device: &wgpu::Device) -> bool {
    // SAFETY: il dispositivo si legge soltanto, e solo mentre la guardia di wgpu lo tiene vivo
    unsafe { device.as_hal::<wgpu::hal::api::Dx12>().is_some_and(|d| d.raw_device().GetDeviceRemovedReason().is_err()) }
}

#[cfg(not(windows))]
fn rimosso(_device: &wgpu::Device) -> bool {
    false
}


/// Il dispositivo video e' perso? Lo si chiede alla scheda a ogni passaggio, prima di disegnare
/// (una lettura, non aspetta niente).
pub fn persa(frame: &eframe::Frame) -> bool {
    #[cfg(feature = "diagnostica")]
    if prova::senza_controllo() {
        return false;
    }
    if PERSA.load(Ordering::SeqCst) {
        return true;
    }
    let Some(r) = frame.wgpu_render_state() else { return false };
    if rimosso(&r.device) {
        annota_persa("removed");
        return true;
    }
    // l'unico errore di questa lettura e' il dispositivo perso, e wgpu lo dice con un panico
    CONTROLLO.store(true, Ordering::SeqCst);
    let lettura = catch_unwind(AssertUnwindSafe(|| r.device.poll(wgpu::PollType::Poll)));
    CONTROLLO.store(false, Ordering::SeqCst);
    if lettura.is_err() {
        annota_persa("poll");
    }
    PERSA.load(Ordering::SeqCst)
}

// --- il passaggio di consegne ------------------------------------------------------------------

fn file() -> PathBuf {
    ambiente::cartella_dati().join("ripresa.json")
}

fn adesso() -> i64 {
    chrono::Utc::now().timestamp()
}

fn leggi() -> Value {
    fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// Le riprese recenti; un'ora nel futuro (orologio spostato) non vale.
fn recenti(v: &Value) -> Vec<i64> {
    let ora = adesso();
    let tutte = v.get("quando").and_then(Value::as_array).into_iter().flatten();
    tutte.filter_map(Value::as_i64).filter(|q| (0..FINESTRA).contains(&ora.saturating_sub(*q))).collect()
}

/// Lascia `stato` alla copia che sta per partire.
pub fn lascia(stato: &Stato) -> io::Result<()> {
    fs::create_dir_all(ambiente::cartella_dati())?;
    let mut quando = recenti(&leggi());
    if stato.scheda {
        quando.push(adesso());
    }
    let v = json!({
        "quando": quando,
        "scritto": adesso(),
        "sezione": stato.sezione,
        "cartella": stato.cartella,
        "osserva": stato.osserva,
        "visti": stato.visti,
        "remoto": stato.remoto,
        "scatti": stato.scatti,
        "lavoro": stato.lavoro,
        "messaggi": stato.messaggi,
        "scheda": stato.scheda,
    });
    condiviso::scrivi(&file(), &v.to_string())
}

/// Lo stato lasciato dalla copia appena uscita, una volta sola. Restano i conti delle riprese.
pub fn prendi() -> Option<Stato> {
    let v = leggi();
    let scritto = v.get("scritto").and_then(Value::as_i64)?;
    dimentica();
    let testo = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let si = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    (0..FRESCO).contains(&adesso().saturating_sub(scritto)).then(|| Stato {
        sezione: testo("sezione"),
        cartella: testo("cartella"),
        osserva: si("osserva"),
        visti: v.get("visti").and_then(|g| serde_json::from_value(g.clone()).ok()).flatten(),
        remoto: si("remoto"),
        scatti: si("scatti"),
        lavoro: testo("lavoro"),
        messaggi: testo("messaggi"),
        scheda: si("scheda"),
    })
}

/// La copia non e' partita: lo stato lasciato non vale piu'.
pub fn dimentica() {
    let quando = recenti(&leggi());
    let _ = if quando.is_empty() { fs::remove_file(file()) } else { condiviso::scrivi(&file(), &json!({ "quando": quando }).to_string()) };
}

/// La scheda video si interrompe di continuo: meglio provare prima l'altra grafica.
pub fn cambia_grafica() -> bool {
    recenti(&leggi()).len() >= ALTRA_GRAFICA
}

/// Fa partire la copia che prende il posto di questa. `false` = non e' partita, o sarebbe la
/// [`MASSIMO`]-esima di fila: la finestra la riapre chi usa il PC.
pub fn riparti(stato: &Stato) -> bool {
    // senza il conto scritto si potrebbe ripartire senza fine
    if recenti(&leggi()).len() >= MASSIMO || lascia(stato).is_err() {
        return false;
    }
    let partita = versione::aggiorna::lancia(&comando(crate::avvio::chiesto())).is_ok();
    if !partita {
        dimentica();
    }
    partita
}

/// La copia nuova. `chiesto` = in questa i permessi di amministratore sono gia' stati chiesti: niente
/// altre domande di Windows. Nata nascosta col computer non li aveva chiesti: tocca alla nuova.
fn comando(chiesto: bool) -> Vec<String> {
    let mut c = pianifica::avvio_exe();
    if chiesto {
        c.push(crate::avvio::GIA_CHIESTO.to_string());
    }
    c
}

/// [`riparti`]; se non riesce lo si dice, con una finestra del sistema. Dopo, questa copia esce.
pub fn riparti_o_avvisa(stato: &Stato) {
    // il diario serve alla copia nuova; questa sessione resta «interrotta», da allegare a chi segnala
    crate::diario::interrompi();
    if !riparti(stato) {
        crate::avvio::grafica::avvisa(&t("La scheda video continua a interrompersi: riapri Master Organizer più tardi o aggiorna il driver video."));
    }
}

// --- il panico che arriva lo stesso -------------------------------------------------------------

/// Un lavoro in un filo a parte, finche' vive.
pub struct InCorso(());

impl InCorso {
    pub fn nuovo() -> InCorso {
        LAVORI.fetch_add(1, Ordering::SeqCst);
        InCorso(())
    }
}

impl Drop for InCorso {
    fn drop(&mut self) {
        LAVORI.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Com'e' adesso la finestra: serve solo a [`dal_panico`], che non puo' chiederlo a lei.
pub fn ricorda(stato: Stato) {
    let mut u = ULTIMO.lock().unwrap_or_else(PoisonError::into_inner);
    if u.as_ref() != Some(&stato) {
        *u = Some(stato);
    }
}

/// Lavori in corso nei loro fili, anche chiesti da un telefono: uscire adesso li lascerebbe a meta'.
fn al_lavoro() -> bool {
    LAVORI.load(Ordering::SeqCst) > 0 || remoto::lavori::vivi() > 0
}

#[cfg(test)]
pub fn quanti_lavori() -> usize {
    LAVORI.load(Ordering::SeqCst)
}

/// Aspetta che i lavori in corso finiscano, per quanto ci vuole.
pub fn aspetta_lavori() {
    while al_lavoro() {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// La finestra non risponde piu' (o non c'e' piu'): finiti i lavori in corso, una copia nuova al posto
/// di questa. Dopo si esce.
pub fn finisci_e_riparti() {
    organizer_core::scatti::ferma_e_aspetta();
    if al_lavoro() {
        notifica::manda("Master Organizer", &t("La scheda video si è interrotta: il lavoro continua e la finestra si riapre appena finisce."));
        aspetta_lavori();
    }
    let stato = ULTIMO.try_lock().ok().and_then(|mut u| u.take()).unwrap_or_default();
    riparti_o_avvisa(&Stato { scheda: true, ..stato });
}

/// Un panico della scheda video? Solo sul filo che disegna, e non quello che raccoglie [`persa`].
fn della_scheda(testo: &str) -> bool {
    FILO.get() == Some(&std::thread::current().id()) && !CONTROLLO.load(Ordering::SeqCst) && PANICI.iter().any(|p| testo.contains(p))
}

/// Nel gancio dei panici, prima che il disfacimento della grafica abbatta il processo. Ogni altro
/// panico resta com'era.
pub fn dal_panico(p: &PanicHookInfo<'_>) {
    if della_scheda(&p.to_string()) {
        finisci_e_riparti();
        std::process::exit(0);
    }
}

// --- i widget -----------------------------------------------------------------------------------

/// Un widget e' un processo a parte e non ha lavori: a scheda persa una copia nuova prende subito il
/// suo posto. `blocco` = il suo «sono aperto», da lasciare prima.
pub fn sostituisci_widget(frame: &eframe::Frame, blocco: &File, quale: Option<u32>) {
    if !persa(frame) {
        return;
    }
    let _ = blocco.unlock();
    if NATO.get().is_some_and(|n| n.elapsed() >= WIDGET_GIOVANE)
        && let Err(e) = crate::widget::apri(quale)
    {
        eprintln!("Master Organizer: widget non riaperto: {e}");
    }
    std::process::exit(0);
}

/// Prove vere, mai nei rilasci: `ORGANIZER_PROVA_SCHEDA_PERSA=<secondi>` toglie il dispositivo a
/// programma acceso; con `ORGANIZER_PROVA_SENZA_CONTROLLO` si disegna lo stesso (prova [`dal_panico`]).
#[cfg(feature = "diagnostica")]
mod prova {
    use std::time::Duration;

    use eframe::wgpu;
    use organizer_core::ambiente::variabile_piena;

    pub fn perdi_dopo(device: &wgpu::Device, ctx: &egui::Context) {
        let Some(secondi) = variabile_piena("ORGANIZER_PROVA_SCHEDA_PERSA").and_then(|s| s.parse().ok()) else { return };
        let (device, ctx) = (device.clone(), ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(secondi));
            device.destroy();
            ctx.request_repaint();
        });
    }

    pub fn senza_controllo() -> bool {
        variabile_piena("ORGANIZER_PROVA_SENZA_CONTROLLO").is_some()
    }
}

#[cfg(test)]
mod prove {
    use organizer_core::prova::Prova;
    use versione::aggiorna::LanciaFinto;

    use super::*;

    fn arrivi() -> osserva::Stato {
        let visto = osserva::Visto { firma: (5, 6), visto: 7.5, gia: true, manca: Some(8.0), sparito: true, lasciato: false };
        let mut stato = osserva::Stato::coi_dischi(["/mnt/a|1f".into(), String::new()]);
        stato.file.insert("C:\\Arrivi\\a.pdf".into(), visto);
        stato
    }

    fn stato() -> Stato {
        Stato {
            sezione: "Sposta".into(),
            cartella: "C:\\Arrivi".into(),
            osserva: true,
            visti: Some([("C:\\Arrivi".to_string(), arrivi()), ("D:\\Vuota".to_string(), osserva::Stato::default())].into()),
            remoto: true,
            scatti: true,
            lavoro: "Spostati 12 file.".into(),
            messaggi: "Sposta: accesso negato".into(),
            scheda: true,
        }
    }

    /// Solo il filo che disegna, solo i panici di chi disegna.
    #[test]
    fn i_panici_della_scheda_si_riconoscono() {
        let _ = FILO.set(std::thread::current().id());
        if FILO.get() != Some(&std::thread::current().id()) {
            return; // un altro collaudo ha gia' preso il posto della finestra
        }
        assert!(della_scheda("panicked at renderer.rs:1:1:\nFailed to create staging buffer for vertex data"));
        assert!(della_scheda("wgpu error: Out of Memory"));
        assert!(!della_scheda("index out of bounds"));
        assert!(!std::thread::spawn(|| della_scheda("wgpu error: Out of Memory")).join().unwrap());
    }

    #[test]
    fn lo_stato_passa_una_volta_sola() {
        let _p = Prova::nuova();
        assert_eq!(prendi(), None);
        lascia(&stato()).unwrap();
        assert_eq!(prendi(), Some(stato()));
        assert_eq!(prendi(), None, "la seconda volta non c'e' piu'");
        assert_eq!(recenti(&leggi()).len(), 1, "il conto resta");
        let admin = Stato { scheda: false, visti: None, ..stato() };
        lascia(&admin).unwrap();
        assert_eq!(prendi(), Some(admin));
        assert_eq!(recenti(&leggi()).len(), 1, "i permessi di amministratore non si contano");
    }

    #[test]
    fn uno_stato_vecchio_o_rovinato_non_vale() {
        let _p = Prova::nuova();
        fs::create_dir_all(ambiente::cartella_dati()).unwrap();
        let vecchio = adesso() - FRESCO - 1;
        fs::write(file(), json!({ "quando": [vecchio, adesso() + 500], "scritto": vecchio, "sezione": "Sposta" }).to_string()).unwrap();
        assert!(!cambia_grafica());
        assert_eq!(prendi(), None);
        assert!(!file().exists(), "niente da ricordare");
        fs::write(file(), "{rotto").unwrap();
        assert_eq!(prendi(), None);
    }

    #[test]
    fn non_si_riparte_senza_fine() {
        let p = Prova::nuova();
        p.innesta("pianifica.avvio", vec!["organizer-finto".to_string()]);
        let visti: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let v = visti.clone();
        let finto: LanciaFinto = Arc::new(move |c| {
            v.lock().unwrap().push(c.to_vec());
            Ok(())
        });
        p.innesta("aggiorna.lancia", finto);
        for n in 0..MASSIMO {
            assert_eq!(cambia_grafica(), n >= ALTRA_GRAFICA, "{n}");
            assert!(riparti(&stato()), "{n}");
        }
        assert!(!riparti(&stato()), "la {MASSIMO}-esima di fila e' l'ultima");
        let visti = visti.lock().unwrap();
        assert_eq!(visti.len(), MASSIMO);
        assert_eq!(visti[0][0], "organizer-finto");
        // i permessi di amministratore si chiedono una volta sola, da questa copia o dalla nuova
        assert_eq!(comando(true), ["organizer-finto", crate::avvio::GIA_CHIESTO]);
        assert_eq!(comando(false), ["organizer-finto"]);
    }

    #[test]
    fn copia_non_partita_niente_stato() {
        let p = Prova::nuova();
        let finto: LanciaFinto = Arc::new(|_| Err(io::ErrorKind::NotFound.into()));
        p.innesta("aggiorna.lancia", finto);
        assert!(!riparti(&stato()));
        assert_eq!(prendi(), None);
    }

    #[test]
    fn i_lavori_si_contano_anche_se_vanno_male() {
        let prima = LAVORI.load(Ordering::SeqCst);
        let _ = catch_unwind(|| {
            let _c = InCorso::nuovo();
            panic!("lavoro rotto");
        });
        // altri collaudi avviano lavori nello stesso momento: qui si guarda solo che il conto torni
        let inizio = Instant::now();
        while LAVORI.load(Ordering::SeqCst) > prima && inizio.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(LAVORI.load(Ordering::SeqCst) <= prima);
    }
}
