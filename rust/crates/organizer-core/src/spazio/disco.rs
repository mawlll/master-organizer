// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Disco intero: l'albero di TUTTE le cartelle di un disco (o di una cartella) con il loro peso,
//! letto con piu' fili insieme, piu' il peso per estensione, i file piu' grandi e la mappa a
//! blocchi annidata. Solo lettura: cancellare lo decide la finestra, file per file.
//!
//! Per non riempire la memoria su un disco con milioni di file, di ogni cartella si tengono come
//! voci solo i [`FILE_PER_CARTELLA`] file piu' grandi; gli altri diventano una voce sola
//! («N altri file») con il loro peso totale. I pesi delle cartelle contano sempre tutto.
//!
//! Non si entra in collegamenti e giunzioni (si conterebbe due volte lo stesso spazio, o si
//! girerebbe in tondo) e, fuori da Windows, nemmeno in un altro disco montato dentro la cartella
//! (`/proc`, `/sys`, chiavette sotto `/media`...).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::base::{Avanzamento, Ferma};

/// Nessun nodo (il padre della radice).
pub const NESSUNO: u32 = u32::MAX;
/// Estensione sconosciuta o voce che non e' un file.
pub const SENZA_ESTENSIONE: u32 = u32::MAX;
/// Quanti file per cartella restano voci a se'.
pub const FILE_PER_CARTELLA: usize = 24;
/// Quanti file piu' grandi si ricordano in tutto.
pub const GRANDI: usize = 1000;

/// Che cosa e' un nodo dell'albero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Cartella,
    File,
    /// I file piccoli di una cartella messi insieme (`file` = quanti sono).
    Altri,
    /// Lo spazio libero del disco (solo se si legge un disco intero).
    Libero,
    /// Lo spazio occupato che la lettura non vede (file di sistema, permessi, giornale del disco).
    Ignoto,
}

impl Tipo {
    /// True per le voci che non sono file ne' cartelle vere: non hanno un percorso proprio.
    pub fn sintetico(self) -> bool {
        matches!(self, Tipo::Altri | Tipo::Libero | Tipo::Ignoto)
    }
}

/// Una voce dell'albero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nodo {
    pub nome: String,
    pub padre: u32,
    pub tipo: Tipo,
    /// Byte di tutto quello che sta sotto (per un file: la sua dimensione).
    pub byte: u64,
    /// File contati sotto (un file: 1; «altri file»: quanti sono).
    pub file: u64,
    /// I figli, dal piu' pesante.
    pub figli: Vec<u32>,
    /// Indice in [`Albero::estensioni`], o [`SENZA_ESTENSIONE`].
    pub estensione: u32,
    /// Mandato al Cestino o cancellato da qui: non si mostra piu'.
    pub tolto: bool,
    /// Solo per «altri file»: (estensione, byte, file) di quelli messi insieme.
    pub resto: Vec<(u32, u64, u64)>,
}

/// Il peso di un'estensione su tutto l'albero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estensione {
    /// Minuscola, senza punto; vuota per i file senza estensione.
    pub nome: String,
    pub byte: u64,
    pub file: u64,
}

/// Il risultato di [`scansiona`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Albero {
    pub radice: PathBuf,
    /// `nodi[0]` e' la radice; un figlio ha sempre un indice piu' alto del padre.
    pub nodi: Vec<Nodo>,
    /// Dalla piu' pesante.
    pub estensioni: Vec<Estensione>,
    /// (byte, percorso), dal piu' grande.
    pub grandi: Vec<(u64, PathBuf)>,
    /// Cartelle che non si sono potute leggere (permessi).
    pub illeggibili: usize,
    /// Altri dischi montati dentro la cartella, saltati (al massimo 50).
    pub altri_dischi: Vec<PathBuf>,
    /// Fermato a meta': i pesi contano solo quello letto.
    pub fermato: bool,
}

impl Albero {
    pub fn nodo(&self, i: u32) -> Option<&Nodo> {
        self.nodi.get(i as usize)
    }

    /// Il percorso vero del nodo `i` (per «altri file»: la loro cartella).
    pub fn percorso(&self, i: u32) -> PathBuf {
        let mut nomi = Vec::new();
        let mut j = i;
        while j != 0 && j != NESSUNO {
            let Some(n) = self.nodo(j) else { break };
            if !n.tipo.sintetico() {
                nomi.push(n.nome.as_str());
            }
            j = n.padre;
        }
        let mut p = self.radice.clone();
        for n in nomi.iter().rev() {
            p.push(n);
        }
        p
    }

    /// I figli ancora presenti di `i`, dal piu' pesante.
    pub fn figli(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        self.nodo(i).into_iter().flat_map(|n| n.figli.iter().copied()).filter(|&c| self.nodo(c).is_some_and(|n| !n.tolto))
    }

