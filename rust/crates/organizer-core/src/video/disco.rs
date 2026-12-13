// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Dischi come sorgente (come HandBrake): DVD-Video (cartella `VIDEO_TS`, anche il disco
//! stesso) e Blu-ray (cartella `BDMV`). Un titolo del DVD sono i `VTS_NN_1..9.VOB` uniti
//! (`concat:` di ffmpeg); il menu (`VTS_NN_0.VOB`, `VIDEO_TS.VOB`) non conta. Del Blu-ray un
//! titolo e' una playlist (`BDMV/PLAYLIST/*.mpls`): dice quali flussi `BDMV/STREAM/*.m2ts`
//! vanno letti di fila, come fanno i lettori e HandBrake. Un film spezzato in piu' flussi
//! torna un file solo; menu e spezzoni ripetuti non sono titoli. Senza playlist leggibili
//! (copie a meta') si ripiega sui flussi non minuscoli.
//!
//! Solo dischi SENZA protezione: Master Organizer non toglie CSS ne' AACS (aggirare le
//! protezioni non e' consentito). Un Blu-ray con la cartella `AACS` si rifiuta subito; un DVD
//! con CSS si riconosce solo quando ffmpeg non riesce a leggerlo, e l'errore lo dice.

use std::path::{Path, PathBuf};

use crate::base::Ferma;
use crate::t;

/// Sotto questa misura un .m2ts del Blu-ray e' un menu o un logo.
pub const M2TS_MINIMO: u64 = 20 * 1024 * 1024;

fn nome_maiuscolo(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_default()
}

/// `VTS_NN_K.VOB` -> (NN, K).
fn vts(p: &Path) -> Option<(u32, u32)> {
    let n = nome_maiuscolo(p);
    let resto = n.strip_prefix("VTS_")?.strip_suffix(".VOB")?;
    let (a, b) = resto.split_once('_')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// True se `p` sta in una cartella `VIDEO_TS`.
pub fn in_dvd(p: &Path) -> bool {
    p.parent().is_some_and(|d| nome_maiuscolo(d) == "VIDEO_TS")
}

/// La cartella `BDMV` sopra `p`, se `p` e' un flusso (`BDMV/STREAM/x.m2ts`) o un titolo
/// (`BDMV/PLAYLIST/x.mpls`) di un Blu-ray.
pub fn bdmv_di(p: &Path) -> Option<&Path> {
    let dentro = p.parent()?;
    let bdmv = dentro.parent()?;
    (matches!(nome_maiuscolo(dentro).as_str(), "STREAM" | "PLAYLIST") && nome_maiuscolo(bdmv) == "BDMV")
        .then_some(bdmv)
}

/// True se `p` e' un titolo del Blu-ray (`BDMV/PLAYLIST/x.mpls`).
fn e_playlist(p: &Path) -> bool {
    nome_maiuscolo(p).ends_with(".MPLS") && p.parent().is_some_and(|d| nome_maiuscolo(d) == "PLAYLIST")
}

/// Sotto questa durata una playlist e' un menu o un logo (come HandBrake).
const TITOLO_MINIMO_S: f64 = 10.0;
/// Una playlist vera pesa pochi KB: oltre non si legge.
const MPLS_MASSIMO: u64 = 4 * 1024 * 1024;

/// Un titolo del Blu-ray: la playlist e i suoi flussi, nell'ordine di lettura.
#[derive(Debug, Clone, PartialEq)]
pub struct Titolo {
    pub playlist: PathBuf,
    pub flussi: Vec<PathBuf>,
    pub secondi: f64,
    /// dove cominciano i capitoli, in secondi dall'inizio del titolo
    pub capitoli: Vec<f64>,
    /// la lingua (tre lettere) delle tracce audio e dei sottotitoli, per numero di traccia (PID)
    pub lingue: Vec<(u16, String)>,
}

/// Una playlist letta: i pezzi (numero del flusso, inizio, fine; tempi in 1/45000 di secondo),
/// i segni dei capitoli (pezzo, tempo) e le lingue delle tracce.
struct Mpls {
    pezzi: Vec<(String, u32, u32)>,
    segni: Vec<(usize, u32)>,
    lingue: Vec<(u16, String)>,
}

fn u16_be(b: &[u8], i: usize) -> Option<usize> {
    let s = b.get(i..i.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes([s[0], s[1]])))
}

