// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! La cartella di un gioco compressa dal file system di Windows (la «compressione del sistema operativo»,
//! quella di `compact /exe`): i file restano al loro posto e chi li legge li trova uguali, occupano solo
//! meno. Si puo' togliere in qualunque momento.
//!
//! Non si toccano mai i programmi e le librerie (riconosciuti dal contenuto), le cartelle degli
//! anti-cheat, i file con piu' nomi; i giochi con DirectStorage si rifiutano. Ogni file si rilegge dopo
//! averlo compresso: se non e' identico ci si ferma, si toglie la compressione e si guarda se basta. Una
//! copia dell'originale non c'e': se nemmeno cosi' torna uguale, lo si dice.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::anticheat;
use crate::base::{Errore, Esito, Ferma};
use crate::{ambiente, sposta_programmi, t, tf};

/// Sotto un cluster non si guadagna niente.
const MINIMO: u64 = 4096;
/// Un file di un gioco da guardare per primo ([`liberati`]).
const GRANDE: u64 = 1 << 20;
/// I pezzi in cui comprime Windows con XPRESS8K.
const PEZZO: usize = 8192;
/// Quanti pezzi si provano per stimare il risparmio.
const CAMPIONI: u64 = 300;
/// Sotto questa parte del totale non vale la pena.
const POCO: f64 = 0.03;

/// Gia' compressi per conto loro.
const COMPRESSI: [&str; 32] = [
    "7z", "aac", "ape", "avi", "bik", "bk2", "br", "bz2", "cab", "flac", "gif", "gz", "jpeg", "jpg", "lz4", "m4a", "m4v", "mkv", "mov", "mp3",
    "mp4", "mpg", "ogg", "ogv", "opus", "png", "rar", "webm", "webp", "wma", "xz", "zip",
];

/// Cosa si puo' comprimere in una cartella, prima di toccare qualcosa.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Esame {
    pub cartella: PathBuf,
    pub file: Vec<(PathBuf, u64)>,
    /// quanto pesano quei file adesso
    pub byte: u64,
    /// quanto si pensa di risparmiare, da qualche pezzo preso qua e la'
    pub risparmio: u64,
    /// file gia' compressi cosi', anche da un altro programma
    pub gia: usize,
    /// quanto occupano in meno quelli gia' compressi, cosi' o col vecchio metodo di NTFS
    pub liberati: u64,
    /// quanto pesano tutti i file della cartella
    pub peso: u64,
}

impl Esame {
    pub fn vale_la_pena(&self) -> bool {
        // di un gioco gia' compresso resta qualche file: rende tanto, ma e' niente rispetto al tutto
        self.risparmio as f64 > self.byte as f64 * POCO && self.risparmio > self.peso / 100
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fatto {
    pub file: usize,
    /// quanto occupavano e quanto occupano i file toccati
    pub prima: u64,
    pub dopo: u64,
    /// i file rimasti com'erano, e perche'
    pub non_riusciti: Vec<(PathBuf, String)>,
    /// compressi, ma un altro programma li tiene aperti: il confronto con l'originale non si e' potuto fare
    pub non_visti: Vec<PathBuf>,
    pub fermato: bool,
    /// lo spazio e' finito a meta' lavoro: il resto non si e' toccato
    pub pieno: bool,
}

impl Fatto {
    /// Un file non riuscito. Vero = lo spazio e' finito: inutile provare con gli altri.
    fn manca(&mut self, f: &Path, perche: &io::Error) -> bool {
        self.non_riusciti.push((f.to_path_buf(), perche.to_string()));
        self.pieno = perche.kind() == io::ErrorKind::StorageFull;
        self.pieno
    }
}

/// `(fatti, totale)` in byte.
pub type Avanza<'a> = &'a dyn Fn(u64, u64);

/// La cartella vera, se e' un posto dove si puo' fare.
fn cartella_adatta(cartella: &Path) -> Esito<PathBuf> {
    if !ambiente::windows() || !cfg!(windows) {
        return Err(Errore::valore(t("solo su Windows")));
    }
    let c = crate::sicuro::assoluto(cartella);
    let minuscolo = |p: &Path| p.to_string_lossy().to_lowercase();
    let testo = minuscolo(&c);
    let sotto = |variabile: &str| {
        ambiente::variabile_piena(variabile).is_some_and(|v| Path::new(&testo).starts_with(minuscolo(Path::new(&v))))
    };
    // la cartella di Windows, quella utente e i dischi interi; le app del Negozio sono di Windows
    let vietata = crate::spazio::disco::intoccabile(&c) || sotto("SystemRoot") || testo.contains("\\windowsapps");
    if vietata || c.components().any(|x| matches!(x, Component::ParentDir)) {
        return Err(Errore::valore(t("Questa cartella non si comprime da qui.")));
    }
    if ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().any(|v| sotto(v)) {
        return Err(Errore::valore(t("Questa cartella sta su OneDrive: la compressione la farebbe ricaricare tutta.")));
    }
    let lettera = match c.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            std::path::Prefix::Disk(l) => Some(l),
            _ => None,
        },
        _ => None,
    };
    if !lettera.is_some_and(sposta_programmi::disco_adatto) {
        return Err(Errore::valore(t("Serve un disco di questo computer in formato NTFS.")));
    }
    if !c.is_dir() {
        return Err(Errore::PerOra(t("La cartella del gioco non c'è.")));
    }
    if sposta_programmi::in_uso(&c) {
        return Err(Errore::PerOra(t("Il gioco è aperto: chiudilo e riprova.")));
    }
    Ok(c)
}

fn spazio_per(cartella: &Path, serve: u64) -> Esito<()> {
    let libero = crate::archivi::spazio_libero(cartella)?;
    if libero < serve {
        let misura = |b: u64| crate::analisi::misura(b as f64);
        return Err(Errore::PerOra(tf("Servono {0} liberi sul disco e ce ne sono {1}.", &[&misura(serve), &misura(libero)])));
    }
    Ok(())
}