    /// La catena dalla radice a `i` compresa.
    pub fn catena(&self, i: u32) -> Vec<u32> {
        let mut c = Vec::new();
        let mut j = i;
        while j != NESSUNO {
            c.push(j);
            j = self.nodo(j).map_or(NESSUNO, |n| n.padre);
        }
        c.reverse();
        c
    }

    /// Il nodo che corrisponde a `p` (stessa radice), se c'e'.
    pub fn trova(&self, p: &Path) -> Option<u32> {
        let rel = p.strip_prefix(&self.radice).ok()?;
        let mut j = 0u32;
        for parte in rel.components() {
            let nome = parte.as_os_str().to_string_lossy();
            j = self.figli(j).find(|&c| self.nodo(c).is_some_and(|n| !n.tipo.sintetico() && n.nome == nome))?;
        }
        Some(j)
    }

    /// Toglie dall'albero il nodo `i` (andato al Cestino): i pesi sopra scendono, e quelli delle
    /// estensioni dei file che conteneva. La radice non si toglie.
    pub fn togli(&mut self, i: u32) {
        if i == 0 || self.nodo(i).is_none_or(|n| n.tolto) {
            return;
        }
        // le estensioni dei file sotto
        let mut pila = vec![i];
        while let Some(j) = pila.pop() {
            let Some(n) = self.nodi.get(j as usize) else { continue };
            if n.tolto {
                continue;
            }
            if let Some(e) = self.estensioni.get_mut(n.estensione as usize) {
                e.byte = e.byte.saturating_sub(n.byte);
                e.file = e.file.saturating_sub(n.file);
            }
            for &(id, byte, file) in &n.resto {
                if let Some(e) = self.estensioni.get_mut(id as usize) {
                    e.byte = e.byte.saturating_sub(byte);
                    e.file = e.file.saturating_sub(file);
                }
            }
            pila.extend(n.figli.iter().copied());
        }
        let (byte, file, padre) = {
            let n = &mut self.nodi[i as usize];
            n.tolto = true;
            (n.byte, n.file, n.padre)
        };
        let via = self.percorso(i);
        self.grandi.retain(|(_, p)| !p.starts_with(&via));
        if let Some(p) = self.nodi.get_mut(padre as usize) {
            p.figli.retain(|&c| c != i);
        }
        let mut j = padre;
        while let Some(n) = self.nodi.get_mut(j as usize) {
            n.byte = n.byte.saturating_sub(byte);
            n.file = n.file.saturating_sub(file);
            j = n.padre;
        }
    }
}

