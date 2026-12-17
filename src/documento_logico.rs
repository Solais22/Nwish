//! Documento lógico intermedio (v0.36, Part B).
//!
//! Los tipos que la reconstrucción produce y el escritor consume:
//! bloques, párrafos, celdas, listas, el documento de salida y su
//! reporte. Es el cimiento del híbrido de la v0.37 (texto fluido +
//! cuadros posicionados donde el diseño lo exige): los cuadros
//! posicionados serán una variante más de `Bloque`, sin tocar el
//! resto del motor. Código movido sin cambios desde
//! `reconstruccion.rs`; solo cambia la visibilidad de los métodos
//! `impl` a `pub(crate)` y los imports.

use crate::lineas::Corrida;
use crate::pdf_entrada::FormatoImagen;

/// Estilo de párrafo en el .docx resultante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estilo {
    Normal,
    Titulo1,
    Titulo2,
    /// Heading 3 (v0.14): solo llega por rol H3-H6 del árbol de
    /// estructura; el tamaño por sí solo nunca da este nivel.
    Titulo3,
    /// Entrada de bibliografía (v0.61, R18): un párrafo que empieza
    /// por «[n]» con sangría francesa (el estilo Referencia lleva
    /// w:hanging). Como el cuerpo en tamaño y espaciado.
    Referencia,
}

/// Información de lista de un párrafo (numeración real de Word).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lista {
    pub num_id: u32,
    pub nivel: u32,
    /// Primer valor visto en cada nivel del grupo (v0.60, R13):
    /// Word continúa la numeración entre numId que comparten
    /// abstractNum, así que cada nivel cuyo primer valor no es 1
    /// lleva su inicio como startOverride (un lvlOverride por
    /// nivel). Solo el primer ítem de cada nivel lo trae (None en
    /// los demás y en las viñetas). Antes era un solo Option<u32>
    /// para el nivel 0 (v0.18).
    pub inicios: [Option<u32>; 3],
    /// (v0.84, R119) Sangría medida del texto del ítem respecto al
    /// borde izquierdo del cuerpo (pt) y colgante medida
    /// (texto − marcador). -1 = no medida (manda la numeración).
    pub sangria_texto_pt: f32,
    pub colgante_pt: f32,
    /// (v0.94, R149) Carácter de viñeta medido en el PDF para este
    /// ítem («-», «▪», «•»...), normalizado desde el área privada
    /// (F0B7→•, F0A7→▪, 0x7F→•). None = numerada o viñeta sin
    /// medir (manda el ciclo •/o/▪ del escritor).
    pub vineta: Option<char>,
}

/// Fusión vertical de celda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VMerge {
    Ninguno,
    Inicio,
    Continuacion,
}

/// Una celda de tabla.
/// Alineación horizontal del texto de una celda, detectada por columna
/// (v0.11): una columna de números alineados a la derecha tiene el
/// mismo borde derecho en todas sus filas aunque los inicios varíen;
/// una columna centrada, el mismo centro. Se escribe como jc en el
/// párrafo de la celda; si es Izquierda, manda el centrado por celda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlineacionCelda {
    Izquierda,
    Centro,
    Derecha,
}

#[derive(Debug, Clone)]

pub struct Celda {
    pub lineas: Vec<Vec<Corrida>>,
    /// Columnas que abarca (1 = normal).
    pub grid_span: u32,
    pub v_merge: VMerge,
    /// Sombreado real de la celda (w:shd), hexadecimal RRGGBB, solo si
    /// el PDF trae un relleno dibujado en esa celda. None = sin fondo.
    pub sombreado: Option<String>,
    /// Texto centrado en la celda (jc=center). Se detecta cuando todas
    /// las líneas de la celda van centradas en su ancho.
    pub centrado: bool,
    /// Alineación por columna (v0.11, ver AlineacionCelda).
    pub alineacion: AlineacionCelda,
    /// Inicio/fin en x de cada línea de `lineas` (paralelo), para medir
    /// el centrado. (0, 0) = línea vacía. Interno.
    pub lineas_x: Vec<(f32, f32)>,
    /// Baseline de cada línea de `lineas` (paralelo), para el hueco de
    /// renglón al unir líneas envueltas. Interno.
    pub lineas_y: Vec<f32>,
    /// Extremo derecho del texto (pt), para detectar gridSpan. Interno.
    pub fin_x: f32,
    /// Celda sin bordes (tcBorders none): la fila de título de una
    /// tabla, que en el PDF va sin caja ni línea alrededor. El
    /// escritor le da además más margen inferior para reproducir el
    /// hueco entre el título y la parte superior de la tabla.
    pub sin_bordes: bool,
    /// Celda de pie de figura/tabla (v0.47, WB-1/WB-3): la primera
    /// celda con texto de su columna empieza por un pie («Figura
    /// 23.5. ...»): la columna es el pie absorbido por la región de
    /// la tabla, no datos. No lleva sombreado de celda (WB-1: su
    /// fondo es la forma WA-1 recortada a su tramo) y su texto claro
    /// no se oscurece (WB-3: el blanco se lee sobre esa forma).
    pub es_pie: bool,
    /// Sangría izquierda medida del texto dentro de la celda (v0.49,
    /// W2): distancia en puntos desde el borde izquierdo de la
    /// columna hasta el inicio del texto (la primera línea con
    /// texto). Solo se fija en celdas de pie (es_pie): su texto se
    /// alinea a la izquierda conservando esa sangría, para que no
    /// caiga fuera de la forma de fondo que lo cubre cuando el
    /// escritor escala la tabla para que quepa en el área de texto
    /// (el centrado medido contra la columna —casi simétrico por
    /// casualidad— lo corría a la izquierda del borde del panel y la
    /// primera letra quedaba sobre blanco, invisible). 0.0 = sin
    /// sangría (el comportamiento de siempre).
    pub sangria_izquierda_pt: f32,
}

impl Celda {
    pub(crate) fn vacia() -> Self {
        Celda {
            lineas: Vec::new(),
            grid_span: 1,
            v_merge: VMerge::Ninguno,
            sombreado: None,
            centrado: false,
            alineacion: AlineacionCelda::Izquierda,
            lineas_x: Vec::new(),
            lineas_y: Vec::new(),
            fin_x: 0.0,
            sin_bordes: false,
            es_pie: false,
            sangria_izquierda_pt: 0.0,
        }
    }

    pub(crate) fn tiene_texto(&self) -> bool {
        self.lineas
            .iter()
            .any(|l| l.iter().any(|c| !c.texto.trim().is_empty()))
    }
}

/// Un medio incrustado (imagen) del documento.
#[derive(Debug, Clone)]
pub struct Medio {
    pub datos: Vec<u8>,
    pub formato: FormatoImagen,
}

/// Una imagen de fondo (membrete) que va en el encabezado del .docx,
/// detrás del texto, en su posición y tamaño de la página.
#[derive(Debug, Clone)]
pub struct Fondo {
    /// Índice en DocumentoSalida::medios.
    pub medio: usize,
    pub x_pt: f32,
    pub y_pt: f32,
    pub ancho_pt: f32,
    pub alto_pt: f32,
    /// Rectángulo como se pintó la imagen (x0, y0, x1, y1), en puntos
    /// desde arriba (v0.45, WC): el de su `rect_original` si lo trae
    /// (la imagen recortada por el CropBox se pintó más grande que su
    /// caja visible) y si no su caja visible. El anclado del
    /// encabezado usa la caja visible; el margen superior de la
    /// sección se mide desde el borde inferior PINTADO, no desde la
    /// altura declarada (ver `topes_por_membrete`).
    pub pintado: (f32, f32, f32, f32),
}

