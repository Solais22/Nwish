//! Interprete de content streams de PDF (v0.42, M9).
//!
//! Codigo movido sin cambios desde `crate::pdf_entrada`; solo cambia
//! la visibilidad a `pub(crate)` (struct, campos y los dos metodos
//! que usa `pdf_entrada.rs`) y los imports.

use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;
use crate::pdf_entrada::{
    ClaseArtefacto, ConteosArtefacto, Degradado, DibujoVectorial, FormatoImagen, Fragmento,
    ImagenExtraida, LineaFina, ReglaHorizontal, ReglaVertical, Relleno, colapsar_espacios,
    es_operador_conocido, fuente_pendiente, mcid_de_pila, oc_visible_de_pila,
    tamano_mas_frecuente_doc, texto_de_array_palabras,
};
use crate::pdf_entrada_color::{
    EspacioColorResuelto, ExtGState, cmyk_a_rgb_f32, color_desde_sc, componentes_de,
    espacio_muestras, resolver_espacio_color,
};
use crate::pdf_entrada_filtros::{
    descomprimir_stream, diccionario_inline, es_blanco_pdf, es_delimitador_pdf, filtros_de,
    parametros_flate, pelar_filtros, saltar_hasta_ei,
};
use crate::pdf_entrada_texto::{
    EstadoTexto, InfoFuente, Matriz, Token, Tokenizador, aplicar, componer,
    fuente_por_defecto, identidad, invertir, leer_fuente, marcar_negrita_sintetica,
    resolver_fuente,
};
use crate::pdf_entrada_dibujos::{Trazo, clasificar_forma, dibujo_consumido};
use crate::pdf_entrada_imagenes::{decodificar_imagen, decodificar_imagen_datos};
use crate::pdf_reparacion::{dict_get, nombre_a_str, resolver};

/// Cota global de memoria (v0.95, R150; punto 9 de la auditoría
/// v0.86). Qué pasa: un stream diminuto puede expandirse a millones
/// de operadores `(a) Tj` y cada uno materializa un `Fragmento`
/// (la auditoría midió 5,9 GB; nuestro sintético de 3 millones
/// aborta por asignación con RSS de 2,1 GB en v0.94). Por qué: el
/// tope de 512 MB por stream descomprimido acota los bytes de
/// entrada, no los elementos que el intérprete genera con ellos.
/// La cota cuenta elementos generados (fragmentos, imágenes,
/// reglas, rellenos, líneas, degradados, dibujos, segmentos del
/// trazado y entradas de las pilas de estado) por página y por
/// documento, más los bytes de texto de los fragmentos del
/// documento. Al alcanzarla se deja de procesar el resto de la
/// página y la degradación se declara en el reporte (E009) y en
/// el denominador del verificador: nunca silencio ni OOM. Los
/// topes quedan muy por encima de un documento legítimo denso:
/// la página más densa de los seis documentos de control genera
/// 1.724 elementos y el documento más pesado 11.285 en total, y
/// una página sintética densa de 4.000 fragmentos no se degrada.
/// El tope por página también acota el tiempo: la reconstrucción
/// de 10.000 fragmentos en un mismo renglón tarda ~17 s medidos
/// (crece cuadrático), así que un tope mayor dejaría la bomba
/// viva como cuelgue aunque la memoria quedara acotada.
pub(crate) const MAX_ELEMENTOS_PAGINA: usize = 10_000;
/// Puntos de trazado/polilínea por página: el detalle vectorial
/// legítimo (un mapa, un logo) trae muchos más puntos que
/// elementos estructurados, así que lleva su propio tope.
pub(crate) const MAX_PUNTOS_PAGINA: usize = 100_000;
pub(crate) const MAX_ELEMENTOS_DOCUMENTO: usize = 1_000_000;
pub(crate) const MAX_TEXTO_DOCUMENTO: usize = 16_000_000;
/// Texto acumulado por un solo operador Tj/TJ: una línea legítima
/// mide miles de caracteres, no cientos de miles.
pub(crate) const MAX_TEXTO_OPERADOR: usize = 262_144;
/// Form XObjects anidados: un formulario que se invoca a sí mismo
/// (directa o indirectamente) no debe agotar la pila del proceso.
pub(crate) const MAX_FORMAS_ANIDADAS: usize = 32;
/// Bytes de imagen retenidos en todo el documento (R150): un
/// `Do` repetido sobre la misma imagen grande clona sus datos en
/// cada colocación; el tope por stream no acota la suma.
pub(crate) const MAX_BYTES_IMAGEN_DOCUMENTO: usize = 512 * 1024 * 1024;