/// L'estensione di un nome come la conta il rapporto: minuscola, senza punto, al massimo 16
/// caratteri (una «estensione» piu' lunga e' parte del nome). `.bashrc` non ne ha.
pub fn estensione_di(nome: &str) -> String {
    match nome.rfind('.') {
        Some(i) if i > 0 && i + 1 < nome.len() && nome.len() - i - 1 <= 16 => nome[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// Lo stato condiviso dai fili: la coda delle cartelle da leggere e l'albero che cresce.
struct Comune {
    /// cartella, il suo nodo, il suo numero per chi legge (vedi [`Voce::numero`])
    coda: Vec<(PathBuf, u32, u64)>,
    attivi: usize,
    nodi: Vec<Nodo>,
    nomi_est: HashMap<String, u32>,
    illeggibili: usize,
    altri_dischi: Vec<PathBuf>,
}

/// Quello che un filo raccoglie per conto suo e consegna alla fine.
#[derive(Default)]
struct Raccolto {
    estensioni: HashMap<u32, (u64, u64)>,
    grandi: Vec<(u64, PathBuf)>,
}

/// Una voce letta da una cartella.
pub(crate) struct Voce {
    pub nome: String,
    pub byte: u64,
    pub cartella: bool,
    /// Come chi legge riconosce la sottocartella; il giro normale usa il percorso e lascia 0.
    pub numero: u64,
}

/// Quello che c'e' in una cartella: (voci, sottocartelle su un altro disco, letta?).
pub(crate) type Contenuto = (Vec<Voce>, Vec<PathBuf>, bool);

/// Il disco di un percorso (solo fuori da Windows: le lettere di Windows sono gia' dischi diversi).
#[cfg(unix)]
fn disco_di(m: &std::fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(m.dev())
}

#[cfg(not(unix))]
fn disco_di(_: &std::fs::Metadata) -> Option<u64> {
    None
}

/// I file gia' contati con piu' nomi (collegamenti fisici): (disco, numero del file).
pub(crate) type Visti = Mutex<std::collections::HashSet<(u64, u64)>>;

/// Il segno di un file con piu' nomi: la prima volta `true`, le altre `false`.
fn primo_nome(visti: &Visti, segno: (u64, u64)) -> bool {
    visti.lock().map_or(true, |mut v| v.insert(segno))
}

/// Quanto occupa il file sul disco (a cluster, ridotto se compresso o sparso), non quanto e' lungo;
/// `None` se e' un secondo nome dello stesso file (si conta una volta sola).
#[cfg(unix)]
pub(crate) fn su_disco(_: &Path, m: &std::fs::Metadata, visti: &Visti, fisica: bool) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    if m.nlink() > 1 && !primo_nome(visti, (m.dev(), m.ino())) {
        return None;
    }
    Some(if fisica { m.blocks().saturating_mul(512) } else { m.len() })
}

#[cfg(windows)]
pub(crate) fn su_disco(percorso: &Path, m: &std::fs::Metadata, visti: &Visti, fisica: bool) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx, OPEN_EXISTING,
    };
    // un file vuoto non occupa niente: niente apertura
    if m.len() == 0 {
        return Some(0);
    }
    let a_cluster = if fisica { m.len().div_ceil(4096) * 4096 } else { m.len() }; // se non si riesce a chiedere al sistema
    let largo: Vec<u16> = percorso.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: stringa terminata da zero; si chiede solo il permesso di leggere gli attributi
    let h = unsafe {
        CreateFileW(
            largo.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Some(a_cluster);
    }
    // SAFETY: strutture di sola lettura riempite dal sistema, dimensioni passate giuste; maniglia chiusa sotto
    let (spazio, nomi, segno) = unsafe {
        let mut st: FILE_STANDARD_INFO = std::mem::zeroed();
        let ok = GetFileInformationByHandleEx(
            h,
            FileStandardInfo,
            std::ptr::addr_of_mut!(st).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        );
        let mut segno = None;
        if ok != 0 && st.NumberOfLinks > 1 {
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(h, &mut info) != 0 {
                segno = Some((
                    u64::from(info.dwVolumeSerialNumber),
                    (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
                ));
            }
        }
        CloseHandle(h);
        (if ok != 0 { Some(st.AllocationSize.max(0) as u64) } else { None }, ok != 0 && st.NumberOfLinks > 1, segno)
    };
    if nomi && segno.is_some_and(|s| !primo_nome(visti, s)) {
        return None;
    }
    Some(if fisica { spazio.unwrap_or(a_cluster) } else { m.len() })
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn su_disco(_: &Path, m: &std::fs::Metadata, _: &Visti, _: bool) -> Option<u64> {
    Some(m.len())
}

/// Legge una cartella dal sistema.
fn leggi(cartella: &Path, intera: bool, disco: Option<u64>, visti: &Visti, fisica: bool) -> Contenuto {
    let Ok(lettura) = std::fs::read_dir(cartella) else { return (Vec::new(), Vec::new(), false) };
    let mut voci = Vec::new();
    let mut altrove = Vec::new();
    for v in lettura {
        let Ok(v) = v else { continue };
        let Ok(tipo) = v.file_type() else { continue };
        if tipo.is_symlink() {
            continue; // collegamenti e giunzioni: lo spazio sta altrove
        }
        let nome = v.file_name().to_string_lossy().into_owned();
        // su Windows i dati di DirEntry arrivano gia' con la lettura della cartella
        let Ok(m) = v.metadata() else { continue };
        if tipo.is_dir() {
            if intera && crate::sicuro::gia_dalla_radice(&v.path()) {
                continue; // il Mac la mostra due volte
            }
            if disco.is_some() && disco_di(&m) != disco {
                altrove.push(v.path());
                continue;
            }
            voci.push(Voce { nome, byte: 0, cartella: true, numero: 0 });
        } else if tipo.is_file() {
            let Some(byte) = su_disco(&v.path(), &m, visti, fisica) else { continue };
            voci.push(Voce { nome, byte, cartella: false, numero: 0 });
        }
    }
    (voci, altrove, true)
}

/// Legge tutta la cartella `radice` (anche un disco intero: `C:\`, `/`). `avanzamento(file, 0)`
/// circa dieci volte al secondo.
pub fn scansiona(radice: &Path, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Albero {
    scansiona_con(radice, ferma, avanzamento, crate::innesto!("spazio.fisica", bool).unwrap_or(true))
}

/// Come [`scansiona`]; con `fisica` falso conta la lunghezza dei file e non lo spazio che
/// occupano sul disco (le prove usano questo: i pesi tornano a numeri tondi).
pub fn scansiona_con(radice: &Path, ferma: Option<&Ferma>, avanzamento: Avanzamento, fisica: bool) -> Albero {
    let radice = crate::sicuro::assoluto(radice);
    let disco = std::fs::metadata(&radice).ok().and_then(|m| disco_di(&m));
    let visti: Visti = Mutex::new(std::collections::HashSet::new());
    let intera = radice == Path::new("/");
    costruisci(radice, 0, ferma, avanzamento, &|cartella, _| leggi(cartella, intera, disco, &visti, fisica))
}

/// L'albero di `radice`, con quello che `leggi(cartella, numero)` dice di ogni cartella; `numero` e'
/// quello della radice.
pub(crate) fn costruisci(
    radice: PathBuf,
    numero: u64,
    ferma: Option<&Ferma>,
    avanzamento: Avanzamento,
    leggi: &(dyn Fn(&Path, u64) -> Contenuto + Sync),
) -> Albero {
    let nome_radice = radice.display().to_string();
    let comune = Mutex::new(Comune {
        coda: vec![(radice.clone(), 0, numero)],
        attivi: 0,
        nodi: vec![Nodo {
            nome: nome_radice,
            padre: NESSUNO,
            tipo: Tipo::Cartella,
            byte: 0,
            file: 0,
            figli: Vec::new(),
            estensione: SENZA_ESTENSIONE,
            tolto: false,
                    resto: Vec::new(),
        }],
        nomi_est: HashMap::new(),
        illeggibili: 0,
        altri_dischi: Vec::new(),
    });
    let sveglia = Condvar::new();
    let contati = AtomicUsize::new(0);
    let finiti = AtomicUsize::new(0);
    let fili = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    let fermato = || ferma.is_some_and(Ferma::richiesto);

    let lavora = || -> Raccolto {
        let mut r = Raccolto::default();
        let mut cache_est: HashMap<String, u32> = HashMap::new();
        // sotto questo peso un file non entra piu' fra i grandi
        let mut soglia = 0u64;
        loop {
            let (cartella, indice, numero) = {
                let Ok(mut c) = comune.lock() else { return r };
                loop {
                    if fermato() {
                        c.coda.clear();
                    }
                    if let Some(lavoro) = c.coda.pop() {
                        c.attivi += 1;
                        break lavoro;
                    }
                    if c.attivi == 0 {
                        sveglia.notify_all();
                        return r;
                    }
                    let Ok(c2) = sveglia.wait_timeout(c, Duration::from_millis(200)) else { return r };
                    c = c2.0;
                }
            };
            let (voci, altrove, letta) = leggi(&cartella, numero);
            // i file: i piu' grandi restano voci, gli altri insieme
            let mut file: Vec<&Voce> = voci.iter().filter(|v| !v.cartella).collect();
            file.sort_by_key(|v| std::cmp::Reverse(v.byte));
            let (tenuti, resto) = file.split_at(file.len().min(FILE_PER_CARTELLA));
            let resto_byte: u64 = resto.iter().map(|v| v.byte).sum();
            let resto_n = resto.len() as u64;
            contati.fetch_add(file.len(), Ordering::Relaxed);
            // estensioni (anche dei file messi insieme) e file grandi
            let mut est_tenuti = Vec::with_capacity(tenuti.len());
            let mut nuove: Vec<String> = Vec::new();
            for (k, v) in file.iter().enumerate() {
                let e = estensione_di(&v.nome);
                let id = cache_est.get(&e).copied();
                if id.is_none() && !nuove.contains(&e) {
                    nuove.push(e.clone());
                }
                if k < tenuti.len() {
                    est_tenuti.push(e);
                }
                if v.byte >= soglia {
                    r.grandi.push((v.byte, cartella.join(&v.nome)));
                }
            }
            if r.grandi.len() > GRANDI * 4 {
                crate::analisi::tieni_grandi(&mut r.grandi, GRANDI);
                soglia = r.grandi.last().map_or(0, |g| g.0);
            }
            let sottocartelle: Vec<(String, u64)> = voci.iter().filter(|v| v.cartella).map(|v| (v.nome.clone(), v.numero)).collect();
            let Ok(mut c) = comune.lock() else { return r };
            for e in nuove {
                let n = c.nomi_est.len() as u32;
                let id = *c.nomi_est.entry(e.clone()).or_insert(n);
                cache_est.insert(e, id);
            }
            for v in &file {
                let id = cache_est.get(&estensione_di(&v.nome)).copied().unwrap_or(SENZA_ESTENSIONE);
                let voce = r.estensioni.entry(id).or_default();
                voce.0 += v.byte;
                voce.1 += 1;
            }
            if !letta {
                c.illeggibili += 1;
            }
            for a in altrove {
                if c.altri_dischi.len() < 50 {
                    c.altri_dischi.push(a);
                }
            }
            let mut nuovi_figli = Vec::new();
            for (v, e) in tenuti.iter().zip(&est_tenuti) {
                let i = c.nodi.len() as u32;
                let estensione = cache_est.get(e).copied().unwrap_or(SENZA_ESTENSIONE);
                c.nodi.push(Nodo {
                    nome: v.nome.clone(),
                    padre: indice,
                    tipo: Tipo::File,
                    byte: v.byte,
                    file: 1,
                    figli: Vec::new(),
                    estensione,
                    tolto: false,
                    resto: Vec::new(),
                });
                nuovi_figli.push(i);
            }
            if resto_n > 0 {
                let i = c.nodi.len() as u32;
                c.nodi.push(Nodo {
                    nome: String::new(),
                    padre: indice,
                    tipo: Tipo::Altri,
                    byte: resto_byte,
                    file: resto_n,
                    figli: Vec::new(),
                    estensione: SENZA_ESTENSIONE,
                    tolto: false,
                    resto: {
                        let mut somme: BTreeMap<u32, (u64, u64)> = BTreeMap::new();
                        for v in resto {
                            let id = cache_est.get(&estensione_di(&v.nome)).copied().unwrap_or(SENZA_ESTENSIONE);
                            let x = somme.entry(id).or_default();
                            x.0 += v.byte;
                            x.1 += 1;
                        }
                        somme.into_iter().map(|(id, (b, n))| (id, b, n)).collect()
                    },
                });
                nuovi_figli.push(i);
            }
            for (nome, numero) in sottocartelle {
                let i = c.nodi.len() as u32;
                let percorso = cartella.join(&nome);
                c.nodi.push(Nodo {
                    nome,
                    padre: indice,
                    tipo: Tipo::Cartella,
                    byte: 0,
                    file: 0,
                    figli: Vec::new(),
                    estensione: SENZA_ESTENSIONE,
                    tolto: false,
                    resto: Vec::new(),
                });
                nuovi_figli.push(i);
                c.coda.push((percorso, i, numero));
            }
            if let Some(n) = c.nodi.get_mut(indice as usize) {
                n.figli = nuovi_figli;
            }
            c.attivi -= 1;
            drop(c);
            sveglia.notify_all();
        }
    };

    let raccolti: Vec<Raccolto> = std::thread::scope(|s| {
        let maniglie: Vec<_> = (0..fili)
            .map(|_| {
                s.spawn(|| {
                    let r = lavora();
                    finiti.fetch_add(1, Ordering::Relaxed);
                    r
                })
            })
            .collect();
        while finiti.load(Ordering::Relaxed) < fili {
            if let Some(a) = avanzamento {
                a(contati.load(Ordering::Relaxed), 0);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        maniglie.into_iter().filter_map(|m| m.join().ok()).collect()
    });
    if let Some(a) = avanzamento {
        a(contati.load(Ordering::Relaxed), 0);
    }

    let c = comune.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut nodi = c.nodi;
    // i pesi salgono dal fondo: i figli hanno sempre un indice piu' alto del padre
    for i in (1..nodi.len()).rev() {
        let (byte, file, padre) = (nodi[i].byte, nodi[i].file, nodi[i].padre);
        if let Some(p) = nodi.get_mut(padre as usize) {
            p.byte += byte;
            p.file += file;
        }
    }
    // un disco intero: lo spazio libero e quello occupato che non si vede, come blocchi in piu'
    let disco_intero = if fermato() { None } else { unita().into_iter().find(|u| stessa_unita(&radice, &u.percorso)) };
    if let Some(u) = disco_intero {
        let letto = nodi.first().map_or(0, |n| n.byte);
        let ignoto = u.totale.saturating_sub(u.libero).saturating_sub(letto);
        for (tipo, byte) in [(Tipo::Libero, u.libero), (Tipo::Ignoto, ignoto)] {
            if byte == 0 {
                continue;
            }
            let i = nodi.len() as u32;
            nodi.push(Nodo {
                nome: String::new(),
                padre: 0,
                tipo,
                byte,
                file: 0,
                figli: Vec::new(),
                estensione: SENZA_ESTENSIONE,
                tolto: false,
                resto: Vec::new(),
            });
            if let Some(r) = nodi.first_mut() {
                r.figli.push(i);
            }
        }
    }
    let pesi: Vec<u64> = nodi.iter().map(|n| n.byte).collect();
    for n in &mut nodi {
        n.figli.sort_by_key(|&f| std::cmp::Reverse(pesi.get(f as usize).copied().unwrap_or(0)));
    }
    // estensioni: dalla piu' pesante, e i nodi puntano al nuovo ordine
    let mut somma: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut grandi = Vec::new();
    for r in raccolti {
        for (id, (b, n)) in r.estensioni {
            let v = somma.entry(id).or_default();
            v.0 += b;
            v.1 += n;
        }
        grandi.extend(r.grandi);
    }
    crate::analisi::tieni_grandi(&mut grandi, GRANDI);
    let mut nomi: Vec<(String, u32)> = c.nomi_est.into_iter().collect();
    nomi.sort_by_key(|(_, id)| *id);
    let mut estensioni: Vec<(u32, Estensione)> = nomi
        .into_iter()
        .map(|(nome, id)| {
            let (byte, file) = somma.get(&id).copied().unwrap_or_default();
            (id, Estensione { nome, byte, file })
        })
        .filter(|(_, e)| e.file > 0)
        .collect();
    estensioni.sort_by(|a, b| b.1.byte.cmp(&a.1.byte).then_with(|| a.1.nome.cmp(&b.1.nome)));
    let nuovo: HashMap<u32, u32> = estensioni.iter().enumerate().map(|(k, (id, _))| (*id, k as u32)).collect();
    for n in &mut nodi {
        n.estensione = nuovo.get(&n.estensione).copied().unwrap_or(SENZA_ESTENSIONE);
        for r in &mut n.resto {
            r.0 = nuovo.get(&r.0).copied().unwrap_or(SENZA_ESTENSIONE);
        }
    }
    Albero {
        radice,
        nodi,
        estensioni: estensioni.into_iter().map(|(_, e)| e).collect(),
        grandi,
        illeggibili: c.illeggibili,
        altri_dischi: c.altri_dischi,
        fermato: fermato(),
    }
}

/// True se `radice` e' proprio la radice del disco `unita` (senza badare a maiuscole su Windows).
fn stessa_unita(radice: &Path, unita: &Path) -> bool {
    let pulisci = |p: &Path| -> String {
        let s = p.display().to_string();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches(['\\', '/']).to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    pulisci(radice) == pulisci(unita)
}

// --- mappa a blocchi annidata ---------------------------------------------------------------

/// Un blocco della mappa: posizione, misure, il nodo e quanto e' in fondo (0 = figli diretti).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blocco {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub nodo: u32,
    pub fondo: u8,
    /// True se dentro ci sono altri blocchi (cartella abbastanza grande da aprirsi).
    pub aperto: bool,
    /// La superficie a cuscino (come WinDirStat): ogni cartella annidata aggiunge una cresta,
    /// `[a, b, c, d]` di `z = a*x^2 + b*y^2 + c*x + d*y`.
    pub cuscino: [f32; 4],
}

/// Altezza della prima cresta, e quanto scende a ogni livello (i valori di WinDirStat).
const CRESTA: f64 = 0.38;
const SCALA_CRESTA: f64 = 0.91;

/// Aggiunge a `s` la cresta di un rettangolo alto `h` (la formula di WinDirStat).
fn aggiungi_cresta(s: &mut [f64; 4], x: f64, y: f64, w: f64, h: f64, alt: f64) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let wf = 4.0 * alt / w;
    s[2] += wf * (2.0 * x + w);
    s[0] -= wf;
    let hf = 4.0 * alt / h;
    s[3] += hf * (2.0 * y + h);
    s[1] -= hf;
}

/// La mappa del nodo `da` in `larghezza` x `altezza`: ogni cartella abbastanza grande (lati di
/// almeno `minimo`) si apre nei suoi figli, prima le piu' grandi, fino a `tetto` blocchi.
pub fn mappa(albero: &Albero, da: u32, larghezza: f64, altezza: f64, minimo: f64, tetto: usize) -> Vec<Blocco> {
    let mut out: Vec<Blocco> = Vec::new();
    let mut coda = std::collections::VecDeque::new();
    coda.push_back((da, 0.0f64, 0.0f64, larghezza, altezza, 0u8, [0.0f64; 4], CRESTA));
    while let Some((nodo, x, y, w, h, fondo, superficie, alt)) = coda.pop_front() {
        let figli: Vec<u32> = albero.figli(nodo).filter(|&c| albero.nodo(c).is_some_and(|n| n.byte > 0)).collect();
        let pesi: Vec<f64> = figli.iter().map(|&c| albero.nodo(c).map_or(0.0, |n| n.byte as f64)).collect();
        let alt_figli = alt * SCALA_CRESTA;
        for r in super::treemap(&pesi, w, h) {
            let Some(&c) = figli.get(r.indice) else { continue };
            let cartella = albero.nodo(c).is_some_and(|n| n.tipo == Tipo::Cartella);
            let apri = cartella && r.w >= minimo && r.h >= minimo && out.len() + coda.len() < tetto && fondo < 60;
            let (bx, by) = (x + r.x, y + r.y);
            let mut s = superficie;
            aggiungi_cresta(&mut s, bx, by, r.w, r.h, alt_figli);
            out.push(Blocco {
                x: bx,
                y: by,
                w: r.w,
                h: r.h,
                nodo: c,
                fondo,
                aperto: apri,
                cuscino: [s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32],
            });
            if apri {
                coda.push_back((c, bx, by, r.w, r.h, fondo + 1, s, alt_figli));
            }
        }
    }
    out
}

/// Luminosita' del cuscino e luce ambiente (i valori di WinDirStat); la luce arriva da sopra a sinistra.
const LUMINOSITA: f64 = 0.88;
const AMBIENTE: f64 = 0.13;

/// Il colore di un pixel `(x, y)` (centro del pixel) di un cuscino, dato il colore di base gia'
/// reso brillante con [`rendi_brillante`].
pub fn ombreggia(base: [u8; 3], s: [f32; 4], x: f64, y: f64) -> [u8; 3] {
    const L: [f64; 3] = [-1.0, -1.0, 10.0];
    let norma = (L[0] * L[0] + L[1] * L[1] + L[2] * L[2]).sqrt();
    let (lx, ly, lz) = (L[0] / norma, L[1] / norma, L[2] / norma);
    let (px, py) = (x + 0.5, y + 0.5);
    let nx = -(2.0 * f64::from(s[0]) * px + f64::from(s[2]));
    let ny = -(2.0 * f64::from(s[1]) * py + f64::from(s[3]));
    let cos = ((nx * lx + ny * ly + lz) / (nx * nx + ny * ny + 1.0).sqrt()).min(1.0);
    let luce = (cos * (1.0 - AMBIENTE)).max(0.0) + AMBIENTE;
    let k = LUMINOSITA / 0.6 * luce;
    normalizza([f64::from(base[0]) * k, f64::from(base[1]) * k, f64::from(base[2]) * k])
}

/// Se un canale supera 255 l'eccesso passa agli altri due (come `NormalizeColor` di WinDirStat).
fn normalizza(mut c: [f64; 3]) -> [u8; 3] {
    let mut eccesso = 0.0;
    for v in &mut c {
        if *v > 255.0 {
            eccesso += *v - 255.0;
            *v = 255.0;
        }
    }
    if eccesso > 0.0 {
        let liberi: Vec<usize> = (0..3).filter(|&i| c[i] < 255.0).collect();
        if liberi.is_empty() {
            return [255, 255, 255];
        }
        let quota = eccesso / 3.0;
        for i in liberi {
            c[i] = (c[i] + quota).min(255.0);
        }
    }
    [c[0] as u8, c[1] as u8, c[2] as u8]
}

/// Porta un colore alla luminosita' media 0,6 (come `MakeBrightColor`), poi lo ricontrolla.
pub fn rendi_brillante(c: [u8; 3]) -> [u8; 3] {
    let media = (f64::from(c[0]) + f64::from(c[1]) + f64::from(c[2])) / 3.0 / 255.0;
    if media <= 0.0 {
        return [153, 153, 153];
    }
    let k = 0.6 / media;
    normalizza([f64::from(c[0]) * k, f64::from(c[1]) * k, f64::from(c[2]) * k])
}

/// Il blocco piu' in fondo che contiene il punto (x, y).
pub fn blocco_in(blocchi: &[Blocco], x: f64, y: f64) -> Option<&Blocco> {
    blocchi.iter().filter(|b| x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h).max_by_key(|b| b.fondo)
}

// --- dischi ------------------------------------------------------------------------------------

/// Un disco del computer: dove comincia, quanto e' grande e quanto e' libero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unita {
    pub percorso: PathBuf,
    pub totale: u64,
    pub libero: u64,
}

/// I dischi da mostrare: le lettere su Windows; `/`, `/Volumes/*` sul Mac; `/`, `/home`,
/// `/media/*/*`, `/run/media/*/*` e `/mnt/*` su Linux (uno per disco vero).
pub fn unita() -> Vec<Unita> {
    if let Some(finte) = crate::innesto!("spazio.unita", Vec<Unita>) {
        return finte;
    }
    unita_vere()
}

#[cfg(windows)]
fn unita_vere() -> Vec<Unita> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
    // SAFETY: nessun argomento
    let maschera = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for k in 0..26u32 {
        if maschera & (1 << k) == 0 {
            continue;
        }
        let lettera = char::from(b'A' + k as u8);
        let percorso = PathBuf::from(format!("{lettera}:\\"));
        let largo: Vec<u16> = percorso.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (mut libero, mut totale) = (0u64, 0u64);
        // SAFETY: stringa terminata da zero; i puntatori indicano variabili nostre, il terzo e' nullo
        let ok = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut libero, &mut totale, std::ptr::null_mut()) };
        // un lettore vuoto (DVD, schede) risponde di no: si salta
        if ok != 0 && totale > 0 {
            out.push(Unita { percorso, totale, libero });
        }
    }
    out
}

#[cfg(unix)]
fn unita_vere() -> Vec<Unita> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let mut candidati: Vec<PathBuf> = vec![PathBuf::from("/")];
    let figli = |p: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> =
            std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    };
    if cfg!(target_os = "macos") {
        candidati.extend(figli("/Volumes"));
    } else {
        candidati.push(PathBuf::from("/home"));
        for base in ["/media", "/run/media"] {
            for utente in figli(base) {
                candidati.extend(figli(&utente.display().to_string()));
            }
        }
        candidati.extend(figli("/mnt"));
    }
    let mut visti = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in candidati {
        // un collegamento (/Volumes/Macintosh HD) porta a un disco gia' in elenco
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if !m.is_dir() || !visti.insert(m.dev()) {
            continue;
        }
        let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { continue };
        // SAFETY: statvfs scrive solo nella struttura che gli passiamo
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
            continue;
        }
        #[allow(clippy::unnecessary_cast)] // i tipi cambiano da un sistema all'altro
        let (totale, libero) =
            ((s.f_blocks as u64).saturating_mul(s.f_frsize as u64), (s.f_bavail as u64).saturating_mul(s.f_frsize as u64));
        if totale > 0 {
            out.push(Unita { percorso: p, totale, libero });
        }
    }
    out
}

