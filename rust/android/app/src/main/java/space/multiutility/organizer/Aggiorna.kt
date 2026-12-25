// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * L'aggiornamento dell'app dal sito del progetto: legge `apk.json`, scarica l'APK, ne controlla
 * l'impronta e il certificato di firma (deve essere lo STESSO dell'app gia' installata, non solo
 * quello scritto nel file del sito) e lo passa all'installatore di Android, che chiede un tocco.
 * Dagli aggiornamenti dopo il primo fatto da qui, da Android 12 il tocco puo' non servire.
 * Non manda niente al sito: due GET, nessun dato, nessun identificativo.
 */
object Aggiorna {
    private const val SITO = "https://master-organizer.multiutility.space"
    private const val INDIRIZZO = "$SITO/apk.json"
    private const val MASSIMO = 200L * 1024 * 1024
    private val NOME_OK = Regex("^Organizer-[0-9]{1,3}(\\.[0-9]{1,3}){1,3}\\.apk$")
    private val SHA_OK = Regex("^[0-9a-f]{64}$")

    class Nuova(val versione: String, val codice: Long, val file: String, val sha256: String)

    /** Perche' non e' andata: il testo e' per chi usa l'app. */
    class Fallita(messaggio: String) : Exception(messaggio)

    private fun aperta(url: String): HttpURLConnection {
        require(url.startsWith("https://")) { "solo https" }
        val c = URL(url).openConnection() as HttpURLConnection
        c.instanceFollowRedirects = false
        c.connectTimeout = 10_000
        c.readTimeout = 30_000
        c.setRequestProperty("User-Agent", "Organizer-Android")
        return c
    }

    private fun codiceInstallato(ctx: Context): Long =
        ctx.packageManager.getPackageInfo(ctx.packageName, 0).longVersionCode

