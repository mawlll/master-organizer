// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Converti video e Converti audio: due sezioni separate con lo stesso motore.
//! Video: da un formato all'altro (MP4 H.264/H.265, WebM, MKV, GIF) con qualita' e risoluzione.
//! Audio: MP3, M4A, Opus, OGG, FLAC, WAV con qualita', tag e copertina; a scelta anche l'audio
//! dei video. In cima a tutte e due la scheda di FFmpeg, come in Waves: stato, installazione
//! verificata, controllo degli aggiornamenti (anche da solo, una volta al giorno),
//! aggiornamento, rimozione, fonte e licenza a vista.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use std::collections::HashMap;
use organizer_core::video::{Flusso, Scelta};
use organizer_core::analisi::misura;
use organizer_core::ffmpeg::{self, Controllo, Stato};
use organizer_core::lingua::segna;
use organizer_core::video::{
    self, FORMATI, FORMATI_AUDIO, Formato, LIMITI, Limite, Opzioni, Programmi, QUALITA, RISOLUZIONI, Rapporto, abav1, anteprima, cd, disco, info,
    mkvmerge, strumento,
};
use organizer_core::video::strumento::Strumento;
use organizer_core::{ambiente, impostazioni, processo, t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

const TITOLO: &str = "Converti video";
const TITOLO_AUDIO: &str = "Converti audio";

/// Cosa si sa degli aggiornamenti di FFmpeg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aggiornamento {
    NonControllato,
    Nuova(String),
    Aggiornato,
    /// «non ho potuto controllare»: il perche'
    Errore(String),
}

pub struct Video {
    pub campi: Campi,
    pub tab: Tabella<PathBuf>,
    /// lo stato di FFmpeg; None = non ancora letto
    pub ff: Option<Stato>,
    pub agg: Aggiornamento,
    /// «Controlla da solo una volta al giorno»
    pub automatico: bool,
    /// true = la sezione «Converti audio»
    pub audio: bool,
    letto: bool,
    /// ab-av1 (qualita' automatica); None = non ancora letto
    pub ab: Option<abav1::Stato>,
    /// mkvmerge di MKVToolNix, se c'e'
    pub mkv: Option<PathBuf>,
    /// l'anteprima aperta
    pub anteprima: Option<Anteprima>,
    /// gli strumenti dei dischi (tsMuxer, dvdauthor, xorriso, cyanrip, wodim) e dove stanno
    pub dischi: Vec<(&'static Strumento, strumento::Stato)>,
    /// la finestra «Info»: (nome del file, testo)
    pub info: Option<(String, String)>,
    /// le tracce scelte per i singoli file
    pub scelte: HashMap<PathBuf, Scelta>,
    /// la finestra «Tracce» aperta
    pub tracce: Option<SceltaTracce>,
}

/// La finestra delle tracce di un file: cosa c'e' e cosa e' spuntato.
pub struct SceltaTracce {
    pub file: PathBuf,
    pub elenco: Vec<Flusso>,
    pub tieni: Vec<bool>,
    /// la traccia audio che parte da sola (numero `0:a:N`)
    pub predefinita: Option<usize>,
}

/// Gli strumenti dei dischi, nell'ordine in cui si mostrano.
pub const STRUMENTI_DISCO: [&Strumento; 5] =
    [&strumento::TSMUXER, &strumento::DVDAUTHOR, &strumento::XORRISO, &strumento::CYANRIP, &strumento::WODIM];

/// Il fotogramma (o la copertina) di un file, in una finestrella.
pub struct Anteprima {
    pub nome: String,
    /// (larghezza, altezza, RGBA); None = niente immagine
    pub pixel: Option<(u32, u32, Vec<u8>)>,
    trama: Option<egui::TextureHandle>,
    pub aperta: bool,
}

impl Default for Video {
    fn default() -> Self {
        Video::nuova(false)
    }
}

impl Video {
    /// La sezione «Converti audio».
    pub fn audio() -> Self {
        Video::nuova(true)
    }

    fn nuova(audio: bool) -> Self {
        let voci_formato: Vec<&'static str> =
            if audio { FORMATI_AUDIO.iter().map(|(_, n)| *n).collect() } else { FORMATI.iter().map(|(_, n)| *n).collect() };
        let voci_ris: Vec<&'static str> = RISOLUZIONI.iter().map(|(_, n)| *n).collect();
        let voci_limite: Vec<&'static str> = LIMITI.iter().map(|(_, n)| *n).collect();
        let campi = Campi::nuovi()
            .con_testo("cartella", "")
            .con_spunta("sotto", true)
            .con_spunta("dai_video", false)
            .con_scelta("formato", &voci_formato)
            .con_scelta("qualita", &QUALITA)
            .con_scelta("risoluzione", &voci_ris)
            .con_scelta("limite", &voci_limite)
            .con_testo("limite_gb", "")
            .con_testo("arrivo", "")
            .con_spunta("elimina", false)
            .con_spunta("scheda", false)
            .con_spunta("volume", false)
            .con_spunta("vmaf", false)
            .con_spunta("ntsc", false)
            .con_testo("unita", cd::unita_predefinita())
            .con_spunta("in_rete", false)
            .con_testo("da_masterizzare", "")
            .con_spunta("audio_originale", false)
            .con_spunta("sdr", true)
            // cambia cosa si spunta alla ricerca: cambiarlo chiede di cercare di nuovo
            .con_spunta("serie", false)
            .con_testo("stagione", "1")
            .con_testo("episodio", "1")
            .non_ricordare(&["da_masterizzare"])
            // l'elenco dipende solo da cartella, sottocartelle e (audio) «anche i video»
            .fuori_firma(&[
                "formato", "qualita", "risoluzione", "limite", "limite_gb", "arrivo", "elimina", "scheda", "volume", "vmaf", "ntsc", "unita", "in_rete",
                "da_masterizzare", "audio_originale", "sdr", "stagione", "episodio",
            ]);
        let automatico =
            impostazioni::leggi().get("ffmpeg_controllo_automatico").and_then(serde_json::Value::as_bool) != Some(false);
        let prima = if audio { "file" } else { segna("video") };
        Video {
            campi,
            tab: Tabella::new(&[prima, "dimensione", "esito"], &[560.0, 90.0, 320.0]),
            ff: None,
            agg: Aggiornamento::NonControllato,
            automatico,
            audio,
            letto: false,
            ab: None,
            mkv: None,
            anteprima: None,
            dischi: Vec::new(),
            info: None,
            scelte: HashMap::new(),
            tracce: None,
        }
    }

    pub fn opzioni(&self) -> Opzioni {
        let i = self.campi.indice("formato");
        let qualita = self.campi.indice("qualita");
        let limite_scelto = self.limite_scelto();
        if self.audio {
            let formato = FORMATI_AUDIO.get(i).map_or(Formato::Mp3, |(f, _)| *f);
            let limite = limite_scelto.filter(|_| formato.limite_possibile());
            return Opzioni { formato, qualita, volume: self.campi.spunta("volume"), limite, ..Default::default() };
        }
        let formato = FORMATI.get(i).map_or(Formato::Mp4H264, |(f, _)| *f);
        let altezza = RISOLUZIONI.get(self.campi.indice("risoluzione")).and_then(|(h, _)| *h);
        let limite = limite_scelto.filter(|_| formato.limite_possibile());
        // con la dimensione massima conta la precisione: sempre il processore
        let scheda = self.campi.spunta("scheda") && formato.codec().is_some() && limite.is_none();
        Opzioni {
            formato,
            qualita,
            altezza,
            scheda,
            volume: self.campi.spunta("volume") && formato.volume_possibile(),
            // la qualita' automatica e' del processore: con la scheda non si usa
            vmaf: self.campi.spunta("vmaf") && !scheda && formato.codificatore_cpu().is_some(),
            ntsc: self.campi.spunta("ntsc") && formato.dvd(),
            limite,
            audio_originale: self.campi.spunta("audio_originale") && formato.codec().is_some(),
            sdr: self.campi.spunta("sdr"),
        }
    }

