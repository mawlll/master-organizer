// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.app.Activity
import android.content.pm.ActivityInfo
import android.os.SystemClock
import android.text.format.DateFormat
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Quanto passato tiene il grafico. */
private const val STORIA_MS = 120_000L

/** Fra due punti piu' lontani di cosi' il grafico non tira una riga: in mezzo non si sa. */
private const val BUCO_MS = 5_000L

private class Punto(val quando: Long, val valore: Float)

/** Le pagine nell'ordine di serie: e' quello che si vede con un Organizer di prima, che non ne manda uno. */
private val PAGINE = listOf("pannello", "build", "negozio", "obiettivi")

/** Come sul PC si vuole questa pagina per il gioco aperto: le pagine da sinistra a destra, e i blocchi da non mostrare. */
private data class Schermata(val pagine: List<String> = PAGINE, val nascosti: Set<String> = emptySet())

private fun schermata(o: JSONObject?): Schermata {
    if (o == null) return Schermata()
    val scritte = o.optJSONArray("pagine")?.testi().orEmpty().filter { it in PAGINE }.distinct()
    val pagine = when {
        scritte.isEmpty() -> PAGINE
        "pannello" in scritte -> scritte
        else -> listOf("pannello") + scritte
    }
    return Schermata(pagine, o.optJSONArray("nascosti")?.testi()?.toSet().orEmpty())
}

/** Quello che il gioco aperto ha dato finora: fra una partita e l'altra resta. */
private data class Disponibili(
    val nome: String = "", val gioco: String = "", val negozio: Boolean = false, val build: Boolean = false,
    /** l'ultimo eroe visto e il suo nome: la build resta quella fra una partita e l'altra, anche se la pagina non e' mai stata aperta */
    val eroe: String = "", val nomeEroe: String = "",
    val obiettivi: Boolean = false,
)

/** Il gioco aperto; l'inizio e' con l'orologio del telefono acceso, non con quello del PC. */
private class Sessione(val nome: String, val inizio: Long)

/** Quello che si sa del PC, e da quando. Le letture stanno qui, la pagina disegna e basta. */
private class Lettura(private val pc: SuPc) {
    var monitor by mutableStateOf<JSONObject?>(null)
        private set
    var gioco by mutableStateOf<Sessione?>(null)
        private set

    /** l'ultimo gioco visto, dopo che si e' chiuso, e quanto e' durato in secondi (null: si e' chiuso mentre non si guardava) */
    var finito by mutableStateOf<Pair<String, Long?>?>(null)
        private set

    /** l'ultima volta che il gioco era aperto */
    private var visto = 0L

    /** l'ultimo gioco aperto: la partita e le scelte sono sue anche dopo che si e' chiuso */
    private var ultimoGioco = ""

    /** sul PC c'e' un Organizer che non sa niente delle partite */
    private var senzaPartita = false

    /** perche' non arriva niente; vuoto = il PC non risponde */
    var guasto by mutableStateOf<String?>(null)
        private set

    /** sul PC c'e' un Organizer che non sa dire quale gioco e' aperto */
    var vecchio by mutableStateOf(false)
        private set
    var cpu by mutableStateOf(emptyList<Punto>())
        private set
    var gpu by mutableStateOf(emptyList<Punto>())
        private set

    /** la partita, per i giochi che la raccontano */
    var partita by mutableStateOf<JSONObject?>(null)
        private set

    /** «nessuno», «spento», «occupata», «attesa», «dati»; vuoto = non si sa */
    var statoPartita by mutableStateOf("")
        private set

    /** il gioco aperto secondo il PC («lol»…), anche senza partita; vuoto con un Organizer di prima */
    var chiave by mutableStateOf("")
        private set

    /** la partita appena finita, come la tiene il PC */
    var riepilogo by mutableStateOf<JSONObject?>(null)
        private set

    var schermata by mutableStateOf(Schermata())
        private set

    /** lo stile del gioco aperto e il suo numero su Steam; vuoti con un Organizer di prima */
    var tema by mutableStateOf("")
        private set
    var arte by mutableStateOf("")
        private set

    /** il gioco aperto ha obiettivi di Steam */
    var obiettivi by mutableStateOf(false)
        private set

    /** l'ultima volta che il PC ha risposto */
    var ultima by mutableLongStateOf(0L)
        private set

    /** Legge finche' la pagina e' davanti. */
    suspend fun segui() {
        // l'uso e' una media dall'ultima domanda: dopo una pausa la prima risposta parla della pausa
        var scarta = true
        var giri = 0
        var falliti = 0
        try {
            while (true) {
                val via = SystemClock.elapsedRealtime()
                try {
                    val m = withContext(Dispatchers.IO) { pc.pannello("monitor") }
                    ultima = SystemClock.elapsedRealtime()
                    if (!scarta) nuovo(m)
                    scarta = false
                    guasto = null
                    falliti = 0
                    val piano = giri++ % 5 == 0
                    if (piano && !vecchio) leggiGioco()
                    // dentro la partita ogni secondo, altrimenti ogni tanto
                    // anche senza gioco: col client di League aperto il PC dice «lol», e il campione si sceglie prima di giocare
                    if (piano || (gioco != null && statoPartita == "dati")) leggiPartita()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    guasto = if ((e as? Problema)?.codice == "non_risponde") "" else e.message.orEmpty()
                    scarta = true
                    giri = 0
                    // un PC spento non torna in un secondo: si riprova sempre piu' piano, fino a 15 secondi
                    delay((2_000L shl falliti.coerceAtMost(3)).coerceAtMost(15_000))
                    falliti++
                }
                // un cruscotto letto una volta al secondo non serve: la partita di guida si rilegge piu' spesso
                if (guasto == null && statoPartita == "dati" && partita?.isNull("guida") == false) {
                    while (SystemClock.elapsedRealtime() - via < 900) {
                        delay(200)
                        try {
                            leggiPartita()
                        } catch (e: CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            // lo dice il giro dopo
                            break
                        }
                    }
                }
                delay((1_000 - (SystemClock.elapsedRealtime() - via)).coerceAtLeast(200))
            }
        } finally {
            pc.chiudiPannello()
        }
    }

