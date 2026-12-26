// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.Manifest
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CardDefaults
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.runtime.DisposableEffect
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll

/** Dove arrivano i file del PC. */
private fun cartellaRicevuti(): File =
    File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Organizer")

private fun memoria(): File = Environment.getExternalStorageDirectory()

class Principale : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Nucleo.avvia(this)
        Aspetti.carica(this)
        Ascolto.carica(this)
        BackupAutomatico.prenota(this)
        if (savedInstanceState == null) daUnAvviso(intent)
        setContent { Tema { App() } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        daUnAvviso(intent)
    }

    override fun onResume() {
        super.onResume()
        // l'ascolto dei giochi, se Android l'aveva fermato, riparte; se il PC non rispondeva si riprova subito
        AscoltoGiochi.allinea(this)
    }

    /** La pagina la puo' aprire qualunque app: di un intent si guarda solo di quale PC, e [App] controlla che ci sia. */
    private fun daUnAvviso(i: Intent) {
        // dall'elenco delle app recenti torna anche l'intent di un avviso vecchio
        if (i.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        runCatching { i.getStringExtra(Ascolto.PANNELLO_DI) }.getOrNull()?.let { Ascolto.daAprire = it }
    }
}

// --- navigazione ---------------------------------------------------------------------------------

private sealed interface Schermo {
    data object Casa : Schermo
    data object Abbina : Schermo
    data class Cartelle(val dove: Dove) : Schermo
    data class Esplora(val pc: SuPc, val cartella: String) : Schermo
    data class Attesa(val dove: Dove, val id: Int, val dopo: Dopo) : Schermo
    data class Pc(val pc: SuPc) : Schermo
    data class Salute(val pc: SuPc, val id: Int) : Schermo
    data class Monitor(val pc: SuPc) : Schermo
    data class Pannello(val pc: SuPc) : Schermo
    data class Controlli(val pc: SuPc) : Schermo
    data class Trovati(val pc: SuPc, val id: Int, val vuote: Boolean) : Schermo
    data class Temporanei(val pc: SuPc, val id: Int) : Schermo
    data class Bloccati(val pc: SuPc, val id: Int) : Schermo
    data class Automazioni(val pc: SuPc) : Schermo
    data class Programmi(val pc: SuPc, val id: Int) : Schermo {
        /** un aggiornamento o una disinstallazione partiti da qui: tornando, l'elenco si rilegge */
        var rileggi = false
    }
    data class Browser(val pc: SuPc, val id: Int) : Schermo
    data class Giochi(val pc: SuPc, val id: Int) : Schermo {
        /** qualcosa e' cambiato da qui: tornando, l'elenco si rilegge */
        var rileggi = false
    }
    data class Sincronizza(val pc: SuPc) : Schermo
    data class Confronto(val pc: SuPc, val id: Int) : Schermo
    data class Backup(val pc: SuPc) : Schermo
    data class Spotify(val pc: SuPc) : Schermo
    data class Esporta(val pc: SuPc) : Schermo
    data class Servizio(val pc: SuPc, val chiave: String, val nome: String) : Schermo
    data class Disco(val dove: Dove, val id: Int, val nodo: Int) : Schermo
    data class Doppi(val dove: Dove, val id: Int) : Schermo
    data object Cache : Schermo
    data class CopiaTelefono(val pc: SuPc) : Schermo
    data class Scegli(val scopo: Scopo, val cartella: File) : Schermo
}

/** Dove si va quando un lavoro finisce. */
private enum class Dopo {
    Disco, Doppi, Salute, Rovinati, Vuote, Temporanei, Bloccati, Programmi, Messaggio,
    Browser, Confronto, Giochi,
    /** lavori che finiscono con una riga sola: restano sulla pagina d'attesa col loro titolo */
    PuliziaBrowser, Sincronizzazione, Backup, Spotify, Servizio, Gioco,
}

private sealed interface Scopo {
    data class Invia(val pc: SuPc, val cartellaPc: String) : Scopo
    data object NuovaCartella : Scopo
}

private class Pila {
    val schermi = mutableStateListOf<Schermo>(Schermo.Casa)
    val cima get() = schermi.last()
    fun vai(s: Schermo) = schermi.add(s)
    fun indietro() {
        if (schermi.size > 1) schermi.removeAt(schermi.size - 1)
    }
    fun sostituisci(s: Schermo) {
        schermi[schermi.size - 1] = s
    }
}

/** Fa un lavoro del nucleo fuori dal filo dell'interfaccia; un errore diventa un messaggio. */
private fun CoroutineScope.nucleo(errore: (String) -> Unit, lavoro: () -> Unit) {
    launch {
        try {
            withContext(Dispatchers.IO) { lavoro() }
        } catch (e: Exception) {
            errore(e.message ?: e.toString())
        }
    }
}

@Composable
private fun App() {
    var permesso by remember { mutableStateOf(Environment.isExternalStorageManager()) }
    val vita = LocalLifecycleOwner.current
    DisposableEffect(vita) {
        val o = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_RESUME) permesso = Environment.isExternalStorageManager()
        }
        vita.lifecycle.addObserver(o)
        onDispose { vita.lifecycle.removeObserver(o) }
    }
    val pila = remember { Pila() }
    BackHandler(enabled = pila.schermi.size > 1) { pila.indietro() }
    LaunchedEffect(Ascolto.daAprire) {
        val id = Ascolto.daAprire ?: return@LaunchedEffect
        val pc = withContext(Dispatchers.IO) {
            runCatching { Nucleo.op("pc").getJSONArray("pc").oggetti().firstOrNull { it.optString("id") == id } }.getOrNull()
        }
        Ascolto.daAprire = null
        if (pc == null) return@LaunchedEffect
        val s = Schermo.Pannello(SuPc(id, pc.optString("nome")))
        if (pila.cima is Schermo.Pannello) pila.sostituisci(s) else pila.vai(s)
    }
    // il pannello non tocca i file: si apre anche senza il permesso. Finche' c'e' lui niente giri del backup
    (pila.cima as? Schermo.Pannello)?.let { s ->
        PannelloGioco(s.pc) { pila.indietro() }
        return
    }
    if (!permesso) {
        Permesso()
        return
    }
    AscoltaOrdiniDelPc()
    when (val s = pila.cima) {
        Schermo.Casa -> Casa(pila)
        Schermo.Abbina -> Abbina(pila)
        is Schermo.Cartelle -> Cartelle(pila, s.dove)
        is Schermo.Esplora -> Esplora(pila, s.pc, s.cartella)
        is Schermo.Attesa -> Attesa(pila, s)
        is Schermo.Disco -> Disco(pila, s)
        is Schermo.Doppi -> Doppi(pila, s)
        is Schermo.Scegli -> Scegli(pila, s)
        Schermo.Cache -> CacheDelleApp(pila)
        is Schermo.CopiaTelefono -> PaginaBackupTelefono(s.pc) { pila.indietro() }
        is Schermo.Pc -> PcCasa(pila, s.pc)
        is Schermo.Salute -> Salute(pila, s)
        is Schermo.Monitor -> Monitor(pila, s.pc)
        is Schermo.Pannello -> Unit // gia' aperto, qui sopra
        is Schermo.Controlli -> Controlli(pila, s.pc)
        is Schermo.Trovati -> Trovati(pila, s)
        is Schermo.Temporanei -> Temporanei(pila, s)
        is Schermo.Bloccati -> Bloccati(pila, s)
        is Schermo.Automazioni -> Automazioni(pila, s.pc)
        is Schermo.Programmi -> Programmi(pila, s)
        is Schermo.Browser -> Browser(pila, s)
        is Schermo.Giochi -> Giochi(pila, s)
        is Schermo.Sincronizza -> Sincronizza(pila, s.pc)
        is Schermo.Confronto -> Confronto(pila, s)
        is Schermo.Backup -> Backup(pila, s.pc)
        is Schermo.Spotify -> Spotify(pila, s.pc)
        is Schermo.Esporta -> Esporta(pila, s.pc)
        is Schermo.Servizio -> Servizio(pila, s.pc, s.chiave, s.nome)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Pagina(
    titolo: String,
    pila: Pila?,
    azioni: @Composable () -> Unit = {},
    contenuto: @Composable (PaddingValues) -> Unit,
) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(leggibile(titolo), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = {
                    if (pila != null && pila.schermi.size > 1) {
                        IconButton(onClick = { pila.indietro() }) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.indietro))
                        }
                    }
                },
                actions = { azioni() },
            )
        },
        content = contenuto,
    )
}

@Composable
private fun Messaggio(testo: String?, chiudi: () -> Unit) {
    if (testo == null) return
    AlertDialog(
        onDismissRequest = chiudi,
        confirmButton = { TextButton(onClick = chiudi) { Text(stringResource(R.string.ok)) } },
        text = { Text(leggibile(testo)) },
    )
}

@Composable
private fun Conferma(testo: String, si: String, fatto: (Boolean) -> Unit) {
    AlertDialog(
        onDismissRequest = { fatto(false) },
        confirmButton = { TextButton(onClick = { fatto(true) }) { Text(si) } },
        dismissButton = { TextButton(onClick = { fatto(false) }) { Text(stringResource(R.string.annulla)) } },
        // gli avvisi lunghi scorrono: tagliati, l'ultima riga (l'anti-cheat) non si leggerebbe
        text = { Text(testo, Modifier.verticalScroll(rememberScrollState())) },
    )
}