    /// True se nel menu c'e' «dimensione scelta, in GB».
    fn limite_in_gb(&self) -> bool {
        LIMITI.get(self.campi.indice("limite")).and_then(|(l, _)| *l) == Some(Limite::Byte(0))
    }

    /// La dimensione massima scelta; in GB solo se il numero scritto e' valido.
    fn limite_scelto(&self) -> Option<Limite> {
        match LIMITI.get(self.campi.indice("limite")).and_then(|(l, _)| *l) {
            Some(Limite::Byte(0)) => video::leggi_gb(&self.campi.testo("limite_gb")).map(Limite::Byte),
            altro => altro,
        }
    }

    fn nome(&self) -> &'static str {
        if self.audio { TITOLO_AUDIO } else { TITOLO }
    }

    // --- FFmpeg ----------------------------------------------------------------------------------

    /// Rilegge lo stato di FFmpeg; `poi_controlla` = controllo automatico se e' ora.
    pub fn leggi_stato(&mut self, f: &mut Finestra, poi_controlla: bool) {
        self.letto = true;
        type Letto = (Stato, abav1::Stato, Option<PathBuf>, Vec<strumento::Stato>);
        f.in_fondo::<Video, Letto>(
            "FFmpeg",
            false,
            |_, _| {
                let dischi = STRUMENTI_DISCO.iter().map(|s| s.stato()).collect();
                Ok((ffmpeg::stato(), abav1::stato(), mkvmerge::trova(), dischi))
            },
            move |s, (stato, ab, mkv, dischi), f| {
                let gestito = matches!(stato, Stato::Gestito { .. } | Stato::Brew { .. });
                s.ff = Some(stato);
                s.ab = Some(ab);
                s.mkv = mkv;
                s.dischi = STRUMENTI_DISCO.iter().copied().zip(dischi).collect();
                f.stato(s.riga_stato());
                if poi_controlla && gestito && ffmpeg::da_controllare() {
                    s.controlla(f, false);
                }
            },
        );
    }

    /// «Controlla aggiornamenti». `a_mano` = messaggio anche se e' aggiornato.
    pub fn controlla(&mut self, f: &mut Finestra, a_mano: bool) {
        f.in_fondo::<Video, Result<Controllo, String>>(
            &t("Controllo aggiornamenti di FFmpeg"),
            false,
            |_, _| Ok(ffmpeg::controlla()),
            move |s, esito, f| {
                s.agg = match esito {
                    Ok(Controllo::Nuova(v)) => Aggiornamento::Nuova(v),
                    Ok(Controllo::Aggiornato) => Aggiornamento::Aggiornato,
                    Err(e) => Aggiornamento::Errore(e),
                };
                let riga = s.riga_aggiornamento();
                f.stato(riga.clone());
                if a_mano && matches!(s.agg, Aggiornamento::Errore(_)) {
                    f.avviso("FFmpeg", riga);
                }
            },
        );
    }

    /// «Installa FFmpeg» / «Aggiorna FFmpeg»: chiede, poi scarica, verifica e installa.
    pub fn installa(&mut self, f: &mut Finestra) {
        let domanda = if ambiente::mac() {
            t("Installare o aggiornare FFmpeg con Homebrew?")
        } else if ffmpeg::piattaforma().is_none() {
            f.avviso("FFmpeg", t("nessuna build di FFmpeg per questo computer"));
            return;
        } else {
            tf(
                "Scaricare FFmpeg da {0} (GitHub, licenza GPL), controllarne l'impronta SHA-256 e installarlo per Master Organizer?",
                &[&ffmpeg::FONTE],
            )
        };
        f.chiedi::<Video>("FFmpeg", domanda, |_, f| {
            f.in_fondo::<Video, Result<String, String>>(
                &t("Installazione di FFmpeg"),
                true,
                |ferma, av| {
                    Ok(ffmpeg::installa(ferma, &|fatti, totale| {
                        let mb = |b: u64| usize::try_from(b / (1024 * 1024)).unwrap_or(usize::MAX);
                        av.con_unita(mb(fatti), mb(totale), "MB");
                    }))
                },
                |s, esito, f| {
                    match esito {
                        Ok(v) => {
                            s.agg = Aggiornamento::Aggiornato;
                            f.avviso("FFmpeg", tf("FFmpeg installato: {0}.", &[&v]));
                        }
                        Err(e) => f.attenzione("FFmpeg", tf("Installazione non riuscita: {0}", &[&e])),
                    }
                    s.leggi_stato(f, false);
                },
            );
        });
    }