/// Un elemento de una fila de imágenes (v0.22): una imagen de
/// contenido o una forma nativa (p. ej. el panel gris de una
/// portada: un rectángulo de color que en el PDF va lado a lado con
/// una foto). Ambos salen en línea en el mismo párrafo, en orden
/// de x, como caracteres en una línea. La forma no lleva x/y ni
/// anclado: su posición la da el orden dentro de la fila.
#[derive(Debug, Clone)]
pub enum ElementoFila {
    Imagen {
        medio: usize,
        ancho_pt: f32,
        alto_pt: f32,
        descripcion: Option<String>,
        /// Hueco medido del PDF entre el borde derecho del elemento
        /// anterior y el borde izquierdo de este (v0.27): 0 si se
        /// tocan. El escritor lo emite como una corrida de espacio
        /// con ancho medido, para que el hueco sobreviva en Word
        /// (los dibujos en línea pegados no dejan espacio).
        hueco_antes_pt: f32,
    },
    Forma {
        forma: crate::pdf_entrada::FormaNativa,
        ancho_pt: f32,
        alto_pt: f32,
        grosor_pt: f32,
        color_trazo: (u8, u8, u8),
        color_relleno: Option<(u8, u8, u8)>,
        con_trazo: bool,
        polilineas: Vec<Vec<(f32, f32)>>,
        /// Hueco medido del PDF antes de esta forma (v0.27): igual
        /// que en Imagen.
        hueco_antes_pt: f32,
        /// (v0.76, R78) Trazo punteado (operador d); None = sólido.
        punteado: Option<(f32, f32)>,
    },
}

impl ElementoFila {
    /// Envuelve la tupla (medio, ancho, alto, descripción) que usan
    /// las bandas de imágenes.
    pub(crate) fn de_imagen(t: (usize, f32, f32, Option<String>)) -> ElementoFila {
        ElementoFila::Imagen {
            medio: t.0,
            ancho_pt: t.1,
            alto_pt: t.2,
            descripcion: t.3,
            hueco_antes_pt: 0.0,
        }
    }

    pub(crate) fn ancho_pt(&self) -> f32 {
        match self {
            ElementoFila::Imagen { ancho_pt, .. } => *ancho_pt,
            ElementoFila::Forma { ancho_pt, .. } => *ancho_pt,
        }
    }

    pub(crate) fn hueco_antes_pt(&self) -> f32 {
        match self {
            ElementoFila::Imagen { hueco_antes_pt, .. } => *hueco_antes_pt,
            ElementoFila::Forma { hueco_antes_pt, .. } => *hueco_antes_pt,
        }
    }

    pub(crate) fn fijar_hueco(&mut self, hueco: f32) {
        match self {
            ElementoFila::Imagen { hueco_antes_pt, .. } => *hueco_antes_pt = hueco,
            ElementoFila::Forma { hueco_antes_pt, .. } => *hueco_antes_pt = hueco,
        }
    }

    pub(crate) fn alto_pt(&self) -> f32 {
        match self {
            ElementoFila::Imagen { alto_pt, .. } => *alto_pt,
            ElementoFila::Forma { alto_pt, .. } => *alto_pt,
        }
    }
}

/// Construye la fila de una banda de imágenes con los huecos medidos
/// del PDF (v0.27): `fila[i]` corresponde a `lista[i]`; se ordena por
/// x y cada elemento lleva en `hueco_antes_pt` la distancia entre su
/// borde izquierdo y el borde derecho del anterior (0 si se tocan o
/// se solapan). Sin el hueco, los dibujos en línea salen pegados y en
/// Word se cierra el espacio que el PDF sí tenía (la portada del
/// Cosmos: 20 pt entre el panel gris y la foto).

/// Un borde de tabla medido del PDF (v0.92, R141): color y grosor
/// reales de la línea dibujada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BordeMedido {
    pub color: (u8, u8, u8),
    pub grosor_pt: f32,
}

/// Bordes medidos por orientación: las horizontales mandan en
/// top/bottom/insideH y las verticales en left/right/insideV. Una
/// orientación sin rejilla dibujada (booktabs: solo horizontales)
/// queda None y sale sin borde en esa orientación.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BordesMedidos {
    pub horizontal: Option<BordeMedido>,
    pub vertical: Option<BordeMedido>,
}

