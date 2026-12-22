// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
package space.multiutility.organizer

import org.json.JSONArray
import org.json.JSONObject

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
        if (!r.optBoolean("ok")) throw Problema(r.optString("errore", "errore"))
        return r
    }
}

/** Un percorso di Windows come lo si scrive: senza il prefisso `\\?\` che gli mette il sistema. */
fun leggibile(testo: String) = testo.replace("\\\\?\\UNC\\", "\\\\").replace("\\\\?\\", "")

class Problema(messaggio: String) : Exception(messaggio)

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

    fun cmd(nome: String, vararg campi: Pair<String, Any?>): JSONObject {
        val r = JSONObject().put("cmd", nome)
        for ((k, v) in campi) r.put(k, v ?: JSONObject.NULL)
        return comando(r)
    }
}

data class SuPc(val id: String, override val titolo: String) : Dove {
    override fun comando(r: JSONObject): JSONObject =
        controlla(Nucleo.op("comando", "pc" to id, "richiesta" to r).getJSONObject("risposta"))
}

data class SulTelefono(override val titolo: String) : Dove {
    override fun comando(r: JSONObject): JSONObject =
        controlla(Nucleo.op("locale", "richiesta" to r).getJSONObject("risposta"))
}

private fun controlla(r: JSONObject): JSONObject {
    if (r.optString("esito") == "errore") throw Problema(r.optString("messaggio", "errore"))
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
