package com.solais22.nwish.motor

/** Puente al motor de Nwish, escrito en Rust (biblioteca `libnwish.so`). */
object Motor {
    init {
        System.loadLibrary("nwish")
    }

    /**
     * Convierte [entrada] (PDF) en [salida] (.docx) y devuelve un JSON con el resultado.
     * [modo]: 0 = fiel, 1 = limpio. Bloquea el hilo que llama: hay que usarlo fuera del principal.
     * El [observador] recibe el avance en ese mismo hilo.
     */
    @JvmStatic
    external fun convertir(
        entrada: String,
        salida: String,
        contrasena: String?,
        modo: Int,
        observador: Observador?,
    ): String
}
