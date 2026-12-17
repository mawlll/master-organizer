// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Cartelle quasi uguali: confronto per percorso relativo. Per ogni file dice se c'è solo di
//! qua, solo di là, uguale o diverso (stessa posizione, contenuto diverso). Le azioni: copiare
//! i mancanti senza sovrascrivere niente, e lo «specchio» (B uguale ad A), dove tutto ciò che
//! esce da B va nel Cestino con un registro per rimetterlo.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization;

use crate::base::{Avanzamento, Errore, Esito, Ferma, nome_provvisorio, suffisso};
use crate::duplicati::{Lettura, impronta, separate};
use crate::lingua::{t, tf};
use crate::sicuro::{
    cammina, cestino, collegamento, copia2, di_sistema, giro_cestino, rinomina_esclusiva, sposta_file, sul_disco,
    togli_nostro,
};

#[cfg(test)]
mod prove;

/// Dischi di Windows: Foto.jpg e foto.jpg sono lo stesso file.
pub const MAIUSCOLE_UGUALI: bool = cfg!(windows);

/// Collaudi: risposta finta della prova delle maiuscole.
pub type ConfondeFinto = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
/// Collaudi: file che non si riescono a leggere (come un `stat` che fallisce).
pub type IlleggibileFinto = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

fn maiuscole_uguali() -> bool {
    crate::innesto!("confronto.maiuscole_uguali", bool).unwrap_or(MAIUSCOLE_UGUALI)
}

/// Lettere maiuscole e minuscole scambiate (come `str.swapcase`).
fn scambia(nome: &str) -> String {
    nome.chars()
        .flat_map(|c| -> Vec<char> {
            if c.is_lowercase() {
                c.to_uppercase().collect()
            } else if c.is_uppercase() {
                c.to_lowercase().collect()
            } else {
                vec![c]
            }
        })
        .collect()
}

fn stesso_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// True se il disco di `radice` tratta Foto.jpg e foto.jpg come lo stesso file: Windows, ma
/// anche una chiavetta FAT o una condivisione montata su Linux. Si prova su un nome che c'è.
pub fn confonde(radice: &Path) -> bool {
    if let Some(finto) = crate::innesto!("confronto.confonde", ConfondeFinto) {
        return finto(radice);
    }
    if !radice.is_dir() {
        return true; // non si sa: dalla parte prudente
    }
    let mut visti = 0;
    let mut pila = vec![radice.to_path_buf()];
    while let Some(cartella) = pila.pop() {
        let Ok(voci) = fs::read_dir(&cartella) else {
            if cartella == radice {
                return true;
            }
            continue;
        };
        let mut sotto = Vec::new();
        for voce in voci.filter_map(Result::ok) {
            let nome = voce.file_name().to_string_lossy().to_string();
            let altro = scambia(&nome);
            if altro != nome {
                let q = cartella.join(&altro);
                return fs::symlink_metadata(&q).is_ok() && stesso_file(&cartella.join(&nome), &q);
            }
            visti += 1;
            if visti > 5000 {
                return true; // solo nomi senza lettere (2023, 2024...): si smette di cercare
            }
            if voce.file_type().is_ok_and(|t| t.is_dir()) {
                sotto.push(voce.path());
            }
        }
        sotto.reverse();
        pila.extend(sotto);
    }
    false // nessun nome con lettere: non c'e' niente da confondere
}

/// Un file di una delle due cartelle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    /// percorso relativo con «/»
    pub rel: String,
    pub percorso: PathBuf,
    pub byte: u64,
}

/// Stesso percorso relativo, contenuto diverso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diverso {
    pub rel: String,
    pub a: PathBuf,
    pub b: PathBuf,
    pub byte_a: u64,
    pub byte_b: u64,
}