    private fun nuovo(m: JSONObject) {
        monitor = m
        val vivi = { p: Punto -> ultima - p.quando <= STORIA_MS + BUCO_MS }
        cpu = cpu.filter(vivi) + Punto(ultima, m.optDouble("cpu", 0.0).toFloat())
        gpu = gpu.filter(vivi) + listOfNotNull(scheda(m)?.numero("uso")?.let { Punto(ultima, it.toFloat()) })
    }

    private suspend fun leggiGioco() {
        val r = try {
            withContext(Dispatchers.IO) { pc.pannello("gioco_aperto", "noto" to "", "attendi" to 0) }
        } catch (e: Problema) {
            if (e.codice != "comando_sconosciuto" && e.codice != "non_disponibile") throw e
            vecchio = true
            return
        }
        val prima = gioco
        val g = r.optJSONObject("gioco")
        if (g == null) {
            if (prima != null) finito = prima.nome to ((visto - prima.inizio) / 1000).takeIf { ultima - visto < 15_000 }
            gioco = null
            partita = null
            statoPartita = ""
            chiave = ""
            // le scelte del PC restano: le pagine del gioco appena chiuso ci sono ancora
            return
        }
        // un altro gioco: la partita e le scelte di quello di prima non valgono
        if (g.optString("nome") != ultimoGioco) {
            ultimoGioco = g.optString("nome")
            partita = null
            statoPartita = ""
            chiave = ""
            tema = ""
            arte = ""
            schermata = Schermata()
            obiettivi = false
        }
        visto = ultima
        gioco = Sessione(g.optString("nome"), ultima - g.optLong("da_secondi") * 1000)
        finito = null
    }

    private suspend fun leggiPartita() {
        if (senzaPartita) return
        val r = try {
            withContext(Dispatchers.IO) { pc.pannello("partita") }
        } catch (e: Problema) {
            if (e.codice != "comando_sconosciuto" && e.codice != "non_disponibile") throw e
            senzaPartita = true
            return
        }
        partita = r.optJSONObject("partita")
        statoPartita = r.optString("stato")
        obiettivi = r.optBoolean("obiettivi")
        chiave = r.optString("chiave")
        val stile = r.optJSONObject("stile")
        tema = stile?.optString("tema").orEmpty()
        arte = stile?.optString("arte").orEmpty().filter { it.isDigit() }.take(10)
        riepilogo = r.optJSONObject("riepilogo")
        // a gioco appena chiuso il PC non la manda piu': resta quella di prima
        r.optJSONObject("schermata")?.let { schermata = schermata(it) }
    }
}

/** Un numero che il PC puo' non sapere: null e' «non c'e'», mai zero. */
private fun JSONObject.numero(nome: String): Double? = if (isNull(nome)) null else optDouble(nome).takeIf { !it.isNaN() }

/** La scheda video dei giochi: con piu' di una (quella dentro il processore), quella con piu' memoria. */
private fun scheda(m: JSONObject): JSONObject? = m.optJSONArray("gpu")?.oggetti()?.maxByOrNull { it.numero("mem_totale") ?: 0.0 }

