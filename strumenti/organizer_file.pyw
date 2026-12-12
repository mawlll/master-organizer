# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
"""Organizer - strumenti file: rinomina in blocco, duplicati, sposta/smista, pulizia,
PDF, fumetti CBZ, analisi, registro con annullamento.

Regole: ogni azione mostra prima l'anteprima; si esegue solo quello che è spuntato;
le eliminazioni vanno nel Cestino; mai sovrascrivere; rinomine e spostamenti si annullano
dalla scheda Registro.
"""
import ctypes
import json
import os
import queue
import subprocess
import sys
import threading
import tkinter as tk
import webbrowser
from datetime import date, datetime
from pathlib import Path
from tkinter import filedialog, messagebox, simpledialog, ttk

sys.path.insert(0, str(Path(__file__).resolve().parent))
from core import lingua  # noqa: E402
lingua.imposta()
from core.lingua import T  # noqa: E402
from core import analisi, archivi, confronto, duplicati, ebook, esporta, foto, immagini, impostazioni, impronte, integrita, media, menu_esplora, nomi, online, osserva, pianifica, pdf_cbz, pulizia, raccolte, rinomina, sicuro, sposta, spazio, tag, tmdb, versione  # noqa: E402
import tema  # noqa: E402
from interfaccia import Navigazione, Pulsante, imposta_palette  # noqa: E402

VERSIONE = "0.10.0"
SI, NO = "☑", "☐"
NUMERICHE = {"dimensione", "peso", "quanti", "traccia"}   # allineate a destra
PERICOLO = ("Cestina gli spuntati", "Cestina i file spuntati")   # pulsanti in rosso tenue
INFORMAZIONI = T(
    "Organizer {0} - open source, licenza GPL-3.0-or-later (file LICENSE).\n"
    "Copyright (C) 2026 Organizer contributors. Scritto con Claude, di Anthropic.\n\n"
    "NESSUNA GARANZIA: fornito così com'è. Fai una copia dei file importanti e controlla l'anteprima.\n"
    "Usalo solo su file che hai diritto di gestire.\n\n"
    "PRIVACY: niente account né telemetria. Va in rete quando lo chiedi: winget/apt/pacman per installare, "
    "e per dati e copertine TMDB, MusicBrainz, Cover Art Archive, Open Library, AniList (ricevono il titolo "
    "cercato e il tuo indirizzo IP). Da solo, una volta al giorno, legge dal sito di Organizer il numero "
    "dell'ultima versione (il sito riceve il tuo indirizzo IP e la versione che usi); si spegne nelle "
    "Impostazioni.\n\n"
    "This product uses the TMDB API but is not endorsed or certified by TMDB.\n"
    "Informativa completa: https://master-organizer.multiutility.space/privacy.html")


def apri(percorso) -> None:
    """Apre file o cartella col programma predefinito del sistema."""
    if os.name == "nt":
        os.startfile(percorso)
    else:
        import subprocess
        subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", str(percorso)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def lista_est(testo: str) -> list[str]:
    return [t.strip() for t in testo.replace(";", ",").replace(" ", ",").split(",") if t.strip()]


def data_it(s: str) -> date:
    s = s.strip()
    for fmt in ("%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y"):
        try:
            return datetime.strptime(s, fmt).date()
        except ValueError:
            pass
    raise ValueError(T("data non valida: {0!r} (usa gg/mm/aaaa)").format(s))


# --- base delle schede -------------------------------------------------------------

A_CAPO = 420                                       # larghezza minima di una spiegazione prima di andare a capo


class Scelta(tk.StringVar):
    """Variabile di un menu a tendina: a video c'e' la voce tradotta, ma `get()` restituisce
    sempre la voce italiana scritta nel codice, cosi' i confronti non dipendono dalla lingua.
    Un testo scritto a mano (menu scrivibile) passa com'e'."""

    def __init__(self, voci):
        self.voci = list(voci)
        self.a_video = {x: T(x) for x in self.voci}
        self.dal_video = {t: x for x, t in self.a_video.items()}
        super().__init__(value=self.a_video[self.voci[0]])

    def get(self):
        t = super().get()
        return self.dal_video.get(t, t)

    def set(self, valore):
        super().set(self.a_video.get(valore, valore))


