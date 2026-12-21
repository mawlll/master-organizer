// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.accessibilityservice.AccessibilityService
import android.app.AppOpsManager
import android.app.usage.StorageStatsManager
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Process
import android.os.SystemClock
import android.os.storage.StorageManager
import android.provider.Settings
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/*
 * La cache delle app. Android non lascia a un'app svuotare quella delle altre: tutte insieme si fa
 * con la finestra di Android (ACTION_CLEAR_APP_CACHE), quelle scelte aprendo la loro pagina nelle
 * Impostazioni e toccando «Svuota cache» col servizio di accessibilita', se l'utente lo accende.
 */

/** Un'app installata; [cache] e' null senza il permesso di leggere quanto occupano. */
data class AppInstallata(val pacchetto: String, val nome: String, val sistema: Boolean, val cache: Long?)

object CacheApp {
    /** L'utente ha dato il permesso «Accesso ai dati di utilizzo»? Serve solo per le misure. */
    fun vedeMisure(ctx: Context): Boolean {
        val ops = ctx.getSystemService(AppOpsManager::class.java)
        return ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), ctx.packageName) == AppOpsManager.MODE_ALLOWED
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
data class EsitoCache(val svuotate: List<String>, val vuote: List<String>, val nonRiuscite: List<String>, val fermato: Boolean)

/**
 * Il servizio di accessibilita': tocca «Svuota cache» al posto dell'utente. Lavora solo durante un
 * giro chiesto dall'app, guarda solo le finestre delle Impostazioni e non tocca mai «Cancella dati».
 */
