// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Disco (`SchedaDisco`): tutto un disco (o una cartella) in un colpo, come i programmi che
//! mostrano lo spazio a blocchi. In alto i dischi con lo spazio libero; poi la mappa a blocchi
//! annidata (ogni file e' un blocco colorato per estensione, le cartelle si aprono dentro), e sotto
//! l'albero delle cartelle dalla piu' pesante, il peso per estensione e i file piu' grandi.
//! Clic = scegli, doppio clic = entra. La voce scelta si apre nella sua cartella, va al Cestino
//! (anche una cartella intera, mai quelle del sistema) o, se e' un file, si elimina per sempre.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use organizer_core::analisi::misura;
use organizer_core::spazio::disco::{self as dc, Albero, Blocco, NESSUNO, Tipo, Unita};
use organizer_core::lingua::segna;
use organizer_core::{Errore, processo, recupero, sicuro, t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};

/// Altezza della mappa a blocchi: quella che resta tolto lo spazio per l'elenco, fra questi due.
const MAPPA_MIN: f32 = 170.0;
const MAPPA_MAX: f32 = 520.0;
/// Lo spazio che la mappa lascia sotto di se' (linguette ed elenco).
const SPAZIO_ELENCO: f32 = 220.0;
/// Altezza di una riga degli elenchi.
const RIGA: f32 = 22.0;
/// Quanti blocchi al massimo nella mappa (oltre, le cartelle restano chiuse).
const TETTO_BLOCCHI: usize = 30_000;

/// I colori delle estensioni piu' pesanti, quelli di WinDirStat (le altre in grigio). Sulla mappa
/// vengono resi brillanti e ombreggiati a cuscino.
const COLORI: [[u8; 3]; 18] = [
    [0, 0, 255],
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [255, 170, 0],
    [0, 85, 255],
    [255, 0, 85],
    [85, 255, 0],
    [170, 0, 255],
    [0, 255, 85],
    [255, 0, 170],
    [0, 170, 255],
    [255, 85, 0],
    [0, 255, 170],
    [85, 0, 255],
    [255, 255, 255],
];
const GRIGIO: [u8; 3] = [138, 138, 138];
/// Cartella chiusa troppo piccola per aprirsi, spazio libero, spazio che non si vede.
const CARTELLA: [u8; 3] = [122, 134, 150];
const LIBERO: [u8; 3] = [70, 110, 70];
const IGNOTO: [u8; 3] = [150, 120, 90];

/// Il colore di base (brillante) di un'estensione: quello della mappa e della legenda.
fn colore_estensione(k: usize) -> [u8; 3] {
    dc::rendi_brillante(COLORI.get(k).copied().unwrap_or(GRIGIO))
}

/// Per che cosa e' stata calcolata la mappa: (nodo, larghezza, altezza, versione dell'albero).
type ChiaveMappa = (u32, u32, u32, u64);

/// Che cosa mostra l'elenco sotto la mappa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vista {
    #[default]
    Cartelle,
    Estensioni,
    Grandi,
}

pub struct Disco {
    pub campi: Campi,
    pub unita: Vec<Unita>,
    pub albero: Option<Albero>,
    /// Il nodo mostrato nella mappa.
    pub qui: u32,
    /// La voce scelta (clic sulla mappa o sull'elenco).
    pub scelto: Option<u32>,
    /// Le cartelle aperte nell'albero.
    pub aperti: HashSet<u32>,
    pub vista: Vista,
    /// Cresce a ogni cambio dell'albero: la mappa si ricalcola.
    versione: u64,
    /// (nodo, larghezza, altezza, versione) e i blocchi calcolati per quelli.
    mappa: Option<(ChiaveMappa, Vec<Blocco>, egui::TextureHandle)>,
    /// La voce che sta per essere cancellata per sempre (per toglierla dall'albero dopo).
    in_eliminazione: Option<u32>,
    unita_lette: bool,
}

impl Default for Disco {
    fn default() -> Self {
        Disco {
            campi: Campi::nuovi().con_testo("cartella", "").con_spunta("veloce", false),
            unita: Vec::new(),
            albero: None,
            qui: 0,
            scelto: None,
            aperti: HashSet::new(),
            vista: Vista::Cartelle,
            versione: 0,
            mappa: None,
            in_eliminazione: None,
            unita_lette: false,
        }
    }
}