    /// «Togli FFmpeg»: solo quello installato da Organizer (o da Homebrew sul Mac).
    pub fn togli(&mut self, f: &mut Finestra) {
        f.chiedi::<Video>("FFmpeg", t("Togliere FFmpeg installato da Master Organizer?"), |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &t("Rimozione di FFmpeg"),
                false,
                |ferma, _| Ok(ffmpeg::togli(ferma)),
                |s, esito, f| {
                    if let Err(e) = esito {
                        f.attenzione("FFmpeg", tf("Rimozione non riuscita: {0}", &[&e]));
                    }
                    s.agg = Aggiornamento::NonControllato;
                    s.leggi_stato(f, false);
                },
            );
        });
    }

    /// La riga dello stato di FFmpeg.
    pub fn riga_stato(&self) -> String {
        match &self.ff {
            None => t("Controllo di FFmpeg..."),
            Some(Stato::Mancante) => t("FFmpeg non è installato: serve per convertire i video."),
            Some(Stato::Gestito { versione, installata }) => tf(
                "Installato e gestito da Master Organizer: {0} (build {1} del {2}).",
                &[&versione, &installata.ramo, &installata.data],
            ),
            Some(Stato::Brew { versione }) => tf("Installato con Homebrew: {0}.", &[&versione]),
            Some(Stato::Sistema { versione, .. }) => tf("Uso FFmpeg già presente nel sistema: {0}.", &[&versione]),
        }
    }

    pub fn riga_aggiornamento(&self) -> String {
        match &self.agg {
            Aggiornamento::NonControllato => String::new(),
            Aggiornamento::Nuova(v) => tf("Aggiornamento di FFmpeg disponibile: {0}.", &[&v]),
            Aggiornamento::Aggiornato => t("FFmpeg è aggiornato."),
            Aggiornamento::Errore(e) => tf("Non ho potuto controllare gli aggiornamenti: {0}", &[&e]),
        }
    }

    fn scheda_ffmpeg(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let pronto = self.ff.as_ref().is_some_and(Stato::pronto);
        let gestito = matches!(self.ff, Some(Stato::Gestito { .. } | Stato::Brew { .. }));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("FFmpeg").strong());
            let colore = if pronto { p.ok } else { p.errore };
            ui.label(RichText::new(self.riga_stato()).color(colore));
        });
        let agg = self.riga_aggiornamento();
        if !agg.is_empty() {
            let colore = match self.agg {
                Aggiornamento::Errore(_) => p.errore,
                Aggiornamento::Nuova(_) => p.accento,
                _ => p.tenue,
            };
            ui.label(RichText::new(agg).color(colore));
        }
        let mut voci: Vec<&str> = Vec::new();
        if gestito {
            voci.extend(["Controlla aggiornamenti", segna("Togli FFmpeg")]);
            if matches!(self.agg, Aggiornamento::Nuova(_)) {
                voci.push(segna("Aggiorna FFmpeg"));
            }
        } else if self.ff.is_some() {
            voci.push(segna("Installa FFmpeg"));
        }
        let attivi = !f.occupato() && self.ff.is_some();
        match crate::tabella::Tabella::<()>::pulsanti(ui, p, &voci, attivi).and_then(|i| voci.get(i).copied()) {
            Some("Controlla aggiornamenti") => self.controlla(f, true),
            Some("Togli FFmpeg") => self.togli(f),
            Some("Aggiorna FFmpeg" | "Installa FFmpeg") => self.installa(f),
            _ => {}
        }
        ui.horizontal_wrapped(|ui| {
            let mut auto = self.automatico;
            if ui.checkbox(&mut auto, t("Controlla gli aggiornamenti da solo una volta al giorno")).changed() {
                self.automatico = auto;
                let _ = impostazioni::metti("ffmpeg_controllo_automatico", serde_json::Value::from(auto));
            }
        });
        let fonte = if ambiente::mac() {
            t("Sul Mac FFmpeg si installa con Homebrew. FFmpeg © il progetto FFmpeg (ffmpeg.org).")
        } else {
            tf(
                "Build per {0} da {1} ({2}): grazie a chi le cura. FFmpeg © il progetto FFmpeg (ffmpeg.org).",
                &[&ffmpeg::piattaforma().unwrap_or("?"), &ffmpeg::FONTE, &ffmpeg::FONTE_LICENZA],
            )
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(fonte).color(p.muto).small());
            if !ambiente::mac() {
                ui.hyperlink_to(RichText::new(ffmpeg::FONTE).small(), ffmpeg::FONTE_URL);
            }
        });
    }

    // --- conversione -----------------------------------------------------------------------------

    /// «Cerca video» / «Cerca audio»: i file della cartella, tutti spuntati.
    pub fn cerca(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let sotto = self.campi.spunta("sotto");
        let (audio, dai_video) = (self.audio, self.audio && self.campi.spunta("dai_video"));
        let nome = if audio { t("Ricerca dell'audio") } else { t("Ricerca dei video") };
        let serie = !audio && self.campi.spunta("serie");
        f.in_fondo::<Video, Vec<disco::Voce>>(
            &nome,
            true,
            move |ferma, _| {
                let mut file = if audio { video::elenca_audio(&c, sotto) } else { video::elenca(&c, sotto) };
                if dai_video {
                    file.extend(video::elenca(&c, sotto));
                    file.sort();
                }
                // dei dischi i titoli, non i pezzi
                let mut voci = disco::raggruppa(file, ferma);
                if serie {
                    let durate: Vec<Option<f64>> =
                        voci.iter().map(|v| disco::titolo_di(&v.file).map(|t| t.secondi)).collect();
                    let episodi = disco::episodi(&durate);
                    if !episodi.is_empty() {
                        for (i, v) in voci.iter_mut().enumerate() {
                            if disco::da_disco(&v.file) {
                                v.extra = !episodi.contains(&i);
                            }
                        }
                    }
                }
                Ok(voci)
            },
            |s, trovati, f| {
                s.tab.svuota(f, s.campi.firma());
                s.scelte.clear();
                for v in &trovati {
                    // del Blu-ray parte spuntato solo il film: gli extra si scelgono a mano
                    let come = Come::default().attivo(!v.extra);
                    let valori = vec![v.file.display().to_string(), misura(v.byte as f64), String::new()];
                    s.tab.aggiungi(v.file.clone(), valori, come);
                }
                let n = trovati.len();
                f.stato(if s.audio { tf("{0} file trovati.", &[&n]) } else { tf("{0} video trovati.", &[&n]) });
            },
        );
    }

    /// «Converti gli spuntati».
    pub fn converti(&mut self, f: &mut Finestra) {
        let titolo = t(self.nome());
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if lista.is_empty() {
            if f.dialogo().is_none() {
                f.avviso(&titolo, t("Niente di spuntato."));
            }
            return;
        }
        if self.limite_in_gb() && self.opzioni().formato.limite_possibile() && self.limite_scelto().is_none() {
            f.avviso(&titolo, t("Scrivi la dimensione in GB, per esempio 3 oppure 2,5."));
            return;
        }
        let Some((ffmpeg, ffprobe)) = ffmpeg::programmi() else {
            f.avviso(&titolo, t("Prima installa FFmpeg (in cima a questa sezione)."));
            return;
        };
        let arrivo = self.campi.testo("arrivo").trim().to_string();
        let arrivo = (!arrivo.is_empty()).then(|| PathBuf::from(arrivo));
        if arrivo.as_ref().is_some_and(|a| a.exists() && !a.is_dir()) {
            f.avviso(&titolo, t("La cartella di arrivo non è una cartella."));
            return;
        }
        let o = self.opzioni();
        let elimina = self.campi.spunta("elimina");
        let n = lista.len();
        let scelte = self.scelte_del_giro(&lista);
        // togliendo solo l'audio da un video, il video non va mai al Cestino (lo fa il nucleo)
        let cestina = elimina && (self.audio || !o.formato.solo_audio());
        let domanda = match (self.audio, cestina) {
            (false, true) => tf("Convertire {0} video? Gli originali convertiti bene andranno nel Cestino.", &[&n]),
            (false, false) => tf("Convertire {0} video? Gli originali restano dove sono.", &[&n]),
            (true, true) => tf(
                "Convertire {0} file? Gli originali audio convertiti bene andranno nel Cestino; i video restano.",
                &[&n],
            ),
            (true, false) => tf("Convertire {0} file? Gli originali restano dove sono.", &[&n]),
        };
        let abav1 = self.ab.as_ref().and_then(|a| a.programma()).map(Path::to_path_buf);
        let prog = Programmi {
            ffmpeg,
            ffprobe,
            abav1,
            mkvmerge: self.mkv.clone(),
            tsmuxer: self.programma_disco(&strumento::TSMUXER),
            dvdauthor: self.programma_disco(&strumento::DVDAUTHOR),
            xorriso: self.programma_disco(&strumento::XORRISO),
        };
        f.chiedi::<Video>(&titolo, domanda, move |_, f| {
            f.in_fondo::<Video, Rapporto>(
                &t("Conversione"),
                true,
                move |ferma, av| {
                    // il nucleo conta in millesimi del giro: qui in percentuale
                    let a = |fatto: usize, totale: usize| {
                        av.con_unita(fatto.saturating_mul(100) / totale.max(1), 100, "%");
                    };
                    Ok(video::converti_scelti(&prog, &lista, &scelte, arrivo.as_deref(), &o, elimina, ferma, &a))
                },
                |s, r, f| {
                    // l'ultimo disco fatto e' quello da masterizzare
                    if let Some((_, u)) = r.fatti.iter().rev().find(|(_, u)| u.extension().is_some_and(|e| e == "iso")) {
                        s.campi.metti_testo("da_masterizzare", &u.display().to_string());
                    }
                    s.mostra_rapporto(&r, f);
                    // tutti falliti: spegnere porterebbe via gli errori da leggere
                    f.resta_acceso = r.fatti.is_empty() && !r.errori.is_empty();
                },
            );
        });
    }

    /// Le tracce scelte e, per una serie, il nome «Disco S01E01» di ogni titolo di disco spuntato,
    /// nell'ordine dell'elenco.
    pub fn scelte_del_giro(&self, lista: &[PathBuf]) -> HashMap<PathBuf, Scelta> {
        let mut scelte = self.scelte.clone();
        if self.audio || !self.campi.spunta("serie") {
            return scelte;
        }
        let numero = |campo: &str| self.campi.testo(campo).trim().parse::<u32>().unwrap_or(1).min(9999);
        let (stagione, primo) = (numero("stagione"), numero("episodio"));
        let dischi = lista.iter().filter_map(|p| disco::nome_serie(p).map(|nome| (p, nome)));
        for (episodio, (p, nome)) in (primo..).zip(dischi) {
            scelte.entry(p.clone()).or_default().nome = Some(format!("{nome} S{stagione:02}E{episodio:02}"));
        }
        scelte
    }

    /// «Tracce…»: audio e sottotitoli del file scelto, da spuntare.
    pub fn scegli_tracce(&mut self, f: &mut Finestra) {
        let Some(file) = self.file_scelto(f) else { return };
        let Some((_, Some(probe))) = ffmpeg::programmi() else {
            f.avviso(&t(self.nome()), t("Prima installa FFmpeg (in cima a questa sezione)."));
            return;
        };
        f.in_fondo::<Video, (PathBuf, Vec<Flusso>)>(
            &t("Lettura delle tracce"),
            false,
            move |_, _| {
                let lingue = disco::titolo_di(&file).map(|t| t.lingue).unwrap_or_default();
                let elenco = video::tracce::flussi(&probe, Path::new(&disco::ingresso(&file)), &lingue);
                Ok((file, elenco))
            },
            |s, (file, elenco), f| {
                if elenco.is_empty() {
                    f.avviso(&t(s.nome()), t("Nessuna traccia audio o sottotitolo."));
                    return;
                }
                let prima = s.scelte.get(&file).cloned().unwrap_or_default();
                let tieni = elenco
                    .iter()
                    .map(|x| {
                        let quali = if x.tipo == 'a' { &prima.audio } else { &prima.sottotitoli };
                        quali.as_ref().is_none_or(|q| q.contains(&x.n))
                    })
                    .collect();
                // parte quella gia' scelta, o la prima nella lingua del programma
                let preferite = video::tracce::lingua_preferita(organizer_core::lingua::attuale());
                let predefinita = prima.predefinita.or_else(|| {
                    preferite.iter().find_map(|l| elenco.iter().find(|x| x.tipo == 'a' && x.lingua == *l)).map(|x| x.n)
                });
                s.tracce = Some(SceltaTracce { file, elenco, tieni, predefinita });
            },
        );
    }

    /// Salva quello che e' spuntato nella finestra delle tracce.
    pub fn conferma_tracce(&mut self) {
        // un video senza nessun audio non si fa per sbaglio: la finestra resta aperta
        let Some(t) = self.tracce.take_if(|t| resta_audio(&t.elenco, &t.tieni)) else { return };
        let tenute = |tipo: char| -> Option<Vec<usize>> {
            let tutte = t.elenco.iter().zip(&t.tieni).filter(|(x, _)| x.tipo == tipo).all(|(_, si)| *si);
            (!tutte).then(|| t.elenco.iter().zip(&t.tieni).filter(|(x, si)| x.tipo == tipo && **si).map(|(x, _)| x.n).collect())
        };
        let scelta = Scelta { audio: tenute('a'), sottotitoli: tenute('s'), predefinita: t.predefinita, nome: None };
        self.scelte.insert(t.file.clone(), scelta);
    }

    fn disegna_tracce(&mut self, ui: &mut Ui, f: &Finestra) {
        let Some(s) = &mut self.tracce else { return };
        let p = f.palette();
        let ctx = ui.ctx().clone();
        let (mut aperta, mut ok) = (true, false);
        // i sottotitoli li tiene solo l'MKV: dirlo prima, non dopo
        let formato = FORMATI.get(self.campi.indice("formato")).map(|(f, _)| *f);
        let sottotitoli_persi = !matches!(formato, Some(Formato::MkvH264 | Formato::MkvCopia))
            && s.elenco.iter().any(|x| x.tipo == 's');
        egui::Window::new(t("Tracce")).open(&mut aperta).collapsible(false).show(&ctx, |ui| {
            ui.label(s.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for (tipo, titolo) in [('a', t("Audio")), ('s', t("Sottotitoli"))] {
                    ui.label(RichText::new(titolo).strong());
                    for (x, tieni) in s.elenco.iter().zip(s.tieni.iter_mut()).filter(|(x, _)| x.tipo == tipo) {
                        ui.horizontal(|ui| {
                            ui.checkbox(tieni, riga_traccia(x));
                            if tipo == 'a' && *tieni && ui.radio(s.predefinita == Some(x.n), t("parte da sola")).clicked() {
                                s.predefinita = Some(x.n);
                            }
                        });
                    }
                }
            });
            if sottotitoli_persi {
                ui.label(RichText::new(t("Con questo formato i sottotitoli non si conservano: per tenerli scegli MKV.")).color(p.errore));
            }
            let tasto = crate::pulsanti::Pulsante::new(t("OK"), p).stile(crate::pulsanti::Stile::Accento);
            ok = ui.add_enabled(resta_audio(&s.elenco, &s.tieni), tasto).clicked();
        });
        if ok {
            self.conferma_tracce();
        } else if !aperta {
            self.tracce = None;
        }
    }

    fn mostra_rapporto(&mut self, r: &Rapporto, f: &mut Finestra) {
        for riga in self.tab.righe.iter_mut() {
            if let Some((_, u)) = r.fatti.iter().find(|(o, _)| *o == riga.ogg) {
                let nome = u.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(e) = riga.valori.get_mut(2) {
                    *e = tf("fatto: {0}", &[&nome]);
                }
                riga.attivo = false;
            } else if let Some((_, err)) = r.errori.iter().find(|(o, _)| *o == riga.ogg) {
                if let Some(e) = riga.valori.get_mut(2) {
                    e.clone_from(err);
                }
                riga.tag = Tag::Problema;
            }
        }
        let mut stato = tf("Convertiti: {0}.", &[&r.fatti.len()]);
        if !r.errori.is_empty() {
            stato.push_str(&tf(" Errori {0}.", &[&r.errori.len()]));
        }
        for nota in note_rapporto(r) {
            stato.push(' ');
            stato.push_str(&nota);
        }
        if r.cestinati > 0 || !r.errori_cestino.is_empty() {
            stato.push(' ');
            stato.push_str(&super::integrita::stato_cestino(r.cestinati, &r.errori_cestino));
        }
        if r.fermato {
            stato.push(' ');
            stato.push_str(&t("Fermato."));
        }
        f.stato(stato);
    }
}

