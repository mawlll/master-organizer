// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Collaudi della finestra intera, senza schermo (egui_kittest): avvio in piu' lingue, menu con
//! mouse e tastiera, tema, «apri <cartella>», lavori, errori e panic che non chiudono niente.
//! Ogni collaudo comincia con `Prova::nuova()`: dati, impostazioni e lingua in una cartella
//! temporanea, mai quelli veri.

use std::any::Any;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use organizer_core::prova::Prova;
use organizer_core::{lingua, t};

use super::*;
use crate::scheda::TipoDialogo;
use crate::sezioni::{self, prova::Prova as SezioneProva};

struct Banco {
    app: Option<App>,
    schede: Option<Vec<Box<dyn Scheda>>>,
    cartella: Option<PathBuf>,
}

impl Banco {
    fn app(&mut self) -> &mut App {
        self.app.as_mut().unwrap()
    }
}

/// La finestra con le sezioni di Python (segnaposto) piu' quella di prova in fondo.
fn finestra(cartella: Option<PathBuf>) -> Harness<'static, Banco> {
    let mut schede = sezioni::tutte();
    schede.push(Box::new(SezioneProva { passi: 5, pausa: Duration::ZERO, ..Default::default() }));
    let banco = Banco { app: None, schede: Some(schede), cartella };
    Harness::builder().with_size(egui::vec2(1200.0, 760.0)).build_ui_state(
        |ui, b: &mut Banco| {
            if b.app.is_none() {
                let schede = b.schede.take().unwrap_or_default();
                b.app = Some(App::nuova(ui.ctx(), schede, b.cartella.as_deref()));
            }
            b.app().disegna(ui);
        },
        banco,
    )
}

fn prova_di(app: &mut App) -> &mut SezioneProva {
    let i = app.indice_di("Prova").unwrap();
    let s: &mut dyn Any = app.schede[i].as_mut();
    s.downcast_mut::<SezioneProva>().unwrap()
}

/// Passa qualche fotogramma finche' `fatto` non e' vero (lavori nei loro fili).
fn aspetta(h: &mut Harness<'static, Banco>, fatto: impl Fn(&mut App) -> bool) {
    let inizio = Instant::now();
    loop {
        h.step();
        if fatto(h.state_mut().app()) {
            break;
        }
        assert!(inizio.elapsed() < Duration::from_secs(20), "la finestra non arriva dove deve");
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_ok();
}

/// Come l'utente: porta in vista il pulsante (il menu scorre), poi lo preme.
fn premi(h: &mut Harness<'static, Banco>, testo: &str) {
    h.get_by_role_and_label(egui::Role::Button, testo).scroll_to_me();
    h.run_ok();
    h.get_by_role_and_label(egui::Role::Button, testo).click();
    h.run_ok();
}

fn vai_alla_prova(h: &mut Harness<'static, Banco>) {
    premi(h, "Prova");
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.sezione()), Some("Prova"));
}

// tests/test_avvio.py::TestAvvio
#[test]
fn test_finestra_e_schede() {
    let _p = Prova::nuova();
    let titoli: Vec<&str> = sezioni::tutte().iter().map(|s| s.titolo()).collect();
    assert_eq!(
        titoli,
        [
            "Inizio",
            "Programmi",
            "Programmi installati",
            "Rinomina",
            "Duplicati",
            "Sposta e smista",
            "Sincronizza",
            "Backup",
            "Pulizia",
            "Integrità",
            "Impronte",
            "Archivi",
            "Nomi problematici",
            "PDF e fumetti",
            "Media",
            "Tag",
            "Immagini",
            "Converti video",
            "Converti audio",
            "Analisi",
            "Confronto",
            "Spazio",
            "Disco",
            "Osserva",
            "Pianifica",
            "Cartella protetta",
            "PDF ricercabili",
            "Filigrana",
            "Libreria musicale",
            "Posta",
            "Spotify",
            "File scaricati",
            "Servizi con API",
            "Altri servizi",
            "Scadenze",
            "Aggiornamenti automatici",
            "Clic e macro",
            "Giochi installati",
            "Giochi gratis",
            "Prestazioni nei giochi",
            "DLSS e FSR",
            "Scatti nei giochi",
            "Rapporto mensile",
            "Scheda del PC",
            "Rete",
            "Remoto",
            "Monitor hardware",
            "Widget",
            "Salute dei dischi",
            "Salva da un disco",
            "Driver e controller",
            "Recupera file",
            "Programmi all'avvio",
            "Temporanei e cache",
            "Browser",
            "File bloccati",
            "Trasloco PC",
            "Sposta programmi",
            "Registro",
            "Impostazioni",
            "Informazioni"
        ]
    );
    let mut h = finestra(None);
    let app = h.state_mut().app();
    // menu a gruppi come GRUPPI_MENU, la sezione di prova in fondo; si parte dalla prima voce
    let gruppi: Vec<(String, Vec<String>)> =
        app.menu.gruppi.iter().map(|(g, v)| (g.clone(), v.iter().map(|x| x.testo.clone()).collect())).collect();
    assert_eq!(
        gruppi[1],
        ("Strumenti file".to_string(), GRUPPI_MENU[1].1.iter().map(|(t, _)| t.to_string()).collect())
    );
    assert_eq!(
        gruppi.iter().map(|(g, _)| g.as_str()).collect::<Vec<_>>(),
        ["Panoramica", "Strumenti file", "Controllo", "Automatico", "Media", "Export", "Videogiochi", "Computer", "Sistema", "Prova"]
    );
    assert_eq!(app.menu.chiavi().len(), 62);
    assert_eq!(app.scheda_corrente().map(|s| s.titolo()), Some("Inizio"));
    h.get_by_label("Master Organizer");
    h.get_by_label("Pronto");
}