/// Il colore di base di un nodo nella mappa e nella legenda.
fn colore_base(a: &Albero, i: u32) -> [u8; 3] {
    match a.nodo(i) {
        Some(n) if n.tipo == Tipo::File => colore_estensione(n.estensione as usize),
        Some(n) if n.tipo == Tipo::Cartella => dc::rendi_brillante(CARTELLA),
        Some(n) if n.tipo == Tipo::Libero => dc::rendi_brillante(LIBERO),
        Some(n) if n.tipo == Tipo::Ignoto => dc::rendi_brillante(IGNOTO),
        _ => dc::rendi_brillante(GRIGIO),
    }
}

/// Lo stesso colore per le caselle dell'elenco.
fn colore(a: &Albero, i: u32) -> Color32 {
    let [r, g, b] = colore_base(a, i);
    Color32::from_rgb(r, g, b)
}

/// Disegna la mappa a cuscini in pixel: solo i blocchi in fondo (le foglie) hanno colore, la luce
/// fa il resto.
pub(crate) fn immagine_mappa(a: &Albero, blocchi: &[Blocco], w: usize, h: usize, sfondo: Color32) -> egui::ColorImage {
    let mut pixel = vec![sfondo; w * h];
    for b in blocchi.iter().filter(|b| !b.aperto) {
        let base = colore_base(a, b.nodo);
        let (x0, x1) = ((b.x.round().max(0.0) as usize).min(w), ((b.x + b.w).round().max(0.0) as usize).min(w));
        let (y0, y1) = ((b.y.round().max(0.0) as usize).min(h), ((b.y + b.h).round().max(0.0) as usize).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                let [r, g, bl] = dc::ombreggia(base, b.cuscino, x as f64, y as f64);
                pixel[y * w + x] = Color32::from_rgb(r, g, bl);
            }
        }
    }
    egui::ColorImage::new([w, h], pixel)
}

/// Il nome da mostrare: per i file piccoli messi insieme, quanti sono.
pub fn nome_di(a: &Albero, i: u32) -> String {
    match a.nodo(i) {
        Some(n) if n.tipo == Tipo::Altri => tf("{0} file più piccoli", &[&n.file]),
        Some(n) if n.tipo == Tipo::Libero => t("Spazio libero"),
        Some(n) if n.tipo == Tipo::Ignoto => t("Spazio occupato, non letto"),
        Some(n) => n.nome.clone(),
        None => String::new(),
    }
}

impl Disco {
    /// Rilegge i dischi del computer (all'apertura e con «Aggiorna dischi»).
    pub fn leggi_unita(&mut self) {
        self.unita = dc::unita();
        // nelle schermate del sito i dischi veri di chi le scatta non si vedono
        if cfg!(feature = "diagnostica")
            && organizer_core::ambiente::variabile_piena("ORGANIZER_SCHERMATA_CARTELLA").is_some()
        {
            self.unita.clear();
        }
        self.unita_lette = true;
    }

    /// Legge tutta la cartella del campo (o il disco scelto).
    pub fn analizza(&mut self, f: &mut Finestra) {
        let Some(c) = self.campi.cartella_valida("cartella", f, "cartella") else { return };
        let veloce = recupero::disco_intero(&c).filter(|_| self.campi.spunta("veloce"));
        f.in_fondo::<Disco, (Albero, Option<String>)>(
            &t("Analisi del disco"),
            true,
            move |ferma, av| {
                let g = av.come_fn();
                let mut perche = None;
                if let Some(lettera) = veloce {
                    match recupero::disco_veloce(lettera, Some(ferma), Some(&g)) {
                        Ok(a) => return Ok((a, None)),
                        Err(Errore::Annullato) => return Err(Errore::Annullato),
                        Err(e) => perche = Some(e.to_string()),
                    }
                }
                Ok((dc::scansiona(&c, Some(ferma), Some(&g)), perche))
            },
            |s, (a, perche), f| {
                let r = &a.nodi[0];
                let cartelle = a.nodi.iter().filter(|n| n.tipo == Tipo::Cartella).count();
                let mut stato = tf("{0} file, {1} in {2} cartelle.", &[&r.file, &misura(r.byte as f64), &cartelle]);
                if a.illeggibili > 0 {
                    stato.push(' ');
                    stato.push_str(&tf("{0} cartelle non leggibili (permessi).", &[&a.illeggibili]));
                }
                if !a.altri_dischi.is_empty() {
                    stato.push(' ');
                    stato.push_str(&tf("{0} altri dischi montati dentro, saltati.", &[&a.altri_dischi.len()]));
                }
                if a.fermato {
                    stato.push(' ');
                    stato.push_str(&t("Fermato: i pesi contano solo quello letto."));
                }
                if let Some(p) = perche {
                    stato.push(' ');
                    stato.push_str(&tf("Lettura veloce non riuscita ({0}): usata quella normale.", &[&p]));
                }
                f.stato(stato);
                s.albero = Some(a);
                s.qui = 0;
                s.scelto = None;
                s.aperti = HashSet::from([0]);
                s.versione += 1;
                s.leggi_unita();
            },
        );
    }

