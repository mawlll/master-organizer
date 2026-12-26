// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il backup di questo telefono su un PC abbinato: cosa salvare lo dice il PC; qui si preparano le
//! cartelle e i dati personali, e il nucleo manda solo quello che il PC non ha.
package space.multiutility.organizer

import android.Manifest
import android.app.Activity
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Environment
import android.provider.CalendarContract
import android.provider.CallLog
import android.provider.ContactsContract
import android.provider.Settings
import android.provider.Telephony
import android.view.WindowManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.io.File
import java.io.IOException
import java.util.TimeZone
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** Le voci che hanno bisogno di un permesso di Android. */
private val PERMESSI = mapOf(
    "contatti" to Manifest.permission.READ_CONTACTS,
    "agenda" to Manifest.permission.READ_CALENDAR,
    "sms" to Manifest.permission.READ_SMS,
    "chiamate" to Manifest.permission.READ_CALL_LOG,
)

private val CARTELLE = mapOf(
    "foto" to listOf("DCIM", "Pictures", "Movies"),
    "documenti" to listOf("Documents", "Download"),
    "musica" to listOf("Music", "Recordings", "Ringtones"),
)

private fun nomeVoce(c: String) = when (c) {
    "foto" -> R.string.copia_foto
    "documenti" -> R.string.copia_documenti
    "musica" -> R.string.copia_musica
    "altre" -> R.string.copia_altre
    "contatti" -> R.string.copia_contatti
    "agenda" -> R.string.copia_agenda
    "sms" -> R.string.copia_sms
    "chiamate" -> R.string.copia_chiamate
    "app" -> R.string.copia_app
    else -> R.string.copia_impostazioni
}

/** Il giro di backup: uno alla volta, vive oltre la schermata. */
object BackupTelefono {
    var inCorso by mutableStateOf(false)
        private set
    var esito by mutableStateOf<JSONObject?>(null)
        private set
    var errore by mutableStateOf<String?>(null)
    /** «Ferma» (o Android che chiude il lavoro): vale anche per i PC che vengono dopo. */
    @Volatile
    var fermato = false
    /** Quando un giro verso un PC e' fallito: l'ordine non si ritenta subito. */
    val fallito = java.util.concurrent.ConcurrentHashMap<String, Long>()
    /** Le categorie scelte che questo giro non ha potuto leggere: senza permesso, o lettura fallita. */
    private val assenti = linkedSetOf<String>()

    fun ferma() {
        fermato = true
        runCatching { Nucleo.op("ferma") }
    }

    private fun preferenze(ctx: Context) = ctx.getSharedPreferences("backup", Context.MODE_PRIVATE)

    fun altre(ctx: Context): Set<String> = preferenze(ctx).getStringSet("altre", emptySet()).orEmpty().toSet()

    fun metti_altre(ctx: Context, v: Set<String>) = preferenze(ctx).edit().putStringSet("altre", v).apply()

    private fun ultimo(ctx: Context, pc: String) = preferenze(ctx).getLong("ultimo_$pc", 0)

    fun piano(pc: SuPc): JSONObject = pc.cmd("tel_piano")

    /** Il giro intero (blocca il filo: mai su quello dell'interfaccia). */
    fun esegui(ctx: Context, pc: SuPc) {
        synchronized(this) {
            if (inCorso) return
            inCorso = true
        }
        esito = null
        errore = null
        assenti.clear()
        fermato = false
        fallito.remove(pc.id)
        try {
            Nucleo.op("backup_inizio")
            val p = piano(pc)
            if (!p.optBoolean("pronto")) return
            val origini = prepara(ctx, p.getJSONArray("categorie").testi().toSet())
            val r = Nucleo.op("backup", "pc" to pc.id, "origini" to origini, "assenti" to JSONArray(assenti))
            esito = r
            if (!r.optBoolean("fermato")) preferenze(ctx).edit().putLong("ultimo_${pc.id}", System.currentTimeMillis()).apply()
        } catch (e: Exception) {
            errore = e.message ?: e.toString()
            fallito[pc.id] = System.currentTimeMillis()
        } finally {
            inCorso = false
        }
    }

