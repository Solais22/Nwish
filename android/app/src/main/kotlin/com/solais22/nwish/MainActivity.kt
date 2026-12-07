package com.solais22.nwish

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.solais22.nwish.datos.Ajustes
import com.solais22.nwish.datos.Convertidos
import com.solais22.nwish.datos.Integracion
import com.solais22.nwish.ui.ContenidoAjustes
import com.solais22.nwish.ui.EstadoAjustes
import com.solais22.nwish.ui.PantallaConversion
import com.solais22.nwish.ui.PantallaInicio
import com.solais22.nwish.ui.Pestana

/** Pantalla principal: inicio, ajustes y conversión de un PDF elegido o recibido de otra app. */
class MainActivity : ComponentActivity() {
    private val modelo: ConversionModelo by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) recibirPdf(intent)
        setContent { Raiz(modelo) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        recibirPdf(intent)
    }

    /** Si otra app abrió Nwish con un PDF (ver o compartir), se convierte de una vez. */
    private fun recibirPdf(intento: Intent) {
        val uri: Uri? = when (intento.action) {
            Intent.ACTION_VIEW -> intento.data
            Intent.ACTION_SEND -> @Suppress("DEPRECATION") intento.getParcelableExtra(Intent.EXTRA_STREAM)
            else -> null
        }
        if (uri != null) modelo.iniciar(uri, Ajustes(this).modo, null)
    }
}

@Composable
private fun Raiz(modelo: ConversionModelo) {
    val contexto = LocalContext.current
    val ajustes = remember { Ajustes(contexto) }
    val convertidos = remember { Convertidos(contexto) }
    val estado by modelo.estado.collectAsStateWithLifecycle()
    var pestana by remember { mutableStateOf(Pestana.INICIO) }
    var modo by remember { mutableStateOf(ajustes.modo) }
    var encargos by remember { mutableStateOf(ajustes.aceptarEncargos) }

    val elegirPdf = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) modelo.iniciar(uri, modo, null)
    }

    if (estado !is EstadoConversion.Inactivo) {
        PantallaConversion(
            estado = estado,
            textoAbrir = "Abrir el Word",
            alAbrir = { abrirWord(contexto, it.salida) },
            alCompartir = { compartirWord(contexto, it.salida) },
            alReintentar = { fallo, contrasena -> modelo.iniciar(fallo.uri, modo, contrasena) },
            alCancelar = modelo::cancelar,
            alVolver = modelo::cancelar,
        )
        return
    }

    val ocrInstalado = Integracion.instalada(contexto, Integracion.PAQUETE_OCR)
    val amarantoInstalado = Integracion.instalada(contexto, Integracion.PAQUETE_AMARANTO)
    PantallaInicio(
        pestana = pestana,
        recientes = convertidos.recientes(),
        ocrInstalado = ocrInstalado,
        alElegirPdf = { elegirPdf.launch(arrayOf("application/pdf")) },
        alAbrirReciente = { abrirWord(contexto, it) },
        alAnadirOcr = { abrirEnlace(contexto, Integracion.URL_OCR) },
        alCambiarPestana = { pestana = it },
    ) {
        ContenidoAjustes(
            estado = EstadoAjustes(
                modo = modo,
                aceptarEncargos = encargos,
                ocrInstalado = ocrInstalado,
                amarantoInstalado = amarantoInstalado,
                firmaVerificada = amarantoInstalado &&
                    Integracion.mismaFirma(contexto, Integracion.PAQUETE_AMARANTO),
                version = BuildConfig.VERSION_NAME,
            ),
            alCambiarModo = { modo = it; ajustes.modo = it },
            alCambiarEncargos = { encargos = it; ajustes.aceptarEncargos = it },
            alDescargarOcr = { abrirEnlace(contexto, Integracion.URL_OCR) },
            alAbrirRepositorio = { abrirEnlace(contexto, Integracion.URL_REPOSITORIO) },
        )
    }
}