/// Il negozio puo' aver cominciato un aggiornamento dopo l'elenco, o mentre la domanda era aperta: si guarda
/// com'e' adesso. Nella stessa cartella possono stare piu' giochi: devono andare bene tutti. Quelli aggiunti a mano
/// dentro la cartella di un altro, o senza piu' il programma, non hanno un negozio che ci scrive.
pub fn si_puo_comprimere(cartella: &Path) -> Esito<()> {
    let suoi = |g: &super::Gioco| g.cartella == cartella && !g.mista && g.stato != super::Stato::SenzaProgramma;
    let qui: Vec<super::Stato> = super::trova().giochi.into_iter().filter(suoi).map(|g| g.stato).collect();
    if qui.is_empty() || qui.iter().any(|s| !matches!(s, super::Stato::Pronto | super::Stato::NonSiSa)) {
        return Err(Errore::PerOra(t("Il gioco non è pronto: lascia che il negozio finisca di scaricarlo o aggiornarlo, poi riprova.")));
    }
    Ok(())
}

/// La compressione si toglie anche a un gioco da aggiornare o che il negozio non elenca piu', ma non mentre lo scarica.
pub fn si_puo_decomprimere(cartella: &Path) -> Esito<()> {
    if super::trova().giochi.iter().any(|g| g.cartella == cartella && g.stato == super::Stato::InScarico) {
        return Err(Errore::PerOra(t("Il negozio sta scaricando o aggiornando questo gioco: lascialo finire, poi riprova.")));
    }
    Ok(())
}

/// Chi ce l'ha e' l'unico che tocca le cartelle dei giochi ([`uno_alla_volta`]).
pub(crate) struct Solo {
    _file: fs::File,
}

static IN_CORSO: AtomicBool = AtomicBool::new(false);

impl Drop for Solo {
    fn drop(&mut self) {
        IN_CORSO.store(false, Ordering::SeqCst);
    }
}

/// Questo programma sta comprimendo, dalla finestra o dal telefono.
pub fn in_corso() -> bool {
    IN_CORSO.load(Ordering::SeqCst)
}

/// Un lavoro alla volta, anche fra la finestra, il telefono e un altro Organizer: due insieme si darebbero fastidio.
pub(crate) fn uno_alla_volta() -> Esito<Solo> {
    let occupato = || Errore::PerOra(t("Sto già comprimendo un gioco, o togliendo la compressione: riprova quando ha finito."));
    let file = fs::File::options().create(true).truncate(false).write(true).open(ambiente::cartella_dati().join("giochi_compressi.lavoro"))?;
    // su un disco che non sa bloccare i file (certi dischi di rete) basta non farlo due volte da qui
    if matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)) || IN_CORSO.swap(true, Ordering::SeqCst) {
        return Err(occupato());
    }
    Ok(Solo { _file: file })
}

/// Le cartelle del gioco da guardare: quelle degli anti-cheat no.
fn nostre(radice: &Path) -> impl Iterator<Item = crate::sicuro::Passo> + use<'_> {
    crate::sicuro::cammina(radice, false, None).filter(move |p| {
        let dentro = p.cartella.strip_prefix(radice).unwrap_or(&p.cartella);
        !dentro.components().any(|c| anticheat::da_nome(&c.as_os_str().to_string_lossy(), true).is_some())
    })
}

fn e_un_programma(f: &Path) -> std::io::Result<bool> {
    let mut b = [0u8; 2];
    let mut f = File::open(f)?;
    Ok(f.read_exact(&mut b).is_ok() && &b == b"MZ")
}

/// Programmi, e file gia' compressi per conto loro.
fn si_salta(estensione: &str) -> bool {
    matches!(estensione, "exe" | "dll" | "sys" | "ocx" | "scr" | "com") || COMPRESSI.contains(&estensione)
}

/// Guarda cosa si puo' comprimere e quanto si risparmierebbe. Non cambia niente.
pub fn esamina(cartella: &Path, ferma: &Ferma) -> Esito<Esame> {
    let cartella = cartella_adatta(cartella)?;
    let mut e = Esame { cartella: cartella.clone(), ..Esame::default() };
    for passo in nostre(&cartella) {
        if ferma.richiesto() {
            return Err(Errore::Annullato);
        }
        for nome in &passo.file {
            let testo = nome.to_string_lossy().to_lowercase();
            if matches!(testo.as_str(), "dstorage.dll" | "dstoragecore.dll") {
                return Err(Errore::valore(t("Questo gioco usa DirectStorage: compresso potrebbe rallentare o non partire più, quindi non si fa.")));
            }
            let f = passo.cartella.join(nome);
            let estensione = testo.rsplit_once('.').map_or("", |(_, x)| x);
            let programma = anticheat::da_nome(&testo, false).is_some();
            let Ok(m) = fs::symlink_metadata(&f) else { continue };
            e.peso += m.len();
            if m.len() <= MINIMO {
                continue;
            }
            // un altro programma puo' aver compresso anche quelli che qui non si toccano
            let gia = sistema::compresso(&f);
            if gia || sistema::di_ntfs(&m) {
                e.gia += usize::from(gia);
                e.liberati += m.len() - sistema::su_disco(&f).unwrap_or(m.len()).min(m.len());
                continue;
            }
            if programma || si_salta(estensione) || !sistema::normale(&m) {
                continue;
            }
            // un errore qui e' un file che non si apre: non si comprimerebbe comunque
            if sposta_programmi::piu_nomi(&f).unwrap_or(true) || e_un_programma(&f).unwrap_or(true) {
                continue;
            }
            e.byte += m.len();
            e.file.push((f, m.len()));
        }
    }
    e.risparmio = stima(&e, ferma);
    // fermata a meta' la stima non vuol dire niente
    if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(e) }
}

/// Com'e' messo un gioco: quanto si e' gia' guadagnato e quanto si potrebbe.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Analisi {
    pub liberati: u64,
    pub risparmio: u64,
    pub peso: u64,
    /// il risparmio che resta vale il lavoro
    pub conviene: bool,
    /// perche' non si puo' comprimere
    #[serde(skip)]
    pub no: Option<String>,
}