#[derive(Debug, Clone)]
pub enum Bloque {
    Parrafo {
        corridas: Vec<Corrida>,
        estilo: Estilo,
        lista: Option<Lista>,
        /// Espacio antes medido del PDF, en puntos (0.0 = usar el del
        /// estilo). Solo se escribe en el título que abre el documento.
        espacio_antes_pt: f32,
        /// Espacio después medido del PDF, en puntos (-1.0 = no medido:
        /// se usa el del estilo o la mediana del documento).
        espacio_despues_pt: f32,
        /// Texto centrado en la página (todas las líneas centradas
        /// sobre el centro de la página). Se escribe jc=center.
        centrado: bool,
        /// (v0.84, R120; v0.93, R144) Justificado medido: bordes
        /// alineados entre líneas (y estiramiento de espacios si
        /// se mide), sin exigir última línea corta; se decide
        /// antes que el centrado. jc=both.
        justificado: bool,
        /// (v0.84, R120) Sangría francesa medida (continuación −
        /// primera línea, pt) en referencias. 0 = la del estilo.
        colgante_pt: f32,
        /// Sangría derecha (v0.18): Some(pt) si el párrafo va
        /// alineado a la derecha (una sola línea, más estrecha que la
        /// mitad de la página, con el borde derecho sobre el borde
        /// derecho de una imagen de la misma página que termina por
        /// encima de él, p. ej. el autor bajo la foto de portada). Se
        /// escribe jc=right con w:ind w:right. None = a la izquierda.
        sangria_derecha_pt: Option<f32>,
        /// (v0.39) Alineación a la derecha MEDIDA: true solo cuando la
        /// sangría derecha es una alineación real del PDF (la regla
        /// v0.18 de parrafo_de_lineas). Una sangría derecha que solo
        /// estrecha el párrafo (p. ej. la que recoger_figuras_en_columna
        /// pone a una leyenda para que quepa en su columna lateral)
        /// NO alinea a la derecha: el texto sigue a la izquierda y
        /// solo se escribe w:ind w:right. Sin este campo, la leyenda
        /// de la Figura 1.1 salía con jc=right desplazada a la derecha
        /// (w:right=1842) aunque en el PDF va a la izquierda.
        alineacion_derecha: bool,
        /// Sombreado del párrafo (w:shd), hexadecimal RRGGBB: solo si
        /// el PDF trae un degradado como fondo de este párrafo (se
        /// aproxima con su color dominante). None = sin fondo.
        sombreado: Option<String>,
        /// Capitular (v0.31): Some(n) si el párrafo empieza con letra
        /// capitular que ocupa n renglones (w:dropCap). None = normal.
        capitular: Option<u32>,
        /// Sangría izquierda (v0.31): Some(pt) si el párrafo va
        /// estrechado por la izquierda (p. ej. una leyenda dentro de
        /// una columna lateral). Se escribe w:ind w:left. None = sin
        /// sangría.
        sangria_izquierda_pt: Option<f32>,
        /// No partirse del párrafo siguiente (v0.31): una figura y su
        /// leyenda no se parten entre páginas (w:keepNext). false =
        /// normal.
        keep_next: bool,
        /// El nivel de título lo asignó el rol del árbol de estructura
        /// (v0.14), no el tamaño: sirve para el reporte.
        titulo_por_rol: bool,
        /// (y de la última baseline, tamaño de la última línea):
        /// sirve al post-pase de huecos alrededor de imágenes
        /// (v0.19). (0.0, 0.0) = desconocido (párrafo sintético, no
        /// medido del PDF).
        fin: (f32, f32),
        /// Paso de línea medido del PDF, en puntos (v0.35): mediana
        /// de los huecos entre baselines consecutivas del párrafo.
        /// El factor del documento no vale para todos los párrafos:
        /// una leyenda de 7 pt con paso 10.3 pt (factor 1.43) salía
        /// con el factor del cuerpo (1.25 → 9 pt) y sus renglones se
        /// solapaban en LibreOffice. 0.0 = una sola línea (sin medir:
        /// se usa el factor del documento).
        paso_linea_pt: f32,
        /// (v0.49, W3) Línea exacta del panel impuesto: true solo
        /// cuando `ajustar_pagina_panel` fijó el paso de este párrafo
        /// por recurrencia (ley 0,2/0,8 de LibreOffice) para que sus
        /// baselines caigan en las y medidas del PDF. El escritor
        /// emite entonces lineRule="exact" aunque el paso sea menor
        /// que 1,2× el tamaño (la guarda v0.43 no vale aquí: el título
        /// de la portada necesita 10 pt con fuente de 29 pt) y
        /// w:before="0" para anular el antes del estilo del título
        /// (12 pt en Heading1, que rompería la recurrencia). false =
        /// comportamiento normal. Solo paneles impuestos, modo fiel.
        linea_exacta_panel: bool,
        /// Borde inferior (w:pBdr, v0.37): Some((color, grosor_pt))
        /// si el PDF trae una regla horizontal larga justo debajo
        /// de este título (ver `marcar_bordes_titulo` en
        /// reconstruccion.rs). (v0.77, R83) El color y el grosor
        /// son los medidos de la línea dibujada que se retira
        /// (antes salía negra fina siempre: la dorada de 2,2 pt
        /// de la lámina se perdía). None = sin regla.
        borde_inferior: Option<((u8, u8, u8), f32)>,
    },
    Tabla {
        /// Anchos de columna en puntos.
        anchos_pt: Vec<f32>,
        encabezado: Option<Vec<Celda>>,
        filas: Vec<Vec<Celda>>,
        /// La tabla tiene bordes dibujados en el PDF. Sin ellos, la
        /// tabla sale sin bordes (tblBorders none): una tabla de firmas
        /// sin líneas no debe salir con la rejilla de TableGrid.
        con_bordes: bool,
        /// (v0.92, R141) Color y grosor MEDIDOS de la rejilla dibujada
        /// (dominante por longitud en cada orientación). None = la
        /// tabla no trae rejilla medida (detectada por alineación o
        /// sintética): el escritor usa el gris de siempre solo en ese
        /// caso, nunca sobre un borde medido.
        bordes_medidos: Option<BordesMedidos>,
        /// Fila de título combinada (una sola celda con gridSpan = nº
        /// de columnas) que en el PDF va como línea suelta justo antes
        /// de la tabla: se escribe como primera fila de la tabla, sin
        /// bordes y sin repetirse como encabezado. None = la tabla no
        /// trae título (el texto previo sigue siendo párrafo).
        titulo: Option<Vec<Celda>>,
        /// Medidas por fila para el relleno vertical medido (interno):
        /// (y de la primera baseline, nº de baselines distintas de la
        /// fila, tamaño máximo de fuente de la fila). Las usa el
        /// post-pase para calcular `relleno_vertical_pt`.
        medidas_fila: Vec<(f32, u32, f32)>,
        /// Relleno vertical real de celda medido del PDF (arriba +
        /// abajo, en puntos): mediana del paso de fila menos la altura
        /// de línea y el espacio entre párrafos. 0.0 = sin relleno
        /// medido (no se inventa el 40/40 dxa fijo de antes, que hacía
        /// las tablas ~5 pt más altas por fila que el original).
        relleno_vertical_pt: f32,
        /// Borde izquierdo de la tabla medido del PDF, en puntos
        /// (v0.41): el primer borde de columna (de una regla vertical,
        /// o el texto menos 6 pt). None = sin posición medida (la
        /// tabla de firmas: el escritor la alinea al margen y sus
        /// anchos ya la centran como en el original). El comparador
        /// lo usa para la sangría de tabla (tblInd).
        x_pt: Option<f32>,
        /// Sangría izquierda de la tabla (v0.41): puntos que la tabla
        /// se desplaza a la derecha del margen (w:tblInd). La fija el
        /// comparador desde x_pt; 0.0 = al margen.
        sangria_pt: f32,
    },
    Imagen {
        /// Índice en DocumentoSalida::medios.
        medio: usize,
        ancho_pt: f32,
        alto_pt: f32,
        /// Texto alternativo de la figura (/Alt del árbol de
        /// estructura, v0.14): se escribe como descripción de la
        /// imagen en el .docx. None = el PDF no trae descripción.
        descripcion: Option<String>,
        /// Alineación horizontal del párrafo de la imagen (v0.18):
        /// centrada si su rectángulo está centrado en la página, a
        /// la derecha si toca el borde derecho.
        alineacion: crate::modelo::Alineacion,
        /// Espacio antes medido del PDF (v0.19): el hueco entre el
        /// bloque anterior y la parte superior de la imagen, menos
        /// el descenso del bloque anterior. Lo fija el post-pase de
        /// huecos alrededor de imágenes; 0.0 = no medido (el
        /// párrafo de la imagen no lleva antes).
        espacio_antes_pt: f32,
        /// Sombreado del párrafo de la imagen (v0.31): Some(hex) si la
        /// imagen va sobre un fondo de color (una figura dentro de una
        /// columna lateral azul). Se escribe w:shd. None = sin fondo.
        sombreado: Option<String>,
        /// Sangría izquierda/derecha del párrafo de la imagen (v0.31):
        /// estrechan el párrafo al ancho de la columna lateral que la
        /// contiene. None = sin sangría.
        sangria_izquierda_pt: Option<f32>,
        sangria_derecha_pt: Option<f32>,
        /// No partirse del párrafo siguiente (v0.31): la figura y su
        /// leyenda no se parten entre páginas (w:keepNext).
        keep_next: bool,
    },
    /// Varias imágenes de una misma banda horizontal (lado a lado en
    /// el PDF): comparten un párrafo, como caracteres en una línea,
    /// en vez de apilarse en vertical. Cada elemento es una imagen o
    /// una forma nativa (v0.22: el panel de una portada junto a su
    /// foto), en orden de x.
    FilaImagenes {
        imagenes: Vec<ElementoFila>,
        /// Alineación horizontal del párrafo de la fila (v0.18).
        alineacion: crate::modelo::Alineacion,
        /// Igual que en Imagen (v0.19).
        espacio_antes_pt: f32,
    },
    /// Foto anclada en su posición medida del PDF (v0.40): una foto
    /// que va lado a lado con texto (o con otra foto) no puede ir en
    /// línea en el flujo — una imagen en línea nunca queda al lado
    /// del texto ni solapa la banda. Se escribe como wp:anchor con
    /// su posición y tamaño medidos (mismo patrón que Dibujo y Forma
    /// anclados: párrafo portador mínimo de 1 pt, behindDoc=0,
    /// wrapNone), y el texto de al lado conserva su columna medida
    /// con sangrías. La posición NO se topa al ancho útil: es la del
    /// PDF. `keep_next` la une a su pie (ver unir_figura_con_pie).
    /// `detras` (v0.42, punto 9): true solo para el fondo de una sola
    /// página (una imagen a sangre con texto encima que no se repite:
    /// la portada de una imposición, la foto de apertura de un
    /// capítulo) — se escribe behindDoc=1 para que el texto que se le
    /// monta encima quede visible, como las bandas con `detras` de
    /// Forma. Las demás fotos van delante (behindDoc=0).
    ImagenAnclada {
        /// Índice en DocumentoSalida::medios.
        medio: usize,
        /// Posición medida del PDF (esquina superior-izquierda).
        x_pt: f32,
        y_pt: f32,
        /// Tamaño medido del PDF (sin topar al ancho útil).
        ancho_pt: f32,
        alto_pt: f32,
        /// Texto alternativo de la figura (/Alt del árbol de
        /// estructura, v0.14). None = el PDF no trae descripción.
        descripcion: Option<String>,
        /// Detrás del texto (v0.42, punto 9): solo el fondo de una
        /// sola página.
        detras: bool,
        /// Ancla relativa al párrafo (v0.43, Trabajador B): la foto
        /// se ancla a su párrafo portador (positionH
        /// relativeFrom="margin", positionV relativeFrom="paragraph")
        /// y x_pt/y_pt son DESPLAZAMIENTOS desde ese párrafo (dx
        /// desde el margen izquierdo, dy desde su parte superior),
        /// no coordenadas absolutas de página. Solo para fotos de
        /// figura (filas que no caben, lado a lado): la foto viaja
        /// con su pie y el cuerpo fluye por debajo, en vez de
        /// quedarse en su página de origen tapando el texto. false
        /// = ancla absoluta de página (lo de siempre). VERA no
        /// compara las anclas que no son de página, así que una
        /// relativa no se mueve ni se corrige.
        ancla_parrafo: bool,
        /// No partirse del párrafo siguiente (v0.31): la figura y su
        /// leyenda no se parten entre páginas (w:keepNext).
        keep_next: bool,
    },
    /// Dibujo de vectores del PDF rasterizado a PNG (v0.9): la llave
    /// de una diapositiva, una flecha, un diagrama. En diapositivas va
    /// anclado en su posición absoluta de la página (x_pt/y_pt, desde
    /// la esquina superior-izquierda); en documentos normales va en
    /// línea en su lugar de lectura. `anclado` lo decide la página
    /// (diapositiva o no). `ancla_parrafo` (v0.54, REGLA 2): true =
    /// una imagen agrupada (D2) se ancla a su párrafo portador
    /// (positionH relativeFrom="margin", positionV
    /// relativeFrom="paragraph") y x_pt/y_pt son desplazamientos
    /// desde ese párrafo, como las formas de la v0.53; así una fila
    /// de teléfonos lado a lado no se apila en vertical en el flujo
    /// y el Word no se infla de páginas. false = ancla absoluta de
    /// página (diapositivas) o en línea. VERA no compara las anclas
    /// que no son de página.
    Dibujo {
        /// Índice en DocumentoSalida::medios.
        medio: usize,
        x_pt: f32,
        y_pt: f32,
        ancho_pt: f32,
        alto_pt: f32,
        anclado: bool,
        ancla_parrafo: bool,
        /// Espacio antes medido del PDF (v0.58): el hueco entre el
        /// bloque anterior y la parte superior del dibujo, como el
        /// de Imagen. Solo vale en línea (anclado=false); lo fija el
        /// post-pase de huecos alrededor de imágenes; 0.0 = no
        /// medido (el párrafo del dibujo no lleva antes).
        espacio_antes_pt: f32,
    },
    /// Forma nativa de Word (v0.10, regla híbrida): un dibujo de
    /// vectores que es una figura simple — línea recta, rectángulo,
    /// triángulo o elipse — se escribe como DrawingML
    /// (WordProcessingShape) en vez de rasterizarse a imagen: queda
    /// editable en Word y no pierde nitidez. Misma posición absoluta
    /// y tamaño que el dibujo del PDF. `polilineas` son los puntos
    /// del trazado en coordenadas locales (origen en la esquina
    /// superior-izquierda de la caja, y hacia abajo): el triángulo
    /// y la elipse los necesitan para sus esquinas y sus arcos.
    Forma {
        forma: crate::pdf_entrada::FormaNativa,
        x_pt: f32,
        y_pt: f32,
        ancho_pt: f32,
        alto_pt: f32,
        grosor_pt: f32,
        color_trazo: (u8, u8, u8),
        color_relleno: Option<(u8, u8, u8)>,
        con_trazo: bool,
        anclado: bool,
        /// Detrás del texto (v0.35): true solo para una banda de
        /// página (rectángulo de color a sangre, p. ej. la banda azul
        /// de un capítulo) — se escribe behindDoc=1 para que el título
        /// y el cuerpo que se le montan encima queden visibles. Las
        /// demás formas van delante (behindDoc=0).
        detras: bool,
        /// Ancla relativa al párrafo (v0.43, Trabajador B): igual
        /// que en ImagenAnclada — la forma se ancla a su párrafo
        /// portador (positionH relativeFrom="margin", positionV
        /// relativeFrom="paragraph") y x_pt/y_pt son desplazamientos
        /// desde ese párrafo, no coordenadas absolutas de página.
        /// Solo para fondos de figura: el fondo viaja con su grupo
        /// aunque el Word repagine, en vez de quedarse en la página
        /// de origen tapando el cuerpo. false = ancla absoluta de
        /// página (lo de siempre).
        ancla_parrafo: bool,
        /// Rectángulo como se pintó en el PDF, antes del recorte por
        /// CropBox (v0.41, punto 2): None si el CropBox no lo
        /// recortó. Solo para decidir (p. ej. recoger_figuras_en_
        /// columna busca las figuras dentro del rectángulo original,
        /// porque las imágenes conservan sus coordenadas sin
        /// recortar); lo que se emite sigue siendo x_pt/y_pt/
        /// ancho_pt/alto_pt, la parte visible.
        rect_original: Option<(f32, f32, f32, f32)>,
        polilineas: Vec<Vec<(f32, f32)>>,
        /// Espacio antes medido del PDF (v0.58): igual que en
        /// Dibujo. Solo vale en línea (anclado=false); lo fija el
        /// post-pase de huecos alrededor de imágenes; 0.0 = no
        /// medido.
        espacio_antes_pt: f32,
        /// Texto dentro de la forma (v0.60, R12): párrafos del flujo
        /// cuyos fragmentos caen enteramente dentro de la forma
        /// (elipse, rectángulo o triángulo en línea) y que el pase
        /// recoger_texto_en_formas movió aquí. Se emite dentro de
        /// la forma (wps:txbxContent), no como párrafos sueltos.
        /// Vacío = la forma no contiene texto.
        texto_dentro: Vec<ParrafoTexto>,
        /// (v0.72, R57) Racha de un racimo descompuesto: comparte
        /// caja con sus hermanas consecutivas y entre todas son UNA
        /// figura (la que antes era una imagen agrupada). VERA la
        /// mide como un solo elemento y el escritor la nombra
        /// «Racimo N» para que la geometría del borrador la
        /// reconozca. false = forma normal.
        de_racimo: bool,
        /// (v0.76, R78) Trazo punteado del PDF (operador d):
        /// (trazo, hueco) en pt; None = sólido.
        punteado: Option<(f32, f32)>,
    },
    /// Cuadro de texto real de Word (v0.11): el texto de un rectángulo
    /// dibujado del PDF (o de una anotación /FreeText) va dentro de un
    /// wps:wsp con w:txbxContent, anclado en su posición y tamaño, con
    /// su borde y su relleno. `ancla_parrafo` (v0.53): true = el ancla
    /// es relativa a su párrafo portador (positionH relativeFrom=
    /// "margin", positionV relativeFrom="paragraph") y x_pt/y_pt son
    /// desplazamientos desde ese párrafo, no coordenadas absolutas de
    /// página; el cuadro viaja con su texto cuando Word repagina, en
    /// vez de quedarse en un punto fijo que el párrafo que fluye
    /// alcanza y con el que se encima (el demo: el cuadro fijo en
    /// (128, 259) se encimaba con «Las cuatro formas son vectores...»).
    /// false = ancla absoluta de página (lo de siempre), para
    /// diapositivas y para los cuadros que el pase de anclaje no
    /// convierte.
    CuadroTexto {
        x_pt: f32,
        y_pt: f32,
        ancho_pt: f32,
        alto_pt: f32,
        parrafos: Vec<ParrafoTexto>,
        /// (color, grosor en pt) del borde. None = sin borde.
        borde: Option<((u8, u8, u8), f32)>,
        /// Color de relleno. None = sin relleno.
        relleno: Option<(u8, u8, u8)>,
        /// El cuadro va sobre una foto o figura (v0.43, punto 7):
        /// su fondo es la foto, así que el texto claro no se
        /// oscurece en el post-pase (un rótulo blanco sobre una foto
        /// oscura se leería en blanco; oscurecido a negro sería
        /// invisible). Un cuadro sobre la página blanca (pie de
        /// figura) lleva false y su texto claro sí se oscurece.
        sobre_foto: bool,
        /// Giro del cuadro en grados horarios de Word (v0.71, R56):
        /// 0 = horizontal (lo de siempre); 90/270 = texto lateral
        /// rotado del PDF, emitido con a:xfrm rot y la caja envolvente
        /// intercambiada. ancho_pt/alto_pt son el tamaño SIN girar
        /// (largo del renglón × alto del renglón) y x_pt/y_pt la
        /// esquina superior-izquierda de la caja ya girada.
        rotacion_grados: f32,
        /// Ancla relativa al párrafo portador (v0.53, ver el
        /// comentario de la variante): true = x_pt/y_pt son
        /// desplazamientos desde el portador; false = coordenadas
        /// absolutas de página.
        ancla_parrafo: bool,
        /// (v0.59, R7) El cuadro va anclado (flotante, como antes)
        /// o en línea (en su propio párrafo del flujo, como una
        /// imagen): false cuando abre una página PDF sin párrafo de
        /// cuerpo antes que él en esa página, porque Word recorta
        /// las formas ancladas al final de la página del portador.
        anclado: bool,
        /// (v0.59, R7) Espacio antes medido cuando va en línea (lo
        /// escribe `espaciado_alrededor_imagenes`, como a las
        /// imágenes y formas en línea). 0.0 = sin medir.
        espacio_antes_pt: f32,
        /// (v0.94, R145) Radio de esquina medido del rectángulo
        /// que encierra el texto (panel redondeado): sale
        /// roundRect con ese adj. 0.0 = esquinas vivas.
        radio_pt: f32,
    },
    /// Cambio de formato de hoja: la sección que termina aquí tenía
    /// este tamaño (la siguiente empieza con otro). El escritor emite
    /// un párrafo con el sectPr de la sección que se cierra.
    CambioSeccion {
        ancho_pt: f32,
        alto_pt: f32,
        /// Márgenes de la sección que se cierra (v0.33): las secciones
        /// de paneles impuestos llevan márgenes mínimos (2 pt); None
        /// = los márgenes globales del documento.
        margenes: Option<(f32, f32, f32, f32)>,
    },
    /// Cambio de número de columnas dentro de la misma página (v0.31,
    /// pase de orden visual): el texto a dos columnas del PDF sale
    /// como sección Word a 2 columnas (w:cols), no como párrafos a una
    /// columna. El escritor emite un párrafo con sectPr continuo
    /// (type="continuous") con el número de columnas y el hueco medido
    /// entre ellas; ancho/alto son el tamaño de la página actual (el
    /// sectPr continuo lleva su propio pgSz). Se emite un bloque con
    /// num=2 antes de los párrafos de las columnas y otro con num=1
    /// después, para volver a una columna.
    CambioColumnas {
        /// Número de columnas de la sección que empieza aquí (1, 2, 3
        /// o más; v0.39 generaliza de 2 a N).
        num: u32,
        /// Hueco entre columnas medido del PDF, en puntos.
        espacio_pt: f32,
        /// Tamaño de la página actual, en puntos.
        ancho_pt: f32,
        alto_pt: f32,
        /// Párrafo mínimo (v0.35): el párrafo que lleva el sectPr se
        /// escribe de 1 pt sin espaciado, para que no coma altura ni
        /// se derrame a una página en blanco cuando la página va
        /// justa. Solo el cierre de página de capítulo; los cambios
        /// de región conservan el párrafo vacío normal.
        minimo: bool,
    },
    /// Salto de página explícito detectado en el PDF: la página
    /// anterior quedó con mucho espacio vacío abajo y la siguiente
    /// empieza con un párrafo (no es un corte natural del flujo).
    SaltoPagina,
    /// Espaciador vertical medido (v0.35): un párrafo vacío de altura
    /// exacta que coloca el bloque siguiente en su posición medida del
    /// PDF (p. ej. el título de capítulo, montado sobre el borde
    /// inferior de su banda). No es espaciado antes (que LibreOffice
    /// y Word ignoran tras un salto de página), sino contenido real:
    /// un párrafo vacío con interlineado exacto.
    Espaciador {
        /// Altura del hueco, en puntos.
        alto_pt: f32,
    },
    /// Marcador interno (v0.15, Paquete C): la página del PDF es
    /// destino de un enlace /GoTo o de un destino con nombre, y el
    /// Word lleva aquí un marcador ("dest_N") para que los enlaces
    /// internos apunten a él. No emite párrafo propio: el escritor lo
    /// adosa al bloque siguiente. Nunca se inventa: solo las páginas
    /// que el PDF sí señala.
    Marcador {
        nombre: String,
    },
}

