// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Recupera file: i file cancellati che un disco NTFS, FAT32 o exFAT ricorda ancora. Il disco si apre in sola
//! lettura e si salva sempre su un altro.

use std::path::Path;
use std::sync::Arc;

use egui::{RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::lingua::segna;
use organizer_core::recupero::{self, Cancellato, Profondo, Salvato, Scelte, Stato, Trovati, Unita, Volume};
use organizer_core::{Esito, t, tf};

use crate::campi::{Campi, menu_voci};
use crate::pulsanti::{Pulsante, Stile};
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag, apri_file};

/// Righe mostrate al massimo: un disco usato da anni ne ricorda milioni.
const RIGHE: usize = 20_000;

/// I tipi di file fra cui scegliere, con le loro estensioni (nessuna = tutti).
const TIPI: [(&str, &[&str]); 6] = [
    (segna("Tutti i file"), &[]),
    (segna("Foto"), &["jpg", "jpeg", "png", "gif", "heic", "avif", "webp", "tif", "tiff", "bmp", "raw", "dng", "cr2", "cr3", "nef", "arw", "psd"]),
    (segna("Video"), &["mp4", "mkv", "avi", "mov", "m4v", "mts", "m2ts", "wmv", "webm", "mpg", "mpeg", "3gp", "ts"]),
    (segna("Musica"), &["mp3", "flac", "m4a", "m4b", "ogg", "opus", "wav", "wma", "aac", "aiff"]),
    (segna("Documenti"), &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "txt", "rtf", "csv", "epub", "md"]),
    (segna("Archivi"), &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "iso"]),
];

/// Il disco aperto e quello che ci si e' trovato.
struct Letto {
    /// `None` = e' un'immagine
    lettera: Option<char>,
    vol: Arc<Volume>,
    /// quelli della ricerca veloce, poi quelli della ricerca profonda
    trovati: Trovati,
    veloci: usize,
    /// disco con le testine: si legge in fila
    piatti: bool,
    profondo: Option<Profondo>,
}

/// La foto di un file non ancora salvato.
struct Anteprima {
    nome: String,
    foto: (u32, u32, Vec<u8>),
    trama: Option<egui::TextureHandle>,
}

/// Lato massimo dell'anteprima.
const LATO: u32 = 420;

pub struct Recupera {
    campi: Campi,
    pub tab: Tabella<usize>,
    dischi: Vec<Unita>,
    disco: String,
    letto: Option<Letto>,
    anteprima: Option<Anteprima>,
    /// quanti passano il filtro (nell'elenco ce ne stanno al massimo `RIGHE`)
    pub passano: usize,
}

impl Default for Recupera {
    fn default() -> Self {
        let tipi: Vec<&'static str> = TIPI.iter().map(|(n, _)| *n).collect();
        Recupera {
            campi: Campi::nuovi()
                .con_testo("cerca", "")
                .con_scelta("tipo", &tipi)
                .con_spunta("persi", false)
                .con_testo("destinazione", "")
                .con_spunta("cartelle", true)
                .non_ricordare(&["cerca"])
                .fuori_firma(&["cerca", "tipo", "persi", "destinazione", "cartelle"]),
            tab: Tabella::new(
                &["file", "cartella", "misura", "modificato", "si recupera"],
                &[260.0, 250.0, 90.0, 130.0, 130.0],
            ),
            dischi: Vec::new(),
            disco: String::new(),
            letto: None,
            anteprima: None,
            passano: 0,
        }
    }
}

fn voce(u: &Unita) -> String {
    let nome = if u.nome.is_empty() { String::new() } else { format!("  {}", recupero::pulito(&u.nome)) };
    format!("{}:{nome}  ({})", u.lettera, misura(u.byte as f64))
}

fn tag(s: Stato) -> Tag {
    match s {
        Stato::Intero => Tag::Tieni,
        Stato::Incerto | Stato::Parziale(_) => Tag::Nessuno,
        Stato::Svuotato | Stato::Perso => Tag::Spento,
    }
}

fn quando(s: Option<i64>) -> String {
    s.and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_default()
}

impl Recupera {
    fn scelta(&self) -> Option<&Unita> {
        self.dischi.iter().find(|u| voce(u) == self.disco)
    }

