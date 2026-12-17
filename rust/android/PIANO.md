# Piano: app Android di Organizer e modulo Remoto

Stato: in corso, solo lavoro locale. Nessun rilascio senza ordine del titolare.
Decisioni del 15/12/2026.

## Scelte

- Distribuzione: APK firmato su GitHub e F-Droid. Niente Play Store (richiede documento d'identita'
  e permesso «tutti i file» soggetto ad approvazione).
- Licenza GPL-3.0-or-later (gia' presente): compatibile con F-Droid.
- Interfaccia: Kotlin Compose, sopra il nucleo Rust `organizer-core` (ponte UniFFI).
- Ambito: tutte le funzioni che hanno senso su un telefono.
- Permessi: «accesso a tutti i file» (`MANAGE_EXTERNAL_STORAGE`) nell'APK di GitHub, cosi' `std::fs` funziona.
  Niente posizione, niente servizi di Google.
- Aggiornamenti dell'APK: controllo firmato come sul PC (chiave Ed25519 propria dell'app).
- Costruzione: immagine Docker `rust/android/Dockerfile` (JDK 17, SDK 35, NDK 27, Rust 1.100.1, cargo-ndk).

## Ordine di lavoro

1. **PC, nucleo**: `organizer-core` compilabile per Android (moduli solo-Windows e `trash` da proteggere con `cfg`).
   Poi i moduli nuovi: `remoto` (protocollo, pairing, chiavi, TLS fissato, tre livelli di rete) e
   `condivisione` (file fra telefono e PC).
2. **PC, programma**: scheda «Remoto» (interruttore, QR, dispositivi, registro, cartella condivisa),
   comando `organizer remoto`, programma `organizer-relay`.
3. **APK**: crate `organizer-android` (cdylib + UniFFI), app Compose con le funzioni per Android,
   scheda Remoto, invio e ricezione di file.
4. **Collaudi** dopo ogni parte (verde due volte), poi revisione di sicurezza.
5. **Rilascio**: solo su ordine del titolare.

## Funzioni per Android

Possibili: Disco (albero e mappa a cuscino, spazio con `StatFs`), Duplicati, Nomi in blocco, Cestino
con annulla, Scadenze, Rapporto, impronte e controllo dei file, foto e media, lingue (26).
Da togliere: installatore winget e trasloco programmi, SMART dei dischi, rete del PC, autoaggiornamento
tramite store, esecuzione di programmi scaricati. Video (ffmpeg) rimandato.

## Remoto: il telefono controlla il PC

- Servizio `organizer remoto` sul PC, che usa il motore senza finestra. Spento di default, con timer di spegnimento.
- Comandi a lista chiusa: stato, Disco, Duplicati, Cestino, pausa/stop dei lavori, sospendi/spegni a fine lavoro.
  Niente shell, niente percorsi liberi: solo le «radici ammesse» scelte sul PC.
- Pairing con QR (codice monouso + impronta del certificato TLS). Poi chiave Ed25519 del telefono, firma di
  ogni richiesta, nonce e ora contro il replay. Elenco dispositivi revocabili. Limiti e blocco dopo tentativi falliti.
- Registro locale delle azioni, senza IP ne' nomi di reti.
- Mai: cancellazione definitiva da remoto, desktop remoto, terminale, installazione di programmi.
- Il Cestino e' sempre annullabile. PIN o biometria sul telefono prima di ogni azione che modifica file.

## Rete: tre livelli, a scelta o «Automatico»

1. Rete di casa (LAN), TLS con impronta fissata.
2. Tailscale, se presente: il servizio ascolta sull'indirizzo privato.
3. Relay: programma `organizer-relay` nello stesso repo (immagine Docker). Il PC si collega in uscita,
   il telefono pure; il relay inoltra solo byte. Cifratura da capo a capo (Noise, libreria `snow`) con
   chiavi scambiate dal QR. Il relay vede solo indirizzi IP, orari e quantita' di traffico.
- Ordine in «Automatico»: LAN, poi Tailscale, poi relay.
- Il relay lo ospita ciascun utente da se': nessun relay predefinito del progetto, campo indirizzo vuoto = livello spento.
- Mai UPnP e mai porte aperte su internet.

## File sharing telefono ↔ PC

- Invio e ricezione di file e cartelle sullo stesso canale cifrato del Remoto.
- Solo dentro le cartelle condivise scelte sul PC (e una cartella «Ricevuti» sul telefono).
- Controllo di dimensione, nome sicuro (niente `..`, niente nomi riservati di Windows), spazio libero,
  impronta SHA-256 a fine trasferimento, ripresa dopo interruzione.
- I file ricevuti non si eseguono mai in automatico.

## Aperto

- Nome definitivo del pacchetto Android e chiave di firma dell'APK (nuova, separata da quella degli aggiornamenti del PC).
- Quali moduli adattare per primi per far compilare il nucleo su Android (dipende dall'esito del primo `cargo ndk build`).