/// L'esito di [`confronta`].
#[derive(Debug, Clone, PartialEq)]
pub struct Risultato {
    pub uguali: usize,
    /// 0-100, un decimale
    pub percentuale: f64,
    pub solo_a: Vec<Voce>,
    pub solo_b: Vec<Voce>,
    pub diversi: Vec<Diverso>,
    /// fermato a metà o cartelle non lette: un file «solo in B» può esserci anche in A
    pub incompleto: bool,
    pub illeggibili: Vec<String>,
}

/// Il percorso relativo con «/» (come `as_posix()`).
fn relativo(p: &Path, radice: &Path) -> Option<String> {
    let r = p.strip_prefix(radice).ok()?;
    Some(r.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/"))
}

/// {chiave: (percorso, byte)}. In `errori` finisce tutto ciò che non si è potuto leggere e,
/// con `collegamenti`, anche collegamenti e nomi saltati: chi confronta deve sapere che la
/// mappa non è completa (un file «solo in B» potrebbe stare in A dietro quel nome).
fn mappa<S: AsRef<str>>(
    radice: &Path,
    estensioni: &[S],
    ferma: Option<&Ferma>,
    errori: &mut Vec<String>,
    minuscole: bool,
    collegamenti: bool,
) -> BTreeMap<String, (PathBuf, u64)> {
    let est: Vec<String> = estensioni
        .iter()
        .map(|e| e.as_ref())
        .filter(|e| !e.is_empty())
        .map(|e| if e.starts_with('.') { e.to_lowercase() } else { format!(".{}", e.to_lowercase()) })
        .collect();
    let illeggibile = crate::innesto!("confronto.illeggibile", IlleggibileFinto);
    let mut out = BTreeMap::new();
    let mut non_lette = Vec::new();
    for passo in cammina(radice, false, Some(&mut non_lette)) {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        if collegamenti {
            errori.extend(passo.collegamenti.iter().map(|n| passo.cartella.join(n).display().to_string()));
        }
        for f in &passo.file {
            if di_sistema(&f.to_string_lossy()) {
                continue; // .DS_Store, Thumbs.db: non sono differenze
            }
            let p = passo.cartella.join(f);
            if !est.is_empty() && !est.contains(&crate::base::suffisso_minuscolo(&p)) {
                continue;
            }
            let md = if illeggibile.as_ref().is_some_and(|x| x(&p)) { None } else { fs::metadata(&p).ok() };
            match (relativo(&p, radice), md) {
                (Some(rel), Some(md)) => {
                    // «è» scritto in due modi (HFS+, chiavette) resta lo stesso nome
                    let rel: String = if crate::ambiente::mac() { rel.nfc().collect() } else { rel };
                    // maiuscole uguali solo dove il disco le confonde: su Linux Foto.jpg e foto.jpg sono due file
                    let chiave = if minuscole { rel.to_lowercase() } else { rel };
                    if let Some((altro, _)) = out.insert(chiave, (p, md.len())) {
                        // due file che differiscono solo per le maiuscole: uno resterebbe fuori in silenzio
                        errori.push(altro.display().to_string());
                    }
                }
                _ => errori.push(p.display().to_string()), // non letto NON vuol dire che non c'e'
            }
        }
    }
    errori.extend(non_lette);
    out
}

/// Confronta due cartelle per percorso relativo. Uguale = stessa dimensione e stesso inizio
/// (64 KiB); `a_fondo` = stesso contenuto intero (legge tutto).
pub fn confronta<S: AsRef<str>>(
    a: &Path,
    b: &Path,
    estensioni: &[S],
    a_fondo: bool,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
) -> Esito<Risultato> {
    separate(a, b)?;
    let mut illeggibili = Vec::new();
    let minuscole = maiuscole_uguali() || confonde(a) || confonde(b);
    // i collegamenti di A contano come «non letto»: dietro quel nome B puo' avere file veri
    let ma = mappa(a, estensioni, ferma, &mut illeggibili, minuscole, true);
    let mb = mappa(b, estensioni, ferma, &mut illeggibili, minuscole, false);
    let comuni: Vec<&String> = ma.keys().filter(|k| mb.contains_key(*k)).collect();
    let mut uguali = 0;
    let mut diversi = Vec::new();
    for (i, k) in comuni.iter().enumerate() {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let (Some((pa, sa)), Some((pb, sb))) = (ma.get(*k), mb.get(*k)) else { continue };
        let mut stesso = sa == sb;
        // solo cloud: stessa dimensione ma il contenuto non si legge (lo scaricherebbe): non si sa se
        // e' uguale, quindi ne' uguale ne' diverso (mai proposto per essere copiato o tolto)
        if stesso && *sa > 0 {
            let (cloud_a, cloud_b) = (crate::nuvola::da_saltare(pa), crate::nuvola::da_saltare(pb));
            if cloud_a || cloud_b {
                if let Some(av) = avanzamento {
                    av(i + 1, comuni.len());
                }
                continue;
            }
            stesso = match (impronta(pa, !a_fondo, ferma, None), impronta(pb, !a_fondo, ferma, None)) {
                (Err(Lettura::Fermato), _) | (_, Err(Lettura::Fermato)) => break,
                (Ok(x), Ok(y)) => x == y,
                _ => false,
            };
        }
        if stesso {
            uguali += 1;
        } else {
            let rel = relativo(pa, a).unwrap_or_default();
            diversi.push(Diverso { rel, a: pa.clone(), b: pb.clone(), byte_a: *sa, byte_b: *sb });
        }
        if let Some(av) = avanzamento {
            av(i + 1, comuni.len());
        }
    }
    let solo =
        |m: &BTreeMap<String, (PathBuf, u64)>, altra: &BTreeMap<String, (PathBuf, u64)>, radice: &Path| -> Vec<Voce> {
            m.iter()
                .filter(|(k, _)| !altra.contains_key(*k))
                .map(|(_, (p, s))| Voce { rel: relativo(p, radice).unwrap_or_default(), percorso: p.clone(), byte: *s })
                .collect()
        };
    let solo_a = solo(&ma, &mb, a);
    let solo_b = solo(&mb, &ma, b);
    let tot = ma.len() + mb.len() - comuni.len();
    let percentuale = if tot > 0 { (1000.0 * uguali as f64 / tot as f64).round() / 10.0 } else { 100.0 };
    let incompleto = !illeggibili.is_empty() || ferma.is_some_and(Ferma::richiesto);
    Ok(Risultato { uguali, percentuale, solo_a, solo_b, diversi, incompleto, illeggibili })
}

/// `radice` + un percorso relativo con «/».
fn unisci(radice: &Path, rel: &str) -> PathBuf {
    let mut p = radice.to_path_buf();
    for pezzo in rel.split('/').filter(|x| !x.is_empty()) {
        p.push(pezzo);
    }
    p
}

/// La copia deve restare dentro la cartella di arrivo `b`: una sua sottocartella che è un
/// collegamento o una giunzione porterebbe il file da un'altra parte.
pub fn dentro(dest: &Path, b: Option<&Path>) -> Esito<()> {
    let Some(b) = b else {
        return Err(Errore::valore(t("copia senza la cartella B: rifiutata")));
    };
    let rel = dest
        .strip_prefix(b)
        .map_err(|_| Errore::valore(tf("fuori dalla cartella di arrivo, non lo tocco: {0}", &[&dest.display()])))?;
    let pezzi: Vec<_> = rel.components().collect();
    let mut q = b.to_path_buf();
    for pezzo in pezzi.iter().take(pezzi.len().saturating_sub(1)) {
        if !matches!(pezzo, std::path::Component::Normal(_)) {
            return Err(Errore::valore(tf(
                "percorso non valido (contiene «..» o una radice), non lo tocco: {0}",
                &[&dest.display()],
            )));
        }
        q.push(pezzo.as_os_str());
        if collegamento(&q) {
            return Err(Errore::Io(io::Error::other(tf(
                "«{0}» è un collegamento: non ci copio dentro",
                &[&q.display()],
            ))));
        }
    }
    Ok(())
}

/// Dove copiare i file `voci` dentro `destinazione`. Un file già presente non si sovrascrive.
/// Errore se una copia uscirebbe dalla cartella.
pub fn piano_copia(voci: &[Voce], destinazione: &Path) -> Esito<Vec<(PathBuf, PathBuf)>> {
    let piano: Vec<(PathBuf, PathBuf)> =
        voci.iter().map(|v| (v.percorso.clone(), unisci(destinazione, &v.rel))).filter(|(_, d)| !d.exists()).collect();
    for (_, dest) in &piano {
        dentro(dest, Some(destinazione))?;
    }
    Ok(piano)
}

/// Un passo dello specchio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Azione {
    /// manca in B: si copia
    Copia { da: PathBuf, a: PathBuf },
    /// diverso: la versione di A prende il posto di quella di B (che va nel Cestino)
    Aggiorna { da: PathBuf, a: PathBuf },
    /// c'è solo in B: al Cestino
    Togli { da: PathBuf },
}

