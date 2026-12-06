//! Modelo de documento: lo que el motor entiende de un .docx.
//! Es una versión simplificada: párrafos con corridas de texto.
//! Las tablas, listas e imágenes llegan en versiones posteriores.

use std::collections::HashMap;

/// Un documento completo.
#[derive(Debug, Clone)]
pub struct Documento {
    pub bloques: Vec<Bloque>,
    pub pagina: Pagina,
    /// Párrafos del encabezado (se repiten en cada página).
    pub encabezado: Vec<Parrafo>,
    /// Párrafos del pie (se repiten en cada página).
    pub pie: Vec<Parrafo>,
    /// Notas al pie: número que se muestra -> párrafos de la nota.
    pub notas_pie: HashMap<u32, Vec<Parrafo>>,
    /// Distancia del borde superior de la página al encabezado, en mm.
    pub dist_encabezado_mm: f32,
    /// Distancia del borde inferior de la página al pie, en mm.
    pub dist_pie_mm: f32,
    /// Avisos de la conversión (estilos no entendidos, etc.).
    pub avisos: Vec<String>,
}

/// Tamaño de página y márgenes, en milímetros.
#[derive(Debug, Clone, Copy)]
pub struct Pagina {
    pub ancho_mm: f32,
    pub alto_mm: f32,
    pub margen_superior_mm: f32,
    pub margen_inferior_mm: f32,
    pub margen_izquierdo_mm: f32,
    pub margen_derecho_mm: f32,
}

impl Default for Pagina {
    /// A4 con márgenes de 1 pulgada, como Word.
    fn default() -> Self {
        Pagina {
            ancho_mm: 210.0,
            alto_mm: 297.0,
            margen_superior_mm: 25.4,
            margen_inferior_mm: 25.4,
            margen_izquierdo_mm: 25.4,
            margen_derecho_mm: 25.4,
        }
    }
}

impl Pagina {
    /// Ancho útil para el texto, en mm.
    pub fn ancho_util_mm(&self) -> f32 {
        self.ancho_mm - self.margen_izquierdo_mm - self.margen_derecho_mm
    }
}

/// Un bloque del documento: párrafo, tabla, imagen o forma.
#[derive(Debug, Clone)]
pub enum Bloque {
    Parrafo(Parrafo),
    Tabla(Tabla),
    Imagen(Imagen),
    Forma(Forma),
}

/// Una forma simple de DrawingML (rectángulo, elipse, línea o
/// cuadro de texto), en flujo con el texto.
#[derive(Debug, Clone)]
pub struct Forma {
    pub tipo: TipoForma,
    /// Ancho que pide el documento, en mm.
    pub ancho_mm: f32,
    /// Alto que pide el documento, en mm.
    pub alto_mm: f32,
    /// Color de relleno en hexadecimal RRGGBB; None = sin relleno.
    pub relleno: Option<String>,
    /// Color del borde en hexadecimal RRGGBB; None = negro.
    pub borde_color: Option<String>,
    /// Grosor del borde en puntos; 0 = sin borde.
    pub borde_ancho_pt: f32,
    /// Párrafos dentro de la forma (solo el cuadro de texto).
    pub parrafos: Vec<Parrafo>,
    /// ¿La forma venía anclada (wp:anchor) en vez de en línea?
    /// En v0.4 las ancladas se colocan en el flujo del texto.
    pub anclada: bool,
    /// Volteos de DrawingML (a:xfrm flipH/flipV): solo afectan a
    /// la diagonal de la línea.
    pub volteo_h: bool,
    pub volteo_v: bool,
}

/// Tipo de forma simple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoForma {
    Rectangulo,
    Elipse,
    Linea,
    CuadroTexto,
}

/// Una imagen incrustada en el documento.
#[derive(Debug, Clone)]
pub struct Imagen {
    /// Los bytes tal como van en el .docx (PNG o JPEG).
    pub datos: Vec<u8>,
    /// Ancho que pide el documento, en mm.
    pub ancho_mm: f32,
    /// Alto que pide el documento, en mm.
    pub alto_mm: f32,
}

/// Un borde de tabla: grosor en puntos y color. Grosor 0 = sin borde.
#[derive(Debug, Clone, Default)]
pub struct Borde {
    pub ancho_pt: f32,
    /// Color en hexadecimal RRGGBB; None es negro (color "auto").
    pub color: Option<String>,
}

/// Bordes de una tabla (o de una celda). None = no definido.
#[derive(Debug, Clone, Default)]
pub struct BordesTabla {
    pub superior: Option<Borde>,
    pub inferior: Option<Borde>,
    pub izquierdo: Option<Borde>,
    pub derecho: Option<Borde>,
    pub dentro_h: Option<Borde>,
    pub dentro_v: Option<Borde>,
}

