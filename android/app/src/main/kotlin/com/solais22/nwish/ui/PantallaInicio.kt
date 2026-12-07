package com.solais22.nwish.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.background
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import java.io.File

/** Pestaña de la barra inferior. */
enum class Pestana(val titulo: String) { INICIO("Inicio"), AJUSTES("Ajustes") }

/**
 * Pantalla de inicio: abrir un PDF, lista de recientes y la tarjeta del módulo Nwish OCR.
 * [ocrInstalado] cambia el texto de la tarjeta; [alAbrirReciente] abre un Word ya convertido.
 */
@Composable
fun PantallaInicio(
    pestana: Pestana,
    recientes: List<File>,
    ocrInstalado: Boolean,
    alElegirPdf: () -> Unit,
    alAbrirReciente: (File) -> Unit,
    alAnadirOcr: () -> Unit,
    alCambiarPestana: (Pestana) -> Unit,
    contenidoAjustes: @Composable () -> Unit,
) {
    FondoVidrio {
        Column(modifier = Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            Column(
                modifier = Modifier
                    .weight(1f)
                    .verticalScroll(rememberScrollState())
                    .padding(Medidas.M),
                verticalArrangement = Arrangement.spacedBy(Medidas.M),
            ) {
                if (pestana == Pestana.INICIO) {
                    ContenidoInicio(recientes, ocrInstalado, alElegirPdf, alAbrirReciente, alAnadirOcr)
                } else {
                    contenidoAjustes()
                }
            }
            BarraInferior(pestana, alCambiarPestana)
        }
    }
}

@Composable
private fun ContenidoInicio(
    recientes: List<File>,
    ocrInstalado: Boolean,
    alElegirPdf: () -> Unit,
    alAbrirReciente: (File) -> Unit,
    alAnadirOcr: () -> Unit,
) {
    Column(modifier = Modifier.padding(horizontal = Medidas.S)) {
        Text("Nwish", color = Vidrio.SobreOscuro, fontSize = Letras.Titulo, fontWeight = FontWeight.Medium)
        Text("PDF a Word, sin internet", color = Vidrio.Atenuado, fontSize = Letras.Subtitulo)
    }
    Column(
        modifier = Modifier.fillMaxWidth().cristal().padding(Medidas.M),
        verticalArrangement = Arrangement.spacedBy(Medidas.M),
    ) {
        Text("Abrir un PDF", color = Vidrio.SobreOscuro, fontSize = Letras.Subtitulo, fontWeight = FontWeight.Medium)
        Text("Elige un archivo y se convierte aquí mismo.", color = Vidrio.Atenuado, fontSize = Letras.Texto)
        BotonPrincipal("Elegir archivo", alElegirPdf)
    }
    Text("Recientes", color = Vidrio.SobreOscuro, fontSize = Letras.Subtitulo, fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(horizontal = Medidas.S))
    if (recientes.isEmpty()) {
        Text(
            "Aquí aparecerán los Word que conviertas.",
            color = Vidrio.Atenuado,
            fontSize = Letras.Texto,
            modifier = Modifier.padding(horizontal = Medidas.S),
        )
    } else {
        recientes.forEachIndexed { i, archivo ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .cristal()
                    .clickable { alAbrirReciente(archivo) }
                    .padding(Medidas.M),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Medidas.M),
            ) {
                IconoArchivo(if (i % 2 == 0) Vidrio.Azul else Vidrio.Naranja)
                Column {
                    Text(archivo.name, color = Vidrio.SobreOscuro, fontSize = Letras.Texto)
                    Text(tamanoLegible(archivo.length()), color = Vidrio.Atenuado, fontSize = Letras.Pequena)
                }
            }
        }
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(Vidrio.Destacado, RoundedCornerShape(Medidas.Tarjeta))
            .padding(Medidas.M),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text("Nwish OCR", color = Vidrio.SobreOscuro, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
            Text(
                if (ocrInstalado) "Instalado" else "Para PDF escaneados",
                color = Vidrio.Atenuado,
                fontSize = Letras.Pequena,
            )
        }
        if (!ocrInstalado) {
            Box(
                modifier = Modifier
                    .background(Vidrio.SobreOscuro, RoundedCornerShape(Medidas.Pastilla))
                    .clickable(onClick = alAnadirOcr)
                    .padding(horizontal = Medidas.M, vertical = Medidas.S),
            ) {
                Text("Añadir", color = Vidrio.Tinta, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
            }
        }
    }
}

/** Tamaño en KB o MB, con coma decimal. */
fun tamanoLegible(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    bytes < 1024 * 1024 -> "${bytes / 1024} KB"
    else -> "%.1f MB".format(java.util.Locale("es"), bytes / (1024.0 * 1024.0))
}

@Composable
private fun BarraInferior(pestana: Pestana, alCambiar: (Pestana) -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(Medidas.M).cristal(Medidas.Barra).padding(Medidas.Xs),
        horizontalArrangement = Arrangement.SpaceEvenly,
    ) {
        Pestana.entries.forEach { p ->
            val activa = p == pestana
            Box(
                modifier = Modifier
                    .weight(1f)
                    .background(
                        if (activa) Vidrio.SobreOscuro.copy(alpha = 0.3f) else androidx.compose.ui.graphics.Color.Transparent,
                        RoundedCornerShape(Medidas.Barra),
                    )
                    .clickable { alCambiar(p) }
                    .padding(vertical = Medidas.S),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    p.titulo,
                    color = Vidrio.SobreOscuro,
                    fontSize = Letras.Texto,
                    fontWeight = if (activa) FontWeight.Medium else FontWeight.Normal,
                )
            }
        }
    }
}