fn u32_be(b: &[u8], i: usize) -> Option<u32> {
    let s = b.get(i..i.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// Le lingue di audio e sottotitoli dalla tabella delle tracce del pezzo che comincia a `pos`
/// (dopo i tempi: 12 byte di permessi e fermo immagine, gli angoli se ci sono, poi la tabella:
/// per ogni traccia una voce col PID e una con codifica e lingua). None se non torna.
fn lingue_mpls(b: &[u8], pos: usize, angoli: bool) -> Option<Vec<(u16, String)>> {
    let mut q = pos.checked_add(34)?;
    if angoli {
        let n = usize::from(*b.get(q)?);
        q = q.checked_add(2 + n.saturating_sub(1) * 10)?;
    }
    q = q.checked_add(4)?; // lunghezza della tabella e riservati
    let conta = b.get(q..q.checked_add(3)?)?; // video, audio, sottotitoli: il resto non serve
    let quante = conta.iter().map(|x| usize::from(*x)).sum::<usize>();
    q = q.checked_add(12)?;
    let mut lingue = Vec::new();
    for _ in 0..quante {
        let lung = usize::from(*b.get(q)?);
        let pid = match *b.get(q.checked_add(1)?)? {
            1 => u16_be(b, q + 2)?,
            2 | 4 => u16_be(b, q + 4)?,
            _ => u16_be(b, q + 3)?,
        };
        q = q.checked_add(1 + lung)?;
        let lung = usize::from(*b.get(q)?);
        let dove = match *b.get(q.checked_add(1)?)? {
            0x03 | 0x04 | 0x80..=0x86 | 0xa1 | 0xa2 | 0x92 => Some(q + 3),
            0x90 | 0x91 => Some(q + 2),
            _ => None,
        };
        if let Some(l) = dove.and_then(|i| b.get(i..i + 3))
            && l.iter().all(u8::is_ascii_alphabetic)
        {
            lingue.push((pid as u16, String::from_utf8_lossy(l).to_lowercase()));
        }
        q = q.checked_add(1 + lung)?;
    }
    Some(lingue)
}

/// I segni dei capitoli (tipo 1) dalla tabella che comincia a `pos`: (pezzo, tempo).
fn segni_mpls(b: &[u8], pos: usize) -> Option<Vec<(usize, u32)>> {
    let quanti = u16_be(b, pos.checked_add(4)?)?;
    let mut segni = Vec::new();
    for k in 0..quanti {
        let q = pos.checked_add(6 + k * 14)?;
        if *b.get(q.checked_add(1)?)? == 1 {
            segni.push((u16_be(b, q + 2)?, u32_be(b, q + 4)?));
        }
    }
    Some(segni)
}

/// La playlist letta. None se il file non e' una playlist o e' rovinato nei pezzi; capitoli e
/// lingue che non tornano restano vuoti (il titolo si converte lo stesso).
fn leggi_mpls(b: &[u8]) -> Option<Mpls> {
    if b.get(..4)? != b"MPLS" {
        return None;
    }
    let lista = usize::try_from(u32_be(b, 8)?).ok()?;
    let quanti = u16_be(b, lista.checked_add(6)?)?;
    let mut pos = lista.checked_add(10)?;
    let mut pezzi = Vec::with_capacity(quanti.min(1000));
    let mut lingue = Vec::new();
    for _ in 0..quanti {
        let lung = u16_be(b, pos)?;
        let id = b.get(pos.checked_add(2)?..pos.checked_add(7)?)?;
        if !id.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let inizio = u32_be(b, pos.checked_add(14)?)?;
        let fine = u32_be(b, pos.checked_add(18)?)?;
        if pezzi.is_empty() {
            let angoli = u16_be(b, pos.checked_add(11)?)? & 0x10 != 0;
            lingue = lingue_mpls(b, pos, angoli).unwrap_or_default();
        }
        pezzi.push((String::from_utf8_lossy(id).into_owned(), inizio, fine));
        pos = pos.checked_add(2)?.checked_add(lung)?;
    }
    let segni = usize::try_from(u32_be(b, 12)?).ok().and_then(|p| segni_mpls(b, p)).unwrap_or_default();
    Some(Mpls { pezzi, segni, lingue })
}

/// Dove cominciano i capitoli, in secondi dall'inizio del titolo: il tempo di ogni segno dentro
/// il suo pezzo, piu' la durata dei pezzi prima. Via quelli a meno di un secondo e mezzo dalla
/// fine (come HandBrake) e i doppioni.
fn capitoli_di(m: &Mpls, secondi: f64) -> Vec<f64> {
    let mut prima = Vec::with_capacity(m.pezzi.len());
    let mut somma = 0u64;
    for (_, a, b) in &m.pezzi {
        prima.push(somma);
        somma += u64::from(b.saturating_sub(*a));
    }
    let mut capitoli: Vec<f64> = m
        .segni
        .iter()
        .filter_map(|(pezzo, tempo)| {
            let (_, inizio, fine) = m.pezzi.get(*pezzo)?;
            let dentro = u64::from((*tempo).clamp(*inizio, *fine) - inizio);
            Some((prima.get(*pezzo)? + dentro) as f64 / 45000.0)
        })
        .filter(|s| *s < secondi - 1.5)
        .collect();
    capitoli.sort_by(f64::total_cmp);
    capitoli.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    capitoli
}

/// I capitoli nel formato dei metadati di ffmpeg (`-f ffmetadata`), tempi in millesimi.
pub fn metadati_capitoli(t: &Titolo) -> String {
    let mut s = String::from(";FFMETADATA1\n");
    for (i, inizio) in t.capitoli.iter().enumerate() {
        let fine = t.capitoli.get(i + 1).copied().unwrap_or(t.secondi);
        s.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={:02}\n",
            (inizio * 1000.0).round() as u64,
            (fine * 1000.0).round() as u64,
            i + 1
        ));
    }
    s
}

