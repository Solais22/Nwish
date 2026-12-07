package com.solais22.nwish.motor

/** Recibe el avance de la conversión desde el motor nativo (no se renombra: lo llama JNI). */
interface Observador {
    /** [etapa] y [bloques] vienen como números del motor; ver [Etapa.desde] y [TipoBloque.desde]. */
    fun alProgreso(etapa: Int, pagina: Int, total: Int, bloques: ByteArray)
}

/** Etapa de la conversión, en el mismo orden que el motor. */
enum class Etapa {
    LEYENDO, ARMANDO, ESCRIBIENDO, VERIFICANDO, LISTO;

    companion object {
        fun desde(numero: Int): Etapa = entries.getOrElse(numero) { LEYENDO }
    }
}

/** Tipo de bloque de una página, en el mismo orden que el motor. */
enum class TipoBloque {
    TITULO, PARRAFO, LISTA, TABLA, IMAGEN, OTRO;

    companion object {
        fun desde(numero: Byte): TipoBloque = entries.getOrElse(numero.toInt()) { OTRO }
    }
}
