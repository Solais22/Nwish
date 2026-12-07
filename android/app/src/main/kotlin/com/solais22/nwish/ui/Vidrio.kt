package com.solais22.nwish.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Colores del estilo de vidrio de Amaranto (mismos valores que su GlassTokens). */
object Vidrio {
    val FondoArriba = Color(0xFFA78BE8)
    val FondoMedio = Color(0xFF5B62D6)
    val FondoAbajo = Color(0xFF3B3BA8)
    val Hoja = Color(0xFF3D3A8C)
    val Sombra = Color(0xFF0B0830)
    val SobreOscuro = Color(0xFFFFFFFF)
    val Tinta = Color(0xFF3B3BA8)
    val Papel = Color(0xFFF9F8FD)
    val PapelLinea = Color(0xFFCBCBE0)
    val PapelTinta = Color(0xFF2A2A3D)
    val Violeta = Color(0xFF7C6CFF)
    val Rosa = Color(0xFFEC6CC8)
    val Verde = Color(0xFF55C995)
    val Azul = Color(0xFF4FA8F0)
    val Naranja = Color(0xFFFF9F55)
    val Destacado = Color(0xFFA56BE0)

    val CristalRelleno = Color(0x2EFFFFFF)
    val CristalBorde = Color(0x59FFFFFF)
    val Atenuado = Color(0xCCFFFFFF)
    val MuyAtenuado = Color(0xA6FFFFFF)
}

/** Medidas del diseño: ningún dp suelto fuera de este objeto. */
object Medidas {
    val Tarjeta: Dp = 28.dp
    val Barra: Dp = 26.dp
    val Pastilla: Dp = 24.dp
    val Hoja: Dp = 32.dp
    val Borde: Dp = 1.dp
    val BordeFino: Dp = 0.5.dp
    val Xs: Dp = 4.dp
    val S: Dp = 8.dp
    val M: Dp = 16.dp
    val L: Dp = 24.dp
    val Xl: Dp = 32.dp
    val AltoBoton: Dp = 48.dp
    val AltoFila: Dp = 56.dp
    val IconoArchivo: Dp = 40.dp
    val RadioIcono: Dp = 10.dp
    val AltoBarraProgreso: Dp = 12.dp
    val AltoMiniatura: Dp = 260.dp
    val PaginaMiniatura: Dp = 190.dp
}

/** Tamaños de letra del diseño. */
object Letras {
    val Texto: TextUnit = 16.sp
    val Pequena: TextUnit = 13.sp
    val Subtitulo: TextUnit = 20.sp
    val Titulo: TextUnit = 30.sp
}

/** Fondo violeta degradado de toda la app. */
@Composable
fun FondoVidrio(contenido: @Composable BoxScope.() -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(
                Brush.verticalGradient(
                    listOf(Vidrio.FondoArriba, Vidrio.FondoMedio, Vidrio.FondoAbajo),
                ),
            ),
        content = contenido,
    )
}

/** Modificador de tarjeta de cristal: relleno translúcido y borde claro. */
fun Modifier.cristal(radio: Dp = Medidas.Tarjeta): Modifier {
    val forma = RoundedCornerShape(radio)
    return this
        .background(Vidrio.CristalRelleno, forma)
        .border(Medidas.Borde, Vidrio.CristalBorde, forma)
}
