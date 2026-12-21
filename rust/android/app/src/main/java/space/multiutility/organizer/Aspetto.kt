// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.content.Context
import android.graphics.Color as AColor
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/** I colori di un tema: stessi nomi e valori di `Palette` in tema.rs del PC (il vetro, qui, e' pieno: Android non sfuma lo sfondo). */
internal class P(
    val fondo: Color, val carta: Color, val campo: Color, val testo: Color, val tenue: Color, val linea: Color,
    val accento: Color, val accentoTesto: Color, val selezione: Color, val errore: Color, val bordo: Color, val pulsante: Color,
)

internal fun c(esa: String) = Color(("ff$esa").toLong(16))

private val CHIARO = P(
    c("f4f6f7"), c("ffffff"), c("ffffff"), c("1b2025"), c("59636c"), c("c6ced5"),
    c("0b7a5e"), c("ffffff"), c("cdeee3"), c("b42318"), c("8f99a3"), c("e2e7eb"),
)
private val SCURO = P(
    c("0e1114"), c("161a1f"), c("1b2026"), c("e6eaed"), c("a1aab2"), c("363e47"),
    c("2ee6a6"), c("06140f"), c("1b4a3c"), c("ff7b72"), c("56606b"), c("232a31"),
)

/** Gli aspetti dell'app del PC, nello stesso ordine (`Aspetto::TUTTI` in tema.rs). */
enum class Aspetto(val chiave: String) {
    Vetro("vetro"), Classico("standard"), Oceano("oceano"), Tramonto("tramonto"), Bosco("bosco"), Lavanda("lavanda"), Contrasto("contrasto");

    internal fun palette(scuro: Boolean): P = when (this) {
        Classico -> if (scuro) SCURO else CHIARO
        Vetro -> if (scuro) {
            P(c("0a1020"), c("1c2440"), c("262f50"), c("e9eefc"), c("a9b4d0"), c("2f3a5c"),
                c("7aa8ff"), c("06122b"), c("2a3f73"), c("ff8a80"), c("4a5680"), c("262f50"))
        } else {
            P(c("e6edf8"), c("f3f6fc"), c("ffffff"), c("14202e"), c("4a5766"), c("c9d3e6"),
                c("0a63e0"), c("ffffff"), c("d3e2fb"), c("b42318"), c("9aa8c0"), c("e0e8f6"))
        }
        Oceano -> if (scuro) {
            SCURO.rifai(c("0b1218"), c("121a22"), c("17212b"), c("4cc2ff"), c("04141f"), c("17405a"))
        } else {
            CHIARO.rifai(c("f1f6fa"), c("ffffff"), c("ffffff"), c("0a6aa8"), c("ffffff"), c("d3e8f6"))
        }
        Tramonto -> if (scuro) {
            SCURO.rifai(c("14100e"), c("1c1612"), c("241c17"), c("ff9a62"), c("1a0b04"), c("5a2c16"))
        } else {
            CHIARO.rifai(c("faf5f1"), c("ffffff"), c("ffffff"), c("b8461a"), c("ffffff"), c("fbe0d2"))
        }
        Bosco -> if (scuro) {
            SCURO.rifai(c("0f130d"), c("161b13"), c("1c2218"), c("9ad968"), c("0b1705"), c("2f4a1b"))
        } else {
            CHIARO.rifai(c("f4f6f1"), c("ffffff"), c("ffffff"), c("3d7a1f"), c("ffffff"), c("dcebd0"))
        }
        Lavanda -> if (scuro) {
            SCURO.rifai(c("100e16"), c("181521"), c("1f1b2b"), c("b69cff"), c("120a24"), c("3b2c6b"))
        } else {
            CHIARO.rifai(c("f6f4fa"), c("ffffff"), c("ffffff"), c("6a4bc4"), c("ffffff"), c("e4dcf8"))
        }
        Contrasto -> if (scuro) {
            P(c("000000"), c("000000"), c("0d0d0d"), c("ffffff"), c("d0d0d0"), c("ffffff"),
                c("ffe600"), c("000000"), c("4a4400"), c("ff8080"), c("ffffff"), c("1a1a1a"))
        } else {
            P(c("ffffff"), c("ffffff"), c("ffffff"), c("000000"), c("303030"), c("000000"),
                c("0030c0"), c("ffffff"), c("cfd8ff"), c("a00000"), c("000000"), c("e8e8e8"))
        }
    }
}

internal fun P.rifai(fondo: Color, carta: Color, campo: Color, accento: Color, accentoTesto: Color, selezione: Color) =
    P(fondo, carta, campo, testo, tenue, linea, accento, accentoTesto, selezione, errore, bordo, pulsante)

/** Chiaro, scuro, o quello del telefono. */
enum class Modo(val chiave: String) { Sistema("sistema"), Chiaro("chiaro"), Scuro("scuro") }

/** La scelta dell'utente: salvata sul telefono, letta una volta all'avvio, cambia al volo. */
object Aspetti {
    private const val FILE = "aspetto"
    var aspetto by mutableStateOf(Aspetto.Vetro)
        private set
    var modo by mutableStateOf(Modo.Sistema)
        private set

