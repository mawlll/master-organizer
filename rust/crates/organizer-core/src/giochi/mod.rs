// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi installati, dai programmi dei negozi (Steam, Epic, GOG, Ubisoft, Battle.net, EA, Riot,
//! Rockstar, Xbox, Heroic). Si legge quello che i negozi scrivono sul computer: niente rete, niente
//! account, nessuna modifica. Avviare, verificare e disinstallare lo fa sempre il negozio, aperto col suo
//! indirizzo. Quelli senza un negozio li aggiunge l'utente ([`a_mano`]). Nella cartella di un gioco finiscono solo
//! OptiScaler ([`upscaler`]) e il file che gli fa mandare i dati della partita (`partita`), se li si chiede.

pub mod a_mano;
pub mod adesso;
pub mod analizzati;
pub mod anticheat;
mod battlenet;
mod client;
pub mod compressi;
pub mod finale;
pub mod comprimi;
pub mod gratis;
#[cfg(feature = "remoto")]
pub mod guida;
mod negozi;
pub mod negozio;
pub mod obiettivi;
pub mod online;
#[cfg(feature = "remoto")]
pub mod partita;
pub mod prestazioni;
pub mod registro;
pub mod riepilogo;
pub mod riscatto;
pub mod schermi;
#[cfg(feature = "remoto")]
pub mod schermate;
pub mod scskiller;
pub mod stato_pc;
pub mod storico;
mod steam;
pub mod temi;
pub mod tempo;
pub mod upscaler;
mod vdf;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::base::{Errore, Esito, Ferma};
use crate::{ambiente, processo, t};

/// Il file di [`partita`] nella cartella di un gioco.
const FILE_DELLA_PARTITA: &str = "gamestate_integration_organizer.cfg";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, PartialOrd, Ord)]
pub enum Negozio {
    #[default]
    Steam,
    Epic,
    Gog,
    Ubisoft,
    Battlenet,
    Ea,
    Riot,
    Rockstar,
    Xbox,
    Heroic,
    /// senza un negozio: lo ha aggiunto l'utente
    AMano,
}