#[test]
fn titolo_e_nomi_delle_sezioni() {
    let _p = Prova::nuova();
    let schede = sezioni::tutte();
    let nomi: Vec<&str> = schede.iter().map(|s| s.sezione()).collect();
    assert!(nomi.contains(&"Sposta") && nomi.contains(&"Impostazioni") && nomi.contains(&"Pdf"));
    let programmi = if organizer_core::ambiente::windows() { "Programmi" } else { "ProgrammiLinux" };
    assert_eq!(nomi[0], "Home");
    assert_eq!(nomi[1], programmi);
    for s in &schede {
        assert!(!s.icona().is_empty(), "{} senza icona", s.titolo());
        assert!(s.gruppo().is_some(), "{} fuori dal menu", s.titolo());
    }
    assert_eq!(icona_di("Registro"), Some("reg"));
    assert_eq!(gruppo_di("Spazio"), Some("Controllo"));
    assert_eq!(gruppo_di("Prova"), None);
}

/// La finestra parte in una lingua: niente arresti, niente quadratini (il banco si ferma se un
/// carattere non ha il suo disegno), testi tutti nei cataloghi.
fn parte_in(codice: &str) {
    let p = Prova::nuova();
    p.lingua(codice);
    lingua::inizia_registro();
    let mut h = finestra(None);
    // un giro per tutte le sezioni, per chiedere tutti i testi
    let chiavi = h.state_mut().app().menu.chiavi();
    for c in chiavi {
        h.state_mut().app().scegli(c);
        h.run_ok();
    }
    let chiesti = lingua::chiudi_registro();
    assert_eq!(lingua::attuale(), codice);
    h.get_by_label(&t("Rinomina"));
    h.get_by_label(&t("Informazioni e licenza"));
    if codice != "it" {
        let catalogo = lingua::leggi_catalogo(codice);
        // «GameMode» (solo su Linux) e' il nome di un programma
        // i nomi delle lingue (scelta dei PDF ricercabili) si scrivono nella loro lingua: non si traducono
        let nome_di_lingua = |x: &str| organizer_core::ocr::LINGUE.iter().any(|l| l.3 == x);
        let fuori: Vec<&String> = chiesti
            .iter()
            .filter(|x| !catalogo.contains_key(*x) && *x != "Prova" && *x != "GameMode" && !nome_di_lingua(x))
            .collect();
        assert!(fuori.is_empty(), "testi senza traduzione in {codice}: {fuori:?}");
        assert_ne!(t("Rinomina"), "Rinomina");
    }
}

// tests/test_lingue.py::TestFinestraInAltraLingua
#[test]
fn test_italiano() {
    parte_in("it");
}

#[test]
fn test_inglese() {
    parte_in("en");
}

#[test]
fn test_cinese() {
    parte_in("zh");
}

#[test]
fn test_russo() {
    parte_in("ru");
}

#[test]
fn test_greco_e_ucraino() {
    parte_in("el");
    parte_in("uk");
}

#[test]
fn tutte_le_lingue_partono() {
    for (codice, _) in lingua::LINGUE {
        parte_in(codice);
    }
}

#[test]
fn menu_col_mouse() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    let voci: Vec<(usize, String)> = h
        .state_mut()
        .app()
        .menu
        .gruppi
        .iter()
        .flat_map(|(_, v)| v.iter().map(|x| (x.chiave, x.testo.clone())))
        .collect();
    for (chiave, testo) in voci {
        premi(&mut h, &testo);
        h.run_ok();
        let app = h.state_mut().app();
        assert_eq!(app.corrente(), chiave, "{testo}");
        assert_eq!(app.menu.corrente, Some(chiave));
    }
}

#[test]
fn menu_da_tastiera() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    let chiavi = h.state_mut().app().menu.chiavi();
    let primo = h.state_mut().app().menu.gruppi[0].1[0].testo.clone();
    h.get_by_role_and_label(egui::Role::Button, &primo).focus();
    h.run_ok();
    for (i, attesa) in chiavi.iter().enumerate().skip(1) {
        h.key_press(egui::Key::ArrowDown);
        h.run_ok();
        h.key_press(egui::Key::Enter);
        h.run_ok();
        assert_eq!(h.state_mut().app().corrente(), *attesa, "voce {i}");
    }
    // in giro: dall'ultima si torna alla prima
    h.key_press(egui::Key::ArrowDown);
    h.run_ok();
    h.key_press(egui::Key::Space);
    h.run_ok();
    assert_eq!(h.state_mut().app().corrente(), chiavi[0]);
    h.key_press(egui::Key::ArrowUp);
    h.run_ok();
    h.key_press(egui::Key::Enter);
    h.run_ok();
    assert_eq!(h.state_mut().app().corrente(), *chiavi.last().unwrap());
}

#[test]
fn il_tema_cambia_e_si_ricorda() {
    let p = Prova::nuova();
    let mut h = finestra(None);
    assert_eq!(h.state_mut().app().tema(), Tema::Chiaro); // niente impostazioni, sistema finto: chiaro
    premi(&mut h, "Tema scuro");
    h.run_ok();
    assert_eq!(h.state_mut().app().tema(), Tema::Scuro);
    assert_eq!(tema::leggi_valore(&p.dati, "tema"), "scuro");
    assert!(h.ctx.global_style().visuals.dark_mode);
    assert_eq!(prova_di(h.state_mut().app()).colorata, 1);
    premi(&mut h, "Tema chiaro");
    h.run_ok();
    assert_eq!(h.state_mut().app().tema(), Tema::Chiaro);
    assert_eq!(tema::leggi_valore(&p.dati, "tema"), "chiaro");
    // il tema salvato vale al prossimo avvio
    tema::salva_scelta(&p.dati, Tema::Scuro).unwrap();
    let mut h = finestra(None);
    assert_eq!(h.state_mut().app().tema(), Tema::Scuro);
    h.get_by_label("Tema chiaro");
}

