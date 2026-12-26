// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.math.abs

/** Com'e' andata l'ultima domanda a un PC. `sempre`: il suo Remoto resta acceso da solo; null = non lo si sa ancora. */
data class StatoAscolto(val risponde: Boolean, val sempre: Boolean?)

/** Di quali PC si vuole sapere quando parte un gioco: la scelta e' salvata sul telefono. */
object Ascolto {
    private const val FILE = "ascolto_giochi"

    /** nell'intent di una notifica: l'id del PC di cui aprire il pannello */
    const val PANNELLO_DI = "pannello_di"

    /** i PC da ascoltare */
    var accesi by mutableStateOf(emptySet<String>())
        private set

    /** quelli dove l'ascolto si e' spento da solo: il loro Organizer non sa dire quando parte un gioco */
    var vecchi by mutableStateOf(emptySet<String>())
        private set

    /** solo finche' vive il servizio */
    val stati = mutableStateMapOf<String, StatoAscolto>()

    /** il PC di cui una notifica ha chiesto il pannello: chi apre la pagina controlla che sia abbinato */
    var daAprire by mutableStateOf<String?>(null)

    private fun memoria(ctx: Context) = ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    @Synchronized
    fun carica(ctx: Context) {
        val m = memoria(ctx)
        accesi = m.getStringSet("accesi", null).orEmpty().toSet()
        vecchi = m.getStringSet("vecchi", null).orEmpty().toSet()
    }

    @Synchronized
    private fun scegli(ctx: Context, a: (Set<String>) -> Set<String>, v: (Set<String>) -> Set<String>) {
        carica(ctx)
        accesi = a(accesi)
        vecchi = v(vecchi)
        memoria(ctx).edit().putStringSet("accesi", accesi).putStringSet("vecchi", vecchi).apply()
    }

    fun accendi(ctx: Context, pc: String) {
        scegli(ctx, { it + pc }, { it - pc })
        AscoltoGiochi.allinea(ctx)
    }

    /** `vecchio`: non l'ha spento l'utente, e la pagina del PC gli dice perche'. */
    fun spegni(ctx: Context, pc: String, vecchio: Boolean = false) {
        scegli(ctx, { it - pc }, { if (vecchio) it + pc else it - pc })
        memoria(ctx).edit().remove("avvisato $pc").apply()
        stati.remove(pc)
        AscoltoGiochi.allinea(ctx)
    }

    /** L'ultimo gioco avvisato di un PC: il suo id e quando e' partito, in secondi. */
    internal fun avvisato(ctx: Context, pc: String): Pair<String, Long>? {
        val v = memoria(ctx).getString("avvisato $pc", null)?.split(' ') ?: return null
        return v[0] to (v.getOrNull(1)?.toLongOrNull() ?: return null)
    }

    internal fun ricorda(ctx: Context, pc: String, gioco: String, inizio: Long) =
        memoria(ctx).edit().putString("avvisato $pc", "$gioco $inizio").apply()
}

/**
 * Resta in ascolto dei PC scelti: per ognuno un filo fa una domanda che il PC lascia in sospeso finche' il gioco
 * aperto non cambia. Fra una risposta e l'altra non si fa niente, e il telefono puo' dormire.
 */
class AscoltoGiochi : Service() {
    /** si tocca solo dal filo principale */
    private val fili = HashMap<String, Filo>()