impl Negozio {
    pub fn nome(self) -> String {
        let nome = match self {
            Negozio::Steam => "Steam",
            Negozio::Epic => "Epic Games",
            Negozio::Gog => "GOG",
            Negozio::Ubisoft => "Ubisoft Connect",
            Negozio::Battlenet => "Battle.net",
            Negozio::Ea => "EA app",
            Negozio::Riot => "Riot Games",
            Negozio::Rockstar => "Rockstar Games",
            Negozio::Xbox => "Xbox",
            Negozio::Heroic => "Heroic",
            Negozio::AMano => return t("aggiunto a mano"),
        };
        nome.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stato {
    #[default]
    Pronto,
    /// installato, ma questo negozio non scrive da nessuna parte se sta scaricando o aggiornando
    NonSiSa,
    DaAggiornare,
    /// sta scaricando, o non ha finito
    InScarico,
    /// il negozio lo da' per installato ma la cartella non c'e'
    Manca,
    /// aggiunto a mano: la cartella c'e', il suo programma non piu' (aggiornato, e adesso si chiama in un altro modo)
    SenzaProgramma,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gioco {
    pub nome: String,
    pub negozio: Negozio,
    pub id: String,
    pub cartella: PathBuf,
    /// `None` = il negozio non lo dice: si conta dalla cartella ([`completa`])
    pub byte: Option<u64>,
    /// quanto occupa in meno perche' e' compresso ([`comprimi`]); `None` = non guardato
    pub liberati: Option<u64>,
    /// secondi Unix
    pub ultima: Option<i64>,
    /// quanto si e' giocato, se lo dice il negozio
    pub minuti: Option<u64>,
    /// quanto si e' giocato, scritto dall'utente o contato da qui ([`tempo`])
    pub minuti_miei: Option<u64>,
    pub stato: Stato,
    /// la cartella puo' contenere altro: un gioco aggiunto a mano sta dove capita, anche in Download
    pub mista: bool,
    /// indirizzi da dare ad [`apri`]
    pub avvia: Option<String>,
    pub verifica: Option<String>,
    pub togli: Option<String>,
    /// il comando che lo fa partire, se il negozio non ha un indirizzo: vale piu' di `avvia` ([`lancia`])
    pub lancio: Option<Comando>,
    /// il suo disinstallatore, se il negozio non ha un indirizzo: vale piu' di `togli` ([`disinstalla`])
    pub disinstallatore: Option<Comando>,
    /// senza un negozio: il programma da far partire ([`a_mano::avvia`])
    pub programma: Option<PathBuf>,
    pub anticheat: Vec<String>,
    /// uno di loro lavora con un driver di sistema: lo dichiara la scheda di Steam, anche quando non dice quale
    pub driver: bool,
    /// con chi si gioca, se lo si e' chiesto a Steam ([`online::controlla`])
    pub online: Option<online::Gioca>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trovati {
    pub giochi: Vec<Gioco>,
    /// librerie scritte da un negozio che adesso non ci sono (un disco staccato)
    pub scollegate: Vec<PathBuf>,
    /// file di un negozio che non si leggono o non si capiscono
    pub non_letti: Vec<PathBuf>,
    /// perche' le ore scritte o contate qui non si vedono ([`tempo`])
    pub ore: Option<String>,
}

/// La pagina delle app installate di Windows: per chi non ha un indirizzo suo per disinstallare.
pub const PROGRAMMI_DI_WINDOWS: &str = "ms-settings:appsfeatures";
/// La pagina di una sola app, col nome del suo pacchetto in fondo.
pub const PROGRAMMA_DI_WINDOWS: &str = "ms-settings:appsfeatures-app?";

/// Un percorso come lo scrive il sistema: su Windows Steam e Ubisoft usano la barra dritta.
fn pulito(p: &Path) -> PathBuf {
    p.components().collect()
}

/// Lo stesso posto scritto in due modi diversi.
fn chiave(p: &Path) -> String {
    let vero = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned();
    if cfg!(windows) { vero.to_lowercase() } else { vero }
}

/// `p` sta in `cartella` (o e' lei), anche se i due percorsi sono scritti in modo diverso: Steam su Windows scrive
/// quello della sua cartella tutto in minuscolo.
pub fn dentro(p: &Path, cartella: &Path) -> bool {
    p.starts_with(cartella) || Path::new(&chiave(p)).starts_with(chiave(cartella))
}

/// Tutti i giochi, per nome. Lo stesso posto in due negozi (un gioco Ubisoft comprato su Steam) si conta
/// una volta: vale il primo, nell'ordine Steam, Epic, gli altri. Due giochi dello stesso negozio possono
/// invece stare davvero nella stessa cartella (Counter-Strike e Half-Life su Steam) e restano tutti e due.
pub fn trova() -> Trovati {
    let reg = registro::registro();
    let mut out = Trovati::default();
    steam::trova(&*reg, &mut out);
    negozi::trova(&*reg, &mut out);
    let mut visti: HashMap<String, Vec<usize>> = HashMap::new();
    let mut unici: Vec<Gioco> = Vec::with_capacity(out.giochi.len());
    for g in out.giochi {
        let qui = visti.entry(chiave(&g.cartella)).or_default();
        let doppio = |i: &usize| unici.get(*i).is_some_and(|u: &Gioco| u.negozio != g.negozio || u.id == g.id);
        match qui.iter().copied().find(doppio).and_then(|i| unici.get_mut(i)) {
            // il doppione puo' sapere di piu'
            Some(gia) => {
                let (ultima, byte, minuti) = (gia.ultima.max(g.ultima), gia.byte.or(g.byte), gia.minuti.or(g.minuti));
                // aggiunto a mano in Heroic, ma la cartella e' quella che gli ha dato il suo negozio
                if gia.mista && !g.mista {
                    *gia = g;
                }
                (gia.ultima, gia.byte, gia.minuti) = (ultima, byte, minuti);
            }
            None => {
                qui.push(unici.len());
                unici.push(g);
            }
        }
    }
    out.giochi = unici;
    // prima e dopo: quelli a mano dentro la cartella di un altro ne prendono l'anti-cheat, gli altri si guardano col nome
    online::riporta(&mut out.giochi);
    a_mano::trova(&mut out);
    online::riporta(&mut out.giochi);
    tempo::trova(&mut out);
    out.giochi.sort_by_cached_key(|g| (g.nome.to_lowercase(), g.negozio));
    out
}

/// Quello che costa: lo spazio, se il negozio non lo dice, e l'anti-cheat (dai file della cartella).
pub fn completa(g: &mut Gioco, ferma: &Ferma) {
    riconosci(g, ferma);
    conta_spazio(g, ferma);
}

/// Quanto e' grande, se il negozio non lo dice, e quanto occupa in meno perche' e' compresso.
fn conta_spazio(g: &mut Gioco, ferma: &Ferma) {
    if g.stato != Stato::Manca && g.byte.is_none() && !g.mista {
        let byte = peso(&g.cartella, ferma);
        // fermato a meta': un numero sbagliato e' peggio di nessuno
        g.byte = (!ferma.richiesto()).then_some(byte);
    }
    if ambiente::windows() && g.stato != Stato::Manca && !g.mista {
        g.liberati = comprimi::liberati(&g.cartella, ferma);
    }
}

/// Solo l'anti-cheat.
pub fn riconosci(g: &mut Gioco, ferma: &Ferma) {
    if g.stato == Stato::Manca {
        return;
    }
    // di una cartella con dentro altro ne' il peso ne' i file sono quelli del gioco
    let sua = (!g.mista).then_some(g.cartella.as_path());
    let mut trovati = anticheat::di(&g.nome, id_di_steam(g), sua, &|| ferma.richiesto());
    // quello di Valve c'e' solo nella copia di Steam
    trovati.retain(|a| a != anticheat::VAC || puo_essere_di_steam(g));
    // la scheda di Steam ne dichiarava uno senza dire quale: adesso il nome c'e'
    let senza_nome = t(anticheat::PROPRIO);
    if !trovati.is_empty() && !trovati.contains(&senza_nome) {
        g.anticheat.retain(|a| *a != senza_nome);
    }
    // quelli che si sanno gia' restano: [`a_mano::trova`] ci mette quelli del gioco che lo contiene
    for a in trovati {
        if !g.anticheat.contains(&a) {
            g.anticheat.push(a);
        }
    }
}

/// Preso da un altro negozio no; aggiunto a mano puo' esserlo.
fn puo_essere_di_steam(g: &Gioco) -> bool {
    matches!(g.negozio, Negozio::Steam | Negozio::AMano)
}

fn id_di_steam(g: &Gioco) -> Option<u32> {
    if g.negozio == Negozio::Steam { g.id.parse().ok() } else { None }
}

fn peso(cartella: &Path, ferma: &Ferma) -> u64 {
    let mut tot = 0u64;
    for passo in crate::sicuro::cammina(cartella, false, None) {
        if ferma.richiesto() {
            break;
        }
        for f in &passo.file {
            tot = tot.saturating_add(std::fs::symlink_metadata(passo.cartella.join(f)).map_or(0, |m| m.len()));
        }
    }
    tot
}

/// Gli indirizzi che si possono aprire: quelli dei negozi e basta, coi soli caratteri che usano.
fn indirizzo_ok(uri: &str) -> bool {
    const SCHEMI: [&str; 10] = [
        "steam://", "com.epicgames.launcher://", "goggalaxy://", "uplay://", "battlenet://", "link2ea://", "origin2://", "heroic://",
        "shell:AppsFolder\\", PROGRAMMA_DI_WINDOWS,
    ];
    let schema_ok = uri == PROGRAMMI_DI_WINDOWS || SCHEMI.iter().any(|s| uri.len() > s.len() && uri.starts_with(s));
    schema_ok && uri.len() < 600 && !uri.contains("..") && uri.bytes().all(|b| b.is_ascii_alphanumeric() || b":/?&=%._-!\\".contains(&b))
}

/// Su Windows un indirizzo si apre solo se il programma del negozio lo ha registrato. Altrove non si sa
/// prima: lo dice il sistema quando si prova.
pub fn si_apre(uri: &str) -> bool {
    use registro::Ramo;
    if !indirizzo_ok(uri) {
        return false;
    }
    let schema = uri.split(':').next().unwrap_or_default();
    if !ambiente::windows() || matches!(schema, "shell" | "ms-settings") {
        return true;
    }
    let reg = registro::registro();
    if !reg.leggi(Ramo::Classi, schema, "URL Protocol").is_ok_and(|v| v.is_some()) {
        return false;
    }
    // un negozio tolto puo' lasciare qui l'indirizzo senza il programma, o col programma che non c'e' piu'
    match reg.leggi(Ramo::Classi, &format!(r"{schema}\shell\open\command"), "") {
        Ok(Some(registro::Dato::Testo(c))) => match c.trim().strip_prefix('"').and_then(|c| c.split('"').next()) {
            Some(exe) => Path::new(exe).is_file(),
            None => !c.trim().is_empty(),
        },
        _ => true,
    }
}

/// Un programma di un negozio coi suoi argomenti: per far partire un gioco, o per toglierlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comando {
    pub programma: PathBuf,
    argomenti: String,
    /// da dove parte, se non e' la cartella del programma
    cartella: Option<PathBuf>,
}

impl Comando {
    /// Un comando di disinstallazione scritto nel registro di Windows: solo quelli dei negozi conosciuti ([`negozi`]),
    /// col percorso intero fra virgolette.
    fn da(comando: &str) -> Option<Self> {
        const NOTI: [&str; 5] = ["blizzard uninstaller.exe", "cleanup.exe", "launcher.exe", "uninstall.exe", "riotclientservices.exe"];
        let (programma, argomenti) = comando.trim().strip_prefix('"')?.split_once('"')?;
        let noto = NOTI.contains(&crate::base::nome(Path::new(programma)).to_lowercase().as_str());
        if noto && !argomenti.trim().is_empty() { Self::nuovo(Path::new(programma), argomenti) } else { None }
    }

    /// Solo se il programma c'e'.
    fn nuovo(programma: &Path, argomenti: &str) -> Option<Self> {
        (programma.is_absolute() && programma.is_file() && !argomenti.contains(char::is_control))
            .then(|| Comando { programma: programma.into(), argomenti: argomenti.trim().into(), cartella: None })
    }

    fn parti(&self) -> std::io::Result<()> {
        processo::apri_negozio(&self.programma, &self.argomenti, self.cartella.as_deref())
    }
}

/// Fa partire il gioco col suo comando ([`Gioco::lancio`]).
pub fn lancia(c: &Comando) -> Esito<()> {
    if !c.programma.is_file() {
        return Err(Errore::valore(t("Il programma di questo negozio non risulta installato.")));
    }
    Ok(c.parti()?)
}

/// Fa partire il disinstallatore del gioco. Chi chiama ha gia' chiesto all'utente.
/// Puo' aspettare che si apra il programma del negozio: non va chiamata dalla finestra, come [`apri`].
pub fn disinstalla(d: &Comando, ferma: &Ferma) -> Esito<()> {
    if crate::base::nome(&d.programma).to_lowercase().starts_with("blizzard") && d.programma.is_file() {
        return battlenet::disinstalla(d, ferma);
    }
    lancia(d)
}

/// Apre l'indirizzo di un negozio ([`Gioco::avvia`] e gli altri).
pub fn apri(uri: &str, ferma: &Ferma) -> Esito<()> {
    if !indirizzo_ok(uri) {
        return Err(Errore::valore(t("Questo indirizzo non si apre da qui.")));
    }
    if !si_apre(uri) {
        return Err(Errore::valore(t("Il programma di questo negozio non risulta installato.")));
    }
    if let Some(codice) = uri.strip_prefix(battlenet::LANCIA) {
        return battlenet::lancia(codice, ferma);
    }
    // aperto da un indirizzo, il programma di Epic puo' perdere il gioco da far partire
    if uri.starts_with("com.epicgames.launcher://apps/")
        && let Some(exe) = client::programma("com.epicgames.launcher", "EpicGamesLauncher.exe").filter(|_| ambiente::windows())
    {
        let epic = client::Client { exe, argomenti: "-silent", pezzo: "EpicWebHelper.exe", quanti: 1, poi: 4 };
        return client::con(&epic, ferma, || processo::apri_schema(uri));
    }
    Ok(processo::apri_schema(uri)?)
}

#[cfg(test)]
mod prove;
