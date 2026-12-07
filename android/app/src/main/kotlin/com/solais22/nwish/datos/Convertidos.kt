package com.solais22.nwish.datos

import android.content.Context
import android.net.Uri
import androidx.core.content.FileProvider
import java.io.File

/** Carpeta privada donde quedan los Word convertidos, y su lista de recientes. */
class Convertidos(private val contexto: Context) {
    private val carpeta: File
        get() = File(contexto.filesDir, "convertidos").also { it.mkdirs() }

    /** Archivo de salida para [nombrePdf], sin pisar uno que ya exista. */
    fun nuevoDestino(nombrePdf: String): File {
        val base = nombreBase(nombrePdf)
        var candidato = File(carpeta, "$base.docx")
        var n = 2
        while (candidato.exists()) {
            candidato = File(carpeta, "$base ($n).docx")
            n++
        }
        return candidato
    }

    /** Los Word convertidos, del más reciente al más antiguo. */
    fun recientes(maximo: Int = 20): List<File> =
        carpeta.listFiles { f -> f.isFile && f.extension == "docx" }
            .orEmpty()
            .sortedByDescending { it.lastModified() }
            .take(maximo)

    /** Dirección compartible del archivo (para abrirlo en otra app). */
    fun uriDe(archivo: File): Uri =
        FileProvider.getUriForFile(contexto, "${contexto.packageName}.archivos", archivo)

    companion object {
        /** Nombre sin la extensión .pdf y sin caracteres que no valen en un archivo. */
        fun nombreBase(nombrePdf: String): String {
            val sinExtension = nombrePdf.substringBeforeLast('.', nombrePdf)
            val limpio = sinExtension.replace(Regex("[\\\\/:*?\"<>|]"), "_").trim()
            return limpio.ifEmpty { "documento" }
        }
    }
}