#[cfg(not(any(windows, unix)))]
fn unita_vere() -> Vec<Unita> {
    Vec::new()
}

/// True per le cartelle che non si mandano al Cestino da qui nemmeno se lo si chiede: la radice di
/// un disco, la cartella di Windows e dei programmi, la cartella utente intera, quelle del sistema
/// su Linux e Mac. Un errore qui costerebbe il computer, non un file.
pub fn intoccabile(p: &Path) -> bool {
    let p = crate::sicuro::assoluto(p);
    if p.parent().is_none() {
        return true; // C:\ o /
    }
    let pulito = |s: &str| s.trim_end_matches(['\\', '/']).to_lowercase();
    let testo = pulito(&p.display().to_string());
    let mut vietate: Vec<String> = Vec::new();
    for v in ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "USERPROFILE", "HOME"] {
        if let Some(x) = crate::ambiente::variabile_piena(v) {
            vietate.push(pulito(&x));
        }
    }
    if cfg!(windows) {
        if let Some(sistema) = crate::ambiente::variabile_piena("SystemDrive") {
            let d = pulito(&sistema);
            for c in ["windows", "program files", "program files (x86)", "programdata", "users", "recovery", "boot"] {
                vietate.push(format!("{d}\\{c}"));
            }
        }
    } else {
        for c in [
            "/bin", "/boot", "/dev", "/etc", "/home", "/lib", "/lib32", "/lib64", "/opt", "/proc", "/root", "/run",
            "/sbin", "/srv", "/sys", "/usr", "/var", "/applications", "/library", "/system", "/users", "/private",
            "/volumes",
        ] {
            vietate.push(c.to_string());
        }
    }
    vietate.contains(&testo)
}

