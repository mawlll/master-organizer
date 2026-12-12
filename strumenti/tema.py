# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Tema chiaro e scuro della finestra, con la stessa palette del sito (master-organizer.multiutility.space).
Base ttk 'clam' (l'unica che lascia colorare tutto); accento menta come i neon del sito.
"""
import ctypes
import json
import os
import subprocess
import sys
import tkinter as tk
from tkinter import font as tkfont
from tkinter import ttk

PALETTE = {
    "chiaro": dict(fondo="#f4f6f7", carta="#ffffff", campo="#ffffff", testo="#1b2025", tenue="#59636c",
                   muto="#646d75", linea="#c6ced5", accento="#0b7a5e", accento_testo="#ffffff",
                   accento_su="#08664f", selezione="#cdeee3", premuto="#d2d9df",
                   errore="#b42318", ok="#0f7a5e",
                   # contrasto: bordi dei campi, cursori delle barre, pulsanti, intestazioni
                   bordo="#8f99a3", barra="#9aa4ad", barra_su="#6f7a85", pulsante="#e2e7eb",
                   testata="#e8ecef", fascia="#eef2f4"),
    "scuro": dict(fondo="#0e1114", carta="#161a1f", campo="#1b2026", testo="#e6eaed", tenue="#a1aab2",
                  muto="#8a939b", linea="#363e47", accento="#2ee6a6", accento_testo="#06140f",
                  accento_su="#62f0c0", selezione="#1b4a3c", premuto="#2c333b",
                  errore="#ff7b72", ok="#2ee6a6",
                  bordo="#56606b", barra="#4f5964", barra_su="#717c88", pulsante="#232a31",
                  testata="#1e2329", fascia="#20262d"),
}


def tema_di_windows() -> str:
    """Tema del sistema: registro su Windows, aspetto del Mac, GNOME/GTK su Linux. Nel dubbio chiaro."""
    if sys.platform == "darwin":
        return _tema_mac()
    if os.name != "nt":
        return _tema_linux()
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") as k:
            return "chiaro" if winreg.QueryValueEx(k, "AppsUseLightTheme")[0] else "scuro"
    except OSError:
        return "chiaro"


def _tema_mac() -> str:
    """AppleInterfaceStyle vale «Dark» solo con l'aspetto scuro; col chiaro la chiave non c'e'."""
    try:
        r = subprocess.run(["defaults", "read", "-g", "AppleInterfaceStyle"], capture_output=True,
                           text=True, timeout=5)
    except (OSError, subprocess.SubprocessError):
        return "chiaro"
    return "scuro" if r.returncode == 0 and r.stdout.strip().lower() == "dark" else "chiaro"


def _tema_linux() -> str:
    if "dark" in os.environ.get("GTK_THEME", "").lower():
        return "scuro"
    for chiave in ("color-scheme", "gtk-theme"):
        try:
            r = subprocess.run(["gsettings", "get", "org.gnome.desktop.interface", chiave],
                               capture_output=True, text=True, timeout=3)
            if "dark" in r.stdout.lower():
                return "scuro"
        except (OSError, subprocess.TimeoutExpired):
            break
    return "chiaro"


def leggi_scelta(cartella) -> str:
    try:
        t = json.loads((cartella / "impostazioni.json").read_text(encoding="utf-8")).get("tema")
        return t if t in PALETTE else tema_di_windows()
    except (OSError, ValueError):
        return tema_di_windows()


def leggi_valore(cartella, chiave: str) -> str:
    try:
        return str(json.loads((cartella / "impostazioni.json").read_text(encoding="utf-8")).get(chiave) or "")
    except (OSError, ValueError):
        return ""


def salva_scelta(cartella, nome: str):
    salva_valore(cartella, "tema", nome)


def salva_valore(cartella, chiave: str, valore: str):
    f = cartella / "impostazioni.json"
    try:
        dati = json.loads(f.read_text(encoding="utf-8"))
    except FileNotFoundError:
        dati = {}
    except ValueError:                             # rotto: si tiene una copia, poi si riparte
        os.replace(f, f.with_suffix(".rotto"))
        dati = {}
    # altri OSError (file occupato): si rilancia, mai sovrascrivere chiave TMDB e altro
    if not isinstance(dati, dict):
        dati = {}
    dati[chiave] = valore
    tmp = f.with_name(f"impostazioni.{os.getpid()}.tmp")     # mai un file scritto a meta'
    tmp.write_text(json.dumps(dati), encoding="utf-8")
    if os.name != "nt":
        tmp.chmod(0o600)                           # c'e' la chiave TMDB dell'utente
    os.replace(tmp, f)


def barra_titolo_scura(root: tk.Tk, scura: bool):
    """Barra del titolo di Windows 10/11 scura o chiara (DWMWA_USE_IMMERSIVE_DARK_MODE).
    Su Linux la barra la disegna il gestore delle finestre: niente da fare."""
    if os.name != "nt":
        return
    try:
        hwnd = ctypes.windll.user32.GetParent(root.winfo_id())
        valore = ctypes.c_int(1 if scura else 0)
        for attributo in (20, 19):                 # 20 = Windows 11 e 10 20H1+, 19 = 10 piu' vecchi
            if ctypes.windll.dwmapi.DwmSetWindowAttribute(hwnd, attributo, ctypes.byref(valore), 4) == 0:
                break
    except Exception:
        pass


def applica(root: tk.Tk, nome: str) -> dict:
    p = PALETTE[nome]
    s = ttk.Style(root)
    s.theme_use("clam")
    for n in ("TkDefaultFont", "TkTextFont", "TkMenuFont", "TkHeadingFont"):
        if os.name == "nt":
            tkfont.nametofont(n).configure(family="Segoe UI", size=10)
        elif sys.platform == "darwin":
            tkfont.nametofont(n).configure(size=13)        # sul Mac 10 punti sono minuscoli
        else:
            tkfont.nametofont(n).configure(size=10)        # carattere del sistema
    try:
        riga = tkfont.nametofont("TkDefaultFont").metrics("linespace") + 12
    except tk.TclError:                            # sistema senza caratteri configurati
        riga = 28
    root.configure(bg=p["fondo"])

    s.configure(".", background=p["fondo"], foreground=p["testo"], fieldbackground=p["campo"],
                bordercolor=p["linea"], lightcolor=p["fondo"], darkcolor=p["fondo"], troughcolor=p["linea"],
                focuscolor=p["accento"], selectbackground=p["selezione"], selectforeground=p["testo"],
                insertcolor=p["testo"], arrowcolor=p["tenue"])
    s.configure("TFrame", background=p["fondo"])
    s.configure("TLabel", background=p["fondo"], foreground=p["testo"])
    s.configure("Nota.TLabel", foreground=p["tenue"])
    s.configure("Titolo.TLabel", foreground=p["testo"], font=("TkDefaultFont", 15, "bold"))
    s.configure("Ok.TLabel", foreground=p["ok"])
    s.configure("Errore.TLabel", foreground=p["errore"])

    s.configure("TButton", background=p["pulsante"], foreground=p["testo"], bordercolor=p["bordo"],
                lightcolor=p["pulsante"], darkcolor=p["pulsante"], padding=(12, 4), relief="flat")
    # spento: resta un pulsante (stesso fondo), solo il testo si attenua
    s.map("TButton", background=[("disabled", p["pulsante"]), ("pressed", p["premuto"]), ("active", p["premuto"])],
          foreground=[("disabled", p["muto"])], bordercolor=[("focus", p["accento"]), ("active", p["tenue"])],
          lightcolor=[("pressed", p["premuto"]), ("active", p["premuto"])],
          darkcolor=[("pressed", p["premuto"]), ("active", p["premuto"])])
    s.configure("Pericolo.TButton", background=p["pulsante"], foreground=p["errore"], bordercolor=p["errore"],
                lightcolor=p["pulsante"], darkcolor=p["pulsante"])
    s.map("Pericolo.TButton", background=[("pressed", p["premuto"]), ("active", p["premuto"])],
          foreground=[("disabled", p["muto"])], bordercolor=[("disabled", p["bordo"])])
    s.configure("Accento.TButton", background=p["accento"], foreground=p["accento_testo"],
                bordercolor=p["accento"], lightcolor=p["accento"], darkcolor=p["accento"])
    s.map("Accento.TButton", background=[("pressed", p["accento"]), ("active", p["accento_su"])],
          bordercolor=[("active", p["accento_su"])], lightcolor=[("active", p["accento_su"])],
          darkcolor=[("active", p["accento_su"])], foreground=[("disabled", p["muto"])])

    for w in ("TEntry", "TCombobox"):
        s.configure(w, fieldbackground=p["campo"], foreground=p["testo"], bordercolor=p["bordo"],
                    lightcolor=p["campo"], darkcolor=p["campo"], background=p["carta"], padding=(6, 3))
        s.map(w, bordercolor=[("focus", p["accento"])], lightcolor=[("focus", p["accento"])],
              fieldbackground=[("readonly", p["campo"])], foreground=[("readonly", p["testo"])],
              selectbackground=[("readonly", p["campo"])], selectforeground=[("readonly", p["testo"])])
    root.option_add("*TCombobox*Listbox.background", p["carta"])
    root.option_add("*TCombobox*Listbox.foreground", p["testo"])
    root.option_add("*TCombobox*Listbox.selectBackground", p["selezione"])
    root.option_add("*TCombobox*Listbox.selectForeground", p["testo"])
    root.option_add("*TCombobox*Listbox.font", "TkDefaultFont")
    root.option_add("*Toplevel.background", p["fondo"])       # finestre secondarie col fondo del tema

    s.configure("TCheckbutton", background=p["fondo"], foreground=p["testo"], indicatorbackground=p["campo"],
                indicatorforeground=p["accento_testo"], indicatorcolor=p["campo"], upperbordercolor=p["muto"],
                lowerbordercolor=p["muto"], padding=(0, 2))
    s.map("TCheckbutton", background=[("active", p["fondo"])],
          indicatorbackground=[("selected", p["accento"])], indicatorcolor=[("selected", p["accento"])])

    s.configure("TNotebook", background=p["fondo"], bordercolor=p["linea"], tabmargins=(0, 0, 0, 0))
    s.layout("TNotebook.Tab", [])                       # schede nascoste: scelta dal menu laterale
    s.configure("TNotebook.Tab", background=p["testata"], foreground=p["tenue"], bordercolor=p["linea"],
                lightcolor=p["testata"], padding=(14, 6))
    s.map("TNotebook.Tab", background=[("selected", p["carta"]), ("active", p["premuto"])],
          foreground=[("selected", p["testo"])], lightcolor=[("selected", p["accento"])],
          bordercolor=[("selected", p["linea"])], expand=[("selected", (0, 2, 0, 0))])

    s.configure("Treeview", background=p["carta"], fieldbackground=p["carta"], foreground=p["testo"],
                bordercolor=p["bordo"], lightcolor=p["carta"], darkcolor=p["carta"], rowheight=riga)
    s.map("Treeview", background=[("selected", p["selezione"])], foreground=[("selected", p["testo"])])
    s.configure("Treeview.Heading", background=p["testata"], foreground=p["testo"], bordercolor=p["linea"],
                lightcolor=p["testata"], darkcolor=p["testata"], relief="flat", padding=(6, 5))
    s.map("Treeview.Heading", background=[("active", p["premuto"])])

    s.configure("TProgressbar", background=p["accento"], troughcolor=p["linea"], bordercolor=p["linea"],
                lightcolor=p["accento"], darkcolor=p["accento"], thickness=6)
    for o in ("Vertical", "Horizontal"):
        # cursore ben distinto dalla guida: prima era quasi dello stesso colore
        s.configure(f"{o}.TScrollbar", background=p["barra"], troughcolor=p["testata"], bordercolor=p["linea"],
                    lightcolor=p["barra"], darkcolor=p["barra"], arrowcolor=p["testo"], gripcount=0,
                    arrowsize=14)
        s.map(f"{o}.TScrollbar", background=[("pressed", p["barra_su"]), ("active", p["barra_su"])],
              lightcolor=[("active", p["barra_su"])], darkcolor=[("active", p["barra_su"])])
    barra_titolo_scura(root, nome == "scuro")
    return p