/// Un comentario de Word (comments.xml, v0.11): viene de una
/// anotación /Text del PDF. `bloque` es el índice del párrafo al que
/// se ancla en DocumentoSalida::bloques.
#[derive(Debug, Clone)]
pub struct Comentario {
    pub autor: String,
    pub fecha: String,
    pub texto: String,
    pub bloque: usize,
}

/// Un párrafo dentro de un cuadro de texto (v0.11): solo corridas,
/// estilo y centrado; el espaciado es el del estilo.
#[derive(Debug, Clone)]
pub struct ParrafoTexto {
    pub corridas: Vec<Corrida>,
    pub estilo: Estilo,
    /// Lista (viñeta/número) si el párrafo es un ítem de lista.
    pub lista: Option<Lista>,
    pub centrado: bool,
}

/// Parte de un encabezado o pie repetido detectado (v0.56): texto
/// literal con su formato, o un campo de página (PAGE / NUMPAGES)
/// que reemplaza el número que cambia de página en página. El
/// escritor emite el texto como corrida y el campo como fldChar con
/// su valor en caché.
#[derive(Debug, Clone)]
pub enum ParteRepetida {
    Texto(Corrida),
    Pagina,
    TotalPaginas,
}

/// Encabezado o pie repetido en las páginas del PDF (v0.56, P0 de
/// la verificación de la comparación de motores): una línea de
/// texto que se repite en la mayoría de las páginas con la misma
/// plantilla (mismo texto salvo el número de página) y la misma
/// alineación, en la misma posición vertical (±6 pt). El escritor
/// la pone una sola vez en la parte header/footer del Word, con el
/// número como campo PAGE/NUMPAGES; la reconstrucción suprime el
/// bloque del cuerpo de cada página, así que corregir el nombre en
/// el pie corrige todos (la edición de Apryse).
#[derive(Debug, Clone)]
pub struct SegmentoRepetido {
    /// Las partes de la línea, en orden: texto literal y campos.
    pub partes: Vec<ParteRepetida>,
    /// Alineación del bloque ("left", "center", "right").
    pub alineacion: String,
    /// Alineación en las páginas pares, si el bloque alterna de
    /// lado por paridad (mismo texto, otro lado). None = igual.
    pub alineacion_par: Option<String>,
    /// ¿Aparece en la primera página del PDF?
    pub en_primera: bool,
    /// En cuántas páginas aparece.
    pub paginas: usize,
    /// Posición vertical mediana en el PDF, en puntos (desde arriba).
    pub y_mediana: f32,
}