impl Azione {
    pub fn nome(&self) -> &'static str {
        match self {
            Azione::Copia { .. } => "copia",
            Azione::Aggiorna { .. } => "aggiorna",
            Azione::Togli { .. } => "togli",
        }
    }
}

/// Azioni per rendere B uguale ad A, da un risultato di [`confronta`]. Un confronto incompleto
/// non toglie niente: quel file potrebbe esserci anche in A.
pub fn piano_specchio(r: &Risultato, b: &Path, togli_extra: bool) -> Esito<Vec<Azione>> {
    if togli_extra && r.incompleto {
        return Err(Errore::valore(t("confronto incompleto (fermato o cartelle non lette): niente si toglie da B")));
    }
    let mut azioni: Vec<Azione> =
        r.solo_a.iter().map(|v| Azione::Copia { da: v.percorso.clone(), a: unisci(b, &v.rel) }).collect();
    azioni.extend(r.diversi.iter().map(|d| Azione::Aggiorna { da: d.a.clone(), a: d.b.clone() }));
    if togli_extra {
        azioni.extend(r.solo_b.iter().map(|v| Azione::Togli { da: v.percorso.clone() }));
    }
    Ok(azioni)
}

/// Una riga spuntata nella scheda del confronto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scelto {
    /// manca in B: il file di A e il suo percorso relativo
    SoloA { file: PathBuf, rel: String },
    /// diverso: il file di A e quello di B
    Diverso { a: PathBuf, b: PathBuf },
    /// c'è solo in B
    SoloB { file: PathBuf },
}

