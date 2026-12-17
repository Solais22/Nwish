//! Lectura de un PDF con lopdf: extracción de texto con posición.
//! Todo el intérprete de content streams y la decodificación de fuentes
//! es código nuestro; lopdf solo se usa para abrir el archivo y dar acceso
//! a los objetos y a los streams ya descomprimidos.

use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;
use std::error::Error;
use crate::pdf_entrada_color::{color_dominante_shading, color_dominante_tiling, es_sombreado_gouraud, numeros_array};
use crate::config::Config;
use crate::pdf_entrada_color::{EspacioColorResuelto, ExtGState, resolver_espacio_color};
use crate::pdf_entrada_filtros::{descomprimir_stream, filtros_de, pelar_filtros};
pub use crate::pdf_entrada_formularios::{MetadatosPdf, PdfLeido, RangoEtiqueta, TipoCampo};
use crate::pdf_entrada_formularios::{evaluar_ocmd, resolver_destino};
pub use crate::pdf_entrada_cifrado::{leer_pdf, leer_pdf_con_contrasena};
use crate::pdf_entrada_texto::{InfoFuente, cadena_pdf_a_str, fecha_pdf_a_iso};
use crate::pdf_entrada_texto::{leer_fuente, marcar_negrita_sintetica};
use crate::pdf_entrada_texto::{EstadoTexto, Token, Tokenizador};
use crate::pdf_entrada_dibujos::{agrupar_dibujos_densos, clasificar_forma, fusionar_pintura_duplicada};
#[cfg(test)]
use crate::pdf_entrada_dibujos::dibujo_consumido;
use crate::pdf_entrada_interprete::Interprete;
use crate::pdf_reparacion::{
    dict_get, nombre_a_str, recolectar_streams_contents, resolver,
    stream_contenido_huerfano,
};

/// Un fragmento de texto con su posición (origen arriba-izquierda, puntos).
#[derive(Debug, Clone)]
pub struct Fragmento {
    pub texto: String,
    /// x del inicio, en puntos desde la izquierda.
    pub x: f32,
    /// y de la línea base, en puntos desde arriba.
    pub y: f32,
    /// Tamaño de fuente efectivo, en puntos.
    pub tamano: f32,
    pub negrita: bool,
    pub cursiva: bool,
    /// Avance total del fragmento, en puntos.
    pub ancho: f32,
    /// Color de relleno del texto (RGB 0-255). None = negro.
    pub color: Option<(u8, u8, u8)>,
    /// Familia de la fuente del PDF (p. ej. "Montserrat"), sin el
    /// prefijo de subconjunto ni el sufijo de estilo del BaseFont.
    pub fuente: String,
    /// URI si el fragmento es (o forma parte de) un hipervínculo.
    pub enlace: Option<String>,
    /// Nombre del marcador interno si el fragmento es un enlace
    /// interno (/GoTo, v0.15, Paquete C): "dest_N" con N = página
    /// destino. None = no es enlace interno.
    pub enlace_interno: Option<String>,
    /// Ángulo de rotación del texto en grados (0 = horizontal normal).
    pub angulo: f32,
    /// Texto en escritura vertical (v0.17, Paquete D): la fuente trae
    /// /WMode 1 y los glifos avanzan de arriba abajo en una columna
    /// (no es texto girado con Tm). La reconstrucción lo ordena como
    /// columna vertical (de arriba abajo, columnas de derecha a
    /// izquierda), no como texto rotado.
    pub vertical: bool,
    /// Id de nota al pie (2, 3, ...) si este fragmento es una referencia
    /// a una nota al pie; lo marca la reconstrucción, no la lectura.
    pub nota_pie: Option<usize>,
    /// Subrayado/tachado: lo marca la reconstrucción al emparejar el
    /// fragmento con una línea fina dibujada (ver LineaFina).
    pub subrayado: bool,
    pub tachado: bool,
    /// Orden de dibujo en el content stream (0, 1, 2, ...): sirve para
    /// saber si una imagen se dibujó antes del texto que la tapa.
    pub orden: u32,
    /// Desplazamiento vertical de la línea base respecto a la del
    /// renglón, en puntos (v0.11): negativo = elevado (superíndice),
    /// positivo = bajado (subíndice). Viene del operador Ts (elevación
    /// de texto) o lo marca la reconstrucción cuando el fragmento va
    /// desplazado con Tm/Td. 0 = en la línea base.
    pub desplazamiento: f32,
    /// Color de resaltado de Word (w:highlight) si el fragmento está
    /// cubierto por una anotación /Highlight (v0.11); lo marca la
    /// reconstrucción, no la lectura.
    pub resaltado: Option<String>,
    /// MCID del contenido marcado (/Tag << /MCID n >> BDC) que envuelve
    /// este fragmento (v0.14): es la llave para buscar su elemento en
    /// el árbol de estructura del PDF etiquetado. None = el texto no
    /// está marcado (PDF sin etiquetar o fuera de BDC).
    pub mcid: Option<u32>,
    /// Posición del fragmento en el recorrido del árbol de estructura
    /// (v0.14): el orden de lectura lógico del documento. La
    /// reconstrucción lo usa cuando la página trae estructura.
    pub orden_estructura: Option<usize>,
    /// Rol del bloque de estructura que contiene este fragmento
    /// (v0.14): H1/H2/H3, Párrafo, etc. La reconstrucción lo usa para
    /// el nivel de título en vez de deducirlo solo del tamaño.
    pub rol_estructura: Option<crate::estructura::RolEstructura>,
    /// Idioma del fragmento (/Lang del elemento de estructura que lo
    /// contiene, v0.17, Paquete D), ya normalizado para Word
    /// ("es-MX", "en-US"...). None = el del documento. La
    /// reconstrucción lo escribe como w:lang en la corrida cuando
    /// difiere del idioma del documento.
    pub lang: Option<String>,
    /// Nombre completo del campo AcroForm del que viene este fragmento
    /// (v0.15, Paquete C): el valor del campo no está dibujado como
    /// texto en el contenido de la página (vive en /V y en la
    /// apariencia del widget), así que se inyecta aquí como fragmento
    /// en su rectángulo para que salga como control de contenido
    /// (w:sdt) en el Word. None = texto normal del PDF.
    pub campo_formulario: Option<String>,
    /// True si el fragmento lo recuperó el OCR (v0.50, W1b): el OCR
    /// lee píxeles, no la capa de texto del PDF, así que sus
    /// fragmentos son texto lineal sin estructura tabular y no
    /// participan en la detección de tablas (ver `region_a_tabla`).
    pub de_ocr: bool,
    /// Clase de artefacto declarada por el productor (v0.87, R135):
    /// Some(Encabezado) o Some(Pie) si el fragmento venía dentro de
    /// un `/Artifact << /Subtype /Header|/Footer >>`. El productor ya
    /// dijo qué es: la reconstrucción lo trata como encabezado/pie
    /// (detector de repetidos con zona declarada, sin descarte por
    /// folio, marca de producción ni zona de pie) en vez de
    /// adivinarlo solo por posición. None = texto normal, o texto
    /// de un artefacto descartable (ese no llega a fragmento: se
    /// cuenta en `ConteosArtefacto`).
    pub artefacto: Option<ClaseArtefacto>,
    /// x de página de cada carácter de `texto` (v0.90, R138): la
    /// posición donde el productor dibujó cada glifo, en el mismo
    /// orden que los caracteres. Qué pasa: un glifo de fuente de
    /// respaldo (el saltillo ʼ del didxazá, un «:») va en su propio
    /// Tj dentro del span de la línea principal, y al ordenar por
    /// arranque de fragmento caía al final de la línea. Por qué: el
    /// fragmento solo guardaba su x y su ancho total, no dónde va
    /// cada glifo. Con la x por glifo, la línea se entrelaza por
    /// posición de glifo (ver `entrelazar_contenidos` en lineas.rs).
    /// Vacío si el fragmento no viene del intérprete (formulario,
    /// OCR, sintético) o si el texto se transformó después: quien
    /// lo usa exige que mida lo mismo que `texto` en caracteres y
    /// si no, estima las posiciones por anchos típicos.
    pub glifos_x: Vec<f32>,
}

/// Clase de un bloque `/Artifact` según su `/Type` y `/Subtype`
/// (v0.87, R135). Qué pasa: hasta v0.86 cualquier `/Artifact` se
/// descartaba sin leer el subtipo y sin contar, así que el
/// encabezado y el pie de un PDF etiquetado normal desaparecían y
/// el verificador daba ~100% sobre el documento mutilado. Por qué:
/// un contador de artefactos no distingue contenido de decoración
/// y el `EMC` decrementaba cerrara lo que cerrara, filtrando texto
/// tras un bloque anidado. Regla general: pila por bloque con la
/// clase leída de `/Subtype` (dict en línea o `/Properties`);
/// Header/Footer es contenido y se conserva marcado; el resto
/// (paginación suelta, marca de agua, disposición) se descarta
/// como manda la norma, pero contado y declarado en el reporte y
/// en el denominador del verificador: nunca borrado silencioso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaseArtefacto {
    /// `/Subtype /Header`: encabezado real, se conserva.
    Encabezado,
    /// `/Subtype /Footer`: pie real, se conserva.
    Pie,
    /// `/Type /Pagination` sin subtipo Header/Footer: folio o
    /// numeración suelta. Se descarta contado (el número de página
    /// lo pone Word con su campo PAGE cuando toca).
    Paginacion,
    /// `/Subtype /Watermark`: marca de agua. Se descarta contada.
    MarcaAgua,
    /// `/Type /Layout|/Page|/Background`, sin subtipo o subtipo
    /// desconocido: decoración/disposición. Se descarta contada.
    Disposicion,
}

impl ClaseArtefacto {
    /// Clase desde el `/Type` y el `/Subtype` del dict de
    /// propiedades del artefacto (cualquiera puede faltar). El
    /// subtipo manda sobre el tipo: el patrón normal es
    /// `<< /Type /Pagination /Subtype /Header >>`.
    pub fn desde(tipo: Option<&str>, subtipo: Option<&str>) -> Self {
        match subtipo {
            Some("Header") => ClaseArtefacto::Encabezado,
            Some("Footer") => ClaseArtefacto::Pie,
            Some("Watermark") => ClaseArtefacto::MarcaAgua,
            _ => match tipo {
                Some("Pagination") => ClaseArtefacto::Paginacion,
                _ => ClaseArtefacto::Disposicion,
            },
        }
    }

    /// True si el texto de esta clase es contenido que se conserva
    /// (encabezado/pie reales); false si se descarta contado.
    pub fn conserva(self) -> bool {
        matches!(self, ClaseArtefacto::Encabezado | ClaseArtefacto::Pie)
    }

    /// Nombre en español para el reporte.
    pub fn nombre(self) -> &'static str {
        match self {
            ClaseArtefacto::Encabezado => "encabezado",
            ClaseArtefacto::Pie => "pie",
            ClaseArtefacto::Paginacion => "paginación",
            ClaseArtefacto::MarcaAgua => "marca de agua",
            ClaseArtefacto::Disposicion => "disposición/decoración",
        }
    }
}

/// Conteos de artefactos de una página o de todo el documento
/// (v0.87, R135): fragmentos conservados por ser encabezado/pie
/// declarados y fragmentos/palabras descartados por clase. Es la
/// declaración que sustituye al borrado silencioso: el reporte lo
/// imprime y el verificador suma las palabras descartadas a su
/// denominador, así que no puede dar 100% sobre lo mutilado.
#[derive(Debug, Clone, Default)]
pub struct ConteosArtefacto {
    pub conservados_encabezado: usize,
    pub conservados_pie: usize,
    pub descartados_paginacion_fragmentos: usize,
    pub descartados_paginacion_palabras: usize,
    pub descartados_marca_agua_fragmentos: usize,
    pub descartados_marca_agua_palabras: usize,
    pub descartados_disposicion_fragmentos: usize,
    pub descartados_disposicion_palabras: usize,
}

impl ConteosArtefacto {
    /// Registra un fragmento de texto visible de la clase dada
    /// (conservado si es encabezado/pie, descartado si no).
    pub fn registrar(&mut self, clase: ClaseArtefacto, palabras: usize) {
        match clase {
            ClaseArtefacto::Encabezado => self.conservados_encabezado += 1,
            ClaseArtefacto::Pie => self.conservados_pie += 1,
            ClaseArtefacto::Paginacion => {
                self.descartados_paginacion_fragmentos += 1;
                self.descartados_paginacion_palabras += palabras;
            }
            ClaseArtefacto::MarcaAgua => {
                self.descartados_marca_agua_fragmentos += 1;
                self.descartados_marca_agua_palabras += palabras;
            }
            ClaseArtefacto::Disposicion => {
                self.descartados_disposicion_fragmentos += 1;
                self.descartados_disposicion_palabras += palabras;
            }
        }
    }

    /// Suma los conteos de una página a los del documento.
    pub fn sumar(&mut self, otro: &ConteosArtefacto) {
        self.conservados_encabezado += otro.conservados_encabezado;
        self.conservados_pie += otro.conservados_pie;
        self.descartados_paginacion_fragmentos += otro.descartados_paginacion_fragmentos;
        self.descartados_paginacion_palabras += otro.descartados_paginacion_palabras;
        self.descartados_marca_agua_fragmentos += otro.descartados_marca_agua_fragmentos;
        self.descartados_marca_agua_palabras += otro.descartados_marca_agua_palabras;
        self.descartados_disposicion_fragmentos += otro.descartados_disposicion_fragmentos;
        self.descartados_disposicion_palabras += otro.descartados_disposicion_palabras;
    }

    pub fn conservados(&self) -> usize {
        self.conservados_encabezado + self.conservados_pie
    }

    pub fn descartados_fragmentos(&self) -> usize {
        self.descartados_paginacion_fragmentos
            + self.descartados_marca_agua_fragmentos
            + self.descartados_disposicion_fragmentos
    }

    pub fn descartados_palabras(&self) -> usize {
        self.descartados_paginacion_palabras
            + self.descartados_marca_agua_palabras
            + self.descartados_disposicion_palabras
    }

    pub fn hay_algo(&self) -> bool {
        self.conservados() + self.descartados_fragmentos() > 0
    }
}

/// Censo de UNA página del original (v0.91, R140): lo que el árbol
/// de páginas y los flujos crudos declaran, contado sin pasar por
/// el intérprete ni por la reconstrucción.
#[derive(Debug, Clone, Default)]
pub struct CensoPagina {
    pub numero: u32,
    /// Flujos /Contents que la página declara (referencias, o
    /// elementos si /Contents es un array). 0 = página en blanco
    /// legítima o sin contenido declarado.
    pub flujos_declarados: usize,
    /// De los declarados, cuántos existen en el archivo y se
    /// pudieron descomprimir. Declarados > 0 y legibles = 0 es la
    /// firma del truncado: la página existe, su contenido no llegó.
    pub flujos_legibles: usize,
    /// Operadores que muestran texto (Tj, TJ, ', ") en los flujos
    /// legibles, contados sobre los bytes descomprimidos sin
    /// decodificar fuentes: incluye artefactos, invisible y capas
    /// ocultas, porque el denominador es el original entero.
    pub operaciones_texto: usize,
    /// Operadores Do (XObject: imagen o formulario) en los flujos.
    pub operaciones_imagen: usize,
}

/// Denominador independiente del verificador (v0.91, R140).
/// Qué pasa: la nota se calculaba sobre lo que la propia
/// extracción conservó; un PDF truncado tras la página 1 daba
/// «80 palabras en el PDF, 80 en el Word» y similitud 100%, porque
/// las páginas perdidas salían vacías en los dos lados y una
/// página vacía en ambos puntúa 100. Por qué: el denominador
/// salía de lo conservado, no del original. El censo cuenta el
/// original por otra vía — /Count del árbol de páginas, flujos
/// /Contents declarados contra legibles, operadores de texto e
/// imagen en los bytes crudos y presencia de %%EOF — antes de
/// extraer y sin depender de la reconstrucción. Con él, una
/// página declarada sin contenido legible puntúa 0 en la nota y
/// ninguna pérdida sin declarar puede dar 100%.
#[derive(Debug, Clone)]
pub struct CensoIndependiente {
    /// Páginas que declara el /Count del árbol de páginas (0 si
    /// no se pudo leer: manda entonces el nº de páginas leídas).
    pub paginas_declaradas_arbol: usize,
    /// El archivo trae su marca %%EOF al final. Sin ella el
    /// archivo puede estar truncado aunque todo lo leído parezca
    /// completo: no se puede certificar el 100%.
    pub eof_presente: bool,
    pub paginas: Vec<CensoPagina>,
}

impl Default for CensoIndependiente {
    fn default() -> Self {
        // Sin censo (construcciones de prueba) no se inventa una
        // pérdida: EOF presente y ninguna página declarada.
        CensoIndependiente {
            paginas_declaradas_arbol: 0,
            eof_presente: true,
            paginas: Vec::new(),
        }
    }
}

impl CensoIndependiente {
    pub fn operaciones_texto(&self) -> usize {
        self.paginas.iter().map(|p| p.operaciones_texto).sum()
    }
    pub fn operaciones_imagen(&self) -> usize {
        self.paginas.iter().map(|p| p.operaciones_imagen).sum()
    }
}