    /** Il giro automatico: solo se sul PC c'e' un ritmo ed e' passato abbastanza tempo. */
    fun seTocca(ctx: Context, pc: SuPc) {
        val p = piano(pc)
        val ore = when (p.optString("cadenza")) {
            "giorno" -> 20
            "settimana" -> 164
            else -> return
        }
        if (p.optBoolean("pronto") && System.currentTimeMillis() - ultimo(ctx, pc.id) >= ore * 3_600_000L) esegui(ctx, pc)
    }

    private fun concesso(ctx: Context, categoria: String) =
        PERMESSI[categoria]?.let { ctx.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED } ?: true

    private fun prepara(ctx: Context, voci: Set<String>): JSONArray {
        val memoria = Environment.getExternalStorageDirectory()
        val origini = JSONArray()
        fun aggiungi(f: File, nome: String) {
            if (f.exists()) origini.put(JSONObject().put("percorso", f.path).put("nome", nome))
        }
        for ((voce, cartelle) in CARTELLE) if (voce in voci) cartelle.forEach { aggiungi(File(memoria, it), it) }
        if ("altre" in voci) altre(ctx).forEach { aggiungi(File(memoria, it), it) }

        val dati = File(ctx.filesDir, "backup_dati").apply { mkdirs() }
        fun salva(voce: String, nome: String, testo: () -> String) {
            if (voce !in voci) return
            if (!concesso(ctx, voce)) {
                assenti += voce
                return
            }
            val f = File(dati, nome)
            // una voce che il telefono non lascia leggere non ferma le foto e il resto
            runCatching {
                val nuovo = testo().toByteArray()
                // uguale a prima: non si riscrive, cosi' la data resta e il PC lo riconosce
                if (!f.isFile || !f.readBytes().contentEquals(nuovo)) f.writeBytes(nuovo)
                aggiungi(f, "Dati del telefono/$nome")
            }.onFailure { assenti += voce }
        }
        salva("contatti", "contatti.vcf") { contatti(ctx) }
        salva("agenda", "agenda.ics") { agenda(ctx) }
        salva("sms", "sms.json") {
            tabella(ctx, Telephony.Sms.CONTENT_URI, listOf("address", "date", "type", "body"), "date, _id")
        }
        salva("chiamate", "chiamate.json") {
            tabella(ctx, CallLog.Calls.CONTENT_URI, listOf("number", "name", "date", "duration", "type"), "date, _id")
        }
        salva("impostazioni", "impostazioni.json") {
            val tutto = JSONObject()
            for ((nome, uri) in listOf("system" to Settings.System.CONTENT_URI, "secure" to Settings.Secure.CONTENT_URI, "global" to Settings.Global.CONTENT_URI)) {
                runCatching { tutto.put(nome, JSONArray(tabella(ctx, uri, listOf("name", "value"), "name"))) }
                    .onFailure { assenti += "impostazioni" }
            }
            tutto.toString(1)
        }
        if ("app" in voci) runCatching {
            val pm = ctx.packageManager
            val elenco = JSONArray()
            val app = pm.getInstalledApplications(0)
                .filter { it.flags and ApplicationInfo.FLAG_SYSTEM == 0 }
                .sortedBy { it.packageName }
            for (a in app) {
                val versione = runCatching { pm.getPackageInfo(a.packageName, 0).versionName }.getOrNull()
                elenco.put(JSONObject().put("pacchetto", a.packageName).put("nome", a.loadLabel(pm).toString()).put("versione", versione))
                // il nome della versione nella cartella: un aggiornamento non finisce fra i pezzi vecchi
                for (apk in listOf(a.sourceDir) + a.splitSourceDirs.orEmpty()) {
                    aggiungi(File(apk), "App/${a.packageName}/${(versione ?: "0").replace('/', '_')}/${File(apk).name}")
                }
            }
            salva("app", "app.json") { elenco.toString(1) }
        }.onFailure { assenti += "app" }
        return origini
    }