/// Come [`piano_specchio`], ma dalle righe spuntate della scheda.
pub fn azioni_specchio(scelti: &[Scelto], b: &Path) -> Vec<Azione> {
    scelti
        .iter()
        .filter_map(|s| match s {
            Scelto::SoloA { file, rel } => {
                let a = unisci(b, rel);
                (!a.exists()).then(|| Azione::Copia { da: file.clone(), a })
            }
            Scelto::Diverso { a, b } => Some(Azione::Aggiorna { da: a.clone(), a: b.clone() }),
            Scelto::SoloB { file } => Some(Azione::Togli { da: file.clone() }),
        })
        .collect()
}

/// Mette `da` al posto di `a`: la copia nuova è pronta accanto PRIMA di toccare quella
/// vecchia, che va nel Cestino (mai sovrascritta). Se il Cestino rifiuta, la copia nuova si
/// toglie e la vecchia resta dov'e'. La copia porta la data di modifica di `da`.
pub fn aggiorna(da: &Path, a: &Path) -> io::Result<()> {
    let cartella = a.parent().unwrap_or(Path::new("."));
    let tmp = nome_provvisorio(cartella, &suffisso(a));
    let esito = (|| {
        copia2(da, &tmp)?;
        sul_disco(&tmp)?;
        if fs::metadata(&tmp)?.len() != fs::metadata(da)?.len() {
            return Err(io::Error::other(t("copia incompleta")));
        }
        cestino(a, true)?;
        rinomina_esclusiva(&tmp, a)
    })();
    if fs::symlink_metadata(&tmp).is_ok() {
        let _ = togli_nostro(&tmp);
    }
    esito
}

