//! VERA (v0.41): tercer paso de la conversión.
//!
//! Tres pasos: 1) convertir (extraer del PDF), 2) reconstruir (el
//! Word en su primera versión), 3) comparar/alinear (ESTE módulo):
//! el motor pone el Word encima del PDF como una hoja transparente
//! y compara elemento por elemento. Cada elemento tiene un VALOR —
//! color, posición, tamaño, cómo está acomodado — en la capa PDF y
//! en la capa Word; si está en un sitio en el PDF y en otro en el
//! Word, el motor lo mueve para que queden lo más parecidos posible.
//!
//! Se compara la geometría DECLARADA (lo que el motor escribió en
//! el .docx, re-leyéndolo del ZIP), no píxeles renderizados: el
//! motor no pinta nada, trabaja con números. El ajuste ocurre ANTES
//! de entregar: el .docx final ya es el ajustado.
//!
//! Reglas del comparador (generales, nunca parches para un documento):
//! - Empareja elementos PDF↔Word por posición + tamaño + color
//!   JUNTOS. Si hay ambigüedad (dos elementos parecidos y cercanos)
//!   NO mueve nada.
//! - Solo ajusta cuando el MODELO se desvía del PDF. Si el modelo ya
//!   es el PDF y lo que se desvía es lo declarado (el escritor recorta
//!   o escala a propósito: una banda que rebasa por arriba, una tabla
//!   más ancha que el área útil, una imagen en línea topada al ancho),
//!   no se pelea con el escritor: se cuenta como desviación del
//!   escritor y se deja como está.
//! - (v0.64, R38; orden del usuario 2026-12-12) 3 comprobaciones
//!   por conversión: VERA analiza → el motor reacomoda según el
//!   análisis → VERA segundo análisis → el motor corrige → VERA
//!   análisis final → el motor hace el último ajuste → se escribe
//!   el .docx. Guarda de convergencia: si la medición tras una
//!   ronda empeora respecto a la anterior, esa ronda se revierte
//!   y se entrega el estado mejor medido; el último ajuste se
//!   verifica con una medición de seguridad (sin corregir más) y
//!   también se revierte si empeora. Nunca se entrega peor que el
//!   borrador mejor medido.
//! - (v0.65, R41/R42; orden del usuario 2026-12-12) VERA aprende a
//!   medir RELACIONES, no solo elementos sueltos: capas (qué fondo
//!   debe ir detrás de qué texto) y pertenencia (qué etiqueta vive
//!   dentro/sobre qué figura), con la matemática propia de
//!   `relaciones.rs` (IoU, contención, grafo contiene/detrás/
//!   pertenece/después con detección de contradicciones y confianza
//!   probabilística; sin librerías). El motor corrige dentro de las
//!   3 rondas: un fondo grande delante del texto que contiene pasa
//!   detrás (behindDoc=1) y una etiqueta suelta de figura se ata a
//!   su figura como cuadro anclado en su posición relativa. Si la
//!   relación es ambigua o contradictoria, no se mueve nada.
//! - (v0.74, R64; secuencia del usuario 2026-12-13) VERA
//!   SEMÁNTICA: además de geometría y relaciones, VERA mide el
//!   TIPO de cada elemento (qué es, no solo dónde está) y puede
//!   ordenar REINTERPRETACIÓN al motor dentro de las 3 rondas:
//!   una rejilla de diagrama que no es tabla se disuelve en
//!   cuadros anclados + espaciador (R65) y un texto suelto que
//!   pertenece a una forma entra en su txbxContent (R66). Cada
//!   desviación semántica pesa 20 pt en la métrica de
//!   convergencia; ante ambigüedad VERA se abstiene (cuenta la
//!   abstención, no corrige) y la guarda de convergencia
//!   revierte la ronda si la medición siguiente empeora.
//! - Si algo falla (no se escribe o no se relee el borrador), el
//!   fallback es el borrador sin ajustar: el comparador NUNCA hace
//!   fallar una conversión.
//! - Aplica a todo: franjas (bandas), imágenes, tablas, textos,
//!   figuras. Las imágenes en línea y los cuadros de texto solo se
//!   VERIFICAN en esta versión (su geometría la fija el escritor o
//!   una fórmula de la reconstrucción; moverlas a ciegas las
//!   descolocaría): quedan contadas y pendientes de la v0.42.
//!
//! Límites honestos (dichos al usuario el 2026-12-04): el motor
//! compara la geometría declarada, no dónde Word dibuja al final
//! (Word puede mover el texto fluido al paginar); el texto fluido no
//! se puede clavar en una posición exacta sin romper que sea editable
//! (solo se ajustan su sangría y su espaciado declarado); la posición
//! de página de una tabla la fija el flujo (solo se ajustan su
//! sangría y sus anchos de columna); y la página Word donde cae un
//! ancla la decide la paginación, no la geometría declarada.

use crate::documento_logico::{Bloque, DocumentoSalida, Estilo, ParrafoTexto};
use crate::relaciones::{confianza_correspondencia, GrafoRelaciones, Rect, Relacion};
use crate::pdf_entrada::{Fragmento, PaginaExtraida, PdfLeido};
use quick_xml::events::Event;
use crate::config::Config;
use quick_xml::Reader;
use std::collections::HashMap;
use std::io::Cursor;

// (v0.42) Los umbrales del comparador viven en `Config`
// (`comparador_*`): tolerancia de posición/tamaño al emparejar (lo
// declarado y lo medido coinciden casi al EMU si es el mismo
// elemento), desviación mínima para ajustar (por debajo es redondeo),
// desviación mínima para inventar/corregir una sangría, máximo de
// pasadas comparar→ajustar→volver a medir y tope de una corrección
// en una pasada (nunca un salto grande, que delataría un
// emparejamiento equivocado).

/// Resumen del trabajo del comparador (va al reporte y al log).
#[derive(Debug, Default)]
pub struct ResumenComparador {
    /// Rondas de comprobación ejecutadas (v0.64: 3).
    pub pasadas: usize,
    /// Elementos comparados en la ÚLTIMA pasada (por tipo).
    pub comparados_ancla: usize,
    pub comparados_parrafo: usize,
    pub comparados_tabla: usize,
    pub comparados_inline: usize,
    /// Elementos ajustados en TOTAL (suman las pasadas, por tipo).
    pub ajustados_ancla: usize,
    pub ajustados_parrafo: usize,
    pub ajustados_tabla: usize,
    pub ajustados_color: usize,
    /// Emparejamientos ambiguos en la última pasada (no se movió nada).
    pub ambiguos: usize,
    /// Elementos del Word sin correspondencia en el PDF (última pasada).
    pub sin_correspondencia: usize,
    /// Desviaciones del escritor en la última pasada (lo declarado
    /// difiere del PDF pero el modelo ya es el PDF: recorte o escalado
    /// a propósito, sin ajuste).
    pub desviacion_escritor: usize,
    /// Suma de los desplazamientos aplicados (pt), para la media.
    pub desplazamiento_total_pt: f32,
    /// Mayor desplazamiento aplicado (pt).
    pub desplazamiento_max_pt: f32,
    /// Solapes entre anclas resueltos por el pase de solapes (v0.43,
    /// punto 3): anclas movidas o degradadas a línea por solaparse.
    pub solapes_ancla: usize,
    /// (v0.58) Huecos verticales medidos en la última pasada:
    /// pares de elementos consecutivos comparados y desviaciones.
    pub comparados_hueco: usize,
    pub desviaciones_hueco: usize,
    /// (v0.58) Desviaciones de hueco de la última pasada, en orden
    /// de documento (tope 50).
    pub huecos: Vec<DesviacionHueco>,
    /// (v0.61, R22) Desviaciones de contención de la última pasada:
    /// relaciones entre elementos (texto dentro de su forma, fondo
    /// sin duplicar, dos columnas) que la geometría suelta no ve.
    /// Solo informe, como los huecos: la corrección pertenece a la
    /// reconstrucción, no a VERA.
    pub desviaciones_contencion: usize,
    pub contencion: Vec<DesviacionContencion>,
    /// Algo falló y se entregó el borrador sin ajustar (el motivo).
    pub fallo: Option<String>,
    /// (v0.64, R39) Huecos verticales corregidos en total (el motor
    /// movió el espacio-antes del elemento siguiente).
    pub ajustados_hueco: usize,
    /// (v0.64, R38) Suma de |hueco DOCX − hueco PDF| de los pares
    /// comparados en la última medición (pt): parte de la métrica
    /// de convergencia del bucle.
    pub suma_desviacion_hueco_pt: f32,
    /// (v0.64, R38) Registro por ronda de comprobación, en orden.
    pub rondas: Vec<RondaVera>,
    /// (v0.64, R38) Ronda cuyo reacomodo se revirtió por empeorar
    /// la medición siguiente, si pasó.
    pub ronda_revertida: Option<usize>,
    /// (v0.64, R38) La medición de seguridad del último ajuste se
    /// ejecutó y el ajuste se quedó (no empeoró).
    pub verificacion_final_ok: bool,
    /// (v0.65, R41) Fondos grandes delante del texto que contienen,
    /// medidos en la última pasada (relación de capa rota).
    pub desviaciones_capa: usize,
    /// (v0.65, R41) Fondos pasados detrás en total (el motor
    /// corrigió la capa dentro de las rondas).
    pub ajustados_capa: usize,
    /// (v0.65, R42) Etiquetas de figura sueltas en el flujo,
    /// medidas en la última pasada (pertenencia rota).
    pub etiquetas_sueltas: usize,
    /// (v0.65, R42) Etiquetas atadas a su figura en total.
    pub ajustados_etiqueta: usize,
    /// (v0.65) Contradicciones del grafo de relaciones en la última
    /// pasada (ciclos de capa/orden, pertenencia doble): sobre esos
    /// nodos el motor se abstiene.
    pub contradicciones_grafo: usize,
    /// (v0.66, R45) Desviaciones de tipo: trazos vectoriales del PDF
    /// representados como imagen rasterizada en el borrador
    /// (Bloque::Dibujo). La posición puede ser correcta y aun así
    /// es desviación: se perdió la editabilidad de la forma.
    pub desviaciones_tipo: usize,
    /// (v0.74, R64) Desviaciones semánticas de la última pasada:
    /// elementos cuyo TIPO en el modelo no es el que el PDF
    /// muestra (rejilla de diagrama como tabla, texto suelto que
    /// pertenece a una forma). Incluye las abstenciones.
    pub desviaciones_semanticas: usize,
    /// (v0.74, R64) Detalle de las desviaciones semánticas de la
    /// última pasada (tope 50).
    pub semanticas: Vec<DesviacionSemantica>,
    /// (v0.74, R64) Reinterpretaciones aplicadas en total (el
    /// motor reclasificó el elemento tras la orden de VERA).
    pub reinterpretaciones: usize,
    /// (v0.74, R64) Abstenciones semánticas de la última pasada:
    /// desviación detectada pero ambigua o sin guarda suficiente;
    /// no se corrigió nada.
    pub abstenciones_semanticas: usize,
}

/// Una desviación semántica (v0.74, R64): el elemento está en su
/// sitio pero es de otro tipo en el PDF (una rejilla de diagrama
/// no es una tabla de datos; un nombre suelto es el texto de su
/// forma). VERA la comunica como orden de reinterpretación; si
/// la guarda no se cumple, queda como abstención declarada.
#[derive(Debug, Clone)]
pub struct DesviacionSemantica {
    /// Clase: "tabla que no es tabla", "texto que pertenece a
    /// una forma".
    pub kind: &'static str,
    /// Elemento afectado y, si se abstuvo, el motivo.
    pub texto: String,
    /// Página del PDF (0 = el modelo no la conserva).
    pub pagina_pdf: usize,
}

/// Una ronda de comprobación VERA (v0.64, R38): lo que el análisis
/// encontró y lo que el motor reacomodó tras él.
#[derive(Debug, Clone, Default)]
pub struct RondaVera {
    pub ronda: usize,
    pub comparados: usize,
    /// Ajustes que el análisis pidió en esta ronda.
    pub ajustes_pendientes: usize,
    pub desviaciones_hueco: usize,
    pub suma_desviacion_hueco_pt: f32,
    pub desviaciones_contencion: usize,
    /// (v0.65) Capas rotas + etiquetas sueltas de la ronda.
    pub desviaciones_relacion: usize,
    /// (v0.74, R64) Desviaciones semánticas de la ronda.
    pub desviaciones_semanticas: usize,
    /// Métrica total de desviación de la ronda (menor = mejor).
    pub metrica_pt: f32,
    /// Ajustes que el motor aplicó tras este análisis.
    pub aplicados: usize,
}

/// Una desviación de contención (v0.61, R22): una relación entre
/// elementos del PDF que el DOCX rompe (el texto de un panel sale
/// suelto, un fondo va delante del texto, un fondo de fila de tabla
/// se duplica como forma, las dos columnas se pierden).
#[derive(Debug, Clone)]
pub struct DesviacionContencion {
    /// Clase: "texto fuera de su forma", "fondo delante del texto",
    /// "fondo duplicado", "dos columnas perdidas".
    pub kind: &'static str,
    /// Fragmento del texto o elemento afectado.
    pub texto: String,
    /// Página del PDF donde está.
    pub pagina_pdf: usize,
}

/// Una desviación de hueco vertical (v0.58): entre dos elementos
/// consecutivos, el hueco que pone el DOCX (después + antes +
/// sintéticos intermedios) difiere del hueco real del PDF en más
/// de la tolerancia. Solo informe: la corrección pertenece a la
/// reconstrucción, no a VERA.
#[derive(Debug, Clone)]
pub struct DesviacionHueco {
    /// Fragmento del elemento anterior (o "[imagen]").
    pub texto_a: String,
    /// Fragmento del elemento siguiente (o "[imagen]").
    pub texto_b: String,
    /// Hueco en el DOCX (pt).
    pub hueco_docx_pt: f32,
    /// Hueco real en el PDF (pt).
    pub hueco_pdf_pt: f32,
    /// Página del PDF (número original) donde están ambos.
    pub pagina_pdf: usize,
}

impl ResumenComparador {
    /// Elementos comparados en la última pasada (todos los tipos).
    pub fn comparados(&self) -> usize {
        self.comparados_ancla
            + self.comparados_parrafo
            + self.comparados_tabla
            + self.comparados_inline
    }

    /// Elementos ajustados en total (todos los tipos).
    pub fn ajustados(&self) -> usize {
        self.ajustados_ancla + self.ajustados_parrafo + self.ajustados_tabla + self.ajustados_color + self.ajustados_hueco + self.ajustados_capa + self.ajustados_etiqueta + self.reinterpretaciones
    }

    /// Desplazamiento medio por ajuste con desplazamiento (anclas,
    /// párrafos y tablas; los ajustes de color no desplazan nada).
    pub fn desplazamiento_medio_pt(&self) -> f32 {
        let n = self.ajustados_ancla + self.ajustados_parrafo + self.ajustados_tabla;
        if n == 0 {
            0.0
        } else {
            self.desplazamiento_total_pt / n as f32
        }
    }

    /// Una línea para el reporte y el log.
    pub fn como_texto(&self) -> String {
        if let Some(fallo) = &self.fallo {
            return format!(
                "VERA: no se pudo ajustar el borrador ({}); se entrega sin ajustar",
                fallo
            );
        }
        let mut s = format!(
            "VERA: {} pasada(s), {} elemento(s) comparados ({} anclas, {} párrafos, {} tablas, {} en línea); {} ajustado(s) ({} anclas, {} párrafos, {} tablas, {} colores), desplazamiento medio {:.1} pt (máx. {:.1} pt)",
            self.pasadas,
            self.comparados(),
            self.comparados_ancla,
            self.comparados_parrafo,
            self.comparados_tabla,
            self.comparados_inline,
            self.ajustados(),
            self.ajustados_ancla,
            self.ajustados_parrafo,
            self.ajustados_tabla,
            self.ajustados_color + self.ajustados_hueco,
            self.desplazamiento_medio_pt(),
            self.desplazamiento_max_pt
        );
        if self.ambiguos > 0 || self.sin_correspondencia > 0 || self.desviacion_escritor > 0 {
            s.push_str(&format!(
                "; sin mover: {} ambiguo(s), {} sin correspondencia, {} desviación(es) del escritor (recorte/escalado a propósito)",
                self.ambiguos, self.sin_correspondencia, self.desviacion_escritor
            ));
        }
        if self.solapes_ancla > 0 {
            s.push_str(&format!(
                "; solapes entre anclas resueltos: {}",
                self.solapes_ancla
            ));
        }
        s.push_str(&format!(
            "; huecos verticales: {} comparados, {} desviaciones",
            self.comparados_hueco, self.desviaciones_hueco
        ));
        // Traza de diagnóstico (NWISH_DEBUG_VERA=1): todas las
        // desviaciones, no solo las 3 primeras del informe.
        let tope = if std::env::var_os("NWISH_DEBUG_VERA").is_some() {
            usize::MAX
        } else {
            3
        };
        for h in self.huecos.iter().take(tope) {
            s.push_str(&format!(
                "; hueco «{}»→«{}»: DOCX {:.1} pt vs PDF {:.1} pt (p. {})",
                h.texto_a, h.texto_b, h.hueco_docx_pt, h.hueco_pdf_pt, h.pagina_pdf
            ));
        }
        if !self.rondas.is_empty() {
            let detalle: Vec<String> = self
                .rondas
                .iter()
                .map(|r| {
                    format!(
                        "R{}: {} ajuste(s) pedido(s), {} hueco(s), {} contención, {} relación(es), {} semántica(s), métrica {:.1} pt, {} aplicado(s)",
                        r.ronda,
                        r.ajustes_pendientes,
                        r.desviaciones_hueco,
                        r.desviaciones_contencion,
                        r.desviaciones_relacion,
                        r.desviaciones_semanticas,
                        r.metrica_pt,
                        r.aplicados
                    )
                })
                .collect();
            s.push_str(&format!("; rondas VERA [{}]", detalle.join(" → ")));
            if let Some(r) = self.ronda_revertida {
                s.push_str(&format!(
                    "; el reacomodo de la ronda {} se revirtió por empeorar la medición",
                    r
                ));
            } else if self.verificacion_final_ok {
                s.push_str("; último ajuste verificado sin empeorar");
            }
        }
        if self.desviaciones_capa > 0 || self.ajustados_capa > 0 {
            s.push_str(&format!(
                "; capas: {} fondo(s) delante, {} pasado(s) detrás",
                self.desviaciones_capa, self.ajustados_capa
            ));
        }
        if self.etiquetas_sueltas > 0 || self.ajustados_etiqueta > 0 {
            s.push_str(&format!(
                "; etiquetas de figura: {} suelta(s), {} atada(s) a su figura",
                self.etiquetas_sueltas, self.ajustados_etiqueta
            ));
        }
        if self.desviaciones_tipo > 0 {
            s.push_str(&format!(
                "; tipo: {} trazo(s) vectorial(es) como imagen (sin forma editable)",
                self.desviaciones_tipo
            ));
        }
        if self.contradicciones_grafo > 0 {
            s.push_str(&format!(
                "; grafo de relaciones: {} contradicción(es) (sin corregir esos nodos)",
                self.contradicciones_grafo
            ));
        }
        if self.desviaciones_semanticas > 0 || self.reinterpretaciones > 0 {
            s.push_str(&format!(
                "; semántica: {} desviación(es) de tipo, {} reinterpretación(es) aplicada(s), {} abstención(es)",
                self.desviaciones_semanticas,
                self.reinterpretaciones,
                self.abstenciones_semanticas
            ));
            for d in self.semanticas.iter().take(tope) {
                s.push_str(&format!("; {} «{}»", d.kind, d.texto));
            }
        }
        if self.desviaciones_contencion > 0 {
            s.push_str(&format!(
                "; contención: {} desviación(es)",
                self.desviaciones_contencion
            ));
            for d in self.contencion.iter().take(tope) {
                s.push_str(&format!(
                    "; {} «{}» (p. {})",
                    d.kind, d.texto, d.pagina_pdf
                ));
            }
        }
        s
    }
}

// ---------------------------------------------------------------------
// Geometría del Word, re-leída del borrador
// ---------------------------------------------------------------------

/// Un ancla (wp:anchor) del borrador: posición y tamaño declarados.
#[derive(Debug, Clone, Default)]
pub struct AnclaWord {
    pub x_pt: f32,
    pub y_pt: f32,
    pub ancho_pt: f32,
    pub alto_pt: f32,
    /// Nombre del docPr ("Imagen 12", "Dibujo 3", "Forma 5",
    /// "Cuadro de texto 2"): dice qué clase de ancla es.
    pub nombre: String,
    /// behindDoc=1: la forma va detrás del texto (una banda).
    pub detras: bool,
    /// Primer color de relleno (a:srgbClr) del ancla, si lo trae.
    pub color_relleno: Option<(u8, u8, u8)>,
    /// (v0.65, R41) El ancla trae relleno sólido de forma
    /// (a:solidFill antes de a:ln en su spPr), no solo borde: un
    /// marco sin relleno no tapa texto; un panel con relleno sí.
    /// Antes VERA tomaba el primer srgbClr como relleno y un marco
    /// de color parecía panel sólido.
    pub relleno_solido: bool,
    /// (v0.65, R41) relativeHeight declarado: el orden z entre
    /// anclas que se solapan (mayor pinta encima).
    pub altura_relativa: i64,
    /// Texto dentro de la forma (w:t de su txbxContent), si lo trae
    /// (v0.61, R22: contención texto-dentro-de-forma).
    pub texto: String,
    /// positionH/V con relativeFrom="page": los offsets son
    /// coordenadas de página y se pueden comparar con el PDF.
    /// Si no es de página, el ancla no se compara.
    pub relativo_pagina: bool,
}

impl AnclaWord {
    /// Clase de ancla según su nombre.
    pub fn clase(&self) -> &'static str {
        if self.nombre.starts_with("Imagen ") {
            "imagen"
        } else if self.nombre.starts_with("Dibujo ") {
            "dibujo"
        } else if self.nombre.starts_with("Racimo ") {
            "racimo"
        } else if self.nombre.starts_with("Forma ") {
            "forma"
        } else if self.nombre.starts_with("Cuadro de texto ") {
            "cuadro"
        } else {
            "?"
        }
    }
}

/// Un dibujo en línea (wp:inline) del borrador: tamaño declarado.
#[derive(Debug, Clone, Default)]
pub struct InlineWord {
    pub ancho_pt: f32,
    pub alto_pt: f32,
    pub nombre: String,
}

impl InlineWord {
    pub fn clase(&self) -> &'static str {
        clase_por_nombre(&self.nombre)
    }
}

/// Un párrafo de texto del borrador (de cuerpo, no portador).
#[derive(Debug, Clone, Default)]
pub struct ParrafoWord {
    /// Texto del párrafo (w:t unidos, sin los de cuadros de texto).
    pub texto: String,
    /// Estilo (pStyle): "Heading1", "Heading2", "Heading3" o None.
    pub estilo: Option<String>,
    /// Sangría izquierda declarada (w:ind w:left), en puntos.
    pub ind_izq_pt: Option<f32>,
    /// Sangría derecha declarada (w:ind w:right), en puntos.
    pub ind_der_pt: Option<f32>,
    /// Texto centrado (jc=center): su x no se mide por la izquierda.
    pub centrado: bool,
    /// Alineación a la derecha medida (jc=right).
    pub alineacion_derecha: bool,
}

/// Clase de un párrafo en la secuencia de flujo del borrador
/// (v0.58: medir huecos verticales). Texto e Imagen son elementos
/// reales (se comparan); el resto son sintéticos y su altura se
/// pliega en el hueco entre los dos reales que los rodean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFlujo {
    /// Párrafo de texto (con texto).
    Texto,
    /// Párrafo con imagen en línea (sin texto).
    Imagen,
    /// Párrafo mínimo sin texto (espaciador, salto de página).
    Espaciador,
    /// Portador de ancla (su corrida es de 1 pt).
    PortadorAncla,
    /// Párrafo mínimo con sectPr.
    Seccion,
    /// Párrafo mínimo con marcador.
    Marcador,
}

/// Un párrafo de cuerpo del borrador en la secuencia de flujo
/// (v0.58): TODOS los párrafos de cuerpo en orden de documento,
/// incluidos los que `clasificar_parrafo` salta (imagen, espaciador,
/// portador, sectPr, marcador). Lleva su espaciado EFECTIVO (el
/// declarado en w:spacing, o el del estilo cuando no lo trae) para
/// medir el hueco vertical entre elementos consecutivos comparando
/// el DOCX con el PDF.
#[derive(Debug, Clone)]
pub struct ParrafoFlujo {
    /// Texto del párrafo (vacío en los sintéticos y en la imagen).
    pub texto: String,
    /// Estilo (pStyle): resuelve el espaciado por defecto.
    pub estilo: Option<String>,
    /// Espacio antes efectivo (pt): w:before si lo trae, si no el
    /// del estilo (Normal 0, Heading1 12, Heading2 10, Heading3 8).
    pub antes_pt: f32,
    /// Espacio después efectivo (pt): w:after si lo trae, si no el
    /// del estilo (Normal 6, Heading1 6, Heading2 5, Heading3 4).
    pub despues_pt: f32,
    /// Ancho/alto de la imagen en línea (pt), si es Imagen.
    pub ancho_imagen_pt: f32,
    pub alto_imagen_pt: f32,
    /// Clase de la imagen en línea por su docPr ("imagen", "dibujo",
    /// "forma", "?"): empareja con el candidato del PDF.
    pub clase_imagen: &'static str,
    /// Altura de línea (pt) para los sintéticos: la línea exacta si
    /// la trae (w:line con lineRule="exact"), si no 1.2 pt (la
    /// corrida de 1 pt de los párrafos mínimos × 1.2).
    pub altura_linea_pt: f32,
    pub kind: KindFlujo,
    /// Índice del hijo de cuerpo (w:p o w:tbl) en orden de
    /// documento: detecta una tabla entre dos elementos del flujo.
    pub posicion: usize,
}

/// Una tabla del borrador: anchos de columna y sangría declarados.
#[derive(Debug, Clone, Default)]
pub struct TablaWord {
    /// Anchos de columna (gridCol), en puntos.
    pub anchos_pt: Vec<f32>,
    /// Ancho total declarado (tblW), en puntos.
    pub total_pt: f32,
    /// Sangría de tabla (tblInd), en puntos (0 si no la trae).
    pub ind_pt: f32,
    /// Índice del hijo de cuerpo (w:p o w:tbl) en orden de
    /// documento (v0.58: detecta una tabla entre dos elementos del
    /// flujo al medir huecos).
    pub posicion: usize,
}

/// Geometría declarada del borrador, por secuencias en orden de
/// documento: anclas, inlines, párrafos y tablas se emparejan cada
/// una con su secuencia del modelo (mismo orden, misma cantidad;
/// si no cuadran, esa clase no se ajusta en esta pasada).
#[derive(Debug, Default)]
pub struct GeometriaWord {
    pub anclas: Vec<AnclaWord>,
    pub inlines: Vec<InlineWord>,
    pub parrafos: Vec<ParrafoWord>,
    pub tablas: Vec<TablaWord>,
    /// (v0.58) TODOS los párrafos de cuerpo en orden de documento,
    /// con su espaciado efectivo: mide los huecos verticales.
    pub flujo: Vec<ParrafoFlujo>,
    /// (v0.61, R22) El borrador trae al menos una sección a ≥2
    /// columnas (w:cols w:num≥2): contención de dos columnas.
    pub tiene_columnas: bool,
}

/// Lee un atributo de un elemento quick-xml como cadena.
fn atributo(e: &quick_xml::events::BytesStart, clave: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.as_ref() == clave {
            return Some(String::from_utf8_lossy(&a.value).into_owned());
        }
    }
    None
}

fn atributo_f32(e: &quick_xml::events::BytesStart, clave: &[u8]) -> Option<f32> {
    atributo(e, clave)?.parse::<f32>().ok()
}

fn atributo_i64(e: &quick_xml::events::BytesStart, clave: &[u8]) -> Option<i64> {
    atributo(e, clave)?.parse::<i64>().ok()
}

fn color_hex(val: &str) -> Option<(u8, u8, u8)> {
    let v = val.as_bytes();
    if v.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(std::str::from_utf8(&v[0..2]).ok()?, 16).ok()?;
    let g = u8::from_str_radix(std::str::from_utf8(&v[2..4]).ok()?, 16).ok()?;
    let b = u8::from_str_radix(std::str::from_utf8(&v[4..6]).ok()?, 16).ok()?;
    Some((r, g, b))
}

/// Constructor parcial de un párrafo del borrador mientras se lee.
#[derive(Default)]
struct ParrafoEnCurso {
    texto: String,
    estilo: Option<String>,
    ind_izq_pt: Option<f32>,
    ind_der_pt: Option<f32>,
    centrado: bool,
    alineacion_derecha: bool,
    tiene_sectpr: bool,
    tiene_ancla: bool,
    tiene_inline: bool,
    tiene_marcador: bool,
    tiene_runs: bool,
    /// rPr con sz=2 en el pPr (párrafo mínimo de 1 pt: espaciador,
    /// portador, salto): distingue un espaciador de un párrafo vacío.
    ppr_sz2: bool,
    /// (v0.58, flujo) Espaciado declarado en w:spacing (pt):
    /// None = no lo trae y se resuelve por el estilo.
    antes_explicito: Option<f32>,
    despues_explicito: Option<f32>,
    /// (v0.58) Altura de línea exacta (pt) si w:line trae
    /// lineRule="exact".
    linea_exacta: Option<f32>,
    /// (v0.58) Tamaño del dibujo en línea del párrafo (pt) y su
    /// nombre de docPr (clase: "Imagen 12"...).
    ancho_inline_pt: Option<f32>,
    alto_inline_pt: Option<f32>,
    nombre_inline: String,
    /// (v0.58) Índice del hijo de cuerpo en orden de documento.
    posicion: usize,
}

/// Constructor parcial de un ancla mientras se lee.
#[derive(Default)]
struct AnclaEnCurso {
    x_emu: Option<i64>,
    y_emu: Option<i64>,
    ancho_emu: Option<i64>,
    alto_emu: Option<i64>,
    nombre: String,
    detras: bool,
    color_relleno: Option<(u8, u8, u8)>,
    relleno_solido: bool,
    altura_relativa: i64,
    /// Dentro de a:ln (borde): su solidFill es trazo, no relleno.
    en_linea: bool,
    /// Texto dentro de la forma (w:t de su txbxContent).
    texto: String,
    /// positionH referido a la página (se exige junto con rel_v).
    rel_h: bool,
    /// positionV referido a la página (se exige junto con rel_h).
    rel_v: bool,
}

/// Constructor parcial de un inline mientras se lee.
#[derive(Default)]
struct InlineEnCurso {
    ancho_emu: Option<i64>,
    alto_emu: Option<i64>,
    nombre: String,
}

/// Constructor parcial de una tabla mientras se lee.
#[derive(Default)]
struct TablaEnCurso {
    anchos_pt: Vec<f32>,
    total_pt: f32,
    ind_pt: f32,
    /// (v0.58) Índice del hijo de cuerpo en orden de documento.
    posicion: usize,
}

/// Relee el .docx (bytes del ZIP en memoria) y extrae su geometría
/// declarada: anclas, inlines, párrafos de cuerpo y tablas, cada
/// secuencia en orden de documento.
pub fn leer_geometria_docx(docx: &[u8]) -> Result<GeometriaWord, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx))
        .map_err(|e| format!("no se pudo abrir el .docx: {}", e))?;
    let mut xml = String::new();
    {
        let mut entrada = zip
            .by_name("word/document.xml")
            .map_err(|e| format!("el .docx no trae document.xml: {}", e))?;
        use std::io::Read;
        entrada
            .read_to_string(&mut xml)
            .map_err(|e| format!("no se pudo leer document.xml: {}", e))?;
    }
    leer_geometria_xml(&xml)
}

