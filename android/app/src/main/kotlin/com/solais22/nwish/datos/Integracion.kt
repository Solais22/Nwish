package com.solais22.nwish.datos

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build

/** Lo que Nwish necesita saber de las apps con las que trabaja (Amaranto y el módulo OCR). */
object Integracion {
    const val PAQUETE_AMARANTO = "com.amaranto.app"
    const val PAQUETE_OCR = "com.solais22.nwishocr"
    const val URL_OCR = "https://github.com/Solais22/Nwish-OCR/releases"
    const val URL_REPOSITORIO = "https://github.com/Solais22/Nwish"

    /** Acción que Amaranto envía para convertir un PDF; el PDF va en `data`. */
    const val ACCION_PDF_A_WORD = "com.solais22.nwish.action.PDF_A_WORD"
    const val EXTRA_MODO = "modo"
    const val EXTRA_CODIGO = "codigo"
    const val EXTRA_MENSAJE = "mensaje"
    const val EXTRA_PAGINAS = "paginas"
    const val CODIGO_RECHAZADO = "E_RECHAZADO"
    const val CODIGO_CANCELADO = "E_CANCELADO"

    /** Versión del contrato entre apps; Amaranto la lee del manifiesto de Nwish. */
    const val PROTOCOLO = 1

    /** ¿Está instalada la app [paquete]? */
    fun instalada(contexto: Context, paquete: String): Boolean = try {
        val pm = contexto.packageManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageInfo(paquete, PackageManager.PackageInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(paquete, 0)
        }
        true
    } catch (e: PackageManager.NameNotFoundException) {
        false
    }

    /** ¿Está firmada la app [paquete] con la misma clave que Nwish? */
    fun mismaFirma(contexto: Context, paquete: String): Boolean = try {
        @Suppress("DEPRECATION")
        contexto.packageManager.checkSignatures(contexto.packageName, paquete) == PackageManager.SIGNATURE_MATCH
    } catch (e: Exception) {
        false
    }
}
