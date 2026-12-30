// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Gli stili del pannello, uno per gioco: una tabella di colori e due disposizioni («obiettivi», come Steam, e «nome»
// per i giochi che non mandano niente). Nessuna immagine nel programma: le copertine sono quelle di Steam sul PC.

private enum class Disposizione { PARTITA, OBIETTIVI, NOME }

private class Tema(val fondo: Long, val riquadro: Long, val accento: Long, val secondo: Long, val senza: Disposizione = Disposizione.PARTITA)

private val TEMI = mapOf(
    "dota2" to Tema(0xFF160D0C, 0xFF2A1A18, 0xFFE0533D, 0xFFC9A45C),
    "cs2" to Tema(0xFF12151A, 0xFF222833, 0xFFF0A030, 0xFF7AA2D6),
    "lol" to Tema(0xFF08131F, 0xFF14263A, 0xFFC8A45A, 0xFF3FB6C8),
    "rocketleague" to Tema(0xFF07142B, 0xFF10254A, 0xFF2D9CFF, 0xFFFF8A3D),
    "sc2" to Tema(0xFF07141A, 0xFF10262E, 0xFF45D6E8, 0xFF8CF0B0),
    "forza" to Tema(0xFF150A18, 0xFF291332, 0xFFF0369A, 0xFF38D6F0),
    "assetto" to Tema(0xFF0E0E10, 0xFF1E1F23, 0xFFE0313A, 0xFFE8E8E8),
    "valorant" to Tema(0xFF0F1923, 0xFF1B2733, 0xFFFF4655, 0xFFECE8E1, Disposizione.NOME),
    "lor" to Tema(0xFF140F26, 0xFF251C40, 0xFFB794F6, 0xFFE8C46A, Disposizione.NOME),
    "2xko" to Tema(0xFF101010, 0xFF222222, 0xFFD6F23C, 0xFFFF4FA0, Disposizione.NOME),
    "steam" to Tema(0xFF121A24, 0xFF1F2B3A, 0xFF66C0F4, 0xFFBFD8EA, Disposizione.OBIETTIVI),
    "altro" to Tema(0xFF141416, 0xFF242428, 0xFF9CB4CC, 0xFFD0D0D4, Disposizione.NOME),
)

internal fun conObiettivi(tema: String) = TEMI[tema]?.senza == Disposizione.OBIETTIVI

internal fun soloNome(tema: String) = TEMI[tema]?.senza == Disposizione.NOME

/** Colori del gioco su tutto il pannello, con dietro la sua immagine scurita. Senza tema resta quello dell'app. */
@Composable
internal fun Cornice(tema: String, arte: String, n: Negozio, contenuto: @Composable () -> Unit) {
    val t = TEMI[tema]
    if (t == null) {
        contenuto()
        return
    }
    val colori = darkColorScheme(
        primary = Color(t.accento), onPrimary = Color.Black, secondary = Color(t.secondo),
        background = Color(t.fondo), onBackground = Color(0xFFF2F2F2), surface = Color(t.riquadro), onSurface = Color(0xFFF2F2F2),
        surfaceVariant = Color(t.riquadro), onSurfaceVariant = Color(0xFFC3C7CE), outline = Color(t.accento).copy(alpha = 0.6f),
        outlineVariant = Color(0xFF4A4F58),
    )
    MaterialTheme(colorScheme = colori, typography = MaterialTheme.typography) {
        Box(Modifier.fillMaxSize().background(colori.background)) {
            val catalogo = n.fisso("steam_arte")
            DisposableEffect(arte) {
                val k = if (arte.isEmpty()) null else n.serve(catalogo, arte)
                onDispose { n.nonServe(k) }
            }
            val fondo = if (arte.isEmpty()) null else n.icona(catalogo, arte)
            if (fondo != null) {
                androidx.compose.foundation.Image(fondo, null, Modifier.fillMaxSize().alpha(0.22f), contentScale = ContentScale.Crop)
            }
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color.Transparent, colori.background.copy(alpha = 0.85f)))))
            Box(Modifier.fillMaxWidth().height(3.dp).background(Brush.horizontalGradient(listOf(Color(t.accento), Color(t.secondo)))))
            CompositionLocalProvider(androidx.compose.material3.LocalContentColor provides colori.onBackground) { contenuto() }
        }
    }
}