    private fun tabella(ctx: Context, uri: Uri, colonne: List<String>, ordine: String): String {
        val righe = JSONArray()
        (ctx.contentResolver.query(uri, colonne.toTypedArray(), null, null, ordine) ?: throw IOException("$uri")).use { c ->
            while (c.moveToNext()) {
                val r = JSONObject()
                colonne.forEachIndexed { i, nome -> r.put(nome, c.getString(i)) }
                righe.put(r)
            }
        }
        return righe.toString(1)
    }

    private fun contatti(ctx: Context): String {
        val tutto = StringBuilder()
        val elenco = ctx.contentResolver.query(
            ContactsContract.Contacts.CONTENT_URI, arrayOf(ContactsContract.Contacts.LOOKUP_KEY), null, null,
            ContactsContract.Contacts.SORT_KEY_PRIMARY,
        ) ?: throw IOException("contatti")
        var letti = 0
        elenco.use { c ->
            while (c.moveToNext()) {
                val uri = Uri.withAppendedPath(ContactsContract.Contacts.CONTENT_VCARD_URI, c.getString(0))
                runCatching {
                    ctx.contentResolver.openInputStream(uri)?.use {
                        tutto.append(it.readBytes().decodeToString())
                        letti++
                    }
                }
            }
            // qualche contatto illeggibile: si salva il resto, ma si dice
            if (letti < c.count) assenti += "contatti"
        }
        return tutto.toString()
    }

    private fun agenda(ctx: Context): String {
        fun testo(s: String?) = s.orEmpty().replace("\\", "\\\\").replace(";", "\\;").replace(",", "\\,").replace("\r", "").replace("\n", "\\n")
        fun ora(ms: Long) = java.text.SimpleDateFormat("yyyyMMdd'T'HHmmss'Z'", java.util.Locale.ROOT)
            .apply { timeZone = TimeZone.getTimeZone("UTC") }.format(java.util.Date(ms))
        val v = StringBuilder("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Organizer//backup//IT\r\n")
        val e = CalendarContract.Events.CONTENT_URI
        val colonne = arrayOf("_id", "title", "dtstart", "dtend", "duration", "rrule", "eventLocation", "description", "allDay")
        (ctx.contentResolver.query(e, colonne, "deleted=0", null, "dtstart, _id") ?: throw IOException("agenda")).use { c ->
            while (c.moveToNext()) {
                val giorno = c.getInt(8) == 1
                fun data(nome: String, ms: Long) = if (giorno) "$nome;VALUE=DATE:${ora(ms).take(8)}" else "$nome:${ora(ms)}"
                v.append("BEGIN:VEVENT\r\nUID:${c.getLong(0)}@organizer\r\n")
                v.append("SUMMARY:${testo(c.getString(1))}\r\n")
                v.append(data("DTSTART", c.getLong(2))).append("\r\n")
                if (!c.isNull(3)) v.append(data("DTEND", c.getLong(3))).append("\r\n")
                c.getString(4)?.let { v.append("DURATION:$it\r\n") }
                c.getString(5)?.let { v.append("RRULE:$it\r\n") }
                if (!c.getString(6).isNullOrEmpty()) v.append("LOCATION:${testo(c.getString(6))}\r\n")
                if (!c.getString(7).isNullOrEmpty()) v.append("DESCRIPTION:${testo(c.getString(7))}\r\n")
                v.append("END:VEVENT\r\n")
            }
        }
        return v.append("END:VCALENDAR\r\n").toString()
    }
}

