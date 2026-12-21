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
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CARTELLA = Path(os.environ.get("SEGNALAZIONI", "/var/segnalazioni"))
MASSIMO = 256 * 1024
QUANTE = 5000
AL_GIORNO = 500  # un giorno di spazzatura non deve occupare tutto
BYTE = 200 * 1024 * 1024
GIORNI = 180
LETTERE = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"  # senza quelle che si confondono dettandole
BLOCCO = threading.Lock()


def pulito(testo):
    """Senza caratteri di controllo ne' segni che cambiano verso alla scrittura."""
    testo = testo.replace("\r\n", "\n").replace("\r", "\n")
    return "".join(c for c in testo if c in "\n\t" or unicodedata.category(c) not in ("Cc", "Cf", "Cs", "Co"))


def pota():
    """Toglie quelle piu' vecchie di GIORNI e i resti di una scrittura interrotta; vero se c'e' posto."""
    ora, quante, oggi, byte = time.time(), 0, 0, 0
    for f in CARTELLA.iterdir():
        s = f.stat()
        eta = ora - s.st_mtime
        if eta > GIORNI * 86400 or (f.name.startswith(".") and eta > 3600):
            f.unlink(missing_ok=True)
        else:
            quante, oggi, byte = quante + 1, oggi + (eta < 86400), byte + s.st_size
    return quante < QUANTE and oggi < AL_GIORNO and byte < BYTE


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
        if self.path != "/segnala" or not (quanto.isascii() and quanto.isdigit()) or not 0 < int(quanto) <= MASSIMO:
            self.close_connection = True
            return self.rispondi(400)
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

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    threading.Thread(target=ogni_giorno, daemon=True).start()
    ThreadingHTTPServer(("0.0.0.0", 8080), Chi).serve_forever()