#[test]
fn tema_del_sistema_all_avvio() {
    let p = Prova::nuova();
    p.sistema(organizer_core::ambiente::Sistema::Windows);
    p.innesta("tema.registro", Some(0u32));
    let mut h = finestra(None);
    assert_eq!(h.state_mut().app().tema(), Tema::Scuro);
}

// tests/test_nuove_010.py::TestFinestraImpostazioni (la parte «riaperta da Apri con Organizer»)
#[test]
fn apri_cartella_arriva_alle_sezioni() {
    let p = Prova::nuova();
    let mut h = finestra(Some(p.d.clone()));
    let app = h.state_mut().app();
    assert_eq!(app.scheda_corrente().map(|s| s.titolo()), Some("Rinomina")); // prima voce del menu
    assert_eq!(prova_di(app).cartella, organizer_core::base::testo(&p.d));
    let s: &mut dyn Any = app.schede[3].as_mut();
    let rinomina = s.downcast_mut::<sezioni::rinomina::Rinomina>().unwrap();
    assert_eq!(rinomina.campi.testo("cartella"), p.d.display().to_string());
    // senza cartella: niente
    let mut h = finestra(None);
    assert_eq!(prova_di(h.state_mut().app()).cartella, "");
}

#[test]
fn valori_di_tutte_le_sezioni() {
    let p = Prova::nuova();
    let mut h = finestra(Some(p.d.clone()));
    let app = h.state_mut().app();
    let tutte = app.tutte_le_sezioni(false);
    assert!(tutte.contains_key("Prova") && tutte.contains_key("Analisi"));
    // i segnaposto non hanno campi; le sezioni vere si', con la cartella aperta
    assert!(!tutte.contains_key("Registro"));
    assert_eq!(tutte["Analisi"]["cartella"], p.d.display().to_string());
    let mut nuovi = Map::new();
    nuovi.insert("Prova".to_string(), serde_json::json!({"cartella": "altrove"}));
    nuovi.insert("Sposta".to_string(), serde_json::json!({"copia": true}));
    app.metti_tutte(&nuovi, true);
    assert_eq!(prova_di(app).cartella, "altrove");
    nuovi.insert("Prova".to_string(), serde_json::json!({"cartella": 5}));
    app.metti_tutte(&nuovi, true);
    assert_eq!(prova_di(app).cartella, "altrove"); // forma sbagliata: ignorato
}

#[test]
fn lavoro_con_barra_e_fine() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| prova_di(app).risultati.contains(&"fatto 5".to_string()));
    let app = h.state_mut().app();
    assert!(!app.finestra.occupato());
    assert_eq!(app.finestra.testo_stato(), "5 passi");
    h.get_by_label("5 passi");
}

#[test]
fn ferma_un_lavoro_lungo() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    {
        let s = prova_di(h.state_mut().app());
        s.passi = 100_000;
        s.pausa = Duration::from_millis(1);
    }
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| app.finestra.si_puo_fermare());
    // un altro lavoro mentre gira: avviso
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| app.finestra.dialogo().is_some());
    assert_eq!(
        h.state_mut().app().finestra.dialogo().map(|d| d.testo.clone()),
        Some(t("Aspetta che finisca il lavoro in corso."))
    );
    premi(&mut h, "OK");
    h.run_ok();
    premi(&mut h, "Ferma");
    aspetta(&mut h, |app| !app.finestra.occupato());
    let app = h.state_mut().app();
    assert!(app.finestra.testo_stato().starts_with("Fermato, risultato parziale. "), "{}", app.finestra.testo_stato());
}

#[test]
fn errore_del_lavoro_in_un_messaggio() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Errore");
    aspetta(&mut h, |app| app.finestra.dialogo().is_some());
    let app = h.state_mut().app();
    let d = app.finestra.dialogo().unwrap();
    assert_eq!((d.tipo, d.testo.as_str()), (TipoDialogo::Avviso, "scelta sbagliata"));
    assert_eq!(app.finestra.testo_stato(), "Errore di prova: errore");
    h.get_by_label("scelta sbagliata");
    premi(&mut h, "OK");
    h.run_ok();
    assert!(h.state_mut().app().finestra.dialogo().is_none());
}

#[test]
fn panic_del_lavoro_non_chiude_niente() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Panic nel lavoro");
    aspetta(&mut h, |app| app.finestra.dialogo().is_some());
    let d = h.state_mut().app().finestra.dialogo().map(|d| (d.tipo, d.testo.clone()));
    assert_eq!(d, Some((TipoDialogo::Errore, "panic: lavoro rotto apposta".to_string())));
    h.key_press(egui::Key::Escape); // Esc chiude l'avviso
    h.run_ok();
    assert!(h.state_mut().app().finestra.dialogo().is_none());
    // la finestra lavora ancora
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| prova_di(app).risultati.contains(&"fatto 5".to_string()));
}

#[test]
fn panic_nel_disegno_resta_nella_sezione() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Panic nel disegno");
    h.run_ok();
    h.run_ok();
    h.get_by_label("Prova: errore");
    h.get_by_label("panic: sezione rotta apposta");
    // il resto della finestra funziona: un'altra sezione, poi di nuovo la prova (riprova)
    premi(&mut h, "Rinomina");
    h.run_ok();
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Rinomina"));
    vai_alla_prova(&mut h);
    h.get_by_label("Lavoro");
}

