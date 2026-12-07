package com.solais22.nwish

import com.solais22.nwish.datos.Convertidos
import com.solais22.nwish.motor.Avance
import com.solais22.nwish.motor.Etapa
import com.solais22.nwish.motor.Resultado
import com.solais22.nwish.motor.TipoBloque
import com.solais22.nwish.ui.DisposicionMiniatura
import com.solais22.nwish.ui.resumenDeAvance
import com.solais22.nwish.ui.tamanoLegible
import com.solais22.nwish.ui.textoDeEtapa
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NwishTest {
    @Test
    fun elResultadoCorrectoSeLeeDelJson() {
        val r = Resultado.desdeJson(
            """{"ok":true,"codigo":null,"mensaje":"","paginas":12,"tablas":3,"imagenes":5,"escaneadas":0,"avisos":["uno","dos"]}""",
        )
        assertTrue(r.correcto)
        assertEquals(12, r.paginas)
        assertEquals(listOf("uno", "dos"), r.avisos)
        assertEquals(null, r.codigo)
    }

    @Test
    fun elCifradoPideContrasena() {
        val r = Resultado.desdeJson(
            """{"ok":false,"codigo":"E006","mensaje":"falta","paginas":0,"tablas":0,"imagenes":0,"escaneadas":0,"avisos":[]}""",
        )
        assertFalse(r.correcto)
        assertTrue(r.pideContrasena)
    }

    @Test
    fun unJsonRotoDaUnFalloSinLanzar() {
        assertFalse(Resultado.desdeJson("no es json").correcto)
        assertFalse(Resultado.desdeJson(null).correcto)
    }

    @Test
    fun elAvanceSumaTablasEImagenesPorPagina() {
        var a = Avance()
        a = a.con(Etapa.ARMANDO, 1, 4, listOf(TipoBloque.TITULO, TipoBloque.TABLA))
        a = a.con(Etapa.ARMANDO, 2, 4, listOf(TipoBloque.IMAGEN, TipoBloque.TABLA))
        assertEquals(2, a.tablas)
        assertEquals(1, a.imagenes)
        assertEquals(2, a.pagina)
        assertEquals("Armando la página 2", textoDeEtapa(a))
        assertEquals("2 de 4 · 2 tablas · 1 imagen", resumenDeAvance(a))
    }

    @Test
    fun laFraccionCreceYTerminaEnUno() {
        val inicio = Avance(etapa = Etapa.ARMANDO, pagina = 0, total = 10).fraccion
        val medio = Avance(etapa = Etapa.ARMANDO, pagina = 5, total = 10).fraccion
        val fin = Avance(etapa = Etapa.ARMANDO, pagina = 10, total = 10).fraccion
        assertTrue(inicio < medio && medio < fin)
        assertEquals(1f, Avance(etapa = Etapa.LISTO).fraccion, 0f)
    }

    @Test
    fun laMiniaturaEncogeCuandoNoCabe() {
        val muchos = List(10) { TipoBloque.TABLA }
        val reparto = DisposicionMiniatura.repartir(muchos, 330f)
        val ultimo = reparto.last()
        assertTrue(ultimo.first + ultimo.second <= 330.01f)
        val pocos = DisposicionMiniatura.repartir(listOf(TipoBloque.TITULO), 330f)
        assertEquals(DisposicionMiniatura.alturaNatural(TipoBloque.TITULO), pocos[0].second, 0f)
    }

    @Test
    fun elNombreDelWordSalePorElPdf() {
        assertEquals("informe", Convertidos.nombreBase("informe.pdf"))
        assertEquals("a_b", Convertidos.nombreBase("a/b.pdf"))
        assertEquals("documento", Convertidos.nombreBase(".pdf"))
    }

    @Test
    fun elTamanoSeEscribeLegible() {
        assertEquals("900 B", tamanoLegible(900))
        assertEquals("2 KB", tamanoLegible(2048))
    }
}