    /// `apri` gira fuori dalla finestra: puo' aspettare il permesso di Windows.
    fn leggi(&mut self, assaggia: bool, f: &mut Finestra, apri: impl FnOnce() -> Esito<(Option<char>, Volume)> + Send + 'static) {
        let partito = f.in_fondo::<Recupera, Letto>(
            &t("Recupera file"),
            true,
            move |ferma, av| {
                let (lettera, vol) = apri()?;
                let trovati = recupero::cerca(&vol, Scelte { assaggia }, Some(ferma), Some(&|a, b| av.av(a, b)))?;
                let veloci = trovati.file.len();
                Ok(Letto { lettera, vol: Arc::new(vol), trovati, veloci, piatti: !assaggia, profondo: None })
            },
            |s, letto, f| {
                let rotto = letto.trovati.illeggibili > 0;
                s.letto = Some(letto);
                s.elenca(f);
                if rotto {
                    f.attenzione(&t("Recupera file"), t("Il disco ha parti che non si leggono: copialo prima che peggiori."));
                }
            },
        );
        if partito {
            self.letto = None;
            self.anteprima = None;
            self.passano = 0;
            self.tab.svuota(f, Vec::new());
        }
    }

    pub fn cerca(&mut self, f: &mut Finestra) {
        let Some(u) = self.scelta() else {
            f.avviso(&t("Recupera file"), t("Scegli prima il disco."));
            return;
        };
        let (lettera, piatti) = (u.lettera, u.ssd == Some(false));
        self.leggi(!piatti, f, move || Ok((Some(lettera), recupero::apri(lettera)?)));
    }

    pub fn da_immagine(&mut self, f: &mut Finestra) {
        let Some(p) = apri_file(&t("Immagine di un disco"), &["img", "dd", "raw", "bin"]) else { return };
        self.leggi(true, f, move || Ok((None, recupero::apri_immagine(&p)?)));
    }

    /// Comincia la ricerca profonda, o la riprende da dove si era fermata.
    pub fn cerca_a_fondo(&mut self, f: &mut Finestra) {
        if f.occupato() {
            return;
        }
        let Some(letto) = &mut self.letto else { return };
        let gia: Vec<Cancellato> = letto.trovati.file.get(..letto.veloci).unwrap_or_default().to_vec();
        let (vol, piatti, pronto) = (Arc::clone(&letto.vol), letto.piatti, letto.profondo.take());
        f.in_fondo::<Recupera, (Profondo, Vec<Cancellato>, Option<String>)>(
            &t("Ricerca profonda"),
            true,
            move |ferma, av| {
                let mut p = match pronto {
                    Some(p) => p,
                    None => Profondo::nuovo(&vol, &gia, piatti)?,
                };
                // anche se qualcosa va storto, quello che si e' trovato resta
                let male = p.avanti(Some(ferma), Some(&|a, b| av.con_unita(a, b, "MB"))).err().map(|e| e.to_string());
                let file = p.file();
                Ok((p, file, male))
            },
            |s, (p, file, male), f| {
                let Some(letto) = &mut s.letto else { return };
                let (quanti, percento, finita) = (file.len(), p.percento(), p.finita());
                letto.trovati.file.truncate(letto.veloci);
                letto.trovati.file.extend(file);
                let rotto = p.illeggibili() > 0;
                letto.profondo = Some(p);
                s.elenca(f);
                if rotto {
                    f.attenzione(&t("Recupera file"), t("Il disco ha parti che non si leggono: copialo prima che peggiori."));
                }
                f.stato(if finita {
                    tf("Ricerca profonda finita: {0} file in più.", &[&quanti])
                } else {
                    tf("Ricerca profonda ferma al {0}%: {1} file in più finora.", &[&percento, &quanti])
                });
                if let Some(male) = male {
                    f.attenzione(&t("Ricerca profonda"), male);
                }
            },
        );
    }

    /// Mostra la foto della riga scelta, senza salvarla.
    pub fn mostra_anteprima(&mut self, f: &mut Finestra) {
        let riga = self.tab.selezionate().first().and_then(|i| self.tab.righe.get(*i));
        let scelto = self.letto.as_ref().zip(riga).and_then(|(l, r)| Some((Arc::clone(&l.vol), l.trovati.file.get(r.ogg)?.clone())));
        let Some((vol, c)) = scelto else {
            f.avviso(&t("Anteprima"), t("Scegli prima una foto nella tabella."));
            return;
        };
        let nome = recupero::pulito(&c.nome);
        f.in_fondo::<Recupera, Option<(u32, u32, Vec<u8>)>>(
            &t("Anteprima"),
            false,
            move |_, _| Ok(recupero::anteprima(&vol, &c, LATO)),
            move |s, foto, f| match foto {
                Some(foto) => {
                    f.stato(nome.clone());
                    s.anteprima = Some(Anteprima { nome, foto, trama: None });
                }
                None => {
                    s.anteprima = None;
                    f.avviso(&t("Anteprima"), tf("{0}: non è una foto che so mostrare, o è rovinata.", &[&nome]));
                }
            },
        );
    }

