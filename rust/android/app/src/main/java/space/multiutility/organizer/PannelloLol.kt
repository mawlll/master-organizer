// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import androidx.compose.runtime.remember
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONObject

// League of Legends: la partita a colpo d'occhio e il riepilogo a fine partita. Immagini solo da Data Dragon (le
// scarica il PC); se una manca al suo posto c'e' un riquadro col nome.

private val VERDE_VITA = Color(0xFF2E9E5B)
private val BLU_MANA = Color(0xFF3B82F6)
private val ORO = Color(0xFFD4A72C)
private val VINTA = Color(0xFF17692F)
private val PERSA = Color(0xFF9F1D1D)
private val NON_LETTO = Color(0xFF52525B)

/** I riepiloghi chiusi dall'utente, finche' l'app resta aperta. */
internal var riepiloghiChiusi by mutableStateOf(emptySet<Long>())

/** Il riepilogo da mostrare: quello del PC, se non lo si e' chiuso. */
internal fun daMostrare(riepilogo: JSONObject?): JSONObject? = riepilogo?.takeIf { it.optLong("id") !in riepiloghiChiusi }

private fun tempo(secondi: Long): String = "%d:%02d".format(secondi.coerceAtLeast(0) / 60, secondi.coerceAtLeast(0) % 60)

private fun voce(p: JSONObject, cosa: String): Long? =
    p.optJSONArray("voci")?.oggetti()?.firstOrNull { it.optString("cosa") == cosa }?.optString("valore")?.toLongOrNull()

private fun coppia(p: JSONObject, nome: String): Pair<Long, Long>? = p.optJSONArray(nome)?.takeIf { it.length() == 2 }?.let { it.optLong(0) to it.optLong(1) }