#[test]
fn domanda_si_e_no() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Domanda");
    h.run_ok();
    h.get_by_label("Va bene?");
    premi(&mut h, &t("Sì"));
    h.run_ok();
    h.run_ok();
    assert_eq!(prova_di(h.state_mut().app()).risultati, ["sì"]);
    assert_eq!(h.state_mut().app().finestra.testo_stato(), "risposto sì");
    premi(&mut h, "Domanda");
    h.run_ok();
    premi(&mut h, &t("No"));
    h.run_ok();
    assert_eq!(prova_di(h.state_mut().app()).risultati, ["sì"]);
    // da tastiera: «Sì» ha il fuoco, Invio risponde
    premi(&mut h, "Domanda");
    h.run_ok();
    h.key_press(egui::Key::Enter);
    h.run_ok();
    h.run_ok();
    assert_eq!(prova_di(h.state_mut().app()).risultati, ["sì", "sì"]);
}

#[test]
fn informazioni_e_licenza() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    premi(&mut h, "Informazioni e licenza");
    h.run_ok();
    let testo = organizer_core::tf(INFORMAZIONI, &[&organizer_core::VERSIONE]);
    assert!(testo.starts_with(&format!("Master Organizer {} - open source", organizer_core::VERSIONE)));
    h.get_by_label(&testo);
    premi(&mut h, "OK");
    h.run_ok();
    assert!(h.query_by_label(&testo).is_none());
}

#[test]
fn informazioni_nei_cataloghi() {
    let _p = Prova::nuova();
    // la chiave e' quella di Python, carattere per carattere: c'e' nel catalogo inglese
    assert!(lingua::leggi_catalogo("en").contains_key(INFORMAZIONI));
}

#[test]
fn campo_cartella_con_sfoglia() {
    let p = Prova::nuova();
    p.innesta("finestra.scegli_cartella", Some(p.d.clone()));
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    premi(&mut h, "Sfoglia...");
    h.run_ok();
    let s = prova_di(h.state_mut().app());
    assert_eq!(s.cartella, organizer_core::base::testo(&p.d));
    assert_eq!(s.risultati, ["cartella cambiata"]);
}

#[test]
fn si_parte_dalla_home_e_le_tessere_aprono_le_sezioni() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Inizio"));
    // la tessera si chiama «titolo: aiuto»: e' diversa dalla voce del menu
    let guida = crate::guide::guida_di("Duplicati").unwrap();
    premi(&mut h, &format!("{}: {}", t("Duplicati"), t(guida)));
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Duplicati"));
    let (voce, ora) = {
        let app = h.state_mut().app();
        (app.menu.corrente, app.corrente())
    };
    assert_eq!(voce, Some(ora));
    // sotto il titolo di ogni sezione c'e' il suo aiuto
    h.get_by_label(&t(guida));
    // e dal menu si torna all'inizio
    premi(&mut h, &t("Inizio"));
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Inizio"));
}

#[test]
fn spazio_e_analisi_si_distinguono_nell_aiuto() {
    let spazio = crate::guide::guida_di("Spazio").unwrap();
    let analisi = crate::guide::guida_di("Analisi").unwrap();
    assert!(spazio.contains("DOVE") && analisi.contains("COSA"));
}

#[test]
fn l_aspetto_cambia_e_si_ricorda() {
    let p = Prova::nuova();
    let mut h = finestra(None);
    let app = h.state_mut().app();
    // (l'aspetto in uso e' uno solo per tutto il processo: qui si guarda solo cosa si ricorda)
    app.cambia_aspetto("oceano");
    assert_eq!(crate::tema::leggi_aspetto(&p.dati), crate::tema::Aspetto::Oceano);
    app.cambia_aspetto("sconosciuto"); // niente
    assert_eq!(crate::tema::leggi_aspetto(&p.dati), crate::tema::Aspetto::Oceano);
    app.cambia_aspetto("vetro");
    assert_eq!(crate::tema::leggi_aspetto(&p.dati), crate::tema::Aspetto::Vetro);
    // chiaro/scuro resta quello che era
    assert_eq!(crate::tema::leggi_scelta(&p.dati), app.tema());
}

/// Un file lasciato sulla finestra, come lo manda eframe.
#[derive(Debug)]
struct Lasciato(PathBuf);

impl egui::DroppedFile for Lasciato {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("non serve".into())
    }
}

#[test]
fn una_cartella_trascinata_va_nella_sezione_aperta() {
    let p = Prova::nuova();
    let mut h = finestra(None);
    // dalla Home: a tutte le sezioni, e si apre il primo strumento
    let file = p.file("dentro/a.txt", "x");
    h.input_mut().dropped_files.push(std::sync::Arc::new(Lasciato(file)));
    h.run_ok();
    let app = h.state_mut().app();
    assert_eq!(app.scheda_corrente().map(|s| s.titolo()), Some("Rinomina"));
    assert_eq!(prova_di(app).cartella, organizer_core::base::testo(&p.d.join("dentro")));
}

#[test]
fn ricerca_rapida_trova_per_titolo_e_per_aiuto() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    let app = h.state_mut().app();
    let titoli = |app: &App, q: &str| app.cerca_sezioni(q).iter().map(|&i| app.schede[i].titolo()).collect::<Vec<_>>();
    assert_eq!(titoli(app, "dupli"), ["Duplicati"]);
    // «Cestino» sta nell'aiuto di Pulizia e Spazio, non nel titolo
    let cestino = titoli(app, "cestino");
    assert!(cestino.contains(&"Pulizia") && cestino.contains(&"Spazio"), "{cestino:?}");
    assert!(titoli(app, "").len() >= 24);
    assert!(titoli(app, "zzzz").is_empty());
    // Ctrl+K apre, Invio sceglie la prima
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_ok();
    assert!(h.state_mut().app().ricerca.is_some());
    h.state_mut().app().ricerca = Some("tag".into());
    h.run_ok();
    h.key_press(egui::Key::Enter);
    h.run_ok();
    assert_eq!(h.state_mut().app().scheda_corrente().map(|s| s.titolo()), Some("Tag"));
    assert!(h.state_mut().app().ricerca.is_none());
}