impl BordesTabla {
    /// Combina dos juegos de bordes: los de `encima` ganan cuando
    /// están definidos.
    pub fn combinar(&self, encima: &BordesTabla) -> BordesTabla {
        BordesTabla {
            superior: encima.superior.clone().or_else(|| self.superior.clone()),
            inferior: encima.inferior.clone().or_else(|| self.inferior.clone()),
            izquierdo: encima.izquierdo.clone().or_else(|| self.izquierdo.clone()),
            derecho: encima.derecho.clone().or_else(|| self.derecho.clone()),
            dentro_h: encima.dentro_h.clone().or_else(|| self.dentro_h.clone()),
            dentro_v: encima.dentro_v.clone().or_else(|| self.dentro_v.clone()),
        }
    }
}

/// Una tabla: filas y anchos de columna.
#[derive(Debug, Clone)]
pub struct Tabla {
    pub filas: Vec<FilaTabla>,
    /// Anchos de columna en mm (de w:tblGrid); vacío = repartir.
    pub anchos_columna_mm: Vec<f32>,
    pub bordes: BordesTabla,
    /// Márgenes internos de celda en mm: superior, derecho,
    /// inferior, izquierdo.
    pub margen_celda_mm: [f32; 4],
}

/// Una fila de tabla.
#[derive(Debug, Clone)]
pub struct FilaTabla {
    pub celdas: Vec<CeldaTabla>,
    /// La fila es de encabezado (se repite al partir la tabla).
    pub es_encabezado: bool,
}

/// Una celda de tabla.
#[derive(Debug, Clone)]
pub struct CeldaTabla {
    pub parrafos: Vec<Parrafo>,
    /// Columnas que abarca (w:gridSpan, 1 si no se dice).
    pub grid_span: u32,
    /// Sombreado de la celda (w:shd), hexadecimal RRGGBB.
    pub sombreado: Option<String>,
    /// Bordes propios de la celda (w:tcBorders); vacíos si no hay.
    pub bordes: BordesTabla,
}

/// Un párrafo: corridas de texto con formato y alineación.
#[derive(Debug, Clone, Default)]
pub struct Parrafo {
    pub corridas: Vec<Corrida>,
    pub alineacion: Alineacion,
    /// Espacio antes del párrafo, en puntos.
    pub espacio_antes_pt: f32,
    /// Espacio después del párrafo, en puntos.
    pub espacio_despues_pt: f32,
    /// Interlineado como múltiplo (1.0 = sencillo). 0.0 significa "sin definir".
    pub interlineado: f32,
    /// Sangría izquierda del párrafo, en mm (directa o de la lista).
    pub sangria_izq_mm: f32,
    /// Sangría colgante (primera línea hacia la izquierda), en mm.
    pub sangria_colgante_mm: f32,
    /// Sangría de primera línea (w:ind w:firstLine), en mm: solo
    /// la primera línea empieza más a la derecha.
    pub sangria_primera_linea_mm: f32,
    /// Etiqueta de lista ("1.", "•", ...) si el párrafo es un ítem.
    pub marcador: Option<Marcador>,
}

/// Etiqueta de un ítem de lista, para dibujarla en la zona colgante.
#[derive(Debug, Clone)]
pub struct Marcador {
    pub texto: String,
    pub tamano_pt: f32,
    /// Color en hexadecimal RRGGBB, si lo tiene.
    pub color: Option<String>,
}

/// Una corrida: texto con un mismo formato.
#[derive(Debug, Clone)]
pub struct Corrida {
    pub texto: String,
    pub negrita: bool,
    pub cursiva: bool,
    /// Familia de fuente pedida (w:rFonts); vacía = la de defecto.
    pub fuente: String,
    /// Subrayado (w:u).
    pub subrayado: bool,
    /// Tamaño en puntos.
    pub tamano_pt: f32,
    /// Color en hexadecimal RRGGBB, si lo tiene.
    pub color: Option<String>,
    /// La corrida es un campo de número de página (w:fldChar PAGE):
    /// al dibujarla se sustituye por el número de la página.
    pub numero_pagina: bool,
    /// La corrida va en superíndice (más pequeña y levantada).
    pub superindice: bool,
    /// La corrida es la referencia de una nota al pie: el número
    /// que se muestra (1, 2, ...). El texto de la nota vive en
    /// Documento.notas_pie.
    pub nota_pie: Option<u32>,
}

impl Default for Corrida {
    fn default() -> Self {
        Corrida {
            texto: String::new(),
            negrita: false,
            cursiva: false,
            fuente: String::new(),
            subrayado: false,
            tamano_pt: 11.0,
            color: None,
            numero_pagina: false,
            superindice: false,
            nota_pie: None,
        }
    }
}

/// Alineación de un párrafo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Alineacion {
    #[default]
    Izquierda,
    Centro,
    Derecha,
    Justificado,
}