    /// Analizza un disco intero dalla fila dei dischi.
    pub fn analizza_unita(&mut self, percorso: &Path, f: &mut Finestra) {
        self.campi.metti_testo("cartella", &percorso.display().to_string());
        self.analizza(f);
    }

    /// Mostra nella mappa la cartella `i` (e la apre nell'albero).
    pub fn entra(&mut self, i: u32) {
        let Some(a) = &self.albero else { return };
        if a.nodo(i).is_some_and(|n| n.tipo == Tipo::Cartella && !n.tolto) {
            self.qui = i;
            self.scelto = Some(i);
            self.aperti.extend(a.catena(i));
        }
    }

    /// La cartella sopra quella della mappa.
    pub fn su(&mut self) {
        let Some(a) = &self.albero else { return };
        if let Some(p) = a.nodo(self.qui).map(|n| n.padre).filter(|&p| p != NESSUNO) {
            self.scelto = Some(self.qui);
            self.qui = p;
        }
    }

    /// La voce scelta, o un avviso se non ce n'e'.
    fn scelta(&self, f: &mut Finestra) -> Option<(u32, PathBuf, Tipo, u64)> {
        let (Some(a), Some(i)) = (&self.albero, self.scelto) else {
            f.avviso(&t("Disco"), t("Scegli prima una voce: clic sulla mappa o sull'elenco."));
            return None;
        };
        let n = a.nodo(i).filter(|n| !n.tolto)?;
        Some((i, a.percorso(i), n.tipo, n.byte))
    }

    /// Apre la cartella della voce scelta (per un file: quella che lo contiene; mai il file, che
    /// potrebbe essere un programma).
    pub fn apri(&mut self, f: &mut Finestra) {
        let Some((_, percorso, tipo, _)) = self.scelta(f) else { return };
        let cartella = if tipo == Tipo::File { percorso.parent().map(Path::to_path_buf).unwrap_or(percorso) } else { percorso };
        if let Err(e) = processo::apri(&cartella) {
            f.mostra_errore(&t("Disco"), organizer_core::Errore::Io(e));
        }
    }

    /// Manda al Cestino la voce scelta: un file o una cartella intera, dopo la domanda.
    pub fn cestina(&mut self, f: &mut Finestra) {
        let Some((i, percorso, tipo, byte)) = self.scelta(f) else { return };
        if tipo == Tipo::Altri {
            f.avviso(&t("Disco"), t("Questa voce mette insieme tanti file piccoli: scegline uno o la cartella."));
            return;
        }
        if tipo == Tipo::Libero || tipo == Tipo::Ignoto {
            f.avviso(&t("Disco"), t("Questa voce è spazio libero o spazio che la lettura non vede: non c'è niente da cancellare."));
            return;
        }
        if i == 0 || dc::intoccabile(&percorso) {
            f.attenzione(
                &t("Disco"),
                tf("«{0}» è una cartella del sistema o un disco intero: da qui non si cancella.", &[&percorso.display()]),
            );
            return;
        }
        let domanda = if tipo == Tipo::Cartella {
            tf("Mandare al Cestino la cartella «{0}» con tutto quello che contiene ({1})?", &[&percorso.display(), &misura(byte as f64)])
        } else {
            tf("Mandare al Cestino «{0}» ({1})?", &[&percorso.display(), &misura(byte as f64)])
        };
        f.chiedi::<Disco>(&t("Disco"), domanda, move |_, f| {
            let p2 = percorso.clone();
            f.in_fondo::<Disco, Result<(), String>>(
                &t("Cestino"),
                false,
                move |_, _| {
                    Ok(sicuro::giro_cestino(&t("Disco"), || {
                        sicuro::cestino(&p2, true).map_err(|e| format!("{}: {e}", p2.display()))
                    }))
                },
                move |s, esito, f| match esito {
                    Ok(()) => {
                        // nel frattempo puo' essere arrivata un'analisi nuova: stesso numero, altra voce
                        if s.albero.as_ref().is_some_and(|a| a.percorso(i) == percorso) {
                            s.togli(i);
                        }
                        f.stato(tf("Al Cestino: {0}.", &[&1]));
                    }
                    Err(e) => f.attenzione(&t("Disco"), e),
                },
            );
        });
    }