// ---- aggiornamento dal programma: domanda, scarico, firma, installazione ----

mod aggiornamento {
    use std::sync::{Arc, Mutex};

    use organizer_core::ambiente::Sistema;
    use organizer_core::processo;
    use organizer_core::rete::ScaricaFinto;
    use organizer_core::versione::Risposta;
    use organizer_core::versione::aggiorna::{LanciaFinto, Tipo};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use sha2::{Digest, Sha256};

    use super::*;

    const PROGRAMMA: &[u8] = b"programma nuovo";

    fn hex(d: &[u8]) -> String {
        d.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Un Linux con file unico, un sito finto che da' `scaricato` e la firma di `PROGRAMMA`.
    fn prepara(p: &Prova, scaricato: &'static [u8]) -> (Risposta, Arc<Mutex<Vec<Vec<String>>>>, PathBuf) {
        let chiavi = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
        p.ambiente("ORGANIZER_VERSIONE_PROVA", Some("http://127.0.0.1:8099/versione.json"));
        p.ambiente("ORGANIZER_CHIAVE_PROVA", Some(&hex(chiavi.public_key().as_ref())));
        p.sistema(Sistema::Linux);
        p.innesta("aggiorna.radice", p.t.join("radice"));
        let exe = p.file("prog/organizer", "vecchio");
        p.innesta("aggiorna.eseguibile", exe.clone());
        let lanci: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let l = lanci.clone();
        let lancia: LanciaFinto = Arc::new(move |c: &[String]| {
            l.lock().unwrap().push(c.to_vec());
            Ok(())
        });
        p.innesta("aggiorna.lancia", lancia);
        let rete: ScaricaFinto = Arc::new(move |_r| Ok(scaricato.to_vec()));
        p.innesta("rete.scarica", rete);
        let sha = hex(&Sha256::digest(PROGRAMMA));
        let testo = organizer_core::versione::aggiorna::messaggio("9.0.0", Tipo::LinuxBinario, &sha);
        let mut r = Risposta { versione: "9.0.0".into(), ..Default::default() };
        r.firme.insert("linux-binario".into(), chiavi.sign(testo.as_bytes()).as_ref().to_vec());
        (r, lanci, exe)
    }

    #[test]
    fn avviso_con_le_novita_e_il_link_se_sono_tante() {
        let p = Prova::nuova();
        let (mut r, _lanci, _exe) = prepara(&p, PROGRAMMA);
        let voci = vec!["Prima cosa".to_string(), "Seconda cosa".to_string()];
        r.novita.insert("it".into(), organizer_core::versione::Novita { voci: voci.clone(), totale: 2 });
        let poche = crate::app::testo_novita(&r);
        assert!(poche.contains("• Prima cosa\n• Seconda cosa\n") && !poche.contains("github"), "{poche}");
        r.novita.insert("it".into(), organizer_core::versione::Novita { voci, totale: 7 });
        let mut h = finestra(None);
        h.state_mut().app().versione_trovata(Ok(Some(r)), true);
        h.run_ok();
        let d = testo_dialogo(&mut h);
        assert!(d.contains("• Seconda cosa") && d.contains("altre 5"), "{d}");
        assert!(d.contains("https://github.com/mawlll/master-organizer/releases/tag/v9.0.0"), "{d}");
        assert!(d.contains("Scaricarla e installarla adesso?"), "{d}");
        // senza novita' dal sito l'avviso resta quello di prima
        let (r, _l, _e) = prepara(&p, PROGRAMMA);
        assert_eq!(crate::app::testo_novita(&r), "");
    }

    fn testo_dialogo(h: &mut Harness<'static, Banco>) -> String {
        h.state_mut().app().finestra.dialogo().map(|d| d.testo.clone()).unwrap_or_default()
    }

    #[test]
    fn trovata_all_avvio_si_chiede_subito_e_una_volta_sola() {
        let p = Prova::nuova();
        let (r, _lanci, _exe) = prepara(&p, PROGRAMMA);
        let mut h = finestra(None);
        h.state_mut().app().versione_trovata(Ok(Some(r)), false);
        h.run_ok();
        let d = testo_dialogo(&mut h);
        assert!(d.contains("9.0.0") && d.contains("Scaricarla e installarla adesso?"), "{d}");
        premi(&mut h, &t("No"));
        h.run_ok();
        // detto di no: non si richiede, resta il pulsante in basso
        assert!(h.state_mut().app().finestra.dialogo().is_none());
        assert!(h.state_mut().app().nuova.is_some());
        // il ricontrollo ritrova la stessa versione: niente seconda domanda
        let r = h.state_mut().app().nuova.clone().unwrap();
        h.state_mut().app().versione_trovata(Ok(Some(r.clone())), false);
        h.run_ok();
        assert!(h.state_mut().app().finestra.dialogo().is_none());
        // una ancora piu' nuova invece si chiede
        let mut piu = r;
        piu.versione = "9.1.0".into();
        h.state_mut().app().versione_trovata(Ok(Some(piu)), false);
        h.run_ok();
        assert!(testo_dialogo(&mut h).contains("9.1.0"));
    }

    #[test]
    fn si_ricontrolla_ogni_sei_ore() {
        use std::time::{Duration, SystemTime};
        let prima = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let ore = |o: u64| prima + Duration::from_secs(o * 3600);
        assert!(!crate::app::da_ricontrollare(prima, ore(5)));
        assert!(crate::app::da_ricontrollare(prima, ore(6)));
        // orologio tornato indietro: si ricontrolla invece di aspettare chissa' quanto
        assert!(crate::app::da_ricontrollare(ore(6), prima));
    }

    #[test]
    fn si_scarica_si_controlla_e_si_installa() {
        let p = Prova::nuova();
        let (r, lanci, exe) = prepara(&p, PROGRAMMA);
        let mut h = finestra(None);
        h.state_mut().app().nuova = Some(r);
        h.state_mut().app().mostra_versione();
        h.run_ok();
        let d = testo_dialogo(&mut h);
        assert!(d.contains("9.0.0") && d.contains("Scaricarla e installarla adesso?"), "{d}");
        assert!(d.contains("sostituisce il suo file"), "{d}");
        // «No»: non parte niente
        premi(&mut h, &t("No"));
        h.run_ok();
        assert!(h.state_mut().app().aggiorna_arriva.is_none());
        assert_eq!(std::fs::read(&exe).unwrap(), b"vecchio");
        // «Si'»: scaricato, firmato, sostituito e riaperto
        h.state_mut().app().mostra_versione();
        h.run_ok();
        premi(&mut h, &t("Sì"));
        aspetta(&mut h, |a| a.aggiorna_arriva.is_none());
        assert_eq!(std::fs::read(&exe).unwrap(), PROGRAMMA);
        assert_eq!(lanci.lock().unwrap().last().unwrap(), &[exe.to_string_lossy().into_owned()]);
        assert_eq!(h.state_mut().app().finestra.testo_stato(), t("Aggiornamento installato: chiudo."));
    }

    #[test]
    fn file_con_firma_che_non_torna_non_si_apre() {
        let p = Prova::nuova();
        let (r, lanci, exe) = prepara(&p, b"programma cambiato per strada");
        let mut h = finestra(None);
        h.state_mut().app().nuova = Some(r);
        h.state_mut().app().mostra_versione();
        h.run_ok();
        premi(&mut h, &t("Sì"));
        aspetta(&mut h, |a| a.aggiorna_arriva.is_none());
        h.run_ok();
        assert_eq!(std::fs::read(&exe).unwrap(), b"vecchio");
        assert!(lanci.lock().unwrap().is_empty());
        let d = testo_dialogo(&mut h);
        assert!(d.contains(&t("Aggiornamento non riuscito: la firma del file non torna. L'ho cancellato.")), "{d}");
        assert!(!organizer_core::versione::aggiorna::cartella().join("Master-Organizer-9.0.0-linux-x86_64").exists());
    }

    #[test]
    fn senza_firma_sul_sito_si_apre_la_pagina() {
        let p = Prova::nuova();
        let (mut r, _lanci, _exe) = prepara(&p, PROGRAMMA);
        r.firme.clear();
        let aperti: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let a = aperti.clone();
        let apri: processo::ApriFinto = Arc::new(move |p: &Path| {
            a.lock().unwrap().push(p.to_path_buf());
            Ok(())
        });
        p.innesta("processo.apri", apri);
        let mut h = finestra(None);
        h.state_mut().app().nuova = Some(r);
        h.state_mut().app().mostra_versione();
        h.run_ok();
        let d = testo_dialogo(&mut h);
        assert!(d.contains("Aprire la pagina per scaricarla?") && d.contains("non si aggiorna da sola"), "{d}");
        premi(&mut h, &t("Sì"));
        h.run_ok();
        assert_eq!(aperti.lock().unwrap().len(), 1);
    }
}

/// «alla fine: suono» suona anche con un errore e mai se fermato; «chiudi» lascia il tempo di
/// annullare e con un errore non chiude.
#[test]
fn alla_fine_suono_e_chiudi() {
    use crate::banco;
    use crate::sezioni::servizi::ServiziApi;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let p = Prova::nuova();
    let suoni = Arc::new(AtomicUsize::new(0));
    let s2 = suoni.clone();
    let finto: organizer_core::suono::Finto = Arc::new(move || {
        s2.fetch_add(1, Ordering::SeqCst);
    });
    p.innesta("suono.fine_lavoro", finto);
    let mut h = banco::apri("ServiziApi");
    let lavoro = |h: &mut _, scelta: AllaFine, male: bool, ferma: bool| {
        banco::usa::<ServiziApi, _>(h, |_, f| {
            f.in_fondo::<ServiziApi, ()>(
                "Prova",
                true,
                move |_, _| {
                    std::thread::sleep(Duration::from_millis(50));
                    if male { Err(organizer_core::base::Errore::valore("rotto")) } else { Ok(()) }
                },
                |_, (), _| {},
            );
            f.alla_fine = Some(scelta);
            if ferma {
                f.ferma();
            }
        });
        banco::aspetta(h);
        h.step();
        banco::usa::<ServiziApi, _>(h, |_, f| f.in_uscita.map(|(a, _)| a))
    };
    assert_eq!(lavoro(&mut h, AllaFine::Suona, false, false), None);
    assert_eq!(suoni.load(Ordering::SeqCst), 1);
    assert_eq!(lavoro(&mut h, AllaFine::Suona, false, true), None);
    assert_eq!(suoni.load(Ordering::SeqCst), 1, "fermato: niente suono");
    assert_eq!(lavoro(&mut h, AllaFine::Chiudi, false, false), Some(AllaFine::Chiudi), "prima il tempo per annullare");
    banco::premi(&mut h, &t("Annulla"));
    assert!(banco::usa::<ServiziApi, _>(&mut h, |_, f| f.in_uscita.is_none()));
    assert_eq!(lavoro(&mut h, AllaFine::Suona, true, false), None);
    assert_eq!(suoni.load(Ordering::SeqCst), 2, "suona anche con un errore");
    banco::ok(&mut h);
    assert_eq!(lavoro(&mut h, AllaFine::Chiudi, true, false), None, "con un errore resta aperto");
}

/// La X della finestra chiede se chiudere o restare come icona; con la scelta fissa «chiudi» no.
#[test]
fn la_x_chiede_se_chiudere_o_restare_come_icona() {
    use crate::banco;
    let _p = Prova::nuova();
    if !crate::vassoio::disponibile() {
        return;
    }
    crate::vassoio::imposta_nascondibile(true);
    let mut h = banco::apri("Impostazioni");
    let x = |h: &mut banco::Finestra| {
        let radice = egui::ViewportId::ROOT;
        h.input_mut().viewports.entry(radice).or_default().events.push(egui::ViewportEvent::Close);
        h.step();
        h.input_mut().viewports.entry(radice).or_default().events.clear();
        h.run_ok();
    };
    x(&mut h);
    assert!(banco::messaggio(&mut h).is_some_and(|m| m.starts_with("Vuoi chiudere")));
    banco::premi(&mut h, "Lascia aperto");
    assert_eq!(banco::messaggio(&mut h), None);
    organizer_core::impostazioni::metti_generale("chiusura", "chiudi".into()).unwrap();
    x(&mut h);
    assert_eq!(banco::messaggio(&mut h), None);
}

/// La scheda video si interrompe (vedi `ripresa`): senza lavori si riparte subito, con un lavoro
/// quando finisce, e chi ha chiesto di uscire esce.
#[test]
fn scheda_video_persa_si_riparte_quando_non_c_e_niente_in_corso() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.perdi_scheda(&ctx);
    assert!(!app.nascosta, "niente in corso: la finestra non fa in tempo a sparire");
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Riparti);

    // con un lavoro si aspetta, anche se intanto si chiede di uscire
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    {
        let s = prova_di(h.state_mut().app());
        s.passi = 100_000;
        s.pausa = Duration::from_millis(1);
    }
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| app.finestra.si_puo_fermare());
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.perdi_scheda(&ctx);
    assert!(app.nascosta && app.lavoro_interrotto);
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Aspetta);
    app.esci_davvero = true;
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Aspetta, "il lavoro non si interrompe");
    app.esci_davvero = false;
    app.finestra.ferma();
    let inizio = Instant::now();
    while app.finestra.occupato() {
        app.giro(&ctx);
        assert!(inizio.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Riparti);
    app.esci_davvero = true;
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Esci);
}

