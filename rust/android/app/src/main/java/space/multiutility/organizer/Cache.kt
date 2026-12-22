// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.app.AppOpsManager
import android.app.usage.StorageStatsManager
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Path
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.os.Process
import android.os.SystemClock
import android.os.storage.StorageManager
import android.provider.Settings
import android.text.format.Formatter
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/*
 * La cache delle app. Android non lascia a un'app svuotare quella delle altre: si apre la pagina di
 * ognuna nelle Impostazioni e si tocca «Svuota cache» col servizio di accessibilita', se l'utente lo accende.
 */

/** Un'app installata; [cache] e' null senza il permesso di leggere quanto occupano. */
data class AppInstallata(val pacchetto: String, val nome: String, val sistema: Boolean, val cache: Long?)

object CacheApp {
    /** L'utente ha dato il permesso «Accesso ai dati di utilizzo»? Serve solo per le misure. */
    fun vedeMisure(ctx: Context): Boolean {
        val ops = ctx.getSystemService(AppOpsManager::class.java)
        return ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), ctx.packageName) == AppOpsManager.MODE_ALLOWED
    }

    /** Quanto pesa un'app: programma, dati, e la cache (che sta dentro i dati). */
    data class Misura(val app: Long, val dati: Long, val cache: Long)

    /** Null senza il permesso, o se l'app non c'e' piu'. Lento: mai nel filo dell'interfaccia. */
    fun misura(ctx: Context, pacchetto: String): Misura? {
        if (!vedeMisure(ctx)) return null
        return runCatching {
            val memoria = ctx.packageManager.getApplicationInfo(pacchetto, 0).storageUuid ?: StorageManager.UUID_DEFAULT
            val s = ctx.getSystemService(StorageStatsManager::class.java).queryStatsForPackage(memoria, pacchetto, Process.myUserHandle())
            Misura(s.appBytes, s.dataBytes, s.cacheBytes)
        }.getOrNull()
    }

    /** Le cartelle vuote contano qualche KB: e' gia' vuota. */
    const val NIENTE = 64L * 1024

    /** Oltre questo peso «Scegli le grandi» la prende. */
    const val GRANDE = 100L * 1024 * 1024

    private fun memoria(ctx: Context) = ctx.getSharedPreferences("cache", Context.MODE_PRIVATE)

    /** I pacchetti dell'ultima pulizia chiesta. */
    fun scelte(ctx: Context): Set<String> = memoria(ctx).getStringSet("scelte", emptySet()).orEmpty().toSet()

    fun ricorda(ctx: Context, scelte: Collection<String>) {
        memoria(ctx).edit().putStringSet("scelte", scelte.toSet()).apply()
    }

    /** Le app installate, prima quelle con piu' cache. Lento: mai nel filo dell'interfaccia. */
    fun elenco(ctx: Context): List<AppInstallata> {
        val pm = ctx.packageManager
        val misure = if (vedeMisure(ctx)) ctx.getSystemService(StorageStatsManager::class.java) else null
        val io = Process.myUserHandle()
        return pm.getInstalledApplications(0)
            .filter { it.packageName != ctx.packageName }
            .map { a ->
                val cache = misure?.let {
                    // un'app tolta proprio adesso, o su una memoria staccata: senza misura
                    runCatching { it.queryStatsForPackage(a.storageUuid ?: StorageManager.UUID_DEFAULT, a.packageName, io).cacheBytes }.getOrNull()
                }
                val sistema = a.flags and ApplicationInfo.FLAG_SYSTEM != 0 && a.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP == 0
                AppInstallata(a.packageName, a.loadLabel(pm).toString(), sistema, cache)
            }
            .sortedWith(compareByDescending<AppInstallata> { it.cache ?: -1 }.thenBy { it.nome.lowercase() })
    }

    /** La pagina «Informazioni app» di Android. */
    fun pagina(pacchetto: String): Intent =
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", pacchetto, null))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
}

/** Com'e' andata per ogni app scelta. */
data class EsitoCache(
    val svuotate: List<String>,
    val vuote: List<String>,
    val nonRiuscite: List<String>,
    val fermato: Boolean,
    /** se qualcosa non e' andato: il programma che si e' visto davanti, per capire i telefoni diversi */
    val davanti: String?,
    /** questo telefono non fa vedere «Svuota cache» ai servizi di accessibilita' */
    val senzaTasto: Boolean,
    /** i pacchetti sistemati (svuotati o gia' vuoti): non serve piu' averli scelti */
    val sistemati: Set<String>,
    /** quanto si e' liberato davvero, misurato prima e dopo; null senza il permesso delle misure */
    val liberati: Long?,
    /** svuotate secondo Android, ma con la cache ancora li' (succede con Chrome): riprovare non serve */
    val rimaste: List<String>,
)

