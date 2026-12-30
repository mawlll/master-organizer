// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.graphics.BitmapFactory
import android.os.SystemClock
import android.util.Base64
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.util.Locale

// Il negozio e la build della partita: solo da guardare. Il telefono non manda niente al gioco.

/** Id di oggetti e icone: entrano nei nomi dei file, quindi solo questi caratteri. */
private val ID = Regex("[a-z0-9_]{1,64}")

/** Dopo quanto si richiede al PC un'icona che non ha dato. */
private const val RITENTA_ICONA_MS = 60_000L

/** Il catalogo di un gioco, come lo si e' avuto dal PC. */
internal class Catalogo(val gioco: String) {
    var oggetti by mutableStateOf(emptyList<JSONObject>())
    var categorie by mutableStateOf(emptyList<JSONObject>())
    var avviso by mutableStateOf("")

    /** «» = si sta chiedendo, «dati», «manca», «rete», «nessuno», «errore», «vecchio» */
    var stato by mutableStateOf("")
    var guasto by mutableStateOf("")
    var versione by mutableStateOf("")
    var inCorso = false
}

internal class Negozio(private val pc: SuPc, private val cache: File, private val filo: CoroutineScope) {
    private val cataloghi = HashMap<String, Catalogo>()

    /** le icone gia' lette, per «gioco/versione/id» */
    private val viste = mutableStateMapOf<String, ImageBitmap>()

    /** quelle che il PC non ha dato, e quando: adesso non c'e', non per sempre */
    private val mancate = HashMap<String, Long>()

    /** quanti stanno mostrando ciascuna: la stessa icona puo' stare in griglia e nel dettaglio */
    private val quanti = HashMap<String, Int>()

    /** quelle che servono adesso (le sta mostrando qualcuno) */
    private val volute = LinkedHashMap<String, Pair<Catalogo, String>>()
    private val sveglia = Channel<Unit>(Channel.CONFLATED)

    var build by mutableStateOf<JSONObject?>(null)
        private set
    var guastoBuild by mutableStateOf<String?>(null)
        private set

    fun catalogo(gioco: String): Catalogo = cataloghi.getOrPut(gioco) { Catalogo(gioco) }

    /**
     * Chiede il catalogo a pagine; se c'e' gia' non lo richiede. Gira col filo di tutta la pagina del gioco: passando dal
     * negozio alla build non si interrompe.
     */
    fun carica(gioco: String, diNuovo: Boolean = false) {
        val c = catalogo(gioco)
        if (c.inCorso || (c.stato == "dati" && !diNuovo)) return
        c.inCorso = true
        // richiedendolo, quello che c'e' resta in vista
        if (c.stato != "dati") c.stato = ""
        filo.launch { scarica(c) }
    }

    private suspend fun scarica(c: Catalogo) {
        val gioco = c.gioco
        try {
            var tutti = emptyList<JSONObject>()
            var versione = ""
            var daCapo = 0
            while (true) {
                val r = withContext(Dispatchers.IO) {
                    pc.negozio("negozio", "gioco" to gioco, "lingua" to Locale.getDefault().toLanguageTag(), "da" to tutti.size)
                }
                val stato = r.optString("stato")
                if (stato != "dati") {
                    c.stato = stato.ifEmpty { "manca" }
                    return
                }
                val v = r.optString("versione")
                if (tutti.isNotEmpty() && v != versione) {
                    // il gioco si e' aggiornato fra una pagina e l'altra: si ricomincia
                    tutti = emptyList()
                    if (daCapo++ < 2) continue
                    c.stato = "manca"
                    return
                }
                if (tutti.isEmpty()) {
                    versione = v
                    c.categorie = r.optJSONArray("categorie")?.oggetti().orEmpty()
                    c.avviso = r.optString("avviso")
                    pulisci(gioco, v)
                }
                val pagina = r.optJSONArray("oggetti")?.oggetti().orEmpty()
                tutti = tutti + pagina
                if (pagina.isEmpty() || tutti.size >= r.optInt("totale") || tutti.size >= 2000) break
            }
            c.versione = versione
            c.oggetti = tutti
            c.stato = "dati"
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            val codice = (e as? Problema)?.codice
            c.guasto = e.message.orEmpty()
            c.stato = if (codice == "comando_sconosciuto" || codice == "non_disponibile") "vecchio" else "errore"
        } finally {
            c.inCorso = false
            if (c.stato == "") c.stato = "errore"
        }
    }

