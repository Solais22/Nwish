package com.solais22.nwish.motor

/** Lo que la pantalla de conversión sabe en cada momento. */
data class Avance(
    val etapa: Etapa = Etapa.LEYENDO,
    /** Página recién armada (0 si aún no se arma ninguna). */
    val pagina: Int = 0,
    val total: Int = 0,
    /** Bloques de la página recién armada, para la miniatura. */
    val bloques: List<TipoBloque> = emptyList(),
    val tablas: Int = 0,
    val imagenes: Int = 0,
) {
    /** Avance de 0 a 1: leer pesa poco, armar reparte casi todo y escribir cierra. */
    val fraccion: Float
        get() = when (etapa) {
            Etapa.LEYENDO -> 0.02f
            Etapa.ARMANDO ->
                if (total <= 0) 0.05f else 0.05f + 0.85f * (pagina.toFloat() / total).coerceIn(0f, 1f)
            Etapa.ESCRIBIENDO -> 0.92f
            Etapa.VERIFICANDO -> 0.96f
            Etapa.LISTO -> 1f
        }

    /** Suma un aviso del motor al avance actual. */
    fun con(etapa: Etapa, pagina: Int, total: Int, bloques: List<TipoBloque>): Avance {
        val nuevas = if (etapa == Etapa.ARMANDO) bloques else this.bloques
        val sumaTablas = if (etapa == Etapa.ARMANDO) bloques.count { it == TipoBloque.TABLA } else 0
        val sumaImagenes = if (etapa == Etapa.ARMANDO) bloques.count { it == TipoBloque.IMAGEN } else 0
        return copy(
            etapa = etapa,
            pagina = if (etapa == Etapa.ARMANDO) pagina else this.pagina,
            total = if (total > 0) total else this.total,
            bloques = nuevas,
            tablas = tablas + sumaTablas,
            imagenes = imagenes + sumaImagenes,
        )
    }
}