    /// Elimina per sempre il file scelto (solo i file: le cartelle vanno al Cestino).
    pub fn elimina(&mut self, f: &mut Finestra) {
        let Some((i, percorso, tipo, _)) = self.scelta(f) else { return };
        if tipo != Tipo::File {
            f.avviso(&t("Disco"), t("Per sempre si eliminano solo i file: le cartelle vanno al Cestino."));
            return;
        }
        if dc::dentro_sistema(std::path::Path::new(&percorso)) {
            f.avviso(&t("Disco"), t("Questo file sta in una cartella del sistema: da qui non si elimina."));
            return;
        }
        self.in_eliminazione = Some(i);
        crate::sezioni::integrita::elimina_per_sempre::<Disco>(f, "Disco", vec![percorso], |s, _| s.dopo_eliminazione());
    }

    /// Dopo «Elimina per sempre»: se il file non c'e' piu', esce dall'albero.
    fn dopo_eliminazione(&mut self) {
        let Some(i) = self.in_eliminazione.take() else { return };
        let sparito = self.albero.as_ref().is_some_and(|a| std::fs::symlink_metadata(a.percorso(i)).is_err());
        if sparito {
            self.togli(i);
        }
    }

    /// Toglie una voce dall'albero (andata via): la mappa si ricalcola, e se la mappa mostrava
    /// proprio quella cartella si torna a quella sopra.
    pub fn togli(&mut self, i: u32) {
        let Some(a) = &mut self.albero else { return };
        let padre = a.nodo(i).map_or(0, |n| n.padre);
        let dentro = a.catena(self.qui).contains(&i);
        a.togli(i);
        if dentro {
            self.qui = padre;
        }
        self.scelto = None;
        self.versione += 1;
    }

    // --- disegno ---------------------------------------------------------------------------

    /// La fila dei dischi: un pulsante per disco con la barra dell'occupato.
    fn disegna_unita(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let mut scelto: Option<PathBuf> = None;
        ui.horizontal_wrapped(|ui| {
            for u in &self.unita {
                let usato = u.totale.saturating_sub(u.libero);
                let quota = if u.totale > 0 { usato as f32 / u.totale as f32 } else { 0.0 };
                let (r, risposta) = ui.allocate_exact_size(vec2(190.0, 46.0), Sense::click());
                let fondo = if risposta.hovered() { p.premuto } else { p.campo };
                let pittore = ui.painter_at(r);
                pittore.rect_filled(r, 6.0, fondo);
                pittore.rect_stroke(r, 6.0, Stroke::new(1.0, p.bordo), StrokeKind::Inside);
                let liberi = pittore.text(
                    pos2(r.max.x - 10.0, r.min.y + 7.0),
                    Align2::RIGHT_TOP,
                    tf("{0} liberi", &[&misura(u.libero as f64)]),
                    FontId::proportional(11.0),
                    p.tenue,
                );
                // un nome lungo (sul Mac /Volumes/...) si accorcia: non finisce sopra lo spazio libero
                let mut nome = egui::text::LayoutJob::simple_singleline(u.percorso.display().to_string(), FontId::proportional(13.0), p.testo);
                nome.wrap = egui::text::TextWrapping::truncate_at_width((liberi.min.x - r.min.x - 18.0).max(20.0));
                pittore.galley(r.min + vec2(10.0, 6.0), pittore.layout_job(nome), p.testo);
                let barra = Rect::from_min_size(pos2(r.min.x + 10.0, r.max.y - 15.0), vec2(r.width() - 20.0, 6.0));
                pittore.rect_filled(barra, 3.0, p.linea);
                let piena = Rect::from_min_size(barra.min, vec2(barra.width() * quota.clamp(0.0, 1.0), barra.height()));
                pittore.rect_filled(piena, 3.0, if quota > 0.9 { p.errore } else { p.accento });
                let risposta = risposta.on_hover_text(tf(
                    "{0} usati su {1}. Clic per analizzare tutto il disco.",
                    &[&misura(usato as f64), &misura(u.totale as f64)],
                ) + "\n" + &u.percorso.display().to_string());
                if risposta.clicked() {
                    scelto = Some(u.percorso.clone());
                }
            }
        });
        if let Some(percorso) = scelto {
            if f.occupato() {
                f.avviso("Master Organizer", t("Aspetta che finisca il lavoro in corso."));
            } else {
                self.analizza_unita(&percorso, f);
            }
        }
    }

