// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import android.content.Context
import android.os.Environment
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

/** Il nucleo in Rust (liborganizer_android.so): una funzione sola, JSON dentro e JSON fuori. */
object Nucleo {
    init {
        System.loadLibrary("organizer_android")
    }

    @JvmStatic
    external fun chiama(richiesta: String): String

    /** Un'operazione del ponte; un errore del nucleo diventa [Problema]. */
    fun op(nome: String, vararg campi: Pair<String, Any?>): JSONObject {
        val j = JSONObject().put("op", nome)
        for ((k, v) in campi) j.put(k, v ?: JSONObject.NULL)
        val r = JSONObject(chiama(j.toString()))
        if (!r.optBoolean("ok")) throw Problema(r.optString("errore", "errore"), r.optString("codice"))
        return r
    }

    /** Da chiamare prima di tutto, in ogni processo: la pagina, il backup e l'ascolto possono partire ognuno da solo. */
    @Synchronized
    fun avvia(ctx: Context) {
        op(
            "avvia",
            "dati" to File(ctx.filesDir, "organizer").path,
            "casa" to Environment.getExternalStorageDirectory().path,
            "modello" to modelloTelefono(),
            "lingua" to java.util.Locale.getDefault().language,
        )
    }
}

/** Un percorso di Windows come lo si scrive: senza il prefisso `\\?\` che gli mette il sistema. */
fun leggibile(testo: String) = testo.replace("\\\\?\\UNC\\", "\\\\").replace("\\\\?\\", "")

/** `codice` c'e' solo per gli errori che l'app distingue: «non_risponde», «comando_sconosciuto»... */
class Problema(messaggio: String, val codice: String = "") : Exception(messaggio)

/** Marca e nome commerciale del telefono, con la sigla: «Marca Modello 5 (ABC1234)». */
fun modelloTelefono(): String {
    fun prop(nome: String) = runCatching {
        Runtime.getRuntime().exec(arrayOf("/system/bin/getprop", nome)).inputStream.bufferedReader().use { it.readText().trim() }
    }.getOrDefault("")
    // il nome commerciale ogni marca lo scrive in un posto suo; chi non lo scrive resta con la sigla
    val commerciale = sequenceOf("ro.product.marketname", "ro.vendor.oplus.market.name", "ro.oplus.market.name", "ro.config.marketing_name")
        .map(::prop).firstOrNull { it.isNotEmpty() }
    val sigla = android.os.Build.MODEL.orEmpty()
    val marca = android.os.Build.MANUFACTURER.orEmpty().replaceFirstChar { it.uppercase() }
    val nome = commerciale ?: sigla
    val conMarca = if (nome.startsWith(marca, ignoreCase = true)) nome else "$marca $nome"
    return if (commerciale == null) conMarca else "$conMarca ($sigla)"
}

/** Dove si lavora: un PC abbinato o questo telefono. Stessi comandi per tutti e due. */
sealed interface Dove {
    val titolo: String

    /** Un comando del protocollo; la risposta, o [Problema] se e' un errore. */
    fun comando(r: JSONObject): JSONObject

    fun cmd(nome: String, vararg campi: Pair<String, Any?>): JSONObject = comando(richiesta(nome, campi))
}

private fun richiesta(nome: String, campi: Array<out Pair<String, Any?>>): JSONObject {
    val r = JSONObject().put("cmd", nome)
    for ((k, v) in campi) r.put(k, v ?: JSONObject.NULL)
    return r
}

data class SuPc(val id: String, override val titolo: String) : Dove {
    override fun comando(r: JSONObject): JSONObject =
        controlla(Nucleo.op("comando", "pc" to id, "richiesta" to r).getJSONObject("risposta"))

    /** Come [cmd], sul canale che resta aperto fra una lettura e l'altra: per le pagine che leggono di continuo. */
    fun pannello(nome: String, vararg campi: Pair<String, Any?>): JSONObject =
        controlla(Nucleo.op("pannello", "pc" to id, "richiesta" to richiesta(nome, campi)).getJSONObject("risposta"))

    /** Negozio e build della pagina del gioco: un canale a parte, che non fa aspettare [pannello]. */
    fun negozio(nome: String, vararg campi: Pair<String, Any?>): JSONObject =
        controlla(Nucleo.op("negozio", "pc" to id, "richiesta" to richiesta(nome, campi)).getJSONObject("risposta"))

    /** Uscendo da una pagina che usa [pannello] o [negozio]; fuori dal filo dello schermo. */
    fun chiudiPannello() {
        thread { runCatching { Nucleo.op("chiudi_pannello", "pc" to id) } }
    }
}

data class SulTelefono(override val titolo: String) : Dove {
    override fun comando(r: JSONObject): JSONObject =
        controlla(Nucleo.op("locale", "richiesta" to r).getJSONObject("risposta"))
}

private fun controlla(r: JSONObject): JSONObject {
    if (r.optString("esito") == "errore") throw Problema(r.optString("messaggio", "errore"), r.optString("codice"))
    return r
}

fun JSONArray.oggetti(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }

fun JSONArray.testi(): List<String> = (0 until length()).map { getString(it) }

/** 1536 -> «1,5 KB». */
fun peso(byte: Long): String {
    val unita = listOf("B", "KB", "MB", "GB", "TB")
    var v = byte.toDouble()
    var i = 0
    while (v >= 1024 && i < unita.size - 1) {
        v /= 1024
        i++
    }
    return if (i == 0) "$byte B" else String.format(java.util.Locale.getDefault(), "%.1f %s", v, unita[i])
}