/// Documento reconstruido, listo para escribir como .docx.
#[derive(Debug, Default, Clone)]
pub struct DocumentoSalida {
    pub bloques: Vec<Bloque>,
    pub medios: Vec<Medio>,
    /// Imágenes de fondo (membrete) del encabezado, detrás del texto.
    pub fondos: Vec<Fondo>,
    /// Fondos de cada sección del cuerpo (índices en `fondos`), en
    /// orden: una entrada por sección (nº de CambioSeccion + 1). Un
    /// PDF con fondo distinto en cada página corta una sección nueva
    /// por fondo, y cada sección lleva su propio encabezado con su
    /// fondo. Vacío si el documento no tiene fondos.
    pub fondos_seccion: Vec<Vec<usize>>,
    /// Etiquetas de página (/PageLabels) del PDF (v0.18): alimentan
    /// el pgNumType de cada sección del .docx.
    pub etiquetas_pagina: Vec<crate::pdf_entrada::RangoEtiqueta>,
    /// Folios impresos medidos en el PDF (v0.42): (página del PDF
    /// 1-based, folio impreso en esa página), ordenados por página.
    /// El folio es el número que el libro trae en el pie, leído del
    /// propio PDF; cuando el PDF no trae /PageLabels, alimenta el
    /// pgNumType de cada sección (ver `desfase_folio`).
    pub folios_medidos: Vec<(u32, u32)>,
    /// Desfase modal folio − página del PDF (v0.42): el valor más
    /// común entre los folios medidos de las primeras 20 páginas con
    /// folio. 0 = sin folios medidos o sin desfase. Sirve para las
    /// secciones que empiezan en una página sin folio medido.
    pub desfase_folio: i32,
    /// Página del PDF (expandida, 1-based) de cada bloque de cierre
    /// de sección (CambioColumnas o CambioSeccion), en el orden de
    /// `bloques` (v0.42): el escritor la usa para el pgNumType de la
    /// sección que termina en ese cierre (su primera página). Vacío
    /// en documentos construidos a mano: el escritor conserva
    /// entonces la página de inicio de la sección que lleva.
    pub cierres_pagina: Vec<u32>,
    /// Primera página del PDF (1-based) de cada sección del cuerpo,
    /// en orden (v0.18): una entrada por sección (nº de
    /// CambioSeccion + 1). La primera es 1, o 2 si hay portada.
    pub secciones_pagina: Vec<u32>,
    /// Tamaño efectivo (con /Rotate aplicado) de la primera página del
    /// PDF, en puntos: es el tamaño de la sección de la portada.
    pub tamano_primera_pagina: (f32, f32),
    /// Tamaño efectivo de la última sección del documento, en puntos:
    /// es el del sectPr final del .docx.
    pub tamano_ultima_seccion: (f32, f32),
    /// Márgenes de la última sección del documento (v0.33): si la
    /// última sección es de paneles impuestos, márgenes mínimos
    /// (2 pt); None = los márgenes globales del documento.
    pub margenes_ultima_seccion: Option<(f32, f32, f32, f32)>,
    /// Margen superior mínimo de cada sección, en puntos (v0.45, WC):
    /// una entrada por sección (nº de CambioSeccion + 1), en el mismo
    /// orden que `fondos_seccion` y `secciones_pagina`. Cuando una
    /// sección lleva un membrete en el encabezado, el cuerpo debe
    /// empezar por debajo de su borde inferior pintado más el hueco
    /// medido hasta el primer contenido: el valor es ese tope o el
    /// margen superior global, el mayor. Vacío = sin topes medidos
    /// (el escritor usa `margenes`); en modo limpio se vacía con los
    /// fondos (no hay encabezados con membrete).
    pub topes_seccion: Vec<f32>,
    /// Tamaño efectivo de la página donde se encontró el fondo, en
    /// puntos: el encabezado dibuja el fondo a ese tamaño.
    pub fondo_tamano_pagina: Option<(f32, f32)>,
    /// Notas al pie: cada nota es una lista de corridas. El id de la nota
    /// es su posición + 2 (0 = separador, 1 = separador de continuación).
    pub notas_pie: Vec<Vec<Corrida>>,
    /// Comentarios del documento (v0.11), en orden de aparición.
    pub comentarios: Vec<Comentario>,
    /// Pie con número de página (v0.11): (prefijo, sufijo, alineación)
    /// del pie repetido del PDF, p. ej. ("Página ", "", "center") o
    /// ("", "", "center") si es solo el número. None = el PDF no trae
    /// número de página en el pie.
    pub pie_numero: Option<(String, String, String)>,
    /// Pie con número de página que alterna por paridad (v0.31): el
    /// folio va en el borde exterior (páginas impares de un lado,
    /// pares del otro). (valor de las páginas impares, valor de las
    /// páginas pares), cada uno (prefijo, sufijo, alineación). None =
    /// el folio no alterna (se usa pie_numero para todas las páginas).
    pub pie_numero_par: Option<((String, String, String), (String, String, String))>,
    /// Encabezado repetido detectado (v0.56): una o más líneas que se
    /// repiten en la mayoría de las páginas del PDF. Vacío = no se
    /// detectó (el escritor no escribe parte header de texto).
    pub encabezado_repetido: Vec<SegmentoRepetido>,
    /// Pie repetido detectado (v0.56): igual que encabezado_repetido,
    /// para la zona del pie. Vacío = no se detectó.
    pub pie_repetido: Vec<SegmentoRepetido>,
    /// ¿Un bloque repetido falta en la primera página del PDF? Si es
    /// así, la primera sección lleva titlePg con un encabezado/pie de
    /// primera página (con los bloques que sí están en la página 1, o
    /// vacío si no hay ninguno), para que Word no ponga el bloque
    /// repetido también en la página 1.
    pub primera_sin_repetido: bool,
    /// Total de páginas del PDF (v0.56): la caché del campo NUMPAGES
    /// en el pie repetido. 0 = no medido.
    pub total_paginas: u32,
    /// Interlineado medido en las celdas de tabla (múltiplo del sencillo
    /// de Word): mediana de los huecos entre baselines de líneas de una
    /// misma celda, dividida por el sencillo estimado (1.2 × tamaño).
    /// 0.0 = no medido (el escritor usa el sencillo).
    pub interlineado_celdas: f32,
    /// Interlineado medido en los párrafos del cuerpo: mediana del paso
    /// entre baselines de un mismo párrafo, dividida por el tamaño de
    /// fuente. 0.0 = no medido (el escritor usa el estilo Normal).
    pub paso_cuerpo: f32,
    /// Espacio después de párrafo medido en el cuerpo, en puntos.
    /// -1.0 = no medido (el escritor usa 6 pt).
    pub despues_cuerpo_pt: f32,
    /// Espacio después medido entre ítems de lista, en puntos.
    /// -1.0 = no medido (usa el del cuerpo).
    pub despues_lista_pt: f32,
    /// Tamaño de fuente más común del cuerpo, en puntos (0.0 = no medido).
    pub tamano_cuerpo_pt: f32,
    /// Idioma del documento (/Lang del PDF etiquetado, v0.14), ya
    /// normalizado para Word ("es-MX", "en-US"...). None = el PDF no
    /// está etiquetado o no trae idioma: el escritor usa "es-MX".
    pub idioma: Option<String>,
    /// Metadatos del PDF (/Info + XMP, v0.17, Paquete D): van a las
    /// propiedades del .docx (core.xml).
    pub metadatos: crate::pdf_entrada::MetadatosPdf,
    /// Márgenes medidos del área de texto del PDF, en puntos
    /// (arriba, derecha, abajo, izquierda). Se infieren de la posición
    /// del texto y de los bordes dibujados (tablas) más extremos: el
    /// margen izquierdo es el borde de tabla o texto más a la izquierda,
    /// el derecho el más a la derecha, el superior la parte alta del
    /// primer renglón y el inferior el menor entre el superior y el
    /// espacio bajo el último renglón (una página corta no dice nada
    /// del margen inferior). (72, 72, 72, 72) = no medido.
    pub margenes: (f32, f32, f32, f32),
    /// Modo de salida con el que se construyó este documento (v0.43):
    /// lo estampa `reconstruir()` desde `Config::modo` para que el
    /// escritor (`escribir_docx`, que no recibe `&Config`) sepa si
    /// debe emitir formato directo medido (Fiel) o estilos de Word
    /// (Limpio). Por defecto `Fiel` (el `Default` de `ModoSalida`).
    pub modo: crate::config::ModoSalida,
}

