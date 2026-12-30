// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.text.format.DateFormat
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.Date

// Le partite salvate sul PC e, di una partita finita, i numeri di tutti i giocatori (solo campioni, mai nomi).

private val NOMI = mapOf(
    "livello" to R.string.stat_livello, "kill" to R.string.stat_kill, "morti" to R.string.stat_morti, "assist" to R.string.stat_assist,
    "cs" to R.string.partita_ultimi_colpi, "cs_minuto" to R.string.stat_cs_minuto, "visione" to R.string.stat_visione, "valore" to R.string.stat_valore,
    "oro" to R.string.partita_oro, "oro_minuto" to R.string.stat_oro_minuto, "danni_campioni" to R.string.stat_danni_campioni,
    "danni_totali" to R.string.stat_danni_totali, "danni_subiti" to R.string.stat_danni_subiti, "mitigati" to R.string.stat_mitigati,
    "danni_torri" to R.string.stat_danni_torri, "danni_obiettivi" to R.string.stat_danni_obiettivi, "cure" to R.string.stat_cure,
    "ward_messi" to R.string.stat_ward_messi, "ward_tolti" to R.string.stat_ward_tolti, "torri_distrutte" to R.string.stat_torri,
    "serie" to R.string.stat_serie, "multi" to R.string.stat_multi, "doppie" to R.string.stat_doppie, "triple" to R.string.stat_triple,
    "quadruple" to R.string.stat_quadruple, "penta" to R.string.stat_penta, "primo_sangue" to R.string.stat_primo_sangue,
    "torri" to R.string.stat_torri, "inibitori" to R.string.stat_inibitori, "draghi" to R.string.stat_draghi, "baroni" to R.string.stat_baroni,
    "vita_max" to R.string.stat_vita, "ad" to R.string.stat_ad, "ap" to R.string.stat_ap, "armatura" to R.string.stat_armatura,
    "resistenza" to R.string.stat_resistenza, "velocita_attacco" to R.string.stat_velocita_attacco, "movimento" to R.string.stat_movimento,
    "celerita" to R.string.stat_celerita,
)

@Composable
private fun nomeStat(cosa: String) = NOMI[cosa]?.let { stringResource(it) } ?: cosa

private fun JSONArray.coppie(): List<Pair<String, Long>> =
    (0 until length()).mapNotNull { i -> optJSONArray(i)?.let { it.optString(0) to it.optLong(1) } }