impl From<&Esame> for Analisi {
    fn from(e: &Esame) -> Self {
        Analisi { liberati: e.liberati, risparmio: e.risparmio, peso: e.peso, conviene: e.vale_la_pena(), no: None }
    }
}

/// Guarda tutte queste cartelle, una volta ciascuna, senza cambiare niente. Fermata, torna quelle gia' guardate.
pub fn analizza(cartelle: &[PathBuf], ferma: &Ferma, avanza: &dyn Fn(usize, usize)) -> Vec<(PathBuf, Analisi)> {
    let mut out: Vec<(PathBuf, Analisi)> = Vec::new();
    for (n, c) in cartelle.iter().enumerate() {
        avanza(n, cartelle.len());
        if out.iter().any(|(x, _)| x == c) {
            continue;
        }
        match esamina(c, ferma) {
            Ok(e) => out.push((c.clone(), Analisi::from(&e))),
            Err(Errore::Annullato) => break,
            Err(e) => out.push((c.clone(), Analisi { no: Some(e.to_string()), ..Analisi::default() })),
        }
    }
    out
}

/// Quanto occupano in meno i file gia' compressi di una cartella; `None` se fermata a meta'. Solo lettura.
pub(super) fn liberati(cartella: &Path, ferma: &Ferma) -> Option<u64> {
    // chiedere di ogni file costa: prima quelli grandi e qualcuno dei piccoli, e se nessuno e' compresso basta cosi'
    if liberati_da(cartella, false, ferma)? == 0 { Some(0) } else { liberati_da(cartella, true, ferma) }
}

/// Lo stesso, da tutti i file o solo da quelli grandi e dai due piu' lunghi fra i piccoli di ogni cartella: prima quelli
/// che si comprimono.
pub(super) fn liberati_da(cartella: &Path, tutti: bool, ferma: &Ferma) -> Option<u64> {
    let mut tot = 0u64;
    for passo in crate::sicuro::cammina(cartella, false, None) {
        if ferma.richiesto() {
            return None;
        }
        // su Windows la lunghezza la da' gia' l'elenco della cartella, senza aprire i file
        let voci = fs::read_dir(&passo.cartella).into_iter().flatten().flatten();
        let voci = voci.filter_map(|x| Some((x.path(), x.metadata().ok()?))).filter(|(_, m)| m.is_file() && m.len() > MINIMO);
        let (mut quali, mut piccoli): (Vec<_>, Vec<_>) = voci.partition(|(_, m)| tutti || m.len() > GRANDE || sistema::di_ntfs(m));
        let saltato = |f: &Path| si_salta(&f.extension().unwrap_or_default().to_string_lossy().to_lowercase());
        piccoli.sort_by_key(|(f, m)| (saltato(f), std::cmp::Reverse(m.len())));
        quali.extend(piccoli.into_iter().take(2));
        for (f, m) in quali {
            let occupa = sistema::su_disco(&f).unwrap_or(m.len());
            // un file con dei buchi occupa meno anche senza essere compresso
            if occupa < m.len() && (sistema::di_ntfs(&m) || sistema::compresso(&f)) {
                tot += m.len() - occupa;
            }
        }
    }
    Some(tot)
}

/// Prova a comprimere qualche pezzo preso a distanze uguali, con lo stesso metodo di Windows.
fn stima(e: &Esame, ferma: &Ferma) -> u64 {
    use std::io::{Seek, SeekFrom};
    if e.byte == 0 {
        return 0;
    }
    let (mut letti, mut ridotti) = (0u64, 0u64);
    let mut file = e.file.iter();
    let (mut qui, mut inizio) = (file.next(), 0u64);
    let mut b = vec![0u8; PEZZO];
    for n in 0..CAMPIONI {
        let punto = (u128::from(e.byte) * u128::from(2 * n + 1) / u128::from(2 * CAMPIONI)) as u64;
        while let Some((_, lungo)) = qui
            && punto >= inizio + lungo
        {
            inizio += lungo;
            qui = file.next();
        }
        let Some((f, _)) = qui else { break };
        if ferma.richiesto() {
            break;
        }
        let da = (punto - inizio) / PEZZO as u64 * PEZZO as u64;
        let letto = File::open(f).and_then(|mut f| f.seek(SeekFrom::Start(da)).and_then(|_| f.take(PEZZO as u64).read(&mut b)));
        if let Ok(quanti) = letto
            && quanti > 0
        {
            letti += quanti as u64;
            ridotti += sistema::ridotto(&b[..quanti]).unwrap_or(quanti).min(quanti) as u64;
        }
    }
    if letti == 0 { 0 } else { (u128::from(e.byte) * u128::from(letti - ridotti) / u128::from(letti)) as u64 }
}

/// L'impronta del contenuto. `ancora(letti)` si chiede ogni tanto: `false` = basta cosi', e torna `None`.
fn impronta(f: &Path, ancora: &dyn Fn(u64) -> bool) -> io::Result<Option<Vec<u8>>> {
    use sha2::{Digest, Sha256};
    let mut f = File::open(f)?;
    let (mut h, mut b, mut letti) = (Sha256::new(), vec![0u8; 1 << 20], 0u64);
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            return Ok(Some(h.finalize().to_vec()));
        }
        h.update(&b[..n]);
        // ogni 16 MB: un file da 100 GB dura minuti
        if letti >> 24 != (letti + n as u64) >> 24 && !ancora(letti + n as u64) {
            return Ok(None);
        }
        letti += n as u64;
    }
}

/// Lunghezza e data di modifica: la compressione non le cambia, chi scrive nel file si'.
fn segno(f: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = fs::symlink_metadata(f).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Un altro programma lo tiene aperto (o non ci lascia entrare): non e' un guasto.
fn occupato(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32 | 33))
}

/// Un antivirus o il negozio tengono un file per poco: si riprova per qualche secondo.
fn insisti<T>(fai: impl Fn() -> io::Result<T>) -> io::Result<T> {
    const PAUSA: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 20 } else { 400 });
    for _ in 0..8 {
        match fai() {
            Err(e) if occupato(&e) => std::thread::sleep(PAUSA),
            esito => return esito,
        }
    }
    fai()
}

