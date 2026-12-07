package com.solais22.nwish.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import com.solais22.nwish.motor.TipoBloque

/** Cuenta de la miniatura: alturas relativas y reparto de los bloques en la hoja. */
object DisposicionMiniatura {
    /** Altura natural de cada tipo de bloque, en unidades de miniatura. */
    fun alturaNatural(tipo: TipoBloque): Float = when (tipo) {
        TipoBloque.TITULO -> 14f
        TipoBloque.PARRAFO -> 34f
        TipoBloque.LISTA -> 22f
        TipoBloque.TABLA -> 60f
        TipoBloque.IMAGEN -> 70f
        TipoBloque.OTRO -> 12f
    }

    const val HUECO = 8f

    /**
     * Posición y altura de cada bloque para que quepan en [disponible] unidades. Si no caben se
     * encoge todo por igual; si sobra sitio no se agranda (la hoja queda con aire abajo).
     */
    fun repartir(bloques: List<TipoBloque>, disponible: Float): List<Pair<Float, Float>> {
        if (bloques.isEmpty()) return emptyList()
        val total = bloques.sumOf { alturaNatural(it).toDouble() }.toFloat() + HUECO * (bloques.size - 1)
        val escala = if (total > disponible && total > 0f) disponible / total else 1f
        var y = 0f
        return bloques.map { tipo ->
            val alto = alturaNatural(tipo) * escala
            val par = y to alto
            y += alto + HUECO * escala
            par
        }
    }
}

/**
 * Miniatura de la hoja de Word que se va armando: cada bloque de la página recién armada aparece
 * uno tras otro, y el último se dibuja punteado mientras está "en construcción".
 */
@Composable
fun MiniaturaHoja(pagina: Int, bloques: List<TipoBloque>, modifier: Modifier = Modifier) {
    val revelado = remember { Animatable(0f) }
    LaunchedEffect(pagina, bloques) {
        revelado.snapTo(0f)
        revelado.animateTo(
            targetValue = bloques.size.toFloat(),
            animationSpec = tween(durationMillis = 250 + 90 * bloques.size, easing = LinearEasing),
        )
    }
    val avance = revelado.value
    Box(modifier = modifier.fillMaxHeight().aspectRatio(PROPORCION_HOJA)) {
        Canvas(modifier = Modifier.matchParentSize()) {
            drawRoundRect(Vidrio.Papel, cornerRadius = CornerRadius(size.width * 0.03f))
            val margen = size.width * 0.1f
            val ancho = size.width - 2 * margen
            val disponible = size.height - 2 * margen
            val unidad = disponible / UNIDADES_HOJA
            val posiciones = DisposicionMiniatura.repartir(bloques, UNIDADES_HOJA)
            bloques.forEachIndexed { i, tipo ->
                val visible = (avance - i).coerceIn(0f, 1f)
                if (visible <= 0f) return@forEachIndexed
                val (y, alto) = posiciones[i]
                val enConstruccion = visible < 1f || i == bloques.lastIndex && avance < bloques.size
                dibujarBloque(
                    tipo = tipo,
                    x = margen,
                    y = margen + y * unidad,
                    ancho = ancho * visible,
                    alto = alto * unidad,
                    punteado = enConstruccion,
                )
            }
        }
    }
}

private const val PROPORCION_HOJA = 0.74f
private const val UNIDADES_HOJA = 330f

private fun DrawScope.dibujarBloque(
    tipo: TipoBloque,
    x: Float,
    y: Float,
    ancho: Float,
    alto: Float,
    punteado: Boolean,
) {
    val linea = (alto * 0.14f).coerceIn(size.height * 0.008f, size.height * 0.03f)
    when (tipo) {
        TipoBloque.TITULO -> drawRoundRect(
            Vidrio.PapelTinta, Offset(x, y), Size(ancho * 0.55f, alto * 0.7f),
            CornerRadius(linea),
        )
        TipoBloque.PARRAFO -> {
            val filas = 3
            repeat(filas) { f ->
                val largo = if (f == filas - 1) ancho * 0.6f else ancho
                drawRoundRect(
                    Vidrio.PapelLinea, Offset(x, y + f * alto / filas), Size(largo, linea),
                    CornerRadius(linea / 2),
                )
            }
        }
        TipoBloque.LISTA -> repeat(2) { f ->
            val yf = y + f * alto / 2
            drawCircle(Vidrio.Violeta, linea, Offset(x + linea, yf + linea / 2))
            drawRoundRect(
                Vidrio.PapelLinea, Offset(x + linea * 4, yf), Size(ancho * 0.85f - linea * 4, linea),
                CornerRadius(linea / 2),
            )
        }
        TipoBloque.TABLA -> dibujarTabla(x, y, ancho, alto, linea)
        TipoBloque.IMAGEN -> {
            drawRoundRect(
                Vidrio.Violeta.copy(alpha = 0.18f), Offset(x, y), Size(ancho, alto),
                CornerRadius(linea * 2),
            )
            drawRoundRect(
                if (punteado) Vidrio.Rosa else Vidrio.Violeta, Offset(x, y), Size(ancho, alto),
                CornerRadius(linea * 2),
                style = Stroke(
                    width = linea * 0.8f,
                    pathEffect = if (punteado) PathEffect.dashPathEffect(floatArrayOf(linea * 4, linea * 3)) else null,
                ),
            )
        }
        TipoBloque.OTRO -> drawRoundRect(
            Vidrio.PapelLinea, Offset(x, y), Size(ancho * 0.4f, linea), CornerRadius(linea / 2),
        )
    }
}

private fun DrawScope.dibujarTabla(x: Float, y: Float, ancho: Float, alto: Float, linea: Float) {
    val trazo = Stroke(width = linea * 0.7f)
    drawRect(Vidrio.Violeta, Offset(x, y), Size(ancho, alto), style = trazo)
    for (f in 1..2) {
        drawLine(Vidrio.Violeta, Offset(x, y + alto * f / 3), Offset(x + ancho, y + alto * f / 3), trazo.width)
    }
    for (c in 1..2) {
        drawLine(Vidrio.Violeta, Offset(x + ancho * c / 3, y), Offset(x + ancho * c / 3, y + alto), trazo.width)
    }
}