    /** Un insieme di sole icone (abilita' di League): vale per la versione del catalogo `di`. */
    fun risorsa(gioco: String, di: Catalogo): Catalogo {
        val c = catalogo(gioco)
        val v = di.versione
        if (v.isNotEmpty() && c.versione != v) {
            c.versione = v
            pulisci(gioco, v)
        }
        return c
    }

    /** Immagini che non dipendono da una versione (copertine e obiettivi di Steam). */
    fun fisso(gioco: String): Catalogo = catalogo(gioco).also { if (it.versione.isEmpty()) it.versione = "1" }

    var buildLol by mutableStateOf<JSONObject?>(null)
        private set
    var guastoBuildLol by mutableStateOf<String?>(null)
        private set

    suspend fun caricaBuildLol(campione: String) {
        if (buildLol?.optString("campione") != campione) buildLol = null
        guastoBuildLol = null
        try {
            buildLol = withContext(Dispatchers.IO) { pc.negozio("build_campione", "campione" to campione, "lingua" to Locale.getDefault().toLanguageTag()) }
                .put("campione", campione)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            guastoBuildLol = e.message.orEmpty()
        }
    }

    suspend fun caricaBuild(eroe: String) {
        if (build?.optString("eroe") != eroe) build = null
        guastoBuild = null
        try {
            build = withContext(Dispatchers.IO) { pc.negozio("build", "eroe" to eroe, "lingua" to Locale.getDefault().toLanguageTag()) }
                // un PC che risponde «manca» puo' non dire l'eroe: lo si segna qui
                .put("eroe", eroe)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            guastoBuild = e.message.orEmpty()
        }
    }

    private fun chiave(c: Catalogo, id: String) = "${c.gioco}/${c.versione}/$id"

    private fun cartella(gioco: String, versione: String) =
        File(cache, "negozio/$gioco/v" + versione.filter { it.isLetterOrDigit() || it == '.' || it == '-' || it == '_' }.take(40))

    /** Le icone di una versione di prima non servono piu'. */
    private fun pulisci(gioco: String, versione: String) {
        val buona = cartella(gioco, versione)
        File(cache, "negozio/$gioco").listFiles()?.filter { it.name != buona.name }?.forEach { it.deleteRecursively() }
    }

    fun icona(c: Catalogo, id: String): ImageBitmap? = viste[chiave(c, id)]

    /** Qualcuno mostra questa icona; quello che torna va reso a [nonServe] quando non la mostra piu'. */
    fun serve(c: Catalogo, id: String): String? {
        if (!ID.matches(id) || c.versione.isEmpty()) return null
        val k = chiave(c, id)
        quanti[k] = (quanti[k] ?: 0) + 1
        val daPoco = mancate[k]?.let { SystemClock.elapsedRealtime() - it < RITENTA_ICONA_MS } == true
        if (!viste.containsKey(k) && !daPoco) {
            volute[k] = c to id
            sveglia.trySend(Unit)
        }
        return k
    }

    fun nonServe(k: String?) {
        if (k == null) return
        val restano = (quanti[k] ?: 1) - 1
        if (restano > 0) {
            quanti[k] = restano
        } else {
            quanti.remove(k)
            volute.remove(k)
        }
    }

    /** Legge le icone che servono, prima da quelle gia' scaricate e poi dal PC, al massimo 24 per volta. */
    suspend fun icone() {
        var falliti = 0
        for (s in sveglia) {
            // un attimo: si raccolgono tutte quelle comparse insieme
            delay(50)
            while (volute.isNotEmpty()) {
                val c = volute.values.first().first
                val lotto = volute.values.filter { it.first === c }.take(24).map { it.second }
                val dove = cartella(c.gioco, c.versione)
                val salvate = withContext(Dispatchers.IO) {
                    lotto.mapNotNull { id -> File(dove, "$id.png").takeIf { it.isFile }?.let { f -> disegno(f.readBytes())?.let { id to it } } }
                }
                for ((id, b) in salvate) segna(c, id, b)
                val mancanti = lotto - salvate.map { it.first }.toSet()
                if (mancanti.isEmpty()) continue
                try {
                    val arrivate = withContext(Dispatchers.IO) {
                        val r = pc.negozio("negozio_icone", "gioco" to c.gioco, "ids" to org.json.JSONArray(mancanti))
                        r.optJSONArray("icone")?.oggetti().orEmpty().mapNotNull { i ->
                            val id = i.optString("id")
                            if (id !in mancanti) return@mapNotNull null
                            val png = runCatching { Base64.decode(i.optString("png"), Base64.DEFAULT) }.getOrDefault(ByteArray(0))
                            val b = disegno(png)
                            if (b != null) runCatching {
                                dove.mkdirs()
                                File(dove, "$id.png").writeBytes(png)
                            }
                            id to b
                        }
                    }
                    for ((id, b) in arrivate) segna(c, id, b)
                    // il PC non ne ha data nessuna: non si insiste
                    if (arrivate.isEmpty()) mancanti.forEach { segna(c, it, null) }
                    falliti = 0
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (++falliti >= 3) {
                        volute.clear()
                        falliti = 0
                    } else {
                        delay(3_000)
                    }
                }
            }
        }
    }