/// Cuenta operadores de texto (Tj, TJ, ', ") y Do en un flujo de
/// contenido descomprimido, sin decodificar nada: se saltan
/// cadenas (...), hexadecimales <...>, comentarios y los datos
/// binarios de una imagen en línea (BI...ID...EI), que podrían
/// fingir operadores. Es un censo de elementos del original, no
/// un conteo de palabras: las palabras exigen decodificar la
/// fuente, y esa vía es justo la que el denominador no debe
/// compartir con lo conservado.
pub(crate) fn contar_operaciones_censo(datos: &[u8]) -> (usize, usize) {
    let (mut texto, mut imagen) = (0usize, 0usize);
    let mut i = 0usize;
    let es_delim = |b: u8| {
        matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
            || b.is_ascii_whitespace()
    };
    while i < datos.len() {
        let b = datos[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'%' => {
                while i < datos.len() && datos[i] != b'\n' && datos[i] != b'\r' {
                    i += 1;
                }
            }
            b'(' => {
                // Cadena literal con paréntesis anidados y escapes.
                let mut profundidad = 1usize;
                i += 1;
                while i < datos.len() && profundidad > 0 {
                    match datos[i] {
                        b'\\' => i += 1,
                        b'(' => profundidad += 1,
                        b')' => profundidad -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            b'<' => {
                if datos.get(i + 1) == Some(&b'<') {
                    i += 2; // dict en línea
                } else {
                    while i < datos.len() && datos[i] != b'>' {
                        i += 1;
                    }
                    i += 1; // cadena hexadecimal
                }
            }
            b'>' => {
                i += if datos.get(i + 1) == Some(&b'>') { 2 } else { 1 };
            }
            b'/' => {
                // Nombre: no es operador.
                i += 1;
                while i < datos.len() && !es_delim(datos[i]) {
                    i += 1;
                }
            }
            b'[' | b']' | b'{' | b'}' => i += 1,
            _ => {
                let inicio = i;
                while i < datos.len() && !es_delim(datos[i]) {
                    i += 1;
                }
                if i == inicio {
                    i += 1;
                    continue;
                }
                match &datos[inicio..i] {
                    b"Tj" | b"TJ" | b"'" | b"\"" => texto += 1,
                    b"Do" => imagen += 1,
                    b"BI" => {
                        // Imagen en línea: tras ID viene un byte de
                        // espacio y los datos binarios hasta EI
                        // rodeado de espacio. Sin saltarlos, la
                        // basura binaria fingiría operadores.
                        let mut j = i;
                        let mut datos_binarios = None;
                        while j < datos.len() {
                            while j < datos.len() && datos[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            let ini = j;
                            while j < datos.len() && !es_delim(datos[j]) {
                                j += 1;
                            }
                            if &datos[ini..j] == b"ID" {
                                datos_binarios = Some(j + 1);
                                break;
                            }
                            if j == ini {
                                // Delimitador suelto (p. ej. el `/`
                                // de /W): sin avanzar, el escaneo
                                // de la imagen en línea no termina.
                                j += 1;
                            }
                            if j >= datos.len() {
                                break;
                            }
                        }
                        if let Some(mut k) = datos_binarios {
                            while k + 3 < datos.len() {
                                if datos[k].is_ascii_whitespace()
                                    && &datos[k + 1..k + 3] == b"EI"
                                    && (datos[k + 3].is_ascii_whitespace()
                                        || es_delim(datos[k + 3]))
                                {
                                    break;
                                }
                                k += 1;
                            }
                            i = (k + 3).min(datos.len());
                        } else {
                            i = datos.len();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    (texto, imagen)
}

/// Flujos que un /Contents declara: una referencia cuenta 1
/// (aunque el objeto no exista en el archivo: eso es justo la
/// pérdida que el censo debe ver), un array suma sus elementos y
/// una referencia a un array suma los del array.
fn flujos_declarados(doc: &Document, obj: &Object, profundidad: usize) -> usize {
    if profundidad > 4 {
        return 0;
    }
    match obj {
        Object::Reference(id) => match doc.get_object(*id) {
            Ok(Object::Array(arr)) => arr
                .iter()
                .map(|e| flujos_declarados(doc, e, profundidad + 1))
                .sum(),
            _ => 1,
        },
        Object::Array(arr) => arr
            .iter()
            .map(|e| flujos_declarados(doc, e, profundidad + 1))
            .sum(),
        Object::Stream(_) => 1,
        _ => 0,
    }
}

/// Levanta el censo independiente (v0.91, R140) sobre el documento
/// ya abierto (y descifrado, si lo estaba) y los bytes originales
/// del archivo, ANTES de extraer ninguna página: ni el intérprete
/// ni la reconstrucción pueden esconderle una página.
pub(crate) fn censar_documento(
    doc: &Document,
    paginas_doc: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    bytes_originales: &[u8],
) -> CensoIndependiente {
    // /Count del árbol de páginas: lo que el productor declaró,
    // aunque falten objetos de página en el archivo.
    let mut declaradas = 0usize;
    if let Ok(catalogo) = doc.catalog() {
        if let Some(paginas) = dict_get(catalogo, b"Pages") {
            if let Some(dict) = resolver(doc, paginas).and_then(|o| o.as_dict().ok()) {
                if let Some(conteo) = dict_get(dict, b"Count") {
                    if let Some(n) = resolver(doc, conteo).and_then(|o| o.as_i64().ok()) {
                        if n > 0 {
                            declaradas = n as usize;
                        }
                    }
                }
            }
        }
    }
    // %%EOF en la cola del archivo original (los incrementales
    // traen varios; basta el último tramo).
    let cola = &bytes_originales[bytes_originales.len().saturating_sub(2048)..];
    let eof_presente = cola.windows(5).any(|v| v == b"%%EOF");
    let mut paginas = Vec::with_capacity(paginas_doc.len());
    for (numero, id_pagina) in paginas_doc {
        let mut censo = CensoPagina {
            numero: *numero,
            ..CensoPagina::default()
        };
        if let Ok(dict) = doc.get_dictionary(*id_pagina) {
            if let Some(contents) = dict_get(dict, b"Contents") {
                censo.flujos_declarados = flujos_declarados(doc, contents, 0);
                let mut streams: Vec<lopdf::ObjectId> = Vec::new();
                recolectar_streams_contents(doc, contents, &mut streams, 0);
                for id_stream in streams {
                    let Ok(stream) = doc.get_object(id_stream).and_then(Object::as_stream)
                    else {
                        continue;
                    };
                    // Legible es que descomprima de verdad: la
                    // vía normal (descomprimir_stream) cae a los
                    // bytes crudos si no puede, y eso escondería
                    // un flujo corrupto tras un objeto presente.
                    // Se pelan los filtros por la vía estricta
                    // primero: lopdf devuelve Ok con una
                    // descompresión parcial de un Flate corrupto,
                    // y eso contaría legible un flujo perdido.
                    let filtros = filtros_de(&stream.dict);
                    let datos = if filtros.is_empty() {
                        stream.content.clone()
                    } else {
                        match pelar_filtros(&stream.content, &filtros, &stream.dict) {
                            Ok(c) => c,
                            Err(_) => continue,
                        }
                    };
                    censo.flujos_legibles += 1;
                    let (t, im) = contar_operaciones_censo(&datos);
                    censo.operaciones_texto += t;
                    censo.operaciones_imagen += im;
                }
            }
        }
        paginas.push(censo);
    }
    CensoIndependiente {
        paginas_declaradas_arbol: declaradas,
        eof_presente,
        paginas,
    }
}

/// Formato de una imagen extraída, lista para incrustar en el .docx.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoImagen {
    Jpeg,
    Png,
}

/// Una imagen incrustada del PDF, con su posición y tamaño en la página
/// (origen arriba-izquierda, puntos).
#[derive(Debug, Clone)]
pub struct ImagenExtraida {
    pub x: f32,
    pub y: f32,
    pub ancho_pt: f32,
    pub alto_pt: f32,
    /// Bytes listos para incrustar (JPEG tal cual, o PNG codificado).
    pub datos: Vec<u8>,
    pub formato: FormatoImagen,
    /// Nombre del XObject (p. ej. "Im0").
    pub nombre: String,
    /// Id del objeto del stream, para deduplicar la misma imagen repetida.
    pub id_objeto: lopdf::ObjectId,
    /// Orden de dibujo en el content stream (0, 1, 2, ...): una imagen
    /// de fondo se dibuja antes del texto que va encima de ella.
    pub orden: u32,
    /// MCID del contenido marcado que envuelve esta imagen (v0.14).
    pub mcid: Option<u32>,
    /// Texto alternativo de la figura (/Alt del árbol de estructura,
    /// v0.14): se escribe como descripción de la imagen en el .docx.
    /// Lo marca leer_pdf, no la lectura de la página.
    pub descripcion: Option<String>,
    /// (v0.42, punto 4) Orientación de la retícula al colocarla:
    /// la CTM no tiene rotación ni sesgo (b y c ≈ 0), así que los
    /// píxeles son paralelos a los ejes y el ráster se puede recortar
    /// por fracciones en x e y al cruzar el CropBox. Una imagen
    /// rotada no se recorta (se conserva entera, como antes).
    pub ejes_alineados: bool,
    /// (v0.42, punto 4) La CTM espeja la imagen en x (escala
    /// negativa en a) o en y (escala negativa en d): el lado visible
    /// en puntos es el contrario en píxeles al recortar.
    pub espejo_x: bool,
    pub espejo_y: bool,
    /// (v0.42, punto 4) Rectángulo como se pintó antes del recorte
    /// al CropBox (x0, y0, x1, y1): lo pone aplicar_cropbox cuando
    /// recorta el ráster. Las decisiones que comparan un dibujo con
    /// su imagen (respaldo, marco, grupo) usan este rectángulo, no
    /// el visible — igual que `rect_original` en dibujos y rellenos
    /// (v0.41, punto 2) —; la emisión sigue con el visible.
    pub rect_original: Option<(f32, f32, f32, f32)>,
}

/// Un enlace de anotación /Link de una página (rectángulo en coordenadas
/// PDF, origen abajo-izquierda, puntos).
#[derive(Debug, Clone)]
pub struct EnlacePdf {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// URI externa (/A /URI). Vacía si es un enlace interno.
    pub uri: String,
    /// Página destino (nº de página 1..N) si es un enlace interno
    /// (/A /GoTo o /Dest, v0.15, Paquete C). None = enlace externo.
    pub destino_pagina: Option<u32>,
}

/// Una anotación de una página que no es un enlace (v0.11):
/// comentario de texto, resaltado, texto libre u otra (sonido,
/// película, sello, adjunto...). El rectángulo va en coordenadas PDF
/// (origen abajo-izquierda, puntos).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TipoAnotacion {
    /// /Text: nota/comentario anclado a un punto de la página.
    Texto,
    /// /Highlight: resaltado sobre el texto cubierto (QuadPoints).
    Resaltado,
    /// /FreeText: texto libre en su rectángulo (como un cuadro de texto).
    TextoLibre,
    /// Otra anotación sin equivalente en Word (sonido, película, sello
    /// sin texto, archivo adjunto, widget...): solo se avisa.
    Otro(String),
}

#[derive(Debug, Clone)]
pub struct AnotacionPdf {
    pub tipo: TipoAnotacion,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Contenido de texto (/Contents), ya decodificado.
    pub contenido: String,
    /// Autor (/T), si lo trae.
    pub autor: String,
    /// Fecha (/M o /CreationDate) en ISO 8601, si se pudo leer.
    pub fecha: String,
    /// Color de la anotación (/C, RGB 0-255), si lo trae: en un
    /// Highlight es el fondo del resaltado; en un FreeText, el borde.
    pub color: Option<(u8, u8, u8)>,
    /// Color del texto del texto libre, del /DA ("... rg ... Tf").
    /// Si no lo trae, el texto usa /C.
    pub color_texto: Option<(u8, u8, u8)>,
    /// Cuadriláteros del resaltado (QuadPoints), en coordenadas PDF
    /// (origen abajo-izquierda): (x0, y0, x1, y1) por quad.
    pub quads: Vec<(f32, f32, f32, f32)>,
    /// Tamaño de fuente del texto libre, del /DA ("... 10 Tf").
    /// None = no se pudo leer; el escritor usa 11 pt.
    pub tamano_texto: Option<f32>,
    /// Grosor del borde del texto libre, del /BS /W o de /Border.
    /// None = 1 pt por defecto.
    pub grosor_borde: Option<f32>,
}

/// Una página extraída.
#[derive(Debug, Clone)]
pub struct PaginaExtraida {
    pub numero: u32,
    /// Ancho/alto del MediaBox (sin girar), en puntos.
    pub ancho_pt: f32,
    pub alto_pt: f32,
    /// Rotación de la página (/Rotate, heredada): 0, 90, 180 o 270.
    pub rotacion: u32,
    /// Rectángulo visible de la página (CropBox) en coordenadas de
    /// visualización (desde arriba, ya girado según /Rotate): (x0,
    /// y0, x1, y1). None = sin restricción (no hay CropBox, o es
    /// igual al MediaBox, o la página es un panel partido de un
    /// pliego/imposición, que se recupera entero). La reconstrucción
    /// recorta la pintura a este rectángulo (ver aplicar_cropbox);
    /// el texto nunca se descarta por él (ver ahí el porqué).
    pub cropbox: Option<(f32, f32, f32, f32)>,
    /// CropBox descartado por sospechoso (v0.43, punto 5): fracción
    /// de fragmentos de texto que caían enteramente fuera de él
    /// (0..1). None = el CropBox se consideró válido (o no había).
    /// Un CropBox de Illustrator puede ser un artefacto de la mesa de
    /// trabajo, no la zona visible: si más de un cuarto del texto
    /// queda fuera, no se recorta con él (se usa el MediaBox) y se
    /// avisa con el porcentaje medido.
    pub cropbox_descartado: Option<f32>,
    /// El descarte del CropBox vino por una figura entera fuera de él
    /// (v0.45, WE), no por el porcentaje de texto: una figura grande
    /// escondida por el recorte, junto con texto fuera, delata el
    /// mismo artefacto. El aviso lo dice así.
    pub cropbox_descartado_por_figura: bool,
    pub fragmentos: Vec<Fragmento>,
    /// La página referencia al menos una imagen (XObject /Image).
    pub tiene_imagen: bool,
    /// Imágenes extraídas con su posición y tamaño en la página.
    pub imagenes: Vec<ImagenExtraida>,
    /// Imágenes que no se pudieron decodificar (filtro no soportado, etc.).
    pub imagenes_fallidas: Vec<String>,
    /// La página tiene texto girado (rotado 90°/270°/180°).
    pub texto_rotado: bool,
    /// El contenido de la página se cortó por el límite de tokens
    /// (v0.12): estaba dañado o era demasiado complejo; puede faltar texto.
    pub contenido_truncado: bool,
    /// La página alcanzó la cota global de memoria (v0.95, R150):
    /// el resto de su contenido no se procesó. Degradación
    /// declarada en el reporte (E009) y en el verificador, que
    /// no puede dar 100% sobre una página recortada por la cota.
    pub cota_memoria: bool,
    /// Algún fragmento de la página se extrajo con la fuente por
    /// defecto (v0.28): la página no traía ninguna fuente legible y
    /// la reparación (v0.17) aún puede recuperar las reales.
    pub uso_fuente_defecto: bool,
    /// Número de glifos que no se pudieron decodificar a Unicode.
    pub glifos_sin_decodificar: usize,
    /// Segmentos horizontales dibujados (bordes de tabla, fondos de celda).
    pub reglas_horizontales: Vec<ReglaHorizontal>,
    /// Segmentos verticales dibujados (bordes de columna de tabla).
    pub reglas_verticales: Vec<ReglaVertical>,
    /// Rectángulos de color dibujados (fondos reales de celda/banda).
    pub rellenos: Vec<Relleno>,
    /// La página trae un rectángulo de color que cubre (casi) toda la
    /// página (fondo de diapositiva o de lienzo; puede ser blanco).
    pub fondo_pagina_completa: bool,
    /// Líneas finas horizontales (subrayados y tachados).
    pub lineas_finas: Vec<LineaFina>,
    /// Degradados pintados en la página (color dominante aproximado).
    pub degradados: Vec<Degradado>,
    /// Dibujos de vectores de la página (v0.9): trazados que no son
    /// líneas de tabla, subrayados, rellenos ni fondos.
    pub dibujos: Vec<DibujoVectorial>,
    /// Fragmentos de texto invisible descartados (Tr 3-7, v0.11).
    pub texto_invisible: usize,
    /// Anotaciones de la página que no son enlaces (v0.11).
    pub anotaciones: Vec<AnotacionPdf>,
    /// Fuentes de la página reescritas a su gemela métrica:
    /// (familia del PDF, familia escrita), sin repetir.
    pub fuentes_mapeadas: Vec<(String, String)>,
    /// Fragmentos e imágenes descartados por estar en capas ocultas
    /// (OCG, v0.15, Paquete C).
    pub contenido_oculto: usize,
    /// Artefactos de la página (v0.87, R135): encabezado/pie
    /// declarados conservados y texto de artefacto descartado por
    /// clase, contado para el reporte y el verificador.
    pub artefactos: ConteosArtefacto,
    /// Páginas destino de los enlaces internos (/GoTo) de esta página
    /// (v0.15, Paquete C): cada una lleva un marcador en el Word.
    pub destinos_enlace: Vec<u32>,
    /// Dibujos de vectores agrupados en racimos densos en esta página
    /// (v0.15, Paquete C).
    pub dibujos_agrupados: usize,
    /// Racimos densos formados en esta página (v0.15, Paquete C).
    pub racimos_dibujos: usize,
    /// Sombreados Gouraud/Coons y patrones de mosaico aproximados con
    /// su color dominante en esta página (v0.17, Paquete D).
    pub sombreados_aproximados: usize,
    /// Usos de un modo de fusión distinto de Normal (BM, v0.17).
    pub modos_fusion: usize,
    /// Usos de una máscara de suavizado (SMask, v0.17).
    pub mascaras_suavizado: usize,
    /// Tamaños de fuente usados como reserva para un Tf sin tamaño
    /// válido en esta página (v0.30): se avisan en el reporte.
    pub tamano_fuente_reserva: Vec<f32>,
    /// Mitad de una página con imposición partida (v0.33): sus
    /// coordenadas ya están re-mapeadas a su panel; su sección lleva
    /// márgenes mínimos (no los del documento) y no marca los
    /// márgenes globales.
    pub es_panel_impuesto: bool,
    /// La página tiene campos de formulario AcroForm (v0.15): aunque
    /// estén vacíos y no dejen fragmentos, la página no está vacía y
    /// no cuenta como página vacía en el reporte.
    pub tiene_campos: bool,
}

impl PaginaExtraida {
    /// Ancho efectivo de la página tal como se ve: con /Rotate 90 o 270
    /// el ancho y el alto se intercambian (la hoja queda apaisada).
    pub fn ancho_efectivo(&self) -> f32 {
        if self.rotacion == 90 || self.rotacion == 270 {
            self.alto_pt
        } else {
            self.ancho_pt
        }
    }

    /// Alto efectivo de la página tal como se ve.
    pub fn alto_efectivo(&self) -> f32 {
        if self.rotacion == 90 || self.rotacion == 270 {
            self.ancho_pt
        } else {
            self.alto_pt
        }
    }

    /// "vertical" si el alto efectivo es mayor que el ancho, si no
    /// "horizontal".
    pub fn orientacion(&self) -> &'static str {
        orientacion(self.ancho_efectivo(), self.alto_efectivo())
    }
}

/// Orientación de una hoja por su tamaño: "vertical" u "horizontal".
pub fn orientacion(ancho_pt: f32, alto_pt: f32) -> &'static str {
    if ancho_pt > alto_pt {
        "horizontal"
    } else {
        "vertical"
    }
}

/// Nombre del formato de hoja por su tamaño en puntos (tolerancia 2 pt),
/// con orientación: "Letter vertical", "A4 horizontal", o el tamaño en
/// puntos si no es un formato conocido.
pub fn nombre_formato(ancho_pt: f32, alto_pt: f32) -> String {
    let w = ancho_pt.min(alto_pt);
    let h = ancho_pt.max(alto_pt);
    let nombre = if (w - 612.0).abs() <= 2.0 && (h - 792.0).abs() <= 2.0 {
        "Letter"
    } else if (w - 612.0).abs() <= 2.0 && (h - 1008.0).abs() <= 2.0 {
        "Legal"
    } else if (w - 595.0).abs() <= 2.0 && (h - 842.0).abs() <= 2.0 {
        "A4"
    } else if (w - 420.0).abs() <= 2.0 && (h - 595.0).abs() <= 2.0 {
        "A5"
    } else if (w - 842.0).abs() <= 2.0 && (h - 1191.0).abs() <= 2.0 {
        "A3"
    } else if (w - 792.0).abs() <= 2.0 && (h - 1224.0).abs() <= 2.0 {
        "Tabloid"
    } else if (w - 522.0).abs() <= 2.0 && (h - 756.0).abs() <= 2.0 {
        "Executive"
    } else if (w - 516.0).abs() <= 2.0 && (h - 729.0).abs() <= 2.0 {
        "B5"
    } else if (w - 297.0).abs() <= 2.0 && (h - 420.0).abs() <= 2.0 {
        "A6"
    } else {
        return format!(
            "{:.0} × {:.0} pt ({})",
            ancho_pt,
            alto_pt,
            orientacion(ancho_pt, alto_pt)
        );
    };
    format!("{} {}", nombre, orientacion(ancho_pt, alto_pt))
}

/// Segmento horizontal dibujado en la página (borde de tabla, rectángulo
/// de fondo de celda o línea decorativa). Coordenadas desde arriba, en pt.
/// (v0.92, R141) `color`/`grosor_pt` son los MEDIDOS al pintar: el color
/// y el ancho de línea del trazo, o el color de relleno y el espesor si
/// el borde se dibujó como rectángulo fino relleno. None/0 = no medidos
/// (el segmento es el borde de un rectángulo de fondo grande, cuyo
/// relleno no es un borde, o viene de una construcción sintética): la
/// geometría vale igual, pero no se inventa un color de borde.
#[derive(Debug, Clone)]
pub struct ReglaHorizontal {
    pub y: f32,
    pub x0: f32,
    pub x1: f32,
    pub color: Option<(u8, u8, u8)>,
    pub grosor_pt: f32,
}

/// Segmento vertical dibujado en la página (borde de columna de tabla).
/// Coordenadas desde arriba, en pt: y0 arriba, y1 abajo.
/// `color`/`grosor_pt` medidos como en ReglaHorizontal (R141).
#[derive(Debug, Clone)]
pub struct ReglaVertical {
    pub x: f32,
    pub y0: f32,
    pub y1: f32,
    pub color: Option<(u8, u8, u8)>,
    pub grosor_pt: f32,
}

/// Un degradado pintado en la página (operador `sh` o relleno con un
/// patrón de sombreado). Coordenadas desde arriba, en pt: y0 arriba,
/// y1 abajo. El color es el DOMINANTE del degradado (el punto medio
/// de su función de color): un degradado no cabe en un .docx, así que
/// la reconstrucción lo aproxima con ese color como sombreado.
#[derive(Debug, Clone)]
pub struct Degradado {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub color: (u8, u8, u8),
}

impl Degradado {
    pub fn hex(&self) -> String {
        format!("{:02X}{:02X}{:02X}", self.color.0, self.color.1, self.color.2)
    }
}

/// Una línea fina horizontal dibujada en la página: subrayado o
/// tachado de un texto (línea trazada `m/l/S` con grosor de trazo, o
/// rectángulo fino relleno `re/f` como los que dibuja Skia/Chrome).
/// Coordenadas desde arriba, en pt: y es el borde superior de la
/// línea (para un trazo, su eje; para un rectángulo, su borde alto).
/// El subrayado va ~1-2 pt bajo la línea base del texto; el tachado
/// cruza la mitad de la altura del glifo. Un borde de tabla queda
/// ~4 pt o más bajo la base y abarca toda la celda, así que no se
/// confunde con ellos (ver la reconstrucción).
#[derive(Debug, Clone)]
pub struct LineaFina {
    pub x0: f32,
    pub y: f32,
    pub x1: f32,
    /// Grosor de la línea en pt (ancho de trazo o alto del rectángulo).
    pub grosor: f32,
    pub color: (u8, u8, u8),
}

/// Rectángulo de color dibujado en la página (fondo de celda, banda de
/// tabla, etc.). Coordenadas desde arriba, en pt: y0 arriba, y1 abajo.
/// Solo se registran rellenos con color (el blanco es "sin relleno").
#[derive(Debug, Clone)]
pub struct Relleno {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub color: (u8, u8, u8),
    /// Rectángulo como se pintó en el PDF, antes del recorte por
    /// CropBox (v0.40, corrección de títulos): None si el CropBox
    /// no lo recortó. La detección de cuadros de texto decide con
    /// este rectángulo (ver rect_pintado_relleno en
    /// reconstruccion.rs): el recorte mueve el borde superior al
    /// borde visible (y=180 en el Cosmos) y con el rectángulo
    /// recortado el título que vivía entre el borde pintado y el
    /// visible quedaba fuera de su cuadro.
    pub rect_original: Option<(f32, f32, f32, f32)>,
}

impl Relleno {
    pub fn hex(&self) -> String {
        format!("{:02X}{:02X}{:02X}", self.color.0, self.color.1, self.color.2)
    }
}

/// Forma nativa de Word a la que se puede convertir un dibujo simple
/// (v0.10, regla híbrida): una línea recta, un rectángulo, un
/// triángulo o una elipse se escriben como forma de Word editable
/// (DrawingML); todo lo demás (curvas, llaves, formas libres) va
/// como imagen rasterizada, que es el valor seguro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormaNativa {
    /// Un solo segmento recto (o varios colineales).
    Linea,
    /// Subcamino cerrado de 4 esquinas en ángulo recto.
    Rectangulo,
    /// Subcamino cerrado de 3 esquinas.
    Triangulo,
    /// Subcamino cerrado cuyos puntos encajan en una elipse.
    Elipse,
    /// (v0.66, R44) Forma libre: polilíneas/curvas/conectores que no
    /// son una figura simple pero caben en un custGeom de Word con
    /// sus coordenadas exactas. Antes (v0.10) iban a imagen.
    Libre,
}

/// Un dibujo de vectores del PDF (v0.9): un trazado pintado que no es
/// una línea de tabla, un subrayado, un relleno ni un fondo. P. ej. la
/// llave de un diagrama de PowerPoint: una sola línea negra de 3 pt
/// formada por 54 segmentos rectos cortos. La reconstrucción lo
/// rasteriza a PNG y lo pega en el .docx en su misma caja.
#[derive(Debug, Clone)]
pub struct DibujoVectorial {
    /// Esquina superior-izquierda de la caja, en puntos desde arriba.
    pub x: f32,
    pub y: f32,
    /// Tamaño de la caja en puntos.
    pub ancho_pt: f32,
    pub alto_pt: f32,
    /// Color del trazo (RGB 0-255) y grosor en puntos.
    pub color_trazo: (u8, u8, u8),
    pub grosor_pt: f32,
    /// El trazado se pintó con trazo (S o B): si es solo relleno (f),
    /// la forma nativa no lleva borde y el rasterizador no dibuja
    /// trazo (v0.10: antes se le inventaba un borde negro).
    pub con_trazo: bool,
    /// Color de relleno (RGB 0-255) si el trazado se pintó con relleno.
    pub color_relleno: Option<(u8, u8, u8)>,
    /// El trazado se pintó con relleno (f/B...): sus subcaminos
    /// cerrados llevan relleno además del trazo.
    pub con_relleno: bool,
    /// Forma nativa de Word si el trazado es una figura simple (v0.10,
    /// regla híbrida); None = va como imagen rasterizada.
    pub forma: Option<FormaNativa>,
    /// Subcaminos del trazado, ya aplanados a segmentos rectos: puntos
    /// en coordenadas LOCALES de la caja (origen en su esquina
    /// superior-izquierda, y hacia abajo, en puntos). Un subcamino
    /// cerrado repite su primer punto al final.
    pub polilineas: Vec<Vec<(f32, f32)>>,
    /// Orden de dibujo en el content stream.
    pub orden: u32,
    /// Rectángulo de la caja como se pintó en el PDF, antes del
    /// recorte por CropBox (v0.40, corrección de títulos): None si
    /// el CropBox no la recortó. Mismo uso que `rect_original` en
    /// Relleno (ver rect_pintado_dibujo en reconstruccion.rs).
    pub rect_original: Option<(f32, f32, f32, f32)>,
    /// Racimo multicolor (v0.42, punto 1): cuando un racimo agrupa
    /// trazos de distinta pintura (un logo o emblema), el racimo
    /// guarda aquí a sus miembros y el rasterizador pinta cada uno
    /// con su propio color y grosor. None = dibujo normal, de una
    /// sola pintura. La caja y las polilíneas del racimo son la unión
    /// de sus miembros (en coordenadas locales de la caja); el color
    /// y el grosor del racimo son los del primer miembro y solo
    /// valen como respaldo.
    pub grupo_multicolor: Option<Vec<DibujoVectorial>>,
    /// (v0.72, R57) Forma libre descompuesta de un racimo: una
    /// racha de pintura de un racimo que antes rasterizaba entero.
    /// Comparte la caja del racimo con sus hermanas, así que se
    /// ancla como el racimo agrupado (a su párrafo portador, en sus
    /// coordenadas del PDF); en línea, cada hermana ocuparía la
    /// altura entera del racimo y se apilarían. false = dibujo
    /// normal.
    pub de_racimo: bool,
    /// (v0.76, R78) Patrón punteado del trazo (operador d):
    /// (trazo, hueco) en pt; None = sólido. Se emite como
    /// a:prstDash en la forma nativa.
    pub punteado: Option<(f32, f32)>,
}

impl DibujoVectorial {
    /// Desplaza la caja (dx, dy) en puntos, y con ella a los
    /// miembros de un racimo multicolor (v0.42, punto 1): cada miembro
    /// guarda su caja en las MISMAS coordenadas absolutas que la caja
    /// del racimo, y el rasterizador pinta sus polilíneas por la
    /// diferencia (miembro − racimo). Si se mueve la caja sin mover a
    /// los miembros, sus trazos caen fuera del lienzo, el raster sale
    /// vacío y el dibujo se descarta en silencio (la corona del CSIC
    /// de la portada: partir la imposición movía solo la caja y su PNG
    /// no llegaba al .docx). Los partidores de pliego e imposición, el
    /// giro y el recorte por CropBox deben usar este método, nunca
    /// tocar `x`/`y` directamente en un dibujo que pueda ser racimo.
    pub fn desplazar(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        if let Some(miembros) = &mut self.grupo_multicolor {
            for m in miembros.iter_mut() {
                m.desplazar(dx, dy);
            }
        }
    }
}

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_color`.

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_formularios`.

/// Ejecuta `f` atrapando cualquier pánico y lo convierte en un error
/// limpio (v0.12). lopdf panica (en vez de devolver Err) con archivos
/// dañados: p. ej. un flujo de objetos con offsets corruptos hace
/// `&datos[305993..]` sobre un trozo de 31192 bytes y cerraba el proceso
/// de golpe (rc=101). Desde la v0.34 NO se toca el hook global de
/// pánico (parche 1 de otra IA sobre la v0.31, adaptado): cambiarlo en
/// cada llamada es estado compartido y puede interferir con
/// conversiones concurrentes (p. ej. desde una llamada externa); `catch_unwind` sigue
/// convirtiendo el pánico en error y el hook que instale la aplicación
/// anfitriona conserva el control de su propio registro. En el CLI el
/// hook por defecto de Rust imprime una línea de pánico antes de que
/// salga el error limpio con su código (E003).
pub(crate) fn atrapar_panico<T, F>(f: F, mensaje: &str) -> Result<T, Box<dyn Error>>
where
    F: FnOnce() -> Result<T, Box<dyn Error>> + std::panic::UnwindSafe,
{
    // No modificar el hook global: es estado compartido por todo el proceso y
    // puede interferir con conversiones concurrentes (por ejemplo, desde una llamada externa).
    // catch_unwind sigue convirtiendo el pánico en un error; el hook instalado
    // por la aplicación conserva el control de su propio registro.
    let r = std::panic::catch_unwind(f);
    match r {
        Ok(v) => v,
        Err(_) => Err(mensaje.into()),
    }
}

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_cifrado`.

// (v0.36) Este grupo vive ahora en `crate::pdf_reparacion`.

// ---------------------------------------------------------------------------
// Fuentes
// ---------------------------------------------------------------------------

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_texto`.



/// MCID de un BDC a partir de su pila de operandos (v0.14): el
/// diccionario en línea `<< /MCID n >>` lo trae directo; si el BDC
/// usa un nombre (`/P1 BDC`), el MCID está en /Properties de la
/// página bajo ese nombre. None si no hay MCID.
/// Visibilidad de un BDC de capa (/OC, v0.15, Paquete C): Some(true)
/// si el grupo es visible, Some(false) si es una capa oculta (o un
/// OCMD cuyas capas no están visibles), None si el BDC no es de capa.
/// Formas: `/OC /nombre BDC` (el nombre está en /Properties) o
/// `/OC << /OCGs [...] /P ... >> BDC` (dict en línea; las referencias
/// del array llegan como Numero(n), Numero(0), Palabra("R")).
pub(crate) fn oc_visible_de_pila(interp: &Interprete, pila: &[Token]) -> Option<bool> {
    let es_oc = matches!(pila.first(), Some(Token::Nombre(n)) if n == "OC");
    if !es_oc {
        return None;
    }
    let segundo = pila.get(1)?;
    match segundo {
        Token::Nombre(nombre) => {
            if let Some(id) = interp.propiedades_oc_id.get(nombre) {
                let id = *id;
                if let Ok(obj) = interp.doc.get_object(id) {
                    if let Ok(d) = obj.as_dict() {
                        return Some(visibilidad_propiedad_oc(interp, id, d));
                    }
                }
                return Some(interp.ocg_visible.get(&id).copied().unwrap_or(true));
            }
            if let Some(d) = interp.propiedades_oc_dict.get(nombre) {
                let d = d.clone();
                return Some(visibilidad_propiedad_oc_dict(interp, &d));
            }
            None
        }
        Token::Dict(entradas) => Some(visibilidad_ocmd_tokens(interp, entradas)),
        _ => None,
    }
}

/// Visibilidad de una propiedad OC por su dict (resuelto de una
/// referencia): /OCG -> su visibilidad en el mapa; /OCMD -> su /P.
fn visibilidad_propiedad_oc(
    interp: &Interprete,
    id: lopdf::ObjectId,
    dict: &Dictionary,
) -> bool {
    match dict_get(dict, b"Type").map(nombre_a_str).as_deref() {
        Some("OCMD") => evaluar_ocmd(dict, interp.doc, &interp.ocg_visible),
        _ => interp.ocg_visible.get(&id).copied().unwrap_or(true),
    }
}

/// Visibilidad de una propiedad OC en línea (sin referencia): un OCG
/// en línea no puede estar en /D /OFF (ahí solo hay referencias), así
/// que es visible; un OCMD en línea se evalúa por su /P.
fn visibilidad_propiedad_oc_dict(interp: &Interprete, dict: &Dictionary) -> bool {
    match dict_get(dict, b"Type").map(nombre_a_str).as_deref() {
        Some("OCMD") => evaluar_ocmd(dict, interp.doc, &interp.ocg_visible),
        _ => true,
    }
}

/// Visibilidad de un OCMD en línea (Token::Dict): /OCGs es un array de
/// referencias (Numero(n), Numero(0), Palabra("R")) y /P el predicado.
fn visibilidad_ocmd_tokens(interp: &Interprete, entradas: &[(String, Token)]) -> bool {
    let mut ids: Vec<lopdf::ObjectId> = Vec::new();
    let mut predicado = "AllOn";
    for (clave, valor) in entradas {
        match (clave.as_str(), valor) {
            ("OCGs", Token::Array(items)) => {
                let mut i = 0;
                while i + 2 < items.len() {
                    if let (Token::Numero(n), Token::Numero(g), Token::Palabra(r)) =
                        (&items[i], &items[i + 1], &items[i + 2])
                    {
                        if r == "R" && *g == 0.0 && *n >= 0.0 {
                            ids.push((*n as u32, 0));
                        }
                        i += 3;
                    } else {
                        i += 1;
                    }
                }
            }
            ("P", Token::Nombre(p)) => predicado = match p.as_str() {
                "AnyOn" | "AllOff" | "AnyOff" | "AllOn" => p.as_str(),
                _ => "AllOn",
            },
            ("VE", _) => return true, // expresión: no se evalúa, visible
            _ => {}
        }
    }
    if ids.is_empty() {
        return true;
    }
    let vis = |id: &lopdf::ObjectId| interp.ocg_visible.get(id).copied().unwrap_or(true);
    match predicado {
        "AnyOn" => ids.iter().any(vis),
        "AllOff" => ids.iter().all(|id| !vis(id)),
        "AnyOff" => ids.iter().any(|id| !vis(id)),
        _ => ids.iter().all(vis),
    }
}

pub(crate) fn mcid_de_pila(propiedades: &HashMap<String, u32>, pila: &[Token]) -> Option<u32> {
    for t in pila {
        match t {
            Token::Dict(entradas) => {
                for (clave, valor) in entradas {
                    if clave == "MCID" {
                        if let Token::Numero(n) = valor {
                            if *n >= 0.0 && *n <= u32::MAX as f32 {
                                return Some(*n as u32);
                            }
                        }
                    }
                }
            }
            Token::Nombre(nombre) => {
                if let Some(m) = propiedades.get(nombre) {
                    return Some(*m);
                }
            }
            _ => {}
        }
    }
    None
}

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_texto`.

// ---------------------------------------------------------------------------
// Tokenizador de content streams
// ---------------------------------------------------------------------------

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_texto`.

/// Gira toda la geometría de una página con /Rotate a espacio de
/// visualización (v0.18): el texto, las imágenes, las reglas, los
/// rellenos, los degradados, las líneas finas, los dibujos y las
/// anotaciones pasan de coordenadas sin girar a coordenadas de la
/// página tal como se ve (ancho/alto efectivos, y desde arriba).
/// Sin esto, el orden de lectura de una página girada era el del
/// diseño sin girar, que no es el orden en que se lee en pantalla
/// (p. ej. en /Rotate 90 el texto corre de arriba abajo por columnas
/// y se lee por columnas de izquierda a derecha). La transformada
/// usa el MediaBox (W×H). El CropBox no se aplica aquí: se lee en
/// leer_pagina y se guarda en pagina.cropbox (en estas mismas
/// coordenadas visuales); el recorte lo hace aplicar_cropbox en la
/// reconstrucción, después de partir pliegos e imposiciones.
/// El ángulo de cada fragmento se compone con la rotación de la
/// página para que la reconstrucción lo ordene: -90 = columna que se
/// lee de arriba abajo, +90 = de abajo arriba, 0 = horizontal (el
/// texto boca abajo, ±180, se lee como horizontal normal). Cuando el
/// texto queda horizontal, x es su borde izquierdo; cuando queda en
/// vertical, x es la x de la base (clave de columna) e y es la parte
/// alta del tramo.
/// Gira un dibujo con la página (v0.42, punto 1): la misma regla
/// que girar_pagina_a_visual aplicaba en línea a cada dibujo — caja
/// como una imagen y polilíneas locales giradas (origen en la esquina
/// superior-izquierda de la caja) — con recursión a los miembros de
/// un racimo multicolor: cada miembro guarda su caja en coordenadas
/// absolutas de página y sus polilíneas locales a su caja, así que se
/// gira con la misma regla y las mismas dimensiones de página que el
/// dibujo exterior. Sin la recursión, en una página girada el racimo
/// movería su caja pero sus miembros quedarían en su sitio, el raster
/// saldría vacío y el dibujo se descartaría en silencio (el mismo
/// fallo que el partir de la imposición de la portada, que movía la
/// caja sin mover a los miembros). También gira rect_original, la caja
/// como se pintó, con la misma regla de esquinas.
fn girar_dibujo(d: &mut DibujoVectorial, rot: u32, w: f32, h: f32) {
    let (x, y, an, al) = (d.x, d.y, d.ancho_pt, d.alto_pt);
    let (nx, ny, nan, nal) = match rot {
        90 => (h - (y + al), x, al, an),
        270 => (y, w - (x + an), al, an),
        _ => (w - (x + an), h - (y + al), an, al),
    };
    d.x = nx;
    d.y = ny;
    d.ancho_pt = nan;
    d.alto_pt = nal;
    for poli in &mut d.polilineas {
        for p in poli.iter_mut() {
            *p = match rot {
                90 => (al - p.1, p.0),
                270 => (p.1, an - p.0),
                _ => (an - p.0, al - p.1),
            };
        }
    }
    if let Some((x0, y0, x1, y1)) = d.rect_original {
        let (rx0, ry0, rx1, ry1) = match rot {
            90 => (h - y1, x0, h - y0, x1),
            270 => (y0, w - x1, y1, w - x0),
            _ => (w - x1, h - y1, w - x0, h - y0),
        };
        d.rect_original = Some((rx0, ry0, rx1, ry1));
    }
    if let Some(miembros) = &mut d.grupo_multicolor {
        for m in miembros.iter_mut() {
            girar_dibujo(m, rot, w, h);
        }
    }
}

fn girar_pagina_a_visual(pag: &mut PaginaExtraida) {
    let rot = pag.rotacion;
    if rot == 0 {
        return;
    }
    let (w, h) = (pag.ancho_pt, pag.alto_pt);
    // Delta para componer el ángulo Tm con la rotación de página:
    // en 90°/270° el texto horizontal pasa a vertical (y viceversa).
    let delta = if rot == 180 { 180.0 } else { 270.0 };
    for f in &mut pag.fragmentos {
        let (x, y, an) = (f.x, f.y, f.ancho);
        // Escritura vertical (WMode 1, v0.25): en una página girada
        // 90°/270° la columna pasa a horizontal en pantalla y el ángulo
        // compuesto (90° + 270°) se anularía a 0°, con lo que caería en
        // el camino normal y su orden saldría al revés en /Rotate 90
        // (las columnas se leerían de izquierda a derecha en vez de
        // derecha a izquierda, que es el orden de la escritura
        // vertical). Se mantiene en el camino de rotados: x sigue
        // siendo la columna en espacio del autor (la clave con la que
        // reconstruir_rotados ordena las columnas de derecha a
        // izquierda) e y es la posición de la columna en pantalla.
        // Los fragmentos de una misma columna comparten x e y, así que
        // el orden dentro de la columna es el del flujo de contenido.
        if f.vertical && (rot == 90 || rot == 270) {
            f.x = x;
            f.y = if rot == 90 { x } else { w - x };
            f.angulo = 90.0;
            continue;
        }
        let mut a = f.angulo + delta;
        while a > 180.0 {
            a -= 360.0;
        }
        while a <= -180.0 {
            a += 360.0;
        }
        // Punto de inicio del texto en pantalla (desde arriba).
        let (sx, sy) = match rot {
            90 => (h - y, x),
            270 => (y, w - x),
            _ => (w - x, h - y),
        };
        // Posición guardada según la dirección en pantalla.
        let (nx, ny) = if a == 0.0 {
            // Horizontal de izquierda a derecha: el inicio es el
            // borde izquierdo.
            (sx, sy)
        } else if a == 180.0 || a == -180.0 {
            // Horizontal al revés: el inicio es el borde derecho.
            (sx - an, sy)
        } else if a < 0.0 {
            // Vertical de arriba abajo: la parte alta es el inicio.
            (sx, sy)
        } else {
            // Vertical de abajo arriba: la parte alta es el final.
            (sx, sy - an)
        };
        f.x = nx;
        f.y = ny;
        // El ángulo guardado es la clave de orden: el texto
        // horizontal (0° o ±180°) va por el camino normal de líneas.
        f.angulo = if a == 0.0 || a == 180.0 || a == -180.0 {
            0.0
        } else {
            a
        };
    }
    // Imágenes: rectángulo desde arriba (esquina superior-izquierda).
    for img in &mut pag.imagenes {
        let (x, y, an, al) = (img.x, img.y, img.ancho_pt, img.alto_pt);
        let (nx, ny, nan, nal) = match rot {
            90 => (h - (y + al), x, al, an),
            270 => (y, w - (x + an), al, an),
            _ => (w - (x + an), h - (y + al), an, al),
        };
        img.x = nx;
        img.y = ny;
        img.ancho_pt = nan;
        img.alto_pt = nal;
    }
    // Reglas: en 90°/270° una horizontal se vuelve vertical y al revés.
    if rot == 90 || rot == 270 {
        let viejas_h = std::mem::take(&mut pag.reglas_horizontales);
        let viejas_v = std::mem::take(&mut pag.reglas_verticales);
        for r in viejas_h {
            let (x, y0, y1) = if rot == 90 {
                (h - r.y, r.x0, r.x1)
            } else {
                (r.y, w - r.x1, w - r.x0)
            };
            pag.reglas_verticales.push(ReglaVertical { x, y0, y1, color: r.color, grosor_pt: r.grosor_pt });
        }
        for r in viejas_v {
            let (y, x0, x1) = if rot == 90 {
                (r.x, h - r.y1, h - r.y0)
            } else {
                (w - r.x, r.y0, r.y1)
            };
            pag.reglas_horizontales.push(ReglaHorizontal { y, x0, x1, color: r.color, grosor_pt: r.grosor_pt });
        }
    } else {
        for r in &mut pag.reglas_horizontales {
            let (y, x0, x1) = (h - r.y, w - r.x1, w - r.x0);
            r.y = y;
            r.x0 = x0;
            r.x1 = x1;
        }
        for r in &mut pag.reglas_verticales {
            let (x, y0, y1) = (w - r.x, h - r.y1, h - r.y0);
            r.x = x;
            r.y0 = y0;
            r.y1 = y1;
        }
    }
    // Rellenos y degradados: rectángulos desde arriba.
    let girar_rect = |x0: f32, y0: f32, x1: f32, y1: f32| -> (f32, f32, f32, f32) {
        match rot {
            90 => (h - y1, x0, h - y0, x1),
            270 => (y0, w - x1, y1, w - x0),
            _ => (w - x1, h - y1, w - x0, h - y0),
        }
    };
    for r in &mut pag.rellenos {
        let (x0, y0, x1, y1) = girar_rect(r.x0, r.y0, r.x1, r.y1);
        r.x0 = x0;
        r.y0 = y0;
        r.x1 = x1;
        r.y1 = y1;
    }
    for d in &mut pag.degradados {
        let (x0, y0, x1, y1) = girar_rect(d.x0, d.y0, d.x1, d.y1);
        d.x0 = x0;
        d.y0 = y0;
        d.x1 = x1;
        d.y1 = y1;
    }
    // Líneas finas (subrayados): solo horizontales; en 90°/270° se
    // vuelven verticales y no tienen representación aquí: se
    // descartan (el texto girado no lleva subrayado en la
    // reconstrucción). En 180° se giran como rectas.
    if rot == 90 || rot == 270 {
        pag.lineas_finas.clear();
    } else {
        for l in &mut pag.lineas_finas {
            let (x0, y, x1) = (w - l.x1, h - l.y, w - l.x0);
            l.x0 = x0;
            l.y = y;
            l.x1 = x1;
        }
    }
    // Dibujos: caja como una imagen y polilíneas locales giradas
    // (origen en la esquina superior-izquierda de la caja). Un
    // racimo multicolor gira también a sus miembros (misma regla,
    // mismas dimensiones de página): sus cajas viven en coordenadas
    // absolutas de página y sus polilíneas son locales a su caja.
    for d in &mut pag.dibujos {
        girar_dibujo(d, rot, w, h);
    }
    // Anotaciones: rectángulo y quads en coordenadas PDF (origen
    // abajo-izquierda); se giran a espacio de visualización con el
    // mismo origen, para que la conversión a "desde arriba" de la
    // reconstrucción (alto_efectivo) siga valiendo.
    for a in &mut pag.anotaciones {
        let (x0, y0, x1, y1) = (a.x0, a.y0, a.x1, a.y1);
        let (nx0, ny0, nx1, ny1) = match rot {
            90 => (y0, w - x1, y1, w - x0),
            270 => (h - y1, x0, h - y0, x1),
            _ => (w - x1, h - y1, w - x0, h - y0),
        };
        a.x0 = nx0;
        a.y0 = ny0;
        a.x1 = nx1;
        a.y1 = ny1;
        for q in &mut a.quads {
            let (qx0, qy0, qx1, qy1) = *q;
            *q = match rot {
                90 => (qy0, w - qx1, qy1, w - qx0),
                270 => (h - qy1, qx0, h - qy0, qx1),
                _ => (w - qx1, h - qy1, w - qx0, h - qy0),
            };
        }
    }
}

/// Gira un rectángulo en coordenadas desde arriba (sin girar) a
/// espacio de visualización según /Rotate (v0.40): los mismos giros
/// de punto que girar_pagina_a_visual, aplicados a las 4 esquinas.
/// (w, h) son el ancho/alto del MediaBox sin girar.
fn girar_rect_a_visual(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    rot: u32,
    w: f32,
    h: f32,
) -> (f32, f32, f32, f32) {
    let gira_punto = |x: f32, y: f32| -> (f32, f32) {
        match rot {
            90 => (h - y, x),
            270 => (y, w - x),
            180 => (w - x, h - y),
            _ => (x, y),
        }
    };
    let esquinas = [
        gira_punto(x0, y0),
        gira_punto(x1, y0),
        gira_punto(x1, y1),
        gira_punto(x0, y1),
    ];
    let (mut nx0, mut ny0) = (f32::INFINITY, f32::INFINITY);
    let (mut nx1, mut ny1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (x, y) in esquinas {
        nx0 = nx0.min(x);
        ny0 = ny0.min(y);
        nx1 = nx1.max(x);
        ny1 = ny1.max(y);
    }
    (nx0, ny0, nx1, ny1)
}

/// Intersección de dos rectángulos (x0, y0, x1, y1): None si no se
/// tocan o el cruce es vacío (ancho o alto ≤ 0).
fn intersec_rect(
    a: (f32, f32, f32, f32),
    b: (f32, f32, f32, f32),
) -> Option<(f32, f32, f32, f32)> {
    let (x0, y0, x1, y1) = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    if x1 > x0 && y1 > y0 {
        Some((x0, y0, x1, y1))
    } else {
        None
    }
}

/// Recorta un segmento (x0, y0)-(x1, y1) al rectángulo (rx0, ry0,
/// rx1, ry1) en sus mismas coordenadas (Liang-Barsky): el segmento
/// visible, o None si queda entero fuera.
fn recortar_segmento(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: (f32, f32, f32, f32),
) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    // (p, q) por borde: p<0 entra, p>0 sale; q es la distancia al borde.
    for (p, q) in [
        (-dx, x0 - r.0),
        (dx, r.2 - x0),
        (-dy, y0 - r.1),
        (dy, r.3 - y0),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return None;
                }
                if t > t0 {
                    t0 = t;
                }
            } else {
                if t < t0 {
                    return None;
                }
                if t < t1 {
                    t1 = t;
                }
            }
        }
    }
    if t1 < t0 {
        return None;
    }
    Some((
        (x0 + t0 * dx, y0 + t0 * dy),
        (x0 + t1 * dx, y0 + t1 * dy),
    ))
}

/// Recorta las polilíneas de un dibujo (coords locales de su caja)
/// al rectángulo visible en esas mismas coords: cada segmento se
/// recorta y los tramos que continúan se encadenan en la misma
/// polilínea (un hueco mayor de 0.01 pt abre una nueva). Los
/// segmentos degenerados (un punto) se descartan.
fn recortar_polilineas(
    polilineas: &[Vec<(f32, f32)>],
    r: (f32, f32, f32, f32),
) -> Vec<Vec<(f32, f32)>> {
    let mut salida: Vec<Vec<(f32, f32)>> = Vec::new();
    for poli in polilineas {
        for tramo in poli.windows(2) {
            let (a, b) = (tramo[0], tramo[1]);
            let Some(((x0, y0), (x1, y1))) = recortar_segmento(a.0, a.1, b.0, b.1, r) else {
                continue;
            };
            if (x1 - x0).abs() <= 0.01 && (y1 - y0).abs() <= 0.01 {
                continue;
            }
            let continua = salida
                .last()
                .and_then(|p| p.last())
                .map(|u| (u.0 - x0).abs() <= 0.01 && (u.1 - y0).abs() <= 0.01)
                .unwrap_or(false);
            if continua {
                salida.last_mut().unwrap().push((x1, y1));
            } else {
                salida.push(vec![(x0, y0), (x1, y1)]);
            }
        }
    }
    salida
}

/// Recorta la pintura de una página a su CropBox (v0.40, regla
/// general: el recorte de la página pasa por toda la extracción y el
/// acomodo). Si la página no trae CropBox (cropbox None) no hace
/// nada. El recorte es EN EL SITIO: la página conserva el tamaño del
/// MediaBox y las coordenadas no se rebasan; solo se quita o se
/// recorta lo que queda fuera de lo visible:
///
/// - Rellenos, degradados, reglas, líneas finas y dibujos: se
///   recortan a la parte visible; lo que queda entero fuera se
///   descarta. Un dibujo que cruza el borde se recorta a su parte
///   visible (sus polilíneas se recortan y su forma se vuelve a
///   clasificar: un rectángulo cortado por arriba es una U, no un
///   rectángulo entero, y sale como imagen).
/// - Imágenes: la que queda entera fuera se descarta; la que cruza
///   el borde se recorta: su ráster se corta a la intersección con
///   el CropBox y se coloca con su tamaño ya corregido (v0.42,
///   punto 4, regla general para cualquier imagen que cruce). Si el
///   ráster no se puede recortar con seguridad (rotada, CMYK sin
///   convertir, bytes no decodificables) se conserva entera, como
///   antes; aquí no se pierde ninguna foto.
/// - Texto (fragmentos): NUNCA se descarta por el CropBox. Un
///   recorte que corta texto real destruye contenido: en el Cosmos
///   1.621 fragmentos (6.971 palabras: portada, créditos, índice,
///   títulos de capítulo) viven por encima del CropBox y el propio
///   gate de similitud (≥99,29%) las exige. El Word es un documento,
///   no una foto del visor: las palabras se conservan aunque el
///   visor no las muestre.
/// - Anotaciones: se recortan como los rectángulos (sus coords son
///   PDF, origen abajo-izquierda: se pasan a desde-arriba, se
///   recortan y se devuelven).
///
/// No se aplica a paneles partidos (cropbox None tras partir):
/// una imposición recupera contenido oculto a propósito (la
/// contraportada del Cosmos queda entera fuera del CropBox de la
/// p. 1) y un pliego es una hoja visible partida en dos.
/// Recorta un dibujo al rectángulo visible del CropBox (v0.40): el
/// cuerpo que aplicar_cropbox aplicaba en línea a cada dibujo, con la
/// caja como se pintó guardada en rect_original y las polilíneas
/// rebasadas a la nueva caja. Un rectángulo recortado sigue siendo un
/// rectángulo (su contorno se rehace); cualquier otro dibujo se
/// reclasifica por sus polilíneas recortadas. Devuelve false si el
/// dibujo queda entero fuera o sin polilíneas visibles.
fn recortar_dibujo_cropbox(d: &mut DibujoVectorial, vis: (f32, f32, f32, f32)) -> bool {
    let Some((x0, y0, x1, y1)) =
        intersec_rect((d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt), vis)
    else {
        return false;
    };
    // (v0.40, corrección de títulos) La caja como se pintó
    // queda guardada (ver rect_pintado_dibujo en
    // reconstruccion.rs): con la caja recortada, un rectángulo
    // interior aplanado al mismo borde superior ya no estaba
    // «estrictamente dentro» y su rectángulo exterior pasaba a
    // ser cuadro de texto.
    if (x0, y0, x1, y1) != (d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt) {
        d.rect_original = Some((d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt));
    }
    // Polilíneas a coords locales del rectángulo visible.
    let r_local = (x0 - d.x, y0 - d.y, x1 - d.x, y1 - d.y);
    let polis = recortar_polilineas(&d.polilineas, r_local);
    if polis.is_empty() {
        return false;
    }
    // Se rebasan a la nueva caja (origen en su esquina).
    let polis: Vec<Vec<(f32, f32)>> = polis
        .into_iter()
        .map(|p| {
            p.into_iter()
                .map(|(px, py)| (px - r_local.0, py - r_local.1))
                .collect()
        })
        .collect();
    d.x = x0;
    d.y = y0;
    d.ancho_pt = x1 - x0;
    d.alto_pt = y1 - y0;
    // Un rectángulo recortado sigue siendo un rectángulo (la
    // intersección de dos rectángulos): conserva su forma nativa
    // con la caja recortada, en vez de salir como imagen
    // rasterizada. Sin esto, los ~140 rectángulos del Cosmos que
    // cruzan el borde del CropBox (marcos de figura, bandas)
    // perdían la forma al partirse su contorno en dos polilíneas
    // y salían como PNG en línea: el Word pasaba de 56 a 194
    // PNGs y de 342 a 395 páginas en LibreOffice. El trazo, si
    // lo hay, gana una arista en el borde de corte (al filo de
    // la página visible, donde el visor corta el trazo): un
    // marco recortado se ve cerrado en vez de en U; preferible
    // a rasterizarlo y romper la paginación.
    if d.forma == Some(FormaNativa::Rectangulo) {
        let (w, h) = (d.ancho_pt, d.alto_pt);
        d.polilineas = vec![vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, 0.0)]];
        d.forma = Some(FormaNativa::Rectangulo);
    } else {
        d.polilineas = polis;
        d.forma = clasificar_forma(&d.polilineas);
    }
    true
}

