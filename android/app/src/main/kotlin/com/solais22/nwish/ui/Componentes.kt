package com.solais22.nwish.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight

/** Botón principal: pastilla blanca con texto de tinta. */
@Composable
fun BotonPrincipal(texto: String, alPulsar: () -> Unit, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(Medidas.AltoBoton)
            .background(Vidrio.SobreOscuro, RoundedCornerShape(Medidas.Pastilla))
            .clickable(onClick = alPulsar),
        contentAlignment = Alignment.Center,
    ) {
        Text(texto, color = Vidrio.Tinta, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
    }
}

/** Botón secundario: pastilla de cristal con texto blanco. */
@Composable
fun BotonCristal(texto: String, alPulsar: () -> Unit, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(Medidas.AltoBoton)
            .cristal(Medidas.Pastilla)
            .clickable(onClick = alPulsar),
        contentAlignment = Alignment.Center,
    ) {
        Text(texto, color = Vidrio.SobreOscuro, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
    }
}

/** Etiqueta pequeña sobre un grupo de ajustes. */
@Composable
fun Etiqueta(texto: String, modifier: Modifier = Modifier) {
    Text(
        texto,
        color = Vidrio.MuyAtenuado,
        fontSize = Letras.Pequena,
        modifier = modifier.padding(start = Medidas.M, bottom = Medidas.Xs),
    )
}

/** Fila de ajuste: título a la izquierda y un valor o control a la derecha. */
@Composable
fun FilaAjuste(
    titulo: String,
    modifier: Modifier = Modifier,
    alPulsar: (() -> Unit)? = null,
    derecha: @Composable () -> Unit,
) {
    val base = if (alPulsar != null) modifier.clickable(onClick = alPulsar) else modifier
    Row(
        modifier = base
            .fillMaxWidth()
            .height(Medidas.AltoFila)
            .padding(horizontal = Medidas.M),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(titulo, color = Vidrio.SobreOscuro, fontSize = Letras.Texto)
        derecha()
    }
}

/** Interruptor verde con el estilo de la app. */
@Composable
fun Interruptor(activo: Boolean, alCambiar: (Boolean) -> Unit) {
    Switch(
        checked = activo,
        onCheckedChange = alCambiar,
        colors = SwitchDefaults.colors(
            checkedThumbColor = Vidrio.SobreOscuro,
            checkedTrackColor = Vidrio.Verde,
            uncheckedThumbColor = Vidrio.SobreOscuro,
            uncheckedTrackColor = Color(0x59FFFFFF),
            uncheckedBorderColor = Color.Transparent,
        ),
    )
}

/** Selector de dos opciones (por ejemplo fiel / limpio). */
@Composable
fun SelectorDoble(
    primera: String,
    detallePrimera: String,
    segunda: String,
    detalleSegunda: String,
    seleccionada: Int,
    alElegir: (Int) -> Unit,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(Medidas.S), modifier = Modifier.fillMaxWidth()) {
        listOf(primera to detallePrimera, segunda to detalleSegunda).forEachIndexed { i, (titulo, detalle) ->
            val activa = i == seleccionada
            val forma = RoundedCornerShape(Medidas.Tarjeta)
            Column(
                modifier = Modifier
                    .weight(1f)
                    .then(
                        if (activa) Modifier.background(Vidrio.SobreOscuro.copy(alpha = 0.92f), forma)
                        else Modifier.cristal(Medidas.Tarjeta),
                    )
                    .clickable { alElegir(i) }
                    .padding(Medidas.M),
            ) {
                Text(
                    titulo,
                    color = if (activa) Vidrio.Tinta else Vidrio.SobreOscuro,
                    fontSize = Letras.Texto,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    detalle,
                    color = if (activa) Vidrio.Tinta else Vidrio.Atenuado,
                    fontSize = Letras.Pequena,
                )
            }
        }
    }
}

/** Cuadrito de color con la inicial del tipo de archivo. */
@Composable
fun IconoArchivo(color: Color, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .size(Medidas.IconoArchivo)
            .background(color, RoundedCornerShape(Medidas.RadioIcono)),
    )
}