    fn disegna_anteprima(&mut self, ui: &Ui) {
        let Some(a) = &mut self.anteprima else { return };
        let ctx = ui.ctx().clone();
        let mut aperta = true;
        egui::Window::new(&a.nome).id(egui::Id::unique("recupera_anteprima")).open(&mut aperta).collapsible(false).resizable(false).default_pos(ctx.content_rect().center()).pivot(egui::Align2::CENTER_CENTER).show(&ctx, |ui| {
            let (largo, alto, punti) = &a.foto;
            let trama = a.trama.get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([*largo as usize, *alto as usize], punti);
                ctx.load_texture("recupera_anteprima", img, Default::default())
            });
            ui.image((trama.id(), egui::vec2(*largo as f32, *alto as f32)));
        });
        if !aperta {
            self.anteprima = None;
        }
    }

    /// Riempie la tabella con i file che passano il filtro.
    fn elenca(&mut self, f: &mut Finestra) {
        self.tab.svuota(f, Vec::new());
        let Some(letto) = &self.letto else { return };
        let cerca = self.campi.testo("cerca").to_lowercase();
        let estensioni = TIPI.get(self.campi.indice("tipo")).map_or(&[][..], |(_, e)| *e);
        let persi = self.campi.spunta("persi");
        let passa = |c: &Cancellato| {
            let est = || c.nome.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
            (persi || c.stato.si_puo()) && (estensioni.is_empty() || estensioni.contains(&est().as_str())) && c.contiene(&cerca)
        };
        self.passano = 0;
        for (i, c) in letto.trovati.file.iter().enumerate().filter(|(_, c)| passa(c)) {
            self.passano += 1;
            if self.passano > RIGHE {
                continue;
            }
            let valori =
                vec![recupero::pulito(&c.nome), c.cartella_mostrata(), misura(c.byte as f64), quando(c.modificato), c.stato.parola()];
            self.tab.aggiungi(i, valori, Come::default().attivo(false).bloccato(!c.stato.si_puo()).tag(tag(c.stato)));
        }
        f.stato(tf("{0} file cancellati trovati.", &[&self.passano]));
    }

    pub fn salva(&mut self, f: &mut Finestra) {
        let Some(letto) = &self.letto else { return };
        let file: Vec<Cancellato> =
            self.tab.scelti(f, &Vec::new()).into_iter().filter_map(|i| letto.trovati.file.get(*i)).cloned().collect();
        if file.is_empty() {
            f.avviso(&t("Recupera file"), t("Spunta i file da recuperare."));
            return;
        }
        let Some(dest) = self.campi.cartella_valida("destinazione", f, segna("cartella")) else { return };
        let (vol, lettera, cartelle) = (Arc::clone(&letto.vol), letto.lettera, self.campi.spunta("cartelle"));
        f.in_fondo::<Recupera, Option<(Vec<Salvato>, Vec<String>)>>(
            &t("Recupera file"),
            true,
            move |ferma, av| {
                if vietata(lettera, &dest) {
                    return Ok(None);
                }
                let mut errori = Vec::new();
                let fatti =
                    recupero::salva_tutti(&vol, &file, &dest, cartelle, &mut errori, Some(ferma), Some(&|a, b| av.con_unita(a, b, "file")));
                Ok(Some((fatti, errori)))
            },
            |_, esito, f| {
                let titolo = t("Recupera file");
                let Some((fatti, errori)) = esito else {
                    f.attenzione(&titolo, t("Scegli una cartella su un altro disco: salvare qui cancellerebbe per sempre proprio i file che cerchi."));
                    return;
                };
                let male: Vec<&Salvato> = fatti.iter().filter(|s| s.rovinato()).collect();
                let mut testo = recupero::in_breve(&fatti, errori.len());
                f.stato(testo.clone());
                let nomi = male.iter().map(|s| organizer_core::base::nome(&s.dove));
                for riga in nomi.chain(errori.iter().cloned()).take(10) {
                    testo.push('\n');
                    testo.push_str(&riga);
                }
                if male.is_empty() && errori.is_empty() { f.avviso(&titolo, testo) } else { f.attenzione(&titolo, testo) }
            },
        );
    }
}