/**
 * Il servizio di accessibilita': tocca «Svuota cache» al posto dell'utente. Lavora solo durante un
 * giro chiesto dall'app, guarda solo le informazioni app di Android e non cancella mai i dati: sugli
 * Xiaomi apre il menu «Cancella dati» soltanto per sceglierci «Svuota cache».
 *
 * Ogni marca disegna quelle pagine a modo suo. Come si chiamano le voci lo dicono le risorse del
 * telefono stesso ([Parole]); i nomi delle risorse e le particolarita' delle marche vengono dallo
 * studio di SD Maid SE (GPL-3.0, github.com/d4rken-org/sdmaid-se): qui il codice e' nostro.
 */
class PulisciCache : AccessibilityService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var giro: Job? = null

    /** l'ultimo programma visto davanti che non ci si aspettava */
    @Volatile
    private var davanti: String? = null

    override fun onServiceConnected() {
        servizio = this
        acceso = true
        // acceso per una pulizia chiesta dall'app: si torna li' da soli, invece di restare nelle Impostazioni
        if (chiesto != 0L && SystemClock.elapsedRealtime() - chiesto < ATTESA) {
            pronto = true
            torna()
        }
        chiesto = 0L
    }

    override fun onUnbind(intent: Intent?): Boolean {
        spento()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        spento()
        scope.cancel()
        super.onDestroy()
    }

    private fun spento() {
        if (servizio === this) {
            giro?.cancel()
            avanti = null
            servizio = null
            acceso = false
        }
    }

    // le finestre si guardano solo durante un giro, quando servono: gli eventi non interessano
    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit

    override fun onInterrupt() = Unit

    private enum class Uno { Svuotata, Vuota, NonRiuscita, MaiVista, SenzaTasto, Uscito }

    private fun parti(app: List<AppInstallata>) {
        if (giro?.isActive == true) return
        val impostazioni = CacheApp.pagina(packageName).resolveActivity(packageManager)?.packageName ?: return
        val pagine = setOf(impostazioni, "com.android.settings", XIAOMI)
        val parole = Parole.di(this, pagine)
        davanti = null
        esito = null
        // leggere le pagine costa: mai nel filo dell'interfaccia
        giro = scope.launch(Dispatchers.Default) {
            val svuotate = mutableListOf<String>()
            val vuote = mutableListOf<String>()
            val nonRiuscite = mutableListOf<String>()
            val sistemati = mutableSetOf<String>()
            var liberati: Long? = null
            val rimaste = mutableListOf<String>()
            var uscito = false
            var maiViste = 0
            var senzaTasto = 0
            try {
                for ((i, a) in app.withIndex()) {
                    avanti = Triple(i + 1, app.size, a.nome)
                    val prima = misura(a.pacchetto)
                    if (prima != null && prima.cache <= CacheApp.NIENTE) {
                        vuote.add(a.nome)
                        sistemati.add(a.pacchetto)
                        continue
                    }
                    val com = una(a, prima, pagine, parole)
                    when (com) {
                        Uno.Svuotata -> svuotate.add(a.nome)
                        Uno.Vuota -> vuote.add(a.nome)
                        Uno.NonRiuscita, Uno.MaiVista, Uno.SenzaTasto -> nonRiuscite.add(a.nome)
                        Uno.Uscito -> Unit
                    }
                    if (com == Uno.Svuotata || com == Uno.Vuota) sistemati.add(a.pacchetto)
                    if (com == Uno.Svuotata && prima != null) {
                        dopoPulizia(a.pacchetto)?.let { dopo ->
                            liberati = (liberati ?: 0L) + (prima.cache - dopo.cache).coerceAtLeast(0)
                            if (dopo.cache > RESTA && dopo.cache >= prima.cache / 10 * 9) rimaste.add(a.nome)
                        }
                    }
                    maiViste = if (com == Uno.MaiVista) maiViste + 1 else 0
                    senzaTasto = if (com == Uno.SenzaTasto) senzaTasto + 1 else 0
                    // l'utente e' andato altrove (anche subito dopo il tocco), o la pagina di questo
                    // telefono non si riconosce: non si continua ad aprire finestre
                    if (com == Uno.Uscito || maiViste >= 2 || senzaTasto >= 2 || (com != Uno.MaiVista && !nellePagine(pagine))) {
                        uscito = com != Uno.SenzaTasto
                        break
                    }
                    // gli Xiaomi non lasciano aprire finestre a chi non e' davanti: si torna prima indietro
                    if (rootInActiveWindow?.packageName?.toString() == XIAOMI && i + 1 < app.size) {
                        performGlobalAction(GLOBAL_ACTION_BACK)
                        delay(700)
                    }
                }
            } finally {
                avanti = null
                val fatte = svuotate.size + vuote.size + nonRiuscite.size
                esito = EsitoCache(svuotate, vuote, nonRiuscite, (fatte < app.size), davanti, (senzaTasto > 0), sistemati, liberati, rimaste)
            }
            // chi e' andato a fare altro non va riportato qui
            if (!uscito) torna()
        }
    }

    private fun torna() {
        startActivity(Intent(this, Principale::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_SINGLE_TOP))
    }

    /** La misura quando ha smesso di scendere: una cache grande Android la cancella un po' per volta. */
    private suspend fun dopoPulizia(pacchetto: String): CacheApp.Misura? {
        var dopo = misura(pacchetto) ?: return null
        repeat(8) {
            if (dopo.cache <= CacheApp.NIENTE) return dopo
            delay(400)
            val poi = misura(pacchetto) ?: return dopo
            if (poi.cache >= dopo.cache) return poi
            dopo = poi
        }
        return dopo
    }

    private suspend fun misura(pacchetto: String): CacheApp.Misura? =
        withContext(Dispatchers.IO) { withTimeoutOrNull(5_000) { runInterruptible { CacheApp.misura(this@PulisciCache, pacchetto) } } }

    /** Le informazioni app sono ancora davanti? Una finestra puo' mancare per un attimo mentre cambia. */
    private suspend fun nellePagine(pagine: Set<String>): Boolean {
        repeat(5) {
            val chi = rootInActiveWindow?.packageName?.toString()
            if (chi in pagine) return true
            if (chi != null) return false
            delay(PASSO)
        }
        return false
    }

    /** Quello che c'e' a video adesso, senza ricordi vecchi. */
    private fun schermo(): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= 33) clearCache()
        return rootInActiveWindow
    }

    /** La pagina e' proprio di quell'app? Un'apertura bloccata lascia davanti quella di prima. */
    private fun diQuestaApp(radice: AccessibilityNodeInfo, a: AppInstallata): Boolean {
        val nome = Parole.pulita(a.nome)
        return cerca(radice) { _, t -> t == nome || a.pacchetto in t } != null
    }

    private suspend fun apriPagina(pacchetto: String): Boolean = withContext(Dispatchers.Main) {
        runCatching { startActivity(CacheApp.pagina(pacchetto)) }.isSuccess
    }

    private suspend fun una(a: AppInstallata, prima: CacheApp.Misura?, pagine: Set<String>, parole: Parole): Uno {
        val pacchetto = a.pacchetto
        if (!apriPagina(pacchetto)) return Uno.NonRiuscita
        // la pagina dell'app prima resta ancora un attimo a video: non va scambiata per questa
        delay(600)
        val inizio = SystemClock.elapsedRealtime()
        var mai = true
        var vista = inizio
        var spentoDa = 0L
        var toccata = 0L
        var scorso = 0L
        var avantiScorre = true
        var tocchi = 0
        var aperture = 0
        var sua = false
        var riaperta = false
        while (true) {
            val ora = SystemClock.elapsedRealtime()
            val radice = schermo()
            val chi = radice?.packageName?.toString()
            if (radice == null || chi !in pagine) {
                if (chi != null) davanti = chi
                if (ora - vista > FUORI) return if (mai) Uno.MaiVista else Uno.Uscito
                delay(PASSO)
                continue
            }
            if (ora - inizio > MASSIMO) {
                davanti = chi
                return Uno.NonRiuscita
            }
            mai = false
            vista = ora
            if (!sua) {
                sua = diQuestaApp(radice, a)
                if (!sua) {
                    if (ora - inizio > 4_000 && !riaperta) {
                        // apertura bloccata: si torna indietro, cosi' davanti c'e' di nuovo Organizer, e si riprova
                        riaperta = true
                        performGlobalAction(GLOBAL_ACTION_BACK)
                        delay(700)
                        apriPagina(pacchetto)
                        delay(600)
                    } else if (ora - inizio > 9_000) {
                        davanti = chi
                        return Uno.NonRiuscita
                    }
                    delay(PASSO)
                    continue
                }
            }
            if (chi == XIAOMI) return xiaomi(pacchetto, prima, parole)
            // il tasto sta nella pagina «Memoria»: prima di averla aperta, quello che si vede e' dell'app di prima
            val svuota = if (toccata == 0L) null else tastoSvuota(radice, parole)
            if (svuota != null) {
                val (nodo, tasto) = svuota
                if (nodo.isEnabled && tasto?.isEnabled != false) {
                    // al secondo tentativo si tocca lo schermo: su qualche telefono il clic «finto» non fa niente
                    val fatto = if (tasto != null && tocchi == 0) tasto.performAction(AccessibilityNodeInfo.ACTION_CLICK) else tocca(nodo)
                    tocchi++
                    if (fatto && scesa(pacchetto, prima)) return Uno.Svuotata
                    if (tocchi >= 2) {
                        davanti = chi
                        return Uno.NonRiuscita
                    }
                } else {
                    // spento dopo averlo toccato: fatto (la misura di Android a volte resta indietro)
                    if (tocchi > 0) return Uno.Svuotata
                    // spento: vuota, oppure Android sta ancora contando
                    if (spentoDa == 0L) spentoDa = ora
                    if (prima == null && ora - spentoDa > CONTEGGIO) return Uno.Vuota
                    if (ora - spentoDa > CONTEGGIO_LUNGO) {
                        davanti = chi
                        return Uno.NonRiuscita
                    }
                }
            } else if (ora - toccata > 1_500) {
                val riga = rigaMemoria(radice, parole, prima)
                if (riga != null && aperture < 3) {
                    riga.performAction(AccessibilityNodeInfo.ACTION_CLICK)
                    aperture++
                    toccata = ora
                } else if (toccata != 0L && ora - toccata > 6_000) {
                    davanti = chi
                    return Uno.SenzaTasto
                } else if (ora - maxOf(inizio, toccata) > 1_600 && ora - scorso > 600) {
                    // arrivati in fondo si torna su: la riga puo' essere comparsa dopo
                    val verso = if (avantiScorre) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
                    if (scorrevole(radice)?.performAction(verso) == false) avantiScorre = !avantiScorre
                    scorso = ora
                }
            }
            delay(PASSO)
        }
    }

    /**
     * Le informazioni app degli Xiaomi (MIUI, HyperOS): il tasto «Cancella dati» apre un menu dove
     * c'e' «Svuota cache», che poi chiede conferma. A volte «Svuota cache» e' gia' nella pagina. Se
     * quella voce non c'e' non si conferma niente.
     */
    private suspend fun xiaomi(pacchetto: String, prima: CacheApp.Misura?, parole: Parole): Uno {
        val inizio = SystemClock.elapsedRealtime()
        var vista = inizio
        var menu = 0L
        var scelta = 0L
        var fermo: Rect? = null
        var ferme = 0
        while (true) {
            val ora = SystemClock.elapsedRealtime()
            if (ora - inizio > MASSIMO) return nonRiuscitaXiaomi()
            val radice = schermo()
            if (radice?.packageName?.toString() != XIAOMI) {
                radice?.packageName?.let { davanti = it.toString() }
                if (ora - vista > FUORI) return Uno.Uscito
                delay(PASSO)
                continue
            }
            vista = ora
            if (scelta != 0L) {
                // la conferma: solo la domanda sulla cache, scritta proprio cosi', e senza nessuna voce sui dati a video
                val ok = radice.findAccessibilityNodeInfosByViewId("android:id/button1").firstOrNull { it.isVisibleToUser }
                val dellaCache = cerca(radice) { _, t -> senzaDomanda(t).let { it in parole.svuota || it in parole.titoloCache } } != null
                val deiDati = cerca(radice) { _, t -> senzaDomanda(t).let { it in parole.tuttiIDati || it in parole.menuDati } } != null
                if (ok != null && dellaCache && !deiDati) {
                    if (!ok.performAction(AccessibilityNodeInfo.ACTION_CLICK) && !tocca(ok)) return nonRiuscitaXiaomi()
                    // la misura di Android puo' restare indietro: si aspetta un poco, ma la conferma e' data
                    scesa(pacchetto, prima)
                    return Uno.Svuotata
                }
                // qualche versione svuota subito, senza chiedere
                if (ora - scelta > 3_000) return if (ok == null && prima != null && scesa(pacchetto, prima)) Uno.Svuotata else nonRiuscitaXiaomi()
            } else {
                val voce = cerca(radice) { _, t -> t in parole.svuota }
                val tasto = if (menu == 0L && voce == null) cerca(radice) { _, t -> t in parole.menuDati } else null
                if (voce != null && (menu != 0L || ora - inizio > 500)) {
                    // il menu sale dal basso: si tocca quando ha smesso di muoversi
                    val qui = if (voce.refresh()) Rect().also(voce::getBoundsInScreen) else null
                    ferme = if (qui != null && qui == fermo) ferme + 1 else 0
                    if (ferme >= 2) {
                        // e' una scritta, spesso non cliccabile: allora si tocca lo schermo in quel punto
                        if (!(voce.isClickable && voce.performAction(AccessibilityNodeInfo.ACTION_CLICK))) tocca(voce)
                        scelta = SystemClock.elapsedRealtime()
                    }
                    fermo = qui
                    delay(150)
                } else if (tasto != null && ora - inizio > 300) {
                    val riga = toccabile(tasto)
                    if (riga?.isEnabled == false) {
                        // spento (app di sistema): qui non si puo'
                        if (ora - inizio > CONTEGGIO) return nonRiuscitaXiaomi()
                    } else {
                        if (riga == null || !riga.performAction(AccessibilityNodeInfo.ACTION_CLICK)) tocca(tasto)
                        menu = ora
                    }
                } else if (ora - maxOf(menu, inizio) > CONTEGGIO + 1_000) {
                    // niente cache da svuotare: resta solo «tutti i dati», e quello non si tocca
                    return if (prima == null && menu != 0L) Uno.Vuota.also { chiudiFoglio(parole) } else nonRiuscitaXiaomi().also { chiudiFoglio(parole) }
                }
            }
            delay(PASSO)
        }
    }

    private fun nonRiuscitaXiaomi(): Uno {
        davanti = XIAOMI
        return Uno.NonRiuscita
    }

    /** Chiude il menu dal basso, solo se c'e' davvero: altrimenti «indietro» lascerebbe la pagina. */
    private fun chiudiFoglio(parole: Parole) {
        val aperto = cerca(schermo()) { _, t -> t in parole.tuttiIDati } != null
        if (aperto) performGlobalAction(GLOBAL_ACTION_BACK)
    }

    private fun senzaDomanda(t: String) = t.trimEnd('?', '？', ' ')

    /** La cache e' scesa davvero? Senza il permesso di misurarla ci si fida del tocco. */
    private suspend fun scesa(pacchetto: String, prima: CacheApp.Misura?): Boolean {
        repeat(8) {
            delay(400)
            if (prima == null) return true
            val adesso = misura(pacchetto) ?: return true
            if (adesso.cache <= CacheApp.NIENTE || adesso.cache < prima.cache / 2) return true
        }
        return false
    }

    /** Tocca lo schermo al centro di quel nodo. */
    private suspend fun tocca(n: AccessibilityNodeInfo): Boolean {
        if (!n.refresh()) return false
        val r = Rect().also(n::getBoundsInScreen)
        if (r.isEmpty || r.centerX() < 0 || r.centerY() < 0) return false
        val punto = Path().apply { moveTo(r.exactCenterX(), r.exactCenterY()) }
        val gesto = GestureDescription.Builder().addStroke(GestureDescription.StrokeDescription(punto, 0, 60)).build()
        val fine = CompletableDeferred<Boolean>()
        val detto = object : GestureResultCallback() {
            override fun onCompleted(g: GestureDescription?) {
                fine.complete(true)
            }

            override fun onCancelled(g: GestureDescription?) {
                fine.complete(false)
            }
        }
        return dispatchGesture(gesto, detto, null) && (withTimeoutOrNull(2_000) { fine.await() } ?: false)
    }

    /**
     * «Svuota cache» nella pagina «Memoria» e il nodo che si puo' cliccare per lui, se c'e': lui, un
     * tasto con lo stesso nome li' accanto, o quello che lo contiene (mai se dentro c'e' anche «Cancella dati»).
     */
    private fun tastoSvuota(radice: AccessibilityNodeInfo, parole: Parole): Pair<AccessibilityNodeInfo, AccessibilityNodeInfo?>? {
        val primo = cerca(radice) { _, t -> t in parole.svuota } ?: return null
        val cliccabile = cerca(radice) { n, t -> n.isClickable && t in parole.svuota }
        if (cliccabile != null) return cliccabile to cliccabile
        val sopra = toccabile(primo)?.takeIf { s -> cerca(s) { _, t -> t in parole.menuDati || t in parole.tuttiIDati } == null }
        return primo to sopra
    }

    /** La riga «Memoria» delle informazioni app: dal nome, o dal peso che ci sta scritto accanto. */
    private fun rigaMemoria(radice: AccessibilityNodeInfo, parole: Parole, prima: CacheApp.Misura?): AccessibilityNodeInfo? {
        cerca(radice) { n, t -> t in parole.memoria && toccabile(n) != null }?.let { return toccabile(it) }
        val pesi = prima?.let { Parole.pesi(this, it.app + it.dati) } ?: return null
        val riga = cerca(radice) { n, t ->
            pesi.any { p -> t.startsWith(p) || " $p" in t } && toccabile(n) != null
        }
        return riga?.let(::toccabile)
    }

    /** Il primo nodo visibile che va bene, col suo testo o la sua descrizione (sempre interi, mai una parte). */
    private fun cerca(n: AccessibilityNodeInfo?, va: (AccessibilityNodeInfo, String) -> Boolean): AccessibilityNodeInfo? {
        if (n == null) return null
        if (n.isVisibleToUser) {
            for (scritta in listOf(n.text, n.contentDescription)) {
                val testo = Parole.pulita(scritta)
                if (testo.isNotEmpty() && va(n, testo)) return n
            }
        }
        for (i in 0 until n.childCount) cerca(n.getChild(i), va)?.let { return it }
        return null
    }

    private fun scorrevole(n: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
        if (n == null || n.isScrollable) return n
        for (i in 0 until n.childCount) scorrevole(n.getChild(i))?.let { return it }
        return null
    }

    /** Il nodo da toccare per quel testo: lui o la riga che lo contiene. */
    private fun toccabile(n: AccessibilityNodeInfo): AccessibilityNodeInfo? {
        var su: AccessibilityNodeInfo? = n
        repeat(5) {
            val s = su ?: return null
            if (s.isClickable) return s
            su = s.parent
        }
        return null
    }

    companion object {
        /** «Sicurezza» degli Xiaomi, che disegna le informazioni app al posto delle Impostazioni */
        private const val XIAOMI = "com.miui.securitycenter"
        private const val PASSO = 150L
        private const val MASSIMO = 30_000L
        private const val FUORI = 4_000L
        private const val CONTEGGIO = 2_500L

        /** Coi pesi gia' noti: la cache c'e', e le Impostazioni possono metterci parecchio a contarla. */
        private const val CONTEGGIO_LUNGO = 14_000L

        /** Sotto questo peso una cache rimasta non si fa notare. */
        private const val RESTA = 5L * 1024 * 1024

        /** Quanto si aspetta chi e' andato nelle Impostazioni ad accendere il servizio. */
        private const val ATTESA = 10 * 60_000L

        private var servizio: PulisciCache? = null

        /** Quando l'app ha mandato l'utente ad accendere il servizio (0 = non l'ha fatto). */
        private var chiesto = 0L

        /** Il servizio si e' appena acceso per una pulizia chiesta: l'app puo' riprenderla. */
        var pronto by mutableStateOf(false)

        fun aspetta() {
            chiesto = SystemClock.elapsedRealtime()
        }

        /** Il servizio e' acceso nelle Impostazioni. */
        var acceso by mutableStateOf(false)
            private set

        /** A che punto e' il giro: quale, su quante, come si chiama. */
        var avanti by mutableStateOf<Triple<Int, Int, String>?>(null)
            private set

        var esito by mutableStateOf<EsitoCache?>(null)

        fun pulisci(app: List<AppInstallata>) {
            servizio?.parti(app)
        }

        fun ferma() {
            servizio?.giro?.cancel()
        }

        /** Toglie il permesso: per riaccenderlo si torna nelle Impostazioni. */
        fun spegni() {
            servizio?.disableSelf()
        }
    }
}