/** Un'immagine del gioco; finche' non c'e', il nome nel riquadro. */
@Composable
internal fun Immagine(n: Negozio, c: Catalogo, id: String, nome: String, modifier: Modifier, scala: ContentScale = ContentScale.Fit) {
    DisposableEffect(c.gioco, c.versione, id) {
        val k = n.serve(c, id)
        onDispose { n.nonServe(k) }
    }
    val b = n.icona(c, id)
    Box(modifier.clip(RoundedCornerShape(6.dp)).background(MaterialTheme.colorScheme.surfaceVariant), Alignment.Center) {
        if (b != null) {
            Image(b, nome, Modifier.fillMaxSize(), contentScale = scala)
        } else {
            Text(
                nome, Modifier.padding(2.dp), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Il campione: l'immagine di caricamento, col nome e il livello sopra. */
@Composable
private fun Ritratto(n: Negozio, c: Catalogo, p: JSONObject, modifier: Modifier) {
    val nome = if (p.isNull("personaggio")) "" else p.optString("personaggio")
    val id = if (p.isNull("eroe")) "" else p.optString("eroe")
    Box(modifier) {
        Immagine(n, c, id, nome, Modifier.fillMaxSize(), ContentScale.Crop)
        Column(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                .background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xE6000000)))).padding(6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(nome, color = Color.White, style = MaterialTheme.typography.titleSmall, maxLines = 2, textAlign = TextAlign.Center)
            p.intero("livello")?.let { Text(stringResource(R.string.partita_livello, it), color = Color.White, style = MaterialTheme.typography.labelLarge) }
        }
        val ritorno = p.intero("ritorno")
        if (ritorno != null) {
            Text(
                "$ritorno", Modifier.align(Alignment.Center).background(Color(0xCC000000), CircleShape).padding(horizontal = 14.dp, vertical = 6.dp),
                color = Color(0xFFFCA5A5), fontSize = 30.sp, fontWeight = FontWeight.Bold,
            )
        }
    }
}

@Composable
private fun Numero(titolo: String, valore: String, sotto: String = "", colore: Color = MaterialTheme.colorScheme.onBackground) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(titolo, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        Text(valore, style = TextStyle(fontFeatureSettings = "tnum"), fontSize = 26.sp, lineHeight = 28.sp, fontWeight = FontWeight.Bold, color = colore, maxLines = 1, softWrap = false)
        if (sotto.isNotEmpty()) Text(sotto, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
    }
}

/** KDA, ultimi colpi, oro, squadre e tempo. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Numeri(p: JSONObject, nascosti: Set<String>, finita: Boolean) {
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        val kda = p.optJSONArray("kda")?.takeIf { it.length() == 3 }
        if (kda != null && "risultato" !in nascosti) Numero("K / D / A", "${kda.optLong(0)} / ${kda.optLong(1)} / ${kda.optLong(2)}")
        val colpi = voce(p, "ultimi_colpi")
        val secondi = p.intero("orologio")
        if (colpi != null && "numeri" !in nascosti) {
            val alMinuto = secondi?.takeIf { it >= 60 }?.let { stringResource(R.string.partita_al_minuto, "%.1f".format(colpi * 60.0 / it)) }.orEmpty()
            Numero(stringResource(R.string.partita_ultimi_colpi), "$colpi", alMinuto)
        }
        val oro = p.intero("soldi")
        // a partita finita l'oro rimasto non dice niente
        if (oro != null && !finita && "soldi" !in nascosti) Numero(stringResource(R.string.partita_oro), "%,d".format(oro), colore = ORO)
        val punti = coppia(p, "punti")
        if (punti != null && "risultato" !in nascosti) {
            Numero(stringResource(R.string.partita_noi_loro), "${punti.first} – ${punti.second}", secondi?.takeIf { !finita }?.let { tempo(it) }.orEmpty())
        }
    }
}

/** Torri (e inibitori, se ne e' caduto qualcuno) abbattute da noi e da loro. */
@Composable
private fun Torri(p: JSONObject) {
    val torri = coppia(p, "torri") ?: return
    val inibitori = coppia(p, "inibitori")?.takeIf { it.first + it.second > 0 }
    val righe = listOfNotNull(
        stringResource(R.string.partita_torri, torri.first, torri.second),
        inibitori?.let { stringResource(R.string.partita_inibitori, it.first, it.second) },
    )
    Text(righe.joinToString("   ·   "), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
}

@Composable
private fun Barra(coppia: Pair<Long, Long>, colore: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        LinearProgressIndicator(
            progress = { (coppia.first.toFloat() / coppia.second.coerceAtLeast(1)).coerceIn(0f, 1f) },
            modifier = Modifier.weight(1f).height(12.dp), color = colore, trackColor = MaterialTheme.colorScheme.surfaceVariant,
        )
        Text("${coppia.first} / ${coppia.second}", Modifier.width(96.dp), style = MaterialTheme.typography.labelLarge, maxLines = 1, textAlign = TextAlign.End)
    }
}

/** Passiva e Q W E R coi pallini del livello, poi i due incantesimi e la runa chiave. */
@Composable
private fun Abilita(n: Negozio, c: Catalogo, scheda: JSONObject, lato: Dp) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
        for (a in scheda.optJSONArray("abilita")?.oggetti().orEmpty()) {
            val tasto = a.optString("tasto")
            val livello = a.intero("livello")
            Column(Modifier.alpha(if (livello == 0L) 0.4f else 1f), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Box(Modifier.size(lato)) {
                    Immagine(n, c, a.optString("icona"), a.optString("nome"), Modifier.fillMaxSize())
                    Text(
                        tasto, Modifier.align(Alignment.BottomEnd).background(Color(0xCC000000), RoundedCornerShape(4.dp)).padding(horizontal = 4.dp),
                        color = Color.White, style = MaterialTheme.typography.labelMedium,
                    )
                }
                // la passiva non ha livelli
                if (livello != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                        repeat(if (tasto == "R") 3 else 5) { i ->
                            Box(Modifier.size(6.dp).background(if (i < livello) ORO else MaterialTheme.colorScheme.outlineVariant, CircleShape))
                        }
                    }
                }
            }
        }
        Spacer(Modifier.weight(1f))
        for (a in scheda.optJSONArray("incantesimi")?.oggetti().orEmpty()) {
            Immagine(n, c, a.optString("icona"), a.optString("nome"), Modifier.size(lato * 0.85f))
        }
        val runa = scheda.optString("runa")
        if (runa.isNotEmpty()) Immagine(n, c, scheda.optString("runa_icona"), runa, Modifier.size(lato * 0.85f).clip(CircleShape))
    }
}