    /** La versione nuova, o `null` se si ha gia' l'ultima o il sito non risponde (mai un errore a video). */
    fun cerca(ctx: Context): Nuova? {
        return try {
            val c = aperta(INDIRIZZO)
            try {
                if (c.responseCode != 200 || c.contentLengthLong > 4096) return null
                val j = JSONObject(c.inputStream.use { it.readBytes() }.toString(Charsets.UTF_8))
                val n = Nuova(j.getString("versione"), j.getLong("codice"), j.getString("file"), j.getString("sha256"))
                val bene = NOME_OK.matches(n.file) && SHA_OK.matches(n.sha256) && n.versione.length <= 16
                if (bene && n.codice > codiceInstallato(ctx)) n else null
            } finally {
                c.disconnect()
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun impronteFirma(info: android.content.pm.PackageInfo?): Set<String> {
        val firme = info?.signingInfo?.apkContentsSigners ?: return emptySet()
        return firme.map { f -> MessageDigest.getInstance("SHA-256").digest(f.toByteArray()).joinToString("") { "%02x".format(it) } }.toSet()
    }

    /** Scarica nella cache dell'app e controlla tutto. Ritorna il file, o `Fallita`; se `attivo` dice di no si ferma e cancella. */
    fun scarica(ctx: Context, n: Nuova, attivo: () -> Boolean, avanzo: (Int) -> Unit): File {
        val cartella = File(ctx.cacheDir, "aggiornamenti").apply { mkdirs() }
        cartella.listFiles()?.forEach { it.delete() }
        // un nome per ogni tentativo: chi e' stato annullato e finisce in ritardo cancella il suo, non quello del tentativo dopo
        val file = File(cartella, "${System.nanoTime()}-${n.file}")
        val sha = MessageDigest.getInstance("SHA-256")
        try {
            val c = aperta("$SITO/download/${n.file}")
            try {
                if (c.responseCode != 200) throw Fallita(ctx.getString(R.string.agg_rete))
                val totale = c.contentLengthLong
                if (totale > MASSIMO) throw Fallita(ctx.getString(R.string.agg_rete))
                var letti = 0L
                c.inputStream.use { dentro ->
                    file.outputStream().use { fuori ->
                        val b = ByteArray(64 * 1024)
                        while (true) {
                            if (!attivo()) throw CancellationException()
                            val k = dentro.read(b)
                            if (k < 0) break
                            letti += k
                            if (letti > MASSIMO) throw Fallita(ctx.getString(R.string.agg_rete))
                            sha.update(b, 0, k)
                            fuori.write(b, 0, k)
                            if (totale > 0) avanzo((letti * 100 / totale).toInt())
                        }
                    }
                }
                if (totale > 0 && letti != totale) throw Fallita(ctx.getString(R.string.agg_rete))
            } finally {
                c.disconnect()
            }
        } catch (e: Fallita) {
            file.delete()
            throw e
        } catch (e: CancellationException) {
            file.delete()
            throw e
        } catch (_: Exception) {
            file.delete()
            throw Fallita(ctx.getString(R.string.agg_rete))
        }
        val impronta = sha.digest().joinToString("") { "%02x".format(it) }
        if (impronta != n.sha256) {
            file.delete()
            throw Fallita(ctx.getString(R.string.agg_firma))
        }
        // stesso pacchetto, stessa firma dell'app che gira, codice piu' alto: altrimenti Android lo rifiuta comunque
        val pm = ctx.packageManager
        val flag = PackageManager.GET_SIGNING_CERTIFICATES
        val nuovo = pm.getPackageArchiveInfo(file.path, flag)
        val mio = pm.getPackageInfo(ctx.packageName, flag)
        val firmeNuovo = impronteFirma(nuovo)
        if (nuovo == null || nuovo.packageName != ctx.packageName || firmeNuovo.isEmpty() || firmeNuovo != impronteFirma(mio) ||
            nuovo.longVersionCode <= codiceInstallato(ctx)
        ) {
            file.delete()
            throw Fallita(ctx.getString(R.string.agg_firma))
        }
        if (!attivo()) {
            file.delete()
            throw CancellationException()
        }
        return file
    }

    /** Serve il permesso «Installa app sconosciute» per Organizer: se manca apre la sua pagina e dice `false`. */
    fun permesso(ctx: Context): Boolean {
        if (ctx.packageManager.canRequestPackageInstalls()) return true
        ctx.startActivity(
            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        return false
    }

    /** Consegna l'APK all'installatore di Android. L'esito arriva a [EsitoInstalla]. */
    fun installa(ctx: Context, file: File) {
        val inst = ctx.packageManager.packageInstaller
        val p = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        p.setAppPackageName(ctx.packageName)
        if (Build.VERSION.SDK_INT >= 31) p.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        val id = inst.createSession(p)
        inst.openSession(id).use { s ->
            file.inputStream().use { dentro -> s.openWrite("organizer", 0, file.length()).use { fuori -> dentro.copyTo(fuori); s.fsync(fuori) } }
            val intento = Intent(ctx, EsitoInstalla::class.java).setPackage(ctx.packageName)
            val pi = PendingIntent.getBroadcast(ctx, id, intento, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
            s.commit(pi.intentSender)
        }
    }
}

/** Quello che l'installatore risponde: se serve il tocco dell'utente, lo mostra; il resto si ignora. */
class EsitoInstalla : BroadcastReceiver() {
    override fun onReceive(ctx: Context, i: Intent) {
        if (i.getIntExtra(PackageInstaller.EXTRA_STATUS, -1) == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            @Suppress("DEPRECATION")
            val dentro = if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java) else i.getParcelableExtra(Intent.EXTRA_INTENT)
            // la schermata di conferma la da' il sistema; il ricevitore non e' esportato, ci arriva solo lui
            if (dentro != null) ctx.startActivity(dentro.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }
}

/**
 * Lo scaricamento in corso. Sta fuori dalla pagina: cambiando schermata prosegue, e tornando si ritrova la barra.
 * Tutto quello che si legge da qui cambia sul filo dell'interfaccia, tranne `percento`.
 */
object Scaricamento {
    class Lavoro {
        var percento by mutableIntStateOf(0)

        /** Consegnato all'installatore: da qui non si torna indietro. */
        var consegnato by mutableStateOf(false)
        internal var job: Job? = null
    }

    var lavoro by mutableStateOf<Lavoro?>(null)
        private set
    var errore by mutableStateOf<String?>(null)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    fun avvia(ctx: Context, n: Aggiorna.Nuova) {
        if (lavoro != null) return
        val app = ctx.applicationContext
        val io = Lavoro()
        lavoro = io
        errore = null
        io.job = scope.launch {
            var male: String? = null
            try {
                val f = withContext(Dispatchers.IO) { Aggiorna.scarica(app, n, { isActive }) { io.percento = it } }
                io.consegnato = true
                withContext(Dispatchers.IO) { Aggiorna.installa(app, f) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Aggiorna.Fallita) {
                male = e.message
            } catch (_: Exception) {
                male = app.getString(R.string.agg_installa)
            }
            if (lavoro === io) {
                errore = male
                lavoro = null
            }
        }
    }

    fun annulla() {
        val io = lavoro ?: return
        if (io.consegnato) return
        lavoro = null
        io.job?.cancel()
    }
}

/** La scheda in cima alla Casa: la versione installata, «Controlla versione», e se il sito ne ha una piu' nuova il bottone per installarla. */
@Composable
fun Aggiornamento() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var nuova by remember { mutableStateOf<Aggiorna.Nuova?>(null) }
    val lavoro = Scaricamento.lavoro
    var controllo by remember { mutableStateOf(false) }
    var esito by remember { mutableStateOf<String?>(null) }
    val mia = remember { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName ?: "" }
    fun controlla(avviso: Boolean) {
        controllo = true
        esito = null
        scope.launch {
            val n = withContext(Dispatchers.IO) { Aggiorna.cerca(ctx) }
            nuova = n
            // il controllo all'apertura tace se non c'e' niente; quello a mano risponde sempre
            if (avviso && n == null) esito = ctx.getString(R.string.agg_ultima)
            controllo = false
        }
    }
    LaunchedEffect(Unit) { controlla(false) }
    Card(Modifier.fillMaxWidth().padding(16.dp)) {
        Column(Modifier.padding(16.dp)) {
            Text(stringResource(R.string.agg_versione, mia), style = MaterialTheme.typography.titleMedium)
            val n = nuova
            if (n != null) {
                Text(stringResource(R.string.agg_titolo, n.versione), Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall)
                Text(stringResource(R.string.agg_testo), style = MaterialTheme.typography.bodySmall)
            }
            esito?.let { Text(it, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall) }
            if (lavoro != null) Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                LinearProgressIndicator(progress = { lavoro.percento / 100f }, modifier = Modifier.weight(1f))
                IconButton(enabled = !lavoro.consegnato, onClick = { Scaricamento.annulla() }) {
                    Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.annulla))
                }
            }
            Scaricamento.errore?.let { Text(it, Modifier.padding(top = 8.dp), color = MaterialTheme.colorScheme.error) }
            Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(enabled = !controllo && lavoro == null, onClick = { controlla(true) }) {
                    Text(stringResource(if (controllo) R.string.agg_controllo else R.string.agg_controlla))
                }
                if (n != null) Button(
                    enabled = lavoro == null,
                    onClick = {
                        if (Aggiorna.permesso(ctx)) Scaricamento.avvia(ctx, n) else Scaricamento.errore = ctx.getString(R.string.agg_permesso)
                    },
                ) { Text(stringResource(R.string.agg_bottone)) }
            }
        }
    }
}