class PulisciCache : AccessibilityService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var giro: Job? = null

    override fun onServiceConnected() {
        servizio = this
        acceso = true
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

    private enum class Uno { Svuotata, Vuota, NonRiuscita, Uscito }

    private fun parti(app: List<AppInstallata>) {
        if (giro?.isActive == true) return
        val impostazioni = CacheApp.pagina(packageName).resolveActivity(packageManager)?.packageName ?: return
        val parole = Parole.di(this, impostazioni)
        esito = null
        giro = scope.launch {
            val fatte = Uno.entries.associateWith { mutableListOf<String>() }
            var uscito = false
            try {
                for ((i, a) in app.withIndex()) {
                    avanti = Triple(i + 1, app.size, a.nome)
                    val com = una(a.pacchetto, impostazioni, parole)
                    if (com != Uno.Uscito) fatte.getValue(com).add(a.nome)
                    // l'utente e' andato altrove (anche subito dopo il tocco): non si riapre niente
                    if (com == Uno.Uscito || !nelleImpostazioni(impostazioni)) {
                        uscito = true
                        break
                    }
                }
            } finally {
                avanti = null
                esito = EsitoCache(
                    fatte.getValue(Uno.Svuotata), fatte.getValue(Uno.Vuota), fatte.getValue(Uno.NonRiuscita),
                    uscito || fatte.values.sumOf { it.size } < app.size,
                )
            }
            // chi e' andato a fare altro non va riportato qui
            if (!uscito) torna()
        }
    }

    private fun torna() {
        startActivity(Intent(this, Principale::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_SINGLE_TOP))
    }

    /** Le Impostazioni sono ancora davanti? Una finestra puo' mancare per un attimo mentre cambia. */
    private suspend fun nelleImpostazioni(impostazioni: String): Boolean {
        repeat(5) {
            val davanti = rootInActiveWindow?.packageName?.toString()
            if (davanti == impostazioni) return true
            if (davanti != null) return false
            delay(PASSO)
        }
        return false
    }

    private suspend fun una(pacchetto: String, impostazioni: String, parole: Parole): Uno {
        try {
            startActivity(CacheApp.pagina(pacchetto))
        } catch (_: Exception) {
            return Uno.NonRiuscita
        }
        // la pagina dell'app prima resta ancora un attimo a video: non va scambiata per questa
        delay(600)
        val inizio = SystemClock.elapsedRealtime()
        var vista = inizio
        var spentoDa = 0L
        var toccata = 0L
        while (true) {
            val ora = SystemClock.elapsedRealtime()
            if (ora - inizio > MASSIMO) return Uno.NonRiuscita
            val radice = rootInActiveWindow
            if (radice?.packageName?.toString() != impostazioni) {
                if (ora - vista > FUORI) return Uno.Uscito
                delay(PASSO)
                continue
            }
            vista = ora
            // il tasto sta nella pagina «Memoria»: prima di averla aperta, quello che si vede e' dell'app di prima
            val svuota = if (toccata == 0L) null else cerca(radice) { _, t -> t in parole.svuota }
            if (svuota != null) {
                val tasto = toccabile(svuota)
                if (tasto != null && tasto.isEnabled && svuota.isEnabled) {
                    if (!tasto.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return Uno.NonRiuscita
                    delay(700)
                    return Uno.Svuotata
                }
                // spento: vuota, oppure Android sta ancora contando
                if (spentoDa == 0L) spentoDa = ora
                if (ora - spentoDa > CONTEGGIO) return Uno.Vuota
            } else if (ora - toccata > 1500) {
                val riga = cerca(radice) { n, t -> t in parole.memoria && toccabile(n) != null }?.let(::toccabile)
                if (riga != null) {
                    riga.performAction(AccessibilityNodeInfo.ACTION_CLICK)
                    toccata = ora
                } else {
                    scorrevole(radice)?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                }
            }
            delay(PASSO)
        }
    }

    /** Il primo nodo visibile con proprio quel testo (mai una parte: «Cancella dati e cache» non vale). */
    private fun cerca(n: AccessibilityNodeInfo?, va: (AccessibilityNodeInfo, String) -> Boolean): AccessibilityNodeInfo? {
        if (n == null) return null
        val testo = Parole.pulita(n.text ?: n.contentDescription)
        if (testo.isNotEmpty() && n.isVisibleToUser && va(n, testo)) return n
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
        private const val PASSO = 150L
        private const val MASSIMO = 12_000L
        private const val FUORI = 4_000L
        private const val CONTEGGIO = 2_500L

        private var servizio: PulisciCache? = null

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

/** Come le Impostazioni di questo telefono chiamano «Svuota cache» e «Memoria», nella sua lingua. */
private class Parole(val svuota: Set<String>, val memoria: Set<String>) {
    companion object {
        private val SVUOTA = listOf("clear_cache_btn_text")
        private val MEMORIA = listOf("storage_settings_for_app", "storage_settings", "storage_label", "storage_use", "app_storage_use", "storage_usage", "application_storage")

        // per chi rinomina le sue risorse
        private val SVUOTA_NOTE = listOf("svuota cache", "cancella cache", "pulisci cache", "clear cache", "vider le cache", "cache leeren", "borrar caché", "limpar cache")
        private val MEMORIA_NOTE = listOf(
            "spazio di archiviazione", "spazio di archiviazione e cache", "archiviazione", "utilizzo memoria", "utilizzo archiviazione", "memoria archiviazione",
            "storage", "storage & cache", "storage usage", "internal storage", "stockage", "speicher", "almacenamiento", "armazenamento",
        )

        fun pulita(t: CharSequence?): String = t?.toString()?.trim()?.lowercase().orEmpty()

        fun di(ctx: Context, impostazioni: String): Parole {
            val risorse = try {
                ctx.packageManager.getResourcesForApplication(impostazioni)
            } catch (_: PackageManager.NameNotFoundException) {
                null
            }
            fun leggi(nomi: List<String>) = nomi.mapNotNull { nome ->
                @Suppress("DiscouragedApi")
                val id = risorse?.getIdentifier(nome, "string", impostazioni) ?: 0
                if (id == 0) null else runCatching { pulita(risorse?.getText(id)) }.getOrNull()?.ifEmpty { null }
            }
            // «Cancella dati» non deve mai finire fra le parole da toccare
            val dati = leggi(listOf("clear_user_data_text", "clear_data_text", "delete_data_text")).toSet()
            return Parole((leggi(SVUOTA) + SVUOTA_NOTE).toSet() - dati, (leggi(MEMORIA) + MEMORIA_NOTE).toSet() - dati)
        }
    }
}
