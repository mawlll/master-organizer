# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Dati e copertine da fonti libere senza chiave: MusicBrainz + Cover Art Archive (musica),
Open Library (libri e audiolibri), AniList (manga). Escono solo titolo e autore cercati.
Mai sovrascritti i file già presenti; ComicInfo.xml dentro un .cbz crea un archivio nuovo e
l'originale va nel Cestino.
"""
import json
import re
import time
import urllib.parse
import urllib.request
import uuid
import zipfile
from pathlib import Path
from xml.etree import ElementTree as ET

from .raccolte import IMMAGINI, Elemento, _comicinfo, _copertina
from .sicuro import cestino, metti_senza_sovrascrivere, rinomina_esclusiva
from .lingua import T

AGENTE = "Organizer/0.3 (https://master-organizer.multiutility.space)"     # chiesto da MusicBrainz: nessun dato personale
HOST_OK = ("musicbrainz.org", "coverartarchive.org", "archive.org", "openlibrary.org", "graphql.anilist.co",
           "anilist.co")
TETTO = 25 * 1024 * 1024
_ultima = {}


def _consentito(url: str) -> bool:
    u = urllib.parse.urlsplit(url)
    h = (u.hostname or "").lower()
    return u.scheme == "https" and any(h == x or h.endswith("." + x) for x in HOST_OK)


class _Redirezioni(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        newurl = newurl.replace("http://", "https://", 1)
        if not _consentito(newurl):
            return None
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def scarica(url: str, corpo: dict | None = None) -> bytes:
    if not _consentito(url):
        raise ValueError(T("indirizzo non consentito"))
    host = urllib.parse.urlsplit(url).hostname
    attesa = _ultima.get(host, 0) + (1.1 if host == "musicbrainz.org" else 0.4) - time.monotonic()
    if attesa > 0:
        time.sleep(attesa)
    intest = {"User-Agent": AGENTE, "Accept": "application/json, image/*"}
    dati = None
    if corpo is not None:
        intest["Content-Type"] = "application/json"
        dati = json.dumps(corpo).encode()
    try:
        apri = urllib.request.build_opener(_Redirezioni)
        with apri.open(urllib.request.Request(url, data=dati, headers=intest), timeout=30) as r:
            risposta = r.read(TETTO + 1)
    except urllib.error.HTTPError as e:
        raise ValueError(T("{0} ha risposto {1}").format(host, e.code)) from None
    except (urllib.error.URLError, TimeoutError, OSError):
        raise ValueError(T("{0} non raggiungibile").format(host)) from None
    finally:
        _ultima[host] = time.monotonic()
    if len(risposta) > TETTO:
        raise ValueError(T("risposta troppo grande"))
    return risposta


def _json(url, corpo=None) -> dict:
    return json.loads(scarica(url, corpo))


def _senza_html(s: str) -> str:
    return re.sub(r"<[^>]+>", "", re.sub(r"<br\s*/?>", "\n", s or "")).strip()


# --- ricerca: [{id, titolo, autore, anno, ...}] ------------------------------------------

def cerca(e: Elemento) -> list[dict]:
    if e.tipo == "musica":
        pulito = lambda s: re.sub(r'["\\]', " ", s)
        q = f'releasegroup:"{pulito(e.album)}"' + ((" AND artist:\"{0}\"").format(pulito(e.autore)) if e.autore else "")
        r = _json("https://musicbrainz.org/ws/2/release-group?" +
                  urllib.parse.urlencode({"query": q, "fmt": "json", "limit": 10}))
        return [{"id": g["id"], "titolo": g.get("title", ""), "anno": g.get("first-release-date", "")[:4],
                 "autore": ", ".join(a.get("name", "") for a in g.get("artist-credit", [])),
                 "genere": g.get("primary-type", "")} for g in r.get("release-groups", [])]
    if e.tipo in ("libri", "audiolibri"):
        titolo = e.album if e.tipo == "audiolibri" else e.titolo
        p = {"title": titolo, "limit": 10, "fields": "key,title,author_name,first_publish_year,cover_i,subject"}
        if e.autore:
            p["author"] = e.autore
        r = _json("https://openlibrary.org/search.json?" + urllib.parse.urlencode(p))
        return [{"id": d["key"], "titolo": d.get("title", ""), "autore": ", ".join(d.get("author_name", [])[:3]),
                 "anno": str(d.get("first_publish_year", "")), "copertina": d.get("cover_i"),
                 "generi": d.get("subject", [])[:8]} for d in r.get("docs", [])]
    if e.tipo == "fumetti":
        q = (("query($s:String){Page(perPage:10){media(search:$s,type:MANGA){id title{romaji english} startDate{year} description genres volumes coverImage{extraLarge large} staff(perPage:3){nodes{name{full}}}}}}"))
        r = _json("https://graphql.anilist.co", {"query": q, "variables": {"s": e.album}})
        out = []
        for m in ((r.get("data") or {}).get("Page") or {}).get("media") or []:
            t = m.get("title") or {}
            out.append({"id": m["id"], "titolo": t.get("english") or t.get("romaji") or "",
                        "anno": str((m.get("startDate") or {}).get("year") or ""),
                        "autore": ", ".join(n["name"]["full"] for n in (m.get("staff") or {}).get("nodes", [])),
                        "trama": _senza_html(m.get("description")), "generi": m.get("genres", []),
                        "copertina": (m.get("coverImage") or {}).get("extraLarge")})
        return out
    raise ValueError(T("per questo tipo non ci sono fonti online"))


# --- scrittura -------------------------------------------------------------------------------

def _nuovo(dest: Path, dati: bytes, nuovi: list):
    if dest.exists():
        return
    tmp = dest.with_name(f".orgtmp_{uuid.uuid4().hex[:10]}")
    try:
        tmp.write_bytes(dati)
        rinomina_esclusiva(tmp, dest)
        nuovi.append(dest.name)
    except FileExistsError:
        pass
    finally:
        if tmp.exists():
            tmp.unlink()


def _immagine(url: str, dest: Path, nuovi: list):
    if dest.exists():
        return
    try:
        dati = scarica(url)
    except ValueError:
        return                                     # copertina che non c'e': non e' un errore
    if dati[:3] == b"\xff\xd8\xff" or dati[:8] == b"\x89PNG\r\n\x1a\n":
        _nuovo(dest, dati, nuovi)


def _testo(v) -> str:
    return "".join(c for c in str(v) if c in "\n\t" or ord(c) >= 32)


def _xml(radice: ET.Element) -> bytes:
    ET.indent(radice)
    return ET.tostring(radice, encoding="utf-8", xml_declaration=True)


def opf(c: dict, trama: str) -> bytes:
    dc = "http://purl.org/dc/elements/1.1/"
    ET.register_namespace("dc", dc)
    r = ET.Element("package", {"xmlns": "http://www.idpf.org/2007/opf", "version": "2.0"})
    m = ET.SubElement(r, "metadata")
    for nome, valore in [("title", c["titolo"]), ("creator", c["autore"]), ("date", c["anno"]),
                         ("description", trama), *[("subject", g) for g in c.get("generi", [])]]:
        if valore:
            ET.SubElement(m, f"{{{dc}}}{nome}").text = _testo(valore)
    return _xml(r)


def comicinfo(c: dict, e: Elemento) -> bytes:
    r = ET.Element("ComicInfo")
    campi = [("Series", c["titolo"]), ("Year", c["anno"]), ("Writer", c["autore"]), ("Summary", c.get("trama", "")),
             ("Genre", ", ".join(c.get("generi", []))), ("Manga", "Yes")]
    if e.numero is not None:
        campi.insert(1, ("Volume" if e.volume else "Number", f"{e.numero:g}"))
    for nome, valore in campi:
        if valore:
            ET.SubElement(r, nome).text = _testo(valore)
    return _xml(r)


def metti_comicinfo(cbz: Path, xml: bytes) -> bool:
    """Archivio nuovo con ComicInfo.xml, verificato; l'originale va nel Cestino."""
    if cbz.suffix.lower() != ".cbz" or _comicinfo(cbz):
        return False
    tmp = cbz.with_name(f".orgtmp_{uuid.uuid4().hex[:10]}.cbz")
    try:
        with zipfile.ZipFile(cbz) as vecchio, zipfile.ZipFile(tmp, "w", zipfile.ZIP_STORED) as nuovo:
            voci = [i for i in vecchio.infolist() if i.filename.lower() != "comicinfo.xml"]
            for i in voci:
                nuovo.writestr(i, vecchio.read(i))
            nuovo.writestr("ComicInfo.xml", xml)
        with zipfile.ZipFile(tmp) as z:
            if z.testzip() is not None or len(z.namelist()) != len(voci) + 1:
                raise OSError(T("archivio nuovo non verificato"))
        cestino(cbz, ripristinabile=False)
        metti_senza_sovrascrivere(tmp, cbz)
        return True
    except zipfile.BadZipFile:
        raise ValueError(T("archivio rotto: {0}").format(cbz.name)) from None
    finally:
        if tmp.exists():
            tmp.unlink()