/// Recorta un racimo multicolor al CropBox (v0.42, punto 1): cada
/// miembro se recorta con la misma regla que un dibujo solo (su caja
/// y sus polilíneas viven en las mismas coordenadas absolutas que la
/// caja del racimo); los miembros que quedan fuera se quitan, la caja
/// del racimo se vuelve a medir como la unión de los supervivientes y
/// sus polilíneas se rehacen como la unión de las de los miembros. Si
/// no sobrevive ningún miembro, el racimo se descarta. La forma del
/// racimo sigue siendo None: la unión de los trazos de un logo nunca
/// se reclasifica a forma nativa (sus polilíneas unidas no son una
/// figura simple).
fn recortar_racimo_cropbox(d: &mut DibujoVectorial, vis: (f32, f32, f32, f32)) -> bool {
    let Some((x0, y0, x1, y1)) =
        intersec_rect((d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt), vis)
    else {
        return false;
    };
    if (x0, y0, x1, y1) != (d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt) {
        d.rect_original = Some((d.x, d.y, d.x + d.ancho_pt, d.y + d.alto_pt));
    }
    let Some(miembros) = &mut d.grupo_multicolor else {
        return false;
    };
    miembros.retain_mut(|m| recortar_dibujo_cropbox(m, vis));
    if miembros.is_empty() {
        return false;
    }
    let nx0 = miembros.iter().map(|m| m.x).fold(f32::INFINITY, f32::min);
    let ny0 = miembros.iter().map(|m| m.y).fold(f32::INFINITY, f32::min);
    let nx1 = miembros
        .iter()
        .map(|m| m.x + m.ancho_pt)
        .fold(f32::NEG_INFINITY, f32::max);
    let ny1 = miembros
        .iter()
        .map(|m| m.y + m.alto_pt)
        .fold(f32::NEG_INFINITY, f32::max);
    let mut polilineas: Vec<Vec<(f32, f32)>> = Vec::new();
    for m in miembros.iter() {
        for poli in &m.polilineas {
            polilineas.push(
                poli.iter()
                    .map(|(x, y)| (m.x + x - nx0, m.y + y - ny0))
                    .collect(),
            );
        }
    }
    d.x = nx0;
    d.y = ny0;
    d.ancho_pt = nx1 - nx0;
    d.alto_pt = ny1 - ny0;
    d.polilineas = polilineas;
    d.forma = None;
    true
}

