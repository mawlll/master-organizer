# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Avviso di versione nuova: al massimo una volta al giorno legge un piccolo file dal sito
(`versione.json`) e dice se c'e' una versione piu' recente. Non manda niente: nessun dato,
nessun identificativo; il sito vede solo quello che vede di ogni visita. Si spegne dalle
Impostazioni. Non scarica e non installa: mostra versione, pagina e impronta SHA-256."""
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request

from . import impostazioni

INDIRIZZO = "https://master-organizer.multiutility.space/versione.json"
PAGINA = "https://master-organizer.multiutility.space/"
TETTO = 4096
OGNI = 24 * 3600
VERSIONE_OK = re.compile(r"\d{1,3}\.\d{1,3}\.\d{1,3}")
SHA_OK = re.compile(r"[0-9a-f]{64}")


class _Niente(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):           # nessun rimando: il file sta li' o non c'e'
        return None


def numeri(v: str) -> tuple:
    return tuple(int(x) for x in v.split("."))


def piu_nuova(trovata: str, attuale: str) -> bool:
    try:
        return numeri(trovata) > numeri(attuale)
    except ValueError:
        return False


SISTEMI = ("windows", "linux", "mac-arm64", "mac-x86_64")


def chiave_sistema() -> str:
    """Quale impronta di versione.json vale per questo programma (i .dmg del Mac sono due)."""
    if sys.platform == "darwin":
        import platform
        return "mac-arm64" if platform.machine() == "arm64" else "mac-x86_64"
    if os.name == "nt":
        return "windows"
    return "linux"


def leggi_risposta(dati: bytes) -> dict | None:
    """{"versione", "sha256": {sistema: impronta}} se la risposta ha la forma attesa, senno' None.
    Tutto quello che non e' nella forma attesa si scarta: quel testo finisce a video."""
    try:
        d = json.loads(dati.decode("utf-8"))
    except (ValueError, UnicodeDecodeError):
        return None
    if not isinstance(d, dict) or not isinstance(d.get("versione"), str) or not VERSIONE_OK.fullmatch(d["versione"]):
        return None
    sha = d.get("sha256") if isinstance(d.get("sha256"), dict) else {}
    return {"versione": d["versione"],
            "sha256": {k: v for k, v in sha.items() if k in SISTEMI and isinstance(v, str)
                       and SHA_OK.fullmatch(v)}}


def scarica(attuale: str, timeout=6) -> dict | None:
    """Legge il file dal sito. None se non raggiungibile o non valido: mai un errore a video."""
    if os.environ.get("ORGANIZER_SENZA_RETE"):
        return None
    try:
        richiesta = urllib.request.Request(INDIRIZZO, headers={"User-Agent": f"Organizer/{attuale}",
                                                                "Accept": "application/json"})
        with urllib.request.build_opener(_Niente).open(richiesta, timeout=timeout) as r:
            dati = r.read(TETTO + 1)
    except (urllib.error.URLError, TimeoutError, OSError, ValueError):
        return None
    return leggi_risposta(dati) if len(dati) <= TETTO else None


def da_controllare(ora: float | None = None) -> bool:
    """True se l'avviso e' acceso e l'ultimo controllo e' piu' vecchio di un giorno."""
    if not impostazioni.generale("avviso_versione"):
        return False
    ultimo = impostazioni.leggi().get("ultimo_controllo")
    ora = time.time() if ora is None else ora
    return not isinstance(ultimo, (int, float)) or ora - ultimo >= OGNI or ultimo > ora


def controlla(attuale: str, forza=False) -> dict | None:
    """La versione nuova ({"versione", "sha256"}) o None. Segna l'ora del controllo."""
    if not forza and not da_controllare():
        return None
    r = scarica(attuale)
    try:
        impostazioni.metti("ultimo_controllo", int(time.time()))
    except OSError:
        pass
    return r if r and piu_nuova(r["versione"], attuale) else None
