# Organizer

Installa in un colpo i programmi di base su un Windows 10/11 appena installato o formattato, con **winget**. Funziona anche da chiavetta USB: copiare la cartella intera.

## Uso
- **Doppio clic su `Installa.bat`**: chiede l'amministratore, installa tutto, mostra il rapporto e aspetta Invio.
- Da PowerShell:
  - `.\organizer.ps1 -Prova` mostra cosa farebbe, non installa niente.
  - `.\organizer.ps1 -Solo 7zip.7zip,VideoLAN.VLC` solo quei programmi.
  - `.\organizer.ps1 -Elenco altro.json` un altro elenco.

Rilanciarlo è sicuro: i programmi già presenti vengono saltati, si riprova solo quello che è fallito.

## Elenco: `programmi.json`
```json
{
  "programmi": [
    { "id": "7zip.7zip", "nome": "7-Zip" },
    { "id": "9WZDNCRFJ3TJ", "nome": "Netflix", "fonte": "msstore" },
    { "id": "Mozilla.Firefox", "nome": "Firefox", "ambito": "machine" }
  ]
}
```
- `id` (obbligatorio): id esatto di winget. Trovarlo con `winget search <nome>`.
- `nome`: solo per il rapporto.
- `fonte`: `winget` (predefinita) o `msstore` (Microsoft Store).
- `ambito`: `machine` (tutti gli utenti) o `user`.
- `argomenti`: sostituisce gli argomenti dell'installatore (`--override`), solo se serve.

## Se winget manca
Su Windows 10 appena installato winget può mancare: lo script prova a registrare App Installer, poi lo scarica da Microsoft (VCLibs, UI.Xaml 2.8, `aka.ms/getwinget`). Se fallisce: Microsoft Store, aggiornare «Programma di installazione app», rilanciare.

## Esiti
`installato`, `installato (riavvio)`, `già presente`, `ID NON TROVATO` (id sconosciuto a winget), `ID NON NELL'ELENCO` (id di `-Solo` che manca in `programmi.json`), `ERRORE 0x…` (codice di winget). Registro completo in `log\organizer_<data>.log`. Codice di uscita: 0 tutto a posto, 1 non partito (elenco mancante o rotto, permessi negati), 2 qualcosa fallito; lanciato senza amministratore restituisce il codice della copia elevata. La riga `$versione` la allinea `build.py`.

---

# Strumenti file (`strumenti\`)

Finestra unica che riunisce gli script di `Desktop\BOT` (duplicati, sposta, smista, pulizia, PDF, cbz, file-manager) più la rinomina in blocco. Avvio: doppio clic su **`strumenti\Strumenti file.bat`** (al primo avvio crea `.venv` e installa `send2trash`, `Pillow`, `mutagen`, `pypdf`; serve Python 3.11+).

Regole uguali per ogni scheda:
- prima **Anteprima**, poi si esegue solo quello che è spuntato (doppio clic o spazio per togliere/mettere la spunta);
- quello che si elimina va nel **Cestino** di Windows, mai cancellato per sempre; sui dischi che il Cestino non l'hanno (rete, chiavette, schede) non si cancella niente; fra dischi diversi si sposta con una copia temporanea e l'originale si toglie per ultimo;
- mai sovrascrivere: nome già preso = `x (2).pdf`;
- subito prima del Cestino ogni elemento si ricontrolla (doppione ancora uguale, cartella ancora vuota, cartella del cbz non cambiata): se è cambiato si salta;
- rinomine e spostamenti si **annullano** dalla scheda Registro (registri in `%LOCALAPPDATA%\organizer\registro`), anche scambi e catene; quello che non torna resta nel registro e si riprova. Se un errore a metà non riesce a rimettere tutto a posto nasce un registro «recupero» da annullare.