/// ¿Es sospechoso este CropBox? (v0.43, punto 5; v0.45, WE) Un
/// CropBox puede ser un artefacto de la mesa de trabajo, no la zona
/// visible: si más de un cuarto del texto queda fuera, o si
/// ArtBox/TrimBox discrepan en orientación con él, o si esconde una
/// figura entera grande junto con texto fuera (una figura completa
/// fuera del recorte, con su pie o cabeceras también cortados, es
/// contenido de la página, no algo escondido a propósito). Devuelve
/// Some((fracción de texto fuera, descarte por figura)) cuando hay
/// que usar el MediaBox en vez del CropBox. `vis` es el CropBox en
/// coordenadas de visualización (desde arriba).
fn sospecha_cropbox(
    fragmentos: &[Fragmento],
    imagenes: &[ImagenExtraida],
    vis: (f32, f32, f32, f32),
    orientacion_discrepa: bool,
) -> Option<(f32, bool)> {
    let (vx0, vy0, vx1, vy1) = vis;
    let total = fragmentos
        .iter()
        .filter(|f| !f.texto.trim().is_empty())
        .count();
    let fuera = fragmentos
        .iter()
        .filter(|f| {
            if f.texto.trim().is_empty() {
                return false;
            }
            let (fx0, fy0, fx1, fy1) = (f.x, f.y - f.tamano, f.x + f.ancho, f.y);
            fy1 < vy0 || fy0 > vy1 || fx1 < vx0 || fx0 > vx1
        })
        .count();
    let frac_fuera = if total > 0 {
        fuera as f32 / total as f32
    } else {
        0.0
    };
    // (v0.45, WE) Figura entera fuera: área ≥ 1% del CropBox (una
    // marca de imprenta o un filete no lo es; la menor del Cosmos
    // mide 6.238 pt², el 1,7% de su CropBox) Y al menos un fragmento
    // de texto fuera (una imagen grande sola y escondida puede ser
    // deliberada; cortada junto con texto, es contenido de la
    // página).
    let area_cropbox = (vx1 - vx0).max(0.0) * (vy1 - vy0).max(0.0);
    let figura_fuera = imagenes.iter().any(|img| {
        let fuera_img = img.y + img.alto_pt <= vy0
            || img.y >= vy1
            || img.x + img.ancho_pt <= vx0
            || img.x >= vx1;
        fuera_img && img.ancho_pt * img.alto_pt >= 0.01 * area_cropbox
    });
    let figura_escondida = figura_fuera && fuera > 0;
    if frac_fuera > 0.25 || orientacion_discrepa || figura_escondida {
        Some((frac_fuera, figura_escondida))
    } else {
        None
    }
}

pub fn aplicar_cropbox(pagina: &mut PaginaExtraida, config: &Config) {
    let Some((cx0, cy0, cx1, cy1)) = pagina.cropbox else {
        return;
    };
    let vis = (cx0, cy0, cx1, cy1);
    let ancho_pagina = pagina.ancho_pt;
    pagina.rellenos.retain_mut(|r| {
        if let Some((x0, y0, x1, y1)) = intersec_rect((r.x0, r.y0, r.x1, r.y1), vis) {
            // (v0.40, corrección de títulos) El rectángulo como se
            // pintó queda guardado: la detección de cuadros de texto
            // decide con él (ver rect_pintado_relleno en
            // reconstruccion.rs); con el rectángulo recortado el
            // título que vivía entre el borde pintado y el visible
            // quedaba fuera de su cuadro y perdía su nivel.
            if (x0, y0, x1, y1) != (r.x0, r.y0, r.x1, r.y1) {
                r.rect_original = Some((r.x0, r.y0, r.x1, r.y1));
            }
            r.x0 = x0;
            r.y0 = y0;
            r.x1 = x1;
            r.y1 = y1;
            true
        } else {
            false
        }
    });
    pagina.degradados.retain_mut(|d| {
        if let Some((x0, y0, x1, y1)) = intersec_rect((d.x0, d.y0, d.x1, d.y1), vis) {
            d.x0 = x0;
            d.y0 = y0;
            d.x1 = x1;
            d.y1 = y1;
            true
        } else {
            false
        }
    });
    pagina.reglas_horizontales.retain_mut(|r| {
        if r.y < cy0 || r.y > cy1 {
            return false;
        }
        let x0 = r.x0.max(cx0);
        let x1 = r.x1.min(cx1);
        if x1 > x0 {
            r.x0 = x0;
            r.x1 = x1;
            true
        } else {
            false
        }
    });
    pagina.reglas_verticales.retain_mut(|r| {
        if r.x < cx0 || r.x > cx1 {
            return false;
        }
        let y0 = r.y0.max(cy0);
        let y1 = r.y1.min(cy1);
        if y1 > y0 {
            r.y0 = y0;
            r.y1 = y1;
            true
        } else {
            false
        }
    });
    pagina.lineas_finas.retain_mut(|l| {
        if l.y < cy0 || l.y > cy1 {
            return false;
        }
        let x0 = l.x0.max(cx0);
        let x1 = l.x1.min(cx1);
        if x1 > x0 {
            l.x0 = x0;
            l.x1 = x1;
            true
        } else {
            false
        }
    });
    pagina.dibujos.retain_mut(|d| {
        // Un racimo multicolor se recorta miembro a miembro (v0.42,
        // punto 1): recortar solo su caja dejaría a los miembros con
        // sus coordenadas viejas y el raster saldría vacío.
        if d.grupo_multicolor.is_some() {
            recortar_racimo_cropbox(d, vis)
        } else {
            recortar_dibujo_cropbox(d, vis)
        }
    });
    // Imágenes: fuera entera → fuera; cruza → se recorta el ráster
    // a lo visible y se coloca con su tamaño ya corregido (v0.42,
    // punto 4). Si el ráster no se puede recortar con seguridad,
    // recortar_imagen_a_cropbox deja la imagen entera (falla segura:
    // el tamaño declarado no cambia y el comportamiento es el de
    // antes).
    pagina.imagenes.retain_mut(|img| {
        let Some((x0, y0, x1, y1)) = intersec_rect(
            (img.x, img.y, img.x + img.ancho_pt, img.y + img.alto_pt),
            vis,
        ) else {
            return false;
        };
        if (x0, y0, x1, y1) == (img.x, img.y, img.x + img.ancho_pt, img.y + img.alto_pt) {
            return true;
        }
        // (v0.48, W1) Una imagen a sangre (cubre el ancho de la
        // página) no se recorta por CropBox: es el fondo o el
        // contenido de la página, no una figura dentro del flujo;
        // recortarla dejaría al descubierto la banda de página que
        // tapa (la figura E/X/Y de la p. 193, 623 pt de ancho,
        // perdía 123 pt de alto y la banda azul de 607 pt quedaba
        // como un campo azul entero). Falla segura, como la regla de
        // área mínima: la geometría no cambia y el ráster queda entero.
        if img.ancho_pt >= ancho_pagina {
            return true;
        }
        // (v0.43, punto 8) Si lo visible es menos que la fracción
        // mínima, la imagen se conserva entera: una foto que asoma
        // un cuarto o menos por el CropBox saldría como una franja
        // fina (Fig 15.1) y se pierde el contenido. La geometría no
        // cambia y el ráster queda entero.
        let area_total = (img.ancho_pt * img.alto_pt).max(1.0);
        let area_visible = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
        if area_visible / area_total < config.cropbox_min_visible_frac {
            return true;
        }
        // (v0.42, punto 4) Contador temporal de depuración: con
        // NWISH_DEBUG_CROP=1 se registra cada recorte (página,
        // nombre, geometría antes/después) para medir cuántas
        // imágenes cruzan el CropBox en un documento real.
        let antes = (img.x, img.y, img.ancho_pt, img.alto_pt);
        let recorto =
            crate::pdf_entrada_imagenes::recortar_imagen_a_cropbox(img, (x0, y0, x1, y1));
        if recorto && img.rect_original.is_none() {
            // (v0.42, punto 4) La caja como se pintó, para que las
            // decisiones que comparan un dibujo con su imagen
            // (respaldo, marco, grupo) no se rompan con la caja
            // visible (ver rect_original en ImagenExtraida). Solo
            // la pone el primer recorte: la caja pintada no cambia.
            img.rect_original = Some((antes.0, antes.1, antes.0 + antes.2, antes.1 + antes.3));
        }
        if recorto && std::env::var_os("NWISH_DEBUG_CROP").is_some() {
            eprintln!(
                "[crop] pag {} {} ({},{}) {}x{} -> ({},{}) {}x{}",
                pagina.numero,
                img.nombre,
                antes.0,
                antes.1,
                antes.2,
                antes.3,
                img.x,
                img.y,
                img.ancho_pt,
                img.alto_pt
            );
        }
        true
    });
    pagina.tiene_imagen = !pagina.imagenes.is_empty();
    // Anotaciones (coords PDF, y hacia arriba): a desde-arriba, se
    // recortan y se devuelven (misma conversión que la
    // reconstrucción: y_arriba = alto_efectivo − y1).
    let alto = pagina.alto_efectivo();
    pagina.anotaciones.retain_mut(|a| {
        let (bx0, by0, bx1, by1) = (a.x0, alto - a.y1, a.x1, alto - a.y0);
        let Some((x0, y0, x1, y1)) = intersec_rect((bx0, by0, bx1, by1), vis) else {
            return false;
        };
        a.x0 = x0;
        a.y0 = alto - y1;
        a.x1 = x1;
        a.y1 = alto - y0;
        a.quads.retain_mut(|q| {
            let (qx0, qy0, qx1, qy1) = (q.0, alto - q.3, q.2, alto - q.1);
            if let Some((nx0, ny0, nx1, ny1)) = intersec_rect((qx0, qy0, qx1, qy1), vis) {
                *q = (nx0, alto - ny1, nx1, alto - ny0);
                true
            } else {
                false
            }
        });
        true
    });
    // Fondo de página completa: se vuelve a medir sobre los
    // rellenos ya recortados y la zona visible.
    pagina.fondo_pagina_completa = pagina.rellenos.iter().any(|r| {
        r.x1 - r.x0 >= 0.8 * (cx1 - cx0) && r.y1 - r.y0 >= 0.8 * (cy1 - cy0)
    });
}