/// Un'immagine si puo' salvare ovunque; un disco vero mai su se stesso.
fn vietata(lettera: Option<char>, dest: &Path) -> bool {
    lettera.is_some_and(|l| recupero::destinazione_vietata(l, dest))
}

impl Scheda for Recupera {
    fn titolo(&self) -> &'static str {
        "Recupera file"
    }

    fn sezione(&self) -> &'static str {
        "Recupera"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.dischi = recupero::unita();
        if self.scelta().is_none() {
            self.disco = self.dischi.first().map(voce).unwrap_or_default();
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.add(
            egui::Label::new(
                RichText::new(t("Appena perdi un file smetti di usare quel disco: ogni cosa nuova può scriverci sopra. Qui il disco si legge soltanto, e i file si salvano su un altro.")).color(p.muto),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let libero = !f.occupato();
        ui.horizontal_wrapped(|ui| {
            if !self.dischi.is_empty() {
                ui.label(t("Disco"));
                let voci: Vec<String> = self.dischi.iter().map(voce).collect();
                menu_voci(ui, "recupera_disco", &t("Disco"), &voci, &mut self.disco, 260.0);
                if ui.add(Pulsante::new(t("Cerca i file cancellati"), p).stile(Stile::Accento).attivo(libero)).clicked() {
                    self.cerca(f);
                }
            }
            if ui.add(Pulsante::new(t("Apri l'immagine di un disco"), p).attivo(libero)).clicked() {
                self.da_immagine(f);
            }
        });
        // con un'immagine aperta il disco scelto qui sopra non c'entra
        let immagine = self.letto.as_ref().is_some_and(|l| l.lettera.is_none());
        if !immagine && self.scelta().is_some_and(|u| u.ssd == Some(true)) {
            ui.add(
                egui::Label::new(
                    RichText::new(t("Questo è un SSD: di solito svuota i file cancellati in pochi secondi, e allora nessun programma li riporta indietro.")).color(p.muto),
                )
                .wrap(),
            );
        }
        if let Some(letto) = &self.letto {
            // None = mai cominciata, Some(n) = ferma al n%
            let punto = letto.profondo.as_ref().map(|p| (p.percento(), p.finita()));
            if !matches!(punto, Some((_, true))) {
                let voce = match punto {
                    Some((n, _)) => tf("Continua la ricerca profonda ({0}%)", &[&n]),
                    None => t("Ricerca profonda"),
                };
                ui.horizontal_wrapped(|ui| {
                    if ui.add(Pulsante::new(voce, p).attivo(libero)).clicked() {
                        self.cerca_a_fondo(f);
                    }
                    ui.label(RichText::new(t("Trova anche i file di cui il disco ha perso nome e cartella. Legge tutto lo spazio libero: può durare ore, ma si ferma e si riprende.")).color(p.muto));
                });
            }
            let mut cambiato = false;
            ui.horizontal_wrapped(|ui| {
                cambiato |= self.campi.campo(ui, "cerca", &t("Nome o cartella"), 220.0).changed();
                cambiato |= self.campi.tendina(ui, "tipo", &t("Tipo"), 130.0);
                cambiato |= self.campi.casella(ui, "persi", &t("Anche quelli ormai persi")).changed();
            });
            if cambiato {
                self.elenca(f);
            }
            let nascosti = self.letto.as_ref().map_or(0, |l| l.trovati.file.len()).saturating_sub(self.passano);
            if nascosti > 0 {
                ui.label(RichText::new(tf("Altri {0} file trovati non passano questo filtro.", &[&nascosti])).color(p.muto));
            }
            if self.passano > RIGHE {
                ui.label(RichText::new(tf("Qui i primi {0} di {1}: restringi col nome o col tipo.", &[&RIGHE, &self.passano])).color(p.muto));
            }
            self.campi.cartella(ui, p, "destinazione", &t("Salva in"));
            ui.horizontal_wrapped(|ui| {
                self.campi.casella(ui, "cartelle", &t("Ricrea le cartelle di prima"));
                if ui.add(Pulsante::new(t("Recupera gli scelti"), p).stile(Stile::Accento).attivo(libero)).clicked() {
                    self.salva(f);
                }
                if ui.add(Pulsante::new(t("Anteprima"), p).attivo(libero)).clicked() {
                    self.mostra_anteprima(f);
                }
            });
        }
        self.tab.disegna(ui, p, f);
        self.disegna_anteprima(ui);
    }
}

#[cfg(test)]
#[path = "prove/recupera.rs"]
pub(crate) mod prove;