| Scheda | Fa | Prendeva il posto di |
|---|---|---|
| Rinomina | modello con campi, trova/sostituisci (anche regex), accenti, spazi, `_`, maiuscole, prefisso/suffisso, numerazione, estensione | — |
| Duplicati | contenuto identico (hash), nome simile `x (1)` / `x_compressed`, cartelle uguali fra due percorsi, stesso libro in formati diversi (ebook); scegli quale tenere | duplicati*.py, remove_duplicates*.py, dup_folder.py |
| Sposta e smista | raccogli da sottocartelle, smista A-Z/#, smista per estensione; copia o sposta; toglie cartelle vuote | spostapdf/epub/rar/zip, unificafile, spostaedividi* |
| Pulizia | tieni solo certe estensioni, file fra due date, cartelle vuote | pulisci.py, eliminapdfdata.py |
| Integrità | trova PDF, EPUB, CBZ/ZIP, MOBI/AZW e immagini rotti o troncati (veloce, o a fondo); niente spuntato di default | — |
| PDF e fumetti | comprimi PDF con Ghostscript (tenuto solo se più piccolo), cartelle in `.cbz` verificati | comprimipdf.py, pdfc.py, folder2cbz.py |
| Analisi | peso per estensione, file più grandi, CSV | file-manager |
| Registro | storico e annullamento | — |

Campi del modello di Rinomina: `{nome}` `{ext}` `{cartella}` `{n}` `{data:%Y-%m-%d}` (scatto EXIF, se no data di modifica) `{mdata:%Y-%m-%d}` `{artista}` `{titolo}` `{album}` `{traccia:2}` `{anno}` (tag audio) `{autore}` `{titolo}` (epub, pdf). Ordine delle regole: modello, trova/sostituisci, pulizia, maiuscole, prefisso/suffisso, numerazione, estensione.

Collaudi: `strumenti\.venv\Scripts\python.exe -m unittest discover -s strumenti\tests` (cartelle temporanee, cestino e registro finti).

---

# Exe unico e sito

