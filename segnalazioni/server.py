# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Riceve le segnalazioni di Master Organizer («Segnala un problema»): un testo per richiesta, un
file per testo. Sta dietro nginx, che pone i limiti di grandezza, tempo e frequenza; qui nessun
indirizzo si legge ne' si scrive. Quello che arriva lo scrive chiunque: si salva e basta, non si
interpreta mai.
"""
import json
import os
import secrets
import threading
import time
import unicodedata
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CARTELLA = Path(os.environ.get("SEGNALAZIONI", "/var/segnalazioni"))
MASSIMO = 256 * 1024
MASSIMA_FOTO = 2 * 1024 * 1024
MINUTI_FOTO = 10
QUANTE = 5000
AL_GIORNO = 500  # un giorno di spazzatura non deve occupare tutto
BYTE = 200 * 1024 * 1024
BYTE_FOTO = 400 * 1024 * 1024  # a parte: le schermate non tolgono il posto ai testi
GIORNI = 180
LETTERE = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"  # senza quelle che si confondono dettandole
BLOCCO = threading.Lock()
# l'avviso a chi sviluppa: solo se ci sono il token di un bot e la chat (file segnalazioni.env, fuori dal repo)
TOKEN = os.environ.get("TELEGRAM_TOKEN", "")
CHAT = os.environ.get("TELEGRAM_CHAT", "")
TELEGRAM = os.environ.get("TELEGRAM_API", "https://api.telegram.org")
AVVISI_ORA = 10
avvisati = []


def pulito(testo):
    """Senza caratteri di controllo ne' segni che cambiano verso alla scrittura."""
    testo = testo.replace("\r\n", "\n").replace("\r", "\n")
    return "".join(c for c in testo if c in "\n\t" or unicodedata.category(c) not in ("Cc", "Cf", "Cs", "Co"))


def pota(foto=False):
    """Toglie quelle piu' vecchie di GIORNI e i resti di una scrittura interrotta; vero se c'e' posto
    per un altro testo (o per un'altra schermata)."""
    ora, quante, oggi, byte = time.time(), 0, 0, 0
    for f in CARTELLA.iterdir():
        s = f.stat()
        eta = ora - s.st_mtime
        if eta > GIORNI * 86400 or (f.name.startswith(".") and eta > 3600):
            f.unlink(missing_ok=True)
        elif (f.suffix == ".png") == foto:
            quante, oggi, byte = quante + 1, oggi + (eta < 86400), byte + s.st_size
    return quante < QUANTE and oggi < AL_GIORNO and byte < (BYTE_FOTO if foto else BYTE)


def ogni_giorno():
    while True:
        try:
            with BLOCCO:
                pota()
        except OSError as e:
            print(f"ERRORE: pulizia non riuscita: {type(e).__name__}", flush=True)
        time.sleep(86400)


def salva(testo):
    """Il numero della segnalazione, o None se non c'e' piu' posto."""
    with BLOCCO:
        ora = time.time()
        if not pota():
            print("ERRORE: segnalazione rifiutata, non c'e' piu' posto", flush=True)
            return None
        numero = "".join(secrets.choice(LETTERE) for _ in range(6))
        nome = time.strftime("%Y-%m-%d_%H%M%S", time.gmtime(ora)) + f"_{numero}"
        provvisorio = CARTELLA / f".{nome}"
        try:
            with open(provvisorio, "x", encoding="utf-8") as f:
                f.write(testo + "\n")
            provvisorio.rename(CARTELLA / f"{nome}.txt")
        except OSError:
            provvisorio.unlink(missing_ok=True)
            raise
        return numero


def salva_foto(numero, png):
    """La schermata di una segnalazione appena arrivata: una sola. Falso se non si accetta."""
    if len(numero) != 6 or not all(c in LETTERE for c in numero) or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        return False
    with BLOCCO:
        testi = list(CARTELLA.glob(f"*_{numero}.txt"))
        if not testi or time.time() - testi[0].stat().st_mtime > MINUTI_FOTO * 60:
            return False
        if not pota(foto=True):
            print("ERRORE: schermata rifiutata, non c'e' piu' posto", flush=True)
            return False
        foto = testi[0].with_suffix(".png")
        if foto.exists():
            return False
        provvisorio = CARTELLA / f".{foto.name}"
        try:
            with open(provvisorio, "wb") as f:
                f.write(png)
            provvisorio.rename(foto)
        except OSError:
            provvisorio.unlink(missing_ok=True)
            raise
        return True


def avvisa(numero):
    """Solo il numero, mai il testo: quello che scrive chiunque non esce da qui. L'indirizzo contiene
    il token, quindi di un errore si scrive solo il tipo."""
    ora = time.time()
    with BLOCCO:
        avvisati[:] = [q for q in avvisati if ora - q < 3600]
        if not (TOKEN and CHAT) or len(avvisati) >= AVVISI_ORA:
            return
        avvisati.append(ora)
    dati = json.dumps({"chat_id": CHAT, "text": f"Master Organizer: nuova segnalazione {numero}"}).encode()
    try:
        richiesta = urllib.request.Request(f"{TELEGRAM}/bot{TOKEN}/sendMessage", dati, {"Content-Type": "application/json"})
        urllib.request.urlopen(richiesta, timeout=15).close()
    except Exception as e:  # noqa: BLE001 - l'avviso non deve mai far perdere una segnalazione
        print(f"ERRORE: avviso non partito: {type(e).__name__}", flush=True)


class Chi(BaseHTTPRequestHandler):
    timeout = 15
    server_version = "Organizer"
    sys_version = ""

    def rispondi(self, codice, **cosa):
        corpo = json.dumps(cosa).encode()
        self.send_response(codice)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(corpo)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(corpo)

    def do_GET(self):
        if self.path != "/salute":
            return self.rispondi(404)
        # pieno o non leggibile = container «unhealthy»: qualcuno se ne accorge
        try:
            with BLOCCO:
                bene = pota()
        except OSError:
            bene = False
        self.rispondi(200 if bene else 503)

    def do_POST(self):
        quanto = self.headers.get("Content-Length", "")
        strada, _, domanda = self.path.partition("?")
        massimo = MASSIMA_FOTO if strada == "/segnala/foto" else MASSIMO
        if strada not in ("/segnala", "/segnala/foto") or not (quanto.isascii() and quanto.isdigit()) or not 0 < int(quanto) <= massimo:
            self.close_connection = True
            return self.rispondi(400)
        if strada == "/segnala/foto":
            try:
                bene = salva_foto(domanda.removeprefix("numero="), self.rfile.read(int(quanto)))
            except OSError as e:
                print(f"ERRORE: schermata non salvata: {type(e).__name__} {e.errno}", flush=True)
                bene = False
            return self.rispondi(200 if bene else 400)
        try:
            testo = pulito(self.rfile.read(int(quanto)).decode("utf-8")).strip()
        except UnicodeDecodeError:
            return self.rispondi(400)
        if not testo.startswith("Master Organizer"):
            return self.rispondi(400)
        try:
            numero = salva(testo)
        except OSError as e:
            print(f"ERRORE: segnalazione non salvata: {type(e).__name__} {e.errno}", flush=True)
            numero = None
        if numero is None:
            return self.rispondi(503)
        print(f"segnalazione {numero}, {len(testo)} caratteri", flush=True)
        self.rispondi(200, numero=numero)
        threading.Thread(target=avvisa, args=(numero,), daemon=True).start()

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    threading.Thread(target=ogni_giorno, daemon=True).start()
    ThreadingHTTPServer(("0.0.0.0", 8080), Chi).serve_forever()