pub(crate) struct Interprete<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) estado: EstadoTexto,
    pub(crate) fuentes: HashMap<String, InfoFuente>,
    /// Mapeos de fuente aplicados dentro de Form XObjects (v0.43,
    /// punto 13): (familia original del PDF, gemela métrica escrita
    /// en el .docx). Se acumula al salir de cada formulario y NO se
    /// restaura con las fuentes de la página: un formulario fusiona
    /// sus fuentes sobre las de la página y las restaura al salir,
    /// así que un mapeo que solo vive dentro de un formulario (la
    /// GillSans del Cosmos) se perdía antes de llegar al reporte de
    /// conversión. `leer_pagina` lo vuelca en `fuentes_mapeadas`
    /// junto a los de la página.
    pub(crate) fuentes_mapeadas: Vec<(String, String)>,
    pub(crate) xobjects: HashMap<String, lopdf::ObjectId>,
    /// Propiedades de capa de la página (/Properties, v0.15):
    /// nombre -> id del dict de la propiedad (OCG u OCMD).
    pub(crate) propiedades_oc_id: HashMap<String, lopdf::ObjectId>,
    /// Dicts de propiedades resueltos (v0.15): nombre -> dict (OCG u
    /// OCMD), para las propiedades en línea sin referencia.
    pub(crate) propiedades_oc_dict: HashMap<String, Dictionary>,
    /// Visibilidad de cada capa OCG (id -> visible), del catálogo
    /// (v0.15, Paquete C).
    pub(crate) ocg_visible: HashMap<lopdf::ObjectId, bool>,
    /// Pila de grupos de capa (v0.15): true si el BDC que se abrió es
    /// una capa oculta; cada EMC desapila. Paralela a pila_marcado.
    pub(crate) pila_oc: Vec<bool>,
    /// Nº de grupos de capa oculta abiertos (v0.15): >0 = el contenido
    /// actual está en una capa oculta y no se extrae.
    pub(crate) oc_oculto: usize,
    /// Fragmentos e imágenes descartados por estar en capas ocultas.
    pub(crate) ocultos: usize,
    /// Propiedades de contenido marcado de la página (/Properties):
    /// nombre -> MCID (v0.14). Los BDC con nombre buscan aquí su MCID.
    pub(crate) propiedades: HashMap<String, u32>,
    /// Propiedades de artefacto con nombre (/Properties, v0.87
    /// R135): nombre -> clase leída de /Type y /Subtype, para los
    /// `/Artifact /Nombre BDC` sin dict en línea.
    pub(crate) propiedades_artefacto: HashMap<String, ClaseArtefacto>,
    /// Conteos de artefactos de la página (v0.87, R135): lo
    /// conservado por ser encabezado/pie y lo descartado por clase.
    pub(crate) artefactos: ConteosArtefacto,
    /// Sombreados de los recursos (nombre -> color dominante).
    pub(crate) sombreados: HashMap<String, (u8, u8, u8)>,
    /// Patrones de sombreado de los recursos (nombre -> color dominante).
    pub(crate) patrones: HashMap<String, (u8, u8, u8)>,
    /// Espacios de color de /Resources /ColorSpace (nombre -> espacio
    /// resuelto, v0.17): los que usa `cs` para el color del texto.
    pub(crate) espacios_color: HashMap<String, EspacioColorResuelto>,
    /// Estados gráficos extendidos de /Resources /ExtGState (nombre ->
    /// estado, v0.17): los que usa `gs` para la transparencia.
    pub(crate) extgstates: HashMap<String, ExtGState>,
    /// Usos de un modo de fusión distinto de Normal (BM, v0.17): se
    /// aproximan como Normal y se avisan en el reporte.
    pub(crate) avisos_fusion: usize,
    /// Usos de una máscara de suavizado (SMask, v0.17): se ignoran y
    /// se avisan en el reporte.
    pub(crate) avisos_mascara: usize,
    /// Color dominante del patrón de relleno vigente (por `scn`),
    /// si el relleno actual es un patrón de sombreado.
    pub(crate) patron_actual: Option<(u8, u8, u8)>,
    /// Caja del trazado de recorte vigente (W), en coordenadas de
    /// página (y hacia arriba): el degradado de `sh` se pinta dentro
    /// de ella. None = toda la página.
    pub(crate) clip_bbox: Option<(f32, f32, f32, f32)>,
    /// Pila de cajas de recorte guardadas por `q` (se restaura con `Q`).
    pub(crate) pila_clip: Vec<Option<(f32, f32, f32, f32)>>,
    /// Ancho de la página en puntos.
    pub(crate) ancho_pagina: f32,
    pub(crate) alto_pagina: f32,
    pub(crate) fragmentos: Vec<Fragmento>,
    pub(crate) imagenes: Vec<ImagenExtraida>,
    pub(crate) imagenes_fallidas: Vec<String>,
    pub(crate) sin_decodificar: usize,
    /// Fragmentos de texto invisible descartados (Tr 3-7, v0.11).
    pub(crate) invisibles: usize,
    /// El contenido se cortó por el límite de tokens (v0.12, guarda
    /// contra bucles infinitos en content streams dañados).
    pub(crate) contenido_truncado: bool,
    /// Palabras sueltas (v0.28): nombres de operador desconocido que
    /// llegan como Token::Palabra. En un PDF válido son operadores que
    /// el motor no maneja (d, J, j, M, ri, i, BX, EX, MP, DP) y se
    /// descartan con la pila al llegar el siguiente operador conocido;
    /// en un archivo con el operador de texto roto (p. ej. falta el
    /// paréntesis de apertura: "Hello PDF-world!) Tj") las palabras
    /// del texto llegan aquí y el Tj siguiente las muestra unidas con
    /// espacios. Tope 16; se vacía en cada operador conocido.
    pub(crate) palabras_sueltas: Vec<String>,
    /// Algún fragmento de la página se extrajo con la fuente por
    /// defecto (v0.28): la página no traía ninguna fuente legible.
    /// La página no cuenta como "llena" para el reintento de
    /// reparación (v0.17): la reparación puede recuperar las fuentes
    /// reales (y con ellas imágenes y demás contenido que la carga
    /// estricta no vio).
    pub(crate) uso_fuente_defecto: bool,
    /// Último tamaño Tf válido de este mismo content stream (v0.30):
    /// tamaño de reserva (a) para un Tf sin tamaño válido. Se
    /// reinicia al entrar en un Form XObject (otro stream).
    pub(crate) ultimo_tam_tf: Option<f32>,
    /// Ids de objeto de las páginas del documento (v0.30): el escaneo
    /// perezoso del tamaño más frecuente las recorre.
    pub(crate) paginas_doc: Vec<lopdf::ObjectId>,
    /// Tamaño Tf válido más frecuente del documento, calculado una
    /// sola vez y solo si un Tf roto lo necesita (v0.30): None = aún
    /// no calculado; Some(None) = calculado y ningún stream trae un
    /// Tf válido.
    pub(crate) tamano_frecuente_doc: Option<Option<f32>>,
    /// Tamaños de fuente usados como reserva para un Tf sin tamaño
    /// válido en esta página (v0.30): se avisan en el reporte.
    pub(crate) tamano_fuente_reserva: Vec<f32>,
    /// Trazado actual (segmentos en coordenadas de página, y hacia arriba).
    pub(crate) trazado: Vec<Trazo>,
    /// Punto actual del trazado y comienzo del subtrazado (para `h`).
    pub(crate) punto_actual: Option<(f32, f32)>,
    pub(crate) inicio_subtrazado: Option<(f32, f32)>,
    /// Segmentos horizontales dibujados (bordes de tabla, fondos de celda).
    pub(crate) reglas_horizontales: Vec<ReglaHorizontal>,
    /// Segmentos verticales dibujados (bordes de columna de tabla).
    pub(crate) reglas_verticales: Vec<ReglaVertical>,
    /// Rectángulos de color dibujados (fondos reales de celda/banda).
    pub(crate) rellenos: Vec<Relleno>,
    /// La página trae un rectángulo de color que cubre (casi) toda la
    /// página: fondo de diapositiva o de lienzo. Puede ser blanco
    /// (los blancos no se registran en `rellenos`, pero el rectángulo
    /// existe y marca que la página se dibujó como un lienzo, no como
    /// un documento de texto).
    pub(crate) fondo_pagina_completa: bool,
    /// Líneas finas horizontales (subrayados y tachados).
    pub(crate) lineas_finas: Vec<LineaFina>,
    /// Degradados pintados en la página (color dominante aproximado).
    pub(crate) degradados: Vec<Degradado>,
    /// Dibujos de vectores de la página (v0.9).
    pub(crate) dibujos: Vec<DibujoVectorial>,
    /// Contador de orden de dibujo: cada fragmento y cada imagen toma el
    /// siguiente número al dibujarse, en el orden del content stream.
    pub(crate) contador_orden: u32,
    /// Contador de imágenes inline BI/ID/EI (v0.18): cada una recibe
    /// un id de objeto sintético único (u32::MAX - n, 0) para que la
    /// deduplicación por id no las confunda entre sí.
    pub(crate) contador_inline: u32,
    /// Cota de memoria alcanzada en esta página (v0.95, R150): se
    /// dejó de procesar el resto del contenido y se declara.
    pub(crate) cota_excedida: bool,
    /// Elementos ya generados por las páginas anteriores (v0.95,
    /// R150): la cota de documento es global, no por página.
    pub(crate) elementos_previos: usize,
    /// Bytes de texto ya generados por las páginas anteriores.
    pub(crate) texto_previo: usize,
    /// Bytes de texto de los fragmentos de esta página.
    pub(crate) texto_pagina: usize,
    /// Profundidad actual de Form XObjects anidados (R150).
    pub(crate) profundidad_formas: usize,
    /// Puntos de polilínea ya retenidos en dibujos de esta página
    /// (R150): un trazado pintado pasa a dibujo y su trazado se
    /// vacía, así que los puntos retenidos cuentan aparte.
    pub(crate) puntos_dibujos: usize,
    /// Bytes de imagen ya retenidos (páginas anteriores / esta).
    pub(crate) bytes_imagenes_previos: usize,
    pub(crate) bytes_imagenes_pagina: usize,
}

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_dibujos`.

impl<'a> Interprete<'a> {
    /// Siguiente número de orden de dibujo (0, 1, 2, ...).
    fn siguiente_orden(&mut self) -> u32 {
        let n = self.contador_orden;
        self.contador_orden += 1;
        n
    }

    /// MCID del bloque de contenido marcado vigente (v0.14): el último
    /// de la pila que no es None; None si no hay bloque marcado.
    fn mcid_actual(&self) -> Option<u32> {
        self.estado
            .pila_marcado
            .iter()
            .rev()
            .find_map(|m| *m)
    }

    /// Clase de artefacto vigente (v0.87, R135): la del bloque
    /// /Artifact más interior abierto; None si el texto no está en
    /// ningún artefacto. Un bloque no-artefacto anidado dentro de
    /// un artefacto no cambia la clase, y un artefacto anidado en
    /// otro manda con la suya mientras dura.
    fn clase_artefacto_actual(&self) -> Option<ClaseArtefacto> {
        self.estado
            .pila_artefacto
            .iter()
            .rev()
            .find_map(|c| *c)
    }

    /// Registra un fragmento de texto ya extraído según la clase de
    /// artefacto vigente al dibujarse (v0.87, R135): encabezado/pie
    /// declarados se conservan marcados en el fragmento; el resto
    /// de clases se descarta pero se cuenta (fragmentos y palabras)
    /// para el reporte y el denominador del verificador. El
    /// fragmento de solo espacios no cuenta como contenido ni como
    /// descarte: es un espacio de palabra.
    /// Elementos generados en esta página (v0.95, R150): todo lo
    /// que el intérprete materializa y puede crecer sin cota con
    /// un stream de operadores repetidos.
    fn elementos_pagina(&self) -> usize {
        self.fragmentos.len()
            + self.imagenes.len()
            + self.imagenes_fallidas.len()
            + self.reglas_horizontales.len()
            + self.reglas_verticales.len()
            + self.rellenos.len()
            + self.lineas_finas.len()
            + self.degradados.len()
            + self.dibujos.len()
            + self.estado.pila_ctm.len()
            + self.estado.pila_marcado.len()
            + self.estado.pila_artefacto.len()
            + self.pila_oc.len()
            + self.pila_clip.len()
    }

    /// true si la cota de memoria (R150) ya se alcanzó o se
    /// alcanza con los elementos actuales; marca la degradación.
    fn cota_alcanzada(&mut self) -> bool {
        if self.cota_excedida {
            return true;
        }
        let elementos = self.elementos_pagina();
        let puntos = self.trazado.len() + self.puntos_dibujos;
        if elementos >= MAX_ELEMENTOS_PAGINA
            || puntos >= MAX_PUNTOS_PAGINA
            || self.elementos_previos + elementos + puntos >= MAX_ELEMENTOS_DOCUMENTO
            || self.texto_previo + self.texto_pagina >= MAX_TEXTO_DOCUMENTO
        {
            self.cota_excedida = true;
            return true;
        }
        false
    }

    fn registrar_fragmento(&mut self, clase: Option<ClaseArtefacto>, frag: Fragmento) {
        // Cota de memoria (v0.95, R150): alcanzado el tope, el
        // fragmento no se materializa; la degradación ya quedó
        // marcada y se declara en el reporte.
        if self.cota_alcanzada() {
            return;
        }
        if let Some(clase) = clase {
            if !frag.texto.trim().is_empty() {
                let palabras = frag.texto.split_whitespace().count();
                self.artefactos.registrar(clase, palabras);
            }
            if !clase.conserva() {
                return;
            }
        }
        self.texto_pagina += frag.texto.len();
        self.fragmentos.push(frag);
    }

    pub(crate) fn ejecutar(&mut self, contenido: &[u8]) {
        let mut tok = Tokenizador::nuevo(contenido);
        let mut pila: Vec<Token> = Vec::new();
        // Guarda contra bucles infinitos (v0.12): un tokenizador correcto
        // nunca produce más tokens que bytes tiene el contenido (cada
        // token consume al menos un byte), así que si se supera el límite
        // el contenido está dañado o es patológico: se corta y se avisa
        // en vez de colgar la conversión para siempre.
        let limite_tokens = contenido.len() + 1024;
        let mut n_tokens = 0usize;
        while let Some(t) = tok.siguiente() {
            // Cota de memoria (v0.95, R150): si ya se alcanzó (en
            // esta página o en un Form XObject), no se procesa el
            // resto del contenido. Un token recortado por el
            // tokenizador (cadena/arreglo/anidamiento enormes)
            // también es degradación declarada.
            if tok.truncado {
                self.cota_excedida = true;
            }
            if self.cota_excedida {
                break;
            }
            n_tokens += 1;
            if n_tokens > limite_tokens {
                self.contenido_truncado = true;
                break;
            }
            match t {
                Token::Palabra(op) => {
                    if op == "BI" {
                        // Imagen inline: el diccionario y los datos se
                        // leen en crudo del content stream (v0.18).
                        self.palabras_sueltas.clear();
                        pila.clear();
                        self.ejecutar_imagen_inline(&mut tok);
                    } else if es_operador_conocido(&op) {
                        // Los operadores de texto (Tj, TJ, ', ") consumen
                        // el búfer de palabras sueltas si no traen su
                        // propio operando de cadena (v0.28); cualquier
                        // otro operador conocido lo vacía.
                        if !matches!(op.as_str(), "Tj" | "TJ" | "'" | "\"") {
                            self.palabras_sueltas.clear();
                        }
                        self.ejecutar_operador(&op, &mut pila);
                        pila.clear();
                        // Cota de memoria (R150): un operador puede
                        // generar muchos elementos de golpe (pintar
                        // un trazado, q/BDC repetidos); se comprueba
                        // tras cada operador y se corta la página.
                        if self.cota_alcanzada() {
                            break;
                        }
                    } else {
                        // Operador desconocido (v0.28): en un PDF válido
                        // son operadores que el motor no maneja (d, J, j,
                        // M, ri, i, BX, EX, MP, DP) y se descartan; en un
                        // archivo con el texto roto pueden ser las
                        // palabras del texto, que el Tj siguiente
                        // recupera. La pila se vacía como siempre.
                        if self.palabras_sueltas.len() < 16 {
                            self.palabras_sueltas.push(op);
                        }
                        pila.clear();
                    }
                }
                otro => {
                    // Cota de memoria (R150): operandos sin operador
                    // (`1 1 1 1 ...`) no deben crecer sin tope; un
                    // operador legítimo trae unos pocos operandos.
                    if pila.len() >= 4096 {
                        self.cota_excedida = true;
                        break;
                    }
                    pila.push(otro)
                }
            }
        }
        if tok.truncado {
            self.cota_excedida = true;
        }
    }

    /// Registra como líneas finas los rectángulos finos dibujados
    /// como polígono cerrado (m/l/h/f) en vez de con `re` (v0.18):
    /// sus bordes superior e inferior son dos segmentos horizontales
    /// paralelos a 0.3-2.0 pt (los mismos umbrales del brazo
    /// Trazo::Rect). Solo se registra el borde superior (desde
    /// arriba): el inferior cae fuera de la ventana de subrayado de
    /// la reconstrucción. Un rectángulo alto (resaltado, fondo) tiene
    /// sus bordes a más de 2 pt y no se registra.
    fn registrar_rectangulos_finos_como_lineas(&mut self) {
        // Segmentos horizontales largos del trazado: (x0, x1, y) en
        // coordenadas de página (y hacia arriba). Los tramos
        // colineales contiguos se fusionan: el productor parte el
        // borde en varios segmentos y cada tramo por separado no
        // cubriría el 50% del fragmento que subraya.
        let mut horiz: Vec<(f32, f32, f32)> = Vec::new();
        for t in &self.trazado {
            if let Trazo::Linea((x0, y0), (x1, y1)) = t {
                if (y1 - y0).abs() <= 0.5 && (x1 - x0).abs() >= 8.0 {
                    horiz.push((x0.min(*x1), x0.max(*x1), *y0));
                }
            }
        }
        horiz.sort_by(|a, b| {
            a.2.partial_cmp(&b.2)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut fusionados: Vec<(f32, f32, f32)> = Vec::new();
        for (x0, x1, y) in horiz {
            if let Some(ult) = fusionados.last_mut() {
                if (ult.2 - y).abs() <= 0.5 && x0 - ult.1 <= 1.0 && x0 >= ult.0 - 1.0 {
                    ult.1 = ult.1.max(x1);
                    continue;
                }
            }
            fusionados.push((x0, x1, y));
        }
        let horiz = fusionados;
        if horiz.len() > 500 {
            return;
        }
        let (r, g, b) = self.estado.color_texto;
        let color = (
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        );
        for (x0, x1, y) in &horiz {
            let ancho = x1 - x0;
            // Borde paralelo a 0.3-2.0 pt con solape en x >= 80%.
            let mut grosor: Option<f32> = None;
            for (ox0, ox1, oy) in &horiz {
                let d = (oy - y).abs();
                if d >= 0.3 && d <= 2.0 {
                    let solape = ox1.min(*x1) - ox0.max(*x0);
                    if solape >= 0.8 * ancho {
                        grosor = Some(d);
                        break;
                    }
                }
            }
            let Some(g) = grosor else {
                continue;
            };
            // Solo el borde superior (desde arriba): no hay ningún
            // borde paralelo por encima de él (mayor y en PDF).
            let hay_encima = horiz.iter().any(|(ox0, ox1, oy)| {
                (oy - y) >= 0.3
                    && (oy - y) <= 2.0
                    && ox1.min(*x1) - ox0.max(*x0) >= 0.8 * ancho
            });
            if hay_encima {
                continue;
            }
            self.lineas_finas.push(LineaFina {
                x0: *x0,
                y: self.alto_pagina - y,
                x1: *x1,
                grosor: g,
                color,
            });
        }
    }

    /// Convierte el trazado actual en reglas horizontales y lo vacía.
    /// Solo se registra al pintar (S/f/B...); un trazado de recorte
    /// (`re W* n`) no pinta y no deja reglas. Cuando la operación pinta
    /// con relleno (f/B...), los rectángulos de color se guardan además
    /// como rellenos reales, para reproducir el fondo de las celdas.
    fn pintar_trazado(&mut self, con_trazo: bool, con_relleno: bool) {
        // Capa oculta (v0.15): el trazado no deja reglas, rellenos ni
        // dibujos; se limpia como siempre para no contaminar el siguiente.
        if self.oc_oculto > 0 {
            self.trazado.clear();
            self.punto_actual = None;
            self.inicio_subtrazado = None;
            return;
        }
        // Transparencia (v0.17, Paquete D): un trazado sin trazo
        // visible ni relleno visible no deja nada (ni relleno, ni
        // dibujo, ni reglas). El trazo de una línea solo se ve por el
        // trazo; el relleno de un rectángulo, por el relleno.
        let trazo_visible = con_trazo && self.estado.alfa_trazo > 0.0;
        let relleno_visible = con_relleno && self.estado.alfa_relleno > 0.0;
        if !trazo_visible && !relleno_visible {
            self.trazado.clear();
            self.punto_actual = None;
            self.inicio_subtrazado = None;
            return;
        }
        // Candidato a dibujo de vectores (v0.9, regla híbrida en v0.10):
        // el trazado tal cual se pintó, antes de clasificarlo. La
        // exclusión de los trazos ya consumidos (regla, subrayado,
        // relleno, fondo) ya no es por forma (diagonal) sino por
        // consumo real: se hace al final de la página, con las reglas
        // y el texto completos (ver filtrar_dibujos_consumidos).
        // Rectángulos finos dibujados como polígono cerrado (m/l/h/f)
        // en vez de con `re` (v0.18): sus bordes superior e inferior
        // son dos segmentos horizontales paralelos a 0.3-2.0 pt, igual
        // que un `re` fino: se registran como línea fina (subrayado)
        // aunque no haya trazo. Solo cuando el trazo no es visible
        // (con trazo, el brazo de Trazo::Linea ya los registra).
        if relleno_visible && !trazo_visible {
            self.registrar_rectangulos_finos_como_lineas();
        }
        let dibujo = self.dibujo_desde_trazado(trazo_visible, relleno_visible);
        // (v0.92, R141) Borde medido al pintar: color y grosor del
        // trazo, para que la rejilla de la tabla salga con el color y
        // el grosor del PDF y no con el gris fijo del escritor.
        let rgb = |c: (f32, f32, f32)| {
            (
                (c.0.clamp(0.0, 1.0) * 255.0).round() as u8,
                (c.1.clamp(0.0, 1.0) * 255.0).round() as u8,
                (c.2.clamp(0.0, 1.0) * 255.0).round() as u8,
            )
        };
        let color_trazo = rgb(self.estado.color_trazo);
        let color_relleno = rgb(self.estado.color_texto);
        let grosor_trazo = self.estado.ancho_linea.max(0.1);
        for trazo in &self.trazado {
            match trazo {
                Trazo::Linea((x0, y0), (x1, y1)) => {
                    if trazo_visible
                        && (y1 - y0).abs() <= 0.5
                        && (x1 - x0).abs() >= 8.0
                    {
                        // Línea horizontal: posible subrayado o tachado.
                        // Se registra además de como regla de tabla: la
                        // reconstrucción la empareja con el fragmento
                        // que tiene justo encima o cruzando su mitad.
                        let (r, g, b) = self.estado.color_trazo;
                        self.lineas_finas.push(LineaFina {
                            x0: x0.min(*x1),
                            y: self.alto_pagina - y0.max(*y1),
                            x1: x0.max(*x1),
                            grosor: self.estado.ancho_linea.max(0.1),
                            color: (
                                (r * 255.0).round() as u8,
                                (g * 255.0).round() as u8,
                                (b * 255.0).round() as u8,
                            ),
                        });
                    }
                    if trazo_visible && (y1 - y0).abs() <= 0.5 && (x1 - x0).abs() >= 40.0 {
                        let y_sup = self.alto_pagina - y0.max(*y1);
                        self.reglas_horizontales.push(ReglaHorizontal {
                            y: y_sup,
                            x0: x0.min(*x1),
                            x1: x0.max(*x1),
                            color: Some(color_trazo),
                            grosor_pt: grosor_trazo,
                        });
                    } else if trazo_visible
                        && (x1 - x0).abs() <= 0.5
                        && (y1 - y0).abs() >= 10.0
                    {
                        self.reglas_verticales.push(ReglaVertical {
                            x: *x0,
                            y0: self.alto_pagina - y0.max(*y1),
                            y1: self.alto_pagina - y0.min(*y1),
                            color: Some(color_trazo),
                            grosor_pt: grosor_trazo,
                        });
                    }
                }
                Trazo::Rect(x0, y0, x1, y1) => {
                    let ancho = (x1 - x0).abs();
                    let alto = (y1 - y0).abs();
                    if ancho < 40.0 && alto < 10.0 {
                        // Rectángulo pequeño: si es fino y ancho, es una
                        // línea (subrayado de Skia/Chrome), no un borde.
                        // Con trazo (S) el color es el de trazo; con
                        // relleno (f), el de relleno.
                        if (trazo_visible || relleno_visible)
                            && alto >= 0.3
                            && alto <= 2.0
                            && ancho >= 8.0
                        {
                            let (r, g, b) = if con_relleno {
                                self.estado.color_texto
                            } else {
                                self.estado.color_trazo
                            };
                            self.lineas_finas.push(LineaFina {
                                x0: *x0,
                                y: self.alto_pagina - *y1,
                                x1: *x1,
                                grosor: alto,
                                color: (
                                    (r * 255.0).round() as u8,
                                    (g * 255.0).round() as u8,
                                    (b * 255.0).round() as u8,
                                ),
                            });
                        }
                        continue;
                    }
                    // Rectángulo fino: es una línea; rectángulo alto: sus
                    // bordes superior e inferior son límites de fila y sus
                    // bordes izquierdo y derecho son límites de columna.
                    let y_sup = self.alto_pagina - *y1;
                    let y_inf = self.alto_pagina - *y0;
                    // Un rectángulo fino y ancho (subrayado) se registra
                    // como línea fina aunque no quepa en el caso pequeño.
                    if (trazo_visible || relleno_visible)
                        && alto >= 0.3
                        && alto <= 2.0
                        && ancho >= 8.0
                    {
                        let (r, g, b) = if con_relleno {
                            self.estado.color_texto
                        } else {
                            self.estado.color_trazo
                        };
                        self.lineas_finas.push(LineaFina {
                            x0: *x0,
                            y: y_sup,
                            x1: *x1,
                            grosor: alto,
                            color: (
                                (r * 255.0).round() as u8,
                                (g * 255.0).round() as u8,
                                (b * 255.0).round() as u8,
                            ),
                        });
                    }
                    // Relleno real con color: fondo de celda/banda. No se
                    // registran los blancos (son "sin relleno") ni las
                    // líneas finas (subrayados, bordes). Si el relleno
                    // vigente es un patrón de sombreado, el rectángulo
                    // es un degradado: se registra como tal y no como
                    // relleno sólido (su color no es el de relleno).
                    if relleno_visible && ancho >= 8.0 && alto >= 4.0 {
                        // Rectángulo de página completa (de cualquier
                        // color, blanco incluido): la página se dibujó
                        // como un lienzo/diapositiva.
                        if ancho >= 0.8 * self.ancho_pagina
                            && alto >= 0.8 * self.alto_pagina
                        {
                            self.fondo_pagina_completa = true;
                        }
                        if let Some(color) = self.patron_actual {
                            self.degradados.push(Degradado {
                                x0: *x0,
                                y0: y_sup,
                                x1: *x1,
                                y1: y_inf,
                                color,
                            });
                        } else {
                            let (r, g, b) = self.estado.color_texto;
                            if r < 0.97 || g < 0.97 || b < 0.97 {
                                self.rellenos.push(Relleno {
                                    x0: *x0,
                                    y0: y_sup,
                                    x1: *x1,
                                    y1: y_inf,
                                    color: (
                                        (r * 255.0).round() as u8,
                                        (g * 255.0).round() as u8,
                                        (b * 255.0).round() as u8,
                                    ),
                                    rect_original: None,
                                });
                            }
                        }
                    }
                    // (v0.92, R141) Qué borde medido lleva cada arista
                    // del rectángulo: si hay trazo visible, el del
                    // trazo; si solo hay relleno y el rectángulo es
                    // FINO en esa orientación (<=2 pt), el borde se
                    // dibujó como relleno (Skia/Chrome) y manda su
                    // color con su espesor; un rectángulo de fondo
                    // grande solo aporta geometría (None/0): su
                    // relleno es sombreado de celda, no un borde, y
                    // teñir la rejilla con él inventaría el color.
                    let borde_h = if trazo_visible {
                        (Some(color_trazo), grosor_trazo)
                    } else if relleno_visible && alto <= 2.0 {
                        (Some(color_relleno), alto.max(0.1))
                    } else {
                        (None, 0.0)
                    };
                    let borde_v = if trazo_visible {
                        (Some(color_trazo), grosor_trazo)
                    } else if relleno_visible && ancho <= 2.0 {
                        (Some(color_relleno), ancho.max(0.1))
                    } else {
                        (None, 0.0)
                    };
                    if (trazo_visible || relleno_visible) && ancho >= 40.0 {
                        self.reglas_horizontales.push(ReglaHorizontal {
                            y: y_sup,
                            x0: *x0,
                            x1: *x1,
                            color: borde_h.0,
                            grosor_pt: borde_h.1,
                        });
                        if alto > 1.5 {
                            self.reglas_horizontales.push(ReglaHorizontal {
                                y: y_inf,
                                x0: *x0,
                                x1: *x1,
                                color: borde_h.0,
                                grosor_pt: borde_h.1,
                            });
                        }
                    }
                    if (trazo_visible || relleno_visible) && alto >= 10.0 {
                        for x in [*x0, *x1] {
                            self.reglas_verticales.push(ReglaVertical {
                                x,
                                y0: y_sup,
                                y1: y_inf,
                                color: borde_v.0,
                                grosor_pt: borde_v.1,
                            });
                        }
                    }
                }
            }
        }
        self.trazado.clear();
        self.punto_actual = None;
        self.inicio_subtrazado = None;
        if let Some(d) = dibujo {
            // Cota de memoria (R150): los puntos retenidos cuentan
            // como elementos aunque el trazado se vacíe al pintar.
            self.puntos_dibujos += d.polilineas.iter().map(|p| p.len()).sum::<usize>();
            self.dibujos.push(d);
        }
    }

    /// Extrae el trazado actual como dibujo de vectores (v0.9, regla
    /// híbrida en v0.10), o None si es ruido. La caja y las polilíneas
    /// quedan en coordenadas locales (origen en la esquina
    /// superior-izquierda de la caja, y hacia abajo), listas para
    /// rasterizar o para clasificar como forma nativa. Que el trazado
    /// ya esté consumido como regla, línea fina, relleno o fondo NO se
    /// decide aquí (al pintar aún no están las reglas ni el texto
    /// completos): lo decide filtrar_dibujos_consumidos al final de
    /// la página.
    fn dibujo_desde_trazado(
        &mut self,
        con_trazo: bool,
        con_relleno: bool,
    ) -> Option<DibujoVectorial> {
        if self.trazado.is_empty() {
            return None;
        }
        // Caja del trazado (coordenadas de página, y hacia arriba).
        let mut x0 = f32::INFINITY;
        let mut y0 = f32::INFINITY;
        let mut x1 = f32::NEG_INFINITY;
        let mut y1 = f32::NEG_INFINITY;
        for t in &self.trazado {
            let (a, b, c, d) = match t {
                Trazo::Linea((px0, py0), (px1, py1)) => (*px0, *py0, *px1, *py1),
                Trazo::Rect(rx0, ry0, rx1, ry1) => (*rx0, *ry0, *rx1, *ry1),
            };
            x0 = x0.min(a).min(c);
            y0 = y0.min(b).min(d);
            x1 = x1.max(a).max(c);
            y1 = y1.max(b).max(d);
        }
        let (ancho, alto) = (x1 - x0, y1 - y0);
        // Manchas menores de 2×2 pt son ruido (puntos de viñeta y
        // similares, que además suelen ser glifos, no trazados).
        if ancho < 2.0 && alto < 2.0 {
            return None;
        }
        // Subcaminos: se corta uno nuevo cuando el segmento no continúa
        // el anterior. Un rectángulo es un subcamino cerrado de 5 puntos.
        let mut polilineas: Vec<Vec<(f32, f32)>> = Vec::new();
        for t in &self.trazado {
            match t {
                Trazo::Linea(a, b) => {
                    let continua = polilineas
                        .last()
                        .and_then(|p| p.last())
                        .map(|u| (u.0 - (a.0 - x0)).abs() <= 0.01 && (u.1 - (y1 - a.1)).abs() <= 0.01)
                        .unwrap_or(false);
                    let pa = (a.0 - x0, y1 - a.1);
                    let pb = (b.0 - x0, y1 - b.1);
                    if continua {
                        polilineas.last_mut().unwrap().push(pb);
                    } else {
                        polilineas.push(vec![pa, pb]);
                    }
                }
                Trazo::Rect(rx0, ry0, rx1, ry1) => {
                    polilineas.push(vec![
                        (*rx0 - x0, y1 - *ry0),
                        (*rx1 - x0, y1 - *ry0),
                        (*rx1 - x0, y1 - *ry1),
                        (*rx0 - x0, y1 - *ry1),
                        (*rx0 - x0, y1 - *ry0),
                    ]);
                }
            }
        }
        let (r, g, b) = self.estado.color_trazo;
        let (fr, fg, fb) = self.estado.color_texto;
        let rgb = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let forma = clasificar_forma(&polilineas);
        Some(DibujoVectorial {
            x: x0,
            y: self.alto_pagina - y1,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (rgb(r), rgb(g), rgb(b)),
            grosor_pt: self.estado.ancho_linea.max(0.25),
            con_trazo,
            color_relleno: if con_relleno {
                Some((rgb(fr), rgb(fg), rgb(fb)))
            } else {
                None
            },
            con_relleno,
            forma,
            polilineas,
            orden: self.siguiente_orden(),
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
            punteado: if con_trazo {
                self.estado.patron_punteado
            } else {
                None
            },
        })
    }

    /// Consumo real (v0.10): elimina de `self.dibujos` los trazados
    /// que ya quedaron como otra cosa: fondo de página, relleno de
    /// celda/banda, degradado, subrayado/tachado (línea fina con
    /// texto encima) o borde de tabla (línea cuyos extremos se cruzan
    /// con las reglas de la cuadrícula). Se corre al final de la
    /// página, con las reglas y el texto completos; sin este filtro,
    /// al admitir líneas rectas como dibujos, cada borde de tabla y
    /// cada subrayado se duplicaría como forma o imagen.
    pub(crate) fn filtrar_dibujos_consumidos(&mut self) {
        // Se decide primero con la lista completa (la cadena vertical
        // necesita ver los demás dibujos) y se borra después: no se
        // puede prestar self.dibujos mientras se borra de él.
        let consumidos: Vec<bool> = self
            .dibujos
            .iter()
            .map(|d| {
                dibujo_consumido(
                    d,
                    &self.reglas_horizontales,
                    &self.reglas_verticales,
                    &self.rellenos,
                    &self.degradados,
                    &self.fragmentos,
                    &self.dibujos,
                    &self.imagenes,
                    self.ancho_pagina,
                    self.alto_pagina,
                )
            })
            .collect();
        let mut i = 0;
        self.dibujos.retain(|_| {
            let c = consumidos[i];
            i += 1;
            !c
        });
    }

    fn numeros(pila: &[Token], n: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for t in pila.iter().take(n) {
            if let Token::Numero(v) = t {
                out.push(*v);
            }
        }
        out
    }

    /// Aplana una curva Bézier cúbica (puntos en espacio de usuario) en
    /// 16 segmentos rectos y los añade al trazado (coordenadas de
    /// página). `p0` ya viene en coordenadas de página (es el punto
    /// actual); los controles y el final se transforman con la CTM.
    /// Aplana una curva Bézier cúbica (puntos en espacio de usuario) en
    /// 16 segmentos rectos y los añade al trazado (coordenadas de
    /// página). `p0` es el punto actual, guardado en coordenadas de
    /// página: se vuelve a espacio de usuario invirtiendo la CTM, se
    /// calcula la curva ahí y cada punto se transforma de vuelta (la
    /// curva se conserva bajo transformaciones afines, así que aplanar
    /// antes y transformar cada punto es equivalente).
    fn agregar_curva(
        &mut self,
        p0: (f32, f32),
        c1: (f32, f32),
        c2: (f32, f32),
        p3: (f32, f32),
    ) {
        let p0u = match invertir(self.estado.ctm) {
            Some(m) => aplicar(m, p0.0, p0.1),
            None => p0,
        };
        let n = 16;
        let mut prev = p0;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * p0u.0
                + 3.0 * mt * mt * t * c1.0
                + 3.0 * mt * t * t * c2.0
                + t * t * t * p3.0;
            let y = mt * mt * mt * p0u.1
                + 3.0 * mt * mt * t * c1.1
                + 3.0 * mt * t * t * c2.1
                + t * t * t * p3.1;
            let p = aplicar(self.estado.ctm, x, y);
            self.trazado.push(Trazo::Linea(prev, p));
            prev = p;
        }
        self.punto_actual = Some(aplicar(self.estado.ctm, p3.0, p3.1));
    }

    fn ejecutar_operador(&mut self, op: &str, pila: &mut Vec<Token>) {
        let e = &mut self.estado;
        // Texto sin BT (v0.26, triaje del corpus: T02-05-01_001 y
        // _003): un Tj/TJ fuera de un objeto de texto es un defecto
        // del archivo, pero el texto es real (Poppler también lo
        // extrae). Se abre un objeto de texto implícito con la matriz
        // identidad, como haría un BT. En un PDF válido los Tj siempre
        // van dentro de BT/ET, así que esto no cambia nada en los
        // archivos que ya funcionan.
        if matches!(op, "Tj" | "TJ" | "'" | "\"") && !e.en_texto {
            e.tm = identidad();
            e.tlm = identidad();
            e.tx = 0.0;
            e.ty = 0.0;
            e.en_texto = true;
        }
        match op {
            "q" => {
                e.pila_ctm.push(e.ctm);
                self.pila_clip.push(self.clip_bbox);
            }
            "Q" => {
                if let Some(m) = e.pila_ctm.pop() {
                    e.ctm = m;
                }
                if let Some(c) = self.pila_clip.pop() {
                    self.clip_bbox = c;
                }
            }
            "W" | "W*" => {
                // El trazado actual pasa a ser el recorte: su caja es
                // la zona donde se pinta el degradado de `sh`.
                let mut x0 = f32::INFINITY;
                let mut y0 = f32::INFINITY;
                let mut x1 = f32::NEG_INFINITY;
                let mut y1 = f32::NEG_INFINITY;
                for t in &self.trazado {
                    let (a, b, c, d) = match t {
                        Trazo::Linea((px0, py0), (px1, py1)) => (*px0, *py0, *px1, *py1),
                        Trazo::Rect(rx0, ry0, rx1, ry1) => (*rx0, *ry0, *rx1, *ry1),
                    };
                    x0 = x0.min(a).min(c);
                    y0 = y0.min(b).min(d);
                    x1 = x1.max(a).max(c);
                    y1 = y1.max(b).max(d);
                }
                if x0.is_finite() {
                    self.clip_bbox = Some((x0, y0, x1, y1));
                }
            }
            "sh" => {
                // Pinta un degradado: se registra con su color dominante
                // y la caja del recorte vigente (o toda la página).
                if let Some(Token::Nombre(nombre)) = pila.first() {
                    if let Some(color) = self.sombreados.get(nombre).copied() {
                        let (x0, y0, x1, y1) = match self.clip_bbox {
                            Some((a, b, c, d)) => (a, b, c, d),
                            None => (0.0, 0.0, self.ancho_pagina, self.alto_pagina),
                        };
                        self.degradados.push(Degradado {
                            x0,
                            y0: self.alto_pagina - y1,
                            x1,
                            y1: self.alto_pagina - y0,
                            color,
                        });
                    }
                }
            }
            "scn" => {
                // Relleno con patrón de sombreado: `... /P1 scn`.
                // Si la pila trae un nombre de patrón conocido, el
                // relleno vigente es ese degradado; si trae solo
                // números, es un color plano y se limpia el patrón.
                // Además (v0.17): los números son el color en el
                // espacio vigente (tinte Separation/DeviceN, Lab...),
                // igual que en `sc`: un patrón de mosaico sin color
                // también lleva su tinte, y un `scn` sin patrón es
                // simplemente un color.
                let v = Self::numeros(pila, 4);
                if !v.is_empty() {
                    if let Some(color) = color_desde_sc(&e.espacio_color, &v) {
                        e.color_texto = color;
                    }
                }
                let mut patron: Option<(u8, u8, u8)> = None;
                for t in pila.iter() {
                    if let Token::Nombre(n) = t {
                        if let Some(c) = self.patrones.get(n).copied() {
                            patron = Some(c);
                        }
                    }
                }
                self.patron_actual = patron;
            }
            "cm" => {
                let v = Self::numeros(pila, 6);
                if v.len() == 6 {
                    let m: Matriz = [v[0], v[1], v[2], v[3], v[4], v[5]];
                    e.ctm = componer(e.ctm, m);
                }
            }
            // --- Trazado (para detectar bordes de tabla) ---
            "m" => {
                let v = Self::numeros(pila, 2);
                if v.len() == 2 {
                    let p = aplicar(e.ctm, v[0], v[1]);
                    self.punto_actual = Some(p);
                    self.inicio_subtrazado = Some(p);
                }
            }
            "l" => {
                let v = Self::numeros(pila, 2);
                if v.len() == 2 {
                    let p = aplicar(e.ctm, v[0], v[1]);
                    if let Some(a) = self.punto_actual {
                        self.trazado.push(Trazo::Linea(a, p));
                    }
                    self.punto_actual = Some(p);
                }
            }
            // Curva Bézier cúbica (v0.9): se aplana en 16 segmentos
            // rectos y se guarda como líneas (las curvas de PowerPoint
            // ya vienen aplanadas al exportar; otros exportadores sí
            // emiten `c`). `v`: el primer control es el punto actual;
            // `y`: el segundo control es el punto final.
            "c" => {
                let v = Self::numeros(pila, 6);
                if v.len() == 6 {
                    if let Some(p0) = self.punto_actual {
                        self.agregar_curva(p0, (v[0], v[1]), (v[2], v[3]), (v[4], v[5]));
                    }
                }
            }
            "v" => {
                let v = Self::numeros(pila, 4);
                if v.len() == 4 {
                    if let Some(p0) = self.punto_actual {
                        self.agregar_curva(p0, p0, (v[0], v[1]), (v[2], v[3]));
                    }
                }
            }
            "y" => {
                let v = Self::numeros(pila, 4);
                if v.len() == 4 {
                    if let Some(p0) = self.punto_actual {
                        self.agregar_curva(p0, (v[0], v[1]), (v[2], v[3]), (v[2], v[3]));
                    }
                }
            }
            "h" => {
                if let (Some(a), Some(b)) = (self.punto_actual, self.inicio_subtrazado) {
                    if (a.0 - b.0).abs() > 0.01 || (a.1 - b.1).abs() > 0.01 {
                        self.trazado.push(Trazo::Linea(a, b));
                    }
                    self.punto_actual = Some(b);
                }
            }
            "re" => {
                let v = Self::numeros(pila, 4);
                if v.len() == 4 {
                    let (x, y, w, h) = (v[0], v[1], v[2], v[3]);
                    let esquinas = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                    let mut x0 = f32::INFINITY;
                    let mut x1 = f32::NEG_INFINITY;
                    let mut y0 = f32::INFINITY;
                    let mut y1 = f32::NEG_INFINITY;
                    for (cx, cy) in esquinas {
                        let (dx, dy) = aplicar(e.ctm, cx, cy);
                        x0 = x0.min(dx);
                        x1 = x1.max(dx);
                        y0 = y0.min(dy);
                        y1 = y1.max(dy);
                    }
                    self.trazado.push(Trazo::Rect(x0, y0, x1, y1));
                    self.punto_actual = Some((x, y));
                    self.inicio_subtrazado = Some((x, y));
                }
            }
            "S" | "s" => {
                self.pintar_trazado(true, false);
            }
            "f" | "f*" | "F" => {
                self.pintar_trazado(false, true);
            }
            "B" | "B*" | "b" | "b*" => {
                self.pintar_trazado(true, true);
            }
            "n" => {
                self.trazado.clear();
                self.punto_actual = None;
                self.inicio_subtrazado = None;
            }
            "BT" => {
                e.tm = identidad();
                e.tlm = identidad();
                e.tx = 0.0;
                e.ty = 0.0;
                e.en_texto = true;
            }
            "ET" => {
                // Cadena suelta sin Tj (v0.28): el archivo trae la
                // cadena como único operando antes del ET (falta el
                // operador Tj); se muestra tal cual. En un PDF válido
                // nunca hay una cadena suelta en la pila al llegar
                // aquí, así que no cambia nada válido.
                if pila.len() == 1 {
                    if let Some(Token::Cadena(bytes)) = pila.first() {
                        let bytes = bytes.clone();
                        self.mostrar_texto(&bytes);
                    }
                }
                self.estado.en_texto = false;
            }
            "Tr" => {
                if let Some(Token::Numero(m)) = pila.first() {
                    e.modo_renderizado = (*m as u8).min(7);
                }
            }
            "Ts" => {
                // Elevación de texto (v0.11): superíndices y subíndices.
                if let Some(Token::Numero(v)) = pila.first() {
                    e.elevacion = *v;
                }
            }
            "Tf" => {
                // Tamaño válido: número positivo y finito. Un Tf con
                // el tamaño ausente ("/F0 . Tf", donde "." no es
                // número) o inválido (0, negativo, NaN) no descarta
                // el texto (v0.30): se usa un tamaño de reserva del
                // contexto — (a) último Tf válido de este stream,
                // (b) tamaño más frecuente del documento, (c) 12 pt —
                // y se avisa en el reporte. El tamaño nunca es
                // contenido: solo cambia cómo se ve el texto. Un
                // tamaño válido pero enorme (36999999, T02-05-01_007)
                // sigue su camino de siempre y no toca esto.
                let tam_valido = |t: &Token| match t {
                    Token::Numero(v) if v.is_finite() && *v > 0.0 => Some(*v),
                    _ => None,
                };
                let nombre_pila: Option<String> = match pila.first() {
                    Some(Token::Nombre(n)) => Some(n.clone()),
                    _ => None,
                };
                let nombre_unico: Option<String> = if self.fuentes.len() == 1 {
                    self.fuentes.keys().next().cloned()
                } else {
                    None
                };
                // Nombre vigente (el tamaño se rompió, la fuente no).
                let nombre_vigente: Option<String> =
                    e.fuente.as_ref().map(|(n, _)| n.clone());
                // ¿El tamaño viene roto? Solo entonces se calcula la
                // reserva (la (b) escanea el documento y no se paga
                // en el camino común).
                let tam_roto = if pila.len() >= 2 {
                    pila.get(1).and_then(tam_valido).is_none()
                } else if pila.len() == 1 {
                    pila.first().and_then(tam_valido).is_none()
                } else {
                    true
                };
                let mut tam_reserva: Option<f32> = None;
                if tam_roto {
                    let mut tam = self.ultimo_tam_tf;
                    if tam.is_none() {
                        tam = match self.tamano_frecuente_doc {
                            Some(v) => v,
                            None => {
                                let v = tamano_mas_frecuente_doc(
                                    self.doc,
                                    &self.paginas_doc,
                                );
                                self.tamano_frecuente_doc = Some(v);
                                v
                            }
                        };
                    }
                    tam_reserva = Some(tam.unwrap_or(12.0));
                }
                if pila.len() >= 2 {
                    if let Some(tam) = pila.get(1).and_then(tam_valido) {
                        if let Some(nombre) = nombre_pila {
                            e.fuente = Some((nombre, tam));
                            self.ultimo_tam_tf = Some(tam);
                        }
                    } else if let Some(nombre) = nombre_pila {
                        let tam = tam_reserva.unwrap_or(12.0);
                        e.fuente = Some((nombre, tam));
                        self.tamano_fuente_reserva.push(tam);
                    }
                } else if pila.len() == 1 {
                    if let Some(tam) = pila.first().and_then(tam_valido) {
                        // Tf con solo el tamaño (v0.28): falta el nombre
                        // de la fuente; si la página tiene una sola fuente,
                        // es esa sin ambigüedad. Con 0 o con varias no se
                        // inventa nada y el texto se descarta como antes.
                        if let Some(nombre) = nombre_unico {
                            e.fuente = Some((nombre, tam));
                            self.ultimo_tam_tf = Some(tam);
                        }
                    } else if let Some(nombre) =
                        nombre_pila.or(nombre_unico).or(nombre_vigente)
                    {
                        // Solo el nombre (o solo un tamaño inválido):
                        // falta el tamaño -> reserva.
                        let tam = tam_reserva.unwrap_or(12.0);
                        e.fuente = Some((nombre, tam));
                        self.tamano_fuente_reserva.push(tam);
                    }
                }
            }
            "Td" => {
                let v = Self::numeros(pila, 2);
                if v.len() == 2 {
                    self.mover_texto(v[0], v[1]);
                }
            }
            "TD" => {
                let v = Self::numeros(pila, 2);
                if v.len() == 2 {
                    e.tl = -v[1];
                    self.mover_texto(v[0], v[1]);
                }
            }
            "Tm" => {
                let v = Self::numeros(pila, 6);
                if v.len() == 6 {
                    e.tm = [v[0], v[1], v[2], v[3], v[4], v[5]];
                    e.tlm = e.tm;
                    e.tx = 0.0;
                    e.ty = 0.0;
                }
            }
            "T*" => {
                let tl = e.tl;
                self.mover_texto(0.0, -tl);
            }
            "Tc" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    e.tc = *v;
                }
            }
            "Tw" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    e.tw = *v;
                }
            }
            "Tz" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    e.th = *v;
                }
            }
            "TL" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    e.tl = *v;
                }
            }
            "rg" => {
                let v = Self::numeros(pila, 3);
                if v.len() == 3 {
                    e.color_texto = (
                        v[0].clamp(0.0, 1.0),
                        v[1].clamp(0.0, 1.0),
                        v[2].clamp(0.0, 1.0),
                    );
                }
            }
            "RG" => {
                let v = Self::numeros(pila, 3);
                if v.len() == 3 {
                    e.color_trazo = (
                        v[0].clamp(0.0, 1.0),
                        v[1].clamp(0.0, 1.0),
                        v[2].clamp(0.0, 1.0),
                    );
                }
            }
            "G" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    let gris = v.clamp(0.0, 1.0);
                    e.color_trazo = (gris, gris, gris);
                }
            }
            "K" => {
                let v = Self::numeros(pila, 4);
                if v.len() == 4 {
                    // CMYK -> RGB calibrado (v0.35, igual que el relleno).
                    let (c, m, y, k) = (v[0], v[1], v[2], v[3]);
                    e.color_trazo = cmyk_a_rgb_f32(c, m, y, k);
                }
            }
            "w" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    e.ancho_linea = v.max(0.0);
                }
            }
            "d" => {
                // Patrón punteado (v0.76, R78): [trazo hueco ...]
                // fase d. Array vacío = sólido. Se guarda el
                // primer par (el que define dash/dot en Word).
                if let Some(Token::Array(items)) = pila.first() {
                    let nums: Vec<f32> = items
                        .iter()
                        .filter_map(|t| match t {
                            Token::Numero(v) => Some(*v),
                            _ => None,
                        })
                        .collect();
                    e.patron_punteado = if nums.len() >= 2 && nums[0] > 0.0 {
                        Some((nums[0], nums[1].max(0.0)))
                    } else if nums.len() == 1 && nums[0] > 0.0 {
                        Some((nums[0], nums[0]))
                    } else {
                        None
                    };
                }
            }
            "g" => {
                if let Some(Token::Numero(v)) = pila.first() {
                    let gris = v.clamp(0.0, 1.0);
                    e.color_texto = (gris, gris, gris);
                }
            }
            "k" => {
                let v = Self::numeros(pila, 4);
                if v.len() == 4 {
                    // CMYK -> RGB calibrado (v0.35).
                    let (c, m, y, k) = (v[0], v[1], v[2], v[3]);
                    e.color_texto = cmyk_a_rgb_f32(c, m, y, k);
                }
            }
            "gs" => {
                // Estado gráfico extendido (v0.17, Paquete D):
                // transparencia (ca/CA), modo de fusión (BM) y
                // máscara de suavizado (SMask). Los campos ausentes
                // no cambian el estado vigente.
                if let Some(Token::Nombre(n)) = pila.first() {
                    if let Some(gs) = self.extgstates.get(n) {
                        if let Some(ca) = gs.ca {
                            e.alfa_relleno = ca.clamp(0.0, 1.0);
                        }
                        if let Some(ca_trazo) = gs.ca_trazo {
                            e.alfa_trazo = ca_trazo.clamp(0.0, 1.0);
                        }
                        if let Some(bm) = &gs.bm {
                            if bm != "Normal" {
                                self.avisos_fusion += 1;
                            }
                        }
                        if gs.smask {
                            self.avisos_mascara += 1;
                        }
                    }
                }
            }
            "cs" => {
                if let Some(Token::Nombre(n)) = pila.first() {
                    let n = n.clone();
                    // El nombre puede ser un espacio de los recursos
                    // (/ColorSpace: Lab, Separation, DeviceN...) o uno
                    // de los de dispositivo; sin resolver, era Otro y
                    // el color se perdía (salía negro).
                    e.espacio_color = self
                        .espacios_color
                        .get(&n)
                        .cloned()
                        .unwrap_or_else(|| match n.as_str() {
                            "DeviceRGB" | "CalRGB" => EspacioColorResuelto::Rgb,
                            "DeviceGray" | "CalGray" => EspacioColorResuelto::Gris,
                            "DeviceCMYK" => EspacioColorResuelto::Cmyk,
                            _ => EspacioColorResuelto::Otro,
                        });
                }
            }
            "sc" => {
                let v = Self::numeros(pila, 4);
                if let Some(color) = color_desde_sc(&e.espacio_color, &v) {
                    e.color_texto = color;
                }
            }
            "Do" => {
                if let Some(Token::Nombre(nombre)) = pila.first() {
                    let nombre = nombre.clone();
                    self.dibujar_xobject(&nombre);
                }
            }
            "Tj" => {
                // La cadena se busca en cualquier posición de la pila
                // (v0.28): un Tf sin operador deja el par (nombre,
                // tamaño) antes de la cadena. Sin cadena, un array de
                // palabras sueltas; sin nada de eso, las palabras
                // sueltas que el Tj cierra (falta el paréntesis de
                // apertura). El búfer se vacía en todos los casos.
                let sueltas = std::mem::take(&mut self.palabras_sueltas);
                if let Some(idx) = pila.iter().position(|t| matches!(t, Token::Cadena(_))) {
                    fuente_pendiente(&mut e.fuente, pila, idx);
                    if let Some(Token::Cadena(bytes)) = pila.get(idx) {
                        let bytes = bytes.clone();
                        self.mostrar_texto(&bytes);
                    }
                } else if let Some(idx) =
                    pila.iter().position(|t| matches!(t, Token::Array(_)))
                {
                    fuente_pendiente(&mut e.fuente, pila, idx);
                    if let Some(Token::Array(items)) = pila.get(idx) {
                        let bytes = texto_de_array_palabras(&items.clone());
                        if !bytes.is_empty() {
                            self.mostrar_texto(&bytes);
                        }
                    }
                } else if !sueltas.is_empty() {
                    let texto = sueltas.join(" ");
                    self.mostrar_texto(texto.as_bytes());
                }
            }
            "TJ" => {
                let sueltas = std::mem::take(&mut self.palabras_sueltas);
                if let Some(idx) = pila.iter().position(|t| matches!(t, Token::Array(_))) {
                    fuente_pendiente(&mut e.fuente, pila, idx);
                    if let Some(Token::Array(items)) = pila.get(idx) {
                        let items = items.clone();
                        self.mostrar_array(&items);
                    }
                } else if !sueltas.is_empty() {
                    let texto = sueltas.join(" ");
                    self.mostrar_texto(texto.as_bytes());
                }
            }
            "'" => {
                let sueltas = std::mem::take(&mut self.palabras_sueltas);
                let tl = e.tl;
                self.mover_texto(0.0, -tl);
                if let Some(idx) = pila.iter().position(|t| matches!(t, Token::Cadena(_))) {
                    if let Some(Token::Cadena(bytes)) = pila.get(idx) {
                        let bytes = bytes.clone();
                        self.mostrar_texto(&bytes);
                    }
                } else if !sueltas.is_empty() {
                    let texto = sueltas.join(" ");
                    self.mostrar_texto(texto.as_bytes());
                }
            }
            "\"" => {
                let sueltas = std::mem::take(&mut self.palabras_sueltas);
                let v = Self::numeros(pila, 2);
                if v.len() == 2 {
                    e.tw = v[0];
                    e.tc = v[1];
                }
                let tl = e.tl;
                self.mover_texto(0.0, -tl);
                if let Some(Token::Cadena(bytes)) = pila.get(2) {
                    let bytes = bytes.clone();
                    self.mostrar_texto(&bytes);
                } else if let Some(idx) =
                    pila.iter().position(|t| matches!(t, Token::Cadena(_)))
                {
                    if let Some(Token::Cadena(bytes)) = pila.get(idx) {
                        let bytes = bytes.clone();
                        self.mostrar_texto(&bytes);
                    }
                } else if !sueltas.is_empty() {
                    let texto = sueltas.join(" ");
                    self.mostrar_texto(texto.as_bytes());
                }
            }
            "BDC" | "BMC" => {
                // Artefactos (v0.87, R135): la etiqueta es el primer
                // operando. Si es /Artifact, la clase se lee del
                // /Type y /Subtype del dict en línea o, si el BDC
                // usa un nombre, de /Properties de la página; sin
                // subtipo es disposición/decoración. Cada bloque
                // apila su clase (None si no es artefacto) y cada
                // EMC desapila exactamente uno: cerrar un /Span
                // anidado ya no filtra el resto del artefacto.
                let etiqueta = match pila.first() {
                    Some(Token::Nombre(n)) => Some(n.as_str()),
                    _ => None,
                };
                let clase = if etiqueta == Some("Artifact") {
                    let mut tipo: Option<String> = None;
                    let mut subtipo: Option<String> = None;
                    let mut nombre_props: Option<String> = None;
                    for t in pila.iter().skip(1) {
                        match t {
                            Token::Dict(entradas) => {
                                for (clave, valor) in entradas {
                                    if let Token::Nombre(v) = valor {
                                        match clave.as_str() {
                                            "Type" => tipo = Some(v.clone()),
                                            "Subtype" => subtipo = Some(v.clone()),
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            Token::Nombre(n) => nombre_props = Some(n.clone()),
                            _ => {}
                        }
                    }
                    if tipo.is_some() || subtipo.is_some() {
                        Some(ClaseArtefacto::desde(
                            tipo.as_deref(),
                            subtipo.as_deref(),
                        ))
                    } else if let Some(n) = nombre_props {
                        Some(
                            self.propiedades_artefacto
                                .get(&n)
                                .copied()
                                .unwrap_or(ClaseArtefacto::Disposicion),
                        )
                    } else {
                        Some(ClaseArtefacto::Disposicion)
                    }
                } else {
                    None
                };
                e.pila_artefacto.push(clase);
                // Contenido marcado (v0.14): el MCID de este bloque es
                // la llave para el árbol de estructura. Viene en el
                // diccionario en línea << /MCID n >> o, si el BDC usa
                // un nombre, en /Properties de la página.
                let mcid = mcid_de_pila(&self.propiedades, pila);
                e.pila_marcado.push(mcid);
                // Capas OCG (v0.15, Paquete C): si el BDC es de capa y
                // la capa está oculta, todo su contenido se descarta.
                let oc_oculta = matches!(oc_visible_de_pila(self, pila), Some(false));
                if oc_oculta {
                    self.oc_oculto += 1;
                }
                self.pila_oc.push(oc_oculta);
            }
            "EMC" => {
                e.pila_artefacto.pop();
                e.pila_marcado.pop();
                if self.pila_oc.pop() == Some(true) {
                    self.oc_oculto = self.oc_oculto.saturating_sub(1);
                }
            }
            _ => {}
        }
    }

    /// Mueve la posición de texto (tx, ty) en espacio de texto.
    fn mover_texto(&mut self, tx: f32, ty: f32) {
        let e = &mut self.estado;
        let [a, b, c, d, _, _] = e.tlm;
        let ne = e.tlm[4] + tx * a + ty * c;
        let nf = e.tlm[5] + tx * b + ty * d;
        e.tlm = [a, b, c, d, ne, nf];
        e.tm = e.tlm;
        e.tx = 0.0;
        e.ty = 0.0;
    }

    /// Matriz efectiva de texto: CTM ∘ Tm.
    fn matriz_texto(&self) -> Matriz {
        componer(self.estado.ctm, self.estado.tm)
    }

    /// Color de relleno vigente como RGB 0-255 (None = negro, el defecto).
    fn color_actual(&self) -> Option<(u8, u8, u8)> {
        let (r, g, b) = self.estado.color_texto;
        if r == 0.0 && g == 0.0 && b == 0.0 {
            None
        } else {
            Some((
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
            ))
        }
    }

    /// Color no-trazado vigente como RGB 0-255 (v0.43, punto 6): es
    /// el color con el que se pinta una ImageMask al ejecutarse su
    /// `Do`. A diferencia de color_actual, el negro (0,0,0) es un
    /// color válido y se devuelve (es el color por defecto del PDF y
    /// una plantilla negra es legítima); por eso se lee
    /// estado.color_texto directamente y no se pasa por color_actual.
    fn color_mascara(&self) -> Option<(u8, u8, u8)> {
        let (r, g, b) = self.estado.color_texto;
        Some((
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ))
    }

    /// Ángulo de rotación del texto según la matriz de texto, en grados.
    fn angulo_texto(&self, m: Matriz) -> f32 {
        m[1].atan2(m[0]).to_degrees()
    }

    /// Dibuja un XObject referenciado por Do: imagen (extrae y registra) o
    /// formulario (ejecuta su contenido con su matriz y sus recursos).
    /// Rectángulo del cuadrado unidad [0,0]-[1,1] mapeado por la CTM:
    /// (x0, y0, ancho, alto), con y0 el borde inferior.
    fn rectangulo_ctm(&self) -> (f32, f32, f32, f32) {
        let ctm = self.estado.ctm;
        let esquinas = [
            aplicar(ctm, 0.0, 0.0),
            aplicar(ctm, 1.0, 0.0),
            aplicar(ctm, 0.0, 1.0),
            aplicar(ctm, 1.0, 1.0),
        ];
        let x0 = esquinas.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let x1 = esquinas
            .iter()
            .map(|p| p.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let y0 = esquinas.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let y1 = esquinas
            .iter()
            .map(|p| p.1)
            .fold(f32::NEG_INFINITY, f32::max);
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// Coloca una imagen ya decodificada en el rectángulo de la CTM
    /// (compartido por `Do` y por las imágenes inline `BI`, v0.18).
    fn colocar_imagen(
        &mut self,
        nombre: &str,
        id_objeto: lopdf::ObjectId,
        datos: Vec<u8>,
        formato: FormatoImagen,
        aviso: Option<String>,
    ) {
        // Cota de memoria (R150): bytes de imagen retenidos en
        // todo el documento; un Do repetido no los multiplica
        // sin tope.
        if self.bytes_imagenes_previos + self.bytes_imagenes_pagina + datos.len()
            > MAX_BYTES_IMAGEN_DOCUMENTO
        {
            self.cota_excedida = true;
            return;
        }
        if let Some(a) = aviso {
            self.imagenes_fallidas.push(a);
        }
        let (x0, y0, ancho, alto) = self.rectangulo_ctm();
        if ancho < 1.0 || alto < 1.0 {
            return;
        }
        // (v0.42, punto 4) Orientación de la retícula para el recorte
        // al CropBox (ver ImagenExtraida): b y c son la rotación y el
        // sesgo de la CTM en puntos; un giro de 0,01° en una figura
        // de 340 pt ya da ~0,06 pt, así que 0,001 pt distingue el
        // ruido de coma flotante de un giro real.
        let [a, b, c, d, _, _] = self.estado.ctm;
        let ejes_alineados = b.abs() <= 0.001 && c.abs() <= 0.001;
        let orden = self.siguiente_orden();
        self.bytes_imagenes_pagina += datos.len();
        self.imagenes.push(ImagenExtraida {
            x: x0,
            y: self.alto_pagina - (y0 + alto),
            ancho_pt: ancho,
            alto_pt: alto,
            datos,
            formato,
            nombre: nombre.to_string(),
            id_objeto,
            orden,
            mcid: self.mcid_actual(),
            descripcion: None,
            ejes_alineados,
            espejo_x: a < 0.0,
            espejo_y: d < 0.0,
            rect_original: None,
        });
    }

    /// Longitud esperada de las muestras decodificadas de una imagen
    /// inline (v0.18): filas x ceil(ancho x componentes x bpc / 8),
    /// más un byte por fila si el predictor es PNG (10-15). None si
    /// no se puede calcular (espacio de color desconocido).
    fn longitud_muestras_inline(
        &self,
        dict: &Dictionary,
        ancho: u32,
        alto: u32,
    ) -> Option<u64> {
        let bpc = dict_get(dict, b"BitsPerComponent")
            .and_then(|v| v.as_float().ok())
            .unwrap_or(8.0) as u32;
        if bpc == 0 || bpc > 16 {
            return None;
        }
        let es_mascara = dict_get(dict, b"ImageMask")
            .and_then(|v| v.as_bool().ok())
            .unwrap_or(false);
        let componentes = if es_mascara {
            1
        } else {
            match dict.get(b"ColorSpace") {
                Ok(o) => componentes_de(&espacio_muestras(self.doc, o).ok()?),
                Err(_) => 1,
            }
        };
        let filtros = filtros_de(dict);
        let indice = filtros
            .iter()
            .rposition(|f| {
                matches!(
                    f.as_str(),
                    "FlateDecode" | "Fl" | "LZWDecode" | "LZW" | "BrotliDecode"
                )
            })
            .unwrap_or(0);
        let (predictor, _, _, _) = parametros_flate(dict, indice);
        let mut por_fila = (ancho as u64 * componentes as u64 * bpc as u64 + 7) / 8;
        if (10..=15).contains(&predictor) {
            por_fila += 1;
        }
        Some(por_fila * alto as u64)
    }

    /// Valida un candidato a datos inline: lo decodifica y comprueba
    /// su integridad (longitud exacta para muestras, marca EOI para
    /// JPEG, decodificación completa para JPX/CCITT/JBIG2).
    fn validar_datos_inline(
        &self,
        dict: &Dictionary,
        datos: &[u8],
        ancho: u32,
        alto: u32,
    ) -> bool {
        let filtros = filtros_de(dict);
        let terminal = filtros.iter().rposition(|f| {
            matches!(
                f.as_str(),
                "JPXDecode" | "CCITTFaxDecode" | "CCF" | "JBIG2Decode" | "DCTDecode" | "DCT"
            )
        });
        match terminal {
            Some(pos) => {
                let nombre_filtro = filtros[pos].as_str();
                if nombre_filtro == "DCTDecode" || nombre_filtro == "DCT" {
                    let previos = if pos == 0 {
                        datos.to_vec()
                    } else {
                        match pelar_filtros(datos, &filtros[..pos], dict) {
                            Ok(d) => d,
                            Err(_) => return false,
                        }
                    };
                    previos.len() >= 4
                        && previos[0] == 0xFF
                        && previos[1] == 0xD8
                        && previos[previos.len() - 2] == 0xFF
                        && previos[previos.len() - 1] == 0xD9
                } else {
                    decodificar_imagen_datos(self.doc, dict, datos, "inline", None).is_ok()
                }
            }
            None => match pelar_filtros(datos, &filtros, dict) {
                Ok(muestras) => match self.longitud_muestras_inline(dict, ancho, alto) {
                    Some(n) => muestras.len() as u64 == n,
                    None => true,
                },
                Err(_) => false,
            },
        }
    }

    /// Localiza el final de los datos de una imagen inline y devuelve
    /// (fin_de_datos, posición_tras_EI). Vía rápida: sin filtro, la
    /// longitud es exacta. Si no, se escanea buscando blanco+EI y se
    /// valida cada candidato decodificándolo; si ninguno valida, se
    /// toma el primer EI sin validar para no re-tokenizar los datos
    /// como operadores (v0.18).
    fn localizar_fin_inline(
        &self,
        tok: &Tokenizador,
        dict: &Dictionary,
        inicio: usize,
        ancho: u32,
        alto: u32,
    ) -> (usize, usize) {
        let datos = tok.datos();
        let filtros = filtros_de(dict);
        if filtros.is_empty() {
            if let Some(n) = self.longitud_muestras_inline(dict, ancho, alto) {
                let fin = inicio.saturating_add(n as usize);
                if fin <= datos.len() {
                    let mut p = fin;
                    while p < datos.len() && es_blanco_pdf(datos[p]) {
                        p += 1;
                    }
                    if datos[p..].starts_with(b"EI")
                        && (p + 2 >= datos.len()
                            || es_blanco_pdf(datos[p + 2])
                            || es_delimitador_pdf(datos[p + 2]))
                    {
                        return (fin, p + 2);
                    }
                }
            }
        }
        // Escaneo con validación (máximo 20 candidatos).
        let mut primer_ei: Option<usize> = None;
        let mut i = inicio;
        let mut intentos = 0usize;
        while i + 1 < datos.len() && intentos < 20 {
            let mut j = i;
            let mut pos_ei: Option<usize> = None;
            while j + 1 < datos.len() {
                if datos[j] == b'E'
                    && datos[j + 1] == b'I'
                    && j > inicio
                    && es_blanco_pdf(datos[j - 1])
                    && (j + 2 >= datos.len()
                        || es_blanco_pdf(datos[j + 2])
                        || es_delimitador_pdf(datos[j + 2]))
                {
                    pos_ei = Some(j);
                    break;
                }
                j += 1;
            }
            let pos_ei = match pos_ei {
                Some(p) => p,
                None => break,
            };
            if primer_ei.is_none() {
                primer_ei = Some(pos_ei);
            }
            // Los datos terminan antes del blanco que precede a EI.
            let mut fin = pos_ei;
            while fin > inicio && es_blanco_pdf(datos[fin - 1]) {
                fin -= 1;
            }
            if self.validar_datos_inline(dict, &datos[inicio..fin], ancho, alto) {
                return (fin, pos_ei + 2);
            }
            intentos += 1;
            i = pos_ei + 2;
        }
        match primer_ei {
            Some(p) => {
                let mut fin = p;
                while fin > inicio && es_blanco_pdf(datos[fin - 1]) {
                    fin -= 1;
                }
                (fin, p + 2)
            }
            None => (datos.len(), datos.len()),
        }
    }

    /// Ejecuta una imagen inline BI ... ID <datos> EI (v0.18): lee el
    /// diccionario con sus abreviaturas, localiza los datos en crudo
    /// (sin tokenizarlos) y coloca la imagen con la CTM como `Do`.
    fn ejecutar_imagen_inline(&mut self, tok: &mut Tokenizador) {
        if self.oc_oculto > 0 {
            self.ocultos += 1;
            saltar_hasta_ei(tok);
            return;
        }
        // 1. Diccionario inline: /Clave valor hasta la palabra ID.
        let mut entradas: Vec<(String, Token)> = Vec::new();
        let mut encontro_id = false;
        loop {
            match tok.siguiente() {
                Some(Token::Palabra(p)) if p == "ID" => {
                    encontro_id = true;
                    break;
                }
                Some(Token::Nombre(clave)) => match tok.siguiente() {
                    Some(v) => entradas.push((clave, v)),
                    None => break,
                },
                Some(_) => continue,
                None => break,
            }
            if entradas.len() > 10_000 {
                break;
            }
        }
        if !encontro_id {
            return;
        }
        // 2. Los datos empiezan tras un solo blanco.
        tok.saltar_un_blanco();
        let inicio_datos = tok.posicion();
        let dict = diccionario_inline(&entradas);
        let ancho = dict_get(&dict, b"Width")
            .and_then(|v| v.as_float().ok())
            .unwrap_or(0.0) as u32;
        let alto = dict_get(&dict, b"Height")
            .and_then(|v| v.as_float().ok())
            .unwrap_or(0.0) as u32;
        if ancho == 0 || alto == 0 {
            self.imagenes_fallidas
                .push("Imagen inline sin dimensiones".to_string());
            saltar_hasta_ei(tok);
            return;
        }
        // 3. Localizar el final de los datos (EI) y decodificar.
        let (fin_datos, tras_ei) =
            self.localizar_fin_inline(tok, &dict, inicio_datos, ancho, alto);
        let datos_inline = tok.datos()[inicio_datos..fin_datos].to_vec();
        tok.establecer_posicion(tras_ei);
        let n = self.contador_inline;
        self.contador_inline += 1;
        let nombre = format!("inline-{}", n);
        let id_sintetico = (u32::MAX - n, 0);
        let (_, _, ancho_pt, alto_pt) = self.rectangulo_ctm();
        if ancho_pt < 1.0 || alto_pt < 1.0 {
            return;
        }
        match decodificar_imagen_datos(self.doc, &dict, &datos_inline, &nombre, self.color_mascara()) {
            Ok((datos_dec, formato, aviso)) => {
                self.colocar_imagen(&nombre, id_sintetico, datos_dec, formato, aviso);
            }
            Err(motivo) => {
                self.imagenes_fallidas.push(format!(
                    "Imagen inline {} ({:.0}x{:.0} pt): {}",
                    nombre, ancho_pt, alto_pt, motivo
                ));
            }
        }
    }

    fn dibujar_xobject(&mut self, nombre: &str) {
        // Capa oculta (v0.15): ni la imagen ni el formulario de una
        // capa apagada se extraen.
        if self.oc_oculto > 0 {
            self.ocultos += 1;
            return;
        }
        let id = match self.xobjects.get(nombre) {
            Some(id) => *id,
            None => return,
        };
        let stream = match self.doc.get_object(id).ok().and_then(|o| o.as_stream().ok()) {
            Some(s) => s,
            None => return,
        };
        let subtipo = stream.dict.get(b"Subtype").map(nombre_a_str).unwrap_or_default();
        match subtipo.as_str() {
            "Image" => {
                let (_, _, ancho, alto) = self.rectangulo_ctm();
                if ancho < 1.0 || alto < 1.0 {
                    return;
                }
                match decodificar_imagen(self.doc, id, nombre, self.color_mascara()) {
                    Ok((datos, formato, aviso)) => {
                        self.colocar_imagen(nombre, id, datos, formato, aviso);
                    }
                    Err(motivo) => {
                        self.imagenes_fallidas.push(format!(
                            "Imagen {} ({:.0}x{:.0} pt): {}",
                            nombre, ancho, alto, motivo
                        ));
                    }
                }
            }
            "Form" => {
                self.ejecutar_forma(id);
            }
            _ => {}
        }
    }

    /// Ejecuta el contenido de un Form XObject con su matriz y recursos.
    fn ejecutar_forma(&mut self, id: lopdf::ObjectId) {
        // Cota de memoria (v0.95, R150): un Form XObject que se
        // invoca a sí mismo recursaría hasta agotar la pila del
        // proceso; pasado el anidamiento legítimo se declara la
        // degradación y no se entra.
        if self.cota_excedida || self.profundidad_formas >= MAX_FORMAS_ANIDADAS {
            self.cota_excedida = true;
            return;
        }
        self.profundidad_formas += 1;
        self.ejecutar_forma_interna(id);
        self.profundidad_formas -= 1;
    }

    fn ejecutar_forma_interna(&mut self, id: lopdf::ObjectId) {
        let stream = match self.doc.get_object(id).ok().and_then(|o| o.as_stream().ok()) {
            Some(s) => s,
            None => return,
        };
        let matriz: Matriz = match stream.dict.get(b"Matrix").ok().and_then(|m| m.as_array().ok()) {
            Some(arr) if arr.len() >= 6 => {
                let mut v = [0.0f32; 6];
                for (i, item) in arr.iter().take(6).enumerate() {
                    v[i] = item.as_float().unwrap_or(0.0);
                }
                v
            }
            _ => identidad(),
        };
        // Contenido del formulario: lopdf devuelve Err si el stream no
        // trae filtro (sin FlateDecode no hay nada que descomprimir); en
        // ese caso el contenido crudo ya es el contenido (igual que el
        // CMap sin comprimir de la v0.12).
        let contenido = descomprimir_stream(stream);
        // Recursos del formulario: se fusionan sobre los de la página.
        let mut fuentes_extra: HashMap<String, InfoFuente> = HashMap::new();
        let mut xobjects_extra: HashMap<String, lopdf::ObjectId> = HashMap::new();
        let mut propiedades_oc_id_extra: HashMap<String, lopdf::ObjectId> = HashMap::new();
        let mut propiedades_oc_dict_extra: HashMap<String, Dictionary> = HashMap::new();
        let mut propiedades_artefacto_extra: HashMap<String, ClaseArtefacto> =
            HashMap::new();
        let mut espacios_color_extra: HashMap<String, EspacioColorResuelto> =
            HashMap::new();
        if let Ok(obj_rec) = stream.dict.get(b"Resources") {
            if let Some(res_rec) = resolver(self.doc, obj_rec) {
                if let Ok(dict_rec) = res_rec.as_dict() {
                    if let Some(obj_font) = dict_get(dict_rec, b"Font") {
                        if let Some(res_font) = resolver(self.doc, obj_font) {
                            if let Ok(dict_font) = res_font.as_dict() {
                                for (nombre, obj_f) in dict_font.iter() {
                                    let nombre =
                                        String::from_utf8_lossy(nombre).into_owned();
                                    if let Some(info) = leer_fuente(self.doc, obj_f) {
                                        fuentes_extra.insert(nombre, info);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(obj_xo) = dict_get(dict_rec, b"XObject") {
                        if let Some(res_xo) = resolver(self.doc, obj_xo) {
                            if let Ok(dict_xo) = res_xo.as_dict() {
                                for (nombre_x, obj_x) in dict_xo.iter() {
                                    if let Object::Reference(rid) = obj_x {
                                        xobjects_extra.insert(
                                            String::from_utf8_lossy(nombre_x).into_owned(),
                                            *rid,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    // Propiedades de capa del formulario (v0.15): el
                    // contenido de un Form puede referenciar sus propias
                    // capas por nombre; se fusionan sobre las de la
                    // página y se restauran al salir.
                    if let Some(obj_prop) = dict_get(dict_rec, b"Properties") {
                        if let Some(res_prop) = resolver(self.doc, obj_prop) {
                            if let Ok(dict_prop) = res_prop.as_dict() {
                                for (nombre_p, obj_p) in dict_prop.iter() {
                                    let nombre_p = String::from_utf8_lossy(nombre_p)
                                        .into_owned();
                                    if let Object::Reference(id) = obj_p {
                                        propiedades_oc_id_extra.insert(nombre_p.clone(), *id);
                                    }
                                    if let Some(res_p) = resolver(self.doc, obj_p) {
                                        if let Ok(dict_p) = res_p.as_dict() {
                                            propiedades_oc_dict_extra
                                                .insert(nombre_p.clone(), dict_p.clone());
                                            // (v0.87, R135) Clase de
                                            // artefacto del formulario.
                                            let tipo = dict_get(dict_p, b"Type")
                                                .and_then(|o| resolver(self.doc, o))
                                                .map(|o| nombre_a_str(&o));
                                            let subtipo = dict_get(dict_p, b"Subtype")
                                                .and_then(|o| resolver(self.doc, o))
                                                .map(|o| nombre_a_str(&o));
                                            if tipo.is_some() || subtipo.is_some() {
                                                propiedades_artefacto_extra.insert(
                                                    nombre_p,
                                                    ClaseArtefacto::desde(
                                                        tipo.as_deref(),
                                                        subtipo.as_deref(),
                                                    ),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Espacios de color del formulario (v0.17): igual
                    // que las fuentes, se fusionan y se restauran.
                    if let Some(obj_cs) = dict_get(dict_rec, b"ColorSpace") {
                        if let Some(res_cs) = resolver(self.doc, obj_cs) {
                            if let Ok(dict_cs) = res_cs.as_dict() {
                                for (nombre, obj_c) in dict_cs.iter() {
                                    let nombre =
                                        String::from_utf8_lossy(nombre).into_owned();
                                    if let Some(res_c) = resolver(self.doc, obj_c) {
                                        espacios_color_extra.insert(
                                            nombre,
                                            resolver_espacio_color(self.doc, &res_c),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let ctm_guardado = self.estado.ctm;
        self.estado.ctm = componer(ctm_guardado, matriz);
        // El Form es otro content stream (v0.30): el último tamaño
        // Tf válido de la página no es "del mismo stream" para él;
        // se reinicia al entrar y se restaura al salir, igual que el
        // resto del estado guardado.
        let ultimo_tam_tf_guardado = self.ultimo_tam_tf;
        self.ultimo_tam_tf = None;
        // Las fuentes y los XObjects del formulario se fusionan SOBRE los
        // de la página (el formulario puede usar sus propias fuentes y
        // referenciar XObjects de la página), y al salir se restauran los
        // de la página. OJO (bug de la v0.14, corregido en v0.15): el
        // código anterior hacía take() y luego replace(), y guardaba como
        // "viejas" las tablas ya vaciadas por el take(); tras ejecutar el
        // primer Form de una página, las fuentes y los XObjects de la
        // página quedaban vacíos y todo el texto posterior se perdía en
        // silencio (y los formularios siguientes no se encontraban). Por
        // eso 2501.02747v1 perdía ~5.500 palabras: 8 de sus 13 páginas
        // quedaron casi vacías. Ahora se clonan las tablas viejas antes
        // de fusionar.
        let fuentes_viejas = self.fuentes.clone();
        self.fuentes.extend(fuentes_extra);
        // Negrita sintética (StemV) con las fuentes del formulario.
        marcar_negrita_sintetica(&mut self.fuentes);
        let xobjects_viejos = self.xobjects.clone();
        self.xobjects.extend(xobjects_extra);
        // El contenido de un Form XObject tiene sus propios MCID
        // (StructParents del formulario, no de la página): la pila de
        // marcado se vacía al entrar y se restaura al salir, para que
        // ningún MCID de la página se le atribuya por error (v0.14).
        let pila_marcado_vieja = std::mem::take(&mut self.estado.pila_marcado);
        // La pila de artefactos se aísla igual (v0.87, R135), pero
        // sembrada con la clase vigente: un /Artifact que envuelve
        // el Do envuelve también el contenido del formulario (el
        // encabezado que vive en un Form es encabezado), y los
        // BDC/EMC del formulario no desapilan los de la página.
        let clase_heredada = self.clase_artefacto_actual();
        let pila_artefacto_vieja = std::mem::replace(
            &mut self.estado.pila_artefacto,
            clase_heredada.into_iter().map(Some).collect(),
        );
        // La pila de capas también se aísla: los BDC/EMC del formulario
        // no deben desapilar los de la página, y el contador de capas
        // ocultas se restaura a su valor de entrada (v0.15).
        let pila_oc_vieja = std::mem::take(&mut self.pila_oc);
        let oc_oculto_viejo = self.oc_oculto;
        let propiedades_oc_id_viejas = self.propiedades_oc_id.clone();
        self.propiedades_oc_id.extend(propiedades_oc_id_extra);
        let propiedades_oc_dict_viejas = self.propiedades_oc_dict.clone();
        self.propiedades_oc_dict.extend(propiedades_oc_dict_extra);
        let propiedades_artefacto_viejas = self.propiedades_artefacto.clone();
        self.propiedades_artefacto
            .extend(propiedades_artefacto_extra);
        let espacios_color_viejos = self.espacios_color.clone();
        self.espacios_color.extend(espacios_color_extra);
        self.ejecutar(&contenido);
        self.estado.pila_marcado = pila_marcado_vieja;
        self.estado.pila_artefacto = pila_artefacto_vieja;
        self.pila_oc = pila_oc_vieja;
        self.oc_oculto = oc_oculto_viejo;
        self.propiedades_oc_id = propiedades_oc_id_viejas;
        self.propiedades_oc_dict = propiedades_oc_dict_viejas;
        self.propiedades_artefacto = propiedades_artefacto_viejas;
        self.espacios_color = espacios_color_viejos;
        // (v0.43, punto 13) Los mapeos de fuente se acumulan ANTES de
        // restaurar las de la página: las del formulario solo viven
        // durante su ejecución, así que un mapeo que solo existe ahí
        // (GillSans -> Calibri en el Cosmos) no estaría en
        // `self.fuentes` cuando `leer_pagina` recoge los mapeos.
        // Se registran todas las vigentes (formulario + página); el
        // volcado en `leer_pagina` elimina duplicados.
        for info in self.fuentes.values() {
            if info.familia != info.familia_original
                && !self
                    .fuentes_mapeadas
                    .iter()
                    .any(|(o, _)| *o == info.familia_original)
            {
                self.fuentes_mapeadas.push((
                    info.familia_original.clone(),
                    info.familia.clone(),
                ));
            }
        }
        self.fuentes = fuentes_viejas;
        self.xobjects = xobjects_viejos;
        self.estado.ctm = ctm_guardado;
        self.ultimo_tam_tf = ultimo_tam_tf_guardado;
    }

    fn mostrar_texto(&mut self, bytes: &[u8]) {
        if !self.estado.en_texto || self.cota_excedida {
            return;
        }
        // Cota de memoria (R150): una sola cadena enorme no debe
        // materializar texto y posiciones sin tope.
        let bytes = if bytes.len() > MAX_TEXTO_OPERADOR {
            self.cota_excedida = true;
            &bytes[..MAX_TEXTO_OPERADOR]
        } else {
            bytes
        };
        // Artefacto vigente (v0.87, R135): el texto se extrae igual
        // (para contar palabras si se descarta y para que la
        // posición avance); registrar_fragmento decide al final.
        let clase_artefacto = self.clase_artefacto_actual();
        // Un artefacto descartable no debe disparar avisos del
        // cuerpo (fuente por defecto, glifos sin decodificar): su
        // descarte ya va contado como artefacto.
        let artefacto_descartable =
            matches!(clase_artefacto, Some(c) if !c.conserva());
        // Capa oculta (v0.15, Paquete C): el texto de una capa apagada
        // no sale en el Word (y se cuenta para el reporte).
        if self.oc_oculto > 0 {
            self.ocultos += 1;
            return;
        }
        // Texto invisible (Tr 3) o usado solo como recorte (Tr 4-7,
        // v0.11): no llega al documento; se cuenta para el reporte.
        if self.estado.modo_renderizado >= 3 {
            self.invisibles += 1;
            return;
        }
        // Transparencia (v0.17, Paquete D): el texto con opacidad de
        // relleno 0 (gs ca=0) no llega al documento; se cuenta como
        // invisible, igual que Tr 3. Con opacidad parcial se extrae
        // normal (Word no tiene opacidad por corrida).
        if self.estado.alfa_relleno <= 0.0 {
            self.invisibles += 1;
            return;
        }
        // Orden de dibujo: se toma antes de leer la fuente (el préstamo
        // de la fuente no deja tomar &mut self después).
        let orden = self.siguiente_orden();
        let (nombre, tam_fuente) = match &self.estado.fuente {
            Some((n, t)) => (n.clone(), *t),
            None => return,
        };
        let info = match resolver_fuente(&self.fuentes, &nombre) {
            Some(i) => i,
            None => return,
        };
        // Fuente por defecto (v0.28): la página no traía fuentes
        // legibles; el reintento de reparación aún puede recuperar
        // las reales, así que la página no cuenta como "llena".
        if std::ptr::eq(info, fuente_por_defecto()) {
            if !artefacto_descartable {
                self.uso_fuente_defecto = true;
            }
        }
        let m = self.matriz_texto();
        let escala = (m[0] * m[0] + m[1] * m[1]).sqrt();
        let tamano = tam_fuente * escala;
        if tamano <= 0.0 {
            return;
        }
        let (mut texto, mut ancho_tx) = (String::new(), 0.0f32);
        // (v0.90, R138) x de página de cada carácter, para entrelazar
        // por posición de glifo en la línea (ver Fragmento::glifos_x).
        let mut posiciones: Vec<f32> = Vec::new();
        let mut tx = self.estado.tx;
        let th = self.estado.th / 100.0;
        // (v0.45, WC) Posición del texto visible: la tx antes del
        // primer carácter no blanco y después del último, para
        // recortar el relleno de espacios del productor (ver
        // recortar_a_visible). Solo horizontal: en vertical la
        // posición es la del primer glifo.
        let mut tx_ini_visible: Option<f32> = None;
        let mut tx_fin_visible: f32 = tx;
        // Escritura vertical (v0.17): fuente con /WMode 1 y matriz de
        // texto sin girar. Los glifos avanzan hacia abajo (ty decrece
        // en espacio de texto) con el desplazamiento vertical del
        // origen (v1x, v1y); el avance horizontal no se mueve. Con la
        // matriz girada 90° el camino horizontal ya es vertical en la
        // página y no hace falta nada especial.
        let vertical = info.wmode == 1 && self.angulo_texto(m).abs() < 45.0;
        let mut ty_v = self.estado.ty;
        let mut primera_pos: Option<(f32, f32)> = None;
        let codigos = self.codigos_de_bytes(bytes, info.es_cid);
        for codigo in codigos {
            // Se decodifica primero: el carácter decide si la tx que
            // viene es del texto visible o del relleno de espacios.
            let decodificado = info.decodificar(codigo);
            // (v0.45, WC) Un código que decodifica a cadena VACÍA
            // es tinta (un glifo sin mapeo ToUnicode, como las
            // letras árabes de habibi): cuenta como visible para
            // el recorte, si no el recorte lo salta y la x/ancho
            // se mueven al último glifo mapeado. Solo el blanco
            // (que decodifica a espacio) es invisible.
            let visible = decodificado
                .as_ref()
                .map(|s| s.is_empty() || s.chars().any(|c| !c.is_whitespace()))
                .unwrap_or(true);
            let pos_x = aplicar(m, tx, 0.0).0;
            if vertical {
                let (w1y, v1x, v1y) = info.metricas_verticales(codigo);
                let (gx, gy) = aplicar(
                    m,
                    tx + v1x * tam_fuente / 1000.0,
                    ty_v + v1y * tam_fuente / 1000.0,
                );
                if primera_pos.is_none() {
                    primera_pos = Some((gx, gy));
                }
                // Tc/Tw actúan en la dirección de escritura: vertical.
                let mut avance = w1y * tam_fuente / 1000.0 + self.estado.tc;
                if codigo == 32 {
                    avance += self.estado.tw;
                }
                ty_v -= avance;
                ancho_tx += avance;
            } else {
                if visible && tx_ini_visible.is_none() {
                    tx_ini_visible = Some(tx);
                }
                let mut avance = info.ancho(codigo) / 1000.0 * tam_fuente * th + self.estado.tc;
                if codigo == 32 {
                    avance += self.estado.tw;
                }
                tx += avance;
                ancho_tx += avance;
                if visible {
                    tx_fin_visible = tx;
                }
            }
            match decodificado {
                Some(s) => {
                    for _ in s.chars() {
                        posiciones.push(pos_x);
                    }
                    texto.push_str(&s);
                }
                None => {
                    if !artefacto_descartable {
                        self.sin_decodificar += 1;
                    }
                    posiciones.push(pos_x);
                    texto.push('\u{FFFD}');
                }
            }
        }
        let (mut x0, mut y0) = aplicar(m, self.estado.tx, 0.0);
        let (x1, y1) = aplicar(m, tx, 0.0);
        self.estado.tx = tx;
        // En vertical, la posición del fragmento es la del primer
        // glifo (arriba de la columna) y su ancho es el cuadro em:
        // la columna se agrupa por x y se ordena por y.
        let mut ancho = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let mut angulo = self.angulo_texto(m);
        if vertical {
            if let Some((gx, gy)) = primera_pos {
                x0 = gx;
                y0 = gy;
            }
            ancho = tamano;
            angulo = 90.0;
            self.estado.ty = ty_v;
        }
        // (v0.52, W1) Un fragmento de solo espacios es un espacio de
        // palabra, no un fragmento vacío: los productores letra a
        // letra (Skia/Chromium) dibujan cada espacio como su propio
        // Tj, y descartarlo pegaba las palabras. Se conserva como un
        // solo espacio (colapsar_espacios ya dejó uno); sin texto no
        // hay fragmento.
        let (mut texto, mut posiciones) = colapsar_con_posiciones(&texto, &posiciones);
        if texto.is_empty() {
            return;
        }
        if texto.trim().is_empty() {
            texto = " ".to_string();
            posiciones.truncate(1);
        }
        // (v0.45, WC) Recorte al texto visible: la x y el ancho
        // describen lo que se ve, no el relleno de espacios del
        // productor (ver recortar_a_visible). Solo horizontal.
        if !vertical {
            if tx_ini_visible.is_some() {
                posiciones = recortar_posiciones(&texto, posiciones);
            }
            let (t, x, a) = recortar_a_visible(texto, m, tx_ini_visible, tx_fin_visible, x0, ancho);
            texto = t;
            x0 = x;
            ancho = a;
        }
        let frag = Fragmento {
            texto,
            x: x0,
            y: self.alto_pagina - y0,
            tamano,
            negrita: info.negrita || self.estado.modo_renderizado == 1 || self.estado.modo_renderizado == 2,
            cursiva: info.cursiva,
            ancho,
            color: self.color_actual(),
            fuente: info.familia.clone(),
            enlace: None,
            enlace_interno: None,
            angulo,
            vertical,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden,
            // Ts positivo eleva los glifos (superíndice): el
            // desplazamiento es negativo (y desde arriba).
            desplazamiento: -self.estado.elevacion,
            resaltado: None,
            mcid: self.mcid_actual(),
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: None,
            de_ocr: false,
            artefacto: clase_artefacto.filter(|c| c.conserva()),
            glifos_x: posiciones,
        };
        self.registrar_fragmento(clase_artefacto, frag);
        let _ = ancho_tx;
    }

    fn mostrar_array(&mut self, items: &[Token]) {
        if !self.estado.en_texto || self.cota_excedida {
            return;
        }
        // Artefacto vigente (v0.87, R135): igual que mostrar_texto.
        let clase_artefacto = self.clase_artefacto_actual();
        // Un artefacto descartable no debe disparar avisos del
        // cuerpo (fuente por defecto, glifos sin decodificar): su
        // descarte ya va contado como artefacto.
        let artefacto_descartable =
            matches!(clase_artefacto, Some(c) if !c.conserva());
        // Texto invisible (Tr 3) o usado solo como recorte (Tr 4-7,
        // v0.11): no llega al documento; se cuenta para el reporte.
        if self.estado.modo_renderizado >= 3 {
            self.invisibles += 1;
            return;
        }
        // Transparencia (v0.17, Paquete D): igual que en mostrar_texto.
        if self.estado.alfa_relleno <= 0.0 {
            self.invisibles += 1;
            return;
        }
        // Orden de dibujo: se toma antes de leer la fuente.
        let orden = self.siguiente_orden();
        let (nombre, tam_fuente) = match &self.estado.fuente {
            Some((n, t)) => (n.clone(), *t),
            None => return,
        };
        let info = match resolver_fuente(&self.fuentes, &nombre) {
            Some(i) => i,
            None => return,
        };
        // Fuente por defecto (v0.28): igual que en mostrar_texto.
        if std::ptr::eq(info, fuente_por_defecto()) {
            if !artefacto_descartable {
                self.uso_fuente_defecto = true;
            }
        }
        let m = self.matriz_texto();
        let escala = (m[0] * m[0] + m[1] * m[1]).sqrt();
        let tamano = tam_fuente * escala;
        if tamano <= 0.0 {
            return;
        }
        let th = self.estado.th / 100.0;
        let mut texto = String::new();
        // (v0.90, R138) x de cada carácter (ver mostrar_texto).
        let mut posiciones: Vec<f32> = Vec::new();
        let mut tx = self.estado.tx;
        let tx_inicio = tx;
        // (v0.45, WC) Posición del texto visible (igual que en
        // mostrar_texto): la tx antes del primer carácter no blanco
        // y después del último, para recortar el relleno de espacios
        // del productor.
        let mut tx_ini_visible: Option<f32> = None;
        let mut tx_fin_visible: f32 = tx;
        // Escritura vertical (v0.17, igual que en mostrar_texto).
        let vertical = info.wmode == 1 && self.angulo_texto(m).abs() < 45.0;
        let mut ty_v = self.estado.ty;
        let mut primera_pos: Option<(f32, f32)> = None;
        // Ancho del espacio de esta fuente, en milésimas de em (v0.13):
        // del /Widths si lo trae y es positivo; si no, 250 (valor
        // típico: Times 250, Helvetica 278, Computer Modern 333). Un
        // ancho 0 o ausente NO sirve: el cociente sería infinito y el
        // motor intentaría escribir infinitos espacios (OOM). El ancho
        // por defecto (1000) tampoco sirve: es el de un carácter sin
        // métrica.
        let ancho_espacio = info
            .anchos
            .get(&32)
            .copied()
            .filter(|w| *w > 0.0)
            .unwrap_or(250.0);
        // (v0.49, W1) Partidor por huecos interiores de columna (ver
        // PartidorHuecos): al menos 3 anchos de espacio Y al menos
        // 40 pt en absoluto. Un espacio de palabra y el de frase no
        // llegan; tampoco los huecos del texto justificado ni el
        // hueco entre rótulos de una figura (Fig 46.3 del Cosmos:
        // 32,4 pt entre «galaxias» y «Hoy día»), mientras que un
        // salto real de columna (cierre del padrón: 53,1 pt y
        // 99,9 pt) supera el suelo.
        let umbral_hueco = umbral_hueco_columna(ancho_espacio, tam_fuente, th);
        let mut partidor = PartidorHuecos::nuevo(umbral_hueco);
        for item in items {
            // Cota de memoria (R150): el texto acumulado por un
            // solo TJ no crece sin tope aunque el arreglo traiga
            // millones de cadenas cortas.
            if texto.len() > MAX_TEXTO_OPERADOR {
                self.cota_excedida = true;
                break;
            }
            match item {
                Token::Cadena(bytes) => {
                    for codigo in self.codigos_de_bytes(bytes, info.es_cid) {
                        let decodificado = info.decodificar(codigo);
                        let visible = decodificado
                            .as_ref()
                            .map(|s| {
                                s.is_empty()
                                    || s.chars().any(|c| !c.is_whitespace())
                            })
                            .unwrap_or(true);
                        let pos_x = aplicar(m, tx, 0.0).0;
                        if vertical {
                            let (w1y, v1x, v1y) = info.metricas_verticales(codigo);
                            let (gx, gy) = aplicar(
                                m,
                                tx + v1x * tam_fuente / 1000.0,
                                ty_v + v1y * tam_fuente / 1000.0,
                            );
                            if primera_pos.is_none() {
                                primera_pos = Some((gx, gy));
                            }
                            let mut avance = w1y * tam_fuente / 1000.0 + self.estado.tc;
                            if codigo == 32 {
                                avance += self.estado.tw;
                            }
                            ty_v -= avance;
                        } else {
                            if visible && tx_ini_visible.is_none() {
                                tx_ini_visible = Some(tx);
                            }
                            // (v0.49, W1) Hueco interior de columna: un
                            // visible tras un hueco ≥ 3 espacios cierra
                            // la pieza (ver PartidorHuecos). `tx` es la
                            // posición antes del avance de este carácter.
                            if visible {
                                partidor.visible(&texto, tx);
                            }
                            let mut avance =
                                info.ancho(codigo) / 1000.0 * tam_fuente * th + self.estado.tc;
                            if codigo == 32 {
                                avance += self.estado.tw;
                            }
                            tx += avance;
                            if visible {
                                tx_fin_visible = tx;
                                partidor.tras_visible(tx);
                            }
                        }
                        match decodificado {
                            Some(s) => {
                                for _ in s.chars() {
                                    posiciones.push(pos_x);
                                }
                                texto.push_str(&s);
                            }
                            None => {
                                if !artefacto_descartable {
                                    self.sin_decodificar += 1;
                                }
                                posiciones.push(pos_x);
                                texto.push('\u{FFFD}');
                            }
                        }
                    }
                }
                Token::Numero(ajuste) => {
                    // Ajuste de kerning en milésimas de em: resta. En
                    // escritura vertical el ajuste mueve el lápiz hacia
                    // abajo (ty decrece con un ajuste negativo, como el
                    // espacio de palabra de TeX).
                    if vertical {
                        ty_v += ajuste / 1000.0 * tam_fuente * th;
                    } else {
                        tx -= ajuste / 1000.0 * tam_fuente * th;
                    }
                    // Desplazamiento a la derecha = espacio de palabra
                    // (v0.13): pdflatex no escribe el espacio como glifo
                    // (código 32): separa las palabras con un ajuste TJ
                    // negativo, p. ej. [(Hello,)-280(here)-266(is)...].
                    // Un ajuste negativo mueve el lápiz a la derecha; si
                    // mide como medio espacio o más, es un espacio de
                    // palabra, no kerning (el kerning es de unas pocas
                    // milésimas de em: 27-28 en Computer Modern frente a
                    // 266-280 de los espacios). Los huecos de frase
                    // (hasta ~2 espacios) son un solo espacio en Word,
                    // como ya hace la unión de fragmentos.
                    if *ajuste < 0.0 && !texto.is_empty() && !texto.ends_with(' ') {
                        let desplazamiento = -ajuste;
                        if desplazamiento >= 0.5 * ancho_espacio {
                            let ratio = desplazamiento / ancho_espacio;
                            // Un hueco de menos de 3 espacios es un solo
                            // espacio estirado: el espacio de frase de
                            // TeX (tras ".", "?" o "!") mide ~2.6
                            // espacios sin ser varios. Los múltiples
                            // reales miden 3 o más. Tope de 10: un hueco
                            // mayor no son espacios, es un salto de
                            // columna, y sin tope un cociente anómalo
                            // escribiría miles de espacios (OOM).
                            let n = if ratio < 3.0 {
                                1
                            } else {
                                (ratio.round() as usize).min(10)
                            };
                            // (v0.90, R138) El espacio insertado lleva
                            // la x del inicio del hueco: si el hueco
                            // es el sitio de un glifo de respaldo,
                            // ese espacio es su marcador.
                            let hueco_pt = desplazamiento / 1000.0 * tam_fuente * th;
                            let pos_espacio = aplicar(m, tx - hueco_pt, 0.0).0;
                            for _ in 0..n.max(1) {
                                texto.push(' ');
                                posiciones.push(pos_espacio);
                            }
                        }
                    }
                }
                Token::Palabra(pal) => {
                    // Palabra suelta en un array TJ (v0.28): el archivo
                    // usa palabras desnudas donde van cadenas. Se
                    // muestra como texto con un espacio antes si hace
                    // falta; el avance usa las métricas de la fuente
                    // por byte (ASCII) o el ancho por defecto para
                    // caracteres no ASCII.
                    if !texto.is_empty() && !texto.ends_with(' ') {
                        texto.push(' ');
                        posiciones.push(aplicar(m, tx, 0.0).0);
                        if vertical {
                            ty_v -= ancho_espacio / 1000.0 * tam_fuente * th;
                        } else {
                            tx += ancho_espacio / 1000.0 * tam_fuente * th;
                        }
                    }
                    for ch in pal.chars() {
                        let pos_x = aplicar(m, tx, 0.0).0;
                        let codigo = ch as u16;
                        let ancho = if (ch as u32) < 128 {
                            info.ancho(codigo)
                        } else {
                            info.ancho_defecto
                        };
                        if vertical {
                            let (w1y, v1x, v1y) = info.metricas_verticales(codigo);
                            let (gx, gy) = aplicar(
                                m,
                                tx + v1x * tam_fuente / 1000.0,
                                ty_v + v1y * tam_fuente / 1000.0,
                            );
                            if primera_pos.is_none() {
                                primera_pos = Some((gx, gy));
                            }
                            ty_v -= w1y * tam_fuente / 1000.0 + self.estado.tc;
                        } else {
                            tx += ancho / 1000.0 * tam_fuente * th + self.estado.tc;
                        }
                        if (ch as u32) < 128 {
                            match info.decodificar(codigo) {
                                Some(s) => {
                                    for _ in s.chars() {
                                        posiciones.push(pos_x);
                                    }
                                    texto.push_str(&s);
                                }
                                None => {
                                    if !artefacto_descartable {
                                        self.sin_decodificar += 1;
                                    }
                                    posiciones.push(pos_x);
                                    texto.push('\u{FFFD}');
                                }
                            }
                        } else {
                            posiciones.push(pos_x);
                            texto.push(ch);
                        }
                    }
                }
                _ => {}
            }
        }
        let (mut x0, mut y0) = aplicar(m, tx_inicio, 0.0);
        let (x1, y1) = aplicar(m, tx, 0.0);
        self.estado.tx = tx;
        // En vertical, la posición es la del primer glifo (arriba de
        // la columna) y el ancho es el cuadro em (igual que en
        // mostrar_texto).
        let mut ancho = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        let mut angulo = self.angulo_texto(m);
        if vertical {
            if let Some((gx, gy)) = primera_pos {
                x0 = gx;
                y0 = gy;
            }
            ancho = tamano;
            angulo = 90.0;
            self.estado.ty = ty_v;
        }
        // (v0.49, W1) Piezas por huecos interiores de columna: con una
        // sola pieza (o en vertical) el camino es el de antes; con dos
        // o más, cada pieza sale como su propio fragmento con su x y
        // su ancho, para que `segmentos_de_linea` vea las dos columnas.
        let piezas = partidor.cerrar(&texto);
        let mut emisiones: Vec<(String, f32, f32, Vec<f32>)> = Vec::new();
        if vertical || piezas.len() <= 1 {
            // (v0.52, W1) Igual que en mostrar_texto: el fragmento de
            // solo espacios es un espacio de palabra y se conserva.
            let (mut texto, mut posiciones) =
                colapsar_con_posiciones(&texto, &posiciones);
            if texto.is_empty() {
                return;
            }
            if texto.trim().is_empty() {
                texto = " ".to_string();
                posiciones.truncate(1);
            }
            // (v0.45, WC) Recorte al texto visible: la x y el ancho
            // describen lo que se ve, no el relleno de espacios del
            // productor (ver recortar_a_visible). Solo horizontal.
            if !vertical {
                if tx_ini_visible.is_some() {
                    posiciones = recortar_posiciones(&texto, posiciones);
                }
                let (t, x, a) =
                    recortar_a_visible(texto, m, tx_ini_visible, tx_fin_visible, x0, ancho);
                texto = t;
                x0 = x;
                ancho = a;
            }
            emisiones.push((texto, x0, ancho, posiciones));
        } else {
            let mut inicio = 0usize;
            for (fin, tx_ini, tx_fin) in piezas {
                let crudo = &texto[inicio..fin];
                // (v0.90, R138) Las posiciones de la pieza son las de
                // sus caracteres (inicio/fin son bytes del texto).
                let pos_pieza: Vec<f32> = if posiciones.len()
                    == texto.chars().count()
                {
                    let c_ini = texto[..inicio].chars().count();
                    let c_fin = c_ini + crudo.chars().count();
                    posiciones[c_ini..c_fin].to_vec()
                } else {
                    Vec::new()
                };
                inicio = fin;
                let (t, pos_pieza) = colapsar_con_posiciones(crudo, &pos_pieza);
                if t.trim().is_empty() {
                    continue;
                }
                let pos_pieza = recortar_posiciones(&t, pos_pieza);
                let (x_ini, _) = aplicar(m, tx_ini, 0.0);
                let (x_fin, _) = aplicar(m, tx_fin, 0.0);
                let (t, x, a) = recortar_a_visible(
                    t,
                    m,
                    Some(tx_ini),
                    tx_fin,
                    x_ini,
                    (x_fin - x_ini).abs(),
                );
                emisiones.push((t, x, a, pos_pieza));
            }
        }
        let mut frags: Vec<Fragmento> = Vec::new();
        for (texto, x0, ancho, posiciones) in emisiones {
            frags.push(Fragmento {
            texto,
            x: x0,
            y: self.alto_pagina - y0,
            tamano,
            negrita: info.negrita || self.estado.modo_renderizado == 1 || self.estado.modo_renderizado == 2,
            cursiva: info.cursiva,
            ancho,
            color: self.color_actual(),
            fuente: info.familia.clone(),
            enlace: None,
            enlace_interno: None,
            angulo,
            vertical,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden,
            // Ts positivo eleva los glifos (superíndice): el
            // desplazamiento es negativo (y desde arriba).
            desplazamiento: -self.estado.elevacion,
            resaltado: None,
            mcid: self.mcid_actual(),
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: None,
            de_ocr: false,
            artefacto: clase_artefacto.filter(|c| c.conserva()),
            glifos_x: posiciones,
            });
        }
        for frag in frags {
            self.registrar_fragmento(clase_artefacto, frag);
        }
    }

    /// Códigos de una cadena: 2 bytes por código si es CID, 1 si es simple.
    fn codigos_de_bytes(&self, bytes: &[u8], es_cid: bool) -> Vec<u16> {
        if es_cid {
            let mut out = Vec::new();
            let mut i = 0;
            while i + 1 < bytes.len() {
                out.push(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
                i += 2;
            }
            out
        } else {
            bytes.iter().map(|b| *b as u16).collect()
        }
    }
}

/// Piezas de un fragmento partidas por huecos interiores de columna (v0.49, W1).
///
/// Regla general: un hueco interior de espacios parte el fragmento en
/// dos cuando mide como un salto de columna: al menos 3 anchos de
/// espacio Y al menos 40 pt en absoluto. El productor (Excel) escribe
/// cada renglón centrado como un solo array TJ con espacios de relleno
/// entre los dos valores (el cierre del padrón: 28 espacios entre las
/// dos firmas); sin partirlo, la línea entera es un solo fragmento,
/// `segmentos_de_linea` ve un segmento, la línea no es ancla y el
/// bloque de dos columnas no se dispara nunca. Un espacio de palabra
/// (1×) y el de frase de TeX (~2,6×) no llegan al umbral, y tampoco
/// los huecos del texto justificado ni el hueco entre rótulos de una
/// figura (Fig 46.3 del Cosmos: 32,4 pt), así que el texto corrido no
/// se parte. Solo se registran los códigos de cadena (el camino
/// normal): las palabras sueltas de archivos rotos (v0.28) no mueven
/// el partidor y caen en el camino de un solo fragmento. Solo
/// horizontal: en vertical el hueco es avance de renglón.
fn umbral_hueco_columna(ancho_espacio: f32, tam_fuente: f32, th: f32) -> f32 {
    // Suelo absoluto de 40 pt: el menor salto real de columna medido
    // (cargos del cierre del padrón: 53,1 pt) supera 40 pt, y el mayor
    // hueco que no es salto (rótulos Fig 46.3: 32,4 pt) queda debajo.
    (3.0 * ancho_espacio / 1000.0 * tam_fuente * th).max(40.0)
}

struct PartidorHuecos {
    /// (fin en bytes del texto crudo, tx del primer visible, tx tras el último visible).
    piezas: Vec<(usize, f32, f32)>,
    ini: Option<f32>,
    fin: f32,
    umbral: f32,
}

impl PartidorHuecos {
    fn nuevo(umbral: f32) -> Self {
        Self {
            piezas: Vec::new(),
            ini: None,
            fin: 0.0,
            umbral,
        }
    }

    /// Un carácter visible que empieza en `tx_antes`: si el hueco desde
    /// el último visible de la pieza llega al umbral, la pieza se
    /// cierra antes de él. `texto` es el texto acumulado hasta ahora
    /// (sin el carácter que viene): su final recortado es el fin de
    /// la pieza.
    fn visible(&mut self, texto: &str, tx_antes: f32) {
        if let Some(ini) = self.ini {
            if tx_antes - self.fin >= self.umbral {
                self.piezas.push((texto.trim_end().len(), ini, self.fin));
                self.ini = None;
            }
        }
        if self.ini.is_none() {
            self.ini = Some(tx_antes);
        }
    }

    /// La tx tras un carácter visible.
    fn tras_visible(&mut self, tx_despues: f32) {
        self.fin = tx_despues;
    }

    /// Cierra la pieza abierta y devuelve las piezas.
    fn cerrar(mut self, texto: &str) -> Vec<(usize, f32, f32)> {
        if let Some(ini) = self.ini {
            self.piezas.push((texto.trim_end().len(), ini, self.fin));
        }
        self.piezas
    }
}

/// Recorta un fragmento a su texto visible (v0.45, WC).
///
/// Los productores de PDF rellenan los arrays TJ con espacios para
/// posicionar el texto (el cierre del padrón: 13 espacios antes de
/// «LIC.» y 28 entre los dos nombres de cada firma). El fragmento
/// salía con `x` en el inicio del relleno y el texto con los
/// espacios dentro: dos líneas que comparten Tm (nombres y roles
/// del cierre) tenían la misma x y se fundían en un párrafo, y
/// `quitar_marcador` se comía los espacios en vez del marcador.
/// Con el recorte, `x`/`ancho` describen el texto visible y el
/// texto va sin blancos en los extremos; los espacios interiores
/// (que separan columnas dentro de la línea) se conservan.
///
/// `tx_ini`/`tx_fin` son las posiciones en espacio de texto del
/// primer y último carácter visible, registradas durante el bucle
/// de códigos; `m` es la matriz de texto. Solo se usa en
/// horizontal: en vertical la posición es la del primer glifo.
/// (v0.90, R138) Colapsa espacios como `colapsar_espacios`
/// llevando la x de cada carácter: el espacio que queda conserva
/// la x del primero de la racha. Si las posiciones no miden lo
/// mismo que el texto, se devuelven vacías (quien las usa estima).
fn colapsar_con_posiciones(texto: &str, pos: &[f32]) -> (String, Vec<f32>) {
    if pos.len() != texto.chars().count() {
        return (colapsar_espacios(texto), Vec::new());
    }
    let mut salida = String::with_capacity(texto.len());
    let mut posiciones: Vec<f32> = Vec::with_capacity(pos.len());
    let mut espacios = 0usize;
    for (c, x) in texto.chars().zip(pos.iter()) {
        if c == ' ' {
            espacios += 1;
            if espacios == 1 {
                salida.push(' ');
                posiciones.push(*x);
            }
        } else {
            espacios = 0;
            salida.push(c);
            posiciones.push(*x);
        }
    }
    (salida, posiciones)
}

/// (v0.90, R138) Recorta las posiciones como `recortar_a_visible`
/// recorta el texto (`trim` por ambos extremos): devuelve la
/// sublista de los caracteres que quedan.
fn recortar_posiciones(texto: &str, pos: Vec<f32>) -> Vec<f32> {
    if pos.len() != texto.chars().count() {
        return Vec::new();
    }
    let ini = texto.chars().take_while(|c| c.is_whitespace()).count();
    let fin = texto.chars().count()
        - texto.chars().rev().take_while(|c| c.is_whitespace()).count();
    if ini >= fin {
        return Vec::new();
    }
    pos[ini..fin].to_vec()
}

fn recortar_a_visible(
    texto: String,
    m: Matriz,
    tx_ini: Option<f32>,
    tx_fin: f32,
    x0: f32,
    ancho: f32,
) -> (String, f32, f32) {
    let Some(tx_ini) = tx_ini else {
        return (texto, x0, ancho);
    };
    // (v0.85, R124) La x y el ancho describen SIEMPRE los glifos
    // visibles, no solo cuando hay espacios que recortar: un ajuste
    // TJ inicial sin glifo (p. ej. `[-556(Harsh)…]TJ` tras la
    // etiqueta «[11]» en referencias LaTeX: el hueco de 5,0 pt va
    // como ajuste, no como espacio) dejaba la x pegada al fragmento
    // anterior, el hueco entre piezas medía 0 y las palabras salían
    // pegadas («[11]Harsh»). Igual un ajuste final inflaba el ancho.
    let recortado = texto.trim();
    let _ = (x0, ancho);
    let (x_ini, y_ini) = aplicar(m, tx_ini, 0.0);
    let (x_fin, y_fin) = aplicar(m, tx_fin, 0.0);
    // (v0.94, R146) El ancho es el largo en la dirección de
    // lectura, no la extensión en x: en texto girado 90° la
    // extensión en x es ~0 y el largo real se perdía (el cuadro
    // girado se estimaba por caracteres y salía angosto/corto).
    // En horizontal y boca abajo es el mismo |dx| de siempre.
    (
        recortado.to_string(),
        x_ini,
        ((x_fin - x_ini).powi(2) + (y_fin - y_ini).powi(2)).sqrt(),
    )
}

#[cfg(test)]
mod pruebas_recortar_a_visible {
    use super::*;

    /// Regla (v0.45, WC; fijada en v0.46): un fragmento de texto cuyo
    /// contenido visible empieza tras espacios de posicionado se
    /// recorta a lo visible y su x y su ancho describen el texto
    /// visible, no los espacios, para que los fragmentos de una misma
    /// línea visual se agrupen en un solo párrafo.
    #[test]
    fn recorta_espacios_de_posicionado_y_ajusta_x() {
        let m: Matriz = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        // Espacios de posicionado antes de «LIC.»: lo visible empieza
        // en tx=10 y termina en tx=60.
        let (t, x, a) = recortar_a_visible("   LIC.".to_string(), m, Some(10.0), 60.0, 0.0, 100.0);
        assert_eq!(t, "LIC.");
        assert_eq!(x, 10.0);
        assert_eq!(a, 50.0);
    }

    #[test]
    fn sin_espacios_ajuste_tj_inicial_mueve_la_x() {
        // R124: sin glifos de espacio pero con ajuste TJ inicial, la
        // x es la del primer glifo visible (10), no la del inicio
        // del array (0); el ancho es el visible (50), no el total.
        let m: Matriz = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let (t, x, a) = recortar_a_visible("Texto.".to_string(), m, Some(10.0), 60.0, 0.0, 100.0);
        assert_eq!(t, "Texto.");
        assert_eq!(x, 10.0);
        assert_eq!(a, 50.0);
    }

    #[test]
    fn sin_posicion_inicial_no_recorta() {
        let m: Matriz = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let (t, x, a) = recortar_a_visible("   LIC.".to_string(), m, None, 60.0, 0.0, 100.0);
        assert_eq!(t, "   LIC.");
        assert_eq!(x, 0.0);
        assert_eq!(a, 100.0);
    }
}

#[cfg(test)]
mod pruebas_partidor_huecos {
    use super::*;

    /// Regla (v0.49, W1): un hueco interior de espacios que mide como
    /// un salto de columna parte el fragmento en dos. Geometría real
    /// del cierre del padrón (nombres, y=602,2): «ROSALES» termina en
    /// tx=338,1 y «GUSTAVO» empieza en tx=438,0 (hueco 99,9 pt);
    /// umbral 10,8 pt (3 espacios de Arial 12,9).
    #[test]
    fn hueco_de_columna_parte_en_dos() {
        let mut p = PartidorHuecos::nuevo(10.8);
        let mut texto = String::new();
        texto.push_str("LIC. ");
        p.visible(&texto, 86.2);
        p.tras_visible(110.5);
        texto.push_str("MARÍA DE LOURDES ZEA ROSALES");
        p.visible(&texto, 114.1);
        p.tras_visible(338.1);
        texto.push_str("                            ");
        p.visible(&texto, 438.0);
        p.tras_visible(501.5);
        texto.push_str("GUSTAVO ALFONSO RODRÍGUEZ MARTÍNEZ");
        p.tras_visible(718.9);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 2, "piezas={:?}", piezas);
        assert_eq!(&texto[..piezas[0].0], "LIC. MARÍA DE LOURDES ZEA ROSALES");
        assert!((piezas[0].1 - 86.2).abs() < 0.01, "ini izq {:?}", piezas[0]);
        assert!((piezas[0].2 - 338.1).abs() < 0.01, "fin izq {:?}", piezas[0]);
        assert_eq!(texto[piezas[0].0..piezas[1].0].trim(), "GUSTAVO ALFONSO RODRÍGUEZ MARTÍNEZ");
        assert!((piezas[1].1 - 438.0).abs() < 0.01, "ini der {:?}", piezas[1]);
        assert!((piezas[1].2 - 718.9).abs() < 0.01, "fin der {:?}", piezas[1]);
    }

    #[test]
    fn espacio_de_palabra_no_parte() {
        // «Hola mundo»: hueco de un espacio (~3,6 pt) < umbral.
        let mut p = PartidorHuecos::nuevo(10.8);
        let mut texto = String::new();
        texto.push_str("Hola ");
        p.visible(&texto, 100.0);
        p.tras_visible(120.0);
        texto.push_str("mundo");
        p.visible(&texto, 123.6);
        p.tras_visible(150.0);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 1, "piezas={:?}", piezas);
        assert_eq!(&texto[..piezas[0].0], "Hola mundo");
    }

    #[test]
    fn espacio_de_frase_no_parte() {
        // Hueco de frase de TeX (~2,6 espacios ≈ 9,3 pt) < umbral.
        let mut p = PartidorHuecos::nuevo(10.8);
        let mut texto = String::new();
        texto.push_str("Fin. ");
        p.visible(&texto, 100.0);
        p.tras_visible(115.0);
        texto.push_str("Siguiente");
        p.visible(&texto, 124.3);
        p.tras_visible(160.0);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 1, "piezas={:?}", piezas);
    }

    #[test]
    fn tres_espacios_si_parten() {
        // Hueco de exactamente 3 espacios (10,8 pt) llega al umbral.
        // El visible se registra ANTES de añadir su texto, como en el
        // bucle del intérprete: si no, el recorte cogería el texto
        // que viene y la pieza no se cerraría donde toca.
        let mut p = PartidorHuecos::nuevo(10.8);
        let mut texto = String::new();
        texto.push_str("AAA   ");
        p.visible(&texto, 100.0);
        p.tras_visible(115.0);
        p.visible(&texto, 125.8);
        texto.push_str("BBB");
        p.tras_visible(140.0);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 2, "piezas={:?}", piezas);
        assert_eq!(&texto[..piezas[0].0], "AAA");
    }

    #[test]
    fn sin_visible_no_hay_piezas() {
        let p = PartidorHuecos::nuevo(10.8);
        let piezas = p.cerrar("   ");
        assert!(piezas.is_empty(), "piezas={:?}", piezas);
    }

    #[test]
    fn hueco_de_rotulo_no_parte_con_suelo_40() {
        // Fig 46.3 del Cosmos: «galaxias» termina en tx=438,6 y
        // «Hoy día» empieza en tx=471,0 (hueco 32,4 pt). Con el suelo
        // de 40 pt no se parte: es el hueco entre rótulos de una
        // figura, no un salto de columna. Sin el suelo, el rótulo se
        // partía, su primera sublínea quedaba con 2 segmentos y la
        // región se degradaba por encabezado sin datos (y las pruebas
        // WD de divisoria exigen que ese caso degrade, no que sea
        // tabla: el arreglo del encabezado se retiró por ellas).
        let mut p = PartidorHuecos::nuevo(40.0);
        let mut texto = String::new();
        texto.push_str("Etapa de formación de las primeras galaxias   ");
        p.visible(&texto, 332.5);
        p.tras_visible(438.6);
        p.visible(&texto, 471.0);
        texto.push_str("Hoy día");
        p.tras_visible(545.7);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 1, "piezas={:?}", piezas);
    }

    #[test]
    fn hueco_de_cargo_si_parte_con_suelo_40() {
        // Cargos del cierre del padrón: «ADMINISTRATIVA» termina en
        // tx=379,3 y «SECRETARIO» empieza en tx=432,4 (hueco
        // 53,1 pt). Con el suelo de 40 pt sí se parte: es un salto
        // real de columna.
        let mut p = PartidorHuecos::nuevo(40.0);
        let mut texto = String::new();
        texto.push_str("SECRETARIA DE ORGANIZACIÓN ADMINISTRATIVA   ");
        p.visible(&texto, 57.6);
        p.tras_visible(379.3);
        p.visible(&texto, 432.4);
        texto.push_str("SECRETARIO");
        p.tras_visible(516.5);
        let piezas = p.cerrar(&texto);
        assert_eq!(piezas.len(), 2, "piezas={:?}", piezas);
        assert_eq!(&texto[..piezas[0].0], "SECRETARIA DE ORGANIZACIÓN ADMINISTRATIVA");
    }

    #[test]
    fn umbral_hueco_columna_tiene_suelo_40() {
        // Arial 12,9 (padrón): 3 espacios son 10,8 pt < 40 pt, así
        // que manda el suelo. Con fuente grande (60 pt) manda el
        // triple del espacio (59,9 pt).
        assert_eq!(umbral_hueco_columna(278.0, 12.9, 1.0), 40.0);
        let grande = umbral_hueco_columna(333.0, 60.0, 1.0);
        assert!((grande - 59.94).abs() < 0.01, "umbral={}", grande);
    }
}