- **Compilare**: `strumenti\.venv\Scripts\python.exe strumenti\build.py`. Legge `VERSIONE` da `organizer_file.pyw`, fa i collaudi due volte (rossi = niente exe) e scrive `rilascio\Organizer-<versione>.exe` + `.sha256`. Dentro l'exe ci sono `organizer.ps1` e un `programmi.json` vuoto; la scheda Programmi crea `programmi.json` accanto all'exe.
- **Installatore** (dalla 0.10.0): `$env:ORGANIZER_FORME='file,cartella'` prima di `build.py` lascia anche il programma «a cartella» in `rilascio\cartella\Organizer`; poi `powershell -File windows\crea_installatore.ps1` lo chiude in `rilascio\Organizer-<versione>-setup.exe` + `.sha256` con Inno Setup, dentro un container (immagine fissata all'impronta: niente da installare sul PC). Lo script è `windows\installatore.iss`: installa per il solo utente in `%LOCALAPPDATA%\Programs\Organizer`, senza permessi da amministratore; voce nel menu Start, icona sul desktop a scelta, le stesse 27 lingue. Togliendolo dalle app di Windows spariscono anche la voce «Apri con Organizer» e i controlli pianificati che lanciavano quell'exe; impostazioni e registro delle mosse restano, e nella cartella resta `programmi.json` (l'elenco dei programmi scritto dall'utente).
- **Versione nuova**: cambiare `VERSIONE` in `strumenti\organizer_file.pyw`, compilare, copiare exe e `.sha256` in `sito\pubblico\download\`, aggiungere la versione in cima a `VERSIONI` di `sito\genera.py` (novità in italiano e inglese), poi `python sito\genera.py` (scrive le due pagine: mai modificarle a mano) e `docker compose up -d --build` alzando il tag `image:` in `docker-compose.yml`.
- **Aspetto**: sito e finestra hanno la stessa palette (menta `#0b7a5e` chiaro, `#2ee6a6` scuro). Finestra: menu laterale a sezioni (Strumenti file, Controllo, Automatico, Media, Sistema) e pulsanti arrotondati disegnati con Pillow in `strumenti\interfaccia.py` (le schede del Notebook restano, nascoste); colori da `strumenti\tema.py` (ttk clam, scelta salvata in `%LOCALAPPDATA%\organizer\impostazioni.json`, al primo avvio segue Windows). Sito: `stile.css` (neon animati, temi), `anima.js` (tema prima del disegno, cambio con sfocatura, comparse allo scorrimento); con «movimento ridotto» tutto fermo.
- **Sito**: https://master-organizer.multiutility.space, un container nginx senza root e in sola lettura (`docker-compose.yml`, `sito\Dockerfile`). I file di `sito\pubblico\` sono copiati dentro l'immagine: ogni modifica = `docker compose up -d --build`. Solo GET/HEAD; 404 propria anche per 403/405; nessun IP letto o registrato (quindi niente limiti per IP: dalle raffiche protegge Cloudflare); intestazioni di sicurezza in `sito\nginx\intestazioni.conf` (CSP senza inline: stile in `stile.css`, animazioni in `anima.js`).
- **Base nginx**: mainline fissata al digest. Ogni immagine nuova si scansiona con Trivy e Grype insieme prima di metterla in rete.

---

# Linux (Ubuntu, Debian, Arch)

Stessa finestra, stesso codice. Differenze: la scheda **Programmi** installa con `apt` (Debian, Ubuntu e derivate), `dnf` (Fedora, RHEL, AlmaLinux), `zypper` (openSUSE) o `pacman` (Arch e derivate), riconosciuti da `/etc/os-release`; la password la chiede `pkexec`. Elenco in `~/.local/share/organizer/programmi_linux.json` (anche registri e impostazioni stanno lì):
```json
{ "programmi": [ { "nome": "VLC", "apt": "vlc", "dnf": "vlc", "zypper": "vlc", "pacman": "vlc" } ] }
```
I nomi dei pacchetti passano da una lista bianca (`core/pacchetti_linux.py`): finiscono in un comando eseguito come root. Cestino = quello del desktop (freedesktop, via send2trash); Ghostscript = `gs` (pacchetto `ghostscript`).

**Compilare** (tutto in Docker, niente sull'host): `powershell -File linux\build_linux.ps1`.
1. immagine `organizer_build_linux:22.04` (Ubuntu 22.04 = glibc 2.35): collaudi due volte con schermo finto, `rilascio\Organizer-<v>-linux-x86_64` e `organizer_<v>_amd64.deb` (`linux/crea_pacchetti.sh`);
2. `archlinux:base-devel`: `organizer-<v>-1-x86_64.pkg.tar.zst` da `linux/PKGBUILD.in` (`linux/crea_arch.sh`, makepkg da utente normale, `!strip`: strip rompe i binari PyInstaller);
3. immagine `organizer_build_appimage:alma8` (AlmaLinux 8 = glibc 2.28, `linux/Dockerfile.appimage`): `rilascio\Organizer-<v>-x86_64.AppImage` (`linux/crea_appimage.sh`). Python 3.12 di python-build-standalone, appimagetool e la «testa» statica dell'AppImage sono scaricati con l'impronta SHA-256 fissata nel Dockerfile. La testa è statica: l'AppImage non chiede libfuse2 al sistema;
4. prova su sistemi puliti: i pacchetti su Ubuntu 22.04, Debian 12, Ubuntu 24.04 e Arch (`linux/prova_linux.sh`: installa e apre la finestra 10 secondi); l'AppImage su Debian 10, Ubuntu 20.04, AlmaLinux 8, openSUSE Leap 15.6, Fedora, Ubuntu 24.04 e Arch (`linux/prova_appimage.sh`: un comando senza finestra, poi la finestra 10 secondi). `-SenzaProve` lo salta.

L'AppImage gira da glibc 2.28 in su (Debian 10, Ubuntu 20.04, RHEL 8 e simili); pacchetti e file unico da glibc 2.35 (Ubuntu 22.04+, Debian 12+, Arch). Un controllo pianificato da un'AppImage rilancia il file `.AppImage` (`$APPIMAGE`), non la cartella temporanea dove si è montata. Sul sito: copiare i file e i loro `.sha256` in `sito\pubblico\download\`, `python sito\genera.py` (il blocco Linux compare da solo quando i file ci sono).

---

# Scheda Media (0.3.0; Linux dalla 0.5.1)

«Cosa»: film e serie, musica, audiolibri, libri, fumetti e manga, foto. «Azione»:
- **riordina in cartelle** (annullabile dal Registro, mai sovrascrive, stesso disco): film `Titolo (Anno)/`, serie `Serie/Season 01/Serie - S01E02`, musica `Artista/Album (Anno)/02 - Titolo` (dai tag), audiolibri `Autore/Titolo/`, libri `Autore/Titolo/Titolo - Autore`, fumetti `Serie/Serie v01` o `#012`, foto `2024/2024-05/`;
- **dati e copertine da internet**: TMDB (chiave dell'utente, in `impostazioni.json`, mai nell'exe), MusicBrainz + Cover Art Archive, Open Library, AniList (solo manga). Esce solo il titolo cercato. Spuntati solo gli abbinamenti col titolo identico; «Cambia abbinamento» per gli altri. File esistenti mai toccati, salvo `ComicInfo.xml` nei `.cbz` (archivio nuovo, originale al Cestino);
- **controllo raccolta** (cosa manca, numeri saltati, doppioni) e **info tecniche**: solo lettura, esportabili in CSV.

Codice: `core/media.py` (video), `core/tmdb.py`, `core/raccolte.py`, `core/online.py`; collaudi `tests/test_media.py` (senza rete). Non fa: fumetti occidentali online (ComicVine vuole una chiave), trailer.

**Licenza:** GPL-3.0-or-later (`LICENSE`), obbligata da mutagen. Progetto open source fatto con Claude (`README.md`). Il sorgente è pubblico: la GPL lo chiede a chi distribuisce gli exe.

---

# Scheda Tag (0.4.0, copertine e PDF/EPUB dalla 0.5.0; Linux dalla 0.5.1)

mp3, m4a/m4b, flac, ogg/opus, wv, mpc, tta (libreria mutagen). Campi: titolo, artista, artista album, album, anno, traccia, disco, genere, compositore, commento.
**Copertina** (jpg/png, massimo 10 MB; mp3, flac, ogg/opus, m4a/m4b): solo quella davanti, le altre immagini restano.
**PDF**: titolo, autore, oggetto, parole chiave. **EPUB**: titolo, autore, descrizione, argomento, data. Il file si riscrive; l'originale intero resta in `%LOCALAPPDATA%\organizer\registro\originali` (non si svuota da solo). PDF cifrati o firmati ed EPUB firmati non si toccano. I metadati XMP dei PDF non vengono aggiornati.
- **Leggi la cartella**, spunta i file, scegli l'operazione: *scrivi i campi* (campo vuoto = non toccare, `<vuoto>` = cancella il tag), *dal nome del file* (modello come `{artist} - {title}`), *numera le tracce* (per cartella, ordine naturale, anche `3/12`).
- **Anteprima** mostra vecchio -> nuovo; **Esegui** scrive solo i campi che cambiano su una copia accanto, la rilegge e solo allora la mette al posto dell'originale; scrive il Registro.
- **Annulla dal Registro**: rimette i valori di prima (PDF/EPUB: il file identico), ma non tocca un file cambiato dopo.
- Non fa: wav/aiff/wma, tag di video.

Codice: `core/tag.py`, `core/copertina.py`, `core/documenti.py`; collaudi `tests/test_tag.py`.

# Riga di comando e schede nuove (0.9.0)

Lo stesso programma con argomenti gira senza finestra (su Windows nel terminale che lo lancia):

```
organizer duplicati contenuto|nome|cartelle|ebook|foto <cartella> [--applica]
organizer duplicati confronto <A da tenere> <B da liberare> [--applica]
organizer integrita <cartella> [--a-fondo] [--applica]
organizer pulizia tieni|data|vuote <cartella> ...
organizer sposta raccogli|az|estensione <sorgente> <destinazione> [--copia] [--applica]
organizer confronta <A> <B> [--copia-in-a|--copia-in-b] [--applica]
organizer analisi <cartella> [--csv file]    organizer spazio <cartella>
organizer osserva <cartella> <destinazione> [--regola estensione|az|raccogli] [--automatico] [--una-volta]
organizer pianifica aggiungi --ora 03:00 -- integrita <cartella>   (elenco, togli, ultimo)
organizer storico    organizer annulla <registro.json> [--solo 0,2]
```

Senza `--applica` mostra solo l'anteprima e non tocca niente; con `--applica` agisce (sempre Cestino, mai cancellazione
definitiva). `--json` prima del comando dà l'uscita per gli script. Codici di uscita: 0 ok, 1 errori durante l'azione, 2 uso sbagliato.

Schede nuove: **Integrità** (file rotti o troncati), **Confronto** (due cartelle per percorso, copia i mancanti senza sovrascrivere),
**Spazio** (mappa a riquadri), **Osserva** (cartella guardata: avviso, o sposta da solo con registro), **Pianifica** (controlli
giornalieri: Utilità di pianificazione su Windows, timer systemd utente su Linux; di norma solo anteprima; sui doppioni esatti, se scelto e confermato dalla finestra, anche Cestino, spostamento o eliminazione automatica).
Il **Registro** rimette dal Cestino i file mandati dalla Pulizia, dai Duplicati e dall'Integrità (tutti o solo alcuni).
Duplicati ha anche i modi: ebook (stesso libro in più formati), doppioni della seconda cartella già nella prima, foto simili.

---

# Novità 0.10.0: funzioni, impostazioni, lingue

Schede nuove: **Impronte** (salva e verifica gli SHA-256 di una cartella), **Archivi** (estrae o comprime in blocco: zip e tar
da solo, 7z e rar se c'è 7-Zip; rifiuta gli archivi che scrivono fuori dalla cartella), **Nomi problematici** (percorsi troppo
lunghi, punto o spazio in fondo, nomi riservati di Windows, file vuoti), **Immagini** (converte, ridimensiona, toglie i dati
personali; HEIC in lettura), **Impostazioni** (lingua, ricorda i campi, avviso di versione, voce «Apri con Organizer» nel menu
delle cartelle, profili). In Confronto c'è lo **specchio** (rende B uguale ad A; i file in più di B vanno nel Cestino solo se
lo chiedi), in Sposta lo smistamento delle **foto per data** dello scatto, in Programmi gli **aggiornamenti**. Ogni tabella si
esporta in CSV; una cartella si può trascinare sulla finestra; ogni sezione ha le sue preimpostazioni.