    private fun segna(c: Catalogo, id: String, b: ImageBitmap?) {
        val k = chiave(c, id)
        if (b != null) viste[k] = b else mancate[k] = SystemClock.elapsedRealtime()
        volute.remove(k)
    }

    private fun disegno(png: ByteArray): ImageBitmap? =
        if (png.isEmpty()) null else BitmapFactory.decodeByteArray(png, 0, png.size)?.asImageBitmap()
}

// --- le pagine ----------------------------------------------------------------------------------

private val CATEGORIE = mapOf(
    "start" to R.string.negozio_cat_start,
    "tools" to R.string.negozio_cat_tools,
    "defense" to R.string.negozio_cat_defense,
    "attack" to R.string.negozio_cat_attack,
    "magic" to R.string.negozio_cat_magic,
    "movement" to R.string.negozio_cat_movement,
    "other" to R.string.negozio_cat_other,
)

@Composable
private fun verde() = if (MaterialTheme.colorScheme.background.luminance() < 0.5f) Color(0xFF4ADE80) else Color(0xFF17692F)

/** I tasti in testata: le altre pagine, nello stesso ordine in cui si scorrono. */
@Composable
internal fun TastiGioco(pagine: List<String>, aperta: String?, apri: (String?) -> Unit) {
    if (pagine.size < 2) return
    Row(Modifier.padding(end = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        @Composable
        fun tasto(quale: String, nome: Int) {
            OutlinedButton(
                onClick = { apri(if (aperta == quale) null else quale) },
                border = BorderStroke(if (aperta == quale) 2.dp else 1.dp, if (aperta == quale) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline),
            ) { Text(stringResource(nome), maxLines = 1) }
        }
        for (p in pagine) {
            when (p) {
                "negozio" -> tasto(p, R.string.negozio)
                "build" -> tasto(p, R.string.build_tasto)
                "obiettivi" -> tasto(p, R.string.obiettivi)
            }
        }
    }
}

private fun posseduti(partita: JSONObject?): Set<String> = partita?.optJSONArray("posseduti")?.testi()?.toSet().orEmpty()

private fun oro(partita: JSONObject?): Long? = partita?.intero("soldi")

/** Cosa dire quando il catalogo non c'e', col tasto per riprovare. */
@Composable
private fun StatoCatalogo(c: Catalogo, riprova: () -> Unit) {
    if (c.stato == "dati") return
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            when (c.stato) {
                "" -> stringResource(R.string.negozio_carico)
                "manca" -> stringResource(R.string.negozio_manca)
                "rete" -> stringResource(R.string.negozio_rete)
                "vecchio" -> stringResource(R.string.negozio_pc_vecchio)
                "errore" -> c.guasto.ifEmpty { stringResource(R.string.pannello_non_risponde) }
                else -> stringResource(R.string.negozio_niente)
            },
            style = MaterialTheme.typography.bodyMedium,
        )
        if (c.stato in listOf("manca", "rete", "errore")) TextButton(onClick = riprova) { Text(stringResource(R.string.negozio_riprova)) }
    }
}

