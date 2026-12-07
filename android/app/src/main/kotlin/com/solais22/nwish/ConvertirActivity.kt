package com.solais22.nwish

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.solais22.nwish.datos.Ajustes
import com.solais22.nwish.datos.Convertidos
import com.solais22.nwish.datos.Integracion
import com.solais22.nwish.ui.PantallaConversion

/**
 * Puerta de entrada para otras apps (Amaranto): reciben un PDF en `data`, lo convierte con la
 * misma pantalla de conversión y devuelve la dirección del .docx como resultado. Solo la pueden
 * llamar apps firmadas con la misma clave (permiso de firma en el manifiesto).
 */
class ConvertirActivity : ComponentActivity() {
    private val modelo: ConversionModelo by viewModels()
    private val ajustes by lazy { Ajustes(this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val pdf: Uri? = intent.data
        if (intent.action != Integracion.ACCION_PDF_A_WORD || pdf == null) {
            terminarSinResultado(Integracion.CODIGO_CANCELADO, "Falta el PDF que convertir")
            return
        }
        if (!ajustes.aceptarEncargos) {
            terminarSinResultado(Integracion.CODIGO_RECHAZADO, "Nwish no acepta encargos de otras apps")
            return
        }
        if (savedInstanceState == null) {
            val modo = when (intent.getStringExtra(Integracion.EXTRA_MODO)) {
                "fiel" -> Ajustes.MODO_FIEL
                "limpio" -> Ajustes.MODO_LIMPIO
                else -> ajustes.modo
            }
            modelo.iniciar(pdf, modo, null)
        }
        setContent {
            val estado by modelo.estado.collectAsStateWithLifecycle()
            PantallaConversion(
                estado = estado,
                textoAbrir = "Volver a Amaranto",
                alAbrir = { listo ->
                    val uri = Convertidos(this).uriDe(listo.salida)
                    val resultado = Intent()
                        .setData(uri)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        .putExtra(Integracion.EXTRA_PAGINAS, listo.resultado.paginas)
                    setResult(Activity.RESULT_OK, resultado)
                    finish()
                },
                alCompartir = { compartirWord(this, it.salida) },
                alReintentar = { fallo, contrasena -> modelo.iniciar(fallo.uri, ajustes.modo, contrasena) },
                alCancelar = {
                    modelo.cancelar()
                    terminarSinResultado(Integracion.CODIGO_CANCELADO, "Conversión cancelada")
                },
                alVolver = {
                    val fallo = estado as? EstadoConversion.Fallo
                    modelo.cancelar()
                    terminarSinResultado(
                        fallo?.resultado?.codigo ?: Integracion.CODIGO_CANCELADO,
                        fallo?.resultado?.mensaje ?: "Conversión cancelada",
                    )
                },
            )
        }
    }

    private fun terminarSinResultado(codigo: String, mensaje: String) {
        setResult(
            Activity.RESULT_CANCELED,
            Intent().putExtra(Integracion.EXTRA_CODIGO, codigo).putExtra(Integracion.EXTRA_MENSAJE, mensaje),
        )
        finish()
    }
}