/// Nell'area di notifica nessuno guarda la finestra: si riparte solo quando la si chiede.
#[test]
fn scheda_video_persa_nell_area_di_notifica() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.nascosta = true;
    app.perdi_scheda(&ctx);
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Aspetta);
    app.mostra_finestra(&ctx);
    assert!(app.nascosta, "quella vecchia non si mostra piu'");
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Riparti);
}

/// La copia nuova torna sulla stessa sezione e dice perche' si e' riaperta e com'e' finito il lavoro.
#[test]
fn la_copia_nuova_riprende_da_dov_era_l_altra() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let app = h.state_mut().app();
    app.riprendi(&crate::ripresa::Stato { sezione: "Prova".into(), ..Default::default() });
    assert_eq!(app.scheda_corrente().map(|s| s.sezione()), Some("Prova"));
    assert_eq!(app.stato_da_riprendere().sezione, "Prova");
    assert!(app.finestra.dialogo().is_none(), "per i permessi di amministratore non si dice niente");
    app.riprendi(&crate::ripresa::Stato { sezione: "Sposta".into(), lavoro: "12 file".into(), scheda: true, ..Default::default() });
    assert_eq!(app.scheda_corrente().map(|s| s.sezione()), Some("Sposta"));
    let testo = app.finestra.dialogo().map(|d| d.testo.clone()).unwrap_or_default();
    assert!(testo.ends_with("Il lavoro in corso è finito prima di riaprire: 12 file"), "{testo}");
    // una sezione che non c'e' piu' non cambia niente
    app.riprendi(&crate::ripresa::Stato { sezione: "Tolta".into(), ..Default::default() });
    assert_eq!(app.scheda_corrente().map(|s| s.sezione()), Some("Sposta"));
}