pub(crate) fn leer_pagina(
    doc: &Document,
    num: u32,
    id_pagina: lopdf::ObjectId,
    ocg_visible: &HashMap<lopdf::ObjectId, bool>,
    paginas_por_id: &HashMap<lopdf::ObjectId, u32>,
    destinos: &HashMap<String, u32>,
    config: &Config,
    // Presupuesto global ya consumido por las páginas anteriores
    // (v0.95, R150): (elementos, bytes de texto, bytes de imagen).
    presupuesto_previo: (usize, usize, usize),
) -> Result<PaginaExtraida, Box<dyn Error>> {
    let dict_pagina = doc.get_dictionary(id_pagina)?;
    // MediaBox y Resources se heredan del árbol de páginas: se sube por
    // los padres hasta encontrarlos.
    let mut cadena_paginas: Vec<&Dictionary> = vec![dict_pagina];
    let mut actual = dict_pagina;
    while let Some(obj_padre) = dict_get(actual, b"Parent") {
        if let Some(resuelto) = resolver(doc, obj_padre) {
            if let Ok(d) = resuelto.as_dict() {
                cadena_paginas.push(d);
                actual = d;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    let buscar_heredado = |clave: &[u8]| -> Option<Object> {
        for d in &cadena_paginas {
            if let Ok(o) = d.get(clave) {
                return Some(o.clone());
            }
        }
        None
    };
    let mut alto_pt = 792.0f32;
    let mut ancho_pt = 612.0f32;
    // Esquinas del MediaBox en coords de usuario (origen
    // abajo-izquierda): hacen falta para situar el CropBox, que
    // puede no empezar en (0, 0).
    let mut media = (0.0f32, 0.0f32, 612.0f32, 792.0f32);
    if let Some(obj_mb) = buscar_heredado(b"MediaBox") {
        if let Some(resuelto) = resolver(doc, &obj_mb) {
            if let Ok(arr) = resuelto.as_array() {
                if arr.len() >= 4 {
                    let x0 = arr[0].as_float().unwrap_or(0.0);
                    let y0 = arr[1].as_float().unwrap_or(0.0);
                    let x1 = arr[2].as_float().unwrap_or(612.0);
                    let y1 = arr[3].as_float().unwrap_or(792.0);
                    ancho_pt = x1 - x0;
                    alto_pt = y1 - y0;
                    media = (x0, y0, x1, y1);
                }
            }
        }
    }
    // CropBox (heredado; si no hay, es el MediaBox): la región
    // visible de la página. En coords de usuario (origen
    // abajo-izquierda) se pasa a coords desde arriba (sin girar) y
    // luego a visual según /Rotate, con los mismos giros que
    // girar_pagina_a_visual. Si cubre toda la hoja no hay nada que
    // recortar y se guarda None.
    let mut crop = media;
    if let Some(obj_cb) = buscar_heredado(b"CropBox") {
        if let Some(resuelto) = resolver(doc, &obj_cb) {
            if let Ok(arr) = resuelto.as_array() {
                if arr.len() >= 4 {
                    let x0 = arr[0].as_float().unwrap_or(media.0);
                    let y0 = arr[1].as_float().unwrap_or(media.1);
                    let x1 = arr[2].as_float().unwrap_or(media.2);
                    let y1 = arr[3].as_float().unwrap_or(media.3);
                    crop = (x0, y0, x1, y1);
                }
            }
        }
    }
    // (rotacion aún no se ha leído aquí abajo; el rectángulo visual
    // se calcula después de leerla, antes de construir la página.)

    // Rotación de la página (/Rotate, heredada): 0, 90, 180 o 270.
    // Con 90/270 la hoja se ve girada: el ancho y el alto efectivos se
    // intercambian (ver ancho_efectivo/alto_efectivo).
    let mut rotacion = 0u32;
    if let Some(obj_rot) = buscar_heredado(b"Rotate") {
        if let Some(resuelto) = resolver(doc, &obj_rot) {
            if let Ok(v) = resuelto.as_float() {
                let r = ((v as i32) % 360 + 360) % 360;
                if matches!(r, 0 | 90 | 180 | 270) {
                    rotacion = r as u32;
                }
            }
        }
    }

    // Recursos: fuentes y XObjects
    let mut fuentes: HashMap<String, InfoFuente> = HashMap::new();
    let mut tiene_imagen = false;
    let mut xobjects: HashMap<String, lopdf::ObjectId> = HashMap::new();
    // Propiedades de contenido marcado (/Properties, v0.14): nombre -> MCID.
    let mut propiedades: HashMap<String, u32> = HashMap::new();
    // Propiedades de artefacto con nombre (/Properties, v0.87 R135):
    // nombre -> clase leída de /Type y /Subtype, para los
    // `/Artifact /Nombre BDC` que no traen dict en línea.
    let mut propiedades_artefacto: HashMap<String, ClaseArtefacto> = HashMap::new();
    // Propiedades de capa (v0.15, Paquete C): nombre -> id del dict de
    // la propiedad (OCG u OCMD) y nombre -> dict resuelto (para los
    // dicts en línea, sin referencia).
    let mut propiedades_oc_id: HashMap<String, lopdf::ObjectId> = HashMap::new();
    let mut propiedades_oc_dict: HashMap<String, Dictionary> = HashMap::new();
    // Sombreados (nombre -> color dominante) y patrones de sombreado
    // (nombre -> color dominante) de los recursos de la página.
    let mut sombreados: HashMap<String, (u8, u8, u8)> = HashMap::new();
    let mut patrones: HashMap<String, (u8, u8, u8)> = HashMap::new();
    // Sombreados Gouraud/Coons y patrones de mosaico aproximados con
    // su color dominante en esta página (v0.17, Paquete D): se avisa
    // en el reporte.
    let mut sombreados_aproximados: usize = 0;
    // Espacios de color de los recursos (nombre -> espacio resuelto,
    // v0.17, Paquete D): Lab, Separation, DeviceN...
    let mut espacios_color: HashMap<String, EspacioColorResuelto> = HashMap::new();
    // Estados gráficos extendidos de los recursos (nombre -> estado,
    // v0.17, Paquete D): transparencia y modos de fusión.
    let mut extgstates: HashMap<String, ExtGState> = HashMap::new();
    if let Some(obj_rec) = buscar_heredado(b"Resources") {
        if let Some(res_rec) = resolver(doc, &obj_rec) {
            if let Ok(dict_rec) = res_rec.as_dict() {
                if let Some(obj_font) = dict_get(dict_rec, b"Font") {
                    if let Some(res_font) = resolver(doc, obj_font) {
                        if let Ok(dict_font) = res_font.as_dict() {
                            for (nombre, obj_f) in dict_font.iter() {
                                let nombre = String::from_utf8_lossy(nombre).into_owned();
                                if let Some(info) = leer_fuente(doc, obj_f) {
                                    fuentes.insert(nombre, info);
                                }
                            }
                            // Negrita sintética (StemV) entre las fuentes
                            // de esta página.
                            marcar_negrita_sintetica(&mut fuentes);
                        }
                    }
                }
                if let Some(obj_xo) = dict_get(dict_rec, b"XObject") {
                    if let Some(res_xo) = resolver(doc, obj_xo) {
                        if let Ok(dict_xo) = res_xo.as_dict() {
                            for (nombre_x, obj_x) in dict_xo.iter() {
                                let nombre_x = String::from_utf8_lossy(nombre_x).into_owned();
                                if let Some(res_x) = resolver(doc, obj_x) {
                                    // El XObject de imagen es un Stream:
                                    // su diccionario está en stream.dict.
                                    let subtipo = match res_x.as_stream() {
                                        Ok(s) => dict_get(&s.dict, b"Subtype")
                                            .map(nombre_a_str)
                                            .unwrap_or_default(),
                                        Err(_) => res_x
                                            .as_dict()
                                            .ok()
                                            .map(|d| {
                                                dict_get(d, b"Subtype")
                                                    .map(|n| nombre_a_str(n))
                                                    .unwrap_or_default()
                                            })
                                            .unwrap_or_default(),
                                    };
                                    if subtipo == "Image" {
                                        tiene_imagen = true;
                                        if let Object::Reference(id) = obj_x {
                                            xobjects.insert(nombre_x, *id);
                                        }
                                    } else if subtipo == "Form" {
                                        if let Object::Reference(id) = obj_x {
                                            xobjects.insert(nombre_x, *id);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Propiedades de contenido marcado (/Properties, v0.14):
                // nombre -> MCID, para los BDC que usan un nombre en
                // vez de un diccionario en línea (p. ej. /P1 BDC).
                if let Some(obj_prop) = dict_get(dict_rec, b"Properties") {
                    if let Some(res_prop) = resolver(doc, obj_prop) {
                        if let Ok(dict_prop) = res_prop.as_dict() {
                            for (nombre, obj_p) in dict_prop.iter() {
                                let nombre =
                                    String::from_utf8_lossy(nombre).into_owned();
                                if let Object::Reference(id) = obj_p {
                                    propiedades_oc_id.insert(nombre.clone(), *id);
                                }
                                if let Some(res_p) = resolver(doc, obj_p) {
                                    if let Ok(dict_p) = res_p.as_dict() {
                                        propiedades_oc_dict
                                            .insert(nombre.clone(), dict_p.clone());
                                        // (v0.87, R135) Clase de artefacto
                                        // de este dict de propiedades.
                                        let tipo = dict_get(dict_p, b"Type")
                                            .and_then(|o| resolver(doc, o))
                                            .map(|o| nombre_a_str(&o));
                                        let subtipo = dict_get(dict_p, b"Subtype")
                                            .and_then(|o| resolver(doc, o))
                                            .map(|o| nombre_a_str(&o));
                                        if tipo.is_some() || subtipo.is_some() {
                                            propiedades_artefacto.insert(
                                                nombre.clone(),
                                                ClaseArtefacto::desde(
                                                    tipo.as_deref(),
                                                    subtipo.as_deref(),
                                                ),
                                            );
                                        }
                                        if let Some(obj_mcid) = dict_get(dict_p, b"MCID") {
                                            if let Some(res_m) = resolver(doc, obj_mcid) {
                                                if let Ok(m) = res_m.as_i64() {
                                                    if m >= 0 && m <= u32::MAX as i64 {
                                                        propiedades.insert(nombre, m as u32);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Sombreados (para el operador `sh`) y patrones de
                // sombreado (para rellenos con `scn`): se guarda su
                // color dominante (punto medio de la función, o
                // promedio de vértices en Gouraud/Coons, v0.17).
                if let Some(obj_sh) = dict_get(dict_rec, b"Shading") {
                    if let Some(res_sh) = resolver(doc, obj_sh) {
                        if let Ok(dict_sh) = res_sh.as_dict() {
                            for (nombre, obj_s) in dict_sh.iter() {
                                let nombre = String::from_utf8_lossy(nombre).into_owned();
                                if let Some(res_s) = resolver(doc, obj_s) {
                                    let dict_s = match res_s.as_dict() {
                                        Ok(d) => Some(d),
                                        Err(_) => res_s.as_stream().ok().map(|s| &s.dict),
                                    };
                                    if let Some(d) = dict_s {
                                        if let Some(c) = color_dominante_shading(doc, &res_s) {
                                            if es_sombreado_gouraud(d) {
                                                sombreados_aproximados += 1;
                                            }
                                            sombreados.insert(nombre, c);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(obj_pat) = dict_get(dict_rec, b"Pattern") {
                    if let Some(res_pat) = resolver(doc, obj_pat) {
                        if let Ok(dict_pat) = res_pat.as_dict() {
                            for (nombre, obj_p) in dict_pat.iter() {
                                let nombre = String::from_utf8_lossy(nombre).into_owned();
                                if let Some(res_p) = resolver(doc, obj_p) {
                                    // El patrón puede ser un diccionario
                                    // (tipo 2) o un stream (tipo 1):
                                    // as_dict() falla para streams.
                                    let dict_p = match res_p.as_dict() {
                                        Ok(d) => Some(d),
                                        Err(_) => res_p.as_stream().ok().map(|s| &s.dict),
                                    };
                                    if let Some(d) = dict_p {
                                        let tipo_pat = dict_get(d, b"PatternType")
                                            .and_then(|v| v.as_i64().ok())
                                            .unwrap_or(-1);
                                        if tipo_pat == 2 {
                                            if let Some(obj_s) = dict_get(d, b"Shading") {
                                                if let Some(res_s) = resolver(doc, obj_s) {
                                                    if let Some(c) =
                                                        color_dominante_shading(doc, &res_s)
                                                    {
                                                        let dict_s = match res_s.as_dict() {
                                                            Ok(ds) => Some(ds),
                                                            Err(_) => res_s
                                                                .as_stream()
                                                                .ok()
                                                                .map(|s| &s.dict),
                                                        };
                                                        if let Some(ds) = dict_s {
                                                            if es_sombreado_gouraud(ds) {
                                                                sombreados_aproximados += 1;
                                                            }
                                                        }
                                                        patrones.insert(nombre, c);
                                                    }
                                                }
                                            }
                                        } else if tipo_pat == 1 {
                                            // Patrón de mosaico (v0.17,
                                            // Paquete D): su color
                                            // dominante es el primer
                                            // color de su contenido.
                                            if let Some(c) =
                                                color_dominante_tiling(doc, &res_p)
                                            {
                                                sombreados_aproximados += 1;
                                                patrones.insert(nombre, c);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Espacios de color (v0.17, Paquete D): nombre ->
                // espacio resuelto (Lab, Separation, DeviceN...).
                if let Some(obj_cs) = dict_get(dict_rec, b"ColorSpace") {
                    if let Some(res_cs) = resolver(doc, obj_cs) {
                        if let Ok(dict_cs) = res_cs.as_dict() {
                            for (nombre, obj_c) in dict_cs.iter() {
                                let nombre =
                                    String::from_utf8_lossy(nombre).into_owned();
                                if let Some(res_c) = resolver(doc, obj_c) {
                                    espacios_color.insert(
                                        nombre,
                                        resolver_espacio_color(doc, &res_c),
                                    );
                                }
                            }
                        }
                    }
                }
                // Estados gráficos extendidos (v0.17, Paquete D):
                // opacidad de relleno/trazo, modo de fusión y
                // máscara de suavizado.
                if let Some(obj_gs) = dict_get(dict_rec, b"ExtGState") {
                    if let Some(res_gs) = resolver(doc, obj_gs) {
                        if let Ok(dict_gs) = res_gs.as_dict() {
                            for (nombre, obj_g) in dict_gs.iter() {
                                let nombre =
                                    String::from_utf8_lossy(nombre).into_owned();
                                if let Some(res_g) = resolver(doc, obj_g) {
                                    if let Ok(d) = res_g.as_dict() {
                                        let ca = dict_get(d, b"ca")
                                            .and_then(|v| v.as_float().ok());
                                        let ca_trazo = dict_get(d, b"CA")
                                            .and_then(|v| v.as_float().ok());
                                        // BM puede ser un nombre o un
                                        // array de nombres: se toma el
                                        // primero.
                                        let bm = match dict_get(d, b"BM") {
                                            Some(Object::Name(n)) => Some(
                                                String::from_utf8_lossy(n)
                                                    .into_owned(),
                                            ),
                                            Some(Object::Array(arr)) => arr
                                                .first()
                                                .and_then(|v| v.as_name().ok())
                                                .map(|n| {
                                                    String::from_utf8_lossy(n)
                                                        .into_owned()
                                                }),
                                            _ => None,
                                        };
                                        let smask =
                                            dict_get(d, b"SMask").is_some();
                                        extgstates.insert(
                                            nombre,
                                            ExtGState {
                                                ca,
                                                ca_trazo,
                                                bm,
                                                smask,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Anotaciones de la página: enlaces /Link con acción URI y, desde
    // la v0.11, las demás (comentarios, resaltados, texto libre...).
    let mut enlaces: Vec<EnlacePdf> = Vec::new();
    let mut anotaciones: Vec<AnotacionPdf> = Vec::new();
    if let Some(obj_annots) = dict_get(dict_pagina, b"Annots") {
        if let Some(res_annots) = resolver(doc, obj_annots) {
            if let Ok(arr) = res_annots.as_array() {
                for item in arr {
                    if let Some(res) = resolver(doc, item) {
                        if let Ok(d) = res.as_dict() {
                            let subtipo =
                                dict_get(d, b"Subtype").map(nombre_a_str).unwrap_or_default();
                            let rect = dict_get(d, b"Rect")
                                .and_then(|r| resolver(doc, r))
                                .and_then(|r| r.as_array().ok())
                                .map(|a| {
                                    a.iter().filter_map(|v| v.as_float().ok()).collect::<Vec<f32>>()
                                });
                            let (x0, y0, x1, y1) = match rect {
                                Some(r) if r.len() >= 4 => (r[0], r[1], r[2], r[3]),
                                _ => (0.0, 0.0, 0.0, 0.0),
                            };
                            // Widget: es un campo de formulario, no una
                            // anotación: lo lee leer_campos (v0.15, Paquete C)
                            // y no cuenta como anotación sin equivalente.
                            if subtipo == "Widget" {
                                continue;
                            }
                            if subtipo == "Link" {
                                // Enlace interno (v0.15, Paquete C):
                                // acción /GoTo con /D (nombre o array)
                                // o /Dest directo en la anotación.
                                let accion = dict_get(d, b"A")
                                    .and_then(|a| resolver(doc, a))
                                    .and_then(|a| a.as_dict().ok())
                                    .cloned();
                                let mut destino_pagina: Option<u32> = None;
                                if let Some(ad) = &accion {
                                    if nombre_a_str(dict_get(ad, b"S").unwrap_or(&Object::Null))
                                        == "GoTo"
                                    {
                                        if let Some(obj_d) = dict_get(ad, b"D") {
                                            destino_pagina = resolver_destino(
                                                doc,
                                                obj_d,
                                                paginas_por_id,
                                                destinos,
                                            );
                                        }
                                    }
                                }
                                if destino_pagina.is_none() {
                                    if let Some(obj_d) = dict_get(d, b"Dest") {
                                        destino_pagina = resolver_destino(
                                            doc,
                                            obj_d,
                                            paginas_por_id,
                                            destinos,
                                        );
                                    }
                                }
                                if let Some(p) = destino_pagina {
                                    enlaces.push(EnlacePdf {
                                        x0,
                                        y0,
                                        x1,
                                        y1,
                                        uri: String::new(),
                                        destino_pagina: Some(p),
                                    });
                                    continue;
                                }
                                let uri = accion
                                    .as_ref()
                                    .and_then(|ad| dict_get(ad, b"URI"))
                                    .and_then(|u| u.as_str().ok())
                                    .map(|s| String::from_utf8_lossy(s).into_owned());
                                if let Some(u) = uri {
                                    enlaces.push(EnlacePdf {
                                        x0,
                                        y0,
                                        x1,
                                        y1,
                                        uri: u,
                                        destino_pagina: None,
                                    });
                                }
                                continue;
                            }
                            // Anotación no-enlace (v0.11).
                            let tipo = match subtipo.as_str() {
                                "Text" => TipoAnotacion::Texto,
                                "Highlight" => TipoAnotacion::Resaltado,
                                "FreeText" => TipoAnotacion::TextoLibre,
                                otro => TipoAnotacion::Otro(otro.to_string()),
                            };
                            let contenido = dict_get(d, b"Contents")
                                .map(cadena_pdf_a_str)
                                .unwrap_or_default();
                            let autor = dict_get(d, b"T")
                                .map(cadena_pdf_a_str)
                                .unwrap_or_default();
                            let fecha = dict_get(d, b"M")
                                .or_else(|| dict_get(d, b"CreationDate"))
                                .map(fecha_pdf_a_iso)
                                .unwrap_or_default();
                            let color = dict_get(d, b"C")
                                .and_then(|c| resolver(doc, c))
                                .map(|c| numeros_array(c))
                                .and_then(|v| {
                                    if v.len() >= 3 {
                                        Some((
                                            (v[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                            (v[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                            (v[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                        ))
                                    } else {
                                        None
                                    }
                                });
                            // QuadPoints del resaltado: 8 números por quad.
                            let mut quads: Vec<(f32, f32, f32, f32)> = Vec::new();
                            if let Some(q) = dict_get(d, b"QuadPoints")
                                .and_then(|q| resolver(doc, q))
                                .map(|q| numeros_array(q))
                            {
                                for w in q.chunks_exact(8) {
                                    let xs = [w[0], w[2], w[4], w[6]];
                                    let ys = [w[1], w[3], w[5], w[7]];
                                    let qx0 = xs.iter().fold(f32::INFINITY, |a, &b| a.min(b));
                                    let qx1 = xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
                                    let qy0 = ys.iter().fold(f32::INFINITY, |a, &b| a.min(b));
                                    let qy1 = ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
                                    quads.push((qx0, qy0, qx1, qy1));
                                }
                            }
                            // El /DA del texto libre trae su fuente:
                            // "0 0 1 rg /F1 10 Tf": tamaño (antes de Tf) y
                            // color del texto (antes de rg). El /C queda
                            // como color del borde.
                            let mut tamano_texto: Option<f32> = None;
                            let mut color_texto: Option<(u8, u8, u8)> = None;
                            if let Some(da) = dict_get(d, b"DA").map(cadena_pdf_a_str) {
                                let toks: Vec<&str> = da.split_whitespace().collect();
                                for (i, t) in toks.iter().enumerate() {
                                    if *t == "Tf" && i >= 1 {
                                        if let Ok(n) = toks[i - 1].parse::<f32>() {
                                            tamano_texto = Some(n);
                                        }
                                    }
                                    if *t == "rg" && i >= 3 {
                                        let nums: Vec<f32> = toks[i - 3..i]
                                            .iter()
                                            .filter_map(|x| x.parse::<f32>().ok())
                                            .collect();
                                        if nums.len() == 3 {
                                            color_texto = Some((
                                                (nums[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                                (nums[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                                (nums[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                            ));
                                        }
                                    }
                                }
                            }
                            // Grosor del borde: /BS << /W 2 >> o /Border [0 0 2].
                            let mut grosor_borde: Option<f32> = None;
                            if let Some(bs) = dict_get(d, b"BS")
                                .and_then(|b| resolver(doc, b))
                                .and_then(|b| b.as_dict().ok())
                            {
                                if let Some(w) = dict_get(bs, b"W").and_then(|v| v.as_f32().ok())
                                {
                                    grosor_borde = Some(w);
                                }
                            }
                            if grosor_borde.is_none() {
                                if let Some(b) = dict_get(d, b"Border")
                                    .and_then(|b| resolver(doc, b))
                                    .map(numeros_array)
                                {
                                    if b.len() >= 3 {
                                        grosor_borde = Some(b[2]);
                                    }
                                }
                            }
                            anotaciones.push(AnotacionPdf {
                                tipo,
                                x0,
                                y0,
                                x1,
                                y1,
                                contenido,
                                autor,
                                fecha,
                                color,
                                color_texto,
                                quads,
                                tamano_texto,
                                grosor_borde,
                            });
                        }
                    }
                }
            }
        }
    }

    // Dict /Font huérfano (v0.28): la página no trae /Resources (o no
    // trae /Font) pero el documento tiene un dict de fuentes suelto
    // (p. ej. `<< /F0 1 0 R >>` sin enlazar). Si hay exactamente un
    // dict así en todo el documento —cada valor resuelve a un dict de
    // fuente—, se usa como tabla de fuentes de la página. Con varios
    // no se adivina cuál es el de esta página.
    if fuentes.is_empty() {
        let mut candidatos: Vec<&Dictionary> = Vec::new();
        for obj in doc.objects.values() {
            let Object::Dictionary(d) = obj else {
                continue;
            };
            if d.is_empty() {
                continue;
            }
            let mut es_tabla_fuentes = true;
            for (_nombre, obj_f) in d.iter() {
                let Some(res) = resolver(doc, obj_f) else {
                    es_tabla_fuentes = false;
                    break;
                };
                let Ok(dict_f) = res.as_dict() else {
                    es_tabla_fuentes = false;
                    break;
                };
                if dict_get(dict_f, b"Type").map(nombre_a_str).unwrap_or_default() != "Font" {
                    es_tabla_fuentes = false;
                    break;
                }
            }
            if es_tabla_fuentes {
                candidatos.push(d);
            }
        }
        if candidatos.len() == 1 {
            for (nombre, obj_f) in candidatos[0].iter() {
                let nombre = String::from_utf8_lossy(nombre).into_owned();
                if let Some(info) = leer_fuente(doc, obj_f) {
                    fuentes.insert(nombre, info);
                }
            }
            marcar_negrita_sintetica(&mut fuentes);
        }
    }

    let contenido = contenido_pagina(doc, id_pagina)?;
    let mut interprete = Interprete {
        doc,
        estado: EstadoTexto::nuevo(),
        fuentes,
        fuentes_mapeadas: Vec::new(),
        xobjects,
        propiedades,
        propiedades_artefacto,
        artefactos: ConteosArtefacto::default(),
        propiedades_oc_id,
        propiedades_oc_dict,
        ocg_visible: ocg_visible.clone(),
        pila_oc: Vec::new(),
        oc_oculto: 0,
        ocultos: 0,
        sombreados,
        patrones,
        espacios_color,
        extgstates,
        avisos_fusion: 0,
        avisos_mascara: 0,
        patron_actual: None,
        clip_bbox: None,
        pila_clip: Vec::new(),
        ancho_pagina: ancho_pt,
        alto_pagina: alto_pt,
        fragmentos: Vec::new(),
        imagenes: Vec::new(),
        imagenes_fallidas: Vec::new(),
        sin_decodificar: 0,
        invisibles: 0,
        contenido_truncado: false,
        palabras_sueltas: Vec::new(),
        uso_fuente_defecto: false,
        ultimo_tam_tf: None,
        paginas_doc: paginas_por_id.keys().copied().collect(),
        tamano_frecuente_doc: None,
        tamano_fuente_reserva: Vec::new(),
        trazado: Vec::new(),
        punto_actual: None,
        inicio_subtrazado: None,
        reglas_horizontales: Vec::new(),
        reglas_verticales: Vec::new(),
        rellenos: Vec::new(),
        fondo_pagina_completa: false,
        lineas_finas: Vec::new(),
        degradados: Vec::new(),
        dibujos: Vec::new(),
        contador_orden: 0,
        contador_inline: 0,
        cota_excedida: false,
        elementos_previos: presupuesto_previo.0,
        texto_previo: presupuesto_previo.1,
        texto_pagina: 0,
        profundidad_formas: 0,
        puntos_dibujos: 0,
        bytes_imagenes_previos: presupuesto_previo.2,
        bytes_imagenes_pagina: 0,
    };
    interprete.ejecutar(&contenido);

    // Pintura partida (v0.51, W1): una forma pintada en dos
    // operaciones sobre el mismo camino (relleno y trazo por
    // separado) es una sola forma; se fusiona ANTES del filtro de
    // consumo para que el filtro decida una sola vez, con la pintura
    // completa.
    fusionar_pintura_duplicada(&mut interprete.dibujos);
    // Consumo real (v0.10): aquí las reglas, los rellenos y el texto
    // ya están completos, así que se puede decidir qué dibujos ya
    // quedaron como otra cosa (borde de tabla, subrayado, relleno,
    // fondo) y no deben duplicarse como forma ni como imagen.
    interprete.filtrar_dibujos_consumidos();
    // Dibujos densos (v0.15, Paquete C) + logos multicolor (v0.42,
    // punto 1): UNA sola vía, dos fases dentro de
    // agrupar_dibujos_densos. La fase 1 agrupa trazos cercanos con la
    // misma pintura; la fase 2 agrupa por proximidad ignorando la
    // pintura los racimos diminutos sin texto dentro (la corona del
    // CSIC, el escudo del Ministerio), que la fase 1 parte por clave
    // de pintura y nunca llegan a 20 por clave.
    let (dibujos, dibujos_agrupados, racimos_dibujos) =
        agrupar_dibujos_densos(&interprete.dibujos, &interprete.fragmentos, config);
    interprete.dibujos = dibujos;

    // Asocia cada fragmento con el enlace cuya caja lo cubre: el centro
    // del fragmento debe caer dentro del rectángulo (un fragmento que solo
    // roza el borde, como el texto vecino al enlace, no es el enlace).
    // Un enlace interno marca enlace_interno ("dest_N"); uno externo,
    // enlace (URI). (v0.15, Paquete C).
    let mut destinos_enlace: Vec<u32> = Vec::new();
    let mut fragmentos = interprete.fragmentos;
    for frag in &mut fragmentos {
        let cx = frag.x + frag.ancho / 2.0;
        let cy = frag.y - frag.tamano * 0.4;
        for e in &enlaces {
            let rx0 = e.x0;
            let rx1 = e.x1;
            let ry0 = alto_pt - e.y1; // arriba
            let ry1 = alto_pt - e.y0; // abajo
            if cx >= rx0 - 1.0 && cx <= rx1 + 1.0 && cy >= ry0 - 1.0 && cy <= ry1 + 1.0 {
                if let Some(p) = e.destino_pagina {
                    frag.enlace_interno = Some(format!("dest_{}", p));
                    if !destinos_enlace.contains(&p) {
                        destinos_enlace.push(p);
                    }
                } else {
                    frag.enlace = Some(e.uri.clone());
                }
                break;
            }
        }
    }
    // Fuentes reescritas a su gemela métrica en esta página.
    let mut fuentes_mapeadas: Vec<(String, String)> = Vec::new();
    for info in interprete.fuentes.values() {
        if info.familia != info.familia_original
            && !fuentes_mapeadas
                .iter()
                .any(|(o, _)| *o == info.familia_original)
        {
            fuentes_mapeadas.push((info.familia_original.clone(), info.familia.clone()));
        }
    }
    // (v0.43, punto 13) Más las que solo vivieron dentro de un Form
    // XObject: el intérprete las acumuló al salir de cada formulario
    // (ver `Interprete::fuentes_mapeadas`); sin ellas, el reporte
    // omitía el mapeo GillSans -> Calibri del Cosmos, que vive en un
    // formulario y no en el texto directo de la página.
    for par in &interprete.fuentes_mapeadas {
        if !fuentes_mapeadas.iter().any(|(o, _)| *o == par.0) {
            fuentes_mapeadas.push(par.clone());
        }
    }

    // CropBox en coordenadas de visualización (v0.40): el rect
    // `crop` está en coords de usuario (origen abajo-izquierda); a
    // coords desde arriba (sin girar) es (x0−mb_x0, mb_y1−y1,
    // x1−mb_x0, mb_y1−y0), y de ahí a visual con el mismo giro de
    // girar_pagina_a_visual. Si cubre toda la hoja, None.
    let mut cropbox = {
        let (cx0, cy0, cx1, cy1) = (
            crop.0 - media.0,
            media.3 - crop.3,
            crop.2 - media.0,
            media.3 - crop.1,
        );
        let r = girar_rect_a_visual(cx0, cy0, cx1, cy1, rotacion, ancho_pt, alto_pt);
        let (vx0, vy0, vx1, vy1) = r;
        let (vw, vh) = if rotacion == 90 || rotacion == 270 {
            (alto_pt, ancho_pt)
        } else {
            (ancho_pt, alto_pt)
        };
        if (vx0 - 0.0).abs() <= 0.01
            && (vy0 - 0.0).abs() <= 0.01
            && (vx1 - vw).abs() <= 0.01
            && (vy1 - vh).abs() <= 0.01
        {
            None
        } else {
            Some(r)
        }
    };

    // (v0.43, punto 5) Validar el CropBox contra la masa de
    // contenido: un CropBox de Illustrator puede ser un artefacto de
    // la mesa de trabajo, no la zona visible (la boleta de primaria
    // trae CropBox [0 0 612 473] y el 47% de sus palabras queda fuera
    // de él: el título, el membrete y la mitad de las celdas). Si más
    // de un cuarto de los fragmentos cae enteramente fuera, el
    // CropBox es sospechoso: no se recorta con él (se usa el
    // MediaBox) y se avisa con el porcentaje medido. También se
    // desconfía si ArtBox/TrimBox discrepan en orientación con el
    // CropBox (uno apaisado y el otro vertical).
    let mut cropbox_descartado: Option<f32> = None;
    // (v0.45, WE) El descarte vino por una figura entera fuera del
    // CropBox (ver sospecha_cropbox), no por el texto: el aviso lo
    // dice así en vez de dar un porcentaje de texto que no lo explica.
    let mut cropbox_descartado_por_figura = false;
    if let Some(vis) = cropbox {
        let apaisado = |c: (f32, f32, f32, f32)| (c.2 - c.0) > (c.3 - c.1);
        let mut orientacion_discrepa = false;
        for clave in [b"ArtBox" as &[u8], b"TrimBox" as &[u8]] {
            if let Some(obj) = buscar_heredado(clave) {
                if let Some(resuelto) = resolver(doc, &obj) {
                    if let Ok(arr) = resuelto.as_array() {
                        if arr.len() >= 4 {
                            let a = (
                                arr[0].as_float().unwrap_or(0.0),
                                arr[1].as_float().unwrap_or(0.0),
                                arr[2].as_float().unwrap_or(612.0),
                                arr[3].as_float().unwrap_or(792.0),
                            );
                            if apaisado(a) != apaisado(crop) {
                                orientacion_discrepa = true;
                            }
                        }
                    }
                }
            }
        }
        if let Some((frac_fuera, por_figura)) =
            sospecha_cropbox(&fragmentos, &interprete.imagenes, vis, orientacion_discrepa)
        {
            cropbox_descartado = Some(frac_fuera);
            cropbox_descartado_por_figura = por_figura;
            cropbox = None;
        }
    }

    let mut pagina = PaginaExtraida {
        numero: num,
        ancho_pt,
        alto_pt,
        rotacion,
        cropbox,
        cropbox_descartado,
        cropbox_descartado_por_figura,
        fragmentos,
        tiene_imagen,
        imagenes: interprete.imagenes,
        imagenes_fallidas: interprete.imagenes_fallidas,
        // Se calcula después de girar la geometría (v0.18).
        texto_rotado: false,
        glifos_sin_decodificar: interprete.sin_decodificar,
        contenido_truncado: interprete.contenido_truncado,
        cota_memoria: interprete.cota_excedida,
        uso_fuente_defecto: interprete.uso_fuente_defecto,
        reglas_horizontales: interprete.reglas_horizontales,
        reglas_verticales: interprete.reglas_verticales,
        rellenos: interprete.rellenos,
        fondo_pagina_completa: interprete.fondo_pagina_completa,
        lineas_finas: interprete.lineas_finas,
        degradados: interprete.degradados,
        dibujos: interprete.dibujos,
        texto_invisible: interprete.invisibles,
        anotaciones,
        fuentes_mapeadas,
        contenido_oculto: interprete.ocultos,
        artefactos: interprete.artefactos,
        destinos_enlace,
        dibujos_agrupados,
        racimos_dibujos,
        sombreados_aproximados,
        modos_fusion: interprete.avisos_fusion,
        mascaras_suavizado: interprete.avisos_mascara,
        tamano_fuente_reserva: interprete.tamano_fuente_reserva,
        // (v0.33) Solo la impone partir_imposicion; la lectura nunca
        // marca una página como panel.
        es_panel_impuesto: false,
        // Los campos se inyectan en leer_pdf, después de leer las
        // páginas: se marca aquí si la página trae alguno.
        tiene_campos: false,
    };
    // Rotación de página (v0.18): toda la geometría pasa a espacio de
    // visualización para que el orden de lectura sea el de la página
    // tal como se ve. La asociación con los enlaces ya se hizo arriba
    // en coordenadas sin girar, así que va después de ella.
    if rotacion != 0 {
        girar_pagina_a_visual(&mut pagina);
    }
    // Texto girado: cualquier ángulo distinto de 0° (90°, 180°, 270°...).
    pagina.texto_rotado = pagina.fragmentos.iter().any(|f| f.angulo.abs() > 1.0);
    Ok(pagina)
}

/// Normaliza los blancos del texto extraído: una racha de espacios
/// normales se conserva tal cual (en el PDF un hueco ancho entre
/// palabras son varios espacios del original, p. ej. "DOMINGUEZ.
/// CLAVE:" con tres, y Word los guarda así); una racha que contenga
/// otro blanco (tabulador, salto de línea) se colapsa a un solo
/// espacio. Antes se colapsaba todo a uno solo y se perdían los
/// espacios múltiples del original.
pub(crate) fn colapsar_espacios(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    let mut racha: Vec<char> = Vec::new();
    for c in texto.chars() {
        if c.is_whitespace() {
            racha.push(c);
        } else {
            if !racha.is_empty() {
                if racha.iter().all(|&x| x == ' ') {
                    for x in &racha {
                        out.push(*x);
                    }
                } else {
                    out.push(' ');
                }
                racha.clear();
            }
            out.push(c);
        }
    }
    if !racha.is_empty() {
        if racha.iter().all(|&x| x == ' ') {
            for x in &racha {
                out.push(*x);
            }
        } else {
            out.push(' ');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Decodificación de imágenes
// ---------------------------------------------------------------------------

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_filtros`.

// ---------------------------------------------------------------------------
// Funciones de PDF (transformaciones de tinte) y espacios Lab/Separation/
// DeviceN (v0.17, Paquete D)
// ---------------------------------------------------------------------------

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_color`.

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_filtros`.

/// Contenido de una página (v0.18, arreglado en v0.19): concatena sus
/// streams /Contents, descomprimiendo cada uno. lopdf devuelve los
/// bytes crudos cuando no puede descomprimir, así que un content
/// stream con ASCII85+Flate (como el que escribe ReportLab) se
/// tokenizaba como basura y se perdía todo el texto y las imágenes
/// inline. En la v0.19 ya no se usa `get_page_contents()` de lopdf:
/// esa función trata una referencia a un array como si fuera un
/// stream y la página sale vacía (caso real: "Un viaje al Cosmos",
/// 229 de 230 páginas con /Contents indirecto a un array). Aquí se
/// resuelve la referencia y, si el objeto es un array, se concatenan
/// sus streams en orden.
fn contenido_pagina(
    doc: &Document,
    id_pagina: lopdf::ObjectId,
) -> Result<Vec<u8>, lopdf::Error> {
    let mut contenido = Vec::new();
    let dict = doc.get_dictionary(id_pagina)?;
    if let Some(objeto_contents) = dict_get(dict, b"Contents") {
        let mut streams: Vec<lopdf::ObjectId> = Vec::new();
        recolectar_streams_contents(doc, objeto_contents, &mut streams, 0);
        for id_stream in streams {
            if let Ok(stream) = doc.get_object(id_stream).and_then(Object::as_stream) {
                contenido.extend_from_slice(&descomprimir_stream(stream));
                contenido.push(b'\n');
            }
        }
    } else {
        // Página sin /Contents (v0.28): el stream de contenido existe
        // en el documento pero nadie lo referencia. Si hay exactamente
        // un stream huérfano con pinta de contenido, es el de esta
        // página.
        if let Some(id) = stream_contenido_huerfano(doc) {
            if let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) {
                contenido.extend_from_slice(&descomprimir_stream(stream));
                contenido.push(b'\n');
            }
        }
    }
    Ok(contenido)
}

// (v0.41) Este grupo vive ahora en `crate::pdf_reparacion`.

// (v0.41) Este grupo vive ahora en `crate::pdf_entrada_imagenes`.

/// Operadores de content stream que `ejecutar_operador` maneja
/// (v0.28): la lista exacta de sus brazos. Todo lo demás es un
/// operador desconocido: en un PDF válido son operadores que el motor
/// no maneja (d, J, j, M, ri, i, BX, EX, MP, DP) y en un archivo con
/// el texto roto pueden ser las palabras del texto. "BI" se maneja
/// aparte en el bucle principal y no entra aquí.
pub(crate) fn es_operador_conocido(op: &str) -> bool {
    matches!(
        op,
        "q" | "Q" | "cm" | "m" | "l" | "c" | "v" | "y" | "h" | "re" | "S" | "s" | "f" | "F"
            | "f*" | "B" | "B*" | "b" | "b*" | "n" | "W" | "W*" | "BT" | "ET" | "Tc" | "Tw"
            | "Tz" | "TL" | "Tf" | "Tr" | "Ts" | "Td" | "TD" | "Tm" | "T*" | "Tj" | "TJ" | "'"
            | "\"" | "Do" | "sh" | "gs" | "cs" | "sc" | "scn" | "rg" | "RG" | "g" | "G" | "k"
            | "K" | "w" | "d" | "BDC" | "BMC" | "EMC"
    )
}

/// Tamaño Tf válido más frecuente de todo el documento (v0.30):
/// recorre los streams de contenido de todas las páginas buscando
/// "/Nombre N Tf" con N positivo y finito; los tamaños se agrupan
/// en cubetas de 0.5 pt y gana la cubeta con más usos (a empate, la
/// menor). Es función libre (no método) para poder llamarla desde el
/// brazo Tf con `e` prestado: solo toca campos disjuntos de `estado`.
/// Al llegar a una imagen inline (BI) se deja de escanear ese stream:
/// sus datos binarios no son tokens y podrían fingir un Tf. None si
/// ningún stream trae un Tf válido. Solo se llama cuando un Tf roto
/// lo necesita; el camino común no paga el escaneo.
pub(crate) fn tamano_mas_frecuente_doc(doc: &Document, paginas: &[lopdf::ObjectId]) -> Option<f32> {
    let mut conteo: HashMap<i32, usize> = HashMap::new();
    for id in paginas {
        let Ok(contenido) = contenido_pagina(doc, *id) else {
            continue;
        };
        let mut tok = Tokenizador::nuevo(&contenido);
        let mut previos: [Option<Token>; 2] = [None, None];
        while let Some(t) = tok.siguiente() {
            if let Token::Palabra(op) = &t {
                if op == "BI" {
                    break;
                }
                if op == "Tf" {
                    if let (Some(Token::Nombre(_)), Some(Token::Numero(tam))) =
                        (&previos[0], &previos[1])
                    {
                        if tam.is_finite() && *tam > 0.0 {
                            let cubeta = (tam * 2.0).round() as i32;
                            *conteo.entry(cubeta).or_insert(0) += 1;
                        }
                    }
                }
            }
            previos[0] = previos[1].take();
            previos[1] = Some(t);
        }
    }
    conteo
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(cubeta, _)| *cubeta as f32 / 2.0)
}

/// Par (nombre de fuente, tamaño) pendiente en la pila antes del
/// operando de texto en la posición `hasta` (v0.28): un Tf sin
/// operador deja "/F0 36." en la pila; si aún no hay fuente vigente,
/// es la fuente del texto. No toca nada si ya hay fuente.
pub(crate) fn fuente_pendiente(fuente: &mut Option<(String, f32)>, pila: &[Token], hasta: usize) {
    if fuente.is_some() {
        return;
    }
    for i in 0..hasta {
        let Some(Token::Nombre(nombre)) = pila.get(i) else {
            continue;
        };
        let Some(Token::Numero(tam)) = pila.get(i + 1) else {
            continue;
        };
        if *tam > 0.0 {
            *fuente = Some((nombre.clone(), *tam));
            return;
        }
    }
}

/// Texto de un array cuyos elementos son palabras sueltas (v0.28):
/// el archivo usa corchetes en vez de paréntesis en el Tj
/// ("[Hello PDF-world!] Tj"). Las palabras se unen con espacios; las
/// cadenas se añaden tal cual; los números (kerning) se ignoran.
pub(crate) fn texto_de_array_palabras(items: &[Token]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for item in items {
        match item {
            Token::Palabra(p) => {
                if !out.is_empty() && !out.ends_with(b" ") {
                    out.push(b' ');
                }
                out.extend_from_slice(p.as_bytes());
            }
            Token::Cadena(b) => out.extend_from_slice(b),
            _ => {}
        }
    }
    out
}

// (v0.42) `Interprete` vive ahora en `crate::pdf_entrada_interprete`.

#[cfg(test)]
mod pruebas_desempaquetar {
    //! Pruebas de `desempaquetar` (v0.34): las 3 del parche 1 de otra
    //! IA sobre la v0.31, adaptadas a nuestra firma actual, que
    //! devuelve `(Vec<u8>, bool)` — el `bool` dice si faltaban datos
    //! y se rellenó con ceros (nuestra decisión: avisar y seguir, no
    //! tumbar la conversión por un flujo corto) — más una de 16 bits.
    use crate::pdf_entrada_filtros::desempaquetar;

    #[test]
    fn desempaquetar_muestras_truncadas_rellena_y_avisa() {
        // La otra IA lo rechazaba con error; nosotros rellenamos con
        // ceros y marcamos `rellenado = true` para avisar (E008).
        let (valores, rellenado) = desempaquetar(&[0x12], 8, 2);
        assert_eq!(valores, vec![0x12, 0]);
        assert!(rellenado);
    }

    #[test]
    fn desempaquetar_8_bits_conserva_los_valores() {
        let (valores, rellenado) = desempaquetar(&[10, 20, 30], 8, 3);
        assert_eq!(valores, vec![10, 20, 30]);
        assert!(!rellenado);
    }

    #[test]
    fn desempaquetar_1_bit_expande_el_rango() {
        let (valores, rellenado) = desempaquetar(&[0b1010_0000], 1, 3);
        assert_eq!(valores, vec![255, 0, 255]);
        assert!(!rellenado);
    }

    #[test]
    fn desempaquetar_16_bits_truncado_rellena_el_par() {
        let (valores, rellenado) = desempaquetar(&[0x12, 0x34], 16, 2);
        assert_eq!(valores, vec![0x12, 0]);
        assert!(rellenado);
    }
}

#[cfg(test)]
mod pruebas_cabecera {
    //! Pruebas de `tiene_pinta_de_pdf` (v0.34): el pre-chequeo que
    //! distingue "no es un PDF" (E002) de "PDF dañado" (E003).
    use crate::pdf_entrada_cifrado::tiene_pinta_de_pdf;

    #[test]
    fn cabecera_normal_tiene_pinta() {
        assert!(tiene_pinta_de_pdf(b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n"));
    }

    #[test]
    fn basura_antes_de_la_cabecera_tiene_pinta() {
        // La carga tolerante (v0.26) acepta basura antes de %PDF.
        assert!(tiene_pinta_de_pdf(b"basura\x00\x01%PDF-1.4\n"));
    }

    #[test]
    fn objetos_sin_cabecera_tienen_pinta() {
        // Sin cabecera pero con objetos: la reparación lo intenta.
        assert!(tiene_pinta_de_pdf(b"1 0 obj\n<< /Type /Catalog >>\nendobj\n"));
    }

    #[test]
    fn texto_plano_no_tiene_pinta() {
        assert!(!tiene_pinta_de_pdf(
            b"Esto no es un archivo PDF.\nSon solo palabras sueltas.\n"
        ));
        assert!(!tiene_pinta_de_pdf(b""));
    }
}

#[cfg(test)]
mod pruebas_cmyk {
    //! Pruebas de la calibración CMYK→RGB (v0.35): la fórmula
    //! ingenua (1-C)(1-K) pinta los azules CMYK demasiado vivos.
    use crate::pdf_entrada_color::cmyk_a_rgb_u8;

    #[test]
    fn banda_del_cosmos_cerca_del_render_real() {
        // El render de referencia (poppler) da (28, 79, 156); la
        // fórmula ingenua daba (0, 72, 224). Tolerancia ±10.
        let (r, g, b) = cmyk_a_rgb_u8(1.0, 0.68, 0.0, 0.12);
        assert!((r as i32 - 28).abs() <= 10, "r={r}");
        assert!((g as i32 - 79).abs() <= 10, "g={g}");
        assert!((b as i32 - 156).abs() <= 10, "b={b}");
    }

    #[test]
    fn blanco_sigue_siendo_blanco_exactamente() {
        // El modelo no tiene término independiente: (0,0,0,0) es
        // (255,255,255) exacto, o los rectángulos blancos dejarían
        // de detectarse como blancos.
        assert_eq!(cmyk_a_rgb_u8(0.0, 0.0, 0.0, 0.0), (255, 255, 255));
    }

    #[test]
    fn negro_puro_queda_oscuro() {
        // El render real de K=1 es (35, 31, 32); la fórmula ingenua
        // da (0,0,0). Basta con que quede oscuro, no negro puro.
        let (r, g, b) = cmyk_a_rgb_u8(0.0, 0.0, 0.0, 1.0);
        assert!(r <= 60 && g <= 60 && b <= 60, "({r},{g},{b})");
    }
}

#[cfg(test)]
mod pruebas_cmyk_jpeg {
    //! Pruebas de la conversión CMYK→RGB de JPEG (v0.37): el motor
    //! ya no copia los JPEG CMYK tal cual (Word los muestra en
    //! negativo), sino que los decodifica con nuestra propia
    //! matemática y los guarda como JPEG RGB.
    use crate::pdf_entrada_imagenes::{
        convertir_jpeg_cmyk_a_rgb, convertir_ycck_a_rgb, transform_app14,
    };
    use image::ImageDecoder;
    use lopdf::{Dictionary, Document, Object};

    /// Media RGB de un JPEG (decodificado con el crate `image`).
    fn media_rgb(jpeg: &[u8]) -> (u32, u32, u32) {
        let dec =
            image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(jpeg)).unwrap();
        let (ancho, alto) = dec.dimensions();
        let mut px = vec![0u8; dec.total_bytes() as usize];
        dec.read_image(&mut px).unwrap();
        let n = (ancho * alto) as u64;
        let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
        for p in px.chunks_exact(3) {
            sr += p[0] as u64;
            sg += p[1] as u64;
            sb += p[2] as u64;
        }
        ((sr / n) as u32, (sg / n) as u32, (sb / n) as u32)
    }

    fn dict_cmyk() -> Dictionary {
        let mut dict = Dictionary::new();
        dict.set("ColorSpace", Object::Name(b"DeviceCMYK".to_vec()));
        dict
    }

    #[test]
    fn app14_de_las_figuras_del_cosmos_es_ycck() {
        // Las dos imágenes de referencia traen APP14 transform=2.
        let fig13 = include_bytes!("../prueba/fixtures-cmyk/fig13-cmyk.jpg");
        let fig12 = include_bytes!("../prueba/fixtures-cmyk/fig12-cmyk.jpg");
        assert_eq!(transform_app14(fig13), Some(2));
        assert_eq!(transform_app14(fig12), Some(2));
    }

    #[test]
    fn ycck_a_rgb_formula_conocida() {
        // Primer píxel del gráfico Fig 1.3: (19,116,141,245) debe
        // salir azul claro (210,232,246), no negro. (v0.38, fórmula G1)
        let rgb = convertir_ycck_a_rgb(&[19, 116, 141, 245]);
        assert_eq!(rgb, vec![210, 232, 246]);
        // Casos borde: K=0 con Y=255 es blanco; K=255 es negro.
        assert_eq!(convertir_ycck_a_rgb(&[0, 128, 128, 255]), vec![255, 255, 255]);
        assert_eq!(convertir_ycck_a_rgb(&[255, 128, 128, 0]), vec![0, 0, 0]);
    }

    #[test]
    fn portada_estrella_amarilla_y_cielo_azul() {
        // (v0.38, G1) La estrella de la portada: muestra cruda
        // (34,254,103,255) debe salir amarilla (GT 248,240,0), no rosa.
        let rgb = convertir_ycck_a_rgb(&[34, 254, 103, 255]);
        assert!(rgb[0] > 200 && rgb[1] > 200 && rgb[2] < 80, "{rgb:?}");
        // El cielo: muestra (67,91,238,255) debe salir azul (GT 0,180,238).
        let rgb = convertir_ycck_a_rgb(&[67, 91, 238, 255]);
        assert!(rgb[2] > 180 && rgb[0] < 120, "{rgb:?}");
        // Y la foto completa: media cerca del render de Poppler (119,120,116).
        let doc = Document::new();
        let dict = dict_cmyk();
        let portada = include_bytes!("../prueba/fixtures-cmyk/portada-cmyk.jpg");
        let rgb_jpeg =
            convertir_jpeg_cmyk_a_rgb(&doc, &dict, portada, 0).expect("debe convertir");
        let (r, g, b) = media_rgb(&rgb_jpeg);
        assert!((r as i32 - 119).abs() <= 25, "r={r}");
        assert!((g as i32 - 120).abs() <= 25, "g={g}");
        assert!((b as i32 - 116).abs() <= 25, "b={b}");
    }

    #[test]
    fn venus_sol_amarillo_no_rosa() {
        // (v0.38, G1) El sol del tránsito de Venus: muestra cruda
        // (100,192,131,242) debe salir amarillo (GT 154,153,78), no rosa.
        let rgb = convertir_ycck_a_rgb(&[100, 192, 131, 242]);
        assert!(rgb[0] > 120 && rgb[1] > 120 && rgb[2] < 110, "{rgb:?}");
        // Las dos fotos completas: media amarillenta como en el PDF
        // (GT 68,74,33 y 62,67,29), no rosada (v0.37: 91,49,68).
        let doc = Document::new();
        let dict = dict_cmyk();
        for (datos, gt) in [
            (
                include_bytes!("../prueba/fixtures-cmyk/venus1-cmyk.jpg").as_slice(),
                (68u32, 74, 33),
            ),
            (
                include_bytes!("../prueba/fixtures-cmyk/venus2-cmyk.jpg").as_slice(),
                (62u32, 67, 29),
            ),
        ] {
            let rgb_jpeg =
                convertir_jpeg_cmyk_a_rgb(&doc, &dict, datos, 0).expect("debe convertir");
            let (r, g, b) = media_rgb(&rgb_jpeg);
            assert!(g >= r.saturating_sub(15) && g > b, "({r},{g},{b})");
            assert!((r as i32 - gt.0 as i32).abs() <= 25, "r={r}");
            assert!((g as i32 - gt.1 as i32).abs() <= 25, "g={g}");
            assert!((b as i32 - gt.2 as i32).abs() <= 25, "b={b}");
        }
    }

    #[test]
    fn img283_verde_no_violeta() {
        // (v0.38, G1) image283: muestra cruda (48,123,216,255) debe
        // salir verde-azulada (GT 0,192,243), no violeta (v0.37: 173,133,218).
        let rgb = convertir_ycck_a_rgb(&[48, 123, 216, 255]);
        assert!(rgb[1] > 180 && rgb[2] > 150 && rgb[1] > rgb[0], "{rgb:?}");
        let doc = Document::new();
        let dict = dict_cmyk();
        let datos = include_bytes!("../prueba/fixtures-cmyk/img283-cmyk.jpg");
        let rgb_jpeg =
            convertir_jpeg_cmyk_a_rgb(&doc, &dict, datos, 0).expect("debe convertir");
        let (r, g, b) = media_rgb(&rgb_jpeg);
        assert!(g > 120 && g > r, "({r},{g},{b})");
    }

    #[test]
    fn fig13_se_convierte_a_rgb_azul_claro() {
        // El gráfico Fig 1.3 (331×122, CMYK) debe salir azul claro
        // (~198,210,221 en el render de Poppler), NO negro (~1,0,0).
        let doc = Document::new();
        let dict = dict_cmyk();
        let fig13 = include_bytes!("../prueba/fixtures-cmyk/fig13-cmyk.jpg");
        let rgb_jpeg =
            convertir_jpeg_cmyk_a_rgb(&doc, &dict, fig13, 0).expect("debe convertir");
        assert_eq!(&rgb_jpeg[..2], &[0xFF, 0xD8]);
        let (r, g, b) = media_rgb(&rgb_jpeg);
        assert!((r as i32 - 198).abs() <= 20, "r={r}");
        assert!((g as i32 - 210).abs() <= 20, "g={g}");
        assert!((b as i32 - 221).abs() <= 20, "b={b}");
    }

    #[test]
    fn fig12_se_convierte_a_rgb_oscura_como_el_pdf() {
        // La foto Fig 1.2 es una foto espacial oscura (~24,27,30 en
        // el PDF); en negativo saldría clara (~165,145,136).
        let doc = Document::new();
        let dict = dict_cmyk();
        let fig12 = include_bytes!("../prueba/fixtures-cmyk/fig12-cmyk.jpg");
        let rgb_jpeg =
            convertir_jpeg_cmyk_a_rgb(&doc, &dict, fig12, 0).expect("debe convertir");
        let (r, g, b) = media_rgb(&rgb_jpeg);
        assert!((r as i32 - 24).abs() <= 20, "r={r}");
        assert!((g as i32 - 27).abs() <= 20, "g={g}");
        assert!((b as i32 - 30).abs() <= 20, "b={b}");
    }

    #[test]
    fn jpeg_rgb_no_se_toca() {
        // Un JPEG RGB de 3 componentes no necesita conversión.
        let mut rgb = Vec::new();
        for _ in 0..16 {
            rgb.extend_from_slice(&[200u8, 30, 30]);
        }
        let mut buf = Vec::new();
        let mut cod = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
        cod.encode(&rgb, 4, 4, image::ColorType::Rgb8).unwrap();
        let doc = Document::new();
        let mut dict = Dictionary::new();
        dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        assert!(convertir_jpeg_cmyk_a_rgb(&doc, &dict, &buf, 0).is_none());
    }

    #[test]
    fn marca_app14_cero_usa_la_ruta_cmyk_plano() {
        // Si la marca APP14 dice 0 (CMYK de verdad), se usa la ruta
        // CMYK plano: el gráfico Fig 1.3 sale oscuro, no azul claro.
        // (Esto distingue las dos rutas: YCCK con 2, CMYK con 0.)
        let doc = Document::new();
        let dict = dict_cmyk();
        let mut fig13 = include_bytes!("../prueba/fixtures-cmyk/fig13-cmyk.jpg").to_vec();
        let pos = fig13
            .windows(5)
            .position(|w| w == b"Adobe")
            .expect("la fixture trae APP14");
        fig13[pos + 11] = 0;
        assert_eq!(transform_app14(&fig13), Some(0));
        let rgb_jpeg =
            convertir_jpeg_cmyk_a_rgb(&doc, &dict, &fig13, 0).expect("debe convertir");
        let (r, g, b) = media_rgb(&rgb_jpeg);
        assert!(r < 80 && g < 80 && b < 80, "({r},{g},{b})");
    }
}

#[cfg(test)]
mod pruebas_cropbox {
    use super::*;

    /// Página de prueba 612×792 con CropBox (0,180,612,792), como el
    /// Cosmos: la zona visible es y 180..792.
    fn pagina_cropbox() -> PaginaExtraida {
        PaginaExtraida {
            numero: 1,
            ancho_pt: 612.0,
            alto_pt: 792.0,
            rotacion: 0,
            cropbox: Some((0.0, 180.0, 612.0, 792.0)),
            cropbox_descartado: None,
            cropbox_descartado_por_figura: false,
            fragmentos: vec![],
            tiene_imagen: false,
            imagenes: vec![],
            imagenes_fallidas: vec![],
            texto_rotado: false,
            contenido_truncado: false,
            cota_memoria: false,
            uso_fuente_defecto: false,
            glifos_sin_decodificar: 0,
            reglas_horizontales: vec![],
            reglas_verticales: vec![],
            rellenos: vec![],
            fondo_pagina_completa: false,
            lineas_finas: vec![],
            degradados: vec![],
            dibujos: vec![],
            texto_invisible: 0,
            anotaciones: vec![],
            fuentes_mapeadas: vec![],
            contenido_oculto: 0,
            artefactos: Default::default(),
            destinos_enlace: vec![],
            dibujos_agrupados: 0,
            racimos_dibujos: 0,
            sombreados_aproximados: 0,
            modos_fusion: 0,
            mascaras_suavizado: 0,
            tamano_fuente_reserva: vec![],
            es_panel_impuesto: false,
            tiene_campos: false,
        }
    }

    fn rectangulo(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        con_trazo: bool,
        relleno: Option<(u8, u8, u8)>,
    ) -> DibujoVectorial {
        DibujoVectorial {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            color_trazo: (47, 51, 60),
            grosor_pt: 1.0,
            con_trazo,
            color_relleno: relleno,
            con_relleno: relleno.is_some(),
            forma: Some(FormaNativa::Rectangulo),
            polilineas: vec![vec![
                (0.0, 0.0),
                (ancho, 0.0),
                (ancho, alto),
                (0.0, alto),
                (0.0, 0.0),
            ]],
            orden: 0,
            rect_original: None,
            grupo_multicolor: None,
            de_racimo: false,
        punteado: None,
        }
    }

    fn fragmento(x: f32, y: f32, texto: &str) -> Fragmento {
        Fragmento {
            texto: texto.to_string(),
            x,
            y,
            tamano: 10.0,
            negrita: false,
            cursiva: false,
            ancho: 50.0,
            color: None,
            fuente: String::new(),
            enlace: None,
            enlace_interno: None,
            angulo: 0.0,
            vertical: false,
            nota_pie: None,
            subrayado: false,
            tachado: false,
            orden: 0,
            desplazamiento: 0.0,
            resaltado: None,
            mcid: None,
            orden_estructura: None,
            rol_estructura: None,
            lang: None,
            campo_formulario: None,
            de_ocr: false,
            artefacto: None,
            glifos_x: Vec::new(),
        }
    }

    fn imagen(x: f32, y: f32, ancho: f32, alto: f32) -> ImagenExtraida {
        ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos: vec![],
            formato: FormatoImagen::Jpeg,
            nombre: "Im0".to_string(),
            id_objeto: (1, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados: true,
            espejo_x: false,
            espejo_y: false,
            rect_original: None,
        }
    }

    #[test]
    fn banda_fuera_del_cropbox_no_se_emite_y_el_texto_se_conserva() {
        // Cosmos p. 16: banda 612×181 en y −5.2..176, entera por
        // encima de la zona visible (y ≥ 180).
        let mut pag = pagina_cropbox();
        pag.rellenos.push(Relleno {
            x0: 0.0,
            y0: -5.2,
            x1: 612.2,
            y1: 176.0,
            color: (25, 72, 160),
            rect_original: None,
        });
        pag.dibujos
            .push(rectangulo(0.0, -5.2, 612.1, 181.1, false, Some((25, 72, 160))));
        pag.fragmentos.push(fragmento(100.0, 100.0, "Titulo oculto"));
        pag.imagenes.push(imagen(10.0, 10.0, 100.0, 100.0));
        aplicar_cropbox(&mut pag, &Config::default());
        assert!(pag.rellenos.is_empty(), "la banda fuera no se emite");
        assert!(pag.dibujos.is_empty(), "el dibujo de la banda no se emite");
        assert!(pag.imagenes.is_empty(), "la imagen fuera no se emite");
        assert_eq!(pag.fragmentos.len(), 1, "el texto nunca se descarta");
        assert!(!pag.tiene_imagen, "tiene_imagen se actualiza");
    }

    #[test]
    fn rectangulo_relleno_que_cruza_sigue_siendo_rectangulo() {
        // La parte visible de un rectángulo RELLENO es otro
        // rectángulo: conserva la forma nativa (sin esto, los ~500
        // rectángulos rellenos del Cosmos que cruzan el borde se
        // rasterizaban como PNG y el Word pasaba de 56 a 559 PNGs).
        let mut pag = pagina_cropbox();
        pag.dibujos.push(rectangulo(
            43.0,
            73.0,
            516.0,
            517.0,
            false,
            Some((200, 200, 200)),
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.dibujos.len(), 1);
        let d = &pag.dibujos[0];
        assert!((d.y - 180.0).abs() <= 0.01, "y={}", d.y);
        assert!((d.alto_pt - 410.0).abs() <= 0.01, "alto={}", d.alto_pt);
        assert_eq!(d.forma, Some(FormaNativa::Rectangulo));
        assert_eq!(d.polilineas.len(), 1);
        assert_eq!(d.polilineas[0].len(), 5);
    }

    #[test]
    fn rectangulo_que_cruza_el_borde_se_recorta_a_lo_visible() {
        // Cosmos p. 40: marco de foto 338.9×205.3 en (52.5, 73.7):
        // cruza el borde (y=180) y queda su parte visible, 99 pt.
        let mut pag = pagina_cropbox();
        pag.dibujos
            .push(rectangulo(52.5, 73.7, 338.9, 205.3, true, None));
        pag.rellenos.push(Relleno {
            x0: 0.0,
            y0: 100.0,
            x1: 612.0,
            y1: 300.0,
            color: (200, 200, 200),
            rect_original: None,
        });
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.dibujos.len(), 1, "el marco que cruza no se pierde");
        let d = &pag.dibujos[0];
        assert!((d.x - 52.5).abs() <= 0.01, "x={}", d.x);
        assert!((d.y - 180.0).abs() <= 0.01, "y={}", d.y);
        assert!((d.ancho_pt - 338.9).abs() <= 0.01, "ancho={}", d.ancho_pt);
        assert!((d.alto_pt - 99.0).abs() <= 0.01, "alto={}", d.alto_pt);
        assert!(
            !d.polilineas.is_empty(),
            "las polilíneas recortadas no están vacías"
        );
        // Un rectángulo recortado sigue siendo un rectángulo: la
        // forma nativa se conserva con la caja visible (el trazo
        // gana una arista en el borde de corte, al filo de la página
        // visible). Sin esto, los marcos de figura que cruzan el
        // borde salían como PNG en línea y el Word pasaba de 342 a
        // 395 páginas en LibreOffice.
        assert_eq!(d.forma, Some(FormaNativa::Rectangulo));
        assert_eq!(d.polilineas.len(), 1);
        assert_eq!(d.polilineas[0].len(), 5);
        let r = &pag.rellenos[0];
        assert!((r.y0 - 180.0).abs() <= 0.01 && (r.y1 - 300.0).abs() <= 0.01);
    }

    /// PNG RGB 10×10 de prueba: el píxel (x, y) es (y*25, 0, 0) —
    /// cada fila tiene un rojo distinto, así que el recorte vertical
    /// se comprueba por el color de la primera y la última fila.
    fn png_filas() -> Vec<u8> {
        let mut rgb = vec![0u8; 10 * 10 * 3];
        for y in 0..10 {
            for x in 0..10 {
                rgb[(y * 10 + x) * 3] = (y * 25) as u8;
            }
        }
        crate::pdf_entrada_filtros::codificar_png(&rgb, 10, 10).unwrap()
    }

    /// PNG RGB 10×10 de prueba: columnas 0-4 rojas, 5-9 azules.
    fn png_mitades() -> Vec<u8> {
        let mut rgb = vec![0u8; 10 * 10 * 3];
        for y in 0..10 {
            for x in 0..10 {
                let i = (y * 10 + x) * 3;
                if x < 5 {
                    rgb[i] = 255;
                } else {
                    rgb[i + 2] = 255;
                }
            }
        }
        crate::pdf_entrada_filtros::codificar_png(&rgb, 10, 10).unwrap()
    }

    /// JPEG RGB 10×10 de prueba (calidad 90, como el recorte).
    fn jpeg_prueba() -> Vec<u8> {
        let rgb = vec![128u8; 10 * 10 * 3];
        let mut buf = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode(&rgb, 10, 10, image::ColorType::Rgb8).unwrap();
        buf
    }

    fn imagen_con_datos(
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        datos: Vec<u8>,
        formato: FormatoImagen,
        ejes_alineados: bool,
        espejo_x: bool,
        espejo_y: bool,
    ) -> ImagenExtraida {
        ImagenExtraida {
            x,
            y,
            ancho_pt: ancho,
            alto_pt: alto,
            datos,
            formato,
            nombre: "Im0".to_string(),
            id_objeto: (1, 0),
            orden: 0,
            mcid: None,
            descripcion: None,
            ejes_alineados,
            espejo_x,
            espejo_y,
            rect_original: None,
        }
    }

    #[test]
    fn imagen_que_cruza_el_borde_se_recorta_el_raster() {
        // (v0.42, punto 4) La Fig 1.2 del Cosmos en miniatura: foto
        // 339,4×205,9 en (52,3; 73,6), visible solo y 180..279,5.
        // El ráster pierde sus 5 primeras filas (las de encima del
        // CropBox) y la foto se coloca con su tamaño ya corregido.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            52.3,
            73.6,
            339.4,
            205.9,
            png_filas(),
            FormatoImagen::Png,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.imagenes.len(), 1, "la foto que cruza no se pierde");
        let img = &pag.imagenes[0];
        assert!((img.x - 52.3).abs() <= 0.01, "x={}", img.x);
        assert!((img.y - 180.0).abs() <= 0.01, "y={}", img.y);
        assert!((img.ancho_pt - 339.4).abs() <= 0.01, "ancho={}", img.ancho_pt);
        assert!((img.alto_pt - 99.5).abs() <= 0.01, "alto={}", img.alto_pt);
        assert_eq!(img.formato, FormatoImagen::Png, "el PNG sigue PNG");
        let dec = image::load_from_memory(&img.datos).unwrap();
        assert_eq!(
            (dec.width(), dec.height()),
            (10, 5),
            "el ráster pierde 5 filas"
        );
        let rgb = dec.to_rgb8();
        assert_eq!(
            rgb.get_pixel(0, 0).0,
            [125, 0, 0],
            "primera fila visible = fila 5"
        );
        assert_eq!(
            rgb.get_pixel(0, 4).0,
            [225, 0, 0],
            "última fila visible = fila 9"
        );
        let (rx0, ry0, rx1, ry1) = img.rect_original.expect("la caja pintada queda guardada");
        assert!((rx0 - 52.3).abs() <= 0.01 && (ry0 - 73.6).abs() <= 0.01, "origen pintado");
        assert!((rx1 - 391.7).abs() <= 0.01 && (ry1 - 279.5).abs() <= 0.01, "fin pintado");
        assert!(pag.tiene_imagen);
    }

    #[test]
    fn imagen_entera_dentro_del_cropbox_no_se_toca() {
        let mut pag = pagina_cropbox();
        let datos = png_filas();
        pag.imagenes.push(imagen_con_datos(
            100.0,
            300.0,
            50.0,
            50.0,
            datos.clone(),
            FormatoImagen::Png,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.x - 100.0).abs() <= 0.01 && (img.y - 300.0).abs() <= 0.01);
        assert!((img.ancho_pt - 50.0).abs() <= 0.01 && (img.alto_pt - 50.0).abs() <= 0.01);
        assert_eq!(img.datos, datos, "ni un byte cambia si no cruza");
        assert_eq!(img.rect_original, None, "sin recorte no hay caja pintada que guardar");
    }

    #[test]
    fn imagen_con_raster_no_decodificable_se_conserva_entera() {
        // Falla segura: bytes que no son imagen no tumban la
        // conversión ni pierden la foto; se conserva entera.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            52.3,
            73.6,
            339.4,
            205.9,
            vec![1, 2, 3],
            FormatoImagen::Jpeg,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.y - 73.6).abs() <= 0.01 && (img.alto_pt - 205.9).abs() <= 0.01);
        assert_eq!(img.datos, vec![1, 2, 3]);
    }

    #[test]
    fn imagen_rotada_que_cruza_se_conserva_entera() {
        // Una imagen rotada no se puede recortar por fracciones en
        // x e y (su retícula no es paralela a los ejes): se conserva
        // entera, como antes.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            52.3,
            73.6,
            339.4,
            205.9,
            png_filas(),
            FormatoImagen::Png,
            false,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.y - 73.6).abs() <= 0.01 && (img.alto_pt - 205.9).abs() <= 0.01);
        assert_eq!(img.datos, png_filas());
    }

    #[test]
    fn imagen_a_sangre_no_se_recorta_por_cropbox() {
        // (v0.48, W1) La figura E/X/Y del Cosmos (p. 193): foto
        // 623×474,6 a sangre (cubre el ancho de la página) cuya
        // parte superior queda fuera del CropBox 612×612; recortarla
        // la dejaba en 612×352 y la banda azul de 607 pt que tapa
        // quedaba al descubierto como un campo azul entero. A sangre
        // no se recorta: se conserva entera, con su geometría y su
        // ráster intactos.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            -9.8,
            57.3,
            623.0,
            474.6,
            png_filas(),
            FormatoImagen::Png,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.x + 9.8).abs() <= 0.01, "x={}", img.x);
        assert!((img.y - 57.3).abs() <= 0.01, "y={}", img.y);
        assert!((img.ancho_pt - 623.0).abs() <= 0.01, "ancho={}", img.ancho_pt);
        assert!((img.alto_pt - 474.6).abs() <= 0.01, "alto={}", img.alto_pt);
        assert_eq!(img.datos, png_filas(), "el ráster queda entero");
        assert_eq!(img.rect_original, None, "sin recorte no hay caja pintada que guardar");
    }

    #[test]
    fn imagen_casi_a_sangre_si_se_recorta() {
        // (v0.48, W1) La misma figura, pero 10 pt más angosta que la
        // página (no llega a sangre): sí se recorta por CropBox,
        // como antes. La regla es solo para el ancho completo.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            5.0,
            57.3,
            602.0,
            474.6,
            png_filas(),
            FormatoImagen::Png,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.y - 180.0).abs() <= 0.01, "y={}", img.y);
        assert!((img.alto_pt - 351.9).abs() <= 0.1, "alto={}", img.alto_pt);
    }

    #[test]
    fn imagen_espejada_se_recorta_del_lado_correcto() {
        // La foto cruza el borde derecho (x 512..712, visible hasta
        // 612: la mitad derecha queda fuera). Sin espejo se conserva
        // la mitad izquierda (roja); espejada en x, la derecha (azul).
        for (espejo, esperado) in [(false, [255, 0, 0]), (true, [0, 0, 255])] {
            let mut pag = pagina_cropbox();
            pag.imagenes.push(imagen_con_datos(
                512.0,
                200.0,
                200.0,
                100.0,
                png_mitades(),
                FormatoImagen::Png,
                true,
                espejo,
                false,
            ));
            aplicar_cropbox(&mut pag, &Config::default());
            let img = &pag.imagenes[0];
            assert!((img.x - 512.0).abs() <= 0.01, "x={}", img.x);
            assert!((img.ancho_pt - 100.0).abs() <= 0.01, "ancho={}", img.ancho_pt);
            let dec = image::load_from_memory(&img.datos).unwrap();
            assert_eq!((dec.width(), dec.height()), (5, 10));
            assert_eq!(
                dec.to_rgb8().get_pixel(0, 0).0,
                esperado,
                "espejo={}",
                espejo
            );
        }
    }

    #[test]
    fn imagen_jpeg_que_cruza_se_recorta_y_sigue_jpeg() {
        // El caso del Cosmos (las 76 imágenes que cruzan son JPEG):
        // se re-codifica a JPEG RGB calidad 90, no a PNG.
        let mut pag = pagina_cropbox();
        pag.imagenes.push(imagen_con_datos(
            52.3,
            73.6,
            339.4,
            205.9,
            jpeg_prueba(),
            FormatoImagen::Jpeg,
            true,
            false,
            false,
        ));
        aplicar_cropbox(&mut pag, &Config::default());
        let img = &pag.imagenes[0];
        assert!((img.y - 180.0).abs() <= 0.01, "y={}", img.y);
        assert!((img.alto_pt - 99.5).abs() <= 0.01, "alto={}", img.alto_pt);
        assert_eq!(img.formato, FormatoImagen::Jpeg);
        let dec = image::load_from_memory(&img.datos).unwrap();
        assert_eq!((dec.width(), dec.height()), (10, 5));
    }

    #[test]
    fn sin_cropbox_no_cambia_nada() {
        let mut pag = pagina_cropbox();
        pag.cropbox = None;
        pag.rellenos.push(Relleno {
            x0: 0.0,
            y0: -5.2,
            x1: 612.2,
            y1: 176.0,
            color: (25, 72, 160),
            rect_original: None,
        });
        pag.dibujos
            .push(rectangulo(0.0, -5.2, 612.1, 181.1, false, Some((25, 72, 160))));
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.rellenos.len(), 1, "sin CropBox nada cambia");
        assert_eq!(pag.dibujos.len(), 1, "sin CropBox nada cambia");
    }

    #[test]
    fn cropbox_guarda_el_rectangulo_pintado() {
        // (v0.40, corrección de títulos) Un relleno y un dibujo que
        // cruzan el borde superior quedan recortados a lo visible,
        // pero guardan el rectángulo como se pintó: la detección de
        // cuadros de texto decide con él. Un rectángulo entero
        // dentro de lo visible no guarda nada (None).
        let mut pag = pagina_cropbox();
        pag.rellenos.push(Relleno {
            x0: 0.0,
            y0: 73.6,
            x1: 205.9,
            y1: 548.8,
            color: (25, 72, 160),
            rect_original: None,
        });
        pag.rellenos.push(Relleno {
            x0: 100.0,
            y0: 300.0,
            x1: 200.0,
            y1: 400.0,
            color: (200, 200, 200),
            rect_original: None,
        });
        pag.dibujos
            .push(rectangulo(52.5, 158.7, 338.9, 116.8, true, None));
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.rellenos.len(), 2);
        let panel = &pag.rellenos[0];
        assert!((panel.y0 - 180.0).abs() <= 0.01, "y0={}", panel.y0);
        assert_eq!(
            panel.rect_original,
            Some((0.0, 73.6, 205.9, 548.8)),
            "el panel guarda su rectángulo pintado"
        );
        assert_eq!(
            pag.rellenos[1].rect_original, None,
            "el rectángulo entero dentro no guarda nada"
        );
        let dib = &pag.dibujos[0];
        assert!((dib.y - 180.0).abs() <= 0.01, "y={}", dib.y);
        assert_eq!(
            dib.rect_original,
            Some((52.5, 158.7, 391.4, 275.5)),
            "el dibujo guarda su caja pintada"
        );
    }

    #[test]
    fn reglas_se_recortan_al_cropbox() {
        let mut pag = pagina_cropbox();
        pag.cropbox = Some((100.0, 180.0, 500.0, 792.0));
        pag.reglas_horizontales.push(ReglaHorizontal { y: 100.0, x0: 0.0, x1: 612.0 , color: None, grosor_pt: 0.0 });
        pag.reglas_horizontales.push(ReglaHorizontal { y: 200.0, x0: 0.0, x1: 612.0 , color: None, grosor_pt: 0.0 });
        pag.reglas_verticales.push(ReglaVertical { x: 50.0, y0: 0.0, y1: 792.0 , color: None, grosor_pt: 0.0 });
        pag.reglas_verticales.push(ReglaVertical { x: 200.0, y0: 100.0, y1: 500.0 , color: None, grosor_pt: 0.0 });
        pag.lineas_finas.push(LineaFina {
            x0: 0.0,
            y: 200.0,
            x1: 612.0,
            grosor: 1.0,
            color: (0, 0, 0),
        });
        aplicar_cropbox(&mut pag, &Config::default());
        assert_eq!(pag.reglas_horizontales.len(), 1);
        assert!((pag.reglas_horizontales[0].x0 - 100.0).abs() <= 0.01);
        assert!((pag.reglas_horizontales[0].x1 - 500.0).abs() <= 0.01);
        assert_eq!(pag.reglas_verticales.len(), 1);
        assert!((pag.reglas_verticales[0].y0 - 180.0).abs() <= 0.01);
        assert!((pag.reglas_verticales[0].y1 - 500.0).abs() <= 0.01);
        assert_eq!(pag.lineas_finas.len(), 1);
        assert!((pag.lineas_finas[0].x0 - 100.0).abs() <= 0.01);
    }

    #[test]
    fn girar_rect_a_visual_90() {
        // Rect (10,20)-(30,40) en hoja 100×200, /Rotate 90:
        // (x,y) -> (200−y, x): esquinas (180,10),(180,30),(160,30),
        // (160,10) -> caja (160,10)-(180,30).
        let r = girar_rect_a_visual(10.0, 20.0, 30.0, 40.0, 90, 100.0, 200.0);
        assert!((r.0 - 160.0).abs() <= 0.01, "x0={}", r.0);
        assert!((r.1 - 10.0).abs() <= 0.01, "y0={}", r.1);
        assert!((r.2 - 180.0).abs() <= 0.01, "x1={}", r.2);
        assert!((r.3 - 30.0).abs() <= 0.01, "y1={}", r.3);
        let r0 = girar_rect_a_visual(10.0, 20.0, 30.0, 40.0, 0, 100.0, 200.0);
        assert_eq!(r0, (10.0, 20.0, 30.0, 40.0));
    }

    /// Reglas de un rectángulo: sus 4 aristas, como las registra
    /// pintar_trazado (horizontales arriba/abajo, verticales
    /// izquierda/derecha).
    fn reglas_de_rect(x: f32, y: f32, w: f32, h: f32) -> (Vec<ReglaHorizontal>, Vec<ReglaVertical>) {
        (
            vec![
                ReglaHorizontal { y, x0: x, x1: x + w , color: None, grosor_pt: 0.0 },
                ReglaHorizontal { y: y + h, x0: x, x1: x + w , color: None, grosor_pt: 0.0 },
            ],
            vec![
                ReglaVertical { x, y0: y, y1: y + h , color: None, grosor_pt: 0.0 },
                ReglaVertical { x: x + w, y0: y, y1: y + h , color: None, grosor_pt: 0.0 },
            ],
        )
    }

    #[test]
    fn marco_de_foto_no_se_consume_por_arista_prolongada() {
        // Cosmos p. 40: marco 338.9×205.3 en (52.5, 73.7) con su foto
        // Im40 (52.3, 73.6, 339.4×205.9) y el rectángulo del pie
        // debajo (52.3, 279.9, 339.2×47.4), a 0.9 pt. Antes se
        // consumía como "borde de celda" y no llegaba al Word.
        let img = imagen(52.3, 73.6, 339.4, 205.9);
        let (mut rh, mut rv) = reglas_de_rect(52.5, 73.7, 338.9, 205.3);
        let (rh2, rv2) = reglas_de_rect(52.3, 279.9, 339.2, 47.4);
        rh.extend(rh2);
        rv.extend(rv2);
        for relleno in [Some((255, 255, 255)), None] {
            let dib = rectangulo(52.5, 73.7, 338.9, 205.3, true, relleno);
            let consumido = dibujo_consumido(
                &dib, &rh, &rv, &[], &[], &[], &[dib.clone()], &[img.clone()], 612.0, 792.0,
            );
            assert!(!consumido, "el marco de foto no es borde de celda");
        }
    }

    #[test]
    fn rectangulos_apilados_con_hueco_se_consumen_como_celdas() {
        // Dos rectángulos apilados con un hueco de 0.9 pt entre ellos
        // (misma x) SÍ se consumen como bordes de celda: el toque de
        // 1.0 pt es la regla establecida y estrecharlo a 0.25 pt se
        // probó y se descartó (el corpus se movía: las celdas de
        // CompactedPDFSyntaxMatrix y de 2404.15506v4 comparten
        // aristas con huecos < 1 pt y salían como rectángulos grises
        // flotantes). El marco de foto de la p. 40 del Cosmos se
        // salva por la guarda de es_marco_foto, no por el toque.
        let (mut rh, mut rv) = reglas_de_rect(100.0, 100.0, 200.0, 100.0);
        let (rh2, rv2) = reglas_de_rect(100.0, 200.9, 200.0, 100.0);
        rh.extend(rh2);
        rv.extend(rv2);
        let dib = rectangulo(100.0, 100.0, 200.0, 100.0, true, None);
        let consumido = dibujo_consumido(
            &dib, &rh, &rv, &[], &[], &[], &[dib.clone()], &[], 612.0, 792.0,
        );
        assert!(consumido, "con hueco de 0.9 pt sigue siendo celda vecina");
    }

    #[test]
    fn celdas_que_comparten_arista_exacta_si_se_consumen() {
        // Control: dos celdas que comparten la arista EXACTA (hueco
        // 0) sí son bordes de tabla y se siguen consumiendo.
        let (mut rh, mut rv) = reglas_de_rect(100.0, 100.0, 200.0, 100.0);
        let (rh2, rv2) = reglas_de_rect(100.0, 200.0, 200.0, 100.0);
        rh.extend(rh2);
        rv.extend(rv2);
        let dib = rectangulo(100.0, 100.0, 200.0, 100.0, true, None);
        let consumido = dibujo_consumido(
            &dib, &rh, &rv, &[], &[], &[], &[dib.clone()], &[], 612.0, 792.0,
        );
        assert!(consumido, "con arista compartida exacta sigue siendo celda");
    }

    /// Regla de la figura escondida (v0.45, WE): casos sintéticos de
    /// sospecha_cropbox sobre el CropBox del Cosmos (0,180,612,792).
    #[test]
    fn figura_grande_fuera_con_texto_fuera_descarta_cropbox() {
        // Como el Cosmos p. 25: figura 340×80 entera en la banda
        // superior (y 90..171 < 180) y un fragmento de texto fuera.
        let dentro: Vec<Fragmento> = (0..10).map(|i| fragmento(100.0, 300.0 + i as f32 * 20.0, "cuerpo")).collect();
        let mut frags = dentro;
        frags.push(fragmento(100.0, 100.0, "cabecera cortada"));
        let imgs = vec![imagen(220.0, 90.0, 340.0, 80.0)];
        let r = sospecha_cropbox(&frags, &imgs, (0.0, 180.0, 612.0, 792.0), false);
        assert_eq!(r, Some((1.0f32 / 11.0f32, true)));
    }

    #[test]
    fn figura_grande_fuera_sin_texto_fuera_no_descarta_cropbox() {
        // Una imagen grande sola y escondida puede ser deliberada: sin
        // texto fuera, el CropBox se respeta.
        let frags: Vec<Fragmento> = (0..10).map(|i| fragmento(100.0, 300.0 + i as f32 * 20.0, "cuerpo")).collect();
        let imgs = vec![imagen(220.0, 90.0, 340.0, 80.0)];
        assert_eq!(
            sospecha_cropbox(&frags, &imgs, (0.0, 180.0, 612.0, 792.0), false),
            None
        );
    }

    #[test]
    fn figura_pequena_fuera_no_descarta_cropbox() {
        // Marca de imprenta (10×10) fuera + texto fuera: ni la figura
        // ni el texto (1/11 < 25%) bastan.
        let mut frags: Vec<Fragmento> = (0..10).map(|i| fragmento(100.0, 300.0 + i as f32 * 20.0, "cuerpo")).collect();
        frags.push(fragmento(100.0, 100.0, "cabecera cortada"));
        let imgs = vec![imagen(10.0, 10.0, 10.0, 10.0)];
        assert_eq!(
            sospecha_cropbox(&frags, &imgs, (0.0, 180.0, 612.0, 792.0), false),
            None
        );
    }

    #[test]
    fn imagen_que_cruza_el_borde_no_es_figura_escondida() {
        // La figura asoma por el CropBox (y 150..250, cruza y=180):
        // no está entera fuera, así que no delata nada; el recorte
        // normal la recorta, no la descarta.
        let mut frags: Vec<Fragmento> = (0..10).map(|i| fragmento(100.0, 300.0 + i as f32 * 20.0, "cuerpo")).collect();
        frags.push(fragmento(100.0, 100.0, "cabecera cortada"));
        let imgs = vec![imagen(220.0, 150.0, 340.0, 100.0)];
        assert_eq!(
            sospecha_cropbox(&frags, &imgs, (0.0, 180.0, 612.0, 792.0), false),
            None
        );
    }

    #[test]
    fn texto_fuera_sin_imagenes_sigue_descartando_cropbox() {
        // La regla del texto (v0.43, punto 5) sigue intacta: más de
        // un cuarto fuera descarta aunque no haya figuras.
        let mut frags: Vec<Fragmento> = (0..6).map(|i| fragmento(100.0, 300.0 + i as f32 * 20.0, "cuerpo")).collect();
        frags.push(fragmento(100.0, 100.0, "fuera1"));
        frags.push(fragmento(100.0, 120.0, "fuera2"));
        frags.push(fragmento(100.0, 140.0, "fuera3"));
        let r = sospecha_cropbox(&frags, &[], (0.0, 180.0, 612.0, 792.0), false);
        assert_eq!(r, Some((3.0f32 / 9.0f32, false)));
    }

    /// Sonda del Cosmos (v0.45, WE): qué imágenes descarta
    /// aplicar_cropbox y por qué. Compara las colocaciones de imagen
    /// antes y después del recorte (tras partir pliegos e
    /// imposiciones, como hace la reconstrucción) e imprime cada
    /// descarte con su página, nombre, objeto y geometría. Sin este
    /// inventario no se puede distinguir una imagen fuera de la zona
    /// visible (descarte correcto) de una imagen visible perdida por
    /// el recorte (pérdida real).
    #[test]
    fn sonda_imagenes_descartadas_por_cropbox_cosmos() {
        let Some(ruta) = crate::ruta_cosmos_prueba() else {
            eprintln!("salto: NWISH_COSMOS_PDF no apunta a un Cosmos válido");
            return;
        };
        let bytes = std::fs::read(&ruta).unwrap();
        let config = Config::default();
        let pdf = leer_pdf_con_contrasena(&bytes, None, &config).unwrap();
        let mut antes: Vec<(u32, String, lopdf::ObjectId, f32, f32, f32, f32)> = Vec::new();
        for p in &pdf.paginas {
            for img in &p.imagenes {
                antes.push((
                    p.numero,
                    img.nombre.clone(),
                    img.id_objeto,
                    img.x,
                    img.y,
                    img.ancho_pt,
                    img.alto_pt,
                ));
            }
        }
        let distintos_antes: std::collections::HashSet<lopdf::ObjectId> =
            antes.iter().map(|a| a.2).collect();
        eprintln!(
            "sonda cropbox: {} colocaciones, {} objetos distintos antes del recorte",
            antes.len(),
            distintos_antes.len()
        );
        let (mut paginas, _) =
            crate::reconstruccion_paginas::expandir_pliegos(&pdf.paginas);
        let (paginas2, _, _) =
            crate::reconstruccion_paginas::expandir_imposiciones(&paginas);
        paginas = paginas2;
        // Inventario antes del recorte (tras partir): la partición no
        // debe perder colocaciones.
        let mut antes_partir = 0usize;
        for p in &paginas {
            antes_partir += p.imagenes.len();
        }
        eprintln!("sonda cropbox: {} colocaciones tras partir", antes_partir);
        crate::reconstruccion_paginas::recortar_cropbox(&mut paginas, &config);
        let mut despues: Vec<(u32, String, lopdf::ObjectId, f32, f32, f32, f32)> = Vec::new();
        let mut cropbox_por_pagina: std::collections::HashMap<u32, Option<(f32, f32, f32, f32)>> =
            std::collections::HashMap::new();
        for p in &paginas {
            cropbox_por_pagina.insert(p.numero, p.cropbox);
            for img in &p.imagenes {
                despues.push((
                    p.numero,
                    img.nombre.clone(),
                    img.id_objeto,
                    img.x,
                    img.y,
                    img.ancho_pt,
                    img.alto_pt,
                ));
            }
        }
        let distintos_despues: std::collections::HashSet<lopdf::ObjectId> =
            despues.iter().map(|a| a.2).collect();
        eprintln!(
            "sonda cropbox: {} colocaciones, {} objetos distintos tras el recorte",
            despues.len(),
            distintos_despues.len()
        );
        // Cada colocación de antes debe seguir (con su caja quizá
        // recortada) o aparecer como descarte explícito.
        let mut descartes = 0usize;
        for (pag, nombre, id, x, y, w, h) in &antes {
            let sigue = despues.iter().any(|d| d.0 == *pag && d.1 == *nombre && d.2 == *id);
            if !sigue {
                descartes += 1;
                eprintln!(
                    "DESCARTE pag {} {} id {}:{} rect ({:.1},{:.1}) {:.1}x{:.1} cropbox {:?}",
                    pag,
                    nombre,
                    id.0,
                    id.1,
                    x,
                    y,
                    w,
                    h,
                    cropbox_por_pagina.get(pag).copied().flatten()
                );
            }
        }
        eprintln!("sonda cropbox: {} colocaciones descartadas", descartes);
        // Regresión (v0.45, WE): el recorte no debe descartar ninguna
        // imagen del Cosmos — las 7 figuras de la banda superior se
        // recuperan descartando el CropBox sospechoso, no perdiéndolas.
        assert_eq!(
            descartes, 0,
            "aplicar_cropbox descartó {} colocaciones de imagen del Cosmos",
            descartes
        );
        // Páginas donde el CropBox se descartó por sospechoso (no se
        // recorta con él): ahí no puede haber descartes por cropbox.
        let descartados: Vec<u32> = pdf
            .paginas
            .iter()
            .filter(|p| p.cropbox_descartado.is_some())
            .map(|p| p.numero)
            .collect();
        eprintln!(
            "sonda cropbox: {} páginas con CropBox descartado por sospechoso: {:?}",
            descartados.len(),
            descartados
        );
        let fallidas: usize = pdf.paginas.iter().map(|p| p.imagenes_fallidas.len()).sum();
        eprintln!("sonda cropbox: {} imágenes fallidas en la lectura", fallidas);
        // Por página: fracción de palabras fuera del CropBox y
        // imágenes enteras fuera de él (con su área). Sirve para
        // calibrar la regla de sospecha del CropBox: el texto solo
        // no ve las figuras que el recorte esconde.
        for p in &pdf.paginas {
            let Some((vx0, vy0, vx1, vy1)) = p.cropbox else {
                continue;
            };
            let total = p
                .fragmentos
                .iter()
                .filter(|f| !f.texto.trim().is_empty())
                .count();
            let fuera = p
                .fragmentos
                .iter()
                .filter(|f| {
                    if f.texto.trim().is_empty() {
                        return false;
                    }
                    let (fx0, fy0, fx1, fy1) = (f.x, f.y - f.tamano, f.x + f.ancho, f.y);
                    fy1 < vy0 || fy0 > vy1 || fx1 < vx0 || fx0 > vx1
                })
                .count();
            let imgs_fuera: Vec<(String, f32)> = p
                .imagenes
                .iter()
                .filter(|img| {
                    img.y + img.alto_pt <= vy0
                        || img.y >= vy1
                        || img.x + img.ancho_pt <= vx0
                        || img.x >= vx1
                })
                .map(|img| (img.nombre.clone(), img.ancho_pt * img.alto_pt))
                .collect();
            if fuera > 0 || !imgs_fuera.is_empty() {
                eprintln!(
                    "sonda cropbox pag {}: texto fuera {}/{} ({:.0}%), imágenes fuera {:?}",
                    p.numero,
                    fuera,
                    total,
                    if total > 0 {
                        100.0 * fuera as f32 / total as f32
                    } else {
                        0.0
                    },
                    imgs_fuera
                );
            }
        }
    }
}


#[cfg(test)]
mod pruebas_tamano_tf {
    //! Pruebas del tamaño de fuente efectivo (v0.45, WB): el tamaño
    //! que sale en el .docx es el del operador Tf multiplicado por la
    //! escala de la matriz de texto (CTM ∘ Tm), nunca una medición
    //! derivada del alto de línea o del glifo. Caso que lo motivó: el
    //! padrón STUNAM se dibuja en espacio Letter escalado a Tabloid
    //! con `1.29411769 0 0 1.29411769 0 199.05884 cm`, así que un
    //! `/F2 11.04 Tf` (Calibri, columna NÚMERO) sale a 14.29 pt y un
    //! `/F3 12 Tf` (Consolas, NOMBRE y EXPEDIENTE) a 15.53 pt; el
    //! Word declara sz=29 y sz=31, que son esos valores redondeados a
    //! medios puntos, no 11 pt. Sin la escala del `cm`, el tamaño
    //! saldría un 29% corto y la comparación con el PDF diría que la
    //! letra es «demasiado grande», cuando es la del PDF.
    use super::*;

    /// PDF mínimo de 1 página con una fuente estándar (Helvetica, sin
    /// /Widths: las métricas salen de la tabla AFM) y el contenido
    /// dado. Xref calculada: los desplazamientos se miden al escribir.
    pub(super) fn pdf_minimo(contenido: &str) -> Vec<u8> {
        pdf_minimo_con_fuente(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            contenido,
        )
    }

    /// Como `pdf_minimo` pero con el diccionario de fuente dado (v0.52,
    /// W1): para probar fuentes Type 3 con /FontMatrix y descriptor.
    fn pdf_minimo_con_fuente(fuente: &str, contenido: &str) -> Vec<u8> {
        let objetos: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
            fuente.to_string(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                contenido.len(),
                contenido
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, obj) in objetos.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for off in &offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                xref
            )
            .as_bytes(),
        );
        out
    }

    fn fragmentos_de(contenido: &str) -> Vec<Fragmento> {
        let pdf = leer_pdf(&pdf_minimo(contenido)).expect("el PDF mínimo debe leerse");
        assert_eq!(pdf.paginas.len(), 1);
        pdf.paginas.into_iter().next().unwrap().fragmentos
    }

    #[test]
    fn tamano_tf_por_escala_cm() {
        // Patrón del padrón: `cm` con escala 1.29411769 (Letter a
        // Tabloid) envolviendo el texto; Tf 11.04 -> 14.29 pt.
        let frags = fragmentos_de(
            "q 1.29411769 0 0 1.29411769 0 199.05884 cm BT /F1 11.04 Tf 1 0 0 1 100 300 Tm (NUMERO) Tj ET Q",
        );
        assert_eq!(frags.len(), 1, "{frags:?}");
        assert!(
            (frags[0].tamano - 14.29).abs() < 0.02,
            "tamano={}",
            frags[0].tamano
        );
        assert_eq!(frags[0].texto, "NUMERO");
    }

    #[test]
    fn tamano_tf_sin_escala_es_el_tf() {
        // Sin `cm` ni escala en Tm, el tamaño es el Tf tal cual.
        let frags = fragmentos_de("BT /F1 12 Tf 1 0 0 1 100 600 Tm (TITULO) Tj ET");
        assert_eq!(frags.len(), 1, "{frags:?}");
        assert!(
            (frags[0].tamano - 12.0).abs() < 0.01,
            "tamano={}",
            frags[0].tamano
        );
    }

    #[test]
    fn tamano_tf_por_escala_tm() {
        // Escala en la propia matriz de texto: Tf 10 con Tm 2x -> 20 pt.
        let frags = fragmentos_de("BT /F1 10 Tf 2 0 0 2 100 300 Tm (GRANDE) Tj ET");
        assert_eq!(frags.len(), 1, "{frags:?}");
        assert!(
            (frags[0].tamano - 20.0).abs() < 0.01,
            "tamano={}",
            frags[0].tamano
        );
    }

    #[test]
    fn tamano_tf_cm_y_tm_se_componen() {
        // `cm` 1.5x y Tm 2x: el tamaño es Tf x 1.5 x 2.
        let frags = fragmentos_de(
            "q 1.5 0 0 1.5 0 0 cm BT /F1 10 Tf 2 0 0 2 100 300 Tm (COMPUESTO) Tj ET Q",
        );
        assert_eq!(frags.len(), 1, "{frags:?}");
        assert!(
            (frags[0].tamano - 30.0).abs() < 0.01,
            "tamano={}",
            frags[0].tamano
        );
    }

    #[test]
    fn espacio_solo_como_tj_se_conserva() {
        // (v0.52, W1) Un glifo de espacio dibujado como su propio Tj
        // es un espacio de palabra: el fragmento se conserva y no se
        // descarta como vacío. Sin esto, "A B" salía "AB".
        let frags = fragmentos_de(
            "BT /F1 12 Tf 1 0 0 1 100 600 Tm (A) Tj 12 0 Td ( ) Tj 6 0 Td (B) Tj ET",
        );
        assert_eq!(frags.len(), 3, "{frags:?}");
        assert_eq!(frags[0].texto, "A");
        assert_eq!(frags[1].texto, " ");
        assert_eq!(frags[2].texto, "B");
    }

    #[test]
    fn type3_fontmatrix_y_descriptor() {
        // (v0.52, W1) Fuente Type 3 de Skia/Chromium: /Widths en
        // 2048avos de em (/FontMatrix 1/2048) y sin /BaseFont, con la
        // familia y el peso en el /FontDescriptor. La Q (ancho 1591)
        // a 40 pt avanza 31,07 pt, no 63,64; la familia es Inter y
        // es negrita (FontWeight 700); el espacio es un fragmento.
        let mut anchos = vec![0u32; 256];
        anchos[65] = 1591; // A
        anchos[66] = 1200; // B
        anchos[32] = 500; // espacio
        let anchos_s = anchos
            .iter()
            .map(|w| w.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let fuente = format!(
            "<< /Type /Font /Subtype /Type3 /FontMatrix [0.00048828125 0 0 -0.00048828125 0 0] \
             /FirstChar 0 /LastChar 255 /Widths [{}] \
             /FontDescriptor << /FontFamily (Inter) /FontName /AAAAAA+Inter-Bold /FontWeight 700 >> \
             /Encoding /WinAnsiEncoding >>",
            anchos_s
        );
        let pdf = leer_pdf(&pdf_minimo_con_fuente(
            &fuente,
            "BT /F1 40 Tf 1 0 0 1 100 600 Tm (A) Tj 30.57 0 Td ( ) Tj 8.97 0 Td (B) Tj ET",
        ))
        .expect("el PDF mínimo debe leerse");
        let frags = &pdf.paginas[0].fragmentos;
        assert_eq!(frags.len(), 3, "{frags:?}");
        assert_eq!(frags[0].fuente, "Inter");
        assert!(frags[0].negrita, "{:?}", frags[0]);
        assert!(
            (frags[0].ancho - 31.07).abs() < 0.05,
            "ancho A={}",
            frags[0].ancho
        );
        assert_eq!(frags[1].texto, " ");
        assert!(
            (frags[1].ancho - 9.77).abs() < 0.05,
            "ancho espacio={}",
            frags[1].ancho
        );
    }
}

#[cfg(test)]
mod pruebas_artefacto_r135 {
    //! (v0.87, R135) Artefactos con pila y conteo: el encabezado y
    //! el pie declarados se conservan marcados; paginación, marca
    //! de agua y disposición se descartan contados; un bloque
    //! anidado no filtra ni traga texto al cerrarse.
    use super::pruebas_tamano_tf::pdf_minimo;
    use super::*;

    fn pagina_de(contenido: &str) -> PaginaExtraida {
        let pdf = leer_pdf(&pdf_minimo(contenido)).expect("el PDF mínimo debe leerse");
        assert_eq!(pdf.paginas.len(), 1);
        pdf.paginas.into_iter().next().unwrap()
    }

    #[test]
    fn r135_header_y_footer_se_conservan_marcados() {
        let p = pagina_de(
            "/Artifact << /Type /Pagination /Subtype /Header >> BDC \
             BT /F1 11 Tf 72 742 Td (Encabezado real) Tj ET EMC \
             BT /F1 12 Tf 72 700 Td (Cuerpo) Tj ET \
             /Artifact << /Subtype /Footer >> BDC \
             BT /F1 10 Tf 72 36 Td (Pie real) Tj ET EMC",
        );
        let textos: Vec<&str> = p.fragmentos.iter().map(|f| f.texto.as_str()).collect();
        assert_eq!(textos, vec!["Encabezado real", "Cuerpo", "Pie real"]);
        assert_eq!(p.fragmentos[0].artefacto, Some(ClaseArtefacto::Encabezado));
        assert_eq!(p.fragmentos[1].artefacto, None);
        assert_eq!(p.fragmentos[2].artefacto, Some(ClaseArtefacto::Pie));
        assert_eq!(p.artefactos.conservados_encabezado, 1);
        assert_eq!(p.artefactos.conservados_pie, 1);
        assert_eq!(p.artefactos.descartados_fragmentos(), 0);
    }

    #[test]
    fn r135_descartables_se_cuentan_por_clase() {
        let p = pagina_de(
            "BT /F1 12 Tf 72 700 Td (Cuerpo) Tj ET \
             /Artifact << /Type /Layout >> BDC \
             BT /F1 9 Tf 72 620 Td (Decoracion de disposicion) Tj ET EMC \
             /Artifact << /Subtype /Watermark >> BDC \
             BT /F1 28 Tf 200 400 Td (BORRADOR) Tj ET EMC \
             /Artifact << /Type /Pagination >> BDC \
             BT /F1 9 Tf 540 760 Td (7) Tj ET EMC \
             /Artifact BMC \
             BT /F1 9 Tf 72 600 Td (Sin subtipo) Tj ET EMC",
        );
        let textos: Vec<&str> = p.fragmentos.iter().map(|f| f.texto.as_str()).collect();
        assert_eq!(textos, vec!["Cuerpo"]);
        assert_eq!(p.artefactos.descartados_disposicion_fragmentos, 2);
        assert_eq!(p.artefactos.descartados_disposicion_palabras, 5);
        assert_eq!(p.artefactos.descartados_marca_agua_palabras, 1);
        assert_eq!(p.artefactos.descartados_paginacion_palabras, 1);
        assert_eq!(p.artefactos.descartados_palabras(), 7);
    }

    #[test]
    fn r135_span_anidado_no_filtra_ni_traga() {
        // Cerrar el /Span dentro del Header no cierra el Header
        // (antes el contador bajaba y «final» salía sin marca, y el
        // resto del encabezado desaparecía); cerrar el /Span
        // dentro de un Layout no filtra su resto al cuerpo.
        let p = pagina_de(
            "/Artifact << /Subtype /Header >> BDC \
             BT /F1 11 Tf 72 742 Td (Encabezado) Tj ET \
             /Span << /Lang (es) >> BDC \
             BT /F1 11 Tf 200 742 Td (de prueba) Tj ET EMC \
             BT /F1 11 Tf 300 742 Td (final) Tj ET EMC \
             /Artifact << /Type /Layout >> BDC \
             /Span << /Lang (es) >> BDC \
             BT /F1 9 Tf 72 580 Td (Dentro) Tj ET EMC \
             BT /F1 9 Tf 72 560 Td (Tras el span) Tj ET EMC \
             BT /F1 12 Tf 72 540 Td (Cuerpo visible) Tj ET",
        );
        let textos: Vec<&str> = p.fragmentos.iter().map(|f| f.texto.as_str()).collect();
        assert_eq!(
            textos,
            vec!["Encabezado", "de prueba", "final", "Cuerpo visible"]
        );
        assert!(p.fragmentos[..3]
            .iter()
            .all(|f| f.artefacto == Some(ClaseArtefacto::Encabezado)));
        assert_eq!(p.artefactos.descartados_disposicion_palabras, 4);
    }

    #[test]
    fn r150_bomba_de_operadores_se_degrada_declarado() {
        // 150.000 operadores (a) Tj en una página: sin cota se
        // materializan 150.000 fragmentos (con 3 millones, OOM en
        // v0.94). Con la cota se corta en el tope de página, el
        // título legítimo previo sobrevive y queda declarado.
        let mut contenido =
            String::from("BT /F1 16 Tf 72 720 Td (Titulo legitimo) Tj ET BT /F1 11 Tf 72 700 Td ");
        contenido.push_str(&"(a) Tj ".repeat(150_000));
        contenido.push_str("ET");
        let p = pagina_de(&contenido);
        assert!(p.cota_memoria, "la degradación debe declararse");
        assert!(
            p.fragmentos.len() <= 10_000,
            "fragmentos acotados: {}",
            p.fragmentos.len()
        );
        assert_eq!(p.fragmentos[0].texto, "Titulo legitimo");
    }

    #[test]
    fn r150_pagina_densa_legitima_no_se_degrada() {
        // Control: 4.000 fragmentos cortos en una página es denso
        // pero legítimo; no debe tocar la cota.
        let mut contenido = String::from("BT /F1 11 Tf 72 720 Td ");
        contenido.push_str(&"(x) Tj ".repeat(4_000));
        contenido.push_str("ET");
        let p = pagina_de(&contenido);
        assert!(!p.cota_memoria);
        assert_eq!(p.fragmentos.len(), 4_000);
    }

    #[test]
    fn r150_trazado_enorme_se_corta() {
        // La cota cubre también el trazado, no solo fragmentos.
        let mut contenido = String::from("72 700 m ");
        contenido.push_str(&"100 100 l ".repeat(150_000));
        contenido.push_str("S");
        let p = pagina_de(&contenido);
        assert!(p.cota_memoria);
    }

    #[test]
    fn r150_anidamiento_patologico_no_recursa() {
        // [[[[... recursaba en el tokenizador hasta agotar la
        // pila del proceso; ahora se recorta y se declara.
        let mut contenido = "[".repeat(100_000);
        contenido.push_str(&"]".repeat(100_000));
        let p = pagina_de(&contenido);
        assert!(p.cota_memoria);
    }

    #[test]
    fn r135_clase_desde_tipo_y_subtipo() {
        assert_eq!(
            ClaseArtefacto::desde(Some("Pagination"), Some("Header")),
            ClaseArtefacto::Encabezado
        );
        assert_eq!(
            ClaseArtefacto::desde(None, Some("Footer")),
            ClaseArtefacto::Pie
        );
        assert_eq!(
            ClaseArtefacto::desde(Some("Pagination"), None),
            ClaseArtefacto::Paginacion
        );
        assert_eq!(
            ClaseArtefacto::desde(None, Some("Watermark")),
            ClaseArtefacto::MarcaAgua
        );
        assert_eq!(
            ClaseArtefacto::desde(Some("Layout"), None),
            ClaseArtefacto::Disposicion
        );
        assert_eq!(ClaseArtefacto::desde(None, None), ClaseArtefacto::Disposicion);
    }
}
