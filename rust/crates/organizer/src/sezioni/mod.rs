// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! L'elenco delle sezioni della finestra, nell'ordine delle schede di Python
//! (`for cls in (programmi, SchedaRinomina, ...)` in `App.__init__`).
//!
//! Per aggiungere una sezione vera: scrivi il suo tipo (che implementa `scheda::Scheda`) in un
//! file di questa cartella e mettilo in [`tutte`] al posto del suo segnaposto (vedi SEZIONI.md).

pub mod analisi;
pub mod archivi;
pub mod avviso_giochi;
pub mod avvio_programmi;
pub mod backup;
pub mod bloccati;
pub mod browser;
pub mod clic;
pub mod confronto;
pub mod disco;
pub mod duplicati;
pub mod filigrana;
pub mod home;
pub mod immagini;
pub mod impostazioni;
pub mod informazioni;
pub mod impronte;
pub mod aggiornamenti_auto;
pub mod installati;
pub mod integrita;
pub mod media;
pub mod musica;
pub mod nomi;
pub mod ocr;
pub mod osserva;
pub mod pdf;
pub mod pianifica;
pub mod programmi;
pub mod protetta;
pub mod pulizia;
pub mod rapporto;
pub mod dispositivi;
pub mod recupera;
pub mod registro;
pub mod remoto;
pub mod monitor;
pub mod desktop;
pub mod rete;
pub mod rinomina;
pub mod salute;
pub mod salvataggio;
pub mod scadenze;
pub mod giochi;
pub mod gratis;
pub mod prestazioni;
pub mod scatti;
pub mod scheda_pc;
pub mod segnaposto;
pub mod sincronizza;
pub mod spazio;
pub mod servizi;
pub mod spotify;
pub mod sposta;
pub mod uguali;
pub mod upscaler;
pub mod sposta_programmi;
pub mod tag;
pub mod temporanei;
pub mod trasloco;
pub mod video;

#[cfg(any(test, feature = "diagnostica"))]
pub mod prova;

use organizer_core::ambiente;
use organizer_core::tf;

use crate::scheda::Scheda;
use segnaposto::Segnaposto;

/// Il testo di stato, con in coda quanti file solo cloud (OneDrive, iCloud...) non sono stati letti
/// perche' leggerli li scaricherebbe. Con zero saltati il testo resta com'e'. `saltati` si legge nel
/// filo del lavoro, subito dopo il lavoro: `organizer_core::nuvola::saltati()`.
pub fn con_cloud(testo: String, saltati: usize) -> String {
    if saltati == 0 {
        return testo;
    }
    format!("{testo} {}", tf("{0} file solo cloud saltati (non scaricati).", &[&saltati]))
}

/// (titolo, nome per i salvataggi) delle sezioni di Python, nell'ordine delle schede.
/// «Programmi» su Windows e' `SchedaProgrammi`, altrove `SchedaProgrammiLinux`.
pub fn elenco_python() -> Vec<(&'static str, &'static str)> {
    let programmi = if ambiente::windows() { "Programmi" } else { "ProgrammiLinux" };
    vec![
        ("Inizio", "Home"),
        ("Programmi", programmi),
        ("Programmi installati", "Installati"),
        ("Rinomina", "Rinomina"),
        ("Duplicati", "Duplicati"),
        ("Sposta e smista", "Sposta"),
        ("Sincronizza", "Sincronizza"),
        ("Backup", "Backup"),
        ("Pulizia", "Pulizia"),
        ("Integrità", "Integrita"),
        ("Impronte", "Impronte"),
        ("Archivi", "Archivi"),
        ("Nomi problematici", "Nomi"),
        ("PDF e fumetti", "Pdf"),
        ("Media", "Media"),
        ("Tag", "Tag"),
        ("Immagini", "Immagini"),
        ("Converti video", "Video"),
        ("Converti audio", "Audio"),
        ("Analisi", "Analisi"),
        ("Confronto", "Confronto"),
        ("Spazio", "Spazio"),
        ("Disco", "Disco"),
        ("Osserva", "Osserva"),
        ("Pianifica", "Pianifica"),
        ("Cartella protetta", "Protetta"),
        ("PDF ricercabili", "Ocr"),
        ("Filigrana", "Filigrana"),
        ("Libreria musicale", "Musica"),
        ("Posta", "Posta"),
        ("Spotify", "Spotify"),
        ("File scaricati", "FileScaricati"),
        ("Servizi con API", "ServiziApi"),
        ("Altri servizi", "AltriServizi"),
        ("Scadenze", "Scadenze"),
        ("Aggiornamenti automatici", "AggiornamentiAuto"),
        ("Clic e macro", "Clic"),
        ("Giochi installati", "Giochi"),
        ("Giochi gratis", "Gratis"),
        ("Prestazioni nei giochi", "Prestazioni"),
        ("DLSS e FSR", "Upscaler"),
        ("Scatti nei giochi", "Scatti"),
        ("Rapporto mensile", "Rapporto"),
        ("Scheda del PC", "SchedaPc"),
        ("Rete", "Rete"),
        ("Remoto", "Remoto"),
        ("Monitor hardware", "Monitor"),
        ("Widget", "Widget"),
        ("Salute dei dischi", "Salute"),
        ("Salva da un disco", "Salvataggio"),
        ("Driver e controller", "Dispositivi"),
        ("Recupera file", "Recupera"),
        ("Programmi all'avvio", "AvvioProgrammi"),
        ("Temporanei e cache", "Temporanei"),
        ("Browser", "Browser"),
        ("File bloccati", "Bloccati"),
        ("Trasloco PC", "Trasloco"),
        ("Sposta programmi", "SpostaProgrammi"),
        ("Registro", "Registro"),
        ("Impostazioni", "Impostazioni"),
        ("Informazioni", "Informazioni"),
    ]
}