/// A scheda persa la finestra non c'e' piu': fermare un lavoro, annullare lo spegnimento e «alla fine»
/// passano dall'icona.
#[test]
fn scheda_video_persa_si_esce_e_si_annulla_dall_icona() {
    let p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    {
        let s = prova_di(h.state_mut().app());
        s.passi = 100_000;
        s.pausa = Duration::from_millis(1);
    }
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| app.finestra.si_puo_fermare());
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.perdi_scheda(&ctx);
    // «Esci», confermato: il lavoro si ferma e si esce appena ha finito
    assert_eq!(app.mossa(&ctx, false, true), Mossa::Aspetta);
    assert!(app.ferma_scarico.load(std::sync::atomic::Ordering::Relaxed), "anche lo scarico si ferma");
    let inizio = Instant::now();
    while app.finestra.occupato() {
        app.giro(&ctx);
        assert!(inizio.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.mossa(&ctx, false, false), Mossa::Esci);

    // il conto alla rovescia trattiene, un clic lo annulla e riapre
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    let spegni = AllaFine::Computer(Azione::Spegni);
    app.perdi_scheda(&ctx);
    app.finestra.in_uscita = Some((spegni, Instant::now()));
    assert_eq!(app.mossa(&ctx, false, false), Mossa::Aspetta);
    assert!(app.uscita_detta);
    assert_eq!(app.mossa(&ctx, true, false), Mossa::Riparti);
    assert!(app.finestra.in_uscita.is_none() && !app.uscita_detta);

    // scaduto: si chiude, o si spegne, e non si riapre niente
    let Some(passato) = Instant::now().checked_sub(Duration::from_secs(120)) else { return };
    let finto: organizer_core::processo::EseguiFinto =
        std::sync::Arc::new(|_, _| Ok(organizer_core::processo::Uscita { codice: Some(0), out: String::new(), err: String::new() }));
    p.innesta("processo.esegui", finto);
    for azione in [AllaFine::Chiudi, spegni] {
        (app.da_riaprire, app.esci_davvero) = (true, false);
        app.finestra.in_uscita = Some((azione, passato));
        app.giro_uscita(&ctx);
        assert_eq!(app.mossa(&ctx, false, false), Mossa::Esci, "{azione:?}");
    }
}