/// Com'e' finito un file che non si e' potuto confrontare, quando non e' un guasto.
#[derive(Debug)]
enum Dopo {
    ComEra(io::Error),
    /// compresso o no, il contenuto non l'ha riguardato nessuno
    NonVisto,
}

/// Un file appena compresso si rilegge diverso, o non si rilegge. `Err` = e' un guasto, ci si ferma.
fn non_torna(f: &Path, prima: &[u8], era: Option<(u64, std::time::SystemTime)>, riletto: io::Result<Option<Vec<u8>>>) -> Esito<Dopo> {
    if segno(f) != era {
        return Ok(Dopo::ComEra(io::Error::other(t("un altro programma lo ha cambiato intanto"))));
    }
    let dopo = insisti(|| sistema::decomprimi(f)).and_then(|_| insisti(|| impronta(f, &|_| true)));
    let tornato = dopo.as_ref().is_ok_and(|x| x.as_deref() == Some(prima));
    match riletto {
        Err(e) if tornato => Ok(Dopo::ComEra(e)),
        Err(_) if dopo.as_ref().is_err_and(occupato) => Ok(Dopo::NonVisto),
        _ if tornato => Err(Errore::valore(tf(
            "{0} dopo la compressione non era più identico. L'ho riportato com'era e mi sono fermato: controlla il disco, e verifica i file del gioco dal suo negozio.",
            &[&f.display()],
        ))),
        _ => Err(Errore::valore(tf(
            "ATTENZIONE: {0} si è rovinato con la compressione e non sono riuscito a riportarlo com'era. Mi sono fermato: recuperalo verificando i file dal negozio, o da una tua copia, e controlla il disco.",
            &[&f.display()],
        ))),
    }
}

pub fn comprimi(e: &Esame, ferma: &Ferma, avanza: Avanza) -> Esito<Fatto> {
    comprimi_da(&uno_alla_volta()?, e, ferma, avanza)
}

/// Come [`comprimi`], per chi e' gia' l'unico.
pub(crate) fn comprimi_da(_: &Solo, e: &Esame, ferma: &Ferma, avanza: Avanza) -> Esito<Fatto> {
    let cartella = cartella_adatta(&e.cartella)?;
    let grande = e.file.iter().map(|f| f.1).max().unwrap_or(0);
    spazio_per(&cartella, grande.saturating_mul(2))?;
    let mut out = Fatto::default();
    let mut visti = 0u64;
    for (f, byte) in &e.file {
        let da = visti;
        avanza(da, e.byte);
        if ferma.richiesto() {
            out.fermato = true;
            break;
        }
        visti += byte;
        // cambiato dopo l'esame (il negozio sta aggiornando): non e' piu' quello guardato
        let era = segno(f);
        if era.map(|s| s.0) != Some(*byte) {
            out.non_riusciti.push((f.clone(), t("cambiato dopo il controllo")));
            continue;
        }
        // meta' della barra per la prima lettura, meta' per la seconda
        let prima = impronta(f, &|letti| {
            avanza(da + letti / 2, e.byte);
            !ferma.richiesto()
        });
        let prima = match prima {
            Ok(Some(prima)) => prima,
            Ok(None) => {
                out.fermato = true;
                break;
            }
            Err(x) => {
                if out.manca(f, &x) {
                    break;
                }
                continue;
            }
        };
        match sistema::comprimi(f) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(x) => {
                if out.manca(f, &x) {
                    break;
                }
                continue;
            }
        }
        // compresso: il confronto si finisce sempre, anche con «Ferma»
        let riletto = insisti(|| {
            impronta(f, &|letti| {
                avanza(da + (byte + letti) / 2, e.byte);
                true
            })
        });
        if !matches!(&riletto, Ok(Some(x)) if *x == prima) {
            match non_torna(f, &prima, era, riletto)? {
                Dopo::ComEra(perche) => _ = out.manca(f, &perche),
                Dopo::NonVisto => out.non_visti.push(f.clone()),
            }
            continue;
        }
        out.file += 1;
        out.prima += byte;
        out.dopo += sistema::su_disco(f).unwrap_or(*byte).min(*byte);
    }
    avanza(visti, e.byte);
    Ok(out)
}

/// Toglie la compressione da tutti i file della cartella che ce l'hanno.
pub fn decomprimi(cartella: &Path, ferma: &Ferma, avanza: Avanza) -> Esito<Fatto> {
    decomprimi_da(&uno_alla_volta()?, cartella, ferma, avanza)
}

/// Come [`decomprimi`], per chi e' gia' l'unico.
pub(crate) fn decomprimi_da(_: &Solo, cartella: &Path, ferma: &Ferma, avanza: Avanza) -> Esito<Fatto> {
    let cartella = cartella_adatta(cartella)?;
    let mut file: Vec<(PathBuf, u64, u64)> = Vec::new();
    // qui anche le cartelle degli anti-cheat: puo' averle compresse un altro programma
    for passo in crate::sicuro::cammina(&cartella, false, None) {
        // prima si avvisa: chi sorveglia ferma da li'
        avanza(0, 0);
        if ferma.richiesto() {
            return Ok(Fatto { fermato: true, ..Fatto::default() });
        }
        for f in passo.file.iter().map(|n| passo.cartella.join(n)) {
            if let Ok(m) = fs::symlink_metadata(&f)
                && m.len() > 0
                && sistema::compresso(&f)
            {
                let occupa = sistema::su_disco(&f).unwrap_or(m.len()).min(m.len());
                file.push((f, m.len(), occupa));
            }
        }
    }
    let totale: u64 = file.iter().map(|f| f.1).sum();
    let in_piu: u64 = file.iter().map(|f| f.1 - f.2).sum();
    spazio_per(&cartella, in_piu.saturating_add(file.iter().map(|f| f.1).max().unwrap_or(0)))?;
    let mut out = Fatto::default();
    let mut visti = 0u64;
    for (f, byte, occupa) in file {
        avanza(visti, totale);
        if ferma.richiesto() {
            out.fermato = true;
            break;
        }
        visti += byte;
        if let Err(x) = sistema::decomprimi(&f) {
            if out.manca(&f, &x) {
                break;
            }
            continue;
        }
        out.file += 1;
        out.prima += occupa;
        out.dopo += byte;
    }
    avanza(visti, totale);
    Ok(out)
}