/// La sezione scritta in Rust con questo nome di salvataggio, se c'e' gia'.
fn vera(sezione: &str) -> Option<Box<dyn Scheda>> {
    Some(match sezione {
        "Home" => Box::new(home::Home::default()),
        "Analisi" => Box::new(analisi::Analisi::default()),
        "Confronto" => Box::new(confronto::Confronto::default()),
        "Spazio" => Box::new(spazio::Spazio::default()),
        "Disco" => Box::new(disco::Disco::default()),
        "Osserva" => Box::new(osserva::Osserva::default()),
        "Pianifica" => Box::new(pianifica::Pianifica::default()),
        "Registro" => Box::new(registro::Registro::default()),
        "Impostazioni" => Box::new(impostazioni::Impostazioni::default()),
        "Informazioni" => Box::new(informazioni::Informazioni),
        "Programmi" => Box::new(programmi::Programmi::winget()),
        "ProgrammiLinux" => Box::new(programmi::Programmi::linux()),
        "Installati" => Box::new(installati::Installati::default()),
        "Integrita" => Box::new(integrita::Integrita::default()),
        "Impronte" => Box::new(impronte::Impronte::default()),
        "Archivi" => Box::new(archivi::Archivi::default()),
        "Sposta" => Box::new(sposta::Sposta::default()),
        "Sincronizza" => Box::new(sincronizza::Sincronizza::default()),
        "Backup" => Box::new(backup::Backup::default()),
        "Pulizia" => Box::new(pulizia::Pulizia::default()),
        "Immagini" => Box::new(immagini::Immagini::default()),
        "Nomi" => Box::new(nomi::Nomi::default()),
        "Rinomina" => Box::new(rinomina::Rinomina::default()),
        "Duplicati" => Box::new(duplicati::Duplicati::default()),
        "Pdf" => Box::new(pdf::Pdf::default()),
        "Media" => Box::new(media::Media::default()),
        "Tag" => Box::new(tag::TagSezione::default()),
        "Video" => Box::new(video::Video::default()),
        "Audio" => Box::new(video::Video::audio()),
        "Protetta" => Box::new(protetta::Protetta::default()),
        "Ocr" => Box::new(ocr::Ocr::default()),
        "Filigrana" => Box::new(filigrana::Filigrana::default()),
        "Musica" => Box::new(musica::Musica::default()),
        "Posta" => Box::new(servizi::Posta::default()),
        "Spotify" => Box::new(spotify::Spotify::default()),
        "FileScaricati" => Box::new(servizi::FileScaricati::default()),
        "ServiziApi" => Box::new(servizi::ServiziApi::default()),
        "AltriServizi" => Box::new(servizi::AltriServizi::default()),
        "Scadenze" => Box::new(scadenze::Scadenze::default()),
        "AggiornamentiAuto" => Box::new(aggiornamenti_auto::AggiornamentiAuto::default()),
        "Clic" => Box::new(clic::Clic::default()),
        "Giochi" => Box::new(giochi::Giochi::default()),
        "Gratis" => Box::new(gratis::Gratis::default()),
        "Prestazioni" => Box::new(prestazioni::Prestazioni::default()),
        "Upscaler" => Box::new(upscaler::Upscaler::default()),
        "Scatti" => Box::new(scatti::Scatti::default()),
        "Rapporto" => Box::new(rapporto::RapportoMensile::default()),
        "SchedaPc" => Box::new(scheda_pc::SchedaPc::default()),
        "Rete" => Box::new(rete::Rete::default()),
        "Remoto" => Box::new(remoto::Remoto::default()),
        "Monitor" => Box::new(monitor::Monitor::default()),
        "Widget" => Box::new(desktop::Desktop::default()),
        "Salute" => Box::new(salute::Salute::default()),
        "Salvataggio" => Box::new(salvataggio::Salvataggio::default()),
        "Dispositivi" => Box::new(dispositivi::Dispositivi::default()),
        "Recupera" => Box::new(recupera::Recupera::default()),
        "AvvioProgrammi" => Box::new(avvio_programmi::AvvioProgrammi::default()),
        "Temporanei" => Box::new(temporanei::Temporanei::default()),
        "Browser" => Box::new(browser::Browser::default()),
        "Bloccati" => Box::new(bloccati::Bloccati::default()),
        "Trasloco" => Box::new(trasloco::Trasloco::default()),
        "SpostaProgrammi" => Box::new(sposta_programmi::SpostaProgrammi::default()),
        _ => return None,
    })
}

/// Tutte le sezioni della finestra. Per ora quelle non ancora scritte in Rust sono segnaposto
/// (titolo e posto nel menu, niente dentro).
pub fn tutte() -> Vec<Box<dyn Scheda>> {
    let schede: Vec<Box<dyn Scheda>> = elenco_python()
        .into_iter()
        .map(|(titolo, sezione)| vera(sezione).unwrap_or_else(|| Box::new(Segnaposto::new(titolo, sezione))))
        .collect();
    // prove vere: la sezione di prova si vede solo se chiesta (ORGANIZER_PROVA=1)
    #[cfg(feature = "diagnostica")]
    let schede = {
        let mut schede = schede;
        if ambiente::variabile_piena("ORGANIZER_PROVA").is_some() {
            schede.push(Box::new(prova::Prova::default()));
        }
        schede
    };
    schede
}