/** Come questo telefono chiama le voci che servono, nella sua lingua: lo dicono le sue risorse. */
private class Parole(
    val svuota: Set<String>,
    val memoria: Set<String>,
    /** Xiaomi: il tasto che apre il menu, il titolo della conferma, la voce da non toccare mai */
    val menuDati: Set<String>,
    val titoloCache: Set<String>,
    val tuttiIDati: Set<String>,
) {
    companion object {
        // Android e quasi tutti (Samsung, OnePlus, Oppo, realme, Huawei, Honor, Vivo, Motorola, Sony...), poi Xiaomi
        private val SVUOTA = listOf("clear_cache_btn_text", "app_manager_clear_cache")

        // Android puro e Nubia; Samsung, Huawei, Honor, LG; OnePlus, Oppo e realme (ColorOS, OxygenOS)
        private val MEMORIA = listOf("storage_settings_for_app", "storage_settings", "storage_use", "storageuse_settings_title", "storage_label")
        private val MENU = listOf("app_manager_menu_clear_data")
        private val TITOLO = listOf("app_manager_dlg_clear_cache_title")
        private val TUTTI = listOf("app_manager_clear_all_data", "app_manager_dlg_clear_all_title", "app_manager_dlg_clear_data_title", "clear_user_data_text")

        // per chi rinomina le sue risorse
        private val SVUOTA_NOTE = listOf("svuota cache", "cancella cache", "pulisci cache", "clear cache", "vider le cache", "cache leeren", "borrar caché", "limpar cache")
        private val MEMORIA_NOTE = listOf(
            "spazio di archiviazione", "spazio di archiviazione e cache", "memoria archiviazione", "archiviazione", "utilizzo memoria", "utilizzo archiviazione",
            "storage", "storage & cache", "storage usage", "internal storage", "stockage", "speicher", "almacenamiento", "armazenamento",
        )
        private val MENU_NOTE = listOf("cancella dati", "elimina dati", "svuota dati", "clear data", "effacer les données", "daten löschen", "borrar datos", "limpar dados")
        private val TUTTI_NOTE = listOf(
            "cancella tutti i dati", "elimina tutti i dati", "svuota tutti i dati", "clear all data", "clear storage", "svuota spazio di archiviazione",
            "effacer toutes les données", "alle daten löschen", "borrar todos los datos", "limpar todos os dados",
        )

        fun pulita(t: CharSequence?): String = t?.toString()?.replace('\u00A0', ' ')?.replace('\u202F', ' ')?.trim()?.lowercase().orEmpty()

        /** Come le Impostazioni possono scrivere un peso: con la virgola o col punto, corto o lungo. */
        fun pesi(ctx: Context, byte: Long): Set<String> {
            val scritti = setOf(Formatter.formatFileSize(ctx, byte), Formatter.formatShortFileSize(ctx, byte)).map(::pulita)
            return scritti.flatMap { listOf(it, it.replace('.', ','), it.replace(',', '.')) }.filter { it.length >= 4 }.toSet()
        }

        fun di(ctx: Context, pagine: Set<String>): Parole {
            val risorse = pagine.mapNotNull { p ->
                try {
                    p to ctx.packageManager.getResourcesForApplication(p)
                } catch (_: PackageManager.NameNotFoundException) {
                    null
                }
            }
            fun leggi(nomi: List<String>) = risorse.flatMap { (p, r) ->
                nomi.mapNotNull { nome ->
                    @Suppress("DiscouragedApi")
                    val id = r.getIdentifier(nome, "string", p)
                    if (id == 0) null else runCatching { pulita(r.getText(id)) }.getOrNull()?.ifEmpty { null }
                }
            }
            // quello che cancella i dati non deve mai finire fra le parole da toccare
            val tutti = (leggi(TUTTI) + TUTTI_NOTE).toSet()
            // aprire il menu non cancella niente: si tolgono solo le voci che sono di sicuro «tutti i dati»
            val menu = (leggi(MENU) + MENU_NOTE).toSet() - (leggi(listOf("app_manager_clear_all_data")) + TUTTI_NOTE).toSet()
            return Parole(
                (leggi(SVUOTA) + SVUOTA_NOTE).toSet() - tutti - menu,
                (leggi(MEMORIA) + MEMORIA_NOTE).toSet() - tutti - menu,
                menu,
                leggi(TITOLO).map { it.trimEnd('?', '？', ' ') }.toSet(),
                tutti,
            )
        }
    }
}