/// Le note del giro: scheda video, qualita' automatica, volume, mkvmerge.
pub fn note_rapporto(r: &Rapporto) -> Vec<String> {
    let mut n = Vec::new();
    if let Some(acc) = r.scheda {
        n.push(tf("Codificati con la scheda video ({0}).", &[&acc.nome()]));
    }
    if r.senza_scheda {
        n.push(t("Nessuna scheda video adatta: convertiti col processore."));
    }
    if r.ripieghi > 0 {
        n.push(tf("{0} rifatti col processore (la scheda video non li accettava).", &[&r.ripieghi]));
    }
    if r.con_vmaf > 0 {
        n.push(tf("Qualità automatica (VMAF) su {0}.", &[&r.con_vmaf]));
    }
    if r.vmaf_mancati > 0 {
        n.push(tf("Qualità automatica non riuscita su {0}: usata la qualità scelta.", &[&r.vmaf_mancati]));
    }
    if r.senza_abav1 {
        n.push(t("Qualità automatica saltata: ab-av1 non è installato."));
    }
    if r.limite_forzati > 0 {
        n.push(tf("{0} portati alla dimensione massima col bitrate calcolato (qualità non misurata).", &[&r.limite_forzati]));
    }
    if r.limite_superati > 0 {
        n.push(tf("{0} un po' sopra la dimensione massima: riprova con un valore più basso.", &[&r.limite_superati]));
    }
    if r.volume > 0 {
        n.push(tf("Volume uniformato su {0}.", &[&r.volume]));
    }
    if r.con_mkvmerge {
        n.push(t("Copiati con mkvmerge (MKVToolNix)."));
    }
    n
}

