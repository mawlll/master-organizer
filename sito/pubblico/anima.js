// Tema e movimento. Caricato nel <head> senza defer: il tema si decide prima del disegno,
// cosi' la pagina non lampeggia. Senza JavaScript: tema del sistema, pulsante per Windows, tutto visibile e fermo.
(function () {
  var radice = document.documentElement;
  var fermo = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  function salvato() {
    try { return localStorage.getItem("organizer-tema"); } catch (e) { return null; }
  }
  var scuroWin = window.matchMedia("(prefers-color-scheme: dark)");
  radice.dataset.tema = salvato() || (scuroWin.matches ? "scuro" : "chiaro");
  scuroWin.addEventListener("change", function (e) {
    if (!salvato()) radice.dataset.tema = e.matches ? "scuro" : "chiaro";
  });

  function cambiaTema() {
    var nuovo = radice.dataset.tema === "scuro" ? "chiaro" : "scuro";
    function applica() {
      radice.dataset.tema = nuovo;
      try { localStorage.setItem("organizer-tema", nuovo); } catch (e) { /* navigazione privata */ }
      aggiornaBottone();
    }
    if (fermo) return applica();
    if (document.startViewTransition) return document.startViewTransition(applica);
    radice.classList.add("sfoca");                // browser senza View Transitions
    setTimeout(function () {
      applica();
      requestAnimationFrame(function () { radice.classList.remove("sfoca"); });
    }, 180);
  }

  function aggiornaBottone() {
    var b = document.querySelector(".tema");
    if (!b) return;
    var inglese = radice.lang === "en";
    var scuro = radice.dataset.tema === "scuro";
    var testo = inglese ? (scuro ? "Switch to light theme" : "Switch to dark theme")
                        : (scuro ? "Passa al tema chiaro" : "Passa al tema scuro");
    b.setAttribute("aria-label", testo);
    b.title = testo;
  }

  // menu laterale: Esc lo chiude (il resto lo fa <details>)
  document.addEventListener("keydown", function (e) {
    var m = e.key === "Escape" && document.querySelector(".menu[open]");
    if (m) { m.open = false; m.querySelector("summary").focus(); }
  });

  // pulsante di download sul sistema di chi visita: Linux = AppImage, Mac = sezione macOS (due .dmg);
  // telefoni e sistemi non riconosciuti: resta Windows, con gli altri sistemi elencati sotto
  function sistemaVisitatore() {
    var ua = navigator.userAgent || "";
    if (/Android|iPhone|iPad|iPod/.test(ua)) return "";
    if (/Macintosh|Mac OS X/.test(ua)) return navigator.maxTouchPoints > 1 ? "" : "mac";
    if (/Linux|X11|CrOS/.test(ua)) return "linux";
    return "";
  }
  function pulsanteGiusto() {
    var os = sistemaVisitatore(), b = document.querySelector(".azioni .bottone");
    if (!os || !b) return;
    document.querySelectorAll(".azioni .nota[data-os]").forEach(function (n) { n.hidden = n.dataset.os !== os; });
  }

  if (!fermo && "IntersectionObserver" in window) radice.classList.add("js");

  document.addEventListener("DOMContentLoaded", function () {
    var b = document.querySelector(".tema");
    if (b) { b.hidden = false; b.addEventListener("click", cambiaTema); aggiornaBottone(); }
    pulsanteGiusto();
    // quanti download in tutto: la riga compare solo se il numero arriva
    var conto = document.querySelector("[data-conto]");
    if (conto && window.fetch) {
      fetch("/conto.txt").then(function (r) { return r.ok ? r.text() : ""; }).then(function (t) {
        var n = parseInt(t, 10);
        if (n > 0) {
          conto.querySelector("strong").textContent = n.toLocaleString(radice.lang || undefined);
          conto.hidden = false;
        }
      }).catch(function () {});
    }
    // donazioni: «Copia» accanto a ogni indirizzo (senza appunti del browser resta nascosto)
    if (navigator.clipboard) {
      document.querySelectorAll("button[data-copia]").forEach(function (c) {
        var scritta = c.textContent;
        c.hidden = false;
        c.addEventListener("click", function () {
          navigator.clipboard.writeText(c.dataset.copia).then(function () {
            c.textContent = c.dataset.copiato;
            setTimeout(function () { c.textContent = scritta; }, 2000);
          });
        });
      });
    }
    // «Copia» accanto a ogni riga di comando da terminale
    if (navigator.clipboard) {
      document.querySelectorAll(".comandi[data-copia] li").forEach(function (riga) {
        var elenco = riga.parentNode, comando = riga.querySelector("code"), c = document.createElement("button");
        c.type = "button";
        c.textContent = elenco.dataset.copia;
        c.addEventListener("click", function () {
          navigator.clipboard.writeText(comando.textContent).then(function () {
            c.textContent = elenco.dataset.copiato;
            setTimeout(function () { c.textContent = elenco.dataset.copia; }, 2000);
          });
        });
        riga.appendChild(c);
      });
    }
    if (!radice.classList.contains("js")) return;

    // in una griglia o nell'anteprima, ogni elemento parte un poco dopo il precedente
    document.querySelectorAll(".schede, .regole, ol.passi").forEach(function (g) {
      Array.prototype.forEach.call(g.children, function (el, i) {
        el.style.setProperty("--ritardo", Math.min(i, 8) * 70 + "ms");
      });
    });
    document.querySelectorAll(".finestra .nuovo").forEach(function (el, i) {
      el.style.setProperty("--ritardo", 500 + i * 160 + "ms");
    });

    var scelti = document.querySelectorAll(
      ".apertura h1, .apertura p, .azioni, .anteprima, section h2, section .sotto, .novita h3, h3.linux, .comandi," +
      " .scheda, .regole li, .galleria figure, .scarica, .requisiti, .avviso, ol.passi li, .novita ul"
    );
    var guarda = new IntersectionObserver(function (voci) {
      voci.forEach(function (v) { v.target.classList.toggle("visibile", v.isIntersecting); });
    }, { threshold: 0.12, rootMargin: "0px 0px -6% 0px" });
    scelti.forEach(function (el) { el.classList.add("rivela"); guarda.observe(el); });
  });
})();