/// Estadísticas y degradaciones de la reconstrucción.
#[derive(Debug, Default)]
pub struct ReporteReconstruccion {
    pub parrafos: usize,
    pub titulos: usize,
    /// Títulos con regla horizontal larga justo debajo (v0.37):
    /// llevan borde inferior (w:pBdr) en el Word.
    pub bordes_titulo: usize,
    /// Títulos cuyo nivel lo asignó el rol del árbol de estructura
    /// (v0.14), por nivel Heading 1/2/3.
    pub titulos_rol_h1: usize,
    pub titulos_rol_h2: usize,
    pub titulos_rol_h3: usize,
    /// Páginas cuyo orden de lectura vino del árbol de estructura
    /// (v0.14): al menos la mitad de sus fragmentos trae orden.
    pub paginas_orden_estructura: usize,
    pub tablas: usize,
    pub filas_tabla: usize,
    pub regiones_degradadas: usize,
    /// (v0.78, R92) Viñetas dibujadas como forma (círculo relleno
    /// sin glifo de texto) reconocidas como marcador de lista.
    pub vinetas_dibujadas: usize,
    /// Regiones de texto corrido a dos columnas emitidas como párrafos
    /// en vez de como tabla (v0.20).
    pub columnas_texto: usize,
    pub paginas_solo_imagen: usize,
    pub imagenes_membrete: usize,
    /// Imágenes de fondo distintas que quedaron en el encabezado.
    pub imagenes_fondo: usize,
    /// Imágenes a sangre con texto encima que aparecen una sola vez
    /// y van en el cuerpo, ancladas detrás del texto en su página
    /// (v0.42, punto 9): no son membrete y no van al encabezado.
    pub imagenes_fondo_pagina: usize,
    /// Imágenes de ancho completo entre columnas (v0.16): su centro
    /// cae fuera de los grupos de columnas (en el canal entre ellas)
    /// y antes se descartaban en silencio; ahora salen como su propio
    /// bloque en su posición vertical.
    pub imagenes_ancho_completo: usize,
    /// Imágenes que no se pudieron clasificar con seguridad (se dejaron
    /// en línea y se anotaron en el reporte).
    pub imagenes_dudosas: usize,
    /// Páginas con imagen de fondo (membrete), aunque sea la misma repetida.
    pub paginas_fondo: usize,
    /// Páginas con fondo de color sólido (un rectángulo de color que
    /// cubre la página; se escribe como imagen de fondo 1×1).
    pub paginas_fondo_color: usize,
    /// Color de fondo sólido de cada página con fondo de color, en
    /// hexadecimal RRGGBB y en orden de página.
    pub colores_fondo: Vec<String>,
    pub imagenes: usize,
    pub imagenes_fallidas: Vec<String>,
    pub hipervinculos: usize,
    /// Enlaces internos (/GoTo) distintos convertidos a hipervínculos
    /// con ancla (v0.15, Paquete C).
    pub enlaces_internos: usize,
    /// Marcadores internos emitidos ("dest_N", v0.15, Paquete C).
    pub marcadores: usize,
    /// Dibujos de vectores agrupados en racimos densos (v0.15).
    pub dibujos_agrupados: usize,
    /// Racimos densos de dibujos formados (v0.15).
    pub racimos_dibujos: usize,
    pub listas: usize,
    pub notas_pie: usize,
    pub celdas_combinadas: usize,
    pub texto_rotado: usize,
    pub columnas: usize,
    /// Saltos de página explícitos detectados (página anterior con
    /// mucho espacio vacío y la siguiente empezando un párrafo).
    pub saltos_pagina: usize,
    /// Páginas pliego (dobles, portada+contraportada lado a lado)
    /// partidas en dos páginas verticales (v0.32).
    pub pliegos_partidos: usize,
    /// Páginas con imposición partidas en sus dos paneles verticales
    /// (v0.33): dos tapas impuestas lado a lado en una franja
    /// horizontal dentro de una página vertical, con el lomo entre
    /// ellas (la portada del Cosmos).
    pub imposiciones_partidas: usize,
    /// Fragmentos de texto del lomo descartados al partir una
    /// imposición (v0.33): el texto del lomo está duplicado en la
    /// portada, así que se quita con aviso en vez de repetirse.
    pub texto_lomo_descartado: usize,
    /// Degradados encontrados en el PDF (se aproximaron con su color
    /// dominante como sombreado de celda o párrafo).
    pub degradados: usize,
    /// Tarjetas de degradado emitidas como forma anclada detrás del
    /// texto (v0.43, punto 6b): un degradado con texto encima en una
    /// diapositiva es la caja de color de ese texto, no un sombreado.
    pub tarjetas_degradado: usize,
    /// Tarjetas de rectángulo sólido emitidas como forma anclada
    /// detrás del texto (v0.46, WF): como las de degradado, pero
    /// para `Relleno`s (la caja gris de la portada es un rectángulo
    /// sólido, no un degradado).
    pub tarjetas_relleno: usize,
    /// Dibujos de vectores rasterizados a PNG (v0.9).
    pub dibujos_rasterizados: usize,
    /// Dibujos rasterizados casi vacíos descartados (v0.21): su tinta
    /// ocupa menos del 0,1% de su caja (marcas de corte de imprenta);
    /// en el flujo solo añadían páginas en blanco.
    pub dibujos_vacios_descartados: usize,
    /// Rectángulos blancos en línea descartados (v0.21): invisibles
    /// sobre la página blanca; en el flujo solo ocupaban alto.
    pub formas_blancas_descartadas: usize,
    /// Párrafos, celdas o cuadros de texto cuyo texto claro (blanco o
    /// casi) se oscureció a negro porque no tenía fondo (v0.21).
    pub texto_claro_oscurecido: usize,
    /// Figuras recogidas en su columna lateral (v0.31): el rectángulo
    /// de color de la columna se suprimió y la figura y la leyenda
    /// quedaron estrechadas a su ancho con el mismo fondo.
    pub figuras_en_columna: usize,
    /// Figuras unidas a su pie con keepNext (v0.37): la imagen lleva
    /// keepNext para no partirse de su pie entre páginas.
    pub figuras_unidas_pie: usize,
    /// Fotos ancladas en su posición medida (v0.40): fotos lado a
    /// lado con texto o con otra foto que no cabe en una fila; se
    /// escribieron como wp:anchor en vez de en línea.
    pub figuras_ancladas: usize,
    /// Anclas de figura pasadas a relativas a su párrafo (v0.43,
    /// Trabajador B): formas e imágenes de figura que dejaron de
    /// anclarse a la página para anclarse a su párrafo portador.
    pub anclas_a_parrafo: usize,
    /// Huecos reservados tras las fotos ancladas a párrafo (v0.43,
    /// Trabajador B): espaciadores que dejan sitio en el flujo para
    /// que el pie y el cuerpo no se monten sobre las fotos.
    pub huecos_fotos: usize,
    /// (v0.80, R105) Espaciadores de figura reducidos porque el
    /// flujo ya pagaba su intervalo (tabla/imagen/etiquetas).
    pub huecos_ya_pagados: usize,
    /// (v0.81, R110) Espaciadores de arranque de página insertados:
    /// el hueco del primer bloque tras un salto forzado se paga con
    /// espaciador porque el «antes» tras salto se ignora.
    pub huecos_arranque: usize,
    /// Fondos anclados a párrafo re-anclados a su pie de figura
    /// (v0.47, WA): el fondo se mueve justo antes de su pie y su dy
    /// pasa a medirse desde el pie, para que LibreOffice no lo
    /// descoloque al refluir entre el portador del grupo y el pie.
    pub fondos_reanclados_a_pie: usize,
    /// Pies de figura anclados como cuadro de texto (v0.40): su y
    /// medida se solapaba con el texto lateral y ningún
    /// espacio-antes los podía subir a su sitio.
    pub pies_anclados: usize,
    /// Pies de figura partidos por etiquetas o por un cambio de
    /// sección que se unieron en un solo párrafo (v0.39).
    pub pies_unidos: usize,
    /// Fragmentos de 1–2 caracteres de solo símbolos (ˆ ˜ ✦) que se
    /// fusionaron con el párrafo normal vecino (v0.43, punto 4).
    pub fragmentos_fusionados: usize,
    /// Bandas de página (v0.35): rectángulos de color a sangre en la
    /// parte superior de la página (banda de capítulo) que se
    /// escribieron anclados a la página y detrás del texto.
    pub bandas_pagina: usize,
    /// Páginas de capítulo ajustadas (v0.35): banda a sangre + título
    /// sobre su borde inferior + cuerpo en columna angosta.
    pub paginas_capitulo: usize,
    /// Párrafos de panel impuesto con sangría izquierda medida
    /// (v0.47, WC): borde izquierdo común lejos del margen.
    pub sangrias_panel: usize,
    /// Formas nativas de Word (v0.10, regla híbrida): dibujos de
    /// vectores que eran figuras simples y se escribieron como
    /// DrawingML en vez de rasterizarse. Desglose por tipo.
    pub formas_nativas: usize,
    pub formas_lineas: usize,
    pub formas_rectangulos: usize,
    pub formas_triangulos: usize,
    pub formas_elipses: usize,
    /// (v0.66, R44) Formas libres custGeom (polilíneas/curvas).
    pub formas_libres: usize,
    /// Fragmentos de texto invisible descartados (Tr 3-7, v0.11).
    pub texto_invisible: usize,
    /// Superíndices y subíndices escritos (v0.11).
    pub superindices: usize,
    pub subindices: usize,
    /// Comentarios de anotaciones convertidos (v0.11).
    pub comentarios: usize,
    /// Resaltados de anotaciones convertidos (v0.11).
    pub resaltados: usize,
    /// Cuadros de texto escritos (v0.11).
    pub cuadros_texto: usize,
    /// Cuadros de texto flotantes descartados porque su texto ya vive
    /// en las celdas de tabla de la misma página (v0.48, W4-1).
    pub cuadros_duplicados_celda: usize,
    /// Rectángulos anclados con relleno descartados porque son el
    /// fondo de una fila de tabla sombreada del mismo color (v0.61,
    /// R14): la fila ya lleva ese fondo y la forma duplicada se
    /// salía de la tabla.
    pub fondos_duplicados_quitados: usize,
    /// El pie trae número de página y se escribió como campo PAGE
    /// (v0.11).
    pub pie_numero: bool,
    /// Líneas de encabezado repetido llevadas a una única parte
    /// header (v0.56, P0): 0 = no se detectó ningún bloque repetido.
    pub encabezado_repetido: usize,
    /// Líneas de pie repetido llevadas a una única parte footer
    /// (v0.56, P0): 0 = no se detectó ningún bloque repetido.
    pub pie_repetido: usize,
    /// Anotaciones sin equivalente en Word (v0.11).
    pub anotaciones_sin_equivalente: usize,
    /// Simplificaciones del modo limpio (v0.43): todas en 0 en modo
    /// fiel. Las cuenta `normalizar_modo_limpio` al reescribir los
    /// bloques; el reporte las muestra en el bloque «Simplificaciones
    /// del modo limpio».
    pub anclas_a_linea: usize,
    pub columnas_eliminadas: usize,
    pub espaciadores_eliminados: usize,
    pub capitulares_eliminadas: usize,
    pub bandas_eliminadas: usize,
    pub cuadros_desenvueltos: usize,
    pub fondos_pagina_a_linea: usize,
    pub saltos_eliminados: usize,
    pub avisos: Vec<String>,
}