/** Con l'app davanti, ogni pochi secondi chiede ai PC se si e' premuto «Avvia» (o se tocca il giro). */
@Composable
fun AscoltaOrdiniDelPc() {
    val ctx = LocalContext.current
    val vita = LocalLifecycleOwner.current
    LaunchedEffect(vita) {
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var giri = 0
            while (true) {
                if (!BackupTelefono.inCorso) {
                    withContext(Dispatchers.IO) {
                        val pcs = runCatching { Nucleo.op("pc").getJSONArray("pc").oggetti() }.getOrDefault(emptyList())
                        for (x in pcs) {
                            val pc = SuPc(x.getString("id"), x.getString("nome"))
                            runCatching {
                                val piano = BackupTelefono.piano(pc)
                                if (piano.optBoolean("avvia") && piano.optBoolean("pronto")) {
                                    // dopo un fallimento si aspetta, non si ripete ogni 8 secondi
                                    if (System.currentTimeMillis() - (BackupTelefono.fallito[pc.id] ?: 0L) > 300_000L) {
                                        avviaInDisparte(ctx.applicationContext, pc)
                                    }
                                } else if (!piano.optBoolean("avvia")) {
                                    BackupTelefono.fallito.remove(pc.id)
                                    if (giri == 0) BackupTelefono.seTocca(ctx.applicationContext, pc)
                                }
                            }
                        }
                    }
                    giri++
                }
                delay(8_000)
            }
        }
    }
    // lo schermo resta acceso finche' il giro non finisce
    val finestra = (ctx as? Activity)?.window
    LaunchedEffect(BackupTelefono.inCorso) {
        if (BackupTelefono.inCorso) {
            finestra?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            finestra?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
}

private val disparte = CoroutineScope(Dispatchers.IO)

private fun avviaInDisparte(ctx: Context, pc: SuPc) {
    disparte.launch { BackupTelefono.esegui(ctx, pc) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaginaBackupTelefono(pc: SuPc, indietro: () -> Unit) {
    val ctx = LocalContext.current
    var piano by remember { mutableStateOf<JSONObject?>(null) }
    var errore by remember { mutableStateOf<String?>(null) }
    // a parte: sparisce da solo quando il PC torna a rispondere
    var errorePc by remember { mutableStateOf<String?>(null) }
    var fatti by remember { mutableIntStateOf(0) }
    var totale by remember { mutableIntStateOf(0) }
    var giro by remember { mutableIntStateOf(0) }
    var scegli by remember { mutableStateOf(false) }
    val negato = stringResource(R.string.copia_negato)
    val chiedi = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { si ->
        if (!si) errore = negato
        giro++
    }
    LaunchedEffect(Unit) {
        while (true) {
            withContext(Dispatchers.IO) {
                try {
                    if (BackupTelefono.inCorso) {
                        val a = Nucleo.op("avanzamento")
                        fatti = a.getInt("fatti")
                        totale = a.getInt("totale")
                    } else {
                        piano = BackupTelefono.piano(pc)
                    }
                    errorePc = null
                } catch (e: Exception) {
                    errorePc = e.message
                }
            }
            delay(2_000)
        }
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.copia_tel)) },
            navigationIcon = {
                IconButton(onClick = indietro) { Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.indietro)) }
            },
        )
    }) { bordi ->
        Column(
            Modifier.padding(bordi).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            val p = piano
            if (p != null && !p.optBoolean("pronto")) {
                Text(stringResource(R.string.copia_no_cartella))
            } else if (p != null) {
                Text(stringResource(R.string.copia_scelte_pc))
                for (c in p.getJSONArray("categorie").testi()) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(nomeVoce(c)), Modifier.weight(1f))
                        val permesso = PERMESSI[c]
                        if (permesso != null && (giro >= 0) && ctx.checkSelfPermission(permesso) != PackageManager.PERMISSION_GRANTED) {
                            OutlinedButton(onClick = { chiedi.launch(permesso) }) { Text(stringResource(R.string.copia_consenti)) }
                        }
                        if (c == "altre") {
                            OutlinedButton(onClick = { scegli = true }) { Text(stringResource(R.string.copia_scegli)) }
                        }
                    }
                }
                if (BackupTelefono.inCorso) {
                    if (totale > 0) {
                        Text(stringResource(R.string.copia_in_corso, fatti, totale))
                        LinearProgressIndicator(progress = { fatti.toFloat() / totale }, modifier = Modifier.fillMaxWidth())
                    } else {
                        Text(stringResource(R.string.copia_cerco))
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                    OutlinedButton(onClick = { BackupTelefono.ferma() }) { Text(stringResource(R.string.ferma)) }
                } else {
                    Button(onClick = { avviaInDisparte(ctx.applicationContext, pc) }) { Text(stringResource(R.string.copia_avvia)) }
                }
            }
            BackupTelefono.esito?.let {
                Text(stringResource(R.string.copia_esito, it.optInt("fatti"), peso(it.optLong("byte")), it.optInt("errori")))
                val mancano = it.optJSONArray("assenti")?.testi().orEmpty()
                if (mancano.isNotEmpty()) {
                    val quali = mancano.map { c -> stringResource(nomeVoce(c)) }.joinToString(", ")
                    Text(stringResource(R.string.copia_assenti, quali), color = MaterialTheme.colorScheme.error)
                }
                if (it.optBoolean("fermato")) Text(stringResource(R.string.copia_fermato))
            }
            (BackupTelefono.errore ?: errorePc ?: errore)?.let { Text(it) }
        }
    }
    if (scegli) SceltaCartelle { scegli = false }
}

