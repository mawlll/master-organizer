// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I comandi che il telefono puo' mandare: una lista chiusa. Niente shell, niente percorsi liberi,
//! niente cancellazione definitiva. Quello che non e' qui sotto non esiste.

use serde::{Deserialize, Serialize};

use super::lavori::Info;

/// Quante voci al massimo in una risposta (il telefono chiede il resto a pezzi).
pub const PAGINA: u32 = 200;
/// Quanti percorsi al massimo in un solo «Cestina».
pub const CESTINA_MASSIMO: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Richiesta {
    /// Il telefono controlla che il canale viva.
    Ping,
    /// Versione, sistema e dischi del PC.
    Stato,
    /// Le cartelle che il telefono puo' vedere (scelte sul PC).
    Radici,
    /// Legge una cartella (dentro una radice): l'albero dei pesi.
    AvviaDisco { cartella: String },
    /// Cerca i file identici in una cartella (dentro una radice).
    AvviaDuplicati { cartella: String },
    /// Stato di tutti i lavori.
    Lavori,
    /// Stato di un lavoro.
    Lavoro { id: u32 },
    /// Ferma un lavoro in corso.
    FermaLavoro { id: u32 },
    /// Toglie un lavoro dalla memoria del PC.
    TogliLavoro { id: u32 },
    /// I figli di un nodo dell'albero di un lavoro Disco, dal piu' pesante.
    DiscoNodo { id: u32, nodo: u32, da: u32 },
    /// I gruppi di doppioni di un lavoro Duplicati.
    DuplicatiGruppi { id: u32, da: u32 },
    /// Manda nel Cestino (mai cancellare per sempre): solo dentro le radici, e si puo' annullare.
    Cestina { percorsi: Vec<String> },
    /// Annulla l'ultimo «Cestina» fatto dal telefono.
    AnnullaUltimo,
    /// Il contenuto di una cartella condivisa.
    Elenca { cartella: String, da: u32 },
    /// Un file dal PC al telefono, da `da_byte` in poi (ripresa).
    Scarica { percorso: String, da_byte: u64 },
    /// Un file dal telefono al PC (in una cartella condivisa).
    Carica { cartella: String, nome: String, byte: u64, sha256: String },
    /// Processore, memoria, scheda video, dischi e rete adesso.
    Monitor,
    /// Il gioco aperto. Il PC risponde subito se il segno non e' piu' `noto`, altrimenti quando il gioco cambia o
    /// dopo `attendi` secondi: il PC non chiama mai il telefono, e' il telefono che aspetta.
    GiocoAperto { noto: String, attendi: u32 },
    /// Quello che il gioco aperto racconta della partita (Dota 2 e Counter-Strike 2, se sul PC lo si e' acceso).
    Partita,
    /// Salute dei dischi (SMART, senza permessi di amministratore): un lavoro.
    AvviaSalute,
    /// Il risultato di un lavoro Salute.
    Salute { id: u32 },
    /// Cerca i file rovinati in una cartella (dentro una radice): un lavoro.
    AvviaIntegrita { cartella: String },
    /// Cerca le cartelle vuote in una cartella (dentro una radice): un lavoro.
    AvviaVuote { cartella: String },
    /// I percorsi trovati da un lavoro Integrita o Vuote.
    Trovati { id: u32, da: u32 },
    /// Misura i file temporanei (elenco chiuso di posti): un lavoro.
    AvviaTemporanei,
    /// I posti misurati da un lavoro Temporanei.
    Temporanei { id: u32 },
    /// Svuota i posti scelti (per nome, dall'elenco chiuso): un lavoro.
    PulisciTemporanei { nomi: Vec<String> },
    /// Chi tiene aperto un file o una cartella (dentro una radice): un lavoro.
    AvviaBloccati { percorso: String },
    /// I programmi trovati da un lavoro Bloccati.
    Bloccati { id: u32 },
    /// Chiede di chiudersi a un programma trovato dal lavoro `id` (mai una parte del sistema).
    ChiudiProgramma { id: u32, pid: u32 },
    /// Le automazioni (Pianifica) del PC.
    Automazioni,
    /// Esegue subito un'automazione: un lavoro. Mai quelle che eliminano per sempre.
    EseguiAutomazione { id: String },
    /// Accende o spegne un'automazione.
    AccendiAutomazione { id: String, accesa: bool },
    /// Legge i programmi installati e quelli con una versione nuova: un lavoro.
    AvviaInstallati,
    /// Una pagina dei programmi trovati da un lavoro Installati.
    Installati { id: u32, da: u32 },
    /// Aggiorna alcuni programmi del lavoro `id` (solo quelli che l'elenco dice aggiornabili): un lavoro.
    AggiornaProgrammi { id: u32, ids: Vec<String> },
    /// Disinstalla alcuni programmi del lavoro `id` (solo quelli che l'elenco dice rimovibili): un lavoro.
    DisinstallaProgrammi { id: u32, ids: Vec<String> },
    /// Legge i profili dei browser e quanto pesa la loro cache: un lavoro.
    AvviaBrowser,
    /// I profili trovati da un lavoro Browser.
    Browser { id: u32 },
    /// Svuota la sola cache dei profili scelti (solo quelli dell'elenco del lavoro `id`): un lavoro.
    PulisciCacheBrowser { id: u32, profili: Vec<String> },
    /// Legge i giochi installati; con `analizza` stima anche quanto si libererebbe comprimendoli: un lavoro.
    AvviaGiochi { analizza: bool },
    /// Una pagina dei giochi trovati da un lavoro Giochi.
    Giochi { id: u32, da: u32 },
    /// Comprime un gioco del lavoro `id`, o con `togli` lo riporta com'era: un lavoro.
    ComprimiGioco { id: u32, gioco: String, togli: bool },
    /// Tiene compresso un gioco del lavoro `id` anche dopo gli aggiornamenti, o smette.
    TieniGioco { id: u32, gioco: String, tieni: bool },
    /// Fa partire sul PC la disinstallazione di un gioco del lavoro `id`, col programma del suo negozio: un lavoro.
    DisinstallaGioco { id: u32, gioco: String },
    /// Le coppie di cartelle da sincronizzare salvate sul PC.
    Sincronizzazioni,
    /// Confronta le due cartelle di una coppia salvata: un lavoro.
    AvviaConfronto { coppia: String },
    /// Il riassunto di un lavoro Confronto.
    Confronto { id: u32 },
    /// Applica il piano del confronto `id_confronto` (i conflitti si saltano sempre): un lavoro.
    AvviaSincronizzazione { id_confronto: u32 },
    /// I backup salvati sul PC, con il semaforo.
    Backup,
    /// Fa subito una versione nuova di un backup salvato: un lavoro.
    AvviaBackup { processo: String },
    /// I profili Spotify collegati sul PC, con lo stato in una riga.
    Spotify,
    /// Fa subito la copia di un profilo Spotify (`profilo` = l'id corto del PC): un lavoro.
    AvviaSpotify { profilo: String },
    /// Gli account del gruppo Export oltre a Spotify (server media, Trakt, Tidal, YouTube, Deezer...).
    Servizi,
    /// Fa subito la copia di un account di `Servizi` (`account` = l'id corto del PC): un lavoro.
    AvviaServizio { account: String },
    /// Il backup del telefono: cosa salvare, e se dal PC si e' premuto «Avvia» o «Ferma».
    TelPiano,
    /// Quali di questi file (percorsi relativi) il PC non ha ancora.
    TelMancanti { voci: Vec<VoceTelefono> },
    /// Un file del telefono da salvare (la cartella la decide il PC).
    TelSalva { percorso: String, byte: u64, modificato: u64, sha256: String },
    /// A che punto e' il giro di backup. `assenti`: le categorie scelte che il telefono non ha potuto
    /// leggere (un telefono con l'app di prima non le dice).
    TelStato {
        fatti: u64,
        totali: u64,
        byte: u64,
        errori: u64,
        finito: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        assenti: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceTelefono {
    /// relativo alla memoria del telefono, con «/»
    pub percorso: String,
    pub byte: u64,
    /// secondi dal 1970
    pub modificato: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "esito", rename_all = "snake_case")]
pub enum Risposta {
    Pong,
    Stato(StatoPc),
    Radici { radici: Vec<String> },
    Avviato { id: u32 },
    Lavori { lavori: Vec<Info> },
    Lavoro(Info),
    Fatto,
    DiscoNodo(PaginaDisco),
    Duplicati(PaginaDuplicati),
    Cestinati { fatti: u32, errori: Vec<String> },
    Annullato { rimessi: u32, problemi: Vec<String> },
    Elenco { cartella: String, totale: u32, da: u32, voci: Vec<VoceElenco> },
    /// Arriva un file: dopo questo, pezzi di dati fino a `byte - da_byte`, poi `FineInvio`.
    Invio { byte: u64, da_byte: u64, modificato: u64 },
    FineInvio { sha256: String },
    /// Il PC e' pronto a ricevere: mandare i byte da `da_byte` in poi.
    Pronto { da_byte: u64 },
    Ricevuto { percorso: String },
    /// in una scatola: e' la risposta piu' grossa, non deve gonfiare tutte le altre
    Monitor(Box<MonitorPc>),
    GiocoAperto(Box<GiocoAperto>),
    /// `stato`: «nessuno» (questo gioco non lo sa fare), «spento» (si accende sul PC), «attesa» (acceso, ancora niente:
    /// i dati arrivano dentro una partita), «dati»
    Partita { stato: String, partita: Option<Box<Partita>> },
    Salute { dischi: Vec<SaluteDisco> },
    Trovati { totale: u32, da: u32, voci: Vec<Trovato> },
    Temporanei { posti: Vec<PostoTemporaneo> },
    Bloccati { programmi: Vec<ProgrammaAperto> },
    Automazioni { voci: Vec<Automazione> },
    Installati { totale: u32, da: u32, voci: Vec<ProgrammaInstallato> },
    Browser { profili: Vec<ProfiloBrowser> },
    Giochi { totale: u32, da: u32, voci: Vec<VoceGioco> },
    Sincronizzazioni { coppie: Vec<CoppiaSincronizza> },
    Confronto(RiassuntoConfronto),
    Backup { processi: Vec<ProcessoBackup> },
    Spotify { profili: Vec<ProfiloSpotify> },
    Servizi { account: Vec<AccountServizio> },
    /// `pronto` = sul PC e' stata scelta la cartella; la cartella non si dice.
    TelPiano { categorie: Vec<String>, cadenza: String, avvia: bool, ferma: bool, pronto: bool },
    /// Gli indici (nella domanda) dei file che il PC non ha.
    TelMancanti { indici: Vec<u32> },
    /// `codice` e' per il programma del telefono (non si traduce); `messaggio` e' per chi legge.
    Errore { codice: String, messaggio: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatoPc {
    pub versione: String,
    pub sistema: String,
    pub dischi: Vec<DiscoStato>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoStato {
    pub percorso: String,
    pub totale: u64,
    pub libero: u64,
}

impl Richiesta {
    /// La risposta puo' tardare di minuti: non deve tenere occupato uno dei pochi posti.
    pub fn lunga(&self) -> bool {
        matches!(self, Richiesta::GiocoAperto { attendi, .. } if *attendi > 0)
    }
}

impl Risposta {
    pub fn errore(codice: &str, messaggio: &str) -> Self {
        Risposta::Errore { codice: codice.to_string(), messaggio: messaggio.to_string() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoVoce {
    Cartella,
    File,
    /// i file piccoli messi insieme
    Altri,
    Libero,
    Ignoto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceDisco {
    pub nodo: u32,
    pub nome: String,
    pub tipo: TipoVoce,
    pub byte: u64,
    pub file: u64,
    /// quanti figli ha (per sapere se si puo' aprire)
    pub figli: u32,
    /// il percorso sul PC (vuoto per le voci che non ne hanno), da rimandare in «Cestina»
    pub percorso: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaginaDisco {
    pub nodo: u32,
    pub nome: String,
    pub padre: u32,
    pub byte: u64,
    pub file: u64,
    pub totale_figli: u32,
    pub voci: Vec<VoceDisco>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDoppio {
    pub percorso: String,
    pub byte: u64,
    /// quello che Organizer terrebbe
    pub tieni: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GruppoDoppi {
    pub file: Vec<FileDoppio>,
    /// file del gruppo non mandati (oltre il tetto per gruppo)
    #[serde(default)]
    pub altri: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaginaDuplicati {
    pub totale_gruppi: u32,
    pub da: u32,
    pub gruppi: Vec<GruppoDoppi>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiocoAperto {
    /// da rimandare nella prossima domanda
    pub segno: String,
    pub gioco: Option<GiocoInCorso>,
    /// il Remoto resta acceso, e si riaccende da solo col programma
    pub sempre: bool,
    /// dove il PC ascolta adesso: il telefono tiene questi, se il router ha cambiato indirizzo al PC
    #[serde(default)]
    pub indirizzi: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiocoInCorso {
    /// lo stesso dell'elenco dei giochi: non dice dov'e'
    pub id: String,
    pub nome: String,
    pub negozio: String,
    /// da quanti secondi (non un'ora: gli orologi dei due possono non andare d'accordo)
    pub da_secondi: u64,
}

/// La partita com'e' adesso. Quello che il gioco non dice manca; niente nomi e niente numeri di Steam.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Partita {
    /// «dota2» o «cs2»
    pub gioco: String,
    /// «scelta», «riscaldamento», «preparazione», «in_corso», «pausa», «finita»
    pub fase: String,
    /// secondi dell'orologio di gioco; sotto zero prima dell'inizio
    pub orologio: Option<i64>,
    pub mappa: Option<String>,
    /// la propria squadra, e l'altra
    pub punti: Option<[i64; 2]>,
    /// l'eroe, o la squadra
    pub personaggio: Option<String>,
    pub livello: Option<i64>,
    /// adesso, e il massimo
    pub vita: Option<[i64; 2]>,
    /// adesso, e il massimo; in Counter-Strike l'armatura
    pub mana: Option<[i64; 2]>,
    /// secondi al ritorno in gioco
    pub ritorno: Option<i64>,
    /// uccisioni, morti, assist
    pub kda: Option<[i64; 3]>,
    pub soldi: Option<i64>,
    pub voci: Vec<VocePartita>,
    pub ricariche: Vec<Ricarica>,
    /// si sta guardando un altro: i suoi dati non arrivano
    pub osservi: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VocePartita {
    /// quale numero e': il telefono lo scrive nella sua lingua
    pub cosa: String,
    pub valore: String,
}

/// Un'abilita' o un oggetto che si usa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ricarica {
    pub nome: String,
    /// secondi: zero = pronto
    pub fra: i64,
    pub cariche: Option<i64>,
    pub oggetto: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorPc {
    pub cpu_nome: String,
    /// percento
    pub cpu: f32,
    pub mhz: u64,
    pub cpu_gradi: Option<f32>,
    pub ram_usata: u64,
    pub ram_totale: u64,
    pub swap_usata: u64,
    pub swap_totale: u64,
    pub gpu: Vec<SchedaVideo>,
    pub volumi: Vec<VolumeMonitor>,
    /// temperature dei dischi fisici
    pub dischi: Vec<GradiDisco>,
    /// byte al secondo
    pub giu: f64,
    pub su: f64,
    /// secondi dall'accensione
    pub acceso: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchedaVideo {
    pub nome: String,
    pub uso: Option<f32>,
    pub mem_usata: Option<u64>,
    pub mem_totale: Option<u64>,
    pub gradi: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeMonitor {
    pub nome: String,
    pub totale: u64,
    pub libero: u64,
    /// byte al secondo
    pub lettura: u64,
    pub scrittura: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradiDisco {
    pub nome: String,
    pub gradi: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GiudizioDisco {
    Buono,
    NonSiSa,
    Attenzione,
    Pericolo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaluteDisco {
    pub nome: String,
    pub tipo: String,
    pub byte: u64,
    pub giudizio: GiudizioDisco,
    /// perche' quel giudizio, in parole semplici (nella lingua del PC)
    pub motivi: Vec<String>,
    pub gradi: Option<i64>,
    pub usura: Option<i64>,
    pub ore: Option<u64>,
    pub errori: Option<u64>,
    /// secondi dal 1970: i dati che mancano sono presi dall'ultima lettura completa fatta sul PC
    #[serde(default)]
    pub lettura_del: Option<u64>,
}

/// Un file rovinato (con il motivo) o una cartella vuota (motivo vuoto).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trovato {
    pub percorso: String,
    pub motivo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostoTemporaneo {
    /// il nome e' anche la chiave da rimandare in «PulisciTemporanei»
    pub nome: String,
    pub effetto: String,
    pub consigliato: bool,
    pub byte: u64,
    pub file: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgrammaAperto {
    pub pid: u32,
    pub nome: String,
    /// parte del sistema: non si chiude
    pub sistema: bool,
    /// quanti file tiene aperti
    pub file: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgrammaInstallato {
    pub nome: String,
    /// da rimandare in «AggiornaProgrammi» / «DisinstallaProgrammi»
    pub id: String,
    pub versione: String,
    pub nuova: Option<String>,
    pub aggiornabile: bool,
    /// si puo' disinstallare da qui (non un pezzo del sistema)
    pub rimovibile: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automazione {
    pub id: String,
    pub nome: String,
    pub ora: String,
    pub comando: String,
    /// cosa fa dei doppioni: "", "cestino", "sposta", "elimina"
    pub azione: String,
    pub accesa: bool,
    /// l'ultimo giro in una riga
    pub ultimo: String,
    /// si puo' lanciare dal telefono (non quelle che eliminano per sempre)
    pub eseguibile: bool,
}

/// Un gioco installato sul PC: niente percorsi, ne' l'account del negozio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceGioco {
    /// da rimandare nei comandi sui giochi
    pub id: String,
    pub nome: String,
    pub negozio: String,
    pub byte: Option<u64>,
    /// quanto occupa in meno perche' e' compresso
    pub liberati: Option<u64>,
    /// quanto si libererebbe ancora; `None` = non analizzato
    pub risparmio: Option<u64>,
    /// comprimerlo vale il lavoro (solo se analizzato)
    pub conviene: bool,
    /// perche' non si puo' comprimere, se si sa
    pub no: Option<String>,
    pub comprimibile: bool,
    /// si ricomprime da solo dopo gli aggiornamenti
    pub tenuto: bool,
    pub disinstallabile: bool,
    /// il suo disinstallatore puo' cancellare subito, senza chiedere altro sul PC
    pub subito: bool,
    /// si toglie dalle Impostazioni di Windows, non dal programma del negozio
    #[serde(default)]
    pub da_windows: bool,
    /// il negozio non dice se lo sta scaricando
    pub non_si_sa: bool,
    pub anticheat: Vec<String>,
}

/// Un profilo di un browser: niente percorsi, niente di cookie, password o cronologia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfiloBrowser {
    /// «chiave/cartella» (per esempio `chrome/Default`): da rimandare in «PulisciCacheBrowser»
    pub id: String,
    pub browser: String,
    /// il nome del profilo
    pub profilo: String,
    /// byte della cache
    pub cache: u64,
    /// il browser e' aperto: parte della cache resta
    pub aperto: bool,
}

/// Una coppia salvata sul PC: delle cartelle si manda solo l'ultimo pezzo del percorso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoppiaSincronizza {
    pub id: String,
    pub nome: String,
    /// "copia" o "specchio"
    pub modo: String,
    pub origine: String,
    pub destinazione: String,
}

/// Un file del confronto: categoria e percorso relativo accorciato.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EsempioConfronto {
    /// "nuovo", "cambiato", "solo_destinazione", "conflitto"
    pub categoria: String,
    pub nome: String,
}

/// Il risultato di un confronto in numeri, con i primi nomi di ogni categoria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiassuntoConfronto {
    pub coppia: String,
    /// "copia" o "specchio"
    pub modo: String,
    pub nuovi: u32,
    pub cambiati: u32,
    pub uguali: u32,
    pub solo_destinazione: u32,
    pub conflitti: u32,
    /// byte da copiare (nuovi e cambiati; i conflitti si saltano)
    pub byte: u64,
    /// file saltati (collegamenti, solo cloud, illeggibili)
    pub saltati: u32,
    /// cartelle dell'origine non lette: in Specchio non si toglie niente
    pub incompleto: bool,
    pub esempi: Vec<EsempioConfronto>,
}

/// Il semaforo di un backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Semaforo {
    Verde,
    Arancio,
    Rosso,
    /// la destinazione non si raggiunge (disco staccato): le versioni non si leggono
    NonSiSa,
}

/// Un account collegato a un servizio del gruppo Export: niente percorsi, niente token, niente indirizzi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountServizio {
    /// l'id corto (impronta)
    pub id: String,
    /// il servizio in minuscolo: jellyfin, emby, plex, trakt, tidal, youtube, deezer, ytmusic, tidalapp
    pub servizio: String,
    pub nome: String,
    /// lo stato in una riga, nella lingua del PC
    pub stato: String,
    /// qualcosa da guardare (l'ultima copia e' fallita)
    pub guarda: bool,
    /// ore dall'ultima copia riuscita
    pub ore: Option<u64>,
}

/// Un profilo Spotify collegato sul PC: niente percorsi, niente token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfiloSpotify {
    /// l'id corto (impronta), lo stesso della riga di comando
    pub id: String,
    pub nome: String,
    /// lo stato in una riga, nella lingua del PC
    pub stato: String,
    /// qualcosa da guardare (login che scade, errore, copia in ritardo)
    pub guarda: bool,
    /// ore dall'ultima copia riuscita
    pub ore: Option<u64>,
}

/// Un backup salvato sul PC: niente percorsi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessoBackup {
    pub id: String,
    pub nome: String,
    pub semaforo: Semaforo,
    /// il perche' del semaforo, in parole semplici (nella lingua del PC)
    pub giudizio: String,
    /// ore dall'ultima versione completa
    pub ore: Option<u64>,
    pub versioni: u32,
    /// l'ultimo giro in una riga (vuoto se non e' mai partito)
    pub ultimo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceElenco {
    pub nome: String,
    pub cartella: bool,
    pub byte: u64,
    /// secondi dal 1970
    pub modificato: u64,
}