/// La sottocartella `nome` di `dir`, scritta come sta sul disco.
fn sotto(dir: &Path, nome: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|q| q.is_dir() && nome_maiuscolo(q) == nome)
}

/// Quante playlist si leggono al massimo: un disco vero ne ha decine, quelli pieni di playlist
/// finte qualche centinaio.
const PLAYLIST_MASSIME: usize = 3000;
/// Quante volte un titolo vero puo' ripetere lo stesso pezzo (un logo, un nero); di piu' e' un
/// menu che gira in tondo (la stessa soglia di libbluray).
const RIPETIZIONI: usize = 2;
/// Quanto puo' essere lungo l'ingresso `concat:`: Windows non lancia comandi oltre 32767 caratteri.
const INGRESSO_MASSIMO: usize = 28_000;

/// I flussi di un Blu-ray: numero -> file.
fn flussi_del_disco(bdmv: &Path) -> std::collections::HashMap<String, PathBuf> {
    let Some(stream) = sotto(bdmv, "STREAM") else { return std::collections::HashMap::new() };
    std::fs::read_dir(&stream)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|q| matches!(q.extension().map(|e| e.to_string_lossy().to_uppercase()).as_deref(), Some("M2TS" | "MTS")))
        .filter_map(|q| Some((q.file_stem()?.to_string_lossy().into_owned(), q)))
        .collect()
}

