// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Le targhette: i widget piccoli e trasparenti, anche piu' d'uno. Qui cosa mostra ognuna, in
//! quante righe e con che aspetto (lista `targhette` di `widget.json`) e le voci che scrive.

use std::ops::Range;

use egui::{Color32, RichText, Ui};
use organizer_core::analisi::misura;
use organizer_core::rete_pc::{Passaggio, in_bit};
use organizer_core::sensori::Lettura;
use serde_json::{Value, json};

/// Quante targhette al massimo.
pub const MASSIMO: usize = 8;

/// Scaricamento e caricamento.
const FRECCE: [char; 2] = ['\u{2193}', '\u{2191}'];

/// Il colore di un uso in percentuale: verde, arancione dal 75, rosso dal 90.
pub fn colore_uso(percento: f64) -> Color32 {
    // si guarda il numero come si legge, senza decimali
    match percento.round() {
        p if p >= 90.0 => Color32::from_rgb(255, 82, 82),
        p if p >= 75.0 => Color32::from_rgb(255, 165, 0),
        _ => Color32::from_rgb(80, 220, 100),
    }
}

/// Una voce scritta: etichetta, valore e, se e' un uso, quanto (decide il colore).
pub type Voce = (String, String, Option<f64>);

/// Cosa mostra una targhetta e che aspetto ha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Targhetta {
    /// la distingue dalle altre (file e processo suoi)
    pub id: u32,
    pub rete: bool,
    pub cpu: bool,
    pub ram: bool,
    pub gpu: bool,
    pub dischi: bool,
    /// le temperature che il sistema fa leggere: processore, scheda video, ogni disco
    pub temperature: bool,
    /// le reti da mostrare una per una; nessuna = il totale di quelle che portano a internet
    pub reti: Vec<String>,
    /// i dischi da mostrare; nessuno = tutti
    pub volumi: Vec<String>,
    /// velocita' in byte (MB/s) invece che in bit (Mbit/s)
    pub byte: bool,
    /// in quante righe scrivere
    pub righe: u8,
    /// grandezza dei caratteri
    pub corpo: u8,
    pub fondo: [u8; 3],
    pub testo: [u8; 3],
    pub etichette: [u8; 3],
    /// le frecce di scaricamento e caricamento
    pub giu: [u8; 3],
    pub su: [u8; 3],
    /// opacita' dello sfondo, da 0 a 100
    pub opacita: u8,
    /// non cliccabile: il mouse passa alle finestre sotto (si torna indietro dal programma)
    pub passante: bool,
    /// sempre in primo piano
    pub sopra: bool,
    /// posizione bloccata: non si trascina
    pub bloccato: bool,
}

impl Default for Targhetta {
    fn default() -> Self {
        Targhetta {
            id: 1,
            rete: true,
            cpu: false,
            ram: false,
            gpu: false,
            dischi: false,
            temperature: true,
            reti: Vec::new(),
            volumi: Vec::new(),
            byte: false,
            righe: 2,
            corpo: 13,
            fondo: [0, 0, 0],
            testo: [255, 255, 255],
            etichette: [120, 200, 255],
            giu: [60, 225, 185],
            su: [205, 145, 255],
            opacita: 80,
            passante: false,
            sopra: true,
            bloccato: false,
        }
    }
}

/// Il colore di una temperatura, con la scala delle percentuali: verde, arancione da `caldo`, rosso da `troppo`.
fn calore(gradi: f64, caldo: f64, troppo: f64) -> f64 {
    if gradi >= troppo { 100.0 } else if gradi >= caldo { 80.0 } else { 0.0 }
}

/// Il nome di un volume come si legge («C:\» diventa «C:»).
pub fn nome_volume(nome: &str) -> &str {
    nome.trim_end_matches('\\')
}

/// Divide `quanti` elementi in al massimo `righe` righe, lunghe uguali o quasi.
fn parti(inizio: usize, quanti: usize, righe: usize) -> Vec<Range<usize>> {
    let righe = righe.clamp(1, quanti.max(1));
    let mut da = inizio;
    (0..righe)
        .map(|r| {
            let lunga = quanti / righe + usize::from(r < quanti % righe);
            da += lunga;
            da - lunga..da
        })
        .filter(|r| !r.is_empty())
        .collect()
}