impl Video {
    // --- ab-av1 e MKVToolNix -----------------------------------------------------------------------

    /// «Installa ab-av1»: chiede, scarica il file verificato (o Homebrew) e rilegge lo stato.
    pub fn installa_ab(&mut self, f: &mut Finestra) {
        let domanda = if abav1::pacchetto().is_some() {
            tf(
                "Scaricare ab-av1 {0} da {1} (GitHub, licenza MIT), controllarne l'impronta SHA-256 e installarlo per Master Organizer?",
                &[&abav1::VERSIONE, &abav1::FONTE],
            )
        } else {
            t("Installare ab-av1 con Homebrew?")
        };
        f.chiedi::<Video>("ab-av1", domanda, |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &t("Installazione di ab-av1"),
                true,
                |ferma, av| {
                    Ok(abav1::installa(ferma, &|fatti, totale| {
                        let kb = |b: u64| usize::try_from(b / 1024).unwrap_or(usize::MAX);
                        av.con_unita(kb(fatti), kb(totale), "KB");
                    }))
                },
                |s, esito, f| {
                    match esito {
                        Ok(()) => f.avviso("ab-av1", t("ab-av1 installato.")),
                        Err(e) => f.attenzione("ab-av1", tf("Installazione non riuscita: {0}", &[&e])),
                    }
                    s.leggi_stato(f, false);
                },
            );
        });
    }

    /// «Togli ab-av1»: solo quello installato da Organizer.
    pub fn togli_ab(&mut self, f: &mut Finestra) {
        f.chiedi::<Video>("ab-av1", t("Togliere ab-av1 installato da Master Organizer?"), |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &t("Rimozione di ab-av1"),
                false,
                |ferma, _| Ok(abav1::togli(ferma)),
                |s, esito, f| {
                    if let Err(e) = esito {
                        f.attenzione("ab-av1", tf("Rimozione non riuscita: {0}", &[&e]));
                    }
                    s.leggi_stato(f, false);
                },
            );
        });
    }

    /// «Installa MKVToolNix»: winget, Homebrew, apt o pacman.
    pub fn installa_mkv(&mut self, f: &mut Finestra) {
        let Some(comando) = mkvmerge::comando_installa() else {
            f.avviso("MKVToolNix", t("sistema non supportato: servono apt, dnf, zypper, pacman o Homebrew"));
            return;
        };
        let domanda = tf("Installare MKVToolNix (licenza GPL) con questo comando?\n{0}", &[&comando.join(" ")]);
        f.chiedi::<Video>("MKVToolNix", domanda, |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &t("Installazione di MKVToolNix"),
                true,
                |ferma, _| Ok(mkvmerge::installa(ferma)),
                |s, esito, f| {
                    match esito {
                        Ok(()) => f.avviso("MKVToolNix", t("MKVToolNix installato.")),
                        Err(e) => f.attenzione("MKVToolNix", tf("Installazione non riuscita: {0}", &[&e])),
                    }
                    s.leggi_stato(f, false);
                },
            );
        });
    }

    fn strumenti(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let attivi = !f.occupato();
        let o = self.opzioni();
        if !self.audio && let Some(ab) = &self.ab {
            let (riga, voci): (String, Vec<&str>) = match ab {
                abav1::Stato::Mancante => (
                    t("ab-av1 non è installato: serve per la qualità automatica (VMAF)."),
                    vec![segna("Installa ab-av1")],
                ),
                abav1::Stato::Gestito(_) => (t("ab-av1 installato da Master Organizer."), vec![segna("Togli ab-av1")]),
                abav1::Stato::Sistema(_) => (t("Uso ab-av1 già presente nel sistema."), vec![]),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("ab-av1").strong());
                ui.label(RichText::new(riga).color(p.tenue));
                ui.hyperlink_to(RichText::new(abav1::FONTE).small(), abav1::FONTE_URL);
            });
            match Tabella::<()>::pulsanti(ui, p, &voci, attivi).and_then(|i| voci.get(i).copied()) {
                Some("Installa ab-av1") => self.installa_ab(f),
                Some("Togli ab-av1") => self.togli_ab(f),
                _ => {}
            }
        }
        if !self.audio && o.formato == Formato::MkvCopia && self.ff.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("MKVToolNix").strong());
                if self.mkv.is_some() {
                    ui.label(RichText::new(t("La copia la fa mkvmerge: tiene capitoli, lingue e sottotitoli.")).color(p.tenue));
                } else {
                    ui.label(RichText::new(t("Non installato: la copia la fa FFmpeg.")).color(p.tenue));
                }
                ui.hyperlink_to(RichText::new("mkvtoolnix.download").small(), mkvmerge::FONTE_URL);
            });
            if self.mkv.is_none() && Tabella::<()>::pulsanti(ui, p, &[segna("Installa MKVToolNix")], attivi) == Some(0) {
                self.installa_mkv(f);
            }
        }
        if self.ff.is_some() {
            self.righe_strumenti_disco(ui, f);
        }
    }

    // --- anteprima e apri ---------------------------------------------------------------------------

    /// Il file della riga scelta col mouse; None = nessuna (con avviso).
    fn file_scelto(&self, f: &mut Finestra) -> Option<PathBuf> {
        let scelto = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i)).map(|r| r.ogg.clone());
        if scelto.is_none() {
            f.avviso(&t(self.nome()), t("Scegli prima un file nell'elenco (clic sulla riga)."));
        }
        scelto
    }

    /// «Anteprima»: un fotogramma del video (o la copertina) fatto da FFmpeg.
    pub fn mostra_anteprima(&mut self, f: &mut Finestra) {
        let Some(file) = self.file_scelto(f) else { return };
        let Some((ffmpeg, ffprobe)) = ffmpeg::programmi() else {
            f.avviso(&t(self.nome()), t("Prima installa FFmpeg (in cima a questa sezione)."));
            return;
        };
        let nome = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        f.in_fondo::<Video, Option<(u32, u32, Vec<u8>)>>(
            &t("Anteprima"),
            false,
            move |_, _| {
                // un titolo di disco si guarda dai suoi flussi, non dalla playlist
                let file = PathBuf::from(disco::ingresso(&file));
                Ok(anteprima::png(&ffmpeg, ffprobe.as_deref(), &file).and_then(|png| {
                    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()?;
                    // una texture enorme farebbe cadere il disegno: si riduce prima
                    let img = if img.width() > 960 || img.height() > 960 { img.thumbnail(960, 960) } else { img };
                    let img = img.to_rgba8();
                    Some((img.width(), img.height(), img.into_raw()))
                }))
            },
            move |s, pixel, _| {
                s.anteprima = Some(Anteprima { nome, pixel, trama: None, aperta: true });
            },
        );
    }

    /// «Apri»: il file scelto nel lettore predefinito del sistema.
    pub fn apri_scelto(&mut self, f: &mut Finestra) {
        let Some(file) = self.file_scelto(f) else { return };
        // di un titolo di disco si apre il primo flusso: la playlist i lettori non la aprono tutti
        let file = disco::parti(&file).into_iter().next().unwrap_or(file);
        if let Err(e) = processo::apri(&file) {
            f.attenzione(&t(self.nome()), tf("Non riesco ad aprire {0}: {1}", &[&file.display(), &e]));
        }
    }

    fn disegna_anteprima(&mut self, ui: &mut Ui, f: &Finestra) {
        let Some(a) = &mut self.anteprima else { return };
        let p = f.palette();
        let ctx = ui.ctx().clone();
        let mut aperta = a.aperta;
        egui::Window::new(t("Anteprima")).open(&mut aperta).collapsible(false).show(
            &ctx,
            |ui| {
                ui.label(&a.nome);
                match &a.pixel {
                    Some((w, h, px)) => {
                        let trama = a.trama.get_or_insert_with(|| {
                            let img = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], px);
                            ctx.load_texture("anteprima_video", img, Default::default())
                        });
                        // mai piu' grande di 480 per lato, qualunque cosa abbia scritto ffmpeg
                        let lato = (*w).max(*h).max(1) as f32;
                        let k = (480.0 / lato).min(1.0);
                        ui.image((trama.id(), egui::vec2(*w as f32 * k, *h as f32 * k)));
                    }
                    None => {
                        ui.label(RichText::new(t("Nessuna immagine: file senza video né copertina.")).color(p.muto));
                    }
                }
            },
        );
        a.aperta = aperta;
        if !aperta {
            self.anteprima = None;
        }
    }
}