/// Il titolo scritto nella playlist `p`; None se e' corto, se gira in tondo, se gli manca un
/// flusso o se il file e' rovinato.
fn leggi_titolo(p: &Path, flussi: &std::collections::HashMap<String, PathBuf>) -> Option<Titolo> {
    if std::fs::metadata(p).ok()?.len() > MPLS_MASSIMO {
        return None;
    }
    let letta = leggi_mpls(&std::fs::read(p).ok()?)?;
    let mut volte = std::collections::HashMap::new();
    for pezzo in &letta.pezzi {
        let n = volte.entry(pezzo).or_insert(0usize);
        *n += 1;
        if *n > RIPETIZIONI {
            return None;
        }
    }
    let suoi: Vec<PathBuf> = letta.pezzi.iter().map(|(id, _, _)| flussi.get(id).cloned()).collect::<Option<_>>()?;
    let secondi = letta.pezzi.iter().map(|(_, a, b)| f64::from(b.saturating_sub(*a))).sum::<f64>() / 45000.0;
    let lungo: usize = suoi.iter().map(|f| f.as_os_str().len() + 1).sum();
    if suoi.is_empty() || secondi < TITOLO_MINIMO_S || lungo > INGRESSO_MASSIMO {
        return None;
    }
    let capitoli = capitoli_di(&letta, secondi);
    Some(Titolo { playlist: p.to_path_buf(), flussi: suoi, secondi, capitoli, lingue: letta.lingue })
}

/// I titoli del Blu-ray in `bdmv`, in ordine di nome: una playlist per titolo. Di piu' playlist
/// sugli stessi flussi (doppioni, o tratti dello stesso flusso) resta la piu' lunga: i flussi si
/// convertono interi. Vuoto se non ce ne sono.
pub fn titoli(bdmv: &Path) -> Vec<Titolo> {
    titoli_fino_a(bdmv, None)
}

fn titoli_fino_a(bdmv: &Path, ferma: Option<&Ferma>) -> Vec<Titolo> {
    let Some(playlist) = sotto(bdmv, "PLAYLIST") else { return Vec::new() };
    let flussi = flussi_del_disco(bdmv);
    let mut liste: Vec<PathBuf> = std::fs::read_dir(&playlist)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|q| nome_maiuscolo(q).ends_with(".MPLS") && q.is_file())
        .collect();
    liste.sort();
    liste.truncate(PLAYLIST_MASSIME);
    let mut titoli: Vec<Titolo> = Vec::new();
    let mut visti: std::collections::HashMap<Vec<PathBuf>, usize> = std::collections::HashMap::new();
    for p in liste {
        if ferma.is_some_and(Ferma::richiesto) {
            break;
        }
        let Some(t) = leggi_titolo(&p, &flussi) else { continue };
        match visti.get(&t.flussi).copied() {
            Some(i) => {
                if let Some(gia) = titoli.get_mut(i)
                    && t.secondi > gia.secondi
                {
                    *gia = t;
                }
            }
            None => {
                visti.insert(t.flussi.clone(), titoli.len());
                titoli.push(t);
            }
        }
    }
    titoli
}

/// Il titolo principale (il film): il piu' lungo; a pari durata il primo per nome.
pub fn principale(titoli: &[Titolo]) -> Option<&Titolo> {
    titoli.iter().fold(None, |meglio: Option<&Titolo>, t| match meglio {
        Some(m) if m.secondi >= t.secondi => Some(m),
        _ => Some(t),
    })
}

/// Il titolo del Blu-ray dietro `p`; None se `p` non e' una playlist buona.
pub fn titolo_di(p: &Path) -> Option<Titolo> {
    if !e_playlist(p) {
        return None;
    }
    leggi_titolo(p, &flussi_del_disco(bdmv_di(p)?))
}

/// Quanto dura `p` quando ffprobe non puo' dirlo: di piu' flussi uniti ogni pezzo riparte dal suo
/// tempo, e ffprobe conta solo l'ultimo. None = vale ffprobe.
pub fn durata_unita(p: &Path) -> Option<f64> {
    titolo_di(p).filter(|t| t.flussi.len() > 1).map(|t| t.secondi)
}

/// I file veri dietro `p`: le parti di un titolo DVD, i flussi di un titolo Blu-ray, o `p`.
pub fn parti(p: &Path) -> Vec<PathBuf> {
    parti_dvd(p).or_else(|| titolo_di(p).map(|t| t.flussi)).unwrap_or_else(|| vec![p.to_path_buf()])
}