@Composable
private fun Riga(titolo: String, sotto: String? = null, clic: (() -> Unit)? = null, grigia: Boolean = false, fine: @Composable () -> Unit = {}) {
    Row(
        Modifier
            .fillMaxWidth()
            // una riga grigia non si tocca: niente da aprire
            .let { if (clic != null && !grigia) it.clickable(onClick = clic) else it }
            .let { if (grigia) it.alpha(0.38f) else it }
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(leggibile(titolo), maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (sotto != null) {
                Text(sotto, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        fine()
    }
}

// --- permesso ------------------------------------------------------------------------------------

@Composable
private fun Permesso() {
    val ctx = LocalContext.current
    Pagina(stringResource(R.string.nome_app), null) { p ->
        Column(Modifier.padding(p).padding(24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(stringResource(R.string.permesso_titolo), style = MaterialTheme.typography.titleLarge)
            Text(stringResource(R.string.permesso_testo))
            Button(onClick = {
                val i = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + ctx.packageName))
                ctx.startActivity(i)
            }) { Text(stringResource(R.string.permesso_bottone)) }
        }
    }
}

// --- casa ----------------------------------------------------------------------------------------

@Composable
private fun Casa(pila: Pila) {
    val scope = rememberCoroutineScope()
    val ctx = LocalContext.current
    var errore by remember { mutableStateOf<String?>(null) }
    var pcs by remember { mutableStateOf(listOf<JSONObject>()) }
    var giro by remember { mutableIntStateOf(0) }
    var dafare by remember { mutableStateOf<JSONObject?>(null) }
    val telefono = stringResource(R.string.questo_telefono)
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it }) { pcs = Nucleo.op("pc").getJSONArray("pc").oggetti() }
    }
    Pagina(stringResource(R.string.nome_app), pila) { p ->
        LazyColumn(contentPadding = p) {
            item { Aggiornamento() }
            item { SceltaAspetto() }
            item {
                Card(Modifier.fillMaxWidth().padding(16.dp)) {
                    Riga(telefono, stringResource(R.string.telefono_sotto), { pila.vai(Schermo.Cartelle(SulTelefono(telefono))) })
                    HorizontalDivider()
                    Riga(stringResource(R.string.cache_titolo), stringResource(R.string.cache_sotto), { pila.vai(Schermo.Cache) })
                }
                Text(
                    stringResource(R.string.pc_abbinati),
                    Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            if (pcs.isEmpty()) {
                item { Text(stringResource(R.string.nessun_pc), Modifier.padding(horizontal = 16.dp)) }
            }
            items(pcs) { pc ->
                val nome = pc.optString("nome")
                Riga(nome, stringResource(R.string.pc_sotto), { pila.vai(Schermo.Pc(SuPc(pc.getString("id"), nome))) }) {
                    TextButton(onClick = { dafare = pc }) { Text(stringResource(R.string.togli)) }
                }
                HorizontalDivider()
            }
            item {
                Button(onClick = { pila.vai(Schermo.Abbina) }, Modifier.padding(16.dp)) { Text(stringResource(R.string.abbina_pc)) }
                Text(
                    stringResource(R.string.privacy_breve),
                    Modifier.padding(16.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
    dafare?.let { pc ->
        Conferma(stringResource(R.string.togli_pc_domanda, pc.optString("nome")), stringResource(R.string.togli)) { si ->
            dafare = null
            if (si) scope.nucleo({ errore = it }) {
                Nucleo.op("togli_pc", "id" to pc.getString("id"))
                Ascolto.spegni(ctx.applicationContext, pc.getString("id"))
                giro++
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- abbinamento ---------------------------------------------------------------------------------

@Composable
private fun Abbina(pila: Pila) {
    val scope = rememberCoroutineScope()
    var testo by remember { mutableStateOf("") }
    var errore by remember { mutableStateOf<String?>(null) }
    var lavoro by remember { mutableStateOf(false) }
    val nome = Build.MODEL ?: "Android"
    fun abbina(t: String) {
        lavoro = true
        scope.nucleo({ errore = it; lavoro = false }) {
            Nucleo.op("abbina", "testo" to t.trim(), "nome" to nome)
            lavoro = false
            scope.launch { pila.indietro() }
        }
    }
    val lettore = rememberLauncherForActivityResult(ScanContract()) { r ->
        r.contents?.let { abbina(it) }
    }
    val prompt = stringResource(R.string.inquadra_qr)
    val ctx = LocalContext.current
    val niente = stringResource(R.string.incolla_niente)
    Pagina(stringResource(R.string.abbina_pc), pila) { p ->
        Column(Modifier.padding(p).padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(stringResource(R.string.abbina_spiega))
            Button(enabled = !lavoro, onClick = {
                lettore.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt(prompt).setBeepEnabled(false).setOrientationLocked(false))
            }) { Text(stringResource(R.string.inquadra_qr)) }
            Text(stringResource(R.string.incolla_spiega))
            OutlinedButton(enabled = !lavoro, onClick = {
                val copiato = ctx.getSystemService(ClipboardManager::class.java)?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(ctx)?.toString()
                if (copiato?.contains("organizer-remoto:") == true) abbina(copiato) else errore = niente
            }) { Text(stringResource(R.string.incolla_codice)) }
            OutlinedTextField(
                value = testo,
                onValueChange = { testo = it },
                label = { Text(stringResource(R.string.oppure_incolla)) },
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedButton(enabled = !lavoro && testo.isNotBlank(), onClick = { abbina(testo) }) {
                Text(stringResource(R.string.abbina))
            }
            if (lavoro) BarraNeon(null, Modifier.fillMaxWidth())
        }
    }
    Messaggio(errore) { errore = null }
}

// --- cartelle condivise --------------------------------------------------------------------------

@Composable
private fun Cartelle(pila: Pila, dove: Dove) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var radici by remember { mutableStateOf<List<String>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; radici = emptyList() }) { radici = dove.cmd("radici").getJSONArray("radici").testi() }
    }
    fun avvia(cartella: String, disco: Boolean) {
        scope.nucleo({ errore = it }) {
            val id = dove.cmd(if (disco) "avvia_disco" else "avvia_duplicati", "cartella" to cartella).getInt("id")
            scope.launch { pila.vai(Schermo.Attesa(dove, id, if (disco) Dopo.Disco else Dopo.Doppi)) }
        }
    }
    val telefono = dove is SulTelefono
    Pagina(dove.titolo, pila) { p ->
        LazyColumn(contentPadding = p) {
            val r = radici
            if (r == null) {
                item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            } else if (r.isEmpty()) {
                item {
                    Text(
                        stringResource(if (telefono) R.string.nessuna_cartella_telefono else R.string.nessuna_cartella_pc),
                        Modifier.padding(16.dp),
                    )
                }
            }
            items(r ?: emptyList()) { c ->
                Column(Modifier.fillMaxWidth()) {
                    Riga(c, null, if (dove is SuPc) ({ pila.vai(Schermo.Esplora(dove, c)) }) else null)
                    Row(Modifier.padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton(onClick = { avvia(c, true) }) { Text(stringResource(R.string.analisi_disco)) }
                        TextButton(onClick = { avvia(c, false) }) { Text(stringResource(R.string.doppioni)) }
                        if (telefono) {
                            TextButton(onClick = {
                                scope.nucleo({ errore = it }) { Nucleo.op("togli_locale", "cartella" to c); giro++ }
                            }) { Text(stringResource(R.string.togli)) }
                        }
                    }
                    HorizontalDivider()
                }
            }
            if (telefono) {
                item {
                    Button(onClick = { pila.vai(Schermo.Scegli(Scopo.NuovaCartella, memoria())) }, Modifier.padding(16.dp)) {
                        Text(stringResource(R.string.aggiungi_cartella))
                    }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- file del PC ---------------------------------------------------------------------------------

private fun unisci(cartella: String, nome: String): String {
    val sep = if (cartella.contains('\\')) "\\" else "/"
    return if (cartella.endsWith(sep)) cartella + nome else cartella + sep + nome
}

/** Il trasferimento in corso: la barra si aggiorna leggendo l'avanzamento dal nucleo. */
@Composable
private fun Trasferimento(attivo: Boolean) {
    if (!attivo) return
    var fatti by remember { mutableStateOf(0L) }
    var totale by remember { mutableStateOf(0L) }
    LaunchedEffect(Unit) {
        while (isActive) {
            withContext(Dispatchers.IO) {
                runCatching { Nucleo.op("avanzamento") }.getOrNull()?.let {
                    fatti = it.optLong("fatti")
                    totale = it.optLong("totale")
                }
            }
            delay(300)
        }
    }
    AlertDialog(
        onDismissRequest = {},
        confirmButton = {
            TextButton(onClick = { runCatching { Nucleo.op("ferma") } }) { Text(stringResource(R.string.ferma)) }
        },
        title = { Text(stringResource(R.string.trasferimento)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                BarraNeon(if (totale > 0) fatti.toFloat() / totale else 0f, Modifier.fillMaxWidth())
                Text("${peso(fatti)} / ${peso(totale)}")
            }
        },
    )
}

@Composable
private fun Esplora(pila: Pila, pc: SuPc, cartella: String) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    val voci = remember(cartella) { mutableStateListOf<JSONObject>() }
    var totale by remember { mutableIntStateOf(-1) }
    var giro by remember { mutableIntStateOf(0) }
    var trasferisce by remember { mutableStateOf(false) }
    var dascaricare by remember { mutableStateOf<JSONObject?>(null) }
    fun carica(da: Int) {
        scope.nucleo({ errore = it; totale = 0 }) {
            val r = pc.cmd("elenca", "cartella" to cartella, "da" to da)
            val nuove = r.getJSONArray("voci").oggetti()
            scope.launch {
                if (da == 0) voci.clear()
                voci.addAll(nuove)
                totale = r.getInt("totale")
            }
        }
    }
    LaunchedEffect(cartella, giro) { carica(0) }
    val ricevuto = stringResource(R.string.ricevuto_in)
    Pagina(cartella.substringAfterLast('\\').substringAfterLast('/').ifEmpty { cartella }, pila, azioni = {
        TextButton(onClick = { pila.vai(Schermo.Scegli(Scopo.Invia(pc, cartella), memoria())) }) {
            Text(stringResource(R.string.invia_qui))
        }
    }) { p ->
        LazyColumn(contentPadding = p) {
            if (totale < 0) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (totale == 0) item { Text(stringResource(R.string.cartella_vuota), Modifier.padding(16.dp)) }
            items(voci) { v ->
                val nome = v.getString("nome")
                if (v.optBoolean("cartella")) {
                    Riga("$nome/", null, { pila.vai(Schermo.Esplora(pc, unisci(cartella, nome))) })
                } else {
                    Riga(nome, peso(v.optLong("byte")), { dascaricare = v })
                }
                HorizontalDivider()
            }
            if (totale > voci.size) {
                item { TextButton(onClick = { carica(voci.size) }, Modifier.padding(8.dp)) { Text(stringResource(R.string.altri)) } }
            }
        }
    }
    dascaricare?.let { v ->
        val nome = v.getString("nome")
        Conferma(stringResource(R.string.scarica_domanda, nome, peso(v.optLong("byte"))), stringResource(R.string.scarica)) { si ->
            dascaricare = null
            if (si) {
                trasferisce = true
                scope.nucleo({ errore = it; trasferisce = false }) {
                    val dest = cartellaRicevuti().apply { mkdirs() }
                    val r = Nucleo.op("scarica", "pc" to pc.id, "percorso" to unisci(cartella, nome), "cartella" to dest.path)
                    trasferisce = false
                    avviso = ricevuto + " " + r.getString("file")
                }
            }
        }
    }
    // dopo un invio dal telefono si torna qui: si rilegge
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Esplora) giro++ }
    Trasferimento(trasferisce)
    Messaggio(errore) { errore = null }
    Messaggio(avviso) { avviso = null }
}

// --- lavori: attesa, disco, doppioni -------------------------------------------------------------

@Composable
private fun Attesa(pila: Pila, s: Schermo.Attesa) {
    var info by remember { mutableStateOf<JSONObject?>(null) }
    var errore by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(s.id) {
        // un lavoro lungo puo' far sparire il PC per qualche secondo (un programma che si aggiorna
        // riavvia servizi di rete): si riprova, e ci si arrende solo dopo molti errori di fila
        var falliti = 0
        while (isActive) {
            val i = withContext(Dispatchers.IO) { runCatching { s.dove.cmd("lavoro", "id" to s.id) } }
            if (i.isFailure) {
                if (++falliti >= 15) {
                    errore = i.exceptionOrNull()?.message
                    return@LaunchedEffect
                }
                delay(2000)
                continue
            }
            falliti = 0
            val v = i.getOrThrow()
            info = v
            when (v.optString("fase")) {
                "finito" -> {
                    val pc = s.dove as? SuPc
                    val dopo = when (s.dopo) {
                        Dopo.Disco -> Schermo.Disco(s.dove, s.id, 0)
                        Dopo.Doppi -> Schermo.Doppi(s.dove, s.id)
                        Dopo.Salute -> pc?.let { Schermo.Salute(it, s.id) }
                        Dopo.Rovinati -> pc?.let { Schermo.Trovati(it, s.id, false) }
                        Dopo.Vuote -> pc?.let { Schermo.Trovati(it, s.id, true) }
                        Dopo.Temporanei -> pc?.let { Schermo.Temporanei(it, s.id) }
                        Dopo.Bloccati -> pc?.let { Schermo.Bloccati(it, s.id) }
                        Dopo.Programmi -> pc?.let { Schermo.Programmi(it, s.id) }
                        Dopo.Browser -> pc?.let { Schermo.Browser(it, s.id) }
                        Dopo.Giochi -> pc?.let { Schermo.Giochi(it, s.id) }
                        Dopo.Confronto -> pc?.let { Schermo.Confronto(it, s.id) }
                        Dopo.Messaggio, Dopo.PuliziaBrowser, Dopo.Sincronizzazione, Dopo.Backup, Dopo.Spotify, Dopo.Servizio, Dopo.Gioco -> null
                    }
                    if (dopo != null) pila.sostituisci(dopo)
                    return@LaunchedEffect
                }
                "fallito", "fermato" -> return@LaunchedEffect
            }
            delay(500)
        }
    }
    Pagina(stringResource(titoloDi(s.dopo)), pila) { p ->
        Column(Modifier.padding(p).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            val v = info
            Text(leggibile(v?.optString("cartella") ?: ""))
            if (v == null || v.optString("fase") == "in_corso") {
                val tot = v?.optLong("totale") ?: 0
                if (tot > 0) {
                    BarraNeon(v!!.optLong("fatti").toFloat() / tot, Modifier.fillMaxWidth())
                } else {
                    BarraNeon(null, Modifier.fillMaxWidth())
                }
                Text(v?.optString("messaggio") ?: "", style = MaterialTheme.typography.bodySmall)
                OutlinedButton(onClick = { scope.nucleo({ errore = it }) { s.dove.cmd("ferma_lavoro", "id" to s.id) } }) {
                    Text(stringResource(R.string.ferma))
                }
            } else if (v.optString("fase") == "finito") {
                Text(v.optString("messaggio").ifEmpty { stringResource(R.string.fatto) })
            } else {
                Text(v.optString("messaggio").ifEmpty { stringResource(R.string.lavoro_fermato) })
            }
        }
    }
    Messaggio(errore) { errore = null }
}

@Composable
private fun Disco(pila: Pila, s: Schermo.Disco) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    var pagina by remember { mutableStateOf<JSONObject?>(null) }
    val voci = remember(s.nodo) { mutableStateListOf<JSONObject>() }
    var dacestinare by remember { mutableStateOf<JSONObject?>(null) }
    fun carica(da: Int) {
        scope.nucleo({ errore = it }) {
            val r = s.dove.cmd("disco_nodo", "id" to s.id, "nodo" to s.nodo, "da" to da)
            val nuove = r.getJSONArray("voci").oggetti()
            scope.launch {
                if (da == 0) voci.clear()
                voci.addAll(nuove)
                pagina = r
            }
        }
    }
    LaunchedEffect(s.nodo) { carica(0) }
    val p0 = pagina
    Pagina(p0?.optString("nome") ?: stringResource(R.string.analisi_disco), pila) { p ->
        LazyColumn(contentPadding = p) {
            if (p0 == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            p0?.let { item { Text(peso(it.optLong("byte")), Modifier.padding(16.dp), style = MaterialTheme.typography.titleMedium) } }
            items(voci) { v ->
                val totale = (p0?.optLong("byte") ?: 0L).coerceAtLeast(1)
                val quota = v.optLong("byte").toFloat() / totale
                val cartella = v.optString("tipo") == "cartella"
                val nome = v.optString("nome") + if (cartella) "/" else ""
                Column(
                    Modifier.fillMaxWidth().let {
                        if (cartella && v.optInt("figli") > 0) it.clickable { pila.vai(Schermo.Disco(s.dove, s.id, v.getInt("nodo"))) } else it
                    }.padding(horizontal = 16.dp, vertical = 10.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(nome, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(peso(v.optLong("byte")), style = MaterialTheme.typography.bodySmall)
                        if (v.optString("percorso").isNotEmpty()) {
                            TextButton(onClick = { dacestinare = v }) { Text(stringResource(R.string.cestino)) }
                        }
                    }
                    LinearProgressIndicator(progress = { quota }, modifier = Modifier.fillMaxWidth().height(4.dp))
                }
            }
            if (p0 != null && p0.optInt("totale_figli") > voci.size) {
                item { TextButton(onClick = { carica(voci.size) }, Modifier.padding(8.dp)) { Text(stringResource(R.string.altri)) } }
            }
        }
    }
    val fatto = stringResource(R.string.nel_cestino)
    dacestinare?.let { v ->
        Conferma(stringResource(R.string.cestino_domanda, v.optString("nome")), stringResource(R.string.cestino)) { si ->
            dacestinare = null
            if (si) {
                scope.nucleo({ errore = it }) {
                    val r = s.dove.cmd("cestina", "percorsi" to org.json.JSONArray().put(v.getString("percorso")))
                    val errori = r.getJSONArray("errori").testi()
                    scope.launch {
                        if (errori.isEmpty()) {
                            voci.remove(v)
                            avviso = fatto
                        } else {
                            errore = errori.joinToString("\n")
                        }
                    }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
    Messaggio(avviso) { avviso = null }
}

@Composable
private fun Doppi(pila: Pila, s: Schermo.Doppi) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    val gruppi = remember { mutableStateListOf<JSONObject>() }
    var totale by remember { mutableIntStateOf(-1) }
    var letti by remember { mutableIntStateOf(0) }
    var dafare by remember { mutableStateOf<JSONObject?>(null) }
    // tutti i file da mandare nel Cestino (uno per gruppo resta), in attesa del si'
    var tutti by remember { mutableStateOf<List<String>?>(null) }
    var occupato by remember { mutableStateOf(false) }
    val nessuno = stringResource(R.string.nessun_doppione)
    val finito = stringResource(R.string.doppi_tutti_fatto)
    fun carica(da: Int) {
        scope.nucleo({ errore = it; totale = 0 }) {
            val r = s.dove.cmd("duplicati_gruppi", "id" to s.id, "da" to da)
            val nuovi = r.getJSONArray("gruppi").oggetti()
            scope.launch {
                gruppi.addAll(nuovi)
                letti = da + nuovi.size
                totale = r.getInt("totale_gruppi")
            }
        }
    }
    LaunchedEffect(s.id) { carica(0) }
    val annullato = stringResource(R.string.annullato)
    Pagina(stringResource(R.string.doppioni), pila, azioni = {
        TextButton(onClick = {
            scope.nucleo({ errore = it }) {
                val r = s.dove.cmd("annulla_ultimo")
                val problemi = r.optJSONArray("problemi")?.testi().orEmpty()
                avviso = (listOf(annullato + " " + r.optInt("rimessi")) + problemi.take(5)).joinToString("\n")
            }
        }) { Text(stringResource(R.string.annulla_ultimo)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            if (totale < 0) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (totale == 0) item { Text(stringResource(R.string.nessun_doppione), Modifier.padding(16.dp)) }
            if (totale > 0) {
                item {
                    Button(
                        onClick = {
                            occupato = true
                            scope.nucleo({ errore = it; occupato = false }) {
                                // si leggono tutti i gruppi, non solo quelli gia' mostrati
                                val via = ArrayList<String>()
                                var da = 0
                                var tot = Int.MAX_VALUE
                                while (da < tot) {
                                    val r = s.dove.cmd("duplicati_gruppi", "id" to s.id, "da" to da)
                                    val pagina = r.getJSONArray("gruppi").oggetti()
                                    tot = r.getInt("totale_gruppi")
                                    if (pagina.isEmpty()) break
                                    for (g in pagina) {
                                        val file = g.getJSONArray("file").oggetti()
                                        // mai tutte le copie: un gruppo senza il file da tenere si salta
                                        if (file.none { it.optBoolean("tieni") }) continue
                                        file.filter { !it.optBoolean("tieni") }.forEach { via.add(it.getString("percorso")) }
                                    }
                                    da += pagina.size
                                }
                                scope.launch {
                                    occupato = false
                                    if (via.isEmpty()) avviso = nessuno else tutti = via
                                }
                            }
                        },
                        Modifier.padding(12.dp),
                        enabled = !occupato,
                    ) { Text(stringResource(R.string.elimina_tutti_doppi)) }
                }
            }
            items(gruppi) { g ->
                Card(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        val file = g.getJSONArray("file").oggetti()
                        file.firstOrNull()?.let { Text(peso(it.optLong("byte")), fontWeight = FontWeight.Medium) }
                        for (f in file) {
                            Text(
                                (if (f.optBoolean("tieni")) "✓ " else "   ") + leggibile(f.optString("percorso")),
                                style = MaterialTheme.typography.bodySmall,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        if (g.optInt("altri") > 0) {
                            Text(stringResource(R.string.altri_file, g.optInt("altri")), style = MaterialTheme.typography.bodySmall)
                        }
                        Spacer(Modifier.height(4.dp))
                        OutlinedButton(onClick = { dafare = g }) { Text(stringResource(R.string.tieni_uno)) }
                    }
                }
            }
            if (totale > letti) {
                item { TextButton(onClick = { carica(letti) }, Modifier.padding(8.dp)) { Text(stringResource(R.string.altri)) } }
            }
        }
    }
    dafare?.let { g ->
        val via = g.getJSONArray("file").oggetti().filter { !it.optBoolean("tieni") }.map { it.getString("percorso") }
        Conferma(stringResource(R.string.doppi_domanda, via.size), stringResource(R.string.cestino)) { si ->
            dafare = null
            if (si) {
                scope.nucleo({ errore = it }) {
                    val r = s.dove.cmd("cestina", "percorsi" to org.json.JSONArray(via))
                    val errori = r.getJSONArray("errori").testi()
                    scope.launch {
                        if (errori.isEmpty()) gruppi.remove(g) else errore = errori.joinToString("\n")
                    }
                }
            }
        }
    }
    tutti?.let { via ->
        Conferma(stringResource(R.string.doppi_tutti_domanda, via.size), stringResource(R.string.cestino)) { si ->
            tutti = null
            if (si) {
                occupato = true
                scope.nucleo({ errore = it; occupato = false }) {
                    var fatti = 0
                    val errori = ArrayList<String>()
                    // il PC ne accetta 500 alla volta
                    for (blocco in via.chunked(500)) {
                        val r = s.dove.cmd("cestina", "percorsi" to org.json.JSONArray(blocco))
                        fatti += r.optInt("fatti")
                        errori.addAll(r.getJSONArray("errori").testi())
                    }
                    scope.launch {
                        occupato = false
                        // l'elenco del lavoro e' vecchio: i gruppi fatti non si rileggono
                        gruppi.clear()
                        letti = 0
                        totale = 0
                        if (errori.isEmpty()) avviso = finito.format(fatti) else errore = errori.take(20).joinToString("\n")
                    }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
    Messaggio(avviso) { avviso = null }
}

// --- file del telefono ---------------------------------------------------------------------------

@Composable
private fun Scegli(pila: Pila, s: Schermo.Scegli) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    var trasferisce by remember { mutableStateOf(false) }
    var dainviare by remember { mutableStateOf<File?>(null) }
    val voci = remember(s.cartella) {
        (s.cartella.listFiles()?.toList() ?: emptyList())
            .filter { !it.name.startsWith(".") }
            .filter { it.isDirectory || s.scopo is Scopo.Invia }
            .sortedWith(compareBy<File>({ !it.isDirectory }, { it.name.lowercase() }))
    }
    val inviato = stringResource(R.string.inviato)
    Pagina(if (s.cartella == memoria()) stringResource(R.string.questo_telefono) else s.cartella.name, pila) { p ->
        LazyColumn(contentPadding = p) {
            if (s.scopo is Scopo.NuovaCartella) {
                item {
                    Button(onClick = {
                        scope.nucleo({ errore = it }) {
                            Nucleo.op("condividi_locale", "cartella" to s.cartella.path)
                            scope.launch {
                                // fino alla lista delle cartelle del telefono
                                while (pila.cima is Schermo.Scegli) pila.indietro()
                                val c = pila.cima
                                if (c is Schermo.Cartelle) pila.sostituisci(Schermo.Cartelle(c.dove))
                            }
                        }
                    }, Modifier.padding(16.dp)) { Text(stringResource(R.string.usa_questa)) }
                }
            }
            items(voci) { f ->
                if (f.isDirectory) {
                    Riga(f.name + "/", null, { pila.vai(Schermo.Scegli(s.scopo, f)) })
                } else {
                    Riga(f.name, peso(f.length()), { dainviare = f })
                }
                HorizontalDivider()
            }
        }
    }
    val scopo = s.scopo
    dainviare?.let { f ->
        if (scopo is Scopo.Invia) {
            Conferma(stringResource(R.string.invia_domanda, f.name, scopo.pc.titolo), stringResource(R.string.invia)) { si ->
                dainviare = null
                if (si) {
                    trasferisce = true
                    scope.nucleo({ errore = it; trasferisce = false }) {
                        Nucleo.op("carica", "pc" to scopo.pc.id, "file" to f.path, "cartella" to scopo.cartellaPc)
                        trasferisce = false
                        avviso = inviato
                    }
                }
            }
        }
    }
    Trasferimento(trasferisce)
    Messaggio(errore) { errore = null }
    Messaggio(avviso) {
        avviso = null
        while (pila.cima is Schermo.Scegli) pila.indietro()
    }
}

private fun titoloDi(d: Dopo): Int = when (d) {
    Dopo.Disco -> R.string.analisi_disco
    Dopo.Doppi -> R.string.doppioni
    Dopo.Salute -> R.string.salute
    Dopo.Rovinati -> R.string.rovinati
    Dopo.Vuote -> R.string.vuote
    Dopo.Temporanei -> R.string.temporanei
    Dopo.Bloccati -> R.string.bloccati
    Dopo.Programmi -> R.string.programmi
    Dopo.Messaggio -> R.string.automazioni
    Dopo.Browser, Dopo.PuliziaBrowser -> R.string.browser
    Dopo.Giochi, Dopo.Gioco -> R.string.giochi
    Dopo.Confronto -> R.string.confronto
    Dopo.Sincronizzazione -> R.string.sincronizza
    Dopo.Backup -> R.string.backup
    Dopo.Spotify -> R.string.spotify
    Dopo.Servizio -> R.string.export_titolo
}

/** Avvia un lavoro sul PC e apre la pagina d'attesa. */
private fun CoroutineScope.lavoro(pila: Pila, pc: SuPc, dopo: Dopo, errore: (String) -> Unit, avvio: () -> JSONObject) {
    nucleo(errore) {
        val id = avvio().getInt("id")
        launch { pila.vai(Schermo.Attesa(pc, id, dopo)) }
    }
}

// --- un PC: le sezioni ---------------------------------------------------------------------------

@Composable
private fun PcCasa(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    Pagina(pc.titolo, pila) { p ->
        LazyColumn(contentPadding = p) {
            item {
                LavoroSuiGiochi(pila, pc)
                Riga(stringResource(R.string.cartelle_file), stringResource(R.string.cartelle_file_sotto), { pila.vai(Schermo.Cartelle(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.salute), stringResource(R.string.salute_sotto), {
                    scope.lavoro(pila, pc, Dopo.Salute, { errore = it }) { pc.cmd("avvia_salute") }
                })
                HorizontalDivider()
                Riga(stringResource(R.string.monitor), stringResource(R.string.monitor_sotto), { pila.vai(Schermo.Monitor(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.controlli), stringResource(R.string.controlli_sotto), { pila.vai(Schermo.Controlli(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.programmi), stringResource(R.string.programmi_sotto), {
                    scope.lavoro(pila, pc, Dopo.Programmi, { errore = it }) { pc.cmd("avvia_installati") }
                })
                HorizontalDivider()
                Riga(stringResource(R.string.giochi), stringResource(R.string.giochi_sotto), {
                    FiltroGiochi.cerca = ""
                    FiltroGiochi.soloCompressi = false
                    scope.lavoro(pila, pc, Dopo.Giochi, { errore = it }) { pc.cmd("avvia_giochi", "analizza" to false) }
                })
                HorizontalDivider()
                Riga(stringResource(R.string.pannello_gioco), stringResource(R.string.pannello_gioco_sotto), { pila.vai(Schermo.Pannello(pc)) })
                HorizontalDivider()
                AvvisoGiochi(pc) { errore = it }
                HorizontalDivider()
                Riga(stringResource(R.string.automazioni), stringResource(R.string.automazioni_sotto), { pila.vai(Schermo.Automazioni(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.browser), stringResource(R.string.browser_sotto), {
                    scope.lavoro(pila, pc, Dopo.Browser, { errore = it }) { pc.cmd("avvia_browser") }
                })
                HorizontalDivider()
                Riga(stringResource(R.string.sincronizza), stringResource(R.string.sincronizza_sotto), { pila.vai(Schermo.Sincronizza(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.backup), stringResource(R.string.backup_sotto), { pila.vai(Schermo.Backup(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.export_titolo), stringResource(R.string.export_sotto), { pila.vai(Schermo.Esporta(pc)) })
                HorizontalDivider()
                Riga(stringResource(R.string.copia_tel), stringResource(R.string.copia_tel_sotto), { pila.vai(Schermo.CopiaTelefono(pc)) })
                HorizontalDivider()
            }
        }
    }
    Messaggio(errore) { errore = null }
}

/** L'interruttore «Avvisami quando parte un gioco», con sotto come va l'ascolto. */
@Composable
private fun AvvisoGiochi(pc: SuPc, errore: (String) -> Unit) {
    val ctx = LocalContext.current
    val negato = stringResource(R.string.gioco_avvisa_negato)
    val acceso = pc.id in Ascolto.accesi
    val stato = Ascolto.stati[pc.id]
    // si rilegge tornando dalle impostazioni di Android
    var permesso by remember { mutableStateOf(true) }
    val vita = LocalLifecycleOwner.current
    LaunchedEffect(vita) {
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { permesso = NotificationManagerCompat.from(ctx).areNotificationsEnabled() }
    }
    fun accendi() {
        permesso = NotificationManagerCompat.from(ctx).areNotificationsEnabled()
        if (permesso) Ascolto.accendi(ctx.applicationContext, pc.id) else errore(negato)
    }
    val chiedi = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { accendi() }
    fun cambia(si: Boolean) {
        when {
            !si -> Ascolto.spegni(ctx.applicationContext, pc.id)
            Build.VERSION.SDK_INT >= 33 -> chiedi.launch(Manifest.permission.POST_NOTIFICATIONS)
            else -> accendi()
        }
    }
    val nota = when {
        !acceso && pc.id in Ascolto.vecchi -> R.string.gioco_avvisa_vecchio
        !acceso -> null
        !permesso -> R.string.gioco_avvisa_spente
        stato?.sempre == false -> R.string.gioco_avvisa_sempre
        stato?.risponde == false -> R.string.gioco_avvisa_muto
        stato != null -> R.string.gioco_avvisa_ascolta
        else -> null
    }
    Riga(stringResource(R.string.gioco_avvisa), stringResource(R.string.gioco_avvisa_sotto), { cambia(!acceso) }) {
        Switch(acceso, { cambia(it) }, Modifier.padding(start = 12.dp))
    }
    if (nota != null) {
        Text(
            stringResource(nota),
            Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp),
            style = MaterialTheme.typography.bodySmall,
            color = if (nota == R.string.gioco_avvisa_ascolta) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
        )
    }
}

// --- colori dello stato -------------------------------------------------------------------------

private val Verde = Color(0xFF3FA66B)
private val Arancio = Color(0xFFE0912F)
private val Rosso = Color(0xFFD9534F)

/** Verde sotto `attenzione`, arancione fino a `pericolo`, rosso oltre. */
internal fun semaforo(valore: Double, attenzione: Double, pericolo: Double): Color = when {
    valore >= pericolo -> Rosso
    valore >= attenzione -> Arancio
    else -> Verde
}

/** Gradi di un disco: gli SSD reggono di piu' dei dischi a piatti. */
private fun gradiDisco(gradi: Long, ssd: Boolean): Color =
    if (ssd) semaforo(gradi.toDouble(), 60.0, 70.0) else semaforo(gradi.toDouble(), 46.0, 55.0)

/** Un'etichetta colorata (giudizio, temperatura). */
@Composable
private fun Pastiglia(testo: String, colore: Color) {
    Text(
        testo,
        Modifier
            .background(colore.copy(alpha = 0.18f), RoundedCornerShape(8.dp))
            .padding(horizontal = 8.dp, vertical = 2.dp),
        color = colore,
        style = MaterialTheme.typography.labelMedium,
        fontWeight = FontWeight.Medium,
    )
}

// --- salute dei dischi ---------------------------------------------------------------------------

private fun coloreGiudizio(g: String): Color = when (g) {
    "buono" -> Verde
    "attenzione" -> Arancio
    "pericolo" -> Rosso
    else -> Color(0xFF8A9199)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Salute(pila: Pila, s: Schermo.Salute) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var dischi by remember { mutableStateOf<List<JSONObject>?>(null) }
    LaunchedEffect(s.id) {
        scope.nucleo({ errore = it; dischi = emptyList() }) { dischi = s.pc.cmd("salute", "id" to s.id).getJSONArray("dischi").oggetti() }
    }
    Pagina(stringResource(R.string.salute), pila) { p ->
        LazyColumn(contentPadding = p) {
            val d = dischi
            if (d == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (d != null && d.isEmpty()) item { Text(stringResource(R.string.nessun_disco), Modifier.padding(16.dp)) }
            if (!d.isNullOrEmpty()) {
                item {
                    // in cima, il riassunto col colore del disco messo peggio
                    val peggio = listOf("pericolo", "attenzione", "buono", "non_si_sa").firstOrNull { g -> d.any { it.optString("giudizio") == g } } ?: "non_si_sa"
                    val bene = d.count { it.optString("giudizio") == "buono" }
                    Card(
                        Modifier.fillMaxWidth().padding(16.dp),
                        colors = CardDefaults.cardColors(containerColor = coloreGiudizio(peggio).copy(alpha = 0.15f)),
                    ) {
                        Text(
                            stringResource(R.string.dischi_bene, bene, d.size),
                            Modifier.padding(16.dp),
                            color = coloreGiudizio(peggio),
                            style = MaterialTheme.typography.titleMedium,
                        )
                    }
                }
            }
            items(d ?: emptyList()) { x ->
                val g = x.optString("giudizio")
                val colore = coloreGiudizio(g)
                val giudizio = stringResource(
                    when (g) {
                        "buono" -> R.string.sta_bene
                        "attenzione" -> R.string.da_tenere_d_occhio
                        "pericolo" -> R.string.in_pericolo
                        else -> R.string.non_si_sa
                    },
                )
                val ssd = x.optString("tipo").contains("SSD", ignoreCase = true) || x.optString("tipo").contains("NVMe", ignoreCase = true)
                Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                    Row(Modifier.height(IntrinsicSize.Min)) {
                        Box(Modifier.width(6.dp).fillMaxHeight().background(colore))
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(x.optString("nome"), fontWeight = FontWeight.Medium)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Pastiglia(giudizio, colore)
                                if (!x.isNull("gradi")) {
                                    val gr = x.optLong("gradi")
                                    Pastiglia("$gr °C", gradiDisco(gr, ssd))
                                }
                                if (!x.isNull("usura")) {
                                    val u = x.optLong("usura")
                                    Pastiglia(stringResource(R.string.usura, u), semaforo(u.toDouble(), 70.0, 90.0))
                                }
                                if (!x.isNull("errori") && x.optLong("errori") > 0) {
                                    Pastiglia(stringResource(R.string.errori_n, x.optLong("errori")), Rosso)
                                }
                                if (!x.isNull("lettura_del")) {
                                    val quando = java.text.DateFormat.getDateTimeInstance(java.text.DateFormat.SHORT, java.text.DateFormat.SHORT)
                                        .format(java.util.Date(x.optLong("lettura_del") * 1000))
                                    Pastiglia(stringResource(R.string.dati_del, quando), Color(0xFF8A9199))
                                }
                            }
                            val dettagli = listOfNotNull(
                                x.optString("tipo").ifEmpty { null },
                                peso(x.optLong("byte")),
                                if (x.isNull("ore")) null else stringResource(R.string.ore_acceso, x.optLong("ore")),
                            )
                            Text(dettagli.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            val motivi = x.optJSONArray("motivi")?.testi() ?: emptyList()
                            if (motivi.isNotEmpty()) Text(motivi.joinToString("; "), style = MaterialTheme.typography.bodySmall, color = colore)
                        }
                    }
                }
            }
            item {
                Text(stringResource(R.string.salute_nota), Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- monitor -------------------------------------------------------------------------------------

private fun durata(secondi: Long): String {
    val g = secondi / 86400
    val h = (secondi % 86400) / 3600
    val m = (secondi % 3600) / 60
    return if (g > 0) "${g}d ${h}h" else "${h}h ${m}m"
}

/** Una riga con barra; il colore dice se va bene (verde), se e' da guardare (arancione) o no (rosso). */
@Composable
private fun Barra(titolo: String, quota: Float, testo: String, colore: Color, sotto: String? = null) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(titolo, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(testo, style = MaterialTheme.typography.bodySmall, color = colore, fontWeight = FontWeight.Medium)
        }
        LinearProgressIndicator(
            progress = { quota.coerceIn(0f, 1f) },
            modifier = Modifier.fillMaxWidth().height(8.dp),
            color = colore,
            trackColor = colore.copy(alpha = 0.18f),
            drawStopIndicator = {},
        )
        if (sotto != null) Text(sotto, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Titoletto(testo: String) {
    Text(testo, Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Monitor(pila: Pila, pc: SuPc) {
    var m by remember { mutableStateOf<JSONObject?>(null) }
    var errore by remember { mutableStateOf<String?>(null) }
    val vita = LocalLifecycleOwner.current
    LaunchedEffect(pc.id, vita) {
        // solo con la pagina davanti: a schermo spento il PC non lavora per nessuno
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            // un attimo di rete persa non ferma il monitor: ci si arrende solo dopo molti errori di fila
            var falliti = 0
            try {
                while (isActive) {
                    // sul canale che resta aperto: aprirne uno ogni due secondi costa a tutti e due, e il relay li conta
                    val r = withContext(Dispatchers.IO) { runCatching { pc.pannello("monitor") } }
                    if (r.isFailure) {
                        if (++falliti >= 15) {
                            errore = r.exceptionOrNull()?.message
                            return@repeatOnLifecycle
                        }
                        delay(2000)
                        continue
                    }
                    falliti = 0
                    m = r.getOrNull()
                    delay(2000)
                }
            } finally {
                pc.chiudiPannello()
            }
        }
    }
    Pagina(stringResource(R.string.monitor), pila) { p ->
        LazyColumn(contentPadding = p) {
            val x = m
            if (x == null) {
                item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
                return@LazyColumn
            }
            item {
                val cpu = x.optDouble("cpu", 0.0)
                val gradi = if (x.isNull("cpu_gradi")) null else x.optDouble("cpu_gradi")
                val coloreCpu = if (gradi != null && gradi >= 80) semaforo(gradi, 80.0, 90.0) else semaforo(cpu, 70.0, 90.0)
                Barra(x.optString("cpu_nome").ifEmpty { "CPU" }, (cpu / 100).toFloat(), "%.0f%%".format(cpu) + (gradi?.let { " · %.0f °C".format(it) } ?: ""), coloreCpu)
                val ru = x.optLong("ram_usata")
                val rt = x.optLong("ram_totale").coerceAtLeast(1)
                val qr = ru.toDouble() / rt
                Barra(stringResource(R.string.memoria), qr.toFloat(), "${peso(ru)} / ${peso(rt)}", semaforo(qr, 0.80, 0.92))
                val su = x.optLong("swap_usata")
                val st = x.optLong("swap_totale")
                if (st > 0) {
                    val qs = su.toDouble() / st
                    Barra(stringResource(R.string.swap), qs.toFloat(), "${peso(su)} / ${peso(st)}", semaforo(qs, 0.50, 0.80))
                }
            }
            items(x.optJSONArray("gpu")?.oggetti() ?: emptyList()) { g ->
                val uso = if (g.isNull("uso")) 0.0 else g.optDouble("uso")
                val gr = if (g.isNull("gradi")) null else g.optDouble("gradi")
                val parti = listOfNotNull(
                    if (g.isNull("uso")) null else "%.0f%%".format(uso),
                    if (g.isNull("mem_usata") || g.isNull("mem_totale")) null else "${peso(g.optLong("mem_usata"))} / ${peso(g.optLong("mem_totale"))}",
                    gr?.let { "%.0f °C".format(it) },
                )
                val colore = if (gr != null && gr >= 80) semaforo(gr, 80.0, 90.0) else semaforo(uso, 85.0, 97.0)
                Barra(g.optString("nome"), (uso / 100).toFloat(), parti.joinToString(" · "), colore)
            }
            item {
                Riga(
                    stringResource(R.string.rete),
                    "↓ ${peso(x.optDouble("giu").toLong())}/s   ↑ ${peso(x.optDouble("su").toLong())}/s",
                )
                Titoletto(stringResource(R.string.spazio_dischi))
            }
            items(x.optJSONArray("volumi")?.oggetti() ?: emptyList()) { v ->
                val tot = v.optLong("totale").coerceAtLeast(1)
                val libero = v.optLong("libero")
                val q = (tot - libero).toDouble() / tot
                Barra(
                    v.optString("nome"),
                    q.toFloat(),
                    stringResource(R.string.libero_di, peso(libero), peso(tot)),
                    semaforo(q, 0.85, 0.95),
                    "R ${peso(v.optLong("lettura"))}/s · W ${peso(v.optLong("scrittura"))}/s",
                )
            }
            val caldi = x.optJSONArray("dischi")?.oggetti() ?: emptyList()
            if (caldi.isNotEmpty()) {
                item {
                    Titoletto(stringResource(R.string.temperature_dischi))
                    FlowRow(
                        Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        for (d in caldi) {
                            val gr = d.optLong("gradi")
                            val nome = d.optString("nome")
                            val ssd = listOf("SSD", "NVMe", "KINGSTON", "SAMSUNG", "CRUCIAL").any { nome.contains(it, ignoreCase = true) }
                            Column {
                                Text(nome, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Pastiglia("$gr °C", gradiDisco(gr, ssd))
                            }
                        }
                    }
                }
            }
            item { Riga(stringResource(R.string.acceso_da), durata(x.optLong("acceso"))) }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- controlli dei file --------------------------------------------------------------------------

@Composable
private fun Controlli(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var radici by remember { mutableStateOf<List<String>?>(null) }
    LaunchedEffect(pc.id) {
        scope.nucleo({ errore = it; radici = emptyList() }) { radici = pc.cmd("radici").getJSONArray("radici").testi() }
    }
    val err: (String) -> Unit = { errore = it }
    Pagina(stringResource(R.string.controlli), pila) { p ->
        LazyColumn(contentPadding = p) {
            item {
                Riga(stringResource(R.string.temporanei), stringResource(R.string.temporanei_sotto), {
                    scope.lavoro(pila, pc, Dopo.Temporanei, err) { pc.cmd("avvia_temporanei") }
                })
                HorizontalDivider()
                Text(
                    stringResource(R.string.controlli_cartelle),
                    Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            val r = radici
            if (r == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (r != null && r.isEmpty()) item { Text(stringResource(R.string.nessuna_cartella_pc), Modifier.padding(16.dp)) }
            items(r ?: emptyList()) { c ->
                Column(Modifier.fillMaxWidth()) {
                    Riga(c)
                    Row(Modifier.padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton(onClick = { scope.lavoro(pila, pc, Dopo.Rovinati, err) { pc.cmd("avvia_integrita", "cartella" to c) } }) {
                            Text(stringResource(R.string.rovinati))
                        }
                        TextButton(onClick = { scope.lavoro(pila, pc, Dopo.Vuote, err) { pc.cmd("avvia_vuote", "cartella" to c) } }) {
                            Text(stringResource(R.string.vuote))
                        }
                        TextButton(onClick = { scope.lavoro(pila, pc, Dopo.Bloccati, err) { pc.cmd("avvia_bloccati", "percorso" to c) } }) {
                            Text(stringResource(R.string.bloccati))
                        }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

@Composable
private fun Trovati(pila: Pila, s: Schermo.Trovati) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    val voci = remember { mutableStateListOf<JSONObject>() }
    var totale by remember { mutableIntStateOf(-1) }
    var letti by remember { mutableIntStateOf(0) }
    var dacestinare by remember { mutableStateOf<List<String>?>(null) }
    fun carica(da: Int) {
        scope.nucleo({ errore = it; totale = 0 }) {
            val r = s.pc.cmd("trovati", "id" to s.id, "da" to da)
            val nuove = r.getJSONArray("voci").oggetti()
            scope.launch {
                voci.addAll(nuove)
                letti = da + nuove.size
                totale = r.getInt("totale")
            }
        }
    }
    LaunchedEffect(s.id) { carica(0) }
    Pagina(stringResource(if (s.vuote) R.string.vuote else R.string.rovinati), pila, azioni = {
        if (s.vuote && voci.isNotEmpty()) {
            TextButton(onClick = { dacestinare = voci.map { it.getString("percorso") }.take(500) }) {
                Text(stringResource(R.string.tutte_nel_cestino))
            }
        }
    }) { p ->
        LazyColumn(contentPadding = p) {
            if (totale < 0) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (totale == 0) item { Text(stringResource(if (s.vuote) R.string.nessuna_vuota else R.string.nessun_rovinato), Modifier.padding(16.dp)) }
            items(voci) { v ->
                Riga(v.optString("percorso"), v.optString("motivo").ifEmpty { null }) {
                    TextButton(onClick = { dacestinare = listOf(v.getString("percorso")) }) { Text(stringResource(R.string.cestino)) }
                }
                HorizontalDivider()
            }
            if (totale > letti) {
                item { TextButton(onClick = { carica(letti) }, Modifier.padding(8.dp)) { Text(stringResource(R.string.altri)) } }
            }
        }
    }
    val fatto = stringResource(R.string.nel_cestino)
    dacestinare?.let { via ->
        Conferma(stringResource(R.string.cestina_domanda_n, via.size), stringResource(R.string.cestino)) { si ->
            dacestinare = null
            if (si) {
                scope.nucleo({ errore = it }) {
                    val r = s.pc.cmd("cestina", "percorsi" to org.json.JSONArray(via))
                    val errori = r.getJSONArray("errori").testi()
                    scope.launch {
                        voci.removeAll { it.getString("percorso") in via }
                        if (errori.isEmpty()) avviso = fatto else errore = errori.joinToString("\n")
                    }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
    Messaggio(avviso) { avviso = null }
}

@Composable
private fun Temporanei(pila: Pila, s: Schermo.Temporanei) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var posti by remember { mutableStateOf<List<JSONObject>?>(null) }
    val scelti = remember { mutableStateListOf<String>() }
    var chiedi by remember { mutableStateOf(false) }
    LaunchedEffect(s.id) {
        scope.nucleo({ errore = it; posti = emptyList() }) {
            val v = s.pc.cmd("temporanei", "id" to s.id).getJSONArray("posti").oggetti()
            scope.launch {
                posti = v
                scelti.clear()
                scelti.addAll(v.filter { it.optBoolean("consigliato") }.map { it.getString("nome") })
            }
        }
    }
    val totale = (posti ?: emptyList()).filter { it.getString("nome") in scelti }.sumOf { it.optLong("byte") }
    Pagina(stringResource(R.string.temporanei), pila, azioni = {
        TextButton(enabled = scelti.isNotEmpty(), onClick = { chiedi = true }) { Text(stringResource(R.string.svuota)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            val v = posti
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.niente_da_pulire), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val nome = x.getString("nome")
                Row(
                    Modifier.fillMaxWidth().clickable { if (nome in scelti) scelti.remove(nome) else scelti.add(nome) }.padding(end = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = nome in scelti, onCheckedChange = { if (it) scelti.add(nome) else scelti.remove(nome) })
                    Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                        Text(nome)
                        Text(x.optString("effetto"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text(peso(x.optLong("byte")), style = MaterialTheme.typography.bodySmall)
                }
                HorizontalDivider()
            }
        }
    }
    if (chiedi) {
        Conferma(stringResource(R.string.svuota_domanda, scelti.size, peso(totale)), stringResource(R.string.svuota)) { si ->
            chiedi = false
            if (si) {
                val nomi = org.json.JSONArray(scelti.toList())
                scope.nucleo({ errore = it }) {
                    val id = s.pc.cmd("pulisci_temporanei", "nomi" to nomi).getInt("id")
                    scope.launch { pila.sostituisci(Schermo.Attesa(s.pc, id, Dopo.Messaggio)) }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

@Composable
private fun Bloccati(pila: Pila, s: Schermo.Bloccati) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var avviso by remember { mutableStateOf<String?>(null) }
    var programmi by remember { mutableStateOf<List<JSONObject>?>(null) }
    var dachiudere by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(s.id) {
        scope.nucleo({ errore = it; programmi = emptyList() }) {
            programmi = s.pc.cmd("bloccati", "id" to s.id).getJSONArray("programmi").oggetti()
        }
    }
    Pagina(stringResource(R.string.bloccati), pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = programmi
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessun_bloccato), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val sotto = if (x.optBoolean("sistema")) stringResource(R.string.del_sistema) else stringResource(R.string.file_aperti, x.optInt("file"))
                Riga(x.optString("nome"), sotto) {
                    if (!x.optBoolean("sistema")) TextButton(onClick = { dachiudere = x }) { Text(stringResource(R.string.chiudi)) }
                }
                HorizontalDivider()
            }
        }
    }
    val chiuso = stringResource(R.string.chiusura_chiesta)
    dachiudere?.let { x ->
        Conferma(stringResource(R.string.chiudi_domanda, x.optString("nome")), stringResource(R.string.chiudi)) { si ->
            dachiudere = null
            if (si) {
                scope.nucleo({ errore = it }) {
                    s.pc.cmd("chiudi_programma", "id" to s.id, "pid" to x.getInt("pid"))
                    scope.launch {
                        programmi = programmi?.filter { it !== x }
                        avviso = chiuso
                    }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
    Messaggio(avviso) { avviso = null }
}

// --- automazioni ---------------------------------------------------------------------------------

@Composable
private fun Automazioni(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var voci by remember { mutableStateOf<List<JSONObject>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    var daeseguire by remember { mutableStateOf<JSONObject?>(null) }
    var daaccendere by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; voci = emptyList() }) { voci = pc.cmd("automazioni").getJSONArray("voci").oggetti() }
    }
    // tornando dall'attesa di un giro si rilegge l'ultimo esito
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Automazioni) giro++ }
    Pagina(stringResource(R.string.automazioni), pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = voci
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessuna_automazione), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { a ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(a.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(stringResource(R.string.ogni_giorno_alle, a.optString("ora")), style = MaterialTheme.typography.bodySmall)
                        }
                        // spegnere si puo' sempre; accendere chiede conferma, e quelle che eliminano
                        // per sempre si accendono solo dal PC (poi le lancerebbe il sistema da solo)
                        val accesa = a.optBoolean("accesa")
                        Switch(
                            checked = accesa,
                            enabled = accesa || a.optBoolean("eseguibile"),
                            onCheckedChange = { acc ->
                                if (acc) {
                                    daaccendere = a
                                } else {
                                    scope.nucleo({ errore = it }) {
                                        pc.cmd("accendi_automazione", "id" to a.getString("id"), "accesa" to false)
                                        giro++
                                    }
                                }
                            },
                        )
                    }
                    Text(a.optString("ultimo"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (a.optBoolean("eseguibile")) {
                        TextButton(onClick = { daeseguire = a }) { Text(stringResource(R.string.esegui_ora)) }
                    } else {
                        Text(stringResource(R.string.solo_dal_pc), style = MaterialTheme.typography.bodySmall)
                    }
                }
                HorizontalDivider()
            }
        }
    }
    daeseguire?.let { a ->
        Conferma(stringResource(R.string.esegui_domanda, a.optString("nome")), stringResource(R.string.esegui_ora)) { si ->
            daeseguire = null
            if (si) scope.lavoro(pila, pc, Dopo.Messaggio, { errore = it }) { pc.cmd("esegui_automazione", "id" to a.getString("id")) }
        }
    }
    daaccendere?.let { a ->
        Conferma(stringResource(R.string.accendi_domanda, a.optString("nome"), a.optString("ora")), stringResource(R.string.accendi)) { si ->
            daaccendere = null
            if (si) {
                scope.nucleo({ errore = it }) {
                    pc.cmd("accendi_automazione", "id" to a.getString("id"), "accesa" to true)
                    giro++
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- programmi installati ------------------------------------------------------------------------

@Composable
private fun Programmi(pila: Pila, s: Schermo.Programmi) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    val voci = remember { mutableStateListOf<JSONObject>() }
    var totale by remember { mutableIntStateOf(-1) }
    var soloNuovi by remember { mutableStateOf(true) }
    var cerca by remember { mutableStateOf("") }
    var aggiorna by remember { mutableStateOf<List<JSONObject>?>(null) }
    var togli by remember { mutableStateOf<JSONObject?>(null) }
    // l'elenco arriva a pagine da 200: si legge tutto
    LaunchedEffect(s.id) {
        // di ritorno da un aggiornamento o da una disinstallazione l'elenco e' vecchio: se ne legge
        // uno nuovo, al posto di questa pagina (indietro non si ritrova quello vecchio)
        if (s.rileggi) {
            s.rileggi = false
            scope.nucleo({ errore = it; totale = 0 }) {
                val id = s.pc.cmd("avvia_installati").getInt("id")
                scope.launch { pila.sostituisci(Schermo.Attesa(s.pc, id, Dopo.Programmi)) }
            }
            return@LaunchedEffect
        }
        scope.nucleo({ errore = it; totale = 0 }) {
            var da = 0
            while (true) {
                val r = s.pc.cmd("installati", "id" to s.id, "da" to da)
                val nuove = r.getJSONArray("voci").oggetti()
                val tot = r.getInt("totale")
                scope.launch { voci.addAll(nuove); totale = tot }
                da += nuove.size
                if (nuove.isEmpty() || da >= tot) break
            }
        }
    }
    val daAggiornare = voci.filter { it.optBoolean("aggiornabile") }
    val mostrati = voci
        .filter { !soloNuovi || it.optBoolean("aggiornabile") }
        .filter { cerca.isBlank() || it.optString("nome").contains(cerca, ignoreCase = true) || it.optString("id").contains(cerca, ignoreCase = true) }
    fun parti(ids: List<String>, azione: String) {
        scope.nucleo({ errore = it }) {
            val id = s.pc.cmd(azione, "id" to s.id, "ids" to org.json.JSONArray(ids)).getInt("id")
            scope.launch {
                s.rileggi = true
                pila.vai(Schermo.Attesa(s.pc, id, Dopo.Messaggio))
            }
        }
    }
    Pagina(stringResource(R.string.programmi), pila, azioni = {
        TextButton(onClick = {
            scope.lavoro(pila, s.pc, Dopo.Programmi, { errore = it }) { s.pc.cmd("avvia_installati") }
        }) { Text(stringResource(R.string.rileggi)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            item {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = cerca,
                        onValueChange = { cerca = it },
                        label = { Text(stringResource(R.string.cerca)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Switch(checked = soloNuovi, onCheckedChange = { soloNuovi = it })
                        Text(stringResource(R.string.solo_da_aggiornare), Modifier.padding(start = 8.dp))
                    }
                    if (totale >= 0) {
                        Text(
                            stringResource(R.string.programmi_conto, totale, daAggiornare.size),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (daAggiornare.isNotEmpty()) {
                        Button(onClick = { aggiorna = daAggiornare.take(200) }) {
                            Text(stringResource(R.string.aggiorna_tutti, minOf(daAggiornare.size, 200)))
                        }
                    }
                }
            }
            if (totale < 0) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (totale >= 0 && mostrati.isEmpty()) item { Text(stringResource(R.string.nessun_programma), Modifier.padding(16.dp)) }
            items(mostrati) { v ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(v.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    val nuova = if (v.isNull("nuova")) null else v.optString("nuova")
                    Text(
                        if (nuova != null) "${v.optString("versione")} → $nuova" else v.optString("versione"),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (nuova != null) Arancio else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row {
                        if (v.optBoolean("aggiornabile")) {
                            TextButton(onClick = { aggiorna = listOf(v) }) { Text(stringResource(R.string.aggiorna)) }
                        }
                        if (v.optBoolean("rimovibile")) {
                            TextButton(onClick = { togli = v }) { Text(stringResource(R.string.disinstalla), color = Rosso) }
                        }
                    }
                }
                HorizontalDivider()
            }
        }
    }
    aggiorna?.let { lista ->
        val nomi = lista.take(8).joinToString("\n") { "• " + it.optString("nome") } + if (lista.size > 8) "\n…" else ""
        Conferma(stringResource(R.string.aggiorna_domanda, lista.size) + "\n\n" + nomi, stringResource(R.string.aggiorna)) { si ->
            aggiorna = null
            if (si) parti(lista.map { it.getString("id") }, "aggiorna_programmi")
        }
    }
    togli?.let { v ->
        Conferma(stringResource(R.string.disinstalla_domanda, v.optString("nome")), stringResource(R.string.disinstalla)) { si ->
            togli = null
            if (si) parti(listOf(v.getString("id")), "disinstalla_programmi")
        }
    }
    Messaggio(errore) { errore = null }
}

// --- cache delle app del telefono ----------------------------------------------------------------

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CacheDelleApp(pila: Pila) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var app by remember { mutableStateOf<List<AppInstallata>?>(null) }
    var misure by remember { mutableStateOf(CacheApp.vedeMisure(ctx)) }
    val scelte = remember { mutableStateListOf<String>() }
    // si ricorda l'ultima pulizia chiesta, per rifarla con un tocco
    var ultime by remember { mutableStateOf(CacheApp.scelte(ctx)) }
    var sistema by remember { mutableStateOf(false) }
    var cerca by remember { mutableStateOf("") }
    var giro by remember { mutableIntStateOf(0) }
    var domanda by remember { mutableStateOf(false) }
    var spiega by remember { mutableStateOf(false) }
    val vita = LocalLifecycleOwner.current
    DisposableEffect(vita) {
        // di ritorno dalle Impostazioni permessi e misure possono essere cambiati
        val o = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_RESUME) {
                misure = CacheApp.vedeMisure(ctx)
                giro++
            }
        }
        vita.lifecycle.addObserver(o)
        onDispose { vita.lifecycle.removeObserver(o) }
    }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; if (app == null) app = emptyList() }) { app = CacheApp.elenco(ctx.applicationContext) }
    }
    // finito un giro: restano scelte solo quelle non riuscite, pronte per riprovare
    LaunchedEffect(PulisciCache.esito) {
        PulisciCache.esito?.let { scelte.removeAll(it.sistemati) }
    }
    // acceso il servizio dalle Impostazioni si riprende da dove si era: la domanda, poi la pulizia
    LaunchedEffect(PulisciCache.pronto) {
        if (PulisciCache.pronto) {
            PulisciCache.pronto = false
            spiega = false
            domanda = scelte.isNotEmpty()
        }
    }
    val niente = stringResource(R.string.cache_niente)
    // in un compito a parte: aperte dentro il nostro, le Impostazioni resterebbero sopra l'app e
    // riaprendola si ritroverebbero loro
    fun apri(i: Intent) {
        runCatching { ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)) }.onFailure { errore = it.message ?: it.toString() }
    }
    val trovate = (app ?: emptyList())
        .filter { sistema || !it.sistema }
        .filter { cerca.isBlank() || it.nome.contains(cerca, ignoreCase = true) || it.pacchetto.contains(cerca, ignoreCase = true) }
    // si pulisce solo quello che si vede scelto: una app nascosta dal filtro non parte di nascosto
    val daPulire = trovate.filter { it.pacchetto in scelte }
    Pagina(stringResource(R.string.cache_titolo), pila) { p ->
        LazyColumn(contentPadding = p) {
            item {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    // non la finestra di Android (ACTION_CLEAR_APP_CACHE): toglie solo la cache sulla memoria
                    // condivisa, pochi MB, e su qualche telefono si chiude da sola senza dire niente
                    Button(enabled = app != null && PulisciCache.avanti == null, onClick = {
                        val piene = trovate.filter { it.cache == null || it.cache > CacheApp.NIENTE }.map { it.pacchetto }
                        if (piene.isEmpty()) {
                            errore = niente
                        } else {
                            scelte.clear()
                            scelte.addAll(piene)
                            if (PulisciCache.acceso) domanda = true else spiega = true
                        }
                    }) { Text(stringResource(R.string.cache_tutte)) }
                    Text(stringResource(R.string.cache_tutte_spiega), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (!misure) {
                        Text(stringResource(R.string.cache_misure))
                        OutlinedButton(onClick = { apri(Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS)) }) { Text(stringResource(R.string.cache_misure_ok)) }
                    }
                    HorizontalDivider()
                    OutlinedTextField(
                        value = cerca,
                        onValueChange = { cerca = it },
                        label = { Text(stringResource(R.string.cerca)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Switch(checked = sistema, onCheckedChange = { sistema = it })
                        Text(stringResource(R.string.cache_sistema), Modifier.padding(start = 8.dp))
                    }
                    if (app != null) {
                        val somma = trovate.sumOf { it.cache ?: 0 }
                        Text(
                            if (misure) stringResource(R.string.cache_conto, trovate.size, peso(somma)) else stringResource(R.string.cache_conto_senza, trovate.size),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = { scelte.clear(); scelte.addAll(trovate.map { it.pacchetto }) }) { Text(stringResource(R.string.cache_scegli_tutte)) }
                        if (misure) {
                            TextButton(onClick = { scelte.clear(); scelte.addAll(trovate.filter { (it.cache ?: 0) >= CacheApp.GRANDE }.map { it.pacchetto }) }) {
                                Text(stringResource(R.string.cache_scegli_grandi))
                            }
                        }
                        if (ultime.isNotEmpty()) {
                            TextButton(onClick = { scelte.clear(); scelte.addAll(trovate.map { it.pacchetto }.filter { it in ultime }) }) {
                                Text(stringResource(R.string.cache_scegli_ultime))
                            }
                        }
                        TextButton(enabled = scelte.isNotEmpty(), onClick = { scelte.clear() }) { Text(stringResource(R.string.cache_nessuna)) }
                    }
                    Button(enabled = daPulire.isNotEmpty() && PulisciCache.avanti == null, onClick = { if (PulisciCache.acceso) domanda = true else spiega = true }) {
                        Text(stringResource(R.string.cache_pulisci, daPulire.size))
                    }
                    PulisciCache.avanti?.let { (i, n, nome) ->
                        Text(stringResource(R.string.cache_corso, i, n, nome))
                        BarraNeon(i.toFloat() / n, Modifier.fillMaxWidth())
                        OutlinedButton(onClick = { PulisciCache.ferma() }) { Text(stringResource(R.string.ferma)) }
                    }
                    if (PulisciCache.acceso && PulisciCache.avanti == null) {
                        TextButton(onClick = { PulisciCache.spegni() }) { Text(stringResource(R.string.cache_spegni)) }
                    }
                }
            }
            if (app == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            items(trovate, key = { it.pacchetto }) { a ->
                fun cambia() {
                    if (!scelte.remove(a.pacchetto)) scelte.add(a.pacchetto)
                }
                Row(Modifier.fillMaxWidth().clickable { cambia() }.padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = a.pacchetto in scelte, onCheckedChange = { cambia() })
                    Column(Modifier.weight(1f)) {
                        Text(a.nome, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            a.cache?.let { peso(it) } ?: a.pacchetto,
                            style = MaterialTheme.typography.bodySmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            color = if ((a.cache ?: 0) > CACHE_GRANDE) Arancio else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    TextButton(onClick = { apri(CacheApp.pagina(a.pacchetto)) }) { Text(stringResource(R.string.cache_pagina)) }
                }
            }
        }
    }
    if (domanda) {
        Conferma(stringResource(R.string.cache_domanda, daPulire.size), stringResource(R.string.cache_via)) { si ->
            domanda = false
            if (si) {
                ultime = daPulire.map { it.pacchetto }.toSet()
                CacheApp.ricorda(ctx, ultime)
                PulisciCache.pulisci(daPulire)
            }
        }
    }
    if (spiega) {
        AlertDialog(
            onDismissRequest = { spiega = false },
            confirmButton = { TextButton(onClick = { spiega = false; PulisciCache.aspetta(); apri(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }) { Text(stringResource(R.string.cache_accendi)) } },
            dismissButton = { TextButton(onClick = { spiega = false }) { Text(stringResource(R.string.annulla)) } },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Text(stringResource(R.string.cache_servizio))
                    if (Build.VERSION.SDK_INT >= 33) {
                        Text(stringResource(R.string.cache_limitata), Modifier.padding(top = 12.dp))
                        TextButton(onClick = { apri(CacheApp.pagina(ctx.packageName)) }) { Text(stringResource(R.string.cache_info_app)) }
                    }
                }
            },
        )
    }
    PulisciCache.esito?.let { e ->
        val righe = listOfNotNull(
            if (e.fermato) stringResource(R.string.cache_fermata) else null,
            stringResource(R.string.cache_esito, e.svuotate.size, e.vuote.size, e.nonRiuscite.size),
            e.liberati?.let { stringResource(R.string.cache_liberati, peso(it)) },
            if (e.rimaste.isNotEmpty()) stringResource(R.string.cache_rimaste, e.rimaste.take(20).joinToString(", ")) else null,
            if (e.nonRiuscite.isNotEmpty()) stringResource(R.string.cache_a_mano, e.nonRiuscite.take(20).joinToString(", ")) else null,
            if (e.senzaTasto) stringResource(R.string.cache_senza_tasto) else null,
            if (e.davanti != null && (e.fermato || e.nonRiuscite.isNotEmpty())) stringResource(R.string.cache_davanti, e.davanti) else null,
        )
        Messaggio(righe.joinToString("\n\n")) { PulisciCache.esito = null }
    }
    Messaggio(errore) { errore = null }
}

// --- browser -------------------------------------------------------------------------------------

/** Oltre questo peso la cache di un profilo e' «grande» (arancione). */
private const val CACHE_GRANDE = 500L * 1024 * 1024

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Browser(pila: Pila, s: Schermo.Browser) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var profili by remember { mutableStateOf<List<JSONObject>?>(null) }
    val scelti = remember { mutableStateListOf<String>() }
    var chiedi by remember { mutableStateOf(false) }
    LaunchedEffect(s.id) {
        scope.nucleo({ errore = it; profili = emptyList() }) {
            val v = s.pc.cmd("browser", "id" to s.id).getJSONArray("profili").oggetti()
            scope.launch { profili = v }
        }
    }
    val tutti = profili ?: emptyList()
    val sceltiOra = tutti.filter { it.getString("id") in scelti }
    Pagina(stringResource(R.string.browser), pila, azioni = {
        TextButton(enabled = scelti.isNotEmpty(), onClick = { chiedi = true }) { Text(stringResource(R.string.pulisci_cache)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            val v = profili
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessun_profilo), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val id = x.getString("id")
                val cache = x.optLong("cache")
                Row(
                    Modifier.fillMaxWidth().clickable { if (id in scelti) scelti.remove(id) else scelti.add(id) }.padding(end = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = id in scelti, onCheckedChange = { if (it) scelti.add(id) else scelti.remove(id) })
                    Column(Modifier.weight(1f).padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(x.optString("profilo"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(x.optString("browser"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Pastiglia(stringResource(R.string.cache_di, peso(cache)), if (cache >= CACHE_GRANDE) Arancio else Verde)
                            if (x.optBoolean("aperto")) Pastiglia(stringResource(R.string.browser_aperto), Color(0xFF8A9199))
                        }
                    }
                }
                HorizontalDivider()
            }
        }
    }
    if (chiedi) {
        val nomi = sceltiOra.take(8).joinToString("\n") { "• " + it.optString("browser") + " · " + it.optString("profilo") } +
            if (sceltiOra.size > 8) "\n…" else ""
        Conferma(stringResource(R.string.pulisci_cache_domanda, peso(sceltiOra.sumOf { it.optLong("cache") }), nomi), stringResource(R.string.pulisci_cache)) { si ->
            chiedi = false
            if (si) {
                val ids = org.json.JSONArray(sceltiOra.map { it.getString("id") })
                scope.nucleo({ errore = it }) {
                    val id = s.pc.cmd("pulisci_cache_browser", "id" to s.id, "profili" to ids).getInt("id")
                    scope.launch { pila.sostituisci(Schermo.Attesa(s.pc, id, Dopo.PuliziaBrowser)) }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- giochi del PC -------------------------------------------------------------------------------

/** Ricerca e filtro dei giochi: restano rileggendo l'elenco. */
private object FiltroGiochi {
    var cerca by mutableStateOf("")
    var soloCompressi by mutableStateOf(false)
}

/** Una compressione partita dal telefono dura decine di minuti: da qui si torna a guardarla e a fermarla. */
@Composable
private fun LavoroSuiGiochi(pila: Pila, pc: SuPc, apri: () -> Unit = {}) {
    var lavoro by remember { mutableStateOf<JSONObject?>(null) }
    val vita = LocalLifecycleOwner.current
    LaunchedEffect(pc.id, vita) {
        // solo con l'app davanti, e sempre piu' di rado se il PC non risponde
        vita.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var pausa = 5000L
            while (isActive) {
                val r = withContext(Dispatchers.IO) { runCatching { pc.cmd("lavori").getJSONArray("lavori").oggetti() } }
                r.onSuccess { v -> lavoro = v.firstOrNull { it.optString("genere") == "compressione" && it.optString("fase") == "in_corso" } }
                pausa = if (r.isSuccess) 5000L else minOf(pausa * 2, 60_000L)
                delay(pausa)
            }
        }
    }
    lavoro?.let { v ->
        Riga(stringResource(R.string.gioco_in_corso), v.optString("cartella"), {
            apri()
            pila.vai(Schermo.Attesa(pc, v.getInt("id"), Dopo.Gioco))
        })
        HorizontalDivider()
    }
}

/** Cosa si sta per chiedere al PC di un gioco. */
private enum class SulGioco { Comprimi, Togli, Tieni, Disinstalla }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Giochi(pila: Pila, s: Schermo.Giochi) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    val voci = remember { mutableStateListOf<JSONObject>() }
    var totale by remember { mutableIntStateOf(-1) }
    /** l'elenco non e' arrivato (tutto): non si dice che di giochi non ce ne sono */
    var fallito by remember { mutableStateOf(false) }
    var chiedi by remember { mutableStateOf<Pair<JSONObject, SulGioco>?>(null) }
    val tenuti = remember { mutableStateListOf<String>() }
    /** quelli per cui il PC non ha ancora risposto */
    val inAttesa = remember { mutableStateListOf<String>() }
    fun leggi(analizza: Boolean, sostituisci: Boolean) {
        scope.nucleo({ errore = it; if (totale < 0) fallito = true }) {
            val id = s.pc.cmd("avvia_giochi", "analizza" to analizza).getInt("id")
            scope.launch {
                val attesa = Schermo.Attesa(s.pc, id, Dopo.Giochi)
                if (sostituisci) pila.sostituisci(attesa) else pila.vai(attesa)
            }
        }
    }
    LaunchedEffect(s.id) {
        if (s.rileggi) {
            s.rileggi = false
            leggi(analizza = false, sostituisci = true)
            return@LaunchedEffect
        }
        scope.nucleo({ errore = it; fallito = true }) {
            var da = 0
            while (true) {
                val r = s.pc.cmd("giochi", "id" to s.id, "da" to da)
                val nuove = r.getJSONArray("voci").oggetti()
                val tot = r.getInt("totale")
                scope.launch {
                    voci.addAll(nuove)
                    tenuti.addAll(nuove.filter { it.optBoolean("tenuto") }.map { it.getString("id") })
                    totale = tot
                }
                da += nuove.size
                if (nuove.isEmpty() || da >= tot) break
            }
        }
    }
    fun lavoro(azione: String, vararg campi: Pair<String, Any>) {
        scope.nucleo({ errore = it }) {
            val id = s.pc.cmd(azione, "id" to s.id, *campi).getInt("id")
            scope.launch {
                s.rileggi = true
                pila.vai(Schermo.Attesa(s.pc, id, Dopo.Gioco))
            }
        }
    }
    fun tieni(gioco: String, si: Boolean) {
        inAttesa.add(gioco)
        scope.nucleo({ errore = it; inAttesa.remove(gioco) }) {
            s.pc.cmd("tieni_gioco", "id" to s.id, "gioco" to gioco, "tieni" to si)
            scope.launch {
                inAttesa.remove(gioco)
                tenuti.removeAll { it == gioco }
                if (si) tenuti.add(gioco)
            }
        }
    }
    val cerca = FiltroGiochi.cerca
    val mostrati = voci
        .filter { !FiltroGiochi.soloCompressi || it.optLong("liberati") > 0 }
        .filter { cerca.isBlank() || it.optString("nome").contains(cerca, ignoreCase = true) || it.optString("negozio").contains(cerca, ignoreCase = true) }
    Pagina(stringResource(R.string.giochi), pila, azioni = {
        TextButton(onClick = { leggi(analizza = false, sostituisci = true) }) { Text(stringResource(R.string.rileggi)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            item { LavoroSuiGiochi(pila, s.pc) { s.rileggi = true } }
            item {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = cerca,
                        onValueChange = { FiltroGiochi.cerca = it },
                        label = { Text(stringResource(R.string.cerca)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (voci.any { it.optBoolean("comprimibile") }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Switch(checked = FiltroGiochi.soloCompressi, onCheckedChange = { FiltroGiochi.soloCompressi = it })
                            Text(stringResource(R.string.solo_compressi), Modifier.padding(start = 8.dp))
                        }
                        Button(onClick = { leggi(analizza = true, sostituisci = true) }) { Text(stringResource(R.string.analizza_compressione)) }
                    }
                    if (fallito) {
                        Text(stringResource(R.string.giochi_non_letti))
                        Button(onClick = { leggi(analizza = false, sostituisci = true) }) { Text(stringResource(R.string.rileggi)) }
                    } else if (totale >= 0) {
                        Text(
                            stringResource(R.string.giochi_conto, totale, peso(voci.sumOf { it.optLong("liberati") })),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            if (totale < 0 && !fallito) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (totale >= 0 && !fallito && mostrati.isEmpty()) item { Text(stringResource(R.string.nessun_gioco), Modifier.padding(16.dp)) }
            items(mostrati) { v ->
                val id = v.getString("id")
                val liberati = v.optLong("liberati")
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        v.optString("nome"),
                        fontWeight = FontWeight.Medium,
                        color = if (liberati > 0) Verde else Color.Unspecified,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        val byte = v.optLong("byte")
                        val quanto = if (byte > 0) " · " + peso(byte) else ""
                        Text(v.optString("negozio") + quanto, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (liberati > 0) Pastiglia(stringResource(R.string.compresso_a, peso(maxOf(0L, byte - liberati))), Verde)
                        if (v.optBoolean("conviene")) Pastiglia(stringResource(R.string.si_libera, peso(v.optLong("risparmio"))), Arancio)
                        else if (liberati <= 0 && !v.isNull("risparmio")) Pastiglia(stringResource(R.string.non_conviene), Color(0xFF8A9199))
                    }
                    if (!v.isNull("no")) Text(v.optString("no"), style = MaterialTheme.typography.bodySmall)
                    if (v.optBoolean("comprimibile")) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            // se si sa che non si puo' comprimere si puo' solo smettere
                            val attivo = id !in inAttesa && (id in tenuti || v.isNull("no"))
                            Switch(checked = id in tenuti, enabled = attivo, onCheckedChange = { if (it) chiedi = v to SulGioco.Tieni else tieni(id, false) })
                            Text(stringResource(R.string.tieni_compresso), Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    FlowRow {
                        if (v.optBoolean("comprimibile")) {
                            // anche col motivo del no: puo' essere passato (il gioco era aperto), e se no il PC lo ridice
                            TextButton(onClick = { chiedi = v to SulGioco.Comprimi }) { Text(stringResource(R.string.comprimi)) }
                            if (liberati > 0) TextButton(onClick = { chiedi = v to SulGioco.Togli }) { Text(stringResource(R.string.togli_compressione)) }
                        }
                        if (v.optBoolean("disinstallabile")) {
                            TextButton(onClick = { chiedi = v to SulGioco.Disinstalla }) { Text(stringResource(R.string.disinstalla), color = Rosso) }
                        }
                    }
                }
                HorizontalDivider()
            }
        }
    }
    chiedi?.let { (v, cosa) ->
        val nome = v.optString("nome")
        val id = v.getString("id")
        val cheat = (0 until (v.optJSONArray("anticheat")?.length() ?: 0)).joinToString(", ") { v.getJSONArray("anticheat").getString(it) }
        val avvisi = buildList {
            if (v.optBoolean("non_si_sa")) add(stringResource(R.string.gioco_non_si_sa, v.optString("negozio")))
            add(if (cheat.isEmpty()) stringResource(R.string.gioco_forse_anticheat) else stringResource(R.string.gioco_anticheat, cheat))
        }.joinToString("\n\n")
        val (testo, si) = when (cosa) {
            SulGioco.Comprimi -> stringResource(R.string.comprimi_domanda, nome) + "\n\n" + avvisi to stringResource(R.string.comprimi)
            SulGioco.Tieni -> stringResource(R.string.tieni_domanda, nome) + "\n\n" + avvisi to stringResource(R.string.tieni_si)
            SulGioco.Togli -> stringResource(R.string.togli_compressione_domanda, nome) to stringResource(R.string.togli_compressione)
            SulGioco.Disinstalla ->
                stringResource(
                    when {
                        v.optBoolean("subito") -> R.string.gioco_via_subito
                        v.optBoolean("da_windows") -> R.string.gioco_via_windows
                        else -> R.string.gioco_via
                    },
                    nome,
                ) to stringResource(R.string.disinstalla)
        }
        Conferma(testo, si) { fallo ->
            chiedi = null
            if (fallo) when (cosa) {
                SulGioco.Comprimi -> lavoro("comprimi_gioco", "gioco" to id, "togli" to false)
                SulGioco.Togli -> lavoro("comprimi_gioco", "gioco" to id, "togli" to true)
                SulGioco.Tieni -> tieni(id, true)
                SulGioco.Disinstalla -> lavoro("disinstalla_gioco", "gioco" to id)
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- sincronizza ---------------------------------------------------------------------------------

@Composable
private fun Sincronizza(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var coppie by remember { mutableStateOf<List<JSONObject>?>(null) }
    LaunchedEffect(pc) {
        scope.nucleo({ errore = it; coppie = emptyList() }) { coppie = pc.cmd("sincronizzazioni").getJSONArray("coppie").oggetti() }
    }
    Pagina(stringResource(R.string.sincronizza), pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = coppie
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessuna_coppia), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { c ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(c.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(
                        c.optString("origine") + " → " + c.optString("destinazione"),
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    val specchio = c.optString("modo") == "specchio"
                    Text(
                        stringResource(if (specchio) R.string.modo_specchio else R.string.modo_copia),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (specchio) Arancio else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    TextButton(onClick = {
                        scope.lavoro(pila, pc, Dopo.Confronto, { errore = it }) { pc.cmd("avvia_confronto", "coppia" to c.getString("id")) }
                    }) { Text(stringResource(R.string.confronta)) }
                }
                HorizontalDivider()
            }
        }
    }
    Messaggio(errore) { errore = null }
}

@Composable
private fun Confronto(pila: Pila, s: Schermo.Confronto) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var r by remember { mutableStateOf<JSONObject?>(null) }
    var chiedi by remember { mutableStateOf(false) }
    LaunchedEffect(s.id) {
        scope.nucleo({ errore = it }) { r = s.pc.cmd("confronto", "id" to s.id) }
    }
    val x = r
    val nuovi = x?.optInt("nuovi") ?: 0
    val cambiati = x?.optInt("cambiati") ?: 0
    val soloDest = x?.optInt("solo_destinazione") ?: 0
    val specchio = x?.optString("modo") == "specchio"
    // in Copia i file in piu' restano: c'e' qualcosa da fare solo se si copia o (in Specchio) si toglie
    val daFare = nuovi + cambiati > 0 || (specchio && soloDest > 0 && x?.optBoolean("incompleto") != true)
    Pagina(stringResource(R.string.confronto), pila, azioni = {
        TextButton(enabled = x != null && daFare, onClick = { chiedi = true }) { Text(stringResource(R.string.sincronizza)) }
    }) { p ->
        LazyColumn(contentPadding = p) {
            if (x == null) {
                item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
                return@LazyColumn
            }
            item {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(x.optString("coppia"), style = MaterialTheme.typography.titleMedium)
                    Text(
                        stringResource(if (specchio) R.string.modo_specchio else R.string.modo_copia),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (specchio) Arancio else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Riga(stringResource(R.string.cat_nuovi)) { Pastiglia("$nuovi", if (nuovi > 0) Verde else Color(0xFF8A9199)) }
                Riga(stringResource(R.string.cat_cambiati)) { Pastiglia("$cambiati", if (cambiati > 0) Verde else Color(0xFF8A9199)) }
                Riga(stringResource(R.string.cat_uguali)) { Pastiglia("${x.optInt("uguali")}", Color(0xFF8A9199)) }
                Riga(stringResource(R.string.cat_solo_destinazione)) {
                    Pastiglia("$soloDest", if (specchio && soloDest > 0) Arancio else Color(0xFF8A9199))
                }
                val conflitti = x.optInt("conflitti")
                Riga(stringResource(R.string.cat_conflitti)) { Pastiglia("$conflitti", if (conflitti > 0) Rosso else Color(0xFF8A9199)) }
                HorizontalDivider()
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(stringResource(R.string.da_copiare, peso(x.optLong("byte"))))
                    if (x.optInt("saltati") > 0) {
                        Text(stringResource(R.string.saltati_n, x.optInt("saltati")), style = MaterialTheme.typography.bodySmall)
                    }
                    if (x.optBoolean("incompleto")) Text(stringResource(R.string.confronto_incompleto), color = Arancio)
                    if (!daFare) Text(stringResource(R.string.gia_uguali), color = Verde)
                }
            }
            val esempi = x.optJSONArray("esempi")?.oggetti() ?: emptyList()
            if (esempi.isNotEmpty()) item { Titoletto(stringResource(R.string.alcuni_file)) }
            items(esempi) { e ->
                val (testo, colore) = when (e.optString("categoria")) {
                    "nuovo" -> R.string.cat_nuovi to Verde
                    "cambiato" -> R.string.cat_cambiati to Verde
                    "solo_destinazione" -> R.string.cat_solo_destinazione to (if (specchio) Arancio else Color(0xFF8A9199))
                    else -> R.string.cat_conflitti to Rosso
                }
                Riga(e.optString("nome")) { Pastiglia(stringResource(testo), colore) }
            }
        }
    }
    if (chiedi && x != null) {
        var domanda = stringResource(R.string.sincronizza_domanda, x.optString("coppia"), nuovi, cambiati, peso(x.optLong("byte")), x.optInt("conflitti"))
        if (specchio && soloDest > 0 && !x.optBoolean("incompleto")) domanda += "\n\n" + stringResource(R.string.specchio_domanda, soloDest)
        Conferma(domanda, stringResource(R.string.sincronizza)) { si ->
            chiedi = false
            if (si) {
                scope.nucleo({ errore = it }) {
                    val id = s.pc.cmd("avvia_sincronizzazione", "id_confronto" to s.id).getInt("id")
                    scope.launch { pila.sostituisci(Schermo.Attesa(s.pc, id, Dopo.Sincronizzazione)) }
                }
            }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- backup --------------------------------------------------------------------------------------

private fun coloreSemaforo(s: String): Color = when (s) {
    "verde" -> Verde
    "arancio" -> Arancio
    "rosso" -> Rosso
    else -> Color(0xFF8A9199)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Backup(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var processi by remember { mutableStateOf<List<JSONObject>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    var daeseguire by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; processi = emptyList() }) { processi = pc.cmd("backup").getJSONArray("processi").oggetti() }
    }
    // tornando dall'attesa di un giro si rilegge lo stato
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Backup) giro++ }
    Pagina(stringResource(R.string.backup), pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = processi
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessun_backup), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val colore = coloreSemaforo(x.optString("semaforo"))
                Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                    Row(Modifier.height(IntrinsicSize.Min)) {
                        Box(Modifier.width(6.dp).fillMaxHeight().background(colore))
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(x.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Pastiglia(x.optString("giudizio"), colore)
                                Pastiglia(stringResource(R.string.versioni_n, x.optInt("versioni")), Color(0xFF8A9199))
                                if (!x.isNull("ore")) {
                                    val ore = x.optLong("ore")
                                    val testo = if (ore >= 48) stringResource(R.string.giorni_fa, (ore / 24).toInt()) else stringResource(R.string.ore_fa, ore.toInt())
                                    Pastiglia(testo, colore)
                                }
                            }
                            val ultimo = x.optString("ultimo")
                            if (ultimo.isNotEmpty()) {
                                Text(ultimo, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            TextButton(onClick = { daeseguire = x }) { Text(stringResource(R.string.esegui_ora)) }
                        }
                    }
                }
            }
            item {
                Text(stringResource(R.string.backup_nota), Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    daeseguire?.let { x ->
        Conferma(stringResource(R.string.backup_domanda, x.optString("nome")), stringResource(R.string.esegui_ora)) { si ->
            daeseguire = null
            if (si) scope.lavoro(pila, pc, Dopo.Backup, { errore = it }) { pc.cmd("avvia_backup", "processo" to x.getString("id")) }
        }
    }
    Messaggio(errore) { errore = null }
}

/** I profili Spotify collegati sul PC: stato e copia subito. Collegare, pianificare e importare solo dal PC. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Spotify(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var profili by remember { mutableStateOf<List<JSONObject>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    var dacopiare by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; profili = emptyList() }) { profili = pc.cmd("spotify").getJSONArray("profili").oggetti() }
    }
    // tornando dall'attesa di una copia si rilegge lo stato
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Spotify) giro++ }
    Pagina(stringResource(R.string.spotify), pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = profili
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.nessun_profilo_spotify), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val colore = if (x.optBoolean("guarda")) coloreSemaforo("arancio") else if (x.isNull("ore")) coloreSemaforo("non_si_sa") else coloreSemaforo("verde")
                Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                    Row(Modifier.height(IntrinsicSize.Min)) {
                        Box(Modifier.width(6.dp).fillMaxHeight().background(colore))
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(x.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            if (!x.isNull("ore")) {
                                val ore = x.optLong("ore")
                                val testo = if (ore >= 48) stringResource(R.string.giorni_fa, (ore / 24).toInt()) else stringResource(R.string.ore_fa, ore.toInt())
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) { Pastiglia(testo, colore) }
                            }
                            Text(x.optString("stato"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            TextButton(onClick = { dacopiare = x }) { Text(stringResource(R.string.copia_ora)) }
                        }
                    }
                }
            }
            item {
                Text(stringResource(R.string.spotify_nota), Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    dacopiare?.let { x ->
        Conferma(stringResource(R.string.spotify_domanda, x.optString("nome")), stringResource(R.string.copia_ora)) { si ->
            dacopiare = null
            if (si) scope.lavoro(pila, pc, Dopo.Spotify, { errore = it }) { pc.cmd("avvia_spotify", "profilo" to x.getString("id")) }
        }
    }
    Messaggio(errore) { errore = null }
}

/** Le piattaforme del gruppo Export: la chiave e' quella del PC, il nome e' il marchio (non si traduce). */
private val PIATTAFORME = listOf(
    "spotify" to "Spotify", "jellyfin" to "Jellyfin", "emby" to "Emby", "plex" to "Plex", "trakt" to "Trakt",
    "tidal" to "Tidal", "youtube" to "YouTube", "deezer" to "Deezer", "ytmusic" to "YouTube Music", "tidalapp" to "Tidal Link", "posta" to "E-mail",
)

/** Le piattaforme dell'Export: quelle collegate sul PC si aprono, le altre sono grigie e non si toccano. */
@Composable
private fun Esporta(pila: Pila, pc: SuPc) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var profili by remember { mutableStateOf<Int?>(null) }
    var account by remember { mutableStateOf<List<JSONObject>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    LaunchedEffect(giro) {
        scope.nucleo({ profili = 0 }) { profili = pc.cmd("spotify").getJSONArray("profili").length() }
        scope.nucleo({ errore = it; account = emptyList() }) { account = pc.cmd("servizi").getJSONArray("account").oggetti() }
    }
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Esporta) giro++ }
    Pagina(stringResource(R.string.export_titolo), pila) { p ->
        LazyColumn(contentPadding = p) {
            items(PIATTAFORME) { (chiave, nome) ->
                val quanti = if (chiave == "spotify") profili ?: 0 else account.orEmpty().count { it.optString("servizio") == chiave }
                val collegato = quanti > 0
                Riga(
                    nome,
                    if (collegato) stringResource(R.string.export_collegati, quanti) else stringResource(R.string.export_non_collegato),
                    { pila.vai(if (chiave == "spotify") Schermo.Spotify(pc) else Schermo.Servizio(pc, chiave, nome)) },
                    grigia = !collegato,
                )
                HorizontalDivider()
            }
            item { Text(stringResource(R.string.export_nota), Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall) }
        }
    }
    Messaggio(errore) { errore = null }
}

/** Gli account collegati di una piattaforma: stato e copia subito. Collegare e pianificare solo dal PC. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Servizio(pila: Pila, pc: SuPc, chiave: String, nome: String) {
    val scope = rememberCoroutineScope()
    var errore by remember { mutableStateOf<String?>(null) }
    var account by remember { mutableStateOf<List<JSONObject>?>(null) }
    var giro by remember { mutableIntStateOf(0) }
    var dacopiare by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(giro) {
        scope.nucleo({ errore = it; account = emptyList() }) {
            account = pc.cmd("servizi").getJSONArray("account").oggetti().filter { it.optString("servizio") == chiave }
        }
    }
    LaunchedEffect(pila.schermi.size) { if (pila.cima is Schermo.Servizio) giro++ }
    Pagina(nome, pila) { p ->
        LazyColumn(contentPadding = p) {
            val v = account
            if (v == null) item { BarraNeon(null, Modifier.fillMaxWidth().padding(16.dp)) }
            if (v != null && v.isEmpty()) item { Text(stringResource(R.string.export_non_collegato), Modifier.padding(16.dp)) }
            items(v ?: emptyList()) { x ->
                val colore = if (x.optBoolean("guarda")) coloreSemaforo("arancio") else if (x.isNull("ore")) coloreSemaforo("non_si_sa") else coloreSemaforo("verde")
                Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                    Row(Modifier.height(IntrinsicSize.Min)) {
                        Box(Modifier.width(6.dp).fillMaxHeight().background(colore))
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(x.optString("nome"), fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            if (!x.isNull("ore")) {
                                val ore = x.optLong("ore")
                                val testo = if (ore >= 48) stringResource(R.string.giorni_fa, (ore / 24).toInt()) else stringResource(R.string.ore_fa, ore.toInt())
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) { Pastiglia(testo, colore) }
                            }
                            Text(x.optString("stato"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            TextButton(onClick = { dacopiare = x }) { Text(stringResource(R.string.copia_ora)) }
                        }
                    }
                }
            }
            item { Text(stringResource(R.string.export_nota), Modifier.padding(16.dp), style = MaterialTheme.typography.bodySmall) }
        }
    }
    dacopiare?.let { x ->
        Conferma(stringResource(R.string.spotify_domanda, x.optString("nome")), stringResource(R.string.copia_ora)) { si ->
            dacopiare = null
            if (si) scope.lavoro(pila, pc, Dopo.Servizio, { errore = it }) { pc.cmd("avvia_servizio", "account" to x.getString("id")) }
        }
    }
    Messaggio(errore) { errore = null }
}

// --- barra di avanzamento al neon ----------------------------------------------------------------

private val NeonCiano = Color(0xFF22E6F2)
private val NeonViola = Color(0xFFB44CFF)
private val NeonRosa = Color(0xFFFF3DAE)

/**
 * Barra al neon che scorre davvero. `quota` null = lavoro senza fine nota: tre lampi che corrono
 * da sinistra a destra senza fermarsi. Con una quota la parte piena e' un gradiente che brilla,
 * con un riflesso che la attraversa di continuo, cosi' si vede che il lavoro e' vivo anche se il numero
 * non cambia per qualche secondo. L'alone e' disegnato a strati (niente sfocature costose).
 */
@Composable
private fun BarraNeon(quota: Float?, modifier: Modifier = Modifier) {
    // L'orologio dei frame, non le animazioni di Compose: se sul telefono le animazioni di sistema
    // sono spente (risparmio energia, scala a zero) queste si congelano e la barra resta vuota.
    var fase by remember { mutableStateOf(0f) }
    var alone by remember { mutableStateOf(1f) }
    LaunchedEffect(Unit) {
        val inizio = withFrameNanos { it }
        while (true) {
            val t = (withFrameNanos { it } - inizio) / 1_000_000f
            fase = (t % 1400f) / 1400f
            val x = (t % 1800f) / 1800f
            alone = 0.55f + 0.45f * (0.5f - 0.5f * kotlin.math.cos(2.0 * Math.PI * x).toFloat())
        }
    }
    // la parte piena segue la quota con una salita morbida fatta a mano (stessa ragione)
    var piena by remember { mutableStateOf<Float?>(null) }
    LaunchedEffect(quota) {
        if (quota == null) { piena = null; return@LaunchedEffect }
        val m = quota.coerceIn(0f, 1f)
        val da = piena ?: 0f
        val inizio = withFrameNanos { it }
        while (true) {
            val k = ((withFrameNanos { it } - inizio) / 1_000_000f / 400f).coerceAtMost(1f)
            piena = da + (m - da) * k
            if (k >= 1f) break
        }
    }
    androidx.compose.foundation.Canvas(modifier.height(20.dp)) {
        val alt = 8.dp.toPx()
        val y = (size.height - alt) / 2f
        val r = androidx.compose.ui.geometry.CornerRadius(alt / 2f)
        // pista scura con un filo di luce
        drawRoundRect(Color(0xFF0B0F14), androidx.compose.ui.geometry.Offset(0f, y), androidx.compose.ui.geometry.Size(size.width, alt), r)
        drawRoundRect(
            Color.White.copy(alpha = 0.08f), androidx.compose.ui.geometry.Offset(0f, y), androidx.compose.ui.geometry.Size(size.width, alt), r,
            style = androidx.compose.ui.graphics.drawscope.Stroke(1.dp.toPx()),
        )
        fun tratto(x0: Float, x1: Float, colori: List<Color>) {
            val a = x0.coerceIn(0f, size.width)
            val b = x1.coerceIn(0f, size.width)
            if (b - a < 1f) return
            // alone: tre strati sempre piu' larghi e piu' tenui sotto la barra
            for ((i, extra) in listOf(10.dp.toPx(), 6.dp.toPx(), 3.dp.toPx()).withIndex()) {
                val tenue = (0.10f + 0.07f * i) * alone
                drawRoundRect(
                    Brush.horizontalGradient(colori.map { it.copy(alpha = tenue) }, a, b),
                    androidx.compose.ui.geometry.Offset(a, y - extra / 2f),
                    androidx.compose.ui.geometry.Size(b - a, alt + extra),
                    androidx.compose.ui.geometry.CornerRadius((alt + extra) / 2f),
                )
            }
            drawRoundRect(Brush.horizontalGradient(colori, a, b), androidx.compose.ui.geometry.Offset(a, y), androidx.compose.ui.geometry.Size(b - a, alt), r)
            // nucleo bianco: il tubo neon acceso
            drawRoundRect(
                Color.White.copy(alpha = 0.55f), androidx.compose.ui.geometry.Offset(a + alt / 2f, y + alt * 0.3f),
                androidx.compose.ui.geometry.Size((b - a - alt).coerceAtLeast(0f), alt * 0.18f), androidx.compose.ui.geometry.CornerRadius(alt * 0.09f),
            )
        }
        val pienaOra = piena
        if (pienaOra == null) {
            // tre lampi che scorrono, sfasati, e rientrano da sinistra senza salti
            val lungo = size.width * 0.28f
            for (n in 0 until 3) {
                val f = (fase + n / 3f) % 1f
                val x = -lungo + f * (size.width + lungo)
                tratto(x, x + lungo, listOf(NeonCiano.copy(alpha = 0f), NeonCiano, NeonViola, NeonRosa.copy(alpha = 0f)))
            }
        } else {
            val fine = size.width * pienaOra
            tratto(0f, fine, listOf(NeonCiano, NeonViola, NeonRosa))
            if (fine > 8.dp.toPx()) {
                // riflesso che attraversa la parte piena, ripetuto
                val largo = 36.dp.toPx()
                val x = -largo + fase * (fine + largo)
                val a = x.coerceIn(0f, fine)
                val b = (x + largo).coerceIn(0f, fine)
                if (b - a > 1f) {
                    drawRect(
                        Brush.horizontalGradient(listOf(Color.White.copy(alpha = 0f), Color.White.copy(alpha = 0.65f), Color.White.copy(alpha = 0f)), x, x + largo),
                        androidx.compose.ui.geometry.Offset(a, y), androidx.compose.ui.geometry.Size(b - a, alt),
                    )
                }
                // punta accesa
                drawCircle(Color.White.copy(alpha = 0.9f * alone), alt * 0.55f, androidx.compose.ui.geometry.Offset(fine - alt / 2f, y + alt / 2f))
            }
        }
    }
}