    /// Il percorso della cartella mostrata, ogni pezzo cliccabile.
    fn disegna_briciole(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let Some(a) = &self.albero else { return };
        let catena = a.catena(self.qui);
        let mut vai: Option<u32> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, &i) in catena.iter().enumerate() {
                if k > 0 {
                    ui.label(RichText::new("/").color(p.tenue));
                }
                let nome = nome_di(a, i);
                let testo = if k + 1 == catena.len() { RichText::new(nome).strong() } else { RichText::new(nome) };
                if ui.link(testo).clicked() {
                    vai = Some(i);
                }
            }
            if let Some(n) = a.nodo(self.qui) {
                ui.label(RichText::new(tf("{0}, {1} file", &[&misura(n.byte as f64), &n.file])).color(p.tenue));
            }
        });
        if let Some(i) = vai {
            self.entra(i);
        }
    }

    /// La mappa a blocchi annidata della cartella `qui`.
    fn disegna_mappa(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let larghezza = ui.available_width();
        let altezza = (ui.available_height() - SPAZIO_ELENCO).clamp(MAPPA_MIN, MAPPA_MAX);
        let (spazio, risposta) = ui.allocate_exact_size(vec2(larghezza, altezza), Sense::click());
        let pittore = ui.painter_at(spazio);
        pittore.rect_filled(spazio, 4.0, p.campo);
        pittore.rect_stroke(spazio, 4.0, Stroke::new(1.0, p.bordo), StrokeKind::Inside);
        let Some(a) = &self.albero else {
            pittore.text(
                spazio.center(),
                Align2::CENTER_CENTER,
                t("Scegli un disco qui sopra, o una cartella, e premi «Avvia ricerca»."),
                FontId::proportional(14.0),
                p.tenue,
            );
            return;
        };
        let (w, h) = ((spazio.width() - 2.0).max(1.0), (spazio.height() - 2.0).max(1.0));
        let chiave = (self.qui, w as u32, h as u32, self.versione);
        if self.mappa.as_ref().is_none_or(|(k, _, _)| *k != chiave) {
            let blocchi = dc::mappa(a, self.qui, f64::from(w), f64::from(h), 6.0, TETTO_BLOCCHI);
            let img = immagine_mappa(a, &blocchi, w as usize, h as usize, p.campo);
            let trama = ui.ctx().load_texture("disco_mappa", img, egui::TextureOptions::LINEAR);
            self.mappa = Some((chiave, blocchi, trama));
        }
        let Some((_, blocchi, trama)) = &self.mappa else { return };
        let origine = spazio.min + vec2(1.0, 1.0);
        let rett = |b: &Blocco| {
            Rect::from_min_max(
                origine + vec2(b.x as f32, b.y as f32),
                origine + vec2((b.x + b.w) as f32, (b.y + b.h) as f32),
            )
        };
        pittore.image(
            trama.id(),
            Rect::from_min_size(origine, vec2(w, h)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        // i nomi dei blocchi grandi del primo livello
        for b in blocchi.iter().filter(|b| b.fondo == 0 && b.w > 90.0 && b.h > 34.0) {
            let r = rett(b);
            let testo = format!("{}\n{}", nome_di(a, b.nodo), misura(a.nodo(b.nodo).map_or(0, |n| n.byte) as f64));
            let galleria = pittore.layout(testo, FontId::proportional(12.0), p.testo, (r.width() - 10.0).max(10.0));
            let sfondo = Rect::from_min_size(r.min + vec2(3.0, 3.0), galleria.size() + vec2(8.0, 4.0)).intersect(r);
            pittore.rect_filled(sfondo, 3.0, p.carta.gamma_multiply(0.85));
            pittore.with_clip_rect(r).galley(r.min + vec2(7.0, 5.0), galleria, p.testo);
        }
        // la voce scelta
        if let Some(b) = self.scelto.and_then(|s| blocchi.iter().find(|b| b.nodo == s)) {
            pittore.rect_stroke(rett(b), 0.0, Stroke::new(2.0, p.accento), StrokeKind::Inside);
        }
        let punto = |pos: Pos2| (f64::from(pos.x - origine.x), f64::from(pos.y - origine.y));
        if let Some(pos) = risposta.hover_pos() {
            let (x, y) = punto(pos);
            if let Some(b) = dc::blocco_in(blocchi, x, y) {
                let n = b.nodo;
                let dove = if a.nodo(n).is_some_and(|x| matches!(x.tipo, Tipo::Libero | Tipo::Ignoto)) {
                    nome_di(a, n)
                } else {
                    a.percorso(n).display().to_string()
                };
                let testo = format!(
                    "{}\n{}",
                    dove,
                    misura(a.nodo(n).map_or(0, |x| x.byte) as f64)
                );
                pittore.rect_stroke(rett(b), 0.0, Stroke::new(1.0, p.testo), StrokeKind::Inside);
                risposta.clone().on_hover_text_at_pointer(testo);
            }
        }
        let clic = risposta.clicked().then(|| risposta.interact_pointer_pos()).flatten();
        let doppio = risposta.double_clicked().then(|| risposta.interact_pointer_pos()).flatten();
        let mut entra: Option<u32> = None;
        if let Some(pos) = clic {
            let (x, y) = punto(pos);
            self.scelto = dc::blocco_in(blocchi, x, y).map(|b| b.nodo);
        }
        if let Some(pos) = doppio {
            let (x, y) = punto(pos);
            // si entra nella cartella del primo livello che contiene il punto
            entra = blocchi.iter().find(|b| b.fondo == 0 && x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h).map(|b| b.nodo);
        }
        if let Some(i) = entra {
            self.entra(i);
        }
    }

    /// Le righe visibili dell'albero: (nodo, profondita').
    fn righe_albero(&self) -> Vec<(u32, usize)> {
        let Some(a) = &self.albero else { return Vec::new() };
        let mut out = Vec::new();
        let mut pila = vec![(0u32, 0usize)];
        while let Some((i, d)) = pila.pop() {
            out.push((i, d));
            if self.aperti.contains(&i) {
                let figli: Vec<u32> = a.figli(i).collect();
                pila.extend(figli.into_iter().rev().map(|c| (c, d + 1)));
            }
        }
        out
    }

    /// L'albero delle cartelle, dalla piu' pesante: triangolo = apri/chiudi, clic = scegli,
    /// doppio clic su una cartella = mostrala nella mappa.
    fn disegna_albero(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let righe = self.righe_albero();
        let Some(a) = &self.albero else { return };
        let mut azione: Option<(u32, u8)> = None; // 0 = scegli, 1 = apri/chiudi, 2 = entra
        ScrollArea::vertical().id_salt("disco_albero").auto_shrink([false, false]).show_rows(ui, RIGA, righe.len(), |ui, da_a| {
            for &(i, d) in &righe[da_a] {
                let Some(n) = a.nodo(i) else { continue };
                let (r, risposta) = ui.allocate_exact_size(vec2(ui.available_width(), RIGA), Sense::click());
                let pittore = ui.painter_at(r);
                if self.scelto == Some(i) {
                    pittore.rect_filled(r, 3.0, p.selezione);
                } else if risposta.hovered() {
                    pittore.rect_filled(r, 3.0, p.premuto);
                }
                let x = r.min.x + 6.0 + d as f32 * 16.0;
                let cy = r.center().y;
                let ha_figli = n.tipo == Tipo::Cartella && !n.figli.is_empty();
                if ha_figli {
                    let punte = if self.aperti.contains(&i) {
                        vec![pos2(x, cy - 3.0), pos2(x + 8.0, cy - 3.0), pos2(x + 4.0, cy + 3.0)]
                    } else {
                        vec![pos2(x + 1.0, cy - 4.0), pos2(x + 7.0, cy), pos2(x + 1.0, cy + 4.0)]
                    };
                    pittore.add(Shape::convex_polygon(punte, p.tenue, Stroke::NONE));
                }
                // quadratino del colore (file) o della cartella
                let q = Rect::from_center_size(pos2(x + 18.0, cy), vec2(9.0, 9.0));
                pittore.rect_filled(q, 2.0, colore(a, i));
                let destra = r.max.x;
                let colonne = 360.0f32.min(r.width() * 0.45);
                let fine_nome = destra - colonne - 8.0;
                let nome = pittore.layout_no_wrap(nome_di(a, i), FontId::proportional(13.0), p.testo);
                pittore.with_clip_rect(Rect::from_min_max(r.min, pos2(fine_nome, r.max.y))).galley(
                    pos2(x + 28.0, cy - nome.size().y / 2.0),
                    nome,
                    p.testo,
                );
                // barra della quota sul padre, percentuale, peso, file
                // il libero e il non letto si confrontano con tutto il disco, il resto con la sua cartella
                let padre = if matches!(n.tipo, Tipo::Libero | Tipo::Ignoto) {
                    a.figli(n.padre).filter_map(|c| a.nodo(c)).map(|c| c.byte).sum::<u64>()
                } else {
                    a.nodo(n.padre).map_or(n.byte, |x| x.byte)
                }
                .max(1);
                let quota = n.byte as f32 / padre as f32;
                let barra = Rect::from_min_size(pos2(destra - colonne, cy - 4.0), vec2(90.0, 8.0));
                pittore.rect_filled(barra, 2.0, p.linea);
                pittore.rect_filled(Rect::from_min_size(barra.min, vec2(90.0 * quota.clamp(0.0, 1.0), 8.0)), 2.0, p.accento);
                let font = FontId::monospace(12.0);
                pittore.text(pos2(destra - colonne + 140.0, cy), Align2::RIGHT_CENTER, format!("{:.1}%", quota * 100.0), font.clone(), p.tenue);
                pittore.text(pos2(destra - 90.0, cy), Align2::RIGHT_CENTER, misura(n.byte as f64), font.clone(), p.testo);
                pittore.text(pos2(destra - 6.0, cy), Align2::RIGHT_CENTER, n.file.to_string(), font, p.tenue);
                if risposta.double_clicked() {
                    azione = Some((i, 2));
                } else if risposta.clicked() {
                    let sul_triangolo = risposta.interact_pointer_pos().is_some_and(|q| q.x < x + 12.0);
                    azione = Some((i, if sul_triangolo && ha_figli { 1 } else { 0 }));
                }
            }
        });
        match azione {
            Some((i, 0)) => self.scelto = Some(i),
            Some((i, 1)) => {
                if !self.aperti.remove(&i) {
                    self.aperti.insert(i);
                }
            }
            Some((i, _)) => self.entra(i),
            None => {}
        }
    }

    /// Il peso per estensione, con il colore della mappa.
    fn disegna_estensioni(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let Some(a) = &self.albero else { return };
        let totale = a.nodi[0].byte.max(1);
        let senza = t("(senza estensione)");
        ScrollArea::vertical().id_salt("disco_estensioni").auto_shrink([false, false]).show_rows(
            ui,
            RIGA,
            a.estensioni.len(),
            |ui, da_a| {
                for k in da_a {
                    let e = &a.estensioni[k];
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), RIGA), Sense::hover());
                    let pittore = ui.painter_at(r);
                    let cy = r.center().y;
                    let [cr, cg, cb] = colore_estensione(k);
                    let c = Color32::from_rgb(cr, cg, cb);
                    pittore.rect_filled(Rect::from_center_size(pos2(r.min.x + 12.0, cy), vec2(10.0, 10.0)), 2.0, c);
                    let nome = if e.nome.is_empty() { senza.clone() } else { format!(".{}", e.nome) };
                    pittore.text(pos2(r.min.x + 26.0, cy), Align2::LEFT_CENTER, nome, FontId::proportional(13.0), p.testo);
                    let font = FontId::monospace(12.0);
                    let destra = r.max.x;
                    let quota = e.byte as f64 * 100.0 / totale as f64;
                    pittore.text(pos2(destra - 230.0, cy), Align2::RIGHT_CENTER, format!("{quota:.1}%"), font.clone(), p.tenue);
                    pittore.text(pos2(destra - 100.0, cy), Align2::RIGHT_CENTER, misura(e.byte as f64), font.clone(), p.testo);
                    pittore.text(pos2(destra - 6.0, cy), Align2::RIGHT_CENTER, tf("{0} file", &[&e.file]), font, p.tenue);
                }
            },
        );
    }

    /// I file piu' grandi di tutto l'albero: clic = scegli (anche nella mappa, se ci si vede).
    fn disegna_grandi(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        let Some(a) = &self.albero else { return };
        let mut scegli: Option<PathBuf> = None;
        ScrollArea::vertical().id_salt("disco_grandi").auto_shrink([false, false]).show_rows(ui, RIGA, a.grandi.len(), |ui, da_a| {
            for (byte, percorso) in &a.grandi[da_a] {
                let (r, risposta) = ui.allocate_exact_size(vec2(ui.available_width(), RIGA), Sense::click());
                let pittore = ui.painter_at(r);
                let scelto = self.scelto.is_some_and(|s| a.percorso(s) == *percorso);
                if scelto {
                    pittore.rect_filled(r, 3.0, p.selezione);
                } else if risposta.hovered() {
                    pittore.rect_filled(r, 3.0, p.premuto);
                }
                let cy = r.center().y;
                let testo = pittore.layout_no_wrap(percorso.display().to_string(), FontId::proportional(13.0), p.testo);
                pittore.with_clip_rect(Rect::from_min_max(r.min, pos2(r.max.x - 120.0, r.max.y))).galley(
                    pos2(r.min.x + 8.0, cy - testo.size().y / 2.0),
                    testo,
                    p.testo,
                );
                pittore.text(pos2(r.max.x - 6.0, cy), Align2::RIGHT_CENTER, misura(*byte as f64), FontId::monospace(12.0), p.testo);
                if risposta.clicked() {
                    scegli = Some(percorso.clone());
                }
            }
        });
        if let Some(percorso) = scegli {
            self.scelto = a.trova(&percorso);
            if self.scelto.is_none() {
                f.stato(t("Questo file è fra quelli piccoli messi insieme: non si sceglie da qui."));
            }
        }
    }
}