#[cfg(windows)]
mod sistema {
    use std::fs::{File, Metadata};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::ptr::{from_mut, from_ref, null, null_mut};

    use windows_sys::Wdk::Storage::FileSystem::{RtlCompressBuffer, RtlGetCompressionWorkSpaceSize};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        COMPRESSION_FORMAT_XPRESS_HUFF, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_ENCRYPTED, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_PROVIDER_COMPRESSION_XPRESS8K, FILE_SHARE_READ,
        GetCompressedFileSizeW, WOF_FILE_COMPRESSION_INFO_V1, WOF_PROVIDER_FILE, WofIsExternalFile, WofSetFileDataLocation,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_DELETE_EXTERNAL_BACKING;

    use crate::sicuro::largo;

    /// `HRESULT_FROM_WIN32(ERROR_COMPRESSION_NOT_BENEFICIAL)`: il file resta com'era
    const NON_CONVIENE: i32 = 0x8007_0158_u32.cast_signed();
    /// `HRESULT_FROM_WIN32(ERROR_OBJECT_NOT_EXTERNALLY_BACKED)`
    const NON_COMPRESSO: i32 = 342;

    /// Un file coi dati tutti qui e niente di particolare.
    pub fn normale(m: &Metadata) -> bool {
        const STRANI: u32 = FILE_ATTRIBUTE_COMPRESSED
            | FILE_ATTRIBUTE_ENCRYPTED
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_SPARSE_FILE;
        m.is_file() && m.file_attributes() & STRANI == 0
    }

    /// Compresso col vecchio metodo di NTFS («Comprimi contenuto» nelle proprieta').
    pub fn di_ntfs(m: &Metadata) -> bool {
        m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_COMPRESSED != 0
    }

    pub fn compresso(f: &Path) -> bool {
        let (f, mut si, mut chi) = (largo(f), 0, 0u32);
        // SAFETY: il percorso e' chiuso da zero; delle informazioni in piu' non se ne chiedono
        let esito = unsafe { WofIsExternalFile(f.as_ptr(), &mut si, &mut chi, null_mut(), null_mut()) };
        // senza spazio per i dettagli risponde un errore, ma le due risposte che servono le ha gia' date
        (esito >= 0 || si != 0) && si != 0 && chi == WOF_PROVIDER_FILE
    }

    pub fn su_disco(f: &Path) -> io::Result<u64> {
        let (f, mut alto) = (largo(f), 0u32);
        // SAFETY: il percorso e' chiuso da zero e `alto` vive fino a fine chiamata
        let (basso, errore) = unsafe { (GetCompressedFileSizeW(f.as_ptr(), &mut alto), GetLastError()) };
        if basso == u32::MAX && errore != 0 {
            return Err(io::Error::from_raw_os_error(errore.cast_signed()));
        }
        Ok(u64::from(alto) << 32 | u64::from(basso))
    }

    /// Aperto in modo che nessuno possa scriverci nel frattempo.
    fn apri(f: &Path) -> io::Result<File> {
        File::options().read(true).share_mode(FILE_SHARE_READ).open(f)
    }

    /// Vero = compresso; falso = non conveniva, ed e' rimasto com'era.
    pub fn comprimi(f: &Path) -> io::Result<bool> {
        let aperto = apri(f)?;
        let come = WOF_FILE_COMPRESSION_INFO_V1 { Algorithm: FILE_PROVIDER_COMPRESSION_XPRESS8K, Flags: 0 };
        // SAFETY: `aperto` e' un file nostro e aperto; `come` e' lunga quanto dichiarato
        let esito = unsafe { WofSetFileDataLocation(aperto.as_raw_handle(), WOF_PROVIDER_FILE, from_ref(&come).cast(), size_of_val(&come) as u32) };
        match esito {
            0.. => Ok(true),
            NON_CONVIENE => Ok(false),
            // un HRESULT fatto da un errore di Windows: nei 16 bit bassi c'e' il suo codice
            e => Err(io::Error::from_raw_os_error(e & 0xFFFF)),
        }
    }

    pub fn decomprimi(f: &Path) -> io::Result<()> {
        let aperto = apri(f)?;
        let mut scritti = 0u32;
        // SAFETY: `aperto` e' un file nostro e aperto; il comando non ha dati ne' in entrata ne' in uscita
        let ok = unsafe { DeviceIoControl(aperto.as_raw_handle(), FSCTL_DELETE_EXTERNAL_BACKING, null(), 0, null_mut(), 0, from_mut(&mut scritti), null_mut()) };
        let errore = io::Error::last_os_error();
        if ok != 0 || errore.raw_os_error() == Some(NON_COMPRESSO) { Ok(()) } else { Err(errore) }
    }

    /// Quanto resta di `dati` compressi; `None` se non si riesce.
    pub fn ridotto(dati: &[u8]) -> Option<usize> {
        let (mut lavoro, mut a_pezzi) = (0u32, 0u32);
        // SAFETY: due numeri che vivono fino a fine chiamata
        if unsafe { RtlGetCompressionWorkSpaceSize(COMPRESSION_FORMAT_XPRESS_HUFF, &mut lavoro, &mut a_pezzi) } != 0 {
            return None;
        }
        let mut banco = vec![0u64; (lavoro as usize).div_ceil(8)];
        let (mut fuori, mut lungo) = (vec![0u8; dati.len()], 0u32);
        // SAFETY: i tre blocchi sono lunghi quanto dichiarato e il banco di lavoro e' grande quanto chiesto
        let esito = unsafe {
            RtlCompressBuffer(COMPRESSION_FORMAT_XPRESS_HUFF, dati.as_ptr(), dati.len() as u32, fuori.as_mut_ptr(), fuori.len() as u32, 4096, &mut lungo, banco.as_mut_ptr().cast())
        };
        // non ci sta in meno spazio: non si riduce
        Some(if esito == 0 { lungo as usize } else { dati.len() })
    }
}