impl Video {
    // --- dischi: strumenti, info, CD audio, masterizza ----------------------------------------------

    /// Dove sta lo strumento `s`, se c'e'.
    fn programma_disco(&self, s: &Strumento) -> Option<PathBuf> {
        self.dischi.iter().find(|(x, _)| x.nome == s.nome).and_then(|(_, st)| st.programma()).map(Path::to_path_buf)
    }

    /// Gli strumenti che servono per quello che c'e' a video, con il perche'.
    fn strumenti_utili(&self) -> Vec<(&'static Strumento, String)> {
        let o = self.opzioni();
        let sistema = ambiente::sistema();
        let mut v: Vec<(&'static Strumento, String)> = Vec::new();
        if self.audio {
            if sistema != ambiente::Sistema::Mac {
                v.push((&strumento::CYANRIP, t("Serve per importare i CD audio.")));
            }
            if sistema == ambiente::Sistema::Linux {
                v.push((&strumento::WODIM, t("Serve per masterizzare i CD audio.")));
                v.push((&strumento::XORRISO, t("Serve per l'ISO del DVD e per masterizzare.")));
            }
            return v;
        }
        if matches!(o.formato, Formato::BluRay | Formato::BluRayIso) {
            v.push((&strumento::TSMUXER, t("Serve per creare il Blu-ray (cartella BDMV o ISO).")));
        }
        if o.formato.dvd() {
            v.push((&strumento::DVDAUTHOR, t("Serve per creare il DVD-Video.")));
        }
        if o.formato.disco() && sistema == ambiente::Sistema::Linux {
            v.push((&strumento::XORRISO, t("Serve per l'ISO del DVD e per masterizzare.")));
        }
        v
    }

    /// Una riga per strumento: stato, fonte, Installa o Togli.
    fn righe_strumenti_disco(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let attivi = !f.occupato();
        for (s, perche) in self.strumenti_utili() {
            let Some(stato) = self.dischi.iter().find(|(x, _)| x.nome == s.nome).map(|(_, st)| st.clone()) else { continue };
            let (riga, voce): (String, Option<&str>) = match &stato {
                strumento::Stato::Mancante if s.installabile() => (tf("{0} non è installato. {1}", &[&s.nome, &perche]), Some(segna("Installa"))),
                strumento::Stato::Mancante => (tf("{0} non c'è per questo sistema. {1}", &[&s.nome, &perche]), None),
                strumento::Stato::Gestito(_) => (tf("{0} installato da Master Organizer.", &[&s.nome]), Some(segna("Togli"))),
                strumento::Stato::Sistema(_) => (tf("Uso {0} già presente nel sistema.", &[&s.nome]), None),
            };
            let mut premuto = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(s.nome).strong());
                ui.label(RichText::new(riga).color(p.tenue));
                if let Some(v) = voce {
                    premuto = ui.add_enabled(attivi, egui::Button::new(t(v))).clicked();
                }
            });
            if premuto {
                match stato {
                    strumento::Stato::Gestito(_) => self.togli_disco(s, f),
                    _ => self.installa_disco(s, f),
                }
            }
        }
    }

    /// Installa uno strumento dei dischi: il file verificato o il pacchetto del sistema.
    pub fn installa_disco(&mut self, s: &'static Strumento, f: &mut Finestra) {
        let domanda = if s.pronto().is_some() {
            tf("Scaricare {0} da GitHub, controllarne l'impronta SHA-256 e installarlo per Master Organizer?", &[&s.nome])
        } else {
            tf("Installare {0} con il gestore dei pacchetti del sistema?", &[&s.nome])
        };
        f.chiedi::<Video>(s.nome, domanda, move |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &tf("Installazione di {0}", &[&s.nome]),
                true,
                move |ferma, av| {
                    Ok(s.installa(ferma, &|fatti, totale| {
                        let kb = |b: u64| usize::try_from(b / 1024).unwrap_or(usize::MAX);
                        av.con_unita(kb(fatti), kb(totale), "KB");
                    }))
                },
                move |me, esito, f| {
                    match esito {
                        Ok(()) => f.avviso(s.nome, tf("{0} installato.", &[&s.nome])),
                        Err(e) => f.attenzione(s.nome, tf("Installazione non riuscita: {0}", &[&e])),
                    }
                    me.leggi_stato(f, false);
                },
            );
        });
    }

    /// Toglie uno strumento scaricato da Master Organizer.
    pub fn togli_disco(&mut self, s: &'static Strumento, f: &mut Finestra) {
        f.chiedi::<Video>(s.nome, tf("Togliere {0} installato da Master Organizer?", &[&s.nome]), move |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &tf("Rimozione di {0}", &[&s.nome]),
                false,
                move |_, _| Ok(s.togli()),
                move |me, esito, f| {
                    if let Err(e) = esito {
                        f.attenzione(s.nome, tf("Rimozione non riuscita: {0}", &[&e]));
                    }
                    me.leggi_stato(f, false);
                },
            );
        });
    }

    /// «Info»: tutto quello che si sa del file scelto (come MediaInfo o AVInaptic).
    pub fn mostra_info(&mut self, f: &mut Finestra) {
        let Some(file) = self.file_scelto(f) else { return };
        let Some((_, Some(ffprobe))) = ffmpeg::programmi() else {
            f.avviso(&t(self.nome()), t("Prima installa FFmpeg (in cima a questa sezione)."));
            return;
        };
        let nome = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        f.in_fondo::<Video, Result<String, String>>(
            &t("Info"),
            false,
            move |_, _| {
                Ok(info::leggi_file(&ffprobe, &disco::ingresso(&file)).map(|mut i| {
                    i.durata = disco::durata_unita(&file).or(i.durata);
                    info::rapporto(&i)
                }))
            },
            move |s, esito, f| match esito {
                Ok(testo) => s.info = Some((nome, testo)),
                Err(e) => f.attenzione(&t("Info"), e),
            },
        );
    }

    fn disegna_info(&mut self, ui: &mut Ui) {
        let Some((nome, testo)) = &self.info else { return };
        let ctx = ui.ctx().clone();
        let mut aperta = true;
        let mut copia = false;
        egui::Window::new(t("Info")).open(&mut aperta).collapsible(false).default_width(520.0).show(&ctx, |ui| {
            ui.label(RichText::new(nome).strong());
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(testo).monospace()).selectable(true));
            });
            copia = ui.button(t("Copia")).clicked();
        });
        if copia {
            ctx.copy_text(format!("{nome}\n{testo}"));
        }
        if !aperta {
            self.info = None;
        }
    }

    /// «Importa CD audio»: le tracce del CD nella cartella di arrivo (o in Musica).
    pub fn importa_cd(&mut self, f: &mut Finestra) {
        let titolo = t("Importa CD audio");
        if ambiente::sistema() == ambiente::Sistema::Mac {
            f.avviso(&titolo, t("Sul Mac il CD audio si apre nel Finder come cartella di file AIFF: scegli quella cartella (in /Volumes) e converti."));
            return;
        }
        let Some(cyanrip) = self.programma_disco(&strumento::CYANRIP) else {
            f.avviso(&titolo, tf("Serve {0}: installalo da questa sezione.", &[&"cyanrip"]));
            return;
        };
        let unita = self.campi.testo("unita").trim().to_string();
        if !cd::unita_valida(ambiente::sistema(), &unita) {
            f.avviso(&titolo, tf("Lettore non valido: {0}", &[&unita]));
            return;
        }
        let arrivo = self.campi.testo("arrivo").trim().to_string();
        let cartella = if arrivo.is_empty() { ambiente::casa().join("Music") } else { PathBuf::from(arrivo) };
        let o = self.opzioni();
        let in_rete = self.campi.spunta("in_rete");
        let domanda = tf("Importare il CD del lettore {0} in {1}?", &[&unita, &cartella.display()]);
        f.chiedi::<Video>(&titolo.clone(), domanda, move |_, f| {
            f.in_fondo::<Video, Result<PathBuf, String>>(
                &t("Importazione del CD"),
                true,
                move |ferma, av| {
                    let a = |x: f64| av.con_unita((x * 100.0) as usize, 100, "%");
                    Ok(cd::importa(&cyanrip, &unita, &cartella, o.formato, in_rete, ferma, &a).map(|()| cartella))
                },
                move |s, esito, f| match esito {
                    Ok(c) => {
                        f.avviso(&titolo, tf("CD importato in {0}.", &[&c.display()]));
                        s.campi.metti_testo("cartella", &c.display().to_string());
                    }
                    Err(e) => f.attenzione(&titolo, e),
                },
            );
        });
    }

    /// «Prepara CD audio»: gli spuntati in WAV per CD con il foglio CUE.
    pub fn prepara_cd(&mut self, f: &mut Finestra) {
        let titolo = t("Prepara CD audio");
        let firma = self.campi.firma();
        let lista: Vec<PathBuf> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if lista.is_empty() {
            f.avviso(&titolo, t("Niente di spuntato."));
            return;
        }
        let Some((ffmpeg, ffprobe)) = ffmpeg::programmi() else {
            f.avviso(&titolo, t("Prima installa FFmpeg (in cima a questa sezione)."));
            return;
        };
        let arrivo = self.campi.testo("arrivo").trim().to_string();
        let cartella = if arrivo.is_empty() {
            lista[0].parent().map(Path::to_path_buf).unwrap_or_default()
        } else {
            PathBuf::from(arrivo)
        };
        let domanda = tf("Preparare un CD audio con {0} tracce (WAV + CUE, al massimo 80 minuti)?", &[&lista.len()]);
        f.chiedi::<Video>(&titolo.clone(), domanda, move |_, f| {
            f.in_fondo::<Video, Result<PathBuf, String>>(
                &titolo.clone(),
                true,
                move |ferma, av| {
                    let a = |x: f64| av.con_unita((x * 100.0) as usize, 100, "%");
                    Ok(cd::prepara(&ffmpeg, ffprobe.as_deref(), &lista, &cartella, ferma, &a))
                },
                move |s, esito, f| match esito {
                    Ok(c) => {
                        s.campi.metti_testo("da_masterizzare", &c.display().to_string());
                        f.avviso(&titolo, tf("CD audio pronto in {0}.", &[&c.display()]));
                    }
                    Err(e) => f.attenzione(&titolo, e),
                },
            );
        });
    }

    /// «Masterizza»: l'ISO o la cartella del CD audio scritti in «Da masterizzare».
    pub fn masterizza(&mut self, f: &mut Finestra) {
        let titolo = t("Masterizza");
        let cosa = PathBuf::from(self.campi.testo("da_masterizzare").trim());
        let iso = cosa.is_file() && cosa.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"));
        let cd_audio = cosa.is_dir() && cosa.join("CD.cue").is_file();
        if !iso && !cd_audio {
            f.avviso(&titolo, t("Scrivi in «Da masterizzare» un'immagine .iso o una cartella preparata con «Prepara CD audio»."));
            return;
        }
        let unita = self.campi.testo("unita").trim().to_string();
        let xorriso = self.programma_disco(&strumento::XORRISO);
        let wodim = self.programma_disco(&strumento::WODIM);
        let domanda = tf("Masterizzare {0} nel lettore {1}? Metti un disco vuoto: quello che c'è sopra non si recupera.", &[&cosa.display(), &unita]);
        f.chiedi::<Video>(&titolo.clone(), domanda, move |_, f| {
            f.in_fondo::<Video, Result<(), String>>(
                &titolo.clone(),
                true,
                move |ferma, _| Ok(cd::masterizza(&cosa, &unita, xorriso.as_deref(), wodim.as_deref(), ferma)),
                move |_, esito, f| match esito {
                    Ok(()) => f.avviso(&titolo, t("Masterizzazione avviata o finita: controlla il disco.")),
                    Err(e) => f.attenzione(&titolo, e),
                },
            );
        });
        f.segna_irreversibile();
    }
}

