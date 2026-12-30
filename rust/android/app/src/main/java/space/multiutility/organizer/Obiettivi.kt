// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.content.Context
import android.text.format.DateFormat
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.Date
import java.util.Locale

// Gli obiettivi di Steam del gioco aperto: solo da guardare. Quello fissato resta scritto sul telefono, per gioco.

internal class Obiettivo(
    val id: String, val nome: String, val descrizione: String, val fatto: Boolean, val quando: Long?, val nascosto: Boolean,
    val icona: String = "",
) {
    /** nascosto e ancora da sbloccare: il PC non ne manda ne' il nome ne' la descrizione */
    val segreto get() = nascosto && !fatto
}

private fun obiettivo(o: JSONObject) = Obiettivo(
    o.optString("id"), o.optString("nome"), o.optString("descrizione"), o.optBoolean("fatto"), o.intero("quando"), o.optBoolean("nascosto"), o.optString("icona"),
)

internal class Obiettivi(private val pc: SuPc, context: Context) {
    private val scelte = context.getSharedPreferences("obiettivi", Context.MODE_PRIVATE)

    var voci by mutableStateOf(emptyList<Obiettivo>())
        private set
    var sbloccati by mutableStateOf(0)
        private set
    var fissato by mutableStateOf("")
        private set

    /** «» = si sta chiedendo, «dati», «vecchio», «errore», «nessuno» */
    var stato by mutableStateOf("")
        private set

    private var gioco = ""
    private var versione = ""

    val inCima: Obiettivo? get() = voci.firstOrNull { it.id == fissato }

    fun fissa(id: String) {
        fissato = if (fissato == id) "" else id
        if (gioco.isNotEmpty()) scelte.edit().putString(gioco, fissato).apply()
    }

    /** Chiede al PC; se niente e' cambiato non arriva niente. */
    suspend fun aggiorna() {
        try {
            var tutti = emptyList<Obiettivo>()
            var nuova = ""
            while (true) {
                val r = withContext(Dispatchers.IO) {
                    pc.negozio("obiettivi", "lingua" to Locale.getDefault().toLanguageTag(), "noto" to versione, "da" to tutti.size)
                }
                when (r.optString("stato")) {
                    "uguale" -> return
                    "dati" -> {}
                    else -> {
                        if (voci.isEmpty()) stato = "nessuno"
                        return
                    }
                }
                val v = r.optString("versione")
                // cambiati fra una pagina e l'altra: si rifa' al prossimo giro
                if (tutti.isNotEmpty() && v != nuova) return
                nuova = v
                val pagina = r.optJSONArray("voci")?.oggetti().orEmpty().map(::obiettivo)
                tutti = tutti + pagina
                if (pagina.isEmpty() || tutti.size >= r.optInt("totale") || tutti.size >= 5000) {
                    gioco = r.optString("gioco").filter { it.isDigit() }.take(12)
                    fissato = scelte.getString(gioco, "").orEmpty()
                    sbloccati = r.optInt("sbloccati")
                    voci = tutti
                    versione = v
                    stato = "dati"
                    return
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            val codice = (e as? Problema)?.codice
            if (codice == "comando_sconosciuto" || codice == "non_disponibile") stato = "vecchio" else if (voci.isEmpty()) stato = "errore"
        }
    }
}

@Composable
private fun nomeDi(o: Obiettivo) = if (o.segreto) stringResource(R.string.obiettivi_nascosto) else o.nome.ifEmpty { "—" }

@Composable
private fun comeSta(o: Obiettivo): String {
    if (!o.fatto) return stringResource(R.string.obiettivi_da_sbloccare)
    val quando = o.quando ?: return stringResource(R.string.obiettivi_sbloccato)
    return stringResource(R.string.obiettivi_sbloccato_il, DateFormat.getDateFormat(LocalContext.current).format(Date(quando * 1000)))
}

/** La riga dell'obiettivo fissato, in cima al pannello di gioco. */
@Composable
internal fun ObiettivoInCima(o: Obiettivi, apri: () -> Unit) {
    val x = o.inCima ?: return
    Surface(onClick = apri, modifier = Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surfaceVariant, shape = RoundedCornerShape(6.dp)) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("★", color = MaterialTheme.colorScheme.primary)
            Text(nomeDi(x), style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(if (x.segreto) "" else x.descrizione, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(comeSta(x), style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}

@Composable
internal fun PaginaObiettivi(n: Negozio, o: Obiettivi, modifier: Modifier) {
    var cerca by rememberSaveable { mutableStateOf("") }
    // 0 = tutti, 1 = da sbloccare, 2 = sbloccati
    var quali by rememberSaveable { mutableStateOf(0) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (o.stato != "dati") {
            Text(
                stringResource(
                    when (o.stato) {
                        "vecchio" -> R.string.obiettivi_pc_vecchio
                        "errore" -> R.string.pannello_non_risponde
                        "nessuno" -> R.string.obiettivi_niente
                        else -> R.string.negozio_carico
                    },
                ),
                style = MaterialTheme.typography.bodyMedium,
            )
            return@Column
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                cerca, { cerca = it.take(60) }, Modifier.width(220.dp),
                placeholder = { Text(stringResource(R.string.obiettivi_cerca), maxLines = 1) }, singleLine = true,
            )
            Text(stringResource(R.string.obiettivi_conto, o.sbloccati, o.voci.size), style = MaterialTheme.typography.titleMedium, maxLines = 1)
            for ((n, nome) in listOf(R.string.negozio_tutti, R.string.obiettivi_da_sbloccare, R.string.obiettivi_sbloccati).withIndex()) {
                FilterChip(quali == n, { quali = n }, { Text(stringResource(nome), maxLines = 1) })
            }
        }
        val visti = o.voci
            .filter { x ->
                val trovato = cerca.isBlank() || (!x.segreto && (x.nome.contains(cerca.trim(), true) || x.descrizione.contains(cerca.trim(), true)))
                // il fissato resta in cima qualunque sia la scelta
                x.id == o.fissato || (trovato && (quali == 0 || (quali == 2) == x.fatto))
            }
            .sortedBy { it.id != o.fissato }
        if (visti.isEmpty()) Text(stringResource(R.string.obiettivi_nessuno_trovato), style = MaterialTheme.typography.bodyMedium)
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(visti, key = { it.id }) { x ->
                val suo = x.id == o.fissato
                Surface(
                    Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(6.dp),
                    border = BorderStroke(if (suo) 2.dp else 1.dp, if (suo) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant),
                    color = MaterialTheme.colorScheme.background,
                ) {
                    Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        // un PC di prima non manda immagini: la riga resta com'era
                        if (x.icona.isNotEmpty()) Immagine(n, n.fisso("steam_obiettivi"), x.icona, "", Modifier.padding(end = 10.dp).size(40.dp))
                        Column(Modifier.weight(1f)) {
                            Text(nomeDi(x), style = MaterialTheme.typography.titleSmall)
                            if (!x.segreto && x.descrizione.isNotEmpty()) Text(x.descrizione, style = MaterialTheme.typography.bodySmall)
                            Text(
                                comeSta(x),
                                style = MaterialTheme.typography.labelMedium,
                                color = if (x.fatto) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        TextButton(onClick = { o.fissa(x.id) }) { Text(stringResource(if (suo) R.string.obiettivi_togli else R.string.obiettivi_fissa), maxLines = 1) }
                    }
                }
            }
        }
    }
}