/** Tutti i giocatori, coi numeri che ci sono: la prima colonna sta ferma, le altre scorrono di lato. */
@Composable
internal fun TabellaPartita(n: Negozio, riepilogo: JSONObject, modifier: Modifier) {
    val tabella = riepilogo.optJSONObject("tabella") ?: return
    val oggetti = n.catalogo("lol")
    LaunchedEffect(n) { n.carica("lol") }
    val ritratti = n.risorsa("lol_ritratti", oggetti)
    val abilita = n.risorsa("lol_abilita", oggetti)
    val minuti = (riepilogo.optJSONObject("partita")?.intero("orologio") ?: 0L) / 60.0
    val righe = tabella.optJSONArray("giocatori")?.oggetti().orEmpty().sortedBy { !it.optBoolean("nostro") }.map { g ->
        val stat = LinkedHashMap<String, String>()
        for ((cosa, quanto) in g.optJSONArray("stat")?.coppie().orEmpty()) {
            stat[cosa] = "%,d".format(quanto)
            if (minuti >= 1 && (cosa == "cs" || cosa == "oro")) stat["${cosa}_minuto"] = "%.1f".format(quanto / minuti)
        }
        g to stat
    }
    val colonne = righe.flatMap { it.second.keys }.distinct()
    val lato = rememberScrollState()
    val squadre = tabella.optJSONArray("squadre")?.let { a -> (0 until a.length()).mapNotNull { a.optJSONArray(it) } }.orEmpty()
    val mie = tabella.optJSONArray("campione")?.coppie().orEmpty()
    LazyColumn(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        item {
            val parti = squadre.map { "${nomeStat(it.optString(0))} ${"%,d".format(it.optLong(1))} – ${"%,d".format(it.optLong(2))}" }
            Text(parti.joinToString("   ·   "), style = MaterialTheme.typography.labelLarge)
            if (mie.isNotEmpty()) {
                val miei = mie.map { "${nomeStat(it.first)} ${it.second}" }
                Text(miei.joinToString("   ·   "), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (!tabella.optBoolean("dal_client")) {
                Text(stringResource(R.string.partita_senza_client), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        item {
            Row {
                Text("", Modifier.width(150.dp))
                Row(Modifier.horizontalScroll(lato)) {
                    for (c in colonne) Text(nomeStat(c), Modifier.width(84.dp), style = MaterialTheme.typography.labelSmall, maxLines = 3)
                }
            }
        }
        items(righe) { (g, stat) ->
            val suo = g.optBoolean("io")
            val tinta = if (g.optBoolean("nostro")) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error
            Row(
                Modifier.background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = if (suo) 1f else 0.35f), RoundedCornerShape(6.dp)).padding(3.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(Modifier.width(147.dp), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Immagine(n, ritratti, g.optString("eroe"), "", Modifier.size(34.dp), ContentScale.Crop)
                    Text(g.optString("campione"), color = tinta, fontWeight = if (suo) FontWeight.Bold else FontWeight.Normal, style = MaterialTheme.typography.labelLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                Row(Modifier.horizontalScroll(lato), verticalAlignment = Alignment.CenterVertically) {
                    for (c in colonne) Text(stat[c].orEmpty(), Modifier.width(84.dp), style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                    for (id in g.optJSONArray("oggetti")?.testi().orEmpty()) Immagine(n, oggetti, id, "", Modifier.padding(end = 3.dp).size(30.dp))
                    for (id in g.optJSONArray("incantesimi")?.testi().orEmpty() + g.optString("runa_icona")) {
                        if (id.isNotEmpty()) Immagine(n, abilita, id, "", Modifier.padding(start = 3.dp).size(26.dp))
                    }
                }
            }
        }
    }
}

/** I siti di statistiche per una partita di Dota: si apre il browser, l'app non chiede niente a nessuno. */
@Composable
internal fun SitiDota(partita: JSONObject) {
    val id = partita.optString("id_partita").takeIf { it.isNotEmpty() && it.length <= 20 && it.all { c -> c in '0'..'9' } } ?: return
    val apri = LocalUriHandler.current
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        for ((sito, dove) in listOf("Dotabuff" to "https://www.dotabuff.com/matches/$id", "OpenDota" to "https://www.opendota.com/matches/$id")) {
            OutlinedButton(onClick = { runCatching { apri.openUri(dove) } }) { Text(stringResource(R.string.partita_apri_su, sito), maxLines = 1) }
        }
    }
}

/** L'elenco delle partite salvate sul PC; toccandone una si rivede il suo riepilogo. */
@Composable
internal fun PaginaStorico(pc: SuPc, n: Negozio, modifier: Modifier, chiudi: () -> Unit) {
    var voci by remember { mutableStateOf<List<JSONObject>?>(null) }
    var guasto by remember { mutableStateOf("") }
    var scelta by remember { mutableStateOf("") }
    var una by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(pc.id, scelta) {
        try {
            val r = withContext(Dispatchers.IO) { pc.negozio("storico", "id" to scelta) }
            if (scelta.isEmpty()) voci = r.optJSONArray("voci")?.oggetti().orEmpty() else una = r.optJSONObject("uno")
            guasto = ""
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            guasto = e.message.orEmpty()
        }
    }
    val aperta = una
    if (scelta.isNotEmpty() && aperta != null) {
        val torna = {
            scelta = ""
            una = null
        }
        val p = aperta.optJSONObject("partita") ?: JSONObject()
        if (p.optString("gioco") == "lol") PannelloLol(n, p, aperta, emptySet(), modifier, torna) else RiepilogoDota(n, aperta, modifier, torna)
        return
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.partita_salvate), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            OutlinedButton(onClick = chiudi) { Text(stringResource(R.string.negozio_chiudi)) }
        }
        val elenco = voci
        if (guasto.isNotEmpty()) Text(guasto, color = MaterialTheme.colorScheme.error)
        if (elenco != null && elenco.isEmpty()) Text(stringResource(R.string.partita_nessuna_salvata))
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(elenco.orEmpty()) { v ->
                val quando = Date(v.optLong("quando") * 1000)
                val kda = v.optJSONArray("kda")?.takeIf { it.length() == 3 }?.let { "${it.optLong(0)} / ${it.optLong(1)} / ${it.optLong(2)}" }
                val durata = v.intero("durata")?.let { "%d:%02d".format(it / 60, it % 60) }
                val esito = when (v.optString("esito")) {
                    "vinta" -> stringResource(R.string.partita_vittoria)
                    "persa" -> stringResource(R.string.partita_sconfitta)
                    else -> stringResource(R.string.partita_esito_non_letto)
                }
                val data = DateFormat.getDateFormat(LocalContext.current).format(quando) + " " + DateFormat.getTimeFormat(LocalContext.current).format(quando)
                Text(
                    listOfNotNull(data, v.optString("personaggio"), esito, durata, kda).joinToString("  ·  "),
                    Modifier.fillMaxWidth().clickable { scelta = v.optString("id") }
                        .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(6.dp)).padding(horizontal = 10.dp, vertical = 10.dp),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}