```
organizer confronta <A> <B> --specchio [--togli-extra] [--applica]
organizer archivi estrai|comprimi <cartella> [--applica]
organizer immagini <cartella> [--formato jpg|png|webp] [--lato N] [--dati tieni|...] [--applica]
organizer nomi <cartella> [--vuoti] [--applica]
organizer impronte crea|verifica <cartella>
organizer sposta data <sorgente> <destinazione> [--applica]
organizer apri <cartella>          (apre la finestra su quella cartella: lo usa il menu di Esplora file)
```

**Avviso di versione**: una volta al giorno il programma legge `https://master-organizer.multiutility.space/versione.json` (lo scrive
`sito\genera.py`: ultima versione e SHA-256 dei file). Niente redirect, risposta al massimo di 4 KB, si spegne nelle
Impostazioni; nei collaudi `ORGANIZER_SENZA_RETE=1`.

**Lingue del programma** (27: italiano più 26 traduzioni). I testi nel codice sono in italiano dentro `T("...")`
(`core\lingua.py`); le traduzioni stanno in `strumenti\lingue\<codice>.json` ({testo italiano: traduzione}); se un testo
manca vale l'inglese, poi l'italiano. La lingua: variabile `ORGANIZER_LINGUA`, poi le Impostazioni, poi quella del sistema.
Dopo aver aggiunto o cambiato un testo:

```
cd strumenti
.venv\Scripts\python.exe lingue_strumento.py estrai      (riscrive lingue\_chiavi.json)
.venv\Scripts\python.exe lingue_strumento.py mancanti    (lingue\_delta.json: solo i testi nuovi da tradurre)
.venv\Scripts\python.exe lingue_strumento.py aggiungi <codice>   (unisce lingue\_delta_<codice>.json e controlla)
.venv\Scripts\python.exe lingue_strumento.py controlla
```

I menu a tendina mostrano le voci tradotte ma `get()` restituisce sempre la voce italiana scritta nel codice (classe
`Scelta`): i confronti nel codice non dipendono dalla lingua. I collaudi girano in italiano (`ORGANIZER_LINGUA=it`, lo
mette `build.py`); `tests\test_lingue.py` controlla cataloghi, finestra in inglese, russo e cinese, e il sito.

**Lingue del sito** (le stesse 27). Italiano e inglese sono in `sito\genera.py` e `sito\legale.py`; le altre in
`sito\lingue\<codice>.json`, traduzioni dell'inglese con la stessa forma, usate solo se passano il controllo (stessi tag
HTML, stessi segnaposto, niente `<` `>` `&` in più):

```
cd sito
python lingue_sito.py esporta        (lingue\_it.json e lingue\_en.json: il riferimento per chi traduce)
python lingue_sito.py controlla
python genera.py                     (una lingua con errori viene saltata e nominata)
```

Le pagine legali tradotte dicono che fa fede il testo italiano. Il menu delle lingue è un `<details>`, senza JavaScript.