@Composable
private fun Icona(n: Negozio, c: Catalogo, id: String, lato: Int) {
    DisposableEffect(c.gioco, c.versione, id) {
        val k = n.serve(c, id)
        onDispose { n.nonServe(k) }
    }
    val b = n.icona(c, id)
    // gli oggetti di Dota sono larghi, le icone di League quadrate
    val largo = if (c.gioco.startsWith("lol")) lato.toFloat() else lato * 1.35f
    Box(Modifier.size(largo.dp, lato.dp).background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(4.dp))) {
        if (b != null) Image(b, null, Modifier.size(largo.dp, lato.dp))
    }
}

/** Il negozio: ricerca, categorie, prezzi; col dito su un oggetto, di cosa e' fatto. */
@Composable
internal fun PaginaNegozio(n: Negozio, gioco: String, partita: JSONObject?, modifier: Modifier) {
    val c = n.catalogo(gioco)
    LaunchedEffect(c) { n.carica(gioco) }
    var cerca by rememberSaveable(c.gioco) { mutableStateOf("") }
    var categoria by rememberSaveable(c.gioco) { mutableStateOf<String?>(null) }
    var scelto by rememberSaveable(c.gioco) { mutableStateOf<String?>(null) }
    val soldi = oro(partita)
    val miei = posseduti(partita)
    val perId = remember(c.oggetti) { c.oggetti.associateBy { it.optString("id") } }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        // League: l'avviso di Riot sta sempre in vista, sopra il catalogo
        if (c.avviso.isNotEmpty()) {
            Surface(Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surfaceVariant, shape = RoundedCornerShape(6.dp)) {
                Text(c.avviso, Modifier.padding(8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        StatoCatalogo(c) { n.carica(gioco) }
        if (c.stato != "dati") return@Column
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            OutlinedTextField(
                cerca, { cerca = it.take(60) }, Modifier.width(220.dp),
                placeholder = { Text(stringResource(R.string.negozio_cerca), maxLines = 1) }, singleLine = true,
            )
            if (soldi != null) Text(stringResource(R.string.negozio_oro, "%,d".format(soldi)), style = MaterialTheme.typography.titleMedium, maxLines = 1)
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(categoria == null, { categoria = null }, { Text(stringResource(R.string.negozio_tutti)) })
                for (k in c.categorie) {
                    val id = k.optString("id")
                    val nome = CATEGORIE[id]?.takeIf { k.optString("nome").isEmpty() }?.let { stringResource(it) }
                        ?: listOf(k.optString("gruppo"), k.optString("nome").ifEmpty { id }).filter { it.isNotEmpty() }.joinToString(" · ")
                    FilterChip(categoria == id, { categoria = if (categoria == id) null else id }, { Text(nome) })
                }
            }
        }
        // la ricerca guarda in tutto il negozio, non solo nella categoria scelta
        val visti = c.oggetti.filter { o ->
            if (cerca.isNotBlank()) {
                o.optString("nome").contains(cerca.trim(), ignoreCase = true)
            } else {
                categoria == null || o.optJSONArray("categorie")?.testi()?.contains(categoria) == true
            }
        }
        Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f).fillMaxHeight()) {
                if (visti.isEmpty()) Text(stringResource(R.string.negozio_vuoto), style = MaterialTheme.typography.bodyMedium)
                LazyVerticalGrid(GridCells.Adaptive(170.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(visti, key = { it.optString("id") }) { o ->
                        val id = o.optString("id")
                        val costo = o.optLong("costo")
                        Voce(n, c, id, o.optString("nome"), costo, soldi != null && costo in 1..soldi, id in miei, scelto == id) {
                            scelto = if (scelto == id) null else id
                        }
                    }
                }
            }
            val o = scelto?.let { perId[it] }
            if (o != null) Dettaglio(n, c, o, perId, miei, soldi, { scelto = it }, Modifier.width(240.dp).fillMaxHeight())
        }
        Text(stringResource(R.string.negozio_sola_vista), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** Un oggetto. Comprabile: bordo e prezzo verdi, e scritto; gia' avuto: scritto. */
@Composable
private fun Voce(
    n: Negozio, c: Catalogo, id: String, nome: String, costo: Long, comprabile: Boolean, mio: Boolean, scelto: Boolean,
    modifier: Modifier = Modifier.fillMaxWidth(), tocca: (() -> Unit)? = null,
) {
    val bordo = when {
        scelto -> BorderStroke(2.dp, MaterialTheme.colorScheme.primary)
        comprabile -> BorderStroke(2.dp, verde())
        else -> BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)
    }
    Surface(
        if (tocca != null) modifier.clickable(onClick = tocca) else modifier,
        shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.background, border = bordo,
    ) {
        Row(Modifier.padding(6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icona(n, c, id, 32)
            Column {
                Text(nome, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onBackground, maxLines = 2, overflow = TextOverflow.Ellipsis)
                val sotto = listOfNotNull(
                    "%,d".format(costo).takeIf { costo > 0 },
                    stringResource(R.string.negozio_posseduto).takeIf { mio },
                    stringResource(R.string.negozio_comprabile).takeIf { comprabile },
                ).joinToString(" · ")
                Text(sotto, style = MaterialTheme.typography.labelMedium, color = if (comprabile || mio) verde() else MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
            }
        }
    }
}

@Composable
private fun Dettaglio(
    n: Negozio, c: Catalogo, o: JSONObject, perId: Map<String, JSONObject>, miei: Set<String>, soldi: Long?,
    scegli: (String?) -> Unit, modifier: Modifier,
) {
    val id = o.optString("id")
    val costo = o.optLong("costo")
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icona(n, c, id, 40)
            Text(o.optString("nome"), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        }
        if (costo > 0) Text("%,d".format(costo), style = MaterialTheme.typography.titleSmall)
        if (soldi != null && costo > soldi) Text(stringResource(R.string.negozio_mancano, "%,d".format(costo - soldi)), style = MaterialTheme.typography.bodyMedium)
        val pezzi = o.optJSONArray("componenti")?.testi().orEmpty()
        if (pezzi.isNotEmpty()) {
            Text(stringResource(R.string.negozio_componenti), style = MaterialTheme.typography.labelLarge)
            var somma = 0L
            for (p in pezzi) {
                // un pezzo che non si vende nel negozio non ha nome ne' prezzo qui
                val pezzo = perId[p]
                val prezzo = pezzo?.optLong("costo") ?: 0
                somma += prezzo
                Voce(
                    n, c, p, pezzo?.optString("nome") ?: p.removePrefix("item_").replace('_', ' '), prezzo,
                    soldi != null && prezzo in 1..soldi, p in miei, false, tocca = pezzo?.let { { scegli(p) } },
                )
            }
            // il resto si sa solo se tutti i pezzi hanno un prezzo
            if (costo > somma && pezzi.all { it in perId }) {
                Text(stringResource(R.string.negozio_ricetta_costo, "%,d".format(costo - somma)), style = MaterialTheme.typography.bodyMedium)
            }
        }
        TextButton(onClick = { scegli(null) }) { Text(stringResource(R.string.negozio_chiudi)) }
    }
}

/** La build dell'eroe: di chi e' la guida, le fasi con gli oggetti, l'ordine delle abilita'. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PaginaBuild(n: Negozio, eroe: String, nomeEroe: String, partita: JSONObject?, modifier: Modifier) {
    // l'eroe lo tiene la pagina del gioco; questo e' quello che si gioca adesso, se si sta giocando
    val adesso = partita?.takeIf { !it.isNull("eroe") }?.optString("eroe").orEmpty()
    val c = n.catalogo("dota2")
    var giro by remember { mutableStateOf(0) }
    // il catalogo serve per le icone: ha la versione del gioco
    LaunchedEffect(giro) { n.carica("dota2") }
    LaunchedEffect(eroe, giro) { if (eroe.isNotEmpty()) n.caricaBuild(eroe) }
    // oro e oggetti sono di chi si gioca adesso: sulla build di prima non si segna niente
    val suo = adesso.isNotEmpty() && adesso == eroe
    val miei = if (suo) posseduti(partita) else emptySet()
    val soldi = if (suo) oro(partita) else null
    val b = n.build?.takeIf { it.optString("eroe") == eroe }
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val guasto = n.guastoBuild
        if (b == null || b.optString("stato") != "dati") {
            Text(
                when {
                    guasto != null -> guasto
                    b == null -> stringResource(R.string.negozio_carico)
                    else -> stringResource(R.string.build_manca)
                },
                style = MaterialTheme.typography.bodyMedium,
            )
            if (guasto != null || b != null) {
                TextButton(onClick = { giro++ }) { Text(stringResource(R.string.negozio_riprova)) }
            }
            return@Column
        }
        val origine = b.optString("origine")
        Text(
            stringResource(
                when (origine) {
                    "cloud" -> R.string.build_cloud
                    "workshop" -> R.string.build_workshop
                    else -> R.string.build_base
                },
            ),
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.primary,
        )
        if (nomeEroe.isNotEmpty()) Text(nomeEroe, style = MaterialTheme.typography.titleLarge)
        val titolo = b.optString("titolo")
        if (titolo.isNotEmpty()) Text(titolo, style = MaterialTheme.typography.bodyMedium)
        if (b.optBoolean("plus")) Text(stringResource(R.string.build_plus), style = MaterialTheme.typography.bodyMedium)
        if (b.optBoolean("mancata")) Text(stringResource(R.string.build_mancata), style = MaterialTheme.typography.bodyMedium)
        val versione = b.optString("versione_gioco")
        if (versione.isNotEmpty()) Text(stringResource(R.string.build_versione, versione), style = MaterialTheme.typography.labelMedium)
        for (fase in b.optJSONArray("fasi")?.oggetti().orEmpty()) {
            val nome = fase.optString("nome")
            if (nome.isNotEmpty()) Text(nome, style = MaterialTheme.typography.titleSmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for (o in fase.optJSONArray("oggetti")?.oggetti().orEmpty()) {
                    val id = o.optString("id")
                    val costo = o.optLong("costo")
                    val scritto = if (o.optBoolean("ricetta")) stringResource(R.string.negozio_ricetta_di, o.optString("nome")) else o.optString("nome")
                    val mio = id in miei
                    Voce(n, c, id, scritto, costo, !mio && soldi != null && costo in 1..soldi, mio, false, Modifier.width(200.dp))
                }
            }
        }
        val abilita = b.optJSONArray("abilita")?.oggetti().orEmpty()
        if (abilita.isNotEmpty()) {
            Text(stringResource(R.string.build_abilita), style = MaterialTheme.typography.titleSmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                for (a in abilita) {
                    val nome = if (a.optBoolean("talento")) stringResource(R.string.build_talento) else a.optString("nome")
                    Text("${a.optInt("livello")}. $nome", style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

// --- League of Legends --------------------------------------------------------------------------

private fun mappe(o: JSONObject, nome: String): List<Int> = o.optJSONArray(nome)?.let { a -> List(a.length()) { a.optString(it).toIntOrNull() ?: a.optInt(it) } }.orEmpty()

@Composable
private fun nomeMappa(m: Int) = stringResource(if (m == 12) R.string.build_mappa_aram else R.string.build_mappa_landa)

/** Le build di League: si sceglie il campione (in partita e' gia' quello che si gioca), poi il set della mappa. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PaginaBuildLol(n: Negozio, eroe: String, partita: JSONObject?, modifier: Modifier) {
    val elenco = n.catalogo("lol_campioni")
    val oggetti = n.catalogo("lol")
    var giro by remember { mutableStateOf(0) }
    // l'elenco si richiede ogni volta: le build nella cartella di League cambiano da sole
    LaunchedEffect(giro) {
        n.carica("lol_campioni", diNuovo = true)
        n.carica("lol")
    }
    var scelto by rememberSaveable { mutableStateOf("") }
    var seguito by rememberSaveable { mutableStateOf("") }
    var cerca by rememberSaveable { mutableStateOf("") }
    var mappa by rememberSaveable { mutableStateOf(0) }
    val inGioco = elenco.oggetti.firstOrNull { it.optString("interno") == eroe }?.optString("id").orEmpty()
    // comincia una partita con un altro campione: si passa a lui
    LaunchedEffect(inGioco) {
        if (inGioco.isNotEmpty() && inGioco != seguito) {
            seguito = inGioco
            scelto = inGioco
            mappa = 0
        }
    }
    val campione = elenco.oggetti.firstOrNull { it.optString("id") == scelto }
    if (campione == null) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (elenco.avviso.isNotEmpty()) Text(elenco.avviso, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            // un PC di prima non conosce questo elenco
            if (elenco.stato == "nessuno") {
                Text(stringResource(R.string.negozio_pc_vecchio), style = MaterialTheme.typography.bodyMedium)
            } else {
                StatoCatalogo(elenco) { giro++ }
            }
            if (elenco.stato != "dati") return@Column
            OutlinedTextField(
                cerca, { cerca = it.take(40) }, Modifier.width(260.dp),
                placeholder = { Text(stringResource(R.string.build_cerca_campione), maxLines = 1) }, singleLine = true,
            )
            // prima quelli con una build
            val visti = elenco.oggetti.filter { it.optString("nome").contains(cerca.trim(), ignoreCase = true) }
                .sortedBy { mappe(it, "categorie").isEmpty() }
            LazyVerticalGrid(
                GridCells.Adaptive(180.dp), Modifier.weight(1f).fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                items(visti, key = { it.optString("id") }) { o ->
                    val id = o.optString("id")
                    val ha = mappe(o, "categorie")
                    Surface(
                        Modifier.fillMaxWidth().clickable {
                            scelto = id
                            mappa = 0
                        },
                        shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.background,
                        border = BorderStroke(1.dp, if (ha.isEmpty()) MaterialTheme.colorScheme.outlineVariant else MaterialTheme.colorScheme.primary),
                    ) {
                        Row(Modifier.padding(6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Icona(n, elenco, id, 40)
                            Column {
                                Text(o.optString("nome"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onBackground, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                val sotto = if (ha.isEmpty()) stringResource(R.string.build_senza) else ha.map { nomeMappa(it) }.joinToString(" · ")
                                Text(sotto, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                            }
                        }
                    }
                }
            }
        }
        return
    }
    LaunchedEffect(scelto, giro) { n.caricaBuildLol(scelto) }
    val b = n.buildLol?.takeIf { it.optString("campione") == scelto }
    val serie = b?.optJSONArray("serie")?.oggetti().orEmpty()
    val suo = scelto == inGioco && partita != null
    val miei = if (suo) partita?.optJSONObject("lol")?.optJSONArray("oggetti")?.oggetti().orEmpty().map { it.optString("id") }.toSet() else emptySet()
    val soldi = if (suo) oro(partita) else null
    // la mappa scelta col dito; se no quella della partita, se no la prima che c'e'
    val disponibili = serie.flatMap { mappe(it, "mappe") }.distinct().sorted()
    val inPartita = partita?.intero("mappa_numero")?.toInt()
    val vista = listOf(mappa, inPartita).firstOrNull { it != null && it in disponibili } ?: disponibili.firstOrNull()
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icona(n, elenco, scelto, 48)
            Text(campione.optString("nome"), Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
            OutlinedButton(onClick = { scelto = "" }) { Text(stringResource(R.string.build_cambia_campione), maxLines = 1) }
        }
        val guasto = n.guastoBuildLol
        if (b == null || b.optString("stato") != "dati") {
            Text(
                when {
                    guasto != null -> guasto
                    b == null -> stringResource(R.string.negozio_carico)
                    b.optString("stato") == "cartella" -> stringResource(R.string.build_lol_cartella)
                    b.optString("stato") == "rete" -> stringResource(R.string.negozio_rete)
                    else -> stringResource(R.string.build_lol_manca)
                },
                style = MaterialTheme.typography.bodyMedium,
            )
            if (guasto != null || b != null) TextButton(onClick = { giro++ }) { Text(stringResource(R.string.negozio_riprova)) }
            return@Column
        }
        Text(stringResource(R.string.build_lol_origine), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (m in disponibili) FilterChip(vista == m, { mappa = m }, { Text(nomeMappa(m)) })
        }
        if (inPartita != null && suo && inPartita !in disponibili) {
            Text(stringResource(R.string.build_lol_altra_mappa), style = MaterialTheme.typography.bodyMedium)
        }
        for (s in serie.filter { vista in mappe(it, "mappe") }) {
            val titolo = s.optString("titolo")
            if (titolo.isNotEmpty()) Text(titolo, style = MaterialTheme.typography.titleMedium)
            for (fase in s.optJSONArray("fasi")?.oggetti().orEmpty()) {
                val nome = fase.optString("nome")
                if (nome.isNotEmpty()) Text(nome, style = MaterialTheme.typography.titleSmall)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (o in fase.optJSONArray("oggetti")?.oggetti().orEmpty()) {
                        val id = o.optString("id")
                        val costo = o.optLong("costo")
                        val mio = id in miei
                        Voce(n, oggetti, id, o.optString("nome"), costo, !mio && soldi != null && costo in 1..soldi, mio, false, Modifier.width(200.dp))
                    }
                }
            }
        }
        if (elenco.avviso.isNotEmpty()) Text(elenco.avviso, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
