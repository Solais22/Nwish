package com.solais22.nwish.motor

import org.json.JSONObject

/** Resultado de una conversión, leído del JSON que devuelve el motor. */
data class Resultado(
    val correcto: Boolean,
    /** Código del motor (E001…E010) cuando falla; null si salió bien. */
    val codigo: String?,
    val mensaje: String,
    val paginas: Int,
    val tablas: Int,
    val imagenes: Int,
    val escaneadas: Int,
    val avisos: List<String>,
) {
    /** El PDF está cifrado y falta la contraseña (o es incorrecta). */
    val pideContrasena: Boolean get() = codigo == CODIGO_CIFRADO

    companion object {
        const val CODIGO_CIFRADO = "E006"

        /** Lee el JSON del motor; si no se entiende, devuelve un fallo en vez de lanzar. */
        fun desdeJson(texto: String?): Resultado {
            if (texto.isNullOrBlank()) return fallo("El motor no devolvió resultado")
            return try {
                val j = JSONObject(texto)
                val av = j.optJSONArray("avisos")
                Resultado(
                    correcto = j.optBoolean("ok", false),
                    codigo = if (j.isNull("codigo")) null else j.optString("codigo"),
                    mensaje = j.optString("mensaje", ""),
                    paginas = j.optInt("paginas", 0),
                    tablas = j.optInt("tablas", 0),
                    imagenes = j.optInt("imagenes", 0),
                    escaneadas = j.optInt("escaneadas", 0),
                    avisos = List(av?.length() ?: 0) { av!!.getString(it) },
                )
            } catch (e: org.json.JSONException) {
                fallo("Respuesta del motor ilegible")
            }
        }

        fun fallo(mensaje: String, codigo: String? = "E000") =
            Resultado(false, codigo, mensaje, 0, 0, 0, 0, emptyList())
    }
}
