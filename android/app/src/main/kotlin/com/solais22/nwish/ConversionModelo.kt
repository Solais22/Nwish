package com.solais22.nwish

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import com.solais22.nwish.datos.Convertidos
import com.solais22.nwish.motor.Avance
import com.solais22.nwish.motor.Etapa
import com.solais22.nwish.motor.Motor
import com.solais22.nwish.motor.Observador
import com.solais22.nwish.motor.Resultado
import com.solais22.nwish.motor.TipoBloque
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Estado de la pantalla de conversión. */
sealed interface EstadoConversion {
    data object Inactivo : EstadoConversion

    /** Convirtiendo [nombre]; [avance] trae la etapa, la página y la miniatura. */
    data class Trabajando(val nombre: String, val avance: Avance) : EstadoConversion

    /** Terminó bien: [salida] es el .docx y [resultado] el reporte del motor. */
    data class Listo(val nombre: String, val salida: File, val resultado: Resultado) : EstadoConversion

    /** Falló; si [Resultado.pideContrasena], se muestra el campo de contraseña. */
    data class Fallo(val nombre: String, val uri: Uri, val resultado: Resultado) : EstadoConversion
}

/** Lleva una conversión: copia el PDF, llama al motor en un hilo aparte y publica el avance. */
class ConversionModelo(app: Application) : AndroidViewModel(app) {
    private val convertidos = Convertidos(app)
    private val _estado = MutableStateFlow<EstadoConversion>(EstadoConversion.Inactivo)
    val estado: StateFlow<EstadoConversion> = _estado.asStateFlow()

    /** Número de la conversión en curso; una cancelación (o una nueva) invalida a la anterior. */
    @Volatile private var generacion = 0

    /** Empieza a convertir [uri]. [modo]: 0 = fiel, 1 = limpio. */
    fun iniciar(uri: Uri, modo: Int, contrasena: String?) {
        val miGeneracion = ++generacion
        val nombre = nombreDe(uri)
        _estado.value = EstadoConversion.Trabajando(nombre, Avance())
        Thread({ convertir(miGeneracion, uri, nombre, modo, contrasena) }, "nwish-conversion").start()
    }

    /** Deja de mostrar la conversión en curso. El motor termina su trabajo, pero se ignora. */
    fun cancelar() {
        generacion++
        _estado.value = EstadoConversion.Inactivo
    }

    private fun convertir(mia: Int, uri: Uri, nombre: String, modo: Int, contrasena: String?) {
        val contexto = getApplication<Application>()
        val copia = File(contexto.cacheDir, "entrada-$mia.pdf")
        val salida = convertidos.nuevoDestino(nombre)
        val resultado = try {
            contexto.contentResolver.openInputStream(uri).use { entrada ->
                requireNotNull(entrada) { "No se pudo abrir el PDF" }
                copia.outputStream().use { entrada.copyTo(it) }
            }
            val observador = object : Observador {
                override fun alProgreso(etapa: Int, pagina: Int, total: Int, bloques: ByteArray) {
                    if (mia != generacion) return
                    val tipos = bloques.map { TipoBloque.desde(it) }
                    val actual = _estado.value
                    if (actual is EstadoConversion.Trabajando) {
                        _estado.value = actual.copy(
                            avance = actual.avance.con(Etapa.desde(etapa), pagina, total, tipos),
                        )
                    }
                }
            }
            Resultado.desdeJson(
                Motor.convertir(copia.absolutePath, salida.absolutePath, contrasena, modo, observador),
            )
        } catch (e: Exception) {
            Resultado.fallo(e.message ?: "No se pudo leer el PDF", "E001")
        } catch (e: UnsatisfiedLinkError) {
            Resultado.fallo("No se pudo cargar el motor de Nwish", "E000")
        } finally {
            copia.delete()
        }
        if (mia != generacion) {
            salida.delete()
            return
        }
        _estado.value = if (resultado.correcto) {
            EstadoConversion.Listo(nombre, salida, resultado)
        } else {
            salida.delete()
            EstadoConversion.Fallo(nombre, uri, resultado)
        }
    }

    private fun nombreDe(uri: Uri): String {
        val contexto = getApplication<Application>()
        val consultado = try {
            contexto.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        } catch (e: Exception) {
            null
        }
        return consultado ?: uri.lastPathSegment?.substringAfterLast('/') ?: "documento.pdf"
    }
}
