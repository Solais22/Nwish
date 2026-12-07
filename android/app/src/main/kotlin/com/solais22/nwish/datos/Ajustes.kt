package com.solais22.nwish.datos

import android.content.Context

/** Ajustes guardados de la app (SharedPreferences: son dos valores sueltos). */
class Ajustes(contexto: Context) {
    private val prefs = contexto.applicationContext.getSharedPreferences("ajustes", Context.MODE_PRIVATE)

    /** 0 = fiel, 1 = limpio. Por defecto limpio: es el documento que se va a seguir editando. */
    var modo: Int
        get() = prefs.getInt(CLAVE_MODO, MODO_LIMPIO)
        set(valor) = prefs.edit().putInt(CLAVE_MODO, valor).apply()

    /** Si Amaranto (u otra app firmada con la misma clave) puede pedir conversiones. */
    var aceptarEncargos: Boolean
        get() = prefs.getBoolean(CLAVE_ENCARGOS, true)
        set(valor) = prefs.edit().putBoolean(CLAVE_ENCARGOS, valor).apply()

    companion object {
        const val MODO_FIEL = 0
        const val MODO_LIMPIO = 1
        private const val CLAVE_MODO = "modo"
        private const val CLAVE_ENCARGOS = "aceptar_encargos"
    }
}