/// Fuori da Windows non c'e': [`cartella_adatta`] si ferma prima.
#[cfg(not(windows))]
mod sistema {
    use std::fs::Metadata;
    use std::io;
    use std::path::Path;

    fn no<T>() -> io::Result<T> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    pub fn normale(_m: &Metadata) -> bool {
        false
    }

    pub fn di_ntfs(_m: &Metadata) -> bool {
        false
    }

    pub fn compresso(_f: &Path) -> bool {
        false
    }

    pub fn su_disco(_f: &Path) -> io::Result<u64> {
        no()
    }

    pub fn comprimi(_f: &Path) -> io::Result<bool> {
        no()
    }

    pub fn decomprimi(_f: &Path) -> io::Result<()> {
        no()
    }

    pub fn ridotto(_dati: &[u8]) -> Option<usize> {
        None
    }
}

#[cfg(all(test, windows))]
mod prove {
    use std::cell::Cell;

    use super::*;
    use crate::prova::Prova;

    /// Testo che si comprime bene, diverso da un pezzo all'altro.
    fn righe(n: usize) -> Vec<u8> {
        (0..n).flat_map(|i| format!("riga numero {i} di un file di gioco qualunque\r\n").into_bytes()).collect()
    }

    /// Byte che non si comprimono.
    fn a_caso(n: usize) -> Vec<u8> {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 32) as u8
            })
            .collect()
    }

    fn nomi(e: &Esame) -> Vec<String> {
        let mut v: Vec<String> = e.file.iter().map(|(f, _)| f.strip_prefix(&e.cartella).unwrap().display().to_string().replace('\\', "/")).collect();
        v.sort();
        v
    }

    #[test]
    fn comprime_e_torna_identico_senza_toccare_i_programmi() {
        let p = Prova::nuova();
        let mut programma = b"MZ".to_vec();
        programma.extend(righe(2000));
        p.file_byte("G/dati.pak", &righe(20_000));
        p.file_byte("G/sotto/testo.txt", &righe(5000));
        p.file_byte("G/caso.bin", &a_caso(300_000));
        p.file_byte("G/gioco.exe", &programma);
        p.file_byte("G/motore.bin", &programma);
        p.file_byte("G/BattlEye/cfg.dat", &righe(5000));
        p.file_byte("G/video.bk2", &righe(5000));
        p.file("G/piccolo.ini", "a=1");
        let doppio = p.file_byte("G/doppio.pak", &righe(3000));
        fs::hard_link(&doppio, p.d.join("altro nome.pak")).unwrap();
        let g = p.d.join("G");
        let (ferma, visto) = (Ferma::nuovo(), Cell::new((0, 0)));
        let prima: Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> = crate::sicuro::cammina(&g, false, None)
            .flat_map(|x| x.file.iter().map(|n| x.cartella.join(n)).collect::<Vec<_>>())
            .map(|f| (f.clone(), fs::read(&f).unwrap(), fs::metadata(&f).unwrap().modified().unwrap()))
            .collect();
        let uguali = || {
            for (f, b, quando) in &prima {
                assert!(fs::read(f).unwrap() == *b, "{} e' cambiato", f.display());
                assert_eq!(fs::metadata(f).unwrap().modified().unwrap(), *quando, "la data di {}", f.display());
            }
        };
        let e = esamina(&g, &ferma).unwrap();
        assert_eq!(nomi(&e), ["caso.bin", "dati.pak", "sotto/testo.txt"]);
        assert!(e.vale_la_pena() && e.risparmio < e.byte && e.gia == 0, "{} di {}", e.risparmio, e.byte);
        let fatto = comprimi(&e, &ferma, &|a, b| visto.set((a, b))).unwrap();
        assert_eq!((fatto.file, fatto.non_riusciti.len(), fatto.fermato), (2, 0, false), "quello a caso non conviene");
        assert!(fatto.dopo < fatto.prima / 2, "{fatto:?}");
        assert_eq!(visto.get(), (e.byte, e.byte));
        assert!(sistema::compresso(&g.join("dati.pak")) && !sistema::compresso(&g.join("gioco.exe")) && !sistema::compresso(&g.join("motore.bin")));
        uguali();
        // la stima non e' lontana dal vero
        let vero = (fatto.prima - fatto.dopo) as f64;
        assert!((e.risparmio as f64 - vero).abs() < e.byte as f64 * 0.25, "stima {} vero {vero}", e.risparmio);
        // una seconda volta non c'e' piu' niente da fare
        let ancora = esamina(&g, &ferma).unwrap();
        assert_eq!((nomi(&ancora), ancora.gia, ancora.vale_la_pena()), (vec!["caso.bin".to_string()], 2, false));
        let tolto = decomprimi(&g, &ferma, &|_, _| {}).unwrap();
        assert_eq!((tolto.file, tolto.dopo), (2, fatto.prima));
        assert!(!sistema::compresso(&g.join("dati.pak")));
        uguali();
        assert_eq!(decomprimi(&g, &ferma, &|_, _| {}).unwrap(), Fatto::default());
    }

    #[test]
    fn l_analisi_di_tutti_i_giochi() {
        let p = Prova::nuova();
        let ferma = Ferma::nuovo();
        p.file_byte("Rende/dati.pak", &righe(20_000));
        p.file_byte("Fatto/dati.pak", &righe(20_000));
        let dll = p.file_byte("Fatto/motore.dll", &righe(20_000));
        p.file_byte("Caso/dati.bin", &a_caso(300_000));
        p.file("Diretto/dstorage.dll", "x");
        let c = |n: &str| p.d.join(n);
        comprimi(&esamina(&c("Fatto"), &ferma).unwrap(), &ferma, &|_, _| {}).unwrap();
        assert!(sistema::comprimi(&dll).unwrap(), "come fanno altri programmi");
        // uno grande che non si comprime, e accanto i piccoli compressi
        p.file_byte("Misto/grande.bin", &a_caso(1_200_000));
        p.file_byte("Misto/testi/a.txt", &righe(5000));
        comprimi(&Esame { file: vec![(c("Misto").join("testi/a.txt"), righe(5000).len() as u64)], cartella: c("Misto"), ..Esame::default() }, &ferma, &|_, _| {}).unwrap();
        // e due che non si comprimono mai, piu' lunghi di quello compresso
        p.file_byte("Misto/testi/a.dll", &a_caso(300_000));
        p.file_byte("Misto/testi/b.ogg", &a_caso(300_000));
        assert!(liberati(&c("Misto"), &ferma).unwrap() > 100_000);
        let visti = Cell::new(0);
        let v = analizza(&[c("Rende"), c("Fatto"), c("Rende"), c("Caso"), c("Diretto"), c("manca")], &ferma, &|n, _| visti.set(n));
        assert_eq!((v.len(), visti.get()), (5, 5), "la stessa cartella una volta sola");
        assert_eq!((liberati(&c("Fatto"), &ferma), liberati(&c("Rende"), &ferma)), (Some(v[1].1.liberati), Some(0)));
        let di = |n: &str| v.iter().find(|x| x.0 == c(n)).unwrap().1.clone();
        let (rende, fatto, caso) = (di("Rende"), di("Fatto"), di("Caso"));
        assert!(rende.conviene && rende.liberati == 0 && rende.risparmio > rende.peso / 3, "{rende:?}");
        assert!(!fatto.conviene && fatto.risparmio == 0 && fatto.liberati > fatto.peso / 3, "anche la libreria compressa da un altro: {fatto:?}");
        assert!(!caso.conviene && caso.liberati == 0 && caso.no.is_none(), "{caso:?}");
        assert!(di("Diretto").no.unwrap().contains("DirectStorage") && di("manca").no.is_some());
        ferma.ferma();
        assert!(analizza(&[c("Rende")], &ferma, &|_, _| {}).is_empty());
    }

    /// Sul computer vero, sola lettura e solo a mano: quanto rende ogni gioco. I nomi restano sullo schermo di chi prova.
    #[test]
    #[ignore = "legge i giochi veri di questo computer"]
    #[allow(clippy::print_stdout)]
    fn i_giochi_di_questo_computer() {
        let vero: std::sync::Arc<dyn crate::giochi::registro::Registro> = std::sync::Arc::new(crate::giochi::registro::Vero);
        ambiente::innesti::metti("giochi.registro", vero);
        let giochi = crate::giochi::trova().giochi;
        let gb = |b: u64| b as f64 / 1e9;
        for g in giochi.iter().filter(|g| !g.mista && g.cartella.is_dir()) {
            let inizio = std::time::Instant::now();
            for (_, a) in analizza(std::slice::from_ref(&g.cartella), &Ferma::nuovo(), &|_, _| {}) {
                println!("{}|{:.1}|{:.2}|{:.2}|{}|{}|{:.1}s", g.nome, gb(a.peso), gb(a.liberati), gb(a.risparmio), a.conviene, a.no.unwrap_or_default(), inizio.elapsed().as_secs_f64());
            }
        }
        ambiente::innesti::togli("giochi.registro");
    }

    #[test]
    fn i_casi_in_cui_non_si_fa() {
        let p = Prova::nuova();
        let ferma = Ferma::nuovo();
        let errore = |c: &Path| esamina(c, &ferma).unwrap_err().to_string();
        p.file_byte("G/dati.pak", &righe(5000));
        let g = p.d.join("G");
        assert!(errore(&p.d.join("non c'e'")).contains("non c'è"));
        assert!(errore(Path::new("C:\\")).contains("non si comprime"));
        assert!(errore(Path::new(r"\\server\giochi\G")).contains("NTFS"));
        p.ambiente("SystemRoot", Some(&p.d.display().to_string()));
        assert!(errore(&g).contains("non si comprime"));
        p.ambiente("SystemRoot", Some("C:\\Windows"));
        p.ambiente("OneDrive", Some(&p.d.display().to_string()));
        assert!(errore(&g).contains("OneDrive"));
        p.ambiente("OneDrive", None);
        // poco spazio libero: si dice prima di cominciare
        let e = esamina(&g, &ferma).unwrap();
        p.innesta("archivi.spazio_libero", 10u64);
        assert!(comprimi(&e, &ferma, &|_, _| {}).unwrap_err().to_string().contains("Servono"));
        p.togli_innesto("archivi.spazio_libero");
        // cambiato dopo l'esame: si lascia stare
        p.file_byte("G/dati.pak", &righe(6000));
        assert_eq!(comprimi(&e, &ferma, &|_, _| {}).unwrap().non_riusciti.len(), 1);
        p.file("G/bin/DStorage.dll", "x");
        assert!(errore(&g).contains("DirectStorage"));
        ferma.ferma();
        assert!(matches!(esamina(&g, &ferma), Err(Errore::Annullato)));
        let fermato = comprimi(&e, &ferma, &|_, _| {}).unwrap();
        assert!(fermato.fermato && fermato.file == 0);
    }

    /// Oltre i 259 caratteri Windows vuole il percorso scritto in un altro modo: compresso si', tolto anche.
    #[test]
    fn un_percorso_lunghissimo_si_comprime_e_si_toglie() {
        let p = Prova::nuova();
        let lungo = format!("G/{}/{}/{}/dati.pak", "a".repeat(90), "b".repeat(90), "c".repeat(90));
        let f = p.file_byte(&lungo, &righe(5000));
        assert!(f.as_os_str().len() > 280);
        let (g, ferma) = (p.d.join("G"), Ferma::nuovo());
        let fatto = comprimi(&esamina(&g, &ferma).unwrap(), &ferma, &|_, _| {}).unwrap();
        assert!(fatto.file == 1 && fatto.dopo < fatto.prima && sistema::compresso(&f), "{fatto:?}");
        assert_eq!(esamina(&g, &ferma).unwrap().gia, 1);
        assert_eq!(decomprimi(&g, &ferma, &|_, _| {}).unwrap().file, 1);
        assert!(!sistema::compresso(&f) && fs::read(&f).unwrap() == righe(5000));
    }

    /// Cosa si dice quando un file riletto non e' piu' quello di prima.
    #[test]
    fn un_file_che_non_torna_uguale() {
        let p = Prova::nuova();
        let f = p.file_byte("G/dati.pak", &righe(5000));
        let prima = impronta(&f, &|_| true).unwrap().unwrap();
        let era = segno(&f);
        // riletto diverso, ma tolta la compressione torna com'era
        assert!(non_torna(&f, &prima, era, Ok(Some(vec![1]))).unwrap_err().to_string().contains("riportato com'era e mi"));
        // non torna: lo si dice, e non si promette il contrario
        let detto = non_torna(&f, &[1], era, Ok(Some(vec![1]))).unwrap_err().to_string();
        assert!(detto.contains("rovinato") && detto.contains("non sono riuscito"), "{detto}");
        // tenuto aperto da un altro, o cambiato da un altro: non e' un guasto, si va avanti
        let occupato = || io::Error::from_raw_os_error(32);
        assert!(matches!(non_torna(&f, &prima, era, Err(occupato())), Ok(Dopo::ComEra(e)) if e.raw_os_error() == Some(32)));
        assert!(matches!(non_torna(&f, &prima, era.map(|s| (s.0 + 1, s.1)), Ok(None)), Ok(Dopo::ComEra(e)) if e.to_string().contains("altro programma")));
        // liberato e riletto, ma diverso: quello e' un guasto
        assert!(non_torna(&f, &[1], era, Err(occupato())).unwrap_err().to_string().contains("rovinato"));
        // ancora tenuto: non si dice che e' rimasto com'era, perche' nessuno l'ha guardato
        use std::os::windows::fs::OpenOptionsExt;
        let tenuto = File::options().read(true).share_mode(0).open(&f).unwrap();
        assert!(matches!(non_torna(&f, &prima, era, Err(occupato())), Ok(Dopo::NonVisto)));
        // lasciato dopo un momento: si aspetta e il confronto si fa
        let libera = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(tenuto);
        });
        assert_eq!(insisti(|| impronta(&f, &|_| true)).unwrap(), Some(prima));
        libera.join().unwrap();
        // «Ferma» durante la lettura di un file grande
        let grande = p.file_byte("G/grande.pak", &vec![7u8; 40 << 20]);
        assert!(impronta(&grande, &|letti| letti < 20 << 20).unwrap().is_none());
    }

    /// Su una COPIA di un gioco vero (`ORGANIZER_PROVA_GIOCO` = la cartella della copia, mai l'originale): ogni
    /// file ha la stessa impronta prima, dopo la compressione e dopo averla tolta.
    #[test]
    #[ignore = "comprime la cartella detta da ORGANIZER_PROVA_GIOCO"]
    #[allow(clippy::print_stdout)]
    fn su_una_copia_vera() {
        let cartella = PathBuf::from(crate::ambiente::variabile_piena("ORGANIZER_PROVA_GIOCO").unwrap());
        let impronte = || -> Vec<(PathBuf, Vec<u8>)> {
            let mut out: Vec<_> = crate::sicuro::cammina(&cartella, false, None)
                .flat_map(|p| p.file.iter().map(|n| p.cartella.join(n)).collect::<Vec<_>>())
                .map(|f| (f.clone(), impronta(&f, &|_| true).unwrap().unwrap()))
                .collect();
            out.sort();
            out
        };
        let occupa = |file: &[(PathBuf, Vec<u8>)]| file.iter().map(|(f, _)| sistema::su_disco(f).unwrap()).sum::<u64>();
        let ferma = Ferma::nuovo();
        let prima = impronte();
        let peso = occupa(&prima);
        let e = esamina(&cartella, &ferma).unwrap();
        println!("file {} | da comprimere {} ({} byte) | risparmio pensato {} | gia' {}", prima.len(), e.file.len(), e.byte, e.risparmio, e.gia);
        assert_eq!(e.gia, 0, "la copia deve essere com'e' l'originale, senza compressione");
        let fatto = comprimi(&e, &ferma, &|_, _| {}).unwrap();
        println!("compressi {} | prima {} dopo {} | non riusciti {} | non visti {}", fatto.file, fatto.prima, fatto.dopo, fatto.non_riusciti.len(), fatto.non_visti.len());
        let dopo = impronte();
        assert_eq!(prima, dopo, "compressi: gli stessi file con le stesse impronte");
        println!("sul disco: prima {peso}, compressi {}", occupa(&dopo));
        // una seconda volta non c'e' piu' niente da fare
        // una seconda volta restano solo quelli che compressi non occupano meno: Windows li lascia com'erano
        let ancora = esamina(&cartella, &ferma).unwrap();
        println!("seconda volta: da comprimere {} | gia' {} | non vale la pena {}", ancora.file.len(), ancora.gia, !ancora.vale_la_pena());
        assert_eq!(ancora.gia, fatto.file);
        assert!(ancora.file.iter().all(|(f, byte)| sistema::su_disco(f).unwrap() >= *byte) && !ancora.vale_la_pena());
        let tolto = decomprimi(&cartella, &ferma, &|_, _| {}).unwrap();
        let alla_fine = impronte();
        assert_eq!(prima, alla_fine, "tolta la compressione: gli stessi file con le stesse impronte");
        println!("tolta da {} file | sul disco alla fine {}", tolto.file, occupa(&alla_fine));
        assert_eq!((fatto.file, occupa(&alla_fine)), (tolto.file, peso));
    }

    #[test]
    fn un_file_tenuto_aperto_non_si_tocca() {
        let p = Prova::nuova();
        let f = p.file_byte("G/dati.pak", &righe(5000));
        let ferma = Ferma::nuovo();
        let e = esamina(&p.d.join("G"), &ferma).unwrap();
        let _aperto = File::options().read(true).write(true).open(&f).unwrap();
        let fatto = comprimi(&e, &ferma, &|_, _| {}).unwrap();
        assert_eq!((fatto.file, fatto.non_riusciti.len(), &fatto.non_riusciti[0].0), (0, 1, &f));
    }
}