@Composable
private fun Copertina(n: Negozio, arte: String, nome: String, modifier: Modifier) {
    Immagine(n, n.fisso("steam_arte"), if (arte.isEmpty()) "" else "${arte}_c", nome, modifier, ContentScale.Crop)
}

/** Un gioco che non manda dati della partita: il suo nome, grande, e la copertina se c'e'. */
@Composable
internal fun TitoloGioco(n: Negozio, arte: String, nome: String, modifier: Modifier) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
        if (arte.isNotEmpty()) Copertina(n, arte, nome, Modifier.fillMaxHeight().aspectRatio(2f / 3f))
        Column(Modifier.weight(1f)) {
            Text(nome, color = MaterialTheme.colorScheme.primary, fontSize = 30.sp, lineHeight = 34.sp, fontWeight = FontWeight.Black, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(stringResource(R.string.partita_senza_dati), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun Segno(n: Negozio, x: Obiettivo, lato: androidx.compose.ui.unit.Dp) {
    Immagine(n, n.fisso("steam_obiettivi"), x.icona, if (x.segreto) "?" else x.nome, Modifier.size(lato).alpha(if (x.fatto) 1f else 0.75f))
}

/**
 * La disposizione dei giochi con soli obiettivi: copertina, l'obiettivo in cima (quello fissato, se no l'ultimo
 * sbloccato o il primo che manca), quanto manca, e le icone dei prossimi. Toccando si va alla pagina degli obiettivi.
 */
@Composable
internal fun PannelloObiettivi(n: Negozio, o: Obiettivi, arte: String, nome: String, modifier: Modifier, apri: () -> Unit) {
    val fissato = o.inCima
    val ultimo = o.voci.filter { it.fatto }.maxByOrNull { it.quando ?: 0 }
    val primo = fissato ?: ultimo ?: o.voci.firstOrNull()
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val largo = maxWidth > maxHeight
        Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            if (largo) Copertina(n, arte, nome, Modifier.fillMaxHeight().aspectRatio(2f / 3f))
            Column(Modifier.weight(1f).fillMaxHeight().clickable(onClick = apri), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (primo == null) {
                    Text(stringResource(if (o.stato == "" ) R.string.negozio_carico else R.string.obiettivi_niente), style = MaterialTheme.typography.bodyMedium)
                    return@Column
                }
                Surface(
                    Modifier.fillMaxWidth(), shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.surface.copy(alpha = 0.9f),
                    border = BorderStroke(if (fissato != null) 2.dp else 1.dp, MaterialTheme.colorScheme.outline),
                ) {
                    Row(Modifier.padding(8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Segno(n, primo, 56.dp)
                        Column(Modifier.weight(1f)) {
                            val che = when {
                                fissato != null -> "★"
                                primo.fatto -> stringResource(R.string.obiettivi_ultimo)
                                else -> stringResource(R.string.obiettivi_da_sbloccare)
                            }
                            Text(che, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, maxLines = 1)
                            Text(
                                if (primo.segreto) stringResource(R.string.obiettivi_nascosto) else primo.nome,
                                style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                            if (!primo.segreto) {
                                Text(primo.descrizione, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    LinearProgressIndicator(
                        progress = { o.sbloccati.toFloat() / o.voci.size.coerceAtLeast(1) }, modifier = Modifier.weight(1f).height(10.dp),
                        color = MaterialTheme.colorScheme.primary, trackColor = MaterialTheme.colorScheme.outlineVariant,
                    )
                    Text(stringResource(R.string.obiettivi_conto, o.sbloccati, o.voci.size), style = MaterialTheme.typography.labelLarge, maxLines = 1)
                }
                // le icone di quelli che mancano, quante ne stanno in una riga
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val quante = ((maxWidth + 8.dp) / 48.dp).toInt()
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (x in o.voci.filter { !it.fatto && it.id != primo.id }.take(quante)) {
                            Box(Modifier.border(BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), RoundedCornerShape(6.dp))) { Segno(n, x, 40.dp) }
                        }
                    }
                }
            }
        }
    }
}