fn peso_di(parti: &[PathBuf]) -> u64 {
    parti.iter().map(|q| std::fs::metadata(q).map(|m| m.len()).unwrap_or(0)).sum()
}

/// Quanto pesa `p` sul disco: un titolo pesa quanto tutte le sue parti.
pub fn peso(p: &Path) -> u64 {
    peso_di(&parti(p))
}

/// True se il Blu-ray di `p` e' protetto (cartella `AACS` accanto a `BDMV`, o dentro).
pub fn protetto(p: &Path) -> bool {
    let Some(bdmv) = bdmv_di(p) else { return false };
    let radice = bdmv.parent();
    [Some(bdmv), radice].into_iter().flatten().any(|d| {
        std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.path().is_dir() && nome_maiuscolo(&e.path()) == "AACS")
    })
}

/// Una riga dell'elenco dei video.
#[derive(Debug, Clone, PartialEq)]
pub struct Voce {
    pub file: PathBuf,
    pub byte: u64,
    /// un contenuto del Blu-ray che non e' il film: si vede, ma non parte spuntato
    pub extra: bool,
}

/// Dalla lista dei video trovati: un titolo per gruppo di VOB del DVD (rappresentato dal suo
/// `VTS_NN_1.VOB`), via i menu; del Blu-ray i titoli (le playlist, il film per primo) al posto
/// dei loro flussi, piu' i flussi non minuscoli che nessun titolo usa (cosi' niente sparisce
/// dall'elenco se una playlist non si legge). Gli altri file restano.
pub fn raggruppa(lista: Vec<PathBuf>, ferma: &Ferma) -> Vec<Voce> {
    // per ogni Blu-ray, letto una volta sola: i flussi coperti dai titoli e il peso del film
    type Letto = (std::collections::HashSet<PathBuf>, Option<u64>);
    let mut dischi: std::collections::HashMap<PathBuf, Letto> = std::collections::HashMap::new();
    let mut uscita = Vec::with_capacity(lista.len());
    for p in lista {
        if ferma.richiesto() {
            break;
        }
        if in_dvd(&p) {
            if matches!(vts(&p), Some((_, 1))) {
                let byte = peso(&p);
                uscita.push(Voce { file: p, byte, extra: false });
            }
            continue;
        }
        let byte = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        // le videocamere (PRIVATE/AVCHD/BDMV) fanno clip corte vere: quelle restano tutte
        let Some(bdmv) = bdmv_di(&p).filter(|b| !b.parent().is_some_and(|d| nome_maiuscolo(d) == "AVCHD")) else {
            uscita.push(Voce { file: p, byte, extra: false });
            continue;
        };
        let (coperti, film) = dischi.entry(bdmv.to_path_buf()).or_insert_with(|| {
            let mut suoi = titoli_fino_a(bdmv, Some(ferma));
            let film = principale(&suoi).cloned();
            suoi.sort_by_key(|t| Some(&t.playlist) != film.as_ref().map(|f| &f.playlist));
            for t in &suoi {
                let extra = film.as_ref().is_some_and(|f| f.playlist != t.playlist);
                uscita.push(Voce { file: t.playlist.clone(), byte: peso_di(&t.flussi), extra });
            }
            (suoi.iter().flat_map(|t| t.flussi.iter().cloned()).collect(), film.map(|f| peso_di(&f.flussi)))
        });
        if !coperti.contains(&p) && byte >= M2TS_MINIMO {
            // piu' grosso del «film» trovato: forse il film e' lui, e parte spuntato
            let extra = film.is_some_and(|f| byte <= f);
            uscita.push(Voce { file: p, byte, extra });
        }
    }
    uscita
}

/// Le parti di un titolo DVD (`VTS_NN_1.VOB`, `_2`, ... finche' ci sono); None se `p` non e'
/// il primo VOB di un titolo.
pub fn parti_dvd(p: &Path) -> Option<Vec<PathBuf>> {
    if !in_dvd(p) {
        return None;
    }
    let (nn, 1) = vts(p)? else { return None };
    let dir = p.parent()?;
    let mut parti = Vec::new();
    for k in 1..=9 {
        // il nome come sta sul disco (maiuscolo di solito, ma una copia puo' averlo minuscolo)
        let voluto = format!("VTS_{nn:02}_{k}.VOB");
        let trovato = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|q| nome_maiuscolo(q) == voluto);
        match trovato {
            Some(q) => parti.push(q),
            None => break,
        }
    }
    (!parti.is_empty()).then_some(parti)
}