impl Scheda for Video {
    fn titolo(&self) -> &'static str {
        self.nome()
    }

    fn sezione(&self) -> &'static str {
        if self.audio { "Audio" } else { "Video" }
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        // ogni volta: FFmpeg installato o tolto dall'altra sezione si vede subito
        if !f.occupato() {
            self.leggi_stato(f, false);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        // aperta mentre girava un altro lavoro: lo stato di FFmpeg si legge appena si puo'
        if !self.letto && !f.occupato() {
            self.leggi_stato(f, false);
        }
        let p = f.palette();
        self.scheda_ffmpeg(ui, f);
        self.strumenti(ui, f);
        ui.separator();
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        ui.horizontal_wrapped(|ui| {
            self.campi.casella(ui, "sotto", &t("anche sottocartelle"));
            if self.audio {
                self.campi.casella(ui, "dai_video", &t("anche l'audio dei video"));
            }
            self.campi.tendina(ui, "formato", &t("Formato"), 300.0);
        });
        let o = self.opzioni();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(o.formato.ricodifica(), |ui| {
                self.campi.tendina(ui, "qualita", &t("Qualità"), 160.0);
            });
            if !self.audio {
                ui.add_enabled_ui(o.formato.ricodifica(), |ui| {
                    self.campi.tendina(ui, "risoluzione", &t("Risoluzione massima"), 140.0);
                });
            }
            ui.add_enabled_ui(o.formato.limite_possibile(), |ui| {
                self.campi.tendina(ui, "limite", &t("Dimensione massima"), 190.0);
                if self.limite_in_gb() {
                    self.campi.campo(ui, "limite_gb", &t("GB per file"), 60.0);
                }
            });
        });
        if o.limite.is_some() {
            let nota = if self.audio {
                t("Il bitrate si calcola dalla durata di ogni file per stare nel limite.")
            } else {
                t("Prima si cerca la compressione più forte senza perdita visibile (VMAF, con ab-av1) che stia nel limite; se non c'è, il video si porta al limite e la qualità può calare. Sempre col processore.")
            };
            ui.label(RichText::new(nota).small().color(p.muto));
        }
        ui.horizontal_wrapped(|ui| {
            if !self.audio {
                ui.add_enabled_ui(o.formato.codec().is_some(), |ui| {
                    self.campi.casella(ui, "scheda", &t("Usa la scheda video (più veloce, file un po' più grandi)"));
                });
                ui.add_enabled_ui(o.formato.codificatore_cpu().is_some() && !o.scheda, |ui| {
                    self.campi.casella(ui, "vmaf", &t("Qualità automatica (VMAF, con ab-av1: più lento)"));
                });
            }
            ui.add_enabled_ui(o.formato.volume_possibile(), |ui| {
                self.campi.casella(ui, "volume", &t("Volume uniforme (EBU R128)"));
            });
            if o.formato.dvd() {
                self.campi.casella(ui, "ntsc", &t("NTSC (America, Giappone) invece di PAL"));
            }
        });
        if !self.audio {
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(o.formato.codec().is_some() && o.limite.is_none(), |ui| {
                    self.campi.casella(ui, "audio_originale", &t("Audio com'è (TrueHD, AC3…) quando il formato lo permette"));
                });
                ui.add_enabled_ui(o.formato.ricodifica() && !o.formato.solo_audio(), |ui| {
                    self.campi.casella(ui, "sdr", &t("Video HDR in SDR (colori giusti su ogni schermo)"));
                });
                self.campi.casella(ui, "serie", &t("Serie TV dal disco: nomina gli episodi"));
                if self.campi.spunta("serie") {
                    self.campi.campo(ui, "stagione", &t("Stagione"), 40.0);
                    self.campi.campo(ui, "episodio", &t("Primo episodio"), 40.0);
                }
            });
            ui.label(
                RichText::new(t("Dischi: si leggono DVD (VIDEO_TS) e Blu-ray (BDMV) solo senza protezione; Master Organizer non toglie CSS né AACS."))
                    .small()
                    .color(p.muto),
            );
        }
        self.campi.cartella(ui, p, "arrivo", &t("Cartella di arrivo (vuota = accanto agli originali)"));
        ui.horizontal_wrapped(|ui| {
            self.campi.casella(ui, "elimina", &t("Elimina gli originali dopo la conversione (vanno nel Cestino)"));
            let solo_audio = self.opzioni().formato.solo_audio();
            let nota = if self.campi.spunta("elimina") && !self.audio && solo_audio {
                t("Togliendo solo l'audio, i video restano dove sono.")
            } else if self.campi.spunta("elimina") && self.audio {
                t("Solo i file audio convertiti bene, mai i video; si recuperano dal Cestino.")
            } else if self.campi.spunta("elimina") {
                t("Solo quelli convertiti bene; si recuperano dal Cestino.")
            } else {
                t("Gli originali restano dove sono.")
            };
            ui.label(RichText::new(nota).color(p.muto));
        });
        ui.add_space(6.0);
        let cerca = segna("Avvia ricerca");
        let mut voci = vec![cerca, segna("Converti gli spuntati"), segna("Anteprima"), segna("Apri"), segna("Info")];
        if !self.audio {
            voci.push(segna("Tracce…"));
        }
        match Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato()) {
            Some(0) => self.cerca(f),
            Some(1) => self.converti(f),
            Some(2) => self.mostra_anteprima(f),
            Some(3) => self.apri_scelto(f),
            Some(4) => self.mostra_info(f),
            Some(5) => self.scegli_tracce(f),
            _ => {}
        }
        egui::CollapsingHeader::new(t("CD e masterizzazione")).id_salt(("dischi", self.audio)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.campi.campo(ui, "unita", &t("Lettore"), 120.0);
                if self.audio {
                    self.campi.casella(ui, "in_rete", &t("Nomi delle tracce da MusicBrainz e controllo AccurateRip (in rete)"));
                }
            });
            self.campi.campo(ui, "da_masterizzare", &t("Da masterizzare (immagine .iso o cartella del CD audio)"), 420.0);
            let voci: Vec<&str> = if self.audio {
                vec![segna("Importa CD audio"), segna("Prepara CD audio"), segna("Masterizza")]
            } else {
                vec![segna("Masterizza")]
            };
            match Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato()).and_then(|i| voci.get(i).copied()) {
                Some("Importa CD audio") => self.importa_cd(f),
                Some("Prepara CD audio") => self.prepara_cd(f),
                Some("Masterizza") => self.masterizza(f),
                _ => {}
            }
        });
        self.tab.disegna(ui, p, f);
        self.disegna_anteprima(ui, f);
        self.disegna_info(ui);
        self.disegna_tracce(ui, f);
    }
}

/// Resta almeno una traccia audio spuntata, o il file non ne ha.
fn resta_audio(elenco: &[Flusso], tieni: &[bool]) -> bool {
    let audio = || elenco.iter().zip(tieni).filter(|(x, _)| x.tipo == 'a');
    audio().next().is_none() || audio().any(|(_, si)| *si)
}

/// Una riga della finestra delle tracce: «ITA 5.1 · truehd · commento».
fn riga_traccia(x: &Flusso) -> String {
    let mut pezzi = vec![if x.lingua.is_empty() { format!("#{}", x.n + 1) } else { x.lingua.to_uppercase() }];
    if let Some(c) = x.canali.filter(|_| x.tipo == 'a') {
        pezzi[0] = format!("{} {}", pezzi[0], video::tracce::canali_in_breve(c));
    }
    pezzi.push(x.codec.clone());
    if !x.titolo.is_empty() {
        pezzi.push(x.titolo.clone());
    }
    pezzi.join(" · ")
}

#[cfg(test)]
#[path = "prove/video.rs"]
mod prove;