/** Sei caselle e il talismano: quelle vuote si vedono. */
@Composable
private fun Caselle(n: Negozio, c: Catalogo, scheda: JSONObject, lato: Dp) {
    val oggetti = scheda.optJSONArray("oggetti")?.oggetti().orEmpty().associateBy { it.optInt("casella") }
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        for (casella in 0..6) {
            // il talismano sta a parte
            if (casella == 6) Spacer(Modifier.width(10.dp))
            val o = oggetti[casella]
            val forma = if (casella == 6) CircleShape else RoundedCornerShape(6.dp)
            Box(Modifier.size(lato).border(BorderStroke(1.dp, MaterialTheme.colorScheme.outline), forma).clip(forma)) {
                if (o != null) {
                    Immagine(n, c, o.optString("id"), o.optString("nome"), Modifier.fillMaxSize())
                    val quanti = o.optInt("quanti")
                    if (quanti > 1) {
                        Text(
                            "$quanti", Modifier.align(Alignment.BottomEnd).background(Color(0xCC000000)).padding(horizontal = 3.dp),
                            color = Color.White, style = MaterialTheme.typography.labelMedium,
                        )
                    }
                }
            }
        }
    }
}

/** La fascia del riepilogo: esito, durata e il tasto per chiuderlo. */
@Composable
private fun Fascia(riepilogo: JSONObject, secondi: Long?, chiudi: (() -> Unit)? = null, tutti: Boolean = false, mostraTutti: (() -> Unit)? = null) {
    val esito = riepilogo.optString("esito")
    Row(
        Modifier.fillMaxWidth().background(if (esito == "vinta") VINTA else if (esito == "persa") PERSA else NON_LETTO, RoundedCornerShape(8.dp)).height(34.dp).padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            stringResource(if (esito == "vinta") R.string.partita_vittoria else if (esito == "persa") R.string.partita_sconfitta else R.string.partita_esito_non_letto),
            color = Color.White, fontSize = 22.sp, fontWeight = FontWeight.Bold, maxLines = 1,
        )
        // senza la fine vista, i numeri sono quelli dell'ultima lettura
        val durata = secondi?.let { stringResource(if (riepilogo.optBoolean("finale")) R.string.partita_durata else R.string.partita_ultimo_dato, tempo(it)) }.orEmpty()
        Text(durata, Modifier.weight(1f), color = Color.White, style = MaterialTheme.typography.titleSmall, maxLines = 1)
        if (mostraTutti != null) {
            OutlinedButton(onClick = mostraTutti, modifier = Modifier.height(30.dp), contentPadding = PaddingValues(horizontal = 12.dp)) {
                Text(stringResource(if (tutti) R.string.partita_solo_io else R.string.partita_tutti), color = Color.White, maxLines = 1)
            }
        }
        OutlinedButton(onClick = chiudi ?: { riepiloghiChiusi = riepiloghiChiusi + riepilogo.optLong("id") }, modifier = Modifier.height(30.dp), contentPadding = PaddingValues(horizontal = 12.dp)) {
            Text(stringResource(R.string.negozio_chiudi), color = Color.White, maxLines = 1)
        }
    }
}

/** La misura su cui e' disegnato il pannello sdraiato: se lo schermo e' piu' piccolo si rimpicciolisce tutto insieme. */
private val LARGO = 700.dp
private val ALTO = 250.dp

/**
 * La partita di League in **una schermata sola**: a sinistra il campione, a destra numeri, barre, abilita' e oggetti.
 * Con `riepilogo` e' la partita finita. Sdraiato non si scorre: si disegna su [LARGO] x [ALTO] e si scala allo spazio
 * che c'e', coi caratteri alla misura normale (quelli ingranditi del telefono farebbero uscire le ultime righe).
 */
