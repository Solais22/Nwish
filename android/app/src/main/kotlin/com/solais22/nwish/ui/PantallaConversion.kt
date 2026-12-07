package com.solais22.nwish.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import com.solais22.nwish.EstadoConversion
import com.solais22.nwish.motor.Avance
import com.solais22.nwish.motor.Etapa

/** Texto de la etapa que se muestra bajo la miniatura. */
fun textoDeEtapa(avance: Avance): String = when (avance.etapa) {
    Etapa.LEYENDO -> "Leyendo el PDF…"
    Etapa.ARMANDO -> "Armando la página ${avance.pagina}"
    Etapa.ESCRIBIENDO -> "Escribiendo el Word…"
    Etapa.VERIFICANDO -> "Comprobando el resultado…"
    Etapa.LISTO -> "Listo"
}

/** Resumen de lo reconstruido hasta ahora ("8 de 12 · 3 tablas · 5 imágenes"). */
fun resumenDeAvance(avance: Avance): String {
    val partes = mutableListOf<String>()
    if (avance.total > 0) partes += "${avance.pagina} de ${avance.total}"
    partes += if (avance.tablas == 1) "1 tabla" else "${avance.tablas} tablas"
    partes += if (avance.imagenes == 1) "1 imagen" else "${avance.imagenes} imágenes"
    return partes.joinToString(" · ")
}

/**
 * Pantalla de conversión: miniatura de la hoja que se arma, barra de avance y, al terminar,
 * los botones para abrir o compartir. [alAbrir] y [alCompartir] reciben el estado ya terminado;
 * [alVolver] cierra la pantalla; [alReintentar] vuelve a convertir con una contraseña.
 */
@Composable
fun PantallaConversion(
    estado: EstadoConversion,
    textoAbrir: String,
    alAbrir: (EstadoConversion.Listo) -> Unit,
    alCompartir: (EstadoConversion.Listo) -> Unit,
    alReintentar: (EstadoConversion.Fallo, String) -> Unit,
    alCancelar: () -> Unit,
    alVolver: () -> Unit,
) {
    FondoVidrio {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(Medidas.M),
            verticalArrangement = Arrangement.spacedBy(Medidas.M),
        ) {
            when (estado) {
                is EstadoConversion.Inactivo -> Unit
                is EstadoConversion.Trabajando -> Trabajando(estado, alCancelar)
                is EstadoConversion.Listo -> Listo(estado, textoAbrir, alAbrir, alCompartir, alVolver)
                is EstadoConversion.Fallo -> Fallo(estado, alReintentar, alVolver)
            }
        }
    }
}

@Composable
private fun Cabecera(titulo: String, subtitulo: String) {
    Column(modifier = Modifier.padding(horizontal = Medidas.S, vertical = Medidas.S)) {
        Text(titulo, color = Vidrio.SobreOscuro, fontSize = Letras.Subtitulo, fontWeight = FontWeight.Medium)
        Text(subtitulo, color = Vidrio.Atenuado, fontSize = Letras.Texto)
    }
}

@Composable
private fun Trabajando(estado: EstadoConversion.Trabajando, alCancelar: () -> Unit) {
    val avance = estado.avance
    Cabecera(estado.nombre, "Convirtiendo a Word…")
    Column(
        modifier = Modifier.fillMaxWidth().cristal().padding(Medidas.M),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Medidas.S),
    ) {
        Box(modifier = Modifier.height(Medidas.AltoMiniatura), contentAlignment = Alignment.Center) {
            MiniaturaHoja(pagina = avance.pagina, bloques = avance.bloques)
        }
        Text(textoDeEtapa(avance), color = Vidrio.SobreOscuro, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
    }
    BarraProgreso(avance.fraccion)
    Text(resumenDeAvance(avance), color = Vidrio.Atenuado, fontSize = Letras.Pequena)
    BotonCristal("Cancelar", alCancelar)
    Text(
        "Todo ocurre en tu teléfono",
        color = Vidrio.MuyAtenuado,
        fontSize = Letras.Pequena,
        modifier = Modifier.fillMaxWidth(),
        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
    )
}

@Composable
private fun BarraProgreso(fraccion: Float) {
    val forma = RoundedCornerShape(Medidas.Pastilla)
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(Medidas.AltoBarraProgreso)
            .background(Vidrio.CristalRelleno, forma),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth(fraccion.coerceIn(0f, 1f))
                .height(Medidas.AltoBarraProgreso)
                .background(Vidrio.SobreOscuro, forma),
        )
    }
}

@Composable
private fun Listo(
    estado: EstadoConversion.Listo,
    textoAbrir: String,
    alAbrir: (EstadoConversion.Listo) -> Unit,
    alCompartir: (EstadoConversion.Listo) -> Unit,
    alVolver: () -> Unit,
) {
    val r = estado.resultado
    Cabecera("Documento listo", estado.salida.name)
    Column(
        modifier = Modifier.fillMaxWidth().cristal().padding(Medidas.M),
        verticalArrangement = Arrangement.spacedBy(Medidas.S),
    ) {
        Text(
            "${r.paginas} págs · ${r.tablas} tablas · ${r.imagenes} imágenes",
            color = Vidrio.SobreOscuro,
            fontSize = Letras.Texto,
        )
        if (r.escaneadas > 0) {
            Text(
                "${r.escaneadas} páginas parecen escaneadas: su texto no se puede editar sin OCR.",
                color = Vidrio.Atenuado,
                fontSize = Letras.Pequena,
            )
        }
        Text(
            if (r.avisos.isEmpty()) "Sin avisos" else "${r.avisos.size} avisos",
            color = Vidrio.Atenuado,
            fontSize = Letras.Pequena,
        )
    }
    BotonPrincipal(textoAbrir, { alAbrir(estado) })
    BotonCristal("Compartir", { alCompartir(estado) })
    BotonCristal("Volver", alVolver)
}

@Composable
private fun Fallo(
    estado: EstadoConversion.Fallo,
    alReintentar: (EstadoConversion.Fallo, String) -> Unit,
    alVolver: () -> Unit,
) {
    val r = estado.resultado
    var contrasena by remember { mutableStateOf("") }
    Cabecera(estado.nombre, if (r.pideContrasena) "PDF protegido" else "No se pudo convertir")
    Column(
        modifier = Modifier.fillMaxWidth().cristal().padding(Medidas.M),
        verticalArrangement = Arrangement.spacedBy(Medidas.S),
    ) {
        Text(
            if (r.pideContrasena) "Este PDF está cifrado. Escribe su contraseña para convertirlo." else r.mensaje,
            color = Vidrio.SobreOscuro,
            fontSize = Letras.Texto,
        )
        if (!r.codigo.isNullOrEmpty()) {
            Text("Código ${r.codigo}", color = Vidrio.Atenuado, fontSize = Letras.Pequena)
        }
        if (r.pideContrasena) {
            OutlinedTextField(
                value = contrasena,
                onValueChange = { contrasena = it },
                label = { Text("Contraseña") },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedTextColor = Vidrio.SobreOscuro,
                    unfocusedTextColor = Vidrio.SobreOscuro,
                    focusedBorderColor = Vidrio.SobreOscuro,
                    unfocusedBorderColor = Vidrio.CristalBorde,
                    focusedLabelColor = Vidrio.SobreOscuro,
                    unfocusedLabelColor = Vidrio.Atenuado,
                    cursorColor = Vidrio.SobreOscuro,
                ),
            )
        }
    }
    if (r.pideContrasena) {
        BotonPrincipal("Convertir con contraseña", { alReintentar(estado, contrasena) })
    }
    BotonCristal("Volver", alVolver)
}