impl Scheda for Disco {
    fn titolo(&self) -> &'static str {
        "Disco"
    }

    fn sezione(&self) -> &'static str {
        "Disco"
    }

    fn apri_cartella(&mut self, cartella: &Path) {
        self.campi.metti_testo("cartella", &cartella.display().to_string());
    }

    crate::usa_campi!();

    fn mostrata(&mut self, f: &mut Finestra) {
        if !self.unita_lette {
            self.leggi_unita();
        }
        // prove vere: la schermata della sezione con un'analisi gia' fatta
        if cfg!(feature = "diagnostica")
            && self.albero.is_none()
            && let Some(c) = organizer_core::ambiente::variabile_piena("ORGANIZER_SCHERMATA_CARTELLA")
        {
            self.campi.metti_testo("cartella", &c);
            self.analizza(f);
        }
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        if !self.unita_lette {
            self.leggi_unita();
        }
        self.disegna_unita(ui, f);
        ui.add_space(6.0);
        self.campi.cartella(ui, p, "cartella", &t("Cartella"));
        if cfg!(windows) && recupero::disco_intero(Path::new(self.campi.testo("cartella").trim())).is_some() {
            self.campi.casella(ui, "veloce", &t("Lettura veloce: legge l'indice del disco (solo NTFS), Windows chiede il permesso di amministratore"));
        }
        ui.add_space(6.0);
        match crate::tabella::Tabella::<()>::pulsanti(
            ui,
            p,
            &[
                segna("Cartella superiore"),
                segna("Apri la cartella"),
                segna("Manda al Cestino"),
                segna("Elimina per sempre"),
                segna("Avvia ricerca"),
            ],
            !f.occupato(),
        ) {
            Some(0) => self.su(),
            Some(1) => self.apri(f),
            Some(2) => self.cestina(f),
            Some(3) => self.elimina(f),
            Some(4) => self.analizza(f),
            _ => {}
        }
        ui.add_space(4.0);
        self.disegna_briciole(ui, f);
        ui.add_space(4.0);
        self.disegna_mappa(ui, f);
        ui.add_space(6.0);
        if self.albero.is_none() {
            return;
        }
        ui.horizontal(|ui| {
            for (v, nome) in [
                (Vista::Cartelle, segna("Cartelle")),
                (Vista::Estensioni, segna("Estensioni")),
                (Vista::Grandi, segna("File più grandi")),
            ] {
                if ui.selectable_label(self.vista == v, t(nome)).clicked() {
                    self.vista = v;
                }
            }
        });
        ui.add_space(2.0);
        match self.vista {
            Vista::Cartelle => self.disegna_albero(ui, f),
            Vista::Estensioni => self.disegna_estensioni(ui, f),
            Vista::Grandi => self.disegna_grandi(ui, f),
        }
    }
}

#[cfg(test)]
#[path = "prove/disco.rs"]
mod prove;