@Composable
internal fun PannelloLol(n: Negozio, p: JSONObject, riepilogo: JSONObject?, nascosti: Set<String>, modifier: Modifier, chiudi: (() -> Unit)? = null) {
    var tutti by remember { mutableStateOf(false) }
    if (riepilogo?.optJSONObject("tabella") != null && tutti) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Fascia(riepilogo, p.intero("orologio"), chiudi, true) { tutti = false }
            TabellaPartita(n, riepilogo, Modifier.weight(1f))
        }
        return
    }
    val apriTutti: (() -> Unit)? = riepilogo?.optJSONObject("tabella")?.let { { tutti = true } }
    val oggetti = n.catalogo("lol")
    // il catalogo da' la versione del gioco, che serve a tutte le immagini
    LaunchedEffect(n) { n.carica("lol") }
    val abilita = n.risorsa("lol_abilita", oggetti)
    val ritratti = n.risorsa("lol_ritratti", oggetti)
    val scheda = p.optJSONObject("lol") ?: JSONObject()
    val finita = riepilogo != null
    // il riepilogo si vede tutto, qualunque blocco si sia nascosto in partita
    val tolti = if (finita) emptySet() else nascosti
    val corpo: @Composable () -> Unit = {
        Numeri(p, tolti, finita)
        if ("risultato" !in tolti) Torri(p)
        if (!finita && "personaggio" !in tolti) {
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                coppia(p, "vita")?.let { Barra(it, VERDE_VITA) }
                coppia(p, "mana")?.let { Barra(it, BLU_MANA) }
            }
        }
        if ("ricariche" !in tolti) {
            Abilita(n, abilita, scheda, 42.dp)
            Caselle(n, oggetti, scheda, 42.dp)
        }
    }
    BoxWithConstraints(modifier) {
        if (maxWidth > maxHeight) {
            val scala = minOf(maxWidth / LARGO, maxHeight / ALTO).coerceAtMost(1.6f)
            val schermo = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(schermo.density * scala, 1f)) {
                Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (riepilogo != null) Fascia(riepilogo, p.intero("orologio"), chiudi, false, apriTutti)
                    Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        if ("personaggio" !in tolti) Ritratto(n, ritratti, p, Modifier.width(128.dp).fillMaxHeight())
                        Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.SpaceBetween) { corpo() }
                    }
                }
            }
        } else {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (riepilogo != null) Fascia(riepilogo, p.intero("orologio"), chiudi, false, apriTutti)
                if ("personaggio" !in tolti) Ritratto(n, ritratti, p, Modifier.width(160.dp).aspectRatio(308f / 560f).align(Alignment.CenterHorizontally))
                corpo()
            }
        }
    }
}

/** La partita di Dota 2 finita: esito, eroe, numeri e oggetti. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun RiepilogoDota(n: Negozio, riepilogo: JSONObject, modifier: Modifier, chiudi: (() -> Unit)? = null) {
    val p = riepilogo.optJSONObject("partita") ?: JSONObject()
    val oggetti = n.catalogo("dota2")
    LaunchedEffect(n) { n.carica("dota2") }
    val nomi = oggetti.oggetti.associate { it.optString("id") to it.optString("nome") }
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Fascia(riepilogo, p.intero("orologio"), chiudi)
        SitiDota(p)
        val nome = if (p.isNull("personaggio")) "" else p.optString("personaggio")
        val livello = p.intero("livello")?.let { stringResource(R.string.partita_livello, it) }.orEmpty()
        Text(listOf(nome, livello).filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.titleLarge)
        Numeri(p, emptySet(), true)
        Torri(p)
        Text(stringResource(R.string.partita_oggetti), style = MaterialTheme.typography.labelLarge)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (id in p.optJSONArray("posseduti")?.testi().orEmpty()) {
                Immagine(n, oggetti, id, nomi[id] ?: id.removePrefix("item_").replace('_', ' '), Modifier.size(62.dp, 46.dp))
            }
        }
    }
}