/** Il secondo schermo: il telefono appoggiato accanto al monitor, da leggere da lontano. */
@Composable
fun PannelloGioco(pc: SuPc, indietro: () -> Unit) {
    val dati = remember(pc.id) { Lettura(pc) }
    val cartella = LocalContext.current.cacheDir
    val filo = rememberCoroutineScope()
    val negozio = remember(pc.id) { Negozio(pc, cartella, filo) }
    var disponibili by remember(pc.id) { mutableStateOf(Disponibili()) }
    val nomeGioco = dati.gioco?.nome
    LaunchedEffect(nomeGioco, dati.partita, dati.obiettivi, dati.chiave) {
        var d = disponibili
        if (nomeGioco != null && nomeGioco != d.nome) d = Disponibili(nomeGioco)
        dati.partita?.let { p ->
            val g = p.optString("gioco")
            if (g != d.gioco) d = Disponibili(d.nome, g)
            val ha = d.negozio || p.optBoolean("negozio")
            val eroe = if (p.isNull("eroe")) "" else p.optString("eroe")
            if (eroe.isNotEmpty()) d = d.copy(eroe = eroe, nomeEroe = if (p.isNull("personaggio")) "" else p.optString("personaggio"))
            d = d.copy(negozio = ha, build = d.build || (ha && g == "dota2" && eroe.isNotEmpty()))
        }
        // League: campioni, build e negozio si guardano anche prima della partita (scelta del campione)
        if (dati.chiave == "lol") {
            if (d.gioco != "lol") d = Disponibili(d.nome, "lol")
            d = d.copy(negozio = true, build = true)
        }
        if (dati.obiettivi) d = d.copy(obiettivi = true)
        disponibili = d
    }
    val scelta = dati.schermata
    // le pagine da scorrere: quelle scelte sul PC che questo gioco ha
    val pagine = scelta.pagine.filter {
        it == "pannello" || (it == "negozio" && disponibili.negozio) || (it == "build" && disponibili.build) || (it == "obiettivi" && disponibili.obiettivi)
    }
    val pager = rememberPagerState(initialPage = pagine.indexOf("pannello").coerceAtLeast(0)) { pagine.size }
    val aperta = pagine.getOrNull(pager.currentPage)?.takeIf { it != "pannello" }
    fun vai(quale: String?) {
        val dove = pagine.indexOf(quale ?: "pannello")
        if (dove >= 0) filo.launch { pager.animateScrollToPage(dove) }
    }
    // cambiato gioco: si riparte dal pannello
    LaunchedEffect(disponibili.nome, disponibili.gioco) { pager.scrollToPage(pagine.indexOf("pannello").coerceAtLeast(0)) }
    BackHandler(aperta != null) { vai(null) }
    LaunchedEffect(negozio) { negozio.icone() }
    val contesto = LocalContext.current
    val obiettivi = remember(pc.id, disponibili.nome) { Obiettivi(pc, contesto.applicationContext) }
    var ora by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    val vista = LocalView.current
    val vita = LocalLifecycleOwner.current
    SchermoIntero()
    LaunchedEffect(vita, dati) { vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { dati.segui() } }
    // si richiedono ogni tanto finche' il gioco e' aperto: cosi' quello fissato si aggiorna anche nel pannello
    LaunchedEffect(vita, obiettivi, dati.obiettivi, dati.gioco != null) {
        if (!dati.obiettivi || dati.gioco == null) return@LaunchedEffect
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                obiettivi.aggiorna()
                delay(10_000)
            }
        }
    }
    LaunchedEffect(vita, vista) {
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            vista.keepScreenOn = true
            try {
                while (true) {
                    ora = SystemClock.elapsedRealtime()
                    delay(1_000)
                }
            } finally {
                vista.keepScreenOn = false
            }
        }
    }
    val m = dati.monitor
    val guasto = dati.guasto
    val densita = LocalDensity.current
    // i numeri sono gia' grandi: coi caratteri del telefono al massimo le caselle uscirebbero dallo schermo
    val caratteri = Density(densita.density, densita.fontScale.coerceAtMost(1.3f))
    // senza gioco aperto resta lo stile dell'app (col client di League quello di League)
    val finita = daMostrare(dati.riepilogo)?.optJSONObject("partita")?.optString("gioco").orEmpty()
    val tema = finita.ifEmpty { if (dati.gioco != null || dati.tema == "lol") dati.tema else "" }
    Cornice(tema, dati.arte, negozio) {
        CompositionLocalProvider(LocalDensity provides caratteri, LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
            BoxWithConstraints(
                Modifier.fillMaxSize().background(if (tema.isEmpty()) MaterialTheme.colorScheme.background else Color.Transparent).windowInsetsPadding(WindowInsets.displayCutout),
            ) {
                val largo = maxWidth > maxHeight
                val cifra = maxHeight * if (largo) 0.24f else 0.11f
                // per ore la stessa pagina: ogni minuto si sposta di un soffio, per non segnare gli schermi OLED
                val passo = (ora / 60_000 % 4).toInt()
                Column(
                    Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 8.dp).offset((passo % 2 * 3).dp, (passo / 2 * 3).dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Testata(pc, dati, ora, { if (aperta != null) vai(null) else indietro() }) {
                        TastiGioco(pagine, aperta) { vai(it) }
                    }
                    // le pagine si scorrono col dito; la chiave tiene ferma quella che si guarda quando ne compare un'altra
                    HorizontalPager(pager, Modifier.weight(1f).fillMaxWidth(), pageSpacing = 16.dp, key = { pagine.getOrElse(it) { n -> "$n" } }) { numero ->
                        val qui = Modifier.fillMaxSize()
                        when (pagine.getOrNull(numero)) {
                            "build" -> if (disponibili.gioco == "lol") {
                                PaginaBuildLol(negozio, disponibili.eroe, dati.partita, qui)
                            } else {
                                PaginaBuild(negozio, disponibili.eroe, disponibili.nomeEroe, dati.partita, qui)
                            }
                            "negozio" -> PaginaNegozio(negozio, disponibili.gioco, dati.partita, qui)
                            "obiettivi" -> PaginaObiettivi(negozio, obiettivi, qui)
                            else -> Column(qui, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (m == null) {
                                    Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) {
                                        if (guasto == null) Text(stringResource(R.string.pannello_collego), color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                } else {
                                    // nella disposizione a obiettivi quello in cima e' gia' il pezzo grande
                                    if ("obiettivi" in pagine && !(conObiettivi(tema) && dati.partita == null)) ObiettivoInCima(obiettivi) { vai("obiettivi") }
                                    val corpo = Modifier.weight(1f).alpha(if (guasto == null) 1f else 0.38f)
                                    val partita = dati.partita
                                    val fine = daMostrare(dati.riepilogo)
                                    var elenco by remember { mutableStateOf(false) }
                                    var salvate by remember(pc.id) { mutableStateOf(false) }
                                    if (salvate) {
                                        PaginaStorico(pc, negozio, corpo) { salvate = false }
                                    } else if (fine != null) {
                                        val p = fine.optJSONObject("partita") ?: JSONObject()
                                        if (p.optString("gioco") == "lol") PannelloLol(negozio, p, fine, scelta.nascosti, corpo) else RiepilogoDota(negozio, fine, corpo)
                                    } else if (elenco && partita == null && dati.gioco == null) {
                                        Column(corpo.verticalScroll(rememberScrollState()).clickable { elenco = false }, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                            Text(stringResource(R.string.partita_giochi_titolo), style = MaterialTheme.typography.titleMedium)
                                            Text(stringResource(R.string.partita_giochi_elenco), style = MaterialTheme.typography.bodyMedium)
                                        }
                                    } else if (partita != null && !partita.isNull("guida")) {
                                        Cruscotto(partita, m, corpo, scelta.nascosti)
                                    } else if (partita != null && partita.optJSONObject("lol") != null) {
                                        Column(corpo, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                            PannelloLol(negozio, partita, null, scelta.nascosti, Modifier.weight(1f).fillMaxWidth())
                                            if ("computer" !in scelta.nascosti) Computer(m, piccola = true)
                                        }
                                    } else if (partita != null) {
                                        // tre blocchi in fila: «25 / 18 / 30» deve stare in un terzo della larghezza
                                        Partita(partita, m, largo, if (largo) minOf(cifra, this@BoxWithConstraints.maxWidth * 0.08f) else cifra, corpo, scelta.nascosti)
                                    } else if (dati.gioco != null && conObiettivi(tema)) {
                                        Column(corpo, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                            PannelloObiettivi(negozio, obiettivi, dati.arte, dati.gioco?.nome.orEmpty(), Modifier.weight(1f)) { vai("obiettivi") }
                                            if ("computer" !in scelta.nascosti) Computer(m, piccola = true)
                                        }
                                    } else if (dati.gioco != null && soloNome(tema)) {
                                        Column(corpo, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                            TitoloGioco(negozio, dati.arte, dati.gioco?.nome.orEmpty(), Modifier.height(if (largo) 92.dp else 140.dp))
                                            Numeri(m, dati, ora, largo, cifra * 0.7f, Modifier.weight(1f), scelta.nascosti)
                                        }
                                    } else {
                                        Numeri(m, dati, ora, largo, cifra, corpo, scelta.nascosti)
                                        val nota = when (dati.statoPartita) {
                                            "spento" -> R.string.partita_spento
                                            "attesa" -> R.string.partita_attesa
                                            "occupata" -> R.string.partita_occupata
                                            else -> null
                                        }
                                        if (nota != null) Text(stringResource(nota), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        if (dati.gioco == null) {
                                            Text(
                                            stringResource(R.string.partita_salvate),
                                            Modifier.clickable { salvate = true }.padding(vertical = 8.dp),
                                            style = MaterialTheme.typography.labelLarge,
                                            color = MaterialTheme.colorScheme.primary,
                                            )
                                            Text(
                                                stringResource(R.string.partita_giochi_titolo),
                                                Modifier.clickable { elenco = true }.padding(vertical = 8.dp),
                                                style = MaterialTheme.typography.labelLarge,
                                                color = MaterialTheme.colorScheme.primary,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (pagine.size > 1) Puntini(pagine.size, pager.currentPage)
                }
            }
        }
    }
}

/** Quale pagina si guarda, e quante ce ne sono. */
@Composable
private fun Puntini(quante: Int, quale: Int) {
    val dove = stringResource(R.string.pagine_posizione, quale + 1, quante)
    Row(Modifier.fillMaxWidth().semantics { contentDescription = dove }, horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        repeat(quante) { i ->
            val tinta = if (i == quale) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant
            Box(Modifier.size(7.dp).background(tinta, CircleShape))
        }
    }
}

/** Orizzontale e senza barre finche' la pagina e' aperta; uscendo torna com'era. */
@Composable
private fun SchermoIntero() {
    val finestra = (LocalContext.current as? Activity) ?: return
    val vista = LocalView.current
    val vita = LocalLifecycleOwner.current
    val barre = remember(finestra) { WindowCompat.getInsetsController(finestra.window, vista) }
    DisposableEffect(finestra) {
        val prima = finestra.requestedOrientation
        finestra.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        barre.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        onDispose {
            finestra.requestedOrientation = prima
            barre.show(WindowInsetsCompat.Type.systemBars())
        }
    }
    LaunchedEffect(vita, barre) {
        // tornando da un'altra app le barre possono essere ricomparse
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { barre.hide(WindowInsetsCompat.Type.systemBars()) }
    }
}

/** Il gioco, da quanto si gioca, com'e' il collegamento; a destra l'ora. */
@Composable
private fun Testata(pc: SuPc, dati: Lettura, ora: Long, indietro: () -> Unit, tasti: @Composable () -> Unit) {
    val gioco = dati.gioco
    val finito = dati.finito
    val guasto = dati.guasto
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = indietro) { Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.indietro)) }
        Column(Modifier.weight(1f).padding(horizontal = 8.dp)) {
            Text(
                gioco?.nome ?: finito?.first ?: pc.titolo,
                style = MaterialTheme.typography.titleLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val sotto = when {
                guasto != null -> guasto.ifEmpty { stringResource(R.string.pannello_non_risponde) }
                gioco != null -> stringResource(R.string.pannello_da, giocato(((ora - gioco.inizio) / 1000).coerceAtLeast(0)))
                finito != null -> finito.second?.let { stringResource(R.string.pannello_finito, giocato(it)) } ?: stringResource(R.string.pannello_chiuso)
                dati.vecchio -> stringResource(R.string.pannello_vecchio)
                dati.monitor != null -> stringResource(R.string.pannello_nessun_gioco)
                else -> ""
            }
            Text(
                sotto,
                style = MaterialTheme.typography.bodyMedium.merge(CIFRE),
                color = if (guasto != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        tasti()
        Text(DateFormat.getTimeFormat(LocalContext.current).format(System.currentTimeMillis()), style = MaterialTheme.typography.titleLarge.merge(CIFRE))
    }
}

/** Quanto si gioca: «12 min», «1 h 05 min». */
private fun giocato(secondi: Long): String {
    val m = secondi / 60
    return if (m < 60) "$m min" else "%d h %02d min".format(m / 60, m % 60)
}

/** Cifre tutte larghe uguali: cambiando non fanno ballare la riga. */
private val CIFRE = TextStyle(fontFeatureSettings = "tnum")

/** I colori del pannello. Contrasto di almeno 4,5 sullo sfondo di tutti i temi, chiari e scuri. */
private class Tinte(
    val verde: Color, val arancio: Color, val rosso: Color, val blu: Color, val ciano: Color, val viola: Color, val oro: Color, val rosa: Color,
) {
    /** Quanto e' occupato, su cento: come il widget del PC, arancione da 75 e rosso da 90. */
    fun uso(cento: Double) = soglia(cento, 75.0, 90.0)

    fun caldo(gradi: Double) = soglia(gradi, 80.0, 90.0)

    /** Quanto resta: al contrario, e' il poco che preoccupa. */
    fun resta(quota: Float) = if (quota <= 0.25f) rosso else if (quota <= 0.5f) arancio else verde

    private fun soglia(v: Double, attenzione: Double, pericolo: Double) = if (v >= pericolo) rosso else if (v >= attenzione) arancio else verde
}

private val SU_SCURO = Tinte(c("4ade80"), c("ffa94d"), c("ff7b72"), c("6cb6ff"), c("4fd8eb"), c("c49bff"), c("ffd24a"), c("ff8fc7"))
private val SU_CHIARO = Tinte(c("17692f"), c("954600"), c("b42318"), c("0b5cad"), c("00616f"), c("6b3fb8"), c("735200"), c("a81e68"))

@Composable
private fun tinte() = if (MaterialTheme.colorScheme.background.luminance() < 0.5f) SU_SCURO else SU_CHIARO

/** Una riga colorata a sinistra: stacca un blocco dall'altro, e dice di chi sono i numeri. */
private fun Modifier.stacco(tinta: Color) = drawBehind {
    val largo = 3.dp.toPx()
    drawRoundRect(tinta, size = Size(largo, size.height), cornerRadius = CornerRadius(largo / 2))
}.padding(start = 10.dp)

/** Una casella piccola: due righe, e una barra quando c'e' un totale. Senza un colore il testo e' quello normale. */
private class Casella(
    val titolo: String, val valore: String, val sotto: String, val tinta: Color, val quota: Float? = null,
    val coloreValore: Color? = null, val coloreSotto: Color? = null,
)

@Composable
private fun Numeri(m: JSONObject, dati: Lettura, ora: Long, largo: Boolean, cifra: Dp, modifier: Modifier, nascosti: Set<String>) {
    val x = tinte()
    val gpu = scheda(m)
    val usoGpu = gpu?.numero("uso")
    val gradiGpu = gpu?.numero("gradi")
    val caselle = buildList {
        fun occupata(titolo: String, usata: Double?, totale: Double?, tinta: Color) {
            if (usata == null || totale == null || totale <= 0) return
            val quota = usata / totale
            add(Casella(titolo, peso(usata.toLong()), "/ " + peso(totale.toLong()), tinta, quota.toFloat(), x.uso(quota * 100)))
        }
        if ("memoria" !in nascosti) occupata(stringResource(R.string.memoria), m.numero("ram_usata"), m.numero("ram_totale"), x.ciano)
        if ("vram" !in nascosti) occupata(stringResource(R.string.pannello_vram), gpu?.numero("mem_usata"), gpu?.numero("mem_totale"), x.rosa)
        if ("rete" !in nascosti) add(Casella(stringResource(R.string.rete), "↓ ${velocita(m.optDouble("giu", 0.0))}", "↑ ${velocita(m.optDouble("su", 0.0))}", x.verde, coloreValore = x.verde, coloreSotto = x.arancio))
        val volumi = m.optJSONArray("volumi")?.oggetti().orEmpty()
        if (volumi.isNotEmpty() && "dischi" !in nascosti) {
            val caldo = m.optJSONArray("dischi")?.oggetti().orEmpty().mapNotNull { it.numero("gradi") }.maxOrNull()
            add(
                Casella(
                    stringResource(R.string.pannello_dischi) + (caldo?.let { " · " + gradi(it) } ?: ""),
                    "R ${velocita(volumi.sumOf { it.optDouble("lettura", 0.0) })}",
                    "W ${velocita(volumi.sumOf { it.optDouble("scrittura", 0.0) })}",
                    x.oro, coloreValore = x.blu, coloreSotto = x.oro,
                ),
            )
        }
    }
    val grandi = buildList<@Composable (Modifier) -> Unit> {
        if ((usoGpu != null || gradiGpu != null) && "gpu" !in nascosti) add { Grande(stringResource(R.string.pannello_gpu), usoGpu, gradiGpu, dati.gpu, ora, cifra, x.viola, it) }
        if ("cpu" !in nascosti) add { Grande(stringResource(R.string.pannello_cpu), m.numero("cpu"), m.numero("cpu_gradi"), dati.cpu, ora, cifra, x.blu, it) }
    }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (largo) {
            Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                for (g in grandi) g(Modifier.weight(1f).fillMaxHeight())
            }
        } else {
            for (g in grandi) g(Modifier.weight(1f).fillMaxWidth())
        }
        for (riga in caselle.chunked(if (largo) 4 else 2)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                for (c in riga) Piccola(c, Modifier.weight(1f))
                if (!largo && riga.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
}

private fun velocita(byte: Double) = peso(byte.toLong()) + "/s"

private fun gradi(g: Double) = "%.0f °C".format(g)

/** GPU o CPU: quanto lavora, quanto scalda, gli ultimi due minuti. Senza l'uso (certe schede non lo dicono) restano i gradi. */
@Composable
private fun Grande(titolo: String, uso: Double?, caldo: Double?, storia: List<Punto>, ora: Long, cifra: Dp, tinta: Color, modifier: Modifier) {
    val corpo = with(LocalDensity.current) { cifra.toSp() }
    val x = tinte()
    Column(modifier.stacco(tinta)) {
        Text(titolo, style = MaterialTheme.typography.titleSmall, color = tinta)
        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                if (uso != null) "%.0f%%".format(uso) else gradi(caldo ?: 0.0),
                Modifier.weight(1f).alignByBaseline(),
                style = CIFRE.copy(fontSize = corpo, lineHeight = corpo, fontWeight = FontWeight.Medium),
                color = if (uso != null) x.uso(uso) else x.caldo(caldo ?: 0.0),
                maxLines = 1,
            )
            if (uso != null && caldo != null) {
                Text(gradi(caldo), Modifier.alignByBaseline(), style = MaterialTheme.typography.headlineSmall.merge(CIFRE), color = x.caldo(caldo), maxLines = 1)
            }
        }
        if (uso != null) Grafico(storia, ora, tinta, Modifier.weight(1f).fillMaxWidth().padding(top = 8.dp))
    }
}

/** Una riga sola, da 0 a 100, sugli ultimi due minuti. */
@Composable
private fun Grafico(storia: List<Punto>, ora: Long, riga: Color, modifier: Modifier) {
    val griglia = MaterialTheme.colorScheme.outlineVariant
    val cosa = stringResource(R.string.pannello_storia)
    Canvas(modifier.semantics { contentDescription = cosa }) {
        val spesso = 2.dp.toPx()
        // mezzo tratto di margine: a 0 e a 100 la riga non si taglia
        fun y(v: Float) = spesso + (size.height - 2 * spesso) * (1 - v.coerceIn(0f, 100f) / 100)
        for (v in listOf(0f, 50f, 100f)) drawLine(griglia, Offset(0f, y(v)), Offset(size.width, y(v)), 1.dp.toPx())
        val fine = maxOf(ora, storia.lastOrNull()?.quando ?: 0)
        val tratto = Path()
        var prima: Punto? = null
        for (p in storia) {
            val x = size.width * (1 - (fine - p.quando).toFloat() / STORIA_MS)
            if (x < 0) continue
            val dopo = prima
            if (dopo == null || p.quando - dopo.quando > BUCO_MS) tratto.moveTo(x, y(p.valore)) else tratto.lineTo(x, y(p.valore))
            prima = p
        }
        drawPath(tratto, riga, style = Stroke(spesso, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}

@Composable
private fun Piccola(c: Casella, modifier: Modifier) {
    val normale = MaterialTheme.colorScheme.onBackground
    Column(modifier.stacco(c.tinta)) {
        Text(c.titolo, style = MaterialTheme.typography.labelMedium.merge(CIFRE), color = c.tinta, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(c.valore, style = MaterialTheme.typography.titleMedium.merge(CIFRE), color = c.coloreValore ?: normale, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
        Text(c.sotto, style = MaterialTheme.typography.bodyMedium.merge(CIFRE), color = c.coloreSotto ?: MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        if (c.quota != null) {
            LinearProgressIndicator(
                progress = { c.quota.coerceIn(0f, 1f) },
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).height(4.dp),
                color = c.coloreValore ?: normale,
                trackColor = MaterialTheme.colorScheme.outlineVariant,
                drawStopIndicator = {},
            )
        }
    }
}

// --- la partita ---------------------------------------------------------------------------------

/** I nomi dei numeri che il gioco racconta; quelli che questa versione non conosce non si mostrano. */
private val VOCI = mapOf(
    "ultimi_colpi" to R.string.partita_ultimi_colpi,
    "negati" to R.string.partita_negati,
    "oro_minuto" to R.string.partita_oro_minuto,
    "esperienza_minuto" to R.string.partita_esperienza_minuto,
    "round" to R.string.partita_round,
    "bomba" to R.string.partita_bomba,
    "arma" to R.string.partita_arma,
    "colpi" to R.string.partita_colpi,
    "uccisioni_round" to R.string.partita_uccisioni_round,
    "mvp" to R.string.partita_mvp,
    "punteggio" to R.string.partita_punteggio,
    "gol" to R.string.partita_gol,
    "assist" to R.string.partita_assist,
    "parate" to R.string.partita_parate,
    "tiri" to R.string.partita_tiri,
)

private val FASI = mapOf(
    "scelta" to R.string.partita_scelta,
    "riscaldamento" to R.string.partita_riscaldamento,
    "preparazione" to R.string.partita_preparazione,
    "pausa" to R.string.partita_pausa,
    "finita" to R.string.partita_finita,
)

private val BOMBA = mapOf(
    "piantata" to R.string.partita_bomba_piantata,
    "disinnescata" to R.string.partita_bomba_disinnescata,
    "esplosa" to R.string.partita_bomba_esplosa,
)

private fun JSONObject.interi(nome: String): List<Long>? = optJSONArray(nome)?.let { a -> List(a.length()) { a.optLong(it) } }

internal fun JSONObject.intero(nome: String): Long? = if (isNull(nome)) null else optLong(nome)

/** «12:34», anche sotto zero. */
private fun orologio(secondi: Long): String {
    val s = kotlin.math.abs(secondi)
    return (if (secondi < 0) "-" else "") + "%d:%02d".format(s / 60, s % 60)
}

/** La partita al centro, il computer in una riga sotto. */
@Composable
private fun Partita(p: JSONObject, m: JSONObject, largo: Boolean, cifra: Dp, modifier: Modifier, nascosti: Set<String>) {
    val x = tinte()
    val lol = p.optString("gioco") == "lol"
    val dota = p.optString("gioco") == "dota2" || lol
    val soldi = p.intero("soldi")
    val voci = p.optJSONArray("voci")?.oggetti().orEmpty().associate { it.optString("cosa") to it.optString("valore") }
    val blocchi = buildList<@Composable (Modifier) -> Unit> {
        if ((!p.isNull("personaggio") || !p.isNull("vita")) && "personaggio" !in nascosti) add { Personaggio(p, dota, it) }
        // Rocket League non ha uccisioni: in grande il punteggio. StarCraft II non ha ne' l'uno ne' l'altro
        val punti = p.interi("punti")?.takeIf { it.size == 2 }
        when {
            "risultato" in nascosti -> Unit
            p.optString("gioco") == "rocketleague" && punti != null ->
                add { Cifra(stringResource(R.string.partita_punteggio), AnnotatedString("${punti[0]} – ${punti[1]}"), cifra, x.verde, it) }
            p.optString("gioco") == "rocketleague" || p.optString("gioco") == "sc2" -> Unit
            else -> add { Risultato(p, cifra, it) }
        }
        val tempo = p.intero("orologio")
        if (tempo != null && "tempo" !in nascosti && (p.optString("gioco") == "rocketleague" || p.optString("gioco") == "sc2")) {
            add { Cifra(stringResource(R.string.partita_tempo), AnnotatedString(orologio(tempo)), cifra, x.blu, it) }
        }
        if (soldi != null && "soldi" !in nascosti) add { Cifra(stringResource(if (dota) R.string.partita_oro else R.string.partita_soldi), AnnotatedString("%,d".format(soldi)), cifra, x.oro, it) }
    }
    val caselle = buildList {
        for ((cosa, nome) in VOCI) {
            if ("numeri" in nascosti) break
            val valore = voci[cosa] ?: continue
            val tinta = when (cosa) {
                "ultimi_colpi", "uccisioni_round" -> x.verde
                "negati" -> x.rosa
                "oro_minuto", "mvp" -> x.oro
                "esperienza_minuto" -> x.viola
                "colpi", "arma" -> x.ciano
                // esplosa e' un bene per chi l'ha messa; di chi si guarda da morti la squadra non si sa
                "bomba" -> when (p.optString("personaggio").takeIf { !p.isNull("personaggio") && valore != "piantata" }) {
                    "T" -> if (valore == "esplosa") x.verde else x.rosso
                    "CT" -> if (valore == "disinnescata") x.verde else x.rosso
                    else -> x.arancio
                }
                else -> x.blu
            }
            val scritto = BOMBA[valore]?.takeIf { cosa == "bomba" }?.let { stringResource(it) } ?: valore
            add(Casella(stringResource(nome), scritto, "", tinta, coloreValore = tinta))
        }
        val riscatto = voci["riscatto"]?.toLongOrNull()
        if (riscatto != null && "riscatto" !in nascosti) {
            val fra = voci["riscatto_fra"]?.toLongOrNull()
            val sotto = when {
                fra != null -> stringResource(R.string.partita_fra, orologio(fra))
                soldi != null && soldi < riscatto -> stringResource(R.string.partita_mancano, "%,d".format(riscatto - soldi))
                else -> stringResource(R.string.partita_pronto)
            }
            val pronto = fra == null && (soldi == null || soldi >= riscatto)
            add(Casella(stringResource(R.string.partita_riscatto), "%,d".format(riscatto), sotto, x.oro, coloreValore = x.oro, coloreSotto = if (pronto) x.verde else x.arancio))
        }
    }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (largo) {
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                for (b in blocchi) b(Modifier.weight(1f).fillMaxHeight())
            }
        } else {
            for (b in blocchi) b(Modifier.fillMaxWidth())
        }
        // uno schermo basso o tanti oggetti: si scorre, e i numeri sopra restano fermi
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            for (riga in caselle.chunked(if (largo) 6 else 3)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                    for (c in riga) Piccola(c, Modifier.weight(1f))
                }
            }
            if ("ricariche" !in nascosti) Ricariche(p.optJSONArray("ricariche")?.oggetti().orEmpty(), lol)
        }
        if ("computer" !in nascosti) Computer(m)
    }
}

/** Il computer in una riga: il nome col suo colore, i numeri con quello di quanto sono alti. */
@Composable
private fun Computer(m: JSONObject, piccola: Boolean = false) {
    val x = tinte()
    val gpu = scheda(m)
    val nomi = listOf(R.string.pannello_gpu, R.string.pannello_cpu, R.string.memoria, R.string.pannello_vram).map { stringResource(it) }
    val riga = buildAnnotatedString {
        fun voce(nome: String, tinta: Color, vararg numeri: Pair<String, Color>?) {
            val quali = numeri.filterNotNull()
            if (quali.isEmpty()) return
            if (length > 0) append("   ·   ")
            withStyle(SpanStyle(tinta)) { append(nome) }
            for ((testo, colore) in quali) withStyle(SpanStyle(colore)) { append(" $testo") }
        }
        fun uso(v: Double?) = v?.let { "%.0f%%".format(it) to x.uso(it) }
        fun caldo(v: Double?) = v?.let { gradi(it) to x.caldo(it) }
        fun occupata(usata: Double?, totale: Double?) = usata?.let { peso(it.toLong()) to x.uso(if (totale != null && totale > 0) it / totale * 100 else 0.0) }
        voce(nomi[0], x.viola, uso(gpu?.numero("uso")), caldo(gpu?.numero("gradi")))
        voce(nomi[1], x.blu, uso(m.numero("cpu")), caldo(m.numero("cpu_gradi")))
        voce(nomi[2], x.ciano, occupata(m.numero("ram_usata"), m.numero("ram_totale")))
        voce(nomi[3], x.rosa, occupata(gpu?.numero("mem_usata"), gpu?.numero("mem_totale")))
    }
    Text(riga, style = (if (piccola) MaterialTheme.typography.labelMedium else MaterialTheme.typography.bodyMedium).merge(CIFRE), color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** «1:31.204» da millesimi. */
private fun sulGiro(millesimi: Long?): String =
    millesimi?.let { "%d:%02d.%03d".format(it / 60_000, it / 1000 % 60, it % 1000) } ?: "—"

/** Il cruscotto di un gioco di guida. */
@Composable
private fun Cruscotto(p: JSONObject, m: JSONObject, modifier: Modifier, nascosti: Set<String>) {
    val x = tinte()
    val g = p.optJSONObject("guida") ?: return
    val giri = g.optLong("giri")
    val massimi = g.optLong("giri_massimi")
    BoxWithConstraints(modifier) {
        val grande = maxHeight * 0.34f
        val corpo = with(LocalDensity.current) { grande.toSp() }
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if ("contagiri" !in nascosti) {
                val quota = if (massimi > 0) (giri.toFloat() / massimi).coerceIn(0f, 1f) else 0f
                LinearProgressIndicator(
                    { quota }, Modifier.fillMaxWidth().height(14.dp),
                    color = if (quota >= 0.92f) x.rosso else if (quota >= 0.8f) x.arancio else x.verde,
                )
                Text("%,d / %,d".format(giri, massimi), style = MaterialTheme.typography.labelLarge.merge(CIFRE))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.CenterVertically) {
                if ("tachimetro" !in nascosti) {
                    Column {
                        Text(g.optLong("velocita").toString(), style = TextStyle(fontSize = corpo, fontWeight = FontWeight.Bold).merge(CIFRE), maxLines = 1)
                        Text("km/h", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    val marcia = when (val n = g.optLong("marcia")) {
                        -1L -> "R"
                        0L -> "N"
                        else -> n.toString()
                    }
                    Text(marcia, style = TextStyle(fontSize = corpo, fontWeight = FontWeight.Bold), color = x.oro, maxLines = 1)
                }
                if ("pedali" !in nascosti) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((chiave, nome, tinta) in listOf(
                            Triple("acceleratore", R.string.guida_acceleratore, x.verde),
                            Triple("freno", R.string.guida_freno, x.rosso),
                            Triple("frizione", R.string.guida_frizione, x.blu),
                        )) {
                            val v = g.intero(chiave) ?: continue
                            Text(stringResource(nome), style = MaterialTheme.typography.labelMedium, color = tinta)
                            LinearProgressIndicator({ (v / 100f).coerceIn(0f, 1f) }, Modifier.fillMaxWidth(), color = tinta)
                        }
                    }
                }
                val gomme = g.optJSONArray("gomme")?.takeIf { it.length() == 4 }
                if ("gomme" !in nascosti && gomme != null) {
                    Column {
                        Text(stringResource(R.string.guida_gomme), style = MaterialTheme.typography.labelMedium, color = x.ciano)
                        for (riga in 0..1) {
                            Text("${gomme.optLong(riga * 2)}°   ${gomme.optLong(riga * 2 + 1)}°", style = MaterialTheme.typography.titleLarge.merge(CIFRE))
                        }
                    }
                }
            }
            if ("tempi" !in nascosti) {
                Row(horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    for ((chiave, nome) in listOf("giro" to R.string.guida_giro, "ultimo" to R.string.guida_ultimo, "migliore" to R.string.guida_migliore)) {
                        Column {
                            Text(stringResource(nome), style = MaterialTheme.typography.labelMedium, color = x.blu)
                            Text(sulGiro(g.intero(chiave)), style = MaterialTheme.typography.headlineSmall.merge(CIFRE))
                        }
                    }
                }
            }
            if ("computer" !in nascosti) Computer(m)
        }
    }
}

/** L'eroe o la squadra, con la vita e il mana (o l'armatura). */
@Composable
private fun Personaggio(p: JSONObject, dota: Boolean, modifier: Modifier) {
    val x = tinte()
    Column(modifier.stacco(x.blu), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val livello = p.intero("livello")?.let { stringResource(R.string.partita_livello, it) }
        Text(
            // il livello davanti: con un nome lungo si accorcia il nome, che non cambia
            buildAnnotatedString {
                val nome = p.optString("personaggio").takeIf { !p.isNull("personaggio") }
                if (livello != null) withStyle(SpanStyle(x.oro)) { append(livello) }
                if (livello != null && nome != null) append(" · ")
                if (nome != null) append(nome)
            },
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onBackground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        val ritorno = p.intero("ritorno")
        if (ritorno != null) {
            Text(stringResource(R.string.partita_ritorno, ritorno), style = MaterialTheme.typography.titleLarge.merge(CIFRE), color = x.rosso, maxLines = 1)
        } else {
            p.interi("vita")?.let { Barra(stringResource(R.string.partita_vita), it, null) }
        }
        p.interi("mana")?.let { Barra(stringResource(if (dota) R.string.partita_mana else R.string.partita_armatura), it, if (dota) x.blu else x.ciano) }
    }
}

/** Senza una `tinta` il colore dice quanto ne resta. */
@Composable
private fun Barra(nome: String, quanto: List<Long>, tinta: Color?) {
    val (adesso, massimo) = quanto.takeIf { it.size == 2 } ?: return
    val quota = if (massimo > 0) (adesso.toFloat() / massimo).coerceIn(0f, 1f) else 0f
    val colore = tinta ?: tinte().resta(quota)
    Column {
        Row(Modifier.fillMaxWidth()) {
            Text(nome, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            Text("$adesso / $massimo", style = MaterialTheme.typography.bodyMedium.merge(CIFRE), color = colore, maxLines = 1)
        }
        LinearProgressIndicator(
            progress = { quota },
            modifier = Modifier.fillMaxWidth().height(8.dp),
            color = colore,
            trackColor = MaterialTheme.colorScheme.outlineVariant,
            drawStopIndicator = {},
        )
    }
}

/** Uccisioni, morti e assist in grande; sotto il punteggio, l'orologio e a che punto e' la partita. */
@Composable
private fun Risultato(p: JSONObject, cifra: Dp, modifier: Modifier) {
    val x = tinte()
    val punti = p.interi("punti")?.takeIf { it.size == 2 }
    val squadre = punti?.let { stringResource(R.string.partita_squadre, it[0], it[1]) }
    val altro = listOfNotNull(
        p.intero("orologio")?.let { orologio(it) },
        p.optString("mappa").takeIf { !p.isNull("mappa") },
        if (p.optBoolean("osservi")) stringResource(R.string.partita_osservi) else FASI[p.optString("fase")]?.let { stringResource(it) },
    ).joinToString(" · ")
    val sotto = buildAnnotatedString {
        if (punti != null && squadre != null) {
            val tinta = when {
                punti[0] == punti[1] -> x.blu
                punti[0] > punti[1] -> x.verde
                else -> x.rosso
            }
            withStyle(SpanStyle(tinta)) { append(squadre) }
            if (altro.isNotEmpty()) append(" · ")
        }
        append(altro)
    }
    val tenue = MaterialTheme.colorScheme.onSurfaceVariant
    val kda = buildAnnotatedString {
        val numeri = p.interi("kda")?.takeIf { it.size == 3 }
        numeri?.zip(listOf(x.verde, x.rosso, x.ciano))?.forEachIndexed { i, (n, tinta) ->
            if (i > 0) withStyle(SpanStyle(tenue)) { append(" / ") }
            withStyle(SpanStyle(tinta)) { append("$n") }
        } ?: append("–")
    }
    Cifra(stringResource(R.string.partita_kda), kda, cifra, x.verde, modifier, sotto)
}

@Composable
private fun Cifra(titolo: String, valore: AnnotatedString, cifra: Dp, tinta: Color, modifier: Modifier, sotto: AnnotatedString = AnnotatedString("")) {
    val corpo = with(LocalDensity.current) { (cifra * 0.62f).toSp() }
    Column(modifier.stacco(tinta)) {
        Text(titolo, style = MaterialTheme.typography.titleSmall, color = tinta, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(valore, style = CIFRE.copy(fontSize = corpo, lineHeight = corpo * 1.15f, fontWeight = FontWeight.Medium), color = tinta, maxLines = 1, softWrap = false)
        if (sotto.isNotEmpty()) Text(sotto, style = MaterialTheme.typography.titleSmall.merge(CIFRE), color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** Abilita', poi oggetti: pronti in verde, gli altri spenti con i secondi che mancano. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Ricariche(voci: List<JSONObject>, senzaTempi: Boolean) {
    val x = tinte()
    FlowRow(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (v in voci) {
            val fra = v.optLong("fra")
            val cariche = v.intero("cariche")?.let { " ×$it" } ?: ""
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    v.optString("nome") + cariche,
                    style = MaterialTheme.typography.titleSmall,
                    // League non dice i tempi: il verde («pronto») sarebbe inventato
                    color = if (fra > 0 || senzaTempi) MaterialTheme.colorScheme.onSurfaceVariant else x.verde,
                    maxLines = 1,
                )
                if (fra > 0) Text(" $fra s", style = MaterialTheme.typography.titleSmall.merge(CIFRE), color = x.arancio, maxLines = 1)
            }
        }
    }
}