/// Quante azioni dello specchio sono riuscite, e gli errori.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Specchio {
    pub copiati: usize,
    pub aggiornati: usize,
    pub tolti: usize,
    pub errori: Vec<String>,
}

/// Esegue le azioni. Tutto ciò che esce da B va nel Cestino, in un solo registro: dalla scheda
/// Registro lo si rimette dove era. `b` = la cartella B: serve per le copie, che non devono
/// uscirne (senza, le copie si rifiutano).
pub fn esegui_specchio(
    azioni: &[Azione],
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
    b: Option<&Path>,
) -> Specchio {
    let mut s = Specchio::default();
    // tutto cio' che va nel Cestino (versioni vecchie e file tolti) deve starci insieme:
    // altrimenti Windows butta via in silenzio i piu' vecchi, anche quelli appena mandati
    let al_cestino: Vec<&Path> = azioni
        .iter()
        .filter_map(|a| match a {
            Azione::Aggiorna { a, .. } => Some(a.as_path()),
            Azione::Togli { da } => Some(da.as_path()),
            Azione::Copia { .. } => None,
        })
        .filter(|p| !crate::sicuro::troppo_lungo_per_il_cestino(p))
        .collect();
    let byte =
        al_cestino.iter().filter_map(|p| fs::symlink_metadata(p).ok()).map(|m| m.len()).fold(0u64, u64::saturating_add);
    let senza_cestino =
        al_cestino.first().and_then(|primo| crate::sicuro::ci_sta_nel_cestino(primo, al_cestino.len(), byte).err());
    giro_cestino(&tf("specchio: {0} azioni", &[&azioni.len()]), || {
        for (i, azione) in azioni.iter().enumerate() {
            if ferma.is_some_and(Ferma::richiesto) {
                break;
            }
            let nel_cestino = match azione {
                Azione::Aggiorna { a, .. } => Some(a),
                Azione::Togli { da } => Some(da),
                Azione::Copia { .. } => None,
            };
            let rifiuto = nel_cestino.and_then(|p| {
                if crate::sicuro::troppo_lungo_per_il_cestino(p) {
                    Some(t("percorso troppo lungo per il Cestino: non lo tocco"))
                } else {
                    senza_cestino.clone()
                }
            });
            let esito: Esito<()> = match (azione, &rifiuto) {
                (_, Some(m)) => Err(Errore::valore(m.clone())),
                (Azione::Copia { da, a }, None) => dentro(a, b).and_then(|()| {
                    if let Some(c) = a.parent() {
                        fs::create_dir_all(c)?;
                    }
                    Ok(sposta_file(da, a, true)?)
                }),
                (Azione::Aggiorna { da, a }, None) => {
                    if a.is_file() {
                        aggiorna(da, a).map_err(Errore::Io)
                    } else {
                        Err(Errore::Io(io::Error::new(io::ErrorKind::NotFound, a.display().to_string())))
                    }
                }
                (Azione::Togli { da }, None) => cestino(da, true).map_err(Errore::Io),
            };
            let da = match azione {
                Azione::Copia { da, .. } | Azione::Aggiorna { da, .. } | Azione::Togli { da } => da,
            };
            match esito {
                Ok(()) => match azione {
                    Azione::Copia { .. } => s.copiati += 1,
                    Azione::Aggiorna { .. } => s.aggiornati += 1,
                    Azione::Togli { .. } => s.tolti += 1,
                },
                Err(e) => s.errori.push(format!("{}: {e}", crate::base::nome(da))),
            }
            if let Some(av) = avanzamento {
                av(i + 1, azioni.len());
            }
        }
    });
    s
}