class Scheda(ttk.Frame):
    colonne: tuple = ()
    larghezze: tuple = ()
    FUORI_FIRMA = {"chiave"}                       # campi che non cambiano il piano (chiave TMDB)

    def __init__(self, app, nb, titolo):
        super().__init__(nb, padding=8)
        self.app = app
        nb.add(self, text=titolo)
        self.opzioni = ttk.Frame(self)
        self.opzioni.pack(fill="x")
        self.opzioni.columnconfigure(1, weight=1)
        self.riga = 0
        self.oggetti, self.attivi, self.bloccati = {}, set(), set()

    # campi
    def etichetta(self, testo, r=None):
        ttk.Label(self.opzioni, text=testo).grid(row=self.riga if r is None else r, column=0, sticky="w", padx=(0, 6), pady=2)

    # impostazioni salvate
    NON_SALVARE = {"chiave", "elenco"}             # chiave TMDB (ha il suo posto), file dell'elenco programmi

    def _campi(self):
        for nome, v in sorted(vars(self).items()):
            if nome in self.NON_SALVARE:
                continue
            for k, x in (v.items() if isinstance(v, dict) else [(None, v)]):
                if isinstance(x, tk.Variable):
                    yield (nome if k is None else f"{nome}/{k}"), x

    @staticmethod
    def _scelte_fisse(x):
        """Le voci (italiane) di un menu a tendina chiuso (non scrivibile), o None."""
        combo = getattr(x, "combo", None)
        if combo is None or str(combo.cget("state")) != "readonly":
            return None
        return list(getattr(x, "voci", None) or combo.cget("values"))

    NON_RICORDARE: set = set()                     # campi che nascono con un valore del giorno (una data)

    def valori(self, ricordo=False) -> dict:
        """I campi della sezione, da salvare. Un menu a tendina si salva come posizione della
        voce: resta valida anche cambiando lingua. `ricordo` = sono gli ultimi valori scritti
        alla chiusura: quelli che devono rinascere freschi (la data di oggi) restano fuori."""
        out = {}
        for nome, x in self._campi():
            if ricordo and nome in self.NON_RICORDARE:
                continue
            scelte = self._scelte_fisse(x)
            if scelte is None:
                out[nome] = x.get()
            elif x.get() in scelte:
                out[nome] = scelte.index(x.get())
        return out

    def metti_valori(self, d: dict, ricordo=False):
        """Rimette i campi salvati. Quello che non ha la forma attesa si lascia com'e'."""
        for nome, x in self._campi():
            if nome not in d or (ricordo and nome in self.NON_RICORDARE):
                continue
            v, scelte = d[nome], self._scelte_fisse(x)
            if scelte is not None:
                if isinstance(v, int) and not isinstance(v, bool) and 0 <= v < len(scelte):
                    x.set(scelte[v])
                    x.combo.event_generate("<<ComboboxSelected>>")
            elif isinstance(x, tk.BooleanVar):
                if isinstance(v, bool):
                    x.set(v)
            elif isinstance(v, str):
                x.set(v)

    def campo_cartella(self, testo):
        v = tk.StringVar()
        self.etichetta(testo)
        campo = ttk.Entry(self.opzioni, textvariable=v)
        campo.grid(row=self.riga, column=1, sticky="ew", pady=2)
        self.app.accetta_trascinamento(campo, v)
        Pulsante(self.opzioni, text=T("Sfoglia..."), command=lambda: self._sfoglia(v)).grid(row=self.riga, column=2, padx=4)
        self.riga += 1
        return v

    def _sfoglia(self, v):
        c = filedialog.askdirectory(initialdir=v.get() or None, mustexist=True)
        if c:
            v.set(os.path.normpath(c))

    def fila(self, testo=""):
        if testo:
            self.etichetta(testo)
        f = ttk.Frame(self.opzioni)
        f.grid(row=self.riga, column=1, columnspan=2, sticky="ew", pady=2)
        self.riga += 1
        return f

    @staticmethod
    def voce(padre, testo, larg=12, valore=""):
        if testo:
            ttk.Label(padre, text=testo).pack(side="left", padx=(0, 3))
        v = tk.StringVar(value=valore)
        ttk.Entry(padre, textvariable=v, width=larg).pack(side="left", padx=(0, 10))
        return v

    @staticmethod
    def spunta(padre, testo, valore=False):
        v = tk.BooleanVar(value=valore)
        ttk.Checkbutton(padre, text=testo, variable=v).pack(side="left", padx=(0, 10))
        return v

    @staticmethod
    def scelta(padre, testo, valori, larg=22, modificabile=False):
        if testo:
            ttk.Label(padre, text=testo).pack(side="left", padx=(0, 3))
        v = Scelta(valori)
        v.combo = ttk.Combobox(padre, textvariable=v, values=[v.a_video[x] for x in v.voci], width=larg,
                               state="normal" if modificabile else "readonly")
        v.combo.pack(side="left", padx=(0, 10))
        return v

    # tabella
    def tabella(self, pulsanti):
        barra = ttk.Frame(self)
        barra.pack(fill="x", pady=(8, 4))
        for i, (testo, cmd) in enumerate(pulsanti):
            stile = "Accento.TButton" if i == len(pulsanti) - 1 and len(pulsanti) > 1 else "TButton"
            if testo in {T(x) for x in PERICOLO}:            # azione che toglie: rosso tenue, mai il colore che invita
                stile = "Pericolo.TButton"
            Pulsante(barra, text=testo, command=cmd, style=stile).pack(side="left", padx=(0, 8))
        # spunte, esportazione e contatore stanno sotto la tabella: nella barra, con i pulsanti tradotti,
        # non restava posto e l'ultimo veniva coperto
        sotto = ttk.Frame(self)
        sotto.pack(side="bottom", fill="x", pady=(6, 0))
        Pulsante(sotto, text=T("Esporta CSV"), command=self.esporta_csv).pack(side="right", padx=(6, 0))
        Pulsante(sotto, text=T("Spunta tutto"), command=lambda: self._tutti(True)).pack(side="right")
        Pulsante(sotto, text=T("Togli spunte"), command=lambda: self._tutti(False)).pack(side="right", padx=6)
        self.conteggio = ttk.Label(sotto, text="", style="Nota.TLabel")
        self.conteggio.pack(side="left", padx=2)
        cont = ttk.Frame(self)
        cont.pack(fill="both", expand=True)
        cols = ("sel",) + self.colonne
        self.tree = ttk.Treeview(cont, columns=cols, show="headings", selectmode="extended")
        for c, w in zip(cols, (34,) + self.larghezze):
            self.tree.heading(c, text="" if c == "sel" else T(c))
            ancora = "center" if c == "sel" else ("e" if c in NUMERICHE else "w")
            self.tree.heading(c, anchor=ancora)
            self.tree.column(c, width=w, stretch=c != "sel", anchor=ancora)
        sb = ttk.Scrollbar(cont, orient="vertical", command=self.tree.yview)
        sbx = ttk.Scrollbar(cont, orient="horizontal", command=self.tree.xview)
        self.tree.configure(yscrollcommand=sb.set, xscrollcommand=sbx.set)
        self.tree.grid(row=0, column=0, sticky="nsew")
        sb.grid(row=0, column=1, sticky="ns")
        sbx.grid(row=1, column=0, sticky="ew")
        cont.rowconfigure(0, weight=1)
        cont.columnconfigure(0, weight=1)
        self.colora()
        self.tree.bind("<Double-1>", lambda e: self._inverti(self.tree.identify_row(e.y)))
        self.tree.bind("<space>", lambda e: [self._inverti(i) for i in self.tree.selection()])

    def spiegazioni_a_capo(self):
        """Le spiegazioni lunghe vanno a capo invece di uscire dalla finestra: in altre lingue sono
        piu' lunghe, e una finestra stretta le tagliava anche in italiano."""
        def lunghe(w):
            for c in w.winfo_children():
                # 24 caratteri: in cinese una frase intera ne ha pochi, e sono larghi il doppio
                lunga = c.winfo_class() == "TLabel" and len(str(c.cget("text"))) > 24
                if lunga and c.winfo_manager() in ("pack", "grid") and not int(str(c.cget("wraplength")) or 0):
                    yield c
                yield from lunghe(c)

        def lega(etichetta):
            etichetta.configure(wraplength=A_CAPO, justify="left")

            def adatta(_e=None):
                spazio = max(etichetta.master.winfo_width() - etichetta.winfo_x() - 6, A_CAPO // 3)
                if abs(spazio - int(str(etichetta.cget("wraplength")) or 0)) > 8:
                    etichetta.configure(wraplength=spazio)
            etichetta.master.bind("<Configure>", adatta, add="+")
        for e in list(lunghe(self)):
            lega(e)

    def colora(self):
        p = self.app.palette
        self.tree.tag_configure("problema", foreground=p["errore"])
        self.tree.tag_configure("tieni", foreground=p["ok"])
        self.tree.tag_configure("spento", foreground=p["muto"])
        self.tree.tag_configure("fascia", background=p["fascia"])     # gruppi alterni

    def esporta_csv(self):
        """L'elenco che si vede, com'e', in un file CSV."""
        righe = [self.tree.item(i, "values")[1:] for i in self.tree.get_children()]
        if not righe:
            messagebox.showinfo("Organizer", T("L'elenco è vuoto: niente da esportare."))
            return
        f = filedialog.asksaveasfilename(defaultextension=".csv", filetypes=[("CSV", "*.csv")],
                                         initialfile="organizer.csv")
        if not f:
            return
        try:
            n = esporta.scrivi_csv(f, [T(c) for c in self.colonne], righe)
        except OSError as e:
            self.app.mostra_errore(T("Esporta CSV"), e)
            return
        self.app.stato(T("{0} righe esportate in {1}").format(n, f))

    def svuota(self):
        self.tree.delete(*self.tree.get_children())
        self.oggetti.clear(), self.attivi.clear(), self.bloccati.clear()
        self._conta()
        # le opzioni con cui si e' avviato il lavoro che riempie l'elenco, non quelle di adesso:
        # cambiate mentre girava, l'elenco non le rispetta
        al_via = getattr(self.app, "firme_al_via", None)
        self.firma_anteprima = al_via[id(self)] if al_via and id(self) in al_via else self._firma()

    def _firma(self):
        """Valori di tutti i campi della scheda: se cambiano, l'elenco mostrato non vale piu'."""
        out = []
        for nome, v in sorted(vars(self).items()):
            if nome in self.FUORI_FIRMA:
                continue
            for x in (v.values() if isinstance(v, dict) else [v]):
                if isinstance(x, tk.Variable):
                    out.append((nome, str(x.get())))
        return tuple(out)

    def aggiungi(self, ogg, valori, attivo=True, tag="", bloccato=False, fascia=False):
        iid = str(len(self.oggetti))
        self.oggetti[iid] = ogg
        if attivo and not bloccato:
            self.attivi.add(iid)
        if bloccato:
            self.bloccati.add(iid)
        segno = "" if bloccato else (SI if iid in self.attivi else NO)
        tags = ((tag,) if tag else ()) + (("fascia",) if fascia else ())
        self.tree.insert("", "end", iid=iid, values=(segno,) + tuple(valori), tags=tags)
        self._conta()
        return iid

    def _inverti(self, iid):
        if not iid or iid in self.bloccati:
            return
        if iid in self.attivi:
            self.attivi.discard(iid)
        else:
            self.attivi.add(iid)
        self.tree.set(iid, "sel", SI if iid in self.attivi else NO)
        self._conta()

    def _tutti(self, si):
        for iid in self.oggetti:
            if iid in self.bloccati:
                continue
            (self.attivi.add if si else self.attivi.discard)(iid)
            self.tree.set(iid, "sel", SI if si else NO)
        self._conta()

    def _conta(self):
        self.conteggio.config(text=T("{0} spuntati su {1}").format(len(self.attivi), len(self.oggetti)))

    def scelti(self):
        """Gli spuntati, solo se le opzioni sono ancora quelle dell'anteprima."""
        if self.oggetti and getattr(self, "firma_anteprima", None) != self._firma():
            messagebox.showinfo("Organizer", T("Hai cambiato le opzioni dopo l'anteprima: rifalla prima di eseguire."))
            return []
        return [self.oggetti[i] for i in self.oggetti if i in self.attivi]

    def cartella_valida(self, v, nome=None) -> Path | None:
        nome = nome or T("cartella")
        p = Path(v.get().strip().strip('"'))
        if not v.get().strip() or not p.is_dir():
            messagebox.showwarning("Organizer", T("Scegli una {0} che esiste.").format(nome))
            return None
        return p


# --- Rinomina ------------------------------------------------------------------------

class SchedaRinomina(Scheda):
    colonne = ("nome attuale", "nome nuovo", "cartella", "nota")
    larghezze = (260, 300, 220, 160)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Rinomina")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("File"))
        self.sotto = self.spunta(f, T("anche sottocartelle"))
        self.est = self.voce(f, T("solo estensioni"), 18)
        self.ordine = self.scelta(f, T("ordine"), ["nome", "data", "dimensione"], 11)
        f = self.fila(T("Modello"))
        self.modello = self.voce(f, "", 40, "{nome}")
        ttk.Label(f, style="Nota.TLabel", text=T("{nome} {n} {cartella} {data:%Y-%m-%d} {artista} {titolo} {album} {traccia:2} {anno} {autore}")).pack(side="left")
        f = self.fila(T("Trova"))
        self.trova = self.voce(f, "", 24)
        self.sost = self.voce(f, T("sostituisci con"), 24)
        self.regex = self.spunta(f, T("regex"))
        self.distingui = self.spunta(f, T("distingui maiuscole"))
        f = self.fila(T("Pulisci"))
        self.accenti = self.spunta(f, T("togli accenti"))
        self.spazi = self.spunta(f, T("spazi doppi"))
        self.trattini = self.scelta(f, "", ["_ invariati", "_ diventano spazi", "spazi diventano _"], 18)
        self.togli = self.voce(f, T("togli caratteri"), 10)
        self.caso = self.scelta(f, T("maiuscole"), ["invariate", "minuscole", "maiuscole", "iniziali", "frase"], 10)
        f = self.fila(T("Aggiungi"))
        self.pre = self.voce(f, T("prefisso"), 14)
        self.suf = self.voce(f, T("suffisso"), 14)
        self.ext = self.scelta(f, T("estensione"), ["invariata", "minuscola", ".txt"], 10, modificabile=True)
        f = self.fila(T("Numera"))
        self.numera = self.scelta(f, "", ["no", "prefisso", "suffisso"], 9)
        self.n_da = self.voce(f, T("da"), 5, "1")
        self.n_passo = self.voce(f, T("passo"), 4, "1")
        self.n_cifre = self.voce(f, T("cifre"), 4, "3")
        self.n_sep = self.voce(f, T("separatore"), 4, " ")
        self.n_cart = self.spunta(f, T("ricomincia in ogni cartella"))
        self.tabella([(T("Anteprima"), self.anteprima), (T("Rinomina gli spuntati"), self.esegui)])

    def regole(self) -> rinomina.Regole:
        num = lambda v, d: int(v.get().strip() or d)
        ext = self.ext.get().strip()
        return rinomina.Regole(
            modello=self.modello.get() or "{nome}", trova=self.trova.get(), sostituisci=self.sost.get(),
            regex=self.regex.get(), maiuscole_trova=self.distingui.get(), togli_accenti=self.accenti.get(),
            spazi_puliti=self.spazi.get(),
            trattini_bassi={"_ diventano spazi": "a_spazi", "spazi diventano _": "a_trattini_bassi"}.get(self.trattini.get(), ""),
            togli_caratteri=self.togli.get(), caso="" if self.caso.get() == "invariate" else self.caso.get(),
            prefisso=self.pre.get(), suffisso=self.suf.get(),
            numera="" if self.numera.get() == "no" else self.numera.get(),
            numera_da=num(self.n_da, 1), numera_passo=num(self.n_passo, 1), numera_cifre=num(self.n_cifre, 3),
            numera_separatore=self.n_sep.get(), numera_per_cartella=self.n_cart.get(),
            estensione="" if ext == "invariata" else ext)

    def anteprima(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        try:
            r = self.regole()
        except ValueError:
            messagebox.showwarning("Organizer", T("Numerazione: da, passo e cifre devono essere numeri."))
            return
        sotto, est, ordine = self.sotto.get(), lista_est(self.est.get()), self.ordine.get()

        def lavoro(stop, av):
            return rinomina.anteprima(rinomina.elenca(c, sotto, est, ordine), r, stop, av)

        def fine(voci):
            self.svuota()
            for v in voci:
                tag = "problema" if v.problema else ("" if v.cambia else "spento")
                nota = v.problema or ("" if v.cambia else T("invariato"))
                self.aggiungi(v, (v.vecchio.name, v.nuovo, str(v.vecchio.parent), nota),
                              attivo=v.attivo, tag=tag, bloccato=bool(v.problema) or not v.cambia)
            cambiano = sum(1 for v in voci if v.attivo)
            self.app.stato(T("Anteprima: {0} file, {1} da rinominare.").format(len(voci), cambiano))

        self.app.in_fondo(T("Anteprima rinomina"), lavoro, fine)

    def esegui(self):
        voci = self.scelti()
        if not voci:
            messagebox.showinfo("Organizer", T("Niente di spuntato: fai prima l'anteprima."))
            return
        if not messagebox.askyesno(T("Rinomina"), T("Rinominare {0} file?\nSi può annullare dalla scheda Registro.").format(len(voci))):
            return
        for v in voci:
            v.attivo = True
        def fine(ris):
            n, _reg = ris
            self.app.stato(T("Rinominati {0} file. Annullabile dalla scheda Registro.").format(n))
            self.anteprima()
        self.app.in_fondo(T("Rinomina"), lambda stop, av: rinomina.esegui(voci, stop, av), fine)


# --- Duplicati -------------------------------------------------------------------------

class SchedaDuplicati(Scheda):
    colonne = ("gruppo", "file", "dimensione", "nota")
    larghezze = (120, 560, 90, 140)
    MODI = ["contenuto identico (sicuro)", "nome simile: x (1), x_compressed", "cartelle uguali fra due percorsi",
            "ebook: stesso titolo, formati diversi",
            "doppioni della seconda cartella già nella prima",
            "foto simili (stessa foto, risoluzione diversa)"]
    CRITERI = {"il più vecchio": "piu_vecchio", "il più recente": "piu_recente",
               "percorso più corto": "percorso_corto", "il più piccolo": "piu_piccolo",
               "il più grande": "piu_grande"}
    # solo per «nome simile»: chi resta fra originale e versione compressa
    COMPRESSA = {"l'originale": "originale", "la versione compressa": "compressa"}

    def __init__(self, app, nb):
        super().__init__(app, nb, "Duplicati")
        f = self.fila(T("Modo"))
        self.modo = self.scelta(f, "", self.MODI, 34)
        self.criterio = self.scelta(f, T("tieni"), list(self.CRITERI), 18)
        self.compressa = self.scelta(f, T("con x_compressed tieni"), list(self.COMPRESSA), 22)
        self.cartella = self.campo_cartella(T("Cartella"))
        self.cartella2 = self.campo_cartella(T("Seconda cartella"))
        f = self.fila(T("File"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        self.est = self.voce(f, T("solo estensioni"), 18)
        ttk.Label(f, style="Nota.TLabel", text=T("Gli spuntati vanno al Cestino, in verde il file da tenere")).pack(side="left")
        f = self.fila(T("Ebook"))                          # solo per «ebook: stesso titolo»
        self.formati = self.voce(f, T("formati, il preferito per primo"), 30, ", ".join(ebook.PREFERITI))
        self.fra_cartelle = self.spunta(f, T("anche fra cartelle diverse"))
        f = self.fila("")                                  # riga sua: tradotta, sulla stessa non entrava
        self.a_fondo = self.spunta(f, T("controllo a fondo (lento)"))
        f = self.fila(T("Foto"))                           # solo per «foto simili»
        self.soglia = self.voce(f, T("somiglianza 0-12 (più alto = più larga)"), 4, str(foto.SOGLIA))
        ttk.Label(f, style="Nota.TLabel", text=T("Guarda le foto affiancate prima di cestinare")).pack(side="left")
        self.gruppi = []
        self.tabella([(T("Cerca"), self.cerca), (T("Tieni il selezionato"), self.tieni_questo),
                      (T("Vedi le foto del gruppo"), self.vedi_foto),
                      (T("Cestina gli spuntati"), self.esegui)])

    def cerca(self):
        modo = self.MODI.index(self.modo.get())
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        c2 = self.cartella_valida(self.cartella2, T("seconda cartella")) if modo in (2, 4) else None
        formati = lista_est(self.formati.get()) if modo == 3 else None
        if modo == 3 and not formati:
            messagebox.showwarning("Organizer", T("Indica almeno un formato."))
            return
        fra, a_fondo = self.fra_cartelle.get(), self.a_fondo.get()
        try:
            soglia = int(self.soglia.get().strip() or foto.SOGLIA)
        except ValueError:
            messagebox.showwarning("Organizer", T("La somiglianza è un numero da 0 a 12."))
            return
        if modo in (2, 4) and not c2:
            return
        crit, sotto, est = self.CRITERI[self.criterio.get()], self.sotto.get(), lista_est(self.est.get())
        comp = self.COMPRESSA[self.compressa.get()]

        def lavoro(stop, av):
            if modo == 0:
                return duplicati.per_contenuto(c, sotto, est, crit, stop, av)
            if modo == 1:
                return duplicati.per_nome(c, sotto, est, crit, stop, av, comp)
            if modo == 3:
                return ebook.per_titolo(c, sotto, formati, not fra, a_fondo, stop, av)
            if modo == 4:
                return duplicati.fra_cartelle(c, c2, sotto, est, stop, av)
            if modo == 5:
                return foto.simili(c, sotto, est, soglia, stop, av)
            return duplicati.cartelle_doppie(c, c2, "primo", stop, av)

        def fine(gruppi):
            self.gruppi = gruppi
            self.mostra()
            peso = sum(g.dimensioni.get(p, 0) for g in gruppi for p in g.da_togliere)
            self.app.stato(T("{0} gruppi, {1} doppioni, {2} da liberare.").format(len(gruppi), sum(len(g.da_togliere) for g in gruppi), analisi.misura(peso)))

        self.app.in_fondo(T("Ricerca duplicati"), lavoro, fine)

    def mostra(self):
        self.svuota()
        for n, g in enumerate(self.gruppi, 1):
            for p in sorted(g.elementi, key=lambda x: x != g.tieni):
                tieni = p == g.tieni
                diverso = not tieni and p in g.diversi     # stesso nome, contenuto diverso
                if g.modo == "foto":
                    nota = (T("da tenere, ") if tieni else "") + g.note.get(p, "")
                elif tieni:
                    nota = T("da tenere")
                elif diverso:
                    nota = T("stesso formato: non toccato") if g.modo == "ebook" else T("contenuto diverso")
                else:
                    nota = g.note.get(p, "")
                self.aggiungi((g, p), (f"{n}", str(p), analisi.misura(g.dimensioni.get(p, 0)), nota),
                              attivo=not tieni and not diverso, fascia=n % 2 == 0,
                              tag="tieni" if tieni else ("problema" if diverso else ""), bloccato=tieni)

    def tieni_questo(self):
        sel = self.tree.selection()
        if len(sel) != 1:
            messagebox.showinfo("Organizer", T("Seleziona una riga sola: il file da tenere del suo gruppo."))
            return
        g, p = self.oggetti[sel[0]]
        if g.modo == "confronto":
            messagebox.showinfo(T("Duplicati"), T("In questo modo si tiene sempre il file della prima cartella."))
            return
        if p in g.diversi:
            messagebox.showinfo(T("Duplicati"), T("Questo file non è una copia identica: non può essere quello da tenere."))
            return
        if g.modo == "ebook" and p in g.note:
            messagebox.showinfo(T("Duplicati"), T("Questo file è rotto: non può essere quello da tenere."))
            return
        g.tieni = p
        if g.modo == "ebook":                       # lo stesso formato del nuovo tenuto non si tocca
            g.diversi = {q for q in g.elementi if q != p and q.suffix.lower() == p.suffix.lower()}
        firma = self.firma_anteprima               # stesso elenco: vale la firma della ricerca, non quella di ora
        self.mostra()
        self.firma_anteprima = firma

    def vedi_foto(self):
        """Le foto del gruppo selezionato, affiancate, con risoluzione e peso."""
        sel = self.tree.selection()
        if len(sel) != 1 or self.oggetti.get(sel[0]) is None:
            messagebox.showinfo("Organizer", T("Seleziona una riga del gruppo da guardare."))
            return
        g, _ = self.oggetti[sel[0]]
        if g.modo != "foto":
            messagebox.showinfo("Organizer", T("Serve solo per le foto simili."))
            return
        try:
            from PIL import Image, ImageTk
        except ImportError:
            messagebox.showwarning("Organizer", T("Anteprima non disponibile: manca Pillow."))
            return
        w = tk.Toplevel(self)
        w.title(T("Foto simili: gruppo {0}").format(g.chiave))
        w.configure(background=self.app.palette["fondo"])
        w._img = []
        for col, p in enumerate(g.elementi[:6]):
            try:
                with Image.open(p) as im:
                    im.draft("RGB", (480, 480))
                    im = im.convert("RGB")
                    im.thumbnail((300, 300))
                    t = ImageTk.PhotoImage(im)
            except Exception:                      # PIL alza di tutto sui file rotti
                t = None
            w._img.append(t)
            cella = ttk.Frame(w, padding=6)
            cella.grid(row=0, column=col, sticky="n")
            ttk.Label(cella, image=t, text=T("non si legge") if t is None else "").pack()
            ttk.Label(cella, text=(T("DA TENERE\n") if p == g.tieni else "") + f"{g.note.get(p, '')}  "
                      f"{analisi.misura(g.dimensioni.get(p, 0))}\n{p.name}", wraplength=290,
                      justify="center").pack()
        if len(g.elementi) > 6:
            ttk.Label(w, text=T("... e altre {0} foto").format(len(g.elementi) - 6)).grid(row=1, column=0, columnspan=6)

    def esegui(self):
        scelti = self.scelti()
        if not scelti:
            return
        tenuti = {g.tieni for g, _ in scelti}
        da_togliere = [p for _, p in scelti if p not in tenuti]
        if not messagebox.askyesno(T("Duplicati"), T("Mandare al Cestino {0} doppioni?\nPer ogni gruppo resta il file in verde.").format(len(da_togliere))):
            return
        # un gruppo per volta, solo gli spuntati: togli() non tocca mai g.tieni
        esclusi = {p for g in self.gruppi for p in g.da_togliere} - set(da_togliere)

        def fine(ris):
            n, err = ris
            self.app.stato(T("Al Cestino: {0}.").format(n) + (T(" Errori: {0}").format(len(err)) if err else ""))
            if err:
                messagebox.showwarning(T("Duplicati"), "\n".join(err[:20]))
            self.cerca()
        self.app.in_fondo(T("Cestino"), lambda stop, av: duplicati.togli(self.gruppi, esclusi, stop, av), fine)


# --- Sposta e smista -------------------------------------------------------------------

class SchedaSposta(Scheda):
    colonne = ("file", "va in", "da")
    larghezze = (280, 420, 320)
    MODI = ["raccogli in una cartella", "smista A-Z (#)", "smista per estensione",
            "smista per data di scatto (Anno/Mese)"]

    def __init__(self, app, nb):
        super().__init__(app, nb, "Sposta e smista")
        f = self.fila(T("Modo"))
        self.modo = self.scelta(f, "", self.MODI, 26)
        self.copia = self.spunta(f, T("copia invece di spostare"))
        self.vuote = self.spunta(f, T("togli cartelle rimaste vuote"))
        self.sorg = self.campo_cartella(T("Da"))
        self.dest = self.campo_cartella(T("A"))
        f = self.fila(T("File"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        self.est = self.voce(f, T("solo estensioni (es. pdf, epub)"), 24)
        self.tabella([(T("Anteprima"), self.anteprima), (T("Esegui gli spuntati"), self.esegui)])

    def anteprima(self):
        s = self.cartella_valida(self.sorg, T("cartella di partenza"))
        if not s:
            return
        if not self.dest.get().strip():
            messagebox.showwarning("Organizer", T("Scegli la cartella di destinazione."))
            return
        d = Path(self.dest.get().strip().strip('"'))
        modo, est, sotto = self.MODI.index(self.modo.get()), lista_est(self.est.get()), self.sotto.get()
        f = [sposta.piano_raccogli, sposta.piano_smista_az, sposta.piano_smista_estensione,
             sposta.piano_smista_data][modo]

        def fine(piano):
            self.svuota()
            for da, a in piano:
                rin = a.name != da.name
                self.aggiungi((da, a), (da.name, str(a), str(da.parent)), tag="problema" if rin else "")
            self.app.stato(T("{0} file. In rosso: nome già preso, avranno ' (2)'.").format(len(piano)))
        self.app.in_fondo(T("Anteprima"), lambda stop, av: f(s, d, est, sotto), fine)

    def esegui(self):
        piano = self.scelti()
        if not piano:
            return
        copia = self.copia.get()
        if not messagebox.askyesno(T("Sposta"), (T("Copiare {0} file?") if copia else T("Spostare {0} file?")).format(len(piano))):
            return
        vuote = Path(self.sorg.get().strip()) if self.vuote.get() else None

        def fine(ris):
            n, err, _reg = ris
            self.app.stato(T("Fatti {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else "") + ("" if copia else T(" Annullabile dal Registro.")))
            if err:
                messagebox.showwarning(T("Sposta"), "\n".join(err[:20]))
            self.anteprima()
        self.app.in_fondo(T("Spostamento"), lambda stop, av: sposta.esegui(piano, copia, vuote, stop, av), fine)


# --- Pulizia ----------------------------------------------------------------------------

class SchedaPulizia(Scheda):
    colonne = ("percorso", "dimensione", "modificato")
    larghezze = (640, 90, 140)
    MODI = ["tieni solo queste estensioni", "file modificati fra due date", "cartelle vuote"]
    NON_RICORDARE = {"a"}                           # preimpostazioni e profili lo tengono, la chiusura no

    def __init__(self, app, nb):
        super().__init__(app, nb, "Pulizia")
        f = self.fila(T("Modo"))
        self.modo = self.scelta(f, "", self.MODI, 30)
        ttk.Label(f, style="Nota.TLabel", text=T("Tutto va nel Cestino, niente cancellato per sempre")).pack(side="left")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Filtri"))
        self.est = self.voce(f, T("estensioni"), 20, "pdf, epub")
        self.da = self.voce(f, T("dal"), 11)
        self.a = self.voce(f, T("al"), 11, date.today().strftime("%d/%m/%Y"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        self.tabella([(T("Anteprima"), self.anteprima), (T("Cestina gli spuntati"), self.esegui)])

    def anteprima(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        modo, est, sotto = self.MODI.index(self.modo.get()), lista_est(self.est.get()), self.sotto.get()
        try:
            da = data_it(self.da.get()) if modo == 1 else None
            a = data_it(self.a.get()) if modo == 1 else None
        except ValueError as e:
            messagebox.showwarning("Organizer", str(e))
            return

        def lavoro(stop, av):
            if modo == 0:
                return pulizia.piano_tieni_solo(c, est, sotto)
            if modo == 1:
                return pulizia.piano_per_data(c, da, a, est, sotto)
            return pulizia.piano_cartelle_vuote(c)

        def fine(lista):
            self.svuota()
            spariti = 0
            for p in lista:
                try:
                    st = p.stat()
                except OSError:                    # sparito fra la ricerca e l'elenco: non si propone
                    spariti += 1
                    continue
                self.aggiungi(p, (str(p), "" if p.is_dir() else analisi.misura(st.st_size),
                                  datetime.fromtimestamp(st.st_mtime).strftime("%d/%m/%Y %H:%M")))
            self.app.stato(T("{0} elementi da mandare al Cestino.").format(len(lista) - spariti)
                           + (T(" {0} spariti nel frattempo.").format(spariti) if spariti else ""))
        self.app.in_fondo(T("Anteprima pulizia"), lavoro, fine)

    def esegui(self):
        lista = self.scelti()
        if lista and messagebox.askyesno(T("Pulizia"), T("Mandare al Cestino {0} elementi?").format(len(lista))):
            def fine(ris):
                n, err = ris
                self.app.stato(T("Al Cestino: {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else ""))
                self.anteprima()
            self.app.in_fondo(T("Cestino"), lambda stop, av: pulizia.al_cestino(lista, stop, av), fine)


# --- Integrità -----------------------------------------------------------------------------

class SchedaIntegrita(Scheda):
    colonne = ("percorso", "dimensione", "problema")
    larghezze = (560, 90, 300)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Integrità")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Controllo"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        self.est = self.voce(f, T("solo estensioni"), 18)
        self.a_fondo = self.spunta(f, T("a fondo (legge tutto, lento)"))
        ttk.Label(f, style="Nota.TLabel",
                  text=T("PDF, EPUB, CBZ/ZIP, MOBI/AZW, immagini. Niente è spuntato: decidi tu")).pack(side="left")
        self.tabella([(T("Controlla"), self.controlla), (T("Cestina gli spuntati"), self.esegui)])

    def controlla(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        sotto, est, fondo = self.sotto.get(), lista_est(self.est.get()), self.a_fondo.get()

        def fine(rotti):
            self.svuota()
            for p, motivo in rotti:
                try:
                    dim = analisi.misura(p.stat().st_size)
                except OSError:
                    dim = ""
                self.aggiungi(p, (str(p), dim, motivo), attivo=False, tag="problema")
            self.app.stato(T("{0} file rotti o troncati.").format(len(rotti)))
        self.app.in_fondo(T("Controllo integrità"),
                          lambda stop, av: integrita.controlla_tutti(c, sotto, est, fondo, stop, av), fine)

    def esegui(self):
        lista = self.scelti()
        if lista and messagebox.askyesno(T("Integrità"), T("Mandare al Cestino {0} file rotti?").format(len(lista))):
            def fine(ris):
                n, err = ris
                self.app.stato(T("Al Cestino: {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else ""))
                self.controlla()
            self.app.in_fondo(T("Cestino"), lambda stop, av: pulizia.al_cestino(lista, stop, av), fine)


# --- PDF e fumetti -------------------------------------------------------------------------

class SchedaImpronte(Scheda):
    colonne = ("file", "stato")
    larghezze = (720, 300)
    STATI = (("rovinati", T("ROVINATO: contenuto cambiato da solo"), "problema"),
             ("illeggibili", T("non si legge"), "problema"),
             ("mancanti", T("manca"), "spento"), ("modificati", T("modificato da qualcuno"), ""),
             ("nuovi", T("nuovo, senza impronta"), ""))

    def __init__(self, app, nb):
        super().__init__(app, nb, "Impronte")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("File"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        ttk.Label(f, style="Nota.TLabel", text=T("Salva le impronte dei file nella cartella. La verifica scopre i file rovinati dal disco: non cancella e non sposta niente.")).pack(side="left")
        self.tabella([(T("Crea o aggiorna le impronte"), self.crea), (T("Verifica"), self.verifica)])

    def crea(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        sotto = self.sotto.get()

        def fine(r):
            self.svuota()
            self.app.stato(T("Impronte di {0} file salvate ({1} lette ora, {2} tolte).").format(r['file'], r['nuovi'], r['tolti']))
        self.app.in_fondo(T("Impronte"), lambda stop, av: impronte.crea(c, sotto, stop, av), fine)

    def verifica(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return

        def fine(r):
            self.svuota()
            for chiave, testo, tag_ in self.STATI:
                for rel in r[chiave]:
                    self.aggiungi(c / rel, (rel, testo), attivo=False, bloccato=True, tag=tag_)
            self.app.stato(T("{0} controllati: {1} rovinati, {2} modificati, {3} mancanti, {4} nuovi.").format(r['controllati'], len(r['rovinati']), len(r['modificati']), len(r['mancanti']), len(r['nuovi'])))
        self.app.in_fondo(T("Verifica impronte"), lambda stop, av: impronte.verifica(c, stop, av), fine)


class SchedaArchivi(Scheda):
    colonne = ("elemento", "tipo", "file dentro", "peso", "esito")
    larghezze = (470, 70, 90, 100, 300)
    MODI = ["estrai ogni archivio in una cartella col suo nome", "chiudi ogni sottocartella in uno zip"]

    def __init__(self, app, nb):
        super().__init__(app, nb, "Archivi")
        self.sette = archivi.sette_zip()
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Modo"))
        self.modo = self.scelta(f, "", self.MODI, 46)
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        f = self.fila(T("Dopo"))
        self.cestina = self.spunta(f, T("originale nel Cestino, solo se riuscito"))
        ttk.Label(f, style="Nota.TLabel",
                  text=T("zip e tar sempre; 7z e rar con 7-Zip") + (T(" (trovato)") if self.sette else
                                                                  T(" (non trovato: winget install 7zip.7zip)"))
                  ).pack(side="left")
        self.tabella([(T("Anteprima"), self.anteprima), (T("Esegui sugli spuntati"), self.esegui)])

    def _estrae(self):
        return self.modo.get() == self.MODI[0]

    def anteprima(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        estrae, sotto = self._estrae(), self.sotto.get()

        def lavoro(stop, av):
            out = []
            if not estrae:                                # solo le sottocartelle dirette: una cartella = uno zip
                for p in sorted(x for x in sicuro.tutti(c, False) if x.is_dir()):
                    quanti = sum(1 for x in sicuro.tutti(p, True) if x.is_file())
                    out.append((p, T("cartella"), quanti, None, "" if quanti else T("vuota: saltata")))
                return out
            trovati = archivi.trova(c, sotto)
            for i, p in enumerate(trovati):
                if stop.is_set():
                    break
                try:
                    r = archivi.controlla(p)
                    out.append((p, r["tipo"], r["file"], r["byte"], ""))
                except OSError as e:
                    out.append((p, archivi.tipo(p) or "", "", None, str(e)))
                av(i + 1, len(trovati))
            return out

        def fine(righe):
            self.svuota()
            for p, tipo_, quanti, peso, problema in righe:
                self.aggiungi(p, (str(p.relative_to(c)), tipo_, quanti, analisi.misura(peso) if peso is not None else "",
                                  problema or T("pronto")), attivo=not problema, bloccato=bool(problema),
                              tag="problema" if problema else "")
            buoni = sum(1 for r in righe if not r[4])
            self.app.stato(T("{0} pronti, {1} da non toccare.").format(buoni, len(righe) - buoni))
        self.app.in_fondo(T("Archivi"), lavoro, fine)

    def esegui(self):
        scelti = self.scelti()
        if not scelti:
            return
        estrae, cestina = self._estrae(), self.cestina.get()
        domanda = (T("Estrarre {0} archivi, ognuno in una cartella col suo nome?").format(len(scelti)) if estrae
                   else T("Chiudere {0} cartelle, ognuna in uno zip accanto?").format(len(scelti)))
        domanda += (T("\n\nGli originali riusciti vanno nel Cestino.") if cestina
                    else T("\n\nGli originali restano dove sono."))
        if not messagebox.askyesno(T("Archivi"), domanda):
            return

        def fine(r):
            self.app.stato(T("Archivi: {0} fatti, {1} originali nel Cestino.").format(len(r['fatti']), r['cestinati'])
                           + (T(" Errori {0}.").format(len(r['errori'])) if r["errori"] else ""))
            if r["errori"]:
                messagebox.showwarning(T("Archivi"), "\n".join(r["errori"][:20]))
            self.anteprima()
        self.app.in_fondo(T("Archivi"), lambda stop, av: archivi.esegui(
            scelti, "estrai" if estrae else "comprimi", cestina, stop, av), fine)


class SchedaImmagini(Scheda):
    colonne = ("immagine", "misura", "diventa", "cosa cambia")
    larghezze = (440, 110, 250, 240)
    FORMATI = ["stesso formato"] + list(immagini.FORMATI)
    DATI = ["tieni i dati della foto", "togli la posizione (GPS)", "togli tutti i dati nascosti"]
    RISULTATO = ["file nuovo accanto all'originale", "sostituisci (originale nel Cestino)"]

    def __init__(self, app, nb):
        super().__init__(app, nb, "Immagini")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Cambia"))
        self.formato = self.scelta(f, T("formato"), self.FORMATI, 16)
        self.lato = self.voce(f, T("lato lungo massimo (pixel, vuoto = non ridurre)"), 7)
        self.qualita = self.voce(f, T("qualita'"), 4, "90")
        f = self.fila(T("Dati"))
        self.dati = self.scelta(f, "", self.DATI, 28)
        self.risultato_ = self.scelta(f, T("risultato"), self.RISULTATO, 34)
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        f = self.fila()
        ttk.Label(f, style="Nota.TLabel",
                  text=T("Togliere i dati da un JPG non lo ricomprime: l'immagine resta identica. ")
                       + (T("Legge anche HEIC.") if immagini.legge_heic() else T("HEIC non disponibile."))).pack(side="left")
        self.tabella([(T("Anteprima"), self.anteprima), (T("Esegui sugli spuntati"), self.esegui)])

    def _scelte(self):
        testo = self.lato.get().strip()
        if testo and not testo.isdigit():
            raise ValueError(T("Lato lungo: un numero di pixel, oppure vuoto."))
        q = self.qualita.get().strip()
        if not q.isdigit() or not 30 <= int(q) <= 100:
            raise ValueError(T("Qualita': un numero fra 30 e 100."))
        formato = None if self.formato.get() == self.FORMATI[0] else self.formato.get()
        return (formato, int(testo or 0), immagini.DATI[self.DATI.index(self.dati.get())],
                self.risultato_.get() == self.RISULTATO[1], int(q))

    def anteprima(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        try:
            formato, lato, dati, sostituisci, _q = self._scelte()
        except ValueError as e:
            messagebox.showwarning(T("Immagini"), str(e))
            return
        sotto = self.sotto.get()

        def fine(voci):
            self.svuota()
            for v in voci:
                misura = f"{v['w']}×{v['h']}" if v["w"] else ""
                if v["salta"]:
                    self.aggiungi(None, (str(v["p"].relative_to(c)), misura, "", v["salta"]),
                                  attivo=False, bloccato=True, tag="spento")
                else:
                    self.aggiungi(v, (str(v["p"].relative_to(c)), misura, v["dest"].name, v["cosa"]))
            pronte = sum(1 for v in voci if not v["salta"])
            self.app.stato(T("{0} immagini da fare, {1} saltate.").format(pronte, len(voci) - pronte))
        self.app.in_fondo(T("Immagini"), lambda stop, av: immagini.piano(c, sotto, formato, lato, dati, sostituisci), fine)

    def esegui(self):
        scelti = self.scelti()
        if not scelti:
            return
        _f, _l, dati, sostituisci, qualita = self._scelte()
        if not messagebox.askyesno(T("Immagini"), T("Fare {0} immagini?\n\n").format(len(scelti)) + (
                T("Ogni originale va nel Cestino dopo che il file nuovo e' scritto e riletto.") if sostituisci
                else T("Gli originali restano: i file nuovi nascono accanto."))):
            return

        def fine(r):
            self.app.stato(T("Immagini: {0} fatte, da {1} a {2}.").format(len(r['fatti']), analisi.misura(r['prima']), analisi.misura(r['dopo'])) + (T(" Errori {0}.").format(len(r['errori'])) if r["errori"] else ""))
            if r["errori"]:
                messagebox.showwarning(T("Immagini"), "\n".join(r["errori"][:20]))
            self.svuota()
        self.app.in_fondo(T("Immagini"), lambda stop, av: immagini.esegui(scelti, dati, qualita, sostituisci, stop, av), fine)


class SchedaNomi(Scheda):
    colonne = ("percorso", "problema", "diventa")
    larghezze = (560, 250, 230)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Nomi problematici")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Cerca"))
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        self.vuoti = self.spunta(f, T("anche i file vuoti (0 byte)"), True)
        ttk.Label(f, style="Nota.TLabel",
                  text=T("Nomi che Windows non sa usare e che gli altri strumenti saltano. Sistema = rinomina; i file vuoti vanno nel Cestino.")).pack(side="left")
        self.tabella([(T("Cerca"), self.cerca), (T("Sistema gli spuntati"), self.esegui)])

    def cerca(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        sotto, vuoti = self.sotto.get(), self.vuoti.get()

        def fine(voci):
            self.svuota()
            for v in voci:
                percorso = nomi._corto(v["percorso"])
                try:
                    percorso = os.path.relpath(percorso, c)
                except ValueError:
                    pass
                si_sistema = v["problema"] in nomi.RINOMINA or v["problema"] == "vuoto"
                diventa = v["nuovo"] if v["problema"] in nomi.RINOMINA else (T("nel Cestino") if v["problema"] == "vuoto" else "")
                self.aggiungi(v, (percorso, nomi.PROBLEMI[v["problema"]], diventa),
                              attivo=v["problema"] in nomi.RINOMINA, bloccato=not si_sistema,
                              tag="" if si_sistema else "problema")
            self.app.stato(T("{0} trovati.").format(len(voci)) if voci else T("Nessun nome problematico."))
        self.app.in_fondo(T("Nomi"), lambda stop, av: nomi.cerca(c, sotto, vuoti, stop, av), fine)

    def esegui(self):
        scelti = self.scelti()
        if not scelti:
            return
        rin = sum(1 for v in scelti if v["problema"] in nomi.RINOMINA)
        vuoti = len(scelti) - rin
        righe = [T("{0} nomi da cambiare (mai sopra un altro file)").format(rin) if rin else "",
                 T("{0} file vuoti nel Cestino").format(vuoti) if vuoti else ""]
        if not messagebox.askyesno(T("Nomi problematici"), T("Sistemare?\n\n") + "\n".join(r for r in righe if r)):
            return

        def fine(r):
            self.app.stato(T("Nomi: {0} rinominati, {1} nel Cestino.").format(len(r['rinominati']), r['cestinati'])
                           + (T(" Errori {0}.").format(len(r['errori'])) if r["errori"] else ""))
            if r["errori"]:
                messagebox.showwarning(T("Nomi problematici"), "\n".join(r["errori"][:20]))
            self.cerca()
        self.app.in_fondo(T("Nomi"), lambda stop, av: nomi.sistema(scelti, stop, av), fine)


class SchedaPdf(Scheda):
    colonne = ("elemento", "esito")
    larghezze = (640, 300)
    MODI = ["comprimi PDF", "cartelle in fumetti .cbz"]

    def __init__(self, app, nb):
        super().__init__(app, nb, "PDF e fumetti")
        self.gs = pdf_cbz.trova_ghostscript()
        f = self.fila(T("Modo"))
        self.modo = self.scelta(f, "", self.MODI, 24)
        ttk.Label(f, style="Ok.TLabel" if self.gs else "Errore.TLabel",
                  text=T("Ghostscript: {0}").format(self.gs) if self.gs else
                  T("Ghostscript non trovato: winget install ArtifexSoftware.GhostScript")).pack(side="left")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila("PDF")
        self.qualita = self.scelta(f, T("qualita'"), list(pdf_cbz.QUALITA), 16)
        self.modo_pdf = self.scelta(f, T("risultato"), ["affianca x_compressed.pdf", "sostituisci (originale al Cestino)"], 30)
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        f = self.fila(T("CBZ"))
        self.cestina = self.spunta(f, T("cartella al Cestino dopo l'archivio verificato"))
        self.tabella([(T("Anteprima"), self.anteprima), (T("Esegui gli spuntati"), self.esegui)])
        # cambio modo = l'anteprima vecchia non vale piu' (cartelle trattate come PDF e viceversa)
        self.modo.combo.bind("<<ComboboxSelected>>", lambda _e: self._cambio_modo())
        self.modo_anteprima = None

    def _cambio_modo(self):
        c_era = bool(self.oggetti)                 # all'avvio (valori ricordati) non c'e' niente da rifare
        self.svuota()
        self.modo_anteprima = None
        if c_era:
            self.app.stato(T("Modo cambiato: rifai l'anteprima."))

    def anteprima(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        pdf = self.modo.get() == self.MODI[0]
        self.modo_anteprima = self.modo.get()
        sotto = self.sotto.get()

        def fine(lista):
            self.svuota()
            for p in lista:
                try:
                    dim = analisi.misura(p.stat().st_size) if pdf else T("cartella")
                except OSError:                    # sparito fra la ricerca e l'elenco
                    continue
                self.aggiungi(p, (str(p), dim))
            self.app.stato((T("{0} PDF.") if pdf else T("{0} cartelle.")).format(len(lista)))
        self.app.in_fondo(T("Anteprima"), lambda stop, av: pdf_cbz.piano_pdf(c, sotto) if pdf else pdf_cbz.piano_cbz(c), fine)

    def esegui(self):
        lista = self.scelti()
        if not lista:
            return
        if self.modo_anteprima != self.modo.get():
            messagebox.showinfo(T("PDF e fumetti"), T("Rifai l'anteprima: il modo è cambiato."))
            return
        pdf = self.modo.get() == self.MODI[0]
        if pdf and not self.gs:
            messagebox.showwarning("PDF", T("Serve Ghostscript: winget install ArtifexSoftware.GhostScript"))
            return
        if pdf:
            cosa = (T("Comprimere {0} PDF?\n").format(len(lista))
                    + (T("L'originale va al Cestino e la copia compressa prende il suo nome.")
                       if self.modo_pdf.get().startswith("sostituisci") else T("La copia compressa va accanto, l'originale resta.")))
        else:
            cosa = T("Creare {0} archivi .cbz?").format(len(lista)) + (T("\nOgni cartella archiviata va poi al Cestino.")
                                                         if self.cestina.get() else "")
        if not messagebox.askyesno(T("Esegui"), cosa):
            return
        q = pdf_cbz.QUALITA[self.qualita.get()]
        modo = "sostituisci" if self.modo_pdf.get().startswith("sostituisci") else "affianca"
        cest, gs = self.cestina.get(), self.gs

        def lavoro(stop, av):
            esiti = []
            for i, p in enumerate(lista):
                if stop.is_set():
                    break
                try:
                    if pdf:
                        e, prima, dopo = pdf_cbz.comprimi_uno(gs, p, q, modo)
                        esiti.append((p, f"{e}: {analisi.misura(prima)} -> {analisi.misura(dopo)}" if dopo else e,
                                      isinstance(e, pdf_cbz.Avviso)))
                    else:
                        e, dest = pdf_cbz.crea_cbz(p, cest)
                        esiti.append((p, f"{dest.name} ({e})", isinstance(e, pdf_cbz.Avviso)))
                except Exception as ex:
                    esiti.append((p, T("errore: {0}").format(ex), True))
                av(i + 1, len(lista))
            return esiti

        def fine(esiti):
            self.svuota()
            for p, e, problema in esiti:
                self.aggiungi(p, (str(p), e), attivo=False, tag="problema" if problema else "")
            self.app.stato(T("Fatto: {0} elementi.").format(len(esiti)))
        self.app.in_fondo(T("PDF e fumetti"), lavoro, fine)


# --- Media: film, serie, musica, audiolibri, libri, fumetti, foto ---------------------------

class SchedaMedia(Scheda):
    colonne = ("file o cartella", "risultato", "nota")
    larghezze = (420, 470, 230)
    TIPI = {"film e serie": "video", "musica": "musica", "audiolibri": "audiolibri", "libri": "libri",
            "fumetti e manga": "fumetti", "foto": "foto"}
    AZIONI = ["riordina in cartelle", "dati e copertine da internet", "controllo raccolta", "info tecniche"]
    FONTI = {"video": T("TMDB (serve la tua chiave gratuita). This product uses the TMDB API but is not endorsed "
                        "or certified by TMDB."),
             "musica": T("MusicBrainz e Cover Art Archive: album.nfo e cover.jpg."),
             "audiolibri": T("Open Library: metadata.opf e cover.jpg."), "libri": T("Open Library: .opf e copertina."),
             "fumetti": T("AniList (manga): ComicInfo.xml nei .cbz (originale al Cestino) e cover.jpg."),
             "foto": T("Le foto si ordinano per data di scatto: niente internet.")}

    def __init__(self, app, nb):
        super().__init__(app, nb, "Media")
        f = self.fila(T("Cosa"))
        self.tipo = self.scelta(f, "", list(self.TIPI), 18)
        self.azione = self.scelta(f, T("azione"), self.AZIONI, 28)
        self.cartella = self.campo_cartella(T("Cartella"))
        self.dest = self.campo_cartella(T("Riordina in (vuoto = qui)"))
        f = self.fila(T("Online"))
        self.chiave = tk.StringVar(value=tema.leggi_valore(sicuro.cartella_dati(), "tmdb"))
        ttk.Label(f, text=T("chiave TMDB")).pack(side="left", padx=(0, 3))
        ttk.Entry(f, textvariable=self.chiave, width=36, show="*").pack(side="left", padx=(0, 10))
        self.lingua = self.scelta(f, T("lingua"), ["it-IT", "en-US"], 7)
        self.nota = ttk.Label(self.opzioni, style="Nota.TLabel", wraplength=1100, justify="left")
        self.nota.grid(row=self.riga, column=0, columnspan=3, sticky="w")
        self.tabella([(T("Cambia abbinamento"), self.cambia_abbinamento), (T("Salva elenco CSV"), self.csv),
                      (T("Anteprima"), self.anteprima), (T("Esegui gli spuntati"), self.esegui)])
        for v in (self.tipo, self.azione):
            v.combo.bind("<<ComboboxSelected>>", lambda _e: self._cambio())
        self.fatta = None                          # (tipo, azione, cartella) dell'anteprima mostrata
        self._cambio()

    def _cambio(self):
        if hasattr(self, "tree"):
            self.svuota()
        self.fatta = None
        t, a = self.TIPI[self.tipo.get()], self.AZIONI.index(self.azione.get())
        testi = [T("Struttura da server multimediale (Jellyfin, Emby, Plex, Audiobookshelf, Komga). Annullabile dal Registro."),
                 self.FONTI[t] + T(" Esce solo il titolo cercato; i file esistenti non si toccano."),
                 T("Cosa manca, numeri saltati, doppioni. Non cambia niente."),
                 T("Durata, formato, risoluzione, pagine. Non cambia niente.")]
        self.nota.config(text=testi[a])

    def _contesto(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return None
        return self.TIPI[self.tipo.get()], self.AZIONI.index(self.azione.get()), c

    def anteprima(self):
        ctx = self._contesto()
        if not ctx:
            return
        t, a, c = ctx
        dest = self.dest.get().strip().strip('"') or None
        if a == 1:
            return self._anteprima_online(t, c)

        def lavoro(stop, av):
            if a == 0:
                if t == "video":
                    return media.piano_riordino(c, dest, stop, av)
                return raccolte.piano_riordino(c, t, dest, stop, av)
            if a == 2:
                return (media.controllo(c, stop, av) if t == "video" else raccolte.controllo(c, t, stop, av))
            lista, out = media.video(c) if t == "video" else raccolte.elenco(c, t), []
            for i, p in enumerate(lista):
                if stop.is_set():
                    break
                if t == "video":
                    d = media.info_tecniche(p)
                    out.append((str(p), " | ".join(x for x in (d["risoluzione"], d["video"], d["durata"]) if x),
                                "audio: " + d["audio"] + (" | sub: " + d["sottotitoli"] if d["sottotitoli"] else "")))
                else:
                    out.append((str(p), raccolte.info_tecniche(p, t), ""))
                av(i + 1, len(lista))
            return out

        def fine(ris):
            self.svuota()
            self.fatta = (t, a, c)
            if a == 0:
                for s in ris:
                    extra = T("+ {0} file collegati").format(len(s.extra)) if s.extra else ""
                    dove = "" if s.a == s.da else str(s.a)
                    self.aggiungi(s, (str(s.da), dove, s.nota or extra), bloccato=bool(s.nota),
                                  tag="problema" if s.nota else "")
                self.app.stato(T("{0} da spostare, {1} da sistemare.").format(sum(not s.nota for s in ris), sum(bool(s.nota) for s in ris)))
            else:
                for riga in ris:
                    cosa, testo, nota = (riga + ("",))[:3]
                    self.aggiungi(riga, (cosa, testo, nota), bloccato=True)
                self.app.stato(T("{0} righe.").format(len(ris)) if ris else T("Niente da segnalare."))
        self.app.in_fondo(T("Anteprima"), lavoro, fine)

    # --- online ---
    def _unita(self, t, c):
        """[(elemento, da_solo)]: un film/episodio, un album, un audiolibro, un libro, un fumetto."""
        if t == "video":
            return [(media.info_con_nfo(p), False) for p in media.video(c)]
        letti = [raccolte.leggi(p, t, c) for p in raccolte.elenco(c, t)]
        per_cartella = {}
        for e in letti:
            per_cartella.setdefault(e.file.parent, []).append(e)
        if t in ("musica", "audiolibri"):
            return [(next(e for e in v if e.album), True) for v in per_cartella.values() if any(e.album for e in v)]
        chiave = (lambda e: e.album.casefold()) if t == "fumetti" else (lambda e: e.titolo.casefold())
        return [(e, len({chiave(x) for x in per_cartella[e.file.parent]}) == 1) for e in letti]

    def _anteprima_online(self, t, c):
        if t == "foto":
            messagebox.showinfo(T("Media"), T("Per le foto non ci sono dati da internet."))
            return
        api = None
        if t == "video":
            try:
                api = tmdb.Tmdb(self.chiave.get(), self.lingua.get())
            except ValueError as e:
                messagebox.showwarning("TMDB", str(e))
                return
            try:
                tema.salva_valore(sicuro.cartella_dati(), "tmdb", self.chiave.get().strip())
            except OSError:
                pass                               # la ricerca va lo stesso; la chiave si salva la prossima volta
        self.api = api
        semplice = lambda s: "".join(ch for ch in s.casefold() if ch.isalnum())

        def lavoro(stop, av):
            unita, memo, out = self._unita(t, c), {}, []
            for i, (e, solo) in enumerate(unita):
                if stop.is_set():
                    break
                titolo = e.album if t in ("musica", "audiolibri", "fumetti") else e.titolo
                k = (e.tipo, titolo, e.anno, getattr(e, "autore", ""))
                if k not in memo:
                    memo[k] = api.cerca(e) if api else online.cerca(e)
                cand = memo[k]
                sicura = bool(cand) and semplice(cand[0]["titolo"]) == semplice(titolo) \
                    and not (e.tipo == "film" and e.anno and cand[0]["anno"] != e.anno)
                out.append({"e": e, "solo": solo, "candidati": cand, "scelto": cand[0] if cand else None,
                            "sicura": sicura})
                av(i + 1, len(unita))
            return out

        def fine(ris):
            self.svuota()
            self.fatta = (t, 1, c)
            for r in ris:
                self._riga_online(r)
            self.app.stato(T("{0} trovati. Spuntati solo gli abbinamenti col titolo identico: controlla gli altri.").format(len(ris)))
        self.app.in_fondo(T("Ricerca online"), lavoro, fine)

    @staticmethod
    def _etichetta(c):
        return " - ".join(x for x in (c.get("autore", ""), c["titolo"]) if x) + (f" ({c['anno']})" if c["anno"] else "")

    def _cosa(self, e):
        return str(e.file.parent if e.tipo in ("musica", "audiolibri") else e.file)

    def _riga_online(self, r):
        s = r["scelto"]
        self.aggiungi(r, (self._cosa(r["e"]), self._etichetta(s) if s else "",
                          "" if r["sicura"] else (T("da controllare") if s else T("non trovato"))),
                      attivo=r["sicura"], bloccato=not s, tag="" if r["sicura"] else "problema")

    def cambia_abbinamento(self):
        sel = self.tree.selection()
        if not self.fatta or self.fatta[1] != 1 or len(sel) != 1 or not self.oggetti[sel[0]]["candidati"]:
            messagebox.showinfo(T("Media"), T("Seleziona una riga di 'dati e copertine da internet' con dei risultati."))
            return
        iid, r = sel[0], self.oggetti[sel[0]]
        w = tk.Toplevel(self)
        w.title(T("Scegli l'abbinamento"))
        w.transient(self.app)
        w.configure(bg=self.app.palette["fondo"])
        box = tk.Listbox(w, width=90, height=10, bg=self.app.palette["campo"], fg=self.app.palette["testo"],
                         selectbackground=self.app.palette["selezione"], selectforeground=self.app.palette["testo"])
        box.pack(padx=8, pady=8)
        for cand in r["candidati"]:
            box.insert("end", self._etichetta(cand))

        def ok(_e=None):
            if box.curselection():
                r["scelto"], r["sicura"] = r["candidati"][box.curselection()[0]], True
                self.tree.set(iid, "risultato", self._etichetta(r["scelto"]))
                self.tree.set(iid, "nota", T("scelto a mano"))
                self.tree.item(iid, tags=())
                if iid not in self.attivi:
                    self._inverti(iid)
                w.destroy()
        box.bind("<Double-1>", ok)
        Pulsante(w, text=T("Usa questo"), command=ok, style="Accento.TButton").pack(pady=(0, 8))
        w.grab_set()

    def esegui(self):
        if not self.fatta:
            messagebox.showinfo(T("Media"), T("Prima l'anteprima."))
            return
        t, a, c = self.fatta
        if a > 1:
            messagebox.showinfo(T("Media"), T("Questa azione mostra soltanto: non c'è niente da eseguire."))
            return
        if (t, a) != (self.TIPI[self.tipo.get()], self.AZIONI.index(self.azione.get())):
            messagebox.showinfo(T("Media"), T("Rifai l'anteprima."))
            return
        lista = self.scelti()
        if not lista:
            return
        if not messagebox.askyesno(T("Media"), (T("Spostare {0} elementi?") if a == 0 else T("Scaricare dati per {0} elementi?")).format(len(lista))):
            return
        if a == 0:
            def fine(n):
                self.svuota()
                self.fatta = None
                self.app.stato(T("Spostati {0} file. Annullabile dal Registro.").format(n))
            return self.app.in_fondo(T("Riordino"), lambda stop, av: media.esegui_riordino(lista, stop, av), fine)
        api = self.api

        def lavoro(stop, av):
            nuovi, errori = 0, []
            for i, r in enumerate(lista):
                if stop.is_set():
                    break
                try:
                    if api:
                        nuovi += len(tmdb.scarica_dati(api, r["e"], r["scelto"]["id"]))
                    else:
                        nuovi += len(online.scarica_dati(r["e"], r["scelto"], r["solo"]))
                except (OSError, ValueError) as ex:
                    errori.append(f"{self._cosa(r['e'])}: {ex}")
                av(i + 1, len(lista))
            return nuovi, errori

        def fine(ris):
            n, errori = ris
            self.app.stato(T("File scritti: {0}.").format(n) + (T(" Errori: {0}.").format(len(errori)) if errori else ""))
            if errori:
                messagebox.showwarning(T("Media"), "\n".join(errori[:20]))
        self.app.in_fondo(T("Scarico"), lavoro, fine)

    def csv(self):
        righe = [self.tree.item(i, "values")[1:] for i in self.tree.get_children()]
        if not righe:
            return
        f = filedialog.asksaveasfilename(defaultextension=".csv", filetypes=[("CSV", "*.csv")])
        if f:
            media.esporta_csv(righe, self.colonne, f)
            self.app.stato(T("Salvato: {0}").format(f))


# --- Analisi ----------------------------------------------------------------------------

# --- Tag audio: titolo, artista, album, traccia... in blocco ---------------------------------

class SchedaTag(Scheda):
    colonne = ("file", "titolo", "artista", "album", "traccia", "modifica")
    larghezze = (260, 180, 140, 140, 60, 440)
    OPERAZIONI = ["scrivi i campi qui sopra", "dal nome del file", "numera le tracce"]
    RIGHE = (("title", 28), ("artist", 20), ("album", 20)), (("albumartist", 20), ("date", 8), ("tracknumber", 6),
             ("discnumber", 6)), (("genre", 16), ("composer", 20), ("comment", 30))

    def __init__(self, app, nb):
        super().__init__(app, nb, "Tag")
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila("")
        self.sotto = self.spunta(f, T("anche sottocartelle"), True)
        ttk.Label(f, text=T("mp3, m4a, m4b, flac, ogg, opus, wv, mpc, tta, pdf, epub")).pack(side="left")
        self.campi = {}
        for riga in self.RIGHE:
            f = self.fila(T("Campi") if not self.campi else "")
            for k, larg in riga:
                self.campi[k] = self.voce(f, tag.CAMPI[k], larg)
        f = self.fila(T("Copertina"))
        self.immagine = self.voce(f, "", 52)
        Pulsante(f, text=T("Scegli immagine..."), command=self._scegli_immagine).pack(side="left", padx=(0, 10))
        ttk.Label(f, text=T("jpg o png, solo nei file audio")).pack(side="left")
        f = self.fila("")
        ttk.Label(f, text=T("Campo vuoto = non toccare. Scrivi {0} per cancellare quel tag o la copertina. PDF: titolo, artista (autore), commento (oggetto), genere (parole chiave). EPUB: anche anno.").format(tag.VUOTO)).pack(side="left")
        f = self.fila(T("Operazione"))
        self.operazione = self.scelta(f, "", self.OPERAZIONI, 26)
        self.modello = self.voce(f, T("modello"), 22, "{artist} - {title}")
        self.inizio = self.voce(f, T("primo numero"), 4, "1")
        self.totale = self.spunta(f, T("con totale (3/12)"))
        self.fase = None
        self._files, self._piano_con, self._firma_files = [], None, None
        self.tabella([(T("Leggi la cartella"), self.leggi_cartella), (T("Carica il selezionato nei campi"), self.carica),
                      (T("Anteprima"), self.anteprima), (T("Esegui gli spuntati"), self.esegui)])

    def _firma(self):
        """L'elenco dipende solo da cartella e sottocartelle: i campi si scrivono DOPO averlo letto.
        Quello che cambia il piano (campi, operazione...) lo controlla `esegui` con `_valori_piano`."""
        return (str(self.cartella.get()), str(self.sotto.get()))

    def _valori_piano(self):
        return (self.operazione.get(), tuple((k, v.get()) for k, v in self.campi.items()), self.modello.get(),
                self.inizio.get(), self.totale.get(), self.immagine.get())

    def _scegli_immagine(self):
        f = filedialog.askopenfilename(title=T("Copertina"), filetypes=[(T("Immagini"), "*.jpg *.jpeg *.png")])
        if f:
            self.immagine.set(os.path.normpath(f))

    def _riga(self, p: Path, t: dict, modifica="", radice=None):
        nome = str(p.relative_to(radice)) if radice else p.name
        return (nome, t.get("title", ""), t.get("artist", ""), t.get("album", ""), t.get("tracknumber", ""), modifica)

    def leggi_cartella(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        sotto = self.sotto.get()

        def lavoro(stop, av):
            righe, lista = [], tag.elenco(c, sotto)
            for i, p in enumerate(lista):
                if stop.is_set():
                    break
                try:
                    righe.append((p, tag.leggi(p), ""))
                except Exception as e:
                    righe.append((p, {}, T("non leggibile: {0}").format(e)))
                av(i + 1, len(lista))
            return righe

        def fine(righe):
            self.svuota()
            for p, t, err in righe:
                self.aggiungi(p, self._riga(p, t, err, c), bloccato=bool(err), tag="problema" if err else "")
            self.fase = "elenco"
            self.app.stato(T("{0} file. Spunta quelli da cambiare, poi Anteprima.").format(len(righe)))
        self.app.in_fondo(T("Lettura tag"), lavoro, fine)

    def carica(self):
        sel = self.tree.selection()
        if len(sel) != 1:
            messagebox.showinfo(T("Tag"), T("Seleziona una riga sola."))
            return
        o = self.oggetti[sel[0]]
        try:
            t = tag.leggi(o.file if isinstance(o, tag.Modifica) else o)
        except Exception as e:
            messagebox.showwarning(T("Tag"), T("Non leggibile: {0}").format(e))
            return
        for k, v in self.campi.items():
            v.set(t.get(k, ""))
        self.app.stato(T("Tag caricati nei campi. Per un file solo: lascia spuntata solo la sua riga."))

    def anteprima(self):
        firma = self._firma()
        if self.fase == "anteprima" and self._firma_files != firma:
            # cartella cambiata dopo l'anteprima: i file di prima non sono quelli della cartella scritta
            self.svuota()
            self.fase = None
            messagebox.showinfo(T("Tag"), T("Premi 'Leggi la cartella' e spunta i file da cambiare."))
            return
        if self.fase == "anteprima":               # campi cambiati dopo l'anteprima: si rifà sugli stessi file
            files = list(self._files)
        else:
            files = [o for o in self.scelti() if not isinstance(o, tag.Modifica)]
        if not files:
            messagebox.showinfo(T("Tag"), T("Premi 'Leggi la cartella' e spunta i file da cambiare."))
            return
        valori_piano = self._valori_piano()
        op = self.OPERAZIONI.index(self.operazione.get())
        valori = {k: v.get() for k, v in self.campi.items()}
        modello, totale, immagine = self.modello.get(), self.totale.get(), self.immagine.get()
        inizio = self.inizio.get().strip()
        if op == 2 and not inizio.isdigit():
            messagebox.showwarning(T("Tag"), T("Il primo numero va da 0 a 9999."))
            return

        def lavoro(stop, av):
            if op == 0:
                return tag.piano_campi(files, valori, immagine)
            if op == 1:
                return tag.piano_da_nome(files, modello)
            return tag.piano_numera(files, int(inizio), totale)

        def fine(ris):
            piano, problemi = ris
            self.svuota()
            for m in piano:
                self.aggiungi(m, self._riga(m.file, m.prima, m.descrizione()))
            for p, motivo in problemi:
                self.aggiungi(p, self._riga(p, {}, motivo), bloccato=True, tag="problema")
            self.fase = "anteprima"
            self._files, self._piano_con, self._firma_files = files, valori_piano, firma
            self.app.stato(T("{0} file da cambiare, {1} già a posto, {2} con problemi.").format(len(piano), len(files) - len(piano) - len(problemi), len(problemi)))
        self.app.in_fondo(T("Anteprima tag"), lavoro, fine)

    def esegui(self):
        if self.fase != "anteprima":
            messagebox.showinfo(T("Tag"), T("Fai prima l'anteprima."))
            return
        if self._valori_piano() != self._piano_con:
            messagebox.showinfo(T("Tag"), T("Hai cambiato i campi o l'operazione dopo l'anteprima: rifalla prima di eseguire."))
            return
        piano = [o for o in self.scelti() if isinstance(o, tag.Modifica)]
        if not piano:
            return
        documenti_ = sum(m.file.suffix.lower() in (".pdf", ".epub") for m in piano)
        nota = (T("\n{0} PDF/EPUB vengono riscritti: una copia dell'originale resta nella cartella del Registro.").format(documenti_)) if documenti_ else ""
        if not messagebox.askyesno(T("Esegui"), T("Scrivere i tag in {0} file?{1}\nSi annulla dal Registro, se i tag non sono stati cambiati dopo.").format(len(piano), nota)):
            return

        def lavoro(stop, av):
            return tag.applica(piano, stop, av)

        def fine(ris):
            n, errori, _ = ris
            self.app.stato(T("Tag scritti in {0} file. Annullabile dal Registro.").format(n))
            if errori:
                messagebox.showwarning(T("Tag"), "\n".join(errori[:20]))
            self.leggi_cartella()
        self.app.in_fondo(T("Scrittura tag"), lavoro, fine)


class SchedaAnalisi(Scheda):
    colonne = ("estensione / file", "quanti", "peso")
    larghezze = (640, 90, 110)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Analisi")
        self.cartella = self.campo_cartella(T("Cartella"))
        self.risultato = None
        self.tabella([(T("Analizza"), self.analizza), (T("Esporta CSV"), self.esporta)])

    def analizza(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return

        def fine(r):
            self.risultato = r
            self.svuota()
            for e, n, s in r["estensioni"]:
                self.aggiungi(None, (e, n, analisi.misura(s)), bloccato=True)
            self.aggiungi(None, (T("--- file più grandi ---"), "", ""), bloccato=True, tag="spento")
            for s, p in r["grandi"]:
                self.aggiungi(None, (str(p), "", analisi.misura(s)), bloccato=True)
            self.app.stato(T("{0} file, {1}.").format(r['file'], analisi.misura(r['byte'])))
        self.app.in_fondo(T("Analisi"), lambda stop, av: analisi.analizza(c, stop, av), fine)

    def esporta(self):
        if not self.risultato:
            return
        f = filedialog.asksaveasfilename(defaultextension=".csv", filetypes=[("CSV", "*.csv")],
                                         initialfile=f"analisi_{date.today():%Y%m%d}.csv")
        if f:
            analisi.esporta_csv(self.risultato, f)
            self.app.stato(T("Salvato: {0}").format(f))


# --- Confronto cartelle -----------------------------------------------------------------------

class SchedaConfronto(Scheda):
    colonne = ("stato", "percorso", "dimensione A", "dimensione B")
    larghezze = (120, 560, 110, 110)
    STATI = {"solo_a": T("solo in A"), "solo_b": T("solo in B"), "diverso": T("diverso")}

    def __init__(self, app, nb):
        super().__init__(app, nb, "Confronto")
        self.cartella = self.campo_cartella(T("Cartella A"))
        self.cartella2 = self.campo_cartella(T("Cartella B"))
        f = self.fila(T("Confronto"))
        self.est = self.voce(f, T("solo estensioni"), 18)
        self.a_fondo = self.spunta(f, T("a fondo (legge tutto, lento)"))
        ttk.Label(f, style="Nota.TLabel",
                  text=T("Per percorso: stessa posizione, stesso contenuto. Copia i mancanti, non cancella")).pack(side="left")
        self.risultato, self.incompleto = None, False
        self.tabella([(T("Confronta"), self.confronta), (T("Copia gli spuntati nell'altra cartella"), self.copia),
                      (T("Specchio: rendi B uguale ad A (spuntati)"), self.specchio)])

    def confronta(self):
        a, b = self.cartella_valida(self.cartella, T("cartella A")), self.cartella_valida(self.cartella2, T("cartella B"))
        if not (a and b):
            return
        est, fondo = lista_est(self.est.get()), self.a_fondo.get()

        def fine(r):
            self.risultato = (a, b)
            self.incompleto = r["incompleto"]
            self.svuota()
            for rel, p, s in r["solo_a"]:
                self.aggiungi(("a", p, rel), (self.STATI["solo_a"], rel, analisi.misura(s), ""), attivo=False)
            for rel, p, s in r["solo_b"]:
                self.aggiungi(("b", p, rel), (self.STATI["solo_b"], rel, "", analisi.misura(s)), attivo=False)
            for rel, pa, pb, sa, sb in r["diversi"]:
                self.aggiungi(("d", pa, pb), (self.STATI["diverso"], rel, analisi.misura(sa), analisi.misura(sb)),
                              attivo=False, tag="problema")
            self.app.stato(T("{0}% in comune ({1} uguali), {2} solo in A, {3} solo in B, {4} diversi.").format(r['percentuale'], r['uguali'], len(r['solo_a']), len(r['solo_b']), len(r['diversi']))
                           + (T(" Confronto incompleto (fermato o cartelle non lette).") if r["incompleto"] else ""))
        self.app.in_fondo(T("Confronto"), lambda stop, av: confronto.confronta(a, b, est, fondo, stop, av), fine)

    def copia(self):
        scelti = self.scelti()
        if not scelti or not self.risultato:
            return
        a, b = self.risultato
        piano = [(p, (b if lato == "a" else a) / rel) for lato, p, rel in scelti
                 if lato in ("a", "b") and not ((b if lato == "a" else a) / rel).exists()]
        try:
            for (lato, _p, _rel), (_da, dest) in zip([x for x in scelti if x[0] in ("a", "b")
                                                      and not ((b if x[0] == "a" else a) / x[2]).exists()], piano):
                confronto.dentro(dest, b if lato == "a" else a)
        except (OSError, ValueError) as e:        # una copia uscirebbe dalla cartella: non parte niente
            self.app.mostra_errore(T("Confronto"), e)
            return
        if not piano or not messagebox.askyesno(T("Confronto"), T("Copiare {0} file nell'altra cartella?\nNiente viene sovrascritto o cancellato.").format(len(piano))):
            return

        def fine(ris):
            n, err, _ = ris
            self.app.stato(T("Copiati: {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else ""))
            if err:
                messagebox.showwarning(T("Confronto"), "\n".join(err[:20]))
            self.confronta()
        self.app.in_fondo(T("Copia"), lambda stop, av: sposta.esegui(piano, True, None, stop, av), fine)

    def specchio(self):
        """Solo le righe spuntate: mancanti copiati in B, diversi aggiornati (la versione di B
        va nel Cestino), i «solo in B» nel Cestino."""
        scelti = self.scelti()
        if not scelti or not self.risultato:
            return
        _a, b = self.risultato
        azioni = confronto.azioni_specchio(scelti, b)
        copie, aggiorna, togli = (sum(1 for x in azioni if x[0] == c) for c in ("copia", "aggiorna", "togli"))
        if togli and self.incompleto:
            messagebox.showwarning(T("Specchio"), T("Confronto incompleto (fermato o cartelle non lette):\nun file «solo in B» potrebbe esserci anche in A.\nRifai il confronto, oppure togli la spunta dai «solo in B»."))
            return
        righe = [T("Rendere B uguale ad A?\n\nB = {0}\n").format(b)]
        if copie:
            righe.append(T("{0} file copiati in B").format(copie))
        if aggiorna:
            righe.append(T("{0} file di B aggiornati: la versione di B va nel Cestino").format(aggiorna))
        if togli:
            righe.append(T("{0} file tolti da B (nel Cestino): in A non ci sono").format(togli))
        if not azioni or not messagebox.askyesno(T("Specchio"), "\n".join(righe) + T("\n\nA non viene toccata.")):
            return

        def fine(r):
            self.app.stato(T("Specchio: copiati {0}, aggiornati {1}, tolti {2}.").format(r['copiati'], r['aggiornati'], r['tolti'])
                           + (T(" Errori {0}.").format(len(r['errori'])) if r["errori"] else ""))
            if r["errori"]:
                messagebox.showwarning(T("Specchio"), "\n".join(r["errori"][:20]))
            self.confronta()
        self.app.in_fondo(T("Specchio"), lambda stop, av: confronto.esegui_specchio(azioni, stop, av, b=b), fine)


# --- Spazio ----------------------------------------------------------------------------------

class SchedaSpazio(Scheda):
    colonne = ("percorso", "file", "peso")
    larghezze = (620, 90, 110)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Spazio")
        self.cartella = self.campo_cartella(T("Cartella"))
        self.canvas = tk.Canvas(self, height=230, highlightthickness=1)
        self.canvas.pack(fill="x", pady=(6, 0))
        self.canvas.bind("<Double-1>", self._dentro)
        self.canvas.bind("<Configure>", lambda e: self._disegna())
        self.risultato, self.rettangoli, self.radice = None, [], None
        self.tabella([(T("Misura"), self.misura), (T("Cartella superiore"), self.su),
                      (T("Cestina i file spuntati"), self.esegui)])

    def misura(self):
        c = self.cartella_valida(self.cartella)
        if not c:
            return

        def fine(r):
            self.risultato, self.radice = r, c
            self.svuota()
            for n, b, q in r["voci"]:
                self.aggiungi(None, (n, q, analisi.misura(b)), bloccato=True)
            self.aggiungi(None, (T("--- file più grandi ---"), "", ""), bloccato=True, tag="spento")
            for b, p in r["grandi"]:
                self.aggiungi(p, (str(p), "", analisi.misura(b)), attivo=False)
            self._disegna()
            self.app.stato(T("{0} file, {1}. Doppio clic su un riquadro per entrare.").format(r['file'], analisi.misura(r['byte'])))
        self.app.in_fondo(T("Misura spazio"), lambda stop, av: spazio.cartelle(c, stop, av), fine)

    def colora(self):
        super().colora()
        if hasattr(self, "canvas"):                # cambio tema: il riquadro si ridisegna coi colori nuovi
            self._disegna()

    def _disegna(self):
        cv = self.canvas
        cv.delete("all")
        p = self.app.palette
        cv.configure(background=p["campo"], highlightbackground=p["bordo"])
        self.rettangoli = []
        if not self.risultato or not self.risultato["voci"]:
            return
        voci = self.risultato["voci"]
        w, h = max(cv.winfo_width(), 50), max(cv.winfo_height(), 50)
        colori = [p["accento"], p["barra"], p["pulsante"], p["fascia"]]
        for x, y, rw, rh, i in spazio.treemap([v[1] for v in voci], w - 2, h - 2):
            nome, b, _q = voci[i]
            colore = colori[0] if i == 0 else colori[1 + i % 3]
            cv.create_rectangle(x + 1, y + 1, x + rw, y + rh, fill=colore, outline=p["bordo"])
            if rw > 70 and rh > 30:
                cv.create_text(x + 6, y + 5, anchor="nw", fill=p["accento_testo"] if i == 0 else p["testo"],
                               text=f"{nome}\n{analisi.misura(b)}", width=int(rw) - 10)
            self.rettangoli.append((x + 1, y + 1, x + rw, y + rh, nome))

    def _dentro(self, e):
        for x0, y0, x1, y1, nome in self.rettangoli:
            if x0 <= e.x <= x1 and y0 <= e.y <= y1 and self.radice and nome != T("(file qui)"):
                nuova = self.radice / nome
                if nuova.is_dir():
                    self.cartella.set(os.path.normpath(nuova))
                    self.misura()
                return

    def su(self):
        c = self.cartella_valida(self.cartella)
        if c and c.parent != c:
            self.cartella.set(os.path.normpath(c.parent))
            self.misura()

    def esegui(self):
        lista = self.scelti()
        if lista and messagebox.askyesno(T("Spazio"), T("Mandare al Cestino {0} file?").format(len(lista))):
            def fine(ris):
                n, err = ris
                self.app.stato(T("Al Cestino: {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else ""))
                self.misura()
            self.app.in_fondo(T("Cestino"), lambda stop, av: pulizia.al_cestino(lista, stop, av), fine)


# --- Cartella osservata ------------------------------------------------------------------------

class SchedaOsserva(Scheda):
    colonne = ("file", "verso", "dimensione")
    larghezze = (360, 360, 100)
    REGOLE = {"per estensione": "estensione", "dalla A alla Z": "az", "tutti in una cartella": "raccogli",
              "per data di scatto": "data"}
    MODI = ["avvisami e aspetto il mio ok", "sposta da solo (si annulla dal Registro)"]

    def __init__(self, app, nb):
        super().__init__(app, nb, "Osserva")
        self.cartella = self.campo_cartella(T("Cartella da osservare"))
        self.destinazione = self.campo_cartella(T("Smista in"))
        f = self.fila(T("Come"))
        self.regola = self.scelta(f, "", list(self.REGOLE), 22)
        self.est = self.voce(f, T("solo estensioni"), 14)
        self.modo = self.scelta(f, "", self.MODI, 38)
        f = self.fila(T("Tempi"))
        self.ogni = self.voce(f, T("controlla ogni (s)"), 5, "10")
        self.stabile = self.voce(f, T("file fermo da (s)"), 5, "10")
        self.stato_testo = ttk.Label(f, style="Nota.TLabel", text=T("Spenta. I file già presenti all'avvio non si toccano."))
        self.stato_testo.pack(side="left")
        self.attiva, self._visti, self._cfg = False, {}, None
        self._giro = 0                               # Avvia/Ferma/Avvia: il giro vecchio in coda si spegne
        self.tabella([(T("Avvia / Ferma"), self.alterna), (T("Sposta gli spuntati"), self.esegui)])

    def alterna(self):
        if self.attiva:
            self.attiva = False
            self.stato_testo.config(text=T("Spenta."))
            return
        c = self.cartella_valida(self.cartella, T("cartella da osservare"))
        d = Path(self.destinazione.get().strip().strip('"'))
        if not c or not self.destinazione.get().strip():
            messagebox.showwarning("Organizer", T("Scegli la cartella da osservare e dove smistare."))
            return
        try:
            ogni, stabile = max(2.0, float(self.ogni.get())), max(0.0, float(self.stabile.get()))
        except ValueError:
            messagebox.showwarning("Organizer", T("I tempi sono numeri di secondi."))
            return
        auto = self.MODI.index(self.modo.get()) == 1
        if auto and not messagebox.askyesno(
                T("Osserva"), T("Ogni file nuovo e fermo verrà spostato senza chiedere.\nSi può annullare dal Registro. Avviare?")):
            return
        self._cfg = dict(cartella=c, destinazione=d, regola=self.REGOLE[self.regola.get()],
                         est=lista_est(self.est.get()), ogni=ogni, stabile=stabile, auto=auto)
        self._visti = {}
        self.svuota()
        osserva.passo(c, self._visti, None, stabile, baseline=True, estensioni=self._cfg["est"])
        self.attiva = True
        self._giro += 1
        self.stato_testo.config(text=T("Accesa: guardo la cartella."))
        self.after(int(ogni * 1000), self._tick, self._giro)

    def _tick(self, giro):
        if not self.attiva or giro != self._giro:
            return
        cfg = self._cfg
        try:
            if not self.app.occupato:
                pronti = osserva.passo(cfg["cartella"], self._visti, None, cfg["stabile"], estensioni=cfg["est"])
                mosse = osserva.piano(pronti[:50], cfg["regola"], cfg["destinazione"]) if pronti else []
                if mosse and cfg["auto"]:
                    self.app.in_fondo(T("Sposta (cartella osservata)"),
                                      lambda stop, av, m=mosse: sposta.esegui(m, False, None, stop, av),
                                      lambda ris: self.app.stato(T("Osserva: spostati {0}.").format(ris[0])
                                                                 + (T(" Errori {0}.").format(len(ris[1])) if ris[1] else "")))
                elif mosse:
                    gia = {self.oggetti[i][0] for i in self.oggetti}
                    for da, a in mosse:
                        if da not in gia:
                            try:
                                dim = analisi.misura(da.stat().st_size)
                            except OSError:
                                continue
                            self.aggiungi((da, a), (da.name, str(a), dim))
                    self.app.stato(T("Osserva: {0} file in attesa del tuo ok.").format(len(self.oggetti)))
        except Exception as e:                      # la sorveglianza non deve mai fermare la finestra
            self.stato_testo.config(text=T("Errore: {0}").format(e))
        if self.attiva:
            self.after(int(cfg["ogni"] * 1000), self._tick, giro)

    def esegui(self):
        self.firma_anteprima = self._firma()          # la lista si riempie da sola: vale con le opzioni di adesso
        lista = self.scelti()
        if not lista:
            return
        mosse = [m for m in lista if m[0].exists()]

        def fine(ris):
            n, err, _ = ris
            self.app.stato(T("Spostati {0}.").format(n) + (T(" Errori {0}.").format(len(err)) if err else ""))
            if err:
                messagebox.showwarning(T("Osserva"), "\n".join(err[:20]))
            gia = {m[0] for m in mosse}
            for iid in [i for i in self.oggetti if self.oggetti[i][0] in gia]:
                self.tree.delete(iid)
                self.oggetti.pop(iid, None)
                self.attivi.discard(iid)
            self._conta()
        self.app.in_fondo(T("Sposta"), lambda stop, av: sposta.esegui(mosse, False, None, stop, av), fine)


# --- Pianificazione -----------------------------------------------------------------------------

class SchedaPianifica(Scheda):
    colonne = ("nome", "comando", "ora", "ultimo giro")
    larghezze = (220, 330, 60, 330)
    TIPI = {"doppioni per contenuto": ["duplicati", "contenuto"], "foto simili": ["duplicati", "foto"],
            "file rotti (controllo veloce)": ["integrita"], "peso delle cartelle": ["spazio"],
            "analisi per estensione": ["analisi"]}

    def __init__(self, app, nb):
        super().__init__(app, nb, "Pianifica")
        f = self.fila(T("Controllo"))
        self.tipo = self.scelta(f, "", list(self.TIPI), 30)
        self.cartella = self.campo_cartella(T("Cartella"))
        f = self.fila(T("Quando"))
        self.ora = self.voce(f, T("ogni giorno alle"), 6, "03:00")
        ttk.Label(f, style="Nota.TLabel", text=T("Solo anteprima: la pianificazione non cancella e non sposta mai. Per agire apri la scheda e conferma.")).pack(side="left")
        self.tabella([(T("Aggiungi"), self.aggiungi), (T("Esegui ora"), self.esegui_ora),
                      (T("Vedi l'ultimo risultato"), self.vedi), (T("Togli"), self.togli)])
        self.aggiorna()

    def aggiorna(self):
        self.svuota()
        for j in pianifica.carica():
            self.aggiungi_riga(j)

    def aggiungi_riga(self, j):
        self.aggiungi(j, (j["nome"], " ".join(j["comando"]), j["ora"], pianifica.riassunto(pianifica.ultimo(j["id"]))),
                      bloccato=True)

    def _selezionata(self):
        sel = self.tree.selection()
        if len(sel) != 1:
            messagebox.showinfo("Organizer", T("Seleziona una riga sola."))
            return None
        return self.oggetti[sel[0]]

    def aggiungi(self, *a, **k):                      # doppio uso: pulsante «Aggiungi» e riga della tabella
        if a:
            return super().aggiungi(*a, **k)
        c = self.cartella_valida(self.cartella)
        if not c:
            return
        cmd = self.TIPI[self.tipo.get()] + [str(c)]
        try:
            j = pianifica.aggiungi(f"{self.tipo.get()}: {c.name or c}", self.ora.get().strip(), cmd)
        except (ValueError, OSError, subprocess.CalledProcessError) as e:
            detail = getattr(e, "stderr", "") or ""
            messagebox.showerror(T("Pianifica"), f"{e}" + (f"\n{detail}" if detail else ""))
            return
        self.aggiorna()
        self.app.stato(T("Pianificata: {0} alle {1}.").format(j['nome'], j['ora']))

    def esegui_ora(self):
        j = self._selezionata()
        if j:
            self.app.in_fondo(T("Controllo pianificato"), lambda stop, av: pianifica.giro(j["id"]),
                              lambda d: (self.aggiorna(), self.app.stato(pianifica.riassunto(d))), fermabile=False)

    def vedi(self):
        j = self._selezionata()
        d = j and pianifica.ultimo(j["id"])
        if not d:
            if j:
                messagebox.showinfo(T("Pianifica"), T("Non è ancora stata eseguita."))
            return
        w = tk.Toplevel(self)
        w.title(j["nome"])
        w.geometry("900x520")
        ttk.Label(w, text=pianifica.riassunto(d) + T("  -  per agire apri la scheda e rifai l'anteprima.")).pack(
            anchor="w", padx=8, pady=6)
        t = tk.Text(w, wrap="none", background=self.app.palette["campo"], foreground=self.app.palette["testo"])
        t.pack(fill="both", expand=True, padx=8, pady=(0, 8))
        t.insert("1.0", json.dumps(d.get("risultato"), ensure_ascii=False, indent=1)[:200000])
        t.configure(state="disabled")

    def togli(self):
        j = self._selezionata()
        if j and messagebox.askyesno(T("Pianifica"), T("Togliere «{0}»?").format(j['nome'])):
            try:
                pianifica.togli(j["id"])
            except (ValueError, OSError) as e:
                messagebox.showerror(T("Pianifica"), str(e))
            self.aggiorna()


# --- Registro ----------------------------------------------------------------------------

class SchedaRegistro(Scheda):
    colonne = ("quando", "tipo", "descrizione", "stato")
    larghezze = (150, 90, 520, 120)

    def __init__(self, app, nb):
        super().__init__(app, nb, "Registro")
        ttk.Label(self.opzioni, text=T("Rinomine, spostamenti, tag e file mandati al Cestino. Seleziona una riga e annullala: i file tornano ai nomi, ai posti e ai tag di prima, o escono dal Cestino.")).grid(row=0, column=0, sticky="w")
        self.tabella([(T("Aggiorna"), self.aggiorna), (T("Annulla il selezionato"), self.annulla),
                      (T("File del giro nel Cestino..."), self.file_del_giro),
                      (T("Apri cartella registro"), lambda: apri(sicuro.cartella_dati() / "registro"))])
        self.aggiorna()

    def aggiorna(self):
        self.svuota()
        for d in sicuro.elenco_registri():
            tipi = {"rinomina": T("rinomina"), "sposta": T("sposta"), "tag": T("tag"), "cestino": T("cestino"),
                    "recupero": T("recupero")}
            self.aggiungi(d["file"], (d["quando"], tipi.get(d["tipo"], d["tipo"]), d.get("descrizione", ""),
                                      T("annullato") if d.get("annullato") else
                                      T("{0} file").format(len(d['tag'])) if d.get("tipo") == "tag" else
                                      T("{0} nel Cestino").format(len(d.get('voci', []))) if d.get("tipo") == "cestino" else
                                      T("{0} mosse").format(len(d.get('mosse', [])))),
                          bloccato=True, tag="spento" if d.get("annullato") else "")

    def file_del_giro(self):
        """Elenco dei file di un giro «cestino»: se ne rimettono solo alcuni."""
        sel = self.tree.selection()
        if len(sel) != 1:
            messagebox.showinfo("Organizer", T("Seleziona una riga sola."))
            return
        f = Path(self.oggetti[sel[0]])
        try:
            d = json.loads(f.read_text(encoding="utf-8"))
        except (OSError, ValueError) as e:
            messagebox.showerror(T("Registro"), str(e))
            return
        if d.get("tipo") != "cestino":
            messagebox.showinfo(T("Registro"), T("Serve solo per i giri «cestino»: gli altri si annullano per intero."))
            return
        w = tk.Toplevel(self)
        w.title(T("File mandati al Cestino"))
        w.geometry("820x420")
        t = ttk.Treeview(w, columns=("percorso", "peso"), show="headings", selectmode="extended")
        t.heading("percorso", text=T("percorso"))
        t.heading("peso", text=T("peso"), anchor="e")
        t.column("percorso", width=680)
        t.column("peso", width=100, anchor="e")
        for i, v in enumerate(d.get("voci", [])):
            t.insert("", "end", iid=str(i), values=(v[0], T("cartella") if v[2] else analisi.misura(v[1])))
        t.pack(fill="both", expand=True, padx=6, pady=6)

        def rimetti():
            scelti = [int(i) for i in t.selection()]
            if not scelti:
                return

            def lavoro(stop, av):
                try:
                    return sicuro.annulla_cestino(f, d, scelti)
                except Exception as e:              # la finestra nascosta deve tornare, non restare persa
                    return e

            def fine(ris):
                if isinstance(ris, Exception):
                    w.deiconify()
                    self.app.mostra_errore(T("Registro"), ris)
                    return
                n, prob = ris
                self.app.stato(T("Rimessi a posto {0} file.").format(n))
                if prob:
                    messagebox.showwarning(T("Registro"), "\n".join(prob[:20]))
                w.destroy()
                self.aggiorna()
            if self.app.occupato:
                messagebox.showinfo("Organizer", T("Aspetta che finisca il lavoro in corso."))
                return
            w.withdraw()
            self.app.in_fondo(T("Ripristino"), lavoro, fine, fermabile=False)
        Pulsante(w, text=T("Rimetti i selezionati dov'erano"), command=rimetti,
                   style="Accento.TButton").pack(pady=(0, 8))

    def annulla(self):
        sel = self.tree.selection()
        if len(sel) != 1:
            messagebox.showinfo("Organizer", T("Seleziona una riga sola."))
            return
        f = self.oggetti[sel[0]]
        if not messagebox.askyesno(T("Annulla"), T("Riportare questi file com'erano?")):
            return

        def fine(ris):
            n, prob = ris
            self.app.stato(T("Rimessi a posto {0} file.").format(n))
            if prob:
                messagebox.showwarning(T("Annulla"), "\n".join(prob[:20]))
            self.aggiorna()
        self.app.in_fondo(T("Annullamento"), lambda stop, av: sicuro.annulla_registro(f), fine)


# --- Programmi (installatore winget) -----------------------------------------------------

def _risorsa(nome: str) -> Path:
    """File incluso nell'exe (PyInstaller) o, da sorgente, nella cartella organizer."""
    base = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent.parent))
    return base / nome


def _cartella_exe() -> Path:
    return Path(sys.executable).parent if getattr(sys, "frozen", False) else Path(__file__).resolve().parent.parent


class _Aggiornamenti:
    """Parte comune delle due schede Programmi: cerca gli aggiornamenti dei programmi gia' installati
    (winget / apt / pacman) e aggiorna solo gli spuntati."""
    vista = "elenco"

    def cerca_aggiornamenti(self):
        from core import aggiorna
        fam = self.fam_aggiorna()
        if not fam:
            messagebox.showinfo(T("Programmi"), T("Sistema non supportato."))
            return

        def fine(righe):
            self.svuota()
            self.vista = "aggiornamenti"
            for nome, ident, attuale, nuova in righe:
                self.aggiungi(ident, (nome, ident, f"{attuale} → {nuova}"), attivo=False)
            self.app.stato(T("{0} aggiornamenti disponibili: spunta quelli da fare.").format(len(righe)) if righe else
                           T("Nessun aggiornamento disponibile."))
        self.app.in_fondo(T("Ricerca aggiornamenti"), lambda stop, av: aggiorna.disponibili(fam), fine, fermabile=False)

    def aggiorna_spuntati(self):
        import subprocess
        from core import aggiorna
        if self.vista != "aggiornamenti":
            messagebox.showinfo(T("Programmi"), T("Premi prima 'Cerca aggiornamenti'."))
            return
        ids = self.scelti()
        if not ids:
            messagebox.showinfo(T("Programmi"), T("Niente di spuntato."))
            return
        fam = self.fam_aggiorna()
        tutto = fam == "pacman"
        domanda = (T("Su Arch si aggiorna tutto il sistema insieme (gli aggiornamenti a pezzi lo rompono). Procedere?")
                   if tutto else T("Aggiornare {0} programmi?").format(len(ids)))
        if not messagebox.askyesno(T("Programmi"), domanda):
            return
        try:
            cmd = aggiorna.comando(fam, ids)
        except ValueError as e:
            messagebox.showwarning(T("Programmi"), str(e))
            return
        if fam == "winget":
            try:
                subprocess.Popen(cmd, creationflags=subprocess.CREATE_NEW_CONSOLE)
            except OSError as e:
                self.app.mostra_errore(T("Programmi"), e)
                return
            self.app.stato(T("Aggiornamento avviato nella finestra nera."))
            return

        def lavoro(stop, av):
            r = subprocess.run(cmd, capture_output=True, text=True, errors="replace")
            return r.returncode, (r.stderr or r.stdout).strip()[-600:]

        def fine(ris):
            codice, coda = ris
            if codice in (126, 127):
                messagebox.showinfo(T("Programmi"), T("Password non data: niente aggiornato."))
            elif codice:
                messagebox.showwarning(T("Programmi"), T("Aggiornamento non riuscito (codice {0}).\n\n{1}").format(codice, coda))
            else:
                self.app.stato(T("Aggiornamento finito."))
            self.cerca_aggiornamenti()
        self.app.in_fondo(T("Aggiornamento"), lavoro, fine, fermabile=False)


class SchedaProgrammi(_Aggiornamenti, Scheda):
    colonne = ("programma", "id winget", "fonte")
    larghezze = (300, 360, 100)

    def fam_aggiorna(self):
        return "winget"

    def __init__(self, app, nb):
        super().__init__(app, nb, "Programmi")
        self.elenco = tk.StringVar(value=str(_cartella_exe() / "programmi.json"))
        self.etichetta(T("Elenco"))
        ttk.Entry(self.opzioni, textvariable=self.elenco).grid(row=self.riga, column=1, sticky="ew", pady=2)
        Pulsante(self.opzioni, text=T("Apri elenco"), command=self.apri).grid(row=self.riga, column=2, padx=4)
        self.riga += 1
        ttk.Label(self.opzioni, style="Nota.TLabel", text=T("Installa con winget i programmi spuntati, in silenzio, saltando quelli già presenti. Chiede i permessi di amministratore.")).grid(
                  row=self.riga, column=0, columnspan=3, sticky="w")
        self.tabella([(T("Ricarica"), self.carica), (T("Prova (non installa)"), lambda: self.lancia(True)),
                      (T("Installa gli spuntati"), lambda: self.lancia(False)),
                      (T("Cerca aggiornamenti"), self.cerca_aggiornamenti),
                      (T("Aggiorna gli spuntati"), self.aggiorna_spuntati)])
        self.carica()

    def _assicura(self) -> Path:
        f = Path(self.elenco.get().strip().strip('"'))
        if not f.exists():
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(_risorsa("programmi.json").read_bytes())
        return f

    def apri(self):
        try:
            apri(self._assicura())
        except OSError as e:
            messagebox.showerror(T("Programmi"), str(e))

    def carica(self):
        import json
        self.svuota()
        self.vista = "elenco"
        try:
            dati = json.loads(self._assicura().read_text(encoding="utf-8-sig"))
        except (OSError, ValueError) as e:
            self.app.stato(T("Elenco non leggibile: {0}").format(e))
            return
        for p in dati.get("programmi", []):
            if isinstance(p, dict) and p.get("id"):
                self.aggiungi(p["id"], (p.get("nome") or p["id"], p["id"], p.get("fonte") or "winget"))
        self.app.stato(T("Elenco: {0} programmi.").format(len(self.oggetti)) if self.oggetti else
                       T("Elenco vuoto: 'Apri elenco' e aggiungi i programmi (id da 'winget search')."))

    def lancia(self, prova: bool):
        import shutil
        import subprocess
        if self.vista != "elenco":
            self.carica()
            return
        ids = self.scelti()
        if not ids:
            messagebox.showinfo(T("Programmi"), T("Niente di spuntato."))
            return
        if not prova and not messagebox.askyesno(T("Programmi"), T("Installare {0} programmi?").format(len(ids))):
            return
        # copia fuori dall'exe: la cartella temporanea di PyInstaller sparisce alla chiusura
        try:
            dest = sicuro.cartella_dati() / "organizer.ps1"
            shutil.copyfile(_risorsa("organizer.ps1"), dest)
            cmd = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(dest),
                   "-Elenco", str(self._assicura()), "-Solo", ",".join(ids), "-Pausa"]
            if prova:
                cmd.append("-Prova")
            subprocess.Popen(cmd, creationflags=subprocess.CREATE_NEW_CONSOLE)
        except OSError as e:
            self.app.mostra_errore(T("Programmi"), e)
            return
        self.app.stato(T("Installazione avviata nella finestra nera.") if not prova else T("Prova avviata."))


class SchedaProgrammiLinux(_Aggiornamenti, Scheda):
    """Programmi su Linux (apt o pacman, permessi chiesti da pkexec) e su macOS (Homebrew, come utente)."""
    colonne = ("programma", "pacchetto", "stato")
    larghezze = (300, 300, 160)

    def fam_aggiorna(self):
        return self.fam

    def __init__(self, app, nb):
        super().__init__(app, nb, "Programmi")
        from core import pacchetti_linux as pl
        self.pl = pl
        self.fam = pl.famiglia()
        self.elenco = sicuro.cartella_dati() / "programmi_linux.json"
        self.etichetta(T("Elenco"))
        ttk.Label(self.opzioni, text=str(self.elenco)).grid(row=self.riga, column=1, sticky="w", pady=2)
        Pulsante(self.opzioni, text=T("Apri elenco"), command=self.apri).grid(row=self.riga, column=2, padx=4)
        self.riga += 1
        sistema = pl.nome_sistema()
        if self.fam == "brew":
            nota = T("{0}: installa con Homebrew i programmi spuntati, saltando quelli già presenti. Nell'elenco il nome va sotto «brew».").format(sistema)
        elif self.fam:
            nota = T("{0}: installa con {1} i programmi spuntati, saltando quelli già presenti. La password la chiede il sistema.").format(sistema, self.fam)
        elif sys.platform == "darwin":
            nota = T("{0}: serve Homebrew (brew.sh).").format(sistema)
        else:
            nota = T("{0}: non supportato (servono apt o pacman).").format(sistema)
        ttk.Label(self.opzioni, style="Nota.TLabel" if self.fam else "Errore.TLabel", text=nota).grid(
            row=self.riga, column=0, columnspan=3, sticky="w")
        self.tabella([(T("Ricarica"), self.carica), (T("Prova (non installa)"), lambda: self.lancia(True)),
                      (T("Installa gli spuntati"), lambda: self.lancia(False)),
                      (T("Cerca aggiornamenti"), self.cerca_aggiornamenti),
                      (T("Aggiorna gli spuntati"), self.aggiorna_spuntati)])
        self.carica()

    def _assicura(self) -> Path:
        if not self.elenco.exists():
            self.elenco.write_bytes(_risorsa("programmi_linux.json").read_bytes())
        return self.elenco

    def apri(self):
        try:
            apri(self._assicura())
        except OSError as e:
            messagebox.showerror(T("Programmi"), str(e))

    def carica(self):
        import json
        self.svuota()
        self.vista = "elenco"
        if not self.fam:
            self.app.stato(T("Serve Homebrew (brew.sh).") if sys.platform == "darwin" else T("Sistema non supportato: servono apt o pacman."))
            return
        try:
            dati = json.loads(self._assicura().read_text(encoding="utf-8-sig"))
        except (OSError, ValueError) as e:
            self.app.stato(T("Elenco non leggibile: {0}").format(e))
            return
        voci = [v for v in dati.get("programmi", []) if isinstance(v, dict)] if isinstance(dati, dict) else []
        fam = self.fam

        def lavoro(stop, av):
            out = []
            for i, v in enumerate(voci):
                nome_p = self.pl.pacchetto(v, fam)
                if nome_p:
                    out.append((v.get("nome") or nome_p, nome_p, self.pl.installato(nome_p, fam)))
                else:
                    out.append((v.get("nome") or "?", T("nessun nome valido per {0}").format(fam), None))
                av(i + 1, len(voci))
            return out

        def fine(righe):
            for nome, pacc, gia in righe:
                stato = T("già presente") if gia else (T("da installare") if gia is False else T("saltato"))
                self.aggiungi(pacc, (nome, pacc, stato), attivo=gia is False,
                              tag="spento" if gia else ("problema" if gia is None else ""), bloccato=gia is not False)
            self.app.stato(T("Elenco: {0} programmi.").format(len(righe)) if righe else
                           T("Elenco vuoto: 'Apri elenco' e aggiungi i programmi."))
        self.app.in_fondo(T("Controllo programmi"), lavoro, fine)

    def lancia(self, prova: bool):
        import subprocess
        if self.vista != "elenco":
            self.carica()
            return
        nomi = self.scelti()
        if not nomi:
            messagebox.showinfo(T("Programmi"), T("Niente di spuntato."))
            return
        try:
            cmd = self.pl.comando(self.fam, nomi)
        except ValueError as e:
            messagebox.showwarning(T("Programmi"), str(e))
            return
        if prova:
            messagebox.showinfo(T("Programmi (prova)"), T("Verrebbe eseguito:\n\n") + " ".join(cmd))
            return
        if self.pl.manca_pkexec():
            messagebox.showwarning(T("Programmi"), T("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."))
            return
        if not messagebox.askyesno(T("Programmi"), T("Installare {0} programmi con {1}?").format(len(nomi), self.fam)):
            return

        def lavoro(stop, av):
            r = subprocess.run(cmd, capture_output=True, text=True, errors="replace")
            esiti = {n: self.pl.installato(n, self.fam) for n in nomi}
            return r.returncode, (r.stderr or r.stdout).strip()[-600:], esiti

        def fine(ris):
            codice, coda, esiti = ris
            ok = sum(esiti.values())
            self.app.stato(T("Installati {0} su {1}.").format(ok, len(esiti)))
            if codice in (126, 127):
                messagebox.showinfo(T("Programmi"), T("Password non data: niente installato."))
            elif ok < len(esiti):
                messagebox.showwarning(T("Programmi"), T("Non installati: ") + ", ".join(n for n, v in esiti.items() if not v)
                                       + (f"\n\n{coda}" if coda else ""))
            self.carica()
        self.app.in_fondo(T("Installazione"), lavoro, fine, fermabile=False)


# --- finestra ------------------------------------------------------------------------------

class SchedaImpostazioni(Scheda):
    """Scelte che valgono per tutto il programma, e i profili (i valori di tutte le sezioni insieme)."""

    def __init__(self, app, nb):
        super().__init__(app, nb, "Impostazioni")
        f = self.fila(T("Lingua"))
        self.codici = [""] + list(lingua.LINGUE)
        nomi_lingue = [T("automatica (lingua del sistema)")] + list(lingua.LINGUE.values())
        scelta = lingua.codice_valido(impostazioni.leggi().get("lingua")) or ""
        self.lingua = tk.StringVar(value=nomi_lingue[self.codici.index(scelta)])
        self.elenco_lingue = ttk.Combobox(f, textvariable=self.lingua, values=nomi_lingue, width=30, state="readonly")
        self.elenco_lingue.pack(side="left", padx=(0, 10))
        self.elenco_lingue.bind("<<ComboboxSelected>>", lambda e: self._lingua())
        ttk.Label(f, style="Nota.TLabel", text=T("Vale dal prossimo avvio di Organizer.")).pack(side="left")
        f = self.fila(T("All'avvio"))
        self.ricorda = self.spunta(f, T("ricorda gli ultimi valori di ogni sezione"), impostazioni.generale("ricorda"))
        Pulsante(f, text=T("Dimentica i valori ricordati"), command=self.dimentica).pack(side="left")
        f = self.fila(T("Versione"))
        self.avviso = self.spunta(f, T("avvisa quando esce una versione nuova"), impostazioni.generale("avviso_versione"))
        Pulsante(f, text=T("Controlla adesso"), command=lambda: app.controlla_versione(True)).pack(side="left", padx=(0, 10))
        f = self.fila()
        ttk.Label(f, style="Nota.TLabel", text=T("Una lettura al giorno dal sito, senza mandare niente. Non scarica e non installa.")).pack(side="left")
        self.menu_cartelle = None
        if menu_esplora.disponibile():
            f = self.fila(T("Esplora risorse"))
            self.menu_cartelle = self.spunta(f, T("voce «Apri con Organizer» nel menu delle cartelle (tasto destro)"),
                                             menu_esplora.attivo())
            self.menu_cartelle.trace_add("write", lambda *a: self._menu())
        f = self.fila(T("Profili"))
        self.profilo = tk.StringVar()
        self.elenco_profili = ttk.Combobox(f, textvariable=self.profilo, width=30, state="readonly")
        self.elenco_profili.pack(side="left", padx=(0, 10))
        Pulsante(f, text=T("Carica"), command=self.carica).pack(side="left", padx=(0, 8))
        Pulsante(f, text=T("Salva tutte le sezioni come profilo..."), command=self.salva).pack(side="left", padx=(0, 8))
        Pulsante(f, text=T("Elimina"), command=self.elimina).pack(side="left")
        f = self.fila()
        ttk.Label(f, style="Nota.TLabel", text=T("Un profilo ricorda i campi di tutte le sezioni insieme. Le preimpostazioni di una sola sezione si salvano in alto a destra, dentro la sezione.")).pack(side="left")
        self.ricorda.trace_add("write", lambda *a: self._generale("ricorda", self.ricorda))
        self.avviso.trace_add("write", lambda *a: self._generale("avviso_versione", self.avviso))
        self._elenca()

    def valori(self, ricordo=False):               # le impostazioni generali non sono «campi della sezione»
        return {}

    def metti_valori(self, d, ricordo=False):
        pass

    def colora(self):
        pass

    def _lingua(self):
        try:
            impostazioni.metti_generale("lingua", self.codici[self.elenco_lingue.current()])
        except OSError as e:
            self.app.mostra_errore(T("Impostazioni"), e)
            return
        self.app.stato(T("Lingua salvata: vale dal prossimo avvio di Organizer."))

    def _generale(self, chiave, v):
        try:
            impostazioni.metti_generale(chiave, bool(v.get()))
        except OSError as e:
            self.app.mostra_errore(T("Impostazioni"), e)

    def _menu(self):
        try:
            if self.menu_cartelle.get():
                exe = sys.executable if getattr(sys, "frozen", False) else ""
                menu_esplora.metti(pianifica.avvio_exe(), exe)
            else:
                menu_esplora.togli()
        except (OSError, ValueError) as e:
            self.app.mostra_errore(T("Impostazioni"), e)

    def _elenca(self):
        nomi_ = list(impostazioni.profili())
        self.elenco_profili.config(values=nomi_)
        if self.profilo.get() not in nomi_:
            self.profilo.set(nomi_[0] if nomi_ else "")

    def dimentica(self):
        if not messagebox.askyesno(T("Impostazioni"), T("Dimenticare gli ultimi valori di ogni sezione?\nPreimpostazioni e profili restano.")):
            return
        try:
            impostazioni.salva_ultime({})
        except OSError as e:
            self.app.mostra_errore(T("Impostazioni"), e)
            return
        self.app.dimenticati = True                # altrimenti la chiusura li riscriverebbe
        self.app.stato(T("Valori ricordati cancellati."))

    def carica(self):
        p = impostazioni.profili().get(self.profilo.get())
        if p is None:
            return
        self.app.metti_tutte(p)
        self.app.stato(T("Profilo «{0}» caricato.").format(self.profilo.get()))

    def salva(self):
        nome = simpledialog.askstring(T("Profilo"), T("Nome del profilo:"), initialvalue=self.profilo.get(), parent=self)
        if not nome:
            return
        try:
            nome = impostazioni.nome_valido(nome)
            if nome in impostazioni.profili() and not messagebox.askyesno(T("Profilo"), T("«{0}» esiste: sostituirlo?").format(nome)):
                return
            impostazioni.salva_profilo(nome, self.app.tutte_le_sezioni())
        except (OSError, ValueError) as e:
            self.app.mostra_errore(T("Profilo"), e)
            return
        self.profilo.set(nome)
        self._elenca()
        self.app.stato(T("Profilo «{0}» salvato.").format(nome))

    def elimina(self):
        nome = self.profilo.get()
        if not nome or not messagebox.askyesno(T("Profilo"), T("Eliminare il profilo «{0}»?").format(nome)):
            return
        try:
            impostazioni.togli_profilo(nome)
        except OSError as e:
            self.app.mostra_errore(T("Profilo"), e)
        self._elenca()


class App(tk.Tk):
    def __init__(self, cartella=None):
        super().__init__(className="Organizer")   # Linux: lega la finestra alla voce di menu
        self._trascina = None
        try:                                       # trascinare una cartella sui campi: se manca, si fa senza
            from tkinterdnd2 import DND_FILES, TkinterDnD
            TkinterDnD._require(self)
            self._trascina = DND_FILES
        except Exception:
            pass
        self.title(f"Organizer {VERSIONE}")
        if os.name != "nt":
            try:
                self.iconphoto(True, tk.PhotoImage(file=str(_risorsa("icona.png"))))
            except tk.TclError:
                pass
        self.geometry("1200x760")
        self.minsize(900, 560)
        self.nome_tema = tema.leggi_scelta(sicuro.cartella_dati())
        self.palette = tema.applica(self, self.nome_tema)
        imposta_palette(self.palette)              # prima dei pulsanti: le immagini sono di QUESTA finestra
        self.schede = []
        self.coda = queue.Queue()
        self.stop = threading.Event()
        self.occupato = False
        # barra di stato PRIMA delle schede: alcune la usano gia' nel costruttore
        basso = ttk.Frame(self, padding=(6, 4))
        basso.pack(side="bottom", fill="x")
        self.barra = ttk.Progressbar(basso, length=220, mode="determinate")
        self.barra.pack(side="left")
        self.btn_stop = Pulsante(basso, text=T("Ferma"), command=self.stop.set, state="disabled")
        self.btn_stop.pack(side="left", padx=6)
        self.testo = ttk.Label(basso, text=T("Pronto"), style="Nota.TLabel")
        self.testo.pack(side="left", padx=6)
        self.btn_tema = Pulsante(basso, command=self.cambia_tema)
        self.btn_tema.pack(side="right")
        self._etichetta_tema()
        Pulsante(basso, text=T("Informazioni e licenza"), command=self.informazioni).pack(side="right", padx=8)
        self.nuova = None
        self.btn_versione = Pulsante(basso, style="Accento.TButton", command=self.mostra_versione)   # nascosto finche' non serve
        imposta_palette(self.palette)
        corpo = ttk.Frame(self)
        corpo.pack(fill="both", expand=True)
        nb = ttk.Notebook(self)                    # schede nascoste: si sceglie dal menu a sinistra
        self.nb = nb
        programmi = SchedaProgrammi if os.name == "nt" else SchedaProgrammiLinux
        for cls in (programmi, SchedaRinomina, SchedaDuplicati, SchedaSposta, SchedaPulizia, SchedaIntegrita, SchedaImpronte, SchedaArchivi, SchedaNomi, SchedaPdf, SchedaMedia, SchedaTag, SchedaImmagini, SchedaAnalisi, SchedaConfronto, SchedaSpazio, SchedaOsserva, SchedaPianifica):
            self.schede.append(cls(self, nb))
        self.registro = SchedaRegistro(self, nb)
        self.schede.append(self.registro)
        self.schede.append(SchedaImpostazioni(self, nb))
        for s in self.schede:
            s.spiegazioni_a_capo()
        nb.bind("<<NotebookTabChanged>>", lambda e: nb.select() == str(self.registro) and self.registro.aggiorna())
        self._menu_laterale(corpo, nb)
        if impostazioni.generale("ricorda"):
            self.metti_tutte(impostazioni.ultime(), ricordo=True)
        # lingua cambiata: la voce in Esplora risorse la segue. Mai nei collaudi (lingua o dati
        # forzati dall'ambiente): riscriverebbero la voce vera dell'utente
        if not os.environ.get("ORGANIZER_LINGUA") and not os.environ.get("ORGANIZER_DATI"):
            try:
                menu_esplora.aggiorna_testo()
            except OSError:
                pass
        if cartella:                               # «Apri con Organizer» da una cartella
            for s in self.schede:
                v = getattr(s, "cartella", None) or getattr(s, "sorg", None)
                if isinstance(v, tk.StringVar):
                    v.set(cartella)
        self.protocol("WM_DELETE_WINDOW", self.chiudi)
        self.after(100, self._leggi_coda)
        self.after(4000, self.controlla_versione)

    GRUPPI_MENU = (
        ("Strumenti file", (("Rinomina", "ren"), ("Duplicati", "dup"), ("Sposta e smista", "mov"),
                            ("Pulizia", "cln"), ("Integrità", "int"), ("Impronte", "imp"),
                            ("Archivi", "arc"), ("Nomi problematici", "nom"))),
        ("Controllo", (("Confronto", "cmp"), ("Spazio", "spc"), ("Analisi", "ana"))),
        ("Automatico", (("Osserva", "eye"), ("Pianifica", "clk"))),
        ("Media", (("Media", "med"), ("Tag", "tag"), ("Immagini", "img"), ("PDF e fumetti", "pdf"))),
        ("Sistema", (("Programmi", "app"), ("Registro", "reg"), ("Impostazioni", "set"))),
    )

    def _menu_laterale(self, corpo, nb):
        titoli = {nb.tab(i, "text"): t for i, t in enumerate(nb.tabs())}
        gruppi = [(T(g), [(t, T(t), ic) for t, ic in voci if t in titoli]) for g, voci in self.GRUPPI_MENU]

        def scelto(titolo):
            nb.select(titoli[titolo])
            self.titolo_pagina.config(text=T(titolo))
            self._elenca_preimpostate()

        self.menu = Navigazione(corpo, gruppi, scelto, titolo="Organizer")
        self.menu.pack(side="left", fill="y")
        destra = ttk.Frame(corpo)
        destra.pack(side="left", fill="both", expand=True)
        testa = ttk.Frame(destra)
        testa.pack(fill="x", padx=18, pady=(14, 0))
        self.titolo_pagina = ttk.Label(testa, style="Titolo.TLabel")
        self.titolo_pagina.pack(side="left")
        # preimpostazioni della sezione che si vede: scegliere una voce la applica
        self.pre = ttk.Frame(testa)
        Pulsante(self.pre, text=T("Togli"), command=self.togli_preimpostata).pack(side="right")
        Pulsante(self.pre, text=T("Salva..."), command=self.salva_preimpostata).pack(side="right", padx=6)
        self.pre_nome = tk.StringVar()
        self.pre_elenco = ttk.Combobox(self.pre, textvariable=self.pre_nome, width=26, state="readonly")
        self.pre_elenco.pack(side="right")
        self.pre_elenco.bind("<<ComboboxSelected>>", lambda e: self.applica_preimpostata())
        ttk.Label(self.pre, text=T("Preimpostazioni"), style="Nota.TLabel").pack(side="right", padx=(0, 6))
        nb.pack(in_=destra, fill="both", expand=True, padx=6, pady=(4, 0))
        self.menu.scegli(gruppi[0][1][0][0])

    def informazioni(self):
        messagebox.showinfo("Organizer " + VERSIONE, INFORMAZIONI.format(VERSIONE))

    # --- impostazioni salvate ---------------------------------------------------------------
    @staticmethod
    def _sezione(s) -> str:
        """Nome con cui si salvano i valori di una scheda: non cambia con la lingua."""
        return type(s).__name__.removeprefix("Scheda")

    def scheda_corrente(self):
        return self.nb.nametowidget(self.nb.select())

    def tutte_le_sezioni(self, ricordo=False) -> dict:
        return {self._sezione(s): v for s in self.schede for v in [s.valori(ricordo)] if v}

    def metti_tutte(self, valori: dict, ricordo=False):
        for s in self.schede:
            v = valori.get(self._sezione(s))
            if v:
                try:
                    s.metti_valori(v, ricordo)
                except tk.TclError:
                    pass                           # un valore salvato che il campo non accetta: resta com'e'

    def _elenca_preimpostate(self):
        s = self.scheda_corrente()
        if not s.valori():
            self.pre.pack_forget()
            return
        nomi_ = list(impostazioni.preimpostate(self._sezione(s)))
        self.pre_elenco.config(values=nomi_)
        if self.pre_nome.get() not in nomi_:
            self.pre_nome.set("")
        self.pre.pack(side="right")

    def applica_preimpostata(self):
        s = self.scheda_corrente()
        v = impostazioni.preimpostate(self._sezione(s)).get(self.pre_nome.get())
        if v:
            s.metti_valori(v)
            self.stato(T("Preimpostazione «{0}» applicata.").format(self.pre_nome.get()))

    def salva_preimpostata(self):
        s = self.scheda_corrente()
        nome = simpledialog.askstring(T("Preimpostazione"), T("Nome per i valori di questa sezione:"),
                                      initialvalue=self.pre_nome.get(), parent=self)
        if not nome:
            return
        try:
            nome = impostazioni.nome_valido(nome)
            sezione = self._sezione(s)
            if nome in impostazioni.preimpostate(sezione) and not messagebox.askyesno(
                    T("Preimpostazione"), T("«{0}» esiste: sostituirla?").format(nome)):
                return
            impostazioni.salva_preimpostata(sezione, nome, s.valori())
        except (OSError, ValueError) as e:
            self.mostra_errore(T("Preimpostazione"), e)
            return
        self.pre_nome.set(nome)
        self._elenca_preimpostate()
        self.stato(T("Preimpostazione «{0}» salvata.").format(nome))

    def togli_preimpostata(self):
        nome = self.pre_nome.get()
        if not nome or not messagebox.askyesno(T("Preimpostazione"), T("Togliere «{0}»?").format(nome)):
            return
        try:
            impostazioni.togli_preimpostata(self._sezione(self.scheda_corrente()), nome)
        except OSError as e:
            self.mostra_errore(T("Preimpostazione"), e)
        self._elenca_preimpostate()

    def chiudi(self):
        """Alla chiusura si ricordano i campi di ogni sezione (se scelto nelle Impostazioni)."""
        try:
            if impostazioni.generale("ricorda") and not getattr(self, "dimenticati", False):
                impostazioni.salva_ultime(self.tutte_le_sezioni(ricordo=True))
        except Exception:
            pass                                   # non ricordare non deve impedire di chiudere
        self.destroy()

    # --- trascinare una cartella su un campo ---------------------------------------------------
    def accetta_trascinamento(self, campo, v):
        if not self._trascina:
            return

        def lasciato(e):
            try:
                voci = self.tk.splitlist(e.data)
            except tk.TclError:
                return
            if voci:
                p = Path(voci[0])
                v.set(os.path.normpath(p if p.is_dir() else p.parent))
        try:
            campo.drop_target_register(self._trascina)
            campo.dnd_bind("<<Drop>>", lasciato)
        except Exception:
            pass

    # --- avviso di versione nuova ----------------------------------------------------------------
    def controlla_versione(self, forza=False):
        def corri():
            try:
                self.coda.put(("versione", versione.controlla(VERSIONE, forza), forza))
            except Exception:
                self.coda.put(("versione", None, forza))
        if forza or versione.da_controllare():
            threading.Thread(target=corri, daemon=True).start()

    def _versione_trovata(self, r, forza):
        if r is None:
            if forza:
                messagebox.showinfo("Organizer", T("Nessuna versione più nuova della {0} (o sito non raggiungibile).").format(VERSIONE))
            return
        self.nuova = r
        self.btn_versione.config(text=T("Versione {0} disponibile").format(r['versione']))
        self.btn_versione.pack(side="right", padx=8)
        if forza:
            self.mostra_versione()

    def mostra_versione(self):
        r = self.nuova
        sha = r["sha256"].get(versione.chiave_sistema())
        testo = T("È uscita la versione {0} (hai la {1}).\n\n").format(r['versione'], VERSIONE)
        if sha:
            testo += T("Impronta SHA-256 del file:\n{0}\n\n").format(sha)
        if messagebox.askyesno("Organizer", testo + T("Aprire la pagina per scaricarla?\nOrganizer non scarica e non installa niente da solo.")):
            webbrowser.open(versione.PAGINA)

    def _etichetta_tema(self):
        self.btn_tema.config(text=T("Tema chiaro") if self.nome_tema == "scuro" else T("Tema scuro"))

    def cambia_tema(self):
        """Dissolvenza della finestra, cambio dei colori a finestra quasi trasparente, ritorno."""
        nuovo = "chiaro" if self.nome_tema == "scuro" else "scuro"
        passi = [0.92, 0.8, 0.66, 0.55]

        def scendi(i=0):
            if i < len(passi):
                self.attributes("-alpha", passi[i])
                return self.after(16, scendi, i + 1)
            self.nome_tema = nuovo
            self.palette = tema.applica(self, nuovo)
            imposta_palette(self.palette)
            for s in self.schede:
                s.colora()
            self._etichetta_tema()
            try:
                tema.salva_scelta(sicuro.cartella_dati(), nuovo)
            except OSError:
                pass                               # tema cambiato lo stesso, solo non ricordato
            sali()

        def sali(i=0):
            if i < len(passi):
                self.attributes("-alpha", passi[::-1][i])
                return self.after(16, sali, i + 1)
            self.attributes("-alpha", 1.0)
        scendi()

    def stato(self, t):
        self.testo.config(text=t)

    def in_fondo(self, nome, lavoro, fine, fermabile=True):
        """lavoro(stop, avanzamento) gira in un thread; fine(risultato) nel thread della finestra."""
        if self.occupato:
            messagebox.showinfo("Organizer", T("Aspetta che finisca il lavoro in corso."))
            return
        self.occupato = True
        self.firme_al_via = {id(s): s._firma() for s in self.schede}
        self.stop.clear()
        self.btn_stop.config(state="normal" if fermabile else "disabled")
        self.barra.config(mode="indeterminate")
        self.barra.start(12)
        self.stato(f"{nome}...")

        def av(fatto, totale, unita=""):
            self.coda.put(("av", fatto, totale, unita))

        def corri():
            # BaseException: anche un errore insolito libera la finestra (mai "occupato" per sempre)
            try:
                self.coda.put(("fine", fine, lavoro(self.stop, av)))
            except BaseException as e:
                self.coda.put(("errore", nome, e))
        threading.Thread(target=corri, daemon=True).start()

    @staticmethod
    def mostra_errore(titolo, e):
        """ValueError = scelta da correggere (avviso semplice); il resto = errore con il tipo."""
        if isinstance(e, InterruptedError):
            messagebox.showinfo(titolo, T("Fermato."))
        elif isinstance(e, ValueError):
            messagebox.showwarning(titolo, str(e))
        elif isinstance(e, FileNotFoundError):
            messagebox.showwarning(titolo, T("Non trovato: {0}").format(e.filename or e))
        elif isinstance(e, PermissionError):
            messagebox.showwarning(titolo, T("Accesso negato: {0}\nFile aperto in un altro programma o cartella protetta.").format(e.filename or e))
        else:
            messagebox.showerror(titolo, f"{type(e).__name__}: {e}")

    def _leggi_coda(self):
        try:
            while True:
                m = self.coda.get_nowait()
                if m[0] == "versione":
                    self._versione_trovata(m[1], m[2])
                    continue
                if m[0] == "av":
                    fatto, totale = m[1], m[2]
                    if totale:
                        self.barra.stop()
                        self.barra.config(mode="determinate", maximum=totale, value=fatto)
                        self.stato(f"{fatto}/{totale} {m[3]}".rstrip())
                    else:
                        self.stato(T("{0} file letti...").format(fatto))
                    continue
                self.occupato = False
                self.barra.stop()
                self.barra.config(mode="determinate", value=0)
                self.btn_stop.config(state="disabled")
                al_via = self.firme_al_via
                if m[0] == "fine":
                    fermato = self.stop.is_set()
                    try:
                        m[1](m[2])
                    except Exception as e:
                        self.mostra_errore("Organizer", e)
                    if fermato:                    # mai un elenco a meta' scambiato per completo
                        self.stato(T("Fermato, risultato parziale. ") + self.testo.cget("text"))
                else:
                    self.stato(T("{0}: errore").format(m[1]))
                    self.mostra_errore(m[1], m[2])
                storti = sicuro.annuncia_storti()
                if storti:
                    self.stato(self.testo.cget("text") + " · " + storti)
                # `fine` puo' aver gia' avviato un altro lavoro (anteprima rifatta dopo Esegui) con le
                # SUE firme: azzerarle farebbe valere per quell'elenco le opzioni di adesso
                if self.firme_al_via is al_via:
                    self.firme_al_via = None
        except queue.Empty:
            pass
        self.after(100, self._leggi_coda)


def _console_windows():
    """L'exe e' 'windowed': per scrivere nel terminale che l'ha lanciato ci si aggancia ad esso."""
    try:
        # uscita gia' rediretta (> file, | pipe): resta quella, solo i flussi mancanti vanno alla console
        if (sys.stdout is None or sys.stderr is None) and ctypes.windll.kernel32.AttachConsole(-1):
            if sys.stdout is None:
                sys.stdout = open("CONOUT$", "w", encoding="utf-8", buffering=1)
            if sys.stderr is None:
                sys.stderr = open("CONOUT$", "w", encoding="utf-8", buffering=1)
    except Exception:
        pass


if __name__ == "__main__":
    aperta = None
    if sys.platform == "darwin":                 # il Finder puo' aggiungere -psn_0_123: non e' una riga di comando
        sys.argv[1:] = [a for a in sys.argv[1:] if not a.startswith("-psn_")]
    if len(sys.argv) > 1 and sys.argv[1] == "apri":     # dal menu delle cartelle: finestra gia' su quella cartella
        aperta = menu_esplora.cartella_da_argomenti(sys.argv[2:])
        del sys.argv[1:]
    if len(sys.argv) > 1:                       # con argomenti: riga di comando, senza finestra
        from core import cli
        if os.name == "nt":
            _console_windows()
        sys.exit(cli.main(sys.argv[1:]))
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(1)
    except Exception:
        pass
    App(aperta).mainloop()