def scarica_dati(e: Elemento, c: dict, da_solo: bool) -> list[str]:
    """Scrive dati e copertina per il candidato scelto. da_solo = nella cartella c'è solo
    questo libro (allora metadata.opf/cover.jpg, altrimenti col nome del file)."""
    nuovi: list[str] = []
    cartella = e.file.parent
    if e.tipo == "musica":
        r = ET.Element("album")
        for nome, valore in (("title", c["titolo"]), ("artist", c["autore"]), ("year", c["anno"]),
                             ("musicbrainzreleasegroupid", c["id"])):
            if valore:
                ET.SubElement(r, nome).text = _testo(valore)
        _nuovo(cartella / "album.nfo", _xml(r), nuovi)
        if not _copertina(cartella) and re.fullmatch(r"[0-9a-f-]{36}", c["id"]):
            _immagine(f"https://coverartarchive.org/release-group/{c['id']}/front-500", cartella / "cover.jpg", nuovi)
    elif e.tipo in ("libri", "audiolibri"):
        trama = ""
        if re.fullmatch(r"/works/OL\d+W", c["id"]):
            d = _json(f"https://openlibrary.org{c['id']}.json").get("description", "")
            trama = d.get("value", "") if isinstance(d, dict) else d
        base = None if da_solo else e.file.stem
        _nuovo(cartella / (f"{base}.opf" if base else "metadata.opf"), opf(c, trama), nuovi)
        ha = any((cartella / f"{base}{x}").exists() for x in IMMAGINI) if base else _copertina(cartella)
        if not ha and isinstance(c.get("copertina"), int):
            _immagine(f"https://covers.openlibrary.org/b/id/{c['copertina']}-L.jpg",
                      cartella / (f"{base}.jpg" if base else "cover.jpg"), nuovi)
    elif e.tipo == "fumetti":
        if metti_comicinfo(e.file, comicinfo(c, e)):
            nuovi.append(T("ComicInfo.xml in {0}").format(e.file.name))
        if da_solo and c.get("copertina"):
            _immagine(c["copertina"], cartella / "cover.jpg", nuovi)
    return nuovi
