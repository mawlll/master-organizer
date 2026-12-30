// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il mini tutorial di due righe sotto il titolo di ogni sezione, e le stesse righe nelle
//! tessere della Home. Le chiavi sono i titoli delle sezioni; i testi si traducono a video.

use organizer_core::lingua::segna;

const GUIDE: &[(&str, &str)] = &[
    ("Rinomina", segna("Cambia il nome di tanti file in un colpo: sostituisci testo, numera, cambia maiuscole. Prima vedi l'anteprima.")),
    ("Duplicati", segna("Trova i file identici (anche con nomi diversi) e lascia solo una copia. Quello in verde è quello che resta.")),
    ("Sposta e smista", segna("Mette i file nelle cartelle giuste, per tipo, data o nome. Prima vedi dove andrebbe ogni file.")),
    ("Sincronizza", segna("Tiene una cartella uguale a un'altra, in una sola direzione: copia i nuovi e aggiorna i cambiati. Le versioni vecchie vanno nel Cestino.")),
    ("Backup", segna("Copie datate di una o più cartelle: i file invariati non occupano altro spazio. Tiene giorni, settimane e mesi; il ripristino va in una cartella nuova.")),
    ("Pulizia", segna("Propone cosa togliere: i file fuori dalle estensioni che tieni, quelli modificati fra due date, le cartelle vuote. Gli spuntati vanno nel Cestino.")),
    ("Integrità", segna("Controlla che i file non siano rovinati o troncati, e ti dice quali non si aprono più.")),
    ("Impronte", segna("Salva l'impronta SHA-256 dei file di una cartella e più avanti scopre quelli che il disco ha rovinato.")),
    ("Archivi", segna("Estrae tanti archivi insieme (zip, 7z, rar, tar) o chiude ogni sottocartella in uno zip, riletto per controllo.")),
    ("Nomi problematici", segna("Trova nomi che danno guai: caratteri vietati, percorsi troppo lunghi, spazi in fondo.")),
    ("Confronto", segna("Mette due cartelle una accanto all'altra e mostra cosa manca, cosa è nuovo e cosa è cambiato.")),
    ("Spazio", segna("Mostra DOVE va lo spazio: una mappa a blocchi delle cartelle più pesanti, con il Cestino a portata di mano.")),
    ("Disco", segna("Analizza un disco intero: mappa a blocchi di ogni file colorata per tipo, albero delle cartelle più pesanti e peso per estensione.")),
    ("Analisi", segna("Mostra COSA occupa spazio: totali per tipo di file, i file più grandi, e un CSV da salvare.")),
    ("Osserva", segna("Tiene d'occhio una cartella e smista da solo i file nuovi che arrivano, con le regole che scegli.")),
    ("Pianifica", segna("Fa partire un controllo ogni giorno all'ora che scegli, anche a programma chiuso. Tocca i file solo se scegli un'azione per i doppioni.")),
    ("Media", segna("Riordina film, serie, musica e libri nelle cartelle dei server multimediali, leggendo il nome del file e il .nfo.")),
    ("Tag", segna("Scrive i tag di tanti file insieme: musica e audiolibri (titolo, artista, album, copertina), e i dati di PDF ed EPUB.")),
    ("Immagini", segna("Cambia formato e misura alle immagini e toglie i dati nascosti, come la posizione GPS. Scegli se affiancare o sostituire.")),
    ("Converti video", segna("Cambia formato o peso ai video con ffmpeg (H.264, H.265, AV1), anche con una dimensione massima in percentuale o in GB.")),
    ("Converti audio", segna("Cambia formato o qualità alla musica con ffmpeg, anche per una cartella intera.")),
    ("PDF e fumetti", segna("Riduce il peso dei PDF con Ghostscript e chiude le cartelle di immagini in fumetti .cbz.")),
    ("Programmi", segna("Installa e aggiorna i programmi di uso comune con un clic, scegliendoli da un elenco.")),
    ("Programmi installati", segna("Mostra i programmi che hai sul computer: aggiorna quelli che hanno una versione nuova o disinstalla quelli che non usi.")),
    ("Cartella protetta", segna("Chiude una cartella in un file con la password (AES-256) e la riapre. Senza la password i file non si recuperano.")),
    ("PDF ricercabili", segna("Legge il testo delle scansioni e delle foto di documenti: nel PDF nuovo puoi cercare e copiare. Tutto sul tuo computer.")),
    ("Filigrana", segna("Mette un testo o un logo su tante foto e PDF insieme, in copie nuove. Scegli posizione, grandezza e trasparenza.")),
    ("Libreria musicale", segna("Trova i brani senza artista, album, anno o copertina, li completa e mette tutto in cartelle Artista/Album.")),
    ("Spotify", segna("Salva in CSV playlist, brani e album preferiti dei tuoi profili musicali, ogni giorno, ogni settimana o a tua scelta.")),
    ("File scaricati", segna("Unisce in CSV la cronologia scaricata da Netflix, Spotify e YouTube (Google Takeout), senza doppioni e senza password.")),
    ("Posta", segna("Copia una casella di posta intera in cartelle sul PC: ogni messaggio completo, la pagina da leggere e gli allegati. Le copie dopo prendono solo i messaggi nuovi.")),
    ("Altri servizi", segna("Servizi senza un'API ufficiale con login: Deezer dal profilo pubblico, YouTube Music coi cookie del browser, Tidal con un codice e senza app. Possono smettere di funzionare.")),
    ("Servizi con API", segna("Copia in CSV visti, preferiti e playlist da Jellyfin, Emby, Plex, Trakt, Tidal e YouTube, solo in lettura.")),
    ("Scadenze", segna("Regole come «in Download, dopo 90 giorni, nel Cestino». Guardi prima cosa è scaduto, oppure lo fa da sola ogni giorno.")),
    ("Aggiornamenti automatici", segna("Una lista di programmi che si aggiornano da soli, ogni 24 ore o ogni 7 giorni, mentre Master Organizer è aperto. Gli altri non si toccano.")),
    ("Clic e macro", segna("Clic automatici a intervalli, e macro di mouse e tastiera da registrare e ripetere. F8 ferma tutto, da qualunque finestra.")),
    ("Giochi installati", segna("I giochi di Steam, Epic, GOG, Xbox e degli altri negozi principali in un elenco solo, più quelli senza negozio che aggiungi tu: quanto pesano, da quanto non li apri, se hanno un anti-cheat e se si giocano online. Se il negozio non dice quante ore ci hai giocato, le scrivi tu o le conto io. Da qui si avviano, si verificano e si disinstallano; su Windows si comprimono anche.")),
    ("Giochi gratis", segna("I giochi che adesso si riscattano gratis su Epic, Steam, GOG, IndieGala, itch.io e altri: quanto costavano, fino a quando e la pagina dove prenderli col tuo account.")),
    ("Prestazioni nei giochi", segna("Cosa può frenare i giochi: la frequenza dello schermo, le impostazioni di Windows, la memoria, il driver video. Quello che si cambia da qui si rimette com'era con un clic.")),
    ("DLSS e FSR", segna("Quali giochi sanno già ingrandire l'immagine per andare più veloci, e OptiScaler per usare FSR al posto di DLSS su qualunque scheda video. Si mette e si toglie con un clic. Dove riconosco un anti-cheat non lo metto; nei giochi online non usarlo comunque.")),
    ("Scatti nei giochi", segna("Quando un gioco si blocca per un attimo: registra mentre giochi e poi dice chi è stato, un driver, il disco, un altro programma o la scheda video.")),
    ("Rapporto mensile", segna("In una pagina: quanto spazio è occupato, cosa è cresciuto dall'ultima volta e cosa si può liberare.")),
    ("Scheda del PC", segna("Che computer hai: processore, memoria, scheda video, dischi e sistema. Si copia con un clic quando chiedi aiuto.")),
    ("Monitor hardware", segna("Processore, memoria, scheda video, dischi e rete dal vivo, anche in un widget sul desktop.")),
    ("Widget", segna("Widget piccoli e trasparenti sul desktop: rete, processore, memoria, scheda video e dischi, coi colori che vuoi.")),
    ("Rete", segna("Quanto scarichi e carichi adesso, col grafico. Indirizzi, router, DNS, programmi collegati e prova della velocità.")),
    ("Remoto", segna("Usa Organizer di questo PC dal telefono e scambia file, solo nelle cartelle che condividi. Collegamento cifrato, telefono abbinato col QR.")),
    ("Salute dei dischi", segna("Chiede ai dischi come stanno: temperatura, usura, ore ed errori, con un giudizio in parole semplici.")),
    ("Salva da un disco", segna("Copia su un altro disco i file di un'unità che sta cedendo. L'origine si legge soltanto, un file rovinato non ferma il lavoro e si può riprendere.")),
    ("Driver e controller", segna("I pezzi del computer, i loro driver e che cosa non va. Porta alla pagina ufficiale del produttore e salva una copia dei driver.")),
    ("Recupera file", segna("Ritrova i file cancellati da un disco NTFS, FAT32 o exFAT, con nome e cartella, e li salva su un altro disco. Il disco di partenza si legge soltanto.")),
    ("Temporanei e cache", segna("Quanto occupano i file temporanei e le cache, e la pulizia di quelli che scegli. I tuoi documenti non si toccano.")),
    ("Browser", segna("I profili dei browser e quanto pesano: pulisce solo la cache, esporta i segnalibri ed elenca le estensioni. Password, cookie e cronologia non si toccano.")),
    ("Programmi all'avvio", segna("Cosa parte da solo quando accendi il computer. Lo spegni e lo riaccendi senza disinstallare niente.")),
    ("File bloccati", segna("Dice quale programma tiene aperto un file che non si lascia spostare o cancellare, e gli chiede di chiudersi.")),
    ("Sposta programmi", segna("Porta un programma su un altro disco senza reinstallarlo, solo se si può fare senza rischi, e lo rimette dov'era.")),
    ("Trasloco PC", segna("Salva l'elenco dei tuoi programmi e li reinstalla tutti insieme sul computer nuovo.")),
    ("Registro", segna("L'elenco di tutto quello che Organizer ha fatto sui tuoi file, con la possibilità di annullare.")),
    ("Informazioni", segna("Cos'è il programma, sito e codice sorgente, licenze e donazioni.")),
    ("Impostazioni", segna("Lingua, aspetto, profili e avvisi. Qui scegli anche la grafica: vetro liquido, colori e chiaro o scuro.")),
];

/// Le due righe di aiuto della sezione con questo titolo, se ne ha.
pub fn guida_di(titolo: &str) -> Option<&'static str> {
    GUIDE.iter().find(|(t, _)| *t == titolo).map(|(_, g)| *g)
}

/// La guida tradotta, col tasto che ferma di questo sistema (sul Mac non e' F8).
pub fn testo(guida: &str) -> String {
    organizer_core::t(guida).replace("F8", organizer_core::clic::TASTO_FERMA)
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn ogni_sezione_del_menu_ha_la_sua_guida() {
        for (_, voci) in crate::app::GRUPPI_MENU {
            for (titolo, _) in *voci {
                if *titolo != "Inizio" {
                    assert!(guida_di(titolo).is_some(), "manca la guida di «{titolo}»");
                }
            }
        }
    }
}