/** Le cartelle in cima alla memoria (e i media di WhatsApp), da spuntare. */
@Composable
private fun SceltaCartelle(chiudi: () -> Unit) {
    val ctx = LocalContext.current
    var scelte by remember { mutableStateOf(BackupTelefono.altre(ctx)) }
    val cartelle = remember {
        val memoria = Environment.getExternalStorageDirectory()
        val gia = CARTELLE.values.flatten().toSet() + "Android"
        val v = memoria.listFiles().orEmpty()
            .filter { it.isDirectory && !it.name.startsWith(".") && it.name !in gia }
            .map { it.name }.sorted()
        v + listOf("Android/media/com.whatsapp").filter { File(memoria, it).isDirectory }
    }
    AlertDialog(
        onDismissRequest = chiudi,
        confirmButton = { TextButton(onClick = chiudi) { Text(stringResource(R.string.ok)) } },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                for (c in cartelle) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(c in scelte, {
                            scelte = if (it) scelte + c else scelte - c
                            BackupTelefono.metti_altre(ctx, scelte)
                        })
                        Text(c)
                    }
                }
            }
        },
    )
}

/** Il giro automatico di Android: ogni qualche ora, solo su rete non a consumo. */
class BackupAutomatico : JobService() {
    override fun onStartJob(p: JobParameters): Boolean {
        val ctx = applicationContext
        BackupTelefono.fermato = false
        disparte.launch {
            runCatching {
                Nucleo.avvia(ctx)
                if (Environment.isExternalStorageManager()) {
                    for (x in Nucleo.op("pc").getJSONArray("pc").oggetti()) {
                        if (BackupTelefono.fermato) break
                        runCatching { BackupTelefono.seTocca(ctx, SuPc(x.getString("id"), x.getString("nome"))) }
                    }
                }
            }
            jobFinished(p, false)
        }
        return true
    }

    override fun onStopJob(p: JobParameters): Boolean {
        BackupTelefono.ferma()
        return true
    }

    companion object {
        private const val LAVORO = 1

        fun prenota(ctx: Context) {
            val s = ctx.getSystemService(JobScheduler::class.java)
            if (s.getPendingJob(LAVORO) != null) return
            s.schedule(
                JobInfo.Builder(LAVORO, ComponentName(ctx, BackupAutomatico::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                    .setPeriodic(6 * 3_600_000L)
                    .setPersisted(true)
                    .build(),
            )
        }
    }
}