/// Misma lectura, desde el XML ya extraído (la usan los tests).
fn leer_geometria_xml(xml: &str) -> Result<GeometriaWord, String> {
    let mut geo = GeometriaWord::default();
    let mut lector = Reader::from_str(xml);
    lector.config_mut().trim_text(false);
    let mut profundidad: usize = 0;
    // Estado dentro de un párrafo de cuerpo (profundidad 3).
    let mut parrafo: Option<ParrafoEnCurso> = None;
    let mut en_ppr = false;
    let mut en_txbx: usize = 0;
    let mut en_t = false;
    // (v0.61, R22) Dentro de un w:t del txbxContent de un ancla.
    let mut en_t_forma = false;
    // Estado dentro de un ancla / inline.
    let mut ancla: Option<AnclaEnCurso> = None;
    let mut eje_pos: Option<bool> = None; // Some(true)=H, Some(false)=V
    let mut en_pos_offset = false;
    let mut en_inline: Option<InlineEnCurso> = None;
    // Estado dentro de una tabla de cuerpo (profundidad 3).
    let mut tabla: Option<TablaEnCurso> = None;
    // (v0.58) Hijos de cuerpo (w:p y w:tbl) en orden de documento.
    let mut posicion_cuerpo: usize = 0;

    loop {
        match lector.read_event() {
            Ok(Event::Start(e)) => {
                profundidad += 1;
                let nombre = e.name();
                let n = nombre.as_ref();
                // (v0.61, R22) w:cols con hijos (w:col): igual que
                // el autocerrado de abajo.
                if n == b"w:cols" {
                    if let Some(v) = atributo(&e, b"w:num") {
                        if let Ok(num) = v.parse::<u32>() {
                            if num >= 2 {
                                geo.tiene_columnas = true;
                            }
                        }
                    }
                }
                if profundidad == 3 && n == b"w:p" {
                    let mut p = ParrafoEnCurso::default();
                    p.posicion = posicion_cuerpo;
                    posicion_cuerpo += 1;
                    parrafo = Some(p);
                } else if profundidad == 3 && n == b"w:tbl" {
                    let mut t = TablaEnCurso::default();
                    t.posicion = posicion_cuerpo;
                    posicion_cuerpo += 1;
                    tabla = Some(t);
                } else if parrafo.is_some() {
                    if n == b"w:pPr" && profundidad == 4 {
                        en_ppr = true;
                    } else if n == b"w:txbxContent" {
                        en_txbx += 1;
                    } else if n == b"w:t" && en_txbx == 0 {
                        en_t = true;
                    } else if n == b"w:t" && en_txbx > 0 && ancla.is_some() {
                        // (v0.61, R22) Texto dentro de la forma del
                        // ancla: se recoge para la contención.
                        en_t_forma = true;
                    } else if n == b"w:r" && en_txbx == 0 {
                        if let Some(p) = parrafo.as_mut() {
                            p.tiene_runs = true;
                        }
                    } else if n == b"w:bookmarkStart" {
                        if let Some(p) = parrafo.as_mut() {
                            p.tiene_marcador = true;
                        }
                    } else if n == b"wp:anchor" {
                        let mut a = AnclaEnCurso::default();
                        a.detras = atributo(&e, b"behindDoc").as_deref() == Some("1");
                        a.altura_relativa = atributo(&e, b"relativeHeight")
                            .and_then(|v| v.parse::<i64>().ok())
                            .unwrap_or(0);
                        ancla = Some(a);
                        if let Some(p) = parrafo.as_mut() {
                            p.tiene_ancla = true;
                        }
                    } else if n == b"wp:inline" {
                        en_inline = Some(InlineEnCurso::default());
                        if let Some(p) = parrafo.as_mut() {
                            p.tiene_inline = true;
                        }
                    } else if n == b"wp:positionH" {
                        eje_pos = Some(true);
                        if let Some(a) = ancla.as_mut() {
                            if atributo(&e, b"relativeFrom").as_deref() == Some("page") {
                                a.rel_h = true;
                            }
                        }
                    } else if n == b"wp:positionV" {
                        eje_pos = Some(false);
                        if let Some(a) = ancla.as_mut() {
                            if atributo(&e, b"relativeFrom").as_deref() == Some("page") {
                                a.rel_v = true;
                            }
                        }
                    } else if n == b"wp:posOffset" {
                        en_pos_offset = true;
                    } else if n == b"wp:docPr" {
                        let nombre = atributo(&e, b"name").unwrap_or_default();
                        if let Some(a) = ancla.as_mut() {
                            a.nombre = nombre;
                        } else if let Some(i) = en_inline.as_mut() {
                            i.nombre = nombre;
                        }
                    } else if n == b"a:ln" {
                        if let Some(a) = ancla.as_mut() {
                            a.en_linea = true;
                        }
                    } else if n == b"a:solidFill" {
                        if let Some(a) = ancla.as_mut() {
                            if !a.en_linea {
                                a.relleno_solido = true;
                            }
                        }
                    } else if n == b"a:srgbClr" {
                        if let Some(a) = ancla.as_mut() {
                            if a.color_relleno.is_none() && !a.en_linea {
                                if let Some(v) = atributo(&e, b"val") {
                                    a.color_relleno = color_hex(&v);
                                }
                            }
                        }
                    } else if en_ppr {
                        if n == b"w:pStyle" {
                            if let Some(p) = parrafo.as_mut() {
                                p.estilo = atributo(&e, b"w:val");
                            }
                        } else if n == b"w:jc" {
                            if let Some(p) = parrafo.as_mut() {
                                match atributo(&e, b"w:val").as_deref() {
                                    Some("center") => p.centrado = true,
                                    Some("right") => p.alineacion_derecha = true,
                                    _ => {}
                                }
                            }
                        } else if n == b"w:sectPr" {
                            if let Some(p) = parrafo.as_mut() {
                                p.tiene_sectpr = true;
                            }
                        } else if n == b"w:sz" {
                            if atributo(&e, b"w:val").as_deref() == Some("2") {
                                if let Some(p) = parrafo.as_mut() {
                                    p.ppr_sz2 = true;
                                }
                            }
                        }
                    }
                    if en_ppr && profundidad == 5 {
                        if n == b"w:ind" {
                            if let Some(p) = parrafo.as_mut() {
                                if let Some(v) = atributo_f32(&e, b"w:left") {
                                    p.ind_izq_pt = Some(v / 20.0);
                                }
                                if let Some(v) = atributo_f32(&e, b"w:right") {
                                    p.ind_der_pt = Some(v / 20.0);
                                }
                            }
                        } else if n == b"w:spacing" {
                            // (v0.58) Espaciado declarado del párrafo.
                            if let Some(p) = parrafo.as_mut() {
                                if let Some(v) = atributo_f32(&e, b"w:before") {
                                    p.antes_explicito = Some(v / 20.0);
                                }
                                if let Some(v) = atributo_f32(&e, b"w:after") {
                                    p.despues_explicito = Some(v / 20.0);
                                }
                                if atributo(&e, b"w:lineRule").as_deref() == Some("exact") {
                                    if let Some(v) = atributo_f32(&e, b"w:line") {
                                        p.linea_exacta = Some(v / 20.0);
                                    }
                                }
                            }
                        }
                    }
                } else if tabla.is_some() && profundidad == 5 {
                    if n == b"w:gridCol" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.anchos_pt.push(v / 20.0);
                            }
                        }
                    } else if n == b"w:tblW" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.total_pt = v / 20.0;
                            }
                        }
                    } else if n == b"w:tblInd" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.ind_pt = v / 20.0;
                            }
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                // Elemento autocerrado: mismo trato que Start, sin
                // tocar la profundidad (no abre ni cierra nada).
                let nombre = e.name();
                let n = nombre.as_ref();
                // (v0.61, R22) Sección a ≥2 columnas (w:cols de un
                // sectPr, de párrafo o final): contención de dos
                // columnas. Va fuera de la guarda de párrafo: el
                // sectPr final no está dentro de ningún w:p.
                if n == b"w:cols" {
                    if let Some(v) = atributo(&e, b"w:num") {
                        if let Ok(num) = v.parse::<u32>() {
                            if num >= 2 {
                                geo.tiene_columnas = true;
                            }
                        }
                    }
                }
                if parrafo.is_some() {
                    if n == b"w:bookmarkStart" {
                        if let Some(p) = parrafo.as_mut() {
                            p.tiene_marcador = true;
                        }
                    } else if n == b"wp:extent" {
                        if let Some(a) = ancla.as_mut() {
                            a.ancho_emu = atributo_i64(&e, b"cx");
                            a.alto_emu = atributo_i64(&e, b"cy");
                        } else if let Some(i) = en_inline.as_mut() {
                            i.ancho_emu = atributo_i64(&e, b"cx");
                            i.alto_emu = atributo_i64(&e, b"cy");
                            // (v0.58) El tamaño del inline también va
                            // al párrafo (flujo): mide su hueco.
                            if let Some(p) = parrafo.as_mut() {
                                if let Some(v) = atributo_i64(&e, b"cx") {
                                    p.ancho_inline_pt = Some(v as f32 / 12700.0);
                                }
                                if let Some(v) = atributo_i64(&e, b"cy") {
                                    p.alto_inline_pt = Some(v as f32 / 12700.0);
                                }
                            }
                        }
                    } else if n == b"wp:docPr" {
                        let nombre = atributo(&e, b"name").unwrap_or_default();
                        if let Some(a) = ancla.as_mut() {
                            a.nombre = nombre;
                        } else if let Some(i) = en_inline.as_mut() {
                            i.nombre = nombre.clone();
                            // (v0.58) La clase del inline también va
                            // al párrafo (flujo).
                            if let Some(p) = parrafo.as_mut() {
                                p.nombre_inline = nombre;
                            }
                        }
                    } else if n == b"a:srgbClr" {
                        if let Some(a) = ancla.as_mut() {
                            if a.color_relleno.is_none() {
                                if let Some(v) = atributo(&e, b"val") {
                                    a.color_relleno = color_hex(&v);
                                }
                            }
                        }
                    } else if en_ppr && profundidad == 4 {
                        if n == b"w:pStyle" {
                            if let Some(p) = parrafo.as_mut() {
                                p.estilo = atributo(&e, b"w:val");
                            }
                        } else if n == b"w:jc" {
                            if let Some(p) = parrafo.as_mut() {
                                match atributo(&e, b"w:val").as_deref() {
                                    Some("center") => p.centrado = true,
                                    Some("right") => p.alineacion_derecha = true,
                                    _ => {}
                                }
                            }
                        } else if n == b"w:sectPr" {
                            if let Some(p) = parrafo.as_mut() {
                                p.tiene_sectpr = true;
                            }
                        } else if n == b"w:sz" {
                            if atributo(&e, b"w:val").as_deref() == Some("2") {
                                if let Some(p) = parrafo.as_mut() {
                                    p.ppr_sz2 = true;
                                }
                            }
                        } else if n == b"w:ind" {
                            if let Some(p) = parrafo.as_mut() {
                                if let Some(v) = atributo_f32(&e, b"w:left") {
                                    p.ind_izq_pt = Some(v / 20.0);
                                }
                                if let Some(v) = atributo_f32(&e, b"w:right") {
                                    p.ind_der_pt = Some(v / 20.0);
                                }
                            }
                        } else if n == b"w:spacing" {
                            // (v0.58) Espaciado declarado del párrafo
                            // (elemento autocerrado: profundidad 4).
                            if let Some(p) = parrafo.as_mut() {
                                if let Some(v) = atributo_f32(&e, b"w:before") {
                                    p.antes_explicito = Some(v / 20.0);
                                }
                                if let Some(v) = atributo_f32(&e, b"w:after") {
                                    p.despues_explicito = Some(v / 20.0);
                                }
                                if atributo(&e, b"w:lineRule").as_deref() == Some("exact") {
                                    if let Some(v) = atributo_f32(&e, b"w:line") {
                                        p.linea_exacta = Some(v / 20.0);
                                    }
                                }
                            }
                        }
                    } else if n == b"w:sz" && en_ppr && profundidad == 5 {
                        // El sz=2 del párrafo mínimo va dentro de rPr
                        // (profundidad 5): espaciadores, portadores de
                        // cuadro de texto y saltos antes de tabla. Solo
                        // dentro de pPr (en_ppr): el sz de una corrida
                        // real ya no está en pPr.
                        if atributo(&e, b"w:val").as_deref() == Some("2") {
                            if let Some(p) = parrafo.as_mut() {
                                p.ppr_sz2 = true;
                            }
                        }
                    }
                } else if tabla.is_some() && profundidad == 4 {
                    if n == b"w:gridCol" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.anchos_pt.push(v / 20.0);
                            }
                        }
                    } else if n == b"w:tblW" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.total_pt = v / 20.0;
                            }
                        }
                    } else if n == b"w:tblInd" {
                        if let Some(t) = tabla.as_mut() {
                            if let Some(v) = atributo_f32(&e, b"w:w") {
                                t.ind_pt = v / 20.0;
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if en_t {
                    if let Ok(t) = e.unescape() {
                        if let Some(p) = parrafo.as_mut() {
                            p.texto.push_str(&t);
                        }
                    }
                } else if en_t_forma {
                    // (v0.61, R22) Texto dentro de la forma.
                    if let Ok(t) = e.unescape() {
                        if let Some(a) = ancla.as_mut() {
                            a.texto.push_str(&t);
                        }
                    }
                } else if en_pos_offset {
                    if let Ok(t) = e.unescape() {
                        if let Ok(v) = t.trim().parse::<i64>() {
                            match (eje_pos, ancla.as_mut()) {
                                (Some(true), Some(a)) => a.x_emu = Some(v),
                                (Some(false), Some(a)) => a.y_emu = Some(v),
                                _ => {}
                            }
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let nombre = e.name();
                let n = nombre.as_ref();
                if n == b"w:pPr" {
                    en_ppr = false;
                } else if n == b"w:txbxContent" {
                    en_txbx = en_txbx.saturating_sub(1);
                } else if n == b"w:t" {
                    en_t = false;
                    en_t_forma = false;
                } else if n == b"a:ln" {
                    if let Some(a) = ancla.as_mut() {
                        a.en_linea = false;
                    }
                } else if n == b"wp:positionH" || n == b"wp:positionV" {
                    eje_pos = None;
                } else if n == b"wp:posOffset" {
                    en_pos_offset = false;
                } else if n == b"wp:anchor" {
                    if let Some(a) = ancla.take() {
                        geo.anclas.push(AnclaWord {
                            x_pt: a.x_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            y_pt: a.y_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            ancho_pt: a.ancho_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            alto_pt: a.alto_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            nombre: a.nombre,
                            detras: a.detras,
                            color_relleno: a.color_relleno,
                            relleno_solido: a.relleno_solido,
                            altura_relativa: a.altura_relativa,
                            texto: a.texto,
                            // Solo vale si AMBOS ejes se refieren a la
                            // página (el escritor siempre lo hace así;
                            // un solo eje sería otro anclaje).
                            relativo_pagina: a.rel_h && a.rel_v,
                        });
                    }
                } else if n == b"wp:inline" {
                    if let Some(i) = en_inline.take() {
                        geo.inlines.push(InlineWord {
                            ancho_pt: i.ancho_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            alto_pt: i.alto_emu.map(|v| v as f32 / 12700.0).unwrap_or(0.0),
                            nombre: i.nombre,
                        });
                    }
                } else if n == b"w:p" && profundidad == 3 {
                    if let Some(p) = parrafo.take() {
                        clasificar_parrafo(p, &mut geo);
                    }
                } else if n == b"w:tbl" && profundidad == 3 {
                    if let Some(t) = tabla.take() {
                        geo.tablas.push(TablaWord {
                            anchos_pt: t.anchos_pt,
                            total_pt: t.total_pt,
                            ind_pt: t.ind_pt,
                            posicion: t.posicion,
                        });
                    }
                }
                profundidad = profundidad.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("document.xml no es XML válido: {}", e)),
            _ => {}
        }
    }
    Ok(geo)
}

/// Clase de un dibujo por su nombre de docPr ("Imagen 12",
/// "Dibujo 3", "Forma 5", "Cuadro de texto 2").
fn clase_por_nombre(nombre: &str) -> &'static str {
    if nombre.starts_with("Imagen ") {
        "imagen"
    } else if nombre.starts_with("Dibujo ") {
        "dibujo"
    } else if nombre.starts_with("Racimo ") {
        "racimo"
    } else if nombre.starts_with("Forma ") {
        "forma"
    } else if nombre.starts_with("Cuadro de texto ") {
        "cuadro"
    } else {
        "?"
    }
}

/// Espaciado por defecto del estilo (docx_salida.rs: los estilos
/// fijos del escritor): Normal (0, 6), Heading1 (12, 6),
/// Heading2 (10, 5), Heading3 (8, 4), en puntos (antes, después).
/// Un párrafo sin w:spacing hereda estos valores en el render.
fn espaciado_estilo(estilo: &Option<String>) -> (f32, f32) {
    match estilo.as_deref() {
        Some("Heading1") => (12.0, 6.0),
        Some("Heading2") => (10.0, 5.0),
        Some("Heading3") => (8.0, 4.0),
        _ => (0.0, 6.0),
    }
}

/// Clasifica un párrafo de cuerpo del borrador: o es un párrafo de
/// texto (va a la secuencia de párrafos) o es un portador / sección /
/// espaciador / marcador (se salta: su geometría vive en otra
/// secuencia o no se mide). En cualquier caso va a la secuencia de
/// flujo (v0.58): TODOS los párrafos, con su espaciado efectivo.
fn clasificar_parrafo(p: ParrafoEnCurso, geo: &mut GeometriaWord) {
    let sin_texto = p.texto.trim().is_empty();
    // (v0.58) Secuencia de flujo: la clase sigue el mismo orden de
    // descarte que la clasificación de abajo.
    let kind = if p.tiene_sectpr && sin_texto && p.ppr_sz2 {
        KindFlujo::Seccion
    } else if p.tiene_inline && sin_texto {
        KindFlujo::Imagen
    } else if p.tiene_ancla {
        KindFlujo::PortadorAncla
    } else if p.tiene_marcador && sin_texto && p.ppr_sz2 {
        KindFlujo::Marcador
    } else if sin_texto && p.tiene_runs && p.ppr_sz2 {
        KindFlujo::Espaciador
    } else {
        KindFlujo::Texto
    };
    let (def_antes, def_despues) = espaciado_estilo(&p.estilo);
    geo.flujo.push(ParrafoFlujo {
        texto: p.texto.clone(),
        estilo: p.estilo.clone(),
        antes_pt: p.antes_explicito.unwrap_or(def_antes),
        despues_pt: p.despues_explicito.unwrap_or(def_despues),
        ancho_imagen_pt: p.ancho_inline_pt.unwrap_or(0.0),
        alto_imagen_pt: p.alto_inline_pt.unwrap_or(0.0),
        clase_imagen: clase_por_nombre(&p.nombre_inline),
        altura_linea_pt: p.linea_exacta.unwrap_or(1.2),
        kind,
        posicion: p.posicion,
    });
    // Párrafo de sección (sectPr) SIN texto: el párrafo mínimo
    // propio del escritor (ver `cerrar_con_sectpr` en docx_salida.rs),
    // que se reconoce por el sz=2 de su pPr, igual que el espaciador
    // de abajo. Un párrafo REAL que cierra una sección lleva el
    // sectPr insertado en su pPr (el escritor lo adosa al párrafo
    // anterior en vez de emitir uno vacío): ese sí se cuenta, porque
    // el modelo lo tiene como párrafo — también cuando es un párrafo
    // vacío del modelo (p. ej. un ítem de lista vacío que cierra una
    // sección): su pPr no lleva sz=2, así que no se confunde con el
    // mínimo propio. Sin este matiz, ese párrafo del modelo se
    // perdía en la lectura del borrador y las secuencias se
    // descuadraban en uno (el borrador traía un párrafo menos que el
    // modelo y esa clase no se comparaba en la pasada).
    if p.tiene_sectpr && sin_texto && p.ppr_sz2 {
        return;
    }
    // Portador de ancla o imagen en línea: su geometría ya está en
    // las secuencias de anclas/inlines.
    if p.tiene_ancla || p.tiene_inline {
        return;
    }
    // Párrafo mínimo de marcador (sin texto, solo bookmarks): no es
    // contenido (el marcador va adosado al bloque siguiente). El
    // mínimo propio lleva sz=2 en su pPr (ppr_minimo); un párrafo
    // vacío del modelo que acarrea un marcador pendiente no lo lleva
    // y se cuenta, por el mismo motivo que el sectPr de arriba.
    if p.tiene_marcador && sin_texto && p.ppr_sz2 {
        return;
    }
    // Espaciador o salto de página: párrafo mínimo de 1 pt sin texto
    // (con corrida de espacio o de salto). Un párrafo de texto vacío
    // del modelo no lleva corrida ni sz=2: ese sí se cuenta (si no,
    // la secuencia se descuadraría).
    if sin_texto && p.tiene_runs && p.ppr_sz2 {
        return;
    }
    geo.parrafos.push(ParrafoWord {
        texto: p.texto,
        estilo: p.estilo,
        ind_izq_pt: p.ind_izq_pt,
        ind_der_pt: p.ind_der_pt,
        centrado: p.centrado,
        alineacion_derecha: p.alineacion_derecha,
    });
}

// ---------------------------------------------------------------------
// Lado PDF: líneas de texto y candidatos geométricos
// ---------------------------------------------------------------------

/// Una línea de texto del PDF (agrupada como en la verificación).
#[derive(Debug, Clone)]
pub struct LineaPdf {
    pub texto: String,
    /// x del primer fragmento (inicio de la línea).
    pub x: f32,
    /// x del final del último fragmento.
    pub x1: f32,
    /// y de la línea base.
    pub y: f32,
    /// Tamaño de fuente mayor de la línea.
    pub tamano: f32,
    /// (v0.58) Página del PDF (número original) que la contiene.
    pub pagina: usize,
    /// (v0.75, R70) Fragmentos de la línea con su caja:
    /// (texto, x, x1, tamaño). La unidad de diagrama reparte una
    /// fila de nombres entre sus formas por contención de cada
    /// fragmento, no del renglón entero.
    pub fragmentos: Vec<(String, f32, f32, f32)>,
}

/// Texto compacto para comparar: minúsculas y sin espacios. Dos
/// textos iguales coinciden aunque el PDF parta una palabra por
/// versalitas ("L OURDES" = "LOURDES") o por cambio de corrida.
pub fn compacto(texto: &str) -> String {
    texto
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Agrupa los fragmentos de las páginas expandidas en líneas (misma
/// regla que la verificación: mismo y ±2.5 pt; los pies de página
/// —y > alto−55— se saltan). Las páginas giradas se saltan: su
/// geometría va por columnas y medir una sangría ahí sería mentir.
/// (v0.67, R47) Mismo criterio de tracking que el verificador: los
/// glifos de espacio se conservan y el hueco de unión resta el
/// seguimiento de la línea; sin eso, un encabezado con tracking
/// salía «A B R A H Á N» y no casaba con su párrafo del modelo.
pub fn lineas_pdf(paginas: &[PaginaExtraida], config: &Config) -> Vec<LineaPdf> {
    let mut out: Vec<LineaPdf> = Vec::new();
    for p in paginas {
        if p.rotacion == 90 || p.rotacion == 270 {
            continue;
        }
        let mut frags: Vec<&Fragmento> = p
            .fragmentos
            .iter()
            .filter(|f| !f.texto.is_empty())
            .collect();
        frags.sort_by(|a, b| {
            a.y.partial_cmp(&b.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut lineas: Vec<Vec<&Fragmento>> = Vec::new();
        for f in frags {
            if f.y > p.alto_efectivo() - config.pie_zona_pt {
                continue; // pie de página
            }
            match lineas.last_mut() {
                Some(ult) if (f.y - ult[0].y).abs() <= config.agrupar_linea_tol_pt => ult.push(f),
                _ => lineas.push(vec![f]),
            }
        }
        for linea in &mut lineas {
            // (v0.90, R138/R139) Mismo orden de lectura que la
            // reconstrucción: sin entrelazar el glifo de respaldo
            // ni pasar el árabe a orden lógico, la línea del PDF
            // no casa con su párrafo del Word y VERA la declara
            // sin correspondencia aunque esté en su sitio.
            let y_linea = linea[0].y;
            let mut linea: Vec<Fragmento> =
                linea.iter().map(|f| (*f).clone()).collect();
            crate::lineas::ordenar_fragmentos_linea(&mut linea);
            // (v0.67, R47) Tracking de la línea fuera del hueco.
            let seguimiento = crate::lineas::seguimiento_linea(&linea);
            let mut texto = String::new();
            for (k, f) in linea.iter().enumerate() {
                if k > 0 {
                    let prev = &linea[k - 1];
                    if crate::lineas::hueco_entre(prev, f)
                        > seguimiento + config.espacio_factor * f.tamano
                        && !texto.ends_with(char::is_whitespace)
                    {
                        texto.push(' ');
                    }
                }
                if f.texto.trim().is_empty() && texto.ends_with(char::is_whitespace) {
                    continue;
                }
                texto.push_str(&crate::docx_salida::sanear_texto(&f.texto, &f.fuente));
            }
            if texto.trim().is_empty() {
                continue; // línea de solo espacios: no es una línea
            }
            // La geometría se mide sin los glifos de espacio (como
            // antes de R47): un espacio inicial no mueve el borde.
            let x = linea
                .iter()
                .filter(|f| !f.texto.trim().is_empty())
                .map(|f| f.x)
                .fold(f32::INFINITY, f32::min);
            let x1 = linea
                .iter()
                .filter(|f| !f.texto.trim().is_empty())
                .map(|f| f.x + f.ancho)
                .fold(0.0f32, f32::max);
            let tamano = linea
                .iter()
                .filter(|f| !f.texto.trim().is_empty())
                .map(|f| f.tamano)
                .fold(0.0f32, f32::max);
            let fragmentos = linea
                .iter()
                .filter(|f| !f.texto.trim().is_empty())
                .map(|f| {
                    (
                        crate::docx_salida::sanear_texto(&f.texto, &f.fuente),
                        f.x,
                        f.x + f.ancho,
                        f.tamano,
                    )
                })
                .collect();
            out.push(LineaPdf {
                texto,
                x,
                x1,
                y: y_linea,
                tamano,
                pagina: p.numero as usize,
                fragmentos,
            });
        }
    }
    out
}

/// Clave de búsqueda de una línea/párrafo: sus dos primeras palabras.
fn clave_inicio(texto: &str) -> String {
    texto
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Índice de líneas por sus dos primeras palabras (para encontrar
/// la primera línea de un párrafo sin barrer todo el documento).
fn indice_lineas(lineas: &[LineaPdf]) -> HashMap<String, Vec<usize>> {
    let mut indice: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, l) in lineas.iter().enumerate() {
        indice
            .entry(clave_inicio(&l.texto))
            .or_default()
            .push(i);
    }
    indice
}

/// Clase de elemento del PDF para emparejar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindPdf {
    Imagen,
    Dibujo,
    Relleno,
}

/// Un elemento geométrico del PDF candidato a emparejar.
#[derive(Debug, Clone)]
pub struct CandidatoPdf {
    pub x: f32,
    pub y: f32,
    pub ancho: f32,
    pub alto: f32,
    pub color: Option<(u8, u8, u8)>,
    pub kind: KindPdf,
    /// (v0.58) Página del PDF (número original) que lo contiene.
    pub pagina: usize,
}

impl CandidatoPdf {
    pub fn fondo(&self) -> f32 {
        self.y + self.alto
    }
}

/// Candidatos del PDF (imágenes, dibujos y rellenos de las páginas
/// expandidas, en orden de documento).
pub fn candidatos_pdf(paginas: &[PaginaExtraida]) -> Vec<CandidatoPdf> {
    let mut out: Vec<CandidatoPdf> = Vec::new();
    for p in paginas {
        for img in &p.imagenes {
            out.push(CandidatoPdf {
                x: img.x,
                y: img.y,
                ancho: img.ancho_pt,
                alto: img.alto_pt,
                color: None,
                kind: KindPdf::Imagen,
                pagina: p.numero as usize,
            });
        }
        for d in &p.dibujos {
            out.push(CandidatoPdf {
                x: d.x,
                y: d.y,
                ancho: d.ancho_pt,
                alto: d.alto_pt,
                color: d.color_relleno,
                kind: KindPdf::Dibujo,
                pagina: p.numero as usize,
            });
        }
        for r in &p.rellenos {
            out.push(CandidatoPdf {
                x: r.x0,
                y: r.y0,
                ancho: (r.x1 - r.x0).max(0.0),
                alto: (r.y1 - r.y0).max(0.0),
                color: Some(r.color),
                kind: KindPdf::Relleno,
                pagina: p.numero as usize,
            });
        }
    }
    out
}

/// Empareja un rectángulo del Word con un candidato del PDF por
/// posición + tamaño + color juntos. Devuelve el índice del
/// candidato, o None si no hay ninguno o hay ambigüedad (dos
/// candidatos parecidos y cercanos: no se mueve nada).
/// `color` es el color declarado del Word (None = el elemento no
/// tiene color que comparar); `color_obligatorio` exige además que
/// el candidato tenga ese mismo color (bandas: el color ES su valor).
pub fn emparejar(
    x: f32,
    y: f32,
    ancho: f32,
    alto: f32,
    color: Option<(u8, u8, u8)>,
    color_obligatorio: bool,
    kinds: &[KindPdf],
    candidatos: &[CandidatoPdf],
    config: &Config,
) -> Result<Option<usize>, usize> {
    // Result<match, nº de ambiguos>: Ok(None) = sin correspondencia,
    // Err(n) = n candidatos empatados (ambigüedad).
    let mut mejores: Vec<(usize, f32)> = Vec::new();
    for (i, c) in candidatos.iter().enumerate() {
        if !kinds.contains(&c.kind) {
            continue;
        }
        if color_obligatorio {
            match (color, c.color) {
                (Some(a), Some(b)) if a == b => {}
                _ => continue,
            }
        } else if let (Some(a), Some(b)) = (color, c.color) {
            if a != b {
                continue;
            }
        }
        if (c.ancho - ancho).abs() > config.comparador_tol_tam_pt || (c.alto - alto).abs() > config.comparador_tol_tam_pt {
            continue;
        }
        let dx = (c.x - x).abs();
        let dy = (c.y - y).abs();
        let dist = dx.max(dy);
        if dist <= config.comparador_tol_pos_pt {
            mejores.push((i, dist));
        }
    }
    mejores.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    match mejores.as_slice() {
        [] => Ok(None),
        [(i, _)] => Ok(Some(*i)),
        [(i, d0), (_, d1), ..] => {
            // Desempate por distancia clara (el mejor, al menos 3×
            // más cerca que el segundo); si no, ambigüedad.
            if *d1 > 0.0 && *d0 * config.comparador_factor_desempate <= *d1 {
                Ok(Some(*i))
            } else {
                Err(mejores.len())
            }
        }
    }
}

// ---------------------------------------------------------------------
// Estado de sección/columna mientras se recorre el modelo
// ---------------------------------------------------------------------

/// Geometría de la sección vigente en un punto del modelo: tamaño
/// de página, márgenes y columnas. Sirve para medir a qué borde de
/// columna pertenece una línea del PDF.
#[derive(Debug, Clone, Copy)]
pub struct EstadoSeccion {
    pub ancho_pag: f32,
    /// Márgenes (arriba, derecha, abajo, izquierda), en puntos.
    pub margenes: (f32, f32, f32, f32),
    pub ncols: u32,
    pub espacio_col: f32,
}

impl EstadoSeccion {
    /// Bordes izquierdos de las columnas, en orden.
    pub fn bordes_columna(&self) -> Vec<f32> {
        let ml = self.margenes.3;
        let mr = self.margenes.1;
        let ancho_util = (self.ancho_pag - ml - mr).max(1.0);
        let n = self.ncols.max(1);
        let gap = if n > 1 { self.espacio_col } else { 0.0 };
        let ancho_col = (ancho_util - (n - 1) as f32 * gap) / n as f32;
        (0..n)
            .map(|i| ml + i as f32 * (ancho_col + gap))
            .collect()
    }

    /// Ancho de una columna.
    pub fn ancho_columna(&self) -> f32 {
        let ml = self.margenes.3;
        let mr = self.margenes.1;
        let ancho_util = (self.ancho_pag - ml - mr).max(1.0);
        let n = self.ncols.max(1);
        let gap = if n > 1 { self.espacio_col } else { 0.0 };
        ((ancho_util - (n - 1) as f32 * gap) / n as f32).max(1.0)
    }

    /// (borde izquierdo, borde derecho) de la columna a la que
    /// pertenece una línea que empieza en x.
    pub fn columna_de(&self, x: f32) -> (f32, f32) {
        let bordes = self.bordes_columna();
        let ancho = self.ancho_columna();
        for &b in &bordes {
            if x >= b - 2.0 && x <= b + ancho + 2.0 {
                return (b, b + ancho);
            }
        }
        // Fuera de toda columna: la más cercana por la izquierda.
        let mut elegido = bordes[0];
        for &b in &bordes {
            if b <= x {
                elegido = b;
            }
        }
        (elegido, elegido + ancho)
    }
}

/// Secuencias del modelo en orden de documento, con el estado de
/// sección vigente en cada elemento.
pub struct SecuenciasModelo {
    pub anclas: Vec<(usize, KindAncla)>,
    pub parrafos: Vec<(usize, EstadoSeccion)>,
    pub tablas: Vec<(usize, EstadoSeccion)>,
    pub inlines: Vec<(usize, usize, KindInline)>,
}

/// Clase de ancla del modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindAncla {
    ImagenAnclada,
    Dibujo,
    Forma { detras: bool },
    CuadroTexto,
}

/// Clase de inline del modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindInline {
    Imagen,
    Dibujo,
    Forma,
    CuadroTexto,
}

/// Recorre los bloques en orden y separa las cuatro secuencias,
/// anotando en párrafos y tablas el estado de sección vigente.
pub fn secuencias_modelo(doc: &DocumentoSalida) -> SecuenciasModelo {
    // Tamaños de sección en orden: la primera es la de la portada;
    // cada CambioSeccion cierra la suya con su tamaño; la última es
    // la del sectPr final.
    let cambios: Vec<&Bloque> = doc
        .bloques
        .iter()
        .filter(|b| matches!(b, Bloque::CambioSeccion { .. }))
        .collect();
    let n_sec = cambios.len() + 1;
    let mut tamanos: Vec<(f32, f32)> = Vec::with_capacity(n_sec);
    let mut margenes_sec: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(n_sec);
    let primera = doc.tamano_primera_pagina;
    let primera = if primera.0 > 0.0 && primera.1 > 0.0 {
        primera
    } else {
        (612.0, 792.0)
    };
    let ultima = doc.tamano_ultima_seccion;
    let ultima = if ultima.0 > 0.0 && ultima.1 > 0.0 {
        ultima
    } else {
        primera
    };
    for s in 0..n_sec {
        if s == 0 {
            tamanos.push(primera);
            margenes_sec.push(doc.margenes);
        } else if s == n_sec - 1 {
            tamanos.push(ultima);
            margenes_sec.push(doc.margenes_ultima_seccion.unwrap_or(doc.margenes));
        } else if let Bloque::CambioSeccion {
            ancho_pt,
            alto_pt,
            margenes,
        } = cambios[s]
        {
            let tam = if *ancho_pt > 0.0 && *alto_pt > 0.0 {
                (*ancho_pt, *alto_pt)
            } else {
                primera
            };
            tamanos.push(tam);
            margenes_sec.push(margenes.unwrap_or(doc.margenes));
        } else {
            tamanos.push(primera);
            margenes_sec.push(doc.margenes);
        }
    }
    let mut sec = SecuenciasModelo {
        anclas: Vec::new(),
        parrafos: Vec::new(),
        tablas: Vec::new(),
        inlines: Vec::new(),
    };
    let mut seccion = 0usize;
    let mut estado = EstadoSeccion {
        ancho_pag: tamanos[0].0,
        margenes: margenes_sec[0],
        ncols: 1,
        espacio_col: 18.0,
    };
    for (idx, bloque) in doc.bloques.iter().enumerate() {
        match bloque {
            Bloque::CambioSeccion { .. } => {
                seccion = (seccion + 1).min(n_sec - 1);
                estado.ancho_pag = tamanos[seccion].0;
                estado.margenes = margenes_sec[seccion];
            }
            Bloque::CambioColumnas {
                num, espacio_pt, ..
            } => {
                estado.ncols = (*num).max(1);
                estado.espacio_col = *espacio_pt;
            }
            Bloque::ImagenAnclada { .. } => {
                sec.anclas.push((idx, KindAncla::ImagenAnclada));
            }
            Bloque::Dibujo { anclado, .. } => {
                if *anclado {
                    sec.anclas.push((idx, KindAncla::Dibujo));
                } else {
                    sec.inlines.push((idx, 0, KindInline::Dibujo));
                }
            }
            Bloque::Forma {
                anclado, detras, ..
            } => {
                if *anclado {
                    sec.anclas
                        .push((idx, KindAncla::Forma { detras: *detras }));
                } else {
                    sec.inlines.push((idx, 0, KindInline::Forma));
                }
            }
            Bloque::CuadroTexto { anclado, .. } => {
                if *anclado {
                    sec.anclas.push((idx, KindAncla::CuadroTexto));
                } else {
                    sec.inlines.push((idx, 0, KindInline::CuadroTexto));
                }
            }
            Bloque::Parrafo { .. } => {
                sec.parrafos.push((idx, estado));
            }
            Bloque::Tabla { .. } => {
                sec.tablas.push((idx, estado));
            }
            Bloque::Imagen { .. } => {
                sec.inlines.push((idx, 0, KindInline::Imagen));
            }
            Bloque::FilaImagenes { imagenes, .. } => {
                for (j, el) in imagenes.iter().enumerate() {
                    let kind = match el {
                        crate::documento_logico::ElementoFila::Imagen { .. } => {
                            KindInline::Imagen
                        }
                        crate::documento_logico::ElementoFila::Forma { .. } => {
                            KindInline::Forma
                        }
                    };
                    sec.inlines.push((idx, j, kind));
                }
            }
            _ => {}
        }
    }
    sec
}

// ---------------------------------------------------------------------
// Ajustes
// ---------------------------------------------------------------------

/// Un ajuste del modelo (valor nuevo, ya medido contra el PDF).
#[derive(Debug, Clone)]
pub enum Ajuste {
    /// Ancla a su rectángulo del PDF (posición + tamaño).
    Ancla {
        idx: usize,
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        delta_pt: f32,
    },
    /// Color de relleno de una forma (el del PDF).
    ColorForma {
        idx: usize,
        relleno: Option<(u8, u8, u8)>,
        delta_pt: f32,
    },
    /// Sangrías de un párrafo: Some(Some(v)) = fijar en v pt,
    /// Some(None) = quitar, None = no tocar ese lado.
    SangriaParrafo {
        idx: usize,
        izq: Option<Option<f32>>,
        der: Option<Option<f32>>,
        delta_pt: f32,
    },
    /// Sangría de tabla (tblInd).
    SangriaTabla {
        idx: usize,
        sangria: f32,
        delta_pt: f32,
    },
    /// Ancla degradada a línea (v0.43, punto 3): dos fotos cercanas
    /// con pies en columnas distintas se solapan en el render; al
    /// pasarlas a flujo en línea, en orden de documento, dejan de
    /// solaparse. Solo fotos (ImagenAnclada/Dibujo), nunca bandas.
    AnclaALinea { idx: usize, delta_pt: f32 },
    /// Hueco vertical (v0.64, R39): espacio-antes objetivo
    /// (efectivo, pt) del párrafo siguiente al hueco, para que el
    /// hueco DOCX se acerque al hueco del PDF. Acotado por ronda
    /// (`comparador_tope_hueco_pt`); nunca baja de 0,05 pt (el
    /// escritor omite w:before=0 y mandaría el estilo).
    Hueco {
        idx: usize,
        antes_pt: f32,
        delta_pt: f32,
    },
    /// Hueco vertical, palanca del espaciador (v0.68, R50): el
    /// exceso del hueco vive en el único espaciador intermedio y el
    /// espacio-antes del siguiente ya está en el suelo (o el
    /// siguiente es imagen): se reduce la altura del espaciador en
    /// el delta medido, acotado por ronda y sin bajar de 1 pt.
    HuecoEspaciador {
        idx: usize,
        alto_pt: f32,
        delta_pt: f32,
    },
    /// Capa (v0.65, R41): un fondo grande (forma con relleno, foto o
    /// dibujo rasterizado de figura) que en el PDF contiene texto
    /// suelto y en el Word va delante (behindDoc=0) tapándolo pasa
    /// detrás del texto (behindDoc=1). Un Dibujo no tiene campo
    /// detras: se convierte en ImagenAnclada detrás, mismo medio y
    /// misma caja.
    CapaDetras { idx: usize, delta_pt: f32 },
    /// Etiqueta de figura (v0.65, R42): un párrafo suelto de letra
    /// pequeña que en el PDF vive dentro/sobre una figura (relación
    /// pertenece-a medida con contención/IoU y confianza) se ata a
    /// esa figura: sale del flujo y entra como cuadro de texto
    /// anclado tras el bloque de la figura, en su posición relativa
    /// medida (dx desde el margen, dy desde la figura).
    EtiquetaFigura {
        idx_parrafo: usize,
        idx_figura: usize,
        x_pt: f32,
        y_pt: f32,
        ancho_pt: f32,
        alto_pt: f32,
        delta_pt: f32,
    },
    /// Reinterpretación (v0.74, R65): una rejilla de diagrama que
    /// no es tabla se disuelve: cada texto que quedaba en sus
    /// celdas (flechas, nombres sin caja) pasa a cuadro anclado
    /// en su posición medida del PDF y un espaciador conserva la
    /// altura de flujo que la rejilla ocupaba, para que los
    /// portadores de las formas ancladas no se adelanten.
    ReinterpretarRejilla {
        idx: usize,
        espaciador_pt: f32,
        cuadros: Vec<CuadroReinterpretado>,
        delta_pt: f32,
    },
    /// Reinterpretación (v0.74, R66): un párrafo corto suelto
    /// cuyo renglón del PDF cae dentro de una forma cerrada sin
    /// texto es el texto DE esa forma: entra en su txbxContent
    /// y el párrafo de origen queda como espaciador de su altura.
    TextoEnForma {
        idx_parrafo: usize,
        idx_forma: usize,
        alto_reserva_pt: f32,
        delta_pt: f32,
    },
    /// Reinterpretación (v0.75, R70, unidad de diagrama): una
    /// fila de nombres que el flujo junta en un solo párrafo
    /// («Ana Bruno Carla…») pero que en el PDF vive cada
    /// uno dentro de su forma cerrada vacía se reparte por
    /// contención: cada nombre entra como texto de SU forma y
    /// la fila viaja como unidad con su geometría interna, en
    /// vez de quedar tapada detrás de las cápsulas vacías.
    FilaEnFormas {
        idx_parrafo: usize,
        /// (índice de la forma, nombre que entra en ella)
        asignaciones: Vec<(usize, String)>,
        alto_reserva_pt: f32,
        delta_pt: f32,
    },
}

/// Un texto rescatado de una rejilla disuelta (v0.74, R65), con
/// su posición medida del PDF para el cuadro anclado.
#[derive(Debug, Clone)]
pub struct CuadroReinterpretado {
    pub x_pt: f32,
    pub y_pt: f32,
    pub ancho_pt: f32,
    pub alto_pt: f32,
    pub corridas: Vec<crate::lineas::Corrida>,
    pub centrado: bool,
}

impl Ajuste {
    pub fn delta_pt(&self) -> f32 {
        match self {
            Ajuste::Ancla { delta_pt, .. } => *delta_pt,
            Ajuste::ColorForma { delta_pt, .. } => *delta_pt,
            Ajuste::SangriaParrafo { delta_pt, .. } => *delta_pt,
            Ajuste::SangriaTabla { delta_pt, .. } => *delta_pt,
            Ajuste::AnclaALinea { delta_pt, .. } => *delta_pt,
            Ajuste::Hueco { delta_pt, .. } => *delta_pt,
            Ajuste::HuecoEspaciador { delta_pt, .. } => *delta_pt,
            Ajuste::CapaDetras { delta_pt, .. } => *delta_pt,
            Ajuste::EtiquetaFigura { delta_pt, .. } => *delta_pt,
            Ajuste::ReinterpretarRejilla { delta_pt, .. } => *delta_pt,
            Ajuste::TextoEnForma { delta_pt, .. } => *delta_pt,
            Ajuste::FilaEnFormas { delta_pt, .. } => *delta_pt,
        }
    }
}

/// Medida de un párrafo contra sus líneas del PDF.
struct MedidaParrafo {
    /// Sangría izquierda objetivo (None = no se pudo medir).
    izq: Option<f32>,
    /// Sangría derecha objetivo (None = no se pudo medir).
    der: Option<f32>,
}

/// Mide la sangría de un párrafo: sus líneas del PDF, emparejadas
/// por texto, contra el borde de su columna. Devuelve None si el
/// texto no se encuentra, es ambiguo o las líneas no son coherentes.
/// Consume las líneas del PDF que forman un párrafo del modelo, en
/// orden (se permiten huecos: en dos columnas las líneas de la otra
/// columna se intercalan). Devuelve los índices de las líneas
/// consumidas, o None si el texto es corto, ambiguo (dos primeras
/// palabras repetidas) o la cobertura es menor del 60%. Lo usan
/// `medir_parrafo` (sangrías) y `medir_huecos` (v0.58: primera y
/// última línea del párrafo).
fn consumir_parrafo(
    texto_modelo: &str,
    lineas: &[LineaPdf],
    indice: &HashMap<String, Vec<usize>>,
) -> Option<Vec<usize>> {
    let norm = compacto(texto_modelo);
    if norm.chars().count() < 10 {
        return None;
    }
    let candidatos = indice.get(&clave_inicio(texto_modelo))?;
    if candidatos.len() != 1 {
        return None; // ambiguo (o sin correspondencia si es 0: el ? ya lo cubre)
    }
    let inicio = candidatos[0];
    // Consumir las líneas del párrafo en orden (se permiten huecos:
    // en dos columnas las líneas de la otra columna se intercalan).
    let mut resto = norm.as_str();
    let total = norm.chars().count();
    let mut usadas: Vec<usize> = Vec::new();
    let mut saltos = 0usize;
    let mut i = inicio;
    while i < lineas.len() && i < inicio + 400 && !resto.is_empty() {
        let c = compacto(&lineas[i].texto);
        if c.chars().count() < 1 {
            i += 1;
            continue;
        }
        if resto.starts_with(&c) {
            resto = &resto[c.len()..];
            usadas.push(i);
            saltos = 0;
        } else if c.ends_with('-') && resto.starts_with(&c[..c.len() - 1]) {
            // Palabra partida por guión al final del renglón.
            resto = &resto[c.len() - 1..];
            usadas.push(i);
            saltos = 0;
        } else {
            saltos += 1;
            if saltos > 200 {
                break;
            }
        }
        i += 1;
    }
    if usadas.is_empty() {
        return None;
    }
    // Cobertura: al menos el 60% del texto tiene que venir de las
    // líneas consumidas; si no, el emparejamiento no es de fiar.
    let cubierto = total - resto.chars().count();
    if cubierto * 100 < total * 60 {
        return None;
    }
    Some(usadas)
}

fn medir_parrafo(
    texto_modelo: &str,
    lineas: &[LineaPdf],
    indice: &HashMap<String, Vec<usize>>,
    estado: EstadoSeccion,
    config: &Config,
) -> Option<MedidaParrafo> {
    let usadas_idx = consumir_parrafo(texto_modelo, lineas, indice)?;
    let usadas: Vec<&LineaPdf> = usadas_idx.iter().map(|&i| &lineas[i]).collect();
    // Desplazamientos a izquierda y derecha por línea.
    let mut off_izq: Vec<f32> = Vec::with_capacity(usadas.len());
    let mut off_der: Vec<f32> = Vec::with_capacity(usadas.len());
    for l in &usadas {
        let (ci, cd) = estado.columna_de(l.x);
        off_izq.push(l.x - ci);
        off_der.push(cd - l.x1);
    }
    let mediana = |mut v: Vec<f32>| -> f32 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let med_izq = mediana(off_izq.clone());
    let coherente_izq = off_izq.iter().all(|o| (*o - med_izq).abs() <= 2.0);
    let izq = if coherente_izq {
        Some(if med_izq > config.comparador_umbral_sangria_pt { med_izq } else { 0.0 })
    } else {
        None
    };
    // Derecha: sin la última línea (corta por ser el final del
    // párrafo). Solo se usa para corregir una sangría declarada.
    let der = if usadas.len() >= 2 {
        let sin_ultima = &off_der[..off_der.len() - 1];
        let med_der = mediana(sin_ultima.to_vec());
        let coherente = sin_ultima.iter().all(|o| (*o - med_der).abs() <= 2.0);
        if coherente {
            Some(med_der.max(0.0))
        } else {
            None
        }
    } else {
        None
    };
    Some(MedidaParrafo { izq, der })
}

// ---------------------------------------------------------------------
// Medición por tipo
// ---------------------------------------------------------------------

/// Avisa en el log cuando una secuencia no cuadra (el borrador trae
/// otro número de elementos que el modelo): esa clase no se compara
/// en esta pasada. Es un aviso, no un fallo: la conversión sigue.
fn avisar_descuadre(clase: &str, en_borrador: usize, en_modelo: usize) {
    crate::registro_logs::log_aviso(
        None,
        "vera",
        &format!(
            "no se pudieron comparar {}: el borrador trae {} y el modelo {} (las secuencias no cuadran; esa clase no se ajusta en esta pasada)",
            clase, en_borrador, en_modelo
        ),
    );
}

/// Mide las anclas: compara lo declarado con el PDF y propone mover
/// el modelo a su rectángulo del PDF cuando el modelo se desvía.
/// Los cuadros de texto solo se verifican (su caja es sintética).
fn medir_anclas(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    sec: &SecuenciasModelo,
    candidatos: &[CandidatoPdf],
    lineas: &[LineaPdf],
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    let mut ajustes: Vec<Ajuste> = Vec::new();
    if geo.anclas.len() != sec.anclas.len() {
        // El escritor cambió la forma de emitir anclas: no se puede
        // alinear por orden; esta clase no se ajusta en esta pasada.
        avisar_descuadre("las anclas", geo.anclas.len(), sec.anclas.len());
        resumen.sin_correspondencia += 1;
        return ajustes;
    }
    for (i, (idx, kind)) in sec.anclas.iter().enumerate() {
        // (v0.72, R57) Hermanas de un racimo descompuesto: entre
        // todas son la figura que antes era una imagen agrupada;
        // solo la cabeza se mide, las demás no cuentan como
        // elementos ni como sin correspondencia.
        let es_hermana = matches!(
            doc.bloques.get(*idx),
            Some(Bloque::Forma { de_racimo: true, .. })
        ) && *idx > 0
            && matches!(
                doc.bloques.get(idx - 1),
                Some(Bloque::Forma { de_racimo: true, .. })
            );
        if es_hermana {
            continue;
        }
        let word = &geo.anclas[i];
        resumen.comparados_ancla += 1;
        if !word.relativo_pagina {
            resumen.sin_correspondencia += 1;
            continue;
        }
        let clase_word = word.clase();
        let clase_ok = match kind {
            KindAncla::ImagenAnclada => clase_word == "imagen",
            KindAncla::Dibujo => clase_word == "dibujo",
            KindAncla::Forma { .. } => clase_word == "forma" || clase_word == "racimo",
            KindAncla::CuadroTexto => clase_word == "cuadro",
        };
        if !clase_ok {
            resumen.sin_correspondencia += 1;
            continue;
        }
        match kind {
            KindAncla::CuadroTexto => {
                medir_cuadro_texto(doc, *idx, word, lineas, resumen, config);
            }
            KindAncla::Forma { detras: true } => {
                medir_banda(doc, *idx, word, candidatos, resumen, &mut ajustes, config);
            }
            KindAncla::ImagenAnclada | KindAncla::Dibujo | KindAncla::Forma { .. } => {
                medir_ancla_rect(doc, *idx, word, candidatos, resumen, &mut ajustes, config);
            }
        }
    }
    ajustes
}

/// Rectángulo del modelo de un bloque anclado (si lo tiene).
fn rect_modelo(bloque: &Bloque) -> Option<(f32, f32, f32, f32)> {
    match bloque {
        Bloque::ImagenAnclada {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        }
        | Bloque::Dibujo {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        }
        | Bloque::Forma {
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
            ..
        } => Some((*x_pt, *y_pt, *ancho_pt, *alto_pt)),
        _ => None,
    }
}

/// Color de relleno del modelo de una forma (si lo tiene).
fn color_modelo(bloque: &Bloque) -> Option<(u8, u8, u8)> {
    match bloque {
        Bloque::Forma {
            color_relleno, ..
        } => *color_relleno,
        _ => None,
    }
}

/// Mide un ancla de imagen/dibujo/forma contra el PDF.
fn medir_ancla_rect(
    doc: &DocumentoSalida,
    idx: usize,
    word: &AnclaWord,
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
    ajustes: &mut Vec<Ajuste>,
    config: &Config,
) {
    let kinds: &[KindPdf] = match doc.bloques[idx] {
        Bloque::Forma { .. } => &[KindPdf::Dibujo],
        _ => &[KindPdf::Imagen, KindPdf::Dibujo],
    };
    let color = word.color_relleno;
    match emparejar(
        word.x_pt,
        word.y_pt,
        word.ancho_pt,
        word.alto_pt,
        color,
        false,
        kinds,
        candidatos,
        config,
    ) {
        Ok(Some(ci)) => {
            let pdf = &candidatos[ci];
            let dif_declarada = (word.x_pt - pdf.x).abs().max((word.y_pt - pdf.y).abs())
                .max((word.ancho_pt - pdf.ancho).abs())
                .max((word.alto_pt - pdf.alto).abs());
            if dif_declarada <= config.comparador_tol_ajuste_pt {
                // Alineado: nada que hacer.
            } else if let Some((mx, my, mw, mh)) = rect_modelo(&doc.bloques[idx]) {
                let dif_modelo = (mx - pdf.x).abs().max((my - pdf.y).abs())
                    .max((mw - pdf.ancho).abs())
                    .max((mh - pdf.alto).abs());
                if dif_modelo > config.comparador_tol_ajuste_pt {
                    let dx = (mx - pdf.x).abs().max((my - pdf.y).abs());
                    let dx = dx.min(config.comparador_max_correccion_pt);
                    ajustes.push(Ajuste::Ancla {
                        idx,
                        x: pdf.x,
                        y: pdf.y,
                        ancho: pdf.ancho,
                        alto: pdf.alto,
                        delta_pt: dx,
                    });
                } else {
                    // El modelo ya es el PDF: el escritor se desvía
                    // (recorte) y no se le pelea.
                    resumen.desviacion_escritor += 1;
                }
            }
            // Color de relleno de una forma (si el rectángulo ya
            // cuadra o no: el color es un valor aparte).
            if matches!(doc.bloques[idx], Bloque::Forma { .. }) {
                if let (Some(declarado), Some(pdf_color)) = (color, pdf.color) {
                    if declarado != pdf_color {
                        if color_modelo(&doc.bloques[idx]) != Some(pdf_color) {
                            ajustes.push(Ajuste::ColorForma {
                                idx,
                                relleno: Some(pdf_color),
                                delta_pt: 0.0,
                            });
                        } else {
                            resumen.desviacion_escritor += 1;
                        }
                    }
                }
            }
        }
        Ok(None) => {
            resumen.sin_correspondencia += 1;
        }
        Err(_) => {
            resumen.ambiguos += 1;
        }
    }
}

/// Mide una banda (forma detrás del texto): lo que manda es el borde
/// inferior (el escritor recorta por arriba lo que rebasa la página
/// y encoge el alto para que el borde inferior quede en su sitio).
fn medir_banda(
    doc: &DocumentoSalida,
    idx: usize,
    word: &AnclaWord,
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
    ajustes: &mut Vec<Ajuste>,
    config: &Config,
) {
    let color_pdf = color_modelo(&doc.bloques[idx]);
    // Candidatos: rellenos del mismo color, con el mismo borde
    // inferior (a 2 pt), el mismo ancho y la misma x.
    let mut mejores: Vec<(usize, f32)> = Vec::new();
    for (i, c) in candidatos.iter().enumerate() {
        if c.kind != KindPdf::Relleno {
            continue;
        }
        if let (Some(a), Some(b)) = (color_pdf, c.color) {
            if a != b {
                continue;
            }
        }
        if (c.ancho - word.ancho_pt).abs() > config.comparador_tol_tam_pt {
            continue;
        }
        if (c.x - word.x_pt).abs() > config.comparador_tol_pos_pt {
            continue;
        }
        let dist = (c.fondo() - (word.y_pt + word.alto_pt)).abs();
        if dist <= config.comparador_tol_pos_pt {
            mejores.push((i, dist));
        }
    }
    mejores.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let elegido = match mejores.as_slice() {
        [] => None,
        [(i, _)] => Some(*i),
        [(i, d0), (_, d1), ..] => {
            if *d1 > 0.0 && *d0 * config.comparador_factor_desempate <= *d1 {
                Some(*i)
            } else {
                resumen.ambiguos += 1;
                return;
            }
        }
    };
    let Some(ci) = elegido else {
        resumen.sin_correspondencia += 1;
        return;
    };
    let pdf = &candidatos[ci];
    let fondo_word = word.y_pt + word.alto_pt;
    if (fondo_word - pdf.fondo()).abs() > config.comparador_tol_ajuste_pt {
        // El borde inferior se mueve: el modelo va al rectángulo PDF.
        if let Some((_mx, my, _mw, mh)) = rect_modelo(&doc.bloques[idx]) {
            if ((my + mh) - pdf.fondo()).abs() > config.comparador_tol_ajuste_pt {
                let delta = ((my + mh) - pdf.fondo()).abs().min(config.comparador_max_correccion_pt);
                ajustes.push(Ajuste::Ancla {
                    idx,
                    x: pdf.x,
                    y: pdf.y,
                    ancho: pdf.ancho,
                    alto: pdf.alto,
                    delta_pt: delta,
                });
            } else {
                resumen.desviacion_escritor += 1;
            }
        }
    }
    // Color: la banda es su color; si difiere y el modelo también,
    // se corrige el modelo.
    if let (Some(declarado), Some(pdf_color)) = (word.color_relleno, pdf.color) {
        if declarado != pdf_color && color_modelo(&doc.bloques[idx]) != Some(pdf_color) {
            ajustes.push(Ajuste::ColorForma {
                idx,
                relleno: Some(pdf_color),
                delta_pt: 0.0,
            });
        }
    }
}

/// Verifica un cuadro de texto por su texto (su caja es sintética:
/// no se mueve; solo se comprueba que su parte superior cae donde
/// el PDF pone su primera línea).
fn medir_cuadro_texto(
    doc: &DocumentoSalida,
    idx: usize,
    word: &AnclaWord,
    lineas: &[LineaPdf],
    resumen: &mut ResumenComparador,
    config: &Config,
) {
    let texto = match &doc.bloques[idx] {
        Bloque::CuadroTexto { parrafos, .. } => parrafos
            .iter()
            .flat_map(|p| p.corridas.iter().map(|c| c.texto.as_str()))
            .collect::<String>(),
        _ => return,
    };
    let clave = compacto(&texto);
    let clave: String = clave.chars().take(24).collect();
    if clave.chars().count() < 8 {
        resumen.sin_correspondencia += 1;
        return;
    }
    let mut halladas: Vec<&LineaPdf> = Vec::new();
    for l in lineas {
        if compacto(&l.texto).starts_with(&clave) {
            halladas.push(l);
        }
    }
    if halladas.len() != 1 {
        if halladas.is_empty() {
            resumen.sin_correspondencia += 1;
        } else {
            resumen.ambiguos += 1;
        }
        return;
    }
    let linea = halladas[0];
    // La caja empieza 0,9× el tamaño por encima de la primera
    // baseline (la fórmula de la reconstrucción).
    let arriba_pdf = linea.y - config.comparador_tope_parrafo_factor * linea.tamano;
    if (word.y_pt - arriba_pdf).abs() > config.comparador_tol_desviacion_pt {
        resumen.desviacion_escritor += 1;
    }
}

/// Mide los párrafos: su sangría contra el borde de su columna.
fn medir_parrafos(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    sec: &SecuenciasModelo,
    lineas: &[LineaPdf],
    indice: &HashMap<String, Vec<usize>>,
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    let mut ajustes: Vec<Ajuste> = Vec::new();
    if geo.parrafos.len() != sec.parrafos.len() {
        avisar_descuadre("los párrafos", geo.parrafos.len(), sec.parrafos.len());
        resumen.sin_correspondencia += 1;
        return ajustes;
    }
    for (i, (idx, estado)) in sec.parrafos.iter().enumerate() {
        let word = &geo.parrafos[i];
        let bloque = &doc.bloques[*idx];
        let (corridas, lista, capitular, centrado_m, al_der_m) = match bloque {
            Bloque::Parrafo {
                corridas,
                lista,
                capitular,
                centrado,
                alineacion_derecha,
                ..
            } => (
                corridas,
                lista.is_some(),
                capitular.is_some(),
                *centrado,
                *alineacion_derecha,
            ),
            _ => continue,
        };
        // Listas, capitulares, centrados y alineados a la derecha
        // tienen su propia geometría: no se mide su sangría.
        if lista || capitular || centrado_m || al_der_m || word.centrado || word.alineacion_derecha
        {
            continue;
        }
        resumen.comparados_parrafo += 1;
        let texto_modelo: String =
            corridas.iter().map(|c| c.texto.as_str()).collect();
        // Ambigüedad del arranque (dos líneas con las mismas dos
        // primeras palabras): no se mueve nada.
        match indice.get(&clave_inicio(&texto_modelo)) {
            None => {
                resumen.sin_correspondencia += 1;
                continue;
            }
            Some(v) if v.len() > 1 => {
                resumen.ambiguos += 1;
                continue;
            }
            _ => {}
        }
        let Some(medida) = medir_parrafo(&texto_modelo, lineas, indice, *estado, config) else {
            resumen.sin_correspondencia += 1;
            continue;
        };
        let mut izq: Option<Option<f32>> = None;
        let mut der: Option<Option<f32>> = None;
        let mut delta: f32 = 0.0;
        if let Some(objetivo) = medida.izq {
            let declarado = word.ind_izq_pt.unwrap_or(0.0);
            if (declarado - objetivo).abs() > config.comparador_tol_sangria_pt {
                izq = Some(if objetivo > config.comparador_sangria_min_pt {
                    Some(objetivo)
                } else {
                    None
                });
                delta = delta.max((declarado - objetivo).abs());
            }
        }
        if let Some(declarada_der) = word.ind_der_pt {
            if let Some(objetivo_der) = medida.der {
                if (declarada_der - objetivo_der).abs() > config.comparador_tol_sangria_pt {
                    der = Some(if objetivo_der > config.comparador_sangria_min_pt {
                        Some(objetivo_der)
                    } else {
                        None
                    });
                    delta = delta.max((declarada_der - objetivo_der).abs());
                }
            }
        }
        if izq.is_some() || der.is_some() {
            ajustes.push(Ajuste::SangriaParrafo {
                idx: *idx,
                izq,
                der,
                delta_pt: delta.min(config.comparador_max_correccion_pt),
            });
        }
    }
    ajustes
}

/// Mide las tablas: su sangría contra el borde izquierdo medido del
/// PDF; los anchos de columna solo se verifican (el escritor los
/// escala o redistribuye a propósito).
fn medir_tablas(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    sec: &SecuenciasModelo,
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    let mut ajustes: Vec<Ajuste> = Vec::new();
    if geo.tablas.len() != sec.tablas.len() {
        avisar_descuadre("las tablas", geo.tablas.len(), sec.tablas.len());
        resumen.sin_correspondencia += 1;
        return ajustes;
    }
    for (i, (idx, estado)) in sec.tablas.iter().enumerate() {
        let word = &geo.tablas[i];
        resumen.comparados_tabla += 1;
        let (anchos_pt, x_pt) = match &doc.bloques[*idx] {
            Bloque::Tabla {
                anchos_pt, x_pt, ..
            } => (anchos_pt, *x_pt),
            _ => continue,
        };
        // Anchos: si el total declarado es menor que el del modelo,
        // el escritor escaló la tabla al ancho útil; si el total
        // cuadra pero una columna difiere, redistribuyó (columna de
        // números). En ambos casos es a propósito: no se toca.
        let total_modelo: f32 = anchos_pt.iter().sum();
        if (word.total_pt - total_modelo).abs() > 1.0 {
            resumen.desviacion_escritor += 1;
        } else if word.anchos_pt.len() == anchos_pt.len()
            && word
                .anchos_pt
                .iter()
                .zip(anchos_pt.iter())
                .any(|(a, b)| (a - b).abs() > 1.0)
        {
            resumen.desviacion_escritor += 1;
        }
        // Sangría: el borde izquierdo medido menos el margen.
        let Some(x) = x_pt else {
            continue; // sin posición medida (firmas): al margen.
        };
        let ml = estado.margenes.3;
        let mr = estado.margenes.1;
        let usable = (estado.ancho_pag - ml - mr).max(0.0);
        let cabe = (usable - word.total_pt).max(0.0);
        let objetivo = (x - ml).clamp(0.0, cabe);
        if (word.ind_pt - objetivo).abs() > config.comparador_tol_sangria_pt {
            ajustes.push(Ajuste::SangriaTabla {
                idx: *idx,
                sangria: objetivo,
                delta_pt: (word.ind_pt - objetivo).abs().min(config.comparador_max_correccion_pt),
            });
        }
    }
    ajustes
}

/// Verifica las imágenes en línea (sin ajustar: el escritor las
/// topa al ancho útil a propósito y el modelo ya trae su tamaño
/// medido del PDF).
fn medir_inlines(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    sec: &SecuenciasModelo,
    resumen: &mut ResumenComparador,
    config: &Config,
) {
    if geo.inlines.len() != sec.inlines.len() {
        avisar_descuadre("las imágenes en línea", geo.inlines.len(), sec.inlines.len());
        resumen.sin_correspondencia += 1;
        return;
    }
    for (i, (idx, sub, kind)) in sec.inlines.iter().enumerate() {
        let word = &geo.inlines[i];
        resumen.comparados_inline += 1;
        let clase_ok = match kind {
            KindInline::Imagen => word.clase() == "imagen",
            KindInline::Dibujo => word.clase() == "dibujo",
            KindInline::Forma => word.clase() == "forma",
            KindInline::CuadroTexto => word.clase() == "cuadro",
        };
        if !clase_ok {
            resumen.sin_correspondencia += 1;
            continue;
        }
        let (ancho, alto) = match &doc.bloques[*idx] {
            Bloque::Imagen {
                ancho_pt, alto_pt, ..
            } => (*ancho_pt, *alto_pt),
            Bloque::Dibujo {
                ancho_pt, alto_pt, ..
            } => (*ancho_pt, *alto_pt),
            Bloque::Forma {
                ancho_pt, alto_pt, ..
            } => (*ancho_pt, *alto_pt),
            Bloque::CuadroTexto {
                ancho_pt, alto_pt, ..
            } => (*ancho_pt, *alto_pt),
            Bloque::FilaImagenes { imagenes, .. } => match imagenes.get(*sub) {
                Some(el) => (el.ancho_pt(), el.alto_pt()),
                None => continue,
            },
            _ => continue,
        };
        if (word.ancho_pt - ancho).abs() > config.comparador_tol_ajuste_pt
            || (word.alto_pt - alto).abs() > config.comparador_tol_ajuste_pt
        {
            // El escritor topó el tamaño al ancho útil: a propósito.
            resumen.desviacion_escritor += 1;
        }
    }
}

/// Mide todos los ajustes de una pasada y actualiza los contadores
/// de esa pasada (los de ajustes acumulan entre pasadas).
/// Pase de solapes entre anclas (v0.43, punto 3): dos fotos
/// ancladas cercanas que se solapan en el render, o que casi se
/// tocan con sus pies en columnas distintas (Figs. 47.1/47.2: dos
/// fotos a 3.3 pt, pies en columnas opuestas, cada una cruzando el
/// canal entre columnas). Reglas generales, nunca parches:
/// - Solape real (>2 pt en ambos ejes, en la geometría declarada del
///   Word): se mueve la segunda ancla (la posterior en orden de
///   documento) hacia abajo lo justo para deshacer el solape (+2 pt),
///   acotado por comparador_max_correccion_pt; si el desplazamiento
///   necesario supera el tope, no se mueve nada (se deja constancia
///   en el resumen) y no se atraviesa un cambio de página (el
///   desplazamiento es vertical dentro de la misma página: la
///   guarda de aplicar_ajustes ya topa la y).
/// - Casi juntas (hueco vertical entre -2 y 15 pt, solape horizontal
///   >50% del ancho menor) con pies en columnas distintas: se
///   degradan AMBAS a flujo en línea, en orden de documento (dejan
///   de ser anclas y se apilan en vertical a ancho completo).
/// - Nunca se mueven ni se degradan las bandas (detras) ni los
///   cuadros de texto; solo fotos (ImagenAnclada/Dibujo).
/// - Solo se comparan anclas consecutivas en orden de documento (las
///   que comparten portador o van seguidas van en la misma página
///   del Word; la geometría del Word no trae nº de página).
/// Devuelve los ajustes (Ancla o AnclaALinea).
fn medir_solapes_anclas(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    sec: &SecuenciasModelo,
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    let mut ajustes: Vec<Ajuste> = Vec::new();
    if geo.anclas.len() != sec.anclas.len() {
        return ajustes;
    }
    // Columna de un pie por sus sangrías: izquierda si se estrecha
    // por la derecha, derecha si se estrecha por la izquierda.
    fn columna_pie(b: &Bloque) -> Option<u8> {
        if let Bloque::Parrafo {
            sangria_izquierda_pt,
            sangria_derecha_pt,
            ..
        } = b
        {
            let izq = sangria_izquierda_pt.unwrap_or(0.0);
            let der = sangria_derecha_pt.unwrap_or(0.0);
            if der > 100.0 && izq < 100.0 {
                Some(0)
            } else if izq > 100.0 && der < 100.0 {
                Some(1)
            } else {
                None
            }
        } else {
            None
        }
    }
    // Pie más cercano a un ancla (hacia atrás hasta 8 bloques, luego
    // hacia adelante hasta 8).
    fn pie_cercano(doc: &DocumentoSalida, idx_modelo: usize) -> Option<usize> {
        let n = doc.bloques.len();
        let mut k = idx_modelo;
        let mut pasos = 0;
        while k > 0 && pasos < 8 {
            k -= 1;
            pasos += 1;
            if crate::reconstruccion_figuras::es_pie_figura(&doc.bloques[k]) {
                return Some(k);
            }
        }
        let mut k = idx_modelo;
        let mut pasos = 0;
        while k + 1 < n && pasos < 8 {
            k += 1;
            pasos += 1;
            if crate::reconstruccion_figuras::es_pie_figura(&doc.bloques[k]) {
                return Some(k);
            }
        }
        None
    }
    let es_foto = |kind: &KindAncla| matches!(kind, KindAncla::ImagenAnclada | KindAncla::Dibujo);
    let mut i = 0usize;
    while i + 1 < sec.anclas.len() {
        let (idx_a, kind_a) = sec.anclas[i];
        let (idx_b, kind_b) = sec.anclas[i + 1];
        if !es_foto(&kind_a) || !es_foto(&kind_b) {
            i += 1;
            continue;
        }
        let wa = &geo.anclas[i];
        let wb = &geo.anclas[i + 1];
        if !wa.relativo_pagina || !wb.relativo_pagina || wa.detras || wb.detras {
            i += 1;
            continue;
        }
        let sol_x = (wa.x_pt + wa.ancho_pt).min(wb.x_pt + wb.ancho_pt)
            - wa.x_pt.max(wb.x_pt);
        let sol_y = (wa.y_pt + wa.alto_pt).min(wb.y_pt + wb.alto_pt)
            - wa.y_pt.max(wb.y_pt);
        // Solape real: mover la segunda hacia abajo lo justo.
        if sol_x > 2.0 && sol_y > 2.0 {
            let desplaza = sol_y + 2.0;
            if desplaza <= config.comparador_max_correccion_pt {
                let (x, y, ancho, alto) = match rect_modelo(&doc.bloques[idx_b]) {
                    Some(r) => r,
                    None => {
                        i += 1;
                        continue;
                    }
                };
                ajustes.push(Ajuste::Ancla {
                    idx: idx_b,
                    x,
                    y: y + desplaza,
                    ancho,
                    alto,
                    delta_pt: desplaza,
                });
                resumen.solapes_ancla += 1;
            }
            i += 1;
            continue;
        }
        // Casi juntas con pies en columnas distintas: degradar ambas.
        let hueco_y = wa.y_pt.max(wb.y_pt)
            - (wa.y_pt + wa.alto_pt).min(wb.y_pt + wb.alto_pt);
        let ancho_menor = wa.ancho_pt.min(wb.ancho_pt).max(1.0);
        if (-2.0..=15.0).contains(&hueco_y) && sol_x > 0.5 * ancho_menor {
            let pie_a = pie_cercano(doc, idx_a);
            let pie_b = pie_cercano(doc, idx_b);
            let distintas = match (pie_a, pie_b) {
                (Some(pa), Some(pb)) if pa != pb => {
                    match (columna_pie(&doc.bloques[pa]), columna_pie(&doc.bloques[pb])) {
                        (Some(ca), Some(cb)) => ca != cb,
                        _ => false,
                    }
                }
                _ => false,
            };
            if distintas {
                ajustes.push(Ajuste::AnclaALinea {
                    idx: idx_a,
                    delta_pt: 0.0,
                });
                ajustes.push(Ajuste::AnclaALinea {
                    idx: idx_b,
                    delta_pt: 0.0,
                });
                resumen.solapes_ancla += 1;
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    ajustes
}

// ---------------------------------------------------------------------
// Huecos verticales entre elementos consecutivos (v0.58)
// ---------------------------------------------------------------------

/// Tolerancia de hueco (pt): por debajo, el DOCX y el PDF se dan
/// por iguales. Es el suelo de ruido de la comparación visual: el
/// hueco del PDF se mide entre glifos, y el del DOCX (después +
/// antes) no incluye la holgura de la caja de línea bajo la última
/// línea del párrafo anterior ((factor − 1) × tamaño: ~4.4 pt con
/// 11 pt e interlineado 1.40×, ~7 pt con un título de 18 pt). Un
/// defecto real de espaciado (doble conteo, hueco sin medir) es de
/// 10 pt o más, así que 8 pt lo separa del ruido sin esconderlo.
const TOL_HUECO_PT: f32 = 8.0;

/// Fragmento de texto para el informe (máx. 30 caracteres).
fn recortar(texto: &str) -> String {
    let t: String = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = t.chars().take(30).collect();
    if t.chars().count() > 30 {
        s.push('…');
    }
    s
}

/// Un elemento real del flujo con su correspondencia en el PDF.
struct ElementoHueco {
    /// Índice en geo.flujo.
    idx_flujo: usize,
    /// Borde superior en el PDF (pt): primera línea − ascenso, o
    /// y del candidato (imagen).
    y_arriba: f32,
    /// Borde inferior en el PDF (pt): última línea + descenso, o
    /// y + alto del candidato (imagen).
    y_abajo: f32,
    /// Página del PDF de la primera línea / del candidato.
    pagina_arriba: usize,
    /// Página del PDF de la última línea / del candidato.
    pagina_abajo: usize,
    /// Fragmento de texto para el informe ("[imagen]" si es imagen).
    texto: String,
    /// Clase en el flujo (Texto/Imagen).
    kind: KindFlujo,
    /// Texto completo del párrafo (para emparejar con el bloque
    /// del modelo al corregir el hueco, R39; vacío en imagen).
    texto_completo: String,
}

/// Mide los huecos verticales entre elementos consecutivos del
/// flujo, reporta las desviaciones y (v0.64, R39) devuelve el
/// reacomodo del motor: mover el espacio-antes del elemento
/// siguiente cuando es un párrafo de texto con correspondencia
/// única en el modelo, acotado por ronda. `hueco_docx =
/// A.despues + Σ(alturas de sintéticos) + B.antes`, donde un
/// sintético aporta su antes + su línea + su después;
/// `hueco_pdf = B.y_arriba − A.y_abajo` (texto: base ∓ 0.8/0.2×
/// tamaño; imagen: y / y+alto del candidato). Se salta el par si:
/// no hay correspondencia en algún lado, hay un elemento real sin
/// emparejar entre medias (su altura no se conoce), hay una tabla
/// entre medias, están en páginas distintas del PDF, o el hueco
/// del PDF es < −2 (otra columna o reordenado). Desviación si
/// |docx − pdf| > TOL_HUECO_PT.
fn medir_huecos(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    lineas: &[LineaPdf],
    indice: &HashMap<String, Vec<usize>>,
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    // (v0.64, R39) Bloques párrafo del modelo por texto compacto:
    // el reacomodo de un hueco solo toca el párrafo siguiente si
    // su texto aparece UNA vez en el modelo (ambiguo = no tocar).
    let mut parrafos_modelo: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, bloque) in doc.bloques.iter().enumerate() {
        if let Bloque::Parrafo { corridas, capitular, .. } = bloque {
            if capitular.is_some() {
                continue;
            }
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let clave = compacto(&texto);
            if clave.chars().count() >= 10 {
                parrafos_modelo.entry(clave).or_default().push(idx);
            }
        }
    }
    let mut ajustes: Vec<Ajuste> = Vec::new();
    // (v0.68, R50) Mapa espaciador del flujo → bloque Espaciador del
    // modelo, por alineación de secuencias (orden + altura ±0,15 pt;
    // el escritor redondea a twips). Las secuencias no siempre
    // cuadran en cantidad (un espaciador junto a un cambio de
    // sección puede no emitirse), así que se alinea por
    // programación dinámica maximizando coincidencias en orden; un
    // espaciador sin pareja queda fuera de la palanca.
    let esp_modelo: Vec<(usize, f32)> = doc
        .bloques
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Bloque::Espaciador { alto_pt } => Some((i, *alto_pt)),
            _ => None,
        })
        .collect();
    let esp_flujo: Vec<(usize, f32)> = geo
        .flujo
        .iter()
        .enumerate()
        .filter(|(_, f)| f.kind == KindFlujo::Espaciador)
        .map(|(i, f)| (i, f.altura_linea_pt))
        .collect();
    let mapa_espaciador: HashMap<usize, usize> = {
        let (n, m) = (esp_modelo.len(), esp_flujo.len());
        // dp[i][j] = coincidencias máximas con modelo[i..] y flujo[j..].
        let mut dp = vec![vec![0usize; m + 1]; n + 1];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let casa = (esp_modelo[i].1 - esp_flujo[j].1).abs() <= 0.15;
                dp[i][j] = dp[i + 1][j]
                    .max(dp[i][j + 1])
                    .max(if casa { dp[i + 1][j + 1] + 1 } else { 0 });
            }
        }
        let mut mapa = HashMap::new();
        let (mut i, mut j) = (0usize, 0usize);
        while i < n && j < m {
            let casa = (esp_modelo[i].1 - esp_flujo[j].1).abs() <= 0.15;
            if casa && dp[i][j] == dp[i + 1][j + 1] + 1 {
                mapa.insert(esp_flujo[j].0, esp_modelo[i].0);
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        mapa
    };
    if std::env::var_os("NWISH_DEBUG_HUECOS").is_some() {
        eprintln!(
            "ESPACIADORES modelo {} flujo {} emparejados {}",
            esp_modelo.len(),
            esp_flujo.len(),
            mapa_espaciador.len()
        );
    }
    // Traza de diagnóstico (NWISH_DEBUG_HUECOS=1): cobertura por
    // regla de salto (cuántos pares se miden y por qué se saltan
    // los demás).
    let traza = std::env::var_os("NWISH_DEBUG_HUECOS").is_some();
    let mut n_texto = 0usize;
    let mut n_imagen = 0usize;
    let mut salta_real = 0usize;
    let mut salta_tabla = 0usize;
    let mut salta_pagina = 0usize;
    let mut salta_negativo = 0usize;
    // 1. Correspondencias PDF de los elementos reales, en orden.
    // Imágenes: emparejamiento voraz por tamaño y orden (sin
    // posición: un inline no declara dónde cae en la página).
    let mut usados_cand: Vec<bool> = vec![false; candidatos.len()];
    let mut reales: Vec<ElementoHueco> = Vec::new();
    for (i, f) in geo.flujo.iter().enumerate() {
        match f.kind {
            KindFlujo::Texto => {
                let Some(usadas) = consumir_parrafo(&f.texto, lineas, indice) else {
                    continue;
                };
                n_texto += 1;
                let primera = &lineas[usadas[0]];
                let ultima = &lineas[usadas[usadas.len() - 1]];
                reales.push(ElementoHueco {
                    idx_flujo: i,
                    y_arriba: primera.y - 0.8 * primera.tamano,
                    y_abajo: ultima.y + 0.2 * ultima.tamano,
                    pagina_arriba: primera.pagina,
                    pagina_abajo: ultima.pagina,
                    texto: recortar(&f.texto),
                    kind: KindFlujo::Texto,
                    texto_completo: f.texto.clone(),
                });
            }
            KindFlujo::Imagen => {
                // La clase del docPr no dice la fuente del PDF: un
                // dibujo vectorial rasterizado se emite como "Imagen"
                // pero su candidato es un Dibujo; una forma nativa
                // también viene de un dibujo. Se busca en Imagen y
                // Dibujo (nunca en Relleno: un fondo no es figura).
                // Criterio: tamaño exacto (±tol) o misma proporción
                // (el escritor escala al ancho de columna sin
                // deformar). Voraz en orden de documento.
                let mut elegido: Option<usize> = None;
                for (ci, c) in candidatos.iter().enumerate() {
                    if usados_cand[ci] || c.kind == KindPdf::Relleno {
                        continue;
                    }
                    let exacto = (c.ancho - f.ancho_imagen_pt).abs()
                        <= config.comparador_tol_tam_pt
                        && (c.alto - f.alto_imagen_pt).abs()
                            <= config.comparador_tol_tam_pt;
                    let proporcion = f.ancho_imagen_pt > 0.0
                        && f.alto_imagen_pt > 0.0
                        && c.ancho > 0.0
                        && c.alto > 0.0
                        && ((c.ancho / c.alto) / (f.ancho_imagen_pt / f.alto_imagen_pt) - 1.0)
                            .abs()
                            <= 0.05;
                    if exacto || proporcion {
                        elegido = Some(ci);
                        break;
                    }
                }
                let Some(ci) = elegido else { continue };
                usados_cand[ci] = true;
                n_imagen += 1;
                let c = &candidatos[ci];
                reales.push(ElementoHueco {
                    idx_flujo: i,
                    y_arriba: c.y,
                    y_abajo: c.y + c.alto,
                    pagina_arriba: c.pagina,
                    pagina_abajo: c.pagina,
                    texto: "[imagen]".to_string(),
                    kind: KindFlujo::Imagen,
                    texto_completo: String::new(),
                });
            }
            _ => {}
        }
    }
    // 2. Recorrido de pares consecutivos.
    let posiciones_tabla: Vec<usize> = geo.tablas.iter().map(|t| t.posicion).collect();
    for par in reales.windows(2) {
        let (a, b) = (&par[0], &par[1]);
        let (pa, pb) = (
            geo.flujo[a.idx_flujo].posicion,
            geo.flujo[b.idx_flujo].posicion,
        );
        // Un elemento real sin emparejar entre medias: su altura
        // no se conoce y el hueco saldría corto (falsa desviación).
        if geo.flujo[a.idx_flujo + 1..b.idx_flujo]
            .iter()
            .any(|f| f.kind == KindFlujo::Texto || f.kind == KindFlujo::Imagen)
        {
            salta_real += 1;
            continue;
        }
        // Una tabla entre medias: el hueco lo ocupa la tabla, que
        // no entra en v0.58 (límite declarado).
        if posiciones_tabla.iter().any(|&t| t > pa && t < pb) {
            salta_tabla += 1;
            continue;
        }
        // Páginas distintas del PDF: el salto de página del Word
        // no es un hueco medible.
        if a.pagina_abajo != b.pagina_arriba {
            salta_pagina += 1;
            continue;
        }
        let hueco_pdf = b.y_arriba - a.y_abajo;
        // Hueco negativo grande: otra columna o reordenado
        // (límite declarado).
        if hueco_pdf < -2.0 {
            salta_negativo += 1;
            continue;
        }
        // Hueco en el DOCX: después de A + sintéticos intermedios
        // + antes de B. Un sintético aporta su antes + su línea +
        // su después.
        let mut hueco_docx =
            geo.flujo[a.idx_flujo].despues_pt + geo.flujo[b.idx_flujo].antes_pt;
        for f in &geo.flujo[a.idx_flujo + 1..b.idx_flujo] {
            hueco_docx += f.antes_pt + f.altura_linea_pt + f.despues_pt;
        }
        resumen.comparados_hueco += 1;
        resumen.suma_desviacion_hueco_pt += (hueco_docx - hueco_pdf).abs();
        if (hueco_docx - hueco_pdf).abs() > TOL_HUECO_PT {
            resumen.desviaciones_hueco += 1;
            if resumen.huecos.len() < 50 {
                resumen.huecos.push(DesviacionHueco {
                    texto_a: a.texto.clone(),
                    texto_b: b.texto.clone(),
                    hueco_docx_pt: hueco_docx,
                    hueco_pdf_pt: hueco_pdf,
                    pagina_pdf: a.pagina_abajo,
                });
            }
            if traza {
                let intermedios: Vec<String> = geo.flujo[a.idx_flujo + 1..b.idx_flujo]
                    .iter()
                    .map(|f| {
                        format!(
                            "{:?}(antes {:.1} linea {:.1} despues {:.1})",
                            f.kind, f.antes_pt, f.altura_linea_pt, f.despues_pt
                        )
                    })
                    .collect();
                eprintln!(
                    "HUECO detalle: «{}» despues {:.1} + [{}] + «{}» antes {:.1} (kind {:?})",
                    a.texto,
                    geo.flujo[a.idx_flujo].despues_pt,
                    intermedios.join(", "),
                    b.texto,
                    geo.flujo[b.idx_flujo].antes_pt,
                    b.kind
                );
            }
            // (v0.64, R39) Reacomodo: el motor mueve el
            // espacio-antes efectivo del elemento siguiente en el
            // delta medido, acotado por ronda. Solo párrafos de
            // texto con correspondencia única en el modelo; las
            // imágenes en línea no se tocan (su antes lo fija la
            // reconstrucción y moverlo a ciegas ya regresó páginas
            // en un experimento anterior: límite declarado).
            let mut aplicado_antes = 0.0f32;
            if b.kind == KindFlujo::Texto {
                if let Some(idxs) = parrafos_modelo.get(&compacto(&b.texto_completo)) {
                    if idxs.len() == 1 {
                        let antes_efectivo = geo.flujo[b.idx_flujo].antes_pt;
                        let delta = (hueco_pdf - hueco_docx).clamp(
                            -config.comparador_tope_hueco_pt,
                            config.comparador_tope_hueco_pt,
                        );
                        let objetivo = (antes_efectivo + delta).clamp(0.05, 288.0);
                        if (objetivo - antes_efectivo).abs() > 0.5 {
                            aplicado_antes = objetivo - antes_efectivo;
                            ajustes.push(Ajuste::Hueco {
                                idx: idxs[0],
                                antes_pt: objetivo,
                                delta_pt: aplicado_antes.abs(),
                            });
                        }
                    }
                }
            }
            // (v0.68, R50; v0.69, R53) Palanca del espaciador: si
            // aún sobra o falta hueco tras la palanca del antes
            // (exceso con el antes en el suelo, déficit con el
            // siguiente imagen/tabla, o tope de ronda alcanzado) y
            // entre A y B hay espaciadores con pareja en el modelo,
            // la diferencia vive en ellos. R50 solo tocaba el caso
            // de un espaciador y solo exceso; R53 reparte entre
            // varios en proporción a su altura sobre el suelo de
            // 1 pt (cada uno conserva su posición relativa: el
            // reparto proporcional mueve cada ancla intermedia en
            // la misma fracción, no a ciegas) y también crece ante
            // un déficit. Total acotado por ronda, suelo 1 pt, y la
            // guarda de convergencia revierte la ronda si la
            // métrica empeora.
            let exceso = (hueco_docx + aplicado_antes) - hueco_pdf;
            if exceso.abs() > TOL_HUECO_PT {
                let mut candidatos_esp: Vec<(usize, f32)> = Vec::new();
                for i in a.idx_flujo + 1..b.idx_flujo {
                    if geo.flujo[i].kind != KindFlujo::Espaciador {
                        continue;
                    }
                    if let Some(&idx_modelo) = mapa_espaciador.get(&i) {
                        if let Bloque::Espaciador { alto_pt } = &doc.bloques[idx_modelo] {
                            if !ajustes.iter().any(|x| {
                                matches!(x, Ajuste::HuecoEspaciador { idx, .. } if *idx == idx_modelo)
                            }) {
                                candidatos_esp.push((idx_modelo, *alto_pt));
                            }
                        }
                    }
                }
                if !candidatos_esp.is_empty() {
                    let total = exceso
                        .abs()
                        .min(config.comparador_tope_hueco_pt);
                    // Peso: altura disponible sobre el suelo (para
                    // reducir) o altura misma (para crecer).
                    let pesos: Vec<f32> = candidatos_esp
                        .iter()
                        .map(|(_, alto)| {
                            if exceso > 0.0 {
                                (alto - 1.0).max(0.0)
                            } else {
                                alto.max(1.0)
                            }
                        })
                        .collect();
                    let suma_pesos: f32 = pesos.iter().sum();
                    if suma_pesos > 0.0 {
                        for ((idx_modelo, alto_pt), peso) in
                            candidatos_esp.iter().zip(pesos.iter())
                        {
                            let mut delta = total * peso / suma_pesos;
                            if exceso > 0.0 {
                                delta = delta.min(alto_pt - 1.0);
                            }
                            if delta > 0.5 {
                                ajustes.push(Ajuste::HuecoEspaciador {
                                    idx: *idx_modelo,
                                    alto_pt: if exceso > 0.0 {
                                        alto_pt - delta
                                    } else {
                                        alto_pt + delta
                                    },
                                    delta_pt: delta,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    if traza {
        eprintln!(
            "HUECOS traza: flujo={} texto={} imagen={} reales={} medidos={} salta_real={} salta_tabla={} salta_pagina={} salta_negativo={}",
            geo.flujo.len(),
            n_texto,
            n_imagen,
            reales.len(),
            resumen.comparados_hueco,
            salta_real,
            salta_tabla,
            salta_pagina,
            salta_negativo
        );
        for h in &resumen.huecos {
            eprintln!(
                "HUECO dev: «{}» -> «{}»: DOCX {:.1} vs PDF {:.1} (p. {})",
                h.texto_a, h.texto_b, h.hueco_docx_pt, h.hueco_pdf_pt, h.pagina_pdf
            );
        }
    }
    ajustes
}

/// Contención (v0.61, R22): relaciones entre elementos que la
/// geometría suelta no ve. Solo informe, sin ajuste: la corrección
/// pertenece a la reconstrucción. Tres comprobaciones sobre paneles
/// del PDF (relleno con texto dentro) y una sobre columnas:
/// 1. Texto fuera de su forma (oficio b): el panel no llegó a forma
///    nativa (rasterizado o ausente) y su texto sale suelto — el
///    panel quedó vacío y el texto aparte.
/// 2. Fondo delante del texto: una forma nativa en la posición del
///    panel con behindDoc=0 mientras el texto del panel está suelto
///    (lo tapa).
/// 3. Fondo duplicado (oficio e): una forma nativa con relleno en la
///    posición del panel cuyo texto no está suelto ni dentro de la
///    forma: vive en una tabla — la forma duplica el fondo de fila.
/// 4. Dos columnas perdidas (oficio f): alguna página trae texto en
///    dos bandas claras y el borrador no trae ninguna sección a ≥2
///    columnas.
fn medir_contencion(
    geo: &GeometriaWord,
    lineas: &[LineaPdf],
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
    config: &Config,
) {
    let mut desv: Vec<DesviacionContencion> = Vec::new();
    // Texto suelto del DOCX, compacto, para buscar el texto del panel.
    // Un texto corto solo vale exacto (un «nuevo» suelto aparece en
    // cualquier párrafo de cuerpo); uno largo vale por contenido.
    // Devuelve (está suelto, es título): un texto que aparece suelto
    // como título (una banda de título) no es un panel vacío, aunque
    // también aparezca suelto como cuerpo (p. ej. en el índice).
    let parrafo_suelto = |t: &str| -> (bool, bool) {
        if t.is_empty() {
            return (false, false);
        }
        let mut suelto = false;
        let mut es_titulo = false;
        for p in &geo.parrafos {
            let s = compacto(&p.texto);
            if s == t
                || (t.len() >= 8 && s.contains(t))
                || (s.len() >= 10 && t.contains(s.as_str()))
            {
                suelto = true;
                if let Some(e) = &p.estilo {
                    if e.starts_with("Heading") {
                        es_titulo = true;
                    }
                }
            }
        }
        (suelto, es_titulo)
    };
    for r in candidatos.iter().filter(|c| c.kind == KindPdf::Relleno) {
        // Líneas de texto dentro del panel (misma página).
        let dentro: Vec<&LineaPdf> = lineas
            .iter()
            .filter(|l| {
                l.pagina == r.pagina
                    && l.y >= r.y - 1.0
                    && l.y <= r.y + r.alto + 1.0
                    && l.x >= r.x - 1.0
                    && l.x1 <= r.x + r.ancho + 1.0
            })
            .collect();
        if dentro.is_empty() {
            continue;
        }
        let texto_panel = compacto(
            &dentro
                .iter()
                .map(|l| l.texto.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        if texto_panel.len() < 5 {
            continue;
        }
        let etiqueta = recortar(&dentro[0].texto);
        // Ancla del DOCX en la posición del panel (posición + tamaño;
        // si hay varias, manda la que coincide en color de relleno).
        let mut ancla: Option<&AnclaWord> = None;
        for a in &geo.anclas {
            if !a.relativo_pagina {
                continue;
            }
            if (a.x_pt - r.x).abs() > config.comparador_tol_pos_pt
                || (a.y_pt - r.y).abs() > config.comparador_tol_pos_pt
                || (a.ancho_pt - r.ancho).abs() > config.comparador_tol_tam_pt * 2.0
                || (a.alto_pt - r.alto).abs() > config.comparador_tol_tam_pt * 2.0
            {
                continue;
            }
            if let Some(c) = r.color {
                if a.color_relleno == Some(c) {
                    ancla = Some(a);
                    break;
                }
            }
            if ancla.is_none() {
                ancla = Some(a);
            }
        }
        let (suelto, es_titulo) = parrafo_suelto(&texto_panel);
        // (v0.63, R34) El texto también está «en su forma» si vive
        // dentro de cualquier forma/cuadro anclado, aunque el ancla
        // sea relativa al párrafo y no case por posición con el
        // panel: las etiquetas de una figura vectorial (R23) van en
        // cuadros anclados a su párrafo portador sobre el dibujo
        // rasterizado, y VERA las contaba como texto fuera de su
        // forma porque solo casaba anclas relativas a página.
        // (v0.65, R41) El panel también está representado si un
        // cuadro/forma anclado a párrafo tiene su mismo tamaño
        // (IoU de tamaños ≥0,5), su relleno sólido es del color del
        // panel y su texto comparte ≥50 % de palabras con el texto
        // del panel: es el mismo panel, aunque el texto dentro no
        // sea idéntico carácter a carácter (orden de lectura del
        // cuadro frente a líneas del PDF). Sin esto VERA contaba
        // como «texto fuera» paneles que sí van en su cuadro.
        let palabras_panel: std::collections::HashSet<String> = dentro
            .iter()
            .flat_map(|l| l.texto.split_whitespace().map(|w| w.to_lowercase()))
            .collect();
        let en_forma = geo.anclas.iter().any(|a| {
            if a.clase() != "forma" && a.clase() != "cuadro" {
                return false;
            }
            let t = compacto(&a.texto);
            if !t.is_empty() && (t.contains(&texto_panel) || texto_panel.contains(&t)) {
                return true;
            }
            if !a.relleno_solido || a.texto.trim().is_empty() {
                return false;
            }
            let iou_tam = Rect::new(0.0, 0.0, a.ancho_pt, a.alto_pt)
                .iou(&Rect::new(0.0, 0.0, r.ancho, r.alto));
            if iou_tam < 0.5 {
                return false;
            }
            if let Some(c) = r.color {
                if a.color_relleno != Some(c) {
                    return false;
                }
            }
            let palabras_ancla: std::collections::HashSet<String> = a
                .texto
                .split_whitespace()
                .map(|w| w.to_lowercase())
                .collect();
            let menor = palabras_panel.len().min(palabras_ancla.len());
            menor >= 2
                && palabras_panel.intersection(&palabras_ancla).count() as f32
                    >= 0.5 * menor as f32
        });
        if std::env::var_os("NWISH_DEBUG_CONTENCION").is_some()
            && suelto
            && !en_forma
            && !es_titulo
            && r.alto <= 120.0
        {
            eprintln!(
                "[contencion] panel p.{} x{:.0} y{:.0} {:.0}x{:.0} color {:?} lineas {} ancla {:?} texto {:?}",
                r.pagina,
                r.x,
                r.y,
                r.ancho,
                r.alto,
                r.color,
                dentro.len(),
                ancla.map(|a| a.clase()),
                etiqueta
            );
        }
        match ancla {
            Some(a) if a.clase() == "forma" || a.clase() == "cuadro" => {
                if !a.detras && suelto && !en_forma {
                    desv.push(DesviacionContencion {
                        kind: "fondo delante del texto",
                        texto: etiqueta,
                        pagina_pdf: r.pagina,
                    });
                } else if !suelto && !en_forma && !geo.tablas.is_empty() {
                    desv.push(DesviacionContencion {
                        kind: "fondo duplicado",
                        texto: etiqueta,
                        pagina_pdf: r.pagina,
                    });
                }
            }
            _ => {
                // Sin forma nativa (rasterizado o ausente) y el texto
                // suelto como cuerpo: el panel quedó vacío y el texto
                // aparte. Solo paneles bajos (un rótulo, no un área
                // de figura ni una portada) y texto de cuerpo (no un
                // título sobre su banda).
                if suelto && !en_forma && !es_titulo && r.alto <= 120.0 {
                    desv.push(DesviacionContencion {
                        kind: "texto fuera de su forma",
                        texto: etiqueta,
                        pagina_pdf: r.pagina,
                    });
                }
            }
        }
    }
    // Dos columnas perdidas: alguna página con texto en dos bandas
    // claras (izquierda y derecha, ≥4 renglones cada una y ambas
    // extendidas en vertical — un membrete o logotipo lateral no es
    // una columna) y ninguna sección a ≥2 columnas en el borrador.
    if !geo.tiene_columnas {
        let mut paginas: Vec<usize> = lineas.iter().map(|l| l.pagina).collect();
        paginas.sort_unstable();
        paginas.dedup();
        for pagina in paginas {
            let ls: Vec<&LineaPdf> = lineas.iter().filter(|l| l.pagina == pagina).collect();
            if ls.len() < 8 {
                continue;
            }
            let xmin = ls.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
            let xmax = ls.iter().map(|l| l.x1).fold(0.0f32, f32::max);
            if !(xmin.is_finite() && xmax > xmin) {
                continue;
            }
            let medio = (xmin + xmax) / 2.0;
            let (mut izq, mut der) = (0usize, 0usize);
            let (mut y_izq0, mut y_izq1, mut y_der0, mut y_der1) =
                (f32::INFINITY, 0.0f32, f32::INFINITY, 0.0f32);
            for l in &ls {
                let c = (l.x + l.x1) / 2.0;
                if c < medio - 15.0 {
                    izq += 1;
                    y_izq0 = y_izq0.min(l.y);
                    y_izq1 = y_izq1.max(l.y);
                } else if c > medio + 15.0 {
                    der += 1;
                    y_der0 = y_der0.min(l.y);
                    y_der1 = y_der1.max(l.y);
                }
            }
            // Densidad de renglón: un texto corrido a dos columnas
            // lleva ~7 renglones por cada 100 pt; un formulario
            // reparte rótulos sueltos por la página (primaria: 13
            // renglones en 414 pt = 3,1/100 pt) y no es dos columnas.
            let dens_izq = izq as f32 / ((y_izq1 - y_izq0) / 100.0).max(1.0);
            let dens_der = der as f32 / ((y_der1 - y_der0) / 100.0).max(1.0);
            if izq >= 8
                && der >= 8
                && y_izq1 - y_izq0 >= 100.0
                && y_der1 - y_der0 >= 100.0
                && dens_izq >= 5.0
                && dens_der >= 5.0
            {
                desv.push(DesviacionContencion {
                    kind: "dos columnas perdidas",
                    texto: format!("página {} ({}+{} renglones)", pagina, izq, der),
                    pagina_pdf: pagina,
                });
                break;
            }
        }
    }
    resumen.desviaciones_contencion = desv.len();
    resumen.contencion = desv.into_iter().take(50).collect();
}

fn medir_ajustes(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    lineas: &[LineaPdf],
    indice: &HashMap<String, Vec<usize>>,
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
    config: &Config,
) -> Vec<Ajuste> {
    resumen.comparados_ancla = 0;
    resumen.comparados_parrafo = 0;
    resumen.comparados_tabla = 0;
    resumen.comparados_inline = 0;
    resumen.ambiguos = 0;
    resumen.sin_correspondencia = 0;
    resumen.desviacion_escritor = 0;
    resumen.comparados_hueco = 0;
    resumen.desviaciones_hueco = 0;
    resumen.suma_desviacion_hueco_pt = 0.0;
    resumen.huecos.clear();
    resumen.desviaciones_contencion = 0;
    resumen.contencion.clear();
    resumen.desviaciones_capa = 0;
    resumen.etiquetas_sueltas = 0;
    resumen.contradicciones_grafo = 0;
    resumen.desviaciones_semanticas = 0;
    resumen.semanticas.clear();
    resumen.abstenciones_semanticas = 0;
    let sec = secuencias_modelo(doc);
    let mut ajustes: Vec<Ajuste> = Vec::new();
    ajustes.extend(medir_anclas(doc, geo, &sec, candidatos, lineas, resumen, config));
    // (v0.43, punto 3) Solapes entre anclas cercanas (Figs. 47.1/47.2).
    ajustes.extend(medir_solapes_anclas(doc, geo, &sec, resumen, config));
    ajustes.extend(medir_parrafos(doc, geo, &sec, lineas, indice, resumen, config));
    ajustes.extend(medir_tablas(doc, geo, &sec, resumen, config));
    medir_inlines(doc, geo, &sec, resumen, config);
    // (v0.58) Huecos verticales; (v0.64, R39) con reacomodo.
    ajustes.extend(medir_huecos(doc, geo, lineas, indice, candidatos, resumen, config));
    // (v0.61, R22) Contención de paneles: informe (con la mejora
    // IoU de v0.65 para paneles representados como cuadro).
    medir_contencion(geo, lineas, candidatos, resumen, config);
    // (v0.65, R41/R42) Capas y pertenencia: VERA mide la relación
    // con el grafo y el motor la corrige en esta ronda.
    ajustes.extend(medir_capas_etiquetas(doc, geo, lineas, candidatos, resumen));
    // (v0.74, R64) Semántica: desviaciones de TIPO con orden de
    // reinterpretación (rejilla que no es tabla, texto que
    // pertenece a una forma). Va tras capas/etiquetas para no
    // reclamar dos veces el mismo párrafo.
    ajustes.extend(medir_semantica(doc, geo, lineas, resumen));
    ajustes
}

/// Semántica (v0.74, R64/R65/R66): la medición de tipos.
///
/// Qué pasa: hay elementos en su sitio pero de otro tipo — la
/// retícula de un diagrama sale como tabla de datos casi vacía
/// (bandas editables que no son datos) y un nombre suelto del
/// flujo es en realidad el texto de su forma cerrada. Por qué
/// pasaba: VERA medía el plano declarado (posición, capas,
/// pertenencia) pero no podía pedir que algo se RECLASIFICARA;
/// la contención era solo informe y la reconstrucción decidía
/// el tipo una sola vez, sin segunda mirada.
///
/// Cómo se comunica: cada desviación de tipo se registra en el
/// resumen y, si las guardas se cumplen, se convierte en orden
/// de reinterpretación (`Ajuste::ReinterpretarRejilla` /
/// `Ajuste::TextoEnForma`) que el motor aplica en esta ronda;
/// la ronda siguiente re-mide y la guarda de convergencia
/// revierte si empeora. Si la evidencia es ambigua, VERA se
/// abstiene: la desviación queda declarada con su motivo y no
/// se toca nada. Nunca se inventa contenido: la reinterpretación
/// mueve el texto que ya existe a su tipo correcto.
fn medir_semantica(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    lineas: &[LineaPdf],
    resumen: &mut ResumenComparador,
) -> Vec<Ajuste> {
    let mut ajustes: Vec<Ajuste> = Vec::new();
    let mut desv: Vec<DesviacionSemantica> = Vec::new();
    let mut abstenciones = 0usize;

    // ---- R65: tabla que no es tabla (rejilla de diagrama) ----
    // Evidencia de diagrama: formas cerradas con su nombre dentro
    // (R58) cerca de la rejilla. Sin diagrama alrededor, una
    // tabla dispersa puede ser datos reales y no se toca.
    let formas_con_nombre: Vec<usize> = doc
        .bloques
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Bloque::Forma { texto_dentro, .. } if !texto_dentro.is_empty() => Some(i),
            _ => None,
        })
        .collect();
    for (idx, b) in doc.bloques.iter().enumerate() {
        let Bloque::Tabla {
            anchos_pt,
            encabezado,
            filas,
            titulo,
            medidas_fila,
            relleno_vertical_pt,
            ..
        } = b
        else {
            continue;
        };
        if titulo.is_some() || anchos_pt.len() < 3 {
            continue;
        }
        let celdas: Vec<&crate::documento_logico::Celda> = encabezado
            .iter()
            .flatten()
            .chain(filas.iter().flatten())
            .collect();
        if celdas.len() < 6 {
            continue;
        }
        let texto_celda = |c: &crate::documento_logico::Celda| -> String {
            c.lineas
                .iter()
                .flatten()
                .map(|r| r.texto.as_str())
                .collect::<String>()
                .trim()
                .to_string()
        };
        let con_texto: Vec<&&crate::documento_logico::Celda> = celdas
            .iter()
            .filter(|c| !texto_celda(c).is_empty())
            .collect();
        if con_texto.is_empty() {
            continue;
        }
        let vacias = celdas.len() - con_texto.len();
        // Rejilla de diagrama: mayoría de celdas vacías y todo el
        // texto que queda es corto (flecha o nombre). Una tabla
        // de datos dispersa con textos largos no entra.
        let todo_corto = con_texto.iter().all(|c| {
            let t = texto_celda(c);
            t.split_whitespace().count() <= 5 && t.chars().count() <= 32
        });
        if vacias * 10 < celdas.len() * 6 || !todo_corto {
            continue;
        }
        // Es candidata semántica; a partir de aquí, si una guarda
        // falla, se declara abstención con el motivo.
        let cerca = formas_con_nombre
            .iter()
            .filter(|i| (**i as i64 - idx as i64).abs() <= 60)
            .count();
        // Sombreado uniforme en la rejilla = el relleno de las
        // cajas del diagrama duplicado en la celda (un rectángulo
        // crema detrás de la forma redondeada que ya lleva su
        // relleno): al disolver se pierde el halo cuadrado y la
        // forma queda como en el PDF. Sombreado de varios colores
        // sí puede ser un panel o datos con código de color.
        let colores_sombreado: std::collections::HashSet<&str> = celdas
            .iter()
            .filter_map(|c| c.sombreado.as_deref())
            .collect();
        let motivo: Option<&str> = if cerca < 3 {
            Some("sin formas con nombre cerca: puede ser tabla de datos dispersa")
        } else if colores_sombreado.len() > 1 {
            Some("sombreado de varios colores: puede ser panel o datos")
        } else if con_texto.iter().any(|c| {
            // Sin posición medida de alguna línea no se puede
            // anclar su cuadro donde el PDF lo pinta.
            c.lineas_y.iter().all(|y| *y <= 0.0)
                || c.lineas_x.iter().all(|(x0, x1)| x1 <= x0)
        }) {
            Some("texto sin posición medida para anclarlo")
        } else {
            None
        };
        if let Some(motivo) = motivo {
            abstenciones += 1;
            desv.push(DesviacionSemantica {
                kind: "tabla que no es tabla",
                texto: format!(
                    "rejilla de {} celdas ({} con texto) sin disolver: {}",
                    celdas.len(),
                    con_texto.len(),
                    motivo
                ),
                pagina_pdf: 0,
            });
            continue;
        }
        // Orden de reinterpretación: cada texto restante a su
        // cuadro anclado en la posición del PDF.
        let mut cuadros: Vec<CuadroReinterpretado> = Vec::new();
        for c in &con_texto {
            for (li, linea) in c.lineas.iter().enumerate() {
                let texto: String = linea.iter().map(|r| r.texto.as_str()).collect();
                if texto.trim().is_empty() {
                    continue;
                }
                let base = c.lineas_y.get(li).copied().unwrap_or(0.0);
                let (lx0, lx1) = c.lineas_x.get(li).copied().unwrap_or((0.0, 0.0));
                if base <= 0.0 || lx1 <= lx0 {
                    continue;
                }
                let tam = linea.iter().map(|r| r.tamano).fold(0.0f32, f32::max).max(6.0);
                // (v0.74) El cuadro lleva holgura de métrica: la
                // fuente de Word mide más ancha que la del PDF y
                // un cuadro justo al ancho medido parte o recorta
                // el rótulo al renderizar (medido con R63: nombres
                // de rejilla salían truncados). Si va centrado, la
                // holgura se reparte a ambos lados.
                let ancho_texto = lx1 - lx0;
                let holgura = ancho_texto * 0.15 + 12.0;
                let x = if c.centrado {
                    lx0 - holgura / 2.0
                } else {
                    lx0 - 2.0
                };
                cuadros.push(CuadroReinterpretado {
                    x_pt: x.max(0.0),
                    y_pt: (base - tam).max(0.0),
                    ancho_pt: ancho_texto + holgura,
                    alto_pt: tam * 1.4,
                    corridas: linea.clone(),
                    centrado: c.centrado,
                });
            }
        }
        if cuadros.is_empty() {
            abstenciones += 1;
            desv.push(DesviacionSemantica {
                kind: "tabla que no es tabla",
                texto: format!(
                    "rejilla de {} celdas sin disolver: ningún texto anclable",
                    celdas.len()
                ),
                pagina_pdf: 0,
            });
            continue;
        }
        // Altura de flujo de la rejilla (misma fórmula que la
        // reconstrucción usa para el fondo de una tabla): el
        // espaciador la conserva para que los portadores de las
        // formas ancladas caigan en su página.
        let n_filas = filas.len() + usize::from(encabezado.is_some());
        let altura = if medidas_fila.is_empty() {
            let tam = con_texto
                .iter()
                .flat_map(|c| c.lineas.iter().flatten())
                .map(|r| r.tamano)
                .fold(0.0f32, f32::max)
                .max(6.0);
            n_filas as f32 * 1.2 * tam
        } else {
            medidas_fila
                .iter()
                .map(|(_, n_base, tam)| {
                    (*n_base as f32).max(1.0) * 1.2 * tam.max(6.0) + relleno_vertical_pt
                })
                .sum()
        };
        desv.push(DesviacionSemantica {
            kind: "tabla que no es tabla",
            texto: format!(
                "rejilla de diagrama de {} celdas ({} con texto) disuelta en {} cuadro(s) anclado(s)",
                celdas.len(),
                con_texto.len(),
                cuadros.len()
            ),
            pagina_pdf: 0,
        });
        ajustes.push(Ajuste::ReinterpretarRejilla {
            idx,
            // Cada cuadro anclado deja un párrafo portador mínimo
            // (~1 pt) en el flujo: se descuenta del espaciador.
            espaciador_pt: (altura - cuadros.len() as f32).max(1.0),
            cuadros,
            delta_pt: 10.0,
        });
    }

    // ---- R66: texto que pertenece a una forma ----
    // Formas cerradas elegibles sin texto (mismo criterio que
    // R58), ancladas absolutas para que sus coordenadas sean las
    // del PDF y comparables con el renglón.
    use crate::pdf_entrada::FormaNativa;
    let cajas: Vec<(usize, f32, f32, f32, f32)> = doc
        .bloques
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Bloque::Forma {
                forma,
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                anclado: true,
                ancla_parrafo: false,
                detras: false,
                texto_dentro,
                de_racimo: false,
                punteado: None,
                polilineas,
                ..
            } if texto_dentro.is_empty()
                && (22.0..=320.0).contains(ancho_pt)
                && (12.0..=90.0).contains(alto_pt) =>
            {
                let cerrada = match forma {
                    FormaNativa::Rectangulo | FormaNativa::Elipse => true,
                    FormaNativa::Libre => polilineas.iter().any(|p| {
                        p.len() >= 4
                            && ((p[0].0 - p[p.len() - 1].0).powi(2)
                                + (p[0].1 - p[p.len() - 1].1).powi(2))
                            .sqrt()
                                <= 0.05
                    }),
                    _ => false,
                };
                cerrada.then_some((i, *x_pt, *y_pt, *ancho_pt, *alto_pt))
            }
            _ => None,
        })
        .collect();
    if !cajas.is_empty() {
        // Párrafos cortos únicos del flujo y su renglón del PDF.
        let mut conteo: HashMap<String, usize> = HashMap::new();
        for b in &doc.bloques {
            if let Bloque::Parrafo { corridas, .. } = b {
                let t: String = corridas.iter().map(|c| c.texto.as_str()).collect();
                *conteo.entry(compacto(&t)).or_default() += 1;
            }
        }
        let texto_en_anclas: Vec<String> = geo
            .anclas
            .iter()
            .filter(|a| !a.texto.trim().is_empty())
            .map(|a| compacto(&a.texto))
            .collect();
        let mut cajas_reclamadas: std::collections::HashSet<usize> = Default::default();
        // ---- R70: fila de nombres en sus formas (unidad de diagrama) ----
        // Qué pasa: una fila de cápsulas con su nombre dentro se
        // reconstruye como UN párrafo de flujo con todos los
        // nombres seguidos y las formas vacías ancladas encima:
        // al renderizar, las cápsulas tapan la fila y se ven
        // vacías con letras asomando. Por qué: R66 solo mueve un
        // párrafo corto entero a UNA forma; una fila no cabe en
        // ninguna. La unidad de diagrama reparte por contención
        // de cada fragmento: si cada nombre del renglón cae
        // dentro de una forma cerrada vacía distinta, cada uno
        // entra como texto de su forma y la fila conserva su
        // geometría interna editable. Si un solo nombre no
        // encaja, abstención: no se reparte a medias.
        let mut parrafos_repartidos: std::collections::HashSet<usize> = Default::default();
        for (idx, b) in doc.bloques.iter().enumerate() {
            let Bloque::Parrafo {
                corridas,
                lista: None,
                paso_linea_pt,
                ..
            } = b
            else {
                continue;
            };
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let palabras: Vec<&str> = texto.split_whitespace().collect();
            if palabras.len() < 2
                || palabras.len() > 12
                || palabras.iter().any(|w| w.chars().count() > 24)
                || texto.chars().any(|c| c == '→' || c == '↓')
                || es_texto_pie(texto.trim())
            {
                continue;
            }
            let clave = compacto(&texto);
            if conteo.get(&clave).copied().unwrap_or(0) != 1 {
                continue;
            }
            let renglones: Vec<&LineaPdf> = lineas
                .iter()
                .filter(|l| compacto(&l.texto) == clave)
                .collect();
            if renglones.len() != 1 {
                continue;
            }
            let l = renglones[0];
            // Cada fragmento del renglón es un nombre de la fila.
            if l.fragmentos.len() != palabras.len()
                || !l
                    .fragmentos
                    .iter()
                    .zip(&palabras)
                    .all(|((ft, ..), w)| compacto(ft) == compacto(w))
            {
                continue;
            }
            let mut asignaciones: Vec<(usize, String)> = Vec::new();
            let mut usadas: std::collections::HashSet<usize> = Default::default();
            let mut completa = true;
            for ((ft, fx, fx1, ftam), _) in l.fragmentos.iter().zip(&palabras) {
                let (cx, cy) = ((fx + fx1) / 2.0, l.y - ftam / 2.0);
                let mut dentro: Vec<&(usize, f32, f32, f32, f32)> = cajas
                    .iter()
                    .filter(|(i, x, y, ancho, alto)| {
                        (*i as i64 - idx as i64).abs() <= 80
                            && cx >= *x
                            && cx <= x + ancho
                            && cy >= *y
                            && cy <= y + alto
                            && (fx1 - fx) <= ancho + 4.0
                            && !cajas_reclamadas.contains(i)
                            && !usadas.contains(i)
                    })
                    .collect();
                if dentro.is_empty() {
                    completa = false;
                    break;
                }
                dentro.sort_by(|a, b| {
                    (a.3 * a.4)
                        .partial_cmp(&(b.3 * b.4))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let elegida = if dentro.len() > 1
                    && (dentro[1].3 * dentro[1].4) < (dentro[0].3 * dentro[0].4) * 2.0
                {
                    dentro.iter().max_by_key(|c| c.0).copied().unwrap()
                } else {
                    dentro[0]
                };
                usadas.insert(elegida.0);
                asignaciones.push((elegida.0, ft.trim().to_string()));
            }
            if !completa || asignaciones.len() != palabras.len() {
                continue;
            }
            for (i, _) in &asignaciones {
                cajas_reclamadas.insert(*i);
            }
            parrafos_repartidos.insert(idx);
            let tam = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
            desv.push(DesviacionSemantica {
                kind: "fila de nombres en sus formas",
                texto: format!(
                    "fila de {} nombre(s) repartida en sus formas: «{}»",
                    asignaciones.len(),
                    recortar(texto.trim())
                ),
                pagina_pdf: l.pagina,
            });
            ajustes.push(Ajuste::FilaEnFormas {
                idx_parrafo: idx,
                asignaciones,
                alto_reserva_pt: if *paso_linea_pt > 0.0 {
                    *paso_linea_pt
                } else {
                    tam.max(6.0) * 1.2
                },
                delta_pt: 10.0,
            });
        }
        for (idx, b) in doc.bloques.iter().enumerate() {
            if parrafos_repartidos.contains(&idx) {
                continue;
            }
            let Bloque::Parrafo {
                corridas,
                estilo: Estilo::Normal,
                lista: None,
                paso_linea_pt,
                ..
            } = b
            else {
                continue;
            };
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let t = texto.trim();
            if t.is_empty()
                // Un párrafo de solo flechas/separadores no es el
                // texto de una forma (v0.74, R68: las flechas de
                // una cadena ya van ancladas en su sitio).
                || t.chars().all(|c| c == '→' || c == '↓' || c == '·' || c.is_whitespace())
                || t.split_whitespace().count() > 9
                || t.chars().count() > 80
                || es_texto_pie(t)
            {
                continue;
            }
            let clave = compacto(t);
            if conteo.get(&clave).copied().unwrap_or(0) != 1
                || texto_en_anclas.iter().any(|a| a.contains(&clave))
            {
                continue;
            }
            // Renglón único del PDF con ese texto exacto.
            let renglones: Vec<&LineaPdf> = lineas
                .iter()
                .filter(|l| compacto(&l.texto) == clave)
                .collect();
            if renglones.len() != 1 {
                continue;
            }
            let l = renglones[0];
            let (cx, cy) = ((l.x + l.x1) / 2.0, l.y - l.tamano / 2.0);
            // Cajas que contienen el centro y están cerca en el
            // documento (misma página de diagrama: la forma no
            // conserva su página en el modelo).
            let mut dentro: Vec<&(usize, f32, f32, f32, f32)> = cajas
                .iter()
                .filter(|(i, x, y, ancho, alto)| {
                    (*i as i64 - idx as i64).abs() <= 80
                        && cx >= *x
                        && cx <= x + ancho
                        && cy >= *y
                        && cy <= y + alto
                        && (l.x1 - l.x) <= ancho + 4.0
                })
                .collect();
            if dentro.is_empty() {
                continue;
            }
            dentro.sort_by(|a, b| {
                (a.3 * a.4)
                    .partial_cmp(&(b.3 * b.4))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            // Dueña: la caja más pequeña que contiene el centro;
            // si otra parecida también lo contiene (área ratio
            // <2), desempata la forma SUPERIOR — la pintada
            // después en el documento, que es la que se ve
            // encima y a la que el texto pertenece visualmente.
            let elegida = if dentro.len() > 1
                && (dentro[1].3 * dentro[1].4) < (dentro[0].3 * dentro[0].4) * 2.0
            {
                dentro.iter().max_by_key(|c| c.0).copied().unwrap()
            } else {
                dentro[0]
            };
            if cajas_reclamadas.contains(&elegida.0) {
                abstenciones += 1;
                desv.push(DesviacionSemantica {
                    kind: "texto que pertenece a una forma",
                    texto: format!("«{}» sin mover: su forma ya reclamó otro texto", recortar(t)),
                    pagina_pdf: l.pagina,
                });
                continue;
            }
            cajas_reclamadas.insert(elegida.0);
            let tam = corridas.iter().map(|c| c.tamano).fold(0.0f32, f32::max);
            desv.push(DesviacionSemantica {
                kind: "texto que pertenece a una forma",
                texto: format!("«{}» entra en su forma", recortar(t)),
                pagina_pdf: l.pagina,
            });
            ajustes.push(Ajuste::TextoEnForma {
                idx_parrafo: idx,
                idx_forma: elegida.0,
                alto_reserva_pt: if *paso_linea_pt > 0.0 {
                    *paso_linea_pt
                } else {
                    tam.max(6.0) * 1.2
                },
                delta_pt: 10.0,
            });
        }
    }

    resumen.desviaciones_semanticas = desv.len();
    resumen.semanticas = desv.into_iter().take(50).collect();
    resumen.abstenciones_semanticas = abstenciones;
    ajustes
}

/// ¿El texto parece pie de figura/tabla? No es etiqueta: el pie va
/// en el flujo tras su figura, no atado sobre ella.
fn es_texto_pie(texto: &str) -> bool {
    let t = texto.trim().to_lowercase();
    for prefijo in ["figure", "fig.", "fig ", "table", "tabla", "cuadro"] {
        if let Some(resto) = t.strip_prefix(prefijo) {
            let resto = resto.trim_start();
            if resto.chars().next().map(|c| c.is_ascii_digit() || c == 's').unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

/// Capas y pertenencia (v0.65, R41/R42): la medición de relaciones.
///
/// Qué pasa: un fondo grande (panel con relleno, foto o dibujo
/// rasterizado de una figura) va delante del texto que en el PDF
/// vive dentro/sobre él y lo tapa al repaginar; y las etiquetas de
/// una figura quedan como párrafos sueltos que la repaginación
/// separa de su gráfico. Por qué pasaba: VERA comparaba elementos
/// sueltos y la contención era solo informe; nadie medía la
/// relación contiene/detrás/pertenece ni la corregía.
///
/// Cómo se mide ahora (matemática propia en `relaciones.rs`): grafo
/// con nodos candidato/línea/bloque y aristas contiene (centro de la
/// línea dentro de la caja, contención), detrás-de (fondo propuesto
/// detrás del texto contenido), pertenece-a (etiqueta → figura, con
/// confianza logística sobre contención y distancia a la caja) y
/// después-de (orden de documento). Si el grafo se contradice en un
/// nodo (pertenencia doble, ciclo de capas), ese nodo no se corrige.
///
/// Correcciones (dentro de las 3 rondas, con guarda de convergencia):
/// - R41: fondo grande delante con texto dentro en el PDF pasa
///   detrás (behindDoc=1). Guardas: forma solo rectángulo con
///   relleno y sin texto dentro (≥120×40); foto/dibujo ≥150×80 con
///   candidato del mismo tamaño y ≥2 líneas dentro; no si un panel
///   detrás con relleno de tamaño parecido lo cubre (el dibujo va
///   sobre su tarjeta y detrás quedaría tapado por ella).
/// - R42: etiqueta suelta (letra ≤9 pt, 1–6 palabras, párrafo
///   Normal único con ese texto exacto, no pie) cuyo centro cae en
///   la caja de una figura o su perímetro (ampliada 28×36 pt: las
///   etiquetas viven alrededor y la leyenda debajo) se ata a la
///   figura como cuadro anclado tras su bloque, en su posición
///   relativa medida. Confianza ≥0,6 y figura del modelo sin
///   ambigüedad de tamaño (o la claramente más cercana).
///   (v0.67, R48) El bloque figura también puede ser Forma o
///   CuadroTexto, y entre bloques del mismo tamaño se acepta el
///   único adyacente al párrafo etiqueta (±2 bloques).
fn medir_capas_etiquetas(
    doc: &DocumentoSalida,
    geo: &GeometriaWord,
    lineas: &[LineaPdf],
    candidatos: &[CandidatoPdf],
    resumen: &mut ResumenComparador,
) -> Vec<Ajuste> {
    let mut grafo = GrafoRelaciones::new();
    let nodo_candidato: Vec<usize> = candidatos.iter().map(|_| grafo.nodo()).collect();
    let nodo_linea: Vec<usize> = lineas.iter().map(|_| grafo.nodo()).collect();
    let nodo_bloque: Vec<usize> = doc.bloques.iter().map(|_| grafo.nodo()).collect();
    // Contiene: línea dentro de candidato grande (figura/panel).
    for (ci, c) in candidatos.iter().enumerate() {
        if c.ancho < 80.0 || c.alto < 40.0 {
            continue;
        }
        let caja = Rect::new(c.x, c.y, c.ancho, c.alto);
        for (li, l) in lineas.iter().enumerate() {
            if l.pagina != c.pagina {
                continue;
            }
            let centro = ((l.x + l.x1) / 2.0, l.y - l.tamano * 0.4);
            if caja.contiene_punto(centro.0, centro.1, 0.0) {
                let rect_linea = Rect::new(l.x, l.y - l.tamano, (l.x1 - l.x).max(1.0), l.tamano);
                grafo.relacion(
                    nodo_candidato[ci],
                    nodo_linea[li],
                    Relacion::Contiene,
                    confianza_correspondencia(caja.contencion(&rect_linea), 0.0),
                );
            }
        }
    }
    // Paneles detrás con relleno (guarda R41: no tapar el dibujo
    // que va sobre su tarjeta).
    let paneles_detras: Vec<(usize, f32, f32)> = doc
        .bloques
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Bloque::Forma {
                anclado: true,
                detras: true,
                color_relleno: Some(_),
                ancho_pt,
                alto_pt,
                ..
            } => Some((i, *ancho_pt, *alto_pt)),
            _ => None,
        })
        .collect();
    let cubierto_por_panel = |idx: usize, ancho: f32, alto: f32| -> bool {
        paneles_detras.iter().any(|(pi, pw, ph)| {
            (*pi as i64 - idx as i64).abs() <= 5 && *pw >= ancho * 0.8 && *ph >= alto * 0.8
        })
    };
    // Líneas dentro de un candidato del mismo tamaño que el bloque.
    let lineas_dentro = |kind: KindPdf, ancho: f32, alto: f32| -> usize {
        candidatos
            .iter()
            .filter(|c| {
                c.kind == kind && (c.ancho - ancho).abs() <= 4.0 && (c.alto - alto).abs() <= 4.0
            })
            .map(|c| {
                let caja = Rect::new(c.x, c.y, c.ancho, c.alto);
                lineas
                    .iter()
                    .filter(|l| {
                        l.pagina == c.pagina
                            && caja.contiene_punto((l.x + l.x1) / 2.0, l.y - l.tamano * 0.4, 0.0)
                    })
                    .count()
            })
            .max()
            .unwrap_or(0)
    };
    let mut ajustes: Vec<Ajuste> = Vec::new();
    // --- R41: fondos grandes delante ---
    for (idx, b) in doc.bloques.iter().enumerate() {
        let es_capa = match b {
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Rectangulo,
                anclado: true,
                detras: false,
                color_relleno: Some(_),
                ancho_pt,
                alto_pt,
                texto_dentro,
                ..
            } => *ancho_pt >= 120.0 && *alto_pt >= 40.0 && texto_dentro.is_empty(),
            Bloque::ImagenAnclada {
                detras: false,
                ancho_pt,
                alto_pt,
                ..
            } => {
                *ancho_pt >= 150.0
                    && *alto_pt >= 80.0
                    && !cubierto_por_panel(idx, *ancho_pt, *alto_pt)
                    && lineas_dentro(KindPdf::Imagen, *ancho_pt, *alto_pt) >= 2
            }
            Bloque::Dibujo {
                anclado: true,
                ancho_pt,
                alto_pt,
                ..
            } => {
                *ancho_pt >= 150.0
                    && *alto_pt >= 80.0
                    && !cubierto_por_panel(idx, *ancho_pt, *alto_pt)
                    && lineas_dentro(KindPdf::Dibujo, *ancho_pt, *alto_pt) >= 2
            }
            // (v0.72, R57) Forma libre grande anclada con texto
            // dentro: es una racha de un racimo descompuesto (o un
            // dibujo libre grande) y, como la imagen agrupada que
            // sustituye, va detrás del texto que vive sobre ella;
            // delante, sus subcaminos rellenos taparían los
            // rótulos. Sin exigir relleno: todas las hermanas del
            // racimo comparten caja y deben pasar detrás juntas
            // para conservar el orden de capas frente al texto.
            Bloque::Forma {
                forma: crate::pdf_entrada::FormaNativa::Libre,
                anclado: true,
                detras: false,
                ancho_pt,
                alto_pt,
                texto_dentro,
                de_racimo,
                ..
            } => {
                // Solo la cabeza del racimo pide el ajuste; al
                // aplicarlo pasan detrás todas las hermanas.
                let es_hermana = *de_racimo
                    && idx > 0
                    && matches!(
                        doc.bloques.get(idx - 1),
                        Some(Bloque::Forma { de_racimo: true, .. })
                    );
                !es_hermana
                    && *ancho_pt >= 150.0
                    && *alto_pt >= 80.0
                    && texto_dentro.is_empty()
                    && !cubierto_por_panel(idx, *ancho_pt, *alto_pt)
                    && lineas_dentro(KindPdf::Dibujo, *ancho_pt, *alto_pt) >= 2
            }
            _ => false,
        };
        if es_capa {
            ajustes.push(Ajuste::CapaDetras {
                idx,
                delta_pt: 10.0,
            });
        }
    }
    resumen.desviaciones_capa = ajustes.len();
    // --- R42: etiquetas sueltas de figura ---
    // Párrafos del modelo que podrían ser etiqueta: texto exacto único.
    let mut parrafos_etiqueta: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, b) in doc.bloques.iter().enumerate() {
        if let Bloque::Parrafo {
            corridas,
            estilo: Estilo::Normal,
            lista: None,
            ..
        } = b
        {
            let texto: String = corridas.iter().map(|c| c.texto.as_str()).collect();
            let palabras = texto.split_whitespace().count();
            if (1..=6).contains(&palabras) && texto.trim().len() >= 3 && !es_texto_pie(&texto) {
                parrafos_etiqueta.entry(compacto(&texto)).or_default().push(idx);
            }
        }
    }
    // Texto ya atado en cuadros/formas: igualdad exacta, o cuadro
    // corto (≤8 palabras) que contiene la etiqueta. Un cuadro largo
    // que menciona la palabra en otro contexto (la lista de tipos
    // de otra figura) no significa que esta etiqueta esté atada.
    let texto_en_anclas: Vec<String> = geo
        .anclas
        .iter()
        .filter(|a| {
            !a.texto.trim().is_empty() && a.texto.split_whitespace().count() <= 8
        })
        .map(|a| compacto(&a.texto))
        .collect();
    let mut etiquetas: Vec<Ajuste> = Vec::new();
    let mut etiquetas_ambiguas = 0usize;
    let mut parrafos_reclamados: std::collections::HashSet<usize> = Default::default();
    for (li, l) in lineas.iter().enumerate() {
        if l.tamano > 9.0 || es_texto_pie(&l.texto) {
            continue;
        }
        let palabras = l.texto.split_whitespace().count();
        if !(1..=6).contains(&palabras) || l.texto.trim().len() < 3 {
            continue;
        }
        let clave = compacto(&l.texto);
        let Some(idxs) = parrafos_etiqueta.get(&clave) else {
            continue;
        };
        let debug_rel = std::env::var_os("NWISH_DEBUG_RELACIONES").is_some();
        if debug_rel {
            eprintln!(
                "[relaciones] etiqueta candidata {:?} p.{} tam {:.1} parrafos {}",
                l.texto,
                l.pagina,
                l.tamano,
                idxs.len()
            );
        }
        if idxs.len() != 1 || parrafos_reclamados.contains(&idxs[0]) {
            continue;
        }
        if texto_en_anclas.iter().any(|t| t.contains(&clave)) {
            continue; // ya vive en un cuadro/forma: atada
        }
        let idx_parrafo = idxs[0];
        let centro = ((l.x + l.x1) / 2.0, l.y - l.tamano * 0.4);
        let rect_linea = Rect::new(l.x, l.y - l.tamano, (l.x1 - l.x).max(1.0), l.tamano);
        // Figuras candidatas que contienen la etiqueta (o su perímetro).
        let mut figuras: Vec<(f32, usize, f32)> = Vec::new(); // (confianza, candidato, dist. a la caja)
        for (ci, c) in candidatos.iter().enumerate() {
            if c.kind == KindPdf::Relleno || c.pagina != l.pagina || c.ancho < 80.0 || c.alto < 40.0 {
                continue;
            }
            let caja = Rect::new(c.x, c.y, c.ancho, c.alto);
            if !caja.ampliado(28.0, 36.0).contiene_punto(centro.0, centro.1, 0.0) {
                continue;
            }
            let solape = caja.ampliado(28.0, 36.0).contencion(&rect_linea);
            let dist_fuera = if caja.contiene_punto(centro.0, centro.1, 0.0) {
                0.0
            } else {
                let dx = (caja.x - centro.0).max(centro.0 - caja.x1()).max(0.0);
                let dy = (caja.y - centro.1).max(centro.1 - caja.y1()).max(0.0);
                (dx * dx + dy * dy).sqrt()
            };
            let conf = confianza_correspondencia(solape, dist_fuera * 2.0);
            if conf >= 0.6 {
                figuras.push((conf, ci, dist_fuera));
            }
        }
        if std::env::var_os("NWISH_DEBUG_RELACIONES").is_some() && !figuras.is_empty() {
            eprintln!(
                "[relaciones]   {:?} figuras: {:?}",
                l.texto,
                figuras
                    .iter()
                    .map(|(conf, ci, _)| {
                        let c = &candidatos[*ci];
                        format!("{:?} {:.0}x{:.0}@({:.0},{:.0}) conf {:.2}", c.kind, c.ancho, c.alto, c.x, c.y, conf)
                    })
                    .collect::<Vec<_>>()
            );
        }
        if figuras.is_empty() {
            continue;
        }
        // Elección de figura (v0.65): la etiqueta pertenece a la
        // figura más específica que la contiene. Si una figura está
        // dentro de otra (imagen dentro del dibujo de la figura
        // completa), no hay contradicción: manda la pequeña. Si la
        // etiqueta está entre dos figuras (rótulo de la fila de
        // abajo, pegado al borde inferior de la de arriba), manda
        // la de abajo. Solo es ambigua si dos figuras parecidas la
        // reclaman a la misma distancia sin contenerse.
        figuras.sort_by(|a, b| {
            a.2.partial_cmp(&b.2)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    let area = |ci: usize| candidatos[ci].ancho * candidatos[ci].alto;
                    area(a.1).partial_cmp(&area(b.1)).unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        let mut elegida = 0usize;
        let mut ambigua = false;
        if figuras.len() > 1 {
            let (c0, c1) = (&candidatos[figuras[0].1], &candidatos[figuras[1].1]);
            let caja0 = Rect::new(c0.x, c0.y, c0.ancho, c0.alto);
            let caja1 = Rect::new(c1.x, c1.y, c1.ancho, c1.alto);
            let anidada = caja0.contencion(&caja1) >= 0.8;
            let area_ratio = (c0.ancho * c0.alto).max(c1.ancho * c1.alto)
                / (c0.ancho * c0.alto).min(c1.ancho * c1.alto).max(1.0);
            if !anidada && (figuras[0].2 - figuras[1].2).abs() < 4.0 && area_ratio < 2.0 {
                // ¿Una está debajo de la etiqueta y la otra encima?
                let debajo = |c: &CandidatoPdf| c.y >= l.y - 2.0;
                let encima = |c: &CandidatoPdf| c.y + c.alto <= l.y - l.tamano + 2.0;
                if debajo(c1) && encima(c0) {
                    elegida = 1;
                } else if !(debajo(c0) && encima(c1)) {
                    ambigua = true;
                }
            }
        }
        grafo.relacion(
            nodo_linea[li],
            nodo_candidato[figuras[elegida].1],
            Relacion::PerteneceA,
            figuras[elegida].0,
        );
        if ambigua {
            // Pertenencia ambigua: se registra la segunda y el grafo
            // lo marca contradicción; no se ata.
            let otra = 1 - elegida;
            grafo.relacion(
                nodo_linea[li],
                nodo_candidato[figuras[otra].1],
                Relacion::PerteneceA,
                figuras[otra].0,
            );
            etiquetas_ambiguas += 1;
            continue;
        }
        let figuras = vec![figuras[elegida]];
        let cand = &candidatos[figuras[0].1];
        // Bloque de la figura en el modelo, por tamaño.
        // (v0.67, R48) Qué pasa: la lista de tipos era anterior a
        // las formas nativas — una figura que ya es Forma (marco
        // prstGeom) o CuadroTexto no se encontraba, el `continue`
        // era silencioso y la etiqueta quedaba suelta aunque la
        // figura estuviera en el modelo con su mismo tamaño.
        let mut bloques_figura: Vec<usize> = doc
            .bloques
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                let (ancho, alto) = match b {
                    Bloque::Dibujo {
                        ancho_pt, alto_pt, ..
                    }
                    | Bloque::ImagenAnclada {
                        ancho_pt, alto_pt, ..
                    }
                    | Bloque::Imagen {
                        ancho_pt, alto_pt, ..
                    }
                    | Bloque::Forma {
                        ancho_pt, alto_pt, ..
                    }
                    | Bloque::CuadroTexto {
                        ancho_pt, alto_pt, ..
                    } => (*ancho_pt, *alto_pt),
                    _ => return None,
                };
                if (ancho - cand.ancho).abs() <= 4.0 && (alto - cand.alto).abs() <= 4.0 {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        if bloques_figura.is_empty() {
            continue;
        }
        // (v0.72, R57) Hermanas de un racimo descompuesto: solo la
        // cabeza es la figura; las demás comparten su caja y no
        // son figuras rivales del mismo tamaño (sin esto, la
        // guarda de ambigüedad se abstenía siempre y la etiqueta
        // quedaba suelta aunque su figura estuviera al lado).
        bloques_figura.retain(|i| {
            !(matches!(
                doc.bloques.get(*i),
                Some(Bloque::Forma { de_racimo: true, .. })
            ) && *i > 0
                && matches!(
                    doc.bloques.get(i - 1),
                    Some(Bloque::Forma { de_racimo: true, .. })
                ))
        });
        bloques_figura.sort_by_key(|i| (*i as i64 - idx_parrafo as i64).abs());
        if debug_rel {
            eprintln!(
                "[relaciones]   {:?} parrafo {} bloques_figura {:?}",
                l.texto, idx_parrafo, bloques_figura
            );
        }
        if bloques_figura.len() > 1 {
            let d0 = (bloques_figura[0] as i64 - idx_parrafo as i64).abs();
            let d1 = (bloques_figura[1] as i64 - idx_parrafo as i64).abs();
            if d1 < d0 * 2 + 10 {
                // (v0.67, R48) Qué pasa: entre filas idénticas
                // (figuras del mismo tamaño repetidas) la guarda
                // se abstenía siempre, aunque una de ellas fuera
                // la inmediatamente adyacente al párrafo etiqueta
                // en el modelo — la reconstrucción deja la figura
                // y su etiqueta vecinas, y esa adyacencia es la
                // pertenencia. Se acepta solo si el candidato
                // MÁS CERCANO es único y cae a ±2 bloques del
                // párrafo (las filas repetidas dejan la figura
                // propia a 1 bloque y la vecina a 2: contar
                // «adyacentes» sin desempatar por cercanía se
                // abstenía igual); si el más cercano empata o
                // queda lejos, se mantiene la abstención.
                let adyacentes: Vec<usize> = if d0 <= 2 {
                    bloques_figura
                        .iter()
                        .copied()
                        .filter(|i| (*i as i64 - idx_parrafo as i64).abs() == d0)
                        .collect()
                } else {
                    Vec::new()
                };
                if adyacentes.len() == 1 {
                    bloques_figura = adyacentes;
                } else {
                    etiquetas_ambiguas += 1;
                    continue; // ambigua: dos figuras del mismo tamaño cerca
                }
            }
        }
        let idx_figura = bloques_figura[0];
        if idx_figura == idx_parrafo {
            continue;
        }
        let es_imagen_linea = matches!(doc.bloques[idx_figura], Bloque::Imagen { .. });
        let y_pt = if es_imagen_linea {
            // El portador del cuadro va tras el párrafo de la imagen
            // en línea (que ocupa su alto en el flujo): dy negativo
            // sube la etiqueta sobre la figura.
            (l.y - l.tamano) - (cand.y + cand.alto)
        } else {
            (l.y - l.tamano) - cand.y
        };
        grafo.relacion(
            nodo_bloque[idx_parrafo],
            nodo_bloque[idx_figura],
            Relacion::DespuesDe,
            figuras[0].0,
        );
        parrafos_reclamados.insert(idx_parrafo);
        etiquetas.push(Ajuste::EtiquetaFigura {
            idx_parrafo,
            idx_figura,
            x_pt: l.x - doc.margenes.3 - 2.0,
            y_pt: y_pt.clamp(-600.0, 600.0),
            ancho_pt: (l.x1 - l.x).max(10.0) + 6.0,
            alto_pt: l.tamano * 1.4,
            delta_pt: 10.0,
        });
    }
    resumen.etiquetas_sueltas = etiquetas.len() + etiquetas_ambiguas;
    // Contradicciones: no corregir nodos en contradicción. La
    // pertenencia doble ya se descartó arriba; esto cubre ciclos.
    let contra = grafo.contradicciones();
    resumen.contradicciones_grafo = contra.len();
    if !contra.is_empty() {
        let mal = grafo.nodos_en_contradiccion();
        ajustes.retain(|a| match a {
            Ajuste::CapaDetras { idx, .. } => !mal[nodo_bloque[*idx]],
            _ => true,
        });
        resumen.desviaciones_capa = ajustes.len();
    }
    ajustes.extend(etiquetas);
    ajustes
}

/// Aplica los ajustes al modelo (y cuenta lo ajustado).
fn aplicar_ajustes(doc: &mut DocumentoSalida, ajustes: Vec<Ajuste>, resumen: &mut ResumenComparador) {
    // (v0.65, R42) Las etiquetas mueven bloques (salen del flujo y
    // entran tras su figura): se aplican al final, de mayor a menor
    // índice de párrafo, para no invalidar los índices del resto.
    // (v0.74, R64) Las reinterpretaciones también son estructurales
    // (una rejilla se convierte en espaciador + cuadros; un párrafo
    // entra en su forma): mismo tratamiento, de mayor a menor
    // índice de origen.
    let (estructurales, ajustes): (Vec<Ajuste>, Vec<Ajuste>) = ajustes.into_iter().partition(|a| {
        matches!(
            a,
            Ajuste::EtiquetaFigura { .. }
                | Ajuste::ReinterpretarRejilla { .. }
                | Ajuste::TextoEnForma { .. }
            | Ajuste::FilaEnFormas { .. }
        )
    });
    for a in ajustes {
        let delta = a.delta_pt();
        match a {
            Ajuste::Ancla {
                idx,
                x,
                y,
                ancho,
                alto,
                ..
            } => {
                let rect = match &mut doc.bloques[idx] {
                    Bloque::ImagenAnclada {
                        x_pt,
                        y_pt,
                        ancho_pt,
                        alto_pt,
                        ..
                    }
                    | Bloque::Dibujo {
                        x_pt,
                        y_pt,
                        ancho_pt,
                        alto_pt,
                        ..
                    }
                    | Bloque::Forma {
                        x_pt,
                        y_pt,
                        ancho_pt,
                        alto_pt,
                        ..
                    } => Some((x_pt, y_pt, ancho_pt, alto_pt)),
                    _ => None,
                };
                if let Some((x_pt, y_pt, ancho_pt, alto_pt)) = rect {
                    // Guardas: valores finitos y dentro de la hoja.
                    if x.is_finite()
                        && y.is_finite()
                        && ancho.is_finite()
                        && alto.is_finite()
                        && (-144.0..=1440.0).contains(&x)
                        && (-144.0..=2000.0).contains(&y)
                        && (1.0..=1440.0).contains(&ancho)
                        && (1.0..=2000.0).contains(&alto)
                    {
                        *x_pt = x;
                        *y_pt = y;
                        *ancho_pt = ancho;
                        *alto_pt = alto;
                        resumen.ajustados_ancla += 1;
                        resumen.desplazamiento_total_pt += delta;
                        resumen.desplazamiento_max_pt =
                            resumen.desplazamiento_max_pt.max(delta);
                    }
                }
            }
            Ajuste::ColorForma { idx, relleno, .. } => {
                if let Bloque::Forma {
                    color_relleno, ..
                } = &mut doc.bloques[idx]
                {
                    *color_relleno = relleno;
                    resumen.ajustados_color += 1;
                }
            }
            Ajuste::SangriaParrafo { idx, izq, der, .. } => {
                if let Bloque::Parrafo {
                    sangria_izquierda_pt,
                    sangria_derecha_pt,
                    ..
                } = &mut doc.bloques[idx]
                {
                    if let Some(v) = izq {
                        *sangria_izquierda_pt = v;
                    }
                    if let Some(v) = der {
                        *sangria_derecha_pt = v;
                    }
                    resumen.ajustados_parrafo += 1;
                    resumen.desplazamiento_total_pt += delta;
                    resumen.desplazamiento_max_pt = resumen.desplazamiento_max_pt.max(delta);
                }
            }
            Ajuste::SangriaTabla {
                idx, sangria, ..
            } => {
                if let Bloque::Tabla { sangria_pt, .. } = &mut doc.bloques[idx] {
                    *sangria_pt = sangria;
                    resumen.ajustados_tabla += 1;
                    resumen.desplazamiento_total_pt += delta;
                    resumen.desplazamiento_max_pt = resumen.desplazamiento_max_pt.max(delta);
                }
            }
            Ajuste::Hueco { idx, antes_pt, .. } => {
                if let Bloque::Parrafo {
                    espacio_antes_pt, ..
                } = &mut doc.bloques[idx]
                {
                    if antes_pt.is_finite() && (0.05..=288.0).contains(&antes_pt) {
                        *espacio_antes_pt = antes_pt;
                        resumen.ajustados_hueco += 1;
                        resumen.desplazamiento_total_pt += delta;
                        resumen.desplazamiento_max_pt =
                            resumen.desplazamiento_max_pt.max(delta);
                    }
                }
            }
            Ajuste::HuecoEspaciador { idx, alto_pt, .. } => {
                // (v0.68, R50) Reducir la altura del espaciador
                // intermedio en el exceso medido.
                if let Bloque::Espaciador { alto_pt: alto } = &mut doc.bloques[idx] {
                    if alto_pt.is_finite() && (1.0..=2000.0).contains(&alto_pt) {
                        *alto = alto_pt;
                        resumen.ajustados_hueco += 1;
                        resumen.desplazamiento_total_pt += delta;
                        resumen.desplazamiento_max_pt =
                            resumen.desplazamiento_max_pt.max(delta);
                    }
                }
            }
            Ajuste::CapaDetras { idx, .. } => {
                // (v0.65, R41) El fondo pasa detrás del texto. Un
                // Dibujo no tiene campo detras: se convierte en
                // ImagenAnclada detrás, mismo medio y misma caja
                // (el escritor la emite behindDoc=1).
                match &mut doc.bloques[idx] {
                    Bloque::Forma {
                        detras, de_racimo, ..
                    } => {
                        *detras = true;
                        resumen.ajustados_capa += 1;
                        // (v0.72, R57) Las hermanas del racimo
                        // pasan detrás juntas: el ajuste se pidió
                        // una vez por figura, no por racha.
                        if *de_racimo {
                            let mut k = idx + 1;
                            while let Some(Bloque::Forma {
                                detras,
                                de_racimo: true,
                                ..
                            }) = doc.bloques.get_mut(k)
                            {
                                *detras = true;
                                k += 1;
                            }
                        }
                    }
                    Bloque::ImagenAnclada { detras, .. } => {
                        *detras = true;
                        resumen.ajustados_capa += 1;
                    }
                    Bloque::Dibujo {
                        medio,
                        x_pt,
                        y_pt,
                        ancho_pt,
                        alto_pt,
                        ancla_parrafo,
                        ..
                    } => {
                        let (medio, x_pt, y_pt, ancho_pt, alto_pt, ancla_parrafo) =
                            (*medio, *x_pt, *y_pt, *ancho_pt, *alto_pt, *ancla_parrafo);
                        doc.bloques[idx] = Bloque::ImagenAnclada {
                            medio,
                            x_pt,
                            y_pt,
                            ancho_pt,
                            alto_pt,
                            descripcion: None,
                            detras: true,
                            ancla_parrafo,
                            keep_next: false,
                        };
                        resumen.ajustados_capa += 1;
                    }
                    _ => {}
                }
            }
            Ajuste::EtiquetaFigura { .. }
            | Ajuste::ReinterpretarRejilla { .. }
            | Ajuste::TextoEnForma { .. }
            | Ajuste::FilaEnFormas { .. } => {
                unreachable!("los ajustes estructurales se aplican al final")
            }
            Ajuste::AnclaALinea { idx, .. } => {
                // (v0.43, punto 3) Degradar un ancla a flujo en línea:
                // la foto deja de estar anclada en su posición medida
                // y fluye en orden de documento tras el bloque
                // anterior. ImagenAnclada → Imagen en línea centrada;
                // Dibujo → anclado=false (el escritor lo emite en
                // línea). Nunca bandas (detras) ni cuadros de texto.
                match &mut doc.bloques[idx] {
                    Bloque::ImagenAnclada {
                        medio,
                        ancho_pt,
                        alto_pt,
                        descripcion,
                        ..
                    } => {
                        let (medio, ancho_pt, alto_pt, descripcion) = (
                            *medio,
                            *ancho_pt,
                            *alto_pt,
                            descripcion.clone(),
                        );
                        doc.bloques[idx] = Bloque::Imagen {
                            medio,
                            ancho_pt,
                            alto_pt,
                            descripcion,
                            alineacion: crate::modelo::Alineacion::Centro,
                            espacio_antes_pt: 0.0,
                            sombreado: None,
                            sangria_izquierda_pt: None,
                            sangria_derecha_pt: None,
                            keep_next: false,
                        };
                        resumen.solapes_ancla += 1;
                    }
                    Bloque::Dibujo { anclado, .. } => {
                        *anclado = false;
                        resumen.solapes_ancla += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    // Ajustes estructurales (v0.65 etiquetas; v0.74
    // reinterpretaciones), de mayor a menor índice de origen.
    let mut estructurales = estructurales;
    estructurales.sort_by_key(|a| {
        std::cmp::Reverse(match a {
            Ajuste::EtiquetaFigura { idx_parrafo, .. } => *idx_parrafo,
            Ajuste::ReinterpretarRejilla { idx, .. } => *idx,
            Ajuste::TextoEnForma { idx_parrafo, .. } => *idx_parrafo,
            Ajuste::FilaEnFormas { idx_parrafo, .. } => *idx_parrafo,
            _ => 0,
        })
    });
    for a in estructurales {
        match a {
            Ajuste::ReinterpretarRejilla {
                idx,
                espaciador_pt,
                cuadros,
                ..
            } => {
                if idx >= doc.bloques.len()
                    || !matches!(doc.bloques[idx], Bloque::Tabla { .. })
                {
                    continue;
                }
                // (v0.74, R65) La rejilla sale del flujo como
                // tabla y entra como espaciador de su altura más
                // un cuadro anclado por texto rescatado, en su
                // posición del PDF.
                let mut nuevos: Vec<Bloque> = vec![Bloque::Espaciador {
                    alto_pt: espaciador_pt.clamp(1.0, 2000.0),
                }];
                for c in cuadros {
                    nuevos.push(Bloque::CuadroTexto {
                        x_pt: c.x_pt,
                        y_pt: c.y_pt,
                        ancho_pt: c.ancho_pt.max(4.0),
                        alto_pt: c.alto_pt.max(4.0),
                        parrafos: vec![ParrafoTexto {
                            corridas: c.corridas,
                            estilo: Estilo::Normal,
                            lista: None,
                            centrado: c.centrado,
                        }],
                        borde: None,
                        relleno: None,
                        sobre_foto: false,
                        rotacion_grados: 0.0,
                        ancla_parrafo: false,
                        anclado: true,
                        espacio_antes_pt: 0.0,
                        radio_pt: 0.0,
                    });
                }
                doc.bloques.splice(idx..=idx, nuevos);
                resumen.reinterpretaciones += 1;
            }
            Ajuste::TextoEnForma {
                idx_parrafo,
                idx_forma,
                alto_reserva_pt,
                ..
            } => {
                if idx_parrafo >= doc.bloques.len() || idx_forma >= doc.bloques.len() {
                    continue;
                }
                // (v0.74, R66) El párrafo entra en su forma; su
                // sitio en el flujo queda como espaciador.
                let (corridas, estilo) = match &doc.bloques[idx_parrafo] {
                    Bloque::Parrafo {
                        corridas, estilo, ..
                    } => (corridas.clone(), *estilo),
                    _ => continue,
                };
                let entra = match &mut doc.bloques[idx_forma] {
                    Bloque::Forma { texto_dentro, .. } if texto_dentro.is_empty() => {
                        texto_dentro.push(ParrafoTexto {
                            corridas,
                            estilo,
                            lista: None,
                            centrado: true,
                        });
                        true
                    }
                    _ => false,
                };
                if entra {
                    doc.bloques[idx_parrafo] = Bloque::Espaciador {
                        alto_pt: alto_reserva_pt.clamp(1.0, 2000.0),
                    };
                    resumen.reinterpretaciones += 1;
                }
            }
            Ajuste::FilaEnFormas {
                idx_parrafo,
                asignaciones,
                alto_reserva_pt,
                ..
            } => {
                if idx_parrafo >= doc.bloques.len() {
                    continue;
                }
                // (v0.75, R70) Cada nombre entra en su forma con
                // el formato de la fila; el párrafo queda como
                // espaciador de su altura. Todo o nada: si una
                // forma ya no está vacía, no se reparte.
                let (plantilla, estilo) = match &doc.bloques[idx_parrafo] {
                    Bloque::Parrafo {
                        corridas, estilo, ..
                    } if !corridas.is_empty() => (corridas[0].clone(), *estilo),
                    _ => continue,
                };
                let todas_libres = asignaciones.iter().all(|(i, _)| {
                    matches!(
                        doc.bloques.get(*i),
                        Some(Bloque::Forma { texto_dentro, .. }) if texto_dentro.is_empty()
                    )
                });
                if !todas_libres {
                    continue;
                }
                for (idx_forma, nombre) in &asignaciones {
                    let mut corrida = plantilla.clone();
                    corrida.texto = nombre.clone();
                    if let Bloque::Forma { texto_dentro, .. } = &mut doc.bloques[*idx_forma] {
                        texto_dentro.push(ParrafoTexto {
                            corridas: vec![corrida],
                            estilo,
                            lista: None,
                            centrado: true,
                        });
                    }
                }
                doc.bloques[idx_parrafo] = Bloque::Espaciador {
                    alto_pt: alto_reserva_pt.clamp(1.0, 2000.0),
                };
                resumen.reinterpretaciones += 1;
            }
            Ajuste::EtiquetaFigura {
            idx_parrafo,
            idx_figura,
            x_pt,
            y_pt,
            ancho_pt,
            alto_pt,
                ..
            } => {
            if idx_parrafo >= doc.bloques.len() || idx_figura >= doc.bloques.len() {
                continue;
            }
            let bloque = doc.bloques.remove(idx_parrafo);
            let (corridas, estilo, centrado) = match bloque {
                Bloque::Parrafo {
                    corridas,
                    estilo,
                    centrado,
                    ..
                } => (corridas, estilo, centrado),
                otro => {
                    doc.bloques.insert(idx_parrafo, otro);
                    continue;
                }
            };
            let cuadro = Bloque::CuadroTexto {
                x_pt,
                y_pt,
                ancho_pt,
                alto_pt,
                parrafos: vec![ParrafoTexto {
                    corridas,
                    estilo,
                    lista: None,
                    centrado,
                }],
                borde: None,
                relleno: None,
                sobre_foto: true,
                rotacion_grados: 0.0,
                ancla_parrafo: true,
                anclado: true,
                espacio_antes_pt: 0.0,
                radio_pt: 0.0,
            };
            let destino = if idx_parrafo < idx_figura {
                idx_figura
            } else {
                idx_figura + 1
            }
            .min(doc.bloques.len());
            doc.bloques.insert(destino, cuadro);
            resumen.ajustados_etiqueta += 1;
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------
// Orquestación
// ---------------------------------------------------------------------

/// Métrica total de desviación de una medición (v0.64, R38):
/// suma de |hueco DOCX − hueco PDF| + 20 pt por desviación de
/// contención + suma de deltas de los ajustes pendientes. Menor
/// es mejor; es la vara de la guarda de convergencia.
fn metrica_desviacion(resumen: &ResumenComparador, ajustes: &[Ajuste]) -> f32 {
    resumen.suma_desviacion_hueco_pt
        + 20.0 * resumen.desviaciones_contencion as f32
        + 20.0 * (resumen.desviaciones_capa + resumen.etiquetas_sueltas) as f32
        + 20.0 * resumen.desviaciones_semanticas as f32
        + ajustes.iter().map(|a| a.delta_pt()).sum::<f32>()
}

/// Escribe el borrador y relee su geometría declarada.
fn borrador_y_geometria(
    doc: &DocumentoSalida,
) -> Result<GeometriaWord, String> {
    let borrador = crate::docx_salida::escribir_docx(doc)
        .map_err(|e| format!("no se pudo escribir el borrador: {}", e))?;
    // El borrador sanea los mismos caracteres que el final: se
    // vacía el contador para que el reporte solo cuente los del
    // .docx entregado.
    let _ = crate::docx_salida::tomar_caracteres_saneados();
    leer_geometria_docx(&borrador)
        .map_err(|e| format!("no se pudo releer el borrador: {}", e))
}

/// Tercer paso de la conversión (v0.64, R38; orden del usuario
/// 2026-12-12): 3 comprobaciones VERA por conversión. Ronda 1:
/// VERA analiza el borrador y el motor reacomoda según el
/// análisis. Ronda 2: VERA analiza el documento reacomodado y el
/// motor corrige. Ronda 3: análisis final y último ajuste del
/// motor; después se escribe el .docx. Guarda de convergencia:
/// si la medición tras una ronda empeora (métrica mayor que la
/// ronda anterior en más de 1 pt), esa ronda se revierte y se
/// entrega el estado mejor medido; el último ajuste se verifica
/// con una medición de seguridad (sin corregir más) y también se
/// revierte si empeora. Si algo falla al escribir/releer, se
/// entrega el mejor estado medido (o el borrador original): VERA
/// nunca hace fallar una conversión.
pub fn comparar_y_ajustar(
    doc: &mut DocumentoSalida,
    pdf: &PdfLeido,
    config: &Config,
) -> ResumenComparador {
    let original = doc.clone();
    let mut resumen = ResumenComparador::default();
    // (v0.66, R45) Desviación de tipo: cada Bloque::Dibujo del
    // borrador es un trazo vectorial del PDF que va como imagen.
    // VERA no lo corrige (la corrección es del clasificador), pero
    // lo declara: posición correcta no basta.
    resumen.desviaciones_tipo = doc
        .bloques
        .iter()
        .filter(|b| matches!(b, crate::documento_logico::Bloque::Dibujo { .. }))
        .count();
    // Lado PDF: las mismas páginas expandidas (pliegos e imposiciones
    // partidos, pintura recortada al CropBox) que ve la reconstrucción.
    let paginas = crate::reconstruccion::paginas_expandidas(&pdf.paginas, config);
    let lineas = lineas_pdf(&paginas, config);
    let indice = indice_lineas(&lineas);
    let candidatos = candidatos_pdf(&paginas);
    // Mejor estado medido hasta ahora (métrica, documento).
    let mut mejor: Option<(f32, DocumentoSalida)> = None;
    let rondas = config.comparador_max_pasadas.max(1);
    for ronda in 1..=rondas {
        let geometria = match borrador_y_geometria(doc) {
            Ok(g) => g,
            Err(e) => {
                resumen.fallo = Some(e);
                *doc = mejor.map(|(_, d)| d).unwrap_or(original);
                return resumen;
            }
        };
        resumen.pasadas = ronda;
        let ajustes = medir_ajustes(doc, &geometria, &lineas, &indice, &candidatos, &mut resumen, config);
        let metrica = metrica_desviacion(&resumen, &ajustes);
        resumen.rondas.push(RondaVera {
            ronda,
            comparados: resumen.comparados(),
            ajustes_pendientes: ajustes.len(),
            desviaciones_hueco: resumen.desviaciones_hueco,
            suma_desviacion_hueco_pt: resumen.suma_desviacion_hueco_pt,
            desviaciones_contencion: resumen.desviaciones_contencion,
            desviaciones_relacion: resumen.desviaciones_capa + resumen.etiquetas_sueltas,
            desviaciones_semanticas: resumen.desviaciones_semanticas,
            metrica_pt: metrica,
            aplicados: 0,
        });
        // Guarda: el reacomodo de la ronda anterior empeoró la
        // medición → revertirlo y entregar el estado mejor.
        if let Some((metrica_previa, doc_previo)) = &mejor {
            if metrica > metrica_previa + 1.0 {
                resumen.ronda_revertida = Some(ronda - 1);
                *doc = doc_previo.clone();
                // Contadores del documento que se entrega.
                if let Ok(g) = borrador_y_geometria(doc) {
                    let _ = medir_ajustes(doc, &g, &lineas, &indice, &candidatos, &mut resumen, config);
                }
                return resumen;
            }
        }
        mejor = Some((metrica, doc.clone()));
        // El motor reacomoda según el análisis (también tras la
        // ronda final: es el último ajuste).
        let n = ajustes.len();
        aplicar_ajustes(doc, ajustes, &mut resumen);
        if let Some(r) = resumen.rondas.last_mut() {
            r.aplicados = n;
        }
    }
    // Medición de seguridad del último ajuste: no corrige nada,
    // solo comprueba que el último reacomodo no empeoró el
    // documento; si empeoró, se revierte al estado de la ronda
    // final antes del ajuste. Los contadores del resumen quedan
    // los de esta medición (el documento que se entrega).
    if resumen.rondas.last().map(|r| r.aplicados).unwrap_or(0) > 0 {
        if let Ok(geometria) = borrador_y_geometria(doc) {
            let ajustes = medir_ajustes(doc, &geometria, &lineas, &indice, &candidatos, &mut resumen, config);
            let metrica = metrica_desviacion(&resumen, &ajustes);
            if let Some((metrica_previa, doc_previo)) = &mejor {
                if metrica > metrica_previa + 1.0 {
                    resumen.ronda_revertida = Some(rondas);
                    *doc = doc_previo.clone();
                    if let Ok(g) = borrador_y_geometria(doc) {
                        let _ = medir_ajustes(doc, &g, &lineas, &indice, &candidatos, &mut resumen, config);
                    }
                } else {
                    resumen.verificacion_final_ok = true;
                }
            }
        }
    }
    resumen
}

// ---------------------------------------------------------------------
// Pruebas
// ---------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::documento_logico::Estilo;
    use crate::lineas::{Corrida, VertAlign};
    use std::io::Read;
    use std::io::Write;

    fn corrida(texto: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 11.0,
            fuente: String::new(),
            color: None,
            enlace: None,
            enlace_interno: None,
            nota_pie: None,
            campo_formulario: None,
            lang: None,
            espaciado_letra_pt: 0.0,
        }
    }

    fn parrafo(texto: &str) -> Bloque {
        Bloque::Parrafo {
            corridas: vec![corrida(texto)],
            estilo: Estilo::Normal,
            lista: None,
            espacio_antes_pt: 0.0,
            espacio_despues_pt: -1.0,
            centrado: false,
            justificado: false,
            colgante_pt: 0.0,
            sangria_derecha_pt: None,
            alineacion_derecha: false,
            sombreado: None,
            capitular: None,
            sangria_izquierda_pt: None,
            keep_next: false,
            titulo_por_rol: false,
            fin: (0.0, 0.0),
            paso_linea_pt: 0.0,
            borde_inferior: None,
            linea_exacta_panel: false,
        }
    }

    fn parrafo_alineado(texto: &str, centrado: bool, derecha: bool) -> Bloque {
        let mut b = parrafo(texto);
        if let Bloque::Parrafo {
            centrado: c,
            alineacion_derecha: d,
            ..
        } = &mut b
        {
            *c = centrado;
            *d = derecha;
        }
        b
    }

    fn doc_con(bloques: Vec<Bloque>) -> DocumentoSalida {
        DocumentoSalida {
            bloques,
            margenes: (72.0, 72.0, 72.0, 72.0),
            tamano_primera_pagina: (612.0, 792.0),
            tamano_ultima_seccion: (612.0, 792.0),
            ..Default::default()
        }
    }

    fn linea(texto: &str, x: f32, y: f32, tamano: f32) -> LineaPdf {
        LineaPdf {
            fragmentos: vec![(texto.to_string(), x, x + 50.0, tamano)],
            texto: texto.to_string(),
            x,
            x1: x + 100.0,
            y,
            tamano,
            pagina: 1,
        }
    }

    fn candidato(x: f32, y: f32, ancho: f32, alto: f32, kind: KindPdf) -> CandidatoPdf {
        CandidatoPdf {
            x,
            y,
            ancho,
            alto,
            color: None,
            kind,
            pagina: 1,
        }
    }

    fn estado_una_columna() -> EstadoSeccion {
        EstadoSeccion {
            ancho_pag: 612.0,
            margenes: (72.0, 72.0, 72.0, 72.0),
            ncols: 1,
            espacio_col: 0.0,
        }
    }

    /// Un .docx mínimo en memoria (solo word/document.xml) con el
    /// XML dado, para probar el lector de geometría.
    fn docx_minimo(xml: &str) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opciones = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("word/document.xml", opciones).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn leer_geometria_docx_basico() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>
<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Titulo de prueba</w:t></w:r></w:p>
<w:p><w:pPr><w:ind w:left="720"/></w:pPr><w:r><w:t>Texto con sangria izquierda.</w:t></w:r></w:p>
<w:p><w:r><w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>914400</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>1143000</wp:posOffset></wp:positionV><wp:extent cx="1143000" cy="1143000"/><wp:docPr id="1" name="Imagen 1"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>
<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="dxa"/><w:tblInd w:w="720" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="2500"/><w:gridCol w:w="2500"/></w:tblGrid><w:tr><w:tc><w:tcW w:w="2500" w:type="dxa"/><w:p><w:r><w:t>celda</w:t></w:r></w:p></w:tc><w:tc><w:tcW w:w="2500" w:type="dxa"/><w:p><w:r><w:t>celda2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:pPr><w:rPr><w:sz w:val="2"/></w:rPr><w:sectPr/></w:pPr></w:p>
</w:body>
</w:document>"#;
        let geo = leer_geometria_docx(&docx_minimo(xml)).unwrap();
        assert_eq!(geo.parrafos.len(), 2);
        assert_eq!(geo.parrafos[0].texto, "Titulo de prueba");
        assert_eq!(geo.parrafos[0].estilo.as_deref(), Some("Title"));
        assert_eq!(geo.parrafos[1].ind_izq_pt, Some(36.0));
        assert_eq!(geo.anclas.len(), 1);
        assert_eq!(geo.anclas[0].x_pt, 72.0);
        assert_eq!(geo.anclas[0].y_pt, 90.0);
        assert_eq!(geo.anclas[0].ancho_pt, 90.0);
        assert_eq!(geo.anclas[0].alto_pt, 90.0);
        assert!(geo.anclas[0].relativo_pagina);
        assert_eq!(geo.anclas[0].nombre, "Imagen 1");
        assert_eq!(geo.tablas.len(), 1);
        assert_eq!(geo.tablas[0].anchos_pt, vec![125.0, 125.0]);
        assert_eq!(geo.tablas[0].total_pt, 250.0);
        assert_eq!(geo.tablas[0].ind_pt, 36.0);
    }

    #[test]
    fn leer_geometria_docx_parrafos_minimos() {
        // Espaciador, párrafo real y portador de cuadro de texto: el
        // sz=2 va dentro de rPr (profundidad 5) y los mínimos no se
        // cuentan como párrafos del modelo.
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>
<w:p><w:pPr><w:spacing w:after="0" w:before="0" w:line="240" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve"> </w:t></w:r></w:p>
<w:p><w:r><w:t>Texto real del cuerpo.</w:t></w:r></w:p>
<w:p><w:pPr><w:spacing w:after="0" w:before="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>Pie de figura.</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>
</w:body>
</w:document>"#;
        let geo = leer_geometria_docx(&docx_minimo(xml)).unwrap();
        assert_eq!(geo.parrafos.len(), 1);
        assert_eq!(geo.parrafos[0].texto, "Texto real del cuerpo.");
    }

    #[test]
    fn leer_geometria_docx_parrafo_con_sectpr() {
        // Un párrafo real que cierra una sección lleva el sectPr
        // insertado en su pPr: se cuenta (el modelo lo tiene como
        // párrafo). El párrafo mínimo propio del escritor, sin
        // texto, lleva sz=2 en su pPr (cerrar_con_sectpr) y no se
        // cuenta; un párrafo vacío del modelo con sectPr adosado, sin
        // sz=2, sí se cuenta (ver el test siguiente).
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>
<w:p><w:pPr><w:sectPr><w:type w:val="continuous"/></w:sectPr></w:pPr><w:r><w:t>Parrafo que cierra seccion.</w:t></w:r></w:p>
<w:p><w:pPr><w:rPr><w:sz w:val="2"/></w:rPr><w:sectPr><w:type w:val="nextPage"/></w:sectPr></w:pPr></w:p>
<w:p><w:r><w:t>Parrafo normal siguiente.</w:t></w:r></w:p>
</w:body>
</w:document>"#;
        let geo = leer_geometria_docx(&docx_minimo(xml)).unwrap();
        assert_eq!(geo.parrafos.len(), 2);
        assert_eq!(geo.parrafos[0].texto, "Parrafo que cierra seccion.");
        assert_eq!(geo.parrafos[1].texto, "Parrafo normal siguiente.");
    }

    #[test]
    fn leer_geometria_docx_parrafo_vacio_con_sectpr_y_marcador() {
        // Regresión v0.43 (Cosmos, bloque 21): un párrafo VACÍO del
        // modelo con el sectPr del cambio de sección adosado (un ítem
        // de lista vacío que cierra la sección) se contaba en el
        // modelo pero se perdía al releer el borrador, y las
        // secuencias se descuadraban en uno. El discriminador es el
        // sz=2 del pPr: solo el párrafo mínimo propio del escritor
        // (cerrar_con_sectpr / ppr_minimo) lo lleva; el párrafo vacío
        // del modelo no. Lo mismo vale para el marcador pendiente.
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:spacing w:after="240" w:line="240" w:lineRule="auto"/><w:sectPr><w:type w:val="nextPage"/></w:sectPr></w:pPr><w:r/></w:p>
<w:p><w:pPr><w:rPr><w:sz w:val="2"/></w:rPr><w:sectPr><w:type w:val="nextPage"/></w:sectPr></w:pPr></w:p>
<w:p><w:pPr><w:bookmarkStart w:id="3" w:name="__nwish_m_3"/></w:pPr></w:p>
<w:p><w:pPr><w:rPr><w:sz w:val="2"/></w:rPr><w:bookmarkStart w:id="4" w:name="__nwish_m_4"/></w:pPr></w:p>
<w:p><w:r><w:t>Parrafo normal siguiente.</w:t></w:r></w:p>
</w:body>
</w:document>"#;
        let geo = leer_geometria_docx(&docx_minimo(xml)).unwrap();
        // Se cuentan el ítem de lista vacío con sectPr, el párrafo
        // vacío con marcador y el párrafo normal; los dos mínimos
        // propios del escritor (con sz=2) no se cuentan.
        assert_eq!(geo.parrafos.len(), 3);
        assert_eq!(geo.parrafos[0].texto, "");
        assert_eq!(geo.parrafos[1].texto, "");
        assert_eq!(geo.parrafos[2].texto, "Parrafo normal siguiente.");
    }

    #[test]
    fn emparejar_unico_ambiguo_sin_correspondencia() {
        let solo = vec![candidato(100.0, 200.0, 50.0, 40.0, KindPdf::Imagen)];
        // Un solo candidato cercano: único.
        assert_eq!(
            emparejar(101.0, 201.0, 50.0, 40.0, None, false, &[KindPdf::Imagen], &solo, &Config::default()),
            Ok(Some(0))
        );
        // Dos parecidos y cercanos: ambiguo (no se mueve nada).
        let dos = vec![
            candidato(100.0, 200.0, 50.0, 40.0, KindPdf::Imagen),
            candidato(110.0, 205.0, 50.0, 40.0, KindPdf::Imagen),
        ];
        assert_eq!(
            emparejar(105.0, 202.0, 50.0, 40.0, None, false, &[KindPdf::Imagen], &dos, &Config::default()),
            Err(2)
        );
        // Lejos de todos: sin correspondencia.
        assert_eq!(
            emparejar(300.0, 300.0, 50.0, 40.0, None, false, &[KindPdf::Imagen], &dos, &Config::default()),
            Ok(None)
        );
        // Tamaño distinto: no empareja aunque la posición cuadre.
        assert_eq!(
            emparejar(100.0, 200.0, 80.0, 40.0, None, false, &[KindPdf::Imagen], &solo, &Config::default()),
            Ok(None)
        );
    }

    #[test]
    fn emparejar_color_obligatorio() {
        let mut c0 = candidato(100.0, 200.0, 50.0, 40.0, KindPdf::Relleno);
        c0.color = Some((255, 0, 0));
        let mut c1 = candidato(100.0, 200.0, 50.0, 40.0, KindPdf::Relleno);
        c1.color = Some((0, 0, 255));
        let cands = vec![c0, c1];
        // Con color obligatorio, solo vale el del mismo color.
        assert_eq!(
            emparejar(
                100.0, 200.0, 50.0, 40.0,
                Some((255, 0, 0)), true,
                &[KindPdf::Relleno], &cands, &Config::default()
            ),
            Ok(Some(0))
        );
        assert_eq!(
            emparejar(
                100.0, 200.0, 50.0, 40.0,
                Some((0, 0, 255)), true,
                &[KindPdf::Relleno], &cands, &Config::default()
            ),
            Ok(Some(1))
        );
        // Un color que no existe: sin correspondencia.
        assert_eq!(
            emparejar(
                100.0, 200.0, 50.0, 40.0,
                Some((0, 255, 0)), true,
                &[KindPdf::Relleno], &cands, &Config::default()
            ),
            Ok(None)
        );
    }

    #[test]
    fn medir_parrafo_sangria_y_coherencia() {
        // Una línea a 36 pt del margen: sangría 36.
        let lineas = vec![linea(
            "Cita con sangria de treinta y seis puntos.",
            108.0,
            600.0,
            12.0,
        )];
        let indice = indice_lineas(&lineas);
        let m = medir_parrafo(
            "Cita con sangria de treinta y seis puntos.",
            &lineas,
            &indice,
            estado_una_columna(),
            &Config::default(),
        )
        .unwrap();
        assert_eq!(m.izq, Some(36.0));
        // Al margen: sangría 0.
        let lineas2 = vec![linea("Texto normal del cuerpo.", 72.0, 700.0, 12.0)];
        let indice2 = indice_lineas(&lineas2);
        let m2 = medir_parrafo(
            "Texto normal del cuerpo.",
            &lineas2,
            &indice2,
            estado_una_columna(),
            &Config::default(),
        )
        .unwrap();
        assert_eq!(m2.izq, Some(0.0));
        // Renglones incoherentes (0, 36, 0): no se mide nada.
        let lineas3 = vec![
            linea("Primera linea del parrafo.", 72.0, 700.0, 12.0),
            linea("Segunda linea del parrafo.", 108.0, 686.0, 12.0),
            linea("Tercera linea del parrafo.", 72.0, 672.0, 12.0),
        ];
        let indice3 = indice_lineas(&lineas3);
        let m3 = medir_parrafo(
            "Primera linea del parrafo. Segunda linea del parrafo. Tercera linea del parrafo.",
            &lineas3,
            &indice3,
            estado_una_columna(),
            &Config::default(),
        )
        .unwrap();
        assert_eq!(m3.izq, None);
    }

    #[test]
    fn medir_parrafo_ambiguo() {
        // Dos líneas con las mismas dos primeras palabras: el
        // arranque es ambiguo y no se mide nada.
        let lineas = vec![
            linea("El zorro marron salta.", 72.0, 700.0, 12.0),
            linea("El zorro marron corre.", 72.0, 600.0, 12.0),
        ];
        let indice = indice_lineas(&lineas);
        let m = medir_parrafo(
            "El zorro marron salta.",
            &lineas,
            &indice,
            estado_una_columna(),
            &Config::default(),
        );
        assert!(m.is_none());
    }

    #[test]
    fn secuencias_modelo_columnas() {
        let doc = doc_con(vec![
            parrafo("Uno."),
            Bloque::CambioColumnas {
                num: 2,
                espacio_pt: 12.0,
                ancho_pt: 612.0,
                alto_pt: 792.0,
                minimo: false,
            },
            parrafo("Dos."),
        ]);
        let sec = secuencias_modelo(&doc);
        assert_eq!(sec.parrafos.len(), 2);
        assert_eq!(sec.parrafos[0].1.ncols, 1);
        assert_eq!(sec.parrafos[1].1.ncols, 2);
        assert_eq!(sec.parrafos[1].1.espacio_col, 12.0);
    }

    #[test]
    fn medir_tablas_sangria() {
        let doc = doc_con(vec![Bloque::Tabla {
            anchos_pt: vec![200.0, 200.0],
            encabezado: None,
            filas: vec![],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: Some(108.0),
            sangria_pt: 0.0,
        }]);
        let geo = GeometriaWord {
            anclas: vec![],
            inlines: vec![],
            parrafos: vec![],
            tablas: vec![TablaWord {
                anchos_pt: vec![200.0, 200.0],
                total_pt: 400.0,
                ind_pt: 0.0,
                posicion: 0,
            }],
            tiene_columnas: false,
            flujo: vec![],
        };
        let sec = secuencias_modelo(&doc);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_tablas(&doc, &geo, &sec, &mut resumen, &Config::default());
        assert_eq!(ajustes.len(), 1);
        match &ajustes[0] {
            Ajuste::SangriaTabla { sangria, .. } => {
                assert_eq!(*sangria, 36.0);
            }
            otro => panic!("se esperaba SangriaTabla, llegó {:?}", otro),
        }
    }

    #[test]
    fn medir_parrafos_no_mide_centrados_ni_derecha() {
        // Regresión v0.46 (WC): VERA 1.212 → 871 párrafos comparados en
        // el Cosmos no es pérdida de cobertura: un párrafo centrado o
        // alineado a la derecha no se mide (su borde izquierdo no es
        // una sangría que corregir) y no cuenta en comparados_parrafo.
        // De 3 párrafos del modelo solo el normal se compara.
        let doc = doc_con(vec![
            parrafo("Texto normal del cuerpo."),
            parrafo_alineado("Titulo centrado del capitulo.", true, false),
            parrafo_alineado("Autor alineado a la derecha.", false, true),
        ]);
        let geo = GeometriaWord {
            anclas: vec![],
            inlines: vec![],
            parrafos: vec![
                ParrafoWord {
                    texto: "Texto normal del cuerpo.".to_string(),
                    ..Default::default()
                },
                ParrafoWord {
                    texto: "Titulo centrado del capitulo.".to_string(),
                    centrado: true,
                    ..Default::default()
                },
                ParrafoWord {
                    texto: "Autor alineado a la derecha.".to_string(),
                    alineacion_derecha: true,
                    ..Default::default()
                },
            ],
            tablas: vec![],
            flujo: vec![],
            tiene_columnas: false,
        };
        let sec = secuencias_modelo(&doc);
        assert_eq!(sec.parrafos.len(), 3);
        let lineas = vec![linea("Texto normal del cuerpo.", 72.0, 700.0, 12.0)];
        let indice = indice_lineas(&lineas);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_parrafos(
            &doc,
            &geo,
            &sec,
            &lineas,
            &indice,
            &mut resumen,
            &Config::default(),
        );
        assert_eq!(resumen.comparados_parrafo, 1);
        assert!(ajustes.is_empty());
        assert_eq!(resumen.sin_correspondencia, 0);
    }

    // ---- v0.74 R64/R65/R66: VERA semántica ----

    fn celda_semantica(texto: &str, x: f32, y: f32) -> crate::documento_logico::Celda {
        crate::documento_logico::Celda {
            lineas: if texto.is_empty() {
                vec![]
            } else {
                vec![vec![corrida(texto)]]
            },
            grid_span: 1,
            v_merge: crate::documento_logico::VMerge::Ninguno,
            sombreado: None,
            centrado: true,
            alineacion: crate::documento_logico::AlineacionCelda::Izquierda,
            lineas_x: if texto.is_empty() { vec![] } else { vec![(x, x + 20.0)] },
            lineas_y: if texto.is_empty() { vec![] } else { vec![y] },
            fin_x: x + 20.0,
            sin_bordes: false,
            es_pie: false,
            sangria_izquierda_pt: 0.0,
        }
    }

    fn forma_semantica(x: f32, y: f32, con_nombre: bool) -> Bloque {
        Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: x,
            y_pt: y,
            ancho_pt: 100.0,
            alto_pt: 30.0,
            grosor_pt: 1.0,
            color_trazo: (0, 0, 0),
            color_relleno: None,
            con_trazo: true,
            anclado: true,
            detras: false,
            ancla_parrafo: false,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: if con_nombre {
                vec![ParrafoTexto {
                    corridas: vec![corrida("Nombre")],
                    estilo: Estilo::Normal,
                    lista: None,
                    centrado: true,
                }]
            } else {
                vec![]
            },
            de_racimo: false,
        punteado: None,
        }
    }

    fn geo_vacia() -> GeometriaWord {
        GeometriaWord {
            anclas: vec![],
            inlines: vec![],
            parrafos: vec![],
            tablas: vec![],
            tiene_columnas: false,
            flujo: vec![],
        }
    }

    #[test]
    fn semantica_rejilla_diagrama_se_disuelve() {
        // Rejilla 3x3 casi vacía con dos flechas y formas con
        // nombre cerca: no es tabla, se reinterpreta.
        let mut bloques: Vec<Bloque> = (0..3)
            .map(|i| forma_semantica(72.0 + i as f32 * 120.0, 100.0, true))
            .collect();
        bloques.push(Bloque::Tabla {
            anchos_pt: vec![100.0, 100.0, 100.0],
            encabezado: None,
            filas: vec![
                vec![
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("↓", 200.0, 160.0),
                    celda_semantica("", 0.0, 0.0),
                ],
                vec![
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("", 0.0, 0.0),
                ],
                vec![
                    celda_semantica("→", 100.0, 220.0),
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("", 0.0, 0.0),
                ],
            ],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![(160.0, 1, 11.0), (190.0, 1, 11.0), (220.0, 1, 11.0)],
            relleno_vertical_pt: 0.0,
            x_pt: Some(72.0),
            sangria_pt: 0.0,
        });
        let mut doc = doc_con(bloques);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[], &mut resumen);
        assert_eq!(resumen.desviaciones_semanticas, 1);
        assert_eq!(resumen.abstenciones_semanticas, 0);
        assert_eq!(ajustes.len(), 1);
        aplicar_ajustes(&mut doc, ajustes, &mut resumen);
        assert_eq!(resumen.reinterpretaciones, 1);
        assert!(!doc.bloques.iter().any(|b| matches!(b, Bloque::Tabla { .. })));
        assert_eq!(
            doc.bloques
                .iter()
                .filter(|b| matches!(b, Bloque::CuadroTexto { .. }))
                .count(),
            2
        );
        assert!(doc
            .bloques
            .iter()
            .any(|b| matches!(b, Bloque::Espaciador { alto_pt } if *alto_pt > 30.0)));
    }

    #[test]
    fn semantica_tabla_datos_no_se_toca() {
        // Tabla densa de datos, aunque haya diagrama cerca: no es
        // desviación semántica.
        let mut bloques: Vec<Bloque> = (0..3)
            .map(|i| forma_semantica(72.0 + i as f32 * 120.0, 100.0, true))
            .collect();
        bloques.push(Bloque::Tabla {
            anchos_pt: vec![100.0, 100.0, 100.0],
            encabezado: None,
            filas: vec![
                vec![
                    celda_semantica("Dato uno", 72.0, 160.0),
                    celda_semantica("Dato dos", 172.0, 160.0),
                    celda_semantica("Dato tres", 272.0, 160.0),
                ],
                vec![
                    celda_semantica("Dato cuatro", 72.0, 190.0),
                    celda_semantica("Dato cinco", 172.0, 190.0),
                    celda_semantica("Dato seis", 272.0, 190.0),
                ],
            ],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: Some(72.0),
            sangria_pt: 0.0,
        });
        let doc = doc_con(bloques);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[], &mut resumen);
        assert!(ajustes.is_empty());
        assert_eq!(resumen.desviaciones_semanticas, 0);
    }

    #[test]
    fn semantica_rejilla_sin_diagrama_se_abstiene() {
        // Rejilla dispersa sin formas con nombre cerca: desviación
        // declarada, abstención, sin corrección.
        let doc = doc_con(vec![Bloque::Tabla {
            anchos_pt: vec![100.0, 100.0, 100.0],
            encabezado: None,
            filas: vec![
                vec![
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("↓", 200.0, 160.0),
                    celda_semantica("", 0.0, 0.0),
                ],
                vec![
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("", 0.0, 0.0),
                    celda_semantica("", 0.0, 0.0),
                ],
            ],
            con_bordes: true,
            bordes_medidos: None,
            titulo: None,
            medidas_fila: vec![],
            relleno_vertical_pt: 0.0,
            x_pt: Some(72.0),
            sangria_pt: 0.0,
        }]);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[], &mut resumen);
        assert!(ajustes.is_empty());
        assert_eq!(resumen.desviaciones_semanticas, 1);
        assert_eq!(resumen.abstenciones_semanticas, 1);
    }

    #[test]
    fn semantica_texto_suelto_entra_en_su_forma() {
        // Párrafo corto cuyo renglón cae dentro de una forma
        // cerrada sin texto: es el texto de la forma.
        let mut doc = doc_con(vec![
            forma_semantica(100.0, 200.0, false),
            parrafo("Etiqueta suelta"),
        ]);
        let mut l = linea("Etiqueta suelta", 120.0, 220.0, 11.0);
        l.x1 = 180.0;
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[l], &mut resumen);
        assert_eq!(ajustes.len(), 1);
        aplicar_ajustes(&mut doc, ajustes, &mut resumen);
        assert_eq!(resumen.reinterpretaciones, 1);
        match &doc.bloques[0] {
            Bloque::Forma { texto_dentro, .. } => assert_eq!(texto_dentro.len(), 1),
            otro => panic!("se esperaba Forma, llegó {:?}", otro),
        }
        assert!(matches!(doc.bloques[1], Bloque::Espaciador { .. }));
    }

    #[test]
    fn semantica_desempate_forma_superior() {
        // Dos cajas parecidas contienen el centro: dueña la
        // superior (pintada después, mayor índice).
        let mut doc = doc_con(vec![
            forma_semantica(100.0, 200.0, false),
            forma_semantica(105.0, 202.0, false),
            parrafo("Nombre disputado"),
        ]);
        let mut l = linea("Nombre disputado", 120.0, 220.0, 11.0);
        l.x1 = 180.0;
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[l], &mut resumen);
        assert_eq!(ajustes.len(), 1);
        match &ajustes[0] {
            Ajuste::TextoEnForma { idx_forma, .. } => assert_eq!(*idx_forma, 1),
            otro => panic!("se esperaba TextoEnForma, llegó {:?}", otro),
        }
        aplicar_ajustes(&mut doc, ajustes, &mut resumen);
        match &doc.bloques[1] {
            Bloque::Forma { texto_dentro, .. } => assert_eq!(texto_dentro.len(), 1),
            otro => panic!("se esperaba Forma, llegó {:?}", otro),
        }
    }

    #[test]
    fn semantica_fila_nombres_se_reparte_en_sus_formas() {
        // (v0.75, R70) Fila de tres nombres en un solo párrafo de
        // flujo, cada fragmento dentro de su forma vacía: cada
        // nombre entra en su forma y el párrafo queda espaciador.
        let mut doc = doc_con(vec![
            forma_semantica(72.0, 200.0, false),
            forma_semantica(192.0, 200.0, false),
            forma_semantica(312.0, 200.0, false),
            parrafo("Ana Bruno Carla"),
        ]);
        let mut l = linea("Ana Bruno Carla", 100.0, 220.0, 11.0);
        l.x1 = 380.0;
        l.fragmentos = vec![
            ("Ana".to_string(), 100.0, 140.0, 11.0),
            ("Bruno".to_string(), 220.0, 270.0, 11.0),
            ("Carla".to_string(), 340.0, 385.0, 11.0),
        ];
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[l], &mut resumen);
        assert_eq!(ajustes.len(), 1);
        assert!(matches!(ajustes[0], Ajuste::FilaEnFormas { .. }));
        aplicar_ajustes(&mut doc, ajustes, &mut resumen);
        assert_eq!(resumen.reinterpretaciones, 1);
        for (i, nombre) in ["Ana", "Bruno", "Carla"].iter().enumerate() {
            match &doc.bloques[i] {
                Bloque::Forma { texto_dentro, .. } => {
                    assert_eq!(texto_dentro.len(), 1);
                    assert_eq!(texto_dentro[0].corridas[0].texto, *nombre);
                }
                otro => panic!("se esperaba Forma, llegó {:?}", otro),
            }
        }
        assert!(matches!(doc.bloques[3], Bloque::Espaciador { .. }));
    }

    #[test]
    fn semantica_fila_incompleta_no_se_reparte() {
        // (v0.75, R70) Si un nombre de la fila no cae en ninguna
        // forma vacía, abstención total: no se reparte a medias.
        let doc = doc_con(vec![
            forma_semantica(72.0, 200.0, false),
            forma_semantica(192.0, 200.0, false),
            parrafo("Ana Bruno Carla"),
        ]);
        let mut l = linea("Ana Bruno Carla", 100.0, 220.0, 11.0);
        l.x1 = 500.0;
        l.fragmentos = vec![
            ("Ana".to_string(), 100.0, 140.0, 11.0),
            ("Bruno".to_string(), 220.0, 270.0, 11.0),
            ("Carla".to_string(), 460.0, 505.0, 11.0),
        ];
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_semantica(&doc, &geo_vacia(), &[l], &mut resumen);
        assert!(ajustes.is_empty());
    }

    #[test]
    fn aplicar_ajustes_mueve_modelo() {
        let mut doc = doc_con(vec![
            parrafo("Cita con sangria."),
            Bloque::Tabla {
                anchos_pt: vec![200.0, 200.0],
                encabezado: None,
                filas: vec![],
                con_bordes: true,
                bordes_medidos: None,
                titulo: None,
                medidas_fila: vec![],
                relleno_vertical_pt: 0.0,
                x_pt: Some(108.0),
                sangria_pt: 0.0,
            },
        ]);
        let mut resumen = ResumenComparador::default();
        aplicar_ajustes(
            &mut doc,
            vec![
                Ajuste::SangriaParrafo {
                    idx: 0,
                    izq: Some(Some(36.0)),
                    der: None,
                    delta_pt: 36.0,
                },
                Ajuste::SangriaTabla {
                    idx: 1,
                    sangria: 24.0,
                    delta_pt: 24.0,
                },
            ],
            &mut resumen,
        );
        match &doc.bloques[0] {
            Bloque::Parrafo {
                sangria_izquierda_pt,
                ..
            } => assert_eq!(*sangria_izquierda_pt, Some(36.0)),
            _ => panic!("el bloque 0 ya no es un párrafo"),
        }
        match &doc.bloques[1] {
            Bloque::Tabla { sangria_pt, .. } => assert_eq!(*sangria_pt, 24.0),
            _ => panic!("el bloque 1 ya no es una tabla"),
        }
        assert_eq!(resumen.ajustados_parrafo, 1);
        assert_eq!(resumen.ajustados_tabla, 1);
        assert_eq!(resumen.desplazamiento_medio_pt(), 30.0);
    }

    /// Un PDF mínimo en bytes (xref calculado): una página, fuente
    /// Helvetica, dos líneas — una al margen (x=72) y otra con
    /// sangría de 36 pt (x=108), separadas 100 pt en y para que sean
    /// dos párrafos distintos.
    fn pdf_sintetico() -> Vec<u8> {
        let contenido = b"BT /F1 12 Tf 72 700 Td (Texto normal del cuerpo para fijar el margen.) Tj ET\nBT /F1 12 Tf 108 600 Td (Cita con sangria de treinta y seis puntos.) Tj ET\n";
        let mut pdf: Vec<u8> = Vec::new();
        let mut offsets: Vec<usize> = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let objetos: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_vec(),
        ];
        for (i, obj) in objetos.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(obj);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(b"5 0 obj\n<< /Length ");
        pdf.extend_from_slice(contenido.len().to_string().as_bytes());
        pdf.extend_from_slice(b" >>\nstream\n");
        pdf.extend_from_slice(contenido);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for off in &offsets {
            pdf.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        pdf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
        pdf.extend_from_slice(xref.to_string().as_bytes());
        pdf.extend_from_slice(b"\n%%EOF\n");
        pdf
    }

    /// Lee word/document.xml de un .docx en memoria.
    fn leer_document_xml(docx: &[u8]) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(docx)).unwrap();
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        xml
    }

    /// Todos los valores de `w:ind w:left="N"` (twips) del XML.
    fn ind_izq_twips(xml: &str) -> Vec<f32> {
        let mut valores = Vec::new();
        let mut resto = xml;
        while let Some(i) = resto.find("w:ind w:left=\"") {
            resto = &resto[i + 14..];
            if let Some(fin) = resto.find('"') {
                if let Ok(v) = resto[..fin].parse::<f32>() {
                    valores.push(v);
                }
                resto = &resto[fin..];
            } else {
                break;
            }
        }
        valores
    }

    #[test]
    fn vera_e2e_sintetico() {
        let pdf = pdf_sintetico();
        let (docx, reporte) = crate::pdf_a_word::convertir_pdf_a_word(&pdf)
            .expect("la conversión sintética no debe fallar");
        // El comparador ajustó al menos la sangría de la cita.
        assert!(
            reporte.comparador_ajustados >= 1,
            "se esperaba al menos 1 ajuste; resumen: {}",
            reporte.comparador_resumen
        );
        // El .docx final lleva la sangría de la cita: 36 pt = 720
        // twips, con tolerancia por el margen medido (30–42 pt).
        let xml = leer_document_xml(&docx);
        let inds = ind_izq_twips(&xml);
        assert!(
            inds.iter().any(|v| (600.0..=840.0).contains(v)),
            "se esperaba un w:ind w:left entre 600 y 840 twips; vistos: {:?}",
            inds
        );
    }

    /// Sonda F9 del Cosmos (v0.45, WE): cuánto texto del lomo hay,
    /// cuánto se descarta por duplicado y cuánto se conserva y emite.
    /// El lomo de la portada trae el título y los coordinadores en
    /// vertical, duplicados en la portada horizontal; solo se descarta
    /// el fragmento cuyas palabras distintivas están todas en algún
    /// panel (v0.43, punto 6). Lo conservado se horizontaliza al final
    /// de la portada como párrafos normales: emitirlo no descuadra las
    /// secuencias (ver secuencias_borrador_modelo_cuadran_cosmos).
    #[test]
    fn lomo_cosmos_duplicados_descartados_y_resto_emitido() {
        let Some(ruta) = crate::ruta_cosmos_prueba() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let bytes = std::fs::read(&ruta).unwrap();
        let config = Config::default();
        let pdf = crate::pdf_entrada::leer_pdf_con_contrasena(&bytes, None, &config).unwrap();
        let pagina = &pdf.paginas[0];
        let imp = crate::reconstruccion_paginas::detectar_imposicion(pagina)
            .expect("la portada del Cosmos es una imposición");
        let (tx0, tx1) = imp.tira;
        let en_lomo: Vec<&crate::pdf_entrada::Fragmento> = pagina
            .fragmentos
            .iter()
            .filter(|f| {
                !f.texto.trim().is_empty() && f.angulo.abs() > 1.0 && f.x >= tx0 - 2.0 && f.x <= tx1 + 2.0
            })
            .collect();
        let (_izq, der, descartados) =
            crate::reconstruccion_paginas::partir_imposicion(pagina, &imp);
        eprintln!(
            "lomo cosmos: {} fragmentos girados en la tira, {} descartados por duplicados, {} conservados en la portada",
            en_lomo.len(),
            descartados,
            en_lomo.len() - descartados
        );
        for f in &en_lomo {
            eprintln!("  lomo: {:?} (ángulo {:.0})", f.texto, f.angulo);
        }
        // Lo conservado llega al panel derecho como fragmentos
        // girados, que reconstruir_rotados horizontaliza.
        let conservados_der = der
            .fragmentos
            .iter()
            .filter(|f| f.angulo.abs() > 1.0)
            .count();
        eprintln!(
            "lomo cosmos: {} fragmentos girados en el panel derecho",
            conservados_der
        );
        assert_eq!(descartados, en_lomo.len() - conservados_der);
        assert!(
            conservados_der > 0,
            "se esperaba texto del lomo conservado y emitido en la portada"
        );
    }

    /// Regresión del desync VERA del Cosmos (v0.43: «el borrador trae
    /// 1495 y el modelo 1496» y los párrafos no se comparaban): el
    /// borrador y el modelo deben traer las mismas secuencias de
    /// párrafos, anclas, inlines y tablas, o VERA no ajusta esa clase
    /// en la pasada. La causa raíz era el texto del lomo (F9)
    /// conservado por error: un fragmento girado del lomo que no
    /// estaba duplicado en la portada se conservaba y su párrafo
    /// quedaba en el modelo sin su correspondencia en el borrador
    /// (la comprobación de duplicación de v0.43, punto 6, lo corrige
    /// exigiendo que TODAS sus palabras distintivas aparezcan en el
    /// texto horizontal de algún panel). El test reconstruye el Cosmos
    /// fiel, relee el borrador y compara las cuatro secuencias; si
    /// alguna descuadra, imprime la primera divergencia para
    /// diagnosticarla.
    #[test]
    fn secuencias_borrador_modelo_cuadran_cosmos() {
        let Some(ruta) = crate::ruta_cosmos_prueba() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let bytes = std::fs::read(&ruta).unwrap();
        let config = Config::default();
        let pdf = crate::pdf_entrada::leer_pdf_con_contrasena(&bytes, None, &config).unwrap();
        let (doc, _rep) = crate::reconstruccion::reconstruir(
            &pdf.paginas,
            &pdf.destinos_paginas,
            &pdf.etiquetas_pagina,
            &pdf.indice_marcadores,
            &config,
        );
        let borrador = crate::docx_salida::escribir_docx(&doc).unwrap();
        let geo = leer_geometria_docx(&borrador).unwrap();
        let sec = secuencias_modelo(&doc);
        eprintln!(
            "secuencias cosmos: párrafos borrador={} modelo={}, anclas {} / {}, inlines {} / {}, tablas {} / {}",
            geo.parrafos.len(),
            sec.parrafos.len(),
            geo.anclas.len(),
            sec.anclas.len(),
            geo.inlines.len(),
            sec.inlines.len(),
            geo.tablas.len(),
            sec.tablas.len()
        );
        // Primera divergencia de párrafos (por texto), si la hay.
        let textos_modelo: Vec<String> = sec
            .parrafos
            .iter()
            .map(|(idx, _)| match &doc.bloques[*idx] {
                Bloque::Parrafo { corridas, .. } => {
                    corridas.iter().map(|c| c.texto.as_str()).collect()
                }
                _ => String::new(),
            })
            .collect();
        let n = geo.parrafos.len().min(textos_modelo.len());
        for i in 0..n {
            if geo.parrafos[i].texto != textos_modelo[i] {
                eprintln!(
                    "primera divergencia de párrafo en {}: borrador {:?} vs modelo {:?}",
                    i,
                    geo.parrafos[i].texto.chars().take(80).collect::<String>(),
                    textos_modelo[i].chars().take(80).collect::<String>()
                );
                break;
            }
        }
        if geo.parrafos.len() != textos_modelo.len() {
            if textos_modelo.len() > geo.parrafos.len() {
                eprintln!(
                    "párrafo extra en el MODELO cerca del índice {}: {:?}",
                    n,
                    textos_modelo
                        .get(n)
                        .map(|t| t.chars().take(120).collect::<String>())
                );
                eprintln!(
                    "anterior del modelo (índice {}): {:?}",
                    n.saturating_sub(1),
                    textos_modelo
                        .get(n.saturating_sub(1))
                        .map(|t| t.chars().take(120).collect::<String>())
                );
            } else {
                eprintln!(
                    "párrafo extra en el BORRADOR cerca del índice {}: {:?}",
                    n,
                    geo.parrafos
                        .get(n)
                        .map(|p| p.texto.chars().take(120).collect::<String>())
                );
                eprintln!(
                    "anterior del borrador (índice {}): {:?}",
                    n.saturating_sub(1),
                    geo.parrafos
                        .get(n.saturating_sub(1))
                        .map(|p| p.texto.chars().take(120).collect::<String>())
                );
            }
        }
        assert_eq!(
            geo.parrafos.len(),
            sec.parrafos.len(),
            "los párrafos del borrador y del modelo no cuadran"
        );
        assert_eq!(
            geo.anclas.len(),
            sec.anclas.len(),
            "las anclas del borrador y del modelo no cuadran"
        );
        assert_eq!(
            geo.inlines.len(),
            sec.inlines.len(),
            "las imágenes en línea del borrador y del modelo no cuadran"
        );
        assert_eq!(
            geo.tablas.len(),
            sec.tablas.len(),
            "las tablas del borrador y del modelo no cuadran"
        );
    }

    fn flujo(
        texto: &str,
        antes: f32,
        despues: f32,
        kind: KindFlujo,
        posicion: usize,
    ) -> ParrafoFlujo {
        ParrafoFlujo {
            texto: texto.to_string(),
            estilo: None,
            antes_pt: antes,
            despues_pt: despues,
            ancho_imagen_pt: 0.0,
            alto_imagen_pt: 0.0,
            clase_imagen: "?",
            altura_linea_pt: 1.2,
            kind,
            posicion,
        }
    }

    fn flujo_imagen(ancho: f32, alto: f32, antes: f32, despues: f32, posicion: usize) -> ParrafoFlujo {
        let mut f = flujo("", antes, despues, KindFlujo::Imagen, posicion);
        f.ancho_imagen_pt = ancho;
        f.alto_imagen_pt = alto;
        f.clase_imagen = "imagen";
        f
    }

    fn medir_huecos_geo(
        flujo: Vec<ParrafoFlujo>,
        tablas: Vec<TablaWord>,
        lineas: &[LineaPdf],
        candidatos: &[CandidatoPdf],
    ) -> ResumenComparador {
        let geo = GeometriaWord {
            flujo,
            tablas,
            ..Default::default()
        };
        let indice = indice_lineas(lineas);
        let mut resumen = ResumenComparador::default();
        let _ = medir_huecos(&doc_con(vec![]), &geo, lineas, &indice, candidatos, &mut resumen, &Config::default());
        resumen
    }

    #[test]
    fn leer_geometria_docx_flujo() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>
<w:p><w:pPr><w:spacing w:before="120" w:after="240"/></w:pPr><w:r><w:t>Texto con espaciado declarado.</w:t></w:r></w:p>
<w:p><w:pPr><w:spacing w:before="180"/></w:pPr><w:r><w:drawing><wp:inline><wp:extent cx="2286000" cy="1524000"/><wp:docPr id="1" name="Imagen 1"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
<w:p><w:pPr><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve"> </w:t></w:r></w:p>
<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>celda</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body>
</w:document>"#;
        let geo = leer_geometria_docx(&docx_minimo(xml)).unwrap();
        assert_eq!(geo.flujo.len(), 3, "flujo: {:?}", geo.flujo);
        assert_eq!(geo.flujo[0].kind, KindFlujo::Texto);
        assert!((geo.flujo[0].antes_pt - 6.0).abs() < 0.01, "antes texto");
        assert!((geo.flujo[0].despues_pt - 12.0).abs() < 0.01, "después texto");
        assert_eq!(geo.flujo[0].posicion, 0);
        assert_eq!(geo.flujo[1].kind, KindFlujo::Imagen);
        assert!((geo.flujo[1].antes_pt - 9.0).abs() < 0.01, "antes imagen");
        assert!((geo.flujo[1].despues_pt - 6.0).abs() < 0.01, "después imagen (estilo)");
        assert!((geo.flujo[1].ancho_imagen_pt - 180.0).abs() < 0.01, "ancho imagen");
        assert!((geo.flujo[1].alto_imagen_pt - 120.0).abs() < 0.01, "alto imagen");
        assert_eq!(geo.flujo[1].clase_imagen, "imagen");
        assert_eq!(geo.flujo[1].posicion, 1);
        assert_eq!(geo.flujo[2].kind, KindFlujo::Espaciador);
        assert!((geo.flujo[2].despues_pt - 6.0).abs() < 0.01, "después espaciador (estilo)");
        assert!((geo.flujo[2].altura_linea_pt - 1.2).abs() < 0.01, "línea espaciador");
        assert_eq!(geo.flujo[2].posicion, 2);
        assert_eq!(geo.tablas.len(), 1);
        assert_eq!(geo.tablas[0].posicion, 3);
    }

    #[test]
    fn huecos_demo_sin_desviacion() {
        // El caso del diagrama del demo: frase (después 0) →
        // imagen (antes 9) → pie (antes 8). Huecos PDF 8.2 y 8.0.
        let lineas = vec![
            linea("El diagrama muestra el recorrido completo", 72.0, 565.5, 11.0),
            linea("Figura 1. Recorrido de un documento por el motor", 72.0, 724.5, 9.0),
        ];
        let candidatos = vec![candidato(100.0, 575.9, 200.0, 133.4, KindPdf::Imagen)];
        let f = vec![
            flujo("El diagrama muestra el recorrido completo", 0.0, 0.0, KindFlujo::Texto, 0),
            flujo_imagen(200.0, 133.4, 9.0, 0.0, 1),
            flujo("Figura 1. Recorrido de un documento por el motor", 8.0, 0.0, KindFlujo::Texto, 2),
        ];
        let r = medir_huecos_geo(f, vec![], &lineas, &candidatos);
        assert_eq!(r.comparados_hueco, 2, "pares medidos");
        assert_eq!(r.desviaciones_hueco, 0, "sin desviaciones: {:?}", r.huecos);
    }

    #[test]
    fn huecos_demo_con_desviacion() {
        // El mismo caso con el error de v0.57: frase con después
        // 30 → total 39 pt frente a 8.2 reales.
        let lineas = vec![
            linea("El diagrama muestra el recorrido completo", 72.0, 565.5, 11.0),
            linea("Figura 1. Recorrido de un documento por el motor", 72.0, 724.5, 9.0),
        ];
        let candidatos = vec![candidato(100.0, 575.9, 200.0, 133.4, KindPdf::Imagen)];
        let f = vec![
            flujo("El diagrama muestra el recorrido completo", 0.0, 30.0, KindFlujo::Texto, 0),
            flujo_imagen(200.0, 133.4, 9.0, 0.0, 1),
            flujo("Figura 1. Recorrido de un documento por el motor", 8.0, 0.0, KindFlujo::Texto, 2),
        ];
        let r = medir_huecos_geo(f, vec![], &lineas, &candidatos);
        assert_eq!(r.comparados_hueco, 2, "pares medidos");
        assert_eq!(r.desviaciones_hueco, 1, "una desviación: {:?}", r.huecos);
        assert!((r.huecos[0].hueco_docx_pt - 39.0).abs() < 0.01, "docx 39");
        assert!((r.huecos[0].hueco_pdf_pt - 8.2).abs() < 0.01, "pdf 8.2");
        assert_eq!(r.huecos[0].pagina_pdf, 1);
    }

    #[test]
    fn huecos_reacomodo_antes_unico_y_ambiguo() {
        // (v0.64, R39) Hueco DOCX 6 pt vs PDF 49 pt: el motor
        // mueve el antes del párrafo siguiente +12 pt (tope de
        // ronda) si su texto es único en el modelo; si el texto
        // se repite (ambiguo), no toca nada.
        let lineas = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 560.0, 11.0),
        ];
        let indice = indice_lineas(&lineas);
        let geo = GeometriaWord {
            flujo: vec![
                flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
                flujo("Segunda frase del documento de prueba", 6.0, 0.0, KindFlujo::Texto, 1),
            ],
            ..Default::default()
        };
        let doc = doc_con(vec![
            parrafo("Primera frase del documento de prueba"),
            parrafo("Segunda frase del documento de prueba"),
        ]);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_huecos(&doc, &geo, &lineas, &indice, &[], &mut resumen, &Config::default());
        assert_eq!(resumen.desviaciones_hueco, 1);
        assert_eq!(ajustes.len(), 1, "un reacomodo: {:?}", ajustes);
        match &ajustes[0] {
            Ajuste::Hueco { idx, antes_pt, delta_pt } => {
                assert_eq!(*idx, 1);
                assert!((*antes_pt - 18.0).abs() < 0.01, "antes objetivo 18: {}", antes_pt);
                assert!((*delta_pt - 12.0).abs() < 0.01, "delta acotado a 12");
            }
            otro => panic!("ajuste inesperado: {:?}", otro),
        }
        // Ambiguo: el mismo texto dos veces en el modelo.
        let doc_amb = doc_con(vec![
            parrafo("Primera frase del documento de prueba"),
            parrafo("Segunda frase del documento de prueba"),
            parrafo("Segunda frase del documento de prueba"),
        ]);
        let mut resumen2 = ResumenComparador::default();
        let ajustes2 = medir_huecos(&doc_amb, &geo, &lineas, &indice, &[], &mut resumen2, &Config::default());
        assert!(ajustes2.is_empty(), "ambiguo no se toca: {:?}", ajustes2);
    }

    #[test]
    fn huecos_espaciador_se_pliega() {
        // Espaciador entre dos párrafos: su altura (antes + línea
        // + después = 0 + 1.2 + 6) se suma al hueco DOCX.
        let lineas = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 524.2, 11.0),
        ];
        let mut esp = flujo("", 0.0, 6.0, KindFlujo::Espaciador, 1);
        esp.altura_linea_pt = 1.2;
        let f = vec![
            flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
            esp,
            flujo("Segunda frase del documento de prueba", 6.0, 0.0, KindFlujo::Texto, 2),
        ];
        let r = medir_huecos_geo(f, vec![], &lineas, &[]);
        assert_eq!(r.comparados_hueco, 1, "par medido");
        assert_eq!(r.desviaciones_hueco, 0, "sin desviaciones: {:?}", r.huecos);
    }

    #[test]
    fn r50_hueco_exceso_en_espaciador_unico() {
        // (v0.68, R50) Hueco DOCX 60,5 pt (espaciador intermedio)
        // vs PDF 30 pt, con el antes del siguiente ya en el suelo:
        // la palanca del antes no puede absorber el exceso y se
        // reduce el espaciador en el tope de ronda (12 pt).
        let lineas = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 532.2, 11.0),
        ];
        let indice = indice_lineas(&lineas);
        let mut esp = flujo("", 0.0, 0.0, KindFlujo::Espaciador, 1);
        esp.altura_linea_pt = 60.5;
        let geo = GeometriaWord {
            flujo: vec![
                flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
                esp,
                flujo("Segunda frase del documento de prueba", 0.05, 0.0, KindFlujo::Texto, 2),
            ],
            ..Default::default()
        };
        let doc = doc_con(vec![
            parrafo("Primera frase del documento de prueba"),
            Bloque::Espaciador { alto_pt: 60.5 },
            parrafo("Segunda frase del documento de prueba"),
        ]);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_huecos(&doc, &geo, &lineas, &indice, &[], &mut resumen, &Config::default());
        assert_eq!(resumen.desviaciones_hueco, 1);
        assert_eq!(ajustes.len(), 1, "un ajuste: {:?}", ajustes);
        match &ajustes[0] {
            Ajuste::HuecoEspaciador { idx, alto_pt, delta_pt } => {
                assert_eq!(*idx, 1);
                assert!((*alto_pt - 48.5).abs() < 0.01, "alto objetivo 48.5: {}", alto_pt);
                assert!((*delta_pt - 12.0).abs() < 0.01, "delta acotado a 12");
            }
            otro => panic!("ajuste inesperado: {:?}", otro),
        }
    }

    #[test]
    fn r53_hueco_exceso_varios_espaciadores_y_deficit() {
        // (v0.69, R53) Exceso con DOS espaciadores intermedios: el
        // tope de ronda (12 pt) se reparte en proporción a la
        // altura sobre el suelo (39:19 → ~8,1 y ~3,9 pt).
        let lineas = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 532.2, 11.0),
        ];
        let indice = indice_lineas(&lineas);
        let mut esp1 = flujo("", 0.0, 0.0, KindFlujo::Espaciador, 1);
        esp1.altura_linea_pt = 40.0;
        let mut esp2 = flujo("", 0.0, 0.0, KindFlujo::Espaciador, 2);
        esp2.altura_linea_pt = 20.0;
        let geo = GeometriaWord {
            flujo: vec![
                flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
                esp1,
                esp2,
                flujo("Segunda frase del documento de prueba", 0.05, 0.0, KindFlujo::Texto, 3),
            ],
            ..Default::default()
        };
        let doc = doc_con(vec![
            parrafo("Primera frase del documento de prueba"),
            Bloque::Espaciador { alto_pt: 40.0 },
            Bloque::Espaciador { alto_pt: 20.0 },
            parrafo("Segunda frase del documento de prueba"),
        ]);
        let mut resumen = ResumenComparador::default();
        let ajustes = medir_huecos(&doc, &geo, &lineas, &indice, &[], &mut resumen, &Config::default());
        let deltas: Vec<f32> = ajustes
            .iter()
            .filter_map(|a| match a {
                Ajuste::HuecoEspaciador { delta_pt, .. } => Some(*delta_pt),
                _ => None,
            })
            .collect();
        assert_eq!(deltas.len(), 2, "dos espaciadores ajustados: {:?}", ajustes);
        assert!((deltas.iter().sum::<f32>() - 12.0).abs() < 0.01, "total = tope: {:?}", deltas);
        assert!(deltas[0] > deltas[1], "reparto proporcional: {:?}", deltas);

        // Déficit: el hueco DOCX es mucho menor que el del PDF y
        // la palanca del antes ya llegó a su tope: el espaciador
        // intermedio crece en el tope de ronda.
        let lineas2 = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 600.0, 11.0),
        ];
        let indice2 = indice_lineas(&lineas2);
        let mut esp = flujo("", 0.0, 0.0, KindFlujo::Espaciador, 1);
        esp.altura_linea_pt = 5.0;
        let geo2 = GeometriaWord {
            flujo: vec![
                flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
                esp,
                flujo("Segunda frase del documento de prueba", 6.0, 0.0, KindFlujo::Texto, 2),
            ],
            ..Default::default()
        };
        let doc2 = doc_con(vec![
            parrafo("Primera frase del documento de prueba"),
            Bloque::Espaciador { alto_pt: 5.0 },
            parrafo("Segunda frase del documento de prueba"),
        ]);
        let mut resumen2 = ResumenComparador::default();
        let ajustes2 = medir_huecos(&doc2, &geo2, &lineas2, &indice2, &[], &mut resumen2, &Config::default());
        let crece = ajustes2.iter().any(|a| matches!(
            a,
            Ajuste::HuecoEspaciador { idx: 1, alto_pt, delta_pt }
                if (*alto_pt - 17.0).abs() < 0.01 && (*delta_pt - 12.0).abs() < 0.01
        ));
        assert!(crece, "el espaciador crece 5→17: {:?}", ajustes2);
    }

    #[test]
    fn huecos_tabla_entre_medias_se_salta() {
        let lineas = vec![
            linea("Primera frase del documento de prueba", 72.0, 500.0, 11.0),
            linea("Segunda frase del documento de prueba", 72.0, 524.2, 11.0),
        ];
        let f = vec![
            flujo("Primera frase del documento de prueba", 0.0, 0.0, KindFlujo::Texto, 0),
            flujo("Segunda frase del documento de prueba", 6.0, 0.0, KindFlujo::Texto, 2),
        ];
        let tablas = vec![TablaWord {
            posicion: 1,
            ..Default::default()
        }];
        let r = medir_huecos_geo(f, tablas, &lineas, &[]);
        assert_eq!(r.comparados_hueco, 0, "el par con tabla no se mide");
        assert_eq!(r.desviaciones_hueco, 0);
    }

    // (v0.61, R22) Contención: helpers y casos.
    fn parrafo_word(texto: &str) -> ParrafoWord {
        ParrafoWord {
            texto: texto.to_string(),
            ..Default::default()
        }
    }

    fn ancla_forma(detras: bool, texto: &str) -> AnclaWord {
        AnclaWord {
            x_pt: 100.0,
            y_pt: 100.0,
            ancho_pt: 200.0,
            alto_pt: 30.0,
            nombre: "Forma 1".to_string(),
            detras,
            color_relleno: Some((31, 78, 121)),
            relleno_solido: true,
            altura_relativa: 0,
            texto: texto.to_string(),
            relativo_pagina: true,
        }
    }

    fn panel_con_texto() -> (Vec<LineaPdf>, Vec<CandidatoPdf>) {
        let lineas = vec![linea("¡ATENCIÓN! Texto del panel", 110.0, 115.0, 12.0)];
        let cands = vec![CandidatoPdf {
            x: 100.0,
            y: 100.0,
            ancho: 200.0,
            alto: 30.0,
            color: Some((31, 78, 121)),
            kind: KindPdf::Relleno,
            pagina: 1,
        }];
        (lineas, cands)
    }

    fn medir_contencion_geo(
        geo: &GeometriaWord,
        lineas: &[LineaPdf],
        cands: &[CandidatoPdf],
    ) -> ResumenComparador {
        let mut r = ResumenComparador::default();
        medir_contencion(geo, lineas, cands, &mut r, &Config::default());
        r
    }

    #[test]
    fn r22_texto_fuera_de_su_forma_sin_ancla() {
        // (v0.61, R22) Oficio (b): panel sin forma nativa y su texto
        // como párrafo suelto — el panel quedó vacío y el texto aparte.
        let (lineas, cands) = panel_con_texto();
        let geo = GeometriaWord {
            parrafos: vec![parrafo_word("¡ATENCIÓN! Texto del panel")],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 1, "una desviación: {:?}", r.contencion);
        assert_eq!(r.contencion[0].kind, "texto fuera de su forma");
    }

    #[test]
    fn r22_fondo_delante_del_texto() {
        // (v0.61, R22) Forma nativa en la posición del panel con
        // behindDoc=0 y el texto del panel suelto: lo tapa.
        let (lineas, cands) = panel_con_texto();
        let geo = GeometriaWord {
            anclas: vec![ancla_forma(false, "")],
            parrafos: vec![parrafo_word("¡ATENCIÓN! Texto del panel")],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 1, "una desviación: {:?}", r.contencion);
        assert_eq!(r.contencion[0].kind, "fondo delante del texto");
    }

    #[test]
    fn r22_fondo_duplicado() {
        // (v0.61, R22) Oficio (e): forma con relleno en la posición
        // del panel cuyo texto no está suelto ni dentro de la forma:
        // vive en una tabla — la forma duplica el fondo de fila.
        let (lineas, cands) = panel_con_texto();
        let geo = GeometriaWord {
            anclas: vec![ancla_forma(true, "")],
            tablas: vec![TablaWord::default()],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 1, "una desviación: {:?}", r.contencion);
        assert_eq!(r.contencion[0].kind, "fondo duplicado");
    }

    #[test]
    fn r22_panel_fondo_con_texto_suelto_no_es_desviacion() {
        // (v0.61, R22) Patrón R11: fondo detrás (behindDoc=1) con el
        // texto suelto encima — legítimo, no es defecto.
        let (lineas, cands) = panel_con_texto();
        let geo = GeometriaWord {
            anclas: vec![ancla_forma(true, "")],
            parrafos: vec![parrafo_word("¡ATENCIÓN! Texto del panel")],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 0, "sin desviaciones: {:?}", r.contencion);
    }

    #[test]
    fn r22_panel_con_texto_dentro_no_es_desviacion() {
        // (v0.61, R22) Patrón R14c: el texto está dentro de la forma
        // (txbxContent) — legítimo, no es defecto.
        let (lineas, cands) = panel_con_texto();
        let geo = GeometriaWord {
            anclas: vec![ancla_forma(false, "¡ATENCIÓN! Texto del panel")],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 0, "sin desviaciones: {:?}", r.contencion);
    }

    #[test]
    fn r34_etiqueta_en_cuadro_relativo_a_parrafo_no_es_desviacion() {
        // (v0.63, R34) Etiqueta de figura vectorial (R23): el texto
        // del panel vive en un cuadro anclado a su párrafo portador
        // (relativo a párrafo, no a página) y también aparece en un
        // párrafo del flujo. No está fuera de su forma.
        let (lineas, cands) = panel_con_texto();
        let mut cuadro = ancla_forma(false, "¡ATENCIÓN! Texto del panel");
        cuadro.nombre = "Cuadro de texto 3".to_string();
        cuadro.relativo_pagina = false;
        cuadro.x_pt = 12.0;
        cuadro.y_pt = 4.0;
        let geo = GeometriaWord {
            anclas: vec![cuadro],
            parrafos: vec![parrafo_word("¡ATENCIÓN! Texto del panel")],
            ..Default::default()
        };
        let r = medir_contencion_geo(&geo, &lineas, &cands);
        assert_eq!(r.desviaciones_contencion, 0, "sin desviaciones: {:?}", r.contencion);
    }

    #[test]
    fn r22_dos_columnas_perdidas() {
        // (v0.61, R22) Oficio (f): una página con texto en dos
        // bandas claras, ambas extendidas en vertical y densas
        // (texto corrido, no rótulos sueltos), y ninguna sección a
        // ≥2 columnas.
        let mut lineas: Vec<LineaPdf> = Vec::new();
        for i in 0..8 {
            lineas.push(linea("Texto de la columna izquierda", 100.0, 100.0 + i as f32 * 15.0, 10.0));
            lineas.push(linea("Texto de la columna derecha", 400.0, 100.0 + i as f32 * 15.0, 10.0));
        }
        let geo = GeometriaWord::default();
        let r = medir_contencion_geo(&geo, &lineas, &[]);
        assert_eq!(r.desviaciones_contencion, 1, "una desviación: {:?}", r.contencion);
        assert_eq!(r.contencion[0].kind, "dos columnas perdidas");
        // Con sección a 2 columnas, no hay desviación.
        let geo2 = GeometriaWord {
            tiene_columnas: true,
            ..Default::default()
        };
        let r2 = medir_contencion_geo(&geo2, &lineas, &[]);
        assert_eq!(r2.desviaciones_contencion, 0, "sin desviaciones: {:?}", r2.contencion);
    }

    #[test]
    fn r22_lector_captura_texto_de_forma_y_columnas() {
        // (v0.61, R22) El lector recoge el texto del txbxContent del
        // ancla y marca tiene_columnas con w:cols num=2.
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">
<w:body>
<w:p><w:pPr><w:sectPr><w:cols w:num="2" w:space="720"/></w:sectPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>
<w:p><w:r><w:drawing><wp:anchor behindDoc="1"><wp:positionH relativeFrom="page"><wp:posOffset>1270000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>1270000</wp:posOffset></wp:positionV><wp:extent cx="2540000" cy="381000"/><wp:docPr id="1" name="Forma 1"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>Texto dentro</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>
</w:body>
</w:document>"#;
        let geo = leer_geometria_xml(xml).expect("geometría");
        assert!(geo.tiene_columnas, "w:cols num=2 marca columnas");
        assert_eq!(geo.anclas.len(), 1, "un ancla");
        assert_eq!(geo.anclas[0].texto, "Texto dentro", "texto de la forma");
    }

    #[test]
    fn r41_dibujo_grande_delante_pasa_detras() {
        // (v0.65, R41) Un dibujo rasterizado grande con etiquetas
        // dentro en el PDF va delante (behindDoc=0) tapando el texto
        // que fluye bajo él: VERA mide la capa y el motor lo pasa
        // detrás como ImagenAnclada detras, mismo medio y caja.
        let mut doc = doc_con(vec![
            Bloque::Dibujo {
                medio: 0,
                x_pt: 10.0,
                y_pt: 0.0,
                ancho_pt: 400.0,
                alto_pt: 200.0,
                anclado: true,
                ancla_parrafo: true,
                espacio_antes_pt: 0.0,
            },
            parrafo("Texto del cuerpo que sigue a la figura y es largo."),
        ]);
        let lineas = vec![
            linea("Etiqueta uno", 120.0, 120.0, 7.0),
            linea("Etiqueta dos", 120.0, 150.0, 7.0),
        ];
        let cands = vec![CandidatoPdf {
            x: 60.0,
            y: 80.0,
            ancho: 400.0,
            alto: 200.0,
            color: None,
            kind: KindPdf::Dibujo,
            pagina: 1,
        }];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let ajustes = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.desviaciones_capa, 1);
        aplicar_ajustes(&mut doc, ajustes, &mut r);
        assert_eq!(r.ajustados_capa, 1);
        match &doc.bloques[0] {
            Bloque::ImagenAnclada { detras, ancho_pt, .. } => {
                assert!(*detras, "el fondo va detrás del texto");
                assert_eq!(*ancho_pt, 400.0);
            }
            otro => panic!("se esperaba ImagenAnclada, llegó {:?}", otro),
        }
    }

    #[test]
    fn r42_etiqueta_suelta_se_ata_a_su_figura() {
        // (v0.65, R42) Una etiqueta de letra pequeña dentro de la
        // caja de una figura, como párrafo suelto tras el cuerpo, se
        // ata a la figura: cuadro anclado tras su bloque, en su
        // posición relativa medida.
        let mut doc = doc_con(vec![
            Bloque::Dibujo {
                medio: 0,
                x_pt: 0.0,
                y_pt: 0.0,
                ancho_pt: 300.0,
                alto_pt: 180.0,
                anclado: true,
                ancla_parrafo: true,
                espacio_antes_pt: 0.0,
            },
            parrafo("Cuerpo del documento con varias palabras para seguir."),
            parrafo("Magazines"),
        ]);
        let lineas = vec![linea("Magazines", 100.0, 150.0, 7.0)];
        let cands = vec![CandidatoPdf {
            x: 60.0,
            y: 80.0,
            ancho: 300.0,
            alto: 180.0,
            color: None,
            kind: KindPdf::Dibujo,
            pagina: 1,
        }];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let ajustes = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.etiquetas_sueltas, 1, "ajustes: {:?}", ajustes.len());
        aplicar_ajustes(&mut doc, ajustes, &mut r);
        assert_eq!(r.ajustados_etiqueta, 1);
        // El cuadro queda tras la figura (índice 1), no al final.
        match &doc.bloques[1] {
            Bloque::CuadroTexto { parrafos, ancla_parrafo, .. } => {
                assert!(*ancla_parrafo);
                let texto: String = parrafos[0]
                    .corridas
                    .iter()
                    .map(|c| c.texto.as_str())
                    .collect();
                assert_eq!(texto, "Magazines");
            }
            otro => panic!("se esperaba CuadroTexto tras la figura, llegó {:?}", otro),
        }
        assert_eq!(doc.bloques.len(), 3, "no se pierde ni se duplica bloque");
    }

    #[test]
    fn r42_pie_de_figura_no_se_ata() {
        // (v0.65, R42) El pie de figura va en el flujo: aunque caiga
        // en el perímetro de la figura, no se ata sobre ella.
        let doc = doc_con(vec![
            Bloque::Dibujo {
                medio: 0,
                x_pt: 0.0,
                y_pt: 0.0,
                ancho_pt: 300.0,
                alto_pt: 180.0,
                anclado: true,
                ancla_parrafo: true,
                espacio_antes_pt: 0.0,
            },
            parrafo("Figure 1. Resultados"),
        ]);
        let lineas = vec![linea("Figure 1. Resultados", 100.0, 270.0, 7.0)];
        let cands = vec![CandidatoPdf {
            x: 60.0,
            y: 80.0,
            ancho: 300.0,
            alto: 180.0,
            color: None,
            kind: KindPdf::Dibujo,
            pagina: 1,
        }];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let _ = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.etiquetas_sueltas, 0);
    }
    fn forma_figura(ancho_pt: f32, alto_pt: f32) -> Bloque {
        Bloque::Forma {
            forma: crate::pdf_entrada::FormaNativa::Rectangulo,
            x_pt: 60.0,
            y_pt: 80.0,
            ancho_pt,
            alto_pt,
            grosor_pt: 1.0,
            color_trazo: (0, 0, 0),
            color_relleno: None,
            con_trazo: true,
            anclado: true,
            detras: false,
            ancla_parrafo: true,
            rect_original: None,
            polilineas: vec![],
            espacio_antes_pt: 0.0,
            texto_dentro: vec![],
            de_racimo: false,
        punteado: None,
        }
    }

    fn candidato_figura(ancho: f32, alto: f32) -> CandidatoPdf {
        CandidatoPdf {
            x: 60.0,
            y: 80.0,
            ancho,
            alto,
            color: None,
            kind: KindPdf::Dibujo,
            pagina: 1,
        }
    }

    #[test]
    fn r48_etiqueta_se_ata_a_figura_forma() {
        // (v0.67, R48) La figura ya es Forma nativa (marco
        // prstGeom): antes la búsqueda del bloque figura no la
        // aceptaba y la etiqueta quedaba suelta en silencio.
        let mut doc = doc_con(vec![
            forma_figura(300.0, 180.0),
            parrafo("Cuerpo del documento con varias palabras para seguir."),
            parrafo("Magazines"),
        ]);
        let lineas = vec![linea("Magazines", 100.0, 150.0, 7.0)];
        let cands = vec![candidato_figura(300.0, 180.0)];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let ajustes = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.etiquetas_sueltas, 1, "ajustes: {:?}", ajustes.len());
        aplicar_ajustes(&mut doc, ajustes, &mut r);
        assert_eq!(r.ajustados_etiqueta, 1);
        match &doc.bloques[1] {
            Bloque::CuadroTexto { parrafos, .. } => {
                let texto: String = parrafos[0]
                    .corridas
                    .iter()
                    .map(|c| c.texto.as_str())
                    .collect();
                assert_eq!(texto, "Magazines");
            }
            otro => panic!("se esperaba CuadroTexto tras la forma, llegó {:?}", otro),
        }
        assert_eq!(doc.bloques.len(), 3, "no se pierde ni se duplica bloque");
    }

    #[test]
    fn r48_filas_identicas_desempata_la_adyacente() {
        // (v0.67, R48) Dos figuras del mismo tamaño (filas
        // idénticas): la guarda de mismo tamaño se abstenía aunque
        // una fuera la inmediatamente adyacente al párrafo
        // etiqueta. La adyacente (±2) manda.
        let mut doc = doc_con(vec![
            forma_figura(300.0, 180.0),
            parrafo("Cuerpo de la primera fila con varias palabras."),
            parrafo("Otro cuerpo entre las dos filas del documento."),
            forma_figura(300.0, 180.0),
            parrafo("Magazines"),
            parrafo("Cuerpo que sigue a la segunda fila del documento."),
        ]);
        let lineas = vec![linea("Magazines", 100.0, 150.0, 7.0)];
        let cands = vec![candidato_figura(300.0, 180.0)];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let ajustes = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.etiquetas_sueltas, 1, "ajustes: {:?}", ajustes.len());
        aplicar_ajustes(&mut doc, ajustes, &mut r);
        assert_eq!(r.ajustados_etiqueta, 1);
        // El cuadro queda tras la SEGUNDA forma (la adyacente),
        // índice 4 tras mover el párrafo, no tras la primera.
        match &doc.bloques[4] {
            Bloque::CuadroTexto { parrafos, .. } => {
                let texto: String = parrafos[0]
                    .corridas
                    .iter()
                    .map(|c| c.texto.as_str())
                    .collect();
                assert_eq!(texto, "Magazines");
            }
            otro => panic!("se esperaba CuadroTexto tras la segunda forma, llegó {:?}", otro),
        }
        assert_eq!(doc.bloques.len(), 6, "no se pierde ni se duplica bloque");
    }

    #[test]
    fn r48_filas_identicas_sin_adyacente_se_abstiene() {
        // (v0.67, R48) Sin ninguna figura adyacente al párrafo
        // etiqueta, la abstención entre filas idénticas se
        // mantiene: no se ata a ciegas.
        let doc = doc_con(vec![
            forma_figura(300.0, 180.0),
            parrafo("Cuerpo de la primera fila con varias palabras."),
            parrafo("Otro cuerpo entre las dos filas del documento."),
            forma_figura(300.0, 180.0),
            parrafo("Cuerpo de la segunda fila con varias palabras."),
            parrafo("Más cuerpo antes de la etiqueta suelta del final."),
            parrafo("Y otro párrafo más antes de la etiqueta suelta."),
            parrafo("Magazines"),
        ]);
        let lineas = vec![linea("Magazines", 100.0, 150.0, 7.0)];
        let cands = vec![candidato_figura(300.0, 180.0)];
        let geo = GeometriaWord::default();
        let mut r = ResumenComparador::default();
        let ajustes = medir_capas_etiquetas(&doc, &geo, &lineas, &cands, &mut r);
        assert_eq!(r.etiquetas_sueltas, 1, "cuenta como suelta ambigua");
        assert!(
            !ajustes
                .iter()
                .any(|a| matches!(a, Ajuste::EtiquetaFigura { .. })),
            "sin adyacente no se ata"
        );
    }

}