#[cfg(test)]
mod pruebas_documento_logico {
    use super::*;
    use crate::lineas::{Corrida, VertAlign};

    fn corrida(texto: &str) -> Corrida {
        Corrida {
            texto: texto.to_string(),
            negrita: false,
            cursiva: false,
            subrayado: false,
            tachado: false,
            vert_align: VertAlign::Ninguno,
            resaltado: None,
            tamano: 12.0,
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

    #[test]
    fn celda_vacia_sin_texto() {
        let celda = Celda::vacia();
        assert!(!celda.tiene_texto());
        assert_eq!(celda.grid_span, 1);
    }

    #[test]
    fn celda_con_lineas_tiene_texto() {
        let mut celda = Celda::vacia();
        celda.lineas.push(vec![corrida("Hola")]);
        assert!(celda.tiene_texto());
        celda.lineas.push(vec![corrida("   ")]);
        assert!(celda.tiene_texto());
    }

    #[test]
    fn elemento_fila_de_imagen_mide() {
        let el = ElementoFila::de_imagen((3, 100.0, 50.0, None));
        assert!((el.ancho_pt() - 100.0).abs() < 0.001);
        assert!((el.alto_pt() - 50.0).abs() < 0.001);
        assert!((el.hueco_antes_pt() - 0.0).abs() < 0.001);
    }

    #[test]
    fn elemento_fila_fijar_hueco() {
        let mut el = ElementoFila::de_imagen((1, 80.0, 40.0, Some("fig".to_string())));
        el.fijar_hueco(5.0);
        assert!((el.hueco_antes_pt() - 5.0).abs() < 0.001);
    }

    #[test]
    fn reporte_reconstruccion_por_defecto_en_cero() {
        let rep = ReporteReconstruccion::default();
        assert_eq!(rep.parrafos, 0);
        assert_eq!(rep.tablas, 0);
        assert_eq!(rep.titulos, 0);
    }
}