    private val schermo = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context, i: Intent) {
            if (i.action == Intent.ACTION_SCREEN_ON) {
                sveglie().cancel(sveglia(ctx))
                fili.values.forEach { it.riprova() }
            } else {
                puntaSveglia()
            }
        }
    }

    private val rete = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            svegliaUnAttimo(this@AscoltoGiochi)
            mainExecutor.execute { fili.values.forEach { it.riprova() } }
        }
    }

    override fun onCreate() {
        super.onCreate()
        acceso = true
        canali()
        val quando = IntentFilter(Intent.ACTION_SCREEN_ON).apply { addAction(Intent.ACTION_SCREEN_OFF) }
        ContextCompat.registerReceiver(this, schermo, quando, ContextCompat.RECEIVER_NOT_EXPORTED)
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(rete)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            startForeground(FISSA, fissa(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (_: IllegalStateException) {
            // Android non lo lascia partire adesso (ForegroundServiceStartNotAllowedException): all'apertura dell'app
            stopSelf(startId)
            return START_NOT_STICKY
        } catch (_: SecurityException) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        Ascolto.carica(this)
        val voluti = Ascolto.accesi
        for (pc in fili.keys - voluti) fili.remove(pc)?.ferma()
        if (voluti.isEmpty()) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        for (pc in voluti) {
            val f = fili[pc]
            if (f != null && f.isAlive) f.riprova() else fili[pc] = Filo(pc).apply { start() }
        }
        if (!getSystemService(PowerManager::class.java).isInteractive) puntaSveglia()
        return START_STICKY
    }

    override fun onDestroy() {
        acceso = false
        unregisterReceiver(schermo)
        getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(rete)
        sveglie().cancel(sveglia(this))
        fili.values.forEach { it.ferma() }
        fili.clear()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun sveglie() = getSystemService(AlarmManager::class.java)

    /** A schermo spento le pause dei fili si fermano col telefono: ogni tanto lo sveglia questa. */
    private fun puntaSveglia() =
        sveglie().setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + SVEGLIA_MS, sveglia(this))

    // --- notifiche ---

    private fun canali() {
        val ascolto = NotificationChannel(CANALE_ASCOLTO, getString(R.string.canale_ascolto), NotificationManager.IMPORTANCE_LOW)
        ascolto.description = getString(R.string.canale_ascolto_sotto)
        ascolto.setShowBadge(false)
        val gioco = NotificationChannel(CANALE_GIOCO, getString(R.string.canale_gioco), NotificationManager.IMPORTANCE_HIGH)
        gioco.description = getString(R.string.canale_gioco_sotto)
        getSystemService(NotificationManager::class.java).createNotificationChannels(listOf(ascolto, gioco))
    }

    /** Apre l'app; con un PC, sul suo pannello. */
    private fun apri(pc: String?): PendingIntent {
        val i = Intent(this, Principale::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (pc != null) i.putExtra(Ascolto.PANNELLO_DI, pc)
        return PendingIntent.getActivity(this, pc.hashCode(), i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun fissa(): Notification = NotificationCompat.Builder(this, CANALE_ASCOLTO)
        .setSmallIcon(R.drawable.avviso)
        .setContentTitle(getString(R.string.avviso_fisso))
        .setContentText(getString(R.string.avviso_fisso_sotto))
        .setCategory(NotificationCompat.CATEGORY_SERVICE)
        .setContentIntent(apri(null))
        .setOngoing(true)
        .build()

    private fun partito(pc: String, gioco: String, quando: Long): Notification {
        // sullo schermo bloccato si dice che un gioco e' partito, non quale
        val pubblica = NotificationCompat.Builder(this, CANALE_GIOCO)
            .setSmallIcon(R.drawable.avviso)
            .setContentTitle(getString(R.string.avviso_gioco_nascosto))
            .build()
        return NotificationCompat.Builder(this, CANALE_GIOCO)
            .setSmallIcon(R.drawable.avviso)
            .setContentTitle(gioco)
            .setContentText(getString(R.string.avviso_gioco))
            .setWhen(quando)
            .setShowWhen(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(pubblica)
            .setContentIntent(apri(pc))
            .addAction(0, getString(R.string.pannello_apri), apri(pc))
            .setAutoCancel(true)
            .build()
    }

    // --- un PC ---

    private inner class Filo(private val pc: String) : Thread("ascolto") {
        @Volatile
        private var basta = false

        /** da quando aspetta la risposta del PC; 0 = non la sta aspettando */
        @Volatile
        private var chiesto = 0L
        private val avanti = Semaphore(0)

        override fun run() {
            var noto = ""
            var falliti = 0
            while (!basta) {
                try {
                    Nucleo.avvia(this@AscoltoGiochi)
                    break
                } catch (_: Exception) {
                    pausa(++falliti)
                }
            }
            falliti = 0
            while (!basta) {
                try {
                    val via = SystemClock.elapsedRealtime()
                    chiesto = via
                    val r = Nucleo.op("attendi_gioco", "pc" to pc, "noto" to noto, "secondi" to SECONDI)
                    chiesto = 0
                    if (basta) break
                    falliti = 0
                    noto = r.optString("segno")
                    Ascolto.stati[pc] = StatoAscolto(true, r.optBoolean("sempre"))
                    avvisa(r.optJSONObject("gioco"))
                    // un PC che rispondesse sempre subito non deve far girare il filo a vuoto; dopo un'attesa vera invece
                    // si richiede adesso: a schermo spento una pausa durerebbe fino alla sveglia
                    if (SystemClock.elapsedRealtime() - via < 1_000) sleep(1_000)
                } catch (e: Exception) {
                    chiesto = 0
                    if (basta) break
                    when ((e as? Problema)?.codice) {
                        // sbloccata da riprova(): si richiede subito
                        "fermata" -> Unit
                        "comando_sconosciuto" -> return Ascolto.spegni(this@AscoltoGiochi, pc, vecchio = true)
                        "pc_non_trovato" -> return Ascolto.spegni(this@AscoltoGiochi, pc)
                        else -> {
                            falliti++
                            Ascolto.stati[pc] = StatoAscolto(false, Ascolto.stati[pc]?.sempre)
                            // un attimo di rete persa no, ma un PC spento non ha piu' un gioco aperto
                            if (falliti == 3) togliAvviso()
                            if (pausa(falliti)) falliti = 0
                        }
                    }
                }
            }
        }

        /** Aspetta prima di riprovare, sempre di piu'; vero se e' stato svegliato prima. */
        private fun pausa(falliti: Int): Boolean {
            val svegliato = avanti.tryAcquire(PAUSE[(falliti - 1).coerceAtMost(PAUSE.size - 1)], TimeUnit.SECONDS)
            avanti.drainPermits()
            return svegliato
        }

        /** Schermo acceso, rete tornata, app aperta: si riprova adesso. */
        fun riprova() {
            avanti.release()
            // un PC che si addormenta non saluta, e il telefono aspetterebbe una risposta che non arriva piu'
            val da = chiesto
            if (da > 0 && SystemClock.elapsedRealtime() - da > (SECONDI + 30) * 1000L) thread { sblocca() }
        }

        fun ferma() {
            basta = true
            avanti.release()
            togliAvviso()
            thread {
                // si ripete: una domanda partita in questo istante non si accorge della prima
                while (isAlive) {
                    sblocca()
                    join(1_000)
                }
            }
        }

        private fun sblocca() {
            runCatching { Nucleo.op("ferma_attesa", "pc" to pc) }
        }

        private fun togliAvviso() = NotificationManagerCompat.from(this@AscoltoGiochi).cancel(pc, PARTITO)

        /** Un avviso solo per ogni volta che un gioco parte, e solo se non e' aperto da un pezzo. */
        private fun avvisa(gioco: JSONObject?) {
            val ctx = this@AscoltoGiochi
            if (gioco == null) return togliAvviso()
            val id = gioco.optString("id")
            val da = gioco.optLong("da_secondi")
            // l'inizio con l'orologio del telefono: quello del PC puo' andare per conto suo
            val inizio = System.currentTimeMillis() / 1000 - da
            val prima = Ascolto.avvisato(ctx, pc)
            if (prima != null && prima.first == id && abs(prima.second - inizio) <= STESSO) return
            togliAvviso()
            // chiuso l'ultimo si torna a un gioco partito prima di lui: non e' una notizia
            if (da >= APPENA || (prima != null && inizio < prima.second)) return
            Ascolto.ricorda(ctx, pc, id, inizio)
            try {
                NotificationManagerCompat.from(ctx).notify(pc, PARTITO, partito(pc, gioco.optString("nome"), inizio * 1000))
            } catch (_: SecurityException) {
                // permesso tolto dopo aver acceso l'interruttore: lo dice la pagina del PC
            }
        }
    }

    companion object {
        private const val CANALE_ASCOLTO = "ascolto"
        private const val CANALE_GIOCO = "gioco"
        private const val FISSA = 1
        private const val PARTITO = 2

        /** quanto il PC tiene in sospeso una domanda */
        private const val SECONDI = 240

        /** le pause, in secondi, quando il PC non risponde */
        private val PAUSE = longArrayOf(15, 30, 60, 120, 240, 300)

        /** Android non lascia svegliare il telefono molto piu' spesso */
        private const val SVEGLIA_MS = 600_000L

        /** un gioco aperto da piu' secondi di cosi' non e' una notizia. Largo: a schermo spento il telefono puo' ritrovare
         *  un PC appena acceso dopo una decina di minuti */
        private const val APPENA = 1_800L

        /** due inizi piu' vicini di cosi' sono la stessa partenza */
        private const val STESSO = 15L

        @Volatile
        private var acceso = false

        /** Il telefono dorme: resta sveglio solo il tempo di una prova. */
        internal fun svegliaUnAttimo(ctx: Context) = ctx.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "organizer:ascolto").acquire(10_000)

        internal fun sveglia(ctx: Context): PendingIntent =
            PendingIntent.getBroadcast(ctx, 0, Intent(ctx, SvegliaAscolto::class.java), PendingIntent.FLAG_IMMUTABLE)

        /** Accende, sveglia o spegne il servizio secondo i PC scelti: a spegnersi pensa lui. */
        fun allinea(ctx: Context) {
            Ascolto.carica(ctx)
            if (Ascolto.accesi.isEmpty() && !acceso) return
            val i = Intent(ctx, AscoltoGiochi::class.java)
            try {
                if (acceso) ctx.startService(i) else ctx.startForegroundService(i)
            } catch (_: IllegalStateException) {
                // Android non lo permette da fermi: se ne riparla quando si apre l'app
            }
        }
    }
}

/** L'ascolto riparte dopo un riavvio o un aggiornamento dell'app; senza azione e' la sveglia del servizio. */
class SvegliaAscolto : BroadcastReceiver() {
    override fun onReceive(ctx: Context, i: Intent) {
        when (i.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED -> Unit
            null -> AscoltoGiochi.svegliaUnAttimo(ctx)
            else -> return
        }
        AscoltoGiochi.allinea(ctx)
    }
}