/// True per quello che sta DENTRO le cartelle del sistema (Windows, Programmi, /usr, /etc...):
/// lì «Elimina per sempre» non si fa da qui, nemmeno su un file solo.
pub fn dentro_sistema(p: &Path) -> bool {
    const BARRA: char = '\\';
    let p = crate::sicuro::assoluto(p);
    let uniforme = |s: &str| s.replace('/', "\\").trim_end_matches(BARRA).to_lowercase();
    let testo = uniforme(&p.display().to_string());
    let mut radici: Vec<String> = Vec::new();
    if cfg!(windows) {
        for v in ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(x) = crate::ambiente::variabile_piena(v) {
                radici.push(uniforme(&x));
            }
        }
        if let Some(d) = crate::ambiente::variabile_piena("SystemDrive") {
            let d = uniforme(&d);
            radici.extend(["windows", "program files", "program files (x86)", "recovery", "boot"].iter().map(|c| format!("{d}{BARRA}{c}")));
        }
    } else {
        radici.extend(
            ["/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/sbin", "/sys", "/usr", "/system", "/library", "/private/etc", "/private/var/db"]
                .iter()
                .map(|c| uniforme(c)),
        );
    }
    radici.iter().any(|r| !r.is_empty() && (testo == *r || testo.starts_with(&format!("{r}{BARRA}"))))
}

#[cfg(test)]
#[path = "prove_disco.rs"]
mod prove;