/// «Apri» (icona, o il programma rilanciato) a scheda persa vale piu' di un'uscita chiesta prima e del
/// conto alla rovescia; la cartella di «Apri con Organizer» la apre la copia nuova.
#[test]
fn scheda_video_persa_aprire_vale_piu_di_uscire() {
    let p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.perdi_scheda(&ctx);
    app.esci_davvero = true;
    app.finestra.in_uscita = Some((AllaFine::Chiudi, Instant::now()));
    app.apri_finestra(&ctx, Some(&p.d));
    assert!(app.da_riaprire && !app.esci_davvero && app.finestra.in_uscita.is_none());
    // aperta di nuovo senza cartella: quella chiesta resta
    app.apri_finestra(&ctx, None);
    let stato = app.stato_completo();
    assert_eq!(stato.cartella, p.d.display().to_string());
    assert_eq!(app.giro_scheda_persa(&ctx), Mossa::Riparti);

    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    let app = h.state_mut().app();
    app.riprendi(&crate::ripresa::Stato { sezione: "Prova".into(), ..stato });
    assert_eq!(prova_di(app).cartella, p.d.display().to_string());
}

/// «Impostazioni» dal tasto destro di un widget resta scritto finche' la sezione non si disegna, e a
/// scheda persa non si disegna: vale una volta, poi «Esci» non si annulla.
#[test]
fn scheda_video_persa_le_impostazioni_del_widget_valgono_una_volta() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.perdi_scheda(&ctx);
    app.apri_impostazioni_widget(&ctx);
    assert!(app.da_riaprire);
    assert_eq!(app.stato_da_riprendere().sezione, "Widget");
    app.esci_davvero = true;
    app.apri_impostazioni_widget(&ctx);
    assert!(app.esci_davvero, "chi esce esce");
}

/// La scheda si perde nello stesso giro in cui il lavoro finisce, o in cui si e' premuto «Esci».
#[test]
fn scheda_video_persa_nel_giro_in_cui_succede_altro() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.persa_nel_giro(&ctx, true);
    assert!(app.lavoro_interrotto, "finito in questo giro: l'esito si dice lo stesso");

    let mut h = finestra(None);
    vai_alla_prova(&mut h);
    {
        let s = prova_di(h.state_mut().app());
        s.passi = 100_000;
        s.pausa = Duration::from_millis(1);
    }
    premi(&mut h, "Lavoro");
    aspetta(&mut h, |app| app.finestra.si_puo_fermare());
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    (app.nascosta, app.esci_davvero) = (true, true); // «Esci» dall'icona, letto nel giro della perdita
    app.persa_nel_giro(&ctx, true);
    assert_eq!(app.mossa(&ctx, false, true), Mossa::Aspetta);
    let inizio = Instant::now();
    while app.finestra.occupato() {
        app.giro(&ctx);
        assert!(inizio.elapsed() < Duration::from_secs(20), "«Esci» deve fermare il lavoro");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.mossa(&ctx, false, false), Mossa::Esci);
}

/// Una sezione che riporta la finestra davanti (dopo il login nel browser): non e' piu' nascosta, e se
/// poi la scheda si perde si riapre.
#[test]
fn in_primo_piano_la_finestra_non_e_piu_nascosta() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    app.nascondi_finestra(&ctx);
    app.finestra.in_primo_piano();
    app.giro(&ctx);
    assert!(!app.nascosta);
    app.nascondi_finestra(&ctx);
    app.perdi_scheda(&ctx);
    app.finestra.in_primo_piano();
    app.giro(&ctx);
    assert!(app.nascosta && !app.da_riaprire, "a scheda persa resta com'e'");
}

/// Chi ha gia' visto la finestra non si sente chiedere i permessi riaprendola dall'icona.
#[test]
fn i_permessi_si_chiedono_solo_alla_prima_apertura() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let ctx = h.ctx.clone();
    let app = h.state_mut().app();
    assert!(app.vista);
    app.nascondi_finestra(&ctx);
    assert!(app.nascosta && app.vista);
    app.vista = false; // partita nell'area di notifica
    app.mostra_finestra(&ctx);
    assert!(!app.nascosta && app.vista);
}

/// Un messaggio che nessuno ha letto (il motivo di un errore) passa alla copia nuova; le domande no.
#[test]
fn i_messaggi_non_letti_passano_alla_copia_nuova() {
    let _p = Prova::nuova();
    let mut h = finestra(None);
    h.run_ok();
    let app = h.state_mut().app();
    app.riprendi(&crate::ripresa::Stato { scheda: true, remoto: true, scatti: true, messaggi: "Sposta: disco pieno".into(), ..Default::default() });
    let testo = app.finestra.dialogo().map(|d| d.testo.clone()).unwrap_or_default();
    assert!(testo.contains("La registrazione degli scatti si è fermata"), "{testo}");
    assert!(testo.contains("Il Remoto era acceso") && testo.ends_with("\n\nSposta: disco pieno"), "{testo}");
    app.finestra.errore("Converti", "file negato");
    app.finestra.chiedi_per(0, "Converti", "Continuare?", |_, _| {});
    // persa di nuovo prima che qualcuno legga: lo stesso avviso non si ripete dentro se stesso
    let m = app.messaggi_da_leggere();
    assert!(m.starts_with("Il Remoto era acceso") && m.ends_with("Sposta: disco pieno\n\nConverti: file negato"), "{m}");
    app.finestra.errore("Converti", "x".repeat(5000));
    assert_eq!(app.messaggi_da_leggere().chars().count(), MESSAGGI_MASSIMI);
}
