# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Testi legali del sito (informativa privacy e cookie, note legali), IT e EN.
Progetto anonimo, non commerciale e open source: solo lo pseudonimo e il contatto su GitHub.
Non sono un parere legale: se il sito diventa commerciale vanno rifatti.
Il sito vero si genera col generatore Rust (`organizer-sito genera`), da `testi.json`.
"""
TITOLARE = "mawlll"
CONTATTO = "https://github.com/mawlll/master-organizer/issues"
AGGIORNATO = {"it": "10 dicembre 2026", "en": "10 December 2026"}
AGGIORNATO_ISO = "2026-12-10"                      # per le lingue che non scrivono la data per esteso
ETICHETTA_AGGIORNATO = {"it": "Aggiornato il", "en": "Last updated"}
# sulle pagine legali tradotte: quale testo vale in caso di dubbio
FA_FEDE = {"it": "", "en": "This page is a translation: if it differs from the Italian text, the "
                           "<a href=\"/privacy.html\">Italian version</a> prevails."}

NOMI = {"it": {"privacy": ("privacy.html", "Privacy e cookie"), "note": ("note-legali.html", "Note legali")},
        "en": {"privacy": ("privacy.html", "Privacy and cookies"), "note": ("legal.html", "Legal notice")}}

AVVISO_PIEDE = {
    "it": "Software gratuito fornito «così com'è», senza garanzie. Non affiliato a Microsoft, alle distribuzioni "
          "Linux né alle fonti di dati citate; i marchi sono dei rispettivi titolari.",
    "en": "Free software provided \"as is\", without warranty. Not affiliated with Microsoft, Linux distributions or "
          "the data sources mentioned; trademarks belong to their owners.",
}

# [(titolo, [paragrafi o liste])]; una lista diventa un elenco puntato
PRIVACY = {
 "it": [
  ("Titolare del trattamento", [f"{TITOLARE}. Contatto: {CONTATTO}.",
   "Questa informativa è resa ai sensi degli articoli 13 e 14 del Regolamento (UE) 2016/679 (GDPR) e del "
   "D.Lgs. 196/2003 come modificato dal D.Lgs. 101/2018."]),
  ("Cosa raccoglie il sito", ["Il sito è fatto di pagine statiche: non ha registrazione, moduli, newsletter, "
   "pubblicità, statistiche di visita né profilazione. Non carica risorse da altri siti.",
   ["Registro degli accessi del server: <strong>disattivato</strong>.",
    "Registro degli errori del server: può annotare l'indirizzo IP e la richiesta quando qualcosa va storto o "
    "quando un limite di frequenza viene superato. È tenuto a rotazione entro 15 MB complessivi e serve solo alla "
    "sicurezza e al funzionamento. Base giuridica: legittimo interesse (art. 6, par. 1, lett. f).",
    "Se ci scrivi, trattiamo il tuo indirizzo e il contenuto del messaggio per risponderti, e li conserviamo non "
    "oltre 12 mesi dalla chiusura della richiesta (art. 6, par. 1, lett. f)."]]),
  ("Fornitore di rete", ["Il traffico passa dalla rete di Cloudflare, Inc., che per consegnare e proteggere le "
   "pagine tratta l'indirizzo IP e i dati tecnici della richiesta come responsabile del trattamento e può impostare "
   "cookie strettamente necessari alla sicurezza. I dati possono essere trattati negli Stati Uniti sulla base del "
   "quadro UE-USA per la protezione dei dati (Data Privacy Framework) e delle clausole contrattuali tipo. "
   "Informativa: <a href=\"https://www.cloudflare.com/privacypolicy/\" rel=\"noreferrer\">cloudflare.com/privacypolicy</a>."]),
  ("Cookie e memoria del browser", ["Il sito non usa cookie propri. Se cambi tema, il browser ricorda la scelta "
   "nella sua memoria locale (voce <code>organizer-tema</code>, valore «chiaro» o «scuro»): resta sul tuo "
   "dispositivo, non viene inviata a nessuno e si cancella dalle impostazioni del browser.",
   "È uno strumento tecnico richiesto da te: non serve il consenso (art. 122 del D.Lgs. 196/2003 e Linee guida del "
   "Garante sui cookie del 10 giugno 2021), per questo non c'è un banner."]),
  ("Il programma Organizer", ["Il programma lavora sul tuo computer: non ha account né telemetria e non invia "
   "niente al titolare. Registri di annullamento e impostazioni (compresa la tua chiave TMDB) restano nella tua "
   "cartella utente. Si collega a internet solo in questi casi:",
   ["avviso di versione nuova: al massimo una volta al giorno il programma legge da questo sito un piccolo file "
    "(<code>versione.json</code>) per sapere se è uscita una versione più recente. Non invia dati né "
    "identificativi: il sito riceve solo l'indirizzo IP e il numero di versione del programma, come per ogni "
    "visita, alle condizioni scritte sopra. Si spegne dalle Impostazioni del programma; non scarica e non installa niente;",
    "scheda Programmi: winget (Microsoft) oppure apt/pacman scaricano i programmi scelti e cercano gli aggiornamenti, quando lo chiedi;",
    "scheda Media, dati e copertine, quando lo chiedi: il titolo e l'autore cercati, insieme al tuo indirizzo IP, arrivano a TMDB, "
    "MusicBrainz, Cover Art Archive (Internet Archive), Open Library (Internet Archive) o AniList, ciascuno con la "
    "propria informativa; alcuni sono fuori dall'Unione europea.",
    "sezione Spotify, solo se colleghi un profilo: il programma parla con Spotify (accounts.spotify.com e "
    "api.spotify.com) con la tua app e il tuo Client ID, per leggere le tue playlist e la tua libreria e, solo quando "
    "chiedi un import, per scriverle sul profilo scelto. Il login resta cifrato sul tuo computer e le copie in CSV "
    "nella cartella che scegli; al titolare non arriva niente. Il permesso si toglie da spotify.com/account/apps. "
    "Vale l'informativa di Spotify; alcuni dati possono essere trattati fuori dall'Unione europea."]]),
  ("I tuoi diritti", ["Puoi chiedere accesso, rettifica, cancellazione, limitazione, portabilità e opporti al "
   "trattamento (articoli 15-22 del GDPR) scrivendo al contatto sopra. Puoi presentare reclamo al "
   "<a href=\"https://www.garanteprivacy.it/\" rel=\"noreferrer\">Garante per la protezione dei dati personali</a> "
   "o all'autorità del tuo Paese. Non ci sono decisioni automatizzate né profilazione.",
   "Il conferimento dei dati tecnici è necessario per ricevere le pagine. Il sito non si rivolge ai minori di 14 "
   "anni e non raccoglie consapevolmente loro dati."]),
 ],
 "en": [
  ("Data controller", [f"{TITOLARE}. Contact: {CONTATTO}.",
   "This notice is given under Articles 13 and 14 of Regulation (EU) 2016/679 (GDPR) and Italian Legislative "
   "Decree 196/2003 as amended by Decree 101/2018."]),
  ("What the site collects", ["The site is made of static pages: no accounts, forms, newsletters, advertising, "
   "visit statistics or profiling. It loads nothing from other sites.",
   ["Server access log: <strong>disabled</strong>.",
    "Server error log: it may record the IP address and the request when something fails or a rate limit is "
    "exceeded. It rotates within 15 MB in total and is used only for security and operation. Legal basis: "
    "legitimate interest (Art. 6(1)(f)).",
    "If you write to us, we process your address and message to answer, and keep them no longer than 12 months "
    "after the request is closed (Art. 6(1)(f))."]]),
  ("Network provider", ["Traffic goes through the network of Cloudflare, Inc., which processes the IP address and "
   "technical request data as a processor to deliver and protect the pages, and may set cookies strictly necessary "
   "for security. Data may be processed in the United States under the EU-US Data Privacy Framework and standard "
   "contractual clauses. Notice: <a href=\"https://www.cloudflare.com/privacypolicy/\" rel=\"noreferrer\">"
   "cloudflare.com/privacypolicy</a>."]),
  ("Cookies and browser storage", ["The site sets no cookies of its own. If you switch theme, your browser remembers "
   "the choice in local storage (<code>organizer-tema</code>, value \"chiaro\" or \"scuro\"): it stays on your "
   "device, is sent to no one and can be deleted from the browser settings.",
   "It is a technical tool you asked for, so no consent is required (Art. 122 of Decree 196/2003 and the Italian "
   "Authority's cookie guidelines of 10 June 2021); that is why there is no banner."]),
  ("The Organizer program", ["The program works on your computer: no account, no telemetry, nothing is sent to the "
   "controller. Undo logs and settings (including your TMDB key) stay in your user folder. It connects to the "
   "internet only in these cases:",
   ["new-version notice: at most once a day the program reads a small file from this site "
    "(<code>versione.json</code>) to learn whether a newer version is out. It sends no data and no identifiers: "
    "the site only receives the IP address and the program's version number, as for any visit, under the terms "
    "written above. It can be turned off in the program's Settings; it downloads and installs nothing;",
    "Apps section: winget (Microsoft) or apt/pacman download the apps you picked and look for updates, when you ask;",
    "Media section, details and artwork, when you ask: the searched title and author, with your IP address, reach TMDB, MusicBrainz, "
    "Cover Art Archive (Internet Archive), Open Library (Internet Archive) or AniList, each under its own privacy "
    "notice; some are outside the European Union.",
    "Spotify section, only if you link a profile: the program talks to Spotify (accounts.spotify.com and "
    "api.spotify.com) with your own app and Client ID, to read your playlists and library and, only when you ask "
    "for an import, to write them to the chosen profile. The login stays encrypted on your computer and the CSV "
    "copies in the folder you choose; nothing reaches the controller. The permission is removed at "
    "spotify.com/account/apps. Spotify's privacy notice applies; some data may be processed outside the European Union."]]),
  ("Your rights", ["You may ask for access, rectification, erasure, restriction, portability and object to "
   "processing (Articles 15-22 GDPR) by writing to the contact above. You may lodge a complaint with the "
   "<a href=\"https://www.garanteprivacy.it/\" rel=\"noreferrer\">Italian Data Protection Authority</a> or the "
   "authority of your country. There is no automated decision-making or profiling.",
   "Technical data is necessary to receive the pages. The site is not aimed at children under 14 and does not "
   "knowingly collect their data."]),
 ],
}

NOTE = {
 "it": [
  ("Chi cura il sito", [f"{TITOLARE}. Contatto: {CONTATTO}.",
   "Progetto personale, gratuito e non commerciale: niente vendite, abbonamenti, pubblicità o donazioni; il "
   "titolare non agisce come impresa e non ha partita IVA per questa attività."]),
  ("Licenza del software", ["Organizer è software libero: GNU General Public License, versione 3 o successive "
   "(<a href=\"/download/LICENSE.txt\">testo completo</a>). Le librerie incluse mantengono le loro licenze: mutagen "
   "(GPL-2.0-or-later), pypdf e send2trash (BSD-3-Clause), Pillow (MIT-CMU), pymediainfo (MIT), MediaInfo "
   "(BSD-2-Clause). Il codice sorgente sarà pubblicato su GitHub; fino ad allora si può chiedere al contatto sopra.",
   "Il programma è stato scritto con Claude, il modello di intelligenza artificiale di Anthropic, sotto la "
   "direzione del titolare."]),
  ("Nessuna garanzia e responsabilità", ["Il software è fornito «così com'è», senza garanzie esplicite o implicite, "
   "comprese quelle di idoneità a uno scopo (articoli 15 e 16 della GPL-3.0). Rinomina, sposta, modifica archivi e "
   "installa programmi: <strong>fai una copia dei file importanti prima di usarlo</strong> e controlla l'anteprima.",
   "Nei limiti consentiti dalla legge il titolare non risponde di perdite di dati o danni derivanti dall'uso. Restano "
   "fermi i casi di dolo o colpa grave (art. 1229 del codice civile) e i diritti inderogabili dei consumatori."]),
  ("Contenuti, diritti d'autore e marchi", ["Usa il programma solo su file che hai diritto di possedere e "
   "gestire (L. 633/1941). Organizer non scarica film, musica, libri o fumetti e non aggira protezioni. Copertine, "
   "trame e dati scaricati appartengono ai rispettivi titolari e sono soggetti alle condizioni delle fonti.",
   "This product uses the TMDB API but is not endorsed or certified by TMDB.",
   "Windows e Microsoft Store sono marchi di Microsoft; gli altri nomi e marchi sono dei rispettivi titolari. "
   "Nessuna affiliazione o approvazione è sottintesa."]),
  ("Download e sicurezza", ["Gli eseguibili non hanno firma digitale: confronta l'impronta SHA-256 pubblicata "
   "accanto a ogni file. Per segnalare una vulnerabilità scrivi al contatto sopra: indica versione, passi e "
   "conseguenze, senza pubblicare i dettagli prima di una correzione.",
   "Trattandosi di software libero non commerciale, non è un prodotto immesso sul mercato ai sensi del "
   "Regolamento (UE) 2024/2847 (Cyber Resilience Act)."]),
  ("Accessibilità, collegamenti, legge applicabile", ["Il sito è pensato per l'uso da tastiera, con contrasti "
   "conformi al livello AA e animazioni disattivate se il sistema chiede movimento ridotto; segnalaci i problemi.",
   "Non rispondiamo dei contenuti dei siti esterni collegati. Si applica la legge italiana; per i consumatori resta "
   "competente il giudice del luogo di residenza o domicilio."]),
 ],
 "en": [
  ("Who runs the site", [f"{TITOLARE}. Contact: {CONTATTO}.",
   "A personal, free, non-commercial project: no sales, subscriptions, advertising or donations."]),
  ("Software license", ["Organizer is free software: GNU General Public License, version 3 or later "
   "(<a href=\"/download/LICENSE.txt\">full text</a>). Bundled libraries keep their own licenses: mutagen "
   "(GPL-2.0-or-later), pypdf and send2trash (BSD-3-Clause), Pillow (MIT-CMU), pymediainfo (MIT), MediaInfo "
   "(BSD-2-Clause). The source code will be published on GitHub; until then it can be requested at the contact above.",
   "The program was written with Claude, Anthropic's AI model, under the owner's direction."]),
  ("No warranty and liability", ["The software is provided \"as is\", without express or implied warranties, "
   "including fitness for a purpose (sections 15 and 16 of the GPL-3.0). It renames, moves, rewrites archives and "
   "installs programs: <strong>back up important files first</strong> and check the preview.",
   "To the extent permitted by law the owner is not liable for data loss or damage arising from use. Wilful "
   "misconduct, gross negligence (Art. 1229 of the Italian Civil Code) and mandatory consumer rights are unaffected."]),
  ("Content, copyright and trademarks", ["Use the program only on files you are entitled to own and manage. "
   "Organizer downloads no movies, music, books or comics and circumvents no protection. Artwork, plots and data "
   "downloaded belong to their owners and are subject to each source's terms.",
   "This product uses the TMDB API but is not endorsed or certified by TMDB.",
   "Windows and Microsoft Store are Microsoft trademarks; other names and marks belong to their owners. No "
   "affiliation or endorsement is implied."]),
  ("Downloads and security", ["Executables are not digitally signed: compare the SHA-256 fingerprint published next "
   "to each file. To report a vulnerability write to the contact above with version, steps and impact, and do not "
   "publish details before a fix.",
   "As non-commercial free software it is not a product placed on the market under Regulation (EU) 2024/2847 "
   "(Cyber Resilience Act)."]),
  ("Accessibility, links, applicable law", ["The site works with the keyboard, meets AA contrast and stops "
   "animations when the system asks for reduced motion; tell us about problems.",
   "We are not responsible for external sites we link. Italian law applies; consumers keep the courts of their place "
   "of residence."]),
 ],
}