/// L'ingresso per ffmpeg: il file, o `concat:a|b|c` per un titolo in piu' parti (i VOB di un
/// titolo DVD, i flussi di un titolo Blu-ray: flussi MPEG letti di fila, come fa un lettore).
pub fn ingresso(p: &Path) -> String {
    let parti = parti(p);
    match parti.as_slice() {
        [solo] => solo.display().to_string(),
        _ => {
            let elenco: Vec<String> = parti.iter().map(|q| q.display().to_string()).collect();
            format!("concat:{}", elenco.join("|"))
        }
    }
}

/// Fra i titoli di un disco, quali sono episodi di una serie: fra 15 e 75 minuti, di durata
/// simile (entro un quarto dalla mediana). Il «riproduci tutto», molto piu' lungo, resta fuori.
/// Meno di due = non e' una serie.
pub fn episodi(durate: &[Option<f64>]) -> Vec<usize> {
    let adatte = |d: &Option<f64>| d.filter(|d| (900.0..=4500.0).contains(d));
    let mut lunghe: Vec<f64> = durate.iter().filter_map(adatte).collect();
    lunghe.sort_by(f64::total_cmp);
    let Some(mediana) = lunghe.get(lunghe.len() / 2).copied() else { return Vec::new() };
    let quali: Vec<usize> = durate
        .iter()
        .enumerate()
        .filter(|(_, d)| adatte(d).is_some_and(|d| (d - mediana).abs() <= mediana / 4.0))
        .map(|(i, _)| i)
        .collect();
    if quali.len() < 2 { Vec::new() } else { quali }
}

/// Il nome del disco: la cartella sopra `VIDEO_TS`/`BDMV`, o «DVD»/«Blu-ray» per un disco
/// (radice dell'unita').
fn nome_disco(sopra: Option<&Path>, predefinito: &str) -> String {
    sopra
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| predefinito.to_string())
}

/// Il nome della serie per gli episodi presi da un disco: la cartella del disco.
pub fn nome_serie(p: &Path) -> Option<String> {
    let radice = if in_dvd(p) { p.parent().and_then(Path::parent) } else { bdmv_di(p)?.parent() };
    Some(nome_disco(radice, "Serie"))
}

/// Il nome del file di arrivo (senza estensione): per un titolo «Film - titolo 01», per un
/// flusso del Blu-ray «Film - 00001», altrimenti il nome del file.
pub fn nome_uscita(p: &Path) -> String {
    if in_dvd(p)
        && let Some((nn, _)) = vts(p)
    {
        let disco = nome_disco(p.parent().and_then(Path::parent), "DVD");
        return format!("{disco} - {} {nn:02}", t("titolo"));
    }
    if let Some(bdmv) = bdmv_di(p) {
        let disco = nome_disco(bdmv.parent(), "Blu-ray");
        let flusso = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return format!("{disco} - {flusso}");
    }
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into())
}

/// True se `p` viene da un disco (titolo DVD o flusso Blu-ray).
pub fn da_disco(p: &Path) -> bool {
    in_dvd(p) || bdmv_di(p).is_some()
}

/// Dove va il file tolto da un disco, se non si sceglie una cartella: accanto alla cartella
/// del disco (`Film/VIDEO_TS` -> `Film/..`); per il disco vero (radice dell'unita', in sola
/// lettura) la cartella Video di casa.
pub fn cartella_arrivo(p: &Path) -> PathBuf {
    let radice = if in_dvd(p) { p.parent().and_then(Path::parent) } else { bdmv_di(p).and_then(Path::parent) };
    match radice.and_then(Path::parent) {
        Some(sopra) => sopra.to_path_buf(),
        None => crate::ambiente::casa().join("Videos"),
    }
}