/// Quali voci vanno su ogni riga: la rete (le prime `di_rete`) non si mescola col resto finche'
/// le righe sono almeno due.
pub fn disposizione(quante: usize, di_rete: usize, righe: usize) -> Vec<Range<usize>> {
    let di_rete = di_rete.min(quante);
    let altre = quante - di_rete;
    if righe < 2 || di_rete == 0 || altre == 0 {
        return parti(0, quante, righe);
    }
    let sopra = (righe * di_rete / quante).clamp(1, di_rete);
    let mut v = parti(0, di_rete, sopra);
    v.extend(parti(di_rete, altre, righe - sopra));
    v
}

impl Targhetta {
    /// Da quello che c'e' nel file: cio' che manca o non ha senso resta com'e' di partenza.
    pub fn da_json(v: &Value) -> Targhetta {
        let d = Targhetta::default();
        let si = |k: &str, partenza: bool| v.get(k).and_then(Value::as_bool).unwrap_or(partenza);
        let colore = |k: &str, partenza: [u8; 3]| {
            v.get(k).and_then(|c| serde_json::from_value::<[u8; 3]>(c.clone()).ok()).unwrap_or(partenza)
        };
        let numero = |k: &str, partenza: u8, da: u64, a: u64| {
            v.get(k).and_then(Value::as_u64).map_or(partenza, |n| n.clamp(da, a) as u8)
        };
        let testi = |k: &str| -> Vec<String> {
            v.get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).take(32).collect())
                .unwrap_or_default()
        };
        Targhetta {
            id: v.get("id").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(d.id),
            rete: si("rete", d.rete),
            cpu: si("cpu", d.cpu),
            ram: si("ram", d.ram),
            gpu: si("gpu", d.gpu),
            dischi: si("dischi", d.dischi),
            // un widget salvato prima che ci fossero le temperature resta com'era
            temperature: si("temperature", d.temperature && v.get("id").is_none()),
            reti: testi("reti"),
            volumi: testi("volumi"),
            byte: si("byte", d.byte),
            righe: numero("righe", d.righe, 1, 12),
            corpo: numero("corpo", d.corpo, 9, 28),
            fondo: colore("fondo", d.fondo),
            testo: colore("testo", d.testo),
            etichette: colore("etichette", d.etichette),
            giu: colore("giu", d.giu),
            su: colore("su", d.su),
            opacita: numero("opacita", d.opacita, 0, 100),
            passante: si("passante", d.passante),
            sopra: si("sopra", d.sopra),
            bloccato: si("bloccato", d.bloccato),
        }
    }

    pub fn a_json(&self) -> Value {
        json!({
            "id": self.id, "rete": self.rete, "cpu": self.cpu, "ram": self.ram, "gpu": self.gpu,
            "dischi": self.dischi, "reti": self.reti, "volumi": self.volumi, "byte": self.byte,
            "righe": self.righe, "corpo": self.corpo, "fondo": self.fondo, "testo": self.testo,
            "etichette": self.etichette, "opacita": self.opacita, "passante": self.passante,
            "sopra": self.sopra, "giu": self.giu, "su": self.su, "temperature": self.temperature,
            "bloccato": self.bloccato,
        })
    }

    /// Le targhette salvate, con numeri tutti diversi; ce n'e' sempre almeno una.
    pub fn tutte() -> Vec<Targhetta> {
        Self::leggi().unwrap_or_else(|_| vec![Targhetta::default()])
    }

    /// Come [`Targhetta::tutte`], ma dice se il file c'e' e non si legge.
    pub fn leggi() -> std::io::Result<Vec<Targhetta>> {
        crate::widget::leggi_json().map(|v| Self::da_file(&v))
    }

    fn da_file(v: &Value) -> Vec<Targhetta> {
        let mut v: Vec<Targhetta> = v["targhette"]
            .as_array()
            .map(|a| a.iter().map(Targhetta::da_json).collect())
            .unwrap_or_default();
        let mut visti = Vec::new();
        v.retain(|t| !visti.contains(&t.id) && (visti.push(t.id), true).1);
        v.truncate(MASSIMO);
        if v.is_empty() {
            v.push(Targhetta::default());
        }
        v
    }

    /// Scrive l'elenco lasciando stare le altre chiavi del file.
    #[cfg(test)]
    pub fn salva_tutte(elenco: &[Targhetta]) -> std::io::Result<()> {
        crate::widget::modifica_json(|v| v["targhette"] = elenco.iter().map(Targhetta::a_json).collect())
    }

    /// Salva solo quello che e' cambiato rispetto a `prima` (com'era all'ultima lettura), sopra a
    /// quello che nel frattempo puo' aver salvato un'altra finestra; torna l'elenco di adesso.
    pub fn unisci(prima: &[Targhetta], mio: &[Targhetta]) -> std::io::Result<Vec<Targhetta>> {
        crate::widget::modifica_json(|v| {
            // senza l'elenco (file nuovo, o rovinato e messo da parte) valgono quelli che si vedevano
            let disco = if v["targhette"].is_array() { Self::da_file(v) } else { prima.to_vec() };
            let mut fuse = organizer_core::condiviso::fondi(&disco, prima, mio, |t| t.id);
            fuse.truncate(MASSIMO);
            if fuse.is_empty() {
                fuse.push(Targhetta::default());
            }
            v["targhette"] = fuse.iter().map(Targhetta::a_json).collect();
            fuse
        })
    }

    /// Servono le misure del computer, oltre alla rete?
    pub fn vuole_sensori(&self) -> bool {
        self.cpu || self.ram || self.gpu || self.dischi || self.temperature
    }

    /// Le voci da scrivere: prima la rete, poi il resto. `reti` = le velocita' delle reti scelte.
    pub fn voci(&self, l: Option<&Lettura>, totale: Passaggio, reti: &[(String, Passaggio)]) -> Vec<Voce> {
        let mut v = Vec::new();
        if self.rete {
            let scritta = |x: f64| if self.byte { format!("{}/s", misura(x)) } else { in_bit(x) };
            let frecce = |p: Passaggio| format!("{} {}  {} {}", FRECCE[0], scritta(p.giu), FRECCE[1], scritta(p.su));
            if reti.is_empty() {
                v.push((String::new(), frecce(totale), None));
            } else {
                v.extend(reti.iter().map(|(nome, p)| (nome.clone(), frecce(*p), None)));
            }
        }
        let Some(l) = l else { return v };
        let gradi = |g: Option<f32>| g.map(|g| format!(" {g:.0}°")).unwrap_or_default();
        let percento = |parte: u64, tutto: u64| if tutto == 0 { 0.0 } else { parte as f64 * 100.0 / tutto as f64 };
        if self.cpu {
            v.push(("CPU".into(), format!("{:.0}%{}", l.cpu, gradi(l.cpu_gradi)), Some(f64::from(l.cpu))));
        }
        if self.ram {
            let quanto = percento(l.ram_usata, l.ram_totale);
            v.push(("RAM".into(), format!("{quanto:.0}%"), Some(quanto)));
        }
        if self.gpu {
            for g in &l.gpu {
                let uso = g.uso.map_or_else(|| "-".to_string(), |u| format!("{u:.0}%"));
                v.push(("GPU".into(), format!("{uso}{}", gradi(g.gradi)), g.uso.map(f64::from)));
            }
        }
        if self.dischi {
            for d in &l.volumi {
                let nome = nome_volume(&d.nome);
                if !self.volumi.is_empty() && !self.volumi.iter().any(|x| x == nome) {
                    continue;
                }
                let quanto = percento(d.totale.saturating_sub(d.libero), d.totale);
                v.push((nome.to_string(), format!("{quanto:.0}%"), Some(quanto)));
            }
            if let Some(g) = l.dischi.iter().map(|d| d.gradi).max().filter(|_| !self.temperature) {
                v.push(("HDD".into(), format!("{g}°"), None));
            }
        }
        if self.temperature {
            // quelle gia' scritte accanto a processore e scheda video non si ripetono
            let chip = |nome: &str, g: f32| (nome.to_string(), format!("{g:.0}°"), Some(calore(f64::from(g), 75.0, 85.0)));
            if let Some(g) = l.cpu_gradi.filter(|_| !self.cpu) {
                v.push(chip("CPU", g));
            }
            if !self.gpu {
                v.extend(l.gpu.iter().filter_map(|x| x.gradi).map(|g| chip("GPU", g)));
            }
            for (i, d) in l.dischi.iter().enumerate() {
                // le lettere, non il modello; un disco senza si conta
                let nome = if d.dove.is_empty() { format!("{} {}", organizer_core::t("Disco"), i + 1) } else { d.dove.clone() };
                v.push((nome, format!("{}°", d.gradi), Some(calore(d.gradi as f64, 50.0, 60.0))));
            }
        }
        v
    }

    /// Quanto e' alta la sua finestra, a occhio, col margine per quella sopra.
    pub fn alta(&self) -> f32 {
        let altre = [self.cpu, self.ram, self.gpu, self.dischi, self.temperature].into_iter().filter(|x| *x).count();
        let voci = self.voci_di_rete(self.reti.len()) + altre;
        // i dischi e le schede video possono essere piu' d'uno
        let righe = if self.dischi || self.gpu || self.temperature { self.righe } else { self.righe.min(voci.clamp(1, 12) as u8) };
        f32::from(righe) * (f32::from(self.corpo) * 1.4 + 2.0) + 20.0
    }

    /// Quante delle prime voci sono di rete, con tante reti scelte una per una.
    pub fn voci_di_rete(&self, scelte: usize) -> usize {
        if self.rete { scelte.max(1) } else { 0 }
    }

    /// Le voci scritte nelle righe chieste, con la rete (le prime `di_rete`) sopra.
    pub fn disegna(&self, ui: &mut Ui, voci: &[Voce], di_rete: usize) {
        let tinta = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let (testo, etichette) = (tinta(self.testo), tinta(self.etichette));
        let corpo = f32::from(self.corpo);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        // scritte selezionabili si prenderebbero i clic e il trascinamento del widget
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
        ui.spacing_mut().interact_size.y = corpo + 4.0;
        ui.vertical(|ui| {
            for riga in disposizione(voci.len(), di_rete, usize::from(self.righe)) {
                ui.horizontal(|ui| {
                    for (i, (nome, valore, uso)) in voci.get(riga).unwrap_or_default().iter().enumerate() {
                        if i > 0 {
                            ui.add_space(corpo * 0.7);
                        }
                        if !nome.is_empty() {
                            ui.label(RichText::new(nome).size(corpo).color(etichette));
                        }
                        let base = uso.map_or(testo, colore_uso);
                        let mut scritta = egui::text::LayoutJob::default();
                        for pezzo in valore.split_inclusive(FRECCE).flat_map(|p| {
                            // «12 MB/s  freccia» diventa il numero e la freccia, ognuno col suo colore
                            let taglio = p.rfind(FRECCE).unwrap_or(p.len());
                            [&p[..taglio], &p[taglio..]]
                        }) {
                            let colore = match pezzo.chars().next() {
                                Some(c) if c == FRECCE[0] => tinta(self.giu),
                                Some(c) if c == FRECCE[1] => tinta(self.su),
                                _ => base,
                            };
                            scritta.append(pezzo, 0.0, egui::TextFormat::simple(egui::FontId::proportional(corpo), colore));
                        }
                        ui.label(scritta);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod prove {
    use organizer_core::prova::Prova;
    use organizer_core::sensori::{Caldo, Volume};

    use super::*;

    #[test]
    fn il_file_rovinato_torna_ai_valori_di_partenza() {
        assert_eq!(Targhetta::da_json(&Value::Null), Targhetta::default());
        let v = json!({"fondo": [1, 2], "opacita": 900, "reti": [1, "Ethernet"], "cpu": true, "righe": 0, "corpo": 99});
        let t = Targhetta::da_json(&v);
        assert_eq!((t.fondo, t.opacita, t.righe, t.corpo, t.cpu), ([0, 0, 0], 100, 1, 28, true));
        assert_eq!(t.reti, ["Ethernet"]);
        assert_eq!(Targhetta::da_json(&t.a_json()), t);
    }

    #[test]
    fn i_numeri_doppi_si_scartano_e_ne_resta_sempre_una() {
        let _p = Prova::nuova();
        assert_eq!(Targhetta::tutte(), [Targhetta::default()]);
        let due = Targhetta { id: 2, ..Targhetta::default() };
        Targhetta::salva_tutte(&[due.clone(), due.clone(), Targhetta::default()]).unwrap();
        assert_eq!(Targhetta::tutte(), [due, Targhetta::default()]);
    }

    #[test]
    fn le_temperature_si_colorano_e_non_si_ripetono() {
        let gpu = organizer_core::sensori::Gpu { gradi: Some(86.0), ..Default::default() };
        let l = Lettura {
            cpu_gradi: Some(40.0),
            gpu: vec![gpu],
            dischi: vec![Caldo { nome: "modello".into(), dove: "C: D:".into(), gradi: 52 }, Caldo { gradi: 30, ..Default::default() }],
            ..Lettura::default()
        };
        let mut t = Targhetta { rete: false, ..Targhetta::default() };
        let v = |t: &Targhetta| t.voci(Some(&l), Passaggio::default(), &[]);
        let atteso = |nome: &str, valore: &str, colore: f64| (nome.to_string(), valore.to_string(), Some(colore));
        assert_eq!(v(&t), [atteso("CPU", "40°", 0.0), atteso("GPU", "86°", 100.0), atteso("C: D:", "52°", 80.0), atteso(&format!("{} 2", organizer_core::t("Disco")), "30°", 0.0)]);
        // processore e scheda video gia' in elenco: la loro temperatura sta li'
        (t.cpu, t.gpu) = (true, true);
        assert_eq!(v(&t).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["CPU", "GPU", "C: D:", &format!("{} 2", organizer_core::t("Disco"))]);
        (t.cpu, t.gpu, t.temperature) = (false, false, false);
        assert!(v(&t).is_empty());
    }

    #[test]
    fn scrive_le_voci_scelte_con_reti_e_dischi_scelti() {
        let volume = |n: &str| Volume { nome: n.into(), totale: 100, libero: 40, ..Volume::default() };
        let l = Lettura {
            cpu: 42.0,
            ram_usata: 1,
            ram_totale: 4,
            volumi: vec![volume("C:\\"), volume("D:\\")],
            dischi: vec![Caldo { nome: "a".into(), gradi: 33, ..Default::default() }, Caldo { nome: "b".into(), gradi: 41, ..Default::default() }],
            ..Lettura::default()
        };
        let mut t = Targhetta { cpu: true, ram: true, dischi: true, temperature: false, ..Targhetta::default() };
        let reti = [("Ethernet".to_string(), Passaggio::default()), ("Wi-Fi".to_string(), Passaggio::default())];
        let nomi = |t: &Targhetta| -> Vec<String> {
            t.voci(Some(&l), Passaggio::default(), &reti).into_iter().map(|v| v.0).collect()
        };
        assert_eq!(nomi(&t), ["Ethernet", "Wi-Fi", "CPU", "RAM", "C:", "D:", "HDD"]);
        t.volumi = vec!["D:".into()];
        assert_eq!(nomi(&t), ["Ethernet", "Wi-Fi", "CPU", "RAM", "D:", "HDD"]);
        assert_eq!((t.voci_di_rete(2), t.voci_di_rete(0)), (2, 1));
    }

    #[test]
    fn un_widget_salvato_prima_delle_temperature_resta_com_era() {
        assert!(!Targhetta::da_json(&json!({"id": 2, "rete": true})).temperature);
        assert!(Targhetta::da_json(&json!({"id": 2, "temperature": true})).temperature);
        assert!(Targhetta::da_json(&Value::Null).temperature, "uno nuovo le ha");
    }

    #[test]
    fn la_velocita_si_scrive_in_bit_o_in_byte() {
        let p = Passaggio { giu: 1_048_576.0, su: 0.0 };
        let mut t = Targhetta::default();
        assert!(t.voci(None, p, &[])[0].1.contains("Mbit/s"));
        t.byte = true;
        assert_eq!(t.voci(None, p, &[])[0].1, "\u{2193} 1.0 MB/s  \u{2191} 0 B/s");
    }

    #[test]
    fn le_righe_tengono_la_rete_sopra_e_non_perdono_voci() {
        assert_eq!(disposizione(5, 1, 1), vec![0..5; 1]);
        assert_eq!(disposizione(5, 1, 2), [0..1, 1..5]);
        assert_eq!(disposizione(5, 1, 3), [0..1, 1..3, 3..5]);
        assert_eq!(disposizione(3, 1, 12), [0..1, 1..2, 2..3]);
        assert_eq!(disposizione(4, 0, 2), [0..2, 2..4]);
        assert!(disposizione(0, 0, 3).is_empty());
    }

    #[test]
    fn il_colore_passa_ad_arancione_dal_75_e_a_rosso_dal_90() {
        let (verde, arancione, rosso) = (colore_uso(0.0), colore_uso(75.0), colore_uso(90.0));
        assert!(verde != arancione && arancione != rosso && verde != rosso);
        assert_eq!((colore_uso(74.4), colore_uso(89.4), colore_uso(100.0)), (verde, arancione, rosso));
        assert_eq!((colore_uso(74.6), colore_uso(89.6)), (arancione, rosso));
    }
}
