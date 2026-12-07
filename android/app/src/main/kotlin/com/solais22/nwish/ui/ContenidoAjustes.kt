package com.solais22.nwish.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight

/** Estado que la pantalla de ajustes necesita para dibujarse. */
data class EstadoAjustes(
    val modo: Int,
    val aceptarEncargos: Boolean,
    val ocrInstalado: Boolean,
    val amarantoInstalado: Boolean,
    val firmaVerificada: Boolean,
    val version: String,
)

/** Contenido de la pestaña de ajustes. */
@Composable
fun ContenidoAjustes(
    estado: EstadoAjustes,
    alCambiarModo: (Int) -> Unit,
    alCambiarEncargos: (Boolean) -> Unit,
    alDescargarOcr: () -> Unit,
    alAbrirRepositorio: () -> Unit,
) {
    Text(
        "Ajustes",
        color = Vidrio.SobreOscuro,
        fontSize = Letras.Titulo,
        fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(horizontal = Medidas.S),
    )
    Column {
        Etiqueta("Conversión")
        SelectorDoble(
            primera = "Fiel",
            detallePrimera = "Como el PDF",
            segunda = "Limpio",
            detalleSegunda = "Editable",
            seleccionada = estado.modo,
            alElegir = alCambiarModo,
        )
    }
    Column {
        Etiqueta("Módulos")
        Column(modifier = Modifier.fillMaxWidth().cristal()) {
            FilaAjuste("Nwish OCR") {
                if (estado.ocrInstalado) {
                    Text("Instalado", color = Vidrio.Atenuado, fontSize = Letras.Texto)
                } else {
                    Box(
                        modifier = Modifier
                            .background(Vidrio.SobreOscuro, RoundedCornerShape(Medidas.Pastilla))
                            .clickable(onClick = alDescargarOcr)
                            .padding(horizontal = Medidas.M, vertical = Medidas.S),
                    ) {
                        Text("Descargar", color = Vidrio.Tinta, fontSize = Letras.Texto, fontWeight = FontWeight.Medium)
                    }
                }
            }
            Divisor()
            FilaAjuste("Estado") {
                Text(
                    if (estado.ocrInstalado) "Listo para usar" else "No instalado",
                    color = Vidrio.Atenuado,
                    fontSize = Letras.Texto,
                )
            }
        }
    }
    Column {
        Etiqueta("Integración")
        Column(modifier = Modifier.fillMaxWidth().cristal()) {
            FilaAjuste("Encargos de Amaranto") {
                Interruptor(estado.aceptarEncargos, alCambiarEncargos)
            }
            Divisor()
            FilaAjuste("Amaranto") {
                Text(
                    if (estado.amarantoInstalado) "Instalado" else "No instalado",
                    color = Vidrio.Atenuado,
                    fontSize = Letras.Texto,
                )
            }
            Divisor()
            FilaAjuste("Firma verificada") {
                Text(
                    if (estado.firmaVerificada) "Sí" else "No",
                    color = if (estado.firmaVerificada) Vidrio.Verde else Vidrio.Atenuado,
                    fontSize = Letras.Texto,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
    }
    Column {
        Etiqueta("Acerca de")
        Column(modifier = Modifier.fillMaxWidth().cristal()) {
            FilaAjuste("Versión") {
                Text(estado.version, color = Vidrio.Atenuado, fontSize = Letras.Texto)
            }
            Divisor()
            FilaAjuste("Licencia") {
                Text("Apache 2.0", color = Vidrio.Atenuado, fontSize = Letras.Texto)
            }
            Divisor()
            FilaAjuste("Repositorio", alPulsar = alAbrirRepositorio) {
                Text("GitHub", color = Vidrio.Atenuado, fontSize = Letras.Texto)
            }
        }
    }
    Text(
        "Todo ocurre en tu teléfono. Nwish no usa internet para convertir.",
        color = Vidrio.MuyAtenuado,
        fontSize = Letras.Pequena,
        modifier = Modifier.padding(horizontal = Medidas.S),
    )
}

@Composable
private fun Divisor() {
    Box(
        modifier = Modifier
            .padding(horizontal = Medidas.M)
            .fillMaxWidth()
            .height(Medidas.BordeFino)
            .background(Color(0x40FFFFFF)),
    )
}
