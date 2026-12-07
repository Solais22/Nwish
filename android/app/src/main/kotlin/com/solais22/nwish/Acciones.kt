package com.solais22.nwish

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import com.solais22.nwish.datos.Convertidos
import com.solais22.nwish.datos.Integracion
import java.io.File

/** Tipo MIME de un .docx. */
const val MIME_DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"

/** Abre un Word convertido: en Amaranto si está instalado, y si no en la app que el usuario elija. */
fun abrirWord(contexto: Context, archivo: File) {
    val uri = Convertidos(contexto).uriDe(archivo)
    val base = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, MIME_DOCX)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    if (Integracion.instalada(contexto, Integracion.PAQUETE_AMARANTO)) {
        val enAmaranto = Intent(base).setPackage(Integracion.PAQUETE_AMARANTO)
        try {
            contexto.startActivity(enAmaranto)
            return
        } catch (e: ActivityNotFoundException) {
            // Amaranto no abre este tipo: se ofrece el selector normal.
        }
    }
    lanzarSelector(contexto, base, "Abrir con")
}

/** Comparte un Word convertido con otra app. */
fun compartirWord(contexto: Context, archivo: File) {
    val uri = Convertidos(contexto).uriDe(archivo)
    val envio = Intent(Intent.ACTION_SEND)
        .setType(MIME_DOCX)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    lanzarSelector(contexto, envio, "Compartir con")
}

/** Abre una página web en el navegador. */
fun abrirEnlace(contexto: Context, direccion: String) {
    val intento = Intent(Intent.ACTION_VIEW, Uri.parse(direccion)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        contexto.startActivity(intento)
    } catch (e: ActivityNotFoundException) {
        // Sin navegador no hay nada más que hacer.
    }
}

private fun lanzarSelector(contexto: Context, intento: Intent, titulo: String) {
    val selector = Intent.createChooser(intento, titulo).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        contexto.startActivity(selector)
    } catch (e: ActivityNotFoundException) {
        // Ninguna app puede con este archivo.
    }
}