    fun carica(ctx: Context) {
        val p = ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE)
        aspetto = Aspetto.entries.firstOrNull { it.chiave == p.getString("aspetto", null) } ?: Aspetto.Vetro
        modo = Modo.entries.firstOrNull { it.chiave == p.getString("modo", null) } ?: Modo.Sistema
    }

    fun scegli(ctx: Context, a: Aspetto) {
        aspetto = a
        ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit().putString("aspetto", a.chiave).apply()
    }

    fun scegli(ctx: Context, m: Modo) {
        modo = m
        ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit().putString("modo", m.chiave).apply()
    }
}

@Composable
fun Tema(contenuto: @Composable () -> Unit) {
    val scuro = when (Aspetti.modo) {
        Modo.Sistema -> isSystemInDarkTheme()
        Modo.Chiaro -> false
        Modo.Scuro -> true
    }
    val p = Aspetti.aspetto.palette(scuro)
    val colori = if (scuro) {
        darkColorScheme(
            primary = p.accento, onPrimary = p.accentoTesto, primaryContainer = p.selezione, onPrimaryContainer = p.testo,
            secondary = p.accento, onSecondary = p.accentoTesto, secondaryContainer = p.selezione, onSecondaryContainer = p.testo,
            background = p.fondo, onBackground = p.testo, surface = p.carta, onSurface = p.testo,
            surfaceVariant = p.pulsante, onSurfaceVariant = p.tenue, outline = p.bordo, outlineVariant = p.linea,
            error = p.errore, surfaceContainerLowest = p.fondo, surfaceContainerLow = p.carta, surfaceContainer = p.carta,
            surfaceContainerHigh = p.campo, surfaceContainerHighest = p.campo,
        )
    } else {
        lightColorScheme(
            primary = p.accento, onPrimary = p.accentoTesto, primaryContainer = p.selezione, onPrimaryContainer = p.testo,
            secondary = p.accento, onSecondary = p.accentoTesto, secondaryContainer = p.selezione, onSecondaryContainer = p.testo,
            background = p.fondo, onBackground = p.testo, surface = p.carta, onSurface = p.testo,
            surfaceVariant = p.pulsante, onSurfaceVariant = p.tenue, outline = p.bordo, outlineVariant = p.linea,
            error = p.errore, surfaceContainerLowest = p.fondo, surfaceContainerLow = p.carta, surfaceContainer = p.carta,
            surfaceContainerHigh = p.campo, surfaceContainerHighest = p.campo,
        )
    }
    // le icone della barra di stato seguono il tema scelto, non quello del sistema
    val att = LocalContext.current as? ComponentActivity
    SideEffect {
        val stile = if (scuro) SystemBarStyle.dark(AColor.TRANSPARENT) else SystemBarStyle.light(AColor.TRANSPARENT, AColor.TRANSPARENT)
        att?.enableEdgeToEdge(statusBarStyle = stile, navigationBarStyle = stile)
    }
    MaterialTheme(colorScheme = colori, content = contenuto)
}

private fun Aspetto.nome(ctx: Context) = ctx.getString(
    when (this) {
        Aspetto.Vetro -> R.string.asp_vetro
        Aspetto.Classico -> R.string.asp_classico
        Aspetto.Oceano -> R.string.asp_oceano
        Aspetto.Tramonto -> R.string.asp_tramonto
        Aspetto.Bosco -> R.string.asp_bosco
        Aspetto.Lavanda -> R.string.asp_lavanda
        Aspetto.Contrasto -> R.string.asp_contrasto
    },
)

private fun Modo.nome(ctx: Context) = ctx.getString(
    when (this) {
        Modo.Sistema -> R.string.modo_sistema
        Modo.Chiaro -> R.string.modo_chiaro
        Modo.Scuro -> R.string.modo_scuro
    },
)

/** La scheda «Aspetto» della Casa: il tema in una tendina, poi chiaro/scuro e «Come il telefono» come interruttori. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SceltaAspetto() {
    val ctx = LocalContext.current
    var aperto by remember { mutableStateOf(false) }
    val sistemaScuro = isSystemInDarkTheme()
    val scuro = Aspetti.modo == Modo.Scuro || (Aspetti.modo == Modo.Sistema && sistemaScuro)
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.aspetto_titolo), style = MaterialTheme.typography.titleMedium)
            ExposedDropdownMenuBox(expanded = aperto, onExpandedChange = { aperto = it }) {
                OutlinedTextField(
                    value = Aspetti.aspetto.nome(ctx),
                    onValueChange = {},
                    readOnly = true,
                    label = { Text(stringResource(R.string.aspetto_tema)) },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = aperto) },
                    modifier = Modifier.menuAnchor(MenuAnchorType.PrimaryNotEditable).fillMaxWidth(),
                )
                ExposedDropdownMenu(expanded = aperto, onDismissRequest = { aperto = false }) {
                    Aspetto.entries.forEach { a ->
                        DropdownMenuItem(
                            text = { Text(a.nome(ctx)) },
                            onClick = { Aspetti.scegli(ctx, a); aperto = false },
                        )
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.modo_scuro), Modifier.weight(1f))
                Switch(
                    checked = scuro,
                    enabled = Aspetti.modo != Modo.Sistema,
                    onCheckedChange = { Aspetti.scegli(ctx, if (it) Modo.Scuro else Modo.Chiaro) },
                )
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.modo_sistema), Modifier.weight(1f))
                Switch(
                    checked = Aspetti.modo == Modo.Sistema,
                    onCheckedChange = { segui ->
                        Aspetti.scegli(ctx, if (segui) Modo.Sistema else if (sistemaScuro) Modo.Scuro else Modo.Chiaro)
                    },
                )
            }
        }
    }
}
